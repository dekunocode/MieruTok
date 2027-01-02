use crate::core::models::{
    AgentKind, CacheExpiryEvent, DailyStats, FirstTurnStats, ModelStats, ProfileReport,
    SessionSummary, TokenTotals, ToolStats,
};
use crate::core::redact::redact_path;
use crate::core::ScanConfig;
use chrono::{DateTime, Duration, Utc};
use serde::Deserialize;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};
use std::fs::{self, File};
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::time::{Instant, SystemTime};
use walkdir::WalkDir;

#[derive(Deserialize)]
struct AgyLine<'a> {
    #[serde(rename = "type", default)]
    typ: &'a str,
    created_at: Option<&'a str>,
    model: Option<&'a str>,
    input_tokens: Option<u64>,
    cache_read_tokens: Option<u64>,
    output_tokens: Option<u64>,
    tool_calls: Option<Vec<AgyToolCall>>,
    content: Option<TextLen>,
}

#[derive(Deserialize)]
struct AgyToolCall {
    name: Option<String>,
    tool_name: Option<String>,
    args: Option<Value>,
}

/// Zero-allocation character-length deserializer for JSON string/array/object payloads.
struct TextLen(u64);

impl<'de> Deserialize<'de> for TextLen {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        struct V;
        impl<'de> serde::de::Visitor<'de> for V {
            type Value = TextLen;
            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("string, array, or object")
            }
            fn visit_str<E: serde::de::Error>(self, v: &str) -> Result<Self::Value, E> {
                Ok(TextLen(v.len() as u64))
            }
            fn visit_string<E: serde::de::Error>(self, v: String) -> Result<Self::Value, E> {
                Ok(TextLen(v.len() as u64))
            }
            fn visit_unit<E: serde::de::Error>(self) -> Result<Self::Value, E> {
                Ok(TextLen(0))
            }
            fn visit_none<E: serde::de::Error>(self) -> Result<Self::Value, E> {
                Ok(TextLen(0))
            }
            fn visit_seq<A: serde::de::SeqAccess<'de>>(
                self,
                mut seq: A,
            ) -> Result<Self::Value, A::Error> {
                let mut sum = 0u64;
                while let Some(TextLen(n)) = seq.next_element()? {
                    sum = sum.saturating_add(n);
                }
                Ok(TextLen(sum))
            }
            fn visit_map<A: serde::de::MapAccess<'de>>(
                self,
                mut map: A,
            ) -> Result<Self::Value, A::Error> {
                let mut sum = 0u64;
                while let Some((k, v)) = map.next_entry::<String, TextLen>()? {
                    if k == "text" || k == "content" {
                        sum = sum.saturating_add(v.0);
                    }
                }
                Ok(TextLen(sum))
            }
            fn visit_bool<E: serde::de::Error>(self, _: bool) -> Result<Self::Value, E> {
                Ok(TextLen(0))
            }
            fn visit_i64<E: serde::de::Error>(self, _: i64) -> Result<Self::Value, E> {
                Ok(TextLen(0))
            }
            fn visit_u64<E: serde::de::Error>(self, _: u64) -> Result<Self::Value, E> {
                Ok(TextLen(0))
            }
            fn visit_f64<E: serde::de::Error>(self, _: f64) -> Result<Self::Value, E> {
                Ok(TextLen(0))
            }
        }
        deserializer.deserialize_any(V)
    }
}

#[derive(Default)]
struct ToolAcc {
    calls: u64,
    total_output_chars: u64,
    max_output_chars: u64,
}

#[derive(Default)]
struct DailyAcc {
    totals: TokenTotals,
    cache_expiry_count: u64,
}

struct SessionAcc {
    agent: AgentKind,
    session_id: String,
    path: String,
    started_at: Option<DateTime<Utc>>,
    ended_at: Option<DateTime<Utc>>,
    model_turns: HashMap<String, u64>,
    totals: TokenTotals,
    cache_expiry_count: u64,
    recharged_tokens: u64,
    prev_ts: Option<DateTime<Utc>>,
    prev_total_in: u64,
    prev_cache_read: u64,
    first_cold_input: Option<u64>,
    first_any_input: Option<u64>,
}

impl SessionAcc {
    fn new(agent: AgentKind, session_id: String, path: String) -> Self {
        Self {
            agent,
            session_id,
            path,
            started_at: None,
            ended_at: None,
            model_turns: HashMap::new(),
            totals: TokenTotals::default(),
            cache_expiry_count: 0,
            recharged_tokens: 0,
            prev_ts: None,
            prev_total_in: 0,
            prev_cache_read: 0,
            first_cold_input: None,
            first_any_input: None,
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn record_turn(
        &mut self,
        ts: Option<DateTime<Utc>>,
        model: &str,
        uncached: u64,
        cache_read: u64,
        output: u64,
        cutoff: Option<DateTime<Utc>>,
        agg: &mut ProfileAggregator,
    ) {
        let in_window = match (cutoff, ts) {
            (Some(c), Some(t)) => t >= c,
            (Some(_), None) => false,
            (None, _) => true,
        };

        // Detect cache expiry even across turn boundaries using previous turn state
        let mut is_expiry = false;
        let mut idle_secs = 0i64;
        if let (Some(prev_t), Some(curr_t)) = (self.prev_ts, ts) {
            idle_secs = (curr_t - prev_t).num_seconds().max(0);
            if self.prev_total_in >= 4_000 {
                let full_drop = cache_read == 0
                    && uncached >= 5_000
                    && (idle_secs >= 300 || self.prev_cache_read > 0);
                let sharp_drop = self.prev_cache_read >= 10_000
                    && cache_read.saturating_mul(5) < self.prev_cache_read
                    && uncached >= 10_000
                    && idle_secs >= 300;
                if full_drop || sharp_drop {
                    is_expiry = true;
                }
            }
        }

        // Update previous turn trackers regardless of window so mid-session expiry is accurate
        if ts.is_some() {
            self.prev_ts = ts;
        }
        self.prev_total_in = uncached.saturating_add(cache_read);
        self.prev_cache_read = cache_read;

        if !in_window {
            return;
        }

        let total_in = uncached.saturating_add(cache_read);
        if total_in > 0 {
            if cache_read == 0 && !is_expiry && self.first_cold_input.is_none() {
                self.first_cold_input = Some(total_in);
            }
            if self.first_any_input.is_none() {
                self.first_any_input = Some(total_in);
            }
        }

        if let Some(t) = ts {
            self.started_at = Some(self.started_at.map_or(t, |s| s.min(t)));
            self.ended_at = Some(self.ended_at.map_or(t, |e| e.max(t)));
        }

        let model_name = if model.is_empty() { "unknown" } else { model };
        *self.model_turns.entry(model_name.to_string()).or_default() += 1;
        self.totals.add_turn(uncached, cache_read, output);

        agg.totals.add_turn(uncached, cache_read, output);
        agg.by_agent
            .entry(self.agent)
            .or_default()
            .add_turn(uncached, cache_read, output);
        agg.by_model
            .entry((self.agent, model_name.to_string()))
            .or_default()
            .add_turn(uncached, cache_read, output);

        if let Some(t) = ts {
            let day_key = t.format("%Y-%m-%d").to_string();
            let d = agg.by_day.entry(day_key).or_default();
            d.totals.add_turn(uncached, cache_read, output);
            if is_expiry {
                d.cache_expiry_count += 1;
            }
        }

        if is_expiry {
            self.cache_expiry_count += 1;
            self.recharged_tokens = self.recharged_tokens.saturating_add(uncached);
            agg.total_recharged_tokens = agg.total_recharged_tokens.saturating_add(uncached);
            if let Some(t) = ts {
                agg.cache_expiries.push(CacheExpiryEvent {
                    agent: self.agent,
                    session_id: self.session_id.clone(),
                    model: model_name.to_string(),
                    timestamp: t,
                    idle_seconds: idle_secs,
                    recharged_tokens: uncached,
                });
            }
        }
    }

    fn into_summary(self) -> SessionSummary {
        let primary_model = self
            .model_turns
            .into_iter()
            .max_by_key(|(_, c)| *c)
            .map(|(m, _)| m)
            .unwrap_or_else(|| "unknown".to_string());
        let cache_hit_rate = self.totals.cache_hit_rate();
        SessionSummary {
            agent: self.agent,
            session_id: self.session_id,
            path: self.path,
            started_at: self.started_at,
            ended_at: self.ended_at,
            primary_model,
            totals: self.totals,
            cache_hit_rate,
            cache_expiry_count: self.cache_expiry_count,
            recharged_tokens: self.recharged_tokens,
            first_turn_input_tokens: self.first_cold_input.or(self.first_any_input),
        }
    }
}

#[derive(Default)]
struct ProfileAggregator {
    totals: TokenTotals,
    by_agent: BTreeMap<AgentKind, TokenTotals>,
    by_model: BTreeMap<(AgentKind, String), TokenTotals>,
    by_day: BTreeMap<String, DailyAcc>,
    by_tool: HashMap<String, ToolAcc>,
    cache_expiries: Vec<CacheExpiryEvent>,
    total_recharged_tokens: u64,
    used_skills: BTreeSet<String>,
    parse_warnings: u64,
}

impl ProfileAggregator {
    fn record_tool_call(&mut self, tool_name: &str) {
        if tool_name.is_empty() {
            return;
        }
        self.by_tool.entry(tool_name.to_string()).or_default().calls += 1;
    }

    fn record_tool_output(&mut self, tool_name: &str, chars: u64) {
        if tool_name.is_empty() {
            return;
        }
        let acc = self.by_tool.entry(tool_name.to_string()).or_default();
        acc.total_output_chars = acc.total_output_chars.saturating_add(chars);
        if chars > acc.max_output_chars {
            acc.max_output_chars = chars;
        }
    }
}

/// Progress snapshot emitted periodically during session log profiling.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProfileProgress {
    pub scanned: usize,
    pub total: usize,
}

pub fn run_profile(config: &ScanConfig) -> ProfileReport {
    run_profile_at(config, Utc::now())
}

fn scan_sessions<F>(
    config: &ScanConfig,
    cutoff: Option<DateTime<Utc>>,
    first_turn_only: bool,
    mut on_progress: F,
) -> (ProfileAggregator, Vec<SessionSummary>, usize)
where
    F: FnMut(ProfileProgress),
{
    let mtime_cutoff = cutoff.map(|c| {
        let secs = (c - Duration::days(2)).timestamp().max(0) as u64;
        SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(secs)
    });

    let mut agg = ProfileAggregator::default();
    let mut sessions = Vec::new();
    let mut seen_ids = HashSet::new();

    enum CandidateKind {
        Antigravity,
        Codex,
        Claude,
    }
    let mut candidates: Vec<(CandidateKind, String, PathBuf)> = Vec::new();

    for (session_id, path) in discover_antigravity_transcripts(config) {
        if !seen_ids.insert(format!("agy:{session_id}")) || is_file_older_than(&path, mtime_cutoff) {
            continue;
        }
        candidates.push((CandidateKind::Antigravity, session_id, path));
    }
    for (session_id, path) in discover_codex_sessions(config) {
        if !seen_ids.insert(format!("codex:{session_id}")) || is_file_older_than(&path, mtime_cutoff)
        {
            continue;
        }
        candidates.push((CandidateKind::Codex, session_id, path));
    }
    for (session_id, path) in discover_claude_sessions(config) {
        if !seen_ids.insert(format!("claude:{session_id}"))
            || is_file_older_than(&path, mtime_cutoff)
        {
            continue;
        }
        candidates.push((CandidateKind::Claude, session_id, path));
    }

    let total = candidates.len();
    on_progress(ProfileProgress { scanned: 0, total });

    let mut sessions_scanned = 0usize;
    for (kind, session_id, path) in candidates {
        sessions_scanned += 1;
        let summary = match kind {
            CandidateKind::Antigravity => parse_antigravity_session(
                &session_id,
                &path,
                config,
                cutoff,
                first_turn_only,
                &mut agg,
            ),
            CandidateKind::Codex => {
                parse_codex_session(&session_id, &path, config, cutoff, first_turn_only, &mut agg)
            }
            CandidateKind::Claude => parse_claude_session(
                &session_id,
                &path,
                config,
                cutoff,
                first_turn_only,
                &mut agg,
            ),
        };
        if let Some(s) = summary {
            sessions.push(s);
        }
        if sessions_scanned == total || sessions_scanned.is_multiple_of(8) {
            on_progress(ProfileProgress {
                scanned: sessions_scanned,
                total,
            });
        }
    }

    (agg, sessions, sessions_scanned)
}

/// Collects `(started_at, first_turn_input_tokens)` across all available local sessions
/// for timestamp-boundary Before/After snapshot comparison.
pub fn collect_session_first_turns(config: &ScanConfig) -> Vec<(DateTime<Utc>, u64)> {
    let (_, sessions, _) = scan_sessions(config, None, true, |_| {});
    sessions
        .into_iter()
        .filter_map(|s| Some((s.started_at?, s.first_turn_input_tokens?)))
        .collect()
}

pub fn run_profile_at(config: &ScanConfig, now: DateTime<Utc>) -> ProfileReport {
    run_profile_with_progress(config, now, |_| {})
}

pub fn run_profile_with_progress<F>(
    config: &ScanConfig,
    now: DateTime<Utc>,
    on_progress: F,
) -> ProfileReport
where
    F: FnMut(ProfileProgress),
{
    let start = Instant::now();
    let cutoff = if config.days > 0 {
        Some(now - Duration::days(i64::from(config.days)))
    } else {
        None
    };

    let (mut agg, mut sessions, sessions_scanned) =
        scan_sessions(config, cutoff, false, on_progress);
    let sessions_in_window = sessions.len();

    let mut all_first_turns: Vec<u64> = Vec::new();
    let mut agent_first_turns: BTreeMap<AgentKind, Vec<u64>> = BTreeMap::new();
    let mut model_first_turns: BTreeMap<(AgentKind, String), Vec<u64>> = BTreeMap::new();
    let mut day_first_turns: BTreeMap<String, Vec<u64>> = BTreeMap::new();

    for s in &sessions {
        if let Some(ft) = s.first_turn_input_tokens {
            all_first_turns.push(ft);
            agent_first_turns.entry(s.agent).or_default().push(ft);
            model_first_turns
                .entry((s.agent, s.primary_model.clone()))
                .or_default()
                .push(ft);
            if let Some(started) = s.started_at {
                let day_key = started.format("%Y-%m-%d").to_string();
                day_first_turns.entry(day_key).or_default().push(ft);
            }
        }
    }
    let first_turn_stats = FirstTurnStats::from_samples(&all_first_turns);

    let mut by_agent: Vec<ModelStats> = agg
        .by_agent
        .into_iter()
        .map(|(agent, totals)| {
            let ft = agent_first_turns
                .get(&agent)
                .map(|v| FirstTurnStats::from_samples(v))
                .unwrap_or_default();
            ModelStats {
                agent,
                model: agent.display_name().to_string(),
                cache_hit_rate: totals.cache_hit_rate(),
                totals,
                first_turn_stats: ft,
            }
        })
        .collect();
    by_agent.sort_by_key(|a| std::cmp::Reverse(a.totals.uncached_input));

    let mut by_model: Vec<ModelStats> = agg
        .by_model
        .into_iter()
        .map(|((agent, model), totals)| {
            let ft = model_first_turns
                .get(&(agent, model.clone()))
                .map(|v| FirstTurnStats::from_samples(v))
                .unwrap_or_default();
            ModelStats {
                agent,
                model,
                cache_hit_rate: totals.cache_hit_rate(),
                totals,
                first_turn_stats: ft,
            }
        })
        .collect();
    by_model.sort_by_key(|m| std::cmp::Reverse(m.totals.uncached_input));

    let by_day: Vec<DailyStats> = agg
        .by_day
        .into_iter()
        .map(|(date, acc)| {
            let ft = day_first_turns
                .get(&date)
                .map(|v| FirstTurnStats::from_samples(v))
                .unwrap_or_default();
            DailyStats {
                date,
                cache_hit_rate: acc.totals.cache_hit_rate(),
                totals: acc.totals,
                cache_expiry_count: acc.cache_expiry_count,
                first_turn_stats: ft,
            }
        })
        .collect();

    let mut by_tool: Vec<ToolStats> = agg
        .by_tool
        .into_iter()
        .map(|(name, acc)| {
            let avg = acc.total_output_chars.checked_div(acc.calls).unwrap_or(0);
            ToolStats {
                name,
                calls: acc.calls,
                total_output_chars: acc.total_output_chars,
                max_output_chars: acc.max_output_chars,
                avg_output_chars: avg,
            }
        })
        .collect();
    by_tool.sort_by(|a, b| {
        b.total_output_chars
            .cmp(&a.total_output_chars)
            .then_with(|| b.calls.cmp(&a.calls))
    });

    agg.cache_expiries
        .sort_by_key(|e| std::cmp::Reverse(e.recharged_tokens));

    // Recent sessions ranked by started_at descending
    let mut recent_sessions = sessions.clone();
    recent_sessions.sort_by(|a, b| {
        b.started_at
            .cmp(&a.started_at)
            .then_with(|| b.ended_at.cmp(&a.ended_at))
            .then_with(|| a.session_id.cmp(&b.session_id))
    });
    recent_sessions.truncate(20);

    // Worst sessions ranked by uncached input + recharged tokens
    sessions.sort_by(|a, b| {
        b.totals
            .uncached_input
            .cmp(&a.totals.uncached_input)
            .then_with(|| b.recharged_tokens.cmp(&a.recharged_tokens))
    });
    sessions.truncate(20);

    let cache_hit_rate = agg.totals.cache_hit_rate();
    let elapsed_ms = start.elapsed().as_millis() as u64;

    ProfileReport {
        days: config.days,
        sessions_scanned,
        sessions_in_window,
        totals: agg.totals,
        cache_hit_rate,
        first_turn_stats,
        by_agent,
        by_model,
        by_day,
        by_tool,
        cache_expiries: agg.cache_expiries,
        total_recharged_tokens: agg.total_recharged_tokens,
        worst_sessions: sessions,
        recent_sessions,
        used_skills: agg.used_skills,
        parse_warnings: agg.parse_warnings,
        elapsed_ms,
    }
}

fn is_file_older_than(path: &Path, cutoff: Option<SystemTime>) -> bool {
    let Some(c) = cutoff else {
        return false;
    };
    let Ok(meta) = fs::metadata(path) else {
        return false;
    };
    let Ok(mtime) = meta.modified() else {
        return false;
    };
    mtime < c
}

fn discover_antigravity_transcripts(config: &ScanConfig) -> Vec<(String, PathBuf)> {
    let mut out = Vec::new();
    let mut brain_dirs = Vec::new();
    if let Some(g) = &config.gemini_dir {
        let brain = g.join("antigravity").join("brain");
        if brain.is_dir() {
            brain_dirs.push(brain);
        }
    }
    if let Some(o) = &config.orca_sessions_dir
        && o.is_dir()
        && let Ok(entries) = fs::read_dir(o)
    {
        for entry in entries.flatten() {
            let brain = entry.path().join("brain");
            if brain.is_dir() {
                brain_dirs.push(brain);
            }
        }
    }

    for brain in brain_dirs {
        if let Ok(convs) = fs::read_dir(&brain) {
            for conv in convs.flatten() {
                let p = conv
                    .path()
                    .join(".system_generated")
                    .join("logs")
                    .join("transcript.jsonl");
                if p.is_file() {
                    let session_id = conv.file_name().to_string_lossy().to_string();
                    out.push((session_id, p));
                }
            }
        }
    }
    out
}

fn discover_codex_sessions(config: &ScanConfig) -> Vec<(String, PathBuf)> {
    let mut out = Vec::new();
    let Some(c) = &config.codex_dir else {
        return out;
    };
    let sessions_dir = c.join("sessions");
    if !sessions_dir.is_dir() {
        return out;
    }
    for entry in WalkDir::new(&sessions_dir).max_depth(6).into_iter().flatten() {
        let p = entry.path();
        if p.is_file() && p.extension().and_then(|e| e.to_str()) == Some("jsonl") {
            let id = p
                .file_stem()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_else(|| "codex-session".to_string());
            out.push((id, p.to_path_buf()));
        }
    }
    out
}

fn discover_claude_sessions(config: &ScanConfig) -> Vec<(String, PathBuf)> {
    let mut out = Vec::new();
    let Some(c) = &config.claude_dir else {
        return out;
    };
    let projects_dir = c.join("projects");
    if !projects_dir.is_dir() {
        return out;
    }
    for entry in WalkDir::new(&projects_dir).max_depth(6).into_iter().flatten() {
        let p = entry.path();
        if p.is_file() && p.extension().and_then(|e| e.to_str()) == Some("jsonl") {
            let id = p
                .file_stem()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_else(|| "claude-session".to_string());
            out.push((id, p.to_path_buf()));
        }
    }
    out
}

fn parse_antigravity_session(
    session_id: &str,
    path: &Path,
    config: &ScanConfig,
    cutoff: Option<DateTime<Utc>>,
    first_turn_only: bool,
    agg: &mut ProfileAggregator,
) -> Option<SessionSummary> {
    let file = File::open(path).ok()?;
    let mut reader = BufReader::with_capacity(128 * 1024, file);
    let mut session = SessionAcc::new(
        AgentKind::Antigravity,
        session_id.to_string(),
        redact_path(path, config.home_dir.as_deref(), config.redact),
    );
    let mut pending_tools: VecDeque<String> = VecDeque::new();
    let mut in_window_session = false;
    let mut line = String::with_capacity(4096);

    loop {
        line.clear();
        match reader.read_line(&mut line) {
            Ok(0) => break,
            Ok(_) => {}
            Err(_) => {
                agg.parse_warnings += 1;
                continue;
            }
        }
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if !trimmed.starts_with('{') || !trimmed.ends_with('}') {
            agg.parse_warnings += 1;
            continue;
        }
        let is_planner = trimmed.contains("\"PLANNER_RESPONSE\"");
        let is_generic = !first_turn_only
            && !is_planner
            && in_window_session
            && !pending_tools.is_empty()
            && trimmed.contains("\"GENERIC\"");
        if !is_planner && !is_generic {
            continue;
        }

        let parsed: AgyLine<'_> = match serde_json::from_str(trimmed) {
            Ok(v) => v,
            Err(_) => {
                agg.parse_warnings += 1;
                continue;
            }
        };

        if parsed.typ == "PLANNER_RESPONSE" {
            let ts = parsed.created_at.and_then(parse_rfc3339);
            let uncached = parsed.input_tokens.unwrap_or(0);
            let cache_read = parsed.cache_read_tokens.unwrap_or(0);
            let output = parsed.output_tokens.unwrap_or(0);
            let model = parsed.model.unwrap_or("unknown");

            let before_turns = session.totals.turns;
            session.record_turn(ts, model, uncached, cache_read, output, cutoff, agg);
            let turn_counted = session.totals.turns > before_turns;
            if turn_counted {
                in_window_session = true;
            }
            if first_turn_only {
                if session.started_at.is_some() && session.first_cold_input.is_some() {
                    break;
                }
                continue;
            }

            pending_tools.clear();
            if let Some(calls) = parsed.tool_calls {
                for call in calls {
                    let tname = call
                        .name
                        .as_deref()
                        .or(call.tool_name.as_deref())
                        .unwrap_or("");
                    if !tname.is_empty() {
                        if turn_counted {
                            agg.record_tool_call(tname);
                        }
                        pending_tools.push_back(tname.to_string());
                    }
                    if turn_counted
                        && let Some(args) = &call.args
                    {
                        extract_skill_usage_from_value(args, &mut agg.used_skills);
                    }
                }
            }
        } else if parsed.typ == "GENERIC"
            && in_window_session
            && let Some(tool_name) = pending_tools.pop_front()
        {
            let len = parsed.content.map_or(0, |t| t.0);
            if len > 0 {
                agg.record_tool_output(&tool_name, len);
            }
        }
    }

    if session.totals.turns > 0 {
        Some(session.into_summary())
    } else {
        None
    }
}

fn parse_codex_session(
    session_id: &str,
    path: &Path,
    config: &ScanConfig,
    cutoff: Option<DateTime<Utc>>,
    first_turn_only: bool,
    agg: &mut ProfileAggregator,
) -> Option<SessionSummary> {
    let file = File::open(path).ok()?;
    let mut reader = BufReader::with_capacity(128 * 1024, file);
    let mut session = SessionAcc::new(
        AgentKind::Codex,
        session_id.to_string(),
        redact_path(path, config.home_dir.as_deref(), config.redact),
    );

    let mut current_model = String::from("codex");
    let mut last_total_tokens: Option<u64> = None;
    let mut call_map: HashMap<String, String> = HashMap::new();
    let mut line = String::with_capacity(4096);

    loop {
        line.clear();
        match reader.read_line(&mut line) {
            Ok(0) => break,
            Ok(_) => {}
            Err(_) => {
                agg.parse_warnings += 1;
                continue;
            }
        }
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if !trimmed.starts_with('{') || !trimmed.ends_with('}') {
            agg.parse_warnings += 1;
            continue;
        }
        if first_turn_only {
            if !trimmed.contains("\"token_count\"") {
                continue;
            }
        } else if !trimmed.contains("\"token_count\"")
            && !trimmed.contains("\"thread_settings_applied\"")
            && !trimmed.contains("\"turn_context\"")
            && !trimmed.contains("_tool_call")
            && !trimmed.contains("function_call")
        {
            continue;
        }
        let val: Value = match serde_json::from_str(trimmed) {
            Ok(v) => v,
            Err(_) => {
                agg.parse_warnings += 1;
                continue;
            }
        };

        let ts = val
            .get("timestamp")
            .and_then(Value::as_str)
            .and_then(parse_rfc3339);
        let in_window = match (cutoff, ts) {
            (Some(c), Some(t)) => t >= c,
            (Some(_), None) => false,
            (None, _) => true,
        };

        let typ = val.get("type").and_then(Value::as_str).unwrap_or("");
        let payload = val.get("payload");

        if typ == "turn_context" {
            if let Some(m) = payload.and_then(|p| p.get("model")).and_then(Value::as_str) {
                current_model = m.to_string();
            }
        } else if typ == "event_msg" {
            let ptype = payload
                .and_then(|p| p.get("type"))
                .and_then(Value::as_str)
                .unwrap_or("");
            if ptype == "thread_settings_applied" {
                if let Some(m) = payload
                    .and_then(|p| p.get("thread_settings"))
                    .and_then(|s| s.get("model"))
                    .and_then(Value::as_str)
                {
                    current_model = m.to_string();
                }
            } else if ptype == "token_count"
                && let Some(info) = payload.and_then(|p| p.get("info")) {
                    let total_so_far = info
                        .get("total_token_usage")
                        .and_then(|u| u.get("total_tokens"))
                        .and_then(Value::as_u64);
                    // Deduplicate repeated identical total_token_usage snapshots
                    if total_so_far.is_some() && total_so_far == last_total_tokens {
                        continue;
                    }
                    last_total_tokens = total_so_far;

                    if let Some(last) = info.get("last_token_usage") {
                        let raw_in = last
                            .get("input_tokens")
                            .and_then(Value::as_u64)
                            .unwrap_or(0);
                        let cached = last
                            .get("cached_input_tokens")
                            .and_then(Value::as_u64)
                            .unwrap_or(0);
                        let output = last
                            .get("output_tokens")
                            .and_then(Value::as_u64)
                            .unwrap_or(0);
                        // In OpenAI/Codex format, input_tokens includes cached_input_tokens
                        let uncached = raw_in.saturating_sub(cached);
                        if raw_in > 0 || output > 0 {
                            session.record_turn(
                                ts,
                                &current_model,
                                uncached,
                                cached,
                                output,
                                cutoff,
                                agg,
                            );
                            if first_turn_only
                                && session.started_at.is_some()
                                && session.first_cold_input.is_some()
                            {
                                break;
                            }
                        }
                    }
                }
        } else if typ == "response_item" {
            let ptype = payload
                .and_then(|p| p.get("type"))
                .and_then(Value::as_str)
                .unwrap_or("");
            if ptype == "custom_tool_call" || ptype == "function_call" {
                let name = payload
                    .and_then(|p| p.get("name"))
                    .and_then(Value::as_str)
                    .unwrap_or("");
                let call_id = payload
                    .and_then(|p| p.get("call_id"))
                    .and_then(Value::as_str)
                    .unwrap_or("");
                if !name.is_empty() {
                    if in_window {
                        agg.record_tool_call(name);
                    }
                    if !call_id.is_empty() {
                        call_map.insert(call_id.to_string(), name.to_string());
                    }
                }
                if in_window
                    && let Some(p) = payload {
                        extract_skill_usage_from_value(p, &mut agg.used_skills);
                    }
            } else if (ptype == "custom_tool_call_output" || ptype == "function_call_output")
                && in_window
            {
                let call_id = payload
                    .and_then(|p| p.get("call_id"))
                    .and_then(Value::as_str)
                    .unwrap_or("");
                let tool_name = call_map
                    .get(call_id)
                    .map(String::as_str)
                    .unwrap_or("unknown");
                let len = payload
                    .and_then(|p| p.get("output"))
                    .map(json_text_len)
                    .unwrap_or(0);
                if len > 0 {
                    agg.record_tool_output(tool_name, len);
                }
            }
        }
    }

    if session.totals.turns > 0 {
        Some(session.into_summary())
    } else {
        None
    }
}

fn parse_claude_session(
    session_id: &str,
    path: &Path,
    config: &ScanConfig,
    cutoff: Option<DateTime<Utc>>,
    first_turn_only: bool,
    agg: &mut ProfileAggregator,
) -> Option<SessionSummary> {
    let file = File::open(path).ok()?;
    let reader = BufReader::with_capacity(64 * 1024, file);
    let mut session = SessionAcc::new(
        AgentKind::ClaudeCode,
        session_id.to_string(),
        redact_path(path, config.home_dir.as_deref(), config.redact),
    );
    let mut call_map: HashMap<String, String> = HashMap::new();

    for line_res in reader.lines() {
        let Ok(line) = line_res else {
            agg.parse_warnings += 1;
            continue;
        };
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let val: Value = match serde_json::from_str(trimmed) {
            Ok(v) => v,
            Err(_) => {
                agg.parse_warnings += 1;
                continue;
            }
        };

        let ts = val
            .get("timestamp")
            .and_then(Value::as_str)
            .and_then(parse_rfc3339);
        let in_window = match (cutoff, ts) {
            (Some(c), Some(t)) => t >= c,
            (Some(_), None) => false,
            (None, _) => true,
        };
        let typ = val.get("type").and_then(Value::as_str).unwrap_or("");

        if typ == "assistant" {
            let msg = val.get("message");
            let model = msg
                .and_then(|m| m.get("model"))
                .and_then(Value::as_str)
                .unwrap_or("claude");
            if let Some(usage) = msg.and_then(|m| m.get("usage")) {
                let raw_in = usage
                    .get("input_tokens")
                    .and_then(Value::as_u64)
                    .unwrap_or(0);
                let cache_create = usage
                    .get("cache_creation_input_tokens")
                    .and_then(Value::as_u64)
                    .unwrap_or(0);
                let cache_read = usage
                    .get("cache_read_input_tokens")
                    .and_then(Value::as_u64)
                    .unwrap_or(0);
                let output = usage
                    .get("output_tokens")
                    .and_then(Value::as_u64)
                    .unwrap_or(0);
                let uncached = raw_in.saturating_add(cache_create);
                if uncached > 0 || cache_read > 0 || output > 0 {
                    session.record_turn(ts, model, uncached, cache_read, output, cutoff, agg);
                    if first_turn_only
                        && session.started_at.is_some()
                        && session.first_cold_input.is_some()
                    {
                        break;
                    }
                }
            }
            if first_turn_only {
                continue;
            }
            if let Some(blocks) = msg
                .and_then(|m| m.get("content"))
                .and_then(Value::as_array)
            {
                for b in blocks {
                    if b.get("type").and_then(Value::as_str) == Some("tool_use") {
                        let name = b.get("name").and_then(Value::as_str).unwrap_or("");
                        let id = b.get("id").and_then(Value::as_str).unwrap_or("");
                        if !name.is_empty() {
                            if in_window {
                                agg.record_tool_call(name);
                            }
                            if !id.is_empty() {
                                call_map.insert(id.to_string(), name.to_string());
                            }
                        }
                        if in_window
                            && let Some(inp) = b.get("input") {
                                extract_skill_usage_from_value(inp, &mut agg.used_skills);
                            }
                    }
                }
            }
        } else if typ == "user" && in_window
            && let Some(blocks) = val
                .get("message")
                .and_then(|m| m.get("content"))
                .and_then(Value::as_array)
            {
                for b in blocks {
                    if b.get("type").and_then(Value::as_str) == Some("tool_result") {
                        let id = b
                            .get("tool_use_id")
                            .and_then(Value::as_str)
                            .unwrap_or("");
                        let tool_name = call_map.get(id).map(String::as_str).unwrap_or("unknown");
                        let len = b.get("content").map(json_text_len).unwrap_or(0);
                        if len > 0 {
                            agg.record_tool_output(tool_name, len);
                        }
                    }
                }
            }
    }

    if session.totals.turns > 0 {
        Some(session.into_summary())
    } else {
        None
    }
}

fn parse_rfc3339(s: &str) -> Option<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(s)
        .ok()
        .map(|dt| dt.with_timezone(&Utc))
}

fn json_text_len(v: &Value) -> u64 {
    match v {
        Value::String(s) => s.len() as u64,
        Value::Array(arr) => arr.iter().map(json_text_len).sum(),
        Value::Object(map) => {
            if let Some(t) = map.get("text").and_then(Value::as_str) {
                t.len() as u64
            } else if let Some(c) = map.get("content") {
                json_text_len(c)
            } else {
                v.to_string().len() as u64
            }
        }
        _ => 0,
    }
}

/// Scans tool arguments for references to `.../skills/<skill-name>/SKILL.md` to track actually used skills.
fn extract_skill_usage_from_value(v: &Value, used: &mut BTreeSet<String>) {
    match v {
        Value::String(s) => {
            if s.contains("SKILL.md") || s.contains("skill.md") {
                let norm = s.replace('\\', "/");
                for seg in norm.split_whitespace() {
                    let clean = seg.trim_matches(['"', '\'', '(', ')', ',', ';']);
                    if clean.to_ascii_lowercase().ends_with("skill.md") {
                        let parts: Vec<&str> = clean.split('/').collect();
                        if parts.len() >= 2 {
                            let skill_dir = parts[parts.len() - 2];
                            if !skill_dir.is_empty() && skill_dir != "skills" {
                                used.insert(skill_dir.to_ascii_lowercase());
                            }
                        }
                    }
                }
            }
        }
        Value::Array(arr) => {
            for item in arr {
                extract_skill_usage_from_value(item, used);
            }
        }
        Value::Object(map) => {
            for val in map.values() {
                extract_skill_usage_from_value(val, used);
            }
        }
        _ => {}
    }
}

/// Maps saved snapshots onto displayed daily chart date buckets (`YYYY-MM-DD`).
/// Exact date matches attach directly; snapshots taken between displayed dates attach to
/// the first displayed date on or after the snapshot date (when within the chart range).
pub fn map_snapshot_markers(
    chart_dates: &[String],
    snapshots: &[(String, DateTime<Utc>)],
) -> BTreeMap<String, Vec<String>> {
    let mut map: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let (Some(first_day), Some(last_day)) = (chart_dates.first(), chart_dates.last()) else {
        return map;
    };

    for (label, created_at) in snapshots {
        let snap_day = created_at.format("%Y-%m-%d").to_string();
        if snap_day.as_str() < first_day.as_str() || snap_day.as_str() > last_day.as_str() {
            continue;
        }
        if let Some(target_day) = chart_dates
            .iter()
            .find(|d| d.as_str() >= snap_day.as_str())
        {
            map.entry(target_day.clone()).or_default().push(label.clone());
        }
    }
    map
}

/// Computes ratio of measured first-turn tokens to estimated fixed-cost baseline (`measured / baseline`).
/// Returns `None` when baseline is zero.
pub fn baseline_ratio(measured_tokens: u64, baseline_tokens: u64) -> Option<f64> {
    if baseline_tokens == 0 {
        None
    } else {
        Some(measured_tokens as f64 / baseline_tokens as f64)
    }
}
