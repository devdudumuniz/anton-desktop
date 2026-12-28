//! The pill's main panel, including real system resources and explicitly published work.
use super::bar::{load_color, music_color, percent, utc};
use crate::state::*;
use crate::ui::*;
use smooth_compose::Align;
use smooth_core::activity::{Freshness, Phase as ActivityPhase};
use smooth_core::date::{clock, countdown, minutes};
use smooth_core::i18n::{capital, long_date, tr, weekday_short};
use smooth_core::stash::StashKind;
use smooth_core::{rect, Rect};

const W: f32 = 456.0;
const PAD: f32 = 18.0;
const LIST: f32 = 186.0;
pub const RESOURCES: f32 = 100.0;
const ACTIVITY: f32 = 240.0;
const ACTIVITY_ROW: f32 = 42.0;
const ACTIVITY_ROWS: usize = 3;

fn tabs(st: &State) -> Vec<Tab> {
    let h = &st.cfg.home;
    [(h.stash, Tab::Stash), (h.todo, Tab::Todo), (h.notifications, Tab::Notes)].into_iter().filter(|t| t.0).map(|t| t.1).collect()
}
/// The tab on show; the chosen one may have been switched off.
fn tab(st: &State) -> Option<Tab> {
    let t = tabs(st);
    t.iter().copied().find(|x| *x == st.tab).or(t.first().copied())
}
fn weeks(st: &State) -> usize {
    if !st.month {
        return 1;
    }
    let first = smooth_core::date::Date::new(st.day.y, st.day.m, 1);
    let start = first.week_start(st.cfg.general.week_starts_monday);
    ((first.days() - start.days()) as usize + first.month_len() as usize).div_ceil(7)
}
fn agenda_height(st: &State) -> f32 {
    let n = st.agenda(st.day).len();
    if n == 0 {
        40.0
    } else {
        n.min(4) as f32 * 40.0
    }
}

pub fn size(st: &State, ctx: Ctx) -> (f32, f32) {
    let h = &st.cfg.home;
    let mut y = PAD * 2.0 + 50.0 + 12.0;
    if h.resources {
        y += RESOURCES + 10.0;
    }
    if h.activity || h.sessions {
        y += ACTIVITY + 10.0;
    }
    if h.media && st.track.is_some() {
        y += 116.0 + 10.0;
    }
    if h.timer {
        y += 52.0 + 10.0;
    }
    if tab(st).is_some() {
        y += 36.0 + 10.0 + LIST + 10.0;
    }
    if h.calendar {
        y += 34.0 + 22.0 + weeks(st) as f32 * 40.0 + 8.0 + agenda_height(st) + 8.0 + 40.0 + PAD - 4.0;
    }
    (W.min((ctx.w - 24.0).max(240.0)), y.min((ctx.h - 24.0).max(128.0)))
}

pub fn draw(ui: &mut Ui) {
    let (st, c) = (ui.st, ui.c);
    let h = &st.cfg.home;
    let mut a = ui.p.area().inset(PAD, PAD);
    let mut head = a.cut_top(50.0);
    a.cut_top(12.0);
    let set = head.cut_right(36.0);
    ui.icon_button(set.center(34.0, 34.0), g::SETTINGS, tr("Edit bar"), Act::Open(What::Settings(Page::Bar)));
    if let Some(r) = st.update.newer() {
        let b = head.cut_right(36.0).center(30.0, 30.0);
        ui.p.fill(b, 15.0, c.accent.alpha(0.18));
        ui.p.icon(g::DOWNLOAD, b, 14.0, c.accent);
        ui.spot(b, &tr("Update to {}").replace("{}", &r.version.to_string()), 15.0, Act::Open(What::Update));
        head.cut_right(8.0);
    }
    let time = st.clock(minutes(st.now));
    let w = ui.p.measure(&time, 30.0, 600) + 6.0;
    ui.right(&time, head.cut_right(w), 30.0, 600, c.text);
    head.cut_right(10.0);
    ui.text(smooth_core::APP, rect(head.x, head.y + 2.0, head.w, 26.0), 19.0, 600, c.text);
    ui.text(&capital(&long_date(st.today())), rect(head.x, head.y + 28.0, head.w, 18.0), 12.5, 400, c.dim);

    if h.resources && a.h >= RESOURCES {
        resources(ui, a.cut_top(RESOURCES));
        a.cut_top(10.0);
    }
    if (h.activity || h.sessions) && a.h >= (if h.sessions { 174.0 } else { 128.0 }) {
        let height = ACTIVITY.min(a.h);
        activity(ui, a.cut_top(height));
        a.cut_top(10.0);
    }
    // The native panel can be shorter on small screens. Keep its priority cards inside the
    // available area instead of drawing fixed-height optional sections past the window edge.
    if h.media && st.track.is_some() && a.h >= 116.0 {
        media(ui, a.cut_top(116.0));
        a.cut_top(10.0);
    }
    if h.timer && a.h >= 52.0 {
        timer(ui, a.cut_top(52.0));
        a.cut_top(10.0);
    }
    if let Some(on) = tab(st).filter(|_| a.h >= 176.0) {
        let items: Vec<_> = tabs(st)
            .into_iter()
            .map(|t| {
                let (name, n) = match t {
                    Tab::Stash => (tr("Stash"), 0),
                    Tab::Todo => (tr("To do"), st.todos.iter().filter(|t| !t.done).count()),
                    Tab::Notes => (tr("Notifications"), st.unread()),
                };
                (if n > 0 { format!("{name}  {n}") } else { name.to_string() }, t == on, Act::Tab(t))
            })
            .collect();
        ui.segments(a.cut_top(36.0), &items);
        a.cut_top(10.0);
        let list_height = LIST.min((a.h - 10.0).max(120.0));
        let mut list = a.cut_top(list_height);
        a.cut_top(10.0);
        if on == Tab::Todo {
            ui.field(list.cut_bottom(36.0), Field::Todo, tr("Add a to-do"), Some(g::ADD), 13.0);
            list.cut_bottom(6.0);
        }
        let rows = rows(st, on);
        if rows == 0 {
            match on {
                Tab::Stash => ui.empty(list, g::STASH, tr("Nothing here yet"), tr("What you copy waits here for you")),
                Tab::Todo => ui.empty(list, g::TODO, tr("All done"), tr("Write down what you must not forget")),
                Tab::Notes if st.notes_denied => {
                    ui.empty(rect(list.x, list.y, list.w, list.h - 40.0), g::BELL, tr("Windows is not sharing notifications"), tr("Allow access in Windows settings"));
                    let b = rect(list.cx() - 80.0, list.bottom() - 44.0, 160.0, 32.0);
                    ui.button(b, None, tr("Open settings"), Kind::Normal, Act::Url("ms-settings:privacy-notifications".into()));
                }
                Tab::Notes => ui.empty(list, g::BELL, tr("No notifications"), tr("Enjoy the quiet")),
            }
        } else {
            let extra = if on == Tab::Todo { 0.0 } else { 34.0 };
            ui.out.body = Some((list, rows as f32 * row_height(on) + extra));
        }
    }
    let calendar_height = 34.0 + 22.0 + weeks(st) as f32 * 40.0 + 8.0 + agenda_height(st) + 8.0 + 40.0;
    if h.calendar && a.h >= calendar_height {
        calendar(ui, a.cut_top(calendar_height));
    }
}

/// No generated history or inferred activity: both values come from the OS sampler.
pub fn resources(ui: &mut Ui, r: Rect) {
    let (st, c) = (ui.st, ui.c);
    let columns = r.columns(2, 10.0);
    let sampled = st.stats.mem_total > 0;
    for (i, card) in columns.into_iter().enumerate() {
        ui.card(card);
        let a = card.inset(12.0, 10.0);
        let title = rect(a.x + 23.0, a.y, (a.w - 23.0).max(0.0), 18.0);
        ui.p.icon(if i == 0 { g::CPU } else { g::MEMORY }, rect(a.x, a.y, 16.0, 18.0), 14.0, c.dim);
        ui.text(if i == 0 { tr("Processor") } else { tr("Memory") }, title, 12.0, 600, c.dim);
        let value = rect(a.x, a.y + 21.0, a.w, 30.0);
        if !sampled {
            ui.text("—", value, 25.0, 600, c.faint);
            ui.text(tr("Waiting for a sample"), rect(a.x, a.y + 56.0, a.w, 18.0), 10.5, 400, c.faint);
            continue;
        }
        if i == 0 {
            let cpu = st.stats.cpu.clamp(0.0, 1.0);
            ui.text(&percent(cpu), value, 25.0, 600, c.text);
            let history: Vec<_> = st.cpu.iter().copied().filter(|v| v.is_finite()).map(|v| v.clamp(0.0, 1.0)).collect();
            let graph = rect(a.x, a.y + 55.0, a.w, 23.0);
            if history.len() > 1 {
                ui.p.chart(graph, &history, 1.6, load_color(&c, cpu), true);
            } else {
                ui.text(tr("Collecting samples"), graph, 10.5, 400, c.faint);
            }
        } else {
            let fraction = (st.stats.mem_used as f32 / st.stats.mem_total as f32).clamp(0.0, 1.0);
            ui.text(&percent(fraction), value, 25.0, 600, c.text);
            ui.text(&format!("{} / {}", bytes(st.stats.mem_used), bytes(st.stats.mem_total)), rect(a.x, a.y + 51.0, a.w, 18.0), 10.5, 400, c.dim);
            let track = rect(a.x, a.y + 74.0, a.w, 4.0);
            ui.p.fill(track, 2.0, c.track);
            if fraction > 0.0 {
                ui.p.fill(rect(track.x, track.y, track.w * fraction, track.h), 2.0, load_color(&c, fraction));
            }
        }
    }
}

fn activity(ui: &mut Ui, r: Rect) {
    let (st, c) = (ui.st, ui.c);
    let snapshot = st.activity.snapshot(utc(st));
    let sessions: Vec<_> = st.agent_sessions.sessions.iter().filter(|s| st.activity_provider.is_none_or(|p| p == s.provider)).collect();
    let session_count = if st.cfg.home.sessions { sessions.len() } else { 0 };
    let published = if st.cfg.home.activity && st.activity_provider.is_none() { snapshot.activities.len() } else { 0 };
    let total = session_count + published;
    ui.card(r);
    let mut a = r.inset(12.0, 12.0);
    let mut head = a.cut_top(26.0);
    ui.p.icon(g::CODE, head.cut_left(17.0), 14.0, c.dim);
    head.cut_left(7.0);
    ui.right(&total.to_string(), head.cut_right(34.0), 12.0, 600, c.dim);
    ui.text(if st.cfg.home.sessions { tr("Activity and sessions") } else { tr("Activity") }, head, 13.0, 600, c.text);
    if st.cfg.home.sessions {
        use smooth_core::sessions::Provider;
        let choices = [(tr("All"), None), ("Codex", Some(Provider::Codex)), ("Claude", Some(Provider::Claude)), ("Antigravity", Some(Provider::Antigravity))];
        let items: Vec<_> = choices.into_iter().map(|(name,p)| (name.to_owned(), st.activity_provider == p, Act::ActivityProvider(p))).collect();
        ui.segments(a.cut_top(28.0), &items);
        a.cut_top(6.0);
    }
    if total == 0 {
        if st.cfg.home.sessions {
            ui.empty(a, g::CODE, tr("No local sessions found"), tr("Metadata only; refreshes while this panel is open"));
            return;
        }
        let (title, hint) = match snapshot.freshness {
            Freshness::Unpublished => (tr("No activity published"), tr("Publish activity.json to show active tasks")),
            Freshness::Unavailable => (tr("Activity unavailable"), tr("Waiting for a valid local activity file")),
            Freshness::Stale => (tr("Activity expired"), tr("Waiting for a fresh heartbeat")),
            Freshness::Future => (tr("Clock mismatch"), tr("Check the publisher's clock")),
            Freshness::Fresh => (tr("No activity published"), tr("Only running or waiting tasks are shown")),
        };
        ui.empty(a, g::CODE, title, hint);
        return;
    }
    let mut footer = a.cut_bottom(24.0);
    let capacity = ((a.h / ACTIVITY_ROW).floor() as usize).clamp(1, ACTIVITY_ROWS);
    let pages = total.div_ceil(capacity);
    let page = st.activity_page.min(pages - 1);
    let start = page * capacity;
    for index in start..(start + capacity).min(total) {
        let row = a.cut_top(ACTIVITY_ROW);
        if index < session_count {
            let item = &sessions[index];
            use smooth_core::sessions::Status;
            let (label, ink) = match item.status {
                Status::Working => (tr("Working"), c.good),
                Status::Waiting => (tr("Waiting"), c.warn),
                Status::Recent => (tr("Recent activity"), c.accent),
                Status::Idle => (tr("Idle"), c.dim),
                Status::Unknown => (tr("Unconfirmed"), c.faint),
            };
            let badge_w = (ui.p.measure(label, 10.0, 600) + 12.0).min(row.w * 0.42);
            let badge = rect(row.right() - badge_w, row.y + 1.0, badge_w, 19.0);
            ui.p.fill(badge, 7.0, ink.alpha(0.13));
            ui.center(label, badge, 10.0, 600, ink);
            let name = format!("{} · {}", item.provider.name(), item.id.get(..8).unwrap_or(&item.id));
            ui.text(&name, rect(row.x, row.y, (row.w - badge_w - 6.0).max(0.0), 20.0), 12.0, 600, c.text);
            let target = if item.exact_open { tr("Open session") } else { tr("Show app") };
            let title = if item.title.is_empty() { &item.project } else { &item.title };
            ui.text(&format!("{target}: {title}"), rect(row.x, row.y + 20.0, row.w, 18.0), 11.0, 400, c.dim);
            let hit = ui.spot(row, &format!("{target} · {} · {title}", item.provider.name()), 7.0, Act::OpenAgentSession(item.provider, item.id.clone()));
            hit.detail = if item.exact_open { item.project.clone() } else { tr("This app does not expose a verified existing-session link").to_owned() };
            continue;
        }
        let item = snapshot.activities[index - session_count];
        let waiting = item.state == ActivityPhase::Waiting;
        let state = if waiting { tr("Waiting") } else { tr("Running") };
        let ink = if waiting { c.warn } else { c.good };
        let badge_w = (ui.p.measure(state, 10.5, 600) + 16.0).min(row.w * 0.4);
        let badge = rect(row.right() - badge_w, row.y, badge_w, 21.0);
        ui.p.fill(badge, 8.0, ink.alpha(0.13));
        ui.center(state, badge, 10.5, 600, ink);
        ui.text(&item.agent, rect(row.x, row.y, (row.w - badge_w - 10.0).max(0.0), 20.0), 12.5, 600, c.text);
        ui.text(&item.task, rect(row.x, row.y + 20.0, row.w, 18.0), 11.5, 400, c.dim);
    }
    if pages > 1 {
        ui.icon_button(footer.cut_right(26.0), g::RIGHT, tr("Next page"), Act::ActivityPage(1, capacity));
        ui.icon_button(footer.cut_right(26.0), g::LEFT, tr("Previous page"), Act::ActivityPage(-1, capacity));
        ui.right(&format!("{}/{}", page + 1, pages), footer.cut_right(36.0), 10.0, 500, c.dim);
    }
    if st.cfg.home.sessions {
        ui.text(tr("Local metadata · session or app as indicated"), footer, 9.5, 400, c.faint);
    } else {
        ui.text(tr("Heartbeat: up to 120 s"), footer, 10.5, 400, c.faint);
    }
}

fn player_target(st: &State, source: &str) -> Option<Act> {
    if source.is_empty() {
        return None;
    }
    let windows = st.wins.iter().filter_map(|w| Some((st.owner.get(&w.hwnd)?.as_str(), w.aumid.as_str(), w.exe.as_str())));
    if let Some(id) = smooth_core::tasks::media_owner(source, windows) {
        return Some(Act::App(id.to_owned()));
    }
    let apps: Vec<(&str, &str)> = st.apps.iter().map(|a| (a.id.as_str(), a.target.as_str())).collect();
    let idx = smooth_core::tasks::match_app(source, source, &apps)?;
    Some(Act::Launch(st.apps[idx].id.clone()))
}

fn media(ui: &mut Ui, r: Rect) {
    let (st, c) = (ui.st, ui.c);
    let Some(t) = &st.track else { return };
    let tint = music_color(st);
    let open = player_target(st, &t.app);
    ui.p.fill_gradient(r, 18.0, &[(0.0, tint.alpha(0.26)), (1.0, tint.alpha(0.07))], true);
    let mut a = r.inset(12.0, 12.0);
    let cover = a.cut_left(92.0);
    match &st.cover {
        Some(k) => ui.p.image(&k.1, cover, 13.0, 1.0),
        None => {
            ui.p.fill(cover, 13.0, c.track);
            ui.picture(&IconRef::App(t.app.clone()), cover.center(44.0, 44.0));
        }
    }
    if let Some(act) = &open {
        let s = ui.spot(cover, tr("Open"), 13.0, act.clone());
        s.detail = t.title.clone();
    }
    a.cut_left(14.0);
    let mut top = a.cut_top(40.0);
    if t.sources > 1 {
        let b = top.cut_right(30.0);
        ui.icon_button(rect(b.x, b.y, 28.0, 28.0), g::CAST, tr("Another player"), Act::Media(smooth_platform::media::Cmd::Other));
    }
    let artist = if t.artist.is_empty() { tr("Unknown artist") } else { &t.artist };
    ui.text(&t.title, rect(top.x, top.y, top.w, 21.0), 14.5, 600, c.text);
    ui.text(artist, rect(top.x, top.y + 20.0, top.w, 18.0), 12.5, 400, c.dim);
    if let Some(act) = open {
        let tw = ui.p.measure(&t.title, 14.5, 600).max(ui.p.measure(artist, 12.5, 400));
        let hit = rect(top.x - 4.0, top.y, (tw + 8.0).min(top.w + 4.0), top.h);
        let s = ui.spot(hit, tr("Open"), 8.0, act);
        s.detail = t.title.clone();
    }
    let mut keys = a.cut_bottom(32.0);
    let now = t.now();
    if t.duration > 0.0 {
        let line = rect(a.x, a.y + 3.0, a.w, 14.0);
        let bar = rect(line.x, line.cy() - 2.0, line.w, 4.0);
        let v = (now / t.duration) as f32;
        ui.p.fill(bar, 2.0, c.track);
        ui.p.fill(rect(bar.x, bar.y, (bar.w * v).max(4.0), 4.0), 2.0, tint);
        if t.can_seek {
            ui.p.circle(bar.x + bar.w * v, bar.cy(), 5.0, tint.mix(c.text, 0.3));
            let s = ui.spot(line, tr("Position"), 0.0, Act::Slide(Slide::Seek));
            s.role = Role::Slider;
            s.glow = None;
            s.value = v;
        }
        let w = 56.0;
        ui.text(&countdown(now as i64), keys.cut_left(w), 11.5, 400, c.dim);
        ui.right(&countdown(t.duration as i64), keys.cut_right(w), 11.5, 400, c.dim);
    }
    use smooth_platform::media::Cmd;
    transport_keys(ui, keys, t.playing, t.can_prev.then_some(Cmd::Prev), Some(Cmd::Toggle), t.can_next.then_some(Cmd::Next));
}

pub(super) fn transport_keys(
    ui: &mut Ui,
    keys: Rect,
    playing: bool,
    prev: Option<smooth_platform::media::Cmd>,
    toggle: Option<smooth_platform::media::Cmd>,
    next: Option<smooth_platform::media::Cmd>,
) {
    let c = ui.c;
    let m = keys.center(128.0, 32.0);
    let [p, k, n] = [0.0, 48.0, 96.0].map(|x| rect(m.x + x, m.y, 32.0, 32.0));
    if let Some(cmd) = prev {
        ui.icon_button(p, g::PREV, tr("Previous"), Act::Media(cmd));
    }
    if let Some(cmd) = toggle {
        ui.p.circle(k.cx(), k.cy(), 16.0, c.text);
        let ink = if c.dark { smooth_core::color::rgb(0x111114) } else { smooth_core::color::Color::WHITE };
        ui.p.icon(if playing { g::PAUSE } else { g::PLAY }, k, 14.0, ink);
        ui.spot(k, if playing { tr("Pause") } else { tr("Play") }, 16.0, Act::Media(cmd));
    }
    if let Some(cmd) = next {
        ui.icon_button(n, g::NEXT, tr("Next"), Act::Media(cmd));
    }
}

fn timer(ui: &mut Ui, r: Rect) {
    let (st, c) = (ui.st, ui.c);
    ui.card(r);
    let mut a = r.inset(10.0, 9.0);
    if let Some(t) = &st.timer {
        let left = t.left().as_secs_f32();
        let ring = a.cut_left(34.0);
        ui.p.ring(ring.cx(), ring.cy(), 13.0, 3.2, left / t.total.max(1) as f32, c.accent, c.track);
        a.cut_left(10.0);
        ui.text(&countdown(left.ceil() as i64), a.cut_left(86.0), 20.0, 600, c.text);
        ui.icon_button(a.cut_right(34.0), g::CLOSE, tr("End"), Act::TimerStop);
        a.cut_right(4.0);
        let (gl, l) = if t.paused.is_some() { (g::PLAY, tr("Resume")) } else { (g::PAUSE, tr("Pause")) };
        ui.icon_button(a.cut_right(34.0), gl, l, Act::TimerPause);
        ui.text(if t.focus { tr("Focus: alerts are quiet") } else { tr("Timer") }, a, 12.5, 400, c.dim);
        return;
    }
    let focus = a.cut_right(118.0);
    let m = st.cfg.home.focus_minutes;
    ui.button(focus, Some(g::FOCUS), &format!("{} {m}", tr("Focus")), Kind::Primary, Act::Focus);
    a.cut_right(8.0);
    for n in [15, 5] {
        ui.button(a.cut_right(if n > 9 { 62.0 } else { 55.0 }), None, &format!("{n} {}", tr("min")), Kind::Normal, Act::Timer(n * 60)).label = format!("{} {n} {}", tr("Timer"), tr("min"));
        a.cut_right(6.0);
    }
    ui.spot(a, tr("Set a timer"), 10.0, Act::Field(Field::Timer)).role = Role::Field;
    ui.p.icon(g::TIMER, a.cut_left(20.0), 15.0, c.dim);
    a.cut_left(6.0);
    ui.edit(a, Field::Timer, tr("Timer: 1h 30…"), 13.0);
}

fn rows(st: &State, t: Tab) -> usize {
    match t {
        Tab::Stash => st.stash.items.len(),
        Tab::Todo => st.todos.len(),
        Tab::Notes => st.notes.len(),
    }
}
fn row_height(t: Tab) -> f32 {
    match t {
        Tab::Stash => 46.0,
        Tab::Todo => 36.0,
        Tab::Notes => 62.0,
    }
}
pub fn ago(st: &State, utc: i64) -> String {
    let s = (super::bar::utc(st) - utc).max(0);
    match s {
        0..=59 => tr("now").into(),
        60..=3599 => format!("{} {}", s / 60, tr("min")),
        3600..=86399 => format!("{} {}", s / 3600, tr("h")),
        _ => smooth_core::i18n::plural((s / 86400) as u64, "day", "days"),
    }
}

pub fn body(ui: &mut Ui) {
    let (st, c) = (ui.st, ui.c);
    let Some(t) = tab(st) else { return };
    let mut a = ui.p.area();
    let h = row_height(t);
    match t {
        Tab::Stash => {
            for i in &st.stash.items {
                let mut r = a.cut_top(h);
                let hit = rect(r.x, r.y + 1.0, r.w, h - 2.0);
                let title = super::clips::title(i);
                let sub = if matches!(i.kind, StashKind::Code { .. }) { super::clips::about(i) } else { String::new() };
                let s = ui.spot(hit, &format!("{}: {title}", tr("Copy")), 12.0, Act::StashCopy(i.id));
                s.alt = Act::Open(What::Menu(Menu::Stash(i.id)));
                s.take = Some(i.id);
                r.cut_left(6.0);
                super::clips::tile(ui, i, r.cut_left(34.0).center(34.0, 34.0), 9.0);
                r.cut_left(10.0);
                ui.icon_button(r.cut_right(30.0).center(28.0, 28.0), g::CLOSE, tr("Delete"), Act::StashDelete(i.id));
                if i.pinned {
                    ui.p.icon(g::PIN, r.cut_right(20.0), 12.0, c.accent);
                }
                ui.right(&ago(st, i.at), r.cut_right(58.0), 11.5, 400, c.faint);
                r.cut_right(8.0);
                if sub.is_empty() {
                    ui.text(&title, r, 13.0, 400, c.text);
                } else {
                    ui.text(&title, rect(r.x, r.y + 5.0, r.w, 20.0), 14.0, 600, c.text);
                    ui.text(&sub, rect(r.x, r.y + 24.0, r.w, 16.0), 11.5, 400, c.dim);
                }
            }
            let [more, clear] = a.center(a.w.min(340.0), 28.0).columns(2, 8.0)[..] else { return };
            ui.button(more, None, tr("Show everything"), Kind::Quiet, Act::Open(What::Clips));
            ui.button(clear, None, tr("Clear everything"), Kind::Quiet, Act::StashClear);
        }
        Tab::Todo => {
            for (i, t) in st.todos.iter().enumerate() {
                let mut r = a.cut_top(h);
                let hit = rect(r.x, r.y + 1.0, r.w, h - 2.0);
                let s = ui.spot(hit, &t.text, 10.0, Act::TodoDone(i));
                s.role = Role::Toggle(t.done);
                r.cut_left(8.0);
                let b = r.cut_left(20.0).center(18.0, 18.0);
                if t.done {
                    ui.p.fill(b, 6.0, c.accent);
                    ui.p.icon(g::CHECK, b, 11.0, c.on_accent);
                } else {
                    ui.p.stroke(b, 6.0, 1.6, c.faint);
                }
                r.cut_left(10.0);
                ui.icon_button(r.cut_right(30.0).center(26.0, 26.0), g::CLOSE, tr("Delete"), Act::TodoDelete(i));
                ui.text(&t.text, r, 13.0, 400, if t.done { c.faint } else { c.text });
            }
        }
        Tab::Notes => {
            for n in &st.notes {
                let mut r = a.cut_top(h);
                let hit = rect(r.x, r.y + 1.0, r.w, h - 2.0);
                ui.spot(hit, &format!("{}: {}. {}", n.app, n.title, n.body), 12.0, Act::NoteOpen(n.id));
                r.cut_left(8.0);
                ui.sender(n, r.cut_left(34.0).center(32.0, 32.0));
                r.cut_left(10.0);
                ui.icon_button(r.cut_right(30.0).center(28.0, 28.0), g::CLOSE, tr("Dismiss"), Act::NoteDismiss(n.id));
                ui.right(&ago(st, n.at), rect(r.right() - 60.0, r.y + 8.0, 56.0, 16.0), 11.5, 400, c.faint);
                ui.text(&n.title, rect(r.x, r.y + 6.0, r.w - 64.0, 20.0), 13.0, 600, c.text);
                let body = if n.body.is_empty() { n.app.clone() } else { n.body.replace('\n', " ") };
                ui.p.text(&body, rect(r.x, r.y + 25.0, r.w, 32.0), smooth_compose::TextStyle { size: 12.0, weight: 400, align: Align::Left, color: c.dim, wrap: true });
            }
            ui.button(a.center(170.0, 28.0), None, tr("Clear everything"), Kind::Quiet, Act::NotesClear);
        }
    }
}

fn calendar(ui: &mut Ui, mut a: Rect) {
    let (st, c) = (ui.st, ui.c);
    let monday = st.cfg.general.week_starts_monday;
    let today = st.today();
    let mut head = a.cut_top(34.0);
    let step = |n: i64| Act::Day(if st.month { st.day.add_months(n as i32) } else { st.day.add(n * 7) });
    ui.icon_button(head.cut_right(30.0).center(28.0, 28.0), g::RIGHT, tr("Later"), step(1));
    ui.icon_button(head.cut_right(30.0).center(28.0, 28.0), g::LEFT, tr("Earlier"), step(-1));
    if st.day != today {
        ui.button(head.cut_right(68.0).inset(2.0, 3.0), None, tr("Today"), Kind::Normal, Act::Day(today));
    }
    let title = smooth_core::i18n::month_year(st.day);
    let w = ui.p.measure(&title, 14.0, 600) + 34.0;
    let mut t = head.cut_left(w);
    ui.spot(t.inset(-4.0, 3.0), tr("Whole month"), 9.0, Act::Month).role = Role::Toggle(st.month);
    ui.p.icon(g::DOWN, t.cut_right(20.0), 10.0, c.dim);
    ui.text(&title, t, 14.0, 600, c.text);

    let first = if st.month { smooth_core::date::Date::new(st.day.y, st.day.m, 1) } else { st.day }.week_start(monday);
    let names = a.cut_top(22.0).columns(7, 4.0);
    for (i, r) in names.into_iter().enumerate() {
        ui.center(weekday_short(first.add(i as i64).weekday()).trim_end_matches('.'), r, 11.5, 400, c.faint);
    }
    for week in 0..weeks(st) {
        for (i, r) in a.cut_top(40.0).inset(0.0, 1.0).columns(7, 4.0).into_iter().enumerate() {
            let d = first.add((week * 7 + i) as i64);
            let on = d == st.day;
            let q = r.center(36.0, 36.0);
            if on {
                ui.p.fill(q, 12.0, c.accent);
            } else if d == today {
                ui.p.stroke(q, 12.0, 1.5, c.accent);
            }
            let col = if on {
                c.on_accent
            } else if st.month && d.m != st.day.m {
                c.faint
            } else {
                c.text
            };
            ui.center(&d.d.to_string(), rect(q.x, q.y - 1.0, q.w, q.h - 4.0), 13.5, 600, col);
            for k in 0..st.agenda(d).len().min(3) {
                let n = st.agenda(d).len().min(3) as f32;
                ui.p.circle(q.cx() + (k as f32 - (n - 1.0) / 2.0) * 5.0, q.bottom() - 6.5, 1.7, if on { c.on_accent } else { c.accent });
            }
            ui.spot(q, &long_date(d), 12.0, Act::Day(d)).role = Role::Radio(on);
        }
    }
    a.cut_top(8.0);
    let list = st.agenda(st.day);
    if list.is_empty() {
        ui.text(tr("Nothing planned"), a.cut_top(40.0).inset(4.0, 0.0), 13.0, 400, c.dim);
    }
    for (i, (start, end, title, place, own)) in list.iter().take(4).enumerate() {
        let mut r = a.cut_top(40.0).inset(0.0, 2.0);
        ui.p.fill(r, 11.0, c.card);
        let all_day = end - start >= 86400 || minutes(*start) == 0 && (own.is_some() || end > start && minutes(*end) == 0);
        let past = if all_day { st.day < today } else { *end.max(start) < st.now };
        ui.p.fill(rect(r.x + 7.0, r.y + 8.0, 3.0, r.h - 16.0), 1.5, if past { c.faint } else { c.accent });
        r.cut_left(18.0);
        let when = if all_day { tr("All day").to_string() } else { clock(minutes(*start), st.h24()) };
        ui.text(&when, r.cut_left(62.0), 12.5, 600, c.dim);
        if let Some(k) = own {
            ui.icon_button(r.cut_right(32.0).center(26.0, 26.0), g::CLOSE, tr("Delete"), Act::EventDelete(*k));
        }
        if i == 3 && list.len() > 4 {
            ui.right(&format!("+{}", list.len() - 4), r.cut_right(34.0).inset(6.0, 0.0), 12.0, 600, c.dim);
        }
        let w = ui.p.measure(title, 13.0, 400).min(r.w);
        ui.text(title, r, 13.0, 400, if past { c.dim } else { c.text });
        if !place.is_empty() && r.w - w > 60.0 {
            ui.text(place, rect(r.x + w + 10.0, r.y, r.w - w - 18.0, r.h), 12.0, 400, c.faint);
        }
    }
    a.cut_top(8.0);
    let hint = if st.day == today { tr("Add to today: lunch 13:00") } else { tr("Add to this day: lunch 13:00") };
    ui.field(a.cut_top(40.0), Field::Agenda, hint, Some(g::ADD), 13.0);
}
