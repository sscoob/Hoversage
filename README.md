# Hoversage

**Ultra-lightweight Windows system tray app for viewing all your connected AI subscription usage in one place.**

Stop opening five different agentic AI apps just to check your quota limits and closing them again. Hoversage lives quietly in your Windows system tray: **hover** the icon for an instant summary tooltip, or **click** to open a clean native flyout with live usage bars, reset countdowns, credit balances, and local token counts.

![Hoversage Preview](assets/preview.png)

## Why Hoversage?

- **Incredibly lightweight** — Pure native Rust (`Win32` + `Direct2D` + `DirectWrite`). **No Electron. No WebView2. No Chromium.**
- **Single standalone `~1.6 MB` `.exe`** — Zero runtime dependencies, instant startup, **~4 MB private RAM** idle in tray (~14.5 MB while flyout is open; Direct2D target is released when hidden).
- **Zero-config auto-detection** — Reads existing local credentials from your installed AI tools automatically.
- **Smooth native animations** — Cards slide in, bars and numbers tween to fresh values, live providers pulse, and the tray icon spins while syncing and glows on hover. Animation timers stop the moment nothing is moving.
- **Minimal monochrome UI** — Clean black-and-white design with a single Electric Sage accent, Dark & Light modes (or follow Windows), `% Used` / `% Left` toggle, and Windows 11 native rounded corners.
- **Limit alerts** — A Windows notification when any limit passes 80%, 95%, or runs out (turn off in Settings or the tray menu).
- **Always current** — Shows your last numbers the instant it starts, refreshes after waking from sleep and right after a limit resets, and never fetches providers you have hidden.
- **Strict local privacy** — Tokens are read on demand, kept strictly in memory, never logged, never persisted by Hoversage, and sent only to each provider's official usage endpoint.

## Supported Providers

| Provider | What It Shows | Auto-Detected From |
| :--- | :--- | :--- |
| **Claude Code** | 5h session & 7d weekly quota, Opus/Sonnet/Extra usage, reset timers, today & 7d local tokens | `~/.claude/.credentials.json` + `~/.claude/projects/` |
| **OpenAI Codex** | Shared monthly credit allowance, 5h & 7d rate limits, reset timers, today & 7d local tokens (+ cached session fallback) | `~/.codex/auth.json` + `~/.codex/sessions/` |
| **Google Antigravity** | Plan tier, 5h & weekly limits for Gemini models and for Claude & GPT models, reset timers | Running Antigravity app; if it is closed, a hidden, short-lived `agy` (Antigravity CLI, e.g. installed by T3 Code) signed in with your Antigravity Google login; else Antigravity OAuth refresh config (`acp_token.json`) |
| **GitHub Copilot** | Plan tier, Chat / Completions / Premium quota snapshots, monthly reset date | `GITHUB_TOKEN`, Copilot `apps.json`/`hosts.json`, or `gh auth token` |
| **Gemini CLI** | Cloud Code Assist quota pools when Gemini CLI uses "Login with Google" (renews an expired login in memory with the installed Gemini CLI's own OAuth client). Google has ended this for most personal accounts, and the card says so | `~/.gemini/oauth_creds.json` + `~/.gemini/settings.json` |
| **Kiro** | Plan tier, monthly credits used of your allowance (plus trial/bonus credits when you have them), reset date | Kiro CLI login (`%LOCALAPPDATA%\Kiro-Cli\data.sqlite3`, read-only) |
| **Cline** | Pay-as-you-go credit balance in dollars, same as the Cline app | `~/.cline/data/settings/providers.json` |
| **Mistral Vibe** | Plan tier (Mistral only shows Vibe usage on console.mistral.ai, not to API keys) | Vibe's API key in Windows Credential Manager (`ai.mistral.vibe`) or `MISTRAL_API_KEY` |
| **OpenCode** | Today & 7d tokens, today's sessions, and spend this week (when not on free models) | `~/.local/share/opencode/opencode.db` (read-only) |
| **Kilo** | Today & 7d tokens, today's sessions, and spend this week (when not on free models) | `~/.local/share/kilo/kilo.db` (read-only) |

Kiro and Cline refresh their own logins while they run. If one has been closed for a while, Hoversage keeps showing its last numbers (nothing was used in the meantime) until a limit resets.

Disconnected providers stay hidden by default so the popup never feels cluttered. You can toggle offline providers or hide individual tools anytime in **Settings**.

## Install

1. Download **`hoversage.exe`** from the [latest GitHub Release](https://github.com/sscoob/Hoversage/releases/latest).
2. Double-click `hoversage.exe` — it appears immediately in your Windows system tray.
3. Hover the tray icon for a quick usage glance (each tool's tightest limit), left-click to open the flyout, middle-click to refresh, or right-click for the menu (refresh, copy a usage summary, settings, **Start with Windows**, limit alerts, check for updates, quit).
4. Drag the flyout by its header to put it anywhere; it remembers the spot. Double-click the header to snap it back to the tray.
5. Hover a usage bar to see the exact local reset time. Click a provider's name (Claude Code, Codex, Copilot, Cline, Mistral Vibe) to open its own usage page.
6. To update, just run the new `hoversage.exe`: it takes over from the running copy, and **Start with Windows** follows it.

### Keyboard Shortcuts (flyout open)

| Key | Action |
| :--- | :--- |
| `R` or `F5` | Refresh now |
| `Ctrl+C` | Copy a readable usage summary |
| `T` | Switch dark / light |
| `P` | Switch % used / % left |
| `S` | Open or close Settings |
| `Tab`, `Enter` / `Space` | Move between and press buttons |
| Arrows, `Page Up/Down`, `Home/End` | Scroll |
| `Esc` | Leave Settings, then close |

### Optional CLI Flags

```powershell
# Launch and open the flyout immediately
.\hoversage.exe --open

# Print live usage snapshot as JSON to stdout and exit
.\hoversage.exe --json

# Print version
.\hoversage.exe --version
```

## Build from Source

Requires Windows 10/11 and the Rust MSVC toolchain (`x86_64-pc-windows-msvc`):

```powershell
git clone https://github.com/sscoob/Hoversage.git
cd Hoversage
cargo build --release
```

The standalone executable will be at `target\release\hoversage.exe`.

Run the unit test suite:

```powershell
cargo test
```

## Tech Stack

- **Language:** Rust (2021 edition)
- **Windowing & Tray:** Native Win32 (`Shell_NotifyIconW`, DWM rounded corners, Per-Monitor V2 HiDPI)
- **Rendering:** Direct2D + DirectWrite (hardware-accelerated ClearType typography, released when hidden)
- **HTTP:** `ureq` with rustls (no async runtime bloat, zero redirects on authenticated requests)

## License

[MIT](LICENSE)
