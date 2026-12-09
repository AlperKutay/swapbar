//! Let open Claude Code sessions carry on after an account switch.
//!
//! Claude Code (2.1.333 and later) ties a session to the login it started on. When the
//! login on the machine changes, the session's next request stops at "This session
//! belongs to another account" and nothing runs until someone answers. The answer
//! "Continue, and don't ask again" is kept in Claude Code's global config
//! (`~/.claude.json`) as `approvedAccountMoves["login:<account>:<org>>login:<account>:<org>"]
//! = true`, one key per pair of (started as, logged in as), and every session reads it
//! at each check. With the setting on, Swapbar writes that key for every ordered pair of
//! cswap's accounts, so a switch between them asks nothing, wherever a session started.
//!
//! The keys Swapbar added are listed in `account-moves.json` in its data folder, and
//! turning the setting off takes out those and no others: a pair the user approved in
//! Claude Code stays approved. What it did goes to `account-moves.log` beside it.
//!
//! `~/.claude.json` holds all of Claude Code's state, so the write follows Claude Code's
//! own rules for it: under its lock (a `<file>.lock` directory, as npm's
//! `proper-lockfile` makes it), read again under the lock, only `approvedAccountMoves`
//! changed, key order kept, and the file replaced in one rename.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use serde_json::{Map, Value};

const FIELD: &str = "approvedAccountMoves";
const RECORD_FILE: &str = "account-moves.json";
const LOG_FILE: &str = "account-moves.log";
const LOG_MAX: usize = 100_000;

/// Claude Code's config lock is stale after 10 s (proper-lockfile's default).
const LOCK_STALE: Duration = Duration::from_secs(10);
/// How long to wait for Claude Code to finish its own write.
const LOCK_WAIT: Duration = Duration::from_secs(9);

/// One cswap account as Claude Code names a login in these keys.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Login {
    account: String,
    organization: String,
}

/// The logins of cswap's accounts, in slot order, from its `sequence.json`. An account
/// with no account id (an API key) is left out: Claude Code remembers no answer for one.
fn logins(sequence_json: &str) -> Vec<Login> {
    let Ok(Value::Object(seq)) = serde_json::from_str::<Value>(sequence_json) else {
        return Vec::new();
    };
    let Some(Value::Object(accounts)) = seq.get("accounts") else {
        return Vec::new();
    };
    let mut slots: Vec<(u32, Login)> = accounts
        .iter()
        .filter_map(|(n, a)| {
            let account = a.get("uuid")?.as_str()?.trim();
            if account.is_empty() {
                return None;
            }
            let organization = a
                .get("organizationUuid")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .trim();
            Some((
                n.parse().unwrap_or(u32::MAX),
                Login {
                    account: account.to_string(),
                    organization: organization.to_string(),
                },
            ))
        })
        .collect();
    slots.sort_by_key(|(n, _)| *n);
    let mut out: Vec<Login> = Vec::new();
    for (_, login) in slots {
        if !out.contains(&login) {
            out.push(login);
        }
    }
    out
}

/// Claude Code's key for a session started as `from` going on as `to`.
fn key(from: &Login, to: &Login) -> String {
    format!(
        "login:{}:{}>login:{}:{}",
        from.account, from.organization, to.account, to.organization
    )
}

/// A key for every ordered pair of different logins.
fn pair_keys(logins: &[Login]) -> Vec<String> {
    let mut keys = Vec::new();
    for from in logins {
        for to in logins {
            if from != to {
                keys.push(key(from, to));
            }
        }
    }
    keys
}

/// The keys of `wanted` that the config doesn't already hold as approved.
fn missing<'a>(config: &Map<String, Value>, wanted: &'a [String]) -> Vec<&'a String> {
    let approved = config.get(FIELD).and_then(Value::as_object);
    wanted
        .iter()
        .filter(|k| approved.and_then(|a| a.get(k.as_str())) != Some(&Value::Bool(true)))
        .collect()
}

/// Add `keys` as approved. Fails, changing nothing, when the field is there but isn't
/// an object, since that is not something Swapbar should overwrite.
fn add(config: &mut Map<String, Value>, keys: &[&String]) -> Result<(), String> {
    let field = config
        .entry(FIELD)
        .or_insert_with(|| Value::Object(Map::new()));
    let Value::Object(approved) = field else {
        return Err(format!("`{FIELD}` in Claude Code's config isn't an object"));
    };
    for k in keys {
        approved.insert((*k).clone(), Value::Bool(true));
    }
    Ok(())
}

/// Take out those of `keys` that are approved; the field goes too once it is empty.
/// Returns how many were taken out.
fn remove(config: &mut Map<String, Value>, keys: &[String]) -> usize {
    let Some(Value::Object(approved)) = config.get_mut(FIELD) else {
        return 0;
    };
    let mut n = 0;
    for k in keys {
        if approved.get(k) == Some(&Value::Bool(true)) {
            approved.shift_remove(k);
            n += 1;
        }
    }
    if approved.is_empty() {
        config.shift_remove(FIELD);
    }
    n
}

/// Claude Code's global config file, by the rule cswap follows: `<config home>/.config.json`
/// when Claude Code would still use that older file, else `(CLAUDE_CONFIG_DIR or home)/.claude.json`.
pub fn config_path() -> PathBuf {
    let home = crate::setup::home();
    let env = std::env::var_os("CLAUDE_CONFIG_DIR").filter(|v| !v.is_empty());
    let config_home = env
        .clone()
        .map(PathBuf::from)
        .unwrap_or_else(|| home.join(".claude"));
    let global = env.map(PathBuf::from).unwrap_or(home).join(".claude.json");
    let legacy = config_home.join(".config.json");
    match fs::metadata(&legacy) {
        Ok(m)
            if m.is_file()
                && (m.len() > 0 || (!m.permissions().readonly() && !global.exists())) =>
        {
            legacy
        }
        _ => global,
    }
}

/// Make sure every pair of cswap's accounts is approved. Writes only when one is missing.
/// Returns how many keys it added.
pub fn ensure() -> Result<usize, String> {
    let sequence = fs::read_to_string(crate::attribution::backup_dir().join("sequence.json"))
        .unwrap_or_default();
    let wanted = pair_keys(&logins(&sequence));
    if wanted.is_empty() {
        return Ok(0);
    }
    let path = config_path();
    // a quick look without the lock: almost always there is nothing to do
    match read_config(&path)? {
        None => return Ok(0), // Claude Code hasn't made its config yet; nothing to keep
        Some(config) if missing(&config.map, &wanted).is_empty() => return Ok(0),
        Some(_) => {}
    }
    let added = change_config(&path, |config| {
        let new: Vec<String> = missing(config, &wanted).into_iter().cloned().collect();
        if new.is_empty() {
            return Ok(Vec::new());
        }
        let refs: Vec<&String> = new.iter().collect();
        add(config, &refs)?;
        Ok(new)
    })?;
    if !added.is_empty() {
        let mut record = load_record();
        for k in &added {
            if !record.contains(k) {
                record.push(k.clone());
            }
        }
        save_record(&record);
        note(format!(
            "approved {} account pair(s) in {}",
            added.len(),
            path.display()
        ));
    }
    Ok(added.len())
}

/// Take back the approvals Swapbar added. Returns how many it took out.
pub fn withdraw() -> Result<usize, String> {
    let record = load_record();
    if record.is_empty() {
        return Ok(0);
    }
    let path = config_path();
    if read_config(&path)?.is_none() {
        save_record(&[]);
        return Ok(0);
    }
    let taken = change_config(&path, |config| {
        let present: Vec<String> = record
            .iter()
            .filter(|k| {
                config.get(FIELD).and_then(|a| a.get(k.as_str())) == Some(&Value::Bool(true))
            })
            .cloned()
            .collect();
        remove(config, &present);
        Ok(present)
    })?
    .len();
    save_record(&[]);
    note(format!(
        "took back {taken} account pair approval(s) in {}",
        path.display()
    ));
    Ok(taken)
}

/// The config as parsed, and whether its text ended with a line break.
struct Config {
    map: Map<String, Value>,
    trailing_newline: bool,
}

/// `None` when the file doesn't exist. An error when it exists but can't be read or
/// isn't a JSON object: it is never written over then.
fn read_config(path: &Path) -> Result<Option<Config>, String> {
    let text = match fs::read_to_string(path) {
        Ok(t) => t,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("couldn't read {}: {e}", path.display())),
    };
    match serde_json::from_str::<Value>(&text) {
        Ok(Value::Object(map)) => Ok(Some(Config {
            map,
            trailing_newline: text.ends_with('\n'),
        })),
        Ok(_) => Err(format!("{} isn't a JSON object", path.display())),
        Err(e) => Err(format!("couldn't parse {}: {e}", path.display())),
    }
}

/// The config written as Claude Code writes it (`JSON.stringify(config, null, 2)`).
fn config_text(config: &Config) -> Result<String, String> {
    let mut text = serde_json::to_string_pretty(&config.map)
        .map_err(|e| format!("couldn't write Claude Code's config: {e}"))?;
    if config.trailing_newline {
        text.push('\n');
    }
    Ok(text)
}

/// Under Claude Code's config lock, read the config again, let `f` change it, and write
/// it back if `f` returned anything. Returns what `f` returned.
fn change_config(
    path: &Path,
    f: impl FnOnce(&mut Map<String, Value>) -> Result<Vec<String>, String>,
) -> Result<Vec<String>, String> {
    // proper-lockfile locks the real file, following links
    let real =
        fs::canonicalize(path).map_err(|e| format!("couldn't find {}: {e}", path.display()))?;
    let _lock = ConfigLock::take(&real)?;
    let Some(mut config) = read_config(&real)? else {
        return Ok(Vec::new());
    };
    let changed = f(&mut config.map)?;
    if changed.is_empty() {
        return Ok(changed);
    }
    replace_file(&real, &config_text(&config)?)?;
    Ok(changed)
}

/// Claude Code's lock on its config: a directory beside the file, whose creation is the
/// mutex. A lock older than [`LOCK_STALE`] belongs to a process that died, and is taken
/// over as Claude Code itself would.
struct ConfigLock(PathBuf);

impl ConfigLock {
    fn take(config: &Path) -> Result<ConfigLock, String> {
        let mut name = config.file_name().unwrap_or_default().to_os_string();
        name.push(".lock");
        let dir = config.with_file_name(name);
        let deadline = Instant::now() + LOCK_WAIT;
        loop {
            match fs::create_dir(&dir) {
                Ok(()) => return Ok(ConfigLock(dir)),
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
                    let age = fs::metadata(&dir)
                        .and_then(|m| m.modified())
                        .ok()
                        .and_then(|t| SystemTime::now().duration_since(t).ok());
                    if age.is_some_and(|a| a > LOCK_STALE) {
                        let _ = fs::remove_dir(&dir);
                        continue;
                    }
                }
                Err(e) => return Err(format!("couldn't lock Claude Code's config: {e}")),
            }
            if Instant::now() >= deadline {
                return Err("Claude Code's config stayed locked; trying again later".into());
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }
}

impl Drop for ConfigLock {
    fn drop(&mut self) {
        let _ = fs::remove_dir(&self.0);
    }
}

/// Write `text` beside `path` and rename it over, keeping the file's permissions.
fn replace_file(path: &Path, text: &str) -> Result<(), String> {
    let mut name = std::ffi::OsString::from(".");
    name.push(path.file_name().unwrap_or_default());
    name.push(format!(".swapbar-{}.tmp", std::process::id()));
    let tmp = path.with_file_name(name);
    let result = (|| {
        fs::write(&tmp, text)?;
        if let Ok(m) = fs::metadata(path) {
            fs::set_permissions(&tmp, m.permissions())?;
        }
        // on Windows a rename can lose to a reader that has the file open for a moment
        let mut tries = 0;
        loop {
            match fs::rename(&tmp, path) {
                Ok(()) => return Ok(()),
                Err(_) if tries < 10 && cfg!(windows) => {
                    tries += 1;
                    std::thread::sleep(Duration::from_millis(50));
                }
                Err(e) => return Err(e),
            }
        }
    })();
    result.map_err(|e: io::Error| {
        let _ = fs::remove_file(&tmp);
        format!("couldn't write {}: {e}", path.display())
    })
}

fn record_path() -> PathBuf {
    crate::usage::data_dir().join(RECORD_FILE)
}

fn load_record() -> Vec<String> {
    fs::read_to_string(record_path())
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default()
}

fn save_record(keys: &[String]) {
    let _ = fs::create_dir_all(crate::usage::data_dir());
    if keys.is_empty() {
        let _ = fs::remove_file(record_path());
    } else if let Ok(text) = serde_json::to_string_pretty(keys) {
        let _ = fs::write(record_path(), text);
    }
}

/// Add a line to `account-moves.log`, keeping it short.
pub fn note(message: String) {
    let path = crate::usage::data_dir().join(LOG_FILE);
    let mut text = fs::read_to_string(&path).unwrap_or_default();
    if text.len() > LOG_MAX {
        let mut cut = text.len() - LOG_MAX / 2;
        while !text.is_char_boundary(cut) {
            cut += 1;
        }
        text = text[cut..].to_string();
    }
    let now = chrono::Local::now().format("%Y-%m-%d %H:%M:%S");
    text.push_str(&format!("{now}  {message}\n"));
    let _ = fs::create_dir_all(crate::usage::data_dir());
    let _ = fs::write(path, text);
}

#[cfg(test)]
mod tests {
    use super::*;

    const ORG: &str = "92cdcc0c-a3b4-4fb8-84da-e4620fd41cd5";

    fn sequence() -> String {
        format!(
            r#"{{"activeAccountNumber": 2, "sequence": [1, 2, 3],
            "accounts": {{
              "2": {{"email": "b@x", "uuid": "8e216f0e-6e30-4125-b7cb-4f38c7ed601b", "organizationUuid": "{ORG}"}},
              "1": {{"email": "a@x", "uuid": "480f4ab1-391b-4c25-8c20-c6b1ab6dd201", "organizationUuid": "{ORG}"}},
              "3": {{"email": "key", "uuid": ""}},
              "4": {{"email": "c@x", "uuid": "3688db55-b860-46da-83ca-9118a13b2aa9"}}
            }}}}"#
        )
    }

    #[test]
    fn logins_come_in_slot_order_without_api_keys() {
        let l = logins(&sequence());
        assert_eq!(l.len(), 3);
        assert_eq!(l[0].account, "480f4ab1-391b-4c25-8c20-c6b1ab6dd201");
        assert_eq!(l[1].account, "8e216f0e-6e30-4125-b7cb-4f38c7ed601b");
        assert_eq!(l[2].organization, "");
    }

    #[test]
    fn keys_match_claude_codes_shape() {
        // one of the keys Claude Code itself wrote on the Mac
        let l = logins(&sequence());
        assert_eq!(
            key(&l[0], &l[1]),
            "login:480f4ab1-391b-4c25-8c20-c6b1ab6dd201:92cdcc0c-a3b4-4fb8-84da-e4620fd41cd5>login:8e216f0e-6e30-4125-b7cb-4f38c7ed601b:92cdcc0c-a3b4-4fb8-84da-e4620fd41cd5"
        );
        // a login with no organization keeps the empty field, as `organizationUuid ?? ""` does
        assert!(
            key(&l[2], &l[0]).starts_with("login:3688db55-b860-46da-83ca-9118a13b2aa9:>login:")
        );
    }

    #[test]
    fn every_ordered_pair_once() {
        let keys = pair_keys(&logins(&sequence()));
        assert_eq!(keys.len(), 6);
        let mut sorted = keys.clone();
        sorted.sort();
        sorted.dedup();
        assert_eq!(sorted.len(), 6);
    }

    #[test]
    fn no_pairs_from_bad_or_single_sequences() {
        assert!(pair_keys(&logins("not json")).is_empty());
        assert!(pair_keys(&logins(r#"{"accounts": {"1": {"uuid": "a"}}}"#)).is_empty());
    }

    fn map(text: &str) -> Map<String, Value> {
        match serde_json::from_str(text).unwrap() {
            Value::Object(m) => m,
            _ => panic!(),
        }
    }

    #[test]
    fn adds_only_what_is_missing_and_keeps_the_rest() {
        let keys = pair_keys(&logins(&sequence()));
        let mut config = map(&format!(
            r#"{{"numStartups": 3, "{FIELD}": {{"{}": true, "other": true}}, "z": 1}}"#,
            keys[0]
        ));
        let new: Vec<String> = missing(&config, &keys).into_iter().cloned().collect();
        assert_eq!(new.len(), 5);
        let refs: Vec<&String> = new.iter().collect();
        add(&mut config, &refs).unwrap();
        assert!(missing(&config, &keys).is_empty());
        assert_eq!(config[FIELD]["other"], Value::Bool(true));
        // the order of the file's keys is kept
        let order: Vec<&String> = config.keys().collect();
        assert_eq!(order, ["numStartups", FIELD, "z"]);
    }

    #[test]
    fn a_false_answer_counts_as_missing() {
        let keys = vec!["a>b".to_string()];
        let config = map(&format!(r#"{{"{FIELD}": {{"a>b": false}}}}"#));
        assert_eq!(missing(&config, &keys).len(), 1);
    }

    #[test]
    fn refuses_a_field_that_isnt_an_object() {
        let mut config = map(&format!(r#"{{"{FIELD}": [1]}}"#));
        let k = "a>b".to_string();
        assert!(add(&mut config, &[&k]).is_err());
        assert_eq!(config[FIELD], serde_json::json!([1]));
    }

    #[test]
    fn remove_takes_only_the_given_keys() {
        let mut config = map(&format!(
            r#"{{"{FIELD}": {{"a>b": true, "b>a": true, "mine": true}}}}"#
        ));
        assert_eq!(
            remove(&mut config, &["a>b".into(), "b>a".into(), "gone".into()]),
            2
        );
        assert_eq!(config[FIELD], serde_json::json!({"mine": true}));
        assert_eq!(remove(&mut config, &["mine".into()]), 1);
        assert!(!config.contains_key(FIELD));
    }

    #[test]
    fn text_round_trips_like_claude_code_writes_it() {
        let text = "{\n  \"b\": 1,\n  \"a\": {\n    \"x\": [\n      1.5,\n      \"é\"\n    ]\n  },\n  \"t\": 1796828337101\n}";
        let config = Config {
            map: map(text),
            trailing_newline: false,
        };
        assert_eq!(config_text(&config).unwrap(), text);
    }

    /// Run by hand on a copy of a real config: `SWAPBAR_ROUND_TRIP=<file> cargo test round_trip -- --ignored`.
    #[test]
    #[ignore]
    fn round_trip_real_config() {
        let path = std::env::var("SWAPBAR_ROUND_TRIP").expect("SWAPBAR_ROUND_TRIP");
        let text = fs::read_to_string(&path).unwrap();
        let config = read_config(Path::new(&path)).unwrap().unwrap();
        let again = config_text(&config).unwrap();
        // Python's json (cswap) writes non-ASCII as \u escapes, JavaScript as is
        let text = unescape_non_ascii(&text);
        if again != text {
            let at = again
                .bytes()
                .zip(text.bytes())
                .position(|(a, b)| a != b)
                .unwrap_or(again.len().min(text.len()));
            let from = at.saturating_sub(80);
            panic!(
                "differs at byte {at}:\nwritten: {:?}\noriginal: {:?}",
                &again[from..(at + 80).min(again.len())],
                &text[from..(at + 80).min(text.len())]
            );
        }
    }

    /// `text` with each `\uXXXX` escape of a non-ASCII character (or surrogate pair)
    /// written as the character.
    fn unescape_non_ascii(text: &str) -> String {
        let mut out = String::with_capacity(text.len());
        let mut rest = text;
        let hex = |s: &str| s.get(2..6).and_then(|h| u32::from_str_radix(h, 16).ok());
        while let Some(i) = rest.find("\\u") {
            // an escaped backslash before it means this isn't an escape
            let backslashes = rest[..i].chars().rev().take_while(|c| *c == '\\').count();
            out.push_str(&rest[..i]);
            rest = &rest[i..];
            let decoded = match hex(rest) {
                _ if backslashes % 2 == 1 => None,
                Some(hi @ 0xD800..=0xDBFF) => rest
                    .get(6..)
                    .filter(|r| r.starts_with("\\u"))
                    .and_then(hex)
                    .and_then(|lo| char::from_u32(0x10000 + ((hi - 0xD800) << 10) + (lo - 0xDC00)))
                    .map(|c| (c, 12)),
                Some(c) if c >= 0x80 => char::from_u32(c).map(|c| (c, 6)),
                _ => None,
            };
            match decoded {
                Some((c, len)) => {
                    out.push(c);
                    rest = &rest[len..];
                }
                None => {
                    out.push_str(&rest[..2]);
                    rest = &rest[2..];
                }
            }
        }
        out.push_str(rest);
        out
    }

    #[test]
    fn writes_under_the_lock_and_releases_it() {
        let dir = std::env::temp_dir().join(format!("swapbar-moves-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join(".claude.json");
        fs::write(&path, "{\n  \"keep\": true\n}").unwrap();
        let added = change_config(&path, |c| {
            let k = "a>b".to_string();
            add(c, &[&k])?;
            Ok(vec![k])
        })
        .unwrap();
        assert_eq!(added, ["a>b"]);
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            format!("{{\n  \"keep\": true,\n  \"{FIELD}\": {{\n    \"a>b\": true\n  }}\n}}")
        );
        assert!(!dir.join(".claude.json.lock").exists());
        // a live lock held by someone else makes it wait, then give up
        fs::create_dir(dir.join(".claude.json.lock")).unwrap();
        let started = Instant::now();
        assert!(change_config(&path, |_| Ok(vec!["x".into()])).is_err());
        assert!(started.elapsed() >= LOCK_WAIT);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn leaves_an_unreadable_config_alone() {
        let dir = std::env::temp_dir().join(format!("swapbar-moves-bad-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join(".claude.json");
        fs::write(&path, "{\"torn\": ").unwrap();
        assert!(change_config(&path, |_| Ok(vec!["x".into()])).is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), "{\"torn\": ");
        fs::remove_dir_all(&dir).unwrap();
    }
}
