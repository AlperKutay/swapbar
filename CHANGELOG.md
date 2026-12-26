# Changelog

All notable changes to Swapbar. The website shows the same notes at
[swapbar.afat.me/changelog](https://swapbar.afat.me/changelog).

## Unreleased

### Added

- **Windows.** Swapbar runs on Windows 10 and 11 as a system tray app, from the same code: the popover, Settings, the setup assistant, account management, notifications, global shortcuts (`Ctrl+Alt+S`, `Ctrl+Alt+Shift+S`) and launch at login. The tray icon shows the active account's 5h percentage in place of the logo, with both windows in its tooltip, and a right-click menu opens Swapbar, Usage details or Settings, or quits. Notifications have no **Switch** button yet; clicking one opens Swapbar. Releases include `Swapbar-windows-x64.zip`.
- **Spend limits.** Accounts with a monthly spend limit (Anthropic's extra usage) get a **USD** row with what's spent, the limit and when it resets: "$13.50 / $50.00 · 5d 7h". Seats billed by usage alone, such as some Enterprise seats, have no 5h or 7d window; for them the spend limit is the quota. It colours the bar, decides the switch suggestion and the shortcut's pick, sends the low-quota and reset notifications, and shows in the menu bar or tray icon. Beside a plan's 5h and 7d windows it stays informational, as in cswap.
- **Automatic switching.** Turn on Settings › Auto-switch › **Switch automatically** and Swapbar runs a `cswap auto` round with every account refresh: when the active account reaches the threshold on that page, cswap switches to another one, by the strategy set there, and a notification says which. Before, switching only happened while `cswap auto` or cswap's macOS menu bar service ran, and there was no such service on Windows. Off by default.
- **A switch point per account.** Settings › Accounts gives each account in auto-rotation its own **Switch at** value, which replaces the Auto-switch threshold for that account only (`cswap threshold`, in claude-swap 1.0). **Use default** puts it back on the global one.
- **Type a value.** Click the number in a stepper on the Auto-switch page, or an account's switch point, to type any value, such as 97.5.
- **Bring Remote Control back (experimental).** Claude Code stops a session's Remote Control when the account changes. With Settings › Auto-switch › **Bring Remote Control back** on, Swapbar watches the Claude Code sessions for ten minutes after a switch it makes, automatic or by hand, and types `/remote-control` into each one that prints Claude Code's account-changed notice. The session comes back as a new one under the new account, so open claude.ai/code or the Claude app signed in to that account. Swapbar never types into a dialog. On Windows it puts the command in the input box, checks that nothing else is in there, and takes it back out if something is. On macOS it works for sessions in Terminal, waits while the box holds text, and macOS asks once whether Swapbar may control Terminal. Settings › Accounts turns it off for single accounts. What it saw and typed is in `remote-control.log` next to `settings.json`. It has been tried against stand-in sessions on both systems, not yet through a real switch. Off by default.

- **Keep sessions going after a switch.** Claude Code ties a session to the account it started on: when the account changes, each open session stops at "This session belongs to another account" and waits for an answer, so an automatic switch left work standing until someone came back. With Settings › Auto-switch › **Keep sessions going after a switch** on, Swapbar gives Claude Code's own "Continue, and don't ask again" answer ahead of time for every pair of cswap's accounts (`approvedAccountMoves` in `~/.claude.json`, written under Claude Code's lock, nothing else in the file touched). A session's history then goes on under whichever account is in use, and that account's organization admins may be able to read it. Turning it off takes back only the answers Swapbar gave; what it did is in `account-moves.log` next to `settings.json`. Off by default.

- **Codex accounts.** With [codex-auth](https://github.com/Loongphy/codex-auth) installed (`npm install -g @loongphy/codex-auth`), a **Claude / Codex** control appears at the top of the popover and the Codex tab lists your Codex accounts with their 5h and weekly quota; click one to switch. Codex runs its sessions in a background service that keeps the login it started with, so after a switch Swapbar restarts that service once no Codex turn is running (Settings › Auto-switch › Codex › **Restart Codex's service after a switch**, on by default); open Codex windows reconnect. Settings › Accounts has the same list with rename, remove and **Add Codex account…**, and can install codex-auth with npm. Without codex-auth and without Codex logs there is no Claude / Codex control; the popover otherwise stays as it was, apart from the **Usage** item in the footer and **Details ›** in the Usage header (see Usage details).
- **Codex quota source.** Quota comes from codex-auth's last snapshot and Codex's own logs, with no call to OpenAI. Turning on **Get Codex quota from OpenAI's servers** (Settings › Accounts › Codex) asks OpenAI instead, which is always current and includes other machines, but sends your ChatGPT sign-in token to OpenAI's usage service, which codex-auth warns may break OpenAI's terms. Off by default.
- **Codex on the menu bar and in notifications.** Settings › Menu Bar (System Tray on Windows) › **Also show Codex quota** adds the current Codex account's quota after Claude's (`C 66% · X 91%`); on Windows the tray icon keeps Claude's number and the tooltip gets a Codex line. Low-quota and reset notifications work for the current Codex account too, titled "Codex", without a **Switch** button.
- **Codex auto-switch.** Settings › Auto-switch has a **Claude / Codex** switch like Accounts; on Codex, **Switch Codex automatically**: after each Codex refresh, when the current Codex account's fuller window (5h or weekly) reaches the threshold there (95% by default), Swapbar switches to the account with the most room left, if it has at least 10 points more, and a notification says which. Accounts with **Auto-rotation** off (Settings › Accounts › Codex) and accounts with no quota reading are never picked; at most one automatic switch in 5 minutes, unless the account is used up. The hysteresis, cooldown and strategy (most room, or soonest weekly reset) can be set on the same page, as for Claude. Off by default.
- **Codex work goes on after the limit.** A Codex turn that is running when Swapbar switches stays on the old account, so a long one could still hit the limit and stand still. Once Codex's service has restarted on the new account, Swapbar tells the conversations the limit stopped to continue where they left off (`codex queue`), each stopped turn once, with the permissions they had; only conversations in the terminal, VS Code or the Codex app, not `codex exec` runs or other programs' sessions. Settings › Auto-switch › Codex › **Continue work the limit stopped**, on by default. What it did is in `codex-switch.log` next to `settings.json`.
- **Codex accounts like Claude's.** Settings › Accounts › Codex gives each account its own **Switch at** value, **Sign in again**, **Move up** and **Move down**, and says when a login was turned down. The popover's Codex tab suggests a switch when the current account runs low, and marks a window that is used faster than its pace.
- **Version in Settings.** The installed version is at the bottom left of the Settings window.
- **Usage details.** A window with cost at API prices, tokens, requests and cache share for Today, 7, 30 or 90 days, for Claude or Codex, filtered by account and project: daily cost by account, per model, per account, per project, a weekday and hour heatmap and the token split. Open it from **Details ›** in the popover's Usage header, the **Usage** item in the footer, or the tray icon's right-click menu on Windows.
- **90 days of usage history.** Swapbar keeps usage for 90 days, with the project and session of each request, so the details window can look back that far. Codex usage is read from `~/.codex` (or `CODEX_HOME`) and priced at OpenAI's API rates. The usage cache now has a file per version (`usage-cache-v5.json`), so an older Swapbar on the same machine no longer wipes it, a new version keeps the history of logs that are gone, and each log's project is stored once, which roughly halves its size.

### Changed

- The auto-switch threshold steps by 1 instead of 5 and goes up to 99.9%, the most cswap takes. Steps of 5 left values like 96 to 98 out of reach.

### Fixed

- **Far fewer disk writes.** While Claude Code or Codex worked, Swapbar rewrote its whole usage cache (16 MB for a heavy user) at every usage refresh, about 0.5 GB an hour. It now writes it at most every 30 minutes and when it quits; the numbers on screen refresh as often as before, and after a crash the missing part is read from the logs again.
- **Update claude-swap on Windows.** `cswap upgrade` only prints the uv command on Windows, so the **Update** button failed. Swapbar now runs `uv tool upgrade claude-swap` itself there.
- **A new Codex account showed the old one's quota.** A Codex session or app-server started before a switch keeps spending the account it started on, but codex-auth's local reading went to the account switched to. Swapbar now tells the accounts apart by when their windows reset: the reading stays with the old account, and the new one shows no quota until it is used.
- **A large transparent window on Windows.** After sleep, a monitor turning off or a game changing the display mode, an empty see-through window could appear, and closing it with Alt+F4 quit Swapbar. It was the hidden window that keeps Swapbar running in the tray; it now stays hidden and ignores Alt+F4.

## 0.4.1

### Fixed

- The pace warning under an account row was cut off with an ellipsis when it didn't fit, which in Turkish hid the time the quota runs out. It wraps onto a second line now.

Thanks to [@hozdemir](https://github.com/hozdemir) for the fix.

## 0.4.0

### Added

- **Login expiry warning.** Three days before an account's saved login expires, its row says "login expires in 2 days · Sign in again", and the link opens the sign-in flow. Settings › Accounts shows the same line, and a notification warns once per login. Turn the notification off in Settings › Notifications. Needs claude-swap 0.27 or later.
- **Why usage is missing.** When cswap can't fetch an account's usage, the row now says why and when it tries again: "couldn't fetch usage: rate limited · retrying at 14:32". Needs claude-swap 0.27 or later; older versions still show "couldn't fetch usage".
- **claude-swap updates.** The update check also looks for a newer claude-swap on PyPI. When there is one, the popover and Settings › General offer **Update**, which runs `cswap upgrade`. Pre-releases are never offered.

### Changed

- **Bar colours follow the low-quota level.** A bar turns red at the level set in Settings › Notifications › Low quota at, and yellow 25 points above it. Before, the bars turned red at 15% and yellow at 40% whatever the setting, so a bar could stay green while the banner and the notification already called the account low. The default 15% keeps the old 15 / 40 split.

### Fixed

- One malformed entry in `cswap list --json`, such as a `null` percentage in one window, hid every account behind "couldn't read `cswap list` output". Only the part that doesn't fit is left out now, and the other accounts still show.
- The token and cost summary could miscount. One invalid byte in a transcript left that whole file out and had it re-read on every refresh. Transcript lines over 512 KB, such as a reply that writes a large file, were skipped. In time zones where a DST change skips or repeats midnight, Today, 7 days and 30 days all counted the full 31 days.
- At launch, notification permission is now also requested when only the pace warning is on.
- "unknown account" in the cost list is translated.

Thanks to [@musabustun](https://github.com/musabustun) for the colour, cost summary and `cswap list` fixes.

## 0.3.0

### Added

- **Turkish.** The whole interface (popover, Settings, setup assistant, notifications and dialogs) is in English or Turkish. It follows the macOS language by default; pick one in Settings › General › Language.
- **Setup assistant.** On first run (no claude-swap, or no accounts) a setup window checks for Claude Code and claude-swap and installs claude-swap with `uv` (and `uv` itself with Homebrew or Astral's installer if needed). It then adds your accounts one at a time: Claude Code signs in to each in the browser (`claude auth login`), cswap saves the login, and Claude Code switches back to the account it was using. Open it again from Settings › Accounts.
- **Account management.** Settings › Accounts can add an account, rename it (alias), move it up or down, remove it, and **Sign in again** when its saved login stopped working or belongs to another account. cswap's duplicate-login warning shows on that page.
- **Pace warnings.** When an account is using a window faster than an even pace would, a small marker on its bar shows where it should be by now. If it would run out before the window resets, the row says when: "At this pace, 5h runs out around 14:53, before its 16:38 reset". A notification gives the same warning for the current account once per window, with a **Switch** button when another account has clearly more room. Turn the marker off in Settings › Menu bar, and the notification in Settings › Notifications. The projection comes from cswap.

### Fixed

- Account errors in the popover read as words ("couldn't fetch usage", "saved login belongs to another account") instead of cswap's status codes.
- Accounts whose latest usage fetch failed (for example rate-limited by the usage endpoint) showed only "unavailable". They now show cswap's last good reading, and how old it is, as `cswap watch` does.

## 0.2.0

### Added

- **Quota notifications.** A notification when the current account runs low, with a **Switch** button for the account with the most quota left, and another when a depleted account's quota resets. Turn each on or off, and set the low-quota level, in Settings › Notifications.
- **Switch suggestion.** Once the current account's tightest window reaches the low-quota level (15% left by default), the popover shows which account has the most room and switches to it in one click. That account is marked **suggested** in the list.
- **Global shortcuts.** `⌃⌥S` opens Swapbar from any app, and `⌃⌥⇧S` switches to the account with the most quota left. No Accessibility permission needed; turn them off in Settings › General.
- **Cost per account.** The usage section splits cost by account. The account comes from cswap's switch log for the default profile, from the slot number for `cswap run` sessions, and from the login of each other profile.
- **Update check.** Swapbar looks for a new release on GitHub at launch and every 6 hours and shows a **Download** banner when one is out. Check by hand, or turn it off, in Settings › General.
- **Homebrew.** `brew install --cask afatmustafa/tap/swapbar`.

### Fixed

- The popover could stay on screen after opening Settings and then ignore clicks outside it and on the menu bar icon.
- Amounts that round up to a whole dollar showed as `$0.100` instead of `$1.00`.

## 0.1.1

### Changed

- Releases are signed with a Developer ID and notarized by Apple, so Swapbar opens with a double-click.
- The DMG background uses the Swapbar mark in its menu bar.

### Fixed

- The menu bar popover sometimes didn't close, or reopened right after closing.

## 0.1.0

First release: every cswap account's 5h, 7d and per-model quota in the menu bar, one-click switching, token and cost totals from Claude Code transcripts, light and dark mode, and a settings window for cswap's auto-switch options.
