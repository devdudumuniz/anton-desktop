//! Transient UI state for the Anton panel. Browsing a provider never changes a delivery target.
use crate::app::App;
use crate::jobs::{self, Msg};
use crate::state::{Field, HomeTab, State, What};
use crate::views::topic;
use smooth_compose::painter::Shared;
use smooth_core::edit::TextBox;
use smooth_core::sessions::{Provider, Session};
use smooth_core::{assistant, health, Rect};
use smooth_platform::util;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Menu { More, Target, Context, Tools, Filter, Mode }

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Filter {
    #[default]
    All,
    Active,
    Waiting,
    Recent,
}

#[derive(Clone, Copy)]
pub enum Action {
    Chat, New, Published, Memory, Maximize, Compact, Search, Refresh, Page(usize),
    Provider(Option<Provider>), Filter(Filter), Menu(Menu), Pick(bool),
}

#[derive(Default)]
pub struct Chat {
    pub team: bool,
    pub menu: Option<Menu>,
    pub search: bool,
    pub compact: bool,
    pub wide: bool,
    pub filter: Filter,
    pub page: usize,
    pub picking: Option<u64>,
    next_pick: u64,
}

pub fn title(s: &Session) -> &str {
    s.display_title()
}

pub fn catalog(st: &State) -> Vec<&Session> {
    if !st.cfg.home.sessions { return vec![]; }
    let key = if st.chat.search { assistant::words(st.draft(Field::SessionSearch)) } else { String::new() };
    let mut rows: Vec<_> = st.agent_sessions.sessions.iter().filter(|s| {
        if st.activity_provider.is_some_and(|p| p != s.provider) { return false; }
        let status = match st.chat.filter {
            Filter::All => true,
            Filter::Active => s.status.running(),
            Filter::Waiting => s.status.waiting(),
            Filter::Recent => !s.status.open_turn(),
        };
        status && (key.is_empty() || [title(s), &s.project, s.provider.name()].iter().any(|v| assistant::words(v).contains(&key)))
    }).collect();
    rows.sort_by_key(|s| (s.status.rank(), std::cmp::Reverse(s.updated_at)));
    rows
}

impl App {
    pub fn chat_action(&mut self, action: Action) {
        self.show_focus(None);
        let previous = self.st.chat.menu.take();
        match action {
            Action::Chat | Action::Provider(_) | Action::New => {
                if matches!(action, Action::New) && !self.st.draft(Field::AgentCommand).trim().is_empty() {
                    self.st.command_status = "Envie ou limpe o rascunho antes de iniciar outra conversa.".into();
                    self.dirty |= topic::VIEW | topic::ACTIVITY;
                    return;
                }
                self.st.dialog.dismiss();
                self.st.home_sessions = false;
                self.st.chat.picking = None;
                self.st.chat.team = false;
                self.st.home_tab = HomeTab::Tasks;
                self.st.chat.page = 0;
                self.st.chat.search = false;
                self.st.chat.filter = Filter::All;
                self.st.activity_provider = if let Action::Provider(p) = action { p } else { None };
                self.st.drafts.remove(&Field::SessionSearch);
                if matches!(action, Action::New) {
                    // Begin a local draft. Do not clear watches, history or external work.
                    self.st.zuza.target = None;
                    self.st.team_task = None;
                    self.st.agent_target = None;
                    self.st.dialog.automatic = false;
                    self.st.dialog.rationale.clear();
                    self.st.command_status = "Conversa local · nenhum agente selecionado".into();
                }
                self.set_field(Some(Field::AgentCommand));
            }
            Action::Memory => self.ask_health("O que está consumindo mais memória?", health::Query::TopMemory),
            Action::Published => {
                self.st.dialog.dismiss();
                self.st.chat.team = false;
                self.st.chat.search = false;
                self.st.activity_provider = None;
                self.st.activity_page = 0;
                self.st.home_sessions = true;
                self.set_field(None);
            }
            Action::Menu(which) => {
                self.st.chat.menu = (previous != Some(which)).then_some(which);
                self.set_field(None);
            }
            Action::Filter(f) => {
                self.st.chat.filter = f;
                self.st.chat.page = 0;
            }
            Action::Search => {
                self.st.chat.search ^= true;
                self.st.chat.page = 0;
                if !self.st.chat.search { self.st.drafts.remove(&Field::SessionSearch); }
                self.set_field(Some(if self.st.chat.search { Field::SessionSearch } else { Field::AgentCommand }));
            }
            Action::Page(n) => self.st.chat.page = n,
            Action::Maximize => self.st.chat.wide ^= true,
            Action::Compact => { self.st.chat.compact ^= true; self.st.chat.page = 0; }
            Action::Refresh => {
                if self.st.cfg.home.sessions { jobs::sessions(&self.link); }
                if self.st.cfg.home.activity { jobs::activity(&self.link); }
                if self.st.cfg.ai.team_tasks { jobs::team(&self.link); }
            }
            Action::Pick(folder) => {
                if self.st.chat.picking.is_some() { return; }
                self.st.chat.next_pick = self.st.chat.next_pick.wrapping_add(1);
                let id = self.st.chat.next_pick;
                self.st.chat.picking = Some(id);
                let link = self.link.clone();
                util::thread("anton-reference", move || link.send(Msg::ChatPath(id, crate::pick::context_path(folder))));
            }
        }
        self.dirty |= topic::VIEW | topic::EDIT | topic::ACTIVITY;
    }

    pub fn chat_path(&mut self, id: u64, path: Option<String>) {
        if self.st.chat.picking != Some(id) { return; }
        self.st.chat.picking = None;
        let Some(path) = path else { return };
        let field = Field::AgentCommand;
        let t = self.st.drafts.entry(field).or_default();
        let reference = format!("{}[{path}] ", if t.before(t.caret).ends_with('#') { "" } else { "#" });
        if path.contains([']', '[']) || path.chars().any(char::is_control) || t.len() + reference.chars().count() > 2000 {
            self.st.command_status = "A referência não cabe no campo ou contém caracteres incompatíveis.".into();
        } else {
            t.insert_message(&reference);
            self.edited(field);
            self.st.command_status = "Somente o caminho · revise antes de enviar ao agente".into();
            if self.panel() == Some(&What::Home) { self.set_field(Some(field)); }
        }
        self.dirty |= topic::EDIT | topic::ACTIVITY;
    }

    pub fn chat_escape(&mut self) -> bool {
        if self.st.chat.menu.take().is_some() {
            self.set_field(Some(Field::AgentCommand));
        } else if self.st.dialog.open {
            self.st.dialog.dismiss();
        } else if self.st.chat.search && !self.st.chat.team {
            self.chat_action(Action::Search);
        } else if self.st.chat.team || self.st.home_sessions || self.st.activity_provider.is_some() || self.st.chat.filter != Filter::All {
            self.chat_action(Action::Chat);
        } else if self.st.chat.wide {
            self.st.chat.wide = false;
        } else {
            return false;
        }
        self.dirty |= topic::VIEW | topic::ACTIVITY;
        true
    }

    pub fn ask_health(&mut self, input: &str, q: health::Query) {
        self.st.dialog.dismiss();
        let revision = self.st.dialog.revision;
        self.st.dialog.health_question = Some((revision, input.into()));
        self.st.command_status = "Medindo o computador…".into();
        let ask = jobs::StatsAsk {
            disks: q.disks(), disk_activity: false,
            top: if q == health::Query::TopCpu { Some(jobs::StatsTop::Cpu) } else { q.applications().then_some(jobs::StatsTop::Both) },
            question: Some(revision),
        };
        if self.to.stats.send(ask).is_err() {
            self.answer(assistant::Reply::new("A coleta do Windows está indisponível."), false);
        }
        self.dirty |= topic::ACTIVITY;
    }

    pub fn health_result(&mut self, id: u64, sample: health::Snapshot) {
        let d = &mut self.st.dialog;
        // A background receipt may advance the view revision. Only the pending request
        // identifies this read. An explicit dismissal or a new question invalidates it.
        if d.health_question.as_ref().map(|q| q.0) != Some(id) { return; }
        let Some((_, text)) = d.health_question.take() else { return };
        let Some(reply) = health::answer(&text, Some(&sample), util::now()) else { return };
        self.answer(reply, true);
        let history = self.st.health_history.points().filter_map(|p| p.fraction()).collect();
        self.st.dialog.reading = Some((text, sample, history));
    }
}

pub const LINE: f32 = 20.0;
/// Visual lines with character offsets. Explicit breaks and native-width soft wraps
/// use the same geometry for drawing, selection and pointer hit testing.
pub fn lines<'a>(sh: &Shared, text: &'a str, width: f32, size: f32) -> Vec<(usize, &'a str)> {
    let mut start = 0;
    let mut rows = Vec::new();
    for mut part in text.split('\n') {
        while !part.is_empty() && sh.measure(part, size, 400, None).0 > width {
            let n = sh.char_at(part, size, 400, (width - size * 0.4).max(1.0)).max(1);
            let Some((end, _)) = part.char_indices().nth(n) else { break };
            let end = part[..end].rfind(' ').map(|i| i + 1).filter(|&i| i >= end / 2).unwrap_or(end);
            rows.push((start, &part[..end]));
            start += part[..end].chars().count();
            part = &part[end..];
        }
        rows.push((start, part));
        start += part.chars().count() + 1;
    }
    rows
}

pub fn first_row(rows: &[(usize, &str)], caret: usize, height: f32) -> usize {
    let capacity = (height / LINE).floor().max(1.0) as usize;
    rows.partition_point(|(at, _)| *at <= caret).saturating_sub(capacity)
}

pub fn move_row(sh: &Shared, t: &mut TextBox, a: Rect, size: f32, down: bool, select: bool) {
    let rows = lines(sh, &t.text, a.w, size);
    let current = rows.partition_point(|(at, _)| *at <= t.caret).saturating_sub(1);
    let next = if down { current + 1 } else { current.saturating_sub(1) };
    if next == current || next >= rows.len() { return; }
    let (start, line) = rows[current];
    let prefix: String = line.chars().take(t.caret.saturating_sub(start)).collect();
    let x = sh.measure(&prefix, size, 400, None).0;
    let (offset, target) = rows[next];
    let mut at = offset + sh.char_at(target, size, 400, x);
    if let Some((following, _)) = rows.get(next + 1) { at = at.min(following.saturating_sub(1)); }
    t.place(at, select);
}
pub fn message_hit(sh: &Shared, t: &TextBox, a: Rect, size: f32, x: f32, y: f32) -> usize {
    let rows = lines(sh, &t.text, a.w, size);
    let first = first_row(&rows, t.caret, a.h);
    let row = first + ((y - a.y).clamp(0.0, (a.h - 1.0).max(0.0)) / LINE) as usize;
    let (at, line) = rows[row.min(rows.len() - 1)];
    at + sh.char_at(line, size, 400, (x - a.x).max(0.0))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn titles_prefer_project_to_identifiers() {
        let s = Session { id: "12345678-1111-4111-8222-abcdef123456".into(), title: "Codex · 12345678".into(), project: "Projeto".into(), ..Default::default() };
        assert_eq!(title(&s), "Projeto");
        let missing = Session { title: s.id.clone(), project: String::new(), ..s };
        assert_eq!(title(&missing), "Conversa sem título");
    }
    #[test]
    fn explicit_blank_lines_scroll_with_the_caret() {
        let a = [(0, "um"), (3, ""), (4, "três")];
        assert_eq!(first_row(&a, 2, 40.0), 0);
        assert_eq!(first_row(&a, 3, 40.0), 0);
        assert_eq!(first_row(&a, 4, 40.0), 1);
    }
}
