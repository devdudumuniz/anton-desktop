//! Opt-in discovery of structured Claude Code task metadata, never conversation transcripts.
//! Only subject, status and dependency IDs are deserialized. Unknown fields are skipped.
use serde::Deserialize;
use smooth_core::sessions::{clean_text, uuid, Provider};
use smooth_core::team::{Status, Task, MAX_TASKS};
use std::collections::{BTreeMap, BTreeSet};
use std::fs::{Metadata, OpenOptions};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

const MAX_DIRS: usize = 16;
const MAX_FILES: usize = 64;
const MAX_FILE_BYTES: usize = 64 * 1024;
const MAX_SCAN_BYTES: usize = 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
enum PublishedStatus { Pending, InProgress, Completed }

#[derive(Deserialize)]
struct PublishedTask {
    subject: String,
    status: PublishedStatus,
    #[serde(default, rename = "blockedBy")]
    blocked_by: Vec<String>,
}

struct Observed {
    id: String,
    subject: String,
    status: PublishedStatus,
    blocked_by: Vec<String>,
    updated_at: i64,
}

fn task_id(raw: &str) -> bool {
    !raw.is_empty() && raw.len() <= 48 && raw.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
}

fn parse(raw: &str, id: &str, updated_at: i64) -> Option<Observed> {
    if raw.len() > MAX_FILE_BYTES || !task_id(id) { return None; }
    let task: PublishedTask = serde_json::from_str(raw.trim_start_matches('\u{feff}')).ok()?;
    if task.subject.is_empty() || task.subject.chars().count() > 500 || task.subject != clean_text(&task.subject, 500) { return None; }
    let mut unique = BTreeSet::new();
    if task.blocked_by.len() > 64 || task.blocked_by.iter().any(|dep| !task_id(dep) || dep == id || !unique.insert(dep)) { return None; }
    Some(Observed { id: id.into(), subject: task.subject, status: task.status, blocked_by: task.blocked_by, updated_at: updated_at.max(0) })
}

fn convert(session: &str, observed: Vec<Observed>) -> Vec<Task> {
    if !uuid(session) { return vec![]; }
    let statuses: BTreeMap<_, _> = observed.iter().map(|task| (task.id.as_str(), task.status)).collect();
    observed.iter().map(|task| {
        // A missing, skipped or unobserved dependency does not prove the task is blocked.
        let blocked = task.status != PublishedStatus::Completed && task.blocked_by.iter().any(|dep| {
            statuses.get(dep.as_str()).is_some_and(|status| *status != PublishedStatus::Completed)
        });
        let status = if blocked { Status::Blocked } else {
            match task.status { PublishedStatus::Pending => Status::Pending, PublishedStatus::InProgress => Status::Running, PublishedStatus::Completed => Status::Completed }
        };
        let full_id = |id: &str| format!("claude:{session}:{id}");
        Task {
            id: full_id(&task.id), title: task.subject.clone(), agent: "Claude Code".into(), provider: Some(Provider::Claude),
            session_id: Some(session.into()), status, dependencies: task.blocked_by.iter().map(|id| full_id(id)).collect(), updated_at: task.updated_at,
        }
    }).collect()
}

fn ordinary(metadata: &Metadata, directory: bool) -> bool {
    if metadata.file_type().is_symlink() || (directory && !metadata.is_dir()) || (!directory && !metadata.is_file()) { return false; }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if metadata.file_attributes() & 0x400 != 0 { return false; }
    }
    true
}

fn directory(path: &Path) -> bool { std::fs::symlink_metadata(path).is_ok_and(|metadata| ordinary(&metadata, true)) }

fn modified(metadata: &Metadata) -> SystemTime { metadata.modified().unwrap_or(UNIX_EPOCH) }

fn read_task(path: &Path, id: &str, remaining: &mut usize) -> Option<Observed> {
    let before = std::fs::symlink_metadata(path).ok()?;
    if !ordinary(&before, false) { return None; }
    let limit = (*remaining).min(MAX_FILE_BYTES);
    if limit == 0 || before.len() > limit as u64 { return None; }
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        options.custom_flags(0x0020_0000); // Open a replaced reparse point itself; never follow it.
    }
    let file = options.open(path).ok()?;
    let metadata = file.metadata().ok()?;
    if !ordinary(&metadata, false) || metadata.len() > limit as u64 { return None; }
    let updated_at = modified(&metadata).duration_since(UNIX_EPOCH).map_or(0, |time| time.as_secs().min(i64::MAX as u64) as i64);
    let mut bytes = vec![];
    let read = (&file).take(limit as u64).read_to_end(&mut bytes);
    *remaining = remaining.saturating_sub(bytes.len());
    read.ok()?;
    let after = file.metadata().ok()?;
    if !ordinary(&after, false) || after.len() > limit as u64 { return None; }
    parse(std::str::from_utf8(&bytes).ok()?, id, updated_at)
}

fn read_from(home: &Path) -> Vec<Task> {
    let claude = home.join(".claude");
    let root = claude.join("tasks");
    if !directory(&claude) || !directory(&root) { return vec![]; }
    let Ok(entries) = std::fs::read_dir(&root) else { return vec![]; };
    // Bound enumeration as well as file reads; unusual or foreign entries are not scanned forever.
    let mut sessions: Vec<(SystemTime, String, PathBuf)> = entries.take(256).flatten().filter_map(|entry| {
        let name = entry.file_name().into_string().ok()?;
        if !uuid(&name) { return None; }
        let metadata = std::fs::symlink_metadata(entry.path()).ok()?;
        ordinary(&metadata, true).then(|| (modified(&metadata), name.to_ascii_lowercase(), entry.path()))
    }).collect();
    sessions.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
    let mut remaining = MAX_SCAN_BYTES;
    let mut tasks = vec![];
    for (_, session, path) in sessions.into_iter().take(MAX_DIRS) {
        if remaining == 0 || tasks.len() >= MAX_TASKS { break; }
        if !directory(&path) { continue; }
        let Ok(entries) = std::fs::read_dir(&path) else { continue };
        let mut files: Vec<_> = entries.take(256).flatten().filter_map(|entry| {
            let path = entry.path();
            if path.extension().and_then(|s| s.to_str()) != Some("json") { return None; }
            let id = path.file_stem()?.to_str()?.to_string();
            task_id(&id).then_some((id, path))
        }).collect();
        files.sort_by(|a, b| a.0.cmp(&b.0));
        let observed = files.into_iter().take(MAX_FILES).filter_map(|(id, path)| read_task(&path, &id, &mut remaining)).collect();
        tasks.extend(convert(&session, observed).into_iter().take(MAX_TASKS - tasks.len()));
    }
    tasks
}

/// Call only after the user's explicit `ai.team_tasks` opt-in.
/// These structured task files are a best-effort local source; no status is inferred from a process.
pub fn claude_tasks() -> Vec<Task> {
    std::env::var_os("USERPROFILE").map_or_else(Vec::new, |home| read_from(Path::new(&home)))
}

#[cfg(test)]
mod tests {
    use super::*;
    const SESSION: &str = "00000000-0000-0000-0000-000000000000";
    fn published(id: &str, status: &str, blocked_by: &str) -> Observed {
        parse(&format!(r#"{{"subject":"Task {id}","status":"{status}","blockedBy":{blocked_by}}}"#), id, 120).unwrap()
    }
    #[test]
    fn typed_parser_skips_unrelated_fields_and_rejects_malformed_or_unknown_status() {
        let raw = r#"{"subject":"One task","status":"pending","description":{"private":"ignored"},"toolArguments":["ignored"]}"#;
        assert_eq!(parse(raw, "1", 0).unwrap().subject, "One task");
        assert!(parse("{bad", "1", 0).is_none());
        assert!(parse(r#"{"subject":"One task","status":"idle"}"#, "1", 0).is_none());
        assert!(parse(r#"{"status":"pending"}"#, "1", 0).is_none());
    }
    #[test]
    fn rejects_control_characters_unsafe_ids_and_invalid_dependencies() {
        for subject in ["unsafe\\nline", "unsafe\\u202evalue", ""] {
            let raw = format!(r#"{{"subject":"{subject}","status":"pending"}}"#);
            assert!(parse(&raw, "1", 0).is_none());
        }
        assert!(parse(r#"{"subject":"Task","status":"pending"}"#, "../1", 0).is_none());
        for deps in [r#"["1"]"#, r#"["../2"]"#, r#"["2","2"]"#] {
            let raw = format!(r#"{{"subject":"Task","status":"pending","blockedBy":{deps}}}"#);
            assert!(parse(&raw, "1", 0).is_none());
        }
    }
    #[test]
    fn only_an_explicit_unfinished_dependency_proves_blocked() {
        let tasks = convert(SESSION, vec![published("1", "pending", "[]"), published("2", "pending", r#"["1"]"#), published("3", "completed", r#"["1"]"#), published("4", "in_progress", r#"["3"]"#), published("5", "pending", r#"["missing"]"#)]);
        assert_eq!(tasks.iter().map(|task| task.status).collect::<Vec<_>>(), [Status::Pending, Status::Blocked, Status::Completed, Status::Running, Status::Pending]);
        assert_eq!(tasks[1].dependencies, [format!("claude:{SESSION}:1")]);
        assert_eq!(tasks[1].provider, Some(Provider::Claude));
        assert_eq!(tasks[1].session_id.as_deref(), Some(SESSION));
        assert!(smooth_core::team::validate(&smooth_core::team::Board { tasks, note: String::new() }).is_ok());
        assert!(convert("../session", vec![published("1", "pending", "[]")]).is_empty());
    }
    #[test]
    fn rejects_oversized_documents_subjects_and_ids() {
        let oversized = format!(r#"{{"subject":"Task","status":"pending","description":"{}"}}"#, "x".repeat(MAX_FILE_BYTES));
        assert!(parse(&oversized, "1", 0).is_none());
        let long_subject = format!(r#"{{"subject":"{}","status":"pending"}}"#, "x".repeat(501));
        assert!(parse(&long_subject, "1", 0).is_none());
        assert!(!task_id(&"a".repeat(49)));
    }
}
