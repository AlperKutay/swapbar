//! Codex CLI session logs (`~/.codex/sessions/**/*.jsonl`) read into the same records the
//! Claude scanner produces, plus the newest quota (`rate_limits`) seen per Codex account.
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::io::{BufRead, BufReader, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use crate::attribution::Owner;
use crate::codex::Window;
use crate::usage::{
    LOOKBACK_DAYS, PendingSave, Rec, cache_file, data_dir, hash_key, older_cache_files, read_json,
    walk, write_json,
};

/// What a log said about an account's quota at time `t` (unix seconds).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RateSnapshot {
    pub t: i64,
    pub primary: Option<Window>,
    pub secondary: Option<Window>,
}

#[derive(Default)]
pub struct CodexScan {
    pub recs: Vec<Rec>,
    /// by account id; the newest `t` wins
    pub snapshots: HashMap<String, RateSnapshot>,
}

/// Per-file parse state, kept in the cache so a later pass can continue mid-file.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub(crate) struct FileState {
    account_id: String,
    cwd: String,
    session_id: String,
    model: String,
    last_total: u64,
}

pub fn codex_home() -> PathBuf {
    match std::env::var_os("CODEX_HOME") {
        Some(h) if !h.is_empty() => PathBuf::from(h),
        _ => crate::setup::home().join(".codex"),
    }
}

pub(crate) fn sessions_dir() -> PathBuf {
    codex_home().join("sessions")
}

/// Whether Codex has written any session logs on this machine.
pub fn logs_present() -> bool {
    has_jsonl(&sessions_dir())
}

/// Whether `dir` or a folder in it holds a `.jsonl` file; stops at the first.
fn has_jsonl(dir: &Path) -> bool {
    let Ok(rd) = fs::read_dir(dir) else {
        return false;
    };
    rd.flatten().any(|e| {
        let p = e.path();
        match e.file_type() {
            Ok(t) if t.is_dir() => has_jsonl(&p),
            Ok(_) => p.extension().is_some_and(|x| x == "jsonl"),
            Err(_) => false,
        }
    })
}

// ---- cache ----------------------------------------------------------------

const CACHE_VERSION: u32 = 2;
const CACHE_STEM: &str = "codex-usage-cache";

#[derive(Debug, Default, Serialize, Deserialize)]
struct CodexEntry {
    size: u64,
    mtime: i64,
    offset: u64,
    state: FileState,
    /// from `token_usage_record` lines
    #[serde(with = "crate::usage::packed")]
    recs: Vec<Rec>,
    /// from `token_count` lines; used only while `recs` is empty
    #[serde(with = "crate::usage::packed")]
    fallback: Vec<Rec>,
}

/// An entry as version 1 wrote it, with every record whole.
#[derive(Deserialize)]
struct OldEntry {
    #[serde(default)]
    state: FileState,
    #[serde(default)]
    recs: Vec<Rec>,
    #[serde(default)]
    fallback: Vec<Rec>,
}

#[derive(Deserialize)]
struct OldCache {
    files: BTreeMap<String, OldEntry>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct Cache {
    version: u32,
    files: BTreeMap<String, CodexEntry>,
    snapshots: HashMap<String, RateSnapshot>,
    #[serde(skip)]
    pending: PendingSave,
}

static CACHE: Mutex<Option<Cache>> = Mutex::new(None);

impl Cache {
    fn load_in(dir: &Path) -> Cache {
        match read_json::<Cache>(&cache_file(dir, CACHE_STEM, CACHE_VERSION)) {
            Some(c) if c.version == CACHE_VERSION => c,
            _ => Cache {
                version: CACHE_VERSION,
                files: vanished_history(dir),
                snapshots: HashMap::new(),
                pending: PendingSave::default(),
            },
        }
    }
    fn save_in(&self, dir: &Path) -> bool {
        write_json(&cache_file(dir, CACHE_STEM, CACHE_VERSION), self)
    }
}

/// The records of logs that are gone, from the caches older versions left (read only),
/// as in the Claude scanner.
fn vanished_history(dir: &Path) -> BTreeMap<String, CodexEntry> {
    let mut out = BTreeMap::new();
    for path in older_cache_files(dir, CACHE_STEM, CACHE_VERSION) {
        let files = read_json::<Cache>(&path).map(|c| c.files).or_else(|| {
            read_json::<OldCache>(&path).map(|c| {
                c.files
                    .into_iter()
                    .map(|(k, e)| {
                        let entry = CodexEntry {
                            state: e.state,
                            recs: e.recs,
                            fallback: e.fallback,
                            ..Default::default()
                        };
                        (k, entry)
                    })
                    .collect()
            })
        });
        for (k, e) in files.into_iter().flatten() {
            if !Path::new(&k).exists() {
                out.entry(k).or_insert(e);
            }
        }
    }
    out
}

/// Drops entries of files no longer seen, but keeps their records inside the lookback
/// window (`t >= min_ts`), the same rule as the Claude scanner.
fn retain_entries(files: &mut BTreeMap<String, CodexEntry>, seen: &HashSet<String>, min_ts: i64) {
    files.retain(|k, e| {
        if seen.contains(k) {
            return true;
        }
        e.recs.retain(|r| r.t >= min_ts);
        e.fallback.retain(|r| r.t >= min_ts);
        !e.recs.is_empty() || !e.fallback.is_empty()
    });
}

// ---- log line shape ---------------------------------------------------------

#[derive(Deserialize, Default)]
struct Usage {
    #[serde(default)]
    input_tokens: u64,
    #[serde(default)]
    cached_input_tokens: u64,
    #[serde(default)]
    cache_write_input_tokens: u64,
    #[serde(default)]
    output_tokens: u64,
    #[serde(default)]
    total_tokens: u64,
}

#[derive(Deserialize, Default)]
struct Info {
    total_token_usage: Option<Usage>,
    last_token_usage: Option<Usage>,
}

#[derive(Deserialize, Default)]
struct RateLimits {
    primary: Option<Window>,
    secondary: Option<Window>,
}

#[derive(Deserialize, Default)]
struct Payload {
    #[serde(rename = "type")]
    kind: Option<String>,
    creator_account_id: Option<String>,
    session_id: Option<String>,
    /// the session id in older logs' `session_meta`
    id: Option<String>,
    cwd: Option<String>,
    model: Option<String>,
    response_id: Option<String>,
    usage: Option<Usage>,
    info: Option<Info>,
    rate_limits: Option<RateLimits>,
}

#[derive(Deserialize)]
struct Line {
    timestamp: Option<String>,
    #[serde(rename = "type")]
    kind: String,
    #[serde(default)]
    payload: Payload,
}

/// OpenAI's input count includes cached input, so the uncached part is the rest.
fn rec_from(u: &Usage, k: u64, t: i64, m: &Arc<str>, p: &Arc<str>, sid: u64, owner: &Owner) -> Rec {
    Rec {
        k,
        t,
        m: m.clone(),
        i: u.input_tokens
            .saturating_sub(u.cached_input_tokens)
            .saturating_sub(u.cache_write_input_tokens),
        cr: u.cached_input_tokens,
        cc: u.cache_write_input_tokens,
        c1: 0,
        o: u.output_tokens,
        inc: false,
        p: p.clone(),
        sid,
        owner: owner.clone(),
    }
}

/// A file's two record lists become one: `token_usage_record` rows when the file has
/// any, else the `token_count` fallback.
fn pick_file_recs<V: AsRef<[Rec]>>(recs: V, fallback: V) -> V {
    if recs.as_ref().is_empty() {
        fallback
    } else {
        recs
    }
}

fn owner_of(st: &FileState) -> Owner {
    if st.account_id.is_empty() {
        Owner::Unknown
    } else {
        Owner::Codex(Arc::from(st.account_id.as_str()))
    }
}

/// Returns (records from `token_usage_record`, fallback records from `token_count`).
#[cfg(test)]
fn parse_lines<'a>(
    lines: impl Iterator<Item = &'a str>,
    min_ts: i64,
    st: &mut FileState,
) -> (Vec<Rec>, Vec<Rec>) {
    parse_lines_with_snapshots(lines, min_ts, st, &mut HashMap::new())
}

fn parse_lines_with_snapshots<'a>(
    lines: impl Iterator<Item = &'a str>,
    min_ts: i64,
    st: &mut FileState,
    snaps: &mut HashMap<String, RateSnapshot>,
) -> (Vec<Rec>, Vec<Rec>) {
    let mut recs = Vec::new();
    let mut fallback = Vec::new();
    let mut owner = owner_of(st);
    let mut project: Arc<str> = Arc::from(st.cwd.as_str());
    let mut model: Arc<str> = Arc::from(st.model.as_str());
    let mut sid = if st.session_id.is_empty() {
        0
    } else {
        hash_key(&st.session_id, "")
    };
    for line in lines {
        // cheap filter: most lines are tool output we have no use for
        if !(line.contains("\"session_meta\"")
            || line.contains("\"turn_context\"")
            || line.contains("\"token_usage_record\"")
            || line.contains("\"token_count\""))
        {
            continue;
        }
        let Ok(row) = serde_json::from_str::<Line>(line) else {
            continue;
        };
        let t = row
            .timestamp
            .as_deref()
            .and_then(|s| chrono::DateTime::parse_from_rfc3339(s).ok())
            .map(|d| d.timestamp())
            .unwrap_or(0);
        let pl = row.payload;
        match row.kind.as_str() {
            "session_meta" => {
                if let Some(a) = pl.creator_account_id {
                    st.account_id = a;
                    owner = owner_of(st);
                }
                if let Some(s) = pl.session_id.or(pl.id) {
                    sid = hash_key(&s, "");
                    st.session_id = s;
                }
                if let Some(c) = pl.cwd {
                    project = Arc::from(c.as_str());
                    st.cwd = c;
                }
            }
            "turn_context" => {
                if let Some(m) = pl.model {
                    model = Arc::from(m.as_str());
                    st.model = m;
                }
            }
            "token_usage_record" => {
                let (Some(u), Some(id)) = (pl.usage, pl.response_id) else {
                    continue;
                };
                if t < min_ts {
                    continue;
                }
                let m = pl
                    .model
                    .map(|m| Arc::from(m.as_str()))
                    .unwrap_or(model.clone());
                recs.push(rec_from(
                    &u,
                    hash_key(&id, ""),
                    t,
                    &m,
                    &project,
                    sid,
                    &owner,
                ));
            }
            "event_msg" if pl.kind.as_deref() == Some("token_count") => {
                let usable = pl
                    .rate_limits
                    .filter(|rl| rl.primary.is_some() || rl.secondary.is_some());
                if let Some(rl) = usable.filter(|_| !st.account_id.is_empty())
                    && snaps.get(&st.account_id).is_none_or(|s| s.t <= t)
                {
                    snaps.insert(
                        st.account_id.clone(),
                        RateSnapshot {
                            t,
                            primary: rl.primary,
                            secondary: rl.secondary,
                        },
                    );
                }
                let Some(info) = pl.info else { continue };
                let (Some(total), Some(last)) = (info.total_token_usage, info.last_token_usage)
                else {
                    continue;
                };
                if total.total_tokens == st.last_total {
                    continue;
                }
                st.last_total = total.total_tokens;
                if t < min_ts {
                    continue;
                }
                let k = hash_key(&st.session_id, &total.total_tokens.to_string());
                fallback.push(rec_from(&last, k, t, &model, &project, sid, &owner));
            }
            _ => {}
        }
    }
    (recs, fallback)
}

/// Reads complete lines from `from_offset`; returns what the lines held and the new offset.
fn scan_file(
    path: &Path,
    from_offset: u64,
    min_ts: i64,
    st: &mut FileState,
    snaps: &mut HashMap<String, RateSnapshot>,
) -> std::io::Result<(Vec<Rec>, Vec<Rec>, u64)> {
    let mut f = fs::File::open(path)?;
    f.seek(SeekFrom::Start(from_offset))?;
    let mut reader = BufReader::with_capacity(1 << 20, f);
    let mut lines: Vec<String> = Vec::new();
    let mut buf = Vec::new();
    let mut consumed = from_offset;
    loop {
        buf.clear();
        let n = reader.read_until(b'\n', &mut buf)?;
        if n == 0 || buf.last() != Some(&b'\n') {
            // end, or a partial trailing line still being written: leave it for next pass
            break;
        }
        consumed += n as u64;
        let line = String::from_utf8_lossy(&buf);
        // keep only lines parse_lines can use, so a big log does not sit in memory
        if line.contains("\"session_meta\"")
            || line.contains("\"turn_context\"")
            || line.contains("\"token_usage_record\"")
            || line.contains("\"token_count\"")
        {
            lines.push(line.into_owned());
        }
    }
    let (recs, fallback) =
        parse_lines_with_snapshots(lines.iter().map(String::as_str), min_ts, st, snaps);
    Ok((recs, fallback, consumed))
}

fn mtime_of(md: &fs::Metadata) -> i64 {
    md.modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// Writes the changes the cache on disk does not have yet; for when Swapbar quits,
/// as in the Claude scanner.
pub fn flush_cache() {
    let Ok(mut guard) = CACHE.try_lock() else {
        return;
    };
    if let Some(cache) = guard.as_mut() {
        let mut pending = std::mem::take(&mut cache.pending);
        pending.save_now(Instant::now(), || cache.save_in(&data_dir()));
        cache.pending = pending;
    }
}

/// All deduplicated Codex records within the lookback window, and the newest quota seen
/// per account, refreshed from disk.
pub fn collect() -> CodexScan {
    let min_ts = chrono::Utc::now().timestamp() - LOOKBACK_DAYS * 86400;
    let dir = data_dir();
    let mut guard = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    let cache = guard.get_or_insert_with(|| Cache::load_in(&dir));

    let mut files = Vec::new();
    walk(&sessions_dir(), &mut files, min_ts - 36 * 3600);
    files.sort();

    let mut seen: HashSet<String> = HashSet::new();
    let mut changed = false;
    for path in &files {
        let key = path.to_string_lossy().to_string();
        seen.insert(key.clone());
        let Ok(md) = fs::metadata(path) else { continue };
        let (size, mtime) = (md.len(), mtime_of(&md));
        let entry = cache.files.entry(key).or_default();
        if entry.size == size && entry.mtime == mtime {
            continue;
        }
        if size < entry.offset || entry.offset == 0 {
            *entry = CodexEntry::default();
        }
        let mut st = entry.state.clone();
        let mut snaps = HashMap::new();
        if let Ok((recs, fallback, consumed)) =
            scan_file(path, entry.offset, min_ts, &mut st, &mut snaps)
        {
            entry.recs.extend(recs);
            entry.fallback.extend(fallback);
            entry.state = st;
            entry.offset = consumed;
            entry.size = size;
            entry.mtime = mtime;
            for (id, s) in snaps {
                if cache.snapshots.get(&id).is_none_or(|o| o.t <= s.t) {
                    cache.snapshots.insert(id, s);
                }
            }
            changed = true;
        }
    }
    let before = cache.files.len();
    retain_entries(&mut cache.files, &seen, min_ts);
    if changed || cache.files.len() != before {
        cache.pending.changed();
    }
    let mut pending = std::mem::take(&mut cache.pending);
    pending.save_if_due(Instant::now(), || cache.save_in(&dir));
    cache.pending = pending;

    // Cross-file dedup (a resumed session can repeat earlier rows): first file wins.
    let mut out: Vec<Rec> = Vec::new();
    let mut keys: HashSet<u64> = HashSet::new();
    for entry in cache.files.values() {
        let owner = owner_of(&entry.state);
        for r in pick_file_recs(&entry.recs, &entry.fallback) {
            if r.t >= min_ts && keys.insert(r.k) {
                out.push(Rec {
                    owner: owner.clone(),
                    ..r.clone()
                });
            }
        }
    }
    CodexScan {
        recs: out,
        snapshots: cache.snapshots.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const META: &str = r#"{"timestamp":"2026-12-14T12:52:53.035Z","type":"session_meta","payload":{"creator_account_id":"acc-1","session_id":"s1","cwd":"C:\\work\\swapbar"}}"#;
    const CTX: &str = r#"{"timestamp":"2026-12-14T12:52:53.085Z","type":"turn_context","payload":{"model":"gpt-6.3-astra"}}"#;
    const REC: &str = r#"{"timestamp":"2026-12-14T12:52:57.916Z","type":"token_usage_record","payload":{"response_id":"resp_1","model":"gpt-6.3-astra","usage":{"input_tokens":12032,"cached_input_tokens":9600,"cache_write_input_tokens":0,"output_tokens":118,"reasoning_output_tokens":0,"total_tokens":12150}}}"#;
    const CNT: &str = r#"{"timestamp":"2026-12-14T12:52:58.505Z","type":"event_msg","payload":{"type":"token_count","info":{"total_token_usage":{"input_tokens":12032,"cached_input_tokens":9600,"cache_write_input_tokens":0,"output_tokens":118,"total_tokens":12150},"last_token_usage":{"input_tokens":12032,"cached_input_tokens":9600,"cache_write_input_tokens":0,"output_tokens":118,"total_tokens":12150}},"rate_limits":{"primary":{"used_percent":16.0,"window_minutes":300,"resets_at":1797270437},"secondary":{"used_percent":26.0,"window_minutes":10080,"resets_at":1797800000}}}}"#;

    fn rec_stub() -> Rec {
        Rec {
            k: 0,
            t: 0,
            m: Arc::from(""),
            i: 0,
            cr: 0,
            cc: 0,
            c1: 0,
            o: 0,
            inc: false,
            p: Arc::from(""),
            sid: 0,
            owner: Owner::Unknown,
        }
    }

    #[test]
    fn token_usage_record_becomes_a_rec() {
        let mut st = FileState::default();
        let (recs, _) = parse_lines([META, CTX, REC].into_iter(), 0, &mut st);
        let r = &recs[0];
        assert_eq!((r.i, r.cr, r.cc, r.o), (2432, 9600, 0, 118));
        assert_eq!(&*r.m, "gpt-6.3-astra");
        assert_eq!(&*r.p, "C:\\work\\swapbar");
        assert_eq!(r.owner, Owner::Codex("acc-1".into()));
    }
    #[test]
    fn old_format_uses_token_count_once_per_total() {
        let mut st = FileState::default();
        let (recs, fb) = parse_lines([META, CTX, CNT, CNT].into_iter(), 0, &mut st);
        assert!(recs.is_empty());
        assert_eq!(fb.len(), 1);
        assert_eq!(fb[0].o, 118);
    }
    #[test]
    fn new_format_file_ignores_token_count_fallback() {
        assert_eq!(
            pick_file_recs(vec![rec_stub()], vec![rec_stub(), rec_stub()]).len(),
            1
        );
        assert_eq!(pick_file_recs(vec![], vec![rec_stub()]).len(), 1);
    }
    #[test]
    fn rate_limits_become_a_snapshot() {
        let mut st = FileState::default();
        let mut snaps = HashMap::new();
        parse_lines_with_snapshots([META, CNT].into_iter(), 0, &mut st, &mut snaps);
        let s = &snaps["acc-1"];
        assert_eq!(s.primary.as_ref().unwrap().used_percent, 16.0);
    }
    #[test]
    fn old_session_meta_gives_the_session_as_id() {
        let meta = r#"{"timestamp":"2026-09-01T10:00:00Z","type":"session_meta","payload":{"id":"s-old","timestamp":"2026-09-01T10:00:00Z","cwd":"/x","originator":"codex_cli_rs","cli_version":"0.30.0"}}"#;
        let mut st = FileState::default();
        let (recs, _) = parse_lines([meta, CTX, REC].into_iter(), 0, &mut st);
        assert_eq!(st.session_id, "s-old");
        assert_eq!(recs[0].sid, hash_key("s-old", ""));
        // a newer log's session_id wins over an id beside it
        let both = r#"{"timestamp":"2026-12-14T12:52:53Z","type":"session_meta","payload":{"id":"x","session_id":"s-new"}}"#;
        let mut st = FileState::default();
        parse_lines([both].into_iter(), 0, &mut st);
        assert_eq!(st.session_id, "s-new");
    }

    #[test]
    fn logs_present_finds_a_log_in_a_subfolder() {
        let dir = std::env::temp_dir().join(format!("swapbar-codex-logs-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("2026").join("12")).unwrap();
        fs::write(dir.join("2026").join("notes.txt"), "").unwrap();
        assert!(!has_jsonl(&dir));
        fs::write(dir.join("2026").join("12").join("r.jsonl"), "").unwrap();
        assert!(has_jsonl(&dir));
        assert!(!has_jsonl(&dir.join("missing")));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn session_without_account_id_is_unknown() {
        let meta = r#"{"timestamp":"2026-12-14T12:52:53Z","type":"session_meta","payload":{"session_id":"s2","cwd":"/x"}}"#;
        let mut st = FileState::default();
        let (recs, _) = parse_lines([meta, CTX, REC].into_iter(), 0, &mut st);
        assert_eq!(recs[0].owner, Owner::Unknown);
    }

    #[test]
    fn vanished_file_keeps_records_until_lookback() {
        let mut files = BTreeMap::new();
        let e = CodexEntry {
            recs: vec![
                Rec {
                    t: 10,
                    ..rec_stub()
                },
                Rec {
                    t: 100,
                    ..rec_stub()
                },
            ],
            ..Default::default()
        };
        files.insert("gone".to_string(), e);
        files.insert("old".to_string(), CodexEntry::default());
        retain_entries(&mut files, &HashSet::new(), 50);
        assert_eq!(files["gone"].recs.len(), 1);
        assert!(!files.contains_key("old"));
    }
    #[test]
    fn a_new_version_keeps_vanished_logs_from_the_old_cache() {
        let dir = std::env::temp_dir().join(format!("swapbar-codex-cache-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let gone = dir.join("gone.jsonl").to_string_lossy().to_string();
        let rec = r#"{"k":1,"t":5,"m":"gpt","i":1,"cr":0,"cc":0,"c1":0,"o":1,"inc":false,"p":"/w/x","sid":3}"#;
        let old = format!(
            r#"{{"version":1,"files":{{{gone:?}:{{"size":1,"mtime":1,"offset":1,"state":{{"account_id":"acc-1","cwd":"/w/x","session_id":"s","model":"gpt","last_total":0}},"recs":[{rec}],"fallback":[]}}}},"snapshots":{{}}}}"#
        );
        fs::write(dir.join("codex-usage-cache.json"), &old).unwrap();
        let c = Cache::load_in(&dir);
        let e = &c.files[&gone];
        assert_eq!((&*e.recs[0].p, e.recs[0].sid), ("/w/x", 3));
        assert_eq!(e.state.account_id, "acc-1");
        c.save_in(&dir);
        assert!(dir.join("codex-usage-cache-v2.json").is_file());
        assert_eq!(
            fs::read_to_string(dir.join("codex-usage-cache.json")).unwrap(),
            old
        );
        let back = Cache::load_in(&dir);
        assert_eq!(&*back.files[&gone].recs[0].p, "/w/x");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_later_pass_continues_with_the_saved_state() {
        let mut st = FileState::default();
        parse_lines([META, CTX].into_iter(), 0, &mut st);
        let (recs, _) = parse_lines([REC].into_iter(), 0, &mut st);
        assert_eq!(recs[0].owner, Owner::Codex("acc-1".into()));
        assert_eq!(&*recs[0].m, "gpt-6.3-astra");
    }

    #[test]
    fn mixed_file_counts_a_response_once() {
        let mut st = FileState::default();
        let (recs, fb) = parse_lines([META, CTX, CNT, REC].into_iter(), 0, &mut st);
        assert_eq!(fb.len(), 1);
        let picked = pick_file_recs(recs, fb);
        assert_eq!(picked.len(), 1);
        assert_eq!(picked[0].k, hash_key("resp_1", ""));
        assert_eq!((picked[0].i, picked[0].cr, picked[0].o), (2432, 9600, 118));
    }

    #[test]
    fn scan_file_leaves_a_partial_line_for_the_next_pass() {
        use std::io::Write;
        let dir = std::env::temp_dir().join(format!("swapbar-codex-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("s.jsonl");
        let head = format!("{META}\n{CTX}\n");
        let mut f = fs::File::create(&path).unwrap();
        write!(f, "{head}{REC}").unwrap(); // last line has no newline yet
        drop(f);

        let mut st = FileState::default();
        let mut snaps = HashMap::new();
        let (recs, _, off) = scan_file(&path, 0, 0, &mut st, &mut snaps).unwrap();
        assert!(recs.is_empty());
        assert_eq!(off, head.len() as u64);

        let mut f = fs::OpenOptions::new().append(true).open(&path).unwrap();
        writeln!(f).unwrap();
        drop(f);
        let (recs, _, off2) = scan_file(&path, off, 0, &mut st, &mut snaps).unwrap();
        assert_eq!(recs.len(), 1);
        assert_eq!(recs[0].owner, Owner::Codex("acc-1".into()));
        assert_eq!(&*recs[0].m, "gpt-6.3-astra");
        assert_eq!(off2, fs::metadata(&path).unwrap().len());
        let _ = fs::remove_dir_all(&dir);
    }
}
