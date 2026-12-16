//! Codex's background service (`codex app-server daemon`). Codex runs its sessions there,
//! and the service keeps the login it started with: codex-auth asks it to reload the
//! credentials (`account/reload`), but no Codex implements that so far. So after a switch
//! the service has to restart, which Swapbar does only while no Codex turn is running.

use crate::codex_usage;
use crate::lf;
use crate::setup::{self, Tool};
use std::fs;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;
use std::time::{Duration, SystemTime};

/// A session log written this recently means Codex is at work.
const QUIET: Duration = Duration::from_secs(20);
/// A turn left open in a log untouched for this long is taken as dead (the service was
/// stopped mid-turn, or a quota error ended it without a closing event).
const OPEN_TURN_FOR: Duration = Duration::from_secs(10 * 60);
/// How much of a log's end is read to find its last turn.
const TAIL_BYTES: u64 = 512 * 1024;

fn codex(args: &[&str]) -> Result<String, String> {
    let bin = setup::find(Tool::Codex).ok_or_else(|| "codex isn't installed".to_string())?;
    let out = setup::command(&bin)
        .args(args)
        .stdin(std::process::Stdio::null())
        .output()
        .map_err(|e| format!("couldn't start codex: {e}"))?;
    let stdout = String::from_utf8_lossy(&out.stdout).to_string();
    if out.status.success() {
        Ok(stdout)
    } else {
        let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
        Err(if err.is_empty() {
            stdout.trim().to_string()
        } else {
            err
        })
    }
}

/// The `status` of the last JSON line on stdout that has one.
pub fn parse_status(stdout: &str) -> Option<String> {
    stdout.lines().rev().find_map(|l| {
        let v: serde_json::Value = serde_json::from_str(l.trim()).ok()?;
        v["status"].as_str().map(str::to_string)
    })
}

/// Whether the service runs (`codex app-server daemon version`). Anything else, a Codex
/// without the command or a platform without the service included, reads as not running.
pub fn running() -> bool {
    codex(&["app-server", "daemon", "version"])
        .ok()
        .and_then(|o| parse_status(&o))
        .is_some_and(|s| s == "running")
}

/// `codex app-server daemon restart`.
pub fn restart() -> Result<(), String> {
    let out = codex(&["app-server", "daemon", "restart"])?;
    match parse_status(&out).as_deref() {
        Some("restarted") | Some("running") => Ok(()),
        Some(other) => Err(lf!(
            "the service reported \"{other}\"",
            "servis \"{other}\" durumunu bildirdi"
        )),
        None => Err(out.trim().to_string()),
    }
}

/// Whether the last turn in `text` (a session log's end) is still open: its last
/// `task_started` comes after its last `task_complete` or `turn_aborted`. `None` when the
/// text holds no turn event at all.
pub fn turn_open(text: &str) -> Option<bool> {
    let at = |kind: &str| text.rfind(&format!("\"type\":\"{kind}\""));
    let started = at("task_started");
    let ended = at("task_complete").max(at("turn_aborted"));
    match (started, ended) {
        (None, None) => None,
        (Some(s), e) => Some(e.is_none_or(|e| s > e)),
        (None, Some(_)) => Some(false),
    }
}

fn tail(path: &Path, len: u64) -> Option<String> {
    let mut f = fs::File::open(path).ok()?;
    let size = f.metadata().ok()?.len();
    f.seek(SeekFrom::Start(size.saturating_sub(TAIL_BYTES.min(len))))
        .ok()?;
    let mut buf = Vec::new();
    f.read_to_end(&mut buf).ok()?;
    Some(String::from_utf8_lossy(&buf).into_owned())
}

/// Whether a log modified `age` ago with `text` at its end shows Codex at work.
pub fn log_busy(age: Duration, text: Option<&str>) -> bool {
    if age < QUIET {
        return true;
    }
    if age >= OPEN_TURN_FOR {
        return false;
    }
    // no turn event in the part read: a turn may have started before it
    text.and_then(turn_open).unwrap_or(true)
}

/// Whether any Codex session is at work, from the session logs under `dir`.
pub fn busy_in(dir: &Path, now: SystemTime) -> bool {
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        let Ok(rd) = fs::read_dir(&d) else { continue };
        for e in rd.flatten() {
            let p = e.path();
            let Ok(md) = e.metadata() else { continue };
            if md.is_dir() {
                stack.push(p);
                continue;
            }
            if p.extension().is_none_or(|x| x != "jsonl") {
                continue;
            }
            let age = md
                .modified()
                .ok()
                .and_then(|m| now.duration_since(m).ok())
                .unwrap_or_default();
            if age < OPEN_TURN_FOR && log_busy(age, tail(&p, md.len()).as_deref()) {
                return true;
            }
        }
    }
    false
}

/// `busy_in` for Codex's own session logs.
pub fn busy() -> bool {
    busy_in(&codex_usage::sessions_dir(), SystemTime::now())
}

#[cfg(test)]
mod tests {
    use super::*;

    const STARTED: &str = r#"{"type":"event_msg","payload":{"type":"task_started"}}"#;
    const DONE: &str = r#"{"type":"event_msg","payload":{"type":"task_complete"}}"#;
    const ABORTED: &str = r#"{"type":"event_msg","payload":{"type":"turn_aborted"}}"#;

    #[test]
    fn last_turn_event_decides() {
        assert_eq!(turn_open(&format!("{STARTED}\n{DONE}\n")), Some(false));
        assert_eq!(turn_open(&format!("{DONE}\n{STARTED}\n")), Some(true));
        assert_eq!(turn_open(&format!("{STARTED}\n{ABORTED}\n")), Some(false));
        assert_eq!(turn_open(STARTED), Some(true));
        assert_eq!(turn_open(DONE), Some(false));
        assert_eq!(turn_open("{}"), None);
    }

    #[test]
    fn a_log_is_busy_while_written_or_with_a_recent_open_turn() {
        let s = Duration::from_secs;
        let done = format!("{STARTED}\n{DONE}\n");
        // just written: busy whatever it holds
        assert!(log_busy(s(5), Some(&done)));
        assert!(!log_busy(s(60), Some(&done)));
        assert!(log_busy(s(60), Some(STARTED)));
        // an open turn left for 10 minutes is dead
        assert!(!log_busy(s(600), Some(STARTED)));
        // no turn event in the tail: counted busy until it goes stale
        assert!(log_busy(s(60), Some("{}")));
        assert!(!log_busy(s(900), Some("{}")));
    }

    #[test]
    fn busy_in_reads_the_session_folders() {
        let dir = std::env::temp_dir().join(format!("swapbar-codex-busy-{}", std::process::id()));
        let day = dir.join("2026").join("12").join("17");
        fs::create_dir_all(&day).unwrap();
        let log = day.join("rollout-a.jsonl");
        fs::write(&log, format!("{STARTED}\n{DONE}\n")).unwrap();
        let later = |secs| SystemTime::now() + Duration::from_secs(secs);
        assert!(busy_in(&dir, later(0)));
        assert!(!busy_in(&dir, later(60)));
        fs::write(&log, format!("{STARTED}\n{DONE}\n{STARTED}\n")).unwrap();
        assert!(busy_in(&dir, later(60)));
        assert!(!busy_in(&dir, later(700)));
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn status_comes_from_the_last_json_line() {
        let out = "{\"stage\":\"pid_write\"}\n{\"status\":\"restarted\",\"pid\":1}\n";
        assert_eq!(parse_status(out).as_deref(), Some("restarted"));
        assert_eq!(parse_status("no json"), None);
    }
}
