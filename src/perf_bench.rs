use crate::config::{AccentColor, AppConfig, PercentDisplay, ThemeMode, TokenPeriod};
use crate::icon::{self, IconFrame};
use crate::providers;
use crate::report_text;
use crate::types::{
    ProviderId, ProviderSnapshot, ProviderStatus, TokenSummary, UsageBar, UsageReport,
};
use crate::ui::renderer::{bench_render_dc, bench_render_hwnd, D2dRenderer, UiState, ViewMode};
use chrono::{Duration, Local, Utc};
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::time::Instant;
use windows::Win32::UI::WindowsAndMessaging::DestroyIcon;

fn stats_us(mut samples: Vec<u128>) -> (f64, u128, u128, u128) {
    samples.sort_unstable();
    let n = samples.len().max(1);
    let mean = samples.iter().sum::<u128>() as f64 / n as f64;
    let p50 = samples[n / 2];
    let p95 = samples[((n * 95) / 100).min(n - 1)];
    let min = samples[0];
    (mean, p50, p95, min)
}

fn build_rich_report() -> UsageReport {
    let now = Utc::now();
    let today = Local::now().date_naive();
    let days: Vec<(chrono::NaiveDate, u64)> = (0..30)
        .rev()
        .map(|d| {
            let day = today - Duration::days(d);
            (day, ((30 - d) as u64) * 420_000 + 150_000)
        })
        .collect();

    let mk = |id: ProviderId,
              aid: Option<&str>,
              label: Option<&str>,
              pct1: f64,
              pct2: Option<f64>,
              tok_today: u64| ProviderSnapshot {
        id,
        account_id: aid.map(str::to_owned),
        account_label: label.map(str::to_owned),
        nickname: None,
        profile_aliases: None,
        name: label.unwrap_or_else(|| id.display_name()).to_owned(),
        status: if pct1 >= 100.0 {
            ProviderStatus::RateLimited
        } else {
            ProviderStatus::Connected
        },
        plan: Some("Max 5x".into()),
        badge: None,
        bars: {
            let mut b = vec![UsageBar {
                window_seconds: None,
                label: "5h Session".into(),
                used_percent: pct1,
                resets_at: Some(now + Duration::minutes(42)),
                detail: None,
            }];
            if let Some(p2) = pct2 {
                b.push(UsageBar {
                    window_seconds: None,
                    label: "7d Weekly".into(),
                    used_percent: p2,
                    resets_at: Some(now + Duration::hours(38)),
                    detail: None,
                });
            }
            b
        },
        daily_tokens: days.clone(),
        local_tokens: (tok_today > 0).then_some(TokenSummary {
            today_tokens: tok_today,
            week_tokens: tok_today * 5,
            month_tokens: tok_today * 18,
            today_sessions: 4,
        }),
        note: None,
        fetched_at: now,
    };

    UsageReport {
        providers: vec![
            mk(ProviderId::Claude, Some("personal"), Some("Claude Personal"), 88.0, Some(62.0), 3_420_000),
            mk(ProviderId::Claude, Some("work"), Some("Claude Work"), 41.0, Some(28.0), 1_240_000),
            mk(ProviderId::Codex, Some("main"), Some("Codex Main"), 74.0, Some(51.0), 2_180_000),
            mk(ProviderId::Antigravity, Some("ag1"), Some("Antigravity Pro"), 96.0, Some(35.0), 1_650_000),
            mk(ProviderId::GeminiCli, None, None, 22.0, None, 640_000),
            mk(ProviderId::Copilot, None, None, 58.0, Some(19.0), 0),
            mk(ProviderId::Cursor, None, None, 67.0, None, 0),
            mk(ProviderId::Kiro, None, None, 31.0, None, 0),
            mk(ProviderId::OpenRouter, None, None, 44.0, None, 0),
            mk(ProviderId::DeepSeek, None, None, 12.0, None, 0),
            mk(ProviderId::MistralVibe, None, None, 0.0, None, 480_000),
            mk(ProviderId::OpenCode, None, None, 0.0, None, 310_000),
        ],
        daily_tokens: days,
        updated_at: now,
    }
}

#[test]
#[ignore = "run explicitly with --release -- --ignored --nocapture"]
fn run_all_benchmarks() {
    println!("=== HOVERSAGE INTERNAL MICROBENCHMARKS (RELEASE) ===");

    // 1. Direct2D rendering benchmarks (static leaked fixtures for 'static UiState)
    let report: &'static UsageReport = Box::leak(Box::new(build_rich_report()));
    let mut cfg_box = Box::new(AppConfig {
        theme: ThemeMode::Dark,
        accent: AccentColor::Cyan,
        token_period: TokenPeriod::Today,
        ambient_motion: true,
        ..Default::default()
    });
    cfg_box.hidden_accounts.insert("claude:nonexistent".into());
    cfg_box.pinned_accounts.insert("claude:personal".into());
    let config: &'static AppConfig = Box::leak(cfg_box);

    let mut renderer = D2dRenderer::new().expect("D2dRenderer::new");

    let mk_ui = |view: ViewMode, intro_t: f32, time: f32, hover: Option<(f32, f32)>, scroll_y: f32| UiState {
        report,
        config,
        view,
        is_refreshing: false,
        autostart_enabled: true,
        shortcut_enabled: true,
        window_active: true,
        dragging_scrollbar: false,
        scroll_y,
        hover_point: hover,
        pressed_action: None,
        focused_action: None,
        hot_only: false,
        filter_active: false,
        filter_query: "",
        rename: None,
        open_t: 5.0,
        intro_t,
        time,
        sync_pulse_t: None,
        reduced_motion: false,
        flash: None,
    };

    // 1a. Hardware HWND Dashboard (settled, 96 DPI, 200 frames)
    let hw_dash = bench_render_hwnd(&mut renderer, 416, 700, 96.0, 200, |i| {
        mk_ui(ViewMode::Dashboard, 5.0, 10.0 + i as f32 * 0.016, None, 0.0)
    });
    let (m, p50, p95, min) = stats_us(hw_dash);
    println!("d2d_hwnd_dashboard_settled_96dpi: mean={m:.1}us p50={p50}us p95={p95}us min={min}us");

    // 1b. Hardware HWND Dashboard (144 DPI = 624x1050, settled, 200 frames)
    let hw_dash_hi = bench_render_hwnd(&mut renderer, 624, 1050, 144.0, 200, |i| {
        mk_ui(ViewMode::Dashboard, 5.0, 10.0 + i as f32 * 0.016, None, 0.0)
    });
    let (m, p50, p95, min) = stats_us(hw_dash_hi);
    println!("d2d_hwnd_dashboard_settled_144dpi: mean={m:.1}us p50={p50}us p95={p95}us min={min}us");

    // 1c. Hardware HWND Dashboard (animating intro/bar tweens, 200 frames)
    let hw_anim = bench_render_hwnd(&mut renderer, 416, 700, 96.0, 200, |i| {
        let t = (i % 45) as f32 * 0.016;
        mk_ui(ViewMode::Dashboard, t, 10.0 + i as f32 * 0.016, Some((180.0, 220.0)), 0.0)
    });
    let (m, p50, p95, min) = stats_us(hw_anim);
    println!("d2d_hwnd_dashboard_animating_96dpi: mean={m:.1}us p50={p50}us p95={p95}us min={min}us");

    // 1d. Hardware HWND History 30d with hover (200 frames)
    let hw_hist = bench_render_hwnd(&mut renderer, 416, 700, 96.0, 200, |i| {
        let hx = 40.0 + ((i % 30) as f32) * 11.0;
        mk_ui(ViewMode::History, 5.0, 10.0 + i as f32 * 0.016, Some((hx, 180.0)), 0.0)
    });
    let (m, p50, p95, min) = stats_us(hw_hist);
    println!("d2d_hwnd_history_hover_96dpi: mean={m:.1}us p50={p50}us p95={p95}us min={min}us");

    // 1e. Hardware HWND Settings scrolled (200 frames)
    let hw_set = bench_render_hwnd(&mut renderer, 416, 700, 96.0, 200, |i| {
        mk_ui(ViewMode::Settings, 5.0, 10.0 + i as f32 * 0.016, Some((200.0, 320.0)), 220.0)
    });
    let (m, p50, p95, min) = stats_us(hw_set);
    println!("d2d_hwnd_settings_scrolled_96dpi: mean={m:.1}us p50={p50}us p95={p95}us min={min}us");

    // 1f. Software DC Dashboard (layered/translucent path, 96 DPI, 100 frames)
    let dc_dash = bench_render_dc(&mut renderer, 416, 700, 96.0, 100, |i| {
        mk_ui(ViewMode::Dashboard, 5.0, 10.0 + i as f32 * 0.016, None, 0.0)
    });
    let (m, p50, p95, min) = stats_us(dc_dash);
    println!("d2d_dc_dashboard_settled_96dpi: mean={m:.1}us p50={p50}us p95={p95}us min={min}us");

    // 2. Icon rasterization (32x32 tray spinner + 48x48 window icon)
    let mut tray_times = Vec::with_capacity(500);
    for i in 0..500 {
        let frame = IconFrame {
            fill: 0.72,
            peak: Some(84.0),
            spin: Some((i % 16) as f32 / 16.0),
            glow: 0.4,
            accent: AccentColor::Cyan,
        };
        let t0 = Instant::now();
        let hicon = icon::create_tray_icon(frame).unwrap();
        let dt = t0.elapsed().as_micros();
        unsafe {
            let _ = DestroyIcon(hicon);
        }
        tray_times.push(dt);
    }
    let (m, p50, p95, min) = stats_us(tray_times);
    println!("icon_tray_32x32_spin: mean={m:.1}us p50={p50}us p95={p95}us min={min}us");

    let mut win_times = Vec::with_capacity(300);
    for i in 0..300 {
        let peak = Some(((i % 100) as f64) + 0.5);
        let t0 = Instant::now();
        let hicon = icon::create_window_icon(48, AccentColor::Cyan, peak).unwrap();
        let dt = t0.elapsed().as_micros();
        unsafe {
            let _ = DestroyIcon(hicon);
        }
        win_times.push(dt);
    }
    let (m, p50, p95, min) = stats_us(win_times);
    println!("icon_window_48x48: mean={m:.1}us p50={p50}us p95={p95}us min={min}us");

    // 3. Synthetic realistic 20 MB Claude JSONL + 10 MB Codex JSONL (cold + 5-line append)
    let bench_dir = std::env::temp_dir().join(format!("hs_perf_bench_{}", std::process::id()));
    let claude_dir = bench_dir.join("claude").join("proj_a");
    let codex_dir = bench_dir.join("codex").join("2026").join("12").join("26");
    let _ = fs::create_dir_all(&claude_dir);
    let _ = fs::create_dir_all(&codex_dir);

    let today = Local::now().date_naive();
    let ts_now = Utc::now().format("%Y-%m-%dT%H:%M:%SZ").to_string();
    let pad_blob = "x".repeat(4000); // Realistic assistant content/tool diff blob

    let claude_file = claude_dir.join("session_big.jsonl");
    {
        let mut f = fs::File::create(&claude_file).unwrap();
        // ~20 MB: ~4800 lines (~4.2 KB each: 50% assistant with usage + big content, 50% user/tool noise)
        for i in 0..2400usize {
            writeln!(
                f,
                r#"{{"type":"assistant","timestamp":"{ts_now}","sessionId":"sess-bench-1","message":{{"id":"msg_{i}","role":"assistant","content":[{{"type":"text","text":"{pad_blob}"}}],"usage":{{"input_tokens":1200,"output_tokens":340,"cache_creation_input_tokens":500,"cache_read_input_tokens":8000}}}}}}"#
            )
            .unwrap();
            writeln!(
                f,
                r#"{{"type":"user","timestamp":"{ts_now}","sessionId":"sess-bench-1","message":{{"role":"user","content":"{pad_blob}"}}}}"#
            )
            .unwrap();
        }
        f.flush().unwrap();
    }
    let claude_mb = fs::metadata(&claude_file).unwrap().len() as f64 / (1024.0 * 1024.0);

    let t0 = Instant::now();
    let s1 = providers::bench_scan_claude(&bench_dir.join("claude"), today);
    let claude_cold_ms = t0.elapsed().as_secs_f64() * 1000.0;

    // Warm cache hit (unchanged file)
    let t0 = Instant::now();
    let s1_hit = providers::bench_scan_claude(&bench_dir.join("claude"), today);
    let claude_hit_us = t0.elapsed().as_micros();
    assert_eq!(s1.today_tokens, s1_hit.today_tokens);

    // Append 5 new lines to the 20 MB file (simulating active coding session!)
    {
        let mut f = OpenOptions::new().append(true).open(&claude_file).unwrap();
        for i in 2400..2405usize {
            writeln!(
                f,
                r#"{{"type":"assistant","timestamp":"{ts_now}","sessionId":"sess-bench-1","message":{{"id":"msg_{i}","role":"assistant","content":[{{"type":"text","text":"new line"}}],"usage":{{"input_tokens":100,"output_tokens":50,"cache_creation_input_tokens":0,"cache_read_input_tokens":500}}}}}}"#
            )
            .unwrap();
        }
        f.flush().unwrap();
    }
    let t0 = Instant::now();
    let s2 = providers::bench_scan_claude(&bench_dir.join("claude"), today);
    let claude_append_ms = t0.elapsed().as_secs_f64() * 1000.0;
    assert_eq!(s2.today_tokens, s1.today_tokens + 5 * 650);
    println!(
        "jsonl_claude_{claude_mb:.1}MB: cold={claude_cold_ms:.2}ms ({:.0} MB/s) cache_hit={claude_hit_us}us append_5lines={claude_append_ms:.3}ms tokens={}",
        claude_mb / (claude_cold_ms / 1000.0),
        s2.today_tokens
    );

    let codex_file = codex_dir.join("rollout-bench.jsonl");
    {
        let mut f = fs::File::create(&codex_file).unwrap();
        let mut running = 0u64;
        for i in 0..1200usize {
            running += 2500;
            writeln!(
                f,
                r#"{{"timestamp":"{ts_now}","type":"event_msg","payload":{{"type":"token_count","info":{{"total_token_usage":{{"total_tokens":{running}}}}},"rate_limits":{{"primary":{{"used_percent":42.5,"window_minutes":300,"resets_at":1798300000}},"secondary":{{"used_percent":18.0,"window_minutes":10080,"resets_at":1798800000}}}}}}}}"#
            )
            .unwrap();
            writeln!(
                f,
                r#"{{"timestamp":"{ts_now}","type":"response_item","payload":{{"id":"item_{i}","content":"{pad_blob}{pad_blob}"}}}}"#
            )
            .unwrap();
        }
        f.flush().unwrap();
    }
    let codex_mb = fs::metadata(&codex_file).unwrap().len() as f64 / (1024.0 * 1024.0);

    let t0 = Instant::now();
    let c1 = providers::bench_scan_codex(&bench_dir.join("codex"), today);
    let codex_cold_ms = t0.elapsed().as_secs_f64() * 1000.0;

    {
        let mut f = OpenOptions::new().append(true).open(&codex_file).unwrap();
        let running = 1200 * 2500 + 5000;
        writeln!(
            f,
            r#"{{"timestamp":"{ts_now}","type":"event_msg","payload":{{"type":"token_count","info":{{"total_token_usage":{{"total_tokens":{running}}}}},"rate_limits":{{"primary":{{"used_percent":43.0,"window_minutes":300,"resets_at":1798300000}}}}}}}}"#
        )
        .unwrap();
        f.flush().unwrap();
    }
    let t0 = Instant::now();
    let c2 = providers::bench_scan_codex(&bench_dir.join("codex"), today);
    let codex_append_ms = t0.elapsed().as_secs_f64() * 1000.0;
    assert_eq!(c2.today_tokens, c1.today_tokens + 5000);
    println!(
        "jsonl_codex_{codex_mb:.1}MB: cold={codex_cold_ms:.2}ms ({:.0} MB/s) append_1line={codex_append_ms:.3}ms tokens={}",
        codex_mb / (codex_cold_ms / 1000.0),
        c2.today_tokens
    );

    let _ = fs::remove_dir_all(&bench_dir);

    // 4. Config parse, UsageReport clone, report_text hot loops
    let cfg_json = serde_json::to_string_pretty(config).unwrap();
    let t0 = Instant::now();
    for _ in 0..2000 {
        let parsed = AppConfig::from_json_str(&cfg_json);
        std::hint::black_box(parsed.refresh_interval_secs);
    }
    println!(
        "config_from_json_str_2000x: {:.2}ms ({:.2}us/op)",
        t0.elapsed().as_secs_f64() * 1000.0,
        t0.elapsed().as_secs_f64() * 1_000_000.0 / 2000.0
    );

    let t0 = Instant::now();
    for _ in 0..2000 {
        let cloned = report.clone();
        std::hint::black_box(cloned.providers.len());
    }
    println!(
        "usage_report_clone_2000x: {:.2}ms ({:.2}us/op)",
        t0.elapsed().as_secs_f64() * 1000.0,
        t0.elapsed().as_secs_f64() * 1_000_000.0 / 2000.0
    );

    let mut report_new = report.clone();
    report_new.providers[0].bars[0].used_percent = 95.0;
    let t0 = Instant::now();
    for _ in 0..2000 {
        let cr = report_text::crossings(
            &[70.0, 90.0],
            report,
            &report_new,
            &config.hidden_providers,
            &config.hidden_accounts,
        );
        let tt = report_text::tooltip(
            report,
            &config.hidden_providers,
            &config.hidden_accounts,
            PercentDisplay::Used,
            false,
        );
        let sm = report_text::format_cli_summary(report, Utc::now(), false);
        let csv = report_text::format_csv_report(report);
        std::hint::black_box((cr.len(), tt.len(), sm.len(), csv.len()));
    }
    println!(
        "report_text_bundle_2000x: {:.2}ms ({:.2}us/op)",
        t0.elapsed().as_secs_f64() * 1000.0,
        t0.elapsed().as_secs_f64() * 1_000_000.0 / 2000.0
    );
}
