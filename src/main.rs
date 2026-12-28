use chrono::Utc;
use clap::{Parser, Subcommand, ValueEnum};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Instant;
use tokenlens::core::audit::run_audit;
use tokenlens::core::models::{CombinedReport, Lang};
use tokenlens::core::prescribe::generate_prescriptions;
use tokenlens::core::profile::run_profile;
use tokenlens::core::ScanConfig;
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
    /// X-ray per-turn fixed costs (rules, skills, plugins, MCP schemas)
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
}

fn main() {
    let cli = Cli::parse();
    let lang: Lang = cli.lang.into();
    let redact = !cli.no_redact;

    let days = match &cli.command {
        Some(Commands::Profile { days }) => *days,
        Some(Commands::Report { days, .. }) => *days,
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
                write_html_report(&combined, &out_path, lang, open);
            }
            if cli.json {
                print_json(&combined);
            } else {
                print!("{}", terminal::render_summary(&combined, lang));
            }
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
        Err(e) => {
            eprintln!("JSON serialization error: {e}");
            std::process::exit(1);
        }
    }
}

fn write_html_report(report: &CombinedReport, out_path: &Path, lang: Lang, open: bool) {
    if let Some(parent) = out_path.parent()
        && !parent.as_os_str().is_empty()
            && let Err(e) = fs::create_dir_all(parent) {
                eprintln!("Failed to create output directory: {e}");
                std::process::exit(1);
            }
    let html_doc = html::render_html(report, lang);
    if let Err(e) = fs::write(out_path, html_doc) {
        eprintln!("Failed to write HTML report to {}: {e}", out_path.display());
        std::process::exit(1);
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
