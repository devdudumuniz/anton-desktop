//! Stop one explicitly chosen turn. Never infer a cancellation target from recency.
use crate::app::App;
use crate::jobs::Msg;
use crate::views::topic;
use smooth_core::assistant::Reply;
use smooth_core::sessions::Provider;
use smooth_platform::agent_control::{self, InterruptOutcome, TurnObservation, TurnState};
use smooth_platform::util;
use std::path::Path;
use std::time::{Duration, Instant};

pub struct Review {
    pub nonce: u64,
    pub turn: String,
    thread: String,
    project: String,
    title: String,
    cli: String,
    expires: Instant,
}

impl App {
    fn may_interrupt(&self, review: &Review) -> bool {
        self.can_show_summary() && self.st.cfg.home.sessions && self.st.cfg.ai.execution
            && self.st.cfg.ai.codex_cli == review.cli && !self.st.command_pending
            && !self.st.dialog.automatic && Instant::now() < review.expires
            && self.selected_session().is_some_and(|s| s.provider == Provider::Codex
                && s.id == review.thread && s.project == review.project && s.title == review.title)
    }

    pub fn prepare_interrupt(&mut self) {
        let Some(s) = self.selected_session().filter(|s| s.provider == Provider::Codex && !self.st.dialog.automatic) else {
            self.answer(Reply::new("Selecione manualmente a conversa do Codex. Só posso verificar a interrupção de um turno nesse canal."), true);
            return;
        };
        let nonce = self.query_generation.wrapping_add(1);
        let review = Review {
            nonce, thread: s.id.clone(), project: s.project.clone(), title: s.title.clone(),
            cli: self.st.cfg.ai.codex_cli.clone(), turn: String::new(),
            expires: Instant::now() + Duration::from_secs(60),
        };
        if !self.may_interrupt(&review) || review.cli.is_empty() {
            self.answer(Reply::new("Verifique o canal de execução e aguarde o envio atual. Nenhum cancelamento foi enviado."), true);
            return;
        }
        if self.st.cfg.ai.unconfirmed_sessions.contains(&review.thread) {
            self.check_delivery(&review.thread);
            return;
        }
        let thread = review.thread.clone();
        let cli = review.cli.clone();
        self.query_generation = nonce;
        self.answer(Reply::new("Consultando o turno ativo. Nenhuma interrupção enviada."), false);
        self.st.dialog.interrupt = Some(review);
        let link = self.link.clone();
        util::thread("anton-interrupt-check", move || {
            let result = agent_control::observe(Path::new(&cli), &thread, None);
            link.send(Msg::InterruptReview(nonce, result));
        });
    }

    pub fn interrupt_review(&mut self, nonce: u64, result: Result<TurnObservation, String>) {
        if self.st.dialog.interrupt.as_ref().is_none_or(|r| r.nonce != nonce) { return; }
        let Some(mut review) = self.st.dialog.interrupt.take() else { return };
        if !self.may_interrupt(&review) || !self.st.dialog.open || self.st.dialog.index != 0 {
            self.answer(Reply::new("A sessão mudou ou a consulta expirou. Nenhuma interrupção enviada."), false);
            return;
        }
        match result {
            Ok(o) if o.state == TurnState::Running => review.turn = o.turn_id,
            Ok(_) => { self.answer(Reply::new("O turno já encerrou. Nenhum cancelamento enviado."), false); return; }
            Err(reason) => { self.answer(Reply::new("Não confirmei o turno ativo. Nada foi interrompido.").line(reason), false); return; }
        }
        self.answer(Reply::new("Interromper este turno do Codex? Alterações já feitas podem permanecer.")
            .line(format!("{} · {}", review.project, review.title))
            .line(format!("Conversa {}\nTurno {}", review.thread, review.turn))
            .line("Volte para desistir. A checklist e os demais agentes não serão alterados."), false);
        self.st.dialog.interrupt = Some(review);
    }

    pub fn confirm_interrupt(&mut self, nonce: u64) {
        if self.st.dialog.interrupt.as_ref().is_none_or(|r| r.nonce != nonce) { return; }
        let Some(review) = self.st.dialog.interrupt.take() else { return };
        if !self.may_interrupt(&review) || review.turn.is_empty() || !self.st.dialog.open || self.st.dialog.index != 0 {
            self.answer(Reply::new("Confirmação expirada ou destino alterado. Nenhum cancelamento enviado."), false);
            return;
        }
        self.st.dialog.dismiss();
        if !self.reserve_codex(&review.thread) { return; }
        self.st.dialog.discard_delivery = false;
        self.st.command_pending = true;
        self.st.command_status = "Verificando interrupção do turno selecionado…".into();
        self.dirty |= topic::ACTIVITY | topic::VIEW;
        let link = self.link.clone();
        util::thread("anton-interrupt", move || {
            let result = agent_control::interrupt(Path::new(&review.cli), &review.thread, &review.turn);
            link.send(Msg::Interrupted(review.thread, review.turn, result));
        });
    }

    pub fn interrupt_result(&mut self, thread: String, turn: String, result: InterruptOutcome) {
        if !self.st.command_pending { return; }
        self.st.command_pending = false;
        if !matches!(&result, InterruptOutcome::Uncertain(_)) {
            self.set(|c| c.ai.unconfirmed_sessions.retain(|s| s != &thread));
            self.save();
        }
        self.dirty |= topic::ACTIVITY;
        if std::mem::take(&mut self.st.dialog.discard_delivery) || !self.st.cfg.home.sessions || !self.st.cfg.ai.execution { return; }
        let reply = match result {
            InterruptOutcome::ConfirmedInterrupted => Reply::new("O Codex confirmou o estado interrompido neste turno."),
            InterruptOutcome::EndedOtherwise(TurnState::Completed) => Reply::new("O turno terminou. Cancelamento não confirmado."),
            InterruptOutcome::EndedOtherwise(TurnState::Failed) => Reply::new("O turno falhou. Cancelamento não confirmado."),
            InterruptOutcome::EndedOtherwise(TurnState::Interrupted) => Reply::new("O turno já estava interrompido. Nenhum novo cancelamento foi enviado."),
            InterruptOutcome::EndedOtherwise(TurnState::Running) => Reply::new("Não foi possível comprovar a interrupção."),
            InterruptOutcome::Refused(reason) => Reply::new("Interrupção não enviada.").line(reason),
            InterruptOutcome::Uncertain(reason) => Reply::new("Efeito incerto. Confira o turno no Codex antes de tentar novamente.").line(reason),
        }.line(format!("Codex · conversa {thread} · turno {turn}"));
        self.background_reply(reply);
    }
}
