use crate::core::models::{
    AuditReport, CostCategory, Lang, Prescription, ProfileReport, Severity,
};
use std::collections::BTreeMap;

pub fn generate_prescriptions(
    audit: &AuditReport,
    profile: &ProfileReport,
    lang: Lang,
) -> Vec<Prescription> {
    let mut list = Vec::new();
    let observed_turns = profile.totals.turns.max(1);

    // 1. Heavy Rules (> 800 est. tokens per turn)
    for item in audit
        .items
        .iter()
        .filter(|i| i.enabled && i.category == CostCategory::Rule && i.estimated_tokens >= 800)
        .take(3)
    {
        let impact = item.estimated_tokens.saturating_mul(observed_turns);
        let severity = if item.estimated_tokens >= 2_500 {
            Severity::High
        } else {
            Severity::Medium
        };
        let (title, detail, action) = match lang {
            Lang::Ja => (
                format!("重い常駐ルール: {} ({})", item.name, item.agent),
                format!(
                    "毎ターン約 {} tok ({} 文字) を常時消費（直近 {} ターン換算で最大 {} tok）。パス: {}",
                    fmt_num(item.estimated_tokens),
                    fmt_num(item.chars),
                    fmt_num(profile.totals.turns),
                    fmt_num(impact),
                    item.path
                ),
                "常時不要な手順をオンデマンドの Skill に分離し、ルール本文を 30〜50% 圧縮してください。".to_string(),
            ),
            Lang::En => (
                format!("Heavy always-on rule: {} ({})", item.name, item.agent),
                format!(
                    "Consumes ~{} tok ({} chars) every turn (up to {} tok across {} observed turns). Path: {}",
                    fmt_num(item.estimated_tokens),
                    fmt_num(item.chars),
                    fmt_num(impact),
                    fmt_num(profile.totals.turns),
                    item.path
                ),
                "Move conditional instructions into on-demand Skills and trim the rule text by 30-50%.".to_string(),
            ),
        };
        list.push(Prescription {
            id: format!("heavy-rule-{}", sanitize_id(&item.name)),
            severity,
            category: "rules".to_string(),
            title,
            detail,
            estimated_impact_tokens: impact,
            action,
            target_path: Some(item.path.clone()),
            suggested_preset: None,
            filter_query: Some(item.name.clone()),
            cli_command: Some("mierutok audit --category rule".to_string()),
        });
    }

    // 2. Heavy Eager MCP Schemas (> 1,000 est. tokens per turn)
    for item in audit
        .items
        .iter()
        .filter(|i| i.enabled && i.category == CostCategory::Mcp && i.estimated_tokens >= 1_000)
        .take(3)
    {
        let impact = item.estimated_tokens.saturating_mul(observed_turns);
        let severity = if item.estimated_tokens >= 3_000 {
            Severity::High
        } else {
            Severity::Medium
        };
        let mode_str = item.mcp_mode.map_or("eager", |m| m.label());
        let (title, detail, action) = match lang {
            Lang::Ja => (
                format!("常駐 Eager MCP スキーマ: {} ({}, {})", item.name, item.agent, mode_str),
                format!(
                    "毎ターン約 {} tok ({} 文字) を確定消費（直近 {} ターン換算で最大 {} tok）。",
                    fmt_num(item.estimated_tokens),
                    fmt_num(item.chars),
                    fmt_num(profile.totals.turns),
                    fmt_num(impact)
                ),
                "常用しない MCP ツールは eager 設定を外して Lazy 化するか、minimal プリセットの Dry-Run で削減効果を確認してください。".to_string(),
            ),
            Lang::En => (
                format!("Always-on Eager MCP schema: {} ({}, {})", item.name, item.agent, mode_str),
                format!(
                    "Consumes ~{} tok ({} chars) every turn (up to {} tok across {} observed turns).",
                    fmt_num(item.estimated_tokens),
                    fmt_num(item.chars),
                    fmt_num(impact),
                    fmt_num(profile.totals.turns)
                ),
                "Switch non-essential MCP tools to lazy mode or preview the 'minimal' preset Dry-Run.".to_string(),
            ),
        };
        list.push(Prescription {
            id: format!("heavy-mcp-{}", sanitize_id(&item.name)),
            severity,
            category: "mcp".to_string(),
            title,
            detail,
            estimated_impact_tokens: impact,
            action,
            target_path: Some(item.path.clone()),
            suggested_preset: Some("minimal".to_string()),
            filter_query: Some(item.name.clone()),
            cli_command: Some("mierutok preset apply minimal --dry-run".to_string()),
        });
    }

    // 2.5. Duplicate Skills (registered in multiple sources for the same agent)
    if !audit.duplicate_skills.is_empty() {
        let total_wasted: u64 = audit.duplicate_skills.iter().map(|d| d.wasted_tokens).sum();
        let impact = total_wasted.saturating_mul(observed_turns);
        let severity = if total_wasted >= 300 || audit.duplicate_skills.len() >= 3 {
            Severity::High
        } else {
            Severity::Medium
        };
        let sample_names: Vec<String> = audit
            .duplicate_skills
            .iter()
            .take(4)
            .map(|d| {
                let sources: Vec<&str> = d.entries.iter().map(|e| e.group.as_str()).collect();
                format!("{} ({})", d.name, sources.join(" + "))
            })
            .collect();
        let (title, detail, action) = match lang {
            Lang::Ja => (
                format!(
                    "重複スキル検出: {} 件 (無駄消費 -{} tok/ターン見込)",
                    audit.duplicate_skills.len(),
                    fmt_num(total_wasted)
                ),
                format!(
                    "同一スキル名が複数ソースに二重登録されています（期間換算 {} tok）。対象: {}",
                    fmt_num(impact),
                    sample_names.join(", ")
                ),
                "片方のソース（例: config/skills 側または重複プラグイン側）を整理し単一登録にしてください。".to_string(),
            ),
            Lang::En => (
                format!(
                    "Duplicate skills detected: {} skills (save ~{} tok/turn)",
                    audit.duplicate_skills.len(),
                    fmt_num(total_wasted)
                ),
                format!(
                    "Same skill name is registered from multiple sources (~{} tok across observed turns). Targets: {}",
                    fmt_num(impact),
                    sample_names.join(", ")
                ),
                "Keep a single registration per skill by archiving or disabling duplicate copies.".to_string(),
            ),
        };
        let first_dup_path = audit
            .duplicate_skills
            .first()
            .and_then(|d| d.entries.first())
            .map(|e| e.path.clone());
        list.push(Prescription {
            id: "duplicate-skills".to_string(),
            severity,
            category: "duplicate_skills".to_string(),
            title,
            detail,
            estimated_impact_tokens: impact,
            action,
            target_path: first_dup_path,
            suggested_preset: None,
            filter_query: None,
            cli_command: Some("mierutok audit --category skill".to_string()),
        });
    }

    // 2.6. Long Skill frontmatter descriptions (> 120 estimated tokens)
    if !audit.long_description_skills.is_empty() {
        let total_desc_tok: u64 = audit
            .long_description_skills
            .iter()
            .map(|s| s.description_tokens)
            .sum();
        let total_savable: u64 = audit
            .long_description_skills
            .iter()
            .map(|s| s.estimated_savable_tokens)
            .sum();
        let impact = total_savable.saturating_mul(observed_turns);
        let severity = if total_savable >= 500 || audit.long_description_skills.len() >= 5 {
            Severity::High
        } else {
            Severity::Medium
        };
        let top_targets: Vec<String> = audit
            .long_description_skills
            .iter()
            .take(4)
            .map(|s| format!("{} ({} tok: {})", s.name, fmt_num(s.description_tokens), s.path))
            .collect();
        let (title, detail, action) = match lang {
            Lang::Ja => (
                format!(
                    "長いスキル description: {} 件 (計 {} tok / 約70%・-{} tok/ターン削減可能)",
                    audit.long_description_skills.len(),
                    fmt_num(total_desc_tok),
                    fmt_num(total_savable)
                ),
                format!(
                    "SKILL.md の frontmatter description が 120 tok 超のスキルがあります（期間換算 {} tok 削減見込）。上位: {}",
                    fmt_num(impact),
                    top_targets.join(", ")
                ),
                "本文無変更のまま frontmatter の description を 1 行短縮するだけで約 70% 削減可能です。".to_string(),
            ),
            Lang::En => (
                format!(
                    "Long skill descriptions: {} skills ({} tok total / ~70% or -{} tok/turn savable)",
                    audit.long_description_skills.len(),
                    fmt_num(total_desc_tok),
                    fmt_num(total_savable)
                ),
                format!(
                    "Skills with frontmatter description > 120 tok (~{} tok savable across observed turns). Top: {}",
                    fmt_num(impact),
                    top_targets.join(", ")
                ),
                "Shorten frontmatter description to 1 concise line without editing the skill body to reduce by ~70%.".to_string(),
            ),
        };
        let first_long_path = audit
            .long_description_skills
            .first()
            .map(|s| s.path.clone());
        list.push(Prescription {
            id: "long-skill-descriptions".to_string(),
            severity,
            category: "long_skill_desc".to_string(),
            title,
            detail,
            estimated_impact_tokens: impact,
            action,
            target_path: first_long_path,
            suggested_preset: None,
            filter_query: None,
            cli_command: Some("mierutok audit --category skill".to_string()),
        });
    }

    // 3. Unused Skills / Plugins (grouped by plugin/source)
    if profile.totals.turns > 0 {
        let mut unused_by_group: BTreeMap<String, (usize, u64, Option<String>)> = BTreeMap::new();
        for item in audit
            .items
            .iter()
            .filter(|i| i.enabled && i.category == CostCategory::Skill)
        {
            let key_lower = item.name.to_ascii_lowercase();
            let dir_key = item
                .path
                .rsplit('/')
                .nth(1)
                .map(|s| s.to_ascii_lowercase())
                .unwrap_or_default();
            let is_used = profile.used_skills.contains(&key_lower)
                || (!dir_key.is_empty() && profile.used_skills.contains(&dir_key));
            if !is_used {
                let e = unused_by_group
                    .entry(item.group.clone())
                    .or_insert_with(|| (0, 0, None));
                e.0 += 1;
                e.1 += item.estimated_tokens;
                if e.2.is_none() {
                    e.2 = Some(item.path.clone());
                }
            }
        }

        let mut unused_vec: Vec<(String, usize, u64, Option<String>)> = unused_by_group
            .into_iter()
            .map(|(g, (cnt, tok, sample_path))| (g, cnt, tok, sample_path))
            .filter(|(_, cnt, tok, _)| *cnt >= 2 && *tok >= 200)
            .collect();
        unused_vec.sort_by_key(|item| std::cmp::Reverse(item.2));

        for (group, cnt, tok, sample_path) in unused_vec.into_iter().take(3) {
            let impact = tok.saturating_mul(observed_turns);
            let severity = if tok >= 1_500 {
                Severity::High
            } else {
                Severity::Medium
            };
            let is_plugin = group.starts_with("plugin:");
            let (title, detail, action) = match lang {
                Lang::Ja => (
                    format!("未使用スキル群: {} ({} 件 / -{} tok/ターン見込)", group, cnt, fmt_num(tok)),
                    format!(
                        "直近 {} 日間で一度も読み込まれていないスキルが {} 件あり、一覧注入だけで毎ターン約 {} tok（期間換算 {} tok）を消費しています。",
                        profile.days,
                        cnt,
                        fmt_num(tok),
                        fmt_num(impact)
                    ),
                    if is_plugin {
                        "不要なプラグインを無効化すると毎ターン固定費を削減できます。dev プリセットの Dry-Run で事前確認してください。".to_string()
                    } else {
                        "使わないスキルを別フォルダへ退避すると毎ターン固定費を削減できます。".to_string()
                    },
                ),
                Lang::En => (
                    format!("Unused skills group: {} ({} skills / save ~{} tok/turn)", group, cnt, fmt_num(tok)),
                    format!(
                        "{} skills had 0 invocations in the last {} days, adding ~{} tok/turn (~{} tok across observed turns).",
                        cnt,
                        profile.days,
                        fmt_num(tok),
                        fmt_num(impact)
                    ),
                    if is_plugin {
                        "Disable unused plugins to cut per-turn overhead; preview the 'dev' preset Dry-Run.".to_string()
                    } else {
                        "Archive inactive skills outside the active skills directory to reduce per-turn catalog size.".to_string()
                    },
                ),
            };
            list.push(Prescription {
                id: format!("unused-skills-{}", sanitize_id(&group)),
                severity,
                category: "unused_skills".to_string(),
                title,
                detail,
                estimated_impact_tokens: impact,
                action,
                target_path: sample_path,
                suggested_preset: if is_plugin {
                    Some("dev".to_string())
                } else {
                    None
                },
                filter_query: Some(group),
                cli_command: if is_plugin {
                    Some("mierutok preset apply dev --dry-run".to_string())
                } else {
                    Some("mierutok audit --category skill".to_string())
                },
            });
        }
    }

    // 4. Cache Expiry Hotspots
    if !profile.cache_expiries.is_empty() && profile.total_recharged_tokens >= 10_000 {
        let worst = &profile.cache_expiries[0];
        let severity = if profile.total_recharged_tokens >= 100_000 {
            Severity::High
        } else {
            Severity::Medium
        };
        let (title, detail, action) = match lang {
            Lang::Ja => (
                format!(
                    "キャッシュ失効による再課金: {} 件 (計 {} tok)",
                    profile.cache_expiries.len(),
                    fmt_num(profile.total_recharged_tokens)
                ),
                format!(
                    "アイドル後のキャッシュ失効で非キャッシュ入力が再発生しています。最大事例: {} ({}) で {} 秒放置後に {} tok 再課金。",
                    worst.model,
                    worst.agent,
                    worst.idle_seconds,
                    fmt_num(worst.recharged_tokens)
                ),
                "長い中断を挟む場合は既存セッションを引き継がず新規セッションに切り替えるか、作業をまとめて連続実行してください。".to_string(),
            ),
            Lang::En => (
                format!(
                    "Cache expiry re-billing: {} events ({} tok total)",
                    profile.cache_expiries.len(),
                    fmt_num(profile.total_recharged_tokens)
                ),
                format!(
                    "Idle gaps caused prompt cache eviction and full uncached re-ingestion. Worst: {} ({}) re-billed {} tok after {}s idle.",
                    worst.model,
                    worst.agent,
                    fmt_num(worst.recharged_tokens),
                    worst.idle_seconds
                ),
                "Start a fresh session after long idle breaks instead of resuming a bloated context, or batch turns within the cache TTL.".to_string(),
            ),
        };
        list.push(Prescription {
            id: "cache-expiry-hotspots".to_string(),
            severity,
            category: "cache".to_string(),
            title,
            detail,
            estimated_impact_tokens: profile.total_recharged_tokens,
            action,
            target_path: None,
            suggested_preset: None,
            filter_query: None,
            cli_command: Some("mierutok profile".to_string()),
        });
    }

    // 5. Bloated Tool Outputs
    if let Some(top_tool) = profile
        .by_tool
        .iter()
        .find(|t| t.total_output_chars >= 40_000 || t.avg_output_chars >= 4_000)
    {
        let est_tokens = top_tool.total_output_chars / 4;
        let severity = if est_tokens >= 100_000 {
            Severity::High
        } else {
            Severity::Low
        };
        let (title, detail, action) = match lang {
            Lang::Ja => (
                format!("ツール出力肥大: {} (計 {} 文字)", top_tool.name, fmt_num(top_tool.total_output_chars)),
                format!(
                    "呼び出し {} 回・平均 {} 文字・最大 {} 文字（推定約 {} tok 相当の履歴膨張）。",
                    fmt_num(top_tool.calls),
                    fmt_num(top_tool.avg_output_chars),
                    fmt_num(top_tool.max_output_chars),
                    fmt_num(est_tokens)
                ),
                "行範囲指定・head/tail・compact 出力・検索絞り込みを徹底し、長大な生出力をコンテキストに流さないようにしてください。".to_string(),
            ),
            Lang::En => (
                format!("Bloated tool output: {} ({} chars total)", top_tool.name, fmt_num(top_tool.total_output_chars)),
                format!(
                    "{} calls, avg {} chars, max {} chars (~{} est. tokens injected into conversation history).",
                    fmt_num(top_tool.calls),
                    fmt_num(top_tool.avg_output_chars),
                    fmt_num(top_tool.max_output_chars),
                    fmt_num(est_tokens)
                ),
                "Use line ranges, compact flags, head/tail, or targeted filters instead of dumping full tool output.".to_string(),
            ),
        };
        list.push(Prescription {
            id: format!("bloated-tool-{}", sanitize_id(&top_tool.name)),
            severity,
            category: "tools".to_string(),
            title,
            detail,
            estimated_impact_tokens: est_tokens,
            action,
            target_path: None,
            suggested_preset: None,
            filter_query: None,
            cli_command: Some("mierutok profile".to_string()),
        });
    }

    // Sort by severity (High < Medium < Low), then estimated impact descending
    list.sort_by(|a, b| {
        a.severity
            .cmp(&b.severity)
            .then_with(|| b.estimated_impact_tokens.cmp(&a.estimated_impact_tokens))
    });
    list
}

fn sanitize_id(s: &str) -> String {
    s.chars()
        .map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_lowercase() } else { '-' })
        .collect()
}

pub fn fmt_num(n: u64) -> String {
    let s = n.to_string();
    let bytes = s.as_bytes();
    let mut out = String::with_capacity(s.len() + s.len() / 3);
    for (i, &b) in bytes.iter().enumerate() {
        if i > 0 && (bytes.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(b as char);
    }
    out
}
