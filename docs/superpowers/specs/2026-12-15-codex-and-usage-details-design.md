# Codex accounts and a usage details window

Date: 2026-12-15 · Status: reviewed; open questions answered by the user

## Intent

The user runs both Claude Code and Codex, with more than one account on each. Swapbar
already shows every Claude account's quota, switches with one click and summarizes
token cost. They want the same for Codex in the same app, and a separate window that
shows their usage in detail, for both products, so they can look at it more closely
than the popover's small summary.

## Goals

1. **Codex in the popover.** A segmented control at the top of the popover switches
   between **Claude** and **Codex** (option B of the mockups). Each tab shows that
   product's accounts in the same row style as today, and its own usage summary.
2. **Switch Codex accounts in one click**, rename, remove and add them, through
   [codex-auth](https://github.com/Loongphy/codex-auth) (the Codex counterpart of cswap).
3. **A usage details window** with the content of the approved mockup
   (`.superpowers/brainstorm/*/content/usage-detail.html`):
   - filter row: product (Claude / Codex), period (Today / 7 / 30 / 90 days),
     account, project;
   - four tiles: cost at API prices (with change against the previous period of the
     same length), tokens (with daily average), requests (with busiest day), share of
     cache reads (with an estimate of what caching saved);
   - daily cost, stacked by account;
   - by model (cost, tokens, share);
   - by account (cost, requests, how often the 5h window ran out);
   - by project (cost, sessions, share);
   - "when do I use it": a weekday × hour heatmap of requests;
   - token split bar (input / cache read / cache write / output).
4. **Ways in:** a **Details ›** link in the popover's Usage header, a **📊 Usage**
   item in the popover footer (still there when the Usage section is hidden), and a
   **Usage details…** item in the tray icon's right-click menu (Windows already has
   that menu; on macOS add it where the status item's menu lives, if there is one).
5. Both platforms the fork ships: Windows and macOS.

## Non-goals

- Auto-switch, per-account thresholds, Remote Control reconnect and keep-sessions for
  Codex. They stay Claude-only (no codex-auth counterpart).
- Swapbar handling Codex credentials itself, or copying `auth.json` files around.
  codex-auth owns credentials and the switch, as cswap does for Claude.
- Restarting Codex after a switch. Codex CLI/App must be restarted by the user for a
  switch to take effect; say so in the switch result, don't automate it.
- Redeeming Codex reset credits (`codex-auth reset`).

## Anti-goals

- Anything that silently sends the user's ChatGPT token to OpenAI. The default must
  not call OpenAI's usage endpoints (see Quota source).
- Changing what Claude-only users see. With codex-auth absent and no Codex data, the
  popover looks as it does today: no segmented control.
- Slowing the popover: the details window's 90-day scan must not block the UI or
  delay the popover's own refresh.

## Constraints and facts found

- **codex-auth JSON API** (`docs/json-api.md` in its repo, `schema_version: 1`):
  `list [--api|--skip-api] [--active] --json`, `switch <account_key> --json`,
  `remove <selector>… --json`, `alias set|clear`, `login`. Account objects carry
  `account_key` (stable; use it for switch/remove), `email`, `alias`, `plan`
  (normalized: `plus`, `pro`, `business`, `enterprise`, …), `active`,
  `usage.primary` / `usage.secondary` (`used_percent`, `window_minutes`, `resets_at`
  in Unix seconds), `usage.source` (`api|local|cache|none`), `usage.refresh.status`.
  Clients must ignore unknown fields. Installed with `npm install -g
  @loongphy/codex-auth`. Not installed on the user's PC today; Codex CLI is (npm).
- **Codex session logs** `~/.codex/sessions/YYYY/MM/DD/rollout-*.jsonl` (honour
  `CODEX_HOME`):
  - `session_meta.payload`: `creator_account_id` (matches the account part of
    codex-auth's `account_key`), `cwd`, `timestamp`, `session_id`;
  - `token_usage_record.payload`: `response_id` (dedupe key), `model`,
    `usage{input_tokens, cached_input_tokens, cache_write_input_tokens,
    output_tokens, reasoning_output_tokens}` — one per model request;
  - `event_msg` / `token_count.payload.rate_limits`: `primary` and `secondary`
    windows with `used_percent`, `window_minutes`, `resets_at`, written while Codex is
    in use (may be `null` on some builds).
  - Older logs may lack `token_usage_record`; fall back to differences of
    `token_count.info.last_token_usage` with the model from the latest
    `turn_context`.
- **Claude side today:** `usage.rs` scans `~/.claude/projects/**/*.jsonl`
  incrementally with a 31-day lookback (`LOOKBACK_DAYS`); `Rec` has time, model and
  token counts; `attribution.rs` assigns an `Owner` per record. No project field yet;
  the project is the transcript's `cwd` field (or its `projects/<dir>` folder).
- **Prices:** `pricing.rs` has a built-in Claude table plus a models.dev overlay
  cached 24h. OpenAI models (e.g. `gpt-6.3-astra`) need rates from the overlay; a
  model without a rate counts tokens but no cost, and the UI says "no price".
- The fork keeps upstream-friendly structure: new modules rather than threading Codex
  through cswap code; English and Turkish strings via `l(...)`.

## Approaches considered

| Approach | Trade-off | Decision |
|---|---|---|
| **codex-auth CLI** as the Codex backend | Same model as cswap: Swapbar never touches credentials; depends on a third-party npm tool and its JSON contract | **Chosen** |
| Swapbar reads `~/.codex/auth.json` and calls OpenAI itself | No extra install, but Swapbar would own credentials and switching | Rejected |
| A built-in switcher that copies `auth.json` per account | Full control, but re-implements codex-auth with its refresh-token pitfalls | Rejected |

Popover layout: stacked sections (A), **tabs (B)**, active-accounts-first (C). The user
picked **B**.

Quota source for Codex:

| Option | Trade-off | Decision |
|---|---|---|
| **Local** (`codex-auth list --skip-api`, plus Swapbar's own log scan) | No extra calls to OpenAI. The active account updates as Codex is used. Unused accounts can't drain, so their last snapshot stays right until its reset. Use on another machine (the user's Mac) shows late. | **Default** |
| **Server** (`codex-auth list --api`) | Always current, includes other machines. Sends the ChatGPT token to OpenAI's usage endpoint, which codex-auth warns may break OpenAI's terms. | Opt-in setting |

Charts: drawn with gpui elements (divs for bars, cells for the heatmap). No new
dependency.

## Design

### Codex backend (`src/codex.rs`)

Mirror `cswap.rs`: run `codex-auth` through `setup::command` (Windows: no console
window, PATH from `setup`), parse with lenient serde. Functions: `list(server: bool)`,
`switch(account_key)`, `set_alias`, `remove`, `login` (opens `codex-auth login`, the
same way Claude sign-in runs in a terminal). Errors from the JSON `error.code` map to
short bilingual messages.

Quota merge: after `list`, the active account takes the newer of codex-auth's snapshot
and the latest `rate_limits` Swapbar saw in the session logs, counting only readings
written after that account became active (a session keeps running under the new
account after an in-place switch, so its log can't tell whose quota it shows). Other
accounts keep codex-auth's values. A window whose `resets_at` has passed is shown as reset
("full, reset at …") rather than its stale percentage.

Labels: Codex windows are `5h` and `week` (from `window_minutes`: 300 → 5h, 10080 →
week; other values → generic "Nh"/"Nd"). Plan badge from `plan` (Plus, Pro, Business,
Enterprise, Edu, …).

### Popover

- `AppState` gains `codex_accounts`, `codex_error`, `codex_switching`, and
  `tab: Product` (`Claude | Codex`). The tab is remembered in prefs.
- The segmented control appears only when Codex is available (codex-auth found or
  Codex logs present). Each segment shows the account count.
- Codex logs present but codex-auth missing (the user's PC today): the Codex tab shows
  a one-line "Install codex-auth to see and switch accounts" row with an **Install**
  button (npm), and the Usage section from the logs below it.
- Codex rows reuse `account_row`/`quota_row` styling: dot, email, alias, plan badge,
  "active" tag, 5h and week bars with reset times, the low-quota colours. Click an
  inactive row to switch. How the switch treats running Codex sessions: see
  **Switching and running Codex sessions**.
- Claude-only pieces (suggestion banner, auto-switch, pace marker from cswap, API
  balance) render only on the Claude tab. A Codex suggestion banner is out of scope
  for now.
- The Usage section follows the tab (Claude records or Codex records) and gains the
  **Details ›** link in its header. Footer gains **📊 Usage** next to Settings.

### Switching and running Codex sessions

Decided by the user: **never interrupt running sessions.** codex-auth's switch also updates Codex's background
service (daemon): it reloads the new login in place when the daemon supports it,
otherwise restarts the daemon, which can cut every open Codex session. The JSON reply's
`daemon` field (`reloaded`, `deferred`, `restarted`, `restart_failed`, …) says which
happened, and the result line follows it.

- Always pass `--no-restart-daemon`: the daemon is never restarted.
- `reloaded`: the switch applies now; the result line says the account changed.
- `deferred` (Codex is mid-turn): say so, and retry the switch automatically once the
  turn is over (poll every ~15 s for up to 10 minutes; stop if the user switches again).
- Any other outcome, or no daemon: "Restart Codex to use this account".
- The call can take a while; run it off the UI thread and show the row as switching.

### Usage data

- New `src/codex_usage.rs` scans Codex logs incrementally with the same per-file
  offset cache approach as `usage.rs`, producing the same `Rec` shape plus a product
  tag. Owner = the codex-auth account whose key contains `creator_account_id`, else
  `Owner::Email` from the token's email, else Unknown.
- Add `project: Arc<str>` to `Rec` for both products (Claude: transcript `cwd`, falling
  back to the decoded `projects/<dir>` name; Codex: `session_meta.cwd`). Shown as the
  folder's last path component; full path in the tooltip.
- Lookback goes from 31 to 90 days for both scans. The popover keeps its today/30-day
  view; the details window filters the in-memory records.
- **Swapbar keeps its own history** (call made in design review). Claude Code deletes
  transcripts after 30 days (`cleanupPeriodDays`, unset on the user's machine), so a
  longer lookback alone gains nothing. The usage cache keeps the records of files that
  have disappeared instead of dropping them, pruned past 90 days. Swapbar never changes
  the user's Claude settings. The 90-day view and the 30-day comparison fill up over
  time from the day this ships; until then the window says from which date it has data.
- **Codex logs without `creator_account_id`** (most past sessions; only the newest
  logs carry it) count as "account unknown" in the by-account panel. Swapbar does not
  read `~/.codex/auth.json` to guess the owner (call made in design review: it holds
  credentials).
- **Quota history** (for "5h ran out N times"): append a compact sample whenever an
  account's 5h window reading changes, to `~/.config/swapbar/quota-history.jsonl`
  (account id, product, window, used %, resets_at, time), pruned past 90 days. "Ran
  out" = a window reached ≥ 99.5% used; count once per window (per `resets_at`). The
  column shows "—" until history exists, with a note that counting started on
  <date>.

### Details window (`src/details_ui.rs`)

Opens like Settings (`open_details(cx, product)`): one instance, normal window,
about 900×720, resizable, minimum ~720×560, remembers nothing else. Opens on the
popover's current tab. Layout and content as in the approved mockup. Charts:

- daily stacked bars: one bar per day (7/30/90; for "Today", per hour), segments per
  account in fixed categorical order by account (colour follows the account, not its
  rank), 2px gaps, hover shows the day's per-account costs and total;
- heatmap: 7×24 cells, one hue, light → dark by request count, hover shows the count;
- account filter narrows every panel; project filter likewise.

Period comparison: the previous period of the same length (needs 2× the period of
data; with 90 days available, compare for Today / 7 / 30 only; for 90 days hide the
delta).

"Saved by caching" = cache-read tokens × (input rate − cache-read rate), summed per
model.

### Settings

- **Settings › Accounts** gets a Claude / Codex switch at the top; the Codex view
  lists accounts with rename (`alias set/clear`), remove, show/hide in menu, and
  **Add Codex account…** (`codex-auth login`).
- **Settings › General** (or a small Codex group on Accounts): "Get Codex quota from
  OpenAI's servers" toggle, off by default, with one line on what it sends and the
  risk codex-auth itself states.
- **Settings › Menu Bar:** "Also show Codex quota" (off by default). On macOS the
  title shows `C 66% · X 91%` style values for the active account of each. On Windows
  the tray icon holds one number, which stays Claude's; the setting adds a Codex line
  to the tooltip instead (call made in design review).
- Setup assistant: if Codex CLI is installed and codex-auth is not, offer to install
  it with npm (`npm install -g @loongphy/codex-auth`); never required.

### Notifications

Low-quota and reset notifications work for the active Codex account like Claude's,
with the same thresholds, titled "Codex". No switch button (switch needs a restart);
the notification says which account has the most room.

## Left to the builder

- Exact module boundaries and how `Rec` carries the product tag.
- Colours for the stacked bars (use the validated categorical order; up to 8
  accounts, fold the rest into "Other").
- Whether the macOS status item already has a menu to add **Usage details…** to; if
  not, the popover link and footer item are enough on macOS.
- Wording of the bilingual strings, following the app's existing tone.
- Tests: JSON parsing of codex-auth documents (including error documents), the Codex
  log parser on sample lines (both `token_usage_record` and the older
  `token_count` fallback), quota-merge choice, ran-out counting, period comparison.
