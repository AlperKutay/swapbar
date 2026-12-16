# Codex Auto-switch Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Switch the active Codex account automatically when it reaches a threshold.

**Architecture:** A pure picker in `src/codex.rs` decides the target from the merged account list; `refresh_codex` in `src/main.rs` calls it after each refresh and hands the target to the existing `switch_codex`. Two prefs, shown on Settings › Auto-switch.

**Tech Stack:** Rust, gpui, serde.

**Spec:** `docs/superpowers/specs/2026-12-17-codex-auto-switch-design.md`

## Global Constraints

- Prefs: `codex_auto_switch: bool` (default false), `codex_auto_threshold: f64` (default 95.0, range 50–100, step 1).
- Hysteresis 10 points, cooldown 5 minutes, both constants.
- Never restart Codex: the switch is `switch_codex` only.
- Every user-facing string goes through `l(en, tr)` / `lf!`.
- Fork commits carry no Claude trailer; one commit for the feature with the version in the title.

## Review Focus

- Active account with no reading (local mode after a switch): no switch.
- Every other account also at/over the threshold or hidden: no switch, no notification.
- A window whose reset passed reads 0 % (`merge_snapshots`): it counts as room, not as used.
- A Codex switch already running or retrying (`codex_switching` is Some): no second switch.
- Two refreshes within the cooldown after an automatic switch: one switch only.

---

### Task 1: Target picker

**Files:**
- Modify: `src/codex.rs` (new fn next to `merge_snapshots`; tests in its `tests` module)

**Interfaces:**
- Produces: `pub fn auto_target(list: &AccountList, hidden: &[String], threshold: f64) -> Option<String>` returning the target's `account_key`; `pub const AUTO_HYSTERESIS: f64 = 10.0;`

- [ ] **Step 1: Failing tests** `auto_target_*`: active at 96 % (weekly) with threshold 95 and others at 30 % and 60 % → picks the 30 % one; active at 94 % → None; active without usage → None; the only roomy account hidden → None; candidate at 88 % when active at 96 % (less than 10 points better) → None; candidate without usage → never picked; candidate at/over threshold → never picked.
- [ ] **Step 2:** `cargo test auto_target` fails (no function).
- [ ] **Step 3:** Implement. "Used" of an account = max `used_percent` of its windows (already 0 for `reset_passed`).
- [ ] **Step 4:** `cargo test auto_target` passes.

### Task 2: Prefs, the refresh hook and the settings rows

**Files:**
- Modify: `src/settings.rs` (Prefs fields + defaults), `src/main.rs` (AppState field `codex_auto_last: Option<Instant>`, fn `codex_auto_switch(cx)`, called in `refresh_codex` after `notify_codex_changes`; `edit_codex_threshold` dialog like `edit_cswap_number`), `src/settings_ui.rs` (`page_autoswitch`: "Codex" heading with the toggle and the threshold stepper, shown when `s.codex_available`), `CHANGELOG.md` (Unreleased › Added), `Cargo.toml`/`Cargo.lock` version `0.4.1-fork.13`.

**Interfaces:**
- Consumes: `codex::auto_target`, `switch_codex(cx, key)`, `notify::post(ident, title, body, None)`.

- [ ] **Step 1:** `codex_auto_switch` returns early unless the pref is on, `codex_switching` is None, `codex_switch_running` is false and the last automatic switch is ≥ 5 min ago; else picks, records `Instant::now()`, calls `switch_codex`, posts "Codex · Switched to {name}" / "Codex · {name} hesabına geçildi" with body "{old} reached {pct}%." / "{old} %{pct} kullanıldı.".
- [ ] **Step 2:** Settings rows; toggle turning on calls `refresh_codex`.
- [ ] **Step 3:** `cargo fmt`, `cargo clippy --all-targets`, `cargo test` all clean.
- [ ] **Step 4:** Visual check of Settings › Auto-switch with a fake codex-auth under a scratch APPDATA (no League of Legends running; PrintWindow capture).
- [ ] **Step 5:** Commit "Switch Codex accounts automatically (0.4.1-fork.13)", push, tag, install on the Mac.
