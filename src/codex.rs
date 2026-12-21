//! Bridge to the `codex-auth` CLI. codex-auth owns the Codex credentials and the account
//! registry; Swapbar only reads its JSON and asks it to switch, so it never touches
//! `~/.codex/auth.json` or calls OpenAI itself.

use crate::codex_usage::RateSnapshot;
use crate::cswap::{lenient, lenient_vec};
use crate::i18n::l;
use crate::lf;
use crate::setup::{self, Tool};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};

/// One quota window of a Codex account.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Window {
    pub used_percent: f64,
    #[serde(default)]
    pub window_minutes: Option<u32>,
    /// Unix seconds.
    #[serde(default)]
    pub resets_at: Option<i64>,
    /// The reset time is behind us, so `used_percent` is out of date.
    #[serde(skip)]
    pub reset_passed: bool,
}

#[derive(Debug, Clone, Deserialize, Default)]
pub struct Usage {
    /// "local" (from Codex's logs) or "api".
    #[serde(default)]
    pub source: Option<String>,
    #[serde(default)]
    pub updated_at: Option<i64>,
    #[serde(default, deserialize_with = "lenient")]
    pub primary: Option<Window>,
    #[serde(default, deserialize_with = "lenient")]
    pub secondary: Option<Window>,
    /// How codex-auth's last quota request for the account went.
    #[serde(default, deserialize_with = "lenient")]
    pub refresh: Option<Refresh>,
}

#[derive(Debug, Clone, Deserialize, Default)]
pub struct Refresh {
    #[serde(default)]
    pub http_status: Option<u16>,
}

#[derive(Debug, Clone, Deserialize, Default)]
pub struct Account {
    pub account_key: String,
    pub email: String,
    #[serde(default)]
    pub alias: Option<String>,
    #[serde(default)]
    pub plan: Option<String>,
    #[serde(default)]
    pub active: bool,
    /// Unix seconds.
    #[serde(default, deserialize_with = "lenient")]
    pub access_token_expires_at: Option<i64>,
    #[serde(default, deserialize_with = "lenient")]
    pub usage: Option<Usage>,
}

impl Account {
    /// The alias if there is one, else the email.
    pub fn name(&self) -> &str {
        self.alias
            .as_deref()
            .filter(|a| !a.is_empty())
            .unwrap_or(&self.email)
    }

    /// OpenAI turned the saved login down (known only with server quota on). A refusal
    /// after the access token ran out says nothing: Codex renews that one itself.
    pub fn needs_login(&self) -> bool {
        let refresh = self.usage.as_ref().and_then(|u| u.refresh.as_ref());
        refresh.and_then(|r| r.http_status) == Some(401)
            && self
                .access_token_expires_at
                .is_none_or(|t| t > chrono::Utc::now().timestamp())
    }

    /// The text after the last `::` of the account key, the whole key if there is none.
    pub fn account_id(&self) -> &str {
        self.account_key
            .rsplit_once("::")
            .map_or(self.account_key.as_str(), |(_, id)| id)
    }
}

#[derive(Debug, Clone, Deserialize, Default)]
pub struct AccountList {
    #[serde(default)]
    pub active_account_key: Option<String>,
    #[serde(default, deserialize_with = "lenient_vec")]
    pub accounts: Vec<Account>,
}

impl AccountList {
    pub fn active(&self) -> Option<&Account> {
        let key = self.active_account_key.as_deref()?;
        self.accounts.iter().find(|a| a.account_key == key)
    }
}

/// How far apart two readings' reset times may be and still be one account's window
/// (Codex's own readings of one window differ by a second).
const SAME_WINDOW_SECS: u64 = 60;

/// Whether two readings come from one account's quota: their week windows reset together
/// (their 5-hour ones when either has no week window). A window starts when its account
/// is first used, so two accounts' windows don't line up to the minute.
fn same_quota(
    a: (&Option<Window>, &Option<Window>),
    b: (&Option<Window>, &Option<Window>),
) -> bool {
    let resets = |w: &Option<Window>| w.as_ref().and_then(|w| w.resets_at);
    let close = |x: Option<i64>, y: Option<i64>| Some(x?.abs_diff(y?) <= SAME_WINDOW_SECS);
    close(resets(a.1), resets(b.1))
        .or_else(|| close(resets(a.0), resets(b.0)))
        .unwrap_or(false)
}

fn apply_snapshot(acc: &mut Account, snap: &RateSnapshot) {
    let usage = acc.usage.get_or_insert_with(Usage::default);
    if snap.primary.is_some() {
        usage.primary = snap.primary.clone();
    }
    if snap.secondary.is_some() {
        usage.secondary = snap.secondary.clone();
    }
    usage.updated_at = Some(snap.t);
    usage.source = Some("log".into());
}

/// Take each account's newer reading, codex-auth's or Swapbar's own log scan. Logs are
/// filed under the account a session started on (`snaps` is keyed by account id).
///
/// - The active account takes its snapshot when its `t` is newer than `usage.updated_at`
///   (or usage is missing) and than `active_since`, when the active account last changed.
/// - A session that reloads its login after an in-place switch goes on under the new
///   account, and its log, filed under the old one, then holds the new one's quota. One
///   that doesn't reload (a session or app-server started before the switch) keeps
///   spending the old account. So an inactive account takes its snapshot only when the
///   snapshot is still its own quota (same window as its last reading, `same_quota`).
/// - codex-auth's local mode files the newest log reading under the active account,
///   whoever the session spends. A reading that matches another account's proven
///   snapshot is that account's, so it is dropped (API readings are kept).
///
/// Then every window whose reset time has passed reads as 0 %, `reset_passed`.
pub fn merge_snapshots(
    list: &mut AccountList,
    snaps: &HashMap<String, RateSnapshot>,
    now: i64,
    active_since: i64,
) {
    let active = list.active_account_key.clone();
    // the snapshots known to be their owner's quota, by the owner's account key
    let mut proven: Vec<(String, RateSnapshot)> = Vec::new();
    for acc in &mut list.accounts {
        let Some(snap) = snaps.get(acc.account_id()) else {
            continue;
        };
        let is_active = active.as_deref() == Some(acc.account_key.as_str());
        let updated_at = acc.usage.as_ref().and_then(|u| u.updated_at);
        let newer = updated_at.is_none_or(|t| snap.t > t);
        if is_active {
            if snap.t > active_since {
                if newer {
                    apply_snapshot(acc, snap);
                }
                proven.push((acc.account_key.clone(), snap.clone()));
            }
        } else if acc.usage.as_ref().is_some_and(|u| {
            same_quota((&u.primary, &u.secondary), (&snap.primary, &snap.secondary))
        }) {
            if newer {
                apply_snapshot(acc, snap);
            }
            proven.push((acc.account_key.clone(), snap.clone()));
        }
    }
    for acc in &mut list.accounts {
        let borrowed = acc.usage.as_ref().is_some_and(|u| {
            u.source.as_deref() != Some("api")
                && proven.iter().any(|(owner, s)| {
                    *owner != acc.account_key
                        && same_quota((&u.primary, &u.secondary), (&s.primary, &s.secondary))
                })
        });
        if borrowed {
            acc.usage = None;
        }
    }
    for acc in &mut list.accounts {
        if let Some(usage) = &mut acc.usage {
            for w in [&mut usage.primary, &mut usage.secondary]
                .into_iter()
                .flatten()
            {
                if w.resets_at.is_some_and(|r| r <= now) {
                    w.reset_passed = true;
                    w.used_percent = 0.0;
                }
            }
        }
    }
}

/// Percent used in the fuller window of `acc`, `None` without a reading.
pub fn used_most(acc: &Account) -> Option<f64> {
    let u = acc.usage.as_ref()?;
    [u.primary.as_ref(), u.secondary.as_ref()]
        .into_iter()
        .flatten()
        .map(|w| w.used_percent)
        .reduce(f64::max)
}

/// The settings an automatic switch follows.
#[derive(Debug, Clone, Copy)]
pub struct AutoRules<'a> {
    /// Accounts with Auto-rotation off, never a target.
    pub excluded: &'a [String],
    /// Percent used at which an account is left.
    pub threshold: f64,
    /// Single accounts' own thresholds, by `account_key`.
    pub own: &'a BTreeMap<String, f64>,
    /// How many points emptier than the active account the target must be.
    pub hysteresis: f64,
    /// Pick the soonest weekly reset instead of the most room.
    pub consume_first: bool,
}

impl AutoRules<'_> {
    pub fn threshold_for(&self, key: &str) -> f64 {
        self.own.get(key).copied().unwrap_or(self.threshold)
    }
}

/// The account an automatic switch should move to, by `account_key`: when the active
/// account's fuller window is at its threshold or past it, the account with the most
/// room in its fuller window (or the soonest weekly reset) among those not excluded,
/// signed in, with a reading, under their own threshold and at least `hysteresis` points
/// emptier than the active one. An active account with nothing left can't stay, so any
/// account under its threshold beats it.
pub fn auto_target(list: &AccountList, rules: &AutoRules) -> Option<String> {
    let active = list.active()?;
    let active_used =
        used_most(active).filter(|u| *u >= rules.threshold_for(&active.account_key))?;
    let gap = if active_used >= 100.0 {
        0.0
    } else {
        rules.hysteresis
    };
    let week_reset = |a: &Account| {
        let u = a.usage.as_ref();
        u.and_then(|u| u.secondary.as_ref())
            .filter(|w| !w.reset_passed)
            .and_then(|w| w.resets_at)
            .unwrap_or(i64::MAX)
    };
    list.accounts
        .iter()
        .filter(|a| a.account_key != active.account_key)
        .filter(|a| !rules.excluded.contains(&a.account_key) && !a.needs_login())
        .filter_map(|a| used_most(a).map(|u| (a, u)))
        .filter(|(a, u)| *u < rules.threshold_for(&a.account_key) && active_used - u >= gap)
        .min_by(|x, y| {
            let by_room = x.1.total_cmp(&y.1);
            if rules.consume_first {
                week_reset(x.0).cmp(&week_reset(y.0)).then(by_room)
            } else {
                by_room
            }
        })
        .map(|(a, _)| a.account_key.clone())
}

/// Put the accounts in the user's `order` (account keys); the rest follow as they came.
pub fn sort_accounts(accounts: &mut [Account], order: &[String]) {
    accounts.sort_by_key(|a| {
        order
            .iter()
            .position(|k| *k == a.account_key)
            .unwrap_or(usize::MAX)
    });
}

/// `keys` after `key` moves one place up or down; `None` at the end of the list.
pub fn moved(mut keys: Vec<String>, key: &str, up: bool) -> Option<Vec<String>> {
    let i = keys.iter().position(|k| k == key)?;
    let j = if up { i.checked_sub(1)? } else { i + 1 };
    if j >= keys.len() {
        return None;
    }
    keys.swap(i, j);
    Some(keys)
}

/// When the active account last changed, as far as Swapbar saw: `now` when `active`
/// differs from `seen`, the active key at the previous load; else `since`. The first load
/// (`seen` None) keeps `since`, the app's start time.
pub fn active_since(
    seen: Option<&Option<String>>,
    active: Option<&str>,
    since: i64,
    now: i64,
) -> i64 {
    match seen {
        Some(prev) if prev.as_deref() != active => now,
        _ => since,
    }
}

/// What the codex-auth daemon did after a switch (`daemon` in the switch reply).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DaemonOutcome {
    Reloaded,
    Deferred,
    Other,
}

/// codex-auth's JSON reply. A document with `error` is that error's message, whatever the
/// exit code; any other JSON is returned even on exit 1 (a switch whose daemon step
/// failed still switched). Anything else is an error.
fn run_json_result(stdout: &str, exit_ok: bool) -> Result<serde_json::Value, String> {
    let text = stdout.trim();
    match serde_json::from_str::<serde_json::Value>(text) {
        Ok(doc) if doc.is_object() => match doc["error"]["message"].as_str() {
            Some(msg) => Err(msg.to_string()),
            None if doc.get("error").is_some_and(|e| !e.is_null()) => Err(doc["error"].to_string()),
            None => Ok(doc),
        },
        _ if !text.is_empty() => Err(text.to_string()),
        _ if exit_ok => Err(l("empty reply from codex-auth", "codex-auth boş yanıt verdi").into()),
        _ => Err(l("codex-auth failed", "codex-auth başarısız oldu").into()),
    }
}

#[cfg(test)]
pub fn parse_list(stdout: &str) -> Result<AccountList, String> {
    let doc = run_json_result(stdout, true)?;
    serde_json::from_value(doc).map_err(list_error)
}

/// `codex-auth list` printed JSON Swapbar can't read.
fn list_error(e: serde_json::Error) -> String {
    lf!(
        "couldn't read `codex-auth list` output: {e}",
        "`codex-auth list` çıktısı okunamadı: {e}"
    )
}

pub fn parse_switch(stdout: &str) -> Result<DaemonOutcome, String> {
    let doc = run_json_result(stdout, true)?;
    Ok(match doc["daemon"].as_str() {
        Some("reloaded") => DaemonOutcome::Reloaded,
        Some("deferred") => DaemonOutcome::Deferred,
        _ => DaemonOutcome::Other,
    })
}

/// "5h", "week", "2d": the window length as it is drawn.
pub fn window_label(minutes: u32) -> String {
    match minutes {
        300 => "5h".into(),
        10080 => l("week", "hafta").into(),
        m if m >= 1440 && m % 1440 == 0 => format!("{}d", m / 1440),
        m => format!("{}h", (m / 60).max(1)),
    }
}

/// "pro" -> "Pro", "business_premium" -> "Business Premium".
pub fn plan_label(plan: &str) -> String {
    plan.split('_')
        .filter(|w| !w.is_empty())
        .map(|w| {
            let mut chars = w.chars();
            chars
                .next()
                .map(|c| c.to_uppercase().chain(chars).collect::<String>())
                .unwrap_or_default()
        })
        .collect::<Vec<_>>()
        .join(" ")
}

struct Output {
    stdout: String,
    stderr: String,
    ok: bool,
}

fn run(args: &[&str]) -> Result<Output, String> {
    let bin = setup::find(Tool::CodexAuth)
        .ok_or(l("codex-auth isn't installed", "codex-auth kurulu değil"))?;
    let out = setup::command(&bin)
        .args(args)
        .stdin(std::process::Stdio::null())
        .output()
        .map_err(|e| {
            lf!(
                "couldn't start codex-auth: {e}",
                "codex-auth başlatılamadı: {e}"
            )
        })?;
    Ok(Output {
        stdout: String::from_utf8_lossy(&out.stdout).to_string(),
        stderr: String::from_utf8_lossy(&out.stderr).trim().to_string(),
        ok: out.status.success(),
    })
}

/// Run a command that prints a JSON document; its error text prefers stderr when stdout
/// isn't JSON.
fn run_json(args: &[&str]) -> Result<serde_json::Value, String> {
    let out = run(args)?;
    let json = serde_json::from_str::<serde_json::Value>(out.stdout.trim()).is_ok();
    run_json_result(&out.stdout, out.ok).map_err(|e| {
        if json || out.stderr.is_empty() {
            e
        } else {
            out.stderr.clone()
        }
    })
}

/// Commands without a JSON mode: success is exit code 0.
fn run_plain(args: &[&str]) -> Result<(), String> {
    let out = run(args)?;
    if out.ok {
        return Ok(());
    }
    let stdout = out.stdout.trim();
    Err(if out.stderr.is_empty() {
        stdout.to_string()
    } else {
        out.stderr
    })
}

pub fn available() -> bool {
    setup::find(Tool::CodexAuth).is_some()
}

/// The accounts; `server` asks OpenAI for fresh quota instead of reading Codex's local logs.
pub fn list(server: bool) -> Result<AccountList, String> {
    let source = if server { "--api" } else { "--skip-api" };
    let doc = run_json(&["list", source, "--json"])?;
    serde_json::from_value(doc).map_err(list_error)
}

/// Switch without restarting codex-auth's daemon: Swapbar decides when that happens.
pub fn switch(account_key: &str) -> Result<DaemonOutcome, String> {
    let doc = run_json(&["switch", account_key, "--json", "--no-restart-daemon"])?;
    parse_switch(&doc.to_string())
}

pub fn set_alias(account_key: &str, alias: Option<&str>) -> Result<(), String> {
    match alias {
        Some(a) => run_plain(&["alias", "set", account_key, a]),
        None => run_plain(&["alias", "clear", account_key]),
    }
}

pub fn remove(account_key: &str) -> Result<(), String> {
    run_json(&["remove", account_key, "--json"]).map(|_| ())
}

/// Arguments of `codex-auth` that sign a new account in.
pub fn login_args() -> Vec<String> {
    vec!["login".into()]
}

/// Run `codex-auth login` in a window of its own, where the user follows `codex login`'s
/// browser sign-in and can read any error. On Windows it is a console window and this
/// returns when it closes; the window waits for a key when the sign-in fails. On macOS it
/// is a Terminal window and this returns at once.
pub fn login_in_terminal() -> Result<(), String> {
    let bin = setup::find(Tool::CodexAuth)
        .ok_or(l("codex-auth isn't installed", "codex-auth kurulu değil"))?;
    let args = login_args().join(" ");
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        let root = std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into());
        let cmd_exe = std::path::PathBuf::from(root)
            .join("System32")
            .join("cmd.exe");
        // `start` gives the sign-in a console window; this cmd itself has none
        let status = setup::command(&cmd_exe)
            .raw_arg(console_args(l("Codex sign-in", "Codex girişi")))
            .env(LOGIN_VAR, console_line(&bin.to_string_lossy(), &args))
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .map_err(|e| {
                lf!(
                    "Couldn't open a window for the Codex sign-in: {e}",
                    "Codex girişi için pencere açılamadı: {e}"
                )
            })?;
        if status.success() {
            Ok(())
        } else {
            Err(lf!(
                "Codex sign-in didn't finish ({status})",
                "Codex girişi tamamlanmadı ({status})"
            ))
        }
    }
    #[cfg(not(target_os = "windows"))]
    {
        let path = setup::path_var().unwrap_or_default();
        let line = terminal_line(&bin.to_string_lossy(), &args, &path.to_string_lossy());
        let out = setup::command(std::path::Path::new("/usr/bin/osascript"))
            .arg("-e")
            .arg(TERMINAL_SCRIPT)
            .arg(line)
            .stdin(std::process::Stdio::null())
            .output()
            .map_err(|e| lf!("Couldn't open Terminal: {e}", "Terminal açılamadı: {e}"))?;
        if out.status.success() {
            Ok(())
        } else {
            Err(String::from_utf8_lossy(&out.stderr).trim().to_string())
        }
    }
}

/// Open a Terminal window running `item 1 of argv`.
#[cfg_attr(target_os = "windows", allow(dead_code))]
const TERMINAL_SCRIPT: &str = r#"
on run argv
    tell application "Terminal"
        activate
        do script (item 1 of argv)
    end tell
end run
"#;

/// The environment variable that hands [`console_line`] to the sign-in console's cmd.
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
const LOGIN_VAR: &str = "SWAPBAR_CODEX_LOGIN";

/// cmd.exe's arguments: `start` a console window titled `title` (no `"` in it) running
/// [`LOGIN_VAR`]'s line, wait for it, and exit with its code (`start /wait` alone leaves
/// 0). The codex-auth path is not in this line, so no cmd parse sees it outside quotes:
/// `%^VAR%` survives this cmd's expansion as `%VAR%`, and the console's cmd expands it
/// once, after which `&`, `%`, `^`, `(`, `)` and `!` (with `/v:off`) in the path stay
/// literal.
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
fn console_args(title: &str) -> String {
    format!(r#"/d /v:off /c start "{title}" /wait cmd /d /v:off /c %^{LOGIN_VAR}% & exit"#)
}

/// What the sign-in console runs: `bin args`, and on failure a `pause` so the error can
/// be read, then exit 1 (`pause` resets the code). `if errorlevel` rather than `||`,
/// which never sees a batch file's (npm's shim) exit code. Windows paths can't hold `"`.
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
fn console_line(bin: &str, args: &str) -> String {
    format!(r#""{bin}" {args} & if errorlevel 1 (pause & exit 1)"#)
}

/// The shell line Terminal runs: `bin args`, with Swapbar's tool folders after the
/// shell's own PATH, since codex-auth needs node and codex.
#[cfg_attr(target_os = "windows", allow(dead_code))]
fn terminal_line(bin: &str, args: &str, path: &str) -> String {
    format!(
        "PATH=\"$PATH\":{} {} {args}",
        shell_quote(path),
        shell_quote(bin)
    )
}

/// `s` in single quotes for a POSIX shell.
#[cfg_attr(target_os = "windows", allow(dead_code))]
fn shell_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', r"'\''"))
}

#[cfg(test)]
pub(crate) const TEST_LIST: &str = r#"{"schema_version":1,"command":"list","active_account_key":"user-a::acc-1",
 "accounts":[{"number":1,"account_key":"user-a::acc-1","email":"a@x.dev","alias":"work","plan":"pro",
 "active":true,"future_field":7,"usage":{"source":"local","updated_at":1797270000,
 "primary":{"used_percent":16.0,"window_minutes":300,"resets_at":1797270437},
 "secondary":{"used_percent":26.0,"window_minutes":10080,"resets_at":1797800000}}},
 {"number":2,"account_key":"user-b::acc-2","email":"b@x.dev","alias":null,"plan":"plus","active":false,"usage":null}]}"#;

#[cfg(test)]
mod tests {
    use super::*;

    const LIST: &str = TEST_LIST;

    #[test]
    fn parses_list_and_ignores_unknown_fields() {
        let l = parse_list(LIST).unwrap();
        assert_eq!(l.accounts.len(), 2);
        assert_eq!(l.active().unwrap().name(), "work");
        assert_eq!(l.accounts[1].name(), "b@x.dev");
        assert_eq!(l.accounts[0].account_id(), "acc-1");
        let p = l.accounts[0]
            .usage
            .as_ref()
            .unwrap()
            .primary
            .as_ref()
            .unwrap();
        assert_eq!(
            (p.used_percent, p.window_minutes, p.resets_at),
            (16.0, Some(300), Some(1797270437))
        );
    }

    /// codex-auth 0.4.1's real reply for a new account with no usage data yet.
    #[test]
    fn parses_a_new_account_with_no_usage_yet() {
        let l = parse_list(
            r#"{"schema_version":1,"command":"list","active_account_key":"user-abc::79e6","accounts":[{"number":1,"account_key":"user-abc::79e6","email":"a@x.dev","alias":null,"account_name":null,"plan":"plus","auth_mode":"chatgpt","access_token_expires_at":1798062285,"plan_expires_at":1799869028,"active":true,"created_at":1797413437,"last_used_at":1797413437,"usage":{"source":"none","updated_at":null,"primary":null,"secondary":null,"credits":null,"reset_credits":null,"reset_credit":null,"refresh":{"requested":true,"method":"local","status":"no_data","http_status":null,"error_code":null}}}]}"#,
        )
        .unwrap();
        let a = l.active().unwrap();
        assert_eq!(a.name(), "a@x.dev");
        let u = a.usage.as_ref().unwrap();
        assert!(u.primary.is_none() && u.secondary.is_none());
    }

    #[test]
    fn error_document_becomes_its_message() {
        let e = parse_list(
            r#"{"schema_version":1,"error":{"code":"registry_error","message":"bad registry"}}"#,
        )
        .unwrap_err();
        assert!(e.contains("bad registry"));
    }

    #[test]
    fn switch_reply_daemon_outcomes() {
        let doc = |d: &str| {
            format!(
                r#"{{"schema_version":1,"command":"switch","switched_to":{{}},"daemon":"{d}"}}"#
            )
        };
        assert_eq!(
            parse_switch(&doc("reloaded")).unwrap(),
            DaemonOutcome::Reloaded
        );
        assert_eq!(
            parse_switch(&doc("deferred")).unwrap(),
            DaemonOutcome::Deferred
        );
        assert_eq!(
            parse_switch(&doc("unapplied")).unwrap(),
            DaemonOutcome::Other
        );
        assert_eq!(
            parse_switch(r#"{"schema_version":1,"command":"switch","switched_to":{}}"#).unwrap(),
            DaemonOutcome::Other
        );
    }

    #[test]
    fn switch_reply_with_exit_1_is_parsed() {
        // run_json(stdout, exit_ok=false) must still return the document
        assert!(run_json_result("{\"schema_version\":1,\"command\":\"switch\",\"switched_to\":{},\"daemon\":\"restart_failed\"}", false).is_ok());
        assert!(run_json_result("not json", false).is_err());
    }

    #[test]
    fn labels() {
        assert_eq!(window_label(300), "5h");
        assert_eq!(window_label(10080), crate::i18n::l("week", "hafta"));
        assert_eq!(window_label(120), "2h");
        assert_eq!(window_label(2880), "2d");
        assert_eq!(plan_label("pro"), "Pro");
        assert_eq!(plan_label("business_premium"), "Business Premium");
    }

    #[test]
    fn login_command_lines() {
        // the path never reaches the outer cmd's line
        assert_eq!(
            console_args("Codex sign-in"),
            r#"/d /v:off /c start "Codex sign-in" /wait cmd /d /v:off /c %^SWAPBAR_CODEX_LOGIN% & exit"#
        );
        // the console's cmd sees each path once, inside quotes
        for (bin, line) in [
            (
                r"C:\Users\A B\npm\codex-auth.cmd",
                r#""C:\Users\A B\npm\codex-auth.cmd" login & if errorlevel 1 (pause & exit 1)"#,
            ),
            (
                r"C:\Users\A&B\npm\codex-auth.cmd",
                r#""C:\Users\A&B\npm\codex-auth.cmd" login & if errorlevel 1 (pause & exit 1)"#,
            ),
            (
                r"C:\Users\A%PATH%B\npm\codex-auth.cmd",
                r#""C:\Users\A%PATH%B\npm\codex-auth.cmd" login & if errorlevel 1 (pause & exit 1)"#,
            ),
            (
                r"C:\Program Files (x86)\npm\codex-auth.cmd",
                r#""C:\Program Files (x86)\npm\codex-auth.cmd" login & if errorlevel 1 (pause & exit 1)"#,
            ),
            (
                r"C:\Users\c^d !e!\codex-auth.cmd",
                r#""C:\Users\c^d !e!\codex-auth.cmd" login & if errorlevel 1 (pause & exit 1)"#,
            ),
        ] {
            assert_eq!(console_line(bin, "login"), line);
        }
        assert_eq!(
            terminal_line(
                "/Users/o'b/bin/codex-auth",
                "login",
                "/opt/homebrew/bin:/usr/bin"
            ),
            r#"PATH="$PATH":'/opt/homebrew/bin:/usr/bin' '/Users/o'\''b/bin/codex-auth' login"#
        );
    }

    fn snap(t: i64, used: f64) -> HashMap<String, RateSnapshot> {
        let w = Window {
            used_percent: used,
            window_minutes: Some(300),
            resets_at: Some(i64::MAX),
            reset_passed: false,
        };
        HashMap::from([(
            "acc-1".to_string(),
            RateSnapshot {
                t,
                primary: Some(w),
                secondary: None,
            },
        )])
    }

    fn list_at(updated_at: i64) -> AccountList {
        let mut l = parse_list(LIST).unwrap();
        l.accounts[0].usage.as_mut().unwrap().updated_at = Some(updated_at);
        l
    }

    #[test]
    fn newer_snapshot_wins() {
        let mut l = list_at(100);
        merge_snapshots(&mut l, &snap(200, 40.0), 150, 0);
        let u = l.accounts[0].usage.as_ref().unwrap();
        assert_eq!(u.primary.as_ref().unwrap().used_percent, 40.0);
        assert_eq!(u.updated_at, Some(200));
        assert_eq!(u.source.as_deref(), Some("log"));
        // the snapshot had no secondary window: the list's stays
        assert_eq!(u.secondary.as_ref().unwrap().used_percent, 26.0);
    }

    #[test]
    fn older_snapshot_loses() {
        let mut l = list_at(300);
        merge_snapshots(&mut l, &snap(200, 40.0), 150, 0);
        let u = l.accounts[0].usage.as_ref().unwrap();
        assert_eq!(u.primary.as_ref().unwrap().used_percent, 16.0);
        assert_eq!(u.source.as_deref(), Some("local"));
    }

    #[test]
    fn snapshot_of_an_inactive_account_is_left_out() {
        // a session started on acc-1 goes on under acc-2 after an in-place switch: its
        // log, filed under acc-1, now holds acc-2's quota
        let mut l = list_at(100);
        l.active_account_key = Some("user-b::acc-2".into());
        merge_snapshots(&mut l, &snap(200, 40.0), 150, 0);
        let u = l.accounts[0].usage.as_ref().unwrap();
        assert_eq!(u.primary.as_ref().unwrap().used_percent, 16.0);
        assert_eq!(u.source.as_deref(), Some("local"));
        // nor does an inactive account without usage get one from the logs
        let mut s = snap(200, 40.0);
        s.insert("acc-2".into(), s["acc-1"].clone());
        let mut l = list_at(100);
        merge_snapshots(&mut l, &s, 150, 0);
        assert!(l.accounts[1].usage.is_none());
    }

    fn window(used: f64, minutes: u32, resets_at: i64) -> Option<Window> {
        Some(Window {
            used_percent: used,
            window_minutes: Some(minutes),
            resets_at: Some(resets_at),
            reset_passed: false,
        })
    }

    /// acc-1's session goes on spending acc-1 after a switch to a new acc-2: codex-auth
    /// files the session's newest reading (acc-1's windows) under acc-2.
    fn switched_but_still_on_acc_1(source: &str) -> (AccountList, HashMap<String, RateSnapshot>) {
        let mut l = parse_list(LIST).unwrap();
        l.active_account_key = Some("user-b::acc-2".into());
        l.accounts[0].active = false;
        l.accounts[1].active = true;
        l.accounts[1].usage = Some(Usage {
            source: Some(source.into()),
            updated_at: Some(1797270300),
            // a second off acc-1's: Codex's readings of one window jitter
            primary: window(30.0, 300, 1797270438),
            secondary: window(96.0, 10080, 1797799999),
            refresh: None,
        });
        let snaps = HashMap::from([(
            "acc-1".to_string(),
            RateSnapshot {
                t: 1797270400,
                primary: window(43.0, 300, 1797270437),
                secondary: window(97.0, 10080, 1797800000),
            },
        )]);
        (l, snaps)
    }

    #[test]
    fn session_still_on_the_old_account_counts_for_the_old_one() {
        let (mut l, snaps) = switched_but_still_on_acc_1("local");
        merge_snapshots(&mut l, &snaps, 1797270410, 1797270200);
        let old = l.accounts[0].usage.as_ref().unwrap();
        assert_eq!(old.primary.as_ref().unwrap().used_percent, 43.0);
        assert_eq!(old.secondary.as_ref().unwrap().used_percent, 97.0);
        assert_eq!(old.source.as_deref(), Some("log"));
        // the new account's reading was acc-1's: it has none of its own yet
        assert!(l.accounts[1].usage.is_none());
        // a second merge of the same list changes nothing
        merge_snapshots(&mut l, &snaps, 1797270410, 1797270200);
        assert_eq!(
            l.accounts[0]
                .usage
                .as_ref()
                .unwrap()
                .primary
                .as_ref()
                .unwrap()
                .used_percent,
            43.0
        );
        assert!(l.accounts[1].usage.is_none());
    }

    #[test]
    fn api_reading_of_the_new_account_is_kept() {
        let (mut l, snaps) = switched_but_still_on_acc_1("api");
        merge_snapshots(&mut l, &snaps, 1797270410, 1797270200);
        assert_eq!(
            l.accounts[0]
                .usage
                .as_ref()
                .unwrap()
                .primary
                .as_ref()
                .unwrap()
                .used_percent,
            43.0
        );
        let new = l.accounts[1].usage.as_ref().unwrap();
        assert_eq!(new.primary.as_ref().unwrap().used_percent, 30.0);
    }

    #[test]
    fn reloaded_session_counts_for_the_new_account() {
        // the session reloaded acc-2's login: the log filed under acc-1 holds acc-2's windows
        let (mut l, mut snaps) = switched_but_still_on_acc_1("local");
        let s = snaps.get_mut("acc-1").unwrap();
        s.primary = window(31.0, 300, 1797280000);
        s.secondary = window(5.0, 10080, 1797900000);
        let u = l.accounts[1].usage.as_mut().unwrap();
        u.primary = window(30.0, 300, 1797280000);
        u.secondary = window(5.0, 10080, 1797900000);
        merge_snapshots(&mut l, &snaps, 1797270410, 1797270200);
        let old = l.accounts[0].usage.as_ref().unwrap();
        assert_eq!(old.primary.as_ref().unwrap().used_percent, 16.0);
        assert_eq!(old.source.as_deref(), Some("local"));
        let new = l.accounts[1].usage.as_ref().unwrap();
        assert_eq!(new.secondary.as_ref().unwrap().used_percent, 5.0);
    }

    #[test]
    fn same_quota_compares_week_windows_first() {
        let w =
            |p: i64, s: Option<i64>| (window(1.0, 300, p), s.and_then(|s| window(1.0, 10080, s)));
        let (ap, as_) = w(100, Some(10_000));
        let (bp, bs) = w(5_000, Some(10_030));
        // weeks line up, 5-hour windows don't: one account
        assert!(same_quota((&ap, &as_), (&bp, &bs)));
        let (bp, bs) = w(100, Some(20_000));
        assert!(!same_quota((&ap, &as_), (&bp, &bs)));
        // no week window on one side: the 5-hour windows decide
        let (bp, bs) = w(130, None);
        assert!(same_quota((&ap, &as_), (&bp, &bs)));
        let (bp, bs) = w(1_000, None);
        assert!(!same_quota((&ap, &as_), (&bp, &bs)));
        assert!(!same_quota((&None, &None), (&None, &None)));
    }

    #[test]
    fn snapshot_from_before_the_account_became_active_is_left_out() {
        let mut l = list_at(100);
        merge_snapshots(&mut l, &snap(200, 40.0), 150, 250);
        let u = l.accounts[0].usage.as_ref().unwrap();
        assert_eq!(u.primary.as_ref().unwrap().used_percent, 16.0);
        // a reading taken after the change counts
        let mut l = list_at(100);
        merge_snapshots(&mut l, &snap(300, 40.0), 150, 250);
        let u = l.accounts[0].usage.as_ref().unwrap();
        assert_eq!(u.primary.as_ref().unwrap().used_percent, 40.0);
    }

    #[test]
    fn active_since_moves_only_when_the_active_account_changes() {
        let a = Some("a".to_string());
        // the first load keeps the start time
        assert_eq!(active_since(None, Some("a"), 10, 99), 10);
        assert_eq!(active_since(Some(&a), Some("a"), 10, 99), 10);
        assert_eq!(active_since(Some(&a), Some("b"), 10, 99), 99);
        assert_eq!(active_since(Some(&a), None, 10, 99), 99);
        assert_eq!(active_since(Some(&None), Some("a"), 10, 99), 99);
    }

    fn auto_list(active_used: Option<f64>, others: &[(&str, Option<f64>)]) -> AccountList {
        let usage = |used: Option<f64>| {
            used.map(|u| Usage {
                source: Some("api".into()),
                updated_at: Some(1),
                primary: window(10.0, 300, 1_000),
                secondary: window(u, 10080, 2_000),
                refresh: None,
            })
        };
        let mut accounts = vec![Account {
            account_key: "u::active".into(),
            email: "active@x.dev".into(),
            active: true,
            usage: usage(active_used),
            ..Default::default()
        }];
        for (key, used) in others {
            accounts.push(Account {
                account_key: key.to_string(),
                email: format!("{key}@x.dev"),
                usage: usage(*used),
                ..Default::default()
            });
        }
        AccountList {
            active_account_key: Some("u::active".into()),
            accounts,
        }
    }

    #[test]
    fn auto_target_ignores_a_reading_another_account_left() {
        // the new acc-2 carries acc-1's reading (96 % weekly); a roomy acc-3 waits
        let (mut l, snaps) = switched_but_still_on_acc_1("local");
        l.accounts.push(Account {
            account_key: "user-c::acc-3".into(),
            email: "c@x.dev".into(),
            usage: Some(Usage {
                source: Some("local".into()),
                updated_at: Some(1797270000),
                primary: window(0.0, 300, 1797280000),
                secondary: window(5.0, 10080, 1797900000),
                refresh: None,
            }),
            ..Default::default()
        });
        // before the log scan the borrowed reading would trigger a switch
        assert_eq!(auto_target(&l, &rules()).as_deref(), Some("user-c::acc-3"));
        merge_snapshots(&mut l, &snaps, 1797270410, 1797270200);
        assert_eq!(auto_target(&l, &rules()), None);
    }

    fn rules() -> AutoRules<'static> {
        static NONE: BTreeMap<String, f64> = BTreeMap::new();
        AutoRules {
            excluded: &[],
            threshold: 95.0,
            own: &NONE,
            hysteresis: 10.0,
            consume_first: false,
        }
    }

    #[test]
    fn a_used_up_account_is_left_for_any_with_room() {
        // 9 points apart: under the hysteresis, but the active one can't go on
        let l = auto_list(Some(100.0), &[("u::b", Some(91.0))]);
        assert_eq!(auto_target(&l, &rules()).as_deref(), Some("u::b"));
        let l = auto_list(Some(100.0), &[("u::b", Some(96.0))]);
        assert_eq!(auto_target(&l, &rules()), None);
    }

    #[test]
    fn an_account_has_its_own_threshold() {
        let own = BTreeMap::from([("u::active".to_string(), 70.0), ("u::b".to_string(), 40.0)]);
        let r = AutoRules {
            own: &own,
            ..rules()
        };
        let l = auto_list(Some(75.0), &[("u::b", Some(50.0)), ("u::c", Some(60.0))]);
        // b is past its own point, c is under the global one
        assert_eq!(auto_target(&l, &r).as_deref(), Some("u::c"));
        assert_eq!(auto_target(&l, &rules()), None);
    }

    #[test]
    fn consume_first_takes_the_soonest_weekly_reset() {
        let mut l = auto_list(Some(96.0), &[("u::b", Some(60.0)), ("u::c", Some(30.0))]);
        l.accounts[1].usage.as_mut().unwrap().secondary = window(60.0, 10080, 5_000);
        l.accounts[2].usage.as_mut().unwrap().secondary = window(30.0, 10080, 9_000);
        let r = AutoRules {
            consume_first: true,
            ..rules()
        };
        assert_eq!(auto_target(&l, &r).as_deref(), Some("u::b"));
        assert_eq!(auto_target(&l, &rules()).as_deref(), Some("u::c"));
    }

    #[test]
    fn a_refused_login_is_no_target() {
        let mut l = auto_list(Some(96.0), &[("u::b", Some(10.0))]);
        l.accounts[1].usage.as_mut().unwrap().refresh = Some(Refresh {
            http_status: Some(401),
        });
        assert!(l.accounts[1].needs_login());
        assert_eq!(auto_target(&l, &rules()), None);
        // the access token just ran out: Codex renews it
        l.accounts[1].access_token_expires_at = Some(1_000);
        assert!(!l.accounts[1].needs_login());
        assert_eq!(auto_target(&l, &rules()).as_deref(), Some("u::b"));
    }

    #[test]
    fn accounts_follow_the_saved_order() {
        let mut l = auto_list(Some(1.0), &[("u::b", None), ("u::c", None)]);
        sort_accounts(
            &mut l.accounts,
            &["u::c".to_string(), "u::active".to_string()],
        );
        let keys: Vec<String> = l.accounts.iter().map(|a| a.account_key.clone()).collect();
        assert_eq!(keys, ["u::c", "u::active", "u::b"]);
        assert_eq!(
            moved(keys.clone(), "u::b", true).unwrap(),
            ["u::c", "u::b", "u::active"]
        );
        assert_eq!(moved(keys.clone(), "u::c", true), None);
        assert_eq!(moved(keys, "u::b", false), None);
    }

    #[test]
    fn auto_target_picks_the_most_room() {
        let l = auto_list(Some(96.0), &[("u::b", Some(60.0)), ("u::c", Some(30.0))]);
        assert_eq!(auto_target(&l, &rules()).as_deref(), Some("u::c"));
    }

    #[test]
    fn auto_target_waits_for_the_threshold() {
        let l = auto_list(Some(94.0), &[("u::b", Some(30.0))]);
        assert_eq!(auto_target(&l, &rules()), None);
        // the 5-hour window counts too
        let mut l = auto_list(Some(20.0), &[("u::b", Some(30.0))]);
        l.accounts[0].usage.as_mut().unwrap().primary = window(97.0, 300, 1_000);
        assert_eq!(auto_target(&l, &rules()).as_deref(), Some("u::b"));
    }

    #[test]
    fn auto_target_needs_a_reading_on_both_sides() {
        let l = auto_list(None, &[("u::b", Some(30.0))]);
        assert_eq!(auto_target(&l, &rules()), None);
        let l = auto_list(Some(99.0), &[("u::b", None)]);
        assert_eq!(auto_target(&l, &rules()), None);
    }

    #[test]
    fn auto_target_skips_excluded_full_and_barely_better_accounts() {
        let l = auto_list(Some(96.0), &[("u::b", Some(30.0))]);
        assert_eq!(
            auto_target(
                &l,
                &AutoRules {
                    excluded: &["u::b".to_string()],
                    ..rules()
                }
            ),
            None
        );
        let l = auto_list(Some(99.0), &[("u::b", Some(95.0))]);
        assert_eq!(auto_target(&l, &rules()), None);
        // 8 points more room is not enough
        let l = auto_list(Some(96.0), &[("u::b", Some(88.0))]);
        assert_eq!(auto_target(&l, &rules()), None);
    }

    #[test]
    fn auto_target_counts_a_passed_reset_as_room() {
        let mut l = auto_list(Some(96.0), &[("u::b", Some(99.0))]);
        l.accounts[1].usage.as_mut().unwrap().secondary = window(99.0, 10080, 10);
        merge_snapshots(&mut l, &HashMap::new(), 5_000, 0);
        // the active one's windows passed too in this list: keep it over the threshold
        l.accounts[0].usage.as_mut().unwrap().secondary = window(96.0, 10080, 9_000);
        assert_eq!(auto_target(&l, &rules()).as_deref(), Some("u::b"));
    }

    #[test]
    fn elapsed_window_reads_as_reset() {
        let mut l = parse_list(LIST).unwrap();
        {
            let u = l.accounts[0].usage.as_mut().unwrap();
            u.primary.as_mut().unwrap().resets_at = Some(1_000);
        }
        merge_snapshots(&mut l, &HashMap::new(), 2_000, 0);
        let u = l.accounts[0].usage.as_ref().unwrap();
        let p = u.primary.as_ref().unwrap();
        assert!(p.reset_passed && p.used_percent == 0.0);
        // the week window resets in the far future
        assert!(!u.secondary.as_ref().unwrap().reset_passed);
    }
}
