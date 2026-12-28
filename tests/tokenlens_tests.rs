use chrono::{TimeZone, Utc};
use std::fs;
use std::path::{Path, PathBuf};
use tempfile::TempDir;
use tokenlens::core::audit::run_audit;
use tokenlens::core::models::{AgentKind, CombinedReport, CostCategory, Lang};
use tokenlens::core::prescribe::generate_prescriptions;
use tokenlens::core::profile::run_profile_at;
use tokenlens::core::redact::{redact_path, redact_text};
use tokenlens::core::tokenizer::estimate_chars_and_tokens;
use tokenlens::core::ScanConfig;
use tokenlens::render::{html, json, terminal};

fn write_text(path: &Path, content: &str) {
    if let Some(p) = path.parent() {
        fs::create_dir_all(p).unwrap();
    }
    fs::write(path, content).unwrap();
}

#[test]
fn tokenizer_handles_ascii_and_japanese() {
    let (c1, t1) = estimate_chars_and_tokens("hello world 1234");
    assert_eq!(c1, 16);
    assert_eq!(t1, 4);

    let (c2, t2) = estimate_chars_and_tokens("トークン計測テスト");
    assert_eq!(c2, 9);
    assert!((6..=8).contains(&t2), "expected ~7 tokens, got {t2}");

    assert_eq!(estimate_chars_and_tokens(""), (0, 0));
}

#[test]
fn redaction_hides_usernames_and_preserves_when_disabled() {
    let home = PathBuf::from(r"C:\Users\alice");
    let target = PathBuf::from(r"C:\Users\alice\.gemini\GEMINI.md");

    let redacted = redact_path(&target, Some(&home), true);
    assert_eq!(redacted, "~/.gemini/GEMINI.md");
    assert!(!redacted.contains("alice"));

    let unredacted = redact_path(&target, Some(&home), false);
    assert_eq!(unredacted, "C:/Users/alice/.gemini/GEMINI.md");

    let other_unix = PathBuf::from("/home/bob/.codex/AGENTS.md");
    assert_eq!(
        redact_path(&other_unix, Some(&home), true),
        "/home/<user>/.codex/AGENTS.md"
    );

    let mac_text = redact_text("Error reading /Users/carol/.claude/CLAUDE.md", None, true);
    assert_eq!(mac_text, "Error reading /Users/<user>/.claude/CLAUDE.md");
}

#[test]
fn full_mock_audit_profile_cache_expiry_and_malformed_jsonl() {
    let tmp = TempDir::new().unwrap();
    let root = tmp.path();

    let gemini_dir = root.join(".gemini");
    let agents_dir = root.join(".agents");
    let orca_dir = root.join("orca").join("agy-sessions");
    let codex_dir = root.join(".codex");
    let claude_dir = root.join(".claude");

    // --- Antigravity mock configs ---
    write_text(
        &gemini_dir.join("GEMINI.md"),
        &"Rule line for testing fixed cost.\n".repeat(120),
    );
    write_text(
        &gemini_dir.join("config/config.json"),
        r#"{"plugins":{"enabled-plug":{"enabled":true},"disabled-plug":{"enabled":false}}}"#,
    );
    write_text(
        &gemini_dir.join("config/plugins/enabled-plug/skills/used-skill/SKILL.md"),
        "---\nname: used-skill\ndescription: A skill that gets invoked in logs.\n---\n# Body\nLong instructions...\n",
    );
    write_text(
        &gemini_dir.join("config/plugins/enabled-plug/skills/idle-skill-a/SKILL.md"),
        "---\nname: idle-skill-a\ndescription: Unused skill A with a moderately long description to test unused detection in prescriptions.\n---\nBody\n",
    );
    write_text(
        &gemini_dir.join("config/plugins/enabled-plug/skills/idle-skill-b/SKILL.md"),
        "---\nname: idle-skill-b\ndescription: Unused skill B with a moderately long description to test unused detection in prescriptions.\n---\nBody\n",
    );
    write_text(
        &gemini_dir.join("config/plugins/disabled-plug/rules/ignored.md"),
        "This disabled plugin rule should not count toward active fixed cost.",
    );
    write_text(
        &gemini_dir.join("antigravity/mcp/demo-mcp/tool_a.json"),
        &format!(r#"{{"name":"tool_a","description":"{}"}}"#, "x".repeat(7000)),
    );

    // --- Antigravity transcript.jsonl (with cache expiry + malformed line + skill usage) ---
    let agy_log = [
        r#"{"type":"USER_INPUT","created_at":"2026-12-20T10:00:00Z","content":"hi"}"#,
        r#"{"type":"PLANNER_RESPONSE","created_at":"2026-12-20T10:00:05Z","model":"gemini-helium-medium","input_tokens":20000,"cache_read_tokens":0,"output_tokens":500,"tool_calls":[{"name":"read_file","args":{"Path":"~/.gemini/config/plugins/enabled-plug/skills/used-skill/SKILL.md"}}]}"#,
        &format!(
            r#"{{"type":"GENERIC","created_at":"2026-12-20T10:00:06Z","source":"MODEL","content":"{}"}}"#,
            "A".repeat(12000)
        ),
        r#"{"type":"PLANNER_RESPONSE","created_at":"2026-12-20T10:00:20Z","model":"gemini-helium-medium","input_tokens":3000,"cache_read_tokens":20000,"output_tokens":400,"tool_calls":[]}"#,
        "{malformed json line that must not panic",
        // 15 minutes later -> cache expired (cache_read = 0, uncached = 24000)
        r#"{"type":"PLANNER_RESPONSE","created_at":"2026-12-20T10:15:30Z","model":"gemini-helium-medium","input_tokens":24000,"cache_read_tokens":0,"output_tokens":300,"tool_calls":[]}"#,
    ]
    .join("\n");
    write_text(
        &gemini_dir.join("antigravity/brain/sess-agy-1/.system_generated/logs/transcript.jsonl"),
        &agy_log,
    );

    // --- Codex mock configs & session JSONL ---
    write_text(&codex_dir.join("AGENTS.md"), "# Codex global rules\nKeep it concise.");
    write_text(
        &codex_dir.join("config.toml"),
        "[mcp_servers.fastsh]\ncommand = \"fastsh\"\nargs = [\"mcp\"]\n",
    );
    let codex_log = [
        r#"{"timestamp":"2026-12-21T08:00:00Z","type":"event_msg","payload":{"type":"thread_settings_applied","thread_settings":{"model":"gpt-6-luna"}}}"#,
        r#"{"timestamp":"2026-12-21T08:00:10Z","type":"event_msg","payload":{"type":"token_count","info":{"total_token_usage":{"total_tokens":15100},"last_token_usage":{"input_tokens":15000,"cached_input_tokens":10000,"output_tokens":100,"total_tokens":15100}}}}"#,
        // Duplicate snapshot (same total_tokens) must be ignored
        r#"{"timestamp":"2026-12-21T08:00:11Z","type":"event_msg","payload":{"type":"token_count","info":{"total_token_usage":{"total_tokens":15100},"last_token_usage":{"input_tokens":15000,"cached_input_tokens":10000,"output_tokens":100,"total_tokens":15100}}}}"#,
        r#"{"timestamp":"2026-12-21T08:00:12Z","type":"response_item","payload":{"type":"custom_tool_call","name":"exec","call_id":"call_1"}}"#,
        r#"{"timestamp":"2026-12-21T08:00:13Z","type":"response_item","payload":{"type":"custom_tool_call_output","call_id":"call_1","output":[{"type":"input_text","text":"hello codex output"}]}}"#,
    ]
    .join("\n");
    write_text(
        &codex_dir.join("sessions/2026/12/21/rollout-codex-1.jsonl"),
        &codex_log,
    );

    // --- Claude Code mock configs & session JSONL ---
    write_text(&claude_dir.join("CLAUDE.md"), "# Claude rules\nPrefer small diffs.");
    write_text(
        &claude_dir.join("settings.json"),
        r#"{"mcpServers":{"docs":{"command":"npx","args":["docs-mcp"]}}}"#,
    );
    let claude_log = [
        r#"{"timestamp":"2026-12-22T09:00:00Z","type":"assistant","message":{"model":"claude-sonnet-4","usage":{"input_tokens":1000,"cache_creation_input_tokens":4000,"cache_read_input_tokens":15000,"output_tokens":250},"content":[{"type":"tool_use","id":"tu_1","name":"Bash","input":{"command":"ls"}}]}}"#,
        r#"{"timestamp":"2026-12-22T09:00:02Z","type":"user","message":{"content":[{"type":"tool_result","tool_use_id":"tu_1","content":"file1.rs\nfile2.rs\n"}]}}"#,
        "not-json-at-all",
    ]
    .join("\n");
    write_text(
        &claude_dir.join("projects/demo-proj/sess-claude-1.jsonl"),
        &claude_log,
    );

    let cfg = ScanConfig {
        home_dir: Some(root.to_path_buf()),
        gemini_dir: Some(gemini_dir),
        agents_dir: Some(agents_dir),
        orca_sessions_dir: Some(orca_dir),
        codex_dir: Some(codex_dir),
        claude_dir: Some(claude_dir),
        redact: true,
        days: 14,
    };

    // 1. Verify Audit
    let audit = run_audit(&cfg);
    assert_eq!(audit.disabled_items, 1, "disabled-plug rule should be marked disabled");
    assert!(audit.active_items >= 7);
    assert!(audit.items.iter().any(|i| i.agent == AgentKind::Antigravity && i.category == CostCategory::Mcp));
    assert!(audit.items.iter().any(|i| i.agent == AgentKind::Codex && i.name == "AGENTS.md"));
    assert!(audit.items.iter().any(|i| i.agent == AgentKind::ClaudeCode && i.name == "CLAUDE.md"));
    // Ensure paths were redacted to ~/...
    for item in &audit.items {
        assert!(item.path.starts_with("~/"), "expected redacted path, got {}", item.path);
    }

    // 2. Verify Profile
    let now = Utc.with_ymd_and_hms(2026, 12, 25, 0, 0, 0).unwrap();
    let profile = run_profile_at(&cfg, now);
    assert_eq!(profile.sessions_in_window, 3);
    assert_eq!(profile.parse_warnings, 2, "two malformed JSONL lines should be counted");
    // Antigravity: uncached = 20000 + 3000 + 24000 = 47000, cache = 20000, out = 1200 (3 turns)
    // Codex: uncached = 15000 - 10000 = 5000, cache = 10000, out = 100 (1 turn, duplicate skipped)
    // Claude: uncached = 1000 + 4000 = 5000, cache = 15000, out = 250 (1 turn)
    assert_eq!(profile.totals.turns, 5);
    assert_eq!(profile.totals.uncached_input, 57_000);
    assert_eq!(profile.totals.cache_read, 45_000);
    assert_eq!(profile.totals.output, 1_550);

    // Cache expiry detected on Antigravity turn 3
    assert_eq!(profile.cache_expiries.len(), 1);
    assert_eq!(profile.cache_expiries[0].recharged_tokens, 24_000);
    assert_eq!(profile.total_recharged_tokens, 24_000);

    // Skill usage detected
    assert!(profile.used_skills.contains("used-skill"));
    assert!(!profile.used_skills.contains("idle-skill-a"));

    // Tool stats aggregated across all three agents
    let read_tool = profile.by_tool.iter().find(|t| t.name == "read_file").unwrap();
    assert_eq!(read_tool.calls, 1);
    assert_eq!(read_tool.total_output_chars, 12_000);
    assert!(profile.by_tool.iter().any(|t| t.name == "exec"));
    assert!(profile.by_tool.iter().any(|t| t.name == "Bash"));

    // 3. Verify Prescriptions & Renderers
    let prescriptions = generate_prescriptions(&audit, &profile, Lang::Ja);
    assert!(!prescriptions.is_empty());
    assert!(prescriptions.iter().any(|p| p.category == "cache"));
    assert!(prescriptions.iter().any(|p| p.category == "mcp"));

    let combined = CombinedReport {
        generated_at: now,
        days: 14,
        redacted: true,
        audit,
        profile,
        prescriptions,
        total_elapsed_ms: 5,
    };

    let html_doc = html::render_html(&combined, Lang::Ja);
    assert!(html_doc.contains("<!DOCTYPE html>"));
    assert!(html_doc.contains("<svg"));
    assert!(!html_doc.contains("http://") && !html_doc.contains("https://"));

    let term_ja = terminal::render_summary(&combined, Lang::Ja);
    assert!(term_ja.contains("TokenLens サマリー"));
    let term_en = terminal::render_summary(&combined, Lang::En);
    assert!(term_en.contains("TokenLens Summary"));

    let json_str = json::to_pretty_json(&combined).unwrap();
    assert!(json_str.contains("\"total_recharged_tokens\": 24000"));
}
