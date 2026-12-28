use chrono::Utc;
use clap::{Parser, Subcommand, ValueEnum};
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Instant;
use tokenlens::core::audit::run_audit;
use tokenlens::core::compare::compare_snapshots;
use tokenlens::core::models::{CombinedReport, Lang};
use tokenlens::core::prescribe::generate_prescriptions;
use tokenlens::core::preset::{apply_preset, init_presets, load_presets, plan_preset, restore_backup};
use tokenlens::core::profile::run_profile;
use tokenlens::core::snapshot::{load_snapshot, save_snapshot};
use tokenlens::core::{ScanConfig, default_state_dir};
use tokenlens::render::{html, json, terminal};

#[derive(Debug, Clone, Copy, ValueEnum)]
enum LangArg {
    Ja,
    En,
}

impl From<LangArg> for Lang {
    fn from(value: LangArg) -> Self {
        match value {
            LangArg::Ja => Lang::Ja,
            LangArg::En => Lang::En,
        }
    }
}

#[derive(Debug, Parser)]
#[command(
    name = "tokenlens",
    version,
    about = "Local-only token & fixed-cost diagnostic CLI for AI coding agents"
)]
struct Cli {
    /// Output language (ja or en)
    #[arg(long, value_enum, default_value_t = LangArg::Ja, global = true)]
    lang: LangArg,

    /// Emit JSON output
    #[arg(long, global = true)]
    json: bool,

    /// Disable path username redaction
    #[arg(long, global = true)]
    no_redact: bool,

    /// Override TokenLens state directory (snapshots, presets, backups)
    #[arg(long, global = true)]
    state_dir: Option<PathBuf>,

    /// Override Antigravity ~/.gemini directory
    #[arg(long, global = true)]
    gemini_dir: Option<PathBuf>,

    /// Override shared ~/.agents directory
    #[arg(long, global = true)]
    agents_dir: Option<PathBuf>,

    /// Override Orca agy-sessions directory
    #[arg(long, global = true)]
    orca_sessions_dir: Option<PathBuf>,

    /// Override Codex ~/.codex directory
    #[arg(long, global = true)]
    codex_dir: Option<PathBuf>,

    /// Override Claude Code ~/.claude directory
    #[arg(long, global = true)]
    claude_dir: Option<PathBuf>,

    #[command(subcommand)]
    command: Option<Commands>,
}

#[derive(Debug, Subcommand)]
enum Commands {
    /// X-ray per-turn fixed costs (rules, skills, plugins, Eager/Lazy MCP schemas)
    Audit,
    /// Profile actual token usage, cache hit rate, cache expiries, and tool bloat
    Profile {
        /// Analysis window in days (0 = all time)
        #[arg(long, default_value_t = 14)]
        days: u32,
    },
    /// Generate combined audit + profile + diet prescriptions (terminal / JSON / HTML)
    Report {
        /// Analysis window in days (0 = all time)
        #[arg(long, default_value_t = 14)]
        days: u32,
        /// Write self-contained HTML report to this path
        #[arg(long)]
        out: Option<PathBuf>,
        /// Open generated HTML report in the default browser
        #[arg(long)]
        open: bool,
    },
    /// Save current audit + profile metrics as a named snapshot
    Snapshot {
        /// Optional snapshot label (default: timestamp)
        #[arg(long)]
        name: Option<String>,
        /// Analysis window in days (0 = all time)
        #[arg(long, default_value_t = 14)]
        days: u32,
    },
    /// Compare two snapshots (Before / After)
    Compare {
        /// Before snapshot label or JSON path
        before: String,
        /// After snapshot label or JSON path
        after: String,
        /// Write self-contained diff HTML report to this path
        #[arg(long)]
        out: Option<PathBuf>,
        /// Open generated diff HTML in the default browser
        #[arg(long)]
        open: bool,
    },
    /// Safely switch Antigravity plugin & MCP profiles with automatic backup/restore
    Preset {
        #[command(subcommand)]
        action: PresetCommands,
    },
}

#[derive(Debug, Subcommand)]
enum PresetCommands {
    /// Initialize editable presets.toml in the state directory
    Init,
    /// List available presets
    List,
    /// Show details of a preset
    Show {
        /// Preset name (minimal, dev, web, full, or custom)
        name: String,
    },
    /// Apply a preset (use --dry-run to preview safely)
    Apply {
        /// Preset name to apply
        name: String,
        /// Preview changes and token savings without modifying any files
        #[arg(long)]
        dry_run: bool,
        /// Skip interactive confirmation prompt
        #[arg(long, short = 'y')]
        yes: bool,
    },
    /// Restore config.json & mcp_config.json from a backup (defaults to latest)
    Restore {
        /// Backup name (e.g. backup-initial or backup-YYYYMMDD-HHMMSS)
        backup_name: Option<String>,
    },
}

fn main() {
    let cli = Cli::parse();
    let lang: Lang = cli.lang.into();
    let redact = !cli.no_redact;
    let state_dir = cli.state_dir.unwrap_or_else(default_state_dir);

    let days = match &cli.command {
        Some(Commands::Profile { days }) => *days,
        Some(Commands::Report { days, .. }) => *days,
        Some(Commands::Snapshot { days, .. }) => *days,
        _ => 14,
    };

    let mut cfg = ScanConfig::detect(days, redact);
    if let Some(p) = cli.gemini_dir {
        cfg.gemini_dir = Some(p);
    }
    if let Some(p) = cli.agents_dir {
        cfg.agents_dir = Some(p);
    }
    if let Some(p) = cli.orca_sessions_dir {
        cfg.orca_sessions_dir = Some(p);
    }
    if let Some(p) = cli.codex_dir {
        cfg.codex_dir = Some(p);
    }
    if let Some(p) = cli.claude_dir {
        cfg.claude_dir = Some(p);
    }

    match cli.command {
        Some(Commands::Audit) => {
            let report = run_audit(&cfg);
            if cli.json {
                print_json(&report);
            } else {
                print!("{}", terminal::render_audit(&report, lang));
            }
        }
        Some(Commands::Profile { .. }) => {
            let report = run_profile(&cfg);
            if cli.json {
                print_json(&report);
            } else {
                print!("{}", terminal::render_profile(&report, lang));
            }
        }
        Some(Commands::Report { out, open, .. }) => {
            let combined = build_combined(&cfg, lang);
            if let Some(out_path) = out {
                write_html_file(&html::render_html(&combined, lang), &out_path, open);
            }
            if cli.json {
                print_json(&combined);
            } else {
                print!("{}", terminal::render_summary(&combined, lang));
            }
        }
        Some(Commands::Snapshot { name, .. }) => {
            let combined = build_combined(&cfg, lang);
            match save_snapshot(&combined, name.as_deref(), &state_dir) {
                Ok((label, path)) => {
                    if cli.json {
                        print_json(&serde_json::json!({
                            "label": label,
                            "path": path.to_string_lossy(),
                            "fixed_tokens": combined.audit.total_estimated_tokens,
                            "lazy_potential_tokens": combined.audit.total_lazy_potential_tokens,
                            "cache_hit_rate": combined.profile.cache_hit_rate
                        }));
                    } else {
                        println!("Snapshot '{label}' saved to {}", path.display());
                    }
                }
                Err(e) => die(&e),
            }
        }
        Some(Commands::Compare {
            before,
            after,
            out,
            open,
        }) => {
            let b = load_snapshot(&before, &state_dir).unwrap_or_else(|e| die(&e));
            let a = load_snapshot(&after, &state_dir).unwrap_or_else(|e| die(&e));
            let cmp = compare_snapshots(&b, &a);
            if let Some(out_path) = out {
                write_html_file(&html::render_compare_html(&cmp, lang), &out_path, open);
            }
            if cli.json {
                print_json(&cmp);
            } else {
                print!("{}", terminal::render_compare(&cmp, lang));
            }
        }
        Some(Commands::Preset { action }) => {
            handle_preset(action, &cfg, &state_dir, lang, cli.json);
        }
        None => {
            let combined = build_combined(&cfg, lang);
            if cli.json {
                print_json(&combined);
            } else {
                print!("{}", terminal::render_summary(&combined, lang));
            }
        }
    }
}

fn handle_preset(
    action: PresetCommands,
    cfg: &ScanConfig,
    state_dir: &Path,
    lang: Lang,
    as_json: bool,
) {
    match action {
        PresetCommands::Init => match init_presets(state_dir) {
            Ok((path, created)) => {
                if as_json {
                    print_json(&serde_json::json!({ "path": path, "created": created }));
                } else if created {
                    println!("Initialized presets file at {}", path.display());
                } else {
                    println!("Presets file already exists at {}", path.display());
                }
            }
            Err(e) => die(&e),
        },
        PresetCommands::List => {
            let presets = load_presets(state_dir).unwrap_or_else(|e| die(&e));
            if as_json {
                print_json(&presets);
            } else {
                print!("{}", terminal::render_preset_list(&presets, lang));
            }
        }
        PresetCommands::Show { name } => {
            let presets = load_presets(state_dir).unwrap_or_else(|e| die(&e));
            let def = presets
                .presets
                .get(&name)
                .unwrap_or_else(|| die(&format!("Unknown preset '{name}'")));
            if as_json {
                print_json(def);
            } else {
                print!("{}", terminal::render_preset_show(&name, def, lang));
            }
        }
        PresetCommands::Apply { name, dry_run, yes } => {
            if !dry_run && !yes {
                let plan = plan_preset(cfg, state_dir, &name).unwrap_or_else(|e| die(&e));
                print!("{}", terminal::render_preset_plan(&plan, false, lang));
                if plan.changes.is_empty() {
                    return;
                }
                if !confirm_apply(lang) {
                    eprintln!("Aborted.");
                    return;
                }
            }
            let res = apply_preset(cfg, state_dir, &name, dry_run).unwrap_or_else(|e| die(&e));
            if as_json {
                print_json(&res);
            } else {
                print!("{}", terminal::render_preset_apply(&res, lang));
            }
        }
        PresetCommands::Restore { backup_name } => {
            match restore_backup(cfg, state_dir, backup_name.as_deref()) {
                Ok(restored) => {
                    if as_json {
                        print_json(&serde_json::json!({ "restored_backup": restored }));
                    } else {
                        println!("Restored configuration from backup '{restored}'.");
                    }
                }
                Err(e) => die(&e),
            }
        }
    }
}

fn confirm_apply(lang: Lang) -> bool {
    let prompt = if lang == Lang::Ja {
        "上記の内容で設定を更新しますか？ (自動バックアップを作成します) [y/N]: "
    } else {
        "Apply these configuration changes? (Automatic backup will be created) [y/N]: "
    };
    eprint!("{prompt}");
    let _ = io::stderr().flush();
    let mut input = String::new();
    if io::stdin().read_line(&mut input).is_ok() {
        matches!(input.trim().to_ascii_lowercase().as_str(), "y" | "yes")
    } else {
        false
    }
}

fn build_combined(cfg: &ScanConfig, lang: Lang) -> CombinedReport {
    let start = Instant::now();
    let audit = run_audit(cfg);
    let profile = run_profile(cfg);
    let prescriptions = generate_prescriptions(&audit, &profile, lang);
    CombinedReport {
        generated_at: Utc::now(),
        days: cfg.days,
        redacted: cfg.redact,
        audit,
        profile,
        prescriptions,
        total_elapsed_ms: start.elapsed().as_millis() as u64,
    }
}

fn print_json<T: serde::Serialize>(val: &T) {
    match json::to_pretty_json(val) {
        Ok(s) => println!("{s}"),
        Err(e) => die(&format!("JSON serialization error: {e}")),
    }
}

fn write_html_file(html_doc: &str, out_path: &Path, open: bool) {
    if let Some(parent) = out_path.parent()
        && !parent.as_os_str().is_empty()
        && let Err(e) = fs::create_dir_all(parent)
    {
        die(&format!("Failed to create output directory: {e}"));
    }
    if let Err(e) = fs::write(out_path, html_doc) {
        die(&format!("Failed to write HTML report to {}: {e}", out_path.display()));
    }
    eprintln!("HTML report written to: {}", out_path.display());

    if open {
        open_in_browser(out_path);
    }
}

fn open_in_browser(path: &Path) {
    #[cfg(target_os = "windows")]
    {
        let _ = Command::new("cmd")
            .args(["/C", "start", "", &path.to_string_lossy()])
            .spawn();
    }
    #[cfg(target_os = "macos")]
    {
        let _ = Command::new("open").arg(path).spawn();
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let _ = Command::new("xdg-open").arg(path).spawn();
    }
}

fn die(msg: &str) -> ! {
    eprintln!("Error: {msg}");
    std::process::exit(1);
}
