//! Anton's in-memory conversation. No transcript, speech or prompt is written to disk.
use crate::app::App;
use crate::jobs::{self, Msg};
use crate::state::{Field, HomeTab, What};
use crate::views::topic;
use smooth_core::assistant::{self, Reply, Route, Target};
use smooth_core::edit::TextBox;
use smooth_core::sessions::{Provider, Session};
use smooth_core::team::{Board, Task};
use smooth_core::{mission, preferences, routines};
use smooth_platform::util;
use smooth_platform::agent_control::Dispatch;
use std::collections::VecDeque;
use std::time::{Duration, Instant};

#[derive(Default)]
pub struct Dialog {
    pub health_question: Option<(u64, String)>,
    pub reading: Option<(String, smooth_core::health::Snapshot, Vec<f32>)>,
    pub zuza_catalog: bool,
    pub zuza_review: Option<crate::zuza::Review>,
    pub zuza_results: VecDeque<crate::zuza::Reported>,
    pub interrupt: Option<crate::interrupt::Review>,
    pub revision: u64,
    pub check_receipt: Option<String>,
    pub discard_delivery: bool,
    pub open: bool,
    pub history: VecDeque<Reply>,
    pub index: usize,
    pub page: usize,
    pub confirm: Option<Confirmation>,
    pub choices: Vec<Target>,
    pub mission: Option<mission::Plan>,
    pub mission_status: String,
    pub mission_sending: bool,
    pub tracking: VecDeque<MissionTrack>,
    pub urgent: bool,
    pub rationale: String,
    pub pending_query: Option<(u64, String)>,
    profiles_query: Option<u64>,
    pub file_query: Option<(u64, crate::documents::Source)>,
    pub routine_in_flight: bool,
    pub launch: Option<(String, String, Vec<String>)>,
    pub control: Option<u64>,
    pub desktop_check: Option<crate::personal::Control>,
    pub undo_control: Option<crate::personal::Control>,
    pub automatic: bool,
}

/// Keep project context in this private conversation only. The durable watch stores IDs, never the plan.
pub struct MissionTrack {
    // Manual reports are never transport evidence or permission to retry.
    pub manual_receipt: Option<bool>,
    pub plan: mission::Plan,
    pub thread: String,
    pub turn: Option<String>,
    pub delivery: mission::Delivery,
    pub status: String,
}

pub struct Confirmation {
    target: Target,
    title: String,
    project: String,
    task: Option<Task>,
    text: String,
    outgoing: String,
    is_plan: bool,
    mode: Dispatch,
    cli: String,
    expires: Instant,
}

impl Dialog {
    pub fn observe_mission(&mut self, thread: &str, turn: &str, status: &str, running: bool) {
        let Some(track) = self.tracking.iter_mut().find(|t| t.thread == thread && t.turn.as_deref() == Some(turn)) else { return };
        if running {
            let correlation = track.delivery.correlation().to_owned();
            if track.delivery.mark_running(&correlation).is_err() { return; }
        }
        track.status = format!("{status} Revisão pendente de evidência e canal autorizado.");
        if self.mission.as_ref() == Some(&track.plan) { self.mission_status = track.status.clone(); }
    }

    pub fn dismiss(&mut self) {
        self.health_question = None;
        self.revision = self.revision.wrapping_add(1);
        self.check_receipt = None;
        self.zuza_catalog = false;
        self.zuza_review = None;
        self.interrupt = None;
        self.open = false;
        self.choices.clear();
        self.confirm = None;
        self.pending_query = None;
        self.profiles_query = None;
        self.file_query = None;
        self.page = 0;
    }
    pub fn show(&mut self, reply: Reply) {
        self.reading = None;
        self.dismiss();
        self.history.push_front(reply);
        self.history.truncate(16);
        self.open = true;
        self.index = 0;
    }

    /// A background receipt cannot replace the decision currently being reviewed.
    pub fn receive(&mut self, reply: Reply) {
        if !self.open || self.history.is_empty() {
            let pending = self.pending_query.take();
            let health = self.health_question.take();
            let profiles = self.profiles_query.take();
            let file_query = self.file_query.take();
            self.show(reply);
            self.health_question = health;
            self.pending_query = pending;
            self.profiles_query = profiles;
            self.file_query = file_query;
            return;
        }
        let at = if self.index == 0 { 1 } else { 0 };
        if at == 0 { self.reading = None; }
        self.history.insert(at, reply);
        if self.index != 0 { self.index += 1; }
        if self.history.len() > 16 {
            if self.index == 16 { self.history.remove(15); self.index = 15; }
            else { self.history.pop_back(); }
        }
    }
}

impl App {
    pub fn stop_speaking(&mut self) {
        self.next_speech = None;
        if let Some(speaker) = &self.speaker { speaker.stop(); }
    }

    pub fn read_reply(&mut self, text: String) {
        if !self.may_speak() || text.is_empty() { return; }
        if let Some(speaker) = &self.speaker {
            self.next_speech = Some(text);
            speaker.stop();
            return;
        }
        self.st.speech_error.clear();
        self.speech_generation = self.speech_generation.wrapping_add(1);
        let generation = self.speech_generation;
        let link = self.link.clone();
        let post = std::sync::Arc::new(move |event| link.send(Msg::Speech(generation, event)));
        let cfg = &self.st.cfg.ai;
        let (fragment, remainder) = assistant::speech_fragment(&text);
        match smooth_platform::speech::speak(fragment.to_owned(), cfg.speech_rate, cfg.speech_volume, cfg.speech_voice, post) {
            Ok(speaker) => {
                self.speaker = Some(speaker);
                self.next_speech = (!remainder.trim().is_empty()).then(|| remainder.to_owned());
            }
            Err(error) => self.st.speech_error = error,
        }
        self.dirty |= topic::ACTIVITY;
    }

    pub fn clear_dialog(&mut self) {
        self.st.chat.picking = None;
        self.st.chat.menu = None;
        self.st.voice_preview.clear();
        self.stop_speaking();
        self.st.zuza.target = None;
        self.follow_until = None;
        self.watching = None;
        let revision = self.st.dialog.revision.wrapping_add(1);
        self.st.dialog = Dialog { revision, discard_delivery: self.st.command_pending, ..Default::default() };
        self.st.chat.search = false;
        self.st.drafts.remove(&Field::SessionSearch);
        self.st.drafts.remove(&Field::AgentCommand);
        self.st.agent_target = None;
        self.st.team_task = None;
        self.st.command_status.clear();
        self.dirty |= topic::ACTIVITY | topic::EDIT | topic::VIEW;
    }

    pub(crate) fn background_reply(&mut self, reply: Reply) {
        self.deliver_notice(reply, true);
    }

    pub(crate) fn agent_notice(&mut self, reply: Reply, needs_attention: bool) {
        self.deliver_notice(reply, needs_attention || !self.st.cfg.ai.decisions_only);
    }

    fn deliver_notice(&mut self, reply: Reply, interrupt: bool) {
        let summary = reply.summary.clone();
        if interrupt { self.st.command_status = summary.clone(); }
        let open = self.st.dialog.open;
        self.st.dialog.receive(reply);
        if !interrupt && !open { self.st.dialog.open = false; }
        if interrupt && self.can_show_summary() && !self.st.cfg.ai.silent_at(util::local_now()) {
            self.say("Anton", &summary);
            if self.speaker.is_none() { self.read_reply(summary); }
        }
        self.dirty |= topic::ACTIVITY;
    }

    pub(crate) fn answer(&mut self, reply: Reply, speak: bool) {
        self.st.chat.menu = None;
        self.st.chat.team = false;
        if self.st.field == Some(Field::SessionSearch) { self.set_field(Some(Field::AgentCommand)); }
        let text = reply.spoken(self.st.cfg.ai.detailed_speech);
        self.st.command_status = reply.summary.clone();
        self.st.dialog.show(reply);
        self.st.home_tab = HomeTab::Tasks;
        self.st.home_sessions = false;
        if self.st.voice_listening { self.st.voice_orb_mode = 1; }
        if speak { self.read_reply(text); }
        self.dirty |= topic::ACTIVITY | topic::VIEW | topic::EDIT;
    }

    pub fn transcript(&mut self, text: String) {
        let folded = assistant::words(&text);
        let command = folded.strip_prefix("ei anton ").or_else(|| folded.strip_prefix("anton ")).unwrap_or(&folded);
        if matches!(command, "pare de falar" | "parar de falar" | "silencio") && !assistant::quoted(&text) {
            self.stop_speaking();
            return;
        }
        if matches!(command, "pare de ouvir" | "desligue o microfone") && !assistant::quoted(&text) {
            self.cancel_talk();
            self.set(|c| c.ai.voice = false);
            return;
        }
        // Audio stop controls are allowed during playback, but nothing else.
        if self.speaker.is_some() || self.echo_until.is_some_and(|until| Instant::now() < until) { return; }
        if self.st.cfg.ai.continuous && self.st.cfg.ai.voice {
            self.follow_until = Some(Instant::now() + Duration::from_secs(30));
        }
        self.st.voice_orb_mode = 2;
        if self.st.cfg.ai.voice_send && self.local_request(&text, true) { return; }
        let draft = self.st.draft(Field::AgentCommand);
        let replace = text.split_once(' ').filter(|(word, _)| matches!(assistant::words(word).as_str(), "substitua" | "corrigindo"));
        let corrected = if let Some((_, replacement)) = replace {
            if let Some((before, after)) = replacement.split_once(" por ") {
                if before.is_empty() || after.is_empty() || draft.matches(before).count() != 1 {
                    self.answer(Reply::new("Qual trecho devo trocar? O rascunho foi preservado."), true);
                    return;
                }
                draft.replacen(before, after, 1)
            } else { replacement.to_string() }
        } else if draft.is_empty() { text } else { format!("{draft} {text}") };
        if corrected.len() > 8192 {
            self.answer(Reply::new("O ditado excedeu o campo. O rascunho foi preservado."), true);
            return;
        }
        self.st.drafts.insert(Field::AgentCommand, TextBox::new(&corrected));
        self.st.dialog.dismiss();
        self.st.voice_orb_mode = 8;
        self.st.command_status = "Ditado para revisão. Nada foi enviado.".into();
        if self.panel() != Some(&What::Home) { self.say("Anton", "Há um rascunho para revisar no painel de agentes."); }
        self.dirty |= topic::ACTIVITY | topic::EDIT;
    }

    fn local_request(&mut self, input: &str, voice: bool) -> bool {
        let normalized = assistant::words(input);
        let cmd = normalized.strip_prefix("ei anton ").or_else(|| normalized.strip_prefix("anton ")).unwrap_or(&normalized);
        if assistant::quoted(input) { return false; }
        if matches!(cmd, "esqueca esta conversa" | "limpar conversa privada") {
            if voice || input.contains('?') { return false; }
            self.clear_dialog();
            self.st.command_status = "Conversa local limpa. Tarefas e recibos foram preservados.".into();
            return true;
        }
        if let Some(query) = smooth_core::health::query(input) {
            self.ask_health(input, query);
            return true;
        }
        if self.document_request(assistant::request(input), voice) { return true; }
        match cmd {
            "so me interrompa se precisar de mim" | "so me avise se precisar de mim" | "volte a avisar sobre os agentes" => {
                if input.contains('?') || voice && !self.st.cfg.ai.voice_organizer { return false; }
                let limited = !cmd.starts_with("volte");
                self.set(|cfg| cfg.ai.decisions_only = limited);
                self.save();
                let mut reply = Reply::new(if limited { "Só vou interromper por decisões ou impedimentos dos agentes. Os outros avisos ficam no painel." }
                    else { "Os avisos de atividade dos agentes voltaram." });
                if self.unsaved.config { reply.details.push("Não consegui salvar. A mudança vale para esta sessão.".into()); }
                self.answer(reply, true);
                return true;
            }
            "revisoes pendentes" | "listar revisoes" | "minhas revisoes" => {
                self.review_queue();
                return true;
            }
            "cancelar revisoes automaticas" | "cancele as revisoes automaticas" => {
                if voice || input.contains('?') { return false; }
                self.stop_followup();
                return true;
            }
            "tarefas do zuza" => {
                self.show_zuza_tasks();
                return true;
            }
            "sessoes do zuza" | "projeto do zuza" => {
                self.zuza_catalog();
                return true;
            }
            "entregas do zuza" | "avisos do zuza" => {
                let z = &self.st.zuza;
                let details = self.st.cfg.ai.zuza_receipts.iter().filter(|r| z.holds(r))
                    .map(|r| format!("{} · {} → {} · entrega {}", r.project_key, r.from_session_id, r.to_session_id, r.delivery_id)).collect::<Vec<_>>();
                let summary = if !z.connected() || z.project.is_empty() { "Conecte o Zuza e carregue o projeto em IA.".into() }
                    else { format!("{} entregas aguardando retorno neste projeto.", details.len()) };
                self.answer(Reply { summary, details }, false);
                return true;
            }
            "pare de falar" | "parar de falar" | "silencio" => { self.stop_speaking(); return true; }
            "avise quando o codex terminar" | "me avise quando o codex terminar" | "acompanhe o codex" => {
                if input.contains('?') || (voice && !self.st.cfg.ai.voice_organizer) { return false; }
                self.watch_codex();
                return true;
            }
            "consultar avisos" | "meus avisos" | "listar avisos" => {
                let details: Vec<_> = self.st.cfg.ai.watches.iter().map(|w| format!("Codex · {} · turno {}", w.thread, w.turn)).collect();
                self.answer(Reply { summary: format!("{} aviso(s) de turno ativos.", details.len()), details }, true);
                return true;
            }
            "pare de acompanhar o codex" | "cancele o aviso do codex" => {
                if input.contains('?') || (voice && !self.st.cfg.ai.voice_organizer) { return false; }
                self.unwatch_codex();
                return true;
            }
            "pare de ouvir" | "desligue o microfone" => {
                self.cancel_talk();
                self.set(|c| c.ai.voice = false);
                return true;
            }
            "repita" | "resuma" | "mais detalhes" | "leia tudo" => {
                if let Some(reply) = self.st.dialog.history.get(self.st.dialog.index) {
                    let spoken = if cmd == "leia tudo" { reply.full_text() }
                        else { reply.spoken(cmd == "mais detalhes" || cmd == "repita" && self.st.cfg.ai.detailed_speech) };
                    self.st.dialog.open = true;
                    self.read_reply(spoken);
                    self.dirty |= topic::ACTIVITY;
                } else { self.answer(Reply::new("Ainda não há uma resposta para repetir."), true); }
                return true;
            }
            "sim" | "sim pode" | "pode" | "pode sim" | "autorizo" | "aprovado" | "confirmo" | "pode executar" => {
                self.answer(Reply::new("Qual decisão? Confirme o pedido específico no aplicativo de origem. Nenhuma autorização concedida."), true);
                return true;
            }
            "cancele a tarefa" | "interrompa essa execucao" | "interrompa o turno do codex" => {
                if input.contains('?') {
                    self.answer(Reply::new("Para interromper o turno, escolha a conversa e solicite o cancelamento. Nenhuma tarefa foi interrompida."), false);
                } else { self.prepare_interrupt(); }
                return true;
            }
            "cancele a missao" | "pause a tarefa" => {
                self.answer(Reply::new("Controle de execução sem confirmação disponível. Use o agente responsável. O trabalho não foi interrompido pelo Anton."), true);
                return true;
            }
            "por que essa sessao" | "por que esse agente" | "qual o destino" => {
                if let Some(row) = self.st.zuza.selected() {
                    let reply = Reply::new(format!("Zuza · {} · {}", row.project, row.title))
                        .line(format!("Sessão {} · {}", row.id, row.status))
                        .line(self.st.dialog.rationale.clone());
                    self.answer(reply, false);
                    return true;
                }
                let target = self.selected_session().map(assistant::session_label).unwrap_or_else(|| "Sem sessão selecionada.".into());
                self.answer(Reply::new(target).line(self.st.dialog.rationale.clone()), true);
                return true;
            }
            "minhas missoes" | "listar missoes" | "mostre as missoes" => {
                let details: Vec<_> = self.st.dialog.tracking.iter().map(|m| {
                    let turn = m.turn.as_deref().unwrap_or("sem recibo");
                    format!("{}\nCodex · {} · turno {}\n{}", m.plan.preview(), m.thread, turn, m.status)
                }).collect();
                self.answer(Reply { summary: format!("{} missões recentes nesta conversa privada.", details.len()), details }, false);
                return true;
            }
            "qual e a missao" | "mostre a missao" | "volte a missao" => {
                let Some(plan) = &self.st.dialog.mission else { self.answer(Reply::new("Não há um plano de revisão nesta conversa."), true); return true };
                self.answer(Reply::new(self.st.dialog.mission_status.clone()).line(plan.preview()), true);
                return true;
            }
            _ => {}
        }
        let mut prefs = self.st.cfg.ai.preferences.clone();
        if let Some(message) = preferences::command(input, &mut prefs) {
            if self.st.cfg.ai.private_conversation {
                self.answer(Reply::new("Modo privado ativo. Preferências de projeto não serão consultadas nem alteradas."), false);
                return true;
            }
            if prefs != self.st.cfg.ai.preferences {
                if voice { return false; }
                let previous = self.st.cfg.ai.preferences.clone();
                self.set(|c| c.ai.preferences = prefs);
                self.save();
                if self.unsaved.config {
                    self.set(|c| c.ai.preferences = previous);
                    self.answer(Reply::new("A preferência não foi salva. Mantive a configuração anterior."), false);
                    return true;
                }
            }
            let mut lines = message.lines();
            self.answer(Reply { summary: lines.next().unwrap_or_default().into(), details: lines.map(str::to_string).collect() }, false);
            return true;
        }
        if smooth_core::specialists::is_query(assistant::request(input)) {
            let root = self.st.cfg.ai.specialist_root.clone();
            if root.is_empty() {
                self.answer(Reply::new("Escolha a pasta dos catálogos da equipe nas configurações de IA."), true);
                return true;
            }
            self.query_generation = self.query_generation.wrapping_add(1);
            let id = self.query_generation;
            let query = assistant::request(input).to_owned();
            let link = self.link.clone();
            self.st.dialog.profiles_query = Some(id);
            self.st.command_status = "Consultando os catálogos locais…".into();
            self.dirty |= topic::ACTIVITY;
            util::thread("anton-profiles", move || {
                let result = smooth_platform::specialists::consult(&root, &query);
                link.send(crate::jobs::Msg::Specialists(id, root, result));
            });
            return true;
        }
        if self.reminder_request(assistant::request(input), voice) { return true; }
        let mut routine = self.st.cfg.ai.routine.clone();
        if let Some(message) = routines::command(assistant::request(input), &mut routine) {
            if routine != self.st.cfg.ai.routine {
                if voice && !self.st.cfg.ai.voice_organizer { return false; }
                if input.contains('?') || (voice && routine.is_none()) {
                    self.answer(Reply::new("Para excluir ou confirmar, revise a rotina por texto. Mantive a configuração."), true);
                    return true;
                }
                if routine.as_ref().is_some_and(|r| r.enabled) && !self.st.cfg.ai.team_tasks {
                    self.answer(Reply::new("Ative a checklist da equipe em IA antes de agendar o resumo."), true);
                    return true;
                }
                self.set(|c| c.ai.routine = routine);
                self.save();
                if self.unsaved.config {
                    self.answer(Reply::new("A rotina mudou apenas nesta sessão. Falhou a gravação das preferências."), true);
                    return true;
                }
            }
            self.answer(Reply::new(message), true);
            return true;
        }
        if self.personal_request(assistant::request(input), voice) { return true; }
        let lookup = if self.st.cfg.ai.private_conversation { None } else {
            preferences::resolve(input, &self.st.cfg.ai.preferences).ok().flatten()
        };
        let input = lookup.as_ref().map_or(input, |v| v.subject.as_str());
        if let Some(reply) = assistant::query(input, &self.st.team, &self.st.agent_sessions, &self.st.activity, util::now(), util::to_local) {
            if !self.st.cfg.ai.team_tasks && ["pendenc", "pendente", "cuidando", "quem cuida", "responsavel", "status", "como esta", "desde ontem", "parou", "bloquead"]
                .iter().any(|term| cmd.contains(*term)) {
                self.answer(Reply::new("A checklist está desligada. Ative a fonte em IA para consultar a equipe."), true);
                return true;
            }
            if voice && self.panel() != Some(&What::Home) {
                // The normal feed poll is suspended while the panel is closed.
                let id = self.query_generation.wrapping_add(1);
                self.query_generation = id;
                self.st.dialog.pending_query = Some((id, input.to_string()));
                let cfg = &self.st.cfg;
                jobs::local_sources(&self.link, id, cfg.ai.team_tasks, cfg.home.sessions, cfg.home.activity);
            } else {
                self.answer(reply, true);
            }
            return true;
        }
        false
    }

    pub fn local_sources(&mut self, generation: u64, board: Board, sessions: smooth_core::sessions::Catalog, feed: smooth_core::activity::Feed) {
        let Some((pending, text)) = &self.st.dialog.pending_query else { return };
        if generation != *pending || !self.wants_voice() { return; }
        let result = assistant::query(text, &board, &sessions, &feed, util::now(), util::to_local);
        self.st.dialog.pending_query = None;
        if let Some(reply) = result { self.answer(reply, true); }
    }

    pub fn specialists_result(&mut self, id: u64, root: String, result: Result<Vec<String>, String>) {
        if self.st.dialog.profiles_query != Some(id) { return; }
        self.st.dialog.profiles_query = None;
        if self.st.cfg.ai.specialist_root != root || !self.can_show_summary() { return; }
        let reply = match result {
            Ok(mut details) => {
                details.push("Fontes locais · Catálogos de agentes e habilidades. A sessão determina a disponibilidade e as permissões.".into());
                Reply { summary: "Consultei o catálogo da equipe. Nenhum agente foi acionado.".into(), details }
            }
            Err(reason) => Reply::new(reason),
        };
        self.answer(reply, true);
    }

    pub fn routine_tick(&mut self) {
        if self.st.dialog.routine_in_flight || !self.st.cfg.ai.team_tasks || !self.can_show_summary() { return; }
        let Some(mut routine) = self.st.cfg.ai.routine.clone() else { return };
        if routine.due(self.st.now) {
            self.st.dialog.routine_in_flight = true;
            jobs::routine(&self.link, routine);
        }
    }

    pub fn receive_summary(&mut self, routine: routines::Routine, board: Board) {
        self.st.dialog.routine_in_flight = false;
        if !self.st.cfg.ai.team_tasks || !self.can_show_summary() { return; }
        let Some(mut expected) = self.st.cfg.ai.routine.clone() else { return };
        if !expected.due(self.st.now) || expected != routine { return; }
        let reply = assistant::pending(&board, &self.st.agent_sessions, routine.project(), util::now());
        let previous = self.st.cfg.ai.routine.clone();
        self.set(|c| c.ai.routine = Some(routine));
        self.save();
        if self.unsaved.config {
            self.set(|c| c.ai.routine = previous);
            self.agent_notice(Reply::new("Não foi possível salvar o registro da rotina. Resumo não anunciado."), true);
            return;
        }
        self.agent_notice(reply, false);
    }

    pub(crate) fn selected_session(&self) -> Option<&Session> {
        let (provider, id) = self.st.agent_target.as_ref()?;
        self.st.agent_sessions.sessions.iter().find(|s| s.provider == *provider && s.id == *id)
    }

    pub fn check_delivery(&mut self, id: &str) {
        self.answer(Reply::new("Há um envio sem confirmação. Novos envios para esta conversa estão suspensos.")
            .line(format!("Abra a conversa {id} no Codex e confira se a instrução chegou ou foi executada."))
            .line("Só indique recusa com negativa explícita do Codex. Se houver dúvida, volte sem liberar. Nada será reenviado."), false);
        self.st.dialog.check_receipt = Some(id.to_string());
    }

    pub fn receipt_checked(&mut self, id: String, received: bool) {
        if self.st.command_pending || !self.st.dialog.open || self.st.dialog.index != 0
            || self.st.dialog.check_receipt.as_ref() != Some(&id)
            || self.selected_session().is_none_or(|s| s.provider != Provider::Codex || s.id != id)
            || !self.st.cfg.ai.execution || !self.st.cfg.home.sessions
            || !self.st.cfg.ai.unconfirmed_sessions.iter().any(|s| s.eq_ignore_ascii_case(&id)) { return; }
        self.set(|c| c.ai.unconfirmed_sessions.retain(|s| !s.eq_ignore_ascii_case(&id)));
        self.save();
        if self.unsaved.config {
            self.set(|c| c.ai.unconfirmed_sessions.push(id));
            self.answer(Reply::new("Não consegui registrar a conferência. Mantive o bloqueio."), false);
        } else {
            let status = if received { "Você informou que o Codex recebeu o pedido. Resultado sem verificação pelo Anton." }
                else { "Você informou recusa do Codex. Um novo envio exige outra confirmação." };
            let d = &mut self.st.dialog;
            if let Some(track) = d.tracking.iter_mut().find(|t| t.thread == id && t.manual_receipt.is_none()
                && t.delivery.state() == mission::State::Uncertain) {
                track.manual_receipt = Some(received);
                track.status = status.into();
                if d.mission.as_ref() == Some(&track.plan) { d.mission_status = status.into(); }
            }
            self.answer(Reply::new(status).line("Conferência humana. Nenhuma mensagem reenviada."), false);
        }
    }

    pub fn continue_selected(&mut self) {
        if self.st.dialog.confirm.is_some() || !self.st.draft(Field::AgentCommand).trim().is_empty() {
            self.answer(Reply::new("Há um rascunho. Revise a instrução e suas restrições antes de continuar."), false);
            return;
        }
        if let Some(id) = &self.st.team_task {
            if let Some(reason) = self.task_hold(id) {
                self.answer(Reply::new(reason), true);
                return;
            }
        }
        if self.selected_session().is_some_and(|s| s.status.open_turn()) {
            self.answer(Reply::new("A sessão indica trabalho ou uma decisão em aberto. Consulte o estado antes de retomar."), true);
            return;
        }
        self.send_agent_command("Verifique a entrega e o último estado antes de continuar. Se a tarefa já terminou, apenas informe o resultado. Preserve restrições e autorizações existentes. Não publique.", Dispatch::Start);
    }

    fn task_hold(&self, id: &str) -> Option<String> {
        use smooth_core::team::Status as TaskState;
        let board = &self.st.team.tasks;
        let Some(t) = board.iter().find(|t| t.id == id) else { return Some("Tarefa fora do quadro atual.".into()) };
        match t.status {
            TaskState::Running => Some("Esta tarefa já está em andamento. A execução foi preservada.".into()),
            TaskState::Completed => Some("A tarefa consta concluída. Confira a entrega antes de retomá-la.".into()),
            TaskState::Blocked => Some("A tarefa tem um bloqueio. Confira a pendência.".into()),
            TaskState::Pending if t.dependencies.iter().any(|d| !board.iter().any(|t| &t.id == d && t.status == TaskState::Completed)) =>
                Some("Há dependências sem conclusão confirmada.".into()),
            _ => None,
        }
    }

    pub fn ask_anton(&mut self) {
        let input = self.st.draft(Field::AgentCommand).trim().to_owned();
        self.st.dialog.dismiss();
        if self.st.dialog.automatic && !matches!(assistant::words(assistant::request(&input)).as_str(),
            "por que essa sessao" | "por que esse agente" | "qual o destino") {
            self.st.agent_target = None;
            self.st.dialog.rationale.clear();
            self.st.dialog.automatic = false;
        }
        if input.is_empty() || input.len() > 8192 {
            self.answer(Reply::new("Escreva uma pergunta ou instrução de até 8 KiB."), false);
            return;
        }
        if self.local_request(&input, false) {
            self.st.drafts.remove(&Field::AgentCommand);
            self.dirty |= topic::EDIT;
            return;
        }
        if assistant::quoted(&input) {
            self.answer(Reply::new("Rascunho preservado. Separe a instrução de citações ou exemplos antes do envio."), true);
            return;
        }
        let action = assistant::words(assistant::request(&input));
        if input.contains('?') && ["excluir ", "exclua ", "cancele ", "apague ", "suspenda ", "ative ", "anote ", "agende ", "abra "]
            .iter().any(|prefix| action.starts_with(*prefix)) {
            self.answer(Reply::new("A pergunta foi preservada. Nenhuma alteração realizada."), false);
            return;
        }
        if self.st.zuza.target.is_some() {
            self.prepare_zuza(&input);
            return;
        }
        if action == "revisar entrega" || action.starts_with("revisar entrega ")
            || action == "notificar falha" || action.starts_with("notificar falha ") {
            self.answer(Reply::new("Selecione a conversa revisora no Zuza e confira o vínculo em “Ver agente”."), false);
            return;
        }
        let plan = mission::plan(&input);
        let mut preview = Vec::new();
        let mut outgoing = input.clone();
        let mut subject = input.clone();
        if let Some(plan) = &plan {
            if self.st.dialog.mission_sending {
                self.answer(Reply::new("A primeira etapa ainda espera uma confirmação. Mantive a missão anterior."), false);
                return;
            }
            if let Some(m) = self.st.dialog.tracking.iter().find(|m| &m.plan == plan && m.manual_receipt != Some(false)) {
                if m.delivery.state() == mission::State::Uncertain && m.manual_receipt.is_none() && self.st.cfg.ai.unconfirmed_sessions.contains(&m.thread)
                    && self.selected_session().is_some_and(|s| s.provider == Provider::Codex && s.id == m.thread) {
                    self.check_delivery(&m.thread.clone());
                    return;
                }
                self.answer(Reply::new(m.status.clone()).line("Confira a missão existente antes de reenviar."), false);
                return;
            }
            preview.push(plan.preview());
            if let Some(q) = &plan.query {
                if !self.st.cfg.ai.team_tasks {
                    preview.push("Consulta paralela sem acesso à checklist. Ative-a no menu IA.".into());
                } else if let Some(answer) = assistant::query(q, &self.st.team, &self.st.agent_sessions, &self.st.activity, util::now(), util::to_local) {
                    preview.push(answer.summary);
                    preview.extend(answer.details);
                } else {
                    preview.push("Consulta paralela não reconhecida. Mantida no plano para esclarecimento.".into());
                }
            }
            preview.push("Confirmar inicia apenas a execução e o acompanhamento do turno por identificador. A revisão automática está indisponível sem resultado comprovado e canal do revisor.".into());
            self.st.dialog.mission = Some(plan.clone());
            self.st.dialog.mission_status = "Rascunho. Nenhuma entrega confirmada.".into();
            outgoing = plan.execution_instruction();
            subject = format!("{} {}", plan.executor.map_or("", Provider::name), plan.execution);
        }
        let folded = assistant::words(&subject);
        if assistant::many_providers(&folded) || folded.starts_with("envie ao ") && folded.contains("diagnostico") {
            self.answer(Reply::new("Selecione o conteúdo autorizado e o destinatário. Não transferi histórico entre agentes."), true);
            return;
        }
        if self.st.agent_target.is_none() {
            let preference = if self.st.cfg.ai.private_conversation { None } else {
                match preferences::resolve(&subject, &self.st.cfg.ai.preferences) {
                    Ok(value) => value,
                    Err(reason) => { self.answer(Reply::new(reason), false); return; }
                }
            };
            let lookup = preference.as_ref().map_or(subject.as_str(), |v| v.subject.as_str());
            let mut routing = assistant::route(lookup, &self.st.team, &self.st.agent_sessions);
            if let Some(p) = &preference {
                let known = format!("Projeto vinculado por você · {}", p.project);
                preview.push(known.clone());
                if let Some(provider) = p.provider.filter(|_| assistant::provider(&folded).is_none()) {
                    // Rank ambiguous options only. A preference never takes over an existing owner's work.
                    if let Route::Choose(choices) = &mut routing {
                        choices.sort_by_key(|(agent, _)| *agent != provider);
                        preview.push(format!("Sua preferência por {} aparece primeiro quando disponível. Escolha uma conversa.", provider.name()));
                    }
                }
                if let Route::Suggest(_, reason) = &mut routing { reason.push_str(&format!(" · {known}")); }
            }
            match routing {
                Route::Hold(reason) => { self.answer(Reply { summary: reason, details: preview }, true); return; }
                Route::Choose(choices) => {
                    self.answer(Reply { summary: "Qual destas conversas? O pedido foi preservado.".into(), details: preview }, true);
                    self.st.dialog.choices = choices;
                    return;
                }
                Route::Suggest(target, why) => {
                    self.st.agent_target = Some(target);
                    self.st.dialog.automatic = true;
                    self.st.dialog.rationale = why;
                }
            }
        }
        let Some(session) = self.selected_session() else {
            self.answer(Reply::new("Conversa fora do catálogo. Escolha outra sessão."), true);
            return;
        };
        if let Some(who) = assistant::provider(&folded) {
            if who != session.provider {
                self.answer(Reply::new(format!("O pedido cita {} e o destino é {}. Selecione a conversa correta.", who.name(), session.provider.name())), true);
                return;
            }
        }
        let description = assistant::session_label(session);
        if session.provider != Provider::Codex {
            let why = if session.provider == Provider::Antigravity {
                "Sem retomada verificada. É possível abrir o aplicativo e iniciar outra conversa com um resumo que você autorizar."
            } else { "Sem canal autorizado para instruções nesta conversa. Abra o Claude Code para prosseguir." };
            preview.insert(0, description);
            self.answer(Reply { summary: why.into(), details: preview }, true);
            return;
        }
        if !self.st.cfg.ai.execution || !self.st.cfg.home.sessions || self.st.command_pending {
            self.answer(Reply { summary: "Envio indisponível. Verifique os comandos em IA ou aguarde o envio atual.".into(), details: preview }, true);
            return;
        }
        let task = self.st.team_task.as_ref().and_then(|id| self.st.team.tasks.iter().find(|t| &t.id == id)).cloned();
        if self.st.cfg.ai.unconfirmed_sessions.contains(&session.id) {
            let id = session.id.clone();
            self.check_delivery(&id);
            return;
        }
        let restriction = assistant::words(assistant::request(&outgoing));
        let urgent = restriction.starts_with("nao publique") || restriction.starts_with("nao faca deploy");
        let resume = folded.split_whitespace().any(|w| matches!(w, "continue" | "retome" | "continuar" | "retomar"));
        if !urgent && (resume || plan.is_some()) {
            if let Some(reason) = self.st.team_task.as_deref().and_then(|id| self.task_hold(id)) {
                self.answer(Reply { summary: reason, details: preview }, true);
                return;
            }
            if session.status.open_turn() {
                self.answer(Reply { summary: "A sessão indica trabalho ou decisão pendente. Preservada sem reinício.".into(), details: preview }, true);
                return;
            }
        }
        let mode = if tests_only(&restriction) && !input.contains('?') && plan.is_none() {
            if let Some(reason) = self.st.team_task.as_deref().and_then(|id| self.task_hold(id)) {
                self.answer(Reply { summary: reason, details: preview }, true);
                return;
            }
            Dispatch::TestsOnly
        } else if urgent || session.status.running() { Dispatch::Guide } else { Dispatch::Start };
        let request = Confirmation {
            target: (session.provider, session.id.clone()), title: session.title.clone(), project: session.project.clone(),
            outgoing: outgoing.clone(), is_plan: plan.is_some(), mode, cli: self.st.cfg.ai.codex_cli.clone(),
            task: task.clone(), text: input.clone(), expires: Instant::now() + Duration::from_secs(90),
        };
        let mut reply = Reply::new("Revise o envio ao Codex. Nenhuma ação autorizada por voz.")
            .line(description).line(self.st.dialog.rationale.clone());
        if self.st.agent_sessions.sessions.iter().any(|other| other.provider == session.provider && other.id != session.id
            && other.project == session.project && other.display_title() == session.display_title()) {
            reply.details.push(format!("Há conversas homônimas. Destino selecionado termina em {}.",
                session.id.get(session.id.len().saturating_sub(8)..).unwrap_or("—")));
        }
        if mode == Dispatch::Guide {
            reply.details.push("Esta orientação só será enviada se houver turno ativo. A aplicação da restrição ainda não foi confirmada.".into());
        } else if mode == Dispatch::TestsOnly {
            reply.details.push("Se houver turno ativo, vou orientar o agente. Se estiver ocioso, iniciarei apenas os testes. Publicação proibida nos dois casos.".into());
        }
        if let Some(t) = task { reply.details.push(format!("Inclui o título da tarefa “{}”.", t.title)); }
        reply.details.push(outgoing);
        reply.details.extend(preview);
        reply.details.push("Somente esta instrução e o contexto indicado. Os controles do agente permanecem válidos.".into());
        // The review text must never be spoken automatically.
        self.answer(reply, false);
        self.st.dialog.confirm = Some(request);
    }

    pub fn confirm_agent(&mut self) {
        let Some(expected) = self.st.dialog.confirm.take() else { return };
        let task = self.st.team_task.as_ref().and_then(|id| self.st.team.tasks.iter().find(|t| &t.id == id));
        if !self.st.dialog.open || self.st.dialog.index != 0 || Instant::now() >= expected.expires
            || self.st.agent_target.as_ref() != Some(&expected.target)
            || self.selected_session().is_none_or(|s| s.project != expected.project || s.title != expected.title)
            || self.st.draft(Field::AgentCommand).trim() != expected.text || task != expected.task.as_ref()
            || self.st.cfg.ai.codex_cli != expected.cli
            || !self.st.cfg.ai.execution || !self.st.cfg.home.sessions || self.st.command_pending
        {
            self.answer(Reply::new("O texto, destino ou contexto mudou ou a confirmação expirou. Revise novamente."), false);
            return;
        }
        if expected.is_plan && self.st.team_task.as_deref().and_then(|id| self.task_hold(id)).is_some() {
            self.answer(Reply::new("A tarefa ou sua dependência requer nova conferência."), false);
            return;
        }
        let mut tracking = None;
        if expected.is_plan {
            let Some(plan) = self.st.dialog.mission.clone() else { return };
            if plan.original() != expected.text || plan.execution_instruction() != expected.outgoing { return; }
            self.query_generation = self.query_generation.wrapping_add(1);
            let key = format!("{}-{}", expected.target.1, self.query_generation);
            let delivery = match plan.reviewer {
                Some(reviewer) => plan.delivery(&key, expected.target.0, reviewer),
                None => mission::Delivery::new(&key, expected.target.0, None),
            };
            let Ok(mut delivery) = delivery else {
                self.answer(Reply::new("Não consegui vincular o executor à missão. Nada enviado."), false);
                return;
            };
            if delivery.mark_sent() != Ok(mission::Update::Applied) { return; }
            tracking = Some(MissionTrack { plan, delivery, thread: expected.target.1.clone(), turn: None, manual_receipt: None, status: "Aguardando confirmação do executor.".into() });
        }
        self.st.dialog.dismiss();
        self.send_agent_command(&expected.outgoing, expected.mode);
        if self.st.command_pending {
            self.st.dialog.mission_sending = expected.is_plan;
            self.st.dialog.urgent = matches!(expected.mode, Dispatch::Guide | Dispatch::TestsOnly);
            if let Some(track) = tracking {
                self.st.dialog.mission_status = track.status.clone();
                self.st.dialog.tracking.push_front(track);
                self.st.dialog.tracking.truncate(16);
            }
            self.st.drafts.remove(&Field::AgentCommand);
            if self.st.dialog.automatic {
                self.st.agent_target = None;
                self.st.dialog.automatic = false;
            }
            self.dirty |= topic::EDIT;
        }
    }
}

fn tests_only(text: &str) -> bool {
    matches!(text, "nao publique so rode os testes" | "nao publique apenas rode os testes"
        | "nao publique apenas execute os testes" | "nao faca deploy so rode os testes")
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_prohibition_alone_never_authorizes_starting_work() {
        assert!(super::tests_only(&smooth_core::assistant::words("Não publique. Só rode os testes.")));
        assert!(!super::tests_only("nao publique"));
        assert!(!super::tests_only("nao publique so rode os testes e envie"));
    }

    use super::*;

    #[test]
    fn delayed_notice_preserves_decision_and_current_page() {
        let mut d = Dialog::default();
        d.show(Reply::new("Qual conversa?"));
        d.page = 2;
        d.choices.push((Provider::Codex, "opção".into()));
        for n in 0..20 { d.receive(Reply::new(n.to_string())); }
        assert_eq!(d.history.len(), 16);
        assert_eq!(d.history[0].summary, "Qual conversa?");
        assert_eq!(d.history[1].summary, "19");
        assert_eq!(d.page, 2);
        assert_eq!(d.choices.len(), 1);
        d.index = 15;
        let selected = d.history[d.index].clone();
        d.receive(Reply::new("nova atualização"));
        assert_eq!(d.history[d.index], selected);
        assert_eq!(d.history.len(), 16);
    }

    #[test]
    fn notice_does_not_cancel_a_different_source_read_or_resurrect_controls() {
        let mut d = Dialog::default();
        d.pending_query = Some((7, "pendências".into()));
        d.health_question = Some((8, "uso de ram".into()));
        d.receive(Reply::new("aviso"));
        assert_eq!(d.health_question.as_ref().unwrap().0, 8);
        assert_eq!(d.pending_query.as_ref().unwrap().0, 7);
        d.check_receipt = Some("destino".into());
        let revision = d.revision;
        d.show(Reply::new("resposta"));
        assert!(d.check_receipt.is_none() && d.pending_query.is_none() && d.health_question.is_none() && d.revision != revision);
    }
}
