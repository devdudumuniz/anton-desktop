//! Published team tasks and a separate private checklist owned by the user.
//! No vault scan, conversation extraction, command evaluation or agent execution happens here.
use smooth_core::team::{self, Board};
use smooth_core::team::{Status, Task};
use smooth_core::council::{self, Choice, HumanDecision, Proposal};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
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

pub const PANEL_DECISION_REFERENCE: &str = "Decisão explícita no painel do Anton";

/// A durable link to the original proposal and its identified human decision.
/// Completing a personal task does not erase or replace this source reference.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProposalReference {
    pub task_id: String,
    pub proposal_id: String,
    pub proposal_title: String,
    pub proposal_kind: council::Kind,
    pub decision: HumanDecision,
}
impl ProposalReference {
    /// Older UI records identify the action as human, but not the local account.
    pub fn legacy_author(&self) -> bool { self.decision.author == "Usuário" }
}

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
    #[serde(default)]
    proposal_links: Vec<ProposalReference>,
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
fn panel_approval(decision: &HumanDecision) -> bool {
    decision.confirmed && decision.choice == Choice::Approve && decision.reference == PANEL_DECISION_REFERENCE
        && !decision.author.is_empty() && decision.author == smooth_core::sessions::clean_text(&decision.author, 80)
        && !decision.rationale.is_empty() && decision.rationale == smooth_core::sessions::clean_text(&decision.rationale, 2000)
        && decision.at > 0
}
fn proposal_task_id(proposal_id: &str) -> String {
    // A deterministic local index, not an authentication or security hash. The
    // full source ID is stored and compared as well, so a collision is rejected.
    let mut index = 0xcbf29ce484222325u64;
    for byte in proposal_id.bytes() { index = (index ^ byte as u64).wrapping_mul(0x100000001b3); }
    format!("manual-proposal-{index:016x}")
}
fn validate_proposal_links(board: &Board, links: &[ProposalReference]) -> Result<(), String> {
    if links.len() > team::MAX_TASKS { return Err("O checklist excede o limite de vínculos com propostas".into()); }
    let mut tasks = BTreeSet::new();
    let mut proposals = BTreeSet::new();
    for link in links {
        let id = &link.proposal_id;
        if id.is_empty() || id.len() > 96 || !id.bytes().all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_' | b'.' | b':'))
            || link.task_id != proposal_task_id(id) || !tasks.insert(link.task_id.clone()) || !proposals.insert(id.clone())
        { return Err("Vínculo de proposta inválido ou repetido; checklist preservado".into()); }
        let task = board.tasks.iter().find(|task| task.id == link.task_id).ok_or_else(|| "O vínculo da proposta não possui sua tarefa pessoal".to_string())?;
        if link.proposal_title.is_empty() || link.proposal_title.chars().count() > 240 || link.proposal_title != task.title
            || !panel_approval(&link.decision) || link.decision.at > task.updated_at
        { return Err("O vínculo exige o título original e uma decisão humana aprovada do painel; checklist preservado".into()); }
    }
    if board.tasks.iter().any(|task| task.id.starts_with("manual-proposal-") && !tasks.contains(&task.id)) {
        return Err("Uma tarefa convertida perdeu sua referência de proposta; checklist preservado".into());
    }
    Ok(())
}
fn manual_document(raw: Option<&str>) -> Result<(Board, Vec<ProposalReference>), String> {
    let (mut board, links) = match raw {
        None => (Board::default(), vec![]),
        Some(raw) => {
            let board = team::parse_json(raw)?;
            let fields = serde_json::from_str::<ManualKeys>(raw.trim_start_matches('\u{feff}'))
                .map_err(|_| "manual-tasks.json possui campos não suportados; arquivo preservado".to_string())?;
            (board, fields.proposal_links)
        }
    };
    validate_manual(&board)?;
    validate_proposal_links(&board, &links)?;
    board.note = "Checklist pessoal · independente de agentes e sessões".into();
    Ok((board, links))
}
fn manual_decode(raw: Option<&str>) -> Result<Board, String> {
    manual_document(raw).map(|document| document.0)
}
fn manual_encode(board: &Board, links: &[ProposalReference]) -> Result<Vec<u8>, String> {
    validate_manual(board)?;
    validate_proposal_links(board, links)?;
    let mut value = serde_json::json!({ "version": 1, "tasks": &board.tasks });
    if !links.is_empty() { value["proposal_links"] = serde_json::to_value(links).map_err(|_| "Não foi possível preservar os vínculos de propostas".to_string())?; }
    let bytes = serde_json::to_vec_pretty(&value).map_err(|_| "Não foi possível preparar as tarefas pessoais".to_string())?;
    if bytes.len() > team::MAX_BYTES { return Err("O checklist pessoal excederia 1 MiB; nada foi alterado".into()); }
    Ok(bytes)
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
    let (mut board, links) = manual_document(original.as_deref())?;
    if now <= 0 || board.tasks.iter().any(|task| task.updated_at > now) { return Err("O relógio é anterior ao registro das tarefas pessoais; nada foi alterado".into()); }
    change(&mut board, now)?;
    let output = manual_encode(&board, &links)?;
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

/// Convert only a currently canonical, explicitly human-approved proposal. This
/// creates a pending personal task; it never sends work to any agent. Display
/// names/markers identify the local record, not cryptographic human identity.
pub fn from_proposal(proposal: &Proposal) -> Result<String, String> {
    from_proposal_at(&manual_path(), &crate::council::path(), proposal, crate::util::now())
}

fn from_proposal_at(manual: &Path, source: &Path, proposal: &Proposal, now: i64) -> Result<String, String> {
    let _writer = MANUAL_WRITER.lock().map_err(|_| "A gravação pessoal anterior foi interrompida; reinicie antes de tentar novamente".to_string())?;
    let source_raw = manual_text(source)?.ok_or_else(|| "O registro original do Conselho está ausente; nenhuma tarefa foi criada".to_string())?;
    let council = council::Board::parse_json(&source_raw)?;
    let canonical = council.proposals.iter().find(|record| record.id == proposal.id)
        .ok_or_else(|| "A proposta não consta do Conselho atual".to_string())?;
    if canonical != proposal { return Err("A proposta mudou ou pertence a outra fonte; atualize o Conselho antes de converter".into()); }
    let decision = canonical.decisions.last().filter(|decision| canonical.status == council::Status::Approved && panel_approval(decision))
        .ok_or_else(|| "A conversão exige uma decisão humana aprovada e identificada do painel do Anton; parecer de agente não basta".to_string())?;
    if now <= 0 || decision.at > now || canonical.updated_at > now { return Err("O relógio é anterior à aprovação; nenhuma tarefa foi criada".into()); }
    let original = manual_text(manual)?;
    let (mut board, mut links) = manual_document(original.as_deref())?;
    let task_id = proposal_task_id(&canonical.id);
    let reference = ProposalReference { task_id: task_id.clone(), proposal_id: canonical.id.clone(), proposal_title: canonical.title.clone(), proposal_kind: canonical.kind, decision: decision.clone() };
    if let Some(existing) = links.iter().find(|link| link.proposal_id == canonical.id || link.task_id == task_id) {
        if existing != &reference { return Err("A proposta já tem um vínculo com outra decisão ou conteúdo; checklist preservado".into()); }
        return Ok(task_id);
    }
    if board.tasks.len() >= team::MAX_TASKS || board.tasks.iter().any(|task| task.id == task_id) { return Err("O checklist atingiu o limite ou o ID da conversão já está em uso".into()); }
    if board.tasks.iter().any(|task| task.updated_at > now) { return Err("O relógio é anterior ao checklist; nenhum dado foi alterado".into()); }
    board.tasks.push(Task { id: task_id.clone(), title: canonical.title.clone(), agent: "Usuário".into(), provider: None, session_id: None, status: Status::Pending, dependencies: vec![], updated_at: now });
    links.push(reference);
    let output = manual_encode(&board, &links)?;
    if manual_text(source)?.as_deref() != Some(source_raw.as_str()) { return Err("O Conselho mudou durante a conversão; atualize antes de tentar novamente".into()); }
    manual_write_current(manual, original.as_deref(), &output)?;
    Ok(task_id)
}

pub fn proposal_reference(task_id: &str) -> Result<Option<ProposalReference>, String> {
    let _writer = MANUAL_WRITER.lock().map_err(|_| "A gravação pessoal anterior foi interrompida; reinicie antes de tentar novamente".to_string())?;
    let (_, links) = manual_document(manual_text(&manual_path())?.as_deref())?;
    Ok(links.into_iter().find(|link| link.task_id == task_id))
}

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
    use smooth_core::council::{AgentReview, Verdict};
    use smooth_core::sessions::Provider;
    fn manual_test_dir(label: &str) -> PathBuf {
        let nonce = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let sequence = MANUAL_NONCE.fetch_add(1, Ordering::Relaxed);
        std::env::temp_dir().join(format!("anton-manual-{label}-{}-{nonce}-{sequence}", std::process::id()))
    }

    fn approved_council(author: &str, reference: &str) -> council::Board {
        let mut board = council::Board::default();
        board.create("idea-1", "Melhorar a checklist", council::Kind::Idea, 100).unwrap();
        board.record_review("idea-1", AgentReview { id: "review-1".into(), author: "Codex revisor".into(), provider: Provider::Codex, rationale: "Escopo conferido".into(), evidence: "Diff e requisitos consultados".into(), reference: "receipt:review-1".into(), verdict: Verdict::Approve, at: 101 }).unwrap();
        board.decide("idea-1", HumanDecision { author: author.into(), choice: Choice::Approve, rationale: "Decisão humana explícita".into(), reference: reference.into(), confirmed: true, at: 102 }).unwrap();
        board
    }

    #[test]
    fn proposal_conversion_is_idempotent_after_completion_and_preserves_human_source() {
        let dir = manual_test_dir("proposal-conversion");
        std::fs::create_dir_all(&dir).unwrap();
        let source = dir.join("council.json");
        let manual = dir.join("manual-tasks.json");
        let council = approved_council("Conta local de teste", PANEL_DECISION_REFERENCE);
        let proposal = &council.proposals[0];
        let source_bytes = council.encode().unwrap();
        std::fs::write(&source, &source_bytes).unwrap();
        let id = from_proposal_at(&manual, &source, proposal, 103).unwrap();
        let created = manual_read_at(&manual).unwrap();
        assert_eq!(created.tasks.len(), 1);
        assert_eq!(created.tasks[0].title, proposal.title);
        assert_eq!(created.tasks[0].status, Status::Pending);
        assert_eq!(created.tasks[0].provider, None);
        assert_eq!(created.tasks[0].session_id, None);
        manual_toggle_at(&manual, &id, 104).unwrap();
        let before = std::fs::read(&manual).unwrap();
        let modified = std::fs::metadata(&manual).unwrap().modified().unwrap();
        assert_eq!(from_proposal_at(&manual, &source, proposal, 105).unwrap(), id);
        assert_eq!(std::fs::read(&manual).unwrap(), before);
        assert_eq!(std::fs::metadata(&manual).unwrap().modified().unwrap(), modified);
        manual_create_at(&manual, "Outra tarefa pessoal", 106).unwrap();
        let text = std::fs::read_to_string(&manual).unwrap();
        let (kept, links) = manual_document(Some(&text)).unwrap();
        assert_eq!(kept.tasks.len(), 2);
        assert_eq!(kept.tasks.iter().find(|task| task.id == id).unwrap().status, Status::Completed);
        assert_eq!(links.len(), 1);
        assert_eq!(links[0].proposal_id, proposal.id);
        assert_eq!(links[0].decision, proposal.decisions[0]);
        assert!(!links[0].legacy_author());
        assert_eq!(std::fs::read_to_string(&source).unwrap(), source_bytes);
        std::fs::remove_file(source).unwrap();
        std::fs::remove_file(manual).unwrap();
        std::fs::remove_dir(dir).unwrap();
    }

    #[test]
    fn a_review_or_approval_from_another_authority_cannot_be_converted() {
        let dir = manual_test_dir("proposal-authority");
        std::fs::create_dir_all(&dir).unwrap();
        let source = dir.join("council.json");
        let manual = dir.join("manual-tasks.json");
        let mut reviewing = approved_council("Conta local de teste", PANEL_DECISION_REFERENCE);
        reviewing.proposals[0].status = council::Status::Reviewing;
        reviewing.proposals[0].decisions.clear();
        std::fs::write(&source, reviewing.encode().unwrap()).unwrap();
        assert!(from_proposal_at(&manual, &source, &reviewing.proposals[0], 103).is_err(), "an agent's approve verdict is not human authorization");
        let foreign = approved_council("Codex", "Parecer de agente, sem decisão do painel");
        std::fs::write(&source, foreign.encode().unwrap()).unwrap();
        assert!(from_proposal_at(&manual, &source, &foreign.proposals[0], 103).is_err());
        assert!(!manual.exists());
        std::fs::remove_file(source).unwrap();
        std::fs::remove_dir(dir).unwrap();
    }

    #[test]
    fn conversion_requires_the_exact_current_council_source_and_complete_decision() {
        let dir = manual_test_dir("proposal-source");
        std::fs::create_dir_all(&dir).unwrap();
        let source = dir.join("council.json");
        let manual = dir.join("manual-tasks.json");
        let council = approved_council("Conta local de teste", PANEL_DECISION_REFERENCE);
        let proposal = &council.proposals[0];
        assert!(from_proposal_at(&manual, &source, proposal, 103).is_err(), "a caller's object alone is not the canonical approval");
        std::fs::write(&source, council.encode().unwrap()).unwrap();
        let mut changed = proposal.clone();
        changed.title = "Título diferente do aprovado".into();
        assert!(from_proposal_at(&manual, &source, &changed, 103).is_err());
        let mut wrong_id = proposal.clone();
        wrong_id.id = "another-proposal".into();
        assert!(from_proposal_at(&manual, &source, &wrong_id, 103).is_err());
        assert!(from_proposal_at(&manual, &source, proposal, 101).is_err(), "approval in the future cannot start a task");
        let mut invalid = serde_json::to_value(&council).unwrap();
        invalid["proposals"][0]["decisions"][0]["confirmed"] = false.into();
        let invalid_text = invalid.to_string();
        std::fs::write(&source, &invalid_text).unwrap();
        assert!(from_proposal_at(&manual, &source, proposal, 103).is_err());
        assert_eq!(std::fs::read_to_string(&source).unwrap(), invalid_text);
        assert!(!manual.exists());
        std::fs::remove_file(source).unwrap();
        std::fs::remove_dir(dir).unwrap();
    }

    #[test]
    fn legacy_human_approval_is_retained_and_identified_as_legacy() {
        let dir = manual_test_dir("proposal-legacy");
        std::fs::create_dir_all(&dir).unwrap();
        let source = dir.join("council.json");
        let manual = dir.join("manual-tasks.json");
        let council = approved_council("Usuário", PANEL_DECISION_REFERENCE);
        std::fs::write(&source, council.encode().unwrap()).unwrap();
        from_proposal_at(&manual, &source, &council.proposals[0], 103).unwrap();
        let text = std::fs::read_to_string(&manual).unwrap();
        let (_, links) = manual_document(Some(&text)).unwrap();
        assert!(links[0].legacy_author());
        assert_eq!(links[0].decision.author, "Usuário");
        std::fs::remove_file(source).unwrap();
        std::fs::remove_file(manual).unwrap();
        std::fs::remove_dir(dir).unwrap();
    }

    #[test]
    fn proposal_links_are_not_discarded_when_an_existing_document_is_invalid() {
        let dir = manual_test_dir("proposal-link-invalid");
        std::fs::create_dir_all(&dir).unwrap();
        let source = dir.join("council.json");
        let manual = dir.join("manual-tasks.json");
        let council = approved_council("Conta local de teste", PANEL_DECISION_REFERENCE);
        std::fs::write(&source, council.encode().unwrap()).unwrap();
        let id = from_proposal_at(&manual, &source, &council.proposals[0], 103).unwrap();
        let valid = std::fs::read_to_string(&manual).unwrap();
        let mut invalid: serde_json::Value = serde_json::from_str(&valid).unwrap();
        invalid["proposal_links"][0]["proposal_id"] = "another-proposal".into();
        let original = invalid.to_string();
        std::fs::write(&manual, &original).unwrap();
        assert!(manual_toggle_at(&manual, &id, 104).is_err());
        assert!(manual_create_at(&manual, "Não apagar o vínculo", 104).is_err());
        assert!(from_proposal_at(&manual, &source, &council.proposals[0], 104).is_err());
        assert_eq!(std::fs::read_to_string(&manual).unwrap(), original);
        std::fs::remove_file(source).unwrap();
        std::fs::remove_file(manual).unwrap();
        std::fs::remove_dir(dir).unwrap();
    }

    #[test]
    fn concurrent_conversions_of_the_same_proposal_keep_one_task() {
        let dir = manual_test_dir("proposal-writers");
        std::fs::create_dir_all(&dir).unwrap();
        let source = dir.join("council.json");
        let manual = dir.join("manual-tasks.json");
        let council = approved_council("Conta local de teste", PANEL_DECISION_REFERENCE);
        std::fs::write(&source, council.encode().unwrap()).unwrap();
        let workers: Vec<_> = (0..4).map(|_| {
            let source = source.clone();
            let manual = manual.clone();
            let proposal = council.proposals[0].clone();
            std::thread::spawn(move || from_proposal_at(&manual, &source, &proposal, 103).unwrap())
        }).collect();
        let ids: BTreeSet<_> = workers.into_iter().map(|worker| worker.join().unwrap()).collect();
        assert_eq!(ids.len(), 1);
        let (board, links) = manual_document(Some(&std::fs::read_to_string(&manual).unwrap())).unwrap();
        assert_eq!(board.tasks.len(), 1);
        assert_eq!(links.len(), 1);
        std::fs::remove_file(source).unwrap();
        std::fs::remove_file(manual).unwrap();
        std::fs::remove_dir(dir).unwrap();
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
