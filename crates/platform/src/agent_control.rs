//! Opt-in delivery to the Codex backend that already owns a session.
//!
//! `codex app-server proxy` connects to its existing control socket; this module never launches
//! an app-server, resumes a thread, takes a writer lock, invokes a shell, or edits a transcript.
//! Only a correlated server acknowledgment is reported as delivered. The caller runs this off
//! the UI thread and supplies the explicitly configured, trusted installed Codex CLI path.
use serde::Deserialize;
use serde_json::json;
use smooth_core::sessions::{self, Provider, Session};
use std::io::{self, BufRead, BufReader, Write};
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

const MAX_PROMPT_BYTES: usize = 8 * 1024;
const MAX_LINE_BYTES: usize = 512 * 1024;
const MAX_TOTAL_BYTES: usize = 2 * 1024 * 1024;
const MAX_MESSAGES: usize = 256;
const TIMEOUT: Duration = Duration::from_secs(12);
const OBSERVE_PAGE_SIZE: usize = 8;
const OBSERVE_MAX_PAGES: usize = 4;
const MAX_CURSOR_BYTES: usize = 2048;
const INTERRUPT_POLLS: usize = 8;
const INTERRUPT_INTERVAL: Duration = Duration::from_millis(400);

// Official proxy: openai/codex codex-rs/cli/src/app_server_proxy.rs only relays an
// existing control socket. It does not create that owner or repair Windows transports.
// Microsoft defines 10050 as WSAENETDOWN, not "session missing" or a JSON-RPC error:
// https://learn.microsoft.com/windows/win32/winsock/windows-sockets-error-codes-2
// Keep stderr discarded: a child exit code/closed pipe cannot establish that socket error.
fn proxy_start_failure(error: &io::Error) -> String {
    match error.raw_os_error() {
        Some(10050) => "O Windows retornou 10050 (WSAENETDOWN) ao iniciar o proxy: o subsistema de sockets não está disponível. O Anton não pode reparar esse transporte nem confirmar o servidor da sessão por outro caminho. Nenhum envio foi tentado.".into(),
        Some(2 | 3) => "O Windows não encontrou o proxy no caminho configurado. Se o Codex foi atualizado, selecione o codex.exe atual da mesma instalação que mantém a sessão aberta. Nenhum envio foi tentado.".into(),
        Some(5) => "O Windows recusou a abertura do proxy oficial do Codex (código 5). Confira o caminho e a permissão da instalação selecionada. Nenhum envio foi tentado.".into(),
        Some(code) => format!("Não foi possível abrir o proxy oficial do Codex (código Windows {code}). Confira a instalação selecionada e seu suporte ao canal de controle existente. Nenhum envio foi tentado."),
        None => "Não foi possível abrir o proxy oficial do Codex. Confira o executável da instalação que mantém a sessão e o suporte ao canal de controle existente. Nenhum envio foi tentado.".into(),
    }
}

fn response_failure(error: mpsc::RecvTimeoutError) -> &'static str {
    match error {
        mpsc::RecvTimeoutError::Disconnected => "O canal de respostas do proxy oficial encerrou sem confirmação válida. Confira o codex.exe da instalação que mantém a sessão e a disponibilidade de seu canal de controle. A causa de socket não foi confirmada nesta tentativa; nenhum servidor alternativo foi iniciado. Não repita automaticamente.",
        mpsc::RecvTimeoutError::Timeout => "O proxy oficial do Codex não confirmou o pedido dentro do prazo. O estado do recebimento permanece desconhecido; confira a sessão no próprio Codex antes de repetir. Nenhum servidor alternativo foi iniciado.",
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Delivery {
    /// Accepted by this existing backend, not a claim that the requested work is complete.
    Delivered { turn_id: String, steered: bool },
    Unsupported(&'static str),
    /// A write was attempted but a matching receipt was never obtained.
    Uncertain(String),
    Failed(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dispatch {
    /// Consent covers a new turn only. Never convert it to a steer.
    Start,
    /// Consent covers guiding the active turn only. Never start afterwards.
    Guide,
    /// Explicit dual consent: steer a live turn or start tests only when idle.
    TestsOnly,
    /// A short status request can ask the loaded session in either state.
    Status,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TurnState {
    Running,
    Completed,
    Failed,
    Interrupted,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TurnObservation {
    pub turn_id: String,
    pub state: TurnState,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InterruptOutcome {
    /// The requested turn explicitly reached `interrupted` after the interrupt request.
    ConfirmedInterrupted,
    /// An explicit terminal state, without attributing it to this interrupt request.
    EndedOtherwise(TurnState),
    /// The interrupt may have been accepted. Never repeat it automatically.
    Uncertain(String),
    /// Validation or read-only preflight failed before any interrupt was attempted.
    Refused(String),
}

#[derive(Debug, Default, Deserialize)]
struct Envelope {
    #[serde(default, deserialize_with = "numeric_id")]
    id: Option<u64>,
    result: Option<RpcResult>,
    error: Option<RpcError>,
}
fn numeric_id<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<Option<u64>, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Id {
        Number(u64),
        Other(serde::de::IgnoredAny),
    }
    Ok(match Id::deserialize(deserializer)? { Id::Number(value) => Some(value), Id::Other(_) => None })
}
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RpcResult {
    thread: Option<ThreadSummary>,
    #[serde(default)]
    data: Vec<TurnSummary>,
    turn: Option<TurnSummary>,
    turn_id: Option<String>,
    next_cursor: Option<String>,
}
#[derive(Debug, Default, Deserialize)]
struct RpcError {
    code: i64,
}
#[derive(Debug, Default, Deserialize)]
struct ThreadSummary {
    id: String,
    status: Option<ThreadStatus>,
}
#[derive(Debug, Default, Deserialize)]
struct ThreadStatus {
    #[serde(rename = "type")]
    kind: String,
}
#[derive(Debug, Default, Deserialize)]
struct TurnSummary {
    id: String,
    status: String,
}

/// Bounded JSONL framing, including a bound on a line without a terminating newline.
fn line(reader: &mut impl BufRead, remaining: &mut usize) -> io::Result<Option<Vec<u8>>> {
    let mut out = Vec::new();
    loop {
        let available = reader.fill_buf()?;
        if available.is_empty() {
            return if out.is_empty() { Ok(None) } else { Err(io::ErrorKind::UnexpectedEof.into()) };
        }
        let count = available.iter().position(|b| *b == b'\n').map_or(available.len(), |n| n + 1);
        if count > *remaining || out.len().saturating_add(count) > MAX_LINE_BYTES {
            return Err(io::ErrorKind::InvalidData.into());
        }
        out.extend_from_slice(&available[..count]);
        reader.consume(count);
        *remaining -= count;
        if out.last() == Some(&b'\n') {
            return Ok(Some(out));
        }
    }
}

struct Proxy {
    child: Arc<Mutex<Child>>,
    input: Option<ChildStdin>,
    replies: Receiver<Envelope>,
    reader: Option<thread::JoinHandle<()>>,
    watchdog: Option<thread::JoinHandle<()>>,
    finished: Option<mpsc::SyncSender<()>>,
    deadline: Instant,
}
impl Drop for Proxy {
    fn drop(&mut self) {
        // Closing/killing this short-lived proxy does not stop the existing daemon or its turn.
        self.input.take();
        if let Some(finished) = self.finished.take() {
            let _ = finished.try_send(());
        }
        if let Ok(mut child) = self.child.lock() {
            let _ = child.kill();
            let _ = child.wait();
        }
        if let Some(reader) = self.reader.take() {
            let _ = reader.join();
        }
        if let Some(watchdog) = self.watchdog.take() {
            let _ = watchdog.join();
        }
    }
}
impl Proxy {
    fn connect(cli: &Path) -> Result<Self, String> {
        if !cli.is_absolute() || !cli.file_name().and_then(|s| s.to_str()).is_some_and(|s| s.eq_ignore_ascii_case("codex.exe")) || !cli.is_file() {
            return Err("Configure o caminho absoluto do codex.exe instalado.".into());
        }
        let mut child = Command::new(cli)
            .args(["app-server", "proxy"])
            .creation_flags(0x08000000) // CREATE_NO_WINDOW; no shell or raw command-line assembly.
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null()) // Never retain private server output, account details or logs.
            .spawn()
            .map_err(|error| proxy_start_failure(&error))?;
        let input = child.stdin.take();
        let Some(output) = child.stdout.take() else {
            let _ = child.kill();
            let _ = child.wait();
            return Err("A conexão local do Codex não disponibilizou respostas.".into());
        };
        let (tx, replies) = mpsc::sync_channel(16);
        let reader = thread::spawn(move || {
            let mut output = BufReader::new(output);
            let mut remaining = MAX_TOTAL_BYTES;
            for _ in 0..MAX_MESSAGES {
                let Ok(Some(bytes)) = line(&mut output, &mut remaining) else { break };
                // Unknown fields (messages, prompts, items, tools) are skipped, not retained.
                let Ok(response) = serde_json::from_slice::<Envelope>(&bytes) else { break };
                if response.id.is_some() && (response.result.is_some() || response.error.is_some()) && tx.try_send(response).is_err() {
                    break;
                }
            }
        });
        let child = Arc::new(Mutex::new(child));
        let timed_child = Arc::clone(&child);
        let (finished, done) = mpsc::sync_channel(1);
        let watchdog = thread::spawn(move || {
            if done.recv_timeout(TIMEOUT).is_err() {
                if let Ok(mut child) = timed_child.lock() {
                    // Also unblocks a stalled pipe write; this is the proxy, never its daemon.
                    let _ = child.kill();
                }
            }
        });
        Ok(Self { child, input, replies, reader: Some(reader), watchdog: Some(watchdog), finished: Some(finished), deadline: Instant::now() + TIMEOUT })
    }
    fn write(&mut self, value: serde_json::Value) -> Result<(), String> {
        let input = self.input.as_mut().ok_or_else(|| "A conexão local foi encerrada.".to_string())?;
        serde_json::to_writer(&mut *input, &value).map_err(|_| "Falha ao transmitir ao Codex.".to_string())?;
        input.write_all(b"\n").and_then(|_| input.flush()).map_err(|_| "O canal do proxy foi interrompido durante a transmissão. O recebimento não foi confirmado; não repita automaticamente.".to_string())
    }
    fn request(&mut self, id: u64, method: &str, params: serde_json::Value) -> Result<RpcResult, String> {
        self.write(json!({ "id": id, "method": method, "params": params }))?;
        loop {
            let remaining = self.deadline.saturating_duration_since(Instant::now());
            let response = self.replies.recv_timeout(remaining).map_err(|error| response_failure(error).to_string())?;
            if response.id != Some(id) {
                continue;
            }
            if let Some(error) = response.error {
                return Err(format!("O servidor do Codex recusou o pedido (código {}).", error.code));
            }
            return response.result.ok_or_else(|| "O servidor retornou uma resposta sem confirmação.".into());
        }
    }
}

fn valid_turn(id: &str) -> bool {
    !id.is_empty() && id.len() <= 128 && id.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
}
fn thread_state(result: RpcResult, expected_id: &str) -> Result<String, String> {
    let summary = result.thread.ok_or_else(|| "O Codex não confirmou a sessão solicitada.".to_string())?;
    if summary.id != expected_id {
        return Err("A sessão retornada não corresponde ao destino. Nada foi enviado.".into());
    }
    summary.status.map(|s| s.kind).ok_or_else(|| "Esta versão do Codex não informa o estado da sessão.".into())
}
fn deliver(proxy: &mut Proxy, session: &Session, prompt: &str, mode: Dispatch) -> Result<Delivery, String> {
    proxy.request(1, "initialize", json!({
        "clientInfo": { "name": "anton_local", "title": "Anton", "version": env!("CARGO_PKG_VERSION") },
        "capabilities": { "experimentalApi": false }
    }))?;
    proxy.write(json!({ "method": "initialized" }))?;
    let state = thread_state(proxy.request(2, "thread/read", json!({ "threadId": session.id, "includeTurns": false }))?, &session.id)?;
    let input = json!([{ "type": "text", "text": prompt }]);
    match state.as_str() {
        "active" if mode == Dispatch::Start => Err("A sessão já está trabalhando. Mantive a execução atual, sem enviar outra tarefa.".into()),
        "idle" if mode == Dispatch::Guide => Err("O turno já terminou ou está ocioso. A orientação não foi aplicada a tempo.".into()),
        "active" => {
            let turns = proxy.request(3, "thread/turns/list", json!({ "threadId": session.id, "limit": 1, "sortDirection": "desc", "itemsView": "notLoaded" }))?;
            let turn = turns.data.into_iter().find(|turn| turn.status == "inProgress" && valid_turn(&turn.id)).ok_or_else(|| "O turno ativo mudou. Atualize a sessão antes de reenviar.".to_string())?;
            let ack = match proxy.request(4, "turn/steer", json!({ "threadId": session.id, "expectedTurnId": turn.id, "input": input })) {
                Ok(ack) => ack,
                Err(error) => return Ok(Delivery::Uncertain(error)),
            };
            if ack.turn_id.as_deref() != Some(turn.id.as_str()) {
                return Ok(Delivery::Uncertain("O Codex não confirmou o turno esperado.".into()));
            }
            Ok(Delivery::Delivered { turn_id: turn.id, steered: true })
        }
        "idle" => {
            let ack = match proxy.request(4, "turn/start", json!({ "threadId": session.id, "input": input })) {
                Ok(ack) => ack,
                Err(error) => return Ok(Delivery::Uncertain(error)),
            };
            let Some(turn) = ack.turn.filter(|turn| valid_turn(&turn.id) && turn.status == "inProgress") else {
                return Ok(Delivery::Uncertain("O Codex não confirmou o início do turno.".into()));
            };
            Ok(Delivery::Delivered { turn_id: turn.id, steered: false })
        }
        "notLoaded" => Err("A sessão não está carregada neste servidor. Abra-a no Codex; nenhum outro backend foi iniciado.".into()),
        _ => Err("Esta sessão não está disponível para receber instruções agora.".into()),
    }
}

/// Sends exactly once, only after an explicit user action. Never falls back to another process,
/// cloned session, CLI resume, UI keystrokes or a filesystem queue presented as successful delivery.
pub fn send(cli: &Path, session: &Session, prompt: &str, mode: Dispatch) -> Delivery {
    if session.provider != Provider::Codex {
        return Delivery::Unsupported("Envio à sessão existente ainda não integrado para este provedor.");
    }
    if !sessions::uuid(&session.id) || prompt.trim().is_empty() || prompt.len() > MAX_PROMPT_BYTES || prompt.contains('\0') {
        return Delivery::Failed("Destino ou instrução inválidos; limite de 8 KiB por envio.".into());
    }
    match Proxy::connect(cli).and_then(|mut proxy| deliver(&mut proxy, session, prompt, mode)) {
        Ok(result) => result,
        Err(error) => Delivery::Failed(error),
    }
}

fn observation_state(status: &str) -> Result<TurnState, String> {
    match status {
        "inProgress" => Ok(TurnState::Running),
        "completed" => Ok(TurnState::Completed),
        "failed" => Ok(TurnState::Failed),
        "interrupted" => Ok(TurnState::Interrupted),
        _ => Err("O Codex não confirmou um estado de turno reconhecido.".into()),
    }
}

fn observation_page(turns: &[TurnSummary], expected: Option<&str>) -> Result<Option<TurnObservation>, String> {
    if turns.len() > OBSERVE_PAGE_SIZE {
        return Err("A resposta do Codex excedeu o limite de metadados por consulta.".into());
    }
    for (index, turn) in turns.iter().enumerate() {
        if !valid_turn(&turn.id) || turns[..index].iter().any(|previous| previous.id == turn.id) {
            return Err("O Codex retornou identificadores de turno inválidos ou repetidos.".into());
        }
    }
    let selected = if let Some(expected) = expected {
        turns.iter().find(|turn| turn.id == expected)
    } else {
        // A stored, older unfinished marker is not a safe substitute for the current turn.
        // Only the newest turn can be selected implicitly, and every status in this bounded
        // newest-first page must be recognized with exactly one explicit inProgress marker.
        for turn in turns { observation_state(&turn.status)?; }
        let mut active = turns.iter().filter(|turn| turn.status == "inProgress");
        let selected = active.next();
        if active.next().is_some() || selected.is_none()
            || selected.map(|turn| turn.id.as_str()) != turns.first().map(|turn| turn.id.as_str()) {
            return Err("Não confirmei um único turno atual em andamento. Nenhum turno foi escolhido.".into());
        }
        selected
    };
    selected.map(|turn| Ok(TurnObservation {
        turn_id: turn.id.clone(), state: observation_state(&turn.status)?,
    })).transpose()
}

fn observation_params(thread_id: &str, cursor: Option<&str>) -> serde_json::Value {
    let mut params = json!({ "threadId": thread_id, "limit": OBSERVE_PAGE_SIZE,
        "sortDirection": "desc", "itemsView": "notLoaded" });
    if let Some(cursor) = cursor { params["cursor"] = json!(cursor); }
    params
}

/// Reads the exact turn's explicit status over the existing official proxy, without resuming
/// or subscribing to a conversation. No prompt, item, result or private error is retained.
/// `None` binds only the single, newest explicit in-progress turn. `Some` never switches to
/// another turn: an older id outside 4 pages of 8 metadata records remains unknown.
/// A completed turn is not evidence that its task, tests or requested delivery succeeded.
pub fn observe(cli: &Path, thread_id: &str, turn_id: Option<&str>) -> Result<TurnObservation, String> {
    if !sessions::uuid(thread_id) || turn_id.is_some_and(|id| !valid_turn(id)) {
        return Err("Sessão ou turno inválidos para acompanhamento.".into());
    }
    let mut proxy = Proxy::connect(cli)?;
    proxy.request(1, "initialize", json!({
        "clientInfo": { "name": "anton_local", "title": "Anton", "version": env!("CARGO_PKG_VERSION") },
        "capabilities": { "experimentalApi": false }
    }))?;
    proxy.write(json!({ "method": "initialized" }))?;
    let runtime = thread_state(proxy.request(2, "thread/read", json!({
        "threadId": thread_id, "includeTurns": false
    }))?, thread_id)?;
    let mut cursor: Option<String> = None;
    let mut visited = Vec::new();
    for page in 0..OBSERVE_MAX_PAGES {
        let result = proxy.request(3 + page as u64, "thread/turns/list", observation_params(thread_id, cursor.as_deref()))?;
        if let Some(observation) = observation_page(&result.data, turn_id)? {
            if observation.state == TurnState::Running && runtime != "active" {
                return Err("O turno aparece em andamento, mas o servidor não confirmou a execução atual.".into());
            }
            return Ok(observation);
        }
        // Implicit selection is restricted to the current newest page, never older history.
        if turn_id.is_none() { break; }
        let Some(next) = result.next_cursor else { break };
        if next.is_empty() || next.len() > MAX_CURSOR_BYTES || next.chars().any(char::is_control)
            || visited.iter().any(|previous| previous == &next) {
            return Err("O Codex não confirmou uma paginação válida de metadados.".into());
        }
        visited.push(next.clone());
        cursor = Some(next);
    }
    Err("O turno solicitado não foi confirmado no limite de consulta. Estado desconhecido.".into())
}

// A small protocol boundary also lets source tests exercise the actual cancellation flow
// without launching a CLI, sleeping, or connecting to an agent.
trait InterruptConnection {
    fn request(&mut self, id: u64, method: &str, params: serde_json::Value) -> Result<RpcResult, String>;
    fn initialized(&mut self) -> Result<(), String>;
    fn wait_for_effect(&mut self) -> bool;
}
impl InterruptConnection for Proxy {
    fn request(&mut self, id: u64, method: &str, params: serde_json::Value) -> Result<RpcResult, String> {
        Proxy::request(self, id, method, params)
    }
    fn initialized(&mut self) -> Result<(), String> {
        self.write(json!({ "method": "initialized" }))
    }
    fn wait_for_effect(&mut self) -> bool {
        let remaining = self.deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() { return false; }
        thread::sleep(INTERRUPT_INTERVAL.min(remaining));
        Instant::now() < self.deadline
    }
}

fn interrupt_protocol(connection: &mut impl InterruptConnection, thread_id: &str, turn_id: &str) -> InterruptOutcome {
    let preflight = (|| -> Result<TurnObservation, String> {
        connection.request(1, "initialize", json!({
            "clientInfo": { "name": "anton_local", "title": "Anton", "version": env!("CARGO_PKG_VERSION") },
            "capabilities": { "experimentalApi": false }
        }))?;
        connection.initialized()?;
        let runtime = thread_state(connection.request(2, "thread/read", json!({
            "threadId": thread_id, "includeTurns": false
        }))?, thread_id)?;
        let page = connection.request(3, "thread/turns/list", observation_params(thread_id, None))?;
        let exact = observation_page(&page.data, Some(turn_id))?
            .ok_or_else(|| "O turno solicitado não foi confirmado. Nenhuma interrupção enviada.".to_string())?;
        if exact.state == TurnState::Running {
            let active = observation_page(&page.data, None)?
                .ok_or_else(|| "Não há turno ativo confirmado para interromper.".to_string())?;
            if runtime != "active" || active.turn_id != turn_id {
                return Err("O turno ativo mudou ou não está confirmado neste servidor. Nenhuma interrupção enviada.".into());
            }
        }
        Ok(exact)
    })();
    let before = match preflight {
        Ok(before) => before,
        Err(error) => return InterruptOutcome::Refused(error),
    };
    if before.state != TurnState::Running { return InterruptOutcome::EndedOtherwise(before.state); }
    // One attempt only, addressed to the reviewed turn. A newer turn is never substituted.
    if connection.request(4, "turn/interrupt", json!({ "threadId": thread_id, "turnId": turn_id })).is_err() {
        return InterruptOutcome::Uncertain("Interrupção solicitada sem confirmação de recebimento ou efeito. Confira esse turno no Codex antes de repetir.".into());
    }
    for poll in 0..INTERRUPT_POLLS {
        if poll > 0 && !connection.wait_for_effect() { break; }
        let page = match connection.request(5 + poll as u64, "thread/turns/list", observation_params(thread_id, None)) {
            Ok(page) => page,
            Err(_) => return InterruptOutcome::Uncertain("O Codex recebeu o pedido, mas não confirmei o efeito no turno solicitado. Não haverá repetição automática.".into()),
        };
        let exact = match observation_page(&page.data, Some(turn_id)) {
            Ok(Some(exact)) => exact,
            _ => return InterruptOutcome::Uncertain("O estado do turno solicitado não foi confirmado após o pedido. O Anton não enviou pedido para outro turno.".into()),
        };
        match exact.state {
            TurnState::Interrupted => return InterruptOutcome::ConfirmedInterrupted,
            TurnState::Completed | TurnState::Failed => return InterruptOutcome::EndedOtherwise(exact.state),
            TurnState::Running => {}
        }
    }
    InterruptOutcome::Uncertain("O pedido foi recebido, mas o turno ainda não confirmou interrupção no prazo de consulta. Não haverá repetição automática.".into())
}

/// Interrupts only the explicitly reviewed thread and turn, never its process or a successor
/// turn. Read-only preflight must confirm that exact, single active turn before the one write.
/// The correlated empty RPC receipt is insufficient: success requires the same turn's explicit
/// `interrupted` metadata. A terminal status is not rollback of already completed side effects.
/// This runs off the UI thread and retains no prompt, item, output or private error details.
pub fn interrupt(cli: &Path, thread_id: &str, turn_id: &str) -> InterruptOutcome {
    if !sessions::uuid(thread_id) || !valid_turn(turn_id) {
        return InterruptOutcome::Refused("Sessão ou turno inválidos para interrupção.".into());
    }
    match Proxy::connect(cli) {
        Ok(mut proxy) => interrupt_protocol(&mut proxy, thread_id, turn_id),
        Err(error) => InterruptOutcome::Refused(error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn transport_diagnostics_distinguish_closed_channel_from_timeout_without_inventing_10050() {
        let closed = response_failure(mpsc::RecvTimeoutError::Disconnected);
        let timeout = response_failure(mpsc::RecvTimeoutError::Timeout);
        assert!(closed.contains("encerrou") && closed.contains("causa de socket não foi confirmada"));
        assert!(timeout.contains("prazo") && timeout.contains("desconhecido"));
        assert!(!closed.contains("10050") && !timeout.contains("10050"));
        assert_ne!(closed, timeout);
    }
    #[test]
    fn start_errors_keep_only_actual_os_codes_and_never_private_error_details() {
        let error = io::Error::other("private path, credential and session details");
        assert!(!proxy_start_failure(&error).contains("private"));
        assert!(proxy_start_failure(&io::Error::from_raw_os_error(10050)).contains("10050 (WSAENETDOWN)"));
        for code in [2, 3, 5, 1] {
            assert!(!proxy_start_failure(&io::Error::from_raw_os_error(code)).contains("10050"));
        }
        assert!(proxy_start_failure(&io::Error::from_raw_os_error(2)).contains("mesma instalação"));
    }
    #[test]
    fn ignores_history_and_requires_exact_destination_metadata() {
        let response: Envelope = serde_json::from_str(r#"{"id":2,"result":{"thread":{"id":"00112233-4455-6677-8899-aabbccddeeff","status":{"type":"idle"},"turns":[{"secret":"not retained"}]}}}"#).unwrap();
        assert_eq!(thread_state(response.result.unwrap(), "00112233-4455-6677-8899-aabbccddeeff"), Ok("idle".into()));
        assert!(thread_state(RpcResult { thread: Some(ThreadSummary { id: "other".into(), status: None }), ..Default::default() }, "expected").is_err());
    }
    #[test]
    fn unterminated_or_oversized_frames_fail_before_unbounded_allocation() {
        let mut remaining = 8;
        assert!(line(&mut io::Cursor::new(b"123456789"), &mut remaining).is_err());
        let mut remaining = 8;
        assert!(line(&mut io::Cursor::new(b"{}"), &mut remaining).is_err());
        let mut remaining = 8;
        assert_eq!(line(&mut io::Cursor::new(b"{}\n"), &mut remaining).unwrap(), Some(b"{}\n".to_vec()));
    }

    fn turn(id: &str, status: &str) -> TurnSummary {
        TurnSummary { id: id.into(), status: status.into() }
    }

    #[test]
    fn observes_only_the_exact_turn_and_never_substitutes_the_latest_one() {
        let turns = [turn("new", "inProgress"), turn("wanted", "completed")];
        assert_eq!(observation_page(&turns, Some("wanted")).unwrap(), Some(TurnObservation {
            turn_id: "wanted".into(), state: TurnState::Completed,
        }));
        assert_eq!(observation_page(&turns, Some("missing")).unwrap(), None);
        assert_eq!(observation_page(&turns, None).unwrap(), Some(TurnObservation {
            turn_id: "new".into(), state: TurnState::Running,
        }));
    }

    #[test]
    fn implicit_observation_refuses_absent_ambiguous_and_older_unfinished_turns() {
        for turns in [vec![], vec![turn("done", "completed")],
            vec![turn("a", "inProgress"), turn("b", "inProgress")],
            vec![turn("new", "completed"), turn("old", "inProgress")],
            vec![turn("a", "unknown")]] {
            assert!(observation_page(&turns, None).is_err());
        }
    }

    #[test]
    fn explicit_status_never_infers_success_from_missing_or_unknown_metadata() {
        for (wire, state) in [("inProgress", TurnState::Running), ("completed", TurnState::Completed),
            ("failed", TurnState::Failed), ("interrupted", TurnState::Interrupted)] {
            assert_eq!(observation_page(&[turn("exact", wire)], Some("exact")).unwrap().unwrap().state, state);
        }
        assert!(observation_page(&[turn("exact", "")], Some("exact")).is_err());
        assert!(observation_page(&[turn("exact", "cancelled")], Some("exact")).is_err());
        assert!(observation_page(&[turn("same", "completed"), turn("same", "failed")], Some("same")).is_err());
        assert!(observation_page(&[turn("bad/id", "completed")], Some("bad/id")).is_err());
    }

    #[test]
    fn observer_requests_only_bounded_metadata_and_discards_private_fields() {
        let params = observation_params("thread", Some("opaque"));
        assert_eq!(params["itemsView"], "notLoaded");
        assert_eq!(params["sortDirection"], "desc");
        assert_eq!(params["limit"], OBSERVE_PAGE_SIZE);
        assert_eq!(params["cursor"], "opaque");
        assert_eq!(params.as_object().unwrap().len(), 5);
        let response: Envelope = serde_json::from_str(r#"{"id":3,"result":{"data":[{"id":"exact","status":"failed","items":[{"content":"private-item"}],"error":{"message":"private-error"}}],"nextCursor":null,"output":"private-output"}}"#).unwrap();
        let debug = format!("{response:?}");
        assert!(!debug.contains("private-"));
        assert_eq!(observation_page(&response.result.unwrap().data, Some("exact")).unwrap().unwrap().state, TurnState::Failed);
        let oversized: Vec<_> = (0..=OBSERVE_PAGE_SIZE).map(|i| turn(&format!("turn-{i}"), "completed")).collect();
        assert!(observation_page(&oversized, Some("turn-0")).is_err());
    }

    #[test]
    fn invalid_observer_identifiers_are_rejected_before_any_connection() {
        let missing = Path::new("not-a-cli");
        assert!(observe(missing, "invalid", None).unwrap_err().contains("inválidos"));
        assert!(observe(missing, "00112233-4455-6677-8899-aabbccddeeff", Some("bad/id")).unwrap_err().contains("inválidos"));
    }

    struct InterruptFixture {
        replies: std::collections::VecDeque<(&'static str, Result<RpcResult, String>)>,
        calls: Vec<(u64, String, serde_json::Value)>,
        waits: usize,
    }
    impl InterruptFixture {
        fn new(replies: Vec<(&'static str, Result<RpcResult, String>)>) -> Self {
            Self { replies: replies.into(), calls: Vec::new(), waits: 0 }
        }
        fn interrupts(&self) -> usize { self.calls.iter().filter(|(_, method, _)| method == "turn/interrupt").count() }
    }
    impl InterruptConnection for InterruptFixture {
        fn request(&mut self, id: u64, method: &str, params: serde_json::Value) -> Result<RpcResult, String> {
            self.calls.push((id, method.into(), params));
            let (expected, reply) = self.replies.pop_front().expect("unexpected protocol request");
            assert_eq!(method, expected);
            reply
        }
        fn initialized(&mut self) -> Result<(), String> {
            self.calls.push((0, "initialized".into(), json!({})));
            Ok(())
        }
        fn wait_for_effect(&mut self) -> bool { self.waits += 1; true }
    }
    const THREAD: &str = "00112233-4455-6677-8899-aabbccddeeff";
    fn interrupt_preflight(turns: Vec<TurnSummary>) -> Vec<(&'static str, Result<RpcResult, String>)> {
        vec![
            ("initialize", Ok(RpcResult::default())),
            ("thread/read", Ok(RpcResult { thread: Some(ThreadSummary { id: THREAD.into(),
                status: Some(ThreadStatus { kind: "active".into() }) }), ..Default::default() })),
            ("thread/turns/list", Ok(RpcResult { data: turns, ..Default::default() })),
        ]
    }

    #[test]
    fn interrupt_requires_the_exact_turn_effect_after_one_acknowledged_request() {
        let mut script = interrupt_preflight(vec![turn("target", "inProgress")]);
        script.extend([
            ("turn/interrupt", Ok(RpcResult::default())),
            ("thread/turns/list", Ok(RpcResult { data: vec![turn("target", "inProgress")], ..Default::default() })),
            ("thread/turns/list", Ok(RpcResult { data: vec![turn("new", "inProgress"), turn("target", "interrupted")], ..Default::default() })),
        ]);
        let mut connection = InterruptFixture::new(script);
        assert_eq!(interrupt_protocol(&mut connection, THREAD, "target"), InterruptOutcome::ConfirmedInterrupted);
        assert_eq!(connection.interrupts(), 1);
        assert_eq!(connection.waits, 1);
        assert!(connection.replies.is_empty());
        let (_, _, params) = connection.calls.iter().find(|(_, method, _)| method == "turn/interrupt").unwrap();
        assert_eq!(params, &json!({ "threadId": THREAD, "turnId": "target" }));
        assert!(connection.calls.iter().all(|(_, method, _)| matches!(method.as_str(),
            "initialize" | "initialized" | "thread/read" | "thread/turns/list" | "turn/interrupt")));
        assert!(connection.calls.iter().filter(|(_, method, _)| method == "thread/turns/list")
            .all(|(_, _, params)| params["itemsView"] == "notLoaded"));
        let mut ids: Vec<_> = connection.calls.iter().map(|(id, _, _)| *id).collect();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), connection.calls.len());
    }

    #[test]
    fn interrupt_refuses_unknown_ambiguous_or_replaced_active_turns_without_writing() {
        for turns in [vec![turn("other", "inProgress")],
            vec![turn("other", "inProgress"), turn("target", "inProgress")],
            vec![turn("target", "unrecognized")]] {
            let mut connection = InterruptFixture::new(interrupt_preflight(turns));
            assert!(matches!(interrupt_protocol(&mut connection, THREAD, "target"), InterruptOutcome::Refused(_)));
            assert_eq!(connection.interrupts(), 0);
        }
        let mut script = interrupt_preflight(vec![turn("target", "inProgress")]);
        script[1] = ("thread/read", Ok(RpcResult { thread: Some(ThreadSummary {
            id: "a-different-thread".into(), status: Some(ThreadStatus { kind: "active".into() }),
        }), ..Default::default() }));
        let mut connection = InterruptFixture::new(script);
        assert!(matches!(interrupt_protocol(&mut connection, THREAD, "target"), InterruptOutcome::Refused(_)));
        assert_eq!(connection.interrupts(), 0);
        let mut script = interrupt_preflight(vec![turn("target", "inProgress")]);
        script[1] = ("thread/read", Ok(RpcResult { thread: Some(ThreadSummary {
            id: THREAD.into(), status: Some(ThreadStatus { kind: "idle".into() }),
        }), ..Default::default() }));
        let mut connection = InterruptFixture::new(script);
        assert!(matches!(interrupt_protocol(&mut connection, THREAD, "target"), InterruptOutcome::Refused(_)));
        assert_eq!(connection.interrupts(), 0);
    }

    #[test]
    fn terminal_turns_are_not_claimed_as_cancelled_by_this_action() {
        for state in [TurnState::Completed, TurnState::Failed, TurnState::Interrupted] {
            let wire = match state { TurnState::Completed => "completed", TurnState::Failed => "failed", _ => "interrupted" };
            let mut connection = InterruptFixture::new(interrupt_preflight(vec![turn("target", wire)]));
            assert_eq!(interrupt_protocol(&mut connection, THREAD, "target"), InterruptOutcome::EndedOtherwise(state));
            assert_eq!(connection.interrupts(), 0);
        }
        let mut script = interrupt_preflight(vec![turn("target", "inProgress")]);
        script.extend([("turn/interrupt", Ok(RpcResult::default())),
            ("thread/turns/list", Ok(RpcResult { data: vec![turn("target", "completed")], ..Default::default() }))]);
        let mut connection = InterruptFixture::new(script);
        assert_eq!(interrupt_protocol(&mut connection, THREAD, "target"), InterruptOutcome::EndedOtherwise(TurnState::Completed));
        assert_eq!(connection.interrupts(), 1);
    }

    #[test]
    fn uncertain_interrupts_are_never_repeated_or_applied_to_a_successor() {
        let mut script = interrupt_preflight(vec![turn("target", "inProgress")]);
        script.push(("turn/interrupt", Err("synthetic lost receipt".into())));
        let mut connection = InterruptFixture::new(script);
        assert!(matches!(interrupt_protocol(&mut connection, THREAD, "target"), InterruptOutcome::Uncertain(_)));
        assert_eq!(connection.interrupts(), 1);
        let mut script = interrupt_preflight(vec![turn("target", "inProgress")]);
        script.extend([("turn/interrupt", Ok(RpcResult::default())),
            ("thread/turns/list", Ok(RpcResult { data: vec![turn("successor", "interrupted")], ..Default::default() }))]);
        let mut connection = InterruptFixture::new(script);
        assert!(matches!(interrupt_protocol(&mut connection, THREAD, "target"), InterruptOutcome::Uncertain(_)));
        assert_eq!(connection.interrupts(), 1);
    }

    #[test]
    fn interrupt_polling_is_bounded_and_invalid_ids_never_connect() {
        let mut script = interrupt_preflight(vec![turn("target", "inProgress")]);
        script.push(("turn/interrupt", Ok(RpcResult::default())));
        for _ in 0..INTERRUPT_POLLS {
            script.push(("thread/turns/list", Ok(RpcResult { data: vec![turn("target", "inProgress")], ..Default::default() })));
        }
        let mut connection = InterruptFixture::new(script);
        assert!(matches!(interrupt_protocol(&mut connection, THREAD, "target"), InterruptOutcome::Uncertain(_)));
        assert_eq!(connection.interrupts(), 1);
        assert_eq!(connection.waits, INTERRUPT_POLLS - 1);
        assert!(connection.replies.is_empty());
        let missing = Path::new("not-a-cli");
        assert!(matches!(interrupt(missing, "bad-id", "target"), InterruptOutcome::Refused(_)));
        assert!(matches!(interrupt(missing, THREAD, "bad/turn"), InterruptOutcome::Refused(_)));
    }
}
