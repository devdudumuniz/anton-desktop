//! Published team tasks and a separate private checklist owned by the user.
//! No vault scan, conversation extraction, command evaluation or agent execution happens here.
use smooth_core::team::{self, Board};
use smooth_core::team::{Status, Task};
use serde::Deserialize;
use std::fs::OpenOptions;
#[cfg(test)]
use std::fs::File;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

static MANUAL_WRITER: Mutex<()> = Mutex::new(());
static MANUAL_NONCE: AtomicU64 = AtomicU64::new(0);

pub fn todo_path() -> PathBuf { crate::util::data_dir().join("todo.md") }
pub fn json_path() -> PathBuf { crate::util::data_dir().join("team.json") }
pub fn manual_path() -> PathBuf { crate::util::data_dir().join("manual-tasks.json") }

fn manual_directory(path: &Path) -> Result<(), String> {
    for ancestor in path.ancestors() {
        match std::fs::symlink_metadata(ancestor) {
            Ok(metadata) => {
                let mut redirected = metadata.file_type().is_symlink();
                #[cfg(windows)]
                {
                    use std::os::windows::fs::MetadataExt;
                    redirected |= metadata.file_attributes() & 0x400 != 0;
                }
                if redirected || !metadata.is_dir() { return Err("A pasta das tarefas pessoais deve ser local, sem redirecionamentos".into()); }
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(_) => return Err("Não foi possível validar a pasta das tarefas pessoais".into()),
        }
    }
    Ok(())
}

// Refuse unexpected private fields instead of silently dropping unique user additions on save.
// Only field names are inspected here; the shared team parser validates their actual values.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ManualKeys {
    #[serde(rename = "version")]
    _version: serde::de::IgnoredAny,
    #[serde(rename = "tasks")]
    _tasks: Vec<ManualTaskKeys>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ManualTaskKeys {
    #[serde(rename = "id")]
    _id: Option<serde::de::IgnoredAny>,
    #[serde(rename = "title")]
    _title: Option<serde::de::IgnoredAny>,
    #[serde(rename = "agent")]
    _agent: Option<serde::de::IgnoredAny>,
    #[serde(rename = "provider")]
    _provider: Option<serde::de::IgnoredAny>,
    #[serde(rename = "session_id")]
    _session_id: Option<serde::de::IgnoredAny>,
    #[serde(rename = "status")]
    _status: Option<serde::de::IgnoredAny>,
    #[serde(rename = "dependencies")]
    _dependencies: Option<serde::de::IgnoredAny>,
    #[serde(rename = "updated_at")]
    _updated_at: Option<serde::de::IgnoredAny>,
}

fn validate_manual(board: &Board) -> Result<(), String> {
    team::validate(board)?;
    if board.tasks.iter().any(|task| {
        !task.id.starts_with("manual-") || task.id.len() <= "manual-".len() || task.agent != "Usuário" ||
        task.provider.is_some() || task.session_id.is_some() || !task.dependencies.is_empty() ||
        !matches!(task.status, Status::Pending | Status::Completed)
    }) {
        return Err("manual-tasks.json contém tarefas que não pertencem ao checklist pessoal; arquivo preservado".into());
    }
    Ok(())
}
fn manual_decode(raw: Option<&str>) -> Result<Board, String> {
    let mut board = match raw {
        None => Board::default(),
        Some(raw) => {
            let board = team::parse_json(raw)?;
            serde_json::from_str::<ManualKeys>(raw.trim_start_matches('\u{feff}'))
                .map_err(|_| "manual-tasks.json possui campos não suportados; arquivo preservado".to_string())?;
            board
        }
    };
    validate_manual(&board)?;
    board.note = "Checklist pessoal · independente de agentes e sessões".into();
    Ok(board)
}
fn manual_text(path: &Path) -> Result<Option<String>, String> {
    if let Some(parent) = path.parent() { manual_directory(parent)?; }
    text(path)
}
fn manual_read_at(path: &Path) -> Result<Board, String> {
    manual_decode(manual_text(path)?.as_deref())
}
/// Sync a unique private temporary then atomically replace only the observed version.
fn manual_write_current(path: &Path, expected: Option<&str>, output: &[u8]) -> Result<(), String> {
    if output.len() > team::MAX_BYTES { return Err("O checklist pessoal excederia 1 MiB; nada foi alterado".into()); }
    let dir = path.parent().ok_or_else(|| "Pasta das tarefas pessoais inválida".to_string())?;
    manual_directory(dir)?;
    std::fs::create_dir_all(dir).map_err(|_| "Não foi possível criar a pasta das tarefas pessoais".to_string())?;
    manual_directory(dir)?;
    let nonce = SystemTime::now().duration_since(UNIX_EPOCH).map_err(|_| "Relógio indisponível".to_string())?.as_nanos();
    let sequence = MANUAL_NONCE.fetch_add(1, Ordering::Relaxed);
    let temporary = dir.join(format!(".anton-manual-{}-{nonce}-{sequence}.tmp", std::process::id()));
    let mut file = OpenOptions::new().write(true).create_new(true).open(&temporary).map_err(|_| "Não foi possível preparar o checklist pessoal".to_string())?;
    let result = (|| -> Result<(), String> {
        file.write_all(output).and_then(|_| file.sync_all()).map_err(|_| "Não foi possível gravar o checklist pessoal; original preservado".to_string())?;
        drop(file);
        if manual_text(path)?.as_deref() != expected { return Err("O checklist pessoal mudou durante a gravação; atualize antes de tentar novamente".into()); }
        std::fs::rename(&temporary, path).map_err(|_| "Não foi possível substituir o checklist pessoal atomicamente; original preservado".to_string())
    })();
    if result.is_err() {
        // Only the exclusive temporary created by this invocation is removed.
        let _ = std::fs::remove_file(&temporary);
    }
    result
}
fn manual_update_at(path: &Path, now: i64, change: impl FnOnce(&mut Board, i64) -> Result<(), String>) -> Result<Board, String> {
    let _writer = MANUAL_WRITER.lock().map_err(|_| "A gravação pessoal anterior foi interrompida; reinicie antes de tentar novamente".to_string())?;
    let original = manual_text(path)?;
    let mut board = manual_decode(original.as_deref())?;
    if now <= 0 || board.tasks.iter().any(|task| task.updated_at > now) { return Err("O relógio é anterior ao registro das tarefas pessoais; nada foi alterado".into()); }
    change(&mut board, now)?;
    validate_manual(&board)?;
    let output = serde_json::to_vec_pretty(&serde_json::json!({ "version": 1, "tasks": &board.tasks }))
        .map_err(|_| "Não foi possível preparar as tarefas pessoais".to_string())?;
    manual_write_current(path, original.as_deref(), &output)?;
    Ok(board)
}
fn manual_create_at(path: &Path, title: &str, now: i64) -> Result<Board, String> {
    let title = title.trim();
    if title.is_empty() || title.chars().count() > 500 || title != smooth_core::sessions::clean_text(title, 500) {
        return Err("Escreva uma tarefa pessoal de até 500 caracteres, em uma linha".into());
    }
    manual_update_at(path, now, |board, now| {
        if board.tasks.len() >= team::MAX_TASKS { return Err("O checklist pessoal atingiu o limite de tarefas por arquivo".into()); }
        let nonce = SystemTime::now().duration_since(UNIX_EPOCH).map_err(|_| "Relógio indisponível".to_string())?.as_nanos();
        let sequence = MANUAL_NONCE.fetch_add(1, Ordering::Relaxed);
        let id = format!("manual-{}-{nonce}-{sequence}", std::process::id());
        board.tasks.push(Task { id, title: title.into(), agent: "Usuário".into(), provider: None, session_id: None, status: Status::Pending, dependencies: vec![], updated_at: now });
        Ok(())
    })
}
fn manual_toggle_at(path: &Path, id: &str, now: i64) -> Result<Board, String> {
    if !id.starts_with("manual-") || id.len() <= "manual-".len() { return Err("Somente tarefas do checklist pessoal podem ser marcadas manualmente".into()); }
    manual_update_at(path, now, |board, now| {
        let task = board.tasks.iter_mut().find(|task| task.id == id).ok_or_else(|| "A tarefa pessoal não existe mais; atualize a lista".to_string())?;
        task.status = match task.status { Status::Pending => Status::Completed, Status::Completed => Status::Pending, _ => return Err("O estado da tarefa pessoal é inválido; nada foi alterado".into()) };
        task.updated_at = now;
        Ok(())
    })
}

pub fn manual_read() -> Result<Board, String> {
    let _writer = MANUAL_WRITER.lock().map_err(|_| "A gravação pessoal anterior foi interrompida; reinicie antes de tentar novamente".to_string())?;
    manual_read_at(&manual_path())
}
pub fn manual_create(title: &str) -> Result<Board, String> { manual_create_at(&manual_path(), title, crate::util::now()) }
pub fn manual_toggle(id: &str) -> Result<Board, String> { manual_toggle_at(&manual_path(), id, crate::util::now()) }

fn regular(metadata: &std::fs::Metadata) -> bool {
    if !metadata.is_file() || metadata.file_type().is_symlink() { return false; }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        // Also reject junctions and other reparse points, not just symbolic-link tags.
        if metadata.file_attributes() & 0x400 != 0 { return false; }
    }
    true
}

fn text(path: &Path) -> Result<Option<String>, String> {
    match std::fs::symlink_metadata(path) {
        Ok(metadata) if !regular(&metadata) => return Err("A fonte de tarefas deve ser um arquivo comum, sem links".into()),
        Ok(_) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err("Não foi possível consultar a fonte de tarefas".into()),
    }
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        // If the path is replaced by a reparse point between the checks, open that point itself.
        options.custom_flags(0x0020_0000);
    }
    let file = options.open(path).map_err(|_| "A fonte de tarefas está indisponível".to_string())?;
    let metadata = file.metadata().map_err(|_| "Não foi possível validar a fonte de tarefas".to_string())?;
    if !regular(&metadata) || metadata.len() > team::MAX_BYTES as u64 { return Err("Fonte de tarefas inválida ou maior que 1 MiB".into()); }
    let mut bytes = vec![];
    file.take(team::MAX_BYTES as u64 + 1).read_to_end(&mut bytes).map_err(|_| "Falha ao ler a fonte de tarefas".to_string())?;
    if bytes.len() > team::MAX_BYTES { return Err("Fonte de tarefas maior que 1 MiB".into()); }
    String::from_utf8(bytes).map(Some).map_err(|_| "A fonte de tarefas precisa estar em UTF-8".into())
}

fn read_from(dir: &Path) -> Board {
    let result = match text(&dir.join("team.json")) {
        Ok(Some(text)) => team::parse_json(&text),
        // An invalid or unavailable authoritative JSON is not hidden by stale Markdown.
        Err(e) => Err(e),
        Ok(None) => match text(&dir.join("todo.md")) {
            Ok(Some(text)) => team::parse_markdown(&text),
            Err(e) => Err(e),
            Ok(None) => Ok(Board { tasks: vec![], note: "Publique team.json ou crie todo.md para acompanhar as tarefas da equipe".into() }),
        },
    };
    result.unwrap_or_else(|note| Board { tasks: vec![], note })
}

pub fn read() -> Board { read_from(&crate::util::data_dir()) }

/// Called only for an explicit export. A user-authored unmarked todo.md is preserved unchanged.
/// The temporary file is created exclusively and replaced atomically; failed writes keep the old file.
pub fn export(board: &Board) -> Result<PathBuf, String> {
    let path = todo_path();
    let existing = text(&path)?.unwrap_or_default();
    let output = team::merge_markdown(&existing, board)?;
    let dir = path.parent().ok_or_else(|| "Pasta de tarefas inválida".to_string())?;
    std::fs::create_dir_all(dir).map_err(|_| "Não foi possível abrir a pasta de tarefas".to_string())?;
    let nonce = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_err(|_| "Relógio indisponível".to_string())?.as_nanos();
    let temporary = dir.join(format!(".anton-todo-{}-{nonce}.tmp", std::process::id()));
    let mut file = OpenOptions::new().write(true).create_new(true).open(&temporary).map_err(|_| "Não foi possível preparar todo.md".to_string())?;
    let result = (|| -> std::io::Result<()> {
        file.write_all(output.as_bytes())?;
        file.sync_all()?;
        drop(file);
        // Refuse replacement if the original changed while the export was prepared.
        if text(&path).map_err(std::io::Error::other)?.unwrap_or_default() != existing {
            return Err(std::io::Error::other("todo.md mudou durante a exportação"));
        }
        std::fs::rename(&temporary, &path)
    })();
    if let Err(e) = result {
        // This is the exclusive temporary file we just created, never an external source.
        let _ = std::fs::remove_file(&temporary);
        return Err(format!("todo.md preservado: {e}"));
    }
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn manual_test_dir(label: &str) -> PathBuf {
        let nonce = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let sequence = MANUAL_NONCE.fetch_add(1, Ordering::Relaxed);
        std::env::temp_dir().join(format!("anton-manual-{label}-{}-{nonce}-{sequence}", std::process::id()))
    }

    #[test]
    fn personal_tasks_persist_without_an_agent_session_and_toggle_only_their_own_status() {
        let dir = manual_test_dir("persist");
        let path = dir.join("manual-tasks.json");
        let created = manual_create_at(&path, "Organizar minhas prioridades", 100).unwrap();
        let task = &created.tasks[0];
        assert!(task.id.starts_with("manual-"));
        assert_eq!(task.agent, "Usuário");
        assert_eq!(task.provider, None);
        assert_eq!(task.session_id, None);
        assert_eq!(task.status, Status::Pending);
        assert_eq!(task.updated_at, 100);
        let id = task.id.clone();
        let completed = manual_toggle_at(&path, &id, 101).unwrap();
        assert_eq!(completed.tasks[0].status, Status::Completed);
        assert_eq!(completed.tasks[0].updated_at, 101);
        let pending = manual_toggle_at(&path, &id, 102).unwrap();
        assert_eq!(pending.tasks[0].status, Status::Pending);
        assert_eq!(manual_read_at(&path).unwrap(), pending);
        assert_eq!(team::parse_json(&std::fs::read_to_string(&path).unwrap()).unwrap().tasks, pending.tasks);
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
        std::fs::remove_file(path).unwrap();
        std::fs::remove_dir(dir).unwrap();
    }

    #[test]
    fn personal_mutations_never_change_a_published_agent_task_or_unknown_id() {
        let dir = manual_test_dir("ownership");
        let path = dir.join("manual-tasks.json");
        let created = manual_create_at(&path, "Minha tarefa", 100).unwrap();
        let before = std::fs::read(&path).unwrap();
        let agent_path = dir.join("team.json");
        let published = r#"{"version":1,"tasks":[{"id":"codex-1","title":"Trabalho do agente","agent":"Codex","status":"running"}]}"#;
        std::fs::write(&agent_path, published).unwrap();
        assert!(manual_toggle_at(&path, "codex-1", 101).is_err());
        assert!(manual_toggle_at(&path, "manual-does-not-exist", 101).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), before);
        assert_eq!(std::fs::read_to_string(&agent_path).unwrap(), published);
        assert!(manual_toggle_at(&path, &created.tasks[0].id, 99).is_err(), "a backwards clock cannot falsify the task's update time");
        assert_eq!(std::fs::read(&path).unwrap(), before);
        std::fs::remove_file(path).unwrap();
        std::fs::remove_file(agent_path).unwrap();
        std::fs::remove_dir(dir).unwrap();
    }

    #[test]
    fn invalid_or_foreign_personal_documents_are_preserved_without_fallback() {
        let dir = manual_test_dir("invalid");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("manual-tasks.json");
        for original in [
            "{unique invalid user content",
            r#"{"version":1,"tasks":[{"id":"manual-foreign","title":"Fonte do agente","agent":"Codex","status":"running"}]}"#,
            r#"{"version":1,"tasks":[],"unique_user_note":"must survive"}"#,
        ] {
            std::fs::write(&path, original).unwrap();
            assert!(manual_read_at(&path).is_err());
            assert!(manual_create_at(&path, "Não substituir", 100).is_err());
            assert!(manual_toggle_at(&path, "manual-foreign", 100).is_err());
            assert_eq!(std::fs::read_to_string(&path).unwrap(), original);
            assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
        }
        std::fs::write(&path, [0xff, 0xfe, 0xfd]).unwrap();
        assert!(manual_create_at(&path, "Não substituir", 100).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), [0xff, 0xfe, 0xfd]);
        let file = File::create(&path).unwrap();
        file.set_len(team::MAX_BYTES as u64 + 1).unwrap();
        drop(file);
        assert!(manual_read_at(&path).is_err());
        assert_eq!(std::fs::metadata(&path).unwrap().len(), team::MAX_BYTES as u64 + 1);
        std::fs::remove_file(path).unwrap();
        std::fs::remove_dir(dir).unwrap();
    }

    #[test]
    fn personal_compare_rejects_a_concurrent_external_change_and_removes_only_its_temporary() {
        let dir = manual_test_dir("compare");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("manual-tasks.json");
        let current = r#"{"version":1,"tasks":[]}"#;
        std::fs::write(&path, current).unwrap();
        assert!(manual_write_current(&path, Some("old version"), current.as_bytes()).is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), current);
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
        std::fs::remove_file(path).unwrap();
        std::fs::remove_dir(dir).unwrap();
    }

    #[test]
    fn personal_writers_keep_every_concurrent_create_with_distinct_manual_ids() {
        let dir = manual_test_dir("writers");
        let path = dir.join("manual-tasks.json");
        let writers: Vec<_> = (0..6).map(|number| {
            let path = path.clone();
            std::thread::spawn(move || manual_create_at(&path, &format!("Prioridade {number}"), 100).unwrap())
        }).collect();
        for writer in writers { writer.join().unwrap(); }
        let board = manual_read_at(&path).unwrap();
        assert_eq!(board.tasks.len(), 6);
        assert_eq!(board.tasks.iter().map(|task| &task.id).collect::<std::collections::BTreeSet<_>>().len(), 6);
        assert!(board.tasks.iter().all(|task| task.id.starts_with("manual-") && task.agent == "Usuário" && task.status == Status::Pending));
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
        std::fs::remove_file(path).unwrap();
        std::fs::remove_dir(dir).unwrap();
    }

    #[test]
    fn invalid_json_does_not_fall_back_to_stale_markdown() {
        let dir = std::env::temp_dir().join(format!("anton-team-source-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("todo.md"), "## Codex\n- [x] antigo\n").unwrap();
        std::fs::write(dir.join("team.json"), "{broken").unwrap();
        let board = read_from(&dir);
        assert!(board.tasks.is_empty());
        assert!(board.note.contains("JSON"));
        std::fs::remove_file(dir.join("team.json")).unwrap();
        assert_eq!(read_from(&dir).tasks.len(), 1);
        std::fs::remove_file(dir.join("todo.md")).unwrap();
        std::fs::remove_dir(&dir).unwrap();
    }
    #[test]
    fn directories_and_oversized_sources_are_not_read() {
        let dir = std::env::temp_dir().join(format!("anton-team-bound-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("team.json")).unwrap();
        assert!(text(&dir.join("team.json")).is_err());
        std::fs::remove_dir(dir.join("team.json")).unwrap();
        let file = File::create(dir.join("team.json")).unwrap();
        file.set_len(team::MAX_BYTES as u64 + 1).unwrap();
        drop(file);
        assert!(text(&dir.join("team.json")).is_err());
        std::fs::remove_file(dir.join("team.json")).unwrap();
        std::fs::remove_dir(&dir).unwrap();
    }
}
