<p align="center">
  <img src="docs/screenshots/hero.png" alt="Swapbar: the menu bar popover in light and dark mode, showing four Claude accounts with plan badges, 5h and Fable quotas, and token cost">
</p>

<p align="center">
  Every Claude and Codex account's quota in view, one click to switch.<br>
  A macOS menu bar app, and a Windows tray app, for <a href="https://github.com/realiti4/claude-swap"><code>claude-swap</code></a> (cswap).
</p>

<p align="center">
  <a href="https://github.com/afatmustafa/swapbar/releases/latest"><img src="https://img.shields.io/github/v/release/afatmustafa/swapbar" alt="Latest release"></a>
  <a href="https://github.com/afatmustafa/swapbar/releases"><img src="https://img.shields.io/github/downloads/afatmustafa/swapbar/total" alt="Downloads"></a>
</p>

<p align="center">
  <a href="https://github.com/afatmustafa/swapbar/releases/latest"><b>Download</b></a> ·
  <a href="https://swapbar.afat.me">Website</a> ·
  <b>English</b> | <a href="README.tr.md">Türkçe</a>
</p>

<p align="center">
  <img src="docs/screenshots/popover.png" width="864" alt="Swapbar popover in light and dark mode: the Claude / Codex control, four Claude accounts with 5h, 7d and Fable quota bars, and today's and 30-day cost by account and model">
</p>

Swapbar shows the 5h, 7d and per-model (Fable) quotas of every cswap account at a glance, switches accounts with one click, and summarizes token usage and cost from Claude Code transcripts. With [codex-auth](https://github.com/Loongphy/codex-auth) it does the same for your Codex accounts, and a usage details window looks back up to 90 days.

## Features

- **API keys.** Choose **Settings › Accounts › Add API key…** or use the setup assistant. Paste an Anthropic Console key into the masked field. Swapbar passes it to `cswap add-token -` over standard input. cswap saves a separate account without checking the key online. You can rename it under Accounts. API usage is billed separately.
- **API balances and budgets.** Select **Enter balance** and enter the USD amount from [Billing](https://platform.claude.com/spending/billing). For 30 days, Swapbar deducts estimated Claude Code usage attributed to this account on this device. Update the amount after top-ups or spending elsewhere. **Monthly budget** tracks the local calendar month. Low quota notifications alert you at the selected threshold and at 100%. To enforce a cap, use [Spend limits](https://platform.claude.com/spending/spend-limits). Clear either field to remove it.
- **Setup assistant.** On first run Swapbar checks for Claude Code and claude-swap, installs claude-swap if it's missing (with `uv`, installing `uv` too if needed), and adds your accounts one by one: each signs in through `claude auth login` in the browser, cswap saves the login, and Claude Code switches back to the account it was using.
- **All accounts, one glance.** Each account shows its plan (Max 20x, Max 5x, Pro, Team Premium/Standard) and gets 5h, 7d and per-model (Fable) bars with time to reset, plus its spend limit when it has one (e.g. "$13.50 / $50.00"). For seats billed by usage alone, such as some Enterprise seats, the spend limit is the quota. A bar turns red at the low-quota level (15% left by default) and yellow 25 points above it.
- **One-click switching.** Click an inactive account to run `cswap switch`. The active account is marked **current**, and accounts left out of auto-rotation show as **paused**.
- **Pace warnings.** A marker on a bar shows where an even pace would be when an account is using a window too fast, and the row says when the window would run out if that comes before its reset. A notification warns about the current account once per window.
- **Switch suggestion.** When the current account's tightest window drops to the low-quota level (15% left by default), a banner names the account with the most room and switches to it in one click. That account is also marked **suggested** in the list.
- **Notifications.** A notification when the current account runs low, with a **Switch** button for the best other account, another when a depleted account's quota resets, and a warning 3 days before an account's saved login expires (claude-swap 0.27+), with **Sign in again** on its row.
- **Why usage is missing.** When cswap can't fetch an account's usage, the row says why and when it tries again: "couldn't fetch usage: rate limited · retrying at 14:32" (claude-swap 0.27+).
- **Codex accounts.** With [codex-auth](https://github.com/Loongphy/codex-auth) installed (`npm install -g @loongphy/codex-auth`, or **Install** in the Codex tab), a **Claude / Codex** control tops the popover and the Codex tab lists your Codex accounts with their 5h and weekly quota. Click one to switch. After a switch Swapbar restarts Codex's background service once no Codex turn is running, so running work isn't cut off, and tells conversations the usage limit stopped to continue on the new account (both can be turned off in Settings › Auto-switch › Codex). Without codex-auth and without Codex logs there is no tab control; the rest of the popover stays as it was, apart from the **Usage** item in the footer and **Details ›** in the Usage header. Notifications and the number beside the menu bar icon can cover Codex too (Settings › Menu Bar, System Tray on Windows, › **Also show Codex quota**); on Windows the tray icon keeps showing Claude's number and the Codex quota goes in its tooltip.
- **Codex quota source.** By default Swapbar reads Codex quota from codex-auth's last snapshot and Codex's own logs, and asks OpenAI for nothing. Turning on **Get Codex quota from OpenAI's servers** (Settings › Accounts › Codex) makes it always current and includes other machines, but sends your ChatGPT sign-in token to OpenAI, which codex-auth warns may break OpenAI's terms. Off by default.
- **Usage details.** **Details ›** in the popover's Usage header (or **Usage** in its footer, or the tray icon's menu on Windows) opens a window with cost at API prices, tokens, requests and cache share for Today, 7, 30 or 90 days, for Claude or Codex, filtered by account and project: daily cost by account, per model, per account, per project, a weekday and hour heatmap and the token split. Swapbar keeps 90 days of usage for it.
- **Remote Control after a switch (experimental).** Claude Code stops a session's Remote Control when the account changes. With Settings › Auto-switch › **Bring Remote Control back** on, Swapbar types `/remote-control` into the sessions that lost it; each comes back as a new session under the new account. It works for sessions in Terminal on macOS and in a console on Windows, never types into a dialog, and can be turned off per account. Off by default.
- **Global shortcuts.** `⌃⌥S` opens Swapbar from any app; `⌃⌥⇧S` switches to the account with the most quota left. No Accessibility permission needed.
- **Update check.** Swapbar checks GitHub for a new release at launch and every 6 hours and shows a **Download** banner when one is out. It checks PyPI for a new claude-swap too, and **Update** runs `cswap upgrade`.
- **Quota in the menu bar.** The Swapbar icon is followed by the active account's quota, as `5h` or `5h · 7d`, shown as remaining or used.
- **Token and cost summary.** Today and 30-day totals for cost, tokens, requests, output and cache reads, cost per account (worked out from cswap's switch log, `cswap run` sessions and each profile's login) and per model, and a bar splitting input, cache read, cache write and output.
- **English and Turkish.** Follows the system language, or pick one in Settings › General.
- **Light and dark.** Follows the system appearance, or set it to Light or Dark in Settings.
- **Small and native.** Rust and [gpui](https://crates.io/crates/gpui) (Zed's UI framework), a universal binary for Apple Silicon and Intel, about 4 MB.

## Codex and usage details

<p align="center">
  <img src="docs/screenshots/popover-codex.png" width="864" alt="The popover's Codex tab in light and dark mode: three Codex accounts with plan badges, 5h and weekly quota bars, and Codex usage at OpenAI's API prices">
</p>

The **Codex** tab lists the accounts codex-auth knows, with their 5h and weekly quota; click one to switch. Its Usage section prices Codex's own logs at OpenAI's API rates.

<p align="center">
  <img src="docs/screenshots/details.png" alt="The usage details window: Claude in light mode and Codex in dark mode, each with 30 days of cost by account, per model, per account and per project, and a weekday and hour heatmap">
</p>

**Details ›** opens the usage details window: Today, 7, 30 or 90 days of cost, tokens, requests and cache share, for Claude or Codex, filtered by account and project, compared with the period before.

## Settings

Open **Settings…** from the popover. Preferences are stored in `~/.config/swapbar/settings.json` (`%APPDATA%\Swapbar\settings.json` on Windows).

<table>
  <tr>
    <td width="50%"><img src="docs/screenshots/settings-general-dark.png" alt="General settings in dark mode"></td>
    <td width="50%"><img src="docs/screenshots/settings-menubar.png" alt="Menu Bar settings"></td>
  </tr>
  <tr>
    <td><b>General:</b> theme (System / Light / Dark), language (System / English / Türkçe), launch at login (LaunchAgent), refresh intervals, show or hide the usage section.</td>
    <td><b>Menu Bar</b> (System Tray on Windows): percentage mode (remaining / used), title next to the icon (icon only / 5h / 5h · 7d), 7-day window, per-model limits, reset times; with Codex available, <b>Also show Codex quota</b>.</td>
  </tr>
  <tr>
    <td><img src="docs/screenshots/settings-accounts.png" alt="Accounts settings"></td>
    <td><img src="docs/screenshots/settings-auto.png" alt="Auto-switch settings"></td>
  </tr>
  <tr>
    <td><b>Accounts:</b> add an account, rename (<code>cswap alias</code>), reorder (<code>cswap swap</code>), sign a broken login in again, remove; show or hide each account in the menu, include it in auto-rotation (<code>cswap enable/disable</code>). With Codex available, a Claude / Codex tab control on top shows your Codex accounts (<code>codex-auth</code>): rename, reorder, sign in again, remove, add, a switch point and auto-rotation per account, and the toggle for getting Codex quota from OpenAI's servers.</td>
    <td><b>Auto-switch:</b> cswap's <code>autoswitch.*</code> settings (<code>cswap config set</code>), reset to defaults. With <b>Switch automatically</b> on, Swapbar runs a <code>cswap auto</code> round with every refresh; a switch point per account is set on the Accounts page.</td>
  </tr>
</table>

## Installation

### Homebrew

```sh
brew install --cask afatmustafa/tap/swapbar
```

The cask installs Swapbar into Applications; `brew upgrade --cask swapbar` updates it. On first launch the setup assistant installs [`claude-swap`](https://github.com/realiti4/claude-swap) if needed and adds your accounts.

### Download

1. Download `Swapbar.dmg` from the [latest release](https://github.com/afatmustafa/swapbar/releases/latest) and drag Swapbar to Applications.
2. Open Swapbar. Its icon appears in the menu bar, and the setup assistant opens if claude-swap or your accounts are missing. It needs [Claude Code](https://claude.com/claude-code) to sign in to accounts.

Swapbar looks for `cswap` at `~/.local/bin/cswap`, `/opt/homebrew/bin/cswap` and `/usr/local/bin/cswap`. Set `CSWAP_BIN` to use another path (`CLAUDE_BIN` and `UV_BIN` work the same way for `claude` and `uv`).

Releases from 0.1.1 on are signed with a Developer ID and notarized by Apple, so Swapbar opens with a double-click. Version 0.1.0 is not: macOS blocks its first launch, and you allow it with **Open Anyway** under System Settings → Privacy & Security.

To launch at login, turn on **Launch at login** in Settings.

### Build from source

```sh
./scripts/bundle.sh                    # release build, produces target/Swapbar.app
./scripts/bundle.sh --universal        # arm64 + x86_64
./scripts/dmg.sh                       # target/Swapbar.dmg from the bundle
cp -R target/Swapbar.app /Applications/
```

Requirements:

- Rust toolchain
- Xcode. gpui is built with the `runtime_shaders` feature, so the Metal toolchain is not needed.

### Windows

Swapbar also runs on Windows 10 and 11, in the system tray.

1. Download `Swapbar-windows-x64.zip` from the [latest release](https://github.com/afatmustafa/swapbar/releases/latest), unzip it anywhere and run `Swapbar.exe`. The exe isn't code-signed yet, so SmartScreen may ask first: **More info › Run anyway**.
2. Windows 11 puts new tray icons under the **^** arrow next to the clock. Drag Swapbar onto the taskbar to keep it in sight.

The setup assistant works the same way: it installs claude-swap with `uv` (and `uv` with Astral's PowerShell installer if it's missing). Swapbar looks for `cswap.exe` in `%USERPROFILE%\.local\bin` and on `PATH`, and for Claude Code's `claude.exe` or npm's `claude.cmd`.

What's different on Windows:

- **Tray icon.** A tray icon has no room for text beside it, so with **Number in the icon** on, the active account's 5h percentage replaces the logo. Hover it for the 5h and 7d figures. Click to open Swapbar; right-click for Open, Settings and Quit.
- **Notifications** come from the tray icon and have no **Switch** button yet. Click one to open Swapbar, where the switch suggestion is one click away.
- **Shortcuts** are `Ctrl+Alt+S` and `Ctrl+Alt+Shift+S`.
- **Launch at login** adds Swapbar to `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`. Settings and caches live in `%APPDATA%\Swapbar`.

To build it yourself, install Rust and the Visual Studio Build Tools (MSVC and the Windows SDK), then:

```powershell
cargo build --release                  # target\release\swapbar.exe
./scripts/package-windows.ps1          # target\Swapbar-windows-x64.zip
python scripts/ico.py                  # assets\AppIcon.ico from AppIcon.icns (needs Pillow)
```

## How it works

| Data | Source |
|---|---|
| Accounts, 5h/7d/Fable quotas | `cswap list --json`, every 60 seconds. cswap calls the Anthropic usage API itself. That endpoint allows roughly 30 requests per hour per account, so cswap manages the polling cadence. |
| Account switching | `cswap switch <n> --json` |
| Tokens and cost | `~/.claude/projects/**/*.jsonl`, plus `CLAUDE_CONFIG_DIR`, `~/.claude-*` profiles and cswap session directories. Entries are deduplicated by `message.id:requestId` and rescanned incrementally every 2 minutes. |
| Prices | Built-in table with a [models.dev](https://models.dev/api.json) overlay (cached for 24 hours). 1h cache write = 2× input, 5m cache write = 1.25× input. |

Caches live in `~/.config/swapbar/` (`usage-cache-v5.json`, `codex-usage-cache-v2.json`, `model-rates-v2.json`; on Windows `%APPDATA%\Swapbar\`). Each cache version has a file of its own, so two Swapbar versions on one machine never wipe each other's, and a new version keeps the history of logs that are gone.

Cost figures are estimates at API list prices, not your subscription bill.

Swapbar does not talk to Anthropic directly. Quotas come from cswap, and usage is read from transcripts on your Mac.

## Development

```sh
cargo run                                          # click the Swapbar icon in the menu bar
SWAPBAR_OPEN=1 cargo run                           # open the popover on launch
SWAPBAR_SETTINGS=1 SWAPBAR_PAGE=about cargo run    # open settings on a given page
SWAPBAR_DEBUG=1 cargo run                          # geometry and scan logs
cargo run -- --scan                                # headless: print the token and cost summary
./scripts/icon.sh                                  # rebuild assets/AppIcon.icns from AppIcon.svg
```

`SWAPBAR_PAGE` accepts `menubar`, `accounts`, `auto` and `about`; anything else opens General.

The popover and settings screenshots use demo accounts and generated transcripts. Usage and quota figures in the header image are illustrative.

### Files

- `src/main.rs`: app state, timers, window open/close, menu bar title
- `src/statusbar.rs`: NSStatusItem (cocoa), click callback, screen geometry
- `src/cswap.rs`: bridge to cswap (`list`, `switch`, `add`, `remove`, `alias`, `swap`)
- `src/setup.rs`: finding `claude`/`cswap`/`uv`/`brew`, installing claude-swap, `claude auth login`
- `src/onboarding.rs`: setup assistant window
- `src/i18n.rs`: English/Turkish strings (`l()`, `lf!`) and cswap time strings in Turkish
- `src/dialog.rs`: native NSAlert confirmations and text prompts
- `src/advice.rs`: switch suggestion, pace, notification events
- `src/remote.rs`: bringing Remote Control back after a switch: reading a Claude Code screen, deciding whether typing is safe, the watch and its log
- `src/terminal_app.rs`: reading and typing into Terminal tabs over AppleScript (macOS); `src/win/console.rs` does the same for Windows consoles
- `src/usage.rs`: JSONL scanner, cache, period summaries
- `src/pricing.rs`: model prices
- `src/assets.rs`: embedded SVG icons (AssetSource)
- `src/theme.rs`: light/dark appearance
- `src/ui.rs`: popover UI
- `src/settings.rs`: preferences model, LaunchAgent
- `src/settings_ui.rs`: settings window and About page
- `src/win/`: the Windows versions of `statusbar`, `dialog`, `notify`, `hotkey` and `theme` (tray icon, task dialogs, tray notifications, RegisterHotKey), and the hidden window that receives their messages
- `build.rs`, `assets/windows/swapbar.rc`: the exe's icon and version info on Windows

### Website

The landing page lives in its own repository, `swapbar-website`.

## Credits

Icons are [Hugeicons](https://hugeicons.com/?via=afat) stroke-rounded (MIT, in `assets/icons/`). Account data and switching come from [claude-swap](https://github.com/realiti4/claude-swap).

Made by [Mustafa Afat](https://afat.me).
