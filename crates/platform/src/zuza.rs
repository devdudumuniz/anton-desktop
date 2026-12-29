//! Explicit pairing with Zuza's existing BFF. No discovery, account scraping or local service.
//! Network entry points must be called only after the user's opt-in, away from the UI thread.
//! A new device session is approved in Zuza; credentials and claim cookies stay in memory.
use serde::Deserialize;
use smooth_core::sessions::{clean_text, uuid};
use std::collections::BTreeSet;
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};
use windows::core::HSTRING;
use windows::Win32::Networking::WinHttp::*;

// Set exclusively by the distributor at compile time. No link, user input,
// server response or process environment can redirect a paired credential.
fn valid_hostname(name: &str) -> bool {
    name.len() <= 253 && name.contains('.') && name.bytes().any(|c| c.is_ascii_alphabetic())
        && name.split('.').all(|s| !s.is_empty() && s.len() <= 63 && !s.starts_with('-') && !s.ends_with('-')
            && s.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-'))
}
pub fn pairing_host() -> Option<&'static str> {
    option_env!("ANTON_ZUZA_HOST").filter(|s| valid_hostname(s))
}
const CORE: &str = "/api/v1/core";
const QR: &str = "/api/v1/auth/qr";
const MAX_RESPONSE: usize = 512 * 1024;
const MAX_BODY: usize = 256 * 1024;
const MAX_HEADERS: u32 = 16 * 1024;
const MAX_ROUTE: usize = 8192;
const PAGE_SIZE: usize = 32;
const MAX_PAGES: usize = 2;
const PAIR_POLLS: usize = 60;
const PAIR_TIMEOUT: Duration = Duration::from_secs(120);
const REQUEST_TIMEOUT: Duration = Duration::from_secs(15);

// The C ABI is stable. Keeping this one raw option call avoids relying on a generated
// optional-buffer conversion while all I/O and handles use the existing WinHTTP bindings.
#[link(name = "winhttp")]
extern "system" {
    #[link_name = "WinHttpSetOption"]
    fn set_option(handle: *mut c_void, option: u32, buffer: *const c_void, length: u32) -> i32;
}

struct Secret(Vec<u8>);
impl Secret {
    fn copy(bytes: &[u8]) -> Self { Self(bytes.to_vec()) }
    fn erase(&mut self) {
        for byte in &mut self.0 {
            // Do not optimize away clearing our owned credential/response buffers.
            unsafe { std::ptr::write_volatile(byte, 0); }
        }
        self.0.clear();
    }
}
impl Drop for Secret { fn drop(&mut self) { self.erase(); } }
struct SecretWide(Vec<u16>);
impl Drop for SecretWide {
    fn drop(&mut self) {
        for unit in &mut self.0 { unsafe { std::ptr::write_volatile(unit, 0); } }
    }
}

/// This session belongs to Anton's explicitly paired device, not another app's profile.
/// No Debug/Clone implementation can accidentally expose or duplicate the credential.
pub struct Connection {
    token: Mutex<Secret>,
    closed: AtomicBool,
}
impl Connection {
    /// Invalidates all Arc users immediately and clears the credential owned here. An HTTP
    /// call already inside WinHTTP returns at its bounded timeout/checkpoint; it cannot retry.
    pub fn close(&self) {
        self.closed.store(true, Ordering::Release);
        self.token.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).erase();
    }
    fn credential(&self) -> Result<Secret, String> {
        if self.closed.load(Ordering::Acquire) { return Err("A conexão com o Zuza foi encerrada.".into()); }
        let token = self.token.lock().map_err(|_| "A conexão com o Zuza não está disponível.".to_string())?;
        if self.closed.load(Ordering::Acquire) || token.0.is_empty() { return Err("A conexão com o Zuza foi encerrada.".into()); }
        Ok(Secret::copy(&token.0))
    }
}
impl Drop for Connection { fn drop(&mut self) { self.close(); } }

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Session {
    pub id: String,
    pub project: String,
    pub parent: Option<String>,
    pub title: String,
    /// AgentSession does not identify its executor. Never infer Codex/Claude from its title.
    pub agent: String,
    /// The actual lifecycle (active/paused/archived), not an inferred working state.
    pub status: String,
}

struct Handle(*mut c_void);
impl Handle {
    fn new(value: *mut c_void) -> Result<Self, String> {
        if value.is_null() { Err(network_error()) } else { Ok(Self(value)) }
    }
}
impl Drop for Handle {
    fn drop(&mut self) { unsafe { let _ = WinHttpCloseHandle(self.0); } }
}
fn network_error() -> String { "Não foi possível confirmar a comunicação HTTPS com o Zuza.".into() }
fn check_cancel(cancel: Option<&AtomicBool>) -> Result<(), String> {
    if cancel.is_some_and(|flag| flag.load(Ordering::Acquire)) {
        Err("Operação do Zuza cancelada ou conexão encerrada.".into())
    } else { Ok(()) }
}

struct HeaderMeta {
    claim: Option<Secret>,
    retry_after: Option<u32>,
}
fn claim_cookie(value: &str) -> Result<Secret, String> {
    let mut parts = value.split(';').map(str::trim);
    let pair = parts.next().and_then(|s| s.strip_prefix("dm_qr_claim="))
        .ok_or_else(|| "O Zuza não confirmou o cookie temporário do pareamento.".to_string())?;
    let (challenge, secret) = pair.split_once('.').ok_or_else(network_error)?;
    if !uuid(challenge) || secret.len() != 43 || !secret.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_')) {
        return Err("O Zuza retornou um identificador de pareamento inválido.".into());
    }
    let (mut path, mut http_only, mut same_site, mut age) = (false, false, false, false);
    for part in parts {
        if part.eq_ignore_ascii_case("HttpOnly") { http_only = true; continue; }
        if part.eq_ignore_ascii_case("Secure") { continue; } // Every request here is HTTPS regardless.
        if let Some((key, value)) = part.split_once('=') {
            match key.trim().to_ascii_lowercase().as_str() {
                "path" if !path && value.trim() == QR => path = true,
                "samesite" if !same_site && value.trim().eq_ignore_ascii_case("Lax") => same_site = true,
                "max-age" if !age && value.trim().parse::<u32>().is_ok_and(|n| (1..=300).contains(&n)) => age = true,
                "domain" | "path" | "samesite" | "max-age" => return Err("O cookie do pareamento tem escopo ou prazo inválido.".into()),
                _ => {}
            }
        }
    }
    if !path || !http_only || !same_site || !age { return Err("O cookie do pareamento não confirmou as proteções esperadas.".into()); }
    Ok(Secret::copy(pair.as_bytes()))
}
fn parse_headers(raw: &str) -> Result<HeaderMeta, String> {
    if !raw.starts_with("HTTP/") { return Err(network_error()); }
    let (mut json, mut claim, mut retry_after) = (false, None, None);
    for line in raw.split("\r\n").skip(1).filter(|line| !line.is_empty()) {
        let (name, value) = line.split_once(':').ok_or_else(network_error)?;
        let value = value.trim();
        match name.to_ascii_lowercase().as_str() {
            "content-type" => {
                if json || !value.split(';').next().unwrap_or("").trim().eq_ignore_ascii_case("application/json") {
                    return Err("O Zuza não retornou o contrato JSON esperado.".into());
                }
                json = true;
            }
            "content-encoding" if !value.eq_ignore_ascii_case("identity") => return Err("O Zuza retornou uma codificação não aceita.".into()),
            "content-length" if !value.parse::<usize>().is_ok_and(|n| n <= MAX_RESPONSE) => return Err("A resposta do Zuza excede o limite de leitura.".into()),
            "retry-after" => retry_after = value.parse::<u32>().ok().filter(|n| *n <= 86_400),
            "set-cookie" if value.starts_with("dm_qr_claim=") && !value.starts_with("dm_qr_claim=;") => {
                if claim.is_some() { return Err("O Zuza retornou mais de um cookie de pareamento.".into()); }
                claim = Some(claim_cookie(value)?);
            }
            _ => {} // In particular, never retain dm_session, X-DM-Session or arbitrary headers.
        }
    }
    if !json { return Err("O Zuza não retornou o contrato JSON esperado.".into()); }
    Ok(HeaderMeta { claim, retry_after })
}

struct Response {
    status: u32,
    body: Secret,
    headers: HeaderMeta,
}
fn headers(token: Option<&Secret>, tenant: Option<&str>, claim: Option<&Secret>, body: bool) -> Result<SecretWide, String> {
    let mut bytes = Secret(Vec::with_capacity(1024));
    bytes.0.extend_from_slice(b"Accept: application/json\r\nCache-Control: no-store, no-cache\r\nPragma: no-cache\r\nX-DM-Session-Transport: token\r\n");
    if body { bytes.0.extend_from_slice(b"Content-Type: application/json\r\n"); }
    if let Some(token) = token {
        bytes.0.extend_from_slice(b"X-DM-Session: "); bytes.0.extend_from_slice(&token.0); bytes.0.extend_from_slice(b"\r\n");
    }
    if let Some(tenant) = tenant {
        bytes.0.extend_from_slice(b"X-Zuza-Tenant-Id: "); bytes.0.extend_from_slice(tenant.as_bytes()); bytes.0.extend_from_slice(b"\r\n");
    }
    if let Some(claim) = claim {
        bytes.0.extend_from_slice(b"Cookie: dm_qr_claim="); bytes.0.extend_from_slice(&claim.0); bytes.0.extend_from_slice(b"\r\n");
    }
    let text = std::str::from_utf8(&bytes.0).map_err(|_| network_error())?;
    Ok(SecretWide(text.encode_utf16().collect()))
}

fn request(method: &str, path: &str, body: Option<&[u8]>, token: Option<&Secret>, tenant: Option<&str>, claim: Option<&Secret>, cancel: Option<&AtomicBool>) -> Result<Response, String> {
    check_cancel(cancel)?;
    if body.is_some_and(|bytes| bytes.len() > MAX_BODY) { return Err("O pedido ao Zuza excede 256 KiB.".into()); }
    let deadline = Instant::now() + REQUEST_TIMEOUT;
    let header = headers(token, tenant, claim, body.is_some())?;
    unsafe {
        let user_agent = HSTRING::from(concat!("Anton/", env!("CARGO_PKG_VERSION"), " (Windows; paired device)"));
        // No ambient proxy credentials, browser cookie jar, automatic authentication or disk cache.
        let session = Handle::new(WinHttpOpen(&user_agent, WINHTTP_ACCESS_TYPE_NO_PROXY, None, None, 0))?;
        WinHttpSetTimeouts(session.0, 2000, 2000, 2000, 5000).map_err(|_| network_error())?;
        let host = pairing_host().ok_or("Esta edição não tem um servidor do Zuza configurado.")?;
        let connection = Handle::new(WinHttpConnect(session.0, &HSTRING::from(host), 443, 0))?;
        check_cancel(cancel)?;
        let verb = HSTRING::from(method);
        let path = HSTRING::from(path);
        let request = Handle::new(WinHttpOpenRequest(connection.0, &verb, &path, None, None, std::ptr::null(), WINHTTP_FLAG_SECURE))?;
        let disabled = WINHTTP_DISABLE_REDIRECTS | WINHTTP_DISABLE_COOKIES | WINHTTP_DISABLE_AUTHENTICATION;
        if set_option(request.0, WINHTTP_OPTION_DISABLE_FEATURE, (&disabled as *const u32).cast(), std::mem::size_of::<u32>() as u32) == 0 {
            return Err("Não foi possível proteger o canal do Zuza contra redirecionamento e autenticação automática.".into());
        }
        let length = body.map_or(0, <[u8]>::len) as u32;
        check_cancel(cancel)?;
        WinHttpSendRequest(request.0, Some(&header.0), body.filter(|b| !b.is_empty()).map(|b| b.as_ptr().cast()), length, length, 0).map_err(|_| network_error())?;
        check_cancel(cancel)?;
        WinHttpReceiveResponse(request.0, std::ptr::null_mut()).map_err(|_| network_error())?;
        check_cancel(cancel)?;
        let (mut status, mut length) = (0u32, 4u32);
        WinHttpQueryHeaders(request.0, WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER, None,
            Some((&mut status as *mut u32).cast()), &mut length, std::ptr::null_mut()).map_err(|_| network_error())?;
        if (300..400).contains(&status) { return Err("O Zuza solicitou redirecionamento. A credencial não foi encaminhada.".into()); }
        let mut header_bytes = 0;
        let _ = WinHttpQueryHeaders(request.0, WINHTTP_QUERY_RAW_HEADERS_CRLF, None, None, &mut header_bytes, std::ptr::null_mut());
        if header_bytes == 0 || header_bytes > MAX_HEADERS || header_bytes % 2 != 0 { return Err("Cabeçalhos do Zuza fora do limite aceito.".into()); }
        let mut raw = SecretWide(vec![0; header_bytes as usize / 2]);
        WinHttpQueryHeaders(request.0, WINHTTP_QUERY_RAW_HEADERS_CRLF, None, Some(raw.0.as_mut_ptr().cast()), &mut header_bytes, std::ptr::null_mut()).map_err(|_| network_error())?;
        while raw.0.last() == Some(&0) { raw.0.pop(); }
        let header_text = String::from_utf16(&raw.0).map_err(|_| network_error())?;
        let header_text = Secret(header_text.into_bytes());
        let meta = parse_headers(std::str::from_utf8(&header_text.0).map_err(|_| network_error())?)?;
        let mut output = Secret(Vec::with_capacity(MAX_RESPONSE));
        let mut chunk = Secret(vec![0u8; 8192]);
        loop {
            check_cancel(cancel)?;
            if Instant::now() >= deadline { return Err("A consulta ao Zuza excedeu o prazo de leitura.".into()); }
            let mut count = 0;
            WinHttpReadData(request.0, chunk.0.as_mut_ptr().cast(), chunk.0.len() as u32, &mut count).map_err(|_| network_error())?;
            if count == 0 { break; }
            if count as usize > chunk.0.len() || output.0.len().saturating_add(count as usize) > MAX_RESPONSE {
                return Err("A resposta do Zuza excede 512 KiB.".into());
            }
            output.0.extend_from_slice(&chunk.0[..count as usize]);
        }
        check_cancel(cancel)?;
        Ok(Response { status, body: output, headers: meta })
    }
}

fn code(value: &str) -> Option<Secret> {
    if value.len() > 32 { return None; }
    let mut normalized = Secret(Vec::with_capacity(8));
    for c in value.chars().filter(|c| !c.is_whitespace() && *c != '-') {
        let c = c.to_ascii_uppercase();
        if !c.is_ascii() || !b"23456789ABCDEFGHJKMNPQRSTUVWXYZ".contains(&(c as u8)) || normalized.0.len() == 8 { return None; }
        normalized.0.push(c as u8);
    }
    (normalized.0.len() == 8).then_some(normalized)
}
#[derive(Deserialize)]
struct PairPayload<'a> {
    state: &'a str,
    #[serde(borrow)]
    session: Option<PairSession<'a>>,
}
#[derive(Deserialize)]
struct PairSession<'a> {
    token: &'a str,
    #[serde(rename = "authMethod")]
    method: &'a str,
}
fn paired(bytes: &[u8]) -> Result<Connection, String> {
    let response: PairPayload<'_> = serde_json::from_slice(bytes).map_err(|_| "O Zuza não confirmou a nova sessão do dispositivo.".to_string())?;
    let session = response.session.filter(|session| response.state == "issued" && session.method == "qr")
        .ok_or_else(|| "O Zuza ainda não confirmou o pareamento deste dispositivo.".to_string())?;
    if !session.token.strip_prefix("dms_").is_some_and(uuid) { return Err("O Zuza retornou uma credencial de sessão inválida.".into()); }
    Ok(Connection { token: Mutex::new(Secret::copy(session.token.as_bytes())), closed: AtomicBool::new(false) })
}
fn http_error(status: u32, retry_after: Option<u32>) -> String {
    match status {
        410 => "O pareamento expirou ou foi recusado. Gere outro código no Zuza.".into(),
        429 => retry_after.map_or_else(|| "Limite do Zuza atingido. Aguarde antes de tentar novamente.".into(),
            |seconds| format!("Limite do Zuza atingido. Aguarde {seconds} segundo(s) antes de tentar novamente.")),
        401 | 403 => "O Zuza recusou a autorização. Confira a conta e o dispositivo no aplicativo de origem.".into(),
        _ => "O Zuza não confirmou a operação. Confira a disponibilidade do serviço.".into(),
    }
}
fn wait(cancel: &AtomicBool, deadline: Instant) -> Result<(), String> {
    loop {
        check_cancel(Some(cancel))?;
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() { return Ok(()); }
        std::thread::sleep(left.min(Duration::from_millis(100)));
    }
}

/// Claims a code entered by the user, then waits for the holder's decision in Zuza. Never
/// creates a challenge, approves itself, reads another app's session or retries a lost claim.
/// Cancellation is checked at every bounded WinHTTP stage and during the poll interval.
pub fn pair(code_value: String, cancel: &AtomicBool) -> Result<Connection, String> {
    let input = Secret(code_value.into_bytes());
    check_cancel(Some(cancel))?;
    let normalized = code(std::str::from_utf8(&input.0).map_err(|_| "Código inválido.".to_string())?)
        .ok_or_else(|| "Digite o código de oito caracteres gerado no Zuza.".to_string())?;
    let mut body = Secret(Vec::with_capacity(32));
    body.0.extend_from_slice(b"{\"code\":\"");
    body.0.extend_from_slice(&normalized.0); body.0.extend_from_slice(b"\"}");
    let deadline = Instant::now() + PAIR_TIMEOUT;
    let mut claimed = request("POST", &format!("{QR}/claim"), Some(&body.0), None, None, None, Some(cancel))?;
    if claimed.status != 200 { return Err(http_error(claimed.status, claimed.headers.retry_after)); }
    let state: PairPayload<'_> = serde_json::from_slice(&claimed.body.0).map_err(|_| network_error())?;
    if state.state != "awaiting_confirmation" { return Err("O Zuza não confirmou a espera pela autorização.".into()); }
    let claim = claimed.headers.claim.take().ok_or_else(|| "O Zuza não confirmou o cookie temporário do pareamento.".to_string())?;
    drop(claimed);
    drop(body);
    drop(normalized);
    drop(input);
    for _ in 0..PAIR_POLLS {
        check_cancel(Some(cancel))?;
        if Instant::now() >= deadline { break; }
        let response = request("POST", &format!("{QR}/redeem"), Some(b"{}"), None, None, Some(&claim), Some(cancel))?;
        match response.status {
            200 => {
                let connection = paired(&response.body.0)?;
                check_cancel(Some(cancel))?;
                return Ok(connection);
            }
            202 => {
                let state: PairPayload<'_> = serde_json::from_slice(&response.body.0).map_err(|_| network_error())?;
                if state.state != "awaiting_confirmation" { return Err("O Zuza retornou um estado de pareamento não reconhecido.".into()); }
                let pause = Duration::from_secs(u64::from(response.headers.retry_after.unwrap_or(2).max(1)));
                wait(cancel, (Instant::now() + pause).min(deadline))?;
            }
            status => return Err(http_error(status, response.headers.retry_after)),
        }
    }
    Err("O pareamento não foi confirmado no prazo. Gere outro código no Zuza.".into())
}

fn project_valid(project: &str) -> bool {
    !project.is_empty() && project.trim() == project && project.chars().count() <= 200
        && !project.chars().any(char::is_control)
}
fn encode(value: &str) -> String {
    let mut out = String::new();
    const HEX: &[u8] = b"0123456789ABCDEF";
    for byte in value.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') { out.push(byte as char); }
        else { out.push('%'); out.push(HEX[(byte >> 4) as usize] as char); out.push(HEX[(byte & 15) as usize] as char); }
    }
    out
}
fn decode(value: &str) -> Option<String> {
    let mut bytes = Vec::with_capacity(value.len());
    let mut iter = value.bytes();
    while let Some(byte) = iter.next() {
        if byte == b'%' {
            let high = (iter.next()? as char).to_digit(16)?;
            let low = (iter.next()? as char).to_digit(16)?;
            bytes.push((high * 16 + low) as u8);
        } else if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') { bytes.push(byte); }
        else { return None; }
    }
    String::from_utf8(bytes).ok().filter(|text| !text.chars().any(char::is_control))
}
fn route_valid(method: &str, route: &str) -> bool {
    if route.len() > MAX_ROUTE || !route.is_ascii() || route.contains(['#', '\\', '\r', '\n']) { return false; }
    let (path, query) = route.split_once('?').unwrap_or((route, ""));
    let parts: Vec<_> = path.split('/').collect();
    let kind = match parts.as_slice() {
        ["", "agent-sessions"] if method == "GET" => 1,
        ["", "agent-sessions", id] if method == "GET" && uuid(id) => 2,
        ["", "agent-sessions", id, "messages"] if uuid(id) && method == "GET" => 3,
        ["", "agent-sessions", id, "messages"] if uuid(id) && method == "POST" => 2,
        ["", "agent-session-deliveries", id] if method == "GET" && uuid(id) => 2,
        ["", "dots"] if method == "GET" => 4,
        ["", "collaborations", id] if method == "GET" && uuid(id) => 5,
        ["", "dots", id, "tasks"] if method == "GET" && uuid(id) => 6,
        _ => return false,
    };
    if kind == 2 { return query.is_empty() && !route.ends_with('?'); }
    if kind == 6 { return query == "limit=200"; }
    let mut keys = BTreeSet::new();
    for pair in query.split('&') {
        let Some((key, value)) = pair.split_once('=') else { return false };
        if !keys.insert(key) { return false; }
        let Some(value) = decode(value) else { return false };
        let valid = match key {
            "limit" if matches!(kind, 1 | 3) => !value.is_empty() && value.bytes().all(|b| b.is_ascii_digit()) && value.parse::<usize>().is_ok_and(|n| (1..=200).contains(&n)),
            "cursor" if matches!(kind, 1 | 3) => !value.is_empty() && value.len() <= 2048,
            "project_key" if kind == 1 => project_valid(&value),
            "parent_session_id" if kind == 1 => uuid(&value),
            "lifecycle" if kind == 1 => matches!(value.as_str(), "active" | "paused" | "archived"),
            "direction" if kind == 3 => matches!(value.as_str(), "inbox" | "outbox"),
            "workspace_id" if kind == 4 => uuid(&value),
            "after" | "wait" if kind == 5 => value == "0",
            "limit" if kind == 5 => value == "1",
            _ => false,
        };
        if !valid { return false; }
    }
    match kind {
        1 => keys.contains("project_key"),
        3 => keys.contains("direction"),
        4 => keys.len() == 1 && keys.contains("workspace_id"),
        5 => keys.len() == 3 && keys.contains("after") && keys.contains("wait") && keys.contains("limit"),
        _ => false,
    }
}

/// Calls only the documented session/message/delivery routes and narrowly scoped read-only
/// collaboration/checklist metadata routes on the fixed BFF. The caller
/// must filter and discard this bounded JSON response; it must not log or persist raw bodies.
/// POST is restricted to an existing session's messages; this cannot create/retarget a session.
pub(crate) fn api(c: &Connection, tenant: &str, method: &str, route: &str, body: Option<&[u8]>) -> Result<(u32, Vec<u8>), String> {
    if !uuid(tenant) || !route_valid(method, route) { return Err("Tenant ou rota do Zuza inválidos.".into()); }
    if method == "GET" && body.is_some() || method == "POST" && body.is_none() { return Err("Corpo incompatível com o pedido ao Zuza.".into()); }
    if let Some(body) = body {
        if body.len() > MAX_BODY || body.iter().copied().find(|b| !b.is_ascii_whitespace()) != Some(b'{')
            || serde_json::from_slice::<serde::de::IgnoredAny>(body).is_err() { return Err("O pedido ao Zuza requer um objeto JSON de até 256 KiB.".into()); }
    }
    let token = c.credential()?;
    let tenant = tenant.to_ascii_lowercase();
    let mut response = request(method, &format!("{CORE}{route}"), body, Some(&token), Some(&tenant), None, Some(&c.closed))?;
    if response.status == 401 { c.close(); }
    let bytes = std::mem::take(&mut response.body.0);
    Ok((response.status, bytes))
}

#[derive(Deserialize)]
struct SessionPage {
    items: Vec<SessionWire>,
    next_cursor: Option<String>,
}
#[derive(Deserialize)]
struct SessionWire {
    session_id: String,
    project_key: String,
    parent_session_id: Option<String>,
    title: Option<String>,
    lifecycle: String,
}
fn page(bytes: &[u8], project: &str) -> Result<(Vec<Session>, Option<String>), String> {
    let page: SessionPage = serde_json::from_slice(bytes).map_err(|_| "O Zuza não retornou metadados de sessões válidos.".to_string())?;
    if page.items.len() > PAGE_SIZE || page.next_cursor.as_ref().is_some_and(|s| s.is_empty() || s.len() > 2048 || s.chars().any(char::is_control)) {
        return Err("A paginação de sessões do Zuza não respeitou os limites aceitos.".into());
    }
    let mut ids = BTreeSet::new();
    let mut sessions = Vec::with_capacity(page.items.len());
    for row in page.items {
        if !uuid(&row.session_id) || !ids.insert(row.session_id.clone()) || row.project_key != project
            || row.parent_session_id.as_deref().is_some_and(|id| !uuid(id))
            || !matches!(row.lifecycle.as_str(), "active" | "paused" | "archived")
            || row.title.as_ref().is_some_and(|s| s.chars().count() > 200) {
            return Err("O Zuza retornou uma sessão fora do projeto ou do contrato confirmado.".into());
        }
        sessions.push(Session { id: row.session_id, project: row.project_key, parent: row.parent_session_id,
            title: clean_text(row.title.as_deref().unwrap_or("Sessão sem título"), 200), agent: "Zuza".into(), status: row.lifecycle });
    }
    Ok((sessions, page.next_cursor))
}

/// Lists only the explicitly selected project, at most 64 sessions. More pages fail visibly
/// rather than presenting a partial result as complete. No summary, task body or history is read.
pub fn list(connection: &Connection, tenant: &str, project: &str) -> Result<Vec<Session>, String> {
    if !uuid(tenant) || !project_valid(project) { return Err("Informe tenant UUID e project_key exatos do Zuza.".into()); }
    let mut out = Vec::new();
    let mut cursor: Option<String> = None;
    let mut seen = BTreeSet::new();
    for _ in 0..MAX_PAGES {
        let mut route = format!("/agent-sessions?project_key={}&limit={PAGE_SIZE}", encode(project));
        if let Some(cursor) = &cursor { route.push_str("&cursor="); route.push_str(&encode(cursor)); }
        let (status, bytes) = api(connection, tenant, "GET", &route, None)?;
        let bytes = Secret(bytes);
        if status != 200 { return Err(http_error(status, None)); }
        let (rows, next) = page(&bytes.0, project)?;
        for row in rows {
            if out.iter().any(|existing: &Session| existing.id == row.id) { return Err("O Zuza repetiu sessões durante a consulta. Atualize antes de prosseguir.".into()); }
            out.push(row);
        }
        let Some(next) = next else { return Ok(out) };
        if !seen.insert(next.clone()) { return Err("O Zuza repetiu o cursor de sessões.".into()); }
        cursor = Some(next);
    }
    Err("O projeto excede 64 sessões nesta consulta. Nenhuma lista parcial foi apresentada como completa.".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pairing_destination_is_fixed_by_the_build_and_never_a_url() {
        assert!(valid_hostname("pair.example.invalid"));
        for input in ["", "localhost", "127.0.0.1", "pair.test:443", "user@host.test", "pair.test/path", "https://pair.test", "a..test", "x-.test", "a.test\0evil.test"] {
            assert!(!valid_hostname(input));
        }
        assert_eq!(pairing_host(), option_env!("ANTON_ZUZA_HOST").filter(|s| valid_hostname(s)));
    }
    const ID: &str = "00112233-4455-6677-8899-aabbccddeeff";

    #[test]
    fn codes_are_the_official_short_code_alphabet_without_instruction_suffixes() {
        let normalized = code(" abcd-2345 ").unwrap();
        assert_eq!(normalized.0.as_slice(), b"ABCD2345");
        for value in ["ABCD1234", "ABCD0000", "ABCD-2345;run", "ABCD-2345\r\nHeader: x", "", "éBCD2345"] {
            assert!(code(value).is_none());
        }
    }
    #[test]
    fn claim_cookies_stay_host_only_and_on_the_exact_pairing_path() {
        let value = format!("dm_qr_claim={ID}.{}; Path={QR}; HttpOnly; SameSite=Lax; Secure; Max-Age=300", "A".repeat(43));
        assert!(claim_cookie(&value).is_ok());
        for invalid in [value.replace(QR, "/"), format!("{value}; Domain=example.com"),
            value.replace("HttpOnly", ""), value.replace("Max-Age=300", "Max-Age=0"), value.replace("SameSite=Lax", "SameSite=None")] {
            assert!(claim_cookie(&invalid).is_err());
        }
    }
    #[test]
    fn native_pairing_uses_only_a_new_qr_session_and_can_be_closed_across_arc_users() {
        fn send_sync<T: Send + Sync>() {}
        send_sync::<Connection>();
        let bytes = format!(r#"{{"state":"issued","session":{{"token":"dms_{ID}","authMethod":"qr"}},"user":{{"ignored":"private"}}}}"#);
        let connection = std::sync::Arc::new(paired(bytes.as_bytes()).unwrap());
        let other = connection.clone();
        assert!(other.credential().is_ok());
        connection.close();
        assert!(other.credential().is_err());
        assert!(paired(bytes.replace("\"qr\"", "\"oauth\"").as_bytes()).is_err());
        assert!(paired(bytes.replace("issued", "awaiting_confirmation").as_bytes()).is_err());
    }
    #[test]
    fn headers_require_json_and_discard_session_cookie_and_private_headers() {
        let meta = parse_headers("HTTP/1.1 200 OK\r\nContent-Type: application/json; charset=utf-8\r\nSet-Cookie: dm_session=not-retained; Secure\r\nX-DM-Session: not-retained\r\nRetry-After: 17\r\n\r\n").unwrap();
        assert!(meta.claim.is_none());
        assert_eq!(meta.retry_after, Some(17));
        assert!(parse_headers("HTTP/1.1 200 OK\r\nContent-Type: text/html\r\n\r\n").is_err());
        assert!(parse_headers("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Encoding: gzip\r\n\r\n").is_err());
    }
    #[test]
    fn routes_do_not_allow_other_hosts_traversal_identity_selectors_or_unreviewed_writes() {
        for route in ["https://example.com/agent-sessions", "/agent-sessions/../auth", "/agent-sessions?project_key=x&user_id=someone",
            "/agent-sessions?project_key=x&project_key=y", "/agent-sessions?project_key=x&limit=201", "/agent-sessions?project_key=%0D%0AHeader"] {
            assert!(!route_valid("GET", route), "{route}");
        }
        assert!(!route_valid("POST", "/agent-sessions"));
        assert!(route_valid("POST", &format!("/agent-sessions/{ID}/messages")));
        assert!(route_valid("GET", &format!("/agent-sessions/{ID}/messages?direction=inbox&limit=50&cursor=a%2Fb%2Bc%3D")));
        assert!(route_valid("GET", "/agent-sessions?project_key=zuza%3ALUA&limit=32"));
        assert_eq!(decode(&encode("á/B+ C=")), Some("á/B+ C=".into()));
    }
    #[test]
    fn session_projection_requires_exact_project_and_retains_no_context_or_history() {
        let bytes = format!(r#"{{"items":[{{"session_id":"{ID}","project_key":"zuza:LUA","parent_session_id":null,"title":"Revisão","lifecycle":"active","context_summary":"not retained","task":{{"body":"not retained"}}}}],"next_cursor":null}}"#);
        let (sessions, next) = page(bytes.as_bytes(), "zuza:LUA").unwrap();
        assert!(next.is_none());
        assert_eq!(sessions[0].agent, "Zuza");
        assert_eq!(sessions[0].status, "active");
        assert!(!format!("{sessions:?}").contains("not retained"));
        assert!(page(bytes.as_bytes(), "zuza:Other").is_err());
        assert!(page(bytes.replace("active", "working").as_bytes(), "zuza:LUA").is_err());
        assert!(page(bytes.replace(ID, "invalid-id").as_bytes(), "zuza:LUA").is_err());
    }
    #[test]
    fn invalid_inputs_and_cancelled_pairing_stop_before_any_network_entry() {
        let cancel = AtomicBool::new(true);
        assert!(pair("ABCD2345".into(), &cancel).is_err());
        assert!(pair("invalid".into(), &AtomicBool::new(false)).is_err());
        let payload = format!(r#"{{"state":"issued","session":{{"token":"dms_{ID}","authMethod":"qr"}}}}"#);
        let connection = paired(payload.as_bytes()).unwrap();
        assert!(api(&connection, "bad-tenant", "GET", "/agent-sessions?project_key=x", None).is_err());
        assert!(api(&connection, ID, "POST", "/auth/login", Some(b"{}")).is_err());
        assert!(list(&connection, ID, "").is_err());
    }
    #[test]
    fn checklist_and_binding_routes_allow_only_the_minimal_read_queries() {
        assert!(route_valid("GET", &format!("/dots?workspace_id={ID}")));
        assert!(route_valid("GET", &format!("/dots/{ID}/tasks?limit=200")));
        assert!(route_valid("GET", &format!("/collaborations/{ID}?after=0&wait=0&limit=1")));
        for route in [format!("/dots?workspace_id={ID}&limit=1"), format!("/dots?workspace_id={ID}&workspace_id={ID}"),
            "/dots?workspace_id=not-a-uuid".into(), format!("/dots/{ID}/tasks"), format!("/dots/{ID}/tasks?limit=200&status=active"),
            format!("/dots/{ID}/tasks?limit=50"), format!("/dots/{ID}/tasks?limit=%32%30%30"),
            format!("/collaborations/{ID}?after=0&wait=1&limit=1"), format!("/collaborations/{ID}?after=0&wait=0&limit=200"),
            format!("/collaborations/{ID}?after=0&wait=0&limit=1&state=x")] {
            assert!(!route_valid("GET", &route), "{route}");
        }
        for route in [format!("/dots?workspace_id={ID}"), format!("/dots/{ID}/tasks?limit=200"),
            format!("/collaborations/{ID}?after=0&wait=0&limit=1")] {
            assert!(!route_valid("POST", &route));
            assert!(!route_valid("PUT", &route));
        }
    }
}

#[path = "zuza_binding.rs"]
pub mod binding;
