#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod autostart;
mod config;
mod icon;
mod providers;
mod report_text;
mod shortcut;
mod tray;
mod types;
mod ui;
mod win_util;

use chrono::Utc;
use windows::Win32::System::Console::{AttachConsole, ATTACH_PARENT_PROCESS};

#[derive(Debug, Default, PartialEq, Eq)]
struct CliArgs {
    help: bool,
    version: bool,
    quit: bool,
    json: bool,
    summary: bool,
    tokens: bool,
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
        let mut iter = args.into_iter();
        while let Some(raw) = iter.next() {
            let arg = raw.as_ref();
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
            match arg {
                "--help" | "-h" => parsed.help = true,
                "--version" | "-V" => parsed.version = true,
                "--quit" => parsed.quit = true,
                "--json" | "-j" => parsed.json = true,
                "--summary" | "-s" => parsed.summary = true,
                "--tokens" | "-t" => parsed.tokens = true,
                "--provider" | "-p" => {
                    let Some(next) = iter.next() else {
                        return Err(format!("Missing value for {arg} <query>."));
                    };
                    let val = next.as_ref();
                    if val.trim().is_empty() {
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
        Ok(parsed)
    }

    fn wants_cli_report(&self) -> bool {
        self.json || self.summary || self.tokens || self.provider.is_some()
    }
}

fn attach_parent_console() {
    unsafe {
        let _ = AttachConsole(ATTACH_PARENT_PROCESS);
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
  -j, --json                 Print full usage report as JSON
  -p, --provider <QUERY>     Filter CLI output by id, name, or account label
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

fn fetch_cli_report(provider_filter: Option<&str>) -> types::UsageReport {
    let cfg = config::AppConfig::load();
    let mut report = providers::fetch_all(
        &cfg.hidden_providers,
        &cfg.hidden_accounts,
        &cfg.hidden_profile_aliases,
    );
    report.providers.retain(|p| !cfg.is_snapshot_hidden(p));
    if let Some(query) = provider_filter {
        report_text::filter_report_by_provider(&report, query)
    } else {
        report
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
        let report = fetch_cli_report(cli.provider.as_deref());
        if cli.json {
            match serde_json::to_string_pretty(&report) {
                Ok(s) => println!("{s}"),
                Err(e) => {
                    eprintln!("Failed to serialize usage report: {e}");
                    std::process::exit(1);
                }
            }
            return;
        }
        let show_summary = cli.summary || !cli.tokens;
        if show_summary {
            println!("{}", report_text::format_cli_summary(&report, Utc::now()));
        }
        if cli.tokens {
            if show_summary {
                println!();
            }
            println!("{}", report_text::format_cli_tokens(&report));
        }
        return;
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
    fn cli_rejects_missing_provider_value_and_unknown_flags() {
        assert!(CliArgs::parse(["--provider"]).is_err());
        assert!(CliArgs::parse(["-p"]).is_err());
        assert!(CliArgs::parse(["--provider="]).is_err());
        assert!(CliArgs::parse(["--unknown-flag"]).is_err());
    }

    #[test]
    fn help_text_lists_all_documented_flags() {
        let help = help_text();
        for flag in [
            "--json",
            "--summary",
            "--tokens",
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
