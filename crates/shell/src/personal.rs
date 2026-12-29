//! Reuse the existing timer, local agenda, app catalog and Windows audio worker.
use crate::app::{App, Tick};
use crate::jobs::Msg;
use crate::views::topic;
use smooth_core::assistant::{self, Computer, DesktopAction, Reply};
use smooth_core::date::{self, Date};
use smooth_core::reminders::{self, Reminders};
use smooth_core::store::{OwnEvent, Todo};
use smooth_platform::{apps, audio, media, util, wins};
use std::time::{Duration, Instant};

// A failed read must never turn an existing list into an empty writable one.
pub(crate) fn load_reminders() -> Option<Reminders> {
    match std::fs::read(crate::app::file("reminders.json")) {
        Ok(bytes) => serde_json::from_slice(&bytes).ok(),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Some(Reminders::default()),
        Err(_) => None,
    }
}

#[derive(Clone)]
pub enum Control {
    Window { hwnd: isize, pid: u32, app: String, minimize: bool },
    Playback { key: u64, play: bool },
}

impl Control {
    fn inverse(&self) -> Self {
        match self {
            Self::Window { hwnd, pid, app, minimize } => Self::Window { hwnd: *hwnd, pid: *pid, app: app.clone(), minimize: !minimize },
            Self::Playback { key, play } => Self::Playback { key: *key, play: !play },
        }
    }
    fn description(&self) -> &'static str {
        match self {
            Self::Window { minimize: true, .. } => "Janela minimizada",
            Self::Window { minimize: false, .. } => "Janela restaurada",
            Self::Playback { play: true, .. } => "Reprodução ativa",
            Self::Playback { play: false, .. } => "Reprodução pausada",
        }
    }
}

impl App {
    fn save_reminders(&mut self, next: Reminders) -> bool {
        if self.st.reminders.is_none() || self.st.reminders != load_reminders()
            || smooth_core::store::save(&crate::app::file("reminders.json"), &next).is_err() {
            return false;
        }
        self.st.reminders = Some(next);
        true
    }

    pub fn reminder_request(&mut self, input: &str, voice: bool) -> bool {
        let mut next = self.st.reminders.clone().unwrap_or_default();
        let Some(result) = reminders::command(input, &mut next, util::local_now()) else { return false };
        let Some(current) = &self.st.reminders else {
            self.answer(Reply::new("Não consegui ler os lembretes locais. O arquivo foi preservado."), true);
            return true;
        };
        if current != &next {
            let words = assistant::words(assistant::request(input));
            let removing = matches!(words.split_whitespace().next(), Some("excluir" | "exclua" | "cancelar" | "cancele" | "remover" | "remova"));
            if voice && !self.st.cfg.ai.voice_organizer { return false; }
            if input.contains('?') || (voice && removing) {
                self.answer(Reply::new("Mantive os avisos. Confirme a alteração por texto com o número do item."), true);
                return true;
            }
            if !self.save_reminders(next) {
                self.answer(Reply::new("Não gravei a alteração. Confira o arquivo de lembretes e reabra o Anton."), true);
                return true;
            }
        }
        let mut lines = result.lines();
        let first = lines.next().unwrap_or_default();
        let reply = if lines.clone().next().is_some() {
            Reply { summary: "Confira os avisos pessoais no painel.".into(), details: result.lines().map(str::to_owned).collect() }
        } else { Reply::new(first) };
        self.answer(reply, true);
        true
    }

    pub fn reminder_tick(&mut self) {
        if !self.can_show_summary() { return; }
        let Some(mut next) = self.st.reminders.clone() else { return };
        let details = reminders::due(&mut next, self.st.now);
        if details.is_empty() { return; }
        if self.save_reminders(next) {
            self.background_reply(Reply { summary: format!("{} aviso(s) pessoais. Confira o painel.", details.len()), details });
        } else {
            self.st.command_status = "Avisos pendentes. Falha ao salvar os lembretes locais.".into();
            self.dirty |= topic::ACTIVITY;
        }
    }

    fn personal_day(&self, day: Date) -> Reply {
        let st = &self.st;
        let mut entries: Vec<_> = st.own.iter().filter(|e| Date::of(e.start) == day)
            .map(|e| (e.start, e.title.clone())).collect();
        for event in st.events.iter().filter(|e| e.start < day.add(1).at(0) && e.end > day.at(0)) {
            entries.push((event.start.max(day.at(0)), event.title.clone()));
        }
        entries.sort_by_key(|(time, _)| *time);
        let mut details: Vec<_> = entries.iter().map(|(time, title)| format!("{} · {}", st.clock(date::minutes(*time)), title)).collect();
        let appointments = details.len();
        details.extend(st.todos.iter().filter(|t| !t.done && t.day == day).map(|t| format!("Pendente · {}", t.text)));
        let due = details.len() - appointments;
        if let Some(items) = &st.reminders {
            details.extend(reminders::on_day(items, day.at(0)));
        } else {
            details.push("Lembretes locais indisponíveis.".into());
        }
        if !st.cfg.feeds.calendars.is_empty() {
            details.push("Inclui a última leitura disponível de calendários. Não confirma sincronização recente.".into());
        }
        Reply { summary: format!("{} · {appointments} compromisso(s) e {due} tarefa(s) locais pendentes.", day.key()), details }
    }

    pub fn personal_request(&mut self, input: &str, voice: bool) -> bool {
        let text = assistant::words(input);
        let now = util::local_now();
        let day = Date::of(now);
        let reply = match text.as_str() {
            "que horas sao" | "hora agora" => Reply::new(self.st.clock(date::minutes(now))),
            "agenda de hoje" | "minha agenda" | "resumo do dia" | "meu dia" => self.personal_day(day),
            "agenda de amanha" | "resumo de amanha" => self.personal_day(day.add(1)),
            "clima" | "como esta o tempo" | "temperatura" => {
                match &self.st.weather {
                    Some(w) if self.st.cfg.weather.town.is_some() && self.st.weather_received.is_some_and(|at| at.elapsed() <= Duration::from_secs(3600)) =>
                        Reply::new(format!("Última leitura local, {:.0} graus Celsius. Sensação de {:.0} graus.", w.temp, w.feels)),
                    _ => Reply::new("Sem leitura recente para a cidade configurada."),
                }
            }
            "quanto falta no temporizador" | "consultar temporizador" => {
                match &self.st.timer {
                    Some(t) => Reply::new(format!("{} · {}", if t.paused.is_some() { "Pausado" } else { "Restam" }, date::countdown(t.left().as_secs() as i64))),
                    None => Reply::new("Nenhum temporizador ativo."),
                }
            }
            _ if input.contains('?') || (voice && !self.st.cfg.ai.voice_organizer) => return false,
            "pause o temporizador" | "pausar temporizador" | "retome o temporizador" | "retomar temporizador" => {
                let pause = text.starts_with("paus");
                if let Some(t) = &mut self.st.timer {
                    if pause { t.paused = Some(t.left()); }
                    else if let Some(left) = t.paused.take() { t.ends = Instant::now() + left; }
                    self.cancel(Tick::Second);
                    self.dirty |= topic::TIMER;
                    Reply::new(if pause { "Temporizador pausado." } else { "Temporizador em andamento." })
                } else { Reply::new("Nenhum temporizador ativo.") }
            }
            "cancele o temporizador" | "cancelar temporizador" => {
                let existed = self.st.timer.take().is_some();
                self.cancel(Tick::Second);
                self.dirty |= topic::TIMER;
                Reply::new(if existed { "Temporizador cancelado." } else { "Nenhum temporizador ativo." })
            }
            _ => {
                let raw = input.trim_end_matches(['.', '!']);
                let lower = raw.to_lowercase();
                if let Some(duration) = ["temporizador de ", "inicie um temporizador de ", "timer de ", "timer "].iter().find_map(|s| lower.strip_prefix(*s)) {
                    if self.st.timer.is_some() {
                        Reply::new("Já existe um temporizador. Cancele-o antes de iniciar outro.")
                    } else if let Some(seconds) = assistant::timer_duration(duration) {
                        self.timer(seconds, false);
                        Reply::new(format!("Temporizador iniciado por {}.", date::exact(seconds)))
                    } else { Reply::new("Qual duração? Por exemplo, 10 minutos.") }
                } else if let Some(prefix) = ["agende ", "anote ", "crie uma tarefa pessoal "].iter().copied().find(|s| lower.starts_with(s)) {
                    let Some(body) = raw.get(prefix.len()..) else { return false };
                    if assistant::needs_review(body) {
                        Reply::new("Não salvei. Separe o título e o horário das condições ou correções.")
                    } else { self.add_personal(body, day, prefix == "agende ") }
                } else if let Some(action) = assistant::desktop_action(input) {
                    if voice { return false; }
                    self.apply_control(action, &text);
                    return true;
                } else if let Some(control) = assistant::computer(input) {
                    if voice {
                        // An arbitrary application (including a shortcut) is an external effect.
                        // Preserve voice as a draft until text review, never dispatch through a provider.
                        return false;
                    }
                    self.run_computer(control);
                    return true;
                } else { return false; }
            }
        };
        self.answer(reply, true);
        true
    }

    fn add_personal(&mut self, body: &str, day: Date, appointment: bool) -> Reply {
        let Some(entry) = smooth_core::quickadd::parse(body, day, day) else {
            return Reply::new("Informe um título e a data desejada.");
        };
        if entry.title.is_empty() || entry.title.chars().count() > 500 {
            return Reply::new("Use um título entre 1 e 500 caracteres.");
        }
        if appointment {
            let Some(minutes) = entry.minutes else { return Reply::new("Qual é o horário do compromisso?"); };
            let event = OwnEvent { title: entry.title, start: entry.day.at(minutes) };
            if event.start < util::local_now() { return Reply::new("O horário já passou. Informe uma data e hora futuras."); }
            if self.st.own.contains(&event) { return Reply::new("Esse compromisso já está na agenda local."); }
            self.st.own.push(event);
            self.events_changed();
            self.save();
            if self.unsaved.own { return Reply::new("Compromisso em memória. Falha ao salvar a agenda."); }
            Reply::new(format!("Compromisso local salvo em {} às {}.", entry.day.key(), self.st.clock(minutes)))
        } else {
            if entry.minutes.is_some() { return Reply::new("Para incluir um horário, use “agende” seguido do compromisso."); }
            let item = Todo { text: entry.title, done: false, day: entry.day };
            if self.st.todos.contains(&item) { return Reply::new("Essa tarefa pessoal já está pendente."); }
            self.st.todos.push(item);
            self.todos_changed();
            self.save();
            if self.unsaved.todos { return Reply::new("Tarefa em memória. Falha ao salvar a lista."); }
            Reply::new(format!("Tarefa pessoal salva para {}.", entry.day.key()))
        }
    }

    fn control_pending(&self) -> bool {
        self.st.dialog.control.is_some() || self.st.dialog.launch.is_some() || self.st.dialog.desktop_check.is_some()
    }

    /// Returns None if the exact window/process or playback session has disappeared.
    fn control_matches(&self, control: &Control) -> Option<bool> {
        match control {
            Control::Window { hwnd, pid, app, minimize } => {
                if self.st.owner.get(hwnd) != Some(app) { return None; }
                let observed = wins::observe(*hwnd)?;
                if observed.pid != *pid || *pid == 0 || !observed.visible { return None; }
                Some(observed.minimized == *minimize)
            }
            Control::Playback { key, play } => self.st.players.iter().find(|p| p.key == *key && p.can_play_pause)
                .map(|p| p.playing == *play),
        }
    }

    fn apply_control(&mut self, action: DesktopAction, text: &str) {
        if self.control_pending() {
            self.answer(Reply::new("Ainda estou conferindo o controle anterior."), false);
            return;
        }
        self.windows();
        let control = match action {
            DesktopAction::Undo => {
                let Some(last) = self.st.dialog.undo_control.clone() else {
                    self.answer(Reply::new("Não há controle confirmado para desfazer nesta conversa."), false);
                    return;
                };
                if matches!(last, Control::Window { .. }) != text.ends_with("janela") || self.control_matches(&last) != Some(true) {
                    self.answer(Reply::new("O último controle não corresponde ao pedido ou o estado mudou. Mantive o estado atual."), false);
                    return;
                }
                last.inverse()
            }
            DesktopAction::Playback(play) => {
                let [player] = self.st.players.as_slice() else {
                    self.answer(Reply::new("Preciso de um único reprodutor disponível. Escolha a sessão de mídia no dock."), false);
                    return;
                };
                Control::Playback { key: player.key, play }
            }
            DesktopAction::Window { name, minimize } => {
                let windows: Vec<_> = self.st.wins.iter().filter_map(|w| {
                    let app = self.st.owner.get(&w.hwnd)?;
                    let label = self.st.app_name(app);
                    (label.to_lowercase() == name).then(|| Control::Window { hwnd: w.hwnd, pid: w.pid, app: app.clone(), minimize })
                }).collect();
                if windows.len() != 1 {
                    self.answer(Reply::new(format!("Encontrei {} janelas de “{name}”. Selecione a janela pelo dock.", windows.len())), false);
                    return;
                }
                windows[0].clone()
            }
        };
        match self.control_matches(&control) {
            None => { self.answer(Reply::new("Destino indisponível ou sem suporte a esse controle."), false); return; }
            Some(true) => { self.answer(Reply::new(format!("{} antes do pedido. Mantive o estado.", control.description())), false); return; }
            Some(false) => {}
        }
        match &control {
            Control::Window { hwnd, minimize, .. } => if *minimize { wins::minimize(*hwnd); } else { wins::activate(*hwnd); },
            Control::Playback { key, play } => {
                let button = if *play { media::Button::Play } else { media::Button::Pause };
                if self.to.media.send(media::Cmd::Preview(*key, button)).is_err() {
                    self.answer(Reply::new("Canal de mídia indisponível."), false);
                    return;
                }
                let _ = self.to.media.send(media::Cmd::Players);
            }
        }
        self.st.dialog.undo_control = None;
        self.st.dialog.desktop_check = Some(control);
        self.st.command_status = "Conferindo o estado no Windows…".into();
        self.after(Tick::VerifyControl, 1300);
        self.dirty |= topic::ACTIVITY;
    }

    pub fn check_desktop_control(&mut self) {
        let Some(control) = self.st.dialog.desktop_check.take() else { return };
        self.windows();
        let reply = if self.control_matches(&control) == Some(true) {
            let hint = if matches!(control, Control::Playback { .. }) { "Desfaça o controle de mídia" } else { "Desfaça o controle de janela" };
            let result = Reply::new(format!("{}.", control.description())).line(hint);
            self.st.dialog.undo_control = Some(control);
            result
        } else { Reply::new("Solicitei a alteração. O efeito no destino original não foi confirmado.") };
        self.background_reply(reply);
    }

    fn run_computer(&mut self, control: Computer) {
        if self.control_pending() {
            self.answer(Reply::new("Ainda estou conferindo o controle anterior."), false);
            return;
        }
        let mut results = vec![];
        let app = control.app.as_ref().and_then(|name| {
            let mut matches = self.st.apps.iter().filter(|a| a.name.to_lowercase() == *name);
            let Some(app) = matches.next() else { results.push(format!("Não encontrei “{name}” nos aplicativos instalados.")); return None };
            if matches.next().is_some() {
                results.push(format!("Encontrei mais de um “{name}”. Escolha um no Iniciar."));
                return None;
            }
            if let Some(&window) = self.st.tasks.iter().find(|t| t.id == app.id).and_then(|t| t.windows.first()) {
                wins::activate(window);
                let observed = if wins::foreground() == window { "janela ativa" } else { "já aberto, foco não confirmado" };
                results.push(format!("{} · {observed}.", app.name));
                return None;
            }
            Some((app.id.clone(), app.name.clone()))
        });
        if control.ask_volume { results.push("Qual volume, de 0 a 100%? O volume foi preservado.".into()); }
        let receiver = control.volume.and_then(|level| {
            let (tx, rx) = std::sync::mpsc::channel();
            if self.to.audio.send(audio::Cmd::CheckedVolume(level, tx)).is_ok() { Some(rx) }
            else { results.push("Saída de áudio indisponível.".into()); None }
        });
        if app.is_none() && receiver.is_none() { self.desktop_reply(results); return; }
        self.query_generation = self.query_generation.wrapping_add(1);
        let id = self.query_generation;
        self.st.dialog.control = Some(id);
        self.st.command_status = "Conferindo os controles no Windows…".into();
        self.dirty |= topic::ACTIVITY;
        let link = self.link.clone();
        util::thread("anton-desktop", move || {
            let requested = app.filter(|(key, name)| {
                if apps::launch(key, false) { true }
                else { results.push(format!("O Windows não aceitou abrir {name}.")); false }
            });
            if let Some(rx) = receiver {
                results.push(rx.recv_timeout(Duration::from_secs(3)).unwrap_or_else(|_| "Sem retorno do dispositivo de áudio.".into()));
            }
            link.send(Msg::ComputerResult(id, results, requested));
        });
    }

    pub fn computer_result(&mut self, id: u64, results: Vec<String>, launch: Option<(String, String)>) {
        if self.st.dialog.control != Some(id) { return; }
        self.st.dialog.control = None;
        if let Some((key, name)) = launch {
            self.st.dialog.launch = Some((key, name, results));
            self.after(Tick::VerifyApp, 3500);
        } else { self.desktop_reply(results); }
    }

    pub fn check_desktop_app(&mut self) {
        let Some((id, name, mut results)) = self.st.dialog.launch.take() else { return };
        self.windows();
        let observed = self.st.tasks.iter().any(|t| t.id == id && t.windows.iter().copied().any(wins::exists));
        results.insert(0, if observed { format!("Janela de {name} detectada no Windows.") }
            else { format!("Abertura de {name} solicitada. Janela ainda não confirmada.") });
        self.desktop_reply(results);
    }

    fn desktop_reply(&mut self, results: Vec<String>) {
        let summary = results.join(" ");
        if self.panel() != Some(&crate::state::What::Home) && self.can_show_summary() { self.say("Anton", &summary); }
        self.answer(Reply { summary, details: results }, true);
    }
}
