# Hoversage

**Native Windows desktop and tray monitor for subscription limits, API credit balances, and local coding activity across 25 providers.**

Stop opening five different agentic AI apps just to check your quota limits. Hoversage works both as a **real Windows desktop app** searchable in **Windows Search** (stays open on screen when you click elsewhere, sits in Taskbar & Alt+Tab, pins Always on Top, resizes vertically) and as a **quiet system tray monitor** (hover for an instant summary tooltip, close to tray anytime, boots silently to tray with Windows).

![Hoversage Preview](assets/preview.png)

## Why Hoversage?

- **Real desktop app + system tray** — Search **"Hoversage"** in Windows Search to launch or focus it. Stays open on your screen when you click elsewhere, minimizes to taskbar, or closes cleanly back to the system tray (optional classic **Auto-hide on click away** toggle in Settings).
- **Incredibly lightweight** — Pure native Rust (`Win32` + `Direct2D` + `DirectWrite`). **No Electron. No WebView2. No Chromium.**
- **Single standalone executable, about 2 MiB** — Uses Windows system libraries and an embedded multi-size icon. Hiding or minimizing the window releases its Direct2D target.
- **Zero-config multi-account auto-detection** — Reads existing local credentials from your installed AI tools automatically, including multiple accounts of the same provider configured in T3 Code (such as multiple Google Antigravity, Claude Code, or Codex profiles), each shown as its own card with its T3 Code display name.
- **Built for comfort** — Always-on-Top pin, Compact mode, Collapsible provider cards, **Native right-click card menus**, **Custom account nicknames & inline rename** (`F2` or right-click), **Streaming incremental refresh** (fast providers appear live while slow probes finish), toggleable **Provider Brand Glyphs** across all 25 providers, **Favorite / Pinned accounts** (`F` or card star) that float to the top, **"Hot Only" focus mode** (`H` or filter pill), **Quota time-pace ticks & burn-rate ETA predictions** on `5h`/`7d`/`30d` bars, **Configurable Alert Levels, optional chime & 1h Alert Snooze**, Total Tokens summary (`Today` / `7d` / `30d` with proportional share bar, top contributors, **interactive 7-day sparklines** on both the summary card and individual provider cards, and a full **30-day Token History sheet** via `T`), **Magnetic edge snapping & `Ctrl+1–4` corner docking**, Sort by Tightest / Soonest reset / Most Tokens, live account search with a match count and shortcut hints, Translucent float opacity (`[`/`]`, unfades on hover), Customizable global hotkey (`Ctrl+Alt+H`, `Ctrl+Shift+H`, `Alt+Shift+H`, `Ctrl+Alt+U`, or `Off`), 6 high-contrast monochrome + 1 accent palettes, per-provider quick copy, one-click CSV snapshot export (`Ctrl+S` or tray menu), rich CLI (`--summary`, `--tokens`, `--resets`, `--history --days 30`, `--csv`, `--hot`, `--watch`, `--out`, `--provider`, `--json`), and a built-in keyboard shortcut sheet (`?`).
- **Smooth native animations** — Cards slide in, bars and numbers tween smoothly, live providers pulse, and the tray icon spins while syncing and glows on hover. Animation timers stop the moment nothing is moving.
- **Limit alerts** — A Windows notification when any limit passes 80%, 95%, or runs out (toggle in Settings or tray menu).
- **Always current** — Shows your last numbers the instant it starts, refreshes after waking from sleep and right after a limit resets, caches unchanged local JSONL logs in memory, and never fetches hidden providers.
- **Strict local privacy** — Tokens are read on demand, kept strictly in memory, never logged, never persisted by Hoversage, and sent only to each provider's official usage endpoint.

## Supported Providers

| Provider | What It Shows | Auto-Detected From |
| :--- | :--- | :--- |
| **Claude Code** | 5h session & 7d weekly quota, Opus/Sonnet/Extra usage, reset timers, today & 7d local tokens | `~/.claude/.credentials.json` + `~/.claude/projects/` |
| **OpenAI Codex** | Shared monthly credit allowance, 5h & 7d rate limits, reset timers, today & 7d local tokens (+ cached session fallback) | `~/.codex/auth.json` + `~/.codex/sessions/` |
| **Google Antigravity** | Plan tier, 5h & weekly limits for Gemini models and for Claude & GPT models, reset timers | Running Antigravity app; if closed, a hidden short-lived `agy` CLI signed in with your Antigravity Google login; else `acp_token.json` |
| **GitHub Copilot** | Plan tier, Chat / Completions / Premium quota snapshots, monthly reset date | `GITHUB_TOKEN`, Copilot `apps.json`/`hosts.json`, or `gh auth token` |
| **Gemini CLI** | Cloud Code Assist quota pools when Gemini CLI uses "Login with Google" | `~/.gemini/oauth_creds.json` + `~/.gemini/settings.json` |
| **Kiro** | Plan tier, monthly credits used of your allowance (plus trial/bonus credits), reset date | Kiro CLI login (`%LOCALAPPDATA%\Kiro-Cli\data.sqlite3`, read-only) |
| **Cline** | Pay-as-you-go credit balance in dollars plus local VS Code/Cursor/Windsurf task tokens & spend | `~/.cline/data/settings/providers.json` + `%APPDATA%\{editor}\User\globalStorage\saoudrizwan.claude-dev\tasks\` |
| **Mistral Vibe** | Plan tier (links directly to `console.mistral.ai`) | Windows Credential Manager (`ai.mistral.vibe`) or `MISTRAL_API_KEY` |
| **OpenCode** | Today & 7d tokens, today's sessions, and spend this week | `~/.local/share/opencode/opencode.db` (read-only) |
| **Kilo** | Today & 7d tokens, today's sessions, and spend this week | `~/.local/share/kilo/kilo.db` (read-only) or Kilo Code VS Code/Cursor extension tasks |
| **Cursor** | Membership and available credit or legacy request limits | Cursor’s `User/globalStorage/state.vscdb` in roaming app data (read-only) |
| **OpenRouter** | Key tier, cap, remaining allowance and daily, weekly and monthly spend. Management keys can also show account balance. | `OPENROUTER_API_KEY` |
| **DeepSeek** | Available, granted and topped-up balances by currency | `DEEPSEEK_API_KEY` |
| **Roo Code** | Local tokens, active tasks and recorded spend today and over seven local calendar days | `%APPDATA%\{editor}\User\globalStorage\rooveterinaryinc.roo-cline\tasks\*\ui_messages.json` in Code, Code Insiders, Cursor, Windsurf or VSCodium |
| **Moonshot (Kimi)** | Available balance (international `.ai` with `.cn` regional fallback) | `MOONSHOT_API_KEY` |
| **SiliconFlow** | Total credits (Asia-Pacific `.com` with `.cn` regional fallback) | `SILICONFLOW_API_KEY` |
| **Z.ai (GLM)** | Coding plan tier, 5h/weekly token quotas, MCP/tool limits, and reset timers (`.ai` with `open.bigmodel.cn` fallback) | `ZAI_API_KEY` or `ZHIPU_API_KEY` |
| **Synthetic** | Subscription request quota bar, request count, and renewal timer | `SYNTHETIC_API_KEY` |
| **Novita AI** | Available USD balance with cash & credit breakdown | `NOVITA_API_KEY` |
| **Venice AI** | API tier, USD balance, DIEM, and bundled credits | `VENICE_API_KEY` |
| **NanoGPT** | USD and Nano (XNO) account balance | `NANOGPT_API_KEY` |
| **Chutes AI** | Account balance and plan tier | `CHUTES_API_KEY` |
| **MiniMax** | Coding plan quota bar, remaining count, and reset timer (`.io` with `api.minimaxi.com` fallback) | `MINIMAX_API_KEY` or `MINIMAX_CODING_API_KEY` |
| **Requesty** | USD balance and optional plan tier | `REQUESTY_API_KEY` |
| **Hyperbolic** | Available USD credit balance | `HYPERBOLIC_API_KEY` |

Cursor uses its signed-in [dashboard](https://cursor.com/dashboard?tab=usage). Its individual usage routes can change with the dashboard. Roo Code reads task events locally and caches only per-day totals in memory. Its accounting follows [Roo Code’s request consolidation](https://github.com/RooCodeInc/Roo-Code/blob/main/packages/core/src/message-utils/consolidateApiRequests.ts) and [token accounting](https://github.com/RooCodeInc/Roo-Code/blob/main/packages/core/src/message-utils/consolidateTokenUsage.ts).

API contracts are documented by [OpenRouter for keys](https://openrouter.ai/docs/api/api-reference/api-keys/get-current-key) and [account credits](https://openrouter.ai/docs/api/api-reference/credits/get-credits), [DeepSeek](https://api-docs.deepseek.com/api/get-user-balance/), [Kimi](https://platform.kimi.ai/docs/api/balance), and [SiliconFlow](https://github.com/siliconflow-inc/siliconflow-api/blob/main/openapi.yaml).

## Install

### Option A: Download Standalone `.exe`
1. Download **`hoversage.exe`** from the [latest GitHub Release](https://github.com/sscoob/Hoversage/releases/latest).
2. Double-click `hoversage.exe` — it opens as a desktop window and adds its system tray icon.
3. Open **Settings** -> turn on **Windows Search Shortcut** to make Hoversage searchable in Windows Search (and **Start with Windows** to boot silently to the tray).

### Option B: Build & Install from Source (with Windows Search shortcut)
Requires Windows 10/11 and the Rust MSVC toolchain (`x86_64-pc-windows-msvc`):

```powershell
git clone https://github.com/sscoob/Hoversage.git
cd Hoversage
powershell -NoProfile -ExecutionPolicy Bypass -File .\install.ps1
```

This builds `target\release\hoversage.exe`, installs it to `%LOCALAPPDATA%\Programs\Hoversage\hoversage.exe`, creates `%APPDATA%\Microsoft\Windows\Start Menu\Programs\Hoversage.lnk` for Windows Search, replaces any running copy, and launches Hoversage.

Run the unit test suite:

```powershell
cargo test
```

## Tips & Keyboard Shortcuts

- **Drag** the header to move anywhere; **drag the bottom edge** to resize height; **double-click the header** to reset position & auto-fit height.
- **Click `X` or press `Esc`** to tuck Hoversage back into the system tray. **Right-click tray -> Quit** (or `Ctrl+Q`) exits completely.
- **Hover a usage bar** for its exact local reset time. **Click a provider's name** to open its usage page. **Click the chevron** on any card to collapse/expand it. **Hover a card** and click the copy icon to copy just that provider.

| Key | Action |
| :--- | :--- |
| `Ctrl+Alt+H` | Show or hide Hoversage from any app (toggle in Settings) |
| `R` or `F5` | Refresh now |
| `A` | Pin / unpin Always on Top |
| `M` | Toggle Compact mode |
| `O` | Cycle sort order (Default / Tightest / Soonest reset / Tokens) |
| `F` / `F2` | Favorite or rename the focused account |
| `H` | Toggle Hot Only for usage at 70% or above, rate limits, expired sign-ins, or errors |
| `T` | Open 30-day Token History |
| `Shift+T` | Switch Dark / Light theme |
| `P` | Switch `% Used` / `% Remaining` |
| `K` | Switch token window (`Today` / `7d` / `30d`) |
| `[` / `]` | Decrease / increase window opacity |
| `/` or `Ctrl+F` | Search providers, accounts, and nicknames. The header magnifier opens the same field. |
| `Tab` / `Shift+Tab` in search | Focus the first visible result or return to the magnifier |
| `Ctrl+Backspace` in search | Clear the text and keep Hot Only |
| `Enter` in search | Finish typing and keep the filter |
| `Ctrl+S` | Export a CSV snapshot |
| `Ctrl+C` | Copy full usage summary |
| `Ctrl+1` / `2` / `3` / `4` | Dock bottom right, top right, top left, or bottom left |
| `Ctrl+0` | Reset the window position and fit its height |
| `S` | Open or close Settings |
| `?` | Open or close Keyboard Shortcuts cheat sheet |
| `Tab`, `Enter` / `Space` | Move between and activate controls |
| Arrows, `Page Up/Down`, `Home/End` | Scroll |
| `Esc` | Cancel rename, leave a sheet, clear search and Hot Only, or hide to tray |
| `Ctrl+Q` | Quit Hoversage completely |

### Optional CLI Flags

```powershell
# Launch and open the app window (default)
.\hoversage.exe

# Start quietly in the system tray (used by Start with Windows)
.\hoversage.exe --tray

# Install or remove the Windows Search / Start Menu shortcut
.\hoversage.exe --install-shortcut
.\hoversage.exe --uninstall-shortcut

# Print live usage snapshot as JSON to stdout and exit
.\hoversage.exe --json

# Print version
.\hoversage.exe --version
```

## Tech Stack

- **Language:** Rust (2021 edition)
- **Windowing & Tray:** Native Win32 (`WS_EX_APPWINDOW`, `Shell_NotifyIconW`, `IShellLinkW`, `RegisterHotKey`, DWM rounded corners, Per-Monitor V2 HiDPI)
- **Rendering:** Direct2D + DirectWrite with cached brush sets & path geometries (released when hidden or minimized)
- **HTTP:** `ureq` with rustls (no async runtime bloat, zero redirects on authenticated requests)

## License

[MIT](LICENSE)
