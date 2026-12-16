//! A small log of 5h-window readings per account, so the UI can say how often a window
//! ran out. Appended to `quota-history.jsonl` in the data dir, only when a reading changes.

use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::io::Write;
use std::path::{Path, PathBuf};

const KEEP_SECS: i64 = 90 * 24 * 3600;
/// A window counts as run out from this percentage up.
const RAN_OUT_AT: f64 = 99.5;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub enum Product {
    #[default]
    Claude,
    Codex,
}

/// One reading of an account's 5h window. Claude: key = email; Codex: key = `account_key`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Sample {
    pub product: Product,
    pub account: String,
    pub used: f64,
    pub resets_at: i64,
    pub t: i64,
}

fn history_path_in(dir: &Path) -> PathBuf {
    dir.join("quota-history.jsonl")
}

fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

fn load_in(dir: &Path) -> Vec<Sample> {
    let Ok(text) = std::fs::read_to_string(history_path_in(dir)) else {
        return Vec::new();
    };
    text.lines()
        .filter_map(|l| serde_json::from_str(l).ok())
        .collect()
}

pub fn load() -> Vec<Sample> {
    load_in(&crate::usage::data_dir())
}

/// When the history file last changed, so a reader can skip re-reading it.
pub fn modified() -> Option<std::time::SystemTime> {
    std::fs::metadata(history_path_in(&crate::usage::data_dir()))
        .and_then(|m| m.modified())
        .ok()
}

/// Two refresh tasks record at once; the read-decide-write must not interleave.
static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

pub fn record(new: &[Sample]) {
    let _guard = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    record_in(&crate::usage::data_dir(), new, now());
}

fn record_in(dir: &Path, new: &[Sample], now: i64) {
    let old = load_in(dir);
    let mut last: HashMap<(Product, &str), &Sample> = HashMap::new();
    for s in &old {
        let e = last.entry((s.product, s.account.as_str())).or_insert(s);
        if s.t >= e.t {
            *e = s;
        }
    }
    let mut add: Vec<&Sample> = Vec::new();
    for s in new {
        let key = (s.product, s.account.as_str());
        if last
            .get(&key)
            .is_some_and(|p| p.used == s.used && p.resets_at == s.resets_at)
        {
            continue;
        }
        last.insert(key, s);
        add.push(s);
    }
    if add.is_empty() {
        return;
    }
    if let Err(e) = write_out(dir, &old, &add, now) {
        crate::debug_log(format_args!("quota history not saved: {e}"));
    }
}

fn write_out(dir: &Path, old: &[Sample], add: &[&Sample], now: i64) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    let path = history_path_in(dir);
    let lines = |v: &mut dyn Iterator<Item = &Sample>| -> String {
        v.filter_map(|s| serde_json::to_string(s).ok())
            .map(|l| l + "\n")
            .collect()
    };
    if old.iter().any(|s| s.t < now - KEEP_SECS) {
        // Rewrite without the old samples, atomically: a crash keeps the old file.
        let mut text = lines(&mut old.iter().filter(|s| s.t >= now - KEEP_SECS));
        text += &lines(&mut add.iter().copied());
        let tmp = path.with_extension("jsonl.tmp");
        std::fs::write(&tmp, text)?;
        std::fs::rename(tmp, path)
    } else {
        // A cut-off earlier write leaves no newline; start on a fresh line.
        let broken = std::fs::read(&path).is_ok_and(|b| b.last().is_some_and(|c| *c != b'\n'));
        let mut text = if broken {
            "\n".to_string()
        } else {
            String::new()
        };
        text += &lines(&mut add.iter().copied());
        let mut f = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)?;
        f.write_all(text.as_bytes())
    }
}

/// How many 5h windows ran out (reached 99.5 %) since `since`, per account; each window
/// counts once however many readings show it full. Accounts with none are left out.
pub fn ran_out_counts(samples: &[Sample], since: i64) -> HashMap<(Product, String), u32> {
    let mut seen: HashSet<(Product, &str, i64)> = HashSet::new();
    let mut counts = HashMap::new();
    for s in samples
        .iter()
        .filter(|s| s.t >= since && s.used >= RAN_OUT_AT)
    {
        if seen.insert((s.product, s.account.as_str(), s.resets_at)) {
            *counts.entry((s.product, s.account.clone())).or_insert(0u32) += 1;
        }
    }
    counts
}

/// When the history starts: the oldest reading.
pub fn started_at(samples: &[Sample]) -> Option<i64> {
    samples.iter().map(|s| s.t).min()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(used: f64, resets_at: i64, t: i64) -> Sample {
        Sample {
            product: Product::Codex,
            account: "k".into(),
            used,
            resets_at,
            t,
        }
    }

    fn temp_dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("swapbar-qh-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    #[test]
    fn ran_out_counts_once_per_window() {
        let samples = vec![
            s(99.6, 10, 1),
            s(100.0, 10, 2),
            s(50.0, 20, 3),
            s(99.5, 20, 4),
            s(98.0, 30, 5),
        ];
        assert_eq!(
            ran_out_counts(&samples, 0)[&(Product::Codex, "k".into())],
            2
        );
        assert!(ran_out_counts(&samples, 5).is_empty());
        assert_eq!(started_at(&samples), Some(1));
        assert_eq!(started_at(&[]), None);
    }

    #[test]
    fn record_skips_unchanged_samples() {
        let dir = temp_dir("skip");
        record_in(&dir, &[s(10.0, 5, 1), s(10.0, 5, 2)], 100);
        record_in(&dir, &[s(10.0, 5, 3)], 100);
        assert_eq!(load_in(&dir).len(), 1);
        record_in(&dir, &[s(11.0, 5, 4)], 100);
        record_in(&dir, &[s(11.0, 6, 5)], 100);
        assert_eq!(load_in(&dir).len(), 3);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn record_recovers_from_a_cut_off_line() {
        let dir = temp_dir("cut");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            history_path_in(&dir),
            "{\"product\":\"Codex\",\"account\":\"k\",\"used\":1.0,\"res",
        )
        .unwrap();
        record_in(&dir, &[s(10.0, 5, 1)], 100);
        assert_eq!(load_in(&dir), vec![s(10.0, 5, 1)]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn record_prunes_old_samples_on_rewrite() {
        let dir = temp_dir("prune");
        record_in(&dir, &[s(10.0, 5, 1)], 100);
        let now = 100 + KEEP_SECS;
        record_in(&dir, &[s(20.0, 6, now)], now);
        let got = load_in(&dir);
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].t, now);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
