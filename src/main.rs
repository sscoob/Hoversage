#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod autostart;
mod config;
mod history;
mod http;
mod icon;
mod providers;
mod report_text;
mod shortcut;
mod tray;
mod types;
mod ui;
mod win_util;
#[cfg(test)]
mod perf_bench;

use chrono::Utc;
use std::io::{self, IsTerminal, Write};
use windows::Win32::System::Console::{AttachConsole, ATTACH_PARENT_PROCESS};

#[derive(Debug, Default, PartialEq, Eq)]
struct CliArgs {
    help: bool,
    version: bool,
    quit: bool,
    json: bool,
    csv: bool,
    watch: Option<u64>,
    summary: bool,
    tokens: bool,
    resets: bool,
    history: bool,
    days: Option<usize>,
    out: Option<String>,
    hot: bool,
    provider: Option<String>,
    install_shortcut: bool,
    uninstall_shortcut: bool,
    start_in_tray: bool,
    open: bool,
    keep_open: bool,
    reduced_motion: bool,
}

impl CliArgs {
    fn parse<I, S>(args: I) -> Result<Self, String>
    where
        I: IntoIterator<Item = S>,
        S: AsRef<str>,
    {
        let mut parsed = Self::default();
        let mut iter = args.into_iter().peekable();
        while let Some(raw) = iter.next() {
            let arg = raw.as_ref();
            if arg == "--days" || arg.starts_with("--days=") {
                let next;
                let value = if let Some(value) = arg.strip_prefix("--days=") {
                    value
                } else {
                    next = iter.next().ok_or("Missing value for --days <N>.")?;
                    next.as_ref()
                };
                let days = value
                    .parse::<usize>()
                    .map_err(|_| "Expected a whole number for --days.")?;
                parsed.days = Some(days.clamp(1, 30));
                continue;
            }
            if let Some(val) = arg
                .strip_prefix("--provider=")
                .or_else(|| arg.strip_prefix("-p="))
            {
                if val.trim().is_empty() {
                    return Err("Missing value for --provider <query>.".into());
                }
                parsed.provider = Some(val.to_string());
                continue;
            }
            if let Some(value) = arg
                .strip_prefix("--watch=")
                .or_else(|| arg.strip_prefix("-w="))
            {
                parsed.watch = Some(watch_interval(value)?);
                continue;
            }
            if let Some(path) = arg
                .strip_prefix("--out=")
                .or_else(|| arg.strip_prefix("-o="))
            {
                if path.trim().is_empty() {
                    return Err("Missing value for --out <PATH>.".into());
                }
                parsed.out = Some(path.to_owned());
                continue;
            }
            match arg {
                "--history" | "-H" => parsed.history = true,
                "--out" | "-o" => {
                    let path = iter
                        .next_if(|s| !s.as_ref().starts_with('-') && !s.as_ref().trim().is_empty())
                        .ok_or("Missing value for --out <PATH>.")?;
                    parsed.out = Some(path.as_ref().to_owned());
                }
                "--hot" => parsed.hot = true,
                "--csv" => parsed.csv = true,
                "--watch" | "-w" => {
                    let value = iter.next_if(|next| {
                        !next.as_ref().starts_with('-')
                            || next
                                .as_ref()
                                .strip_prefix('-')
                                .is_some_and(|n| n.parse::<u64>().is_ok())
                    });
                    parsed.watch = Some(value.map_or(Ok(30), |v| watch_interval(v.as_ref()))?);
                }
                "--help" | "-h" => parsed.help = true,
                "--version" | "-V" => parsed.version = true,
                "--quit" => parsed.quit = true,
                "--json" | "-j" => parsed.json = true,
                "--summary" | "-s" => parsed.summary = true,
                "--tokens" | "-t" => parsed.tokens = true,
                "--resets" => parsed.resets = true,
                "--provider" | "-p" => {
                    let Some(next) = iter.next() else {
                        return Err(format!("Missing value for {arg} <query>."));
                    };
                    let val = next.as_ref();
                    if val.trim().is_empty() || val.starts_with('-') {
                        return Err(format!("Missing value for {arg} <query>."));
                    }
                    parsed.provider = Some(val.to_string());
                }
                "--install-shortcut" => parsed.install_shortcut = true,
                "--uninstall-shortcut" => parsed.uninstall_shortcut = true,
                "--tray" | "--minimized" | "--background" => parsed.start_in_tray = true,
                "--open" => parsed.open = true,
                "--keep-open" => parsed.keep_open = true,
                "--reduced-motion" => parsed.reduced_motion = true,
                _ if arg.starts_with('-') => {
                    return Err(format!(
                        "Unknown option: {arg}\nRun 'hoversage --help' for usage."
                    ));
                }
                _ => {
                    return Err(format!(
                        "Unexpected argument: {arg}\nRun 'hoversage --help' for usage."
                    ));
                }
            }
        }
        if parsed.install_shortcut && parsed.uninstall_shortcut {
            return Err("--install-shortcut cannot be combined with --uninstall-shortcut.".into());
        }
        let has_app_flag =
            parsed.start_in_tray || parsed.open || parsed.keep_open || parsed.reduced_motion;
        if parsed.quit
            && (parsed.wants_cli_report()
                || parsed.install_shortcut
                || parsed.uninstall_shortcut
                || has_app_flag)
        {
            return Err("--quit cannot be combined with other action or report options.".into());
        }
        if (parsed.install_shortcut || parsed.uninstall_shortcut)
            && (parsed.wants_cli_report() || has_app_flag)
        {
            return Err(
                "--install-shortcut/--uninstall-shortcut cannot be combined with report or window options."
                    .into(),
            );
        }
        if parsed.wants_cli_report() && has_app_flag {
            return Err("CLI report options cannot be combined with GUI launch options.".into());
        }
        if parsed.out.is_some() && parsed.watch.is_some() {
            return Err("--out cannot be combined with --watch.".into());
        }
        if parsed.days.is_some() && !parsed.history {
            return Err("--days requires --history.".into());
        }
        if parsed.resets
            && (parsed.json || parsed.csv || parsed.tokens || parsed.summary || parsed.history)
        {
            return Err("--resets cannot be combined with another report format.".into());
        }
        if parsed.history
            && (parsed.json || parsed.csv || parsed.tokens || parsed.summary || parsed.hot)
        {
            return Err("--history cannot be combined with another report format or --hot.".into());
        }
        if (parsed.csv && parsed.json)
            || ((parsed.csv || parsed.json) && (parsed.summary || parsed.tokens))
        {
            return Err("Choose one output format: --csv, --json, or --summary/--tokens.".into());
        }
        Ok(parsed)
    }

    fn wants_cli_report(&self) -> bool {
        self.history
            || self.resets
            || self.out.is_some()
            || self.csv
            || self.watch.is_some()
            || self.json
            || self.summary
            || self.tokens
            || self.hot
            || self.provider.is_some()
    }
}

fn watch_interval(value: &str) -> Result<u64, String> {
    value
        .parse::<u64>()
        .ok()
        .filter(|&s| s > 0)
        .map(|s| s.clamp(5, 3600))
        .ok_or_else(|| {
            format!("Invalid --watch interval '{value}': expected a positive number of seconds.")
        })
}

fn attach_parent_console() {
    use windows::Win32::Storage::FileSystem::{
        GetFileType, FILE_TYPE_CHAR, FILE_TYPE_DISK, FILE_TYPE_PIPE,
    };
    use windows::Win32::System::Console::{
        GetStdHandle, SetStdHandle, STD_ERROR_HANDLE, STD_OUTPUT_HANDLE,
    };
    unsafe {
        let saved: [_; 2] = [STD_OUTPUT_HANDLE, STD_ERROR_HANDLE].map(|kind| {
            let handle = GetStdHandle(kind).ok().filter(|&h| {
                !h.is_invalid()
                    && matches!(
                        GetFileType(h),
                        FILE_TYPE_PIPE | FILE_TYPE_DISK | FILE_TYPE_CHAR
                    )
            });
            (kind, handle)
        });
        if saved.iter().all(|(_, h)| h.is_some()) {
            return;
        }
        if AttachConsole(ATTACH_PARENT_PROCESS).is_ok() {
            for (kind, handle) in saved {
                if let Some(h) = handle {
                    let _ = SetStdHandle(kind, h);
                }
            }
        }
    }
}

fn help_text() -> String {
    format!(
        "\
hoversage {ver}
Live AI usage, quota, and local token monitor for Windows.

USAGE:
  hoversage [OPTIONS]

CLI OUTPUT:
  -s, --summary              Print compact active-provider summary
  -t, --tokens               Print token-consumption breakdown table
      --resets               List upcoming quota resets in local time, soonest first
  -H, --history              Print a daily token usage chart
      --days <N>             Local days for --history (default 7, clamped to 1-30, also --days=N)
  -o, --out <PATH>           Save report atomically (also --out=PATH, incompatible with --watch)
      --csv                  Export provider accounts as RFC-4180 CSV
  -w, --watch [SECS]         Refresh until Ctrl+C (default 30s, range 5-3600)
                             Also accepts --watch=SECS
  -j, --json                 Print full usage report as JSON
      --hot                  Only rate-limited, expired, error or >=70% used providers
  -p, --provider <QUERY>     Filter CLI output by id, name, account label, or nickname
                             (also supports --provider=<QUERY>)

APP & TRAY:
      --tray                 Start minimized in the system tray
      --open                 Open the dashboard window on launch
      --keep-open            Keep the dashboard open when losing focus
      --reduced-motion       Disable ambient animations
      --install-shortcut     Install Start Menu / Windows Search shortcut
      --uninstall-shortcut   Remove Start Menu / Windows Search shortcut
      --quit                 Signal a running Hoversage instance to exit

GENERAL:
  -V, --version              Print version information
  -h, --help                 Print this help message",
        ver = env!("CARGO_PKG_VERSION")
    )
}

fn fetch_cli_report(cli: &CliArgs) -> types::UsageReport {
    let cfg = config::AppConfig::load();
    // `--history` and standalone `--tokens` only use local token telemetry (zero network/subprocesses).
    let local_only = cli.history
        || (cli.tokens && !cli.summary && !cli.resets && !cli.json && !cli.csv && !cli.hot);
    let report = if local_only || cli.provider.is_some() {
        let ids = if !cli.history {
            if let Some(q) = cli.provider.as_deref() {
                let matched = providers::matching_provider_ids(
                    q,
                    &cfg.hidden_providers,
                    &cfg.account_nicknames,
                    local_only,
                );
                if matched.is_empty() {
                    // Fall back to all unhidden providers so runtime `account_label` / email queries still match.
                    let base: &[types::ProviderId] = if local_only {
                        providers::LOCAL_TOKEN_PROVIDERS
                    } else {
                        types::ProviderId::all()
                    };
                    base.iter()
                        .copied()
                        .filter(|id| !cfg.hidden_providers.contains(id))
                        .collect()
                } else {
                    matched
                }
            } else {
                providers::LOCAL_TOKEN_PROVIDERS
                    .iter()
                    .copied()
                    .filter(|id| !cfg.hidden_providers.contains(id))
                    .collect()
            }
        } else {
            providers::LOCAL_TOKEN_PROVIDERS
                .iter()
                .copied()
                .filter(|id| !cfg.hidden_providers.contains(id))
                .collect()
        };
        // Only record today's combined peak when all unhidden local-token providers were probed.
        let record_history = cli.history || cli.provider.is_none();
        providers::fetch_selected(
            &ids,
            &cfg.hidden_accounts,
            &cfg.hidden_profile_aliases,
            local_only,
            record_history,
        )
    } else {
        providers::fetch_all(
            &cfg.hidden_providers,
            &cfg.hidden_accounts,
            &cfg.hidden_profile_aliases,
        )
    };
    filter_cli_report(report, cli, &cfg)
}

fn filter_cli_report(
    mut report: types::UsageReport,
    cli: &CliArgs,
    cfg: &config::AppConfig,
) -> types::UsageReport {
    report.providers.retain(|p| !cfg.is_snapshot_hidden(p));
    report.apply_nicknames(&cfg.account_nicknames);
    if cli.history {
        // History matches stable account keys as well as the usual display fields.
        return report;
    }
    if cli.hot {
        report.providers.retain(report_text::is_attention_needed);
    }
    if let Some(query) = cli.provider.as_deref() {
        let q = query.trim().to_lowercase();
        if !q.is_empty() {
            report
                .providers
                .retain(|p| report_text::matches_provider(p, &q));
        }
    }
    report
}

fn write_cli_report(
    mut out: impl Write,
    cli: &CliArgs,
    report: &types::UsageReport,
    first: bool,
    terminal: bool,
) -> io::Result<()> {
    if cli.history {
        if let Some(seconds) = cli.watch {
            let updated = report
                .updated_at
                .with_timezone(&chrono::Local)
                .format("%H:%M:%S");
            writeln!(
                out,
                "Hoversage watch · every {seconds}s · updated {updated} · Ctrl+C to stop"
            )?;
        }
        writeln!(
            out,
            "{}",
            report_text::history_for_query(report, cli.provider.as_deref(), cli.days.unwrap_or(7))
        )?;
    } else if cli.csv {
        let csv = report_text::format_csv_report(report);
        let rows = if first || terminal {
            &csv
        } else {
            csv.split_once("\r\n").unwrap().1
        };
        write!(out, "{rows}")?;
    } else if cli.json {
        if cli.watch.is_some() && !terminal {
            serde_json::to_writer(&mut out, report)?;
        } else {
            serde_json::to_writer_pretty(&mut out, report)?;
        }
        writeln!(out)?;
    } else {
        if let Some(seconds) = cli.watch {
            let updated = report
                .updated_at
                .with_timezone(&chrono::Local)
                .format("%H:%M:%S");
            writeln!(
                out,
                "Hoversage watch · every {seconds}s · updated {updated} · Ctrl+C to stop"
            )?;
        }
        if cli.resets {
            writeln!(
                out,
                "{}",
                report_text::format_cli_resets(report, Utc::now())
            )?;
        }
        let show_summary = cli.summary || (!cli.tokens && !cli.resets);
        if show_summary {
            writeln!(
                out,
                "{}",
                report_text::format_cli_summary(report, Utc::now(), cli.hot)
            )?;
        }
        if cli.tokens {
            if show_summary {
                writeln!(out)?;
            }
            writeln!(out, "{}", report_text::format_cli_tokens(report))?;
        }
    }
    out.flush()
}

fn clear_watch_screen() {
    use std::io::Write;
    use windows::Win32::System::Console::{
        GetConsoleMode, GetStdHandle, SetConsoleMode, CONSOLE_MODE,
        ENABLE_VIRTUAL_TERMINAL_PROCESSING, STD_OUTPUT_HANDLE,
    };
    // Classic Windows consoles need VT processing while consuming the escape sequence.
    unsafe {
        let mut previous = CONSOLE_MODE::default();
        let Ok(handle) = GetStdHandle(STD_OUTPUT_HANDLE) else {
            return;
        };
        if GetConsoleMode(handle, &mut previous).is_err() {
            return;
        }
        let changed = !previous.contains(ENABLE_VIRTUAL_TERMINAL_PROCESSING);
        if changed && SetConsoleMode(handle, previous | ENABLE_VIRTUAL_TERMINAL_PROCESSING).is_err()
        {
            return;
        }
        print!("\x1b[2J\x1b[H");
        let _ = std::io::stdout().flush();
        if changed {
            let _ = SetConsoleMode(handle, previous);
        }
    }
}

fn main() {
    let cli = match CliArgs::parse(std::env::args().skip(1)) {
        Ok(parsed) => parsed,
        Err(msg) => {
            attach_parent_console();
            eprintln!("{msg}");
            std::process::exit(1);
        }
    };

    if cli.help {
        attach_parent_console();
        println!("{}", help_text());
        return;
    }

    if cli.version {
        attach_parent_console();
        println!("hoversage {}", env!("CARGO_PKG_VERSION"));
        return;
    }

    if cli.quit {
        if !tray::request_quit() {
            attach_parent_console();
            eprintln!("Timed out waiting for Hoversage to exit.");
            std::process::exit(1);
        }
        return;
    }

    if cli.install_shortcut || cli.uninstall_shortcut {
        attach_parent_console();
        let com_guard = match win_util::ComGuard::init_apartment() {
            Ok(guard) => guard,
            Err(err) => {
                eprintln!("Could not initialize Windows shortcuts: {err}");
                std::process::exit(1);
            }
        };
        let install = cli.install_shortcut;
        match shortcut::set_enabled(install) {
            Ok(()) => println!(
                "{}",
                if install {
                    "Start Menu / Windows Search shortcut installed."
                } else {
                    "Start Menu / Windows Search shortcut removed."
                }
            ),
            Err(e) => {
                eprintln!("Shortcut error: {e}");
                drop(com_guard);
                std::process::exit(1);
            }
        }
        return;
    }

    if cli.wants_cli_report() {
        attach_parent_console();
        let mut first = true;
        let terminal = io::stdout().is_terminal();
        loop {
            let report = fetch_cli_report(&cli);
            if cli.watch.is_some() && !first && terminal {
                clear_watch_screen();
            }
            if let Some(path) = &cli.out {
                let mut bytes = Vec::new();
                if let Err(err) = write_cli_report(&mut bytes, &cli, &report, true, false)
                    .and_then(|()| config::write_atomic(std::path::Path::new(path), &bytes))
                {
                    eprintln!("Could not write report to '{path}': {err}");
                    std::process::exit(1);
                }
                return;
            }
            if let Err(err) = write_cli_report(io::stdout().lock(), &cli, &report, first, terminal)
            {
                if err.kind() == io::ErrorKind::BrokenPipe {
                    return;
                }
                eprintln!("Could not write usage report: {err}");
                std::process::exit(1);
            }
            let Some(seconds) = cli.watch else { return };
            first = false;
            std::thread::sleep(std::time::Duration::from_secs(seconds));
        }
    }

    // Launching Hoversage directly (e.g. from Windows Search or Start Menu) opens the app window.
    // Pass `--tray` / `--minimized` (used by Start with Windows) to start quietly in the tray.
    let open_on_start = !cli.start_in_tray || cli.keep_open || cli.open;

    if let Err(err) = tray::run(tray::RunOptions {
        open_on_start,
        keep_open: cli.keep_open,
        force_reduced_motion: cli.reduced_motion,
    }) {
        attach_parent_console();
        eprintln!("Hoversage failed to start: {err}");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hot_filter_composes_with_provider_and_output_modes() {
        use types::{ProviderId, ProviderSnapshot, ProviderStatus, UsageReport};
        assert!(CliArgs::parse(["--hot"]).unwrap().wants_cli_report());
        assert!(CliArgs::parse(["--hot", "--history"]).is_err());
        let mut report = UsageReport::empty();
        for (id, status) in [
            (ProviderId::Claude, ProviderStatus::Connected),
            (ProviderId::Claude, ProviderStatus::Expired),
            (ProviderId::Codex, ProviderStatus::Error),
        ] {
            report.providers.push(ProviderSnapshot {
                id,
                status,
                name: id.display_name().into(),
                account_id: None,
                account_label: None,
                nickname: None,
                profile_aliases: None,
                plan: None,
                badge: None,
                bars: vec![],
                daily_tokens: Vec::new(),
                local_tokens: None,
                note: None,
                fetched_at: report.updated_at,
            });
        }
        for mode in [
            "--summary",
            "--tokens",
            "--csv",
            "--json",
            "--watch",
            "--out=file",
        ] {
            let cli = CliArgs::parse([mode, "--provider=claude", "--hot"]).unwrap();
            let filtered = filter_cli_report(report.clone(), &cli, &config::AppConfig::default());
            assert_eq!(filtered.providers.len(), 1);
            assert_eq!(filtered.providers[0].status, ProviderStatus::Expired);
            if cli.summary {
                let mut bytes = Vec::new();
                write_cli_report(&mut bytes, &cli, &filtered, true, false).unwrap();
                assert!(String::from_utf8(bytes).unwrap().contains("[expired]"));
            }
        }
    }

    #[test]
    fn reset_schedule_accepts_filters_watch_and_export() {
        assert!(CliArgs::parse(["--resets"]).unwrap().wants_cli_report());
        for format in ["--history", "--csv", "--json", "--tokens", "--summary"] {
            assert!(CliArgs::parse(["--resets", format]).is_err());
        }
        let cli = CliArgs::parse(["--resets", "--provider", "work", "--hot", "-w=15"]).unwrap();
        assert!(cli.resets && cli.hot);
        assert_eq!(cli.provider.as_deref(), Some("work"));
        assert_eq!(cli.watch, Some(15));
        let mut bytes = Vec::new();
        write_cli_report(&mut bytes, &cli, &types::UsageReport::empty(), true, false).unwrap();
        let text = String::from_utf8(bytes).unwrap();
        assert!(text.contains("every 15s"));
        assert!(text.contains("No upcoming quota resets."));
        assert!(!text.contains("Summary"));
        let export = CliArgs::parse(["--resets", "--out=schedule.txt"]).unwrap();
        assert!(export.resets);
        assert_eq!(export.out.as_deref(), Some("schedule.txt"));
    }

    #[test]
    fn reset_export_combines_nicknames_hot_and_hidden_account_filters() {
        let mut cfg = config::AppConfig::default();
        let mut report = types::UsageReport::empty();
        for (id, nickname, used) in [
            ("a", "Work", 80),
            ("b", "Work 2", 25),
            ("c", "Home", 90),
            ("d", "Work 3", 100),
        ] {
            cfg.set_account_nickname(&format!("claude:{id}"), nickname);
            let account = serde_json::json!({
                "id": "claude", "account_id": id, "name": format!("Profile {id}"),
                "status": "connected", "fetched_at": report.updated_at,
                "bars": [{
                    "label": "Session", "used_percent": used,
                    "resets_at": report.updated_at + chrono::Duration::hours(2),
                }]
            });
            report
                .providers
                .push(serde_json::from_value(account).unwrap());
        }
        cfg.hide_account(&report.providers[3]);
        for query in ["work", "Profile a"] {
            let cli =
                CliArgs::parse(["--resets", "--hot", "-p", query, "-o", "resets.txt"]).unwrap();
            let filtered = filter_cli_report(report.clone(), &cli, &cfg);
            let mut bytes = Vec::new();
            write_cli_report(&mut bytes, &cli, &filtered, true, false).unwrap();
            let text = String::from_utf8(bytes).unwrap();
            assert_eq!(text.lines().count(), 2, "{text}");
            assert!(
                text.contains("Claude Code (Work) · Session · 80% used"),
                "{text}"
            );
        }
    }

    #[test]
    fn cli_parses_flags_and_provider_forms() {
        let a = CliArgs::parse(["--summary", "--provider", "claude"]).unwrap();
        assert!(a.summary);
        assert_eq!(a.provider.as_deref(), Some("claude"));
        assert!(a.wants_cli_report());

        let b = CliArgs::parse(["-s", "-t", "-p", "codex"]).unwrap();
        assert!(b.summary && b.tokens);
        assert_eq!(b.provider.as_deref(), Some("codex"));

        let c = CliArgs::parse(["--json", "--provider=gemini_cli"]).unwrap();
        assert!(c.json);
        assert_eq!(c.provider.as_deref(), Some("gemini_cli"));

        let d = CliArgs::parse(["--tray", "--keep-open", "--reduced-motion"]).unwrap();
        assert!(d.start_in_tray && d.keep_open && d.reduced_motion);
        assert!(!d.wants_cli_report());
    }

    #[test]
    fn cli_parses_csv_and_optional_watch_interval() {
        let csv = CliArgs::parse(["--csv"]).unwrap();
        assert!(csv.csv && csv.wants_cli_report());
        for (args, expected) in [
            (vec!["--watch"], 30),
            (vec!["--watch=30"], 30),
            (vec!["-w", "42"], 42),
            (vec!["--watch", "1"], 5),
            (vec!["--watch=99999"], 3600),
        ] {
            let parsed = CliArgs::parse(args).unwrap();
            assert!(parsed.wants_cli_report());
            assert_eq!(parsed.watch, Some(expected));
        }
        let flags = CliArgs::parse(["--watch", "--tokens", "--provider", "work"]).unwrap();
        assert!(flags.tokens && flags.watch == Some(30));
        assert_eq!(flags.provider.as_deref(), Some("work"));
        assert!(CliArgs::parse(["--watch=oops"]).is_err());
        assert!(CliArgs::parse(["--watch", "oops"]).is_err());
        for args in [
            vec!["--watch=0"],
            vec!["-w", "0"],
            vec!["--watch", "-1"],
            vec!["-w=abc"],
        ] {
            assert!(CliArgs::parse(args)
                .unwrap_err()
                .contains("Invalid --watch interval"));
        }
        for format in ["--json", "--summary", "--tokens", "--csv"] {
            let cli = CliArgs::parse(["-w", format, "-p", "work"]).unwrap();
            let report = types::UsageReport::empty();
            let mut bytes = Vec::new();
            for first in [true, false] {
                write_cli_report(&mut bytes, &cli, &report, first, false).unwrap();
            }
            let text = String::from_utf8(bytes).unwrap();
            assert!(!text.contains('\x1b'));
            match format {
                "--csv" => assert_eq!(text, report_text::format_csv_report(&report)),
                "--json" => {
                    assert_eq!(text.lines().count(), 2);
                    assert!(text
                        .lines()
                        .all(|line| serde_json::from_str::<types::UsageReport>(line).is_ok()));
                }
                _ => assert!(!text.is_empty()),
            }
        }
        for args in [
            ["--csv", "--json"],
            ["--csv", "-s"],
            ["-j", "-t"],
            ["--provider", "--watch"],
        ] {
            assert!(CliArgs::parse(args).is_err());
        }
    }

    #[test]
    fn cli_rejects_missing_provider_value_and_unknown_flags() {
        assert!(CliArgs::parse(["--provider"]).is_err());
        assert!(CliArgs::parse(["-p"]).is_err());
        assert!(CliArgs::parse(["--provider="]).is_err());
        assert!(CliArgs::parse(["--unknown-flag"]).is_err());
    }

    #[test]
    fn history_days_validates_clamps_and_selects_the_latest_days() {
        for invalid in ["", "-1", "1.5", "three", "--csv"] {
            assert!(CliArgs::parse(["--history", "--days", invalid]).is_err());
            assert!(CliArgs::parse(["--history", &format!("--days={invalid}")]).is_err());
        }
        assert!(CliArgs::parse(["--history", "--days"]).is_err());
        assert!(CliArgs::parse(["--days=7"]).is_err());
        let mut report = types::UsageReport::empty();
        report.daily_tokens = (1..=30)
            .map(|d| (chrono::NaiveDate::from_ymd_opt(2026, 11, d as u32).unwrap(), d))
            .collect();
        for (arg, n) in [("0", 1), ("10", 10), ("30", 30), ("999", 30)] {
            let cli = CliArgs::parse(["--history", "--days", arg]).unwrap();
            assert_eq!(
                cli,
                CliArgs::parse([&format!("--days={arg}"), "-H"]).unwrap()
            );
            let mut out = Vec::new();
            write_cli_report(&mut out, &cli, &report, true, false).unwrap();
            let chart = String::from_utf8(out).unwrap();
            assert!(chart.is_ascii());
            assert_eq!(chart.lines().count(), n + 2);
            assert!(chart
                .lines()
                .nth(1)
                .unwrap()
                .starts_with(&format!("2026-11-{:02}", 31 - n)));
            assert!(chart.contains(&format!("{n}-day total:")));
        }
    }

    #[test]
    fn history_and_export_flags() {
        for flag in ["--history", "-H"] {
            assert!(CliArgs::parse([flag]).unwrap().wants_cli_report());
            for opt in ["--out", "-o"] {
                let args = CliArgs::parse([flag, opt, "my trend.txt"]).unwrap();
                assert!(args.history);
                assert_eq!(args.out.as_deref(), Some("my trend.txt"));
                assert_eq!(
                    CliArgs::parse([flag, &format!("{opt}=my trend.txt")]).unwrap(),
                    args
                );
                assert!(CliArgs::parse([opt]).is_err());
                assert!(CliArgs::parse([&format!("{opt}=")]).is_err());
                assert!(CliArgs::parse([opt, "--csv"]).is_err());
            }
        }
        assert!(CliArgs::parse(["--watch", "-o=file"])
            .unwrap_err()
            .contains("--watch"));
        assert!(CliArgs::parse(["--install-shortcut", "--uninstall-shortcut"]).is_err());
        assert!(CliArgs::parse(["--install-shortcut", "--summary"]).is_err());
        assert!(CliArgs::parse(["--summary", "--tray"]).is_err());
        assert!(CliArgs::parse(["--quit", "--summary"]).is_err());
        assert!(CliArgs::parse(["--history", "-j"]).is_err());
        let cli = CliArgs::parse(["--history", "--provider", "work"]).unwrap();
        let mut output = Vec::new();
        write_cli_report(&mut output, &cli, &types::UsageReport::empty(), true, false).unwrap();
        assert!(String::from_utf8(output)
            .unwrap()
            .starts_with("Daily tokens (7 days) - work"));

        let watch_hist = CliArgs::parse(["--history", "--watch=15"]).unwrap();
        let mut wh_out = Vec::new();
        write_cli_report(&mut wh_out, &watch_hist, &types::UsageReport::empty(), true, true)
            .unwrap();
        let wh_text = String::from_utf8(wh_out).unwrap();
        assert!(wh_text.starts_with("Hoversage watch · every 15s"));
        assert!(wh_text.contains("Daily tokens (7 days)"));
    }

    #[test]
    fn help_text_lists_all_documented_flags() {
        let help = help_text();
        for flag in [
            "--resets",
            "--history",
            "--days",
            "--out",
            "--csv",
            "--watch",
            "--json",
            "--summary",
            "--tokens",
            "--hot",
            "--provider",
            "--tray",
            "--open",
            "--keep-open",
            "--reduced-motion",
            "--install-shortcut",
            "--uninstall-shortcut",
            "--quit",
            "--version",
            "--help",
        ] {
            assert!(help.contains(flag), "missing {flag} in help:\n{help}");
        }
    }
}
