#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod autostart;
mod config;
mod icon;
mod providers;
mod report_text;
mod tray;
mod types;
mod ui;

use windows::Win32::System::Console::{AttachConsole, ATTACH_PARENT_PROCESS};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();

    if args.iter().any(|a| a == "--json" || a == "-j") {
        unsafe {
            let _ = AttachConsole(ATTACH_PARENT_PROCESS);
        }
        let report = providers::fetch_all(&config::AppConfig::load().hidden_providers);
        match serde_json::to_string_pretty(&report) {
            Ok(s) => println!("{}", s),
            Err(e) => eprintln!("Failed to serialize usage report: {}", e),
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

    let open_on_start = args.iter().any(|a| a == "--open");
    let keep_open = args.iter().any(|a| a == "--keep-open");
    let force_reduced_motion = args.iter().any(|a| a == "--reduced-motion");

    if let Err(err) = tray::run(tray::RunOptions {
        open_on_start: open_on_start || keep_open,
        keep_open,
        force_reduced_motion,
    }) {
        unsafe {
            let _ = AttachConsole(ATTACH_PARENT_PROCESS);
        }
        eprintln!("Hoversage failed to start: {}", err);
    }
}
