# Codex accounts and usage details — Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Show and switch Codex accounts (through codex-auth) on a Claude / Codex tab in the popover, and add a usage details window for both products.

**Architecture:** New modules beside the cswap ones: `codex.rs` (codex-auth CLI bridge, like `cswap.rs`), `codex_usage.rs` (Codex session-log scanner, like `usage.rs`), `quota_history.rs`, `details.rs` (pure aggregation for the window) and `details_ui.rs` (gpui window, opened like Settings). Claude records stay in `AppState.records`; Codex records live in a separate `AppState.codex_records`, so budget, attribution and every existing consumer of `records` keep working unchanged.

**Tech Stack:** Rust 2021, gpui, serde/serde_json, chrono. No new crates.

**Spec:** `docs/superpowers/specs/2026-12-15-codex-and-usage-details-design.md`

## Global Constraints

- Every user-facing string goes through `l("English", "Türkçe")` / `lf!`.
- Every external program is spawned with `setup::command(&path)` (PATH fix, no console window on Windows); never `Command::new` directly.
- No new dependencies in `Cargo.toml`.
- Builds and passes on Windows and macOS: `cargo fmt --check`, `cargo clippy --locked --all-targets -- -D warnings`, `cargo test --locked`.
- Swapbar never reads or writes `~/.codex/auth.json`, and never calls OpenAI itself.
- Codex quota defaults to local: `codex-auth list --skip-api --json`; `--api` only when the setting "Get Codex quota from OpenAI's servers" is on (default off).
- Every switch passes `--no-restart-daemon`.
- With codex-auth missing and no Codex logs, the popover looks exactly as today (no tab control).
- Honour `CODEX_HOME` (default `~/.codex`) for Codex logs.
- New changes go in CHANGELOG.md's Unreleased section; README (EN + TR) gets the feature lines.

## Review Focus

1. **codex-auth exits 1 but prints a valid JSON document** (switch with `restart_failed`, handled errors): parse stdout first, use the exit code only when stdout is not JSON. → Task 1 test `switch_reply_with_exit_1_is_parsed`.
2. **A Codex log written in both formats** (`token_count` before the first `token_usage_record`): must not double count. → Task 3 test `new_format_file_ignores_token_count_fallback`.
3. **A quota window whose `resets_at` has passed** must show as reset, not as its stale "8% left". → Task 4 test `elapsed_window_reads_as_reset`.
4. **Claude transcripts deleted after 30 days** must keep their records in the cache. → Task 2 test `vanished_file_keeps_records_until_lookback`.
5. **More than 8 accounts in the stacked chart, or an account added later**: colours follow the account, never rank; extras fold into "Other". → Task 7 test `colours_follow_account_order_not_cost`.

---

### Task 1: codex-auth bridge (`src/codex.rs`) and tool lookup

**Files:**
- Create: `src/codex.rs`
- Modify: `src/setup.rs` (enum `Tool`, `file_names`, `env_override`), `src/main.rs` (`mod codex;`)

**Interfaces:**
- Produces:
  - `pub struct Window { pub used_percent: f64, pub window_minutes: Option<u32>, pub resets_at: Option<i64>, #[serde(skip)] pub reset_passed: bool }`
  - `pub struct Usage { pub source: Option<String>, pub updated_at: Option<i64>, pub primary: Option<Window>, pub secondary: Option<Window> }`
  - `pub struct Account { pub account_key: String, pub email: String, pub alias: Option<String>, pub plan: Option<String>, pub active: bool, pub usage: Option<Usage> }` with `fn name(&self) -> &str` (alias else email) and `fn account_id(&self) -> &str` (text after the last `::` of `account_key`, whole key if none)
  - `pub struct AccountList { pub active_account_key: Option<String>, pub accounts: Vec<Account> }` with `fn active(&self) -> Option<&Account>`
  - `pub enum DaemonOutcome { Reloaded, Deferred, Other }`
  - `pub fn parse_list(stdout: &str) -> Result<AccountList, String>`
  - `pub fn parse_switch(stdout: &str) -> Result<DaemonOutcome, String>`
  - `pub fn window_label(minutes: u32) -> String`, `pub fn plan_label(plan: &str) -> String`
  - `pub fn available() -> bool`, `pub fn list(server: bool) -> Result<AccountList, String>`, `pub fn switch(account_key: &str) -> Result<DaemonOutcome, String>`, `pub fn set_alias(account_key: &str, alias: Option<&str>) -> Result<(), String>`, `pub fn remove(account_key: &str) -> Result<(), String>`, `pub fn login_args() -> Vec<String>` (`["login"]`)
  - `setup::Tool::{CodexAuth, Codex, Npm}`

- [ ] **Step 1: Write the failing tests** (in `src/codex.rs` `mod tests`)

```rust
const LIST: &str = r#"{"schema_version":1,"command":"list","active_account_key":"user-a::acc-1",
 "accounts":[{"number":1,"account_key":"user-a::acc-1","email":"a@x.dev","alias":"work","plan":"pro",
 "active":true,"future_field":7,"usage":{"source":"local","updated_at":1797270000,
 "primary":{"used_percent":16.0,"window_minutes":300,"resets_at":1797270437},
 "secondary":{"used_percent":26.0,"window_minutes":10080,"resets_at":1797800000}}},
 {"number":2,"account_key":"user-b::acc-2","email":"b@x.dev","alias":null,"plan":"plus","active":false,"usage":null}]}"#;

#[test] fn parses_list_and_ignores_unknown_fields() {
    let l = parse_list(LIST).unwrap();
    assert_eq!(l.accounts.len(), 2);
    assert_eq!(l.active().unwrap().name(), "work");
    assert_eq!(l.accounts[1].name(), "b@x.dev");
    assert_eq!(l.accounts[0].account_id(), "acc-1");
    let p = l.accounts[0].usage.as_ref().unwrap().primary.as_ref().unwrap();
    assert_eq!((p.used_percent, p.window_minutes, p.resets_at), (16.0, Some(300), Some(1797270437)));
}
#[test] fn error_document_becomes_its_message() {
    let e = parse_list(r#"{"schema_version":1,"error":{"code":"registry_error","message":"bad registry"}}"#).unwrap_err();
    assert!(e.contains("bad registry"));
}
#[test] fn switch_reply_daemon_outcomes() {
    let doc = |d: &str| format!(r#"{{"schema_version":1,"command":"switch","switched_to":{{}},"daemon":"{d}"}}"#);
    assert_eq!(parse_switch(&doc("reloaded")).unwrap(), DaemonOutcome::Reloaded);
    assert_eq!(parse_switch(&doc("deferred")).unwrap(), DaemonOutcome::Deferred);
    assert_eq!(parse_switch(&doc("unapplied")).unwrap(), DaemonOutcome::Other);
    assert_eq!(parse_switch(r#"{"schema_version":1,"command":"switch","switched_to":{}}"#).unwrap(), DaemonOutcome::Other);
}
#[test] fn switch_reply_with_exit_1_is_parsed() {
    // run_json(stdout, exit_ok=false) must still return the document
    assert!(run_json_result("{\"schema_version\":1,\"command\":\"switch\",\"switched_to\":{},\"daemon\":\"restart_failed\"}", false).is_ok());
    assert!(run_json_result("not json", false).is_err());
}
#[test] fn labels() {
    assert_eq!(window_label(300), "5h");
    assert_eq!(window_label(10080), crate::i18n::l("week", "hafta"));
    assert_eq!(window_label(120), "2h");
    assert_eq!(window_label(2880), "2d");
    assert_eq!(plan_label("pro"), "Pro");
    assert_eq!(plan_label("business_premium"), "Business Premium");
}
```

- [ ] **Step 2: Run tests to verify they fail**

Run: `cargo test codex::tests`
Expected: FAIL (module/functions not defined)

- [ ] **Step 3: Implement `src/codex.rs` and the `Tool` variants**

Lenient serde like `cswap.rs` (unknown fields ignored, a bad `usage` becomes `None`). `run_json_result(stdout: &str, exit_ok: bool) -> Result<serde_json::Value, String>`: JSON with `error` → `Err(error.message)`; other JSON → `Ok` whatever the exit code; non-JSON → `Err(stderr-or-stdout trimmed)`. CLI args: `list --skip-api --json` / `list --api --json`; `switch <key> --json --no-restart-daemon`; `remove <key> --json`; `alias set <key> <alias>` / `alias clear <key>` (no JSON: exit code only). `window_label`: 300→`5h`, 10080→`l("week","hafta")`, other multiples of 1440→`Nd`, else `Nh` (minutes/60, at least 1). `plan_label`: split on `_`, capitalise each word. `Tool::CodexAuth` → name `codex-auth`, Windows files `codex-auth.cmd`, `codex-auth.exe`; `Tool::Codex` → `codex.cmd`, `codex.exe`; `Tool::Npm` → `npm.cmd`. `env_override` replaces `-` with `_` (`CODEX_AUTH_BIN`).

- [ ] **Step 4: Run tests to verify they pass**

Run: `cargo test codex::tests`
Expected: PASS

- [ ] **Step 5: Commit**

```bash
git add src/codex.rs src/setup.rs src/main.rs
git commit -m "Add a codex-auth bridge"
```

---

### Task 2: Projects, sessions and 90 days of kept history for Claude records

**Files:**
- Modify: `src/usage.rs` (`Rec`, `Row`, `parse_line`, `collect_records`, `LOOKBACK_DAYS`, `CACHE_VERSION`, `Period`)

**Interfaces:**
- Produces: `Rec { …, #[serde(default)] pub p: Arc<str>, #[serde(default)] pub sid: u64 }`; `pub const LOOKBACK_DAYS: i64 = 90;`; `pub fn project_name(p: &str) -> &str` (last path component, either separator; `""` → `l("no project", "proje yok")` at render time); `Period::Quarter` (89 days back) with label `"90 gün"`/"90 days".

- [ ] **Step 1: Write the failing tests**

```rust
#[test] fn assistant_row_carries_cwd_and_session() {
    let line = r#"{"type":"assistant","timestamp":"2026-12-14T10:00:00Z","requestId":"r1","sessionId":"s1","cwd":"/Users/a/code/swapbar","message":{"id":"m1","model":"claude-opus-5-5","stop_reason":"end_turn","usage":{"input_tokens":10,"output_tokens":5}}}"#;
    let r = parse_line(line, 0).unwrap();
    assert_eq!(&*r.p, "/Users/a/code/swapbar");
    assert_ne!(r.sid, 0);
}
#[test] fn project_name_takes_last_component() {
    assert_eq!(project_name("/Users/a/code/swapbar"), "swapbar");
    assert_eq!(project_name("C:\\Users\\a\\swapbar\\"), "swapbar");
}
#[test] fn vanished_file_keeps_records_until_lookback() {
    // retain_entries(cache, seen, min_ts): an unseen file keeps records with t >= min_ts and is dropped when none remain
    let mut files = BTreeMap::new();
    files.insert("gone.jsonl".into(), entry_with_times(&[100, 5_000]));
    files.insert("old.jsonl".into(), entry_with_times(&[100]));
    retain_entries(&mut files, &HashSet::new(), 1_000);
    assert_eq!(files["gone.jsonl"].recs.len(), 1);
    assert!(!files.contains_key("old.jsonl"));
}
```

- [ ] **Step 2: Run tests to verify they fail**

Run: `cargo test usage::tests`
Expected: FAIL

- [ ] **Step 3: Implement**

Add `cwd` to `Row`; `sid = hash_key(session_id, "")` (0 when absent). Replace `cache.files.retain(|k, _| seen.contains(k))` with `retain_entries(&mut cache.files, &seen, min_ts)`. Bump `CACHE_VERSION` to 3 (forces one rescan so records get `p`/`sid`). `Period::start` gets the `Quarter` arm. The popover still uses only `Today` and `Month`.

- [ ] **Step 4: Run all usage tests**

Run: `cargo test usage::`
Expected: PASS (existing tests included)

- [ ] **Step 5: Commit**

```bash
git add src/usage.rs
git commit -m "Keep 90 days of usage history with project and session"
```

---

### Task 3: Codex session-log scanner (`src/codex_usage.rs`)

**Files:**
- Create: `src/codex_usage.rs`
- Modify: `src/attribution.rs` (new `Owner::Codex(Arc<str>)` holding the account id; `label()` returns `l("Codex account", "Codex hesabı")` — the UI resolves names, Task 6), `src/main.rs` (`mod codex_usage;`)

**Interfaces:**
- Consumes: `usage::Rec` (with Task 2's `p` and `sid` fields), `codex::Window`
- Produces:
  - `pub struct RateSnapshot { pub t: i64, pub primary: Option<codex::Window>, pub secondary: Option<codex::Window> }`
  - `pub struct CodexScan { pub recs: Vec<Rec>, pub snapshots: HashMap<String, RateSnapshot> }` (keyed by account id; newest `t` wins)
  - `pub fn codex_home() -> PathBuf` (`CODEX_HOME` else `setup::home()/.codex`)
  - `pub fn logs_present() -> bool`
  - `pub fn collect() -> CodexScan` (90-day lookback, incremental, cache `data_dir()/codex-usage-cache.json`)
  - `fn parse_lines<'a>(lines: impl Iterator<Item = &'a str>, min_ts: i64, st: &mut FileState) -> (Vec<Rec>, Vec<Rec>)` returning (records from `token_usage_record`, fallback records from `token_count`)

Token mapping (OpenAI input includes cached input): `i = input_tokens − cached_input_tokens − cache_write_input_tokens` (saturating), `cr = cached_input_tokens`, `cc = cache_write_input_tokens`, `c1 = 0`, `o = output_tokens`. `FileState` (serialised in the cache entry) carries `account_id`, `cwd`, `session_id`, `model` (latest `turn_context.payload.model`) and the last `total_token_usage.total_tokens`. Owner = `Owner::Codex(account_id)` when `session_meta.payload.creator_account_id` exists, else `Owner::Unknown`. Project `p` = `session_meta.payload.cwd`; `sid` = hash of `session_id`. Dedupe key: `token_usage_record` → hash of `response_id`; fallback → hash of (session_id, cumulative total_tokens), emitted only when the cumulative total changes. A file's fallback records are used only if it produced no `token_usage_record` at all. `token_count.payload.rate_limits` with an account id → snapshot.

- [ ] **Step 1: Write the failing tests** (sample lines shortened from a real log)

```rust
const META: &str = r#"{"timestamp":"2026-12-14T12:52:53.035Z","type":"session_meta","payload":{"creator_account_id":"acc-1","session_id":"s1","cwd":"C:\\work\\swapbar"}}"#;
const CTX: &str = r#"{"timestamp":"2026-12-14T12:52:53.085Z","type":"turn_context","payload":{"model":"gpt-6.3-astra"}}"#;
const REC: &str = r#"{"timestamp":"2026-12-14T12:52:57.916Z","type":"token_usage_record","payload":{"response_id":"resp_1","model":"gpt-6.3-astra","usage":{"input_tokens":12032,"cached_input_tokens":9600,"cache_write_input_tokens":0,"output_tokens":118,"reasoning_output_tokens":0,"total_tokens":12150}}}"#;
const CNT: &str = r#"{"timestamp":"2026-12-14T12:52:58.505Z","type":"event_msg","payload":{"type":"token_count","info":{"total_token_usage":{"input_tokens":12032,"cached_input_tokens":9600,"cache_write_input_tokens":0,"output_tokens":118,"total_tokens":12150},"last_token_usage":{"input_tokens":12032,"cached_input_tokens":9600,"cache_write_input_tokens":0,"output_tokens":118,"total_tokens":12150}},"rate_limits":{"primary":{"used_percent":16.0,"window_minutes":300,"resets_at":1797270437},"secondary":{"used_percent":26.0,"window_minutes":10080,"resets_at":1797800000}}}}"#;

#[test] fn token_usage_record_becomes_a_rec() {
    let mut st = FileState::default();
    let (recs, _) = parse_lines([META, CTX, REC].into_iter(), 0, &mut st);
    let r = &recs[0];
    assert_eq!((r.i, r.cr, r.cc, r.o), (2432, 9600, 0, 118));
    assert_eq!(&*r.m, "gpt-6.3-astra");
    assert_eq!(&*r.p, "C:\\work\\swapbar");
    assert_eq!(r.owner, Owner::Codex("acc-1".into()));
}
#[test] fn old_format_uses_token_count_once_per_total() {
    let mut st = FileState::default();
    let (recs, fb) = parse_lines([META, CTX, CNT, CNT].into_iter(), 0, &mut st);
    assert!(recs.is_empty());
    assert_eq!(fb.len(), 1);
    assert_eq!(fb[0].o, 118);
}
#[test] fn new_format_file_ignores_token_count_fallback() {
    // file-level rule lives in the function that merges a file's two lists
    assert_eq!(pick_file_recs(vec![rec_stub()], vec![rec_stub(), rec_stub()]).len(), 1);
    assert_eq!(pick_file_recs(vec![], vec![rec_stub()]).len(), 1);
}
#[test] fn rate_limits_become_a_snapshot() {
    let mut st = FileState::default();
    let mut snaps = HashMap::new();
    parse_lines_with_snapshots([META, CNT].into_iter(), 0, &mut st, &mut snaps);
    let s = &snaps["acc-1"];
    assert_eq!(s.primary.as_ref().unwrap().used_percent, 16.0);
}
#[test] fn session_without_account_id_is_unknown() {
    let meta = r#"{"timestamp":"2026-12-14T12:52:53Z","type":"session_meta","payload":{"session_id":"s2","cwd":"/x"}}"#;
    let mut st = FileState::default();
    let (recs, _) = parse_lines([meta, CTX, REC].into_iter(), 0, &mut st);
    assert_eq!(recs[0].owner, Owner::Unknown);
}
```

(`rec_stub()` is a test helper returning a default `Rec`. `parse_lines_with_snapshots` is the snapshot-collecting form `parse_lines` delegates to; name both exactly so.)

- [ ] **Step 2: Run tests to verify they fail**

Run: `cargo test codex_usage::tests`
Expected: FAIL

- [ ] **Step 3: Implement `src/codex_usage.rs`**

Reuse `usage.rs`'s per-file `(size, mtime, offset)` incremental approach and `walk` (make `walk` and `data_dir` `pub(crate)`); walk `codex_home()/sessions`. Keep entries of vanished files (Task 2 rule) and prune records older than 90 days.

- [ ] **Step 4: Run tests to verify they pass**

Run: `cargo test codex_usage::tests`
Expected: PASS

- [ ] **Step 5: Commit**

```bash
git add src/codex_usage.rs src/attribution.rs src/usage.rs src/main.rs
git commit -m "Scan Codex session logs for usage and quota"
```

---

### Task 4: OpenAI prices, quota merge and quota history

**Files:**
- Modify: `src/pricing.rs` (`parse_models_dev`, overlay cache)
- Modify: `src/codex.rs` (merge)
- Create: `src/quota_history.rs`; Modify `src/main.rs` (`mod quota_history;`)

**Interfaces:**
- Consumes: `codex::{AccountList, Window}`, `codex_usage::RateSnapshot`
- Produces:
  - `pub fn merge_snapshots(list: &mut codex::AccountList, snaps: &HashMap<String, RateSnapshot>, now: i64)` — per account, use the snapshot when its `t` is newer than `usage.updated_at` (or usage is missing); then mark every window with `resets_at <= now` as `reset_passed = true, used_percent = 0.0`.
  - `#[derive(Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)] pub enum Product { #[default] Claude, Codex }` in `quota_history.rs` (re-exported as `crate::Product`, used by prefs and UI)
  - `pub struct Sample { pub product: Product, pub account: String, pub used: f64, pub resets_at: i64, pub t: i64 }` (5h windows only)
  - `pub fn record(new: &[Sample])` (append to `data_dir()/quota-history.jsonl` only when `used` or `resets_at` differ from that account's last sample; prune > 90 days when the file is rewritten)
  - `pub fn load() -> Vec<Sample>`
  - `pub fn ran_out_counts(samples: &[Sample], since: i64) -> HashMap<(Product, String), u32>`
  - `pub fn started_at(samples: &[Sample]) -> Option<i64>`

Claude samples: key = account email, `used = five_hour.pct`, `resets_at` from its ISO string. Codex: key = `account_key`, from `primary` when `window_minutes == Some(300)`.

- [ ] **Step 1: Write the failing tests**

```rust
// pricing.rs
#[test] fn parses_openai_models_too() {
    let p = parse_models_dev(r#"{"openai":{"models":{"gpt-6.3-astra":{"cost":{"input":2.0,"output":8.0,"cache_read":0.2}}}}}"#);
    assert!(close(p["gpt-6.3-astra"].input, 2.0 / 1e6));
}
// codex.rs
#[test] fn newer_snapshot_wins() { /* list updated_at 100, snapshot t 200 used 40 → used_percent 40 */ }
#[test] fn older_snapshot_loses() { /* updated_at 300, snapshot t 200 → keeps list value */ }
#[test] fn elapsed_window_reads_as_reset() {
    // window resets_at 1_000, now 2_000 → reset_passed && used_percent == 0.0
}
// quota_history.rs
#[test] fn ran_out_counts_once_per_window() {
    let s = |used, resets_at, t| Sample { product: Product::Codex, account: "k".into(), used, resets_at, t };
    let samples = vec![s(99.6, 10, 1), s(100.0, 10, 2), s(50.0, 20, 3), s(99.5, 20, 4), s(98.0, 30, 5)];
    assert_eq!(ran_out_counts(&samples, 0)[&(Product::Codex, "k".into())], 2);
    assert!(ran_out_counts(&samples, 5).is_empty());
}
#[test] fn record_skips_unchanged_samples() { /* write to a temp data dir via SWAPBAR_DATA_DIR test override; two identical samples → one line */ }
```

(Fill the three `codex.rs` test bodies with the values in their comments. If `data_dir()` has no override yet, add `SWAPBAR_DATA_DIR` support in `usage::data_dir` for tests.)

- [ ] **Step 2: Run tests to verify they fail**

Run: `cargo test pricing:: codex:: quota_history::`
Expected: FAIL

- [ ] **Step 3: Implement**

`parse_models_dev` reads both `anthropic` and `openai` providers; OpenAI ids keep their name; missing `cache_write` → `input` (OpenAI bills cache writes as input). Bump the overlay cache file name or version so the old Anthropic-only cache refreshes.

- [ ] **Step 4: Run tests**

Run: `cargo test`
Expected: PASS

- [ ] **Step 5: Commit**

```bash
git add src/pricing.rs src/codex.rs src/quota_history.rs src/usage.rs src/main.rs
git commit -m "Price OpenAI models, merge Codex quota readings, keep quota history"
```

---

### Task 5: App state, refresh and switching for Codex

**Files:**
- Modify: `src/main.rs` (`AppState`, `AppState::new`, `recompute_summary`, `refresh_usage`, periodic timer and Refresh paths, new fns), `src/settings.rs` (`Prefs`)

**Interfaces:**
- Consumes: Tasks 1–4
- Produces:
  - `AppState` fields: `codex: Option<codex::AccountList>`, `codex_error: Option<String>`, `codex_loading: bool`, `codex_switching: Option<String>`, `codex_notice: Option<String>`, `codex_available: bool`, `codex_logs: bool`, `codex_records: Arc<Vec<Rec>>`, `codex_snapshots: Arc<HashMap<String, RateSnapshot>>`, `codex_today: Option<Summary>`, `codex_month: Option<Summary>`
  - `impl AppState { pub fn codex_shown(&self) -> bool /* codex_available || codex_logs */; pub fn owner_label(&self, o: &Owner) -> String /* Codex id → alias/email from self.codex, else l("unknown account","bilinmeyen hesap") */ }`
  - `pub fn refresh_codex(cx: &mut App)` — off the UI thread: `codex::available()`, `codex::list(prefs.codex_server_quota)`, `merge_snapshots(.., now)`, `quota_history::record(..)` for Claude and Codex 5h windows.
  - `pub fn switch_codex(cx: &mut App, account_key: String)`
  - `Prefs` fields (serde default): `tab: Product` (Claude), `codex_server_quota: bool` (false), `codex_in_title: bool` (false), `hidden_codex_accounts: Vec<String>`.

Switch result → `codex_notice`: `Reloaded` → `l("Codex now uses this account.", "Codex artık bu hesabı kullanıyor.")`; `Other` → `l("Restart Codex to use this account.", "Bu hesabı kullanmak için Codex'i yeniden başlat.")`; `Deferred` → `l("Codex is busy; switching when it finishes…", "Codex meşgul; iş bitince geçilecek…")`, then retry `codex::switch` every 15 s for up to 10 minutes on the background executor, stopping early when a retry returns `Reloaded`/`Other` or when `codex_switching` changes (the user switched again). The notice clears on the next popover open.

`refresh_usage` also runs `codex_usage::collect()` (only when `codex_logs`), stores `codex_records` / `codex_snapshots`; `recompute_summary` also fills `codex_today` / `codex_month` with `usage::summarize(&codex_records, …)`. `records` stays Claude-only.

- [ ] **Step 1: Write the failing test**

```rust
#[test] fn owner_label_resolves_codex_accounts() {
    let mut s = AppState::new_for_test();
    s.codex = Some(codex::parse_list(TEST_LIST).unwrap()); // alias "work" for acc-1
    assert_eq!(s.owner_label(&Owner::Codex("acc-1".into())), "work");
    assert_eq!(s.owner_label(&Owner::Codex("zzz".into())), l("unknown account", "bilinmeyen hesap"));
}
```

(`new_for_test` builds `AppState` with default prefs without reading disk.)

- [ ] **Step 2: Run it to verify it fails**

Run: `cargo test owner_label_resolves_codex_accounts`
Expected: FAIL

- [ ] **Step 3: Implement the state, prefs, `refresh_codex`, `switch_codex`; call `refresh_codex` wherever `refresh_accounts` runs on a timer or from Refresh**

- [ ] **Step 4: Run tests**

Run: `cargo test`
Expected: PASS

- [ ] **Step 5: Commit**

```bash
git add src/main.rs src/settings.rs
git commit -m "Load, refresh and switch Codex accounts"
```

---

### Task 6: Popover — Claude / Codex tab, Codex rows, Details entry points

**Files:**
- Modify: `src/ui.rs` (`Root::render`, new `product_tabs`, `codex_accounts_section`, `codex_account_row`, `codex_install_row`; `usage_section` gains a product parameter and the **Details ›** link; footer gains **Usage**)

**Interfaces:**
- Consumes: Task 5 state; `crate::open_details(cx, Product)` (Task 8 — until then call a stub that logs)
- Produces: nothing new for later tasks.

Behaviour (spec "Popover"):
- `product_tabs` renders only when `s.codex_shown()`; segments `✳ Claude N` / `◎ Codex N`; click sets `prefs.tab`, saves prefs, notifies.
- Claude tab = today's body unchanged (banners, `accounts_section`, `usage_section(Claude)`).
- Codex tab: `codex_notice` line if set; if `!codex_available` → `codex_install_row` (text `l("Install codex-auth to see and switch Codex accounts.", "Codex hesaplarını görmek ve geçmek için codex-auth'u kur.")` + **Install** button calling `onboarding` install path from Task 10, or a stub); else rows: dot, `name()`, plan badge (`plan_label`), status (`switching…` / `active` / none), then `quota_row` for `primary` and `secondary` using `window_label`; a `reset_passed` window shows 100% left and its reset time. Rows in `prefs.hidden_codex_accounts` are skipped. Click on an inactive row → `switch_codex`. Then `usage_section(Codex)` from `codex_today`/`codex_month`, with the by-account lines labelled via `owner_label`.
- `usage_section` header gets a trailing **Details ›** (`l("Details ›", "Ayrıntılar ›")`) → `open_details(cx, tab)`. Footer item `l("Usage", "Kullanım")` with the `coins` glyph, before Settings → `open_details(cx, tab)`.
- Convert `quota_row`'s input: build a `cswap::Window` from a `codex::Window` (`pct = used_percent`, `resets_at` ISO, `countdown`/`clock` computed with the same helpers cswap output uses — add `fn countdown_parts(resets_at: i64, now) -> (String, String)` in `ui.rs` if none exists).

- [ ] **Step 1: Build and run with fakes** — create `scratchpad/fake/codex-auth.cmd` printing the Task 1 `LIST` JSON for `list` and a `{"daemon":"reloaded"}` switch document for `switch`; run a debug build with `CODEX_AUTH_BIN`, `CSWAP_BIN` (existing fake), and `APPDATA` pointed at a scratch folder (see memory: quit the installed Swapbar first; never while a game is in front).
- [ ] **Step 2: Check visually** — tab control appears; Codex tab shows both accounts with 5h/week bars; click the inactive one → notice "Codex now uses this account."; Claude tab unchanged from before; with `CODEX_AUTH_BIN` unset and `CODEX_HOME` pointing at an empty folder the tab control is gone.
- [ ] **Step 3: `cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test`** — all pass.
- [ ] **Step 4: Commit**

```bash
git add src/ui.rs
git commit -m "Add a Claude / Codex tab to the popover"
```

---

### Task 7: Usage details aggregation (`src/details.rs`)

**Files:**
- Create: `src/details.rs`; Modify `src/main.rs` (`mod details;`)

**Interfaces:**
- Consumes: `usage::{Rec, Totals}`, `pricing::PriceBook`, `attribution::Owner`
- Produces:
  - `pub enum Range { Today, Days7, Days30, Days90 }` with `fn start(self, now: DateTime<Local>) -> i64` (Today = local midnight; DaysN = midnight N−1 days back)
  - `pub struct Filter { pub range: Range, pub account: Option<Owner>, pub project: Option<Arc<str>> }`
  - `pub struct Bucket { pub label: String, pub per_account: Vec<f64> /* index = position in Details.accounts */ }`
  - `pub struct Details { pub total: Totals, pub prev_cost: Option<f64>, pub buckets: Vec<Bucket>, pub busiest: Option<(String, u64)>, pub by_model: Vec<(String, Totals)>, pub by_account: Vec<(Owner, Totals)>, pub by_project: Vec<(Arc<str>, Totals, u32)>, pub heatmap: [[u32; 24]; 7], pub cache_saved: f64, pub accounts: Vec<Owner>, pub projects: Vec<Arc<str>>, pub data_since: Option<i64> }`
  - `pub fn build(recs: &[Rec], prices: &PriceBook, filter: &Filter, order: &[Owner], now: DateTime<Local>) -> Details`

Rules: `order` is the caller's stable account order (Claude: cswap slot order; Codex: codex-auth list order); owners not in `order` come after, `Unknown` last; at most 8 entries, the rest summed into a final `Owner::Unknown`-labelled "Other" slot — colour index = position in `accounts`, independent of cost and of the range. Buckets: one per hour for Today (24), one per day otherwise, oldest first, labels `"14:00"` / `"16 Kas"` (`%-d %b` in the UI language). `prev_cost`: the same-length period just before `start`, `None` for `Days90` or when `data_since > start − length`. `busiest`: bucket with most requests. Heatmap: weekday (Mon = 0) × local hour, request counts. `cache_saved = Σ cr × (rate.input − rate.cache_read)` per priced model. `by_project`: grouped by `p`, sessions = distinct `sid`, sorted by cost; top 3 + `l("other (N)", "diğer (N)")`. Account/project filters apply to every output except `accounts` and `projects` (the filter menus' contents).

- [ ] **Step 1: Write the failing tests**

```rust
#[test] fn ranges_and_buckets() { /* Days7 → 7 buckets; Today → 24; Days90 → 90 */ }
#[test] fn previous_period_needs_enough_history() {
    // recs from now−60d..now: Days30 has Some(prev_cost) equal to the cost of days −60..−30; Days90 → None
    // recs only from now−10d: Days30 → None
}
#[test] fn colours_follow_account_order_not_cost() {
    // order [A, B]; B costs more; accounts == [A, B]; filter range Today with only B active → accounts still [A, B]
    // 10 owners → accounts.len() == 9 (8 + Other), and the 9th sums the rest
}
#[test] fn heatmap_counts_weekday_and_hour() { /* a rec at a known local Monday 09:30 → heatmap[0][9] == 1 */ }
#[test] fn projects_group_sessions_and_fold_tail() { /* 5 projects → 4 rows, last "other (2)"; session counts distinct sid */ }
#[test] fn cache_saved_uses_rate_difference() { /* 1_000_000 cr on opus-5-5 (input 4.0, cache_read 0.2) → 3.8 */ }
#[test] fn account_filter_narrows_everything_but_menus() { }
```

Fill each body with the values in its comment, using `PriceBook::default()` and hand-built `Rec`s.

- [ ] **Step 2: Run to verify fail** — `cargo test details::` → FAIL
- [ ] **Step 3: Implement `build`**
- [ ] **Step 4: Run** — `cargo test details::` → PASS
- [ ] **Step 5: Commit**

```bash
git add src/details.rs src/main.rs
git commit -m "Aggregate usage for the details window"
```

---

### Task 8: Usage details window (`src/details_ui.rs`) and the tray menu item

**Files:**
- Create: `src/details_ui.rs`
- Modify: `src/main.rs` (`open_details`, `Globals.details_window`), `src/win/statusbar.rs` (`show_menu` item 4 `l("Usage details…", "Kullanım ayrıntıları…")` between Open and Settings; `MenuAction::Details`), wherever `MenuAction` is handled

**Interfaces:**
- Consumes: `details::build`, `AppState`, `crate::Product`
- Produces: `pub fn open_details(cx: &mut App, product: Product)` — single instance (activate if open, and switch it to `product`), `Bounds::centered` 900×720, min 720×560, resizable, title `l("Swapbar Usage", "Swapbar Kullanım")`; closes the popover like `open_settings`.

Layout = approved mockup (`.superpowers/brainstorm/672-1797364103/content/usage-detail.html`), top to bottom: filter row (product segments, range segments Today/7/30/90, account menu, project menu — menus as simple dropdown lists of buttons); four tiles (cost + "vs previous N days ▲/▼ X%" or hidden when `prev_cost` is None; tokens + daily average; requests + busiest; cache-read share + "caching saved ≈ $X"); daily stacked bars (div per segment, 2px gaps, 4px radius at ends, height ∝ cost, x labels every 5th bucket, two recessive gridlines with $ labels; hover a bar → tooltip with per-account cost and total); by-model and by-account tables (by-account adds "5h ran out" from `quota_history::ran_out_counts` since range start, "—" when zero history, plus the note "counting since <date>" from `started_at`); by-project table; heatmap 7×24 cells in one blue, opacity 0.06 + 0.9 × (count / max), hover shows count; token split bar (reuse `ui::stacked_bar` styling). Categorical colours in this order: `#257de0 #f47230 #00b894 #f2a600 #ee7fac #008a17 #6a4ce2 #ec4647` (dark: `#338ced #e76624 #00a888 #d28e05 #e24d8b #0aac23 #9887ef #eb6263`), "Other" grey `#9a9a98`. Account names via `AppState::owner_label` (Claude: existing `Owner::label`). Below the tiles, when `data_since` is newer than the range start: `lf!("Data from {date}.", "{date} tarihinden itibaren veri var.")`. The window re-renders when `AppState` changes (observe the state entity).

- [ ] **Step 1: Wire `open_details`, the popover entry points (replace Task 6 stub) and the tray item; build**
- [ ] **Step 2: Run with fakes (Task 6 setup) and check visually** against the mockup: each filter changes the panels; colours stay with their account when switching range; tooltip on bars and heatmap; Codex tab shows Codex data; right-click tray → Usage details… opens it; light and dark theme both readable.
- [ ] **Step 3: `cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test`** — pass
- [ ] **Step 4: Commit**

```bash
git add src/details_ui.rs src/main.rs src/win/statusbar.rs
git commit -m "Add the usage details window"
```

---

### Task 9: Settings — Codex accounts, quota source, menu bar option

**Files:**
- Modify: `src/settings_ui.rs` (`page_accounts`, General/Menu Bar pages), `src/main.rs` (`update_title`), `src/win/statusbar.rs` (tooltip)

**Interfaces:**
- Consumes: `codex::{set_alias, remove, login_args}`, prefs from Task 5, `terminal_app` (how Claude sign-in opens a terminal) for `codex-auth login`

Behaviour:
- **Accounts:** a Claude / Codex segmented switch at the top when `codex_shown()`. Codex view: one row per account with alias field (rename → `set_alias`, empty → clear), show-in-menu toggle (`hidden_codex_accounts`), **Remove** (confirm dialog as Claude remove does), and **Add Codex account…** running `codex-auth login` in a terminal like Claude sign-in; refresh after.
- **Accounts › Codex** (bottom of that view): toggle `l("Get Codex quota from OpenAI's servers", "Codex kotasını OpenAI sunucularından al")` with the line `l("Sends your ChatGPT sign-in token to OpenAI's usage service. codex-auth warns this may break OpenAI's terms. Off: read from Codex's own logs.", "ChatGPT giriş anahtarını OpenAI'ın kullanım servisine gönderir. codex-auth bunun OpenAI kurallarına aykırı sayılabileceğini belirtiyor. Kapalıyken Codex'in kendi kayıtlarından okunur.")`.
- **Menu Bar:** toggle `l("Also show Codex quota", "Codex kotasını da göster")` (`codex_in_title`). macOS title: `" C {claude}% · X {codex}%"` (values in the chosen percent mode, Codex = active account's tightest of primary/secondary). Windows: icon unchanged; tooltip gets a second line `Codex: {name} {pct}%`.

- [ ] **Step 1: Write the failing test** for the title formatter, extracted as `fn title_with_codex(claude: &str, codex: Option<f64>, mode: PercentMode) -> String`:

```rust
assert_eq!(title_with_codex(" 66%", Some(9.0), PercentMode::Remaining), " C 66% · X 91%");
assert_eq!(title_with_codex(" 66%", None, PercentMode::Remaining), " 66%");
```

- [ ] **Step 2: Run** — FAIL; **Step 3: implement settings, title and tooltip**; **Step 4:** `cargo test` PASS and visual check of the three settings with fakes (`SWAPBAR_SETTINGS=1 SWAPBAR_PAGE=accounts`).
- [ ] **Step 5: Commit**

```bash
git add src/settings_ui.rs src/main.rs src/win/statusbar.rs
git commit -m "Manage Codex accounts and quota source in Settings"
```

---

### Task 10: Codex notifications and codex-auth install

**Files:**
- Modify: `src/main.rs` / `src/advice.rs` (where low-quota and reset notifications are decided), `src/onboarding.rs` and `src/setup.rs` (install step)

Behaviour:
- Low quota and reset notifications for the **active Codex account**, same thresholds and once-per-window rules as Claude, title prefixed `Codex · `; body names the Codex account with the most room (`l("Most room: {name} ({pct}% left).", "En çok kota: {name} (%{pct} kaldı).")`); no Switch button.
- Install: `pub fn install_codex_auth() -> Result<(), String>` runs `npm install -g @loongphy/codex-auth` with `setup::command(npm)`; the setup assistant shows an optional step when `setup::find(Tool::Codex)` is some and `Tool::CodexAuth` is none; the popover's Install button (Task 6) calls the same function off the UI thread, then `refresh_codex`. With no npm: show `l("npm not found. Install Node.js, then run: npm install -g @loongphy/codex-auth", "npm bulunamadı. Node.js'i kur, sonra şunu çalıştır: npm install -g @loongphy/codex-auth")`.

- [ ] **Step 1: Write the failing test** for the decision function the Codex notifications share with Claude's (extract if needed): a Codex account crossing the low threshold produces one notification per `resets_at`, none for an inactive account.
- [ ] **Step 2: Run** — FAIL; **Step 3: implement**; **Step 4:** `cargo test` PASS; visual check of the install row with `CODEX_AUTH_BIN` unset and `NPM_BIN` pointing at a fake that exits 0.
- [ ] **Step 5: Commit**

```bash
git add src/main.rs src/advice.rs src/onboarding.rs src/setup.rs
git commit -m "Notify about Codex quota and install codex-auth from Swapbar"
```

---

### Task 11: Docs and full verification

**Files:**
- Modify: `CHANGELOG.md` (Unreleased), `README.md`, `README.tr.md`

- [ ] **Step 1: CHANGELOG** — Unreleased lines: Codex accounts tab (codex-auth), usage details window, 90-day kept history, Codex quota source setting, Codex notifications.
- [ ] **Step 2: README EN/TR** — feature bullets: **Codex accounts** (needs `npm install -g @loongphy/codex-auth`; switch never interrupts running Codex sessions; restart Codex when asked), **Usage details**, the quota-source setting and its risk in one sentence.
- [ ] **Step 3: Full check** — `cargo fmt --check && cargo clippy --locked --all-targets -- -D warnings && cargo test --locked` all pass; `scripts/package-windows.ps1` builds.
- [ ] **Step 4: Real-data check on this PC** (read-only): install codex-auth only with the user's OK; otherwise run with the real `~/.codex` logs and no codex-auth → Codex tab shows the install row and real Codex usage; details window shows real Claude and Codex numbers.
- [ ] **Step 5: Commit**

```bash
git add CHANGELOG.md README.md README.tr.md
git commit -m "Document Codex accounts and the usage details window"
```
