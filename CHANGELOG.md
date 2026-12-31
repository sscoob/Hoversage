# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.29.2] - 2026-12-31

### Fixed

- **Shared-workspace Codex accounts no longer collapse into one card** — Keyed Codex multi-account deduplication in `src/providers/codex.rs` on `(chatgpt_user_id / sub, account_id)` instead of `account_id` alone (since `account_id` is a workspace/organization ID shared across all members of a ChatGPT Edu/Team/Enterprise workspace), and included `organizationUuid` alongside `accountUuid` in `src/providers/claude.rs` for multi-org Claude seats. Fixes distinct accounts in the same workspace (e.g., two Edu seats) being merged as aliases.

## [0.29.1] - 2026-12-31

### Fixed

- **Expired / `loginEnded` Claude & Codex accounts no longer vanish** — Keyed multi-account discovery in `src/providers/claude.rs` and `src/providers/codex.rs` by stable account identity (`accountUuid` / `account_id`, falling back to token or profile metadata) instead of requiring a non-empty `accessToken`, and returned `Expired` (preserving `plan`, `last_good` unexpired bars, and local `projects/`/`sessions/` token totals) whenever `.credentials.json` or `auth.json` has an active account record whose `accessToken` was cleared (such as Claude Code's `loginEnded: "time_limit"`). Prevents default or secondary accounts from disappearing from the Dashboard, Settings, Total Tokens, and `last_good.json` when a session times out alongside another profile.

## [0.29.0] - 2026-12-28

### Security

- **WinHTTP proxy bypass, TLS 1.2+ floor & parser hardening** — Routed loopback requests (`127.0.0.0/8`, `localhost`, `[::1]`, `[::ffff:127.0.0.0/8]`) through a dedicated `WINHTTP_ACCESS_TYPE_NO_PROXY` session in `src/http.rs` so local Antigravity probes cannot fail or leak `x-codeium-csrf-token` through system/PAC/VPN proxies. Enforced `TLS 1.2 | TLS 1.3` on WinHTTP sessions, restricted request header values to non-empty printable ASCII/tab, preserved IPv6 brackets in `parse_url` while rejecting backslashes and malformed multi-colon authorities, enforced total-timeout clamping before `WinHttpReceiveResponse`, skipped reading 4 MiB error bodies on `>= 400` responses, and released idle WinHTTP sessions at the end of `providers::fetch_selected`.
- **Consistent local path validation across env vars & `PATH`** — Applied `t3::is_safe_local_path` (rejecting UNC paths, device paths, relative paths, and `..` traversal) to `PATH` and env lookups in `copilot.rs`, `gemini.rs`, `kiro.rs`, `antigravity.rs`, and `localdb.rs`, and switched Copilot OAuth directory discovery to cached Known Folders (`config_dir`/`data_local_dir`).

### Fixed

- **Timezone-aware, panic-safe log caches** — Guarded `LogCache` disk deserialization against invalid `SystemTime` nanoseconds/overflow, oversized `head_len`, and `parsed_offset > len` so corrupt `scan_*.json` files can never panic inside `Once`; invalidated local-date caches automatically on Windows timezone changes across `logs.rs` (`DISK_CACHE_VERSION = 2`), `gemini.rs`, `cline.rs`, `vibe.rs`, and `roo.rs`; trimmed oversized disk caches newest-first instead of silently dropping writes forever.
- **Provider fallback, serde & persistence edge cases** — Split Copilot's `gh` CLI cache into `Unavailable` vs `Rejected` so 401/403 backoffs return `Expired` without wiping `last_good` or double-spawning `gh.exe`; reused cached `t3` `settings.json` entries on transient read/parse failures; let Antigravity outages flow through `finish_probe`/`with_last_good` to preserve `plan`, `fetched_at`, and 6-hour staleness while clamping loaded bars and preserving local-only/signed-in standalone states; eliminated remaining `serde_json::Value` DOM allocations in `codex.rs`/`antigravity.rs`, tolerated non-string IDs in `claude.rs`, handled `0` totals in `codex.rs`/`vibe.rs`, cached valid zero-token Cline session files, and preserved pending async config saves when synchronous `AppConfig::save()` fails.
- **Multi-monitor DPI, shell lifecycle & build hygiene** — Resolved per-monitor DPI via `GetDpiForMonitor` in `position_and_resize`, `WM_WINDOWPOSCHANGING`, and `WM_MOVING`; keyed window icons by DPI-scaled `GetSystemMetricsForDpi` sizes and refreshed them on `WM_DPICHANGED`/`ToggleAutoHide`; updated `WM_DISPLAYCHANGE`, `WM_SETTINGCHANGE` (`SPI_SETWORKAREA`), and `TIMER_SOON_ID` (queuing if busy); flushed pending saves and unregistered hotkeys on panic/exit; expanded `is_cargo_target_exe` for target triples and custom profiles; added `winhttp.dll`/`iphlpapi.dll` to MSVC `/DELAYLOAD`; honored `CARGO_TARGET_DIR` with atomic staged replacement in `install.ps1`.

### Changed

- **UI polish, draggable scrollbar, keyboard UX & text-layout caching** — Keyed `TextLayoutCache` by `(format, quantized width, quantized height)` to eliminate `SetMaxWidth` thrashing and added `draw_text_uncached` for animated/blinking/tooltip strings; stopped unfocused Search/Rename 2 Hz caret wakeups, wasted 2.4s post-open repaints when provider icons are enabled, and header aura jumps between sweeps; fixed Light-mode pace tick and unfilled threshold tick contrast; added clickable/draggable overlay scrollbar, smooth History Top Account hover/press animations, grouped thousands in copied History totals, single-click expand / double-click collapse on cards, `AltGr`-safe keyboard shortcuts, `Ctrl+V` paste and `Delete`/`Left`/`Right`/`Home` in Rename, and `Ctrl+V` + `Up`/`Down`/`PgUp`/`PgDn` scrolling while Search is active.

## [0.28.0] - 2026-12-27

### Changed

- **Native WinHTTP & ultra-lean binary (`-37.6%` size, `-69.9%` crates)** — Replaced `ureq` (`rustls`/`ring`/`webpki-roots`/`idna`/`flate2`), `dirs`, and `base64` with a zero-dependency native Windows WinHTTP client (`src/http.rs`, OS SChannel TLS 1.3, HTTP/2 multiplexing, native gzip/deflate decompression, automatic proxy/direct detection, idle session release), `OnceLock`-cached `SHGetKnownFolderPath` helpers, native `GetExtendedTcpTable` loopback listener discovery (replacing `netstat.exe`), a pure-Rust RFC 1950/1951 PNG encoder in `build.rs` for HiDPI `.ico` frames (`.rsrc` shrunk to 11 KB), MSVC `/DELAYLOAD` for `d2d1.dll`/`dwrite.dll`/`ole32.dll`/`oleaut32.dll`, and `opt-level = "z"` (keeping `serde_json` and `memchr` at `opt-level = 3`). Release executable shrank from `3,244,032 B` (`3.094 MiB`, 103 crates) to `2,024,960 B` (`1.931 MiB`, 31 crates, 5 direct deps); `--version` cold startup dropped `26.35 ms -> 17.21 ms`.
- **SIMD incremental log tailing, persisted disk caches & smart CLI (`225x` faster `--history`, `131x` faster `--tokens`, `79x` faster `--provider claude`, `4.6x` faster `--json`)** — Upgraded `logs.rs` with AVX2/SSE2 `memchr::memmem::Finder`, incremental byte-offset tailing verified via prefix head hashing, persisted disk scan caches (`%LOCALAPPDATA%\Hoversage\scan_*.json`), cached `LocalDayTable::for_today`, fast ASCII RFC 3339 parsing, and zero-DOM borrowed serde structs (`claude.rs`, `codex.rs`, `antigravity.rs`). Replaced Antigravity's deep 48,000-file tree walk with direct `O(conversations)` `<brain>/<conv>/.system_generated/logs/transcript*.jsonl` lookup, pruned Codex `YYYY/MM/DD` date folders, skipped `codex::fetch_monthly` on personal plans, overlapped local scans with API calls via `std::thread::scope`, cached `t3` settings, `gh.exe`, Cursor SQLite auth, regional balance hosts, and single-pass `localdb.rs` SQL queries, short-circuited unset balance API providers inline, and routed `--history`/`--tokens` to parallel local-only scans and `--provider` to pre-filtered targets.
- **Direct2D text-layout caching & analytic SDF icon rasterizer (`3.06x` faster D2D frames, `4.4x` faster icons)** — Added two-generation device-independent `IDWriteTextLayout` and text-width caches (`DrawTextLayout` replacing `DrawText`), cached DPI and Dashboard header stats, horizontal rect clamping for bar sheen sweeps (replacing per-bar `PushAxisAlignedClip`), viewport-culled synchronized diagonal sheen waves (`8.5s` cycle), and a 1-sample/pixel analytic SDF anti-aliased icon renderer writing directly into `CreateDIBSection` bits with a cached zero mask and 24-slot tray `HICON` cache. Settled 96 DPI Dashboard rendering dropped `2.76 ms -> 0.90 ms` (`p50 0.88 ms`); 32x32 tray spinner icon dropped `355 us -> 89.5 us`; 48x48 window icon dropped `503 us -> 113.9 us`.
- **Zero-waste Win32 event loop & core data structures (`41.5x` less `--tray` CPU, `0.0 ms` idle tray CPU, `23.5x` less `--open` startup CPU)** — Lazily initialized `D2dRenderer` so `--tray` never loads `d2d1.dll`/`dwrite.dll` until opened (`9.62 MB` private RAM), eliminated duplicate back-to-back startup refreshes, paused ambient repaints completely when unfocused (`0.0%` background CPU; focused steady CPU down `4.85x`), gated `TIMER_TICK_ID` to Dashboard, coalesced async config saves, switched `daily_tokens` to `Vec<(NaiveDate, u64)>` (`6.83x` faster `UsageReport::clone`), added fast-path `AppConfig::from_json_str` (`3.62x` faster), cached `History::load_cached`/`update`, and eliminated hot-loop allocations in `report_text.rs` (`3.93x` faster).

## [0.27.1] - 2026-12-26

### Fixed

- **PowerToys Always On Top & FancyZones compatibility (blank/blue-box window fix)** — Stopped forcing `WS_EX_LAYERED` at 100% opacity so Direct2D's `ID2D1HwndRenderTarget` no longer turns blank/transparent under Windows 11 DWM overlays; when translucent float opacity (`< 100%`) is enabled, Hoversage now uses the officially supported GDI-backed Direct2D DC render path (`BitBlt`) and cleanly recreates its target on `WS_EX_LAYERED` transitions.
- **Preserved external Always On Top & locked window bounds** — Passed `SWP_NOZORDER` on refresh/DPI resizes and stopped overwriting `DWMWA_BORDER_COLOR` on every refresh so Hoversage no longer unpins or fights PowerToys Always On Top; handled `WM_WINDOWPOSCHANGING` to prevent external `SetWindowPos` calls (e.g. FancyZones) from stretching Hoversage beyond its fixed 416 DIP width; added `WM_DWMCOMPOSITIONCHANGED` and `WM_SHOWWINDOW` recovery repaints.

## [0.27.0] - 2026-12-25

### Changed

- **Luminous Hardware Craft & Monochrome+1-Accent Discipline** — Added an ambient top header wash, two-layer Light-mode card elevation shadows, harmonious tinted top specular rims on urgent cards, smooth rounded semantic card borders (replacing flat left stripes), a dead-centered vertical divider separating header tools from window controls, calm monochrome active header/footer pills, crisp vector `< Back` and Settings `⌄` picker chevrons, and 24px smooth opaque-lipped scroll edge scrims with improved Dark scrollbar visibility.
- **Editorial Hero Typography & 1-Emblem Card Alignment** — Promoted the Total Tokens readout to a commanding `21.5pt Bold` hero display numeral paired with an elevated monochrome `Today | 7d | 30d` segmented thumb and a cleanly divided `7d trend` footer strip; aligned provider icons flush with quota bars below with knockout-ring presence pips and left-gutter hover collapse chevrons; cleaned redundant `.0K`/`.0M` UI decimals; split bar readouts into bold primary percentages + calm muted secondary reset/pace details; matched urgent reset chip tint to crimson at `>= 95%`; added `↗` affordance to live console links (`Mistral Vibe`).
- **Jewel-Like Progress Meters & Pixel-Snapped Pace Markers** — Upgraded quota bars to smooth cached horizontal Direct2D linear gradients (`bar_accent`, `bar_warn`, `bar_danger`) with top micro-sheen, critical ambient glow, minimum visible capsule width at `<= 5%` remaining, and razor-sharp pixel-snapped `2px` in-track pace ticks.
- **Flagship 30-Day Token History & Leaderboard** — Upgraded 30-day columns to flat-bottomed, top-rounded vertical gradient bars with single-focus hover (dimming Today when inspecting past days), anchored floating micro-tooltips with subtle drop shadows, crisp midpoint date ticks, three baseline-aligned `15.5pt Bold` KPI columns (`30d Total`, `Daily Avg`, `Peak · <Date>`), authentic provider icons in `TOP ACCOUNTS · 30 DAYS`, and comparative bar scaling relative to the #1 account.
- **Hardware-Grade Settings & Refreshed README Preview** — Switched ON toggle thumbs to crisp pure white in both Dark and Light modes, replaced offline-looking provider dots with real monochrome provider icons + live presence pips, rendered all active Settings dropdown values in primary ink with `⌄` chevrons, renamed `Keys ?` to `? Shortcuts`, standardized single-space middots, and refreshed `assets/preview.png`.

## [0.26.0] - 2026-12-25

### Changed

- **Elevated visual cohesion & typography** — Routed Settings and Shortcuts containers through `draw_card_shell` (matching Dashboard/History Dark specular hairlines and Light elevation), upgraded the keyboard focus ring to a crisp `1.5px` accent outline (removing the duplicate nested `SetTokenPeriod` focus stroke), pixel-aligned 1px horizontal dividers with `FillRectangle`, matched the inner window border radius (`8 DIP`) and `DWMWA_BORDER_COLOR` to Windows 11 `DWMWCP_ROUND` and `Palette::border`, and enabled ellipsis trimming on `fmt_pill` and `fmt_section`.
- **Clearer Settings hierarchy & discoverability** — Visually dimmed `Alert Sound` and `Alert Levels` when `Limit Alerts` is off, added plain-English footer hints for every Settings row, smoothly faded Dashboard footer pills during long flash messages instead of popping them out, and kept pace-ETA hover readouts right-aligned without jumping or changing weight.
- **Direct2D, timer & tray performance** — Replaced 8 banded scroll-fade fills with 2 cached `ID2D1LinearGradientBrush` fills, switched History's dashed daily-average line to a single cached `ID2D1StrokeStyle` draw call, avoided running the 100 Hz animation timer across the 1.74s static flash hold plateau (`next_wake_ms`), stopped `TIMER_TICK_ID` while hidden or minimized (eliminating 2,880 idle wakeups/day), quantized `IconFrameKey` at 68ms spinner cadence, skipped invisible copy-icon draws, and used `Cow<'_, str>` for card header badges.
- **Lazy log canonicalization & batched Vibe cache** — Avoided `fs::canonicalize` on regular directories/files in `logs.rs` until a symlink is encountered (and capped recent files at 4,096), and batched `Vibe` session cache lookups/writes under two locks instead of per-file locking.

### Fixed

- **Win32 input, focus & window lifecycle** — Fixed a permanent mouse-capture leak on click-drag-cancel (`WM_MOUSELEAVE` no longer drops `pressed_action` while captured; guarded `ReleaseCapture` with `GetCapture() == hwnd`), handled `WM_NCMOUSEMOVE`/`WM_NCMOUSELEAVE` so the bottom resize grip stays visible across the resize border and translucent windows don't flicker on the header, wrapped `wnd_proc` in `catch_unwind` to avoid FFI unwinds/ghost tray icons, guarded `hide_popup` against synchronous `WM_ACTIVATE` re-entrancy, transferred foreground rights via `AllowSetForegroundWindow` on single-instance relaunch, signaled all Hoversage windows in `--quit`, used system HiDPI icon metrics (`SM_CXICON`/`SM_CXSMICON`), and cleared `WM_SETICON` before destroying window icons.
- **Search, keyboard Tab scroll & provider refresh** — Made the header Search button toggle search/filter off when active and auto-blurred empty `filter_active` when clicking non-filter controls; snapped kinetic scroll during keyboard `Tab`/`Shift+Tab` pagination so focus advances on the first press; cleared `BarRow`/`AccountTrend` hover states on viewport culling; triggered refresh when unhiding stale/`NotDetected` providers in `ToggleProviderVisibility`.
- **Provider bugs & security hardening** — Stopped Copilot `gh.exe` 401/403 token failures from looping forever (backing off on dead tokens and mapping OAuth 401/403 to `Expired`), reported `ProviderStatus::RateLimited` when all Antigravity/Gemini quota pools hit 100%, snapshotted pre-existing Antigravity daemon discovery files before spawning `agy` to prevent stale-PID CSRF leaks, sanitized untrusted bar labels in Antigravity/Kiro/MiniMax, fixed T3 `config.homePath` being shadowed by hashed userdata dirs, fixed Vibe's JSONL pre-filter dropping camelCase token keys (`"okens"`), stopped empty Cline VS Code extension dirs from clobbering standalone spend/notes, fixed Kilo's stale `"No usage in the last 7 days"` note on 30d-only DB + free-model extension merges, bounded file reads with `.take(limit + 1)` across `mod.rs`/`roo.rs`/`vibe.rs`/`gemini.rs`, evicted corrupt/empty Gemini chats and rejected OAuth tokens while enforcing `is_absolute()` on env roots, attached a Windows Job Object to `kiro::refresh`, mapped Cursor legacy `/api/usage` 401/403 to `Expired`, preserved `> NUL`/`2> NUL` (`FILE_TYPE_CHAR`) in CLI console attachment, rejected conflicting CLI shortcut/report/GUI flag combos, guarded `UsageBar::pace_label` with `saturating_add`, and fixed `AppConfig` partial-recovery `hotkey_preset` fallback.

## [0.25.0] - 2026-12-24

### Added

- **Interactive 30-day History accounts** — Clicking or activating a `TOP ACCOUNTS · 30 DAYS` row copies that account's 30-day token total and share to the clipboard, with full keyboard focus and footer hint support.
- **Focused-card quick copy (`C`)** — Pressing `C` while any provider card is focused copies that account's summary (documented in Shortcuts and footer hints).
- **Complete keyboard scroll navigation** — `Tab` and `Shift+Tab` now scroll smoothly into off-screen Dashboard cards and Settings rows instead of skipping straight to the footer or header.
- **Complete footer action hints & snooze feedback** — Added missing hover/focus hints for usage/console links, token window tabs, History CSV export, Shortcuts, and Top Accounts rows, plus confirmation toasts for tray `Snooze Alerts (1h)` / `Unsnooze Alerts`.

### Changed

- **More comfortable card collapse & header clamping** — Widened card collapse targets to cover the chevron, status dot, and provider icon; clamped the Dashboard brand/status pill and sub-view titles against the header button strip so narrow widths never overlap.
- **Toggleable History (`T`) & cleaner empty chart** — Pressing `T` now toggles Token History open/closed (matching `S` and `?`), and empty 30-day charts omit the `"Today · 0"` readout over the empty message.
- **Performance optimizations** — Switched `LogCache::collect` to `Arc<T>` (eliminating per-poll deep clones in Claude, Codex, and Antigravity), parsed `AppConfig` JSON in a single pass, cached Dashboard today-token totals per invalidation cycle, and fast-pathed solid interior pixels in 4×4 supersampled tray/window icons.

### Fixed

- **Win32 & CLI reliability** — Released mouse capture and cleared pending UTF-16 surrogates on `hide_popup` / view switches / filter exit; added a 5-attempt `OpenClipboard` retry loop; synced window icon gauge fill updates and prevented caching failed GDI creations; refreshed stale unhidden accounts immediately; added the watch header to `--history --watch` and rejected conflicting `--install-shortcut`/`--uninstall-shortcut` and `--quit` CLI flag combinations.
- **Provider edge cases & hardening** — Prevented symlink cycles and double-counting in `LogCache::recent`; assigned `gh.exe` to a Windows Job Object to prevent timeout hangs in Copilot; mapped Google OAuth HTTP 400 `invalid_grant` to `Expired` with cache eviction and retry in Antigravity; fixed Kilo extension merge overwriting free-model summaries, dropping dual spend, or failing on DB errors; mapped JSON auth codes (`401`/`403`/`1001`) to `"Account access denied"` in balance providers; preserved Cline VS Code extension tokens when offline/expired; capped Gemini chat cache at 4,096 newest sessions.

## [0.24.0] - 2026-12-23

### Added

- **One-click empty-state recovery** — Empty dashboard, Hot Only, and search-no-match views now include clickable recovery pills (`Show all accounts`, `Turn off Hot`, `Clear search`, `Open Settings`, and `Refresh`) with dedicated keyboard-focusable actions.
- **Settings provider count & one-click restore** — The Settings `PROVIDERS` header now displays live/shown counts and reveals a `Show all` pill whenever any provider or account is hidden.
- **30-day History daily average benchmark & row hover** — Added a dashed daily-average guideline linked to a matching `-- Daily Avg` legend swatch, rounded 30-day bar caps, vertical stat dividers, and hover highlights on Top Accounts rows (compact totals at rest, exact grouped counts on hover).

### Changed

- **Unified sub-view navigation** — Added the top-left `‹ Back` header button to Settings and Shortcuts (matching Token History) and removed the redundant footer `Done` button.
- **Elevated card depth, status cues & typography** — Added subtle top specular hairlines in Dark mode, soft grounded elevation in Light mode, left-edge status accent strips on urgent/problem cards (`Limit hit`, `Expired`, `Error`, `Cached`), crisp warm-amber urgent reset chips, clean `Segoe UI SemiBold` quota readouts, and soft top/bottom scroll edge fade masks.
- **Modular refactor & hot-path cleanup** — Extracted 30-day Token History rendering and formatting into `src/ui/renderer/history.rs` with offscreen contributor culling, and unified `draw_brand`'s live-count and peak-usage scan into a single pass.

### Tests

- Added renderer coverage for empty-state recovery hit zones, unified `‹ Back` sub-view headers, and Settings `Show all` restoration (`206` unit tests + `2` CLI integration tests = `208` total).

## [0.23.0] - 2026-12-23

### Added

- **Dashboard search and keyboard navigation** — Click the magnifier or press `/` or `Ctrl+F` to find an account. Search shows the match count. Press `Tab` to focus the first visible card or `Shift+Tab` to return to the magnifier.
- **Contextual hints** — Hover or focus controls to see their actions and shortcuts in the footer. The 7-day trend now links visibly to 30-day Token History.

### Changed

- **Dashboard and sheets** — Increased text contrast, made quota labels explicit, and added clearer empty states, Settings headings, and History chart guides with a highlighted day on hover.
- **Rendering** — Reused the dashboard order across animation frames, skipped offscreen Settings rows and card text, and limited ambient repaints to 25 fps. Settings now groups accounts in one buffer.
- **Gemini CLI** — Reused parsed chat data across refreshes without copying each session’s token history.

### Fixed

- Search opens at the top even on long dashboards. `Esc` also clears Hot Only when the search text is empty.
- Switching token periods refits the dashboard when the summary changes height. Collapsed cached quotas retain their status.

### Tests

- Expanded coverage for search focus, cached dashboard paints, Settings clipping, idle animations, and Gemini chat cache updates. The suite now includes 205 unit tests and 2 CLI integration tests.

## [0.22.1] - 2026-12-21

### Fixed

- **Multi-Account T3 Code `setupMode: "existing"` (`config.homePath`) Discovery (`providers/t3.rs`, `providers/codex.rs`, `providers/claude.rs`):**
  - `t3::discover_profiles` now discovers enabled T3 Code provider instances configured with `config.homePath` / `config.configDir` (including `~/` expansion) even when no hashed `~/.t3/userdata/providers/<driver>/` directory exists — immediately detecting multi-account Codex and Claude Code setups like `Codex JOSHUA` (`~/.codex-joshua`).
  - Added `t3::primary_display_name()` so when multiple accounts exist, the default account displays its T3 Code `displayName` (e.g. `Codex ME` alongside `Codex JOSHUA`).
- **Test Coverage:** Expanded test suite to `197` unit tests + `2` CLI integration tests (`199` total).

## [0.22.0] - 2026-12-21

### Added

- **Custom Account Nicknames & Inline Rename (`config.rs`, `types.rs`, `renderer.rs`, `tray.rs`, `report_text.rs`, `main.rs`):**
  - Added `account_nicknames` persistence (trimmed, control-char stripped, 40-char Unicode-safe cap, sanitized on load) with a sleek Direct2D inline rename bar triggered via **Card Right-Click -> Rename Account...** or `F2` on a focused card (`Enter` saves, empty restores default, `Esc` cancels; documented in `?`).
  - Applied nicknames consistently across dashboard cards, Settings account list, Total Tokens share legend, History Top Contributors, hover tooltips, Windows alerts, and CLI output (`--summary`, `--tokens`, `--csv`, `--resets`, and `--provider <QUERY>` matching both nickname and original name).
- **Alert Sound Toggle & 1-Hour Alert Snooze (`config.rs`, `tray.rs`, `renderer.rs`, `Cargo.toml`):**
  - Added animated **Alert Sound** toggle under **Settings -> Alerts** playing a zero-dep native Windows chime (`MessageBeep`) when enabled on threshold crossings.
  - Added in-memory **Snooze Alerts (1h)** / **Unsnooze Alerts (XXm left)** in the tray right-click menu, muting notifications and sound with automatic expiry and zero background timers.
- **CLI `--resets` Chronological Reset Schedule (`main.rs`, `report_text.rs`):**
  - Added `hoversage --resets` (compatible with `--provider`, `--hot`, `--watch`, and `--out`) listing all upcoming quota resets soonest-first with countdown, local wall-clock time, `% used`, and burn-rate pace ETA.
- **Test Coverage:** Expanded test suite to `196` unit tests + `2` CLI integration tests (`198` total).

## [0.21.0] - 2026-12-20

### Added

- **Burn-Rate & Time-to-Limit (TTL) Prediction (`types.rs`, `renderer.rs`, `report_text.rs`):**
  - Added `UsageBar::projected_exhaustion_secs()` calculating linear burn-rate ETA on windowed bars (`5h`/`7d`/`30d`) with `>= 5m` elapsed that are projected to hit `100%` before reset (ignoring sustainable pace, non-time credit bars, and invalid inputs).
  - Appends `· ~Xh Ym at pace` to Direct2D usage bar hover tooltips and `(~Xh Ym at pace)` in CLI `--summary` output.
- **Interactive 30-Day Token History Sheet (`ViewMode::History`) & CLI `--days <N>` (`renderer.rs`, `tray.rs`, `history.rs`, `main.rs`, `report_text.rs`, `providers/mod.rs`):**
  - Added `ViewMode::History` accessible via `T` (Theme cycling moved to `Shift+T`), clicking the 7-day sparkline strip in the Total Tokens card, or tray menu -> **Token History (30d)**.
  - Displays a 30-day GPU Direct2D bar chart with hover readouts (`Dec 14 · 312.4M` / `Today · ...`), 30d Total / Daily Avg / Peak Day stats, Top 6 Contributors breakdown bars, and a footer **Export 30d CSV** button (`hoversage-history-YYYYMMDD-HHMMSS.csv`).
  - Added `--days <N>` / `--days=<N>` (default `7`, clamped `1..=30`) for `hoversage --history`.
- **Native Win32 Right-Click Context Menu on Provider Cards (`tray.rs`, `renderer.rs`):**
  - Right-clicking any provider card in the dashboard opens a native Win32 popup menu with **Pin/Unpin to Top**, **Copy Summary**, **Open Usage Dashboard**, **Collapse/Expand Card**, **Hide Account**, and **Refresh Now** (with RAII `DestroyMenu` cleanup).
- **Test Coverage:** Expanded test suite to `190` tests (`+9` new tests across `types.rs`, `history.rs`, `main.rs`, `report_text.rs`, `tray.rs`, `renderer.rs`, and `tests/cli_capture.rs`).

## [0.20.0] - 2026-12-19

### Added

- **Streaming / Incremental Parallel Provider Refresh (`providers/mod.rs`, `tray.rs`):**
  - Added `fetch_all_streaming` running provider probes in parallel and streaming partial merged `UsageReport` updates to the UI (coalesced at ~150ms) so fast local and API providers appear almost immediately instead of waiting on slower headless probes.
  - Finalizes `last_good.json`, stale-account pruning, daily history persistence, and Windows limit alert checks strictly once on final completion — preventing duplicate notifications or premature `is_refreshing` clears.
- **Per-Account 7-Day Token History, Inline Card Sparklines & `--history --provider` (`history.rs`, `types.rs`, `renderer.rs`, `anim.rs`, `main.rs`, `report_text.rs`):**
  - Upgraded `daily_tokens.json` with full backward-compatible migration from `v0.18.0` flat format to track both combined daily totals and per-account monotonic daily totals (30-day retention, file-locked atomic writes).
  - Rendered whisper-thin inline 7-bar sparklines right beside each provider card's token summary line (Dark/Light, Standard/Compact) with smooth accent hover highlighting and live day + token readouts (`Today · 47.0M`, `Dec 17 · 12.4M`), settling cleanly to `0%` idle CPU.
  - Extended `hoversage --history --provider <QUERY>` to filter and aggregate the 7-day ASCII trend chart for matching providers/accounts.
- **Multi-Monitor Magnetic Edge Snapping & Instant Corner Docking (`win_util.rs`, `tray.rs`, `config.rs`, `renderer.rs`):**
  - Added DPI-aware 14-DIP magnetic edge snapping with 12-DIP margins on the active monitor work area during window drag.
  - Added instant corner-dock shortcuts (`Ctrl+1` bottom-right, `Ctrl+2` top-right, `Ctrl+3` top-left, `Ctrl+4` bottom-left, `Ctrl+0` reset auto-fit) with top-dock anchor tracking, toast confirmation, and `?` Shortcuts sheet documentation.
- **Test Coverage:** Expanded test suite to `180` unit tests + `1` CLI capture integration test (`181` total).

## [0.19.0] - 2026-12-19

### Added

- **Configurable Alert Threshold Presets (`config.rs`, `report_text.rs`, `tray.rs`, `renderer.rs`):**
  - Added `AlertPreset` (`Standard` `80 / 95 / 100%`, `Early` `70 / 90 / 100%`, `Critical` `90 / 95 / 100%`, `Exhausted` `100% only`) with an **Alert Levels** cycling pill under **Settings -> Alerts** and matching quota bar threshold ticks.
- **"Hot Only" Focus Mode (`H` Shortcut, Filter Pill & Tray Menu):**
  - Added shared `is_attention_needed()` filter (rate-limited, expired, error, or `>= 70%` used) toggleable via `H`, the `Hot` filter bar pill, or tray right-click **Show Hot Only**, complete with an `All limits are cool` empty state and `?` Shortcuts sheet entry.
- **Interactive 7-Day Sparkline Hover Readout (`renderer.rs`, `anim.rs`, `tray.rs`):**
  - Hovering any of the 7 sparkline bars inside the Total Tokens card smoothly highlights that bar in the active accent color and swaps the micro-label live to the hovered day's exact readout (e.g. `Today · 68.9M` / `Dec 17 · 142.3M`), settling cleanly to `0%` idle CPU.
- **CLI `--hot` Attention Filter (`main.rs`, `report_text.rs`):**
  - Added `--hot` flag filtering `--summary`, `--tokens`, `--csv`, `--json`, `--watch`, and `--out` to attention-needed providers (`>= 70%`, rate-limited, expired, or error).

### Fixed

- **Expired Sign-In Visibility (`types.rs`, `providers/mod.rs`):** Added explicit `Expired` status handling so cache fallback no longer masks expired sign-ins.
- **Test Coverage:** Expanded test suite to `170` unit tests + `1` CLI capture integration test (`171` total).

## [0.18.1] - 2026-12-19

### Fixed

- **Antigravity Stuck on `Cached` with `agy.exe 1.6.1+` (`providers/antigravity.rs`):**
  - `agy.exe 1.6.1+` began writing CSRF-protected `daemon/cli_<port>.json` discovery files and rejecting unauthenticated local RPCs with `401 Unauthorized`, while checking `AGY_CLI_FORCE_FILE_TOKEN_STORAGE=1` for per-profile file storage.
  - Added fast-path reuse of already-running T3 Code profile `cli_*.json` / `hub_*.json` daemons with `owns_listener` + CSRF + `expected_email` verification (<50ms when already running).
  - Updated headless `spawn_agy_quota` to set both `AGY_CLI_FORCE_FILE_TOKEN_STORAGE=1` and `AGY_ACP_FORCE_FILE_TOKEN_STORAGE=1` (and remove both in standalone mode), read `cli_<port>.json` for the child PID's CSRF token, fall back cleanly for older `agy` versions, and delete its ephemeral discovery file on exit.
  - Added exact `window_seconds` (`5h` / `7d`) to `summary_bars` and included `window_seconds` in `bars_eq`, dropping full 5-account live sync from 76s (4 stuck on Cached) to ~10s with all 5 accounts live (`[ok]`).
- **Test Coverage:** Expanded test suite to `165` unit tests + `1` CLI capture integration test (`166` total).

## [0.18.0] - 2026-12-19

### Added

- **Rolling 30-Day Daily Token History (`src/history.rs`, `providers/mod.rs`, `types.rs`):**
  - Persists monotonic per-day combined token totals (`YYYY-MM-DD -> u64`) to `daily_tokens.json` with atomic writes, 30-day automatic retention pruning, corruption recovery, unchanged-write skipping, and a lock guarding concurrent CLI and tray refreshes.
- **7-Day Daily Token Sparkline in Total Tokens Card (`src/ui/renderer.rs`):**
  - Renders a crisp 7-bar mini sparkline inside the Total Tokens card (today's bar highlighted in the active accent color, prior 6 days in minimal monochrome, hidden cleanly when all 7 days are zero) with exact height symmetry in both Standard and Compact modes across Dark & Light themes.
- **CLI `--history` Trend Chart & `--out <PATH>` Atomic Export (`src/main.rs`, `src/report_text.rs`):**
  - Added `--history` / `-H` to print a 7-day ASCII daily token trend chart with 7-day total and daily average.
  - Added `--out <PATH>` / `-o <PATH>` (and `--out=<PATH>`) to write `--json`, `--csv`, `--summary`, `--tokens`, or `--history` atomically to a file (rejecting invalid `--out` + `--watch` combinations with exit code `1`).
- **GUI Quick CSV Snapshot (`Ctrl+S` + Tray Menu) (`src/tray.rs`, `src/ui/renderer.rs`):**
  - Press `Ctrl+S` (or click **Export CSV Snapshot** in the tray right-click menu) to atomically save a timestamped `hoversage-YYYYMMDD-HHMMSS.csv` snapshot to Downloads (fallback Desktop) with toast feedback; documented in the `?` Shortcuts sheet.
- **Test Coverage:** Expanded test suite to `164` unit tests + `1` CLI capture integration test (`165` total).

## [0.17.1] - 2026-12-18

### Fixed

- **Taskbar & Window Class Icon (`tray.rs`):** Switched window class registration from `WNDCLASSW` (which left `hIcon` null) to `WNDCLASSEXW` loading Hoversage's embedded Resource `#1` into both `hIcon` and `hIconSm` at native system metrics (`SM_CXICON` / `SM_CXSMICON`), fixing the generic Windows default white-window icon on the Windows 11 taskbar.
- **Release CLI Pipe Capture & `--watch` Edge Cases (`main.rs`, `tests/cli_capture.rs`):** Preserved redirected stdout/stderr pipes and files in release builds (`windows_subsystem = "windows"`) without `AttachConsole` clobbering them, added strict `--watch` interval validation (`--watch=abc`, `--watch=0`) with non-zero exit codes, and added an end-to-end integration test (`tests/cli_capture.rs`).
- **Quota Pace Accuracy & Contrast (`types.rs`, `providers/balance.rs`, `providers/codex.rs`, `renderer.rs`, `theme.rs`):** Added exact `window_seconds` metadata on `UsageBar` (populated from MiniMax `start_time`/`end_time` and Codex window intervals), calendar-month pace math, excluded non-time credit expiries from false pace ticks, and verified `>= 3.0` pace-tick contrast across filled/unfilled bars in Dark & Light themes across all 6 accents.
- **Pinning Focus Anchor & Animation Settle (`tray.rs`, `ui/anim.rs`, `ui/renderer.rs`):** Pressing `F` to pin/unpin a focused card now keeps scroll and keyboard focus anchored cleanly to that account as it moves; fixed sub-`1e-4` bar animation jitter in `AnimState::bar` so tiny settled deltas snap without re-arming timers; tightened card header spacing and Settings height checks.
- **Test Coverage:** Expanded test suite to `157` unit tests + `1` CLI pipe-capture integration test (`158` total).

## [0.17.0] - 2026-12-18

### Added

- **Provider Brand Glyphs in Card Headers:**
  - Wired all 25 custom zero-alloc Direct2D vector brand icons into provider card headers in both Standard and Compact modes (Dark and Light themes) with zero text/badge/chevron overlap.
  - Added `show_provider_icons` (default `true`) in `config.rs` and an animated `Provider Icons` toggle switch under **Settings -> Display & Sync**.
- **Favorite / Pinned Provider Accounts:**
  - Added `pinned_accounts` persistence in `config.rs` (`toggle_pinned_account`) and pinned-first grouping in `sort_providers` so favorite accounts always float to the top while preserving the selected `SortOrder` within each group.
  - Added a subtle star button in provider card headers (always visible in accent color when pinned; revealed on hover/focus when unpinned), toast feedback, and `F` keyboard shortcut on the focused card (documented in the `?` Shortcuts sheet).
- **Quota Time-Pace Marker on Windowed Usage Bars:**
  - Added `QuotaBar::pace_position()` in `types.rs` to infer linear expected burn pace for `5h`/`5-Hour`/`Session`, `7d`/`Weekly`, and `30d`/`Monthly` quota windows (reversing cleanly in `% Left` Remaining mode and ignoring invalid/expired timestamps).
  - Rendered a crisp vertical pace tick mark on windowed Direct2D usage bars so you can see at a glance whether usage is ahead of or behind the reset clock.
- **CLI `--csv` Export & `--watch [SECS]` Live Terminal Mode:**
  - Added RFC-4180 CSV export (`--csv`, `format_csv_report`) with columns `provider_id,provider,account,status,primary_pct,primary_resets_at,balance,today_tokens,week_tokens,month_tokens`.
  - Added `--watch [SECS]` / `-w` (default `30s`, clamped `5..=3600s`) to refresh and re-render `--summary` (default), `--tokens`, or `--csv` live in the terminal with ANSI screen clearing and timestamps.
  - Expanded unit test suite from `151` to `156` tests.

## [0.16.0] - 2026-12-17

### Added

- **3 New Providers (25 Total) & Complete Direct2D Vector Icon Set:**
  - **MiniMax** (`MINIMAX_API_KEY` / `MINIMAX_CODING_API_KEY`): coding plan quota bar, remaining count, and reset timer via `api.minimax.io` with automatic `api.minimaxi.com` `.cn` fallback on HTTP-200 auth errors.
  - **Requesty** (`REQUESTY_API_KEY`): USD balance & optional plan tier via `api.requesty.ai/v1/balance`.
  - **Hyperbolic** (`HYPERBOLIC_API_KEY`): USD credit balance via `api.hyperbolic.xyz/v1/billing/get_current_balance`.
  - Added zero-alloc Direct2D geometric brand icons (`icons::draw_provider_icon`) covering all 25 providers.
- **Total Tokens Breakdown Bar & Reset Urgency Polish:**
  - Added a sleek 4px proportional stacked share bar (top 3 providers + "Other") and a one-line percentage legend inside the Total Tokens summary card for `Today` / `7d` / `30d`.
  - Added a subtle breathing reset-countdown urgency chip when a usage bar is hot (`>= 80%`) and resets within 30 minutes (WCAG >= 4.5 contrast verified across both themes and all 6 accents).
- **Customizable Global Hotkey Presets & Sort by Most Tokens:**
  - Added `HotkeyPreset` (`Ctrl+Alt+H`, `Ctrl+Shift+H`, `Alt+Shift+H`, `Ctrl+Alt+U`, `Off`) configurable live from both Settings -> `Global Hotkey` and the tray right-click menu, with dynamic display in the Shortcuts sheet (`?`) and toast feedback on conflict.
  - Added `SortOrder::MostTokens` (`Tokens`) sorting providers descending by their active token window (`Today` / `7d` / `30d`) with stable tie-breaking.
- **Rich CLI Mode (`--summary`, `--tokens`, `--provider`, `--help`):**
  - `--summary` / `-s`: terminal dashboard with ASCII progress bars, reset countdowns, balances, and combined token totals.
  - `--tokens` / `-t`: aligned token breakdown table sorted by usage with percentage shares and grand total.
  - `--provider <query>` / `-p <query>`: case-insensitive filter for `--json`, `--summary`, and `--tokens`.
  - Clipboard summary now appends a combined `Total tokens:` footer when multiple providers report local tokens.
- **Mistral Vibe Local Token Tracking:**
  - Added cached Today / 7d / 30d token & session counting from `~/.vibe/logs/session/` (`unified/*/listing-summary.json`, legacy `meta.json`, and `messages.jsonl`).

### Fixed

- **Kilo Empty `session_message` Fallback:** `localdb.rs` now falls back to the `message` table whenever `session_message` is empty, and uses an index-friendly range scan (`MULTI-INDEX OR`) + bounded `SQLITE_BUSY` / `SQLITE_LOCKED` retries in `sqlite.rs`.
- **Gemini CLI 401 Refresh & Windows Discovery:** Matched `EXPIRED` alongside `"Account access denied"` so expired OAuth tokens trigger forced refresh; added local token visibility for API-key/Vertex modes and Scoop/Volta/fnm/npm/pnpm/bun discovery roots.
- **Cline / Roo Code Empty Dir Protection:** Empty VS Code extension `tasks/` directories no longer overwrite Cline CLI session tokens/notes; added Antigravity/Kiro/Trae/Void editor hosts and standalone `~/.cline/tasks` scanning.
- **Core Providers & Log Scanner Speed:** Added `transcript_full.jsonl` fallback without double-counting in `antigravity.rs`, raw-byte SIMD pre-filtering in `logs.rs`, `read_stable_json` + 401 refresh-race retries in `claude.rs`/`codex.rs`, Claude extra-usage dollar credit bars, and zero-alloc `AnimState::bar` + UTF-16 `draw_text` buffer reuse.
- **Test Coverage:** Expanded unit test suite from `112` to `151` tests.

## [0.15.0] - 2026-12-16

### Fixed

- **Zero-Idle-CPU & Direct2D Resilience:**
  - Fixed an `f32` ULP stall in `AnimState::scalar` where large values like `TotalTokensVal` (`>= 131K` tokens) could never converge within `0.004`, preventing the animation loop from settling to `0%` idle CPU.
  - Added full `D2DERR_RECREATE_TARGET` device-lost recovery, zero-dimension/DPI guards, reusable `ID2D1DCRenderTarget` + `BrushSet` across resizes, per-renderer zero-alloc text-width cache, and `NaN`/Inf/negative-`dt` guards across `renderer.rs`, `anim.rs`, and `icons.rs`.
  - Fixed `WM_PRINTCLIENT` rendering into the caller-supplied `HDC` instead of `render_hwnd`.
- **Win32 Window, Mixed-DPI, Tray & Lifecycle:**
  - Fixed mixed-DPI header drags falsely locking `custom_height_dip`, initial open / double-click DPI mismatches, `WM_DPICHANGED` monitor lookup (`MonitorFromRect`), and added `WM_DISPLAYCHANGE` re-clamping.
  - Added `SetCapture`/`ReleaseCapture`/`WM_CAPTURECHANGED` handling, `RefreshSignal` drop guard so background worker panics cannot wedge `is_refreshing`, `WM_POWERBROADCAST` sleep/wake timer reset, `NIM_ADD` fallback when `NIM_MODIFY` fails, `RegCreateKeyExW` for autostart, and `NaN`/bounds guards in `icon.rs` and `tray.rs`.
- **Core, Config, Caching & Thread Safety:**
  - Added partial-JSON corruption recovery and field sanitization in `config.rs` plus `sync_all()` + 4-attempt atomic rename retries.
  - Added `PERSIST_LOCK` serialization around `last_good.json` and `antigravity_last.json` writes, stale multi-account cache pruning, thread panic preservation in `t3.rs` and `antigravity.rs`, `NaN`-safe `remaining_percent` / `tightest` / `format_percent` (`0.5 -> 1`), and empty-bar `RateLimited` tooltips.
- **Provider Hardening, Token Accuracy & FFI Safety:**
  - Added RAII FFI guards (`LibGuard`, `DbGuard`, `StmtGuard`) and empty-SQL safety in `sqlite.rs`, plus `CredGuard` and NUL-trimmed UTF-16LE decoding in `vibe.rs`.
  - Bounded HTTP JSON response bodies, local JSON reads (`32 MiB`), JSONL lines (`32 MiB` + UTF-8 BOM stripping), and task/session caches (`4096` entries); prevented transient I/O errors from poisoning token caches.
  - Fixed Antigravity `NotDetected` bar leakage & redundant disk writes, Claude/Codex `Retry-After` 429 backoff + CRLF header validation + JWT `account_id` fallback, Gemini OAuth 401 refresh-retry + minified JS client parsing, Copilot safe `gh.exe` resolution + bounded concurrent stdout drain, Cursor expired-session mapping & strict 3-segment JWT check, Kiro token selection & bonus pool ordering, regional HTTP-200 JSON auth fallbacks in `balance.rs`, and SQLite timestamp/type coercion + Cline/Kilo dual-install token merging in `localdb.rs`/`roo.rs`/`cline.rs`.

### Changed

- **Codebase Refactoring & Test Coverage:**
  - Extracted shared `logs::LogCache<T>`, `win_util::ComGuard`, `balance::{clean_token, read_json_body, bounded_response, clean_zero}`, `roo::{clean_usd, merge_tokens}`, and unified Settings provider toggle & card shell helpers in `renderer.rs`.
  - Expanded the unit test suite from `73` to `112` tests covering Win32/DPI, Direct2D/animation settling, config corruption recovery, SQLite FFI safety, and provider edge cases.

## [0.14.0] - 2026-12-16

### Changed

- **GPU-Accelerated Direct2D Pipeline & Smooth Frame Pacing (Future-Proof Performance Pass):**
  - Switched live window presentation from CPU software `ID2D1DCRenderTarget` + `BitBlt` to hardware-accelerated **`ID2D1HwndRenderTarget`** (with automatic fallback to DC rendering and zero target/brush teardown during vertical resize drags via `Resize()`).
  - Upgraded animation and ambient frame pacing from choppy 25 FPS (`40ms`) / 32 FPS (`16ms`) Win32 timers to crisp **60+ FPS** (`10ms` timer tick -> full monitor frame pacing).
  - Added a bounded DirectWrite **text-width cache** (`measure_text_width`) eliminating ~40+ per-frame `CreateTextLayout` COM allocations.
  - Added **viewport culling** in `draw_dashboard` so off-screen provider cards are skipped entirely — keeping scrolling and rendering O(visible) as Hoversage scales past 22+ providers.
  - Added horizontal 8px cursor tracking in `WM_MOUSEMOVE` so hover spotlights glide smoothly across cards.

## [0.13.0] - 2026-12-16

### Added

- **Living Eye-Candy & Kinetic Polish Pass:**
  - **Animated Total Tokens Card:** The `Today` | `7d` | `30d` segmented pill now glides smoothly with spring damping, the Total Tokens counter smoothly rolls to the new count with a subtle accent bloom, and the card responds to hover with a cursor-tracking top specular spotlight.
  - **Ambient Motion (Toggleable in Settings, Default On):** Added gentle staggered breathing halos on connected/rate-limited status dots, a soft breathing aura behind the live header gauge arc, periodic silky light sheen waves gliding across active usage bars, and a pulsing caution glow on hot (`>=80%`) bar tips — all stopping completely when hidden/minimized or under Windows Reduced Motion.
  - **Cursor-Tracking Card Spotlights:** Hovering any provider card glides a subtle specular highlight along its top edge following your cursor.

## [0.12.1] - 2026-12-16

### Added

- **Antigravity, Cline CLI & Gemini CLI Token Counting:**
  - **Google Antigravity:** Scans per-profile `antigravity-acp/brain/*/.system_generated/logs/transcript.jsonl` (plus standalone `~/.gemini/antigravity/brain/`) with mtime/size caching so every Antigravity account's Today / 7d / 30d tokens appear on its card and count toward **Total Tokens**.
  - **Cline CLI:** Scans `~/.cline/data/sessions/*/*.json` (`aggregateUsage` / `usage`) and merges with VS Code/Cursor Cline extension tasks for full Today / 7d / 30d token counts.
  - **Gemini CLI:** Scans `~/.gemini/tmp/*/chats/*.json` for Today / 7d / 30d local token counts.

## [0.12.0] - 2026-12-16

### Added

- **Total Tokens Summary & Toggleable Windows (`Today` / `7d` / `30d`):**
  - Added 30-day (`month_tokens`) local token tracking across all local-telemetry providers (Claude Code, Codex, OpenCode, Kilo, Roo Code, and Cline VS Code/Cursor extensions).
  - Added a **Total Tokens** summary card at the top of the dashboard aggregating token consumption across all visible providers, with one-click **`Today` | `7d` | `30d`** segmented toggle buttons.
  - Switching the window updates both the Total Tokens summary and every provider card's token line simultaneously; also toggleable via keyboard shortcut **`K`** and in **Settings -> Display & Sync** (`Total Tokens Summary` switch and `Token Window` selector).
  - Included 30-day totals in copied provider summaries (`Ctrl+C` / per-card Copy).

## [0.11.0] - 2026-12-16

### Added

- **Three new providers (22 total):**
  - **Venice AI:** Tracks API tier, USD balance, DIEM, bundled credits, and access state via `VENICE_API_KEY` (`/api/v1/api_keys/rate_limits`).
  - **NanoGPT:** Tracks USD and Nano (XNO) balances via `NANOGPT_API_KEY` (`POST /api/check-balance`).
  - **Chutes AI:** Tracks account balance and plan tier via `CHUTES_API_KEY` (`/users/me`).

### Changed

- **Provider helper consolidation:** Hoisted shared `epoch()` (seconds/ms/ISO-8601 timestamp parsing) and `title_case()` helpers into `providers/mod.rs` and removed duplicated implementations across `kiro.rs`, `vibe.rs`, and `balance.rs`.

### Fixed

- **Win32 & Shell hardening:** Validated `https://` scheme in `open_url()` before calling `ShellExecuteW` and guarded `CreateBitmap` failure in `icon::build_hicon()` so `color_bmp` is never leaked.

## [0.10.0] - 2026-12-16

### Added

- **Three new providers (19 total):**
  - **Z.ai (GLM Coding Plan):** Tracks plan tier, 5h & weekly token quotas, MCP/tool limits, and reset timers via `ZAI_API_KEY` / `ZHIPU_API_KEY` (`api.z.ai` with `open.bigmodel.cn` fallback).
  - **Synthetic:** Tracks subscription request quota, usage count, and renewal timer via `SYNTHETIC_API_KEY` (`/v2/quotas`).
  - **Novita AI:** Tracks available USD balance plus cash/credit breakdown via `NOVITA_API_KEY` (`/openapi/v1/billing/balance/detail`).
- **Expanded editor coverage for existing providers:**
  - **Cline** now also reads local VS Code / Insiders / Cursor / Windsurf / VSCodium task telemetry (`saoudrizwan.claude-dev/tasks/`) alongside or in place of Cline CLI balance.
  - **Kilo** now falls back to Kilo Code VS Code/Cursor extension tasks (`kilocode.kilo-code/tasks/`) when `kilo.db` is absent.
  - **Moonshot (Kimi)** and **SiliconFlow** automatically fall back to their `.cn` regional endpoints on auth rejection, and **Gemini CLI** also detects pnpm and bun global installs for OAuth renewal.

### Fixed

- **Kiro:** Prevented exhausted Trial/Bonus pools from marking Kiro `RateLimited` while main monthly credits remain, disambiguated multiple active bonus bar labels so animations never collide, and added a 401 refresh retry via `kiro-cli whoami`.
- **Codex:** Mapped `401`/`403` expired ChatGPT tokens to `EXPIRED` so stale cached bars remain visible until reset and prompt cleanly to reopen Codex.
- **Cursor & Copilot:** Added `User-Agent` and token trimming to Cursor, prettified Cursor plan badges (`Pro+`, `Free Trial`, etc.), displayed `"Unlimited plan"` when `isUnlimited` has no bars, and made Copilot plan matching case-insensitive.
- **OpenRouter, DeepSeek & Roo Code:** Normalized `-0.00` and clamped negative `limit_remaining` on OpenRouter, accepted any 3-letter ISO currency code on DeepSeek, guarded `cost` finiteness and standalone `api_req_finished` events in Roo Code, and scoped extension task caches per extension ID.
- **UI & Config hardening:** Fixed `AnimState::bar` mid-tween retargeting curve (`ease_out_cubic` -> `ease_out_quint`) for continuous transitions and clamped `refresh_interval_secs` (`30..=3600`) on config load.

## [0.9.0] - 2026-12-15

### Added

- Six providers bring the total to 16. Cursor shows plan and usage limits, OpenRouter shows key spend and caps, and DeepSeek, Moonshot and SiliconFlow show balances.
- Roo Code reports local tokens, tasks and spend across supported editors. Copied tasks count once.

### Changed

- Provider names, serialized keys and billing links share one registry. Claude and Codex share T3 account discovery and probing.
- Tray summaries include balances for providers without quota bars. Copied reports include spend and balance details.

### Fixed

- Hidden Claude and Codex profiles bypass credential reads during duplicate detection. Standalone Antigravity no longer falls back to disabled T3 profile credentials.
- Cache pruning preserves default Claude and Codex accounts alongside their T3 siblings. A refresh clears obsolete cached figures for signed-out providers.
- Fixed a hidden account toggle when only one account remains. Settings height calculation avoids allocating a second list of row labels.
- Windows tray text preserves complete UTF-16 characters. SQLite loads from the Windows system directory, and the shortcut CLI handles COM initialization failures.

## [0.8.0] - 2026-12-14

### Added

- **Kinetic Motion & Tactile Craft Pass:**
  - **Live Precision Header Gauge:** The top-left Hoversage mark is now a live animated arc gauge filling to peak usage across visible providers (shifting to warning/danger color when near limit) and spinning cleanly while syncing.
  - **Tactile Sliding Toggle Switches & Accent Swatch:** Replaced flat `On` / `Off` pills in Settings (including `PROVIDERS`) with custom animated sliding pill switches and added a live color swatch dot to the `Accent Color` selector.
  - **Smooth Card Collapse & Hover Craft:** Collapsing/expanding cards now smoothly folds card height with a continuously rotating chevron; hovering cards adds a subtle top specular hairline and smoothly slides/fades in the quick Copy icon.
  - **Instrument-Grade Usage Bars:** Added subtle `80%` / `95%` alert-threshold ticks (automatically flipped to `20%` / `5%` reserve marks in `% Left` mode), smooth row-hover elevation with gentle `+1px` bar emphasis, a crisp leading tip glint on active bars, and a one-shot completion shimmer wave + header pill confirmation ring when a sync finishes.
  - **Smooth Kinetic Scroll, Auto-Fading Scrollbar & Press Detents:** Mouse-wheel and keyboard scrolling glide with exponential damping, the scrollbar thumb wakes up on scroll or edge hover and relaxes to a subtle hairline when idle, and header/footer/settings controls depress with a micro-detent on click.
  - **Smooth Opacity Fade & Toast Motion:** Translucent window opacity (`75%`–`92%`) now smoothly fades to `100%` on hover enter/leave over `140ms`, and footer flash confirmations slide up and fade in/out cleanly with an accent indicator dot.
- **0% Idle CPU Preserved:** All new animations are bounded and settle cleanly to `0ms` idle timers (`0.0%` CPU while open on screen) and snap instantly under Windows Reduced Motion.

## [0.7.2] - 2026-12-13

### Fixed

- **Eliminated ~9% continuous idle CPU burn while staying open on screen:** Connected provider dot halos now render as a static soft glow once settled (pulsing only while refreshing or briefly on open), `AnimState::bar` no longer spins 60 FPS for zero-delta bars, and the filter caret blinks at 2 FPS (`500ms`) instead of 25 FPS (`40ms`) — dropping settled desktop idle CPU to `0%`.
- **Fixed `/` filter shortcut typing a literal `/` into the filter box:** Suppressed the queued `WM_CHAR('/')` immediately following `WM_KEYDOWN('/')` when activating the live filter.
- **Fixed unclickable filter input bar & added `Ctrl+Backspace` clear:** Clicking the filter box now re-activates typing (`UiAction::FocusFilter`), and `Ctrl+Backspace` clears the active query.
- **Fixed multi-account Claude Code & Codex JSONL log cache cross-eviction:** Scoped cache retention per account root directory so parallel multi-account polls no longer wipe each other's parsed file cache.
- **Fixed hidden individual accounts still polling in background & showing in `--json`:** `providers::fetch_all` now honors `hidden_accounts` (skipping subprocess/API work while keeping Settings rows toggleable and triggering a fetch when unhidden), and `--json` filters out hidden accounts.
- **Fixed OAuth token renewal mutexes held across blocking network I/O:** Dropped `antigravity::CACHE` and `gemini::RENEWED` locks before HTTP POSTs and keyed Antigravity's OAuth cache per account config.
- **Fixed manual Refresh unable to retry after transient `agy` / `kiro-cli` backoff:** Explicit Refresh (`R` / `F5` / Refresh button / tray middle-click) now clears transient process backoffs while keeping remote 429 rate-limit backoffs intact.
- **Fixed multi-account Claude & Codex token deduplication and primary display names:** Deduplicated identical T3 tokens and preserved the matching T3 profile `displayName` when multiple accounts exist.
- **Fixed Win32 window & view edge cases:** Guarded `sync_window_styles` against re-entrant `WM_ACTIVATE(WA_INACTIVE)` when toggling Auto-hide, restored size and opacity when un-minimizing from taskbar/tray, unified view switches (`set_view`) to always reset scroll/focus/filter (including tray menu Settings and `Esc`), tracked `WM_ENTERSIZEMOVE` height so dragging never accidentally locks `custom_height_dip`, handled `WM_CANCELMODE`, and nudged scroll on `Tab` focus near viewport edges.
- **Fixed cache hygiene & edge cases:** Pruned superseded legacy single-account keys and >7-day entries from `last_good.json` and `antigravity_last.json`, prevented empty all-reset `Stale` fallback cards, guarded `NaN` usage percentages and `custom_height_dip`, trimmed `GITHUB_TOKEN`/`GH_TOKEN`, handled empty Kiro credit lists, checked UTF-16 length for Windows tray tooltips, added `--quit` for clean tray-icon removal in `install.ps1` with copy retries, and returned non-zero exit codes on CLI failures.

## [0.7.1] - 2026-12-13

### Fixed

- Fixed multi-account Google Antigravity profiles mirroring the same Windows Credential Manager account when launched from Windows Explorer / Windows Search: `agy` now explicitly receives `AGY_ACP_FORCE_FILE_STORAGE=1` and `SSH_CONNECTION` for T3 Code profiles (while stripping inherited parent `ANTIGRAVITY_*` / `GEMINI_HOME` env vars).
- Added strict identity verification in `ls_quota`: every T3 Code Antigravity profile verifies that `GetUserStatus.userStatus.email` matches that profile's `antigravity-oauth-token` `id_token_email` before accepting any quota bars, preventing cross-account leaks.

## [0.7.0] - 2026-12-13

### Added

- **Multi-Account Support:** Automatically detects and tracks multiple accounts from the same provider side-by-side (including multiple T3 Code Google Antigravity profiles, plus isolated Claude Code and Codex T3 Code profiles).
- **T3 Code Profile Name Mapping:** Resolves hashed T3 Code profile folders (`~/.t3/userdata/providers/<driver>/<sha256>/`) back to your T3 Code `displayName` automatically and skips disabled instances.
- **Per-Account Controls & Isolation:** Each account gets its own dashboard card, independent bar animations, independent collapse state, individual show/hide row in Settings → Providers, per-account copy button, isolated limit alerts, compact tray tooltip label, and separate last-good cache entry.

### Fixed

- Fixed duplicate `UiAction` focus traps in Settings view (`Always on Top` and `Done` footer button now have distinct actions from header controls).

## [0.6.0] - 2026-12-11

### Added

- **Real Windows Desktop App + Retained Tray Mode:** Hoversage now stays open on screen when you click elsewhere (appears in Taskbar & Alt+Tab with its own native icon), minimizes to taskbar, and closes (`X` / `Alt+F4` / `Esc`) cleanly back to the system tray. Classic **Auto-hide on Click Away** remains available in Settings.
- **Windows Search Integration:** Embedded multi-resolution `.ico` & Windows version metadata via `build.rs`, native Start Menu shortcut management (`--install-shortcut` / Settings toggle / tray menu), and `install.ps1` installer (`%LOCALAPPDATA%\Programs\Hoversage\hoversage.exe` + Start Menu `.lnk`).
- **Always on Top Pin (`A`):** Pin/unpin button in the header and tray menu to float Hoversage above your editor or let it behave like a normal window.
- **Compact Mode (`M`) & Collapsible Cards:** Toggle compact layout in the footer, Settings, or tray menu, or collapse individual provider cards to a single summary row.
- **Quick Sort (`O`) & Live Filter (`/` or `Ctrl+F`):** Sort providers by Default, Tightest limit, or Soonest reset, and filter by name right in the dashboard.
- **Custom Accent Colors:** Choose between 6 monochrome + 1 accent palettes (Sage, Cyan, Cobalt, Amber, Coral, Mono) — all WCAG AA contrast-verified in both Dark & Light modes and reflected in the tray & window icons.
- **Window Opacity (`[` / `]`):** Set translucent float opacity (100% / 92% / 85% / 75%) that automatically unfades to 100% on hover.
- **Resizable Height & Window Snap Presets:** Drag the bottom edge to resize height, snap to Bottom-Right (`Ctrl+1`), Top-Right (`Ctrl+2`), or Center (`Ctrl+3`), and double-click the header to reset position and size.
- **Global Hotkey (`Ctrl+Alt+H`), Per-Provider Copy, & Shortcuts Sheet (`?`):** Summon/hide Hoversage from any app, hover any card to copy just that provider's limits, and press `?` for the built-in shortcut reference.
- **Start with Windows (`--tray`):** Autostart now launches quietly into the system tray while launching from Windows Search opens and focuses the desktop window.

### Changed

- Refactored UI into modular `ui/anim.rs`, `ui/icons.rs`, `ui/theme.rs`, and `ui/renderer.rs`, and extracted Win32 utilities into `win_util.rs` and `shortcut.rs`.
- Eliminated per-frame Direct2D brush and path-geometry allocations via a cached `BrushSet` and `IconGeometries`.
- Added an in-memory `(path, size, mtime)` cache for Claude Code and Codex JSONL session logs to avoid re-scanning unchanged files every poll.
- Batched `last_good.json` writes to once per refresh cycle outside the cache lock, with retry handling for transient Windows file locks.
- Reduced idle CPU overhead by skipping redundant `WM_MOUSEMOVE` repaints when hover targets have not changed and caching cursors and Windows reduced-motion state.

### Fixed

- Fixed a potential `WM_DPICHANGED` panic on small or virtual monitor work areas where `work.right - phys_w < work.left`.
- Fixed a keyboard `Tab` focus trap caused by duplicate `UiAction` entries on the Mistral Vibe card.
- Fixed Settings view `content_height` being off by 12 DIP compared to its expected layout height.
- Fixed body cards/rows highlighting behind the header or footer when scrolled partially out of view.
- Fixed bar tweening using bar index instead of `(ProviderId, label)`, preventing wrong transitions when an expired bar drops out.
- Fixed refresh requests being dropped when unhiding a provider or pressing Refresh while a sync is already in flight.
- Fixed stale reset-refresh timers remaining armed when no upcoming reset is scheduled.
- Fixed smart tray click toggling so clicking the tray icon brings an obscured or minimized window to the front instead of hiding it.
- Fixed `agy` headless temp directory collisions between a running app and `--json` CLI invocations by isolating per-PID directories.
- Fixed Gemini CLI OAuth client lookup permanently caching `None` if installed after Hoversage started.
- Fixed Copilot unlimited plans with mixed `has_quota: false` snapshots showing "No active quota limits" instead of "Unlimited".
- Fixed non-finite float guards when parsing OpenCode/Kilo SQLite usage rows.

## [0.5.0] - 2026-12-09

### Added

- Appearance can follow the Windows light/dark setting (new default), and switches live when Windows does.
- Limit alerts: a Windows notification when a limit passes 80%, 95%, or runs out. Toggle in Settings or the tray menu.
- Copy Usage Summary (tray menu or `Ctrl+C`) puts a readable report on the clipboard.
- Keyboard shortcuts: `R`/`F5` refresh, `T` theme, `P` % used/left, `S` settings, `Esc` leaves Settings first.
- Hover a usage bar for its exact local reset time. Click a provider's name to open its usage page.
- Tray menu shows the version and adds Copy Usage Summary, Settings, Limit Alerts, and Check for Updates. Middle-click the tray icon to refresh.
- Launching a new copy from another folder takes over from the running one, and Start with Windows follows the current exe.
- Last numbers appear the instant Hoversage starts (marked Cached if older than 10 minutes) while the first sync runs.
- Refreshes a few seconds after waking from sleep, right after a visible limit resets, and when opening the flyout on data over a minute old.
- Usage numbers turn amber/red as a limit runs low, so a nearly empty "% left" bar still reads as a warning.

### Fixed

- Claude Code tokens now include subagent transcripts, which were missed before.
- An expired Claude Code login shows the last numbers as Cached instead of an "Account access denied" error.
- Percentages no longer round to "100%" or "0%" while some quota is still used or left (e.g. 249/250 credits reads 99%).
- Start with Windows reads Task Manager's "Disabled" state, and turning it on in Hoversage clears it.
- Hidden providers are no longer read or contacted in the background.
- The tooltip no longer cuts off mid-line with many providers; it shows each tool's tightest limit and "+N" for the rest.
- A cached card drops a window once it has reset instead of hiding the whole card.
- The empty-state hint now matches the supported providers.

## [0.4.0] - 2026-12-08

### Added

- OpenCode and Kilo cards: today and 7-day tokens, today's sessions, and spend this week, read from each app's own database.
- Gemini CLI renews an expired "Login with Google" in memory, skips API key and Vertex AI modes, and says when Google no longer supports the sign-in.

### Fixed

- Google Antigravity shows all four limits (Gemini and Claude & GPT, 5h and weekly) live without the Antigravity app open. Hoversage briefly runs a hidden, private `agy` language server with your Antigravity login, then closes it.

## [0.3.1] - 2026-12-06

### Added

- Keyboard navigation and visible focus in the flyout. Tab moves between visible controls, Enter or Space activates them, and arrow, Page Up, Page Down, Home, and End keys scroll.
- The flyout and tray icon respect the Windows animation setting.

### Fixed

- Settings and cached usage are saved atomically. Cached quota respects known reset times, and hidden or cached providers no longer inflate the live count.
- Refreshes run one at a time, and the GitHub CLI sign-in check times out if it hangs.
- The flyout fits short monitor work areas, ignores unmatched mouse releases, and reuses its drawing surface while open. Small labels and status badges have clearer contrast.
- Codex picks the newest recorded usage by event time. Kiro handles reset timestamps in seconds, milliseconds, or ISO 8601. The Mistral Vibe card opens the usage console.

## [0.3.0] - 2026-12-05

### Added

- Kiro: monthly credits used of your plan allowance with the reset date, plus trial and bonus credits when present. Read from the Kiro CLI login; an expired login is refreshed by Kiro CLI itself.
- Cline: pay-as-you-go credit balance in dollars, matching the Cline app.
- Mistral Vibe: plan tier. Mistral does not report Vibe usage to API keys, so the card links to the console instead of guessing.

### Fixed

- Short provider names no longer leave a gap before the plan badge.

## [0.2.1] - 2026-12-05

### Fixed

- Antigravity no longer drops the Gemini limits when the Antigravity app is closed or restarting: Gemini 5h now also comes from Google's model quota, and other windows keep their last synced value until they reset.
- A rate limit or brief outage now shows the last good numbers (marked Cached) instead of an empty Error card. Last good results are saved, so this also works right after a restart.
- Claude usage backs off automatically (5 to 30 minutes) after a "Too many requests" reply instead of retrying every refresh.
- Error cards show the reason.
- Redrew the refresh button as a clean circular arrow.

## [0.2.0] - 2026-12-05

### Added

- Animated flyout: cards and settings sections slide and fade in, usage bars and percentages tween to new values, a heartbeat pulse on live providers, a spinning refresh button and a light sweep across bars while syncing, a skeleton card during the first sync, and smooth hover fades.
- Animated tray icon: the gauge sweeps to new values, a comet spins around the ring while syncing, and the icon glows when hovered.
- Drag the flyout by its header. The spot is remembered; double-click the header to snap it back to the tray.
- Codex: shared monthly credit allowance bar (e.g. `171/250 credits`), matching the ChatGPT usage page.
- Antigravity: separate 5h and weekly windows for Gemini models and for Claude & GPT models, read from the same quota summary the Antigravity app shows.

### Fixed

- The flyout no longer jumps to another spot when data refreshes, when Settings opens, or when providers are shown or hidden.
- Codex no longer shows the monthly credit allowance as a fake `$` balance.
- Claude percentages now round the same way as the Claude usage page.
- Rows scrolled under the header or footer can no longer be clicked through.

## [0.1.0] - 2026-12-05

### Added

- Windows tray app showing live AI subscription usage on hover.
- Pure native Rust UI (Win32, Direct2D, DirectWrite); no WebView2 or Electron.
- Auto-detected providers: Claude Code, Codex, Google Antigravity, GitHub Copilot, Gemini CLI.
- Local-only, in-memory credential handling; tokens are never logged or persisted.
