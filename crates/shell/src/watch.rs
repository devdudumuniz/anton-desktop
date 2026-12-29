//! User-requested turn notifications. Only an exact observation can retire a watch.
//! A terminal turn is not evidence that a project was delivered or reviewed.
use crate::app::App;
use crate::jobs::Msg;
use crate::views::topic;
use smooth_core::assistant::{Reply, Watch};
use smooth_core::sessions::{Provider, Status};
use smooth_platform::agent_control::{self, TurnObservation, TurnState};
use smooth_platform::util;

impl App {
    pub fn watch_codex(&mut self) {
        let z = &self.st.zuza;
        if let Some(target) = &z.target {
            let mut matches = self.st.cfg.ai.zuza_receipts.iter().filter(|r| z.holds(r)
                && &r.to_session_id == target && r.native_target.as_ref().is_some_and(|(p, _)| *p == Provider::Codex));
            let reply = match (matches.next(), matches.next()) {
                (Some(r), None) if self.st.cfg.ai.execution && z.connected() =>
                    Reply::new("Já acompanho a resposta desta entrega do Zuza enquanto o projeto estiver conectado.")
                        .line(format!("Sessão {target} · entrega {}", r.delivery_id)),
                _ => Reply::new("Sem uma entrega única do Codex para acompanhar nesta sessão do Zuza. Nenhuma sessão local foi escolhida."),
            };
            self.answer(reply, true);
            return;
        }
        if !self.st.cfg.home.sessions || !self.st.cfg.ai.execution || self.st.cfg.ai.codex_cli.is_empty() {
            self.answer(Reply::new("Para acompanhar um turno, configure o canal do Codex e as sessões locais em IA."), true);
            return;
        }
        if self.watching.is_some() {
            self.answer(Reply::new("Há uma consulta ao Codex em andamento. Aguarde o retorno."), true);
            return;
        }
        let id = if let Some(session) = self.selected_session().filter(|s| s.provider == Provider::Codex) {
            session.id.clone()
        } else {
            let candidates: Vec<_> = self.st.agent_sessions.sessions.iter()
                .filter(|s| s.provider == Provider::Codex && s.status == Status::Working)
                .map(|s| (s.provider, s.id.clone())).collect();
            if candidates.len() != 1 || self.st.agent_target.is_some() {
                self.answer(Reply::new("Selecione a sessão do Codex a acompanhar e peça o aviso novamente."), true);
                self.st.dialog.choices = candidates;
                return;
            }
            candidates[0].1.clone()
        };
        self.start_observation(id, None);
        self.st.command_status = "Verificando o turno ativo no Codex…".into();
        self.dirty |= topic::ACTIVITY;
    }

    pub fn unwatch_codex(&mut self) {
        if self.st.zuza.target.is_some() {
            self.answer(Reply::new("O destino selecionado é do Zuza. Os recibos de entrega continuam disponíveis e os avisos locais foram preservados."), true);
            return;
        }
        let Some(id) = self.selected_session().filter(|s| s.provider == Provider::Codex).map(|s| s.id.clone()) else {
            self.answer(Reply::new("Selecione a conversa do Codex cujos avisos deseja remover."), true);
            return;
        };
        if self.watching.as_ref().is_some_and(|w| w.0 == id) { self.watching = None; }
        self.set(|c| c.ai.watches.retain(|w| w.thread != id));
        self.save();
        let summary = if self.unsaved.config { "Preferências não salvas. O aviso pode voltar na próxima inicialização." }
            else { "Sem avisos para essa conversa. A tarefa continua." };
        self.answer(Reply::new(summary), true);
    }

    fn start_observation(&mut self, thread: String, turn: Option<String>) {
        let cli = std::path::PathBuf::from(&self.st.cfg.ai.codex_cli);
        let link = self.link.clone();
        self.query_generation = self.query_generation.wrapping_add(1);
        let generation = self.query_generation;
        self.watching = Some((thread.clone(), turn.clone(), generation));
        util::thread("anton-watch", move || {
            let result = agent_control::observe(&cli, &thread, turn.as_deref());
            link.send(Msg::Watch(thread, turn, generation, result));
        });
    }

    pub fn poll_watch(&mut self) {
        let ai = &self.st.cfg.ai;
        if !self.can_show_summary() || !ai.execution || !self.st.cfg.home.sessions || self.watching.is_some() || ai.watches.is_empty() { return; }
        let watch = ai.watches[self.watch_cursor % ai.watches.len()].clone();
        self.watch_cursor = self.watch_cursor.wrapping_add(1);
        self.start_observation(watch.thread, Some(watch.turn));
    }

    pub fn observed_turn(&mut self, thread: String, turn: Option<String>, generation: u64, result: Result<TurnObservation, String>) {
        if self.watching.as_ref().is_none_or(|(t, i, g)| *g != generation || *t != thread || *i != turn) { return; }
        self.watching = None;
        if !self.st.cfg.ai.execution || !self.st.cfg.home.sessions || !self.can_show_summary() { return; }
        let observation = match result {
            Ok(o) => o,
            Err(error) if turn.is_none() => {
                self.answer(Reply::new("O Codex não confirmou um turno ativo. Não criei o aviso.").line(error), true);
                return;
            }
            Err(_) => {
                self.st.command_status = "Acompanhamento do Codex sem atualização. Vou consultar o mesmo turno novamente.".into();
                self.dirty |= topic::ACTIVITY;
                return;
            }
        };
        let id = observation.turn_id;
        let registered = self.st.cfg.ai.watches.iter().any(|w| w.thread == thread && w.turn == id);
        let label = format!("Codex · {} · turno {}", thread.get(..8).unwrap_or(&thread), id);
        if turn.is_none() {
            if observation.state != TurnState::Running {
                self.answer(Reply::new("O turno não está em andamento. Nenhum aviso criado."), true);
                return;
            }
            if !registered {
                self.set(|c| c.ai.watches.push(Watch { thread, turn: id, requested: util::now() }));
                self.save();
            }
            let summary = if self.unsaved.config { "Aviso em memória. Falha ao salvar a preferência." }
                else if registered { "Este turno já está em acompanhamento." }
                else { "Aviso ativado para o fim deste turno. Acompanhar não altera a tarefa." };
            self.answer(Reply::new(summary).line(label), true);
            return;
        }
        if !registered || turn.as_deref() != Some(id.as_str()) { return; }
        let summary = match observation.state {
            TurnState::Running => {
                self.st.dialog.observe_mission(&thread, &id, "O Codex confirmou que o turno está em execução.", true);
                return;
            }
            TurnState::Completed => "O turno do Codex terminou. O resultado da tarefa precisa ser conferido.",
            TurnState::Failed => "O Codex informou falha no turno acompanhado.",
            TurnState::Interrupted => "O turno acompanhado foi interrompido.",
        };
        // Claim before display, suppress duplicates after restart. A crash between persistence
        // and UI display can lose the notice; there is no transactional Windows display receipt.
        let old = self.st.cfg.ai.watches.clone();
        self.set(|c| c.ai.watches.retain(|w| w.thread != thread || w.turn != id));
        self.save();
        if self.unsaved.config {
            self.set(|c| c.ai.watches = old);
            self.st.command_status = "Falha ao salvar o estado do aviso. Nova consulta pendente.".into();
            self.dirty |= topic::ACTIVITY;
            return;
        }
        self.st.dialog.observe_mission(&thread, &id, summary, false);
        let reply = Reply::new(summary).line(label);
        self.agent_notice(reply, observation.state != TurnState::Completed);
    }
}
