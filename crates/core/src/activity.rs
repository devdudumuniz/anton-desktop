//! An explicit, local publication of active work. Never infers work from private app records.
use serde::Deserialize;
use std::collections::HashSet;
use std::fmt;

pub const MAX_BYTES: usize = 256 * 1024;
pub const MAX_ITEMS: usize = 64;
pub const TTL_SECONDS: i64 = 120;
pub const MAX_ID_CHARS: usize = 96;
pub const MAX_AGENT_CHARS: usize = 80;
pub const MAX_TASK_CHARS: usize = 240;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Phase {
    Running,
    Waiting,
    Completed,
    Failed,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Activity {
    pub id: String,
    pub agent: String,
    pub task: String,
    pub state: Phase,
    pub started_at: i64,
    pub heartbeat_at: i64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Source {
    #[default]
    Unpublished,
    Published,
    Unavailable,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Feed {
    pub updated_at: i64,
    pub activities: Vec<Activity>,
    source: Source,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Freshness {
    Unpublished,
    Unavailable,
    Fresh,
    Stale,
    Future,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Snapshot<'a> {
    pub freshness: Freshness,
    pub activities: Vec<&'a Activity>,
}

/// Errors contain no input values: a local publisher may have included private text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ParseError {
    TooLarge,
    InvalidJson,
    UnsupportedVersion,
    TooManyActivities,
    DuplicateId,
    InvalidText,
    InvalidTime,
}
impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::TooLarge => "activity publication is too large",
            Self::InvalidJson => "activity publication has an invalid schema",
            Self::UnsupportedVersion => "activity publication version is unsupported",
            Self::TooManyActivities => "activity publication has too many entries",
            Self::DuplicateId => "activity publication contains duplicate identifiers",
            Self::InvalidText => "activity publication has empty or oversized text",
            Self::InvalidTime => "activity publication has invalid timestamps",
        })
    }
}
impl std::error::Error for ParseError {}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Publication {
    version: u64,
    updated_at: i64,
    activities: Vec<Entry>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Entry {
    id: String,
    agent: String,
    task: String,
    state: Phase,
    started_at: i64,
    heartbeat_at: i64,
}

fn text(raw: &str, limit: usize) -> Result<String, ParseError> {
    // Flatten control characters and remove invisible direction overrides. This text is display
    // data, never markup, a URL, a command, a file path or a shell action.
    let plain: String = raw
        .chars()
        .map(|c| match c {
            c if c.is_control() => ' ',
            '\u{061c}' | '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}' | '\u{2066}'..='\u{2069}' | '\u{feff}' => ' ',
            c => c,
        })
        .collect();
    let clean = plain.split_whitespace().collect::<Vec<_>>().join(" ");
    if clean.is_empty() || clean.chars().count() > limit {
        Err(ParseError::InvalidText)
    } else {
        Ok(clean)
    }
}

impl Feed {
    pub fn parse(json: &str) -> Result<Self, ParseError> {
        if json.len() > MAX_BYTES {
            return Err(ParseError::TooLarge);
        }
        let raw: Publication = serde_json::from_str(json).map_err(|_| ParseError::InvalidJson)?;
        if raw.version != 1 {
            return Err(ParseError::UnsupportedVersion);
        }
        if raw.updated_at < 0 {
            return Err(ParseError::InvalidTime);
        }
        if raw.activities.len() > MAX_ITEMS {
            return Err(ParseError::TooManyActivities);
        }
        let mut ids = HashSet::new();
        let mut activities = Vec::with_capacity(raw.activities.len());
        for e in raw.activities {
            if e.started_at < 0 || e.heartbeat_at < e.started_at || e.heartbeat_at > raw.updated_at {
                return Err(ParseError::InvalidTime);
            }
            let id = text(&e.id, MAX_ID_CHARS)?;
            if !ids.insert(id.clone()) {
                return Err(ParseError::DuplicateId);
            }
            activities.push(Activity { id, agent: text(&e.agent, MAX_AGENT_CHARS)?, task: text(&e.task, MAX_TASK_CHARS)?, state: e.state, started_at: e.started_at, heartbeat_at: e.heartbeat_at });
        }
        Ok(Self { updated_at: raw.updated_at, activities, source: Source::Published })
    }

    /// A read/parse failure is different from an absent publication. Do not preserve false activity.
    pub fn unavailable() -> Self {
        Self { source: Source::Unavailable, ..Self::default() }
    }

    /// `now` is Unix seconds in UTC, not the shell's local-time representation.
    pub fn snapshot(&self, now: i64) -> Snapshot<'_> {
        let freshness = match self.source {
            Source::Unpublished => Freshness::Unpublished,
            Source::Unavailable => Freshness::Unavailable,
            Source::Published if now < self.updated_at => Freshness::Future,
            Source::Published if now.saturating_sub(self.updated_at) > TTL_SECONDS => Freshness::Stale,
            Source::Published => Freshness::Fresh,
        };
        let mut activities: Vec<_> = self
            .activities
            .iter()
            .filter(|a| freshness == Freshness::Fresh && matches!(a.state, Phase::Running | Phase::Waiting) && a.heartbeat_at <= now && now.saturating_sub(a.heartbeat_at) <= TTL_SECONDS)
            .collect();
        // Waiting work first, then most recent heartbeat, with deterministic ties.
        activities.sort_by(|a, b| {
            let waiting = |a: &Activity| a.state == Phase::Waiting;
            waiting(b).cmp(&waiting(a)).then_with(|| b.heartbeat_at.cmp(&a.heartbeat_at)).then_with(|| a.id.cmp(&b.id))
        });
        Snapshot { freshness, activities }
    }

    pub fn visible(&self, now: i64) -> Vec<&Activity> {
        self.snapshot(now).activities
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{json, Value};

    fn entry(id: &str, state: &str, heartbeat: i64) -> Value {
        json!({"id":id,"agent":"Codex","task":"Build the desktop panel","state":state,"started_at":1,"heartbeat_at":heartbeat})
    }
    fn publication(at: i64, entries: Vec<Value>) -> Value {
        json!({"version":1,"updated_at":at,"activities":entries})
    }
    fn parse(v: Value) -> Result<Feed, ParseError> {
        Feed::parse(&v.to_string())
    }

    #[test]
    fn only_live_work_is_visible_and_waiting_comes_first() {
        let f = parse(publication(1000, vec![entry("done", "completed", 1000), entry("working", "running", 1000), entry("failed", "failed", 1000), entry("wait", "waiting", 999)])).unwrap();
        let view = f.snapshot(1000);
        assert_eq!(view.freshness, Freshness::Fresh);
        assert_eq!(view.activities.iter().map(|a| a.id.as_str()).collect::<Vec<_>>(), ["wait", "working"]);
    }

    #[test]
    fn heartbeat_and_publication_both_expire_without_another_read() {
        let f = parse(publication(1000, vec![entry("old", "running", 879), entry("edge", "running", 880)])).unwrap();
        assert_eq!(f.visible(1000).iter().map(|a| a.id.as_str()).collect::<Vec<_>>(), ["edge"]);
        assert!(f.visible(1001).is_empty(), "an entry expires even while the publication is fresh");
        assert_eq!(f.snapshot(1120).freshness, Freshness::Fresh);
        assert_eq!(f.snapshot(1121).freshness, Freshness::Stale);
        assert!(f.visible(i64::MAX).is_empty());
    }

    #[test]
    fn missing_invalid_and_future_are_not_reported_as_current_work() {
        assert_eq!(Feed::default().snapshot(1000).freshness, Freshness::Unpublished);
        assert_eq!(Feed::unavailable().snapshot(1000).freshness, Freshness::Unavailable);
        let f = parse(publication(1000, vec![entry("future", "running", 1000)])).unwrap();
        assert_eq!(f.snapshot(999).freshness, Freshness::Future);
        assert!(f.visible(999).is_empty());
        assert_eq!(f.snapshot(-1).freshness, Freshness::Future);
    }

    #[test]
    fn schema_version_and_timestamps_are_checked() {
        let mut v = publication(1000, vec![entry("a", "running", 1000)]);
        v["version"] = json!(2);
        assert_eq!(parse(v.clone()), Err(ParseError::UnsupportedVersion));
        v["version"] = json!(1);
        v["activities"][0]["state"] = json!("idle");
        assert_eq!(parse(v), Err(ParseError::InvalidJson));
        assert_eq!(Feed::parse("{"), Err(ParseError::InvalidJson));
        assert_eq!(Feed::parse(r#"{"version":1,"updated_at":1000}"#), Err(ParseError::InvalidJson));
        let mut v = publication(1000, vec![entry("a", "running", 1000)]);
        v["url"] = json!("https://invalid.example");
        assert_eq!(parse(v), Err(ParseError::InvalidJson));
        for (updated, started, heartbeat) in [(-1, 0, 0), (1000, -1, 10), (1000, 20, 10), (1000, 1, 1001)] {
            let mut e = entry("a", "running", heartbeat);
            e["started_at"] = json!(started);
            assert_eq!(parse(publication(updated, vec![e])), Err(ParseError::InvalidTime));
        }
    }

    #[test]
    fn duplicate_normalized_ids_are_rejected() {
        assert_eq!(parse(publication(10, vec![entry("same", "running", 10), entry("same", "completed", 10)])), Err(ParseError::DuplicateId));
        assert_eq!(parse(publication(10, vec![entry(" a ", "running", 10), entry("a", "waiting", 10)])), Err(ParseError::DuplicateId));
    }

    #[test]
    fn text_is_bounded_and_control_characters_are_neutralized() {
        let mut e = entry("a", "running", 10);
        e["agent"] = json!(" Codex\n\t\u{202e} helper\0 ");
        let f = parse(publication(10, vec![e])).unwrap();
        assert_eq!(f.activities[0].agent, "Codex helper");
        let mut e = entry("a", "running", 10);
        e["task"] = json!("é".repeat(MAX_TASK_CHARS));
        assert!(parse(publication(10, vec![e.clone()])).is_ok(), "limits count Unicode characters");
        e["task"] = json!("é".repeat(MAX_TASK_CHARS + 1));
        assert_eq!(parse(publication(10, vec![e])), Err(ParseError::InvalidText));
        let mut e = entry("a", "running", 10);
        e["agent"] = json!("\n\0\t");
        assert_eq!(parse(publication(10, vec![e])), Err(ParseError::InvalidText));
    }

    #[test]
    fn publication_limits_do_not_silently_drop_entries() {
        let entries = |n| (0..n).map(|i| entry(&format!("a{i}"), "running", 10)).collect();
        assert_eq!(parse(publication(10, entries(MAX_ITEMS))).unwrap().visible(10).len(), MAX_ITEMS);
        assert_eq!(parse(publication(10, entries(MAX_ITEMS + 1))), Err(ParseError::TooManyActivities));
        assert_eq!(Feed::parse(&" ".repeat(MAX_BYTES + 1)), Err(ParseError::TooLarge));
    }
}
