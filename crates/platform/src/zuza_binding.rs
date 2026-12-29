//! Read-only official Zuza executor association. This is metadata, never an execution grant.
//! The BFF omits controller generation/fencing identifiers: a caller must still use its
//! ordinary authority checks and revalidate the association immediately before any action.
use super::{api, project_valid, Connection, Secret, Session};
use serde::Deserialize;
use smooth_core::sessions::{parse_time, uuid, Provider};
use std::collections::BTreeSet;

const MAX_PARTICIPANTS: usize = 100;
// Zuza Core application/agent_session_dispatch.rs MAX_LEASE_SECONDS, not an arbitrary TTL.
const MAX_LEASE_SECONDS: i64 = 300;
const MAX_SAFE_COUNT: u64 = 9_007_199_254_740_991;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Binding {
    pub provider: Provider,
    pub native_id: String,
    pub in_turn: bool,
    pub usage: Option<(u64, u64)>,
}

#[derive(Deserialize)]
struct Metadata {
    session_id: String,
    project_key: String,
    root_session_id: String,
    parent_session_id: Option<String>,
    lifecycle: String,
}
#[derive(Deserialize)]
struct Root {
    session_id: String,
    lifecycle: String,
}
#[derive(Deserialize)]
struct View {
    root: Root,
    participants: Vec<Participant>,
    participants_truncated: bool,
    // Messages, events, actions, context, outputs and usage reasoning fields are not retained.
}
#[derive(Deserialize)]
struct Participant {
    session_id: String,
    lifecycle: String,
    executor_kind: Option<String>,
    binding: Option<Native>,
    usage: Usage,
}
#[derive(Deserialize)]
struct Native {
    bind_state: String,
    turn_state: String,
    native_session_id: Option<String>,
    active_turn_ref: Option<String>,
    lease_expires_at: Option<String>,
}
#[derive(Deserialize)]
struct Usage {
    reported: Option<Reported>,
}
#[derive(Deserialize)]
struct Reported {
    input: Option<u64>,
    output: Option<u64>,
}

fn same(a: &str, b: &str) -> bool { a.eq_ignore_ascii_case(b) }
fn same_parent(a: Option<&str>, b: Option<&str>) -> bool {
    match (a, b) { (Some(a), Some(b)) => same(a, b), (None, None) => true, _ => false }
}
fn valid_metadata(value: &Metadata) -> bool {
    uuid(&value.session_id) && uuid(&value.root_session_id) && project_valid(&value.project_key)
        && value.lifecycle == "active"
        && value.parent_session_id.as_deref().is_none_or(|parent| uuid(parent) && !same(parent, &value.session_id))
        && (same(&value.session_id, &value.root_session_id) == value.parent_session_id.is_none())
}
fn inputs(tenant: &str, from: &Session, to: &Session) -> Result<(), String> {
    if !uuid(tenant) || !uuid(&from.id) || !uuid(&to.id) || same(&from.id, &to.id)
        || from.project != to.project || !project_valid(&from.project)
        || from.status != "active" || to.status != "active"
        || !to.parent.as_deref().is_some_and(|parent| same(parent, &from.id))
        || from.parent.as_deref().is_some_and(|parent| !uuid(parent)) {
        return Err("Selecione remetente e filho ativos no mesmo projeto e tenant do Zuza.".into());
    }
    Ok(())
}
fn pair_scope(from: &Session, to: &Session, fresh_from: &Metadata, fresh_to: &Metadata) -> Result<(), String> {
    if !valid_metadata(fresh_from) || !valid_metadata(fresh_to)
        || !same(&fresh_from.session_id, &from.id) || !same(&fresh_to.session_id, &to.id)
        || fresh_from.project_key != from.project || fresh_to.project_key != from.project
        || !same_parent(fresh_from.parent_session_id.as_deref(), from.parent.as_deref())
        || !same_parent(fresh_to.parent_session_id.as_deref(), to.parent.as_deref())
        || !fresh_to.parent_session_id.as_deref().is_some_and(|parent| same(parent, &fresh_from.session_id))
        || !same(&fresh_from.root_session_id, &fresh_to.root_session_id) {
        return Err("O Zuza não confirmou a mesma raiz, projeto e relação de pai e filho. Atualize a seleção.".into());
    }
    Ok(())
}
fn scope(from: &Session, to: &Session, fresh_from: &Metadata, fresh_to: &Metadata, root: &Metadata) -> Result<(), String> {
    pair_scope(from, to, fresh_from, fresh_to)?;
    if !valid_metadata(root) || root.project_key != from.project
        || !same(&root.session_id, &fresh_from.root_session_id) || !same(&root.root_session_id, &root.session_id)
        || root.parent_session_id.is_some() {
        return Err("O Zuza não confirmou a raiz ativa do projeto selecionado.".into());
    }
    Ok(())
}

/// The Core emits RFC3339 UTC (`Z`). Dates without a zone, numeric epochs and offset forms
/// are deliberately not accepted here, even though the general session parser accepts epochs.
fn lease(raw: &str, now: i64) -> bool {
    let bytes = raw.as_bytes();
    if !(20..=30).contains(&bytes.len()) || !raw.is_ascii() || bytes.get(10) != Some(&b'T') || !raw.ends_with('Z') { return false; }
    parse_time(raw).and_then(|expires| expires.checked_sub(now)).is_some_and(|left| (1..=MAX_LEASE_SECONDS).contains(&left))
}
fn turn_ref(raw: &str) -> bool {
    !raw.is_empty() && raw.len() <= 200 && raw.bytes().any(|b| b.is_ascii_alphanumeric())
        && raw.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b':' | b'.'))
}
fn resolve(from: &Metadata, to: &Metadata, root: &Metadata, view: View, now: i64) -> Result<Binding, String> {
    if !same(&view.root.session_id, &root.session_id) || view.root.lifecycle != "active"
        || view.participants_truncated || view.participants.len() > MAX_PARTICIPANTS {
        return Err("O Zuza não confirmou uma visão completa da raiz selecionada.".into());
    }
    let mut ids = BTreeSet::new();
    for participant in &view.participants {
        if !uuid(&participant.session_id) || !ids.insert(participant.session_id.to_ascii_lowercase()) {
            return Err("A visão do Zuza contém sessões inválidas ou repetidas.".into());
        }
    }
    if !same(&from.session_id, &root.session_id)
        && !view.participants.iter().any(|participant| same(&participant.session_id, &from.session_id) && participant.lifecycle == "active") {
        return Err("O remetente não foi confirmado na família da raiz selecionada.".into());
    }
    let participant = view.participants.into_iter().find(|participant| same(&participant.session_id, &to.session_id))
        .ok_or_else(|| "O destino exato não foi confirmado entre os participantes do Zuza.".to_string())?;
    if participant.lifecycle != "active" { return Err("A sessão de destino não está ativa no Zuza.".into()); }
    let provider = match participant.executor_kind.as_deref() {
        Some("codex") => Provider::Codex,
        Some("claude-code") => Provider::Claude,
        Some("agy") => Provider::Antigravity,
        _ => return Err("O Zuza não identificou um executor nativo compatível para essa sessão.".into()),
    };
    let native = participant.binding.ok_or_else(|| "A sessão ainda não tem vínculo nativo confirmado no Zuza.".to_string())?;
    if native.bind_state != "bound" || !native.lease_expires_at.as_deref().is_some_and(|value| lease(value, now)) {
        return Err("O vínculo nativo está desconectado, sem lease válida ou com relógio não confirmado.".into());
    }
    let native_id = native.native_session_id.filter(|id| uuid(id))
        .ok_or_else(|| "O identificador nativo não tem um formato validável pelo Anton.".to_string())?;
    let in_turn = match native.turn_state.as_str() {
        "idle" if native.active_turn_ref.is_none() => false,
        "in_turn" if native.active_turn_ref.as_deref().is_some_and(turn_ref) => true,
        _ => return Err("O Zuza não confirmou um estado de turno consistente para o vínculo.".into()),
    };
    let usage = match participant.usage.reported {
        Some(Reported { input: Some(input), output: Some(output) }) if input <= MAX_SAFE_COUNT && output <= MAX_SAFE_COUNT => Some((input, output)),
        Some(Reported { input, output }) if input.is_some_and(|value| value > MAX_SAFE_COUNT) || output.is_some_and(|value| value > MAX_SAFE_COUNT) => {
            return Err("O Zuza retornou contadores de uso fora do contrato.".into());
        }
        _ => None,
    };
    Ok(Binding { provider, native_id, in_turn, usage })
}
fn get<T: serde::de::DeserializeOwned>(c: &Connection, tenant: &str, route: &str) -> Result<T, String> {
    let (status, bytes) = api(c, tenant, "GET", route, None)?;
    let bytes = Secret(bytes);
    if status != 200 { return Err("O Zuza não confirmou os metadados autorizados do vínculo.".into()); }
    serde_json::from_slice(&bytes.0).map_err(|_| "O Zuza não retornou o contrato de vínculo esperado.".into())
}

/// Finds only the official association of the selected direct child. From may itself be a
/// descendant: its fresh root_session_id is verified through a separate root read. No bind,
/// capability, approval or execution authority is created; opaque native ids fail closed.
pub fn lookup(c: &Connection, tenant: &str, from: &Session, to: &Session) -> Result<Binding, String> {
    inputs(tenant, from, to)?;
    let fresh_from: Metadata = get(c, tenant, &format!("/agent-sessions/{}", from.id))?;
    let fresh_to: Metadata = get(c, tenant, &format!("/agent-sessions/{}", to.id))?;
    // Never follow a returned root id before validating the selected project and both ids.
    pair_scope(from, to, &fresh_from, &fresh_to)?;
    let root: Metadata = get(c, tenant, &format!("/agent-sessions/{}", fresh_from.root_session_id))?;
    scope(from, to, &fresh_from, &fresh_to, &root)?;
    let view: View = get(c, tenant, &format!("/collaborations/{}?after=0&wait=0&limit=1", root.session_id))?;
    resolve(&fresh_from, &fresh_to, &root, view, crate::util::now())
}

#[cfg(test)]
mod tests {
    use super::*;
    const ROOT: &str = "00000000-0000-0000-0000-000000000001";
    const FROM: &str = "00000000-0000-0000-0000-000000000002";
    const TO: &str = "00000000-0000-0000-0000-000000000003";
    const NATIVE: &str = "00112233-4455-6677-8899-aabbccddeeff";
    const PROJECT: &str = "zuza:example";
    fn meta(id: &str, parent: Option<&str>) -> Metadata {
        Metadata { session_id: id.into(), project_key: PROJECT.into(), root_session_id: ROOT.into(),
            parent_session_id: parent.map(str::to_string), lifecycle: "active".into() }
    }
    fn session(id: &str, parent: Option<&str>) -> Session {
        Session { id: id.into(), project: PROJECT.into(), parent: parent.map(str::to_string), title: "Referência sintética".into(), agent: "Zuza".into(), status: "active".into() }
    }
    fn view(kind: &str) -> View {
        serde_json::from_value(serde_json::json!({
            "root": { "session_id": ROOT, "lifecycle":"active" }, "participants_truncated": false,
            "participants": [
                {"session_id":FROM,"lifecycle":"active","executor_kind":null,"binding":null,"usage":{"reported":null}},
                {"session_id":TO,"lifecycle":"active","executor_kind":kind,"usage":{"reported":{"input":12,"output":34}},
                 "binding":{"bind_state":"bound","turn_state":"idle","native_session_id":NATIVE,"active_turn_ref":null,"lease_expires_at":"2026-12-28T12:00:30.000Z"}}
            ], "messages":[{"body":"private-message-not-retained"}], "activity":[{"action":{"detail":"private-event-not-retained"}}]
        })).unwrap()
    }
    fn now() -> i64 { parse_time("2026-12-28T12:00:00Z").unwrap() }
    fn resolve_view(view: View) -> Result<Binding, String> { resolve(&meta(FROM, Some(ROOT)), &meta(TO, Some(FROM)), &meta(ROOT, None), view, now()) }

    #[test]
    fn official_executor_names_are_the_only_provider_mapping() {
        for (kind, provider) in [("codex", Provider::Codex), ("claude-code", Provider::Claude), ("agy", Provider::Antigravity)] {
            let binding = resolve_view(view(kind)).unwrap();
            assert_eq!(binding, Binding { provider, native_id: NATIVE.into(), in_turn: false, usage: Some((12,34)) });
            assert!(!format!("{binding:?}").contains("private-"));
        }
        for kind in ["grok", "zuza-agent", "Codex", "claude", "title-says-codex"] { assert!(resolve_view(view(kind)).is_err()); }
    }
    #[test]
    fn scope_requires_the_exact_direct_child_and_its_actual_root_even_for_a_nested_sender() {
        let from = session(FROM, Some(ROOT));
        let to = session(TO, Some(FROM));
        assert!(inputs(ROOT, &from, &to).is_ok());
        assert!(scope(&from, &to, &meta(FROM, Some(ROOT)), &meta(TO, Some(FROM)), &meta(ROOT, None)).is_ok());
        let mut other = meta(TO, Some(FROM)); other.project_key = "zuza:other".into();
        assert!(scope(&from, &to, &meta(FROM, Some(ROOT)), &other, &meta(ROOT, None)).is_err());
        let mut other = meta(TO, Some(FROM)); other.root_session_id = NATIVE.into();
        assert!(scope(&from, &to, &meta(FROM, Some(ROOT)), &other, &meta(ROOT, None)).is_err());
        assert!(scope(&from, &to, &meta(FROM, Some(ROOT)), &meta(TO, Some(ROOT)), &meta(ROOT, None)).is_err());
        assert!(inputs("not-a-tenant", &from, &to).is_err());
        assert!(inputs(ROOT, &from, &session(TO, Some(ROOT))).is_err());
    }
    #[test]
    fn an_exact_bound_native_uuid_with_a_live_lease_is_required() {
        let mut v = view("codex"); v.participants[1].binding.as_mut().unwrap().bind_state = "disconnected".into();
        assert!(resolve_view(v).is_err());
        let mut v = view("codex"); v.participants[1].binding.as_mut().unwrap().native_session_id = Some("opaque/native/id".into());
        assert!(resolve_view(v).is_err());
        let mut v = view("codex"); v.participants[1].session_id = NATIVE.into();
        assert!(resolve_view(v).is_err());
        let mut v = view("codex"); v.participants_truncated = true;
        assert!(resolve_view(v).is_err());
        let mut v = view("codex"); v.participants[1].session_id = FROM.into();
        assert!(resolve_view(v).is_err());
    }
    #[test]
    fn lease_dates_have_an_explicit_utc_zone_and_cannot_exceed_the_core_lease_bound() {
        assert!(lease("2026-12-28T12:00:01Z", now()));
        assert!(lease("2026-12-28T12:05:00.999Z", now()));
        for raw in ["2026-12-28T12:00:00Z", "2026-12-28T11:59:59Z", "2026-12-28T12:05:01Z", "2026-12-28T12:00:30",
            "2026-12-28T09:00:30-03:00", "2026-12-28", "1798459230", "2026-02-30T12:00:30Z", "2026-12-28T12:00:60Z"] {
            assert!(!lease(raw, now()), "{raw}");
        }
    }
    #[test]
    fn in_turn_and_usage_stay_explicit_and_partial_usage_stays_unknown() {
        let mut v = view("codex");
        let binding = v.participants[1].binding.as_mut().unwrap();
        binding.turn_state = "in_turn".into(); binding.active_turn_ref = Some("native-turn:1".into());
        assert!(resolve_view(v).unwrap().in_turn);
        let mut v = view("codex"); v.participants[1].binding.as_mut().unwrap().turn_state = "in_turn".into();
        assert!(resolve_view(v).is_err());
        let mut v = view("codex"); v.participants[1].binding.as_mut().unwrap().active_turn_ref = Some("stale".into());
        assert!(resolve_view(v).is_err());
        let mut v = view("codex"); v.participants[1].usage.reported.as_mut().unwrap().output = None;
        assert_eq!(resolve_view(v).unwrap().usage, None);
        let mut v = view("codex"); v.participants[1].usage.reported = None;
        assert_eq!(resolve_view(v).unwrap().usage, None);
    }
}
