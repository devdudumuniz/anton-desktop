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

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Delivery {
    /// Accepted by this existing backend, not a claim that the requested work is complete.
    Delivered { turn_id: String, steered: bool },
    Unsupported(&'static str),
    Failed(String),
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
            .map_err(|_| "Não foi possível conectar ao servidor local do Codex.".to_string())?;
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
        input.write_all(b"\n").and_then(|_| input.flush()).map_err(|_| "O servidor local do Codex não recebeu o pedido.".to_string())
    }
    fn request(&mut self, id: u64, method: &str, params: serde_json::Value) -> Result<RpcResult, String> {
        self.write(json!({ "id": id, "method": method, "params": params }))?;
        loop {
            let remaining = self.deadline.saturating_duration_since(Instant::now());
            let response = self.replies.recv_timeout(remaining).map_err(|_| "Sem confirmação do Codex. O envio não será repetido automaticamente.".to_string())?;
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
fn deliver(proxy: &mut Proxy, session: &Session, prompt: &str) -> Result<Delivery, String> {
    proxy.request(1, "initialize", json!({
        "clientInfo": { "name": "anton_local", "title": "Anton", "version": env!("CARGO_PKG_VERSION") },
        "capabilities": { "experimentalApi": false }
    }))?;
    proxy.write(json!({ "method": "initialized" }))?;
    let state = thread_state(proxy.request(2, "thread/read", json!({ "threadId": session.id, "includeTurns": false }))?, &session.id)?;
    let input = json!([{ "type": "text", "text": prompt }]);
    match state.as_str() {
        "active" => {
            let turns = proxy.request(3, "thread/turns/list", json!({ "threadId": session.id, "limit": 1, "sortDirection": "desc", "itemsView": "notLoaded" }))?;
            let turn = turns.data.into_iter().find(|turn| turn.status == "inProgress" && valid_turn(&turn.id)).ok_or_else(|| "O turno ativo mudou. Atualize a sessão antes de reenviar.".to_string())?;
            let ack = proxy.request(4, "turn/steer", json!({ "threadId": session.id, "expectedTurnId": turn.id, "input": input }))?;
            if ack.turn_id.as_deref() != Some(turn.id.as_str()) {
                return Err("O Codex não confirmou o turno esperado. Não haverá repetição automática.".into());
            }
            Ok(Delivery::Delivered { turn_id: turn.id, steered: true })
        }
        "idle" => {
            let ack = proxy.request(4, "turn/start", json!({ "threadId": session.id, "input": input }))?;
            let turn = ack.turn.filter(|turn| valid_turn(&turn.id) && turn.status == "inProgress").ok_or_else(|| "O Codex não confirmou o início do turno. Não haverá repetição automática.".to_string())?;
            Ok(Delivery::Delivered { turn_id: turn.id, steered: false })
        }
        "notLoaded" => Err("A sessão não está carregada neste servidor. Abra-a no Codex; nenhum outro backend foi iniciado.".into()),
        _ => Err("Esta sessão não está disponível para receber instruções agora.".into()),
    }
}

/// Sends exactly once, only after an explicit user action. Never falls back to another process,
/// cloned session, CLI resume, UI keystrokes or a filesystem queue presented as successful delivery.
pub fn send(cli: &Path, session: &Session, prompt: &str) -> Delivery {
    if session.provider != Provider::Codex {
        return Delivery::Unsupported("Envio à sessão existente ainda não integrado para este provedor.");
    }
    if !sessions::uuid(&session.id) || prompt.trim().is_empty() || prompt.len() > MAX_PROMPT_BYTES || prompt.contains('\0') {
        return Delivery::Failed("Destino ou instrução inválidos; limite de 8 KiB por envio.".into());
    }
    match Proxy::connect(cli).and_then(|mut proxy| deliver(&mut proxy, session, prompt)) {
        Ok(result) => result,
        Err(error) => Delivery::Failed(error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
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
}
