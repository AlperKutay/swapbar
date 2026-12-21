//! Codex's background service (`codex app-server daemon`). Codex runs its sessions there,
//! and the service keeps the login it started with: codex-auth asks it to reload the
//! credentials (`account/reload`), but no Codex implements that so far. So after a switch
//! the service has to restart, which Swapbar does only while no Codex turn is running.

use crate::codex_usage;
use crate::lf;
use crate::setup::{self, Tool};
use std::fs;
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

/// A session log written this recently means Codex is at work.
const QUIET: Duration = Duration::from_secs(20);
/// A turn left open in a log untouched for this long is taken as dead (the service was
/// stopped mid-turn, or a quota error ended it without a closing event).
const OPEN_TURN_FOR: Duration = Duration::from_secs(10 * 60);
/// How long a continued conversation has to start its turn.
const CONTINUE_WITHIN: Duration = Duration::from_secs(15);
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

/// The last turn event in `text` and its line.
fn last_turn_event(text: &str) -> Option<serde_json::Value> {
    text.lines()
        .rev()
        .filter(|l| {
            ["task_started", "task_complete", "turn_aborted"]
                .iter()
                .any(|k| l.contains(&format!("\"type\":\"{k}\"")))
        })
        .find_map(|l| {
            let v: serde_json::Value = serde_json::from_str(l).ok()?;
            let kind = v["payload"]["type"].as_str()?;
            matches!(kind, "task_started" | "task_complete" | "turn_aborted")
                .then(|| v["payload"].clone())
        })
}

/// When the usage limit ended the last turn in `text`: that turn's id and its end (Unix
/// seconds). `None` when a newer turn started or the last one ended any other way.
pub fn limit_stop(text: &str) -> Option<(String, i64)> {
    let turn = last_turn_event(text)?;
    (turn["type"] == "task_complete" && turn["error"]["codex_error_info"] == "usage_limit_exceeded")
        .then(|| {
            Some((
                turn["turn_id"].as_str()?.to_string(),
                turn["completed_at"].as_i64()?,
            ))
        })?
}

/// The Codex clients a person types into: the terminal, the VS Code extension and the app.
/// Other programs (`codex exec`, Claude Code's Codex plugin) look after their own turns.
const PEOPLES_CLIENTS: [&str; 4] = ["codex-tui", "codex_cli_rs", "codex_vscode", "Codex Desktop"];

/// The conversation a log belongs to, from its first line: its id, or `None` for one no
/// person is in, a subagent's (its `source` is an object) included.
fn conversation(first_line: &str) -> Option<String> {
    let v: serde_json::Value = serde_json::from_str(first_line).ok()?;
    let meta = &v["payload"];
    let persons = meta["originator"]
        .as_str()
        .is_some_and(|o| PEOPLES_CLIENTS.contains(&o));
    if v["type"] != "session_meta" || !persons || !meta["source"].is_string() {
        return None;
    }
    meta["id"].as_str().map(str::to_string)
}

/// A conversation whose last turn the usage limit ended.
#[derive(Debug, Clone, PartialEq)]
pub struct Stopped {
    pub thread: String,
    pub turn: String,
    log: PathBuf,
}

/// The conversations under `dir` that the usage limit stopped at `since` (Unix seconds)
/// or later.
fn stopped_in(dir: &Path, since: i64) -> Vec<Stopped> {
    let mut out = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        let Ok(rd) = fs::read_dir(&d) else { continue };
        for e in rd.flatten() {
            let log = e.path();
            let Ok(md) = e.metadata() else { continue };
            if md.is_dir() {
                stack.push(log);
                continue;
            }
            let recent = md
                .modified()
                .ok()
                .and_then(|m| m.duration_since(SystemTime::UNIX_EPOCH).ok())
                .is_some_and(|m| m.as_secs() as i64 >= since);
            if !recent || log.extension().is_none_or(|x| x != "jsonl") {
                continue;
            }
            let Some((turn, at)) = tail(&log, md.len()).as_deref().and_then(limit_stop) else {
                continue;
            };
            let mut first = String::new();
            let read = fs::File::open(&log)
                .and_then(|f| BufReader::new(f).read_line(&mut first))
                .is_ok();
            if at >= since
                && read
                && let Some(thread) = conversation(&first)
            {
                out.push(Stopped { thread, turn, log });
            }
        }
    }
    out
}

/// `stopped_in` for Codex's own session logs.
pub fn stopped_since(since: i64) -> Vec<Stopped> {
    stopped_in(&codex_usage::sessions_dir(), since)
}

/// Send `message` to a stopped conversation through Codex's service (`codex queue
/// --resume`) and wait for its turn to start: the command also succeeds when it doesn't.
pub fn continue_conversation(stopped: &Stopped, message: &str) -> Result<(), String> {
    // someone typed meanwhile
    let len = fs::metadata(&stopped.log).map_or(0, |m| m.len());
    let current = tail(&stopped.log, len).as_deref().and_then(limit_stop);
    if current.is_none_or(|(turn, _)| turn != stopped.turn) {
        return Ok(());
    }
    codex(&[
        "queue",
        "--thread",
        &stopped.thread,
        "--message",
        message,
        "--resume",
    ])?;
    let started = Instant::now();
    while started.elapsed() < CONTINUE_WITHIN {
        let len = fs::metadata(&stopped.log).map_or(0, |m| m.len());
        let last = tail(&stopped.log, len).as_deref().and_then(last_turn_event);
        if last.is_some_and(|t| t["turn_id"] != stopped.turn.as_str()) {
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(500));
    }
    Err("the message is queued, but no turn started".into())
}

const LOG_FILE: &str = "codex-switch.log";
const LOG_MAX: usize = 200_000;

/// Add a line to `codex-switch.log` in Swapbar's data folder.
pub fn note(message: &str) {
    let path = crate::usage::data_dir().join(LOG_FILE);
    let mut text = crate::remote::trimmed(fs::read_to_string(&path).unwrap_or_default(), LOG_MAX);
    let now = chrono::Local::now().format("%Y-%m-%d %H:%M:%S");
    text.push_str(&format!("{now}  {message}\n"));
    let _ = fs::create_dir_all(crate::usage::data_dir());
    let _ = fs::write(path, text);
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
    // the limit ended the turn: nothing more comes until someone goes on
    if text.and_then(limit_stop).is_some() {
        return false;
    }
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

    const LIMIT: &str = r#"{"type":"event_msg","payload":{"type":"task_complete","turn_id":"t1","last_agent_message":null,"error":{"message":"You've hit your usage limit.","codex_error_info":"usage_limit_exceeded"},"started_at":900,"completed_at":1000}}"#;

    #[test]
    fn the_usage_limit_ends_a_turn_at_once() {
        assert_eq!(
            limit_stop(&format!("{STARTED}\n{LIMIT}\n{{\"type\":\"x\"}}\n")),
            Some(("t1".to_string(), 1000))
        );
        // someone went on, or the turn ended well
        assert_eq!(limit_stop(&format!("{LIMIT}\n{STARTED}\n")), None);
        assert_eq!(limit_stop(&format!("{LIMIT}\n{STARTED}\n{DONE}\n")), None);
        assert_eq!(limit_stop(""), None);
        // no 20 s of quiet to wait for
        assert!(!log_busy(Duration::from_secs(1), Some(LIMIT)));
        assert!(log_busy(
            Duration::from_secs(1),
            Some(&format!("{LIMIT}\n{STARTED}"))
        ));
    }

    #[test]
    fn stopped_in_finds_recent_conversations_only() {
        let dir = std::env::temp_dir().join(format!("swapbar-codex-stop-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let meta = |id: &str, source: &str, originator: &str| {
            format!(
                r#"{{"type":"session_meta","payload":{{"id":"{id}","source":{source},"originator":"{originator}"}}}}"#
            )
        };
        let write = |name: &str, meta: String, rest: &str| {
            fs::write(dir.join(name), format!("{meta}\n{STARTED}\n{rest}\n")).unwrap();
        };
        write("a.jsonl", meta("tui", r#""vscode""#, "codex-tui"), LIMIT);
        write("b.jsonl", meta("exec", r#""exec""#, "codex_exec"), LIMIT);
        write(
            "c.jsonl",
            meta("sub", r#"{"subagent":"x"}"#, "codex-tui"),
            LIMIT,
        );
        write(
            "e.jsonl",
            meta("plugin", r#""vscode""#, "Claude Code"),
            LIMIT,
        );
        write("d.jsonl", meta("done", r#""cli""#, "codex-tui"), DONE);
        let found = stopped_in(&dir, 1000);
        assert_eq!(found.len(), 1);
        assert_eq!(
            (found[0].thread.as_str(), found[0].turn.as_str()),
            ("tui", "t1")
        );
        assert!(stopped_in(&dir, 1001).is_empty());
        fs::remove_dir_all(&dir).unwrap();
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
