# Codex auto-switch — short design

Approved by the user on 2026-12-17 ("ok").

## Why

Claude accounts rotate automatically (`cswap auto`), Codex accounts don't: neither codex-auth
0.4.1 nor Swapbar switches a Codex account that runs out. The user wants the same for Codex.

## Approaches

- **Swapbar decides and switches through codex-auth (picked).** After each Codex refresh,
  Swapbar checks the active account against a Codex threshold and calls the same switch the
  popover uses. Needs no new tool.
- Wait for codex-auth to add rotation: not there in 0.4.1; their README points to a forked
  Codex CLI (`codext`) instead, which would replace the user's Codex.
- Restart Codex on a switch so every session moves: ruled out earlier by the user (switches
  never restart Codex's daemon).

## Design

- Prefs `codex_auto_switch` (off by default) and `codex_auto_threshold` (95 %), on
  Settings › Auto-switch under a Codex heading; the threshold is a stepper that also takes a
  typed value, like cswap's.
- After each Codex refresh: if the active account's fuller window (5h or weekly) is at or past
  the threshold, switch to the account with the most room left in its fuller window, among
  accounts that are not hidden, have a reading, are under the threshold and beat the active
  one by at least 10 points. Not while a Codex switch is running or retrying, and not within
  5 minutes of the last automatic one.
- The switch is `switch_codex` (daemon reload, retried while Codex is busy); a notification
  says which account it moved to.

## Limits

Sessions started before the switch (`codex`, `codex resume`) keep spending the old account
until they are restarted. Accounts with no reading are never picked.

## Builder's calls

Hysteresis 10 points and cooldown 5 minutes are fixed (cswap's defaults), not settings.
