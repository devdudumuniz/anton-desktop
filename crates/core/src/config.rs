//! Settings. One TOML file; anything missing or wrong falls back to its default.
use crate::color::Color;
use crate::feeds::Town;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;

macro_rules! choice {
    ($(#[$m:meta])* $n:ident { $($v:ident),+ }) => {
        $(#[$m])*
        #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
        #[serde(rename_all = "kebab-case")]
        pub enum $n { #[default] $($v),+ }
        impl $n { pub const ALL: &'static [$n] = &[$($n::$v),+]; }
    };
}

choice!(Edge { Bottom, Top });
choice!(
    /// Which open apps the bar of a screen shows, when there is one on every screen. `MainAndOwn`: all of them on the
    /// main one, elsewhere those with a window there. `Own`: on each those with a window there; pins stay on the main one.
    AppsOn { Everywhere, MainAndOwn, Own }
);
choice!(
    /// When the bar leaves by itself.
    Hide { Never, Covered, Always }
);
choice!(
    /// Which limit of an account stands for all of them.
    Number { Fullest, Session, Week }
);
choice!(
    /// What the numbers and rings of the AI limits stand for.
    Count { Left, Used }
);
choice!(
    /// How much of the AI limits the bar shows: only rings, one inside the other, or also words.
    Detail { Rings, Numbers, Names }
);
choice!(
    /// Which news of the agents in T3 Code the pill tells: none, only when one cannot go on alone, or also when one is done.
    Agents { Off, Needed, All }
);
choice!(
    /// Where an AI account is shown.
    Seat { Bar, Panel, Hidden }
);
choice!(
    /// What the disk island tells: the space that is left, or how busy the drive is.
    DiskShows { Free, Activity }
);
choice!(Glass { Live, Wallpaper, Solid });
choice!(Theme { Dark, Light, Auto });
choice!(MotionStyle { Springy, Calm });
choice!(MotionSpeed { Normal, Relaxed, Snappy });
choice!(Clock { Auto, H24, H12 });
choice!(Units { Celsius, Fahrenheit });
choice!(Size { Normal, Small, Large, Larger });
choice!(Engine { Google, DuckDuckGo, Bing, Brave });

impl Size {
    pub fn factor(self) -> f32 {
        match self {
            Size::Small => 0.88,
            Size::Normal => 1.0,
            Size::Large => 1.14,
            Size::Larger => 1.3,
        }
    }
}

impl Engine {
    pub fn url(self, q: &str) -> String {
        let base = match self {
            Engine::Google => "https://www.google.com/search?q=",
            Engine::DuckDuckGo => "https://duckduckgo.com/?q=",
            Engine::Bing => "https://www.bing.com/search?q=",
            Engine::Brave => "https://search.brave.com/search?q=",
        };
        format!("{base}{}", crate::search::encode(q))
    }
    pub fn name(self) -> &'static str {
        match self {
            Engine::Google => "Google",
            Engine::DuckDuckGo => "DuckDuckGo",
            Engine::Bing => "Bing",
            Engine::Brave => "Brave",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Island {
    Status,
    Pill,
    Apps,
    Resources,
    Memory,
    Cpu,
    Disk,
    Network,
    Ai,
    Github,
    ScreenTime,
    Wallpaper,
    Tray,
    ShowDesktop,
}

impl Island {
    pub const ALL: &'static [Island] = &[
        Island::Status,
        Island::Pill,
        Island::Apps,
        Island::Resources,
        Island::Memory,
        Island::Cpu,
        Island::Disk,
        Island::Network,
        Island::Ai,
        Island::Github,
        Island::ScreenTime,
        Island::Wallpaper,
        Island::Tray,
        Island::ShowDesktop,
    ];
    /// The pill and the apps are the bar itself; the rest can be switched off.
    pub fn fixed(self) -> bool {
        matches!(self, Island::Pill | Island::Apps | Island::Status)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub general: General,
    pub look: Look,
    pub bar: Bar,
    pub home: Home,
    pub weather: WeatherCfg,
    pub search: SearchCfg,
    pub alerts: Alerts,
    pub games: Games,
    pub feeds: Feeds,
    pub ai: Ai,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct General {
    /// `auto`, or the code of one of the languages in `i18n`.
    pub language: String,
    pub name: String,
    pub size: Size,
    pub replace_taskbar: bool,
    pub win_key: bool,
    pub alt_tab: bool,
    pub media_keys: bool,
    /// Win+V opens our list of copied things.
    pub clips_key: bool,
    pub clock: Clock,
    pub week_starts_monday: bool,
    pub welcomed: bool,
    /// Ask GitHub for new versions.
    pub updates: bool,
    /// Record time per application only after the user opts in.
    pub screen_time: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Look {
    pub theme: Theme,
    pub glass: Glass,
    /// 0.3 (clear) – 0.95 (nearly solid).
    pub tint: f32,
    /// `#rrggbb`; empty follows the wallpaper.
    pub accent: String,
    pub font: String,
    pub style: MotionStyle,
    pub speed: MotionSpeed,
    pub marquee: bool,
    pub album_colour: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Bar {
    pub edge: Edge,
    pub order: Vec<Island>,
    /// Version of the CPU/memory layout migration, not a runtime resource limit.
    pub resources_layout: u8,
    pub all_screens: bool,
    /// Only with a bar on every screen.
    pub apps_on: AppsOn,
    /// Open panels beside the bar without moving its islands.
    pub floating_panels: bool,
    pub hide: Hide,
    /// Only while the bar never hides.
    pub reserve_space: bool,
    /// App icon size in device-independent pixels.
    pub icon_size: f32,
    /// Radius of the resting islands, limited by their actual dimensions.
    pub corner_radius: f32,
    /// Total width of the resting row in interface pixels; zero follows its content.
    pub width: f32,
    pub magnify: bool,
    pub middle_click_closes: bool,
    pub labels: bool,
    pub disk: DiskShows,
    /// App ids. `None` until the first change: then the taskbar's own pins are used.
    pub pins: Option<Vec<String>>,
    pub hidden_apps: Vec<String>,
    pub icons: BTreeMap<String, String>,
    pub start_pins: Option<Vec<String>>,
    /// Persistent notification icon identities, in the order they were pinned.
    pub tray_pins: Vec<String>,
}

impl Bar {
    pub fn toggle_tray_pin(&mut self, key: &str) {
        if self.tray_pins.iter().any(|k| k == key) {
            self.tray_pins.retain(|k| k != key);
        } else {
            self.tray_pins.push(key.to_owned());
            if !self.order.contains(&Island::Tray) {
                let at = self.order.iter().position(|i| *i == Island::Status).unwrap_or(0);
                self.order.insert(at, Island::Tray);
            }
        }
    }
}

impl Bar {
    pub const ICON_SIZE_MIN: f32 = 16.0;
    pub const ICON_SIZE_MAX: f32 = 32.0;
    pub const CORNER_RADIUS_MIN: f32 = 0.0;
    pub const CORNER_RADIUS_MAX: f32 = 24.0;
    pub const WIDTH_MIN: f32 = 320.0;
    pub const WIDTH_MAX: f32 = 4096.0;

    /// Numeric editing accepts whole interface pixels, never silently clamps a typo.
    pub fn parse_corner_radius(text: &str) -> Option<f32> {
        Self::parse_pixels(text).filter(|v| (Self::CORNER_RADIUS_MIN..=Self::CORNER_RADIUS_MAX).contains(v))
    }
    /// Zero selects automatic width. Nonzero values are an explicit width request.
    pub fn parse_width(text: &str) -> Option<f32> {
        Self::parse_pixels(text).filter(|v| *v == 0.0 || (Self::WIDTH_MIN..=Self::WIDTH_MAX).contains(v))
    }
    fn parse_pixels(text: &str) -> Option<f32> {
        let text = text.trim();
        if text.is_empty() || text.len() > 8 || !text.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        text.parse::<u32>().ok().map(|v| v as f32)
    }
    pub fn reset_shape(&mut self) {
        self.corner_radius = Self::CORNER_RADIUS_MAX;
        self.width = 0.0;
    }
    /// Shared by glass, mouse regions and the inline preview.
    pub fn radius_for(&self, width: f32, height: f32) -> f32 {
        let finite = |v: f32| if v.is_finite() { v.max(0.0) } else { 0.0 };
        let radius = if self.corner_radius.is_finite() { self.corner_radius.clamp(Self::CORNER_RADIUS_MIN, Self::CORNER_RADIUS_MAX) } else { Self::CORNER_RADIUS_MAX };
        radius.min(finite(width) / 2.0).min(finite(height) / 2.0)
    }
    /// Screen bounds are separate from the preference, so changing monitor keeps the request.
    pub fn manual_width(&self, available: f32) -> Option<f32> {
        if !self.width.is_finite() || self.width <= 0.0 {
            return None;
        }
        let available = if available.is_finite() { available.max(0.0) } else { 0.0 };
        Some(self.width.clamp(Self::WIDTH_MIN, Self::WIDTH_MAX).min(available))
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Home {
    /// Local processor and memory cards.
    pub resources: bool,
    /// Activity explicitly published to our local activity.json feed.
    pub activity: bool,
    /// Opt-in, metadata-only discovery of local coding sessions. Never enabled implicitly.
    pub sessions: bool,
    /// Desktop pins are independent of the bar and agent source permissions.
    pub desktop_resources: bool,
    pub desktop_agents: bool,
    pub desktop_news: bool,
    pub desktop_bids: bool,
    pub media: bool,
    pub timer: bool,
    pub stash: bool,
    pub todo: bool,
    pub notifications: bool,
    pub calendar: bool,
    pub focus_minutes: i64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct WeatherCfg {
    pub town: Option<Town>,
    pub units: Units,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SearchCfg {
    pub engine: Engine,
    pub files: bool,
    pub recent: bool,
    /// Every app below the pins in Start; without it the search still finds them.
    pub all_apps: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Alerts {
    /// Zero leaves the existing local sampling schedule and all notifications unchanged.
    pub cpu_pressure: u8,
    pub memory_pressure: u8,
    pub do_not_disturb: bool,
    pub in_pill: bool,
    pub codes: bool,
    pub seconds: u32,
    pub agents: Agents,
    /// Screenshots wait in the pill for a moment, to be dragged somewhere.
    pub shots: bool,
    pub muted: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Games {
    pub step_aside: bool,
    pub exes: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Feeds {
    pub github: String,
    pub calendars: Vec<String>,
    pub clipboard: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Ai {
    /// Our explicit local task publication. No chat transcript discovery.
    pub team_tasks: bool,
    /// Execution is an explicit opt-in, separate from metadata discovery.
    pub execution: bool,
    pub codex_cli: String,
    pub preferences: crate::preferences::Preferences,
    pub private_conversation: bool,
    pub whisper: bool,
    pub whisper_cli: String,
    pub specialist_root: String,
    pub whisper_model: String,
    /// Local Windows speech recognizer; audio is never retained.
    pub voice: bool,
    pub wake_word: String,
    /// Opt in to local questions. A transcript alone never authorizes an agent action.
    pub voice_send: bool,
    pub voice_organizer: bool,
    pub continuous: bool,
    pub voice_preview: bool,
    pub push_to_talk: bool,
    pub read_aloud: bool,
    pub speech_rate: i32,
    pub speech_volume: u16,
    pub speech_voice: usize,
    pub quiet_nights: bool,
    pub decisions_only: bool,
    pub quiet_start: u8,
    pub quiet_end: u8,
    pub detailed_speech: bool,
    pub routine: Option<crate::routines::Routine>,
    /// Only explicitly requested Codex turn identifiers, never body, tool output or history.
    pub watches: Vec<crate::assistant::Watch>,
    /// Write before sending. Never persist prompts, only the threads awaiting reconciliation.
    pub unconfirmed_sessions: Vec<String>,
    pub zuza_pending: Vec<String>,
    pub zuza_receipts: Vec<crate::assistant::ZuzaReceipt>,
    pub zuza_reviews: Vec<crate::assistant::PendingReview>,
    /// Read what T3 Code knows.
    pub t3: bool,
    /// Read what the Claude app and Claude Code tell.
    pub claude: bool,
    pub codex: bool,
    /// Files and https addresses with numbers of one's own.
    pub sources: Vec<String>,
    pub number: Number,
    pub count: Count,
    pub detail: Detail,
    pub warn: bool,
    /// By account. For the others see `usage::seats`.
    pub accounts: BTreeMap<String, Seat>,
}

impl Default for General {
    fn default() -> Self {
        Self {
            language: "pt".into(),
            name: String::new(),
            size: Size::Normal,
            replace_taskbar: false,
            win_key: false,
            alt_tab: false,
            media_keys: false,
            clips_key: false,
            clock: Clock::Auto,
            week_starts_monday: true,
            welcomed: true,
            updates: false,
            screen_time: false,
        }
    }
}
impl Default for Look {
    fn default() -> Self {
        Self {
            theme: Theme::Auto,
            glass: Glass::Live,
            tint: 0.62,
            accent: String::new(),
            font: String::new(),
            style: MotionStyle::Springy,
            speed: MotionSpeed::Normal,
            marquee: true,
            album_colour: true,
        }
    }
}
impl Default for Bar {
    fn default() -> Self {
        use Island::*;
        Self {
            edge: Edge::Bottom,
            order: vec![Resources, Status, Pill, Apps],
            resources_layout: 1,
            all_screens: true,
            apps_on: AppsOn::Everywhere,
            floating_panels: true,
            hide: Hide::Never,
            reserve_space: false,
            icon_size: 24.0,
            corner_radius: Self::CORNER_RADIUS_MAX,
            width: 0.0,
            magnify: true,
            middle_click_closes: false,
            labels: true,
            disk: DiskShows::Free,
            pins: None,
            hidden_apps: vec![],
            icons: BTreeMap::new(),
            start_pins: None,
            tray_pins: vec![],
        }
    }
}
impl Default for Home {
    fn default() -> Self {
        Self {
            resources: false, activity: true, sessions: false,
            desktop_resources: false, desktop_agents: false, desktop_news: false, desktop_bids: false,
            media: false, timer: false, stash: false, todo: false, notifications: false, calendar: false, focus_minutes: 25,
        }
    }
}
impl Default for WeatherCfg {
    fn default() -> Self {
        Self { town: None, units: Units::Celsius }
    }
}
impl Default for SearchCfg {
    fn default() -> Self {
        Self { engine: Engine::Google, files: false, recent: false, all_apps: true }
    }
}
impl Default for Alerts {
    fn default() -> Self {
        Self { cpu_pressure: 0, memory_pressure: 0, do_not_disturb: false, in_pill: false, codes: false, seconds: 6, agents: Agents::Off, shots: false, muted: vec![] }
    }
}
impl Default for Games {
    fn default() -> Self {
        Self { step_aside: true, exes: vec![] }
    }
}
impl Default for Feeds {
    fn default() -> Self {
        Self { github: String::new(), calendars: vec![], clipboard: false }
    }
}

impl Default for Ai {
    fn default() -> Self {
        Self {
            team_tasks: false, execution: false, codex_cli: String::new(), voice: false, wake_word: "Anton".into(),
            preferences: Default::default(), whisper: false, whisper_cli: String::new(), whisper_model: String::new(),
            specialist_root: String::new(),
            private_conversation: false,
            voice_send: false, voice_organizer: false, continuous: false, voice_preview: false, push_to_talk: false, read_aloud: false, speech_rate: 0,
            quiet_start: 22, quiet_end: 7, decisions_only: false,
            speech_volume: 75, speech_voice: 0, quiet_nights: false, detailed_speech: false, routine: None, watches: vec![],
            unconfirmed_sessions: vec![],
            zuza_pending: vec![], zuza_receipts: vec![], zuza_reviews: vec![],
            t3: false, claude: false, codex: false, sources: vec![], number: Number::Fullest, count: Count::Left,
            detail: Detail::Rings, warn: false, accounts: BTreeMap::new(),
        }
    }
}
impl Ai {
    pub fn silent_at(&self, local_seconds: i64) -> bool {
        if !self.quiet_nights { return false; }
        let (start, end) = (self.quiet_start, self.quiet_end);
        let hour = (crate::date::minutes(local_seconds) / 60) as u8;
        if start >= 24 || end >= 24 || start == end { return true; }
        if start < end { (start..end).contains(&hour) } else { hour >= start || hour < end }
    }
    /// With no opted-in source, do not even discover account files.
    pub fn enabled(&self) -> bool {
        self.t3 || self.claude || self.codex || !self.sources.is_empty()
    }
    /// What to show for a limit of which this share, 0–1, is used.
    pub fn shown(&self, used: f32) -> f32 {
        match self.count {
            Count::Left => 1.0 - used,
            Count::Used => used,
        }
    }
}
impl Config {
    /// One bad value must not throw away the whole file, so each section is read on its own.
    pub fn parse(text: &str) -> Config {
        let Ok(t) = text.parse::<toml::Table>() else { return Config::default() };
        fn section<T: for<'a> Deserialize<'a> + Default + Serialize>(t: &toml::Table, k: &str) -> T {
            let Some(v) = t.get(k) else { return T::default() };
            if let Ok(x) = v.clone().try_into() {
                return x;
            }
            // Drop the keys that do not parse, keep the rest.
            let mut good = toml::Table::new();
            for (key, val) in v.as_table().into_iter().flatten() {
                let mut one = toml::Table::new();
                one.insert(key.clone(), val.clone());
                if toml::Value::Table(one).try_into::<T>().is_ok() {
                    good.insert(key.clone(), val.clone());
                }
            }
            toml::Value::Table(good).try_into().unwrap_or_default()
        }
        let mut c = Config {
            general: section(&t, "general"),
            look: section(&t, "look"),
            bar: section(&t, "bar"),
            home: section(&t, "home"),
            weather: section(&t, "weather"),
            search: section(&t, "search"),
            alerts: section(&t, "alerts"),
            games: section(&t, "games"),
            feeds: section(&t, "feeds"),
            ai: section(&t, "ai"),
        };
        // Presence is checked in the original table: section defaults deliberately use the new
        // layout, whereas a legacy file without the marker needs one idempotent migration.
        let legacy_resources = t.get("bar").and_then(toml::Value::as_table).is_some_and(|bar| !bar.contains_key("resources_layout"));
        if legacy_resources && !c.bar.order.contains(&Island::Resources) {
            if let Some(at) = c.bar.order.windows(2).position(|pair| matches!(pair, [Island::Cpu, Island::Memory] | [Island::Memory, Island::Cpu])) {
                c.bar.order.splice(at..at + 2, [Island::Resources]);
                // These same details now live over the resource island, leaving Home to agents.
                c.home.resources = false;
            }
        }
        c.bar.resources_layout = 1;
        c.repair();
        c
    }
    /// Does anything need the notifications of other programs? If not, nobody reads them.
    pub fn reads_notifications(&self) -> bool {
        self.home.notifications || self.alerts.in_pill || self.alerts.codes
    }
    pub fn repair(&mut self) {
        // A language this version does not have, from a newer one or a typo, follows the system.
        if crate::i18n::find(&self.general.language).is_none() {
            self.general.language = crate::i18n::AUTO.into();
        }
        let mut seen = std::collections::HashSet::new();
        self.bar.order.retain(|i| seen.insert(*i));
        for (must, at) in [(Island::Pill, self.bar.order.len() / 2), (Island::Status, 0), (Island::Apps, usize::MAX)] {
            if !self.bar.order.contains(&must) {
                self.bar.order.insert(at.min(self.bar.order.len()), must);
            }
        }
        self.look.tint = if self.look.tint.is_finite() { self.look.tint.clamp(0.3, 0.95) } else { 0.62 };
        self.bar.icon_size = if self.bar.icon_size.is_finite() { self.bar.icon_size.clamp(Bar::ICON_SIZE_MIN, Bar::ICON_SIZE_MAX).round() } else { 24.0 };
        self.bar.corner_radius = if self.bar.corner_radius.is_finite() { self.bar.corner_radius.clamp(Bar::CORNER_RADIUS_MIN, Bar::CORNER_RADIUS_MAX).round() } else { Bar::CORNER_RADIUS_MAX };
        self.bar.width = if !self.bar.width.is_finite() || self.bar.width <= 0.0 { 0.0 } else { self.bar.width.clamp(Bar::WIDTH_MIN, Bar::WIDTH_MAX).round() };
        if !matches!(self.look.accent.as_str(), "" | "windows") && Color::parse(&self.look.accent).is_none() {
            self.look.accent.clear();
        }
        self.alerts.seconds = self.alerts.seconds.clamp(2, 60);
        for limit in [&mut self.alerts.cpu_pressure, &mut self.alerts.memory_pressure] {
            if !matches!(*limit, 80 | 90 | 95) { *limit = 0; }
        }
        self.home.focus_minutes = self.home.focus_minutes.clamp(1, 240);
    }
    pub fn load(path: &Path) -> Config {
        let Some(t) = crate::store::read(path) else { return Config::default() };
        if t.parse::<toml::Table>().is_err() {
            // A slip made by hand would otherwise be lost for good with the next change.
            let _ = std::fs::copy(path, path.with_extension("broken.toml"));
        }
        Config::parse(&t)
    }
    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        let text = toml::to_string_pretty(self).map_err(std::io::Error::other)?;
        crate::store::write_atomic(path, text.as_bytes())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn local_profile_requires_opt_in_for_private_sources_and_shell_shortcuts() {
        // Even a partial or malformed configuration must retain the local-only starting profile.
        for text in ["", "[home]\nresources = true", "not toml ["] {
            let c = Config::parse(text);
            assert_eq!(c.general.language, "pt");
            assert_eq!(c.bar.icon_size, 24.0);
            assert_eq!(c.bar.order, [Island::Resources, Island::Status, Island::Pill, Island::Apps]);
            assert_eq!(c.home.resources, text.contains("resources = true"));
            assert!(c.home.activity);
            assert!(!c.home.sessions, "local session discovery needs explicit opt-in, including older profiles");
            assert!(!c.home.desktop_resources && !c.home.desktop_agents && !c.home.desktop_news && !c.home.desktop_bids);
            assert!(!c.home.media && !c.home.timer && !c.home.stash && !c.home.todo && !c.home.calendar);
            assert!(!c.reads_notifications() && !c.feeds.clipboard && !c.alerts.shots);
            assert!(!c.general.updates && !c.general.screen_time);
            assert!(!c.general.replace_taskbar && !c.general.win_key && !c.general.alt_tab && !c.general.clips_key && !c.general.media_keys);
            assert!(!c.ai.enabled());
            assert!(!c.ai.team_tasks && !c.ai.execution && !c.ai.voice && !c.ai.voice_send, "agent tasks, execution and microphone are separate opt-ins");
            assert!(!c.ai.push_to_talk && !c.ai.continuous && !c.ai.read_aloud && !c.ai.voice_organizer);
            assert!(!c.ai.whisper && c.ai.whisper_cli.is_empty() && c.ai.whisper_model.is_empty());
            assert!(c.ai.watches.is_empty() && c.ai.routine.is_none());
            assert!(c.ai.unconfirmed_sessions.is_empty());
            assert!(c.ai.zuza_pending.is_empty() && c.ai.zuza_receipts.is_empty());
            assert!(c.feeds.github.is_empty() && c.feeds.calendars.is_empty() && c.weather.town.is_none());
        }
    }

    #[test]
    fn desktop_pins_round_trip_independently_of_source_permissions() {
        let c = Config::parse("[home]\ndesktop_resources = true\ndesktop_agents = true\ndesktop_bids = true\n");
        let saved = Config::parse(&toml::to_string_pretty(&c).unwrap());
        assert!(saved.home.desktop_resources && saved.home.desktop_agents && saved.home.desktop_bids);
        assert!(!saved.home.desktop_news && !saved.home.sessions && !saved.ai.team_tasks);
    }

    #[test]
    fn silence_observes_local_hours_across_midnight() {
        let mut ai = Config::parse("").ai;
        assert!(!ai.silent_at(0));
        ai.quiet_nights = true;
        assert!(ai.silent_at(22 * 3600) && ai.silent_at(6 * 3600));
        assert!(!ai.silent_at(7 * 3600) && !ai.silent_at(21 * 3600));
        ai.quiet_start = 1;
        assert!(!ai.silent_at(0) && ai.silent_at(3600));
        ai.quiet_end = 1;
        assert!(ai.silent_at(12 * 3600));
    }

    #[test]
    fn assistant_preferences_round_trip_without_a_transcript() {
        let mut c = Config::parse("");
        c.ai.unconfirmed_sessions.push("00000000-0000-0000-0000-000000000020".into());
        crate::preferences::command("prefira Codex para o projeto Aurora", &mut c.ai.preferences).unwrap();
        assert_eq!(c.ai.preferences.projects.len(), 1);
        c.ai.routine = Some(crate::routines::Routine { enabled: true, last_date: Some(20400), ..Default::default() });
        c.ai.team_tasks = true;
        c.ai.read_aloud = true;
        c.ai.speech_volume = 25;
        c.ai.quiet_nights = true;
        c.ai.execution = true;
        c.home.sessions = true;
        c.ai.watches.push(crate::assistant::Watch {
            thread: "00000000-0000-0000-0000-000000000020".into(), turn: "turn-7".into(), requested: 100,
        });
        let text = toml::to_string_pretty(&c).unwrap();
        let restored = Config::parse(&text);
        assert_eq!(restored.ai, c.ai);
        assert!(!restored.ai.voice);
        assert!(!text.contains("transcript"));
    }

    #[test]
    fn zuza_recovery_only_serializes_identifiers_and_scope() {
        let mut c = Config::parse("");
        c.ai.zuza_pending.push("tenant:destination:attempt".into());
        c.ai.zuza_receipts.push(crate::assistant::ZuzaReceipt {
            tenant_id: "tenant".into(), project_key: "Aurora".into(), from_session_id: "source".into(),
            to_session_id: "destination".into(), message_id: "message".into(), delivery_id: "delivery".into(),
            correlation_id: "attempt".into(), native_target: Some((crate::sessions::Provider::Claude, "native".into())),
            forwarded: false, reviewer: Some(crate::sessions::Provider::Codex), review_of: None, notice_of: None,
        });
        c.ai.zuza_reviews.push(crate::assistant::PendingReview {
            source: c.ai.zuza_receipts[0].clone(), message_id: "result".into(), sha: Some("a".repeat(40)),
            attempt: Some("tenant:reviewer:attempt".into()),
        });
        c.ai.decisions_only = true;
        let text = toml::to_string_pretty(&c).unwrap();
        let restored = Config::parse(&text);
        assert_eq!(restored.ai, c.ai);
        for field in ["zuza_token", "zuza_instruction", "zuza_code", "dm_qr_claim", "grants", "nominated", "expires"] {
            assert!(!text.contains(field));
        }
    }

    #[test]
    fn explicit_opt_ins_and_local_cards_round_trip() {
        let c = Config::parse("[general]\nscreen_time = true\n[ai]\ncodex = true\n[home]\nactivity = false\nresources = false\nsessions = true\n");
        assert!(c.general.screen_time && c.ai.enabled());
        assert!(!c.home.resources && !c.home.activity);
        assert!(c.home.sessions);
        assert_eq!(Config::parse(&toml::to_string_pretty(&c).unwrap()), c);
        let c = Config::parse("[ai]\nsources = [\"my-own-limits.json\"]\n");
        assert!(c.ai.enabled());
    }

    #[test]
    fn legacy_adjacent_resources_move_once_without_touching_agent_options() {
        for pair in ["'memory', 'cpu'", "'cpu', 'memory'"] {
            let old = format!("[bar]\norder = [{pair}, 'status', 'pill', 'apps']\nwidth = 1200\ncorner_radius = 12\n[home]\nresources = true\nactivity = true\nsessions = true\ntodo = true\n");
            let c = Config::parse(&old);
            assert_eq!(c.bar.order, [Island::Resources, Island::Status, Island::Pill, Island::Apps]);
            assert_eq!(c.bar.resources_layout, 1);
            assert_eq!((c.bar.width, c.bar.corner_radius), (1200.0, 12.0));
            assert!(!c.home.resources);
            assert!(c.home.activity && c.home.sessions && c.home.todo);
            assert_eq!(Config::parse(&toml::to_string_pretty(&c).unwrap()), c);
        }
    }

    #[test]
    fn resource_migration_preserves_separate_custom_islands_and_explicit_new_choices() {
        for order in ["'memory', 'status', 'cpu', 'pill', 'apps'", "'cpu', 'status', 'pill', 'apps'", "'resources', 'memory', 'cpu', 'status', 'pill', 'apps'"] {
            let text = format!("[bar]\norder = [{order}]\n[home]\nresources = true\n");
            let c = Config::parse(&text);
            assert!(c.home.resources, "a custom layout is not the legacy adjacent pair");
            assert_eq!(Config::parse(&toml::to_string_pretty(&c).unwrap()), c);
        }
        let c = Config::parse("[bar]\nresources_layout = 1\norder = ['memory', 'cpu', 'status', 'pill', 'apps']\n[home]\nresources = true\n");
        assert!(c.home.resources);
        assert_eq!(c.bar.order[0..2], [Island::Memory, Island::Cpu]);
    }

    #[test]
    fn bar_shape_defaults_and_numeric_edits_are_unambiguous() {
        let c = Config::parse("[bar]\nicon_size = 20\n");
        assert_eq!((c.bar.width, c.bar.corner_radius), (0.0, 24.0));
        for (text, expected) in
            [("0", Some(0.0)), (" 320 ", Some(320.0)), ("4096", Some(4096.0)), ("319", None), ("4097", None), ("-1", None), ("NaN", None), ("320.5", None), ("", None), ("３２０", None)]
        {
            assert_eq!(Bar::parse_width(text), expected, "{text}");
        }
        for (text, expected) in [("0", Some(0.0)), ("12", Some(12.0)), ("24", Some(24.0)), ("25", None), ("-1", None), ("12.5", None)] {
            assert_eq!(Bar::parse_corner_radius(text), expected, "{text}");
        }
    }

    #[test]
    fn bar_shape_repairs_invalid_config_and_round_trips_without_touching_other_options() {
        let c = Config::parse("[bar]\nwidth = 800.4\ncorner_radius = 12.8\npins = [\"my-app\"]\nall_screens = false\n");
        assert_eq!((c.bar.width, c.bar.corner_radius), (800.0, 13.0));
        assert_eq!(Config::parse(&toml::to_string_pretty(&c).unwrap()), c);
        let mut reset = c.clone();
        reset.bar.reset_shape();
        let mut expected = c.clone();
        expected.bar.width = 0.0;
        expected.bar.corner_radius = 24.0;
        assert_eq!(reset, expected, "pins, order and other options survive a shape reset");
        for (width, radius, repaired) in [(f32::NAN, f32::INFINITY, (0.0, 24.0)), (-10.0, -1.0, (0.0, 0.0)), (10.0, 99.0, (320.0, 24.0)), (9000.0, 10.0, (4096.0, 10.0))] {
            let mut c = c.clone();
            c.bar.width = width;
            c.bar.corner_radius = radius;
            c.repair();
            assert_eq!((c.bar.width, c.bar.corner_radius), repaired);
        }
    }

    #[test]
    fn bar_radius_and_width_fit_the_available_geometry() {
        let mut bar = Bar::default();
        for (w, h, expected) in [(100.0, 40.0, 20.0), (100.0, 46.0, 23.0), (10.0, 46.0, 5.0), (100.0, 0.0, 0.0)] {
            assert_eq!(bar.radius_for(w, h), expected);
        }
        bar.corner_radius = 0.0;
        assert_eq!(bar.radius_for(100.0, 46.0), 0.0);
        assert_eq!(bar.manual_width(1920.0), None);
        bar.width = 900.0;
        assert_eq!(bar.manual_width(1920.0), Some(900.0));
        assert_eq!(bar.manual_width(640.0), Some(640.0));
        assert_eq!(bar.manual_width(f32::NAN), Some(0.0));
    }

    #[test]
    fn middle_click_keeps_the_old_default_and_remembers_the_choice() {
        let mut c = Config::parse("[bar]\nmagnify = false");
        assert!(!c.bar.middle_click_closes);
        c.bar.middle_click_closes = true;
        let saved = Config::parse(&toml::to_string_pretty(&c).unwrap());
        assert!(saved.bar.middle_click_closes);
        assert!(!saved.bar.magnify);
    }

    #[test]
    fn round_trip() {
        let mut c = Config::default();
        c.bar.icons.insert("app".into(), "C:\\x.png".into());
        c.weather.town = Some(Town { name: "Łódź".into(), region: "PL".into(), lat: 51.7, lon: 19.4 });
        c.bar.pins = Some(vec!["a".into()]);
        assert!(Config::parse("[bar]\nall_screens = false").bar.floating_panels);
        // Explicit older preferences remain respected when the default changes.
        c.bar.floating_panels = false;
        assert!(!c.bar.order.contains(&Island::ShowDesktop));
        c.bar.order.push(Island::ShowDesktop);
        assert_eq!(Config::parse(&toml::to_string_pretty(&c).unwrap()), c);
    }

    #[test]
    fn tray_pins_keep_their_order_and_their_place_on_the_bar() {
        let mut c = Config::parse("[bar]\norder = [\"status\", \"pill\", \"apps\"]");
        assert!(c.bar.tray_pins.is_empty() && !c.bar.order.contains(&Island::Tray));
        c.bar.toggle_tray_pin("app:chat:1");
        c.bar.toggle_tray_pin("guid:2222");
        assert_eq!(c.bar.tray_pins, ["app:chat:1", "guid:2222"]);
        assert!(c.bar.order.windows(2).any(|pair| pair == [Island::Tray, Island::Status]));
        assert_eq!(Config::parse(&toml::to_string_pretty(&c).unwrap()), c);
        c.bar.toggle_tray_pin("app:chat:1");
        assert_eq!(c.bar.tray_pins, ["guid:2222"]);
        c.bar.order.rotate_left(1);
        c.bar.toggle_tray_pin("guid:2222");
        c.bar.toggle_tray_pin("app:chat:1");
        assert_eq!(c.bar.order.last(), Some(&Island::Tray));
        assert_eq!(c.bar.order.iter().filter(|i| **i == Island::Tray).count(), 1);
    }
    #[test]
    fn languages_round_trip() {
        for lang in ["auto", "en", "pl", "ru"] {
            let c = Config::parse(&format!("[general]\nlanguage = \"{lang}\"\n"));
            assert_eq!(Config::parse(&toml::to_string_pretty(&c).unwrap()), c);
            assert_eq!(c.general.language, lang);
        }
        assert_eq!(Config::parse("[general]\nlanguage = \"unknown\"\n").general.language, "auto");
    }
    #[test]
    fn one_bad_value_costs_one_value() {
        let c = Config::parse("[look]\ntint = \"lots\"\nglass = \"solid\"\n[general]\nname = \"Ola\"\nsize = \"gigantic\"\n[bar]\norder = [\"cpu\", \"cpu\"]\n");
        assert_eq!((c.look.glass, c.look.tint, c.general.name.as_str(), c.general.size), (Glass::Solid, 0.62, "Ola", Size::Normal));
        for must in [Island::Pill, Island::Apps, Island::Status] {
            assert_eq!(c.bar.order.iter().filter(|i| **i == must).count(), 1);
        }
        assert_eq!(Config::parse("not toml ["), Config::default());
    }
    #[test]
    fn limits_count_down_unless_told_otherwise() {
        let ai = |s: &str| Config::parse(s).ai;
        assert_eq!((ai("").shown(0.25), ai("[ai]\ncount = \"used\"\n").shown(0.25)), (0.75, 0.25));
    }
    #[test]
    fn a_broken_file_is_kept() {
        let p = std::env::temp_dir().join(format!("smooth-{}.toml", std::process::id()));
        std::fs::write(&p, "[look\ntint = 0.5").unwrap();
        assert_eq!(Config::load(&p), Config::default());
        let copy = p.with_extension("broken.toml");
        assert_eq!(std::fs::read_to_string(&copy).unwrap(), "[look\ntint = 0.5");
        let _ = (std::fs::remove_file(p), std::fs::remove_file(copy));
    }
    #[test]
    fn values_are_clamped() {
        let c = Config::parse("[look]\ntint = 9.0\naccent = \"red\"\n[alerts]\nseconds = 0\n");
        assert_eq!((c.look.tint, c.look.accent.as_str(), c.alerts.seconds), (0.95, "", 2));
        assert_eq!(Config::parse("[look]\naccent = \"windows\"\n").look.accent, "windows");
    }
}
