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

use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED};
use windows::Win32::System::Console::{AttachConsole, ATTACH_PARENT_PROCESS};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();

    if args.iter().any(|a| a == "--json" || a == "-j") {
        unsafe {
            let _ = AttachConsole(ATTACH_PARENT_PROCESS);
        }
        let cfg = config::AppConfig::load();
        let mut report = providers::fetch_all(
            &cfg.hidden_providers,
            &cfg.hidden_accounts,
            &cfg.hidden_profile_aliases,
        );
        report.providers.retain(|p| !cfg.is_snapshot_hidden(p));
        match serde_json::to_string_pretty(&report) {
            Ok(s) => println!("{s}"),
            Err(e) => {
                eprintln!("Failed to serialize usage report: {e}");
                std::process::exit(1);
            }
        }
        return;
    }

    if args.iter().any(|a| a == "--quit") {
        if !tray::request_quit() {
            std::process::exit(1);
        }
        return;
    }

    if args.iter().any(|a| a == "--version" || a == "-V") {
        unsafe {
            let _ = AttachConsole(ATTACH_PARENT_PROCESS);
        }
        println!("hoversage {}", env!("CARGO_PKG_VERSION"));
        return;
    }

    if args
        .iter()
        .any(|a| a == "--install-shortcut" || a == "--uninstall-shortcut")
    {
        unsafe {
            let _ = AttachConsole(ATTACH_PARENT_PROCESS);
            if let Err(err) = CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok() {
                eprintln!("Could not initialize Windows shortcuts: {err}");
                std::process::exit(1);
            }
        }
        let install = args.iter().any(|a| a == "--install-shortcut");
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
                unsafe {
                    CoUninitialize();
                }
                std::process::exit(1);
            }
        }
        unsafe {
            CoUninitialize();
        }
        return;
    }

    // Launching Hoversage directly (e.g. from Windows Search or Start Menu) opens the app window.
    // Pass `--tray` / `--minimized` (used by Start with Windows) to start quietly in the tray.
    let start_in_tray = args
        .iter()
        .any(|a| a == "--tray" || a == "--minimized" || a == "--background");
    let keep_open = args.iter().any(|a| a == "--keep-open");
    let force_reduced_motion = args.iter().any(|a| a == "--reduced-motion");
    let open_on_start = !start_in_tray || keep_open || args.iter().any(|a| a == "--open");

    if let Err(err) = tray::run(tray::RunOptions {
        open_on_start,
        keep_open,
        force_reduced_motion,
    }) {
        unsafe {
            let _ = AttachConsole(ATTACH_PARENT_PROCESS);
        }
        eprintln!("Hoversage failed to start: {err}");
        std::process::exit(1);
    }
}
