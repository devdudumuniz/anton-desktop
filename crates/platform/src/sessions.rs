//! Explicitly enabled local session metadata. Never reads authentication stores or conversation DBs.
//! Codex uses its public thread URI. Other providers only focus an existing app window: their
//! documented desktop routes do not select a local Code/Antigravity conversation by UUID.
use smooth_core::sessions::{self, Catalog, Provider, Session, Status};
use std::collections::{HashMap, HashSet};
use std::fs::{self, File, Metadata};
use std::io::{Read, Seek, SeekFrom};
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

const MAX_SESSIONS: usize = 64;
const MAX_ROLLOUTS: usize = 32;
const MAX_ENTRIES: usize = 256;
const HEAD: usize = 64 * 1024;
const TAIL: usize = 96 * 1024;
const COLD_STEP: usize = 5 * 512 * 1024;
const COLD_LIMIT: u64 = 16 * 1024 * 1024;
const SCAN_BYTES: usize = 8 * 1024 * 1024;
const RECENT_SECONDS: i64 = 120;

#[derive(Clone, Default)]
struct Cached {
    length: u64,
    modified: i64,
    project: String,
    event: Option<(i64, Status)>,
    turn: Option<String>,
    loaded: bool,
    search: Option<BoundarySearch>,
}

/// A cursor and a correlation key, never the contents of a conversation.
/// Several polls can cross a large context compaction without reading the
/// whole file, repeating the same suffix, or exhausting the per-poll budget.
#[derive(Clone)]
struct BoundarySearch {
    end: u64,
    floor: u64,
    progress: Option<(i64, String)>,
}
impl BoundarySearch {
    fn remember(&mut self, time: i64, id: Option<String>) {
        if let Some(id) = id.filter(|_| self.progress.as_ref().is_none_or(|(t, _)| time > *t)) {
            self.progress = Some((time, id));
        }
    }
    fn step(&mut self, path: &Path, budget: &mut usize) -> Option<(i64, Status, Option<String>)> {
        if self.end <= self.floor || *budget < 2 * sessions::MAX_LINE_BYTES { return None; }
        let count = (self.end - self.floor).min(COLD_STEP.min(*budget) as u64) as usize;
        let start = self.end - count as u64;
        let mut file = File::open(path).ok()?;
        file.seek(SeekFrom::Start(start)).ok()?;
        let mut bytes = vec![0; count];
        *budget -= count;
        file.read_exact(&mut bytes).ok()?;
        // Carry the first partial line over to the next window. A line already
        // larger than the parser limit can be skipped, even across many steps.
        let first = if start == 0 { 0 } else {
            bytes.iter().position(|&b| b == b'\n').map_or(count, |i| i + 1)
        };
        self.end = if first > sessions::MAX_LINE_BYTES || start == self.floor { start } else { start + first as u64 };
        let last = bytes.iter().rposition(|&b| b == b'\n')?;
        if first >= last { return None; }
        for line in bytes[first..last].rsplit(|&b| b == b'\n') {
            if line.len() > sessions::MAX_LINE_BYTES { continue; }
            let Some((event, turn)) = std::str::from_utf8(line).ok().and_then(sessions::event_with_turn) else { continue };
            if event.status == Status::Recent {
                self.remember(event.time, turn);
                continue;
            }
            let mut time = event.time;
            if event.status.open_turn() {
                if let Some((at, id)) = &self.progress {
                    if turn.as_ref().is_some_and(|t| t != id) { return Some((*at, Status::Recent, None)); }
                    if event.status.running() && turn.is_some() { time = time.max(*at); }
                }
            }
            return Some((time, event.status, turn));
        }
        None
    }
}

impl Cached {
    fn observe(&mut self, text: &str) {
        for (event, turn) in text.lines().filter_map(sessions::event_with_turn) {
            if self.event.is_some_and(|(time, _)| time > event.time) {
                continue;
            }
            if event.status == Status::Recent {
                if let Some(search) = &mut self.search { search.remember(event.time, turn.clone()); }
                if let Some((_, active)) = self.event.filter(|(_, status)| status.open_turn()) {
                    // A progress item can extend a confirmed turn. A timestamp, a token
                    // counter, or the presence of a process can never start one.
                    if turn.is_none() { continue; }
                    if turn == self.turn {
                        if active.running() { self.event = Some((event.time, active)); }
                        continue;
                    }
                    if self.turn.is_none() { continue; }
                    // An item for a different turn invalidates the old running state.
                }
                self.turn = None;
            } else {
                self.turn = turn;
                self.search = None;
            }
            self.event = Some((event.time, event.status));
        }
    }
}
static CACHE: OnceLock<Mutex<HashMap<PathBuf, Cached>>> = OnceLock::new();

fn seconds(time: SystemTime) -> i64 {
    time.duration_since(UNIX_EPOCH).map(|v| v.as_secs().min(i64::MAX as u64) as i64).unwrap_or(0)
}
fn regular(path: &Path, directory: bool) -> Option<Metadata> {
    let m = fs::symlink_metadata(path).ok()?;
    // Junctions and other reparse points are excluded as well as ordinary symbolic links.
    if m.file_attributes() & 0x400 != 0 || m.file_type().is_symlink() || m.is_dir() != directory {
        return None;
    }
    if !directory && !m.is_file() {
        return None;
    }
    Some(m)
}
fn children(path: &Path) -> Vec<PathBuf> {
    if regular(path, true).is_none() {
        return Vec::new();
    }
    fs::read_dir(path).into_iter().flatten().take(MAX_ENTRIES).filter_map(|e| e.ok().map(|e| e.path())).collect()
}
fn read_part(path: &Path, tail: bool, cap: usize, budget: &mut usize) -> Option<String> {
    let m = regular(path, false)?;
    let count = (m.len().min(cap as u64) as usize).min(*budget);
    if count == 0 {
        return None;
    }
    let mut f = File::open(path).ok()?;
    let start = if tail { m.len().saturating_sub(count as u64) } else { 0 };
    f.seek(SeekFrom::Start(start)).ok()?;
    let mut bytes = Vec::with_capacity(count);
    f.take(count as u64).read_to_end(&mut bytes).ok()?;
    *budget = budget.saturating_sub(bytes.len());
    let text = String::from_utf8_lossy(&bytes);
    // Ignore incomplete records at either boundary; no partial JSON guessing.
    let start = if start > 0 { text.find('\n')? + 1 } else { 0 };
    let end = if text.ends_with('\n') { text.len() } else { text.rfind('\n')? };
    (end >= start).then(|| text[start..end].to_owned())
}
fn freshness(time: i64, now: i64) -> bool {
    time > 0 && now.saturating_sub(time) <= RECENT_SECONDS && time <= now.saturating_add(30)
}
fn state(event: Option<(i64, Status)>, modified: i64, now: i64) -> Status {
    match event {
        Some((time, _)) if time <= 0 || time > now.saturating_add(30) => Status::Unknown,
        Some((time, status)) if status.open_turn() && !freshness(time, now) => {
            if modified > time && freshness(modified, now) { Status::Recent } else { Status::Unknown }
        }
        Some((time, Status::Recent)) if !freshness(time, now) => Status::Unknown,
        Some((_, status)) => status,
        None if freshness(modified, now) => Status::Recent,
        None => Status::Unknown,
    }
}
fn details(path: &Path, cache: &mut HashMap<PathBuf, Cached>, budget: &mut usize, loaded: bool, now: i64) -> Option<Cached> {
    let m = regular(path, false)?;
    let modified = seconds(m.modified().ok()?);
    let unchanged = cache.get(path).filter(|old| old.length == m.len() && old.modified == modified && old.loaded == loaded);
    if let Some(old) = unchanged.filter(|old| old.search.as_ref().is_none_or(|s| s.end <= s.floor)) {
        return Some(old.clone());
    }
    let mut value = Cached { length: m.len(), modified, loaded, ..Default::default() };
    if let Some(old) = cache.get(path) {
        value.project.clone_from(&old.project);
    }
    if value.project.is_empty() {
        if let Some(head) = read_part(path, false, HEAD, budget) {
            value.project = head.lines().take(12).find_map(sessions::metadata_line).and_then(|m| m.project).unwrap_or_default();
        }
    }
    // Reuse an earlier boundary only for a contiguous append. A gap might have
    // contained the matching task_complete, even if a writer still holds the file.
    let previous = cache.get(path).filter(|old| old.loaded == loaded && m.len() > old.length
        && m.len() - old.length < TAIL as u64 && old.modified <= modified);
    if let Some(old) = previous.or(unchanged) {
        value.event = old.event;
        value.turn.clone_from(&old.turn);
        value.search.clone_from(&old.search);
    }
    if unchanged.is_none() {
        // If a complete suffix won't fit, don't advance the cached length and
        // accidentally skip a close event on the next pass.
        if *budget < TAIL.min(m.len() as usize) {
            value.event = None;
            return Some(value);
        }
        if let Some(tail) = read_part(path, true, TAIL, budget) {
            value.observe(&tail);
        }
    }
    if loaded && freshness(modified, now) && m.len() > TAIL as u64
        && value.event.is_none_or(|(_, status)| status == Status::Recent) {
        let search = value.search.get_or_insert_with(|| BoundarySearch {
            end: m.len(), floor: m.len().saturating_sub(COLD_LIMIT), progress: None,
        });
        if let Some((time, status, turn)) = search.step(path, budget) {
            value.event = Some((time, status));
            value.turn = turn;
            value.search = None;
        }
    } else {
        value.search = None;
    }
    cache.insert(path.to_owned(), value.clone());
    Some(value)
}
fn short_title(provider: Provider, id: &str) -> String {
    format!("{} · {}", provider.name(), &id[..8])
}
fn newest(paths: &mut Vec<PathBuf>, limit: usize) {
    paths.retain(|p| regular(p, false).is_some());
    paths.sort_by_key(|p| std::cmp::Reverse(fs::symlink_metadata(p).ok().and_then(|m| m.modified().ok())));
    paths.truncate(limit);
}
// UTC calendar conversion avoids a new date/time dependency.
fn date_path(days: i64) -> String {
    let z = days + 719468;
    let era = if z >= 0 { z } else { z - 146096 } / 146097;
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let mut year = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = mp + if mp < 10 { 3 } else { -9 };
    year += i64::from(month <= 2);
    format!("{year:04}/{month:02}/{day:02}")
}
fn checked_nested(root: &Path, relative: &str) -> Option<PathBuf> {
    regular(root, true)?;
    let mut path = root.to_owned();
    for part in relative.split('/') {
        path.push(part);
        regular(&path, true)?;
    }
    Some(path)
}
fn filename_id(path: &Path) -> Option<String> {
    let stem = path.file_stem()?.to_str()?;
    if stem.len() != 36 && !stem.starts_with("rollout-") { return None }
    let id = stem.get(stem.len().checked_sub(36)?..)?;
    sessions::uuid(id).then(|| id.to_ascii_lowercase())
}
/// A held writer/presence lock means loaded, not working. Never takes a lock or writes a byte.
fn held(path: &Path) -> bool {
    if regular(path, false).is_none() {
        return false;
    }
    File::open(path).and_then(|mut f| f.read(&mut [0u8; 1])).is_err_and(|e| e.raw_os_error() == Some(33))
}

fn codex(profile: &Path, now: i64, cache: &mut HashMap<PathBuf, Cached>, budget: &mut usize) -> Vec<Session> {
    let root = profile.join(".codex");
    if regular(&root, true).is_none() {
        return Vec::new();
    }
    let mut out: HashMap<String, Session> = HashMap::new();
    if let Some(index) = read_part(&root.join("session_index.jsonl"), true, 2 * 1024 * 1024, budget) {
        for (id, title, updated_at) in index.lines().rev().filter_map(sessions::codex_index_line).take(128) {
            out.entry(id.clone()).or_insert_with(|| Session {
                provider: Provider::Codex, title, project: String::new(), status: if freshness(updated_at, now) { Status::Recent } else { Status::Unknown }, updated_at, id, exact_open: true,
            });
        }
    }
    let mut paths = Vec::new();
    for ago in 0..3 {
        if let Some(dir) = checked_nested(&root, &format!("sessions/{}", date_path(now / 86400 - ago))) {
            paths.extend(children(&dir).into_iter().filter(|p| p.extension().is_some_and(|e| e == "jsonl")));
        }
    }
    newest(&mut paths, MAX_ROLLOUTS);
    let locks = root.join("thread-writer-locks");
    let has_locks = regular(&locks, true).is_some();
    for path in paths {
        let Some(id) = filename_id(&path) else { continue };
        let loaded = has_locks && held(&locks.join(format!("{id}.lock")));
        let Some(data) = details(&path, cache, budget, loaded, now) else { continue };
        let status = state(data.event, data.modified, now);
        let row = out.entry(id.clone()).or_insert_with(|| Session {
            provider: Provider::Codex, title: short_title(Provider::Codex, &id), project: String::new(), status: Status::Unknown, updated_at: data.modified, id, exact_open: true,
        });
        row.project = data.project;
        row.updated_at = row.updated_at.max(data.modified);
        row.status = if !loaded && status.open_turn() { Status::Unknown } else { status };
    }
    let mut rows: Vec<_> = out.into_values().collect();
    rows.sort_by(|a, b| b.updated_at.cmp(&a.updated_at).then_with(|| a.id.cmp(&b.id)));
    rows.truncate(MAX_SESSIONS);
    rows
}
fn claude(profile: &Path, now: i64, cache: &mut HashMap<PathBuf, Cached>, budget: &mut usize) -> Vec<Session> {
    let root = profile.join(".claude");
    let Some(projects) = checked_nested(&root, "projects") else { return Vec::new() };
    let mut paths = Vec::new();
    let mut project_dirs = children(&projects);
    project_dirs.retain(|p| regular(p, true).is_some());
    project_dirs.sort_by_key(|p| std::cmp::Reverse(fs::symlink_metadata(p).ok().and_then(|m| m.modified().ok())));
    for project in project_dirs.into_iter().take(16) {
        if regular(&project, true).is_none() { continue }
        paths.extend(children(&project).into_iter().filter(|p| p.extension().is_some_and(|e| e == "jsonl")).take(32));
        if paths.len() >= 128 { break }
    }
    newest(&mut paths, 16);
    paths.into_iter().filter_map(|path| {
        let id = filename_id(&path)?;
        let data = details(&path, cache, budget, false, now)?;
        Some(Session { provider: Provider::Claude, title: short_title(Provider::Claude, &id), project: data.project, status: state(data.event, data.modified, now), updated_at: data.modified, id, exact_open: false })
    }).collect()
}
fn antigravity(profile: &Path, now: i64) -> Vec<Session> {
    let root = profile.join(".gemini");
    let mut found: HashMap<String, Session> = HashMap::new();
    for variant in ["antigravity", "antigravity-cli", "antigravity-ide"] {
        let Some(variant_root) = checked_nested(&root, variant) else { continue };
        for (subdir, directory) in [("conversations", false), ("brain", true)] {
            let Some(dir) = checked_nested(&variant_root, subdir) else { continue };
            let mut paths: Vec<_> = children(&dir).into_iter().filter(|p| {
                regular(p, directory).is_some() && (directory || p.extension().is_some_and(|e| e == "db"))
            }).collect();
            paths.sort_by_key(|p| std::cmp::Reverse(fs::symlink_metadata(p).ok().and_then(|m| m.modified().ok())));
            paths.truncate(16);
            for path in paths {
                let id = if directory { path.file_name().and_then(|s| s.to_str()).filter(|s| sessions::uuid(s)).map(str::to_ascii_lowercase) } else { filename_id(&path) };
                let Some(id) = id else { continue };
                let Some(m) = regular(&path, directory) else { continue };
                let modified = m.modified().map(seconds).unwrap_or(0);
                // DB bodies, artifacts and transcripts are never opened. Mtime is only activity.
                let row = Session { provider: Provider::Antigravity, title: short_title(Provider::Antigravity, &id), project: String::new(), status: if freshness(modified, now) { Status::Recent } else { Status::Unknown }, updated_at: modified, id: id.clone(), exact_open: false };
                if found.get(&id).is_none_or(|old| old.updated_at < modified) { found.insert(id, row); }
            }
        }
    }
    found.into_values().collect()
}

/// Synchronous bounded metadata scan; the caller runs this off the interface thread.
pub fn read() -> Catalog {
    let Some(profile) = std::env::var_os("USERPROFILE").map(PathBuf::from) else { return Catalog::default() };
    if regular(&profile, true).is_none() { return Catalog::default() }
    let now = seconds(SystemTime::now());
    let mut budget = SCAN_BYTES;
    let mut cache = CACHE.get_or_init(|| Mutex::new(HashMap::new())).lock().unwrap_or_else(|e| e.into_inner());
    let mut rows = codex(&profile, now, &mut cache, &mut budget);
    rows.extend(claude(&profile, now, &mut cache, &mut budget));
    rows.extend(antigravity(&profile, now));
    rows.sort_by(|a, b| {
        a.status.rank().cmp(&b.status.rank())
            .then_with(|| b.updated_at.cmp(&a.updated_at))
            .then_with(|| a.provider.name().cmp(b.provider.name()))
            .then_with(|| a.id.cmp(&b.id))
    });
    rows.truncate(MAX_SESSIONS);
    let live: HashSet<PathBuf> = cache.keys().filter(|p| regular(p, false).is_some()).take(128).cloned().collect();
    cache.retain(|path, _| live.contains(path));
    Catalog { sessions: rows, note: "Metadados locais. Codex abre a sessão; Claude e Antigravity mostram o aplicativo aberto. Atividade recente não confirma trabalho em execução.".into() }
}

/// No arbitrary commands, URLs, prompt injection or new conversation creation.
pub fn open(session: &Session) -> bool {
    if !sessions::uuid(&session.id) { return false }
    if session.provider == Provider::Codex {
        return sessions::codex_link(&session.id).is_some_and(|uri| crate::util::open(&uri));
    }
    let window = crate::wins::Lister::default().list().into_iter().find(|window| {
        let exe = Path::new(&window.exe).file_name().and_then(|n| n.to_str()).unwrap_or_default();
        match session.provider {
            Provider::Claude => exe.eq_ignore_ascii_case("claude.exe"),
            Provider::Antigravity => exe.eq_ignore_ascii_case("Antigravity.exe") || exe.eq_ignore_ascii_case("Antigravity IDE.exe"),
            Provider::Codex => false,
        }
    });
    window.is_some_and(|window| {
        crate::wins::activate(window.hwnd);
        let foreground = crate::wins::foreground();
        foreground != 0 && crate::wins::root_owner(foreground) == crate::wins::root_owner(window.hwnd)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn utc_dates_cross_year_and_leap_boundaries() {
        assert_eq!(date_path(0), "1970/01/01");
        assert_eq!(date_path(19782), "2024/02/29");
        assert_eq!(date_path(20089), "2025/01/01");
    }
    #[test]
    fn stale_start_never_claims_current_work() {
        assert_eq!(state(Some((10, Status::Working)), 10, 1000), Status::Unknown);
        assert_eq!(state(Some((10, Status::Working)), 999, 1000), Status::Recent);
        assert_eq!(state(None, 999, 1000), Status::Recent);
        assert_eq!(state(Some((999, Status::Idle)), 999, 1000), Status::Idle);
        assert_eq!(state(Some((10, Status::Recent)), 10, 1000), Status::Unknown);
        assert_eq!(state(Some((2000, Status::Recent)), 999, 1000), Status::Unknown);
    }

    const TURN: &str = "80000000-0000-0000-0000-000000000001";
    fn marker(kind: &str, ts: i64, id: &str) -> String {
        format!(r#"{{"type":"event_msg","timestamp":{ts},"payload":{{"type":"{kind}","turn_id":"{id}"}}}}"#)
    }
    #[test]
    fn only_progress_of_the_same_open_turn_renews_work() {
        let mut sample = Cached::default();
        sample.observe(&marker("task_started", 10, TURN));
        sample.observe(&marker("token_count", 200, TURN));
        assert_eq!(state(sample.event, 200, 201), Status::Recent);
        sample.observe(&marker("item_completed", 210, TURN));
        assert_eq!(state(sample.event, 210, 211), Status::Working);
        assert_eq!(state(sample.event, 210, 350), Status::Unknown);
        sample.observe(&marker("task_complete", 211, TURN));
        assert_eq!(state(sample.event, 211, 211), Status::TurnEnded);
        sample.observe(&marker("item_completed", 220, TURN));
        assert!(!state(sample.event, 220, 221).running());
        sample.observe(&marker("task_started", 230, TURN));
        sample.observe(&marker("item_started", 240, "80000000-0000-0000-0000-000000000002"));
        assert_eq!(state(sample.event, 240, 240), Status::Recent);
    }
    #[test]
    fn compacted_turn_is_recovered_across_polls_with_a_fixed_read_budget() {
        use std::io::Write;
        let path = std::env::temp_dir().join(format!("anton-compaction-test-{}.jsonl", std::process::id()));
        let mut f = std::fs::OpenOptions::new().create_new(true).write(true).open(&path).unwrap();
        let now = seconds(SystemTime::now());
        writeln!(f, "{}", marker("task_started", now-900, TURN)).unwrap();
        let chunk = [b'x'; 65536];
        for _ in 0..144 { f.write_all(&chunk).unwrap(); }
        writeln!(f, "\n{}", marker("item_completed", now-2, TURN)).unwrap();
        f.flush().unwrap();
        let mut cache = HashMap::new();
        for pass in 0..4 {
            let mut budget = SCAN_BYTES;
            let sample = details(&path, &mut cache, &mut budget, true, now).unwrap();
            assert!(SCAN_BYTES - budget <= HEAD + TAIL + COLD_STEP);
            assert_eq!(state(sample.event, now, now).running(), pass == 3);
            if pass == 1 {
                writeln!(f, "{}", marker("item_started", now-1, TURN)).unwrap();
                f.flush().unwrap();
            }
        }
        let mut budget = SCAN_BYTES;
        assert_eq!(details(&path, &mut cache, &mut budget, true, now).unwrap().event, Some((now-1, Status::Working)));
        assert_eq!(budget, SCAN_BYTES);
        writeln!(f, "{}", marker("task_complete", now, TURN)).unwrap();
        f.flush().unwrap();
        let mut short = 1024;
        assert!(!details(&path, &mut cache, &mut short, true, now).unwrap().event.is_some_and(|(_, s)| s.running()));
        assert_eq!(details(&path, &mut cache, &mut budget, true, now).unwrap().event, Some((now, Status::TurnEnded)));
        drop(f);
        std::fs::remove_file(path).unwrap();
    }
    #[test]
    fn cold_start_finds_distant_boundary_only_for_loaded_session_and_forgets_closed_turn() {
        let path = std::env::temp_dir().join(format!("anton-session-test-{}.jsonl", std::process::id()));
        let mut f = std::fs::OpenOptions::new().create_new(true).write(true).open(&path).unwrap();
        use std::io::Write;
        let now = seconds(SystemTime::now());
        writeln!(f, "{}", marker("task_started", now-600, TURN)).unwrap();
        for _ in 0..2000 { writeln!(f, "{}", marker("token_count", now-2, TURN)).unwrap(); }
        writeln!(f, "{}", marker("item_completed", now-1, TURN)).unwrap();
        f.flush().unwrap();
        let mut cache = HashMap::new();
        let mut budget = SCAN_BYTES;
        let unloaded = details(&path, &mut cache, &mut budget, false, now).unwrap();
        assert_eq!(state(unloaded.event, now, now), Status::Recent);
        let loaded = details(&path, &mut cache, &mut budget, true, now).unwrap();
        assert_eq!(state(loaded.event, now, now), Status::Working);
        writeln!(f, "{}", marker("turn_aborted", now, TURN)).unwrap();
        f.flush().unwrap();
        let closed = details(&path, &mut cache, &mut budget, true, now).unwrap();
        assert_eq!(state(closed.event, now, now), Status::Interrupted);
        drop(f);
        std::fs::remove_file(path).unwrap();
    }
}
