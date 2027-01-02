use chrono::{TimeZone, Utc};
use std::fs;
use std::path::{Path, PathBuf};
use tempfile::TempDir;
use mierutok::core::audit::run_audit;
use mierutok::core::compare::{compare_snapshots, compare_snapshots_with_sessions};
use mierutok::core::models::{
    AgentKind, CombinedReport, CostCategory, FirstTurnStats, Lang, McpLoadMode, Snapshot,
};
use mierutok::core::prescribe::generate_prescriptions;
use mierutok::core::preset::{apply_preset, init_presets, mcp_stash_path, restore_backup};
use mierutok::core::profile::{collect_session_first_turns, run_profile_at};
use mierutok::core::redact::{redact_path, redact_text};
use mierutok::core::snapshot::{load_snapshot, save_snapshot};
use mierutok::core::tokenizer::estimate_chars_and_tokens;
use mierutok::core::ScanConfig;
use mierutok::render::{html, json, terminal};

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
        state_dir: None,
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
    assert!(term_ja.contains("MieruTok サマリー"));
    let term_en = terminal::render_summary(&combined, Lang::En);
    assert!(term_en.contains("MieruTok Summary"));

    let json_str = json::to_pretty_json(&combined).unwrap();
    assert!(json_str.contains("\"total_recharged_tokens\": 24000"));
}

#[test]
fn mcp_eager_vs_lazy_classification_and_stale_exclusion() {
    let tmp = TempDir::new().unwrap();
    let root = tmp.path();
    let gemini_dir = root.join(".gemini");

    write_text(
        &gemini_dir.join("config/mcp_config.json"),
        r#"{
  "mcpServers": {
    "fastsh": {
      "command": "fastsh",
      "args": ["mcp"],
      "tools": {
        "run": { "eager": true },
        "session": { "eager": true }
      }
    },
    "browser-lazy": {
      "command": "npx",
      "args": ["browser-mcp"]
    }
  }
}"#,
    );

    // Eager server schemas
    write_text(
        &gemini_dir.join("antigravity/mcp/fastsh/run.json"),
        &format!(r#"{{"name":"run","desc":"{}"}}"#, "r".repeat(1200)),
    );
    write_text(
        &gemini_dir.join("antigravity/mcp/fastsh/session.json"),
        &format!(r#"{{"name":"session","desc":"{}"}}"#, "s".repeat(1200)),
    );
    // Lazy server schemas (large JSONs, but only tool names injected per turn)
    write_text(
        &gemini_dir.join("antigravity/mcp/browser-lazy/click.json"),
        &format!(r#"{{"name":"click","desc":"{}"}}"#, "c".repeat(4000)),
    );
    write_text(
        &gemini_dir.join("antigravity/mcp/browser-lazy/navigate.json"),
        &format!(r#"{{"name":"navigate","desc":"{}"}}"#, "n".repeat(4000)),
    );
    // Stale historical cache dir not in mcp_config.json
    write_text(
        &gemini_dir.join("antigravity/mcp/old-unused/tool.json"),
        &format!(r#"{{"name":"tool","desc":"{}"}}"#, "o".repeat(6000)),
    );

    let cfg = ScanConfig {
        home_dir: Some(root.to_path_buf()),
        gemini_dir: Some(gemini_dir),
        agents_dir: None,
        orca_sessions_dir: None,
        codex_dir: None,
        claude_dir: None,
        state_dir: None,
        redact: true,
        days: 14,
    };

    let audit = run_audit(&cfg);
    let fastsh = audit.items.iter().find(|i| i.name == "fastsh").unwrap();
    let lazy = audit.items.iter().find(|i| i.name == "browser-lazy").unwrap();
    let stale = audit.items.iter().find(|i| i.name == "old-unused").unwrap();

    assert!(fastsh.enabled);
    assert_eq!(fastsh.mcp_mode, Some(McpLoadMode::Eager));
    assert!(fastsh.estimated_tokens >= 500);
    assert_eq!(fastsh.lazy_potential_tokens, 0);

    assert!(lazy.enabled);
    assert_eq!(lazy.mcp_mode, Some(McpLoadMode::Lazy));
    assert!(lazy.estimated_tokens < 30, "lazy catalog should be tiny, got {}", lazy.estimated_tokens);
    assert!(lazy.lazy_potential_tokens >= 1800, "lazy potential should capture full schemas");

    assert!(!stale.enabled, "stale unconfigured MCP cache should be marked disabled");
    assert_eq!(audit.disabled_items, 1);
    assert!(audit.eager_mcp_tokens >= 500);
    assert!(audit.lazy_mcp_catalog_tokens > 0 && audit.lazy_mcp_catalog_tokens < 30);
    assert!(audit.total_lazy_potential_tokens >= 1800);
}

#[test]
fn preset_dry_run_apply_and_restore_roundtrip_exact_match() {
    let tmp = TempDir::new().unwrap();
    let root = tmp.path();
    let gemini_dir = root.join(".gemini");
    let state_dir = root.join("state");

    let original_config = r#"{
  "plugins": {
    "cloudflare": {
      "installProvenance": {
        "installedAt": "2026-11-28T10:21:13Z"
      },
      "installedFrom": {
        "id": "partner/cloudflare",
        "version": "1.0.0"
      }
    },
    "local-fast-ops": {
      "enabled": true
    },
    "no-custom-agents-guard": {
      "enabled": true
    },
    "quota-saver": {
      "enabled": true
    }
  },
  "userSettings": {
    "theme": "dark"
  }
}"#;
    let original_mcp = r#"{
  "mcpServers": {
    "fastsh": {
      "command": "fastsh",
      "args": ["mcp"],
      "tools": { "run": { "eager": true } }
    },
    "chrome-profile": {
      "command": "npx",
      "args": ["-y", "chrome-devtools-mcp@latest"]
    }
  }
}"#;

    let cfg_path = gemini_dir.join("config/config.json");
    let mcp_path = gemini_dir.join("config/mcp_config.json");
    write_text(&cfg_path, original_config);
    write_text(&mcp_path, original_mcp);
    write_text(
        &gemini_dir.join("config/plugins/cloudflare/skills/cf/SKILL.md"),
        "---\nname: cf\ndescription: Cloudflare worker helper skill.\n---\nBody\n",
    );
    write_text(
        &gemini_dir.join("antigravity/mcp/chrome-profile/click.json"),
        &format!(r#"{{"name":"click","desc":"{}"}}"#, "x".repeat(4000)),
    );

    let cfg = ScanConfig {
        home_dir: Some(root.to_path_buf()),
        gemini_dir: Some(gemini_dir),
        agents_dir: None,
        orca_sessions_dir: None,
        codex_dir: None,
        claude_dir: None,
        state_dir: None,
        redact: true,
        days: 14,
    };

    let (presets_path, created) = init_presets(&state_dir).unwrap();
    assert!(created && presets_path.is_file());

    // 1. Dry-run must NOT modify any config file
    let dry = apply_preset(&cfg, &state_dir, "minimal", true).unwrap();
    assert!(dry.dry_run);
    assert_eq!(dry.applied_changes, 0);
    assert!(dry.plan.changes.iter().any(|c| c.kind == "plugin" && c.name == "cloudflare" && !c.after_enabled));
    assert!(dry.plan.changes.iter().any(|c| c.kind == "mcp" && c.name == "chrome-profile" && !c.after_enabled));
    assert_eq!(fs::read_to_string(&cfg_path).unwrap(), original_config);
    assert_eq!(fs::read_to_string(&mcp_path).unwrap(), original_mcp);

    // 2. Real apply on mock dir: non-destructive config.json + lossless mcp-stash.json
    let applied = apply_preset(&cfg, &state_dir, "minimal", false).unwrap();
    assert!(!applied.dry_run);
    assert!(applied.initial_backup_created);
    assert_eq!(applied.applied_changes, 2);

    let patched_cfg: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&cfg_path).unwrap()).unwrap();
    assert_eq!(patched_cfg["plugins"]["cloudflare"]["enabled"], false);
    // Existing metadata preserved!
    assert_eq!(
        patched_cfg["plugins"]["cloudflare"]["installedFrom"]["id"],
        "partner/cloudflare"
    );
    assert_eq!(patched_cfg["userSettings"]["theme"], "dark");

    let patched_mcp: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&mcp_path).unwrap()).unwrap();
    assert!(patched_mcp["mcpServers"].get("fastsh").is_some());
    assert!(patched_mcp["mcpServers"].get("chrome-profile").is_none());

    let stashed: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(mcp_stash_path(&state_dir)).unwrap()).unwrap();
    assert_eq!(stashed["mcpServers"]["chrome-profile"]["command"], "npx");

    // 3. Apply "full" re-enables plugin and un-stashes MCP
    let full = apply_preset(&cfg, &state_dir, "full", false).unwrap();
    assert_eq!(full.applied_changes, 2);
    let restored_mcp_via_full: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&mcp_path).unwrap()).unwrap();
    assert!(restored_mcp_via_full["mcpServers"].get("chrome-profile").is_some());

    // 4. Restore backup-initial -> byte-for-byte identical to original
    let restored_name = restore_backup(&cfg, &state_dir, Some("backup-initial")).unwrap();
    assert_eq!(restored_name, "backup-initial");
    assert_eq!(fs::read_to_string(&cfg_path).unwrap(), original_config);
    assert_eq!(fs::read_to_string(&mcp_path).unwrap(), original_mcp);
}

#[test]
fn snapshot_and_compare_diff_report() {
    let tmp = TempDir::new().unwrap();
    let root = tmp.path();
    let gemini_dir = root.join(".gemini");
    let state_dir = root.join("state");

    write_text(&gemini_dir.join("GEMINI.md"), &"Rule text.\n".repeat(100));
    write_text(
        &gemini_dir.join("config/config.json"),
        r#"{"plugins":{"extra":{"enabled":true}}}"#,
    );
    write_text(
        &gemini_dir.join("config/plugins/extra/rules/extra.md"),
        &"Extra heavy rule.\n".repeat(80),
    );

    let cfg = ScanConfig {
        home_dir: Some(root.to_path_buf()),
        gemini_dir: Some(gemini_dir.clone()),
        agents_dir: None,
        orca_sessions_dir: None,
        codex_dir: None,
        claude_dir: None,
        state_dir: Some(state_dir.clone()),
        redact: true,
        days: 14,
    };

    let now = Utc.with_ymd_and_hms(2026, 12, 28, 0, 0, 0).unwrap();
    let before_report = CombinedReport {
        generated_at: now,
        days: 14,
        redacted: true,
        audit: run_audit(&cfg),
        profile: run_profile_at(&cfg, now),
        prescriptions: Vec::new(),
        total_elapsed_ms: 1,
    };
    save_snapshot(&before_report, Some("before"), &state_dir).unwrap();

    // Disable extra plugin and take "after" snapshot
    write_text(
        &gemini_dir.join("config/config.json"),
        r#"{"plugins":{"extra":{"enabled":false}}}"#,
    );
    let after_report = CombinedReport {
        generated_at: now,
        days: 14,
        redacted: true,
        audit: run_audit(&cfg),
        profile: run_profile_at(&cfg, now),
        prescriptions: Vec::new(),
        total_elapsed_ms: 1,
    };
    save_snapshot(&after_report, Some("after"), &state_dir).unwrap();

    let s_before = load_snapshot("before", &state_dir).unwrap();
    let s_after = load_snapshot("after", &state_dir).unwrap();
    let cmp = compare_snapshots(&s_before, &s_after);

    assert!(cmp.fixed_tokens.delta < 0, "disabling extra plugin should reduce fixed tokens");
    assert!(!cmp.changed_items.is_empty());

    let term = terminal::render_compare(&cmp, Lang::Ja);
    assert!(term.contains("Before/After 比較"));
    let diff_html = html::render_compare_html(&cmp, Lang::Ja);
    assert!(diff_html.contains("<!DOCTYPE html>"));
    assert!(!diff_html.contains("http://") && !diff_html.contains("https://"));
}

#[test]
fn stashed_mcp_excluded_from_orca_cache_and_dry_run_matches_post_apply() {
    let tmp = TempDir::new().unwrap();
    let root = tmp.path();
    let gemini_dir = root.join(".gemini");
    let orca_dir = root.join("orca").join("agy-sessions");
    let state_dir = root.join("state");

    write_text(
        &gemini_dir.join("config/config.json"),
        r#"{"plugins":{"local-fast-ops":{"enabled":true},"no-custom-agents-guard":{"enabled":true},"quota-saver":{"enabled":true},"gemini-api":{"enabled":true},"gdrive":{"enabled":true}}}"#,
    );
    write_text(
        &gemini_dir.join("config/mcp_config.json"),
        r#"{
  "mcpServers": {
    "fastsh": {
      "command": "fastsh",
      "args": ["mcp"],
      "tools": { "run": { "eager": true } }
    },
    "chrome-profile": {
      "command": "npx",
      "args": ["-y", "chrome-devtools-mcp@latest"],
      "eager": true
    }
  }
}"#,
    );
    // Plugin-declared MCP using Antigravity's mcp_config.json
    write_text(
        &gemini_dir.join("config/plugins/gemini-api/mcp_config.json"),
        r#"{"mcpServers":{"gemini-api-docs":{"command":"uvx","args":["gemini-docs"]}}}"#,
    );

    // Orca latest session cache contains fastsh, chrome-profile, and plugin MCP
    let session_mcp = orca_dir.join("sess-latest").join("mcp");
    write_text(
        &session_mcp.join("fastsh/run.json"),
        &format!(r#"{{"name":"run","desc":"{}"}}"#, "f".repeat(800)),
    );
    write_text(
        &session_mcp.join("chrome-profile/click.json"),
        &format!(r#"{{"name":"click","desc":"{}"}}"#, "c".repeat(2400)),
    );
    write_text(
        &session_mcp.join("gemini-api_gemini-api-docs/search.json"),
        &format!(r#"{{"name":"search","desc":"{}"}}"#, "g".repeat(1200)),
    );

    let cfg = ScanConfig {
        home_dir: Some(root.to_path_buf()),
        gemini_dir: Some(gemini_dir),
        agents_dir: None,
        orca_sessions_dir: Some(orca_dir),
        codex_dir: None,
        claude_dir: None,
        state_dir: Some(state_dir.clone()),
        redact: true,
        days: 14,
    };

    // Before apply: chrome-profile is enabled
    let before_audit = run_audit(&cfg);
    assert!(
        before_audit
            .items
            .iter()
            .any(|i| i.name == "chrome-profile" && i.enabled)
    );
    assert!(
        before_audit
            .items
            .iter()
            .any(|i| i.name == "gemini-api_gemini-api-docs" && i.enabled)
    );

    // Dry-run dev preset (stashes chrome-profile while Orca session cache still exists on disk)
    let dry = apply_preset(&cfg, &state_dir, "dev", true).unwrap();
    let projected_after = dry.plan.projected_fixed_tokens;
    assert!(dry.plan.estimated_fixed_delta < 0);

    // Real apply dev preset
    let applied = apply_preset(&cfg, &state_dir, "dev", false).unwrap();
    assert_eq!(applied.applied_changes, 1);

    // Post-apply audit MUST exclude stashed chrome-profile even though agy-sessions/*/mcp/chrome-profile remains!
    let after_audit = run_audit(&cfg);
    let chrome_after = after_audit
        .items
        .iter()
        .find(|i| i.name == "chrome-profile")
        .unwrap();
    assert!(
        !chrome_after.enabled,
        "stashed chrome-profile must be excluded from active items even when Orca session cache remains"
    );
    assert!(
        after_audit
            .items
            .iter()
            .any(|i| i.name == "gemini-api_gemini-api-docs" && i.enabled),
        "enabled plugin MCP declared in mcp_config.json must remain active"
    );
    assert_eq!(
        after_audit.total_estimated_tokens, projected_after,
        "dry-run projected fixed tokens must match post-apply audit 100%"
    );
}

#[test]
fn duplicate_skill_and_long_description_detection_and_prescriptions() {
    let tmp = TempDir::new().unwrap();
    let root = tmp.path();
    let gemini_dir = root.join(".gemini");
    let agents_dir = root.join(".agents");

    write_text(
        &gemini_dir.join("config/config.json"),
        r#"{"plugins":{"dup-plug":{"enabled":true}}}"#,
    );
    // Duplicate skill registered in BOTH config/skills and plugins/dup-plug/skills
    write_text(
        &gemini_dir.join("config/skills/shared-tool/SKILL.md"),
        "---\nname: shared-tool\ndescription: Short description for shared tool.\n---\n# Body\n",
    );
    write_text(
        &gemini_dir.join("config/plugins/dup-plug/skills/shared-tool/SKILL.md"),
        "---\nname: shared-tool\ndescription: Duplicate copy registered inside plugin.\n---\n# Body\n",
    );

    // Long multiline YAML description (> 120 estimated tokens -> ~600+ ASCII chars)
    let long_desc = "Detailed guidance for complex workflows and troubleshooting scenarios. ".repeat(10);
    write_text(
        &agents_dir.join("skills/verbose-skill/SKILL.md"),
        &format!(
            "---\nname: verbose-skill\ndescription: >-\n  {long_desc}\n---\n# Body\nActual instructions\n"
        ),
    );

    // Short description right below threshold (<= 120 tokens) must NOT trigger warning
    write_text(
        &agents_dir.join("skills/concise-skill/SKILL.md"),
        "---\nname: concise-skill\ndescription: Concise 1-line summary well below threshold.\n---\n# Body\n",
    );

    let cfg = ScanConfig {
        home_dir: Some(root.to_path_buf()),
        gemini_dir: Some(gemini_dir),
        agents_dir: Some(agents_dir),
        orca_sessions_dir: None,
        codex_dir: None,
        claude_dir: None,
        state_dir: None,
        redact: true,
        days: 14,
    };

    let audit = run_audit(&cfg);
    assert_eq!(audit.duplicate_skills.len(), 1);
    assert_eq!(audit.duplicate_skills[0].name, "shared-tool");
    assert_eq!(audit.duplicate_skills[0].entries.len(), 2);
    assert!(audit.duplicate_skills[0].wasted_tokens > 0);
    assert_eq!(
        audit
            .items
            .iter()
            .filter(|i| i.name == "shared-tool" && i.is_duplicate)
            .count(),
        2
    );

    assert_eq!(audit.long_description_skills.len(), 1);
    assert_eq!(audit.long_description_skills[0].name, "verbose-skill");
    assert!(audit.long_description_skills[0].description_tokens > 120);
    assert!(audit.long_description_skills[0].estimated_savable_tokens > 80);
    assert!(
        !audit
            .items
            .iter()
            .find(|i| i.name == "concise-skill")
            .unwrap()
            .is_long_description
    );

    let now = Utc.with_ymd_and_hms(2026, 12, 28, 0, 0, 0).unwrap();
    let profile = run_profile_at(&cfg, now);
    let rxs_ja = generate_prescriptions(&audit, &profile, Lang::Ja);
    assert!(rxs_ja.iter().any(|p| p.category == "duplicate_skills"));
    let long_rx = rxs_ja
        .iter()
        .find(|p| p.category == "long_skill_desc")
        .expect("long_skill_desc prescription expected");
    assert!(long_rx.action.contains("70%"));

    let term = terminal::render_audit(&audit, Lang::Ja);
    assert!(term.contains("[重複スキル検出]"));
    assert!(term.contains("[長文 description スキル"));
    assert!(term.contains("[DUP]"));
    assert!(term.contains("[LONG-DESC:"));
}

#[test]
fn gui_settings_roundtrip_and_utf8_bom_tolerance() {
    use mierutok::core::settings::{
        GuiSettings, SavedTab, SavedTheme, load_gui_settings, save_gui_settings,
        settings_file_path,
    };

    let tmp = TempDir::new().unwrap();
    let state_dir = tmp.path();

    // Missing file returns defaults
    let def = load_gui_settings(state_dir);
    assert!(def.auto_check_updates);
    assert_eq!(def.last_update_check_epoch, 0);
    assert_eq!(def.lang, Lang::Ja);
    assert_eq!(def.theme, SavedTheme::Dark);
    assert!(def.redact);
    assert_eq!(def.active_tab, SavedTab::Overview);
    assert_eq!(def.days, 14);

    // Save & reload all GUI preferences
    let custom = GuiSettings {
        auto_check_updates: false,
        last_update_check_epoch: 1_798_500_000,
        lang: Lang::En,
        theme: SavedTheme::Light,
        redact: false,
        active_tab: SavedTab::Profiler,
        days: 30,
        onboarding_dismissed: true,
    };
    save_gui_settings(state_dir, &custom).unwrap();
    assert_eq!(load_gui_settings(state_dir), custom);

    // UTF-8 BOM tolerant loading + serde(default) for legacy partial settings.json
    let bom_json = "\u{feff}{\"last_update_check_epoch\": 42}";
    fs::write(settings_file_path(state_dir), bom_json).unwrap();
    let loaded = load_gui_settings(state_dir);
    assert!(loaded.auto_check_updates);
    assert_eq!(loaded.last_update_check_epoch, 42);
    assert_eq!(loaded.lang, Lang::Ja);
    assert_eq!(loaded.theme, SavedTheme::Dark);
    assert!(loaded.redact);
    assert_eq!(loaded.active_tab, SavedTab::Overview);
    assert_eq!(loaded.days, 14);
    assert!(!loaded.onboarding_dismissed);
}

#[test]
fn first_turn_stats_math_handles_empty_odd_and_even() {
    assert_eq!(FirstTurnStats::from_samples(&[]), FirstTurnStats::default());

    let odd = FirstTurnStats::from_samples(&[30_000, 10_000, 20_000]);
    assert_eq!(odd.count, 3);
    assert_eq!(odd.median, 20_000);
    assert_eq!(odd.avg, 20_000);
    assert_eq!(odd.min, 10_000);
    assert_eq!(odd.max, 30_000);

    let even = FirstTurnStats::from_samples(&[40_000, 10_000, 20_000, 30_000]);
    assert_eq!(even.count, 4);
    assert_eq!(even.median, 25_000);
    assert_eq!(even.avg, 25_000);
    assert_eq!(even.min, 10_000);
    assert_eq!(even.max, 40_000);
}

#[test]
fn first_turn_extraction_across_agents_and_timestamp_boundary_compare() {
    let tmp = TempDir::new().unwrap();
    let root = tmp.path();
    let gemini_dir = root.join(".gemini");
    let codex_dir = root.join(".codex");
    let claude_dir = root.join(".claude");
    let state_dir = root.join("state");

    // Antigravity BEFORE session: cold start 30,000 -> warm turn 2,000+30,000
    let agy_before = [
        r#"{"type":"PLANNER_RESPONSE","created_at":"2026-12-20T09:00:00Z","model":"gemini-neon","input_tokens":30000,"cache_read_tokens":0,"output_tokens":200,"tool_calls":[]}"#,
        r#"{"type":"PLANNER_RESPONSE","created_at":"2026-12-20T09:01:00Z","model":"gemini-neon","input_tokens":2000,"cache_read_tokens":30000,"output_tokens":100,"tool_calls":[]}"#,
    ]
    .join("\n");
    write_text(
        &gemini_dir.join("antigravity/brain/agy-before/.system_generated/logs/transcript.jsonl"),
        &agy_before,
    );

    // Codex BEFORE session: turn 1 already has cached_input_tokens > 0 (fallback to total_input = 26,000)
    let codex_before = [
        r#"{"timestamp":"2026-12-20T11:00:00Z","type":"event_msg","payload":{"type":"token_count","info":{"total_token_usage":{"total_tokens":26100},"last_token_usage":{"input_tokens":26000,"cached_input_tokens":10000,"output_tokens":100,"total_tokens":26100}}}}"#,
    ]
    .join("\n");
    write_text(
        &codex_dir.join("sessions/2026/12/20/codex-before.jsonl"),
        &codex_before,
    );

    // Claude AFTER session: cold start (cache_read = 0, uncached = 500 + 14500 = 15000)
    let claude_after = [
        r#"{"timestamp":"2026-12-22T10:00:00Z","type":"assistant","message":{"model":"claude-sonnet-4","usage":{"input_tokens":500,"cache_creation_input_tokens":14500,"cache_read_input_tokens":0,"output_tokens":200},"content":[]}}"#,
        r#"{"timestamp":"2026-12-22T10:01:00Z","type":"assistant","message":{"model":"claude-sonnet-4","usage":{"input_tokens":400,"cache_creation_input_tokens":0,"cache_read_input_tokens":15000,"output_tokens":150},"content":[]}}"#,
    ]
    .join("\n");
    write_text(
        &claude_dir.join("projects/p/claude-after.jsonl"),
        &claude_after,
    );

    // Antigravity AFTER session: turn 1 warm (18,000 total) + turn 2 mid-session cache expiry (50,000, must NOT override first turn!)
    let agy_after = [
        r#"{"type":"PLANNER_RESPONSE","created_at":"2026-12-22T12:00:00Z","model":"gemini-neon","input_tokens":3000,"cache_read_tokens":15000,"output_tokens":100,"tool_calls":[]}"#,
        r#"{"type":"PLANNER_RESPONSE","created_at":"2026-12-22T12:20:00Z","model":"gemini-neon","input_tokens":50000,"cache_read_tokens":0,"output_tokens":100,"tool_calls":[]}"#,
    ]
    .join("\n");
    write_text(
        &gemini_dir.join("antigravity/brain/agy-after/.system_generated/logs/transcript.jsonl"),
        &agy_after,
    );

    // Antigravity BETWEEN session (between before.created_at and after.created_at -> excluded from both)
    let agy_mid = r#"{"type":"PLANNER_RESPONSE","created_at":"2026-12-21T12:00:00Z","model":"gemini-neon","input_tokens":99000,"cache_read_tokens":0,"output_tokens":50,"tool_calls":[]}"#;
    write_text(
        &gemini_dir.join("antigravity/brain/agy-mid/.system_generated/logs/transcript.jsonl"),
        agy_mid,
    );

    let cfg = ScanConfig {
        home_dir: Some(root.to_path_buf()),
        gemini_dir: Some(gemini_dir),
        agents_dir: None,
        orca_sessions_dir: None,
        codex_dir: Some(codex_dir),
        claude_dir: Some(claude_dir),
        state_dir: Some(state_dir.clone()),
        redact: true,
        days: 14,
    };

    let now = Utc.with_ymd_and_hms(2026, 12, 25, 0, 0, 0).unwrap();
    let prof = run_profile_at(&cfg, now);
    assert_eq!(prof.first_turn_stats.count, 5);
    assert_eq!(prof.first_turn_stats.min, 15_000);
    assert_eq!(prof.first_turn_stats.max, 99_000);
    assert_eq!(prof.first_turn_stats.median, 26_000);
    assert_eq!(prof.recent_sessions.len(), 5);

    // Check per-day cold-start stats on 2026-12-22 (15,000 and 18,000 -> median 16,500)
    let day22 = prof.by_day.iter().find(|d| d.date == "2026-12-22").unwrap();
    assert_eq!(day22.first_turn_stats.count, 2);
    assert_eq!(day22.first_turn_stats.median, 16_500);

    // Build two snapshots with timestamps before=2026-12-21T00:00Z, after=2026-12-22T00:00Z
    let t_before = Utc.with_ymd_and_hms(2026, 12, 21, 0, 0, 0).unwrap();
    let t_after = Utc.with_ymd_and_hms(2026, 12, 22, 0, 0, 0).unwrap();
    let snap_before = Snapshot {
        label: "before-slim".to_string(),
        created_at: t_before,
        days: 14,
        redacted: true,
        audit: run_audit(&cfg),
        profile: prof.clone(),
    };
    let snap_after = Snapshot {
        label: "after-slim".to_string(),
        created_at: t_after,
        days: 14,
        redacted: true,
        audit: run_audit(&cfg),
        profile: prof.clone(),
    };

    let sessions = collect_session_first_turns(&cfg);
    let cmp = compare_snapshots_with_sessions(&snap_before, &snap_after, &sessions);
    // Before <= Dec 21 00:00Z: [26_000, 30_000] -> median 28_000, avg 28_000, min 26_000
    assert_eq!(cmp.first_turn.before.count, 2);
    assert_eq!(cmp.first_turn.before.median, 28_000);
    assert_eq!(cmp.first_turn.before.min, 26_000);
    // After >= Dec 22 00:00Z: [15_000, 18_000] -> median 16_500, avg 16_500, min 15_000
    assert_eq!(cmp.first_turn.after.count, 2);
    assert_eq!(cmp.first_turn.after.median, 16_500);
    assert_eq!(cmp.first_turn.after.min, 15_000);
    let med_d = cmp.first_turn.median_delta.as_ref().unwrap();
    assert_eq!(med_d.delta, -11_500);
    assert!(med_d.delta_pct < -40.0);

    // Zero-sample case must not panic or divide by zero
    let empty_cmp = compare_snapshots_with_sessions(&snap_before, &snap_after, &[]);
    assert_eq!(empty_cmp.first_turn.before.count, 0);
    assert_eq!(empty_cmp.first_turn.after.count, 0);
    assert!(empty_cmp.first_turn.median_delta.is_none());
    let term_empty_ja = terminal::render_compare(&empty_cmp, Lang::Ja);
    assert!(term_empty_ja.contains("データなし (0件)"));
    let html_empty_en = html::render_compare_html(&empty_cmp, Lang::En);
    assert!(html_empty_en.contains("No data (0)"));
}

#[test]
fn legacy_v010_snapshot_json_deserializes_with_defaults() {
    // Minimal v0.1.0 snapshot JSON missing v0.2.0 fields (first_turn_stats, recent_sessions, first_turn_input_tokens)
    let legacy_json = r#"{
      "label": "legacy-before",
      "created_at": "2026-12-20T00:00:00Z",
      "days": 14,
      "redacted": true,
      "audit": {
        "total_chars": 4000,
        "total_estimated_tokens": 1000,
        "active_items": 1,
        "disabled_items": 0,
        "by_agent": [],
        "by_category": [],
        "by_plugin": [],
        "items": [],
        "warnings": []
      },
      "profile": {
        "days": 14,
        "sessions_scanned": 1,
        "sessions_in_window": 1,
        "totals": { "turns": 1, "uncached_input": 10000, "cache_read": 0, "output": 100 },
        "cache_hit_rate": 0.0,
        "by_agent": [],
        "by_model": [],
        "by_day": [
          { "date": "2026-12-20", "totals": { "turns": 1, "uncached_input": 10000, "cache_read": 0, "output": 100 }, "cache_hit_rate": 0.0, "cache_expiry_count": 0 }
        ],
        "by_tool": [],
        "cache_expiries": [],
        "total_recharged_tokens": 0,
        "worst_sessions": [
          { "agent": "antigravity", "session_id": "s1", "path": "~/s1", "started_at": "2026-12-20T00:00:00Z", "ended_at": "2026-12-20T00:01:00Z", "primary_model": "m", "totals": { "turns": 1, "uncached_input": 10000, "cache_read": 0, "output": 100 }, "cache_hit_rate": 0.0, "cache_expiry_count": 0, "recharged_tokens": 0 }
        ],
        "used_skills": [],
        "parse_warnings": 0,
        "elapsed_ms": 1
      }
    }"#;

    let snap: Snapshot = serde_json::from_str(legacy_json).expect("v0.1.0 snapshot must deserialize");
    assert_eq!(snap.label, "legacy-before");
    assert_eq!(snap.profile.first_turn_stats.count, 0);
    assert!(snap.profile.recent_sessions.is_empty());
    assert_eq!(snap.profile.by_day[0].first_turn_stats.count, 0);
    assert!(snap.profile.worst_sessions[0].first_turn_input_tokens.is_none());
}

#[test]
fn health_xray_evaluates_grades_segments_savable_and_cost_basis() {
    use mierutok::core::health::{HealthGrade, evaluate_health};

    let tmp = TempDir::new().unwrap();
    let root = tmp.path();
    let gemini_dir = root.join(".gemini");

    // Heavy rule (~1,000 tok) + heavy eager MCP (~2,000 tok) + long-desc skill
    write_text(&gemini_dir.join("GEMINI.md"), &"Rule line.\n".repeat(400));
    write_text(
        &gemini_dir.join("config/mcp_config.json"),
        r#"{"mcpServers":{"heavy-mcp":{"command":"x","eager":true}}}"#,
    );
    write_text(
        &gemini_dir.join("antigravity/mcp/heavy-mcp/tool.json"),
        &format!(r#"{{"name":"tool","desc":"{}"}}"#, "a".repeat(8_000)),
    );
    let long_desc = "Detailed guidance for complex workflows. ".repeat(18);
    write_text(
        &gemini_dir.join("config/skills/verbose/SKILL.md"),
        &format!("---\nname: verbose\ndescription: >-\n  {long_desc}\n---\nBody\n"),
    );

    let cfg = ScanConfig {
        home_dir: Some(root.to_path_buf()),
        gemini_dir: Some(gemini_dir),
        agents_dir: None,
        orca_sessions_dir: None,
        codex_dir: None,
        claude_dir: None,
        state_dir: None,
        redact: true,
        days: 14,
    };
    let audit = run_audit(&cfg);
    let now = Utc.with_ymd_and_hms(2026, 12, 28, 0, 0, 0).unwrap();
    let profile = run_profile_at(&cfg, now);

    let h_ja = evaluate_health(&audit, &profile, Lang::Ja);
    assert_eq!(h_ja.segments.total(), audit.total_estimated_tokens);
    assert!(h_ja.segments.rules_tokens > 0);
    assert!(h_ja.segments.skills_tokens > 0);
    assert!(h_ja.segments.eager_mcp_tokens > 0);
    assert!(matches!(h_ja.grade, HealthGrade::A | HealthGrade::B));
    assert!(h_ja.savable_tokens > 0 && h_ja.savable_tokens <= audit.total_estimated_tokens);
    assert!(h_ja.cost.monthly_usd > 0.0 && h_ja.cost.monthly_jpy > 0.0);
    assert!(h_ja.cost_basis_note.contains("算出前提"));

    let h_en = evaluate_health(&audit, &profile, Lang::En);
    assert_eq!(h_en.grade, h_ja.grade);
    assert!(h_en.cost_basis_note.contains("Basis:"));
}

#[test]
fn project_report_instant_lang_and_redact_matches_full_scan() {
    use mierutok::core::{build_combined_report, project_report};

    let tmp = TempDir::new().unwrap();
    let root = tmp.path();
    let gemini_dir = root.join(".gemini");
    let codex_dir = root.join(".codex");
    write_text(&gemini_dir.join("GEMINI.md"), &"Rule line.\n".repeat(400));
    fs::create_dir_all(&codex_dir).unwrap();
    // Invalid UTF-8 bytes trigger a genuine fs::read_to_string warning containing the file path
    fs::write(codex_dir.join("config.toml"), [0xffu8, 0xfe, 0x00]).unwrap();

    let raw_cfg = ScanConfig {
        home_dir: Some(root.to_path_buf()),
        gemini_dir: Some(gemini_dir.clone()),
        agents_dir: None,
        orca_sessions_dir: None,
        codex_dir: Some(codex_dir),
        claude_dir: None,
        state_dir: None,
        redact: false,
        days: 14,
    };
    let raw = build_combined_report(&raw_cfg, Lang::Ja);
    assert!(!raw.redacted);
    assert!(raw.audit.items.iter().all(|i| !i.path.starts_with("~/")));
    assert!(!raw.audit.warnings.is_empty());

    // Instant projection: redact=true + Lang::En
    let projected_en = project_report(&raw, Some(root), true, Lang::En);
    assert!(projected_en.redacted);
    assert!(projected_en.audit.items.iter().all(|i| i.path.starts_with("~/")));
    assert!(
        projected_en
            .audit
            .warnings
            .iter()
            .all(|w| w.contains("~/"))
    );
    let rx_rule = projected_en
        .prescriptions
        .iter()
        .find(|p| p.category == "rules")
        .expect("expected heavy rule prescription in EN");
    assert!(rx_rule.title.contains("Heavy always-on rule"));
    assert_eq!(rx_rule.target_path.as_deref(), Some("~/.gemini/GEMINI.md"));
    assert!(rx_rule.cli_command.is_some());

    // Instant toggle back to redact=false + Lang::Ja
    let projected_ja_raw = project_report(&raw, Some(root), false, Lang::Ja);
    assert!(!projected_ja_raw.redacted);
    assert!(projected_ja_raw.audit.items.iter().all(|i| !i.path.starts_with("~/")));
    let rx_rule_ja = projected_ja_raw
        .prescriptions
        .iter()
        .find(|p| p.category == "rules")
        .expect("expected heavy rule prescription in JA");
    assert!(rx_rule_ja.title.contains("重い常駐ルール"));
}

#[test]
fn ordered_preset_names_includes_custom_presets_after_builtins() {
    use mierutok::core::preset::{load_presets, ordered_preset_names, presets_file_path};

    let tmp = TempDir::new().unwrap();
    let state_dir = tmp.path();
    init_presets(state_dir).unwrap();

    // Append custom user presets to presets.toml
    let path = presets_file_path(state_dir);
    let mut content = fs::read_to_string(&path).unwrap();
    content.push_str(
        r#"
[presets.zebra-custom]
description = "Custom Zebra workflow"
plugins = ["local-fast-ops"]
mcps = ["fastsh"]

[presets.alpha-custom]
description = "Custom Alpha workflow"
plugins = ["local-fast-ops", "gemini-api"]
mcps = ["fastsh"]
"#,
    );
    fs::write(&path, content).unwrap();

    let loaded = load_presets(state_dir).unwrap();
    let ordered = ordered_preset_names(&loaded);
    let names: Vec<&str> = ordered.iter().map(|(n, _)| n.as_str()).collect();
    assert_eq!(
        names,
        vec!["minimal", "dev", "web", "full", "alpha-custom", "zebra-custom"]
    );
    assert!(!ordered[0].1);
    assert!(!ordered[3].1);
    assert!(ordered[4].1);
    assert!(ordered[5].1);
}

#[test]
fn diet_simulator_computes_realtime_savings_grade_transition_and_reset() {
    use mierutok::core::health::HealthGrade;
    use mierutok::core::models::ProfileReport;
    use mierutok::core::simulator::{DietSimulatorState, SimToggleKind, evaluate_simulation};

    let tmp = TempDir::new().unwrap();
    let root = tmp.path();
    let gemini_dir = root.join(".gemini");

    // Create heavy plugin + heavy standalone eager MCP + duplicate skills
    write_text(
        &gemini_dir.join("config/config.json"),
        r#"{"plugins":{"heavy-plug":{"enabled":true},"core-plug":{"enabled":true}}}"#,
    );
    write_text(
        &gemini_dir.join("config/plugins/heavy-plug/rules/BIG.md"),
        &"Heavy plugin rule text.\n".repeat(1200),
    );
    write_text(
        &gemini_dir.join("config/plugins/core-plug/rules/TINY.md"),
        "Keep it light.\n",
    );
    write_text(
        &gemini_dir.join("config/mcp_config.json"),
        r#"{"mcpServers":{"heavy-mcp":{"command":"x","eager":true},"fastsh":{"command":"y"}}}"#,
    );
    write_text(
        &gemini_dir.join("antigravity/mcp/heavy-mcp/tool1.json"),
        &format!(r#"{{"name":"t1","schema":"{}"}}"#, "x".repeat(16_000)),
    );
    write_text(
        &gemini_dir.join("antigravity/mcp/heavy-mcp/tool2.json"),
        &format!(r#"{{"name":"t2","schema":"{}"}}"#, "y".repeat(8_000)),
    );
    write_text(
        &gemini_dir.join("antigravity/mcp/fastsh/run.json"),
        r#"{"name":"run","schema":"short"}"#,
    );
    // Duplicate skill in two locations
    write_text(
        &gemini_dir.join("config/skills/dup-skill/SKILL.md"),
        "---\nname: dup-skill\ndescription: Duplicate skill A\n---\nBody\n",
    );
    write_text(
        &root.join(".agents/skills/dup-skill/SKILL.md"),
        "---\nname: dup-skill\ndescription: Duplicate skill B with extra text for bigger tokens\n---\nBody\n",
    );

    let cfg = ScanConfig {
        home_dir: Some(root.to_path_buf()),
        gemini_dir: Some(gemini_dir),
        agents_dir: Some(root.join(".agents")),
        orca_sessions_dir: None,
        codex_dir: None,
        claude_dir: None,
        state_dir: None,
        redact: false,
        days: 14,
    };

    let audit = run_audit(&cfg);
    // Verify MCP tool counts were populated for Audit row detail expansion
    let heavy_mcp_item = audit
        .items
        .iter()
        .find(|i| i.name == "heavy-mcp")
        .expect("heavy-mcp should be audited");
    assert_eq!(heavy_mcp_item.eager_tool_count, 2);
    assert_eq!(heavy_mcp_item.lazy_tool_count, 0);

    let profile = ProfileReport::empty(14);
    let mut sim = DietSimulatorState::from_audit(&audit);

    // Baseline: zero changes
    let base_m = evaluate_simulation(&audit, &profile, &sim, Lang::Ja);
    assert_eq!(base_m.delta_fixed_tokens, 0);
    assert_eq!(base_m.saved_tokens, 0);
    assert_eq!(base_m.modified_count, 0);
    assert_eq!(base_m.current_health.grade, base_m.simulated_health.grade);

    // Toggle OFF heavy-plug and heavy-mcp
    assert!(sim.toggle("plugin:heavy-plug"));
    assert!(sim.toggle("mcp:heavy-mcp"));

    let after_m = evaluate_simulation(&audit, &profile, &sim, Lang::Ja);
    assert!(after_m.delta_fixed_tokens < 0);
    assert!(after_m.saved_tokens > 5_000);
    assert!(after_m.delta_pct < -50.0);
    assert!(after_m.monthly_jpy_delta < 0.0);
    assert_eq!(after_m.modified_count, 2);
    assert_eq!(after_m.applicable_modified_count, 2);
    assert_eq!(after_m.what_if_only_modified_count, 0);
    assert!(matches!(
        after_m.simulated_health.grade,
        HealthGrade::S | HealthGrade::A
    ));

    // Verify selected_plugins_and_mcps reflects only remaining ON items
    let (sel_plugins, sel_mcps) = sim.selected_plugins_and_mcps();
    assert_eq!(sel_plugins, vec!["core-plug".to_string()]);
    assert_eq!(sel_mcps, vec!["fastsh".to_string()]);

    // Also test disabling duplicate skills hypothetically (keeps lightest copy ON)
    sim.disable_issues_hypothetically();
    let dup_entries: Vec<_> = sim
        .entries
        .iter()
        .filter(|e| e.kind == SimToggleKind::Skill && e.is_duplicate)
        .collect();
    assert_eq!(dup_entries.len(), 2);
    assert_eq!(
        dup_entries.iter().filter(|e| e.simulated_enabled).count(),
        1
    );
    assert_eq!(sim.what_if_only_modified_count(), 1);

    // rebuild_preserving_overrides keeps user toggles across report updates
    let rebuilt = sim.rebuild_preserving_overrides(&audit);
    assert_eq!(rebuilt.modified_count(), sim.modified_count());

    // Reset restores exact current state
    sim.reset();
    let reset_m = evaluate_simulation(&audit, &profile, &sim, Lang::Ja);
    assert_eq!(reset_m.delta_fixed_tokens, 0);
    assert_eq!(reset_m.modified_count, 0);
}

#[test]
fn custom_preset_save_and_simulated_apply_with_undo_backup_roundtrip() {
    use mierutok::core::preset::{
        apply_custom_selection, list_backups, load_presets, ordered_preset_names, restore_backup,
        save_custom_preset,
    };

    let tmp = TempDir::new().unwrap();
    let root = tmp.path();
    let gemini_dir = root.join(".gemini");
    let state_dir = root.join("state");

    write_text(
        &gemini_dir.join("config/config.json"),
        r#"{"plugins":{"p-keep":{"enabled":true,"installProvenance":"test"},"p-drop":{"enabled":true}}}"#,
    );
    write_text(
        &gemini_dir.join("config/mcp_config.json"),
        r#"{"mcpServers":{"fastsh":{"command":"fastsh"},"heavy":{"command":"heavy","eager":true}}}"#,
    );

    // Validation rejects empty and built-in names
    assert!(save_custom_preset(&state_dir, "   ", "desc", vec![], vec![]).is_err());
    assert!(save_custom_preset(&state_dir, "minimal", "desc", vec![], vec![]).is_err());
    assert!(save_custom_preset(&state_dir, "bad.name", "desc", vec![], vec![]).is_err());

    // Save custom Japanese/ASCII preset
    let updated = save_custom_preset(
        &state_dir,
        "my-slim-日常",
        "Daily lean config",
        vec!["p-keep".to_string()],
        vec!["fastsh".to_string()],
    )
    .expect("custom preset save must succeed");
    let ordered = ordered_preset_names(&updated);
    assert!(
        ordered
            .iter()
            .any(|(name, is_custom)| name == "my-slim-日常" && *is_custom)
    );

    // Reload from disk and verify built-ins are preserved alongside custom preset
    let reloaded = load_presets(&state_dir).unwrap();
    assert!(reloaded.presets.contains_key("minimal"));
    assert!(reloaded.presets.contains_key("my-slim-日常"));

    let cfg = ScanConfig {
        home_dir: Some(root.to_path_buf()),
        gemini_dir: Some(gemini_dir.clone()),
        agents_dir: None,
        orca_sessions_dir: None,
        codex_dir: None,
        claude_dir: None,
        state_dir: Some(state_dir.clone()),
        redact: false,
        days: 14,
    };

    // Apply simulated diet selection directly -> creates backup + patches config/mcp losslessly
    let res = apply_custom_selection(
        &cfg,
        &state_dir,
        "diet-simulator",
        "From simulator",
        vec!["p-keep".to_string()],
        vec!["fastsh".to_string()],
        false,
    )
    .expect("apply_custom_selection must succeed");
    assert_eq!(res.applied_changes, 2);
    assert!(res.initial_backup_created);
    let bname = res.backup_name.expect("timestamped backup must exist");
    assert!(list_backups(&state_dir).contains(&bname));

    // Verify p-drop disabled while p-keep provenance preserved, and heavy MCP stashed
    let cfg_json = fs::read_to_string(gemini_dir.join("config/config.json")).unwrap();
    assert!(cfg_json.contains("\"installProvenance\": \"test\""));
    assert!(cfg_json.contains("\"enabled\": false"));
    let mcp_json = fs::read_to_string(gemini_dir.join("config/mcp_config.json")).unwrap();
    assert!(mcp_json.contains("fastsh"));
    assert!(!mcp_json.contains("heavy"));

    // 1-click Undo restores original config & MCPs
    restore_backup(&cfg, &state_dir, Some(&bname)).expect("undo restore must succeed");
    let mcp_restored = fs::read_to_string(gemini_dir.join("config/mcp_config.json")).unwrap();
    assert!(mcp_restored.contains("heavy"));
}

#[test]
fn streaming_two_stage_scan_transitions_and_merges_profile() {
    use mierutok::core::profile::run_profile_with_progress;
    use mierutok::core::settings::{GuiSettings, SavedTab, load_gui_settings, save_gui_settings};
    use mierutok::core::simulator::ScanPhase;
    use mierutok::core::{build_audit_only_report, merge_profile_into_report};

    // 1. State machine transitions
    let p = ScanPhase::Idle;
    assert!(!p.is_scanning());
    let p = p.transition_start();
    assert_eq!(p, ScanPhase::ScanningAudit);
    assert!(p.is_scanning());
    let p = p.transition_audit_ready();
    assert_eq!(p, ScanPhase::ScanningProfile { scanned: 0, total: 0 });
    assert!(p.is_profiling());
    let p = p.transition_profile_progress(3, 10);
    assert_eq!(p, ScanPhase::ScanningProfile { scanned: 3, total: 10 });
    let p = p.transition_complete();
    assert_eq!(p, ScanPhase::Complete);
    assert!(!p.is_scanning());

    // 2. Stage 1 audit-only -> Stage 2 profile with progress -> merge
    let tmp = TempDir::new().unwrap();
    let root = tmp.path();
    let gemini_dir = root.join(".gemini");
    let claude_dir = root.join(".claude");
    write_text(&gemini_dir.join("GEMINI.md"), &"Rule line.\n".repeat(120));
    write_text(
        &claude_dir.join("projects/p1/s1.jsonl"),
        r#"{"type":"assistant","timestamp":"2026-12-24T10:00:00Z","message":{"model":"claude-sonnet-4","usage":{"input_tokens":12000,"cache_read_input_tokens":0,"output_tokens":300}}}
{"type":"assistant","timestamp":"2026-12-24T10:01:00Z","message":{"model":"claude-sonnet-4","usage":{"input_tokens":1000,"cache_read_input_tokens":11000,"output_tokens":200}}}
"#,
    );

    let cfg = ScanConfig {
        home_dir: Some(root.to_path_buf()),
        gemini_dir: Some(gemini_dir),
        agents_dir: None,
        orca_sessions_dir: None,
        codex_dir: None,
        claude_dir: Some(claude_dir),
        state_dir: Some(root.join("state")),
        redact: false,
        days: 14,
    };

    let mut stage1 = build_audit_only_report(&cfg, Lang::Ja);
    assert_eq!(stage1.audit.active_items, 1);
    assert_eq!(stage1.profile.sessions_scanned, 0);
    assert_eq!(stage1.profile.totals.turns, 0);

    let now = Utc.with_ymd_and_hms(2026, 12, 25, 0, 0, 0).unwrap();
    let mut progress_events = Vec::new();
    let prof = run_profile_with_progress(&cfg, now, |prog| progress_events.push(prog));
    assert!(!progress_events.is_empty());
    assert_eq!(progress_events.last().unwrap().scanned, 1);
    assert_eq!(progress_events.last().unwrap().total, 1);

    merge_profile_into_report(&mut stage1, prof, 42, Lang::Ja);
    assert_eq!(stage1.audit.active_items, 1);
    assert_eq!(stage1.profile.sessions_in_window, 1);
    assert_eq!(stage1.profile.totals.turns, 2);
    assert_eq!(stage1.total_elapsed_ms, 42);

    // 3. SavedTab::DietSimulator persistence round-trip
    let state_dir = root.join("state");
    let s = GuiSettings {
        active_tab: SavedTab::DietSimulator,
        ..GuiSettings::default()
    };
    save_gui_settings(&state_dir, &s).unwrap();
    let loaded = load_gui_settings(&state_dir);
    assert_eq!(loaded.active_tab, SavedTab::DietSimulator);
}

#[test]
fn phase3_diagnosis_card_markdown_and_png_respect_redaction() {
    use mierutok::core::build_combined_report;
    use mierutok::render::card::{
        CARD_HEIGHT, CARD_WIDTH, render_diagnosis_card_markdown, render_diagnosis_card_png,
        render_diagnosis_card_svg,
    };

    let tmp = TempDir::new().unwrap();
    let fake_home = tmp.path().join("secret_alice");
    let gemini_dir = fake_home.join(".gemini");
    write_text(
        &gemini_dir.join("GEMINI.md"),
        &"Rule instruction for secret_alice workspace.\n".repeat(160),
    );
    write_text(
        &gemini_dir.join("antigravity/mcp/secret_alice_mcp/tool_big.json"),
        &format!(r#"{{"name":"tool_big","description":"{}"}}"#, "x".repeat(8000)),
    );
    write_text(
        &gemini_dir.join("config/skills/secret_alice_skill/SKILL.md"),
        "---\nname: secret_alice_skill\ndescription: Custom workflow for C:\\Users\\secret_alice\\work\n---\nBody\n",
    );

    // Intentionally build an UNREDACTED report first to verify card.rs defensively redacts
    let cfg = ScanConfig {
        home_dir: Some(fake_home.clone()),
        gemini_dir: Some(gemini_dir),
        agents_dir: None,
        orca_sessions_dir: None,
        codex_dir: None,
        claude_dir: None,
        state_dir: Some(tmp.path().join("state")),
        redact: false,
        days: 14,
    };
    let report = build_combined_report(&cfg, Lang::Ja);
    assert!(report.audit.total_estimated_tokens > 0);

    // 1. Redacted Markdown (JA & EN) must NEVER leak username or home path
    let md_ja = render_diagnosis_card_markdown(&report, Lang::Ja, Some(&fake_home), true);
    assert!(md_ja.contains("固定費レントゲン診断カード"));
    assert!(md_ja.contains("匿名化済"));
    assert!(md_ja.contains("健全度ランク"));
    assert!(md_ja.contains("上位ボトルネック"));
    assert!(
        !md_ja.to_ascii_lowercase().contains("secret_alice"),
        "Redacted JA Markdown leaked username:\n{md_ja}"
    );

    let md_en = render_diagnosis_card_markdown(&report, Lang::En, Some(&fake_home), true);
    assert!(md_en.contains("Fixed-Cost X-Ray Card"));
    assert!(md_en.contains("Redacted"));
    assert!(
        !md_en.to_ascii_lowercase().contains("secret_alice"),
        "Redacted EN Markdown leaked username:\n{md_en}"
    );

    // 2. Redacted SVG & PNG must NEVER leak username and must be valid 1200x630 PNG
    let svg_redacted = render_diagnosis_card_svg(&report, Lang::Ja, Some(&fake_home), true);
    assert!(
        !svg_redacted.to_ascii_lowercase().contains("secret_alice"),
        "Redacted SVG leaked username"
    );

    let png_bytes =
        render_diagnosis_card_png(&report, Lang::Ja, Some(&fake_home), true).unwrap();
    assert!(png_bytes.len() > 5_000, "PNG unexpectedly tiny: {} bytes", png_bytes.len());
    assert_eq!(&png_bytes[0..8], b"\x89PNG\r\n\x1a\n", "Invalid PNG magic header");
    // Read IHDR width & height (big-endian u32 at offsets 16..20 and 20..24)
    let w = u32::from_be_bytes(png_bytes[16..20].try_into().unwrap());
    let h = u32::from_be_bytes(png_bytes[20..24].try_into().unwrap());
    assert_eq!((w, h), (CARD_WIDTH, CARD_HEIGHT));
    assert!(
        !String::from_utf8_lossy(&png_bytes)
            .to_ascii_lowercase()
            .contains("secret_alice"),
        "Redacted PNG bytes contained username"
    );

    // 3. Unredacted mode retains original identifiers in Markdown
    let md_plain = render_diagnosis_card_markdown(&report, Lang::En, Some(&fake_home), false);
    assert!(md_plain.contains("secret_alice"));
}

#[test]
fn phase3_profiler_all_window_snapshot_markers_and_baseline_ratio() {
    use mierutok::core::profile::{baseline_ratio, map_snapshot_markers};

    let tmp = TempDir::new().unwrap();
    let root = tmp.path();
    let claude_dir = root.join(".claude");

    // Old session (45 days before now) + recent session (2 days before now)
    write_text(
        &claude_dir.join("projects/p1/old.jsonl"),
        r#"{"type":"assistant","timestamp":"2026-11-10T10:00:00Z","message":{"model":"claude-sonnet-4","usage":{"input_tokens":18000,"cache_read_input_tokens":0,"output_tokens":200}}}"#,
    );
    write_text(
        &claude_dir.join("projects/p1/recent.jsonl"),
        r#"{"type":"assistant","timestamp":"2026-12-23T10:00:00Z","message":{"model":"claude-sonnet-4","usage":{"input_tokens":9000,"cache_read_input_tokens":0,"output_tokens":150}}}"#,
    );

    let now = Utc.with_ymd_and_hms(2026, 12, 25, 0, 0, 0).unwrap();
    let mut cfg = ScanConfig {
        home_dir: Some(root.to_path_buf()),
        gemini_dir: None,
        agents_dir: None,
        orca_sessions_dir: None,
        codex_dir: None,
        claude_dir: Some(claude_dir),
        state_dir: None,
        redact: true,
        days: 14,
    };

    let prof_14d = run_profile_at(&cfg, now);
    assert_eq!(prof_14d.sessions_in_window, 1);

    cfg.days = 0; // All window
    let prof_all = run_profile_at(&cfg, now);
    assert_eq!(prof_all.days, 0);
    assert_eq!(prof_all.sessions_in_window, 2);
    assert_eq!(prof_all.by_day.len(), 2);

    // Snapshot boundary marker mapping (exact match, between-day snap, out-of-range ignored)
    let chart_dates = vec![
        "2026-12-10".to_string(),
        "2026-12-15".to_string(),
        "2026-12-20".to_string(),
    ];
    let snaps = vec![
        (
            "too-old".to_string(),
            Utc.with_ymd_and_hms(2026, 12, 1, 0, 0, 0).unwrap(),
        ),
        (
            "exact-day".to_string(),
            Utc.with_ymd_and_hms(2026, 12, 15, 12, 0, 0).unwrap(),
        ),
        (
            "between-days".to_string(),
            Utc.with_ymd_and_hms(2026, 12, 17, 9, 0, 0).unwrap(),
        ),
        (
            "too-new".to_string(),
            Utc.with_ymd_and_hms(2026, 12, 25, 0, 0, 0).unwrap(),
        ),
    ];
    let markers = map_snapshot_markers(&chart_dates, &snaps);
    assert_eq!(markers.get("2026-12-15"), Some(&vec!["exact-day".to_string()]));
    assert_eq!(
        markers.get("2026-12-20"),
        Some(&vec!["between-days".to_string()])
    );
    assert!(!markers.contains_key("2026-12-10"));

    // Baseline ratio math
    assert_eq!(baseline_ratio(15_000, 0), None);
    let r = baseline_ratio(15_000, 10_000).unwrap();
    assert!((r - 1.5).abs() < 1e-6);
}

#[test]
fn phase3_compare_snapshot_with_live_report() {
    use mierutok::core::build_combined_report;
    use mierutok::core::compare::compare_snapshot_with_live;

    let tmp = TempDir::new().unwrap();
    let root = tmp.path();
    let gemini_dir = root.join(".gemini");
    let state_dir = root.join("state");

    write_text(&gemini_dir.join("GEMINI.md"), &"Base rule.\n".repeat(100));
    write_text(
        &gemini_dir.join("antigravity/mcp/heavy_mcp/tool_a.json"),
        &format!(r#"{{"name":"tool_a","description":"{}"}}"#, "z".repeat(8000)),
    );

    let cfg = ScanConfig {
        home_dir: Some(root.to_path_buf()),
        gemini_dir: Some(gemini_dir.clone()),
        agents_dir: None,
        orca_sessions_dir: None,
        codex_dir: None,
        claude_dir: None,
        state_dir: Some(state_dir.clone()),
        redact: true,
        days: 14,
    };

    let mut before_report = build_combined_report(&cfg, Lang::Ja);
    before_report.generated_at = Utc.with_ymd_and_hms(2026, 12, 20, 12, 0, 0).unwrap();
    let (label, _) = save_snapshot(&before_report, Some("before-live-test"), &state_dir).unwrap();
    let before_snap = load_snapshot(&label, &state_dir).unwrap();

    // Trim heavy MCP on disk without saving a new snapshot (live state only)
    fs::remove_dir_all(gemini_dir.join("antigravity/mcp/heavy_mcp")).unwrap();
    let live_report = build_combined_report(&cfg, Lang::Ja);

    let sessions = vec![
        (Utc.with_ymd_and_hms(2026, 12, 19, 10, 0, 0).unwrap(), 22_000),
        (Utc.with_ymd_and_hms(2026, 12, 20, 11, 0, 0).unwrap(), 24_000),
        (Utc.with_ymd_and_hms(2026, 12, 21, 10, 0, 0).unwrap(), 10_000),
        (Utc.with_ymd_and_hms(2026, 12, 22, 10, 0, 0).unwrap(), 12_000),
    ];

    let cmp_ja = compare_snapshot_with_live(&before_snap, &live_report, &sessions, Lang::Ja);
    assert_eq!(cmp_ja.before_label, "before-live-test");
    assert_eq!(cmp_ja.after_label, "現在 (Live)");
    assert!(cmp_ja.fixed_tokens.delta < 0, "Expected fixed token reduction");
    assert_eq!(cmp_ja.first_turn.before.count, 2);
    assert_eq!(cmp_ja.first_turn.after.count, 2);
    assert_eq!(cmp_ja.first_turn.before.median, 23_000);
    assert_eq!(cmp_ja.first_turn.after.median, 11_000);
    assert_eq!(cmp_ja.first_turn.median_delta.as_ref().unwrap().delta, -12_000);

    let cmp_en = compare_snapshot_with_live(&before_snap, &live_report, &sessions, Lang::En);
    assert_eq!(cmp_en.after_label, "Current (Live)");
}

#[test]
fn phase3_audit_sorting_and_config_change_watcher() {
    use mierutok::core::audit::{AuditSortColumn, AuditSortDir, sort_audit_indices};
    use mierutok::core::models::FixedCostItem;
    use mierutok::core::watcher::ConfigFingerprint;

    let items = vec![
        FixedCostItem {
            agent: AgentKind::Codex,
            category: CostCategory::Rule,
            name: "zeta.md".into(),
            group: "global".into(),
            path: "~/zeta.md".into(),
            chars: 400,
            estimated_tokens: 100,
            enabled: true,
            mcp_mode: None,
            lazy_potential_chars: 0,
            lazy_potential_tokens: 500,
            is_duplicate: false,
            is_long_description: false,
            description_tokens: 0,
            eager_tool_count: 0,
            lazy_tool_count: 0,
        },
        FixedCostItem {
            agent: AgentKind::Antigravity,
            category: CostCategory::Mcp,
            name: "alpha-mcp".into(),
            group: "mcp".into(),
            path: "~/alpha".into(),
            chars: 4000,
            estimated_tokens: 1000,
            enabled: true,
            mcp_mode: Some(McpLoadMode::Eager),
            lazy_potential_chars: 0,
            lazy_potential_tokens: 0,
            is_duplicate: false,
            is_long_description: false,
            description_tokens: 0,
            eager_tool_count: 2,
            lazy_tool_count: 0,
        },
        FixedCostItem {
            agent: AgentKind::ClaudeCode,
            category: CostCategory::Skill,
            name: "beta-skill".into(),
            group: "skills".into(),
            path: "~/beta".into(),
            chars: 2000,
            estimated_tokens: 500,
            enabled: true,
            mcp_mode: None,
            lazy_potential_chars: 0,
            lazy_potential_tokens: 2000,
            is_duplicate: false,
            is_long_description: false,
            description_tokens: 0,
            eager_tool_count: 0,
            lazy_tool_count: 0,
        },
    ];

    let mut idxs = vec![0, 1, 2];
    sort_audit_indices(&items, &mut idxs, AuditSortColumn::FixedTokens, AuditSortDir::Desc);
    assert_eq!(idxs, vec![1, 2, 0]);

    sort_audit_indices(&items, &mut idxs, AuditSortColumn::FixedTokens, AuditSortDir::Asc);
    assert_eq!(idxs, vec![0, 2, 1]);

    sort_audit_indices(&items, &mut idxs, AuditSortColumn::Name, AuditSortDir::Asc);
    assert_eq!(idxs, vec![1, 2, 0]);

    sort_audit_indices(&items, &mut idxs, AuditSortColumn::LazyPotential, AuditSortDir::Desc);
    assert_eq!(idxs, vec![2, 0, 1]);

    sort_audit_indices(&items, &mut idxs, AuditSortColumn::Category, AuditSortDir::Asc);
    assert_eq!(idxs, vec![0, 2, 1]); // Rule < Skill < Mcp

    // ConfigFingerprint detects external modifications, additions, and deletions
    let tmp = TempDir::new().unwrap();
    let root = tmp.path();
    let gemini_dir = root.join(".gemini");
    let cfg_json = gemini_dir.join("config/config.json");
    write_text(&cfg_json, r#"{"plugins":{}}"#);

    let cfg = ScanConfig {
        home_dir: Some(root.to_path_buf()),
        gemini_dir: Some(gemini_dir.clone()),
        agents_dir: None,
        orca_sessions_dir: None,
        codex_dir: None,
        claude_dir: None,
        state_dir: Some(root.join("state")),
        redact: true,
        days: 14,
    };

    let fp1 = ConfigFingerprint::capture(&cfg);
    assert!(fp1.changed_names(&fp1).is_empty());

    // Modify existing config file (length changes)
    write_text(&cfg_json, r#"{"plugins":{"foo":{"enabled":true}}}"#);
    let fp2 = ConfigFingerprint::capture(&cfg);
    assert_eq!(fp1.changed_names(&fp2), vec!["config.json".to_string()]);

    // Add a new rule file
    let gemini_md = gemini_dir.join("GEMINI.md");
    write_text(&gemini_md, "# New rule");
    let fp3 = ConfigFingerprint::capture(&cfg);
    assert_eq!(fp2.changed_names(&fp3), vec!["GEMINI.md".to_string()]);

    // Delete the rule file
    fs::remove_file(&gemini_md).unwrap();
    let fp4 = ConfigFingerprint::capture(&cfg);
    assert_eq!(fp3.changed_names(&fp4), vec!["GEMINI.md".to_string()]);
}
