//! The app's explicit, private council.json. No source scan or external dispatch.
//! Invalid existing data is returned as an error and is never replaced by defaults.
use smooth_core::council::{AgentReview, Board, Choice, HumanDecision, Kind, MAX_BYTES};
use serde::Deserialize;
use std::fs::{self, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

static WRITER: Mutex<()> = Mutex::new(());
static NONCE: AtomicU64 = AtomicU64::new(0);

pub const MAX_REVIEW_FILES: usize = 32;
pub const MAX_REVIEW_BYTES: usize = 64 * 1024;
pub const MAX_INBOX_BYTES: usize = 1024 * 1024;

pub fn path() -> PathBuf { crate::util::data_dir().join("council.json") }
pub fn inbox_path() -> PathBuf { crate::util::data_dir().join("council-reviews") }

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ReviewReceipt {
    proposal_id: String,
    review: AgentReview,
}

fn regular(metadata: &fs::Metadata) -> bool {
    if !metadata.is_file() || metadata.file_type().is_symlink() { return false; }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if metadata.file_attributes() & 0x400 != 0 { return false; }
    }
    true
}

fn directory(path: &Path) -> Result<(), String> {
    for ancestor in path.ancestors() {
        match fs::symlink_metadata(ancestor) {
            Ok(metadata) => {
                let mut redirected = metadata.file_type().is_symlink();
                #[cfg(windows)]
                {
                    use std::os::windows::fs::MetadataExt;
                    redirected |= metadata.file_attributes() & 0x400 != 0;
                }
                if redirected || !metadata.is_dir() { return Err("A pasta do conselho deve ser um diretório local sem redirecionamentos".into()); }
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(_) => return Err("Não foi possível validar a pasta do conselho".into()),
        }
    }
    Ok(())
}

fn bytes(path: &Path) -> Result<Option<Vec<u8>>, String> {
    if let Some(parent) = path.parent() { directory(parent)?; }
    match fs::symlink_metadata(path) {
        Ok(metadata) if !regular(&metadata) => return Err("council.json deve ser um arquivo comum, sem links".into()),
        Ok(metadata) if metadata.len() > MAX_BYTES as u64 => return Err("council.json excede 1 MiB; o arquivo foi preservado".into()),
        Ok(_) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err("Não foi possível consultar council.json; o arquivo foi preservado".into()),
    }
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        // Open a reparse point itself rather than following a replaced path.
        // Deny writes/deletion during this short bounded read.
        options.custom_flags(0x0020_0000).share_mode(1);
    }
    let file = options.open(path).map_err(|_| "council.json está indisponível; aguarde a outra gravação".to_string())?;
    let metadata = file.metadata().map_err(|_| "Não foi possível validar council.json".to_string())?;
    if !regular(&metadata) || metadata.len() > MAX_BYTES as u64 { return Err("council.json inválido ou maior que 1 MiB; arquivo preservado".into()); }
    let mut output = Vec::with_capacity(metadata.len() as usize);
    file.take(MAX_BYTES as u64 + 1).read_to_end(&mut output).map_err(|_| "Falha ao ler council.json; arquivo preservado".to_string())?;
    if output.len() > MAX_BYTES { return Err("council.json excede 1 MiB; arquivo preservado".into()); }
    Ok(Some(output))
}

fn decode(bytes: Option<&[u8]>) -> Result<Board, String> {
    match bytes {
        None => Ok(Board::default()),
        Some(bytes) => {
            let text = std::str::from_utf8(bytes).map_err(|_| "council.json precisa estar em UTF-8; arquivo preservado".to_string())?;
            Board::parse_json(text)
        }
    }
}

pub fn read() -> Result<Board, String> { decode(bytes(&path())?.as_deref()) }

fn receipt(path: &Path, remaining: usize) -> Result<(fs::File, Vec<u8>, ReviewReceipt), String> {
    if let Some(parent) = path.parent() { directory(parent)?; }
    let maximum = MAX_REVIEW_BYTES.min(remaining);
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        options.custom_flags(0x0020_0000).share_mode(1);
    }
    let mut file = options.open(path).map_err(|_| "Um recibo do Conselho está indisponível; aguarde a publicação terminar".to_string())?;
    let metadata = file.metadata().map_err(|_| "Não foi possível validar um recibo do Conselho".to_string())?;
    if !regular(&metadata) || metadata.len() > maximum as u64 {
        return Err("Recibo inválido ou acima dos limites: 64 KiB por arquivo e 1 MiB por leitura".into());
    }
    let mut content = Vec::with_capacity(metadata.len() as usize);
    (&mut file).take(maximum as u64 + 1).read_to_end(&mut content).map_err(|_| "Não foi possível ler um recibo do Conselho".to_string())?;
    if content.len() > maximum { return Err("A publicação do Conselho ultrapassou o limite de leitura".into()); }
    let text = std::str::from_utf8(&content).map_err(|_| "O recibo do Conselho precisa estar em UTF-8".to_string())?;
    let receipt = serde_json::from_str(text.trim_start_matches('\u{feff}'))
        .map_err(|_| "Recibo inválido: use apenas proposal_id e review com autor, provedor, parecer, evidência e referência".to_string())?;
    // Keep the read-only handle until commit, denying writes/deletion on Windows.
    Ok((file, content, receipt))
}

/// Import append-only agent receipts from this app's explicit inbox. Does not
/// accept decisions, dispatch work, delete source receipts, or rewrite on polling
/// when every receipt is already present. An invalid/conflicting batch changes nothing.
pub fn import_reviews() -> Result<Board, String> {
    import_from(&crate::util::data_dir(), crate::util::now())
}

fn import_from(dir: &Path, now: i64) -> Result<Board, String> {
    let _writer = WRITER.lock().map_err(|_| "A gravação anterior do Conselho foi interrompida; reinicie o aplicativo".to_string())?;
    let path = dir.join("council.json");
    let original = bytes(&path)?;
    let mut board = decode(original.as_deref())?;
    let inbox = dir.join("council-reviews");
    directory(&inbox)?;
    let entries = match fs::read_dir(&inbox) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(board),
        Err(_) => return Err("Não foi possível consultar a caixa de pareceres do Conselho".into()),
    };
    let mut paths = Vec::new();
    let mut declared_bytes = 0u64;
    for (index, entry) in entries.enumerate() {
        // Also bound enumeration if unrelated files were left in this own inbox.
        if index >= 128 { return Err("A caixa de pareceres contém mais de 128 entradas; organize os arquivos antes de importar".into()); }
        let entry = entry.map_err(|_| "Não foi possível consultar um recibo do Conselho".to_string())?;
        let path = entry.path();
        if !path.extension().and_then(|value| value.to_str()).is_some_and(|value| value.eq_ignore_ascii_case("json")) { continue; }
        let metadata = fs::symlink_metadata(&path).map_err(|_| "Um recibo mudou durante a leitura; tente atualizar novamente".to_string())?;
        if !regular(&metadata) { return Err("A caixa do Conselho aceita apenas arquivos JSON comuns, sem links ou redirecionamentos".into()); }
        if metadata.len() > MAX_REVIEW_BYTES as u64 { return Err("Um recibo do Conselho excede 64 KiB; nenhuma fonte foi alterada".into()); }
        declared_bytes = declared_bytes.saturating_add(metadata.len());
        if declared_bytes > MAX_INBOX_BYTES as u64 { return Err("A caixa de pareceres excede 1 MiB por leitura; nenhuma fonte foi alterada".into()); }
        paths.push(path);
        if paths.len() > MAX_REVIEW_FILES { return Err("A caixa do Conselho aceita até 32 recibos JSON por leitura; nenhuma fonte foi alterada".into()); }
    }
    paths.sort();
    let mut used_bytes = 0;
    let mut receipts = Vec::with_capacity(paths.len());
    for path in paths {
        let receipt = receipt(&path, MAX_INBOX_BYTES - used_bytes)?;
        used_bytes += receipt.1.len();
        receipts.push(receipt);
    }
    let mut changed = false;
    for (_, _, receipt) in &receipts {
        let mut existing = board.proposals.iter().flat_map(|proposal| proposal.reviews.iter().map(move |review| (&proposal.id, review)))
            .filter(|(_, review)| review.id == receipt.review.id);
        if let Some((proposal_id, review)) = existing.next() {
            if proposal_id != &receipt.proposal_id || review != &receipt.review || existing.next().is_some() {
                return Err("ID de parecer já registrado com conteúdo ou proposta diferente; os registros foram preservados".into());
            }
            continue;
        }
        drop(existing);
        if now <= 0 || now < board.updated_at || receipt.review.at > now { return Err("Datas do parecer e do Conselho inconsistentes; confira o recibo original".into()); }
        board.record_review(&receipt.proposal_id, receipt.review.clone())?;
        if let Some(proposal) = board.proposals.iter_mut().find(|proposal| proposal.id == receipt.proposal_id) { proposal.updated_at = now; }
        board.updated_at = now;
        changed = true;
    }
    if changed {
        let output = board.encode()?;
        write_current(&path, original.as_deref(), &output)?;
    }
    Ok(board)
}

/// Same persistence pattern as core::store/team export: sync a private temporary
/// file then rename it atomically. Use exclusive unique temporaries rather than
/// truncating store::write_atomic's shared .tmp path, and compare the original
/// bytes immediately before replacement to preserve a concurrent external edit.
fn write_current(path: &Path, expected: Option<&[u8]>, output: &str) -> Result<(), String> {
    if output.len() > MAX_BYTES { return Err("O novo council.json excede 1 MiB".into()); }
    let dir = path.parent().ok_or_else(|| "Pasta do conselho inválida".to_string())?;
    directory(dir)?;
    fs::create_dir_all(dir).map_err(|_| "Não foi possível criar a pasta do conselho".to_string())?;
    directory(dir)?;
    let nonce = SystemTime::now().duration_since(UNIX_EPOCH).map_err(|_| "Relógio indisponível".to_string())?.as_nanos();
    let seq = NONCE.fetch_add(1, Ordering::Relaxed);
    let temporary = dir.join(format!(".anton-council-{}-{nonce}-{seq}.tmp", std::process::id()));
    let mut file = OpenOptions::new().write(true).create_new(true).open(&temporary)
        .map_err(|_| "Não foi possível preparar a gravação do conselho".to_string())?;
    let result = (|| -> Result<(), String> {
        file.write_all(output.as_bytes()).map_err(|_| "Falha ao escrever a proposta".to_string())?;
        file.sync_all().map_err(|_| "Falha ao confirmar a gravação da proposta".to_string())?;
        drop(file);
        let current = bytes(path)?;
        if current.as_deref() != expected { return Err("council.json mudou durante a ação; releia o conselho antes de tentar novamente".into()); }
        fs::rename(&temporary, path).map_err(|_| "Não foi possível substituir council.json atomicamente; o original foi preservado".to_string())
    })();
    if result.is_err() {
        // Only the exclusively created temporary belonging to this invocation.
        let _ = fs::remove_file(&temporary);
    }
    result
}

fn update_at(path: &Path, now: i64, change: impl FnOnce(&mut Board, i64) -> Result<(), String>) -> Result<Board, String> {
    let _writer = WRITER.lock().map_err(|_| "A gravação anterior do conselho foi interrompida; reinicie o aplicativo antes de tentar novamente".to_string())?;
    let original = bytes(path)?;
    let mut board = decode(original.as_deref())?;
    if now <= 0 || now < board.updated_at { return Err("O relógio é anterior ao registro do conselho; nenhum dado foi alterado".into()); }
    change(&mut board, now)?;
    board.updated_at = now;
    let output = board.encode()?;
    write_current(path, original.as_deref(), &output)?;
    Ok(board)
}

pub fn create(title: &str, kind: Kind) -> Result<Board, String> {
    let nonce = SystemTime::now().duration_since(UNIX_EPOCH).map_err(|_| "Relógio indisponível".to_string())?.as_nanos();
    let seq = NONCE.fetch_add(1, Ordering::Relaxed);
    let id = format!("proposal-{}-{nonce}-{seq}", std::process::id());
    update_at(&path(), crate::util::now(), |board, now| board.create(&id, title, kind, now))
}

/// Changes local state only. The caller must separately arrange an explicit,
/// supported review dispatch and must not label this state as agent delivery.
pub fn request_review(id: &str) -> Result<Board, String> {
    update_at(&path(), crate::util::now(), |board, now| board.request_review(id, now))
}

pub fn record_review(id: &str, review: AgentReview) -> Result<Board, String> {
    update_at(&path(), crate::util::now(), |board, now| {
        if review.at > now { return Err("A avaliação está no futuro; confirme o recibo original".into()); }
        board.record_review(id, review)?;
        if let Some(proposal) = board.proposals.iter_mut().find(|proposal| proposal.id == id) { proposal.updated_at = now; }
        Ok(())
    })
}

pub fn decide(id: &str, choice: Choice, author: &str, rationale: &str, reference: &str, confirmed: bool) -> Result<Board, String> {
    update_at(&path(), crate::util::now(), |board, now| {
        board.decide(id, HumanDecision { author: author.into(), choice, rationale: rationale.into(), reference: reference.into(), confirmed, at: now })
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use smooth_core::council::Verdict;
    use smooth_core::sessions::Provider;

    fn test_dir(label: &str) -> PathBuf {
        let nonce = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        std::env::temp_dir().join(format!("anton-council-{label}-{}-{nonce}", std::process::id()))
    }

    fn proposal() -> Board {
        let mut board = Board::default();
        board.create("idea-1", "Separar ideias de tarefas", Kind::Idea, 100).unwrap();
        board
    }
    fn published() -> String {
        let review = AgentReview { id: "review-1".into(), author: "Revisor Codex".into(), provider: Provider::Codex, rationale: "Escopo avaliado".into(), evidence: "Diff e requisitos conferidos".into(), reference: "receipt:real-review-1".into(), verdict: Verdict::Revise, at: 101 };
        serde_json::json!({"proposal_id":"idea-1","review":review}).to_string()
    }
    fn prepare(label: &str) -> PathBuf {
        let dir = test_dir(label);
        fs::create_dir_all(dir.join("council-reviews")).unwrap();
        fs::write(dir.join("council.json"), proposal().encode().unwrap()).unwrap();
        dir
    }
    fn remove_test(dir: PathBuf) {
        // Only the unique test fixture directory, created by this test in its container.
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn absent_inbox_is_read_only_and_does_not_create_a_profile() {
        let dir = test_dir("absent-inbox");
        assert_eq!(import_from(&dir, 200).unwrap(), Board::default());
        assert!(!dir.exists());
    }

    #[test]
    fn imported_receipts_are_idempotent_without_polling_rewrites_or_source_deletion() {
        let dir = prepare("idempotent");
        let inbox = dir.join("council-reviews");
        fs::write(inbox.join("a.json"), published()).unwrap();
        fs::write(inbox.join("b.json"), published()).unwrap();
        let imported = import_from(&dir, 200).unwrap();
        assert_eq!(imported.proposals[0].reviews.len(), 1);
        assert!(imported.proposals[0].decisions.is_empty());
        let path = dir.join("council.json");
        let before = fs::read(&path).unwrap();
        let modified = fs::metadata(&path).unwrap().modified().unwrap();
        let mut options = OpenOptions::new();
        options.read(true);
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            // A hidden rewrite would fail while this read-only handle is open.
            options.share_mode(1);
        }
        let held = options.open(&path).unwrap();
        assert_eq!(import_from(&dir, 201).unwrap(), imported);
        assert_eq!(fs::read(&path).unwrap(), before);
        assert_eq!(fs::metadata(&path).unwrap().modified().unwrap(), modified);
        assert_eq!(fs::read_dir(&inbox).unwrap().count(), 2);
        drop(held);
        remove_test(dir);
    }

    #[test]
    fn conflicting_receipt_ids_preserve_the_board_and_all_sources() {
        let dir = prepare("conflicting");
        let inbox = dir.join("council-reviews");
        fs::write(inbox.join("a.json"), published()).unwrap();
        let conflict = published().replace("Escopo avaliado", "Conteúdo diferente");
        fs::write(inbox.join("b.json"), conflict).unwrap();
        let before = fs::read(dir.join("council.json")).unwrap();
        assert!(import_from(&dir, 200).is_err());
        assert_eq!(fs::read(dir.join("council.json")).unwrap(), before);
        assert_eq!(fs::read_dir(inbox).unwrap().count(), 2);
        remove_test(dir);
    }

    #[test]
    fn receipt_envelopes_cannot_import_human_decisions_or_unknown_fields() {
        let dir = prepare("human-decision");
        let mut value: serde_json::Value = serde_json::from_str(&published()).unwrap();
        value["decision"] = serde_json::json!({"choice":"approve","confirmed":true});
        fs::write(dir.join("council-reviews/a.json"), value.to_string()).unwrap();
        let before = fs::read(dir.join("council.json")).unwrap();
        assert!(import_from(&dir, 200).is_err());
        assert_eq!(fs::read(dir.join("council.json")).unwrap(), before);
        remove_test(dir);
    }

    #[test]
    fn inbox_enforces_receipt_count_individual_size_and_total_bytes() {
        let dir = prepare("bounds");
        let inbox = dir.join("council-reviews");
        let before = fs::read(dir.join("council.json")).unwrap();
        for index in 0..=MAX_REVIEW_FILES { fs::write(inbox.join(format!("{index:02}.json")), published()).unwrap(); }
        assert!(import_from(&dir, 200).is_err());
        for entry in fs::read_dir(&inbox).unwrap() { fs::remove_file(entry.unwrap().path()).unwrap(); }
        fs::write(inbox.join("large.json"), vec![b' '; MAX_REVIEW_BYTES + 1]).unwrap();
        assert!(import_from(&dir, 200).is_err());
        fs::remove_file(inbox.join("large.json")).unwrap();
        let mut padded = published();
        padded.push_str(&" ".repeat(MAX_REVIEW_BYTES - padded.len()));
        for index in 0..17 { fs::write(inbox.join(format!("{index:02}.json")), &padded).unwrap(); }
        assert!(import_from(&dir, 200).is_err());
        assert_eq!(fs::read(dir.join("council.json")).unwrap(), before);
        remove_test(dir);
    }

    #[test]
    fn receipt_cannot_add_a_review_after_the_human_final_decision() {
        let dir = prepare("final-decision");
        let inbox = dir.join("council-reviews");
        fs::write(inbox.join("a.json"), published()).unwrap();
        let mut board = import_from(&dir, 200).unwrap();
        board.decide("idea-1", HumanDecision { author: "Titular".into(), choice: Choice::Approve, rationale: "Escolha humana".into(), reference: "human:ui-1".into(), confirmed: true, at: 201 }).unwrap();
        fs::write(dir.join("council.json"), board.encode().unwrap()).unwrap();
        let before = fs::read(dir.join("council.json")).unwrap();
        fs::write(inbox.join("b.json"), published().replace("review-1", "review-2")).unwrap();
        assert!(import_from(&dir, 202).is_err());
        assert_eq!(fs::read(dir.join("council.json")).unwrap(), before);
        remove_test(dir);
    }

    #[test]
    fn invalid_existing_council_is_never_replaced() {
        let dir = test_dir("invalid");
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("council.json");
        fs::write(&path, "{unique invalid user content").unwrap();
        assert!(update_at(&path, 100, |board, now| board.create("p-1", "Proposta", Kind::Idea, now)).is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), "{unique invalid user content");
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 1);
        fs::remove_file(path).unwrap();
        fs::remove_dir(dir).unwrap();
    }

    #[test]
    fn concurrent_external_changes_are_preserved_and_own_temporary_is_removed() {
        let dir = test_dir("compare");
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("council.json");
        fs::write(&path, "external change").unwrap();
        let output = Board::default().encode().unwrap();
        assert!(write_current(&path, Some(b"old version"), &output).is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), "external change");
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 1);
        fs::remove_file(path).unwrap();
        fs::remove_dir(dir).unwrap();
    }
}
