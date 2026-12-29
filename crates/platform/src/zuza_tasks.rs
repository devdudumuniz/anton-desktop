//! Explicit, read-only projection of Dots tasks from the paired Zuza BFF.
//!
//! Call only for a workspace chosen by the user, away from the UI thread. No
//! discovery, polling, task detail, result, objective, author, config or tool call
//! is retained. Unknown JSON fields are skipped directly by serde. The current
//! Dots list contracts have no cursor; a full task limit is not proof of a full
//! list. Nothing here sends commands or promotes a source status to execution
//! evidence, human approval or permission to continue another task.
use crate::zuza::{api, Connection};
use serde::Deserialize;
use smooth_core::sessions::{clean_text, parse_time, uuid};
use std::collections::BTreeSet;

const MAX_RESPONSE: usize = 512 * 1024;
const MAX_DOTS: usize = 32;
const TASK_LIMIT: usize = 200; // Core clamps list_tasks to 1..=200; no cursor.
const MAX_TASKS: usize = 512;
const MAX_LABEL: usize = 240;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Task {
    pub id: String,
    /// The Dot's declared display name, not an inferred provider or executor.
    pub agent: String,
    pub role: String,
    pub title: String,
    pub status: String,
    /// The source's validated RFC 3339 timestamp; never the time of this query.
    pub updated: String,
    /// Only the source's COMPLETED state. This is not verified execution evidence.
    pub done: bool,
}

// BFF responses contain private fields which are not part of this projection.
// Erase our owned raw buffer on every parse, authorization and HTTP error path.
struct Response(Vec<u8>);
impl Drop for Response {
    fn drop(&mut self) {
        for byte in &mut self.0 { unsafe { std::ptr::write_volatile(byte, 0); } }
    }
}

#[derive(Deserialize)]
struct DotWire {
    dot_id: String,
    tenant_id: String,
    workspace_id: String,
    name: String,
    role: String,
}
#[derive(Deserialize)]
struct TaskWire {
    dot_task_id: String,
    dot_id: String,
    workspace_id: String,
    title: String,
    status: String,
    updated_at: String,
}
#[derive(Deserialize)]
struct DotPage {
    items: Vec<DotWire>,
    #[serde(default)]
    next_cursor: Option<serde::de::IgnoredAny>,
    #[serde(default)]
    has_more: bool,
}
#[derive(Deserialize)]
struct TaskPage {
    items: Vec<TaskWire>,
    #[serde(default)]
    next_cursor: Option<serde::de::IgnoredAny>,
    #[serde(default)]
    has_more: bool,
}

fn invalid() -> String { "O Zuza não confirmou metadados válidos para este workspace.".into() }
fn partial() -> String {
    "A lista de tarefas do Zuza pode estar incompleta: o contrato não oferece paginação. Nenhuma lista parcial foi apresentada.".into()
}
fn label(raw: &str) -> Result<String, String> {
    if raw.len() > 4096 { return Err(invalid()); }
    let text = clean_text(raw, MAX_LABEL);
    if text.is_empty() { Err(invalid()) } else { Ok(text) }
}
fn equal_id(left: &str, right: &str) -> bool { uuid(left) && left.eq_ignore_ascii_case(right) }
fn task_status(raw: &str) -> Option<(&'static str, bool)> {
    Some(match raw {
        "QUEUED" => ("Na fila", false),
        "RUNNING" => ("Executando no Zuza", false),
        "WAITING_APPROVAL" => ("Aguardando aprovação", false),
        "WAITING_DEPENDENCY" => ("Aguardando delegados", false),
        "PAUSE_REQUESTED" => ("Pausa solicitada", false),
        "PAUSED" => ("Pausada", false),
        "CANCEL_REQUESTED" => ("Cancelamento solicitado", false),
        "CANCELLED" => ("Cancelada", false),
        "RECOVERING" => ("Recuperando", false),
        "COMPLETED" => ("Concluída no Zuza", true),
        "FAILED" => ("Falhou", false),
        "RESULT_UNKNOWN" => ("Resultado desconhecido", false),
        _ => return None,
    })
}

fn profiles(bytes: &[u8], tenant: &str, workspace: &str) -> Result<Vec<DotWire>, String> {
    if bytes.len() > MAX_RESPONSE || !uuid(tenant) || !uuid(workspace) { return Err(invalid()); }
    let page: DotPage = serde_json::from_slice(bytes).map_err(|_| invalid())?;
    if page.next_cursor.is_some() || page.has_more { return Err(partial()); }
    if page.items.len() > MAX_DOTS {
        return Err("O workspace excede 32 agentes nesta consulta. Nenhuma lista parcial foi apresentada.".into());
    }
    let mut ids = BTreeSet::new();
    let mut dots = Vec::with_capacity(page.items.len());
    for mut dot in page.items {
        if !uuid(&dot.dot_id) || !equal_id(&dot.tenant_id, tenant) || !equal_id(&dot.workspace_id, workspace)
            || !ids.insert(dot.dot_id.to_ascii_lowercase()) { return Err(invalid()); }
        dot.dot_id.make_ascii_lowercase();
        dot.name = label(&dot.name)?;
        // An empty role is not an invented job or executor.
        if dot.role.len() > 4096 { return Err(invalid()); }
        dot.role = clean_text(&dot.role, MAX_LABEL);
        dots.push(dot);
    }
    Ok(dots)
}

fn tasks(bytes: &[u8], dot: &DotWire, workspace: &str) -> Result<Vec<Task>, String> {
    if bytes.len() > MAX_RESPONSE { return Err(invalid()); }
    let page: TaskPage = serde_json::from_slice(bytes).map_err(|_| invalid())?;
    // Even exactly 200 rows may hide older tasks. There is no next page to ask
    // for in the current Core contract, so never label that response complete.
    if page.items.len() >= TASK_LIMIT || page.next_cursor.is_some() || page.has_more { return Err(partial()); }
    let mut ids = BTreeSet::new();
    let mut out = Vec::with_capacity(page.items.len());
    for row in page.items {
        if !uuid(&row.dot_task_id) || !equal_id(&row.dot_id, &dot.dot_id) || !equal_id(&row.workspace_id, workspace)
            || !ids.insert(row.dot_task_id.to_ascii_lowercase()) { return Err(invalid()); }
        // DotTask has no tenant_id field: the server-held authenticated tenant
        // and the validated parent Dot bind its dot/workspace identifiers.
        if row.updated_at.len() > 64 || !row.updated_at.contains('T') || parse_time(&row.updated_at).is_none() {
            return Err(invalid());
        }
        let (status, done) = task_status(&row.status).ok_or_else(invalid)?;
        out.push(Task { id: row.dot_task_id.to_ascii_lowercase(), agent: dot.name.clone(), role: dot.role.clone(),
            title: label(&row.title)?, status: status.into(), updated: row.updated_at, done });
    }
    Ok(out)
}

fn get(c: &Connection, tenant: &str, route: &str) -> Result<Response, String> {
    let (status, bytes) = api(c, tenant, "GET", route, None)?;
    let bytes = Response(bytes);
    match status {
        200 if bytes.0.len() <= MAX_RESPONSE => Ok(bytes),
        401 => Err("A conexão com o Zuza expirou. Faça o pareamento novamente.".into()),
        403 => Err("O Zuza recusou o acesso a este tenant ou workspace.".into()),
        404 => Err("O workspace, agente ou contrato Dots não está disponível no Zuza.".into()),
        409 => Err("O Zuza informou uma mudança de estado. Atualize a consulta explicitamente.".into()),
        429 => Err("Limite do Zuza atingido. Aguarde antes de consultar novamente.".into()),
        _ => Err("O Zuza não confirmou a consulta de tarefas. Nenhum estado foi presumido.".into()),
    }
}

/// One explicit workspace query, at most 33 GETs, without retries or persistence.
/// All profiles and returned task scopes must match; any error discards the
/// entire collection. The source is not an atomic snapshot or execution proof.
pub fn list(c: &Connection, tenant: &str, workspace: &str) -> Result<Vec<Task>, String> {
    if !uuid(tenant) || !uuid(workspace) { return Err("Informe tenant e workspace UUID exatos do Zuza.".into()); }
    let workspace = workspace.to_ascii_lowercase();
    let dots = {
        let bytes = get(c, tenant, &format!("/dots?workspace_id={workspace}"))?;
        profiles(&bytes.0, tenant, &workspace)?
    };
    let mut out = Vec::new();
    let mut ids = BTreeSet::new();
    for dot in dots {
        let bytes = get(c, tenant, &format!("/dots/{}/tasks?limit={TASK_LIMIT}", dot.dot_id))?;
        for task in tasks(&bytes.0, &dot, &workspace)? {
            if out.len() == MAX_TASKS {
                return Err("A consulta excede 512 tarefas. Nenhuma lista parcial foi apresentada.".into());
            }
            if !ids.insert(task.id.clone()) { return Err(invalid()); }
            out.push(task);
        }
    }
    out.sort_by(|a, b| a.done.cmp(&b.done)
        .then_with(|| parse_time(&b.updated).cmp(&parse_time(&a.updated)))
        .then_with(|| a.id.cmp(&b.id)));
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{json, Value};

    const TENANT: &str = "00112233-4455-6677-8899-aabbccddeeff";
    const WORKSPACE: &str = "10112233-4455-6677-8899-aabbccddeeff";
    const DOT: &str = "20112233-4455-6677-8899-aabbccddeeff";
    const ID: &str = "30112233-4455-6677-8899-aabbccddeeff";
    fn dot() -> Value {
        json!({"dot_id":DOT,"tenant_id":TENANT,"workspace_id":WORKSPACE,"name":"Equipe local","role":"Revisão",
            "responsible":"private author","config":{"private":"private config"},"objective":"private objective"})
    }
    fn task() -> Value {
        json!({"dot_task_id":ID,"dot_id":DOT,"workspace_id":WORKSPACE,"title":"Revisar interface","status":"COMPLETED",
            "updated_at":"2026-12-28T12:30:00.123+00:00","objective":"private objective","created_by":"private author",
            "tool_calls":[{"secret":"private invocation"}],"result":{"secret":"private result"}})
    }
    fn profile(value: Value) -> DotWire {
        profiles(&serde_json::to_vec(&json!({"items":[value]})).unwrap(), TENANT, WORKSPACE).unwrap().remove(0)
    }
    fn page(values: Vec<Value>, owner: &DotWire) -> Result<Vec<Task>, String> {
        tasks(&serde_json::to_vec(&json!({"items":values})).unwrap(), owner, WORKSPACE)
    }

    #[test]
    fn projection_retains_only_permitted_metadata_and_source_completion() {
        let owner = profile(dot());
        let rows = page(vec![task()], &owner).unwrap();
        assert_eq!(rows[0], Task { id: ID.into(), agent: "Equipe local".into(), role: "Revisão".into(),
            title: "Revisar interface".into(), status: "Concluída no Zuza".into(), updated: "2026-12-28T12:30:00.123+00:00".into(), done: true });
        assert!(!format!("{:?}", rows).contains("private"));
    }

    #[test]
    fn scopes_and_identifiers_cannot_retarget_a_task() {
        for field in ["tenant_id", "workspace_id", "dot_id"] {
            let mut value = dot();
            value[field] = json!(if field == "dot_id" { "../outside" } else { ID });
            assert!(profiles(&serde_json::to_vec(&json!({"items":[value]})).unwrap(), TENANT, WORKSPACE).is_err());
        }
        let owner = profile(dot());
        for field in ["dot_id", "workspace_id", "dot_task_id"] {
            let mut value = task();
            value[field] = json!(if field == "dot_task_id" { "https://example.invalid" } else { TENANT });
            assert!(page(vec![value], &owner).is_err());
        }
        assert!(page(vec![task(), task()], &owner).is_err());
        assert!(profiles(&serde_json::to_vec(&json!({"items":[dot(),dot()]})).unwrap(), TENANT, WORKSPACE).is_err());
    }

    #[test]
    fn unknown_results_and_failures_are_never_done() {
        let owner = profile(dot());
        for state in ["RESULT_UNKNOWN", "FAILED", "CANCELLED", "RUNNING", "WAITING_APPROVAL", "PAUSED"] {
            let mut value = task();
            value["status"] = json!(state);
            assert!(!page(vec![value], &owner).unwrap()[0].done);
        }
        let mut value = task();
        value["status"] = json!("success");
        assert!(page(vec![value], &owner).is_err());
    }

    #[test]
    fn no_silent_truncation_or_invented_pagination() {
        let owner = profile(dot());
        assert!(page(vec![task(); TASK_LIMIT], &owner).is_err());
        for extra in [json!({"next_cursor":"another page"}), json!({"has_more":true})] {
            let mut value = json!({"items":[task()]});
            for (k, v) in extra.as_object().unwrap() { value[k] = v.clone(); }
            assert!(tasks(&serde_json::to_vec(&value).unwrap(), &owner, WORKSPACE).is_err());
        }
        assert!(profiles(&vec![b' '; MAX_RESPONSE + 1], TENANT, WORKSPACE).is_err());
    }

    #[test]
    fn timestamps_and_display_text_are_not_trusted_as_actions() {
        let owner = profile(dot());
        for updated in ["2026-02-30T12:00:00Z", "2026-12-28T12:00:00", "0", "now"] {
            let mut value = task();
            value["updated_at"] = json!(updated);
            assert!(page(vec![value], &owner).is_err());
        }
        let mut value = task();
        value["title"] = json!("\u{202e}  Revisar\n interface\0");
        assert_eq!(page(vec![value], &owner).unwrap()[0].title, "Revisar interface");
    }
}
