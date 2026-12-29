//! Metadata-only observations of explicitly enabled local coding sessions.
//!
//! No parser retains messages, prompts, tool arguments, reasoning, credentials or arbitrary launch
//! targets. Unknown JSON fields are skipped by serde rather than loaded into a generic JSON tree.
use crate::date::Date;
use serde::{Deserialize, Serialize};

pub const MAX_LINE_BYTES: usize = 256 * 1024;
pub const MAX_TITLE_CHARS: usize = 240;
pub const MAX_PROJECT_CHARS: usize = 80;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Provider {
    #[default]
    Codex,
    Claude,
    Antigravity,
}
impl Provider {
    pub fn name(self) -> &'static str {
        match self {
            Self::Codex => "Codex",
            Self::Claude => "Claude Code",
            Self::Antigravity => "Antigravity",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    Working,
    Waiting,
    Approval,
    Reviewing,
    Blocked,
    TurnEnded,
    Interrupted,
    Failed,
    Recent,
    Idle,
    #[default]
    Unknown,
}
impl Status {
    pub fn waiting(self) -> bool {
        matches!(self, Self::Waiting | Self::Approval | Self::Blocked)
    }
    pub fn running(self) -> bool {
        matches!(self, Self::Working | Self::Reviewing)
    }
    pub fn open_turn(self) -> bool {
        self.waiting() || self.running()
    }
    pub fn description(self) -> &'static str {
        match self {
            Self::Working => "Em andamento",
            Self::Waiting => "Aguarda resposta",
            Self::Approval => "Aguarda aprovação",
            Self::Reviewing => "Em revisão",
            Self::Blocked => "Bloqueada",
            Self::TurnEnded => "Turno concluído",
            Self::Interrupted => "Interrompida",
            Self::Failed => "Falha no turno",
            Self::Recent => "Atividade recente",
            Self::Idle => "Inativa",
            Self::Unknown => "Sem confirmação",
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::Working => "Working",
            Self::Waiting => "Waiting",
            Self::Approval => "Awaiting approval",
            Self::Reviewing => "In review",
            Self::Blocked => "Blocked",
            Self::TurnEnded => "Turn completed",
            Self::Interrupted => "Interrupted",
            Self::Failed => "Turn failed",
            Self::Recent => "Recent activity",
            Self::Idle => "Idle",
            Self::Unknown => "Unknown",
        }
    }
    /// Work that needs a person comes first. Recency is not proof of a running turn.
    pub fn rank(self) -> u8 {
        match self {
            Self::Waiting | Self::Approval | Self::Blocked => 0,
            Self::Working | Self::Reviewing => 1,
            Self::Recent => 2,
            Self::Idle | Self::TurnEnded | Self::Interrupted | Self::Failed => 3,
            Self::Unknown => 4,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Session {
    pub provider: Provider,
    pub id: String,
    pub title: String,
    pub project: String,
    pub status: Status,
    pub updated_at: i64,
    /// True only when this source has a supported route to this specific session.
    pub exact_open: bool,
}

impl Session {
    /// Index fallbacks contain an abbreviated ID. Keep identifiers for routing only.
    pub fn display_title(&self) -> &str {
        let short = self.id.get(..8).unwrap_or(&self.id);
        for value in [self.title.trim(), self.project.trim()] {
            if value.is_empty() || uuid(value) || value == self.id || value == short { continue; }
            if !short.is_empty() && value.ends_with(short) && value.starts_with(self.provider.name()) { continue; }
            return value;
        }
        "Conversa sem título"
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Catalog {
    pub sessions: Vec<Session>,
    pub note: String,
}

/// Only a canonical UUID is accepted, never a path, query, fragment, URL or shell expression.
pub fn uuid(raw: &str) -> bool {
    raw.len() == 36 && raw.bytes().enumerate().all(|(i, b)| if matches!(i, 8 | 13 | 18 | 23) { b == b'-' } else { b.is_ascii_hexdigit() })
}

/// Plain display text with bounded Unicode length. It is never interpreted as an action.
pub fn clean_text(raw: &str, limit: usize) -> String {
    let plain: String = raw
        .chars()
        .map(|c| match c {
            c if c.is_control() => ' ',
            '\u{061c}' | '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}' | '\u{2066}'..='\u{2069}' | '\u{feff}' => ' ',
            c => c,
        })
        .collect();
    plain.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(limit).collect()
}

/// The only session URL currently supported by this core module.
pub fn codex_link(id: &str) -> Option<String> {
    uuid(id).then(|| format!("codex://threads/{id}"))
}

/// Unix seconds from an integer string or RFC 3339 timestamp, including numeric UTC offsets.
/// Invalid dates, omitted time zones and leap seconds are not silently normalized.
pub fn parse_time(raw: &str) -> Option<i64> {
    if raw.is_empty() || raw.len() > 128 {
        return None;
    }
    if raw.bytes().all(|b| b.is_ascii_digit()) {
        return raw.parse::<i64>().ok();
    }
    let b = raw.as_bytes();
    if b.len() < 20 || !b.is_ascii() || b[4] != b'-' || b[7] != b'-' || !matches!(b[10], b'T' | b't') || b[13] != b':' || b[16] != b':' {
        return None;
    }
    let digits = |start: usize, end: usize| -> Option<i64> {
        b.get(start..end)?.iter().all(u8::is_ascii_digit).then(|| raw[start..end].parse().ok()).flatten()
    };
    let date = Date::new(digits(0, 4)? as i32, digits(5, 7)? as u8, digits(8, 10)? as u8);
    if !(1..=12).contains(&date.m) || date.d == 0 || date.d > date.month_len() {
        return None;
    }
    let (hour, minute, second) = (digits(11, 13)?, digits(14, 16)?, digits(17, 19)?);
    if hour > 23 || minute > 59 || second > 59 {
        return None;
    }
    let mut at = 19;
    if b.get(at) == Some(&b'.') {
        at += 1;
        let start = at;
        while b.get(at).is_some_and(u8::is_ascii_digit) {
            at += 1;
        }
        if at == start {
            return None;
        }
    }
    let offset = match b.get(at)? {
        b'Z' | b'z' if at + 1 == b.len() => 0,
        sign @ (b'+' | b'-') if at + 6 == b.len() && b[at + 3] == b':' => {
            let (h, m) = (digits(at + 1, at + 3)?, digits(at + 4, at + 6)?);
            if h > 23 || m > 59 {
                return None;
            }
            let seconds = h * 3600 + m * 60;
            if *sign == b'+' { seconds } else { -seconds }
        }
        _ => return None,
    };
    let seconds = date.days().checked_mul(86_400)?.checked_add(hour * 3600 + minute * 60 + second)?.checked_sub(offset)?;
    (seconds >= 0).then_some(seconds)
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Time {
    Number(i64),
    Text(String),
}
impl Time {
    fn seconds(&self) -> Option<i64> {
        match self {
            Self::Number(n) => (*n >= 0).then_some(*n),
            Self::Text(s) => parse_time(s),
        }
    }
}

#[derive(Deserialize)]
struct CodexIndex {
    id: String,
    thread_name: String,
    updated_at: Time,
}

pub fn codex_index_line(line: &str) -> Option<(String, String, i64)> {
    if line.len() > MAX_LINE_BYTES {
        return None;
    }
    let row: CodexIndex = serde_json::from_str(line).ok()?;
    if !uuid(&row.id) {
        return None;
    }
    Some((row.id, clean_text(&row.thread_name, MAX_TITLE_CHARS), row.updated_at.seconds()?))
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Metadata {
    pub id: Option<String>,
    /// A basename only, never a complete project directory.
    pub project: Option<String>,
    pub time: Option<i64>,
}

#[derive(Deserialize, Default)]
struct MetadataFields {
    #[serde(default, rename = "type")]
    kind: String,
    #[serde(default, alias = "session_id", alias = "sessionId")]
    id: Option<String>,
    #[serde(default)]
    cwd: Option<String>,
    #[serde(default)]
    timestamp: Option<Time>,
    #[serde(default)]
    payload: Option<Header>,
}
#[derive(Deserialize, Default)]
struct Header {
    #[serde(default, alias = "session_id", alias = "sessionId")]
    id: Option<String>,
    #[serde(default)]
    cwd: Option<String>,
    #[serde(default)]
    timestamp: Option<Time>,
}

/// Extracts a Codex session_meta header or Claude's top-level sessionId/cwd metadata.
pub fn metadata_line(line: &str) -> Option<Metadata> {
    if line.len() > MAX_LINE_BYTES {
        return None;
    }
    let row: MetadataFields = serde_json::from_str(line).ok()?;
    let nested = (row.kind == "session_meta").then_some(row.payload).flatten().unwrap_or_default();
    let id = row.id.or(nested.id).filter(|s| uuid(s));
    let project = row.cwd.or(nested.cwd).and_then(|p| {
        let name = p.trim_end_matches(['/', '\\']).rsplit(['/', '\\']).next()?;
        let name = clean_text(name, MAX_PROJECT_CHARS);
        (!name.is_empty() && name != "." && name != "..").then_some(name)
    });
    let time = row.timestamp.or(nested.timestamp).and_then(|t| t.seconds());
    (id.is_some() || project.is_some()).then_some(Metadata { id, project, time })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Event {
    pub time: i64,
    pub status: Status,
}
#[derive(Deserialize)]
struct EventFields {
    #[serde(rename = "type")]
    kind: String,
    timestamp: Time,
    #[serde(default)]
    payload: Option<EventPayload>,
}
#[derive(Deserialize)]
struct EventPayload {
    #[serde(default, rename = "type")]
    kind: String,
    #[serde(default)]
    turn_id: Option<String>,
}

/// Only explicit lifecycle markers establish Working, Waiting or Idle. Item/token events mean
/// Recent and must not overwrite an independently observed unfinished turn in the scanner.
pub fn event_line(line: &str) -> Option<Event> {
    event_with_turn(line).map(|(event, _)| event)
}

/// A validated correlation key for a lifecycle boundary or a progress item.
/// Usage counters and free-form content are never proof of a running turn.
pub fn event_with_turn(line: &str) -> Option<(Event, Option<String>)> {
    if line.len() > MAX_LINE_BYTES {
        return None;
    }
    let row: EventFields = serde_json::from_str(line).ok()?;
    let kind = if row.kind == "event_msg" { row.payload.as_ref()?.kind.as_str() } else { row.kind.as_str() };
    let status = match kind {
        "task_started" | "turn_started" | "turn.started" => Status::Working,
        "task_complete" | "task_completed" | "turn_complete" | "turn_completed" | "turn.completed" => Status::TurnEnded,
        "turn_aborted" | "turn_interrupted" => Status::Interrupted,
        "task_failed" | "turn_failed" | "turn.failed" => Status::Failed,
        "approval_requested" | "approval_required" => Status::Approval,
        "waiting_for_input" => Status::Waiting,
        "review_started" => Status::Reviewing,
        "task_blocked" | "turn_blocked" => Status::Blocked,
        "item_started" | "item_completed" | "token_count" | "item.started" | "item.completed" => Status::Recent,
        _ => return None,
    };
    let correlate = status != Status::Recent || matches!(kind, "item_started" | "item_completed" | "item.started" | "item.completed");
    let turn = row.payload.and_then(|p| p.turn_id).filter(|id| correlate && uuid(id));
    Some((Event { time: row.timestamp.seconds()?, status }, turn))
}

#[cfg(test)]
mod tests {
    use super::*;
    const ID: &str = "00112233-4455-6677-8899-aabbccddeeff";

    #[test]
    fn progress_correlates_by_uuid_only() {
        for (kind, id, linked) in [("task_started", ID, true), ("item_completed", ID, true), ("token_count", ID, false), ("item_started", "invalid", false)] {
            let line = format!(r#"{{"type":"event_msg","timestamp":15,"payload":{{"type":"{kind}","turn_id":"{id}"}}}}"#);
            let (ev, link) = event_with_turn(&line).unwrap();
            assert_eq!(link.as_deref(), linked.then_some(ID));
            assert_eq!(ev.status.running(), kind == "task_started");
        }
    }

    #[test]
    fn target_is_a_uuid_in_a_fixed_codex_route() {
        assert!(uuid(ID));
        assert!(uuid(&ID.to_uppercase()));
        assert_eq!(codex_link(ID).as_deref(), Some("codex://threads/00112233-4455-6677-8899-aabbccddeeff"));
        for bad in ["", "00112233445566778899aabbccddeeff", "00112233-4455-6677-8899-aabbccddeefg", "00112233-4455-6677-8899-aabbccddeeff?cmd=x", "../../session", "https://invalid.example", "00112233_4455-6677-8899-aabbccddeeff"] {
            assert!(!uuid(bad));
            assert!(codex_link(bad).is_none());
        }
    }

    #[test]
    fn display_text_cannot_hide_control_or_bidi_characters() {
        assert_eq!(clean_text(" \u{202e}Codex\n\t local\0 ", 80), "Codex local");
        assert_eq!(clean_text("ééé", 2), "éé");
        assert!(clean_text("abc", 0).is_empty());
        assert_eq!(clean_text("$(command); codex://something", 80), "$(command); codex://something", "labels remain plain data, not launch targets");
    }

    #[test]
    fn rfc3339_offsets_fraction_and_integer_seconds_agree() {
        for (s, expected) in [("0", 0), ("1970-01-01T00:00:00Z", 0), ("1970-01-01T03:00:00+03:00", 0), ("1969-12-31T21:00:00-03:00", 0), ("1970-01-01t00:01:01.123456789z", 61), ("2000-02-29T12:00:00Z", 951825600), ("1798471331", 1798471331)] {
            assert_eq!(parse_time(s), Some(expected), "{s}");
        }
    }

    #[test]
    fn invalid_timestamps_are_not_normalized() {
        for s in ["", "-1", "1.5", "9223372036854775808", "1970-01-01T00:00:00", "1970-01-01T00:00:00.Z", "1970-01-01T24:00:00Z", "1970-01-01T00:60:00Z", "1970-01-01T00:00:60Z", "2025-02-29T00:00:00Z", "2000-13-01T00:00:00Z", "2000-01-00T00:00:00Z", "2000-01-01T00:00:00+24:00", "2000-01-01T00:00:00+00:60", "2000-01-01T00:00:00Zextra", "é000-01-01T00:00:00Z"] {
            assert_eq!(parse_time(s), None, "{s}");
        }
    }

    #[test]
    fn index_extracts_only_display_metadata() {
        let line = format!(r#"{{"id":"{ID}","thread_name":"  Demo\n session ","updated_at":"1970-01-01T00:00:10Z","messages":[{{"content":"not retained"}}],"url":"https://invalid.example"}}"#);
        assert_eq!(codex_index_line(&line), Some((ID.into(), "Demo session".into(), 10)));
        assert!(codex_index_line(r#"{"id":"bad","thread_name":"test","updated_at":1}"#).is_none());
        assert!(codex_index_line(r#"{"id":"00112233-4455-6677-8899-aabbccddeeff","thread_name":"test","updated_at":-1}"#).is_none());
    }

    #[test]
    fn headers_keep_only_uuid_basename_and_time() {
        let codex = format!(r#"{{"type":"session_meta","timestamp":"1970-01-01T00:00:10Z","payload":{{"id":"{ID}","cwd":"D:\\projects\\demo","base_instructions":{{"text":"not retained"}},"source":{{"subagent":"irrelevant"}}}}}}"#);
        assert_eq!(metadata_line(&codex), Some(Metadata { id: Some(ID.into()), project: Some("demo".into()), time: Some(10) }));
        let claude = format!(r#"{{"type":"assistant","sessionId":"{ID}","cwd":"/projects/demo/","timestamp":12,"message":{{"content":"not retained"}}}}"#);
        assert_eq!(metadata_line(&claude), Some(Metadata { id: Some(ID.into()), project: Some("demo".into()), time: Some(12) }));
        assert!(metadata_line(r#"{"type":"response_item","timestamp":12,"payload":{"id":"00112233-4455-6677-8899-aabbccddeeff","cwd":"/private"}}"#).is_none());
    }

    #[test]
    fn only_explicit_events_establish_lifecycle_state() {
        for (kind, status) in [("task_started", Status::Working), ("task_complete", Status::TurnEnded), ("turn_aborted", Status::Interrupted), ("approval_requested", Status::Approval), ("turn.failed", Status::Failed), ("waiting_for_input", Status::Waiting), ("review_started", Status::Reviewing), ("task_blocked", Status::Blocked), ("item_started", Status::Recent), ("item_completed", Status::Recent), ("token_count", Status::Recent)] {
            let line = format!(r#"{{"type":"event_msg","timestamp":"1970-01-01T00:00:10Z","payload":{{"type":"{kind}","message":"not retained","arguments":{{"command":"not retained"}}}}}}"#);
            assert_eq!(event_line(&line), Some(Event { time: 10, status }), "{kind}");
        }
        assert_eq!(event_line(r#"{"type":"turn.started","timestamp":15}"#), Some(Event { time: 15, status: Status::Working }));
        assert!(event_line(r#"{"type":"event_msg","timestamp":15,"payload":{"type":"unknown_future_marker","status":"working"}}"#).is_none());
        assert!(event_line(r#"{"type":"response_item","timestamp":15,"payload":{"type":"task_started"}}"#).is_none());
        assert!(event_line(r#"{"type":"event_msg","timestamp":15,"payload":{"type":"agent_reasoning","text":"not retained"}}"#).is_none());
    }

    #[test]
    fn malformed_partial_and_oversize_records_are_ignored() {
        for line in ["", "{", "[]", "null", r#"{"type":"event_msg","payload":{"type":"task_started"}}"#, r#"{"type":"event_msg","timestamp":-1,"payload":{"type":"task_started"}}"#] {
            assert!(event_line(line).is_none());
        }
        let huge = " ".repeat(MAX_LINE_BYTES + 1);
        assert!(event_line(&huge).is_none());
        assert!(metadata_line(&huge).is_none());
        assert!(codex_index_line(&huge).is_none());
    }

    #[test]
    fn actionability_does_not_come_from_a_title_or_provider_process() {
        assert_eq!(Session::default().status, Status::Unknown);
        assert!(!Session::default().exact_open);
        assert!(Catalog::default().sessions.is_empty());
        assert!(Status::Waiting.rank() < Status::Working.rank());
        assert!(Status::Working.rank() < Status::Recent.rank());
    }
}
