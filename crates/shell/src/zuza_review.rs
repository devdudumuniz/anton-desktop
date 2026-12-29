//! Two distinct permissions: a one-shot continuation for this connection, or a fresh
//! confirmation for a previously observed result. Only the source identifiers survive.
use super::*;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Reviewer {
    pub from: Session,
    pub to: Session,
    pub binding: Binding,
}

impl Reviewer {
    pub fn description(&self) -> String {
        format!("Revisão · {} · {} · sessão {} · vínculo {}", self.binding.provider.name(),
            self.to.title, self.to.id, self.binding.native_id)
    }

    fn available(&self, z: &Workspace) -> bool {
        self.from.status == "active" && self.to.status == "active" && !self.binding.in_turn
            && z.rows.contains(&self.to) && z.parent(&self.to) == Some(&self.from)
    }

    fn matches_source(&self, z: &Workspace, r: &ZuzaReceipt) -> bool {
        !r.forwarded && r.review_of.is_none() && r.notice_of.is_none() && z.holds(r) && self.available(z)
            && r.from_session_id == self.from.id && r.to_session_id != self.to.id
            && r.reviewer == Some(self.binding.provider)
            && r.native_target.as_ref().is_some_and(|(p, id)| *p != self.binding.provider
                && !id.eq_ignore_ascii_case(&self.binding.native_id))
    }
}

pub(super) struct Grant {
    pub key: String,
    executor: Session,
    reviewer: Reviewer,
    expires: Instant,
}

impl Grant {
    pub fn new(key: &str, executor: &Session, reviewer: Reviewer) -> Self {
        Self { key: key.into(), executor: executor.clone(), reviewer,
            expires: Instant::now() + Duration::from_secs(8 * 3600) }
    }
}

impl Workspace {
    pub(super) fn reviewer(&self, from: &Session, to: &Session, executor: &Binding,
        requested: Option<Provider>) -> Option<&Reviewer> {
        self.nominated.as_ref().filter(|next| next.available(self) && next.from == *from
            && next.to.id != to.id && next.binding.provider != executor.provider
            && !next.binding.native_id.eq_ignore_ascii_case(&executor.native_id)
            && requested.is_none_or(|p| p == next.binding.provider))
    }

    pub(super) fn grant_for(&self, source: &ZuzaReceipt) -> Option<Reviewer> {
        let grant = self.grants.iter().find(|g| g.key == source.correlation_id)?;
        (Instant::now() < grant.expires && grant.executor.id == source.to_session_id
            && self.rows.contains(&grant.executor) && grant.reviewer.matches_source(self, source))
            .then(|| grant.reviewer.clone())
    }

    pub(super) fn retire(&mut self, source: &ZuzaReceipt) {
        self.grants.retain(|g| g.key != source.correlation_id);
    }

    pub fn is_reviewer(&self) -> bool {
        self.nominated.as_ref().is_some_and(|next| Some(&next.to.id) == self.target.as_ref())
    }

    fn current_reviewer(&self) -> Option<Reviewer> {
        let to = self.selected()?;
        let reviewer = Reviewer { from: self.parent(to)?.clone(), to: to.clone(), binding: self.executor()?.clone() };
        reviewer.available(self).then_some(reviewer)
    }
}

impl Review {
    pub fn has_pair(&self) -> bool { !self.blocked && self.pair.is_some() }
    pub fn resuming(&self) -> bool { self.ready.is_some() }
    pub fn notifying(&self) -> bool { self.ready.as_ref().is_some_and(|r| r.sha.is_none()) }
}

impl App {
    pub(super) fn nominate_reviewer(&mut self) {
        let z = &mut self.st.zuza;
        if z.is_reviewer() {
            z.nominated = None;
            self.answer(Reply::new("Revisor desmarcado para o próximo plano. As missões já confirmadas continuam."), false);
            return;
        }
        let Some(reviewer) = z.current_reviewer() else {
            self.answer(Reply::new("Confira o vínculo de uma sessão ativa e sem turno em curso em “Ver agente”."), false);
            return;
        };
        let reply = Reply::new("Agora escolha o executor da mesma colaboração e confira o vínculo dele.")
            .line(reviewer.description()).line("A seleção sozinha não inicia nem autoriza revisão.");
        z.nominated = Some(reviewer);
        self.answer(reply, false);
    }

    pub(crate) fn review_queue(&mut self) {
        let z = &self.st.zuza;
        let mut details: Vec<_> = self.st.cfg.ai.zuza_reviews.iter().filter(|r| z.holds(&r.source))
            .map(|r| format!("{} · {} · entrega {} · {} · {}", r.source.project_key,
                r.source.reviewer.map_or("Revisor", Provider::name), r.source.delivery_id,
                r.sha.as_deref().unwrap_or("aviso de falha"),
                if r.attempt.is_some() { "confira o recebimento" } else if z.grant_for(&r.source).is_some() {
                    "autorizado, aguardando destino"
                } else { "aguardando confirmação" })).collect();
        let count = details.len();
        if count > 0 {
            details.push("Escolha o revisor, use “Ver agente” e escreva “Revisar entrega” ou “Notificar falha”. Se houver várias, acrescente o ID da entrega.".into());
        }
        let summary = if z.connected() && !z.project.is_empty() {
            format!("{count} pedido(s) pendentes para revisores neste projeto.")
        } else { "Conecte o Zuza e carregue o projeto para consultar as revisões.".into() };
        self.answer(Reply { summary, details }, false);
    }

    pub(crate) fn stop_followup(&mut self) {
        let z = &mut self.st.zuza;
        let count = z.grants.len();
        z.grants.clear();
        let summary = format!("{count} autorização(ões) futuras retiradas desta conexão. Pedidos já em envio ou em execução continuam.");
        self.answer(Reply::new(summary), true);
    }

    pub(super) fn prepare_pending_review(&mut self, text: &str) -> bool {
        let raw = assistant::request(text).trim().to_lowercase();
        let (prefix, failure) = if raw == "revisar entrega" || raw.starts_with("revisar entrega ") { ("revisar entrega", false) }
            else if raw == "notificar falha" || raw.starts_with("notificar falha ") { ("notificar falha", true) }
            else { return false };
        let id = raw[prefix.len()..].trim();
        if !id.is_empty() && !uuid(id) {
            self.answer(Reply::new("Informe o ID de entrega completo. Consulte “Revisões pendentes”."), false);
            return true;
        }
        let z = &self.st.zuza;
        let Some(next) = z.current_reviewer() else {
            self.answer(Reply::new("Selecione a sessão revisora e confira o vínculo ocioso em “Ver agente”."), false);
            return true;
        };
        let mut choices = self.st.cfg.ai.zuza_reviews.iter().filter(|r| r.attempt.is_none()
            && z.grant_for(&r.source).is_none() && next.matches_source(z, &r.source)
            && r.sha.is_none() == failure && (id.is_empty() || r.source.delivery_id.eq_ignore_ascii_case(id)));
        let (Some(ready), None) = (choices.next().cloned(), choices.next()) else {
            self.answer(Reply::new("Não encontrei uma única entrega para este revisor. Confira “Revisões pendentes”."), false);
            return true;
        };
        let reply = Reply::new(if failure { "Confirme o aviso de falha ao revisor. Não será solicitada execução." }
            else { "Confirme a revisão deste commit, sem modificar nem publicar." })
            .line(next.description()).line(format!("Projeto {} · origem {} · executor {}", z.project, next.from.id, ready.source.to_session_id))
            .line(format!("Entrega {} · resultado {}", ready.source.delivery_id, ready.message_id))
            .line(match &ready.sha {
                Some(sha) => format!("Somente a referência e o commit {sha}."),
                None => "Somente a referência e o aviso fixo de falha ou bloqueio, sem detalhes.".into(),
            });
        self.query_generation = self.query_generation.wrapping_add(1);
        let review = Review { nonce: self.query_generation, blocked: false, pending_attempt: None, generation: z.generation,
            from: next.from, to: next.to, binding: Some(next.binding), text: text.into(), outgoing: String::new(),
            source: None, reviewer: None, ready: Some(ready), pair: None, expires: Instant::now() + Duration::from_secs(90) };
        self.answer(reply, false);
        self.st.dialog.zuza_review = Some(review);
        true
    }

    pub(super) fn review_available(&self, ready: &PendingReview, next: &Reviewer) -> bool {
        let z = &self.st.zuza;
        let ai = &self.st.cfg.ai;
        !(ready.attempt.is_some() || !ai.execution || !self.can_show_summary() || !z.connected() || z.observing
            || z.sending || z.loading || z.verifying || self.st.command_pending
            || !next.matches_source(z, &ready.source) || !ai.zuza_reviews.contains(ready)
            || z.locked(&ai.zuza_pending, &next.to.id).is_some()
            || ai.zuza_receipts.iter().any(|r| (r.tenant_id == z.tenant && r.to_session_id == next.to.id)
                || r.native_target.as_ref().is_some_and(|(p, id)| *p == next.binding.provider
                    && id.eq_ignore_ascii_case(&next.binding.native_id)))
            || (next.binding.provider == Provider::Codex && ai.unconfirmed_sessions.iter()
                .any(|id| id.eq_ignore_ascii_case(&next.binding.native_id))))
    }

    pub(super) fn resume_authorized_review(&mut self) -> bool {
        self.st.zuza.grants.retain(|g| g.expires > Instant::now());
        if self.st.zuza.grants.is_empty() { return false; }
        let next = self.st.cfg.ai.zuza_reviews.iter().find_map(|r| {
            let target = self.st.zuza.grant_for(&r.source)?;
            self.review_available(r, &target).then(|| (r.clone(), target))
        });
        if let Some((r, target)) = next { self.begin_review(r, target); }
        self.st.zuza.sending
    }

    pub(super) fn begin_review(&mut self, mut ready: PendingReview, next: Reviewer) {
        let z = &self.st.zuza;
        let Some(c) = z.connection.clone() else { return };
        if !self.review_available(&ready, &next) {
            self.zuza_reply("Revisão não enviada. Confira o destino, a permissão e os recibos pendentes.".into());
            return;
        }
        let Some(key) = new_key() else {
            self.zuza_reply("Não consegui identificar a tentativa. A revisão permanece pendente.".into());
            return;
        };
        let lock = format!("{}:{key}", z.pending_key(&next.to.id));
        let tenant = z.tenant.clone();
        let generation = z.generation;
        // Save the result IDs and exact attempt together. Never grant authority on reload.
        self.set(|cfg| {
            for q in &mut cfg.ai.zuza_reviews {
                if *q == ready { q.attempt = Some(lock.clone()); }
            }
            cfg.ai.zuza_pending.push(lock.clone());
        });
        self.save();
        if self.unsaved.config {
            self.set(|cfg| {
                cfg.ai.zuza_pending.retain(|k| k != &lock);
                for q in &mut cfg.ai.zuza_reviews {
                    if q.attempt.as_ref() == Some(&lock) { q.attempt = None; }
                }
            });
            self.zuza_reply("Não foi possível salvar a reserva da revisão. Nada enviado.".into());
            return;
        }
        ready.attempt = Some(lock.clone());
        self.st.zuza.retire(&ready.source);
        self.st.dialog.zuza_results.retain(|r| r.id != ready.message_id);
        let cancel = Arc::new(AtomicBool::new(false));
        self.st.zuza.sending = true;
        self.st.zuza.send_cancel = Some(cancel.clone());
        self.st.command_status = "Conferindo a entrega e o revisor antes do envio…".into();
        let link = self.link.clone();
        util::thread("anton-zuza-review", move || {
            let result = match &ready.sha {
                Some(sha) => {
                    let evidence = ResultEvidence::Delivery { message_id: ready.message_id.clone(), sha: sha.clone() };
                    zuza_delivery::send_review(&c, &tenant, &next.from, &next.to, &key,
                        &ready.source, &evidence, Some(&next.binding), &cancel)
                }
                None => zuza_delivery::notify_failure(&c, &tenant, &next.from, &next.to, &key,
                    &ready.source, &ready.message_id, Some(&next.binding), &cancel),
            }.map(|mut r| { r.forwarded = true; r });
            link.send(Msg::Zuza(generation, Event::Reviewed(lock, ready, result)));
        });
    }

    pub(super) fn review_delivered(&mut self, lock: String, ready: PendingReview, result: Result<ZuzaReceipt, SendError>, current: bool) {
        if current {
            self.st.zuza.sending = false;
            self.st.zuza.send_cancel = None;
        }
        if ready.attempt.as_ref() != Some(&lock) || !self.st.cfg.ai.zuza_pending.contains(&lock)
            || !self.st.cfg.ai.zuza_reviews.contains(&ready) { return; }
        let needs_attention = result.is_err();
        let reply = match result {
            Ok(r) => {
                let reply = Reply::new(if ready.sha.is_some() { "O Zuza aceitou o pedido de revisão. Ainda sem parecer." }
                    else { "O Zuza aceitou o aviso de falha. Incorporação ainda pendente." })
                    .line(format!("{} · revisor {} · entrega {} · {}", r.project_key, r.to_session_id, r.delivery_id,
                        ready.sha.as_deref().unwrap_or("aviso de falha")));
                self.set(|cfg| {
                    cfg.ai.zuza_pending.retain(|k| k != &lock);
                    cfg.ai.zuza_reviews.retain(|r| r != &ready);
                    if !cfg.ai.zuza_receipts.contains(&r) { cfg.ai.zuza_receipts.push(r); }
                });
                reply
            }
            Err(SendError::Refused(reason)) => {
                self.set(|cfg| {
                    cfg.ai.zuza_pending.retain(|k| k != &lock);
                    for q in &mut cfg.ai.zuza_reviews {
                        if *q == ready { q.attempt = None; }
                    }
                });
                Reply::new("Envio ao revisor recusado. Continua pendente de confirmação.").line(reason)
            }
            Err(SendError::Uncertain(reason)) => {
                if !current { return; }
                self.background_reply(Reply::new("Entrega ao revisor incerta. Confira o destino antes de repetir.").line(reason));
                return;
            }
        };
        self.save();
        if !current { return; }
        if self.unsaved.config {
            self.background_reply(reply.line("Falha de gravação. O bloqueio da tentativa pode voltar após reiniciar."));
        } else { self.agent_notice(reply, needs_attention); }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn setup() -> (Workspace, ZuzaReceipt, Reviewer) {
        let row = |id: &str, parent: Option<&str>| Session {
            id: id.into(), project: "Caderno".into(), parent: parent.map(str::to_owned),
            title: id.into(), agent: "Zuza".into(), status: "active".into(),
        };
        let origin = row("root", None);
        let executor = row("do", Some("root"));
        let to = row("verify", Some("root"));
        let reviewer = Reviewer {
            from: origin.clone(), to: to.clone(),
            binding: Binding { provider: Provider::Claude, native_id: "b".into(), in_turn: false, usage: None },
        };
        let receipt = ZuzaReceipt {
            tenant_id: "team".into(), project_key: "Caderno".into(),
            from_session_id: "root".into(), to_session_id: "do".into(),
            message_id: "request".into(), correlation_id: "attempt".into(), delivery_id: "delivery".into(),
            native_target: Some((Provider::Codex, "a".into())), reviewer: Some(Provider::Claude),
            forwarded: false, review_of: None, notice_of: None,
        };
        let mut z = Workspace::default();
        z.tenant = receipt.tenant_id.clone();
        z.project = receipt.project_key.clone();
        z.nominated = Some(reviewer.clone());
        z.grants.push(Grant::new("attempt", &executor, reviewer.clone()));
        z.rows = vec![origin, executor, to];
        (z, receipt, reviewer)
    }

    #[test]
    fn unrelated_result_never_claims_this_grant_and_exact_result_claims_only_once() {
        let (mut z, mut receipt, reviewer) = setup();
        receipt.correlation_id = "other".into();
        assert!(z.grant_for(&receipt).is_none());
        receipt.correlation_id = "attempt".into();
        assert_eq!(z.grant_for(&receipt), Some(reviewer.clone()));
        assert_eq!(z.grant_for(&receipt), Some(reviewer));
        z.retire(&receipt);
        assert!(z.grant_for(&receipt).is_none());
    }

    #[test]
    fn expired_authorization_and_reloaded_workspace_cannot_dispatch() {
        let (mut z, receipt, _) = setup();
        z.grants[0].expires = Instant::now();
        assert!(z.grant_for(&receipt).is_none());
        assert!(Workspace::default().grant_for(&receipt).is_none());
    }

    #[test]
    fn wrong_executor_or_project_cannot_use_the_approval() {
        let (z, mut r, reviewer) = setup();
        r.native_target = Some((Provider::Claude, "different".into()));
        assert!(!reviewer.matches_source(&z, &r));
        r.native_target = Some((Provider::Codex, "b".into()));
        assert!(!reviewer.matches_source(&z, &r));
        r.native_target = Some((Provider::Codex, "a".into()));
        r.project_key = "Outro".into();
        assert!(!reviewer.matches_source(&z, &r));
        r.project_key = z.project.clone();
        r.tenant_id = "other".into();
        assert!(!reviewer.matches_source(&z, &r));
    }

    #[test]
    fn no_review_of_review_notice_or_handoff() {
        let (z, mut r, reviewer) = setup();
        r.review_of = Some(("other".into(), "a".repeat(40)));
        assert!(!reviewer.matches_source(&z, &r));
        r.review_of = None;
        r.notice_of = Some("other".into());
        assert!(!reviewer.matches_source(&z, &r));
        r.notice_of = None;
        r.forwarded = true;
        assert!(!reviewer.matches_source(&z, &r));
    }

    #[test]
    fn nomination_never_replaces_an_explicit_reviewer_or_targets_a_busy_one() {
        let (mut z, _, reviewer) = setup();
        let binding = Binding { provider: Provider::Codex, native_id: "a".into(), in_turn: false, usage: None };
        assert_eq!(z.reviewer(&z.rows[0], &z.rows[1], &binding, None), Some(&reviewer));
        assert!(z.reviewer(&z.rows[0], &z.rows[1], &binding, Some(Provider::Antigravity)).is_none());
        z.nominated.as_mut().unwrap().binding.in_turn = true;
        assert!(z.reviewer(&z.rows[0], &z.rows[1], &binding, None).is_none());
    }
}
