//! Team tasks are read only from two explicitly published files in the app's private data folder.
//! No vault scan, conversation extraction, command evaluation or agent execution happens here.
use smooth_core::team::{self, Board};
use std::fs::OpenOptions;
#[cfg(test)]
use std::fs::File;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

pub fn todo_path() -> PathBuf { crate::util::data_dir().join("todo.md") }
pub fn json_path() -> PathBuf { crate::util::data_dir().join("team.json") }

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
