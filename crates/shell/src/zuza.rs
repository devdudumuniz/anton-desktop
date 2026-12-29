//! One user-paired Zuza device session, held in memory. Only metadata receipts are durable.
use crate::app::App;
use crate::jobs::Msg;
use crate::state::{Field, What};
use crate::views::topic;
use smooth_core::assistant::{self, Reply, ZuzaReceipt};
use smooth_core::sessions::{uuid, Provider};
use smooth_core::mission::{self, Handoff, ReviewScope};
use smooth_platform::zuza::binding::{self, Binding};
use smooth_platform::zuza_tasks;
use smooth_platform::{util, zuza::{self, Connection, Session}, zuza_delivery::{self, Progress, SendError}};
use std::sync::{Arc, atomic::{AtomicBool, Ordering}};
use std::time::{Duration, Instant};
use smooth_core::assistant::PendingReview;
use zuza_delivery::ResultEvidence;

#[path = "zuza_review.rs"]
mod review;
use review::{Reviewer, Grant};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    Pair,
    Disconnect,
    Load,
    Browse,
    Page(i32),
    Select(String),
    Verify,
    Nominate,
    LoadTasks,
    ClearTasks,
    Task(String),
    ClearTarget,
    Confirm(u64),
    ConfirmPlan(u64),
    Checked(u64),
    Rejected(u64),
    Refresh,
    CheckAttempt,
}
#[derive(PartialEq, Eq)]
enum Decision { Send, Both, Received, Refused }
impl Action {
    pub fn sensitive(&self) -> bool { matches!(self, Self::Confirm(_) | Self::ConfirmPlan(_) | Self::Checked(_) | Self::Rejected(_) | Self::Pair) }
}

pub enum Event {
    Paired(Result<Connection, String>),
    Catalog(String, String, Result<Vec<Session>, String>),
    Executor(String, u64, Result<Binding, String>),
    Tasks(String, String, Result<Vec<zuza_tasks::Task>, String>),
    Delivery(String, String, String, Option<String>, Result<ZuzaReceipt, SendError>),
    Observation(String, Option<u64>, Result<Progress, String>),
    Reviewed(String, PendingReview, Result<ZuzaReceipt, SendError>),
}

#[derive(Default)]
pub struct Workspace {
    connection: Option<Arc<Connection>>,
    cancel: Option<Arc<AtomicBool>>,
    send_cancel: Option<Arc<AtomicBool>>,
    generation: u64,
    pub tenant: String,
    pub project: String,
    pub rows: Vec<Session>,
    pub page: usize,
    pub target: Option<String>,
    pub status: String,
    pub loading: bool,
    pub sending: bool,
    pub observing: bool,
    pub verifying: bool,
    pub reading_tasks: bool,
    pub tasks: Vec<zuza_tasks::Task>,
    pub task_read_at: Option<Instant>,
    workspace: String,
    verified: Option<(String, Binding, Instant)>,
    nominated: Option<Reviewer>,
    grants: Vec<Grant>,
    cursor: usize,
}

impl Drop for Workspace {
    fn drop(&mut self) {
        if let Some(cancel) = self.cancel.take() { cancel.store(true, Ordering::Release); }
        if let Some(cancel) = self.send_cancel.take() { cancel.store(true, Ordering::Release); }
        if let Some(connection) = self.connection.take() { connection.close(); }
    }
}

pub struct Review {
    pub nonce: u64,
    pub blocked: bool,
    pub pending_attempt: Option<String>,
    generation: u64,
    from: Session,
    to: Session,
    binding: Option<Binding>,
    text: String,
    outgoing: String,
    source: Option<String>,
    reviewer: Option<Provider>,
    pair: Option<Reviewer>,
    ready: Option<PendingReview>,
    expires: Instant,
}

pub struct Reported {
    receipt: ZuzaReceipt,
    id: String,
    summary: String,
}

impl Reported {
    fn eligible(&self, z: &Workspace, from: &Session, to: &Session, request: Handoff) -> bool {
        let r = &self.receipt;
        !r.forwarded && z.holds(r) && r.from_session_id == from.id && r.to_session_id != to.id
            && r.native_target.as_ref().is_some_and(|(p, _)| *p == request.source)
            && r.reviewer.is_none_or(|reviewer| reviewer == request.target)
    }
}

impl Workspace {
    pub fn clear_tasks(&mut self) {
        self.tasks.clear();
        self.task_read_at = None;
        self.workspace.clear();
    }

    pub fn task_age(&self) -> String {
        match self.task_read_at.map(|at| at.elapsed().as_secs() / 60) {
            None => "Sem consulta".into(),
            Some(0) => "agora".into(),
            Some(n @ 1..=4) => format!("há {n} min"),
            Some(n) => format!("há {n} min · atualize em IA"),
        }
    }
    pub fn connected(&self) -> bool { self.connection.is_some() }
    pub fn pairing(&self) -> bool { self.cancel.is_some() }
    pub fn selected(&self) -> Option<&Session> {
        let id = self.target.as_ref()?;
        self.rows.iter().find(|s| &s.id == id)
    }
    pub fn executor(&self) -> Option<&Binding> {
        let (id, binding, verified) = self.verified.as_ref()?;
        if self.target.as_ref() != Some(id) || verified.elapsed() >= Duration::from_secs(90) { return None; }
        Some(binding)
    }
    fn parent(&self, to: &Session) -> Option<&Session> {
        if to.project != self.project { return None; }
        let source = to.parent.as_deref()?;
        self.rows.iter().find(|s| s.id == source && s.project == to.project && s.id != to.id)
    }
    fn pending_key(&self, to: &str) -> String { format!("{}:{to}", self.tenant) }
    pub fn has_attempt(&self, pending: &[String]) -> bool {
        self.target.as_ref().is_some_and(|id| self.locked(pending, id).is_some())
    }
    fn locked<'a>(&self, pending: &'a [String], to: &str) -> Option<&'a String> {
        let prefix = self.pending_key(to);
        pending.iter().find(|entry| *entry == &prefix || entry.strip_prefix(prefix.as_str()).is_some_and(|rest| rest.starts_with(':')))
    }
    pub fn holds(&self, receipt: &ZuzaReceipt) -> bool {
        self.tenant == receipt.tenant_id && self.project == receipt.project_key &&
            self.rows.iter().any(|s| s.id == receipt.to_session_id
                && self.parent(s).is_some_and(|p| p.id == receipt.from_session_id))
    }
}

fn new_key() -> Option<String> {
    let id = unsafe { windows::Win32::System::Com::CoCreateGuid() }.ok()?;
    let h = format!("{:032x}", id.to_u128());
    Some(format!("{}-{}-{}-{}-{}", &h[..8], &h[8..12], &h[12..16], &h[16..20], &h[20..]))
}

impl App {
    pub fn detach_zuza(&mut self) {
        self.st.drafts.remove(&Field::ZuzaCode);
        self.st.drafts.remove(&Field::ZuzaTenant);
        self.st.drafts.remove(&Field::ZuzaProject);
        self.st.drafts.remove(&Field::ZuzaWorkspace);
        let z = &mut self.st.zuza;
        let generation = z.generation.wrapping_add(1);
        let active = z.connected() || z.pairing();
        let sending = z.sending;
        *z = Workspace::default();
        z.generation = generation;
        if active {
            self.clear_dialog();
            self.st.zuza.status = "Conexão removida deste painel. Para revogar o dispositivo, use o Zuza. As tarefas continuam.".into();
            if sending { self.st.zuza.status.push_str(" Havia um envio em curso. Confira o destino antes de repetir."); }
        }
        self.dirty |= topic::ACTIVITY | topic::VIEW | topic::EDIT;
    }

    pub fn zuza_action(&mut self, action: Action) {
        self.dirty |= topic::ACTIVITY | topic::VIEW;
        match action {
            Action::Pair => {
                if self.st.zuza.connected() || self.st.zuza.pairing() { return; }
                let code = self.st.draft(Field::ZuzaCode).trim().to_owned();
                self.set_field(None);
                self.st.drafts.remove(&Field::ZuzaCode);
                self.dirty |= topic::EDIT;
                let z = &mut self.st.zuza;
                if code.len() > 16 || code.chars().filter(|c| c.is_ascii_alphanumeric()).count() != 8
                    || !code.bytes().all(|b| b.is_ascii_alphanumeric() || b == b' ' || b == b'-') {
                    z.status = "Use o código de oito caracteres gerado em Dispositivos no Zuza.".into();
                    return;
                }
                z.generation = z.generation.wrapping_add(1);
                let generation = z.generation;
                let cancel = Arc::new(AtomicBool::new(false));
                z.cancel = Some(cancel.clone());
                z.status = "Aguardando autorização. Confira e aprove o Anton em Dispositivos no Zuza.".into();
                let link = self.link.clone();
                util::thread("anton-zuza-pair", move || {
                    let result = zuza::pair(code, &cancel);
                    link.send(Msg::Zuza(generation, Event::Paired(result)));
                });
            }
            Action::Disconnect => self.detach_zuza(),
            Action::Load => {
                let tenant = self.st.draft(Field::ZuzaTenant).trim().to_ascii_lowercase();
                let project = self.st.draft(Field::ZuzaProject).trim().to_owned();
                let z = &mut self.st.zuza;
                let Some(c) = z.connection.clone() else { return };
                if z.loading || z.sending || z.observing || z.verifying || z.reading_tasks { z.status = "Aguarde a operação em andamento.".into(); return; }
                if !uuid(&tenant) || project.is_empty() || project.len() > 200 || project.chars().any(char::is_control) {
                    z.status = "Informe o UUID da organização e a chave exata do projeto.".into();
                    return;
                }
                if z.tenant != tenant || z.project != project {
                    z.clear_tasks();
                    self.st.drafts.remove(&Field::ZuzaWorkspace);
                    self.clear_dialog();
                }
                let z = &mut self.st.zuza;
                z.nominated = None;
                z.grants.clear();
                z.rows.clear();
                z.verified = None;
                z.target = None;
                z.tenant.clear();
                z.project.clear();
                z.page = 0;
                z.loading = true;
                z.generation = z.generation.wrapping_add(1);
                let generation = z.generation;
                z.status = "Consultando o projeto solicitado…".into();
                let link = self.link.clone();
                util::thread("anton-zuza-list", move || {
                    let rows = zuza::list(&c, &tenant, &project);
                    link.send(Msg::Zuza(generation, Event::Catalog(tenant, project, rows)));
                });
            }
            Action::Browse => {
                if self.panel() != Some(&What::Home) { self.open(What::Home, None, None); }
                self.zuza_catalog();
            }
            Action::Page(delta) => {
                let z = &mut self.st.zuza;
                z.page = z.page.saturating_add_signed(delta as isize).min(z.rows.len().saturating_sub(1) / 3);
                self.st.dialog.revision = self.st.dialog.revision.wrapping_add(1);
            }
            Action::Select(id) => {
                let z = &self.st.zuza;
                let Some(to) = z.rows.iter().find(|s| s.id == id) else { return };
                let mut reply = Reply::new(format!("Zuza · {} · {}", z.project, to.title))
                    .line(format!("Sessão {} · {} · {}", to.id, to.agent, to.status));
                if let Some(from) = z.parent(to) {
                    reply.details.push(format!("Origem vinculada · {} · {}", from.title, from.id));
                    if from.status == "active" && to.status == "active" {
                        reply.details.push("Use “Ver agente” para conferir o vínculo nativo. Depois escreva o pedido no painel e confira o destino.".into());
                    } else {
                        reply.details.push("A origem ou o destino está em pausa ou arquivado. Apenas consulta.".into());
                    }
                } else {
                    reply.details.push("Consulta de metadados. Sem sessão pai verificada neste projeto, não há envio pelo canal de colaboração.".into());
                }
                // Keep read-only sessions selected too. Never fall through to a local provider.
                self.st.zuza.target = Some(id);
                self.st.zuza.verified = None;
                self.st.agent_target = None;
                self.st.team_task = None;
                self.st.dialog.automatic = false;
                self.st.dialog.rationale = "Você selecionou esta conversa no catálogo do Zuza.".into();
                self.answer(reply, false);
            }
            Action::Verify => self.verify_zuza(),
            Action::Nominate => self.nominate_reviewer(),
            Action::LoadTasks => self.load_zuza_tasks(),
            Action::ClearTasks => {
                if self.st.zuza.reading_tasks { return; }
                self.st.zuza.clear_tasks();
                self.st.drafts.remove(&Field::ZuzaWorkspace);
                self.clear_dialog();
                self.st.team_page = 0;
                self.st.zuza.status = "Lista do Zuza removida deste painel.".into();
            }
            Action::Task(id) => {
                let z = &self.st.zuza;
                if !self.st.cfg.ai.team_tasks { return; }
                let Some(row) = z.tasks.iter().find(|t| t.id == id) else { return };
                let reply = Reply::new(row.title.clone())
                    .line(format!("Zuza · {} · {}", row.agent, row.role))
                    .line(format!("{} · atualização na origem {}", row.status, row.updated))
                    .line(format!("Consulta {} · espaço {} · tarefa {}", z.task_age(), z.workspace, row.id))
                    .line("Estado informado pelo Zuza. A consulta não altera a tarefa nem comprova o resultado do trabalho.");
                self.st.zuza.target = None;
                self.st.agent_target = None;
                self.st.team_task = None;
                self.st.dialog.automatic = false;
                self.st.dialog.rationale.clear();
                self.answer(reply, false);
            }
            Action::ClearTarget => {
                self.st.zuza.target = None;
                self.st.dialog.dismiss();
                self.st.command_status = "Destino do Zuza desmarcado.".into();
            }
            Action::Confirm(nonce) => self.confirm_zuza(nonce, Decision::Send),
            Action::ConfirmPlan(nonce) => self.confirm_zuza(nonce, Decision::Both),
            Action::Checked(nonce) => self.confirm_zuza(nonce, Decision::Received),
            Action::Rejected(nonce) => self.confirm_zuza(nonce, Decision::Refused),
            Action::CheckAttempt => self.check_attempt(),
            Action::Refresh => self.poll_zuza(true),
        }
    }

    fn load_zuza_tasks(&mut self) {
        if !self.st.cfg.ai.team_tasks { return; }
        let tenant = self.st.draft(Field::ZuzaTenant).trim().to_ascii_lowercase();
        let workspace = self.st.draft(Field::ZuzaWorkspace).trim().to_ascii_lowercase();
        let z = &mut self.st.zuza;
        let Some(c) = z.connection.clone() else { return };
        if z.loading || z.sending || z.observing || z.verifying || z.reading_tasks {
            z.status = "Aguarde a operação em andamento.".into();
            return;
        }
        if !uuid(&tenant) || !uuid(&workspace) {
            z.status = "Informe os identificadores da organização e do espaço de trabalho.".into();
            return;
        }
        if !z.tenant.is_empty() && z.tenant != tenant {
            z.status = "Organização diferente da atual. Desconecte ou carregue o projeto na nova organização primeiro.".into();
            return;
        }
        if !z.workspace.is_empty() && z.workspace != workspace { self.clear_dialog(); }
        let z = &mut self.st.zuza;
        z.clear_tasks();
        z.reading_tasks = true;
        z.status = "Consultando a equipe e as tarefas do espaço autorizado…".into();
        let generation = z.generation;
        let link = self.link.clone();
        util::thread("anton-zuza-tasks", move || {
            let tasks = zuza_tasks::list(&c, &tenant, &workspace);
            link.send(Msg::Zuza(generation, Event::Tasks(tenant, workspace, tasks)));
        });
    }

    pub fn show_zuza_tasks(&mut self) {
        let z = &self.st.zuza;
        if !self.st.cfg.ai.team_tasks || z.task_read_at.is_none() {
            self.answer(Reply::new("Consulte o espaço da equipe em Configurações → IA → Tarefas do Zuza."), false);
            return;
        }
        let done = z.tasks.iter().filter(|t| t.done).count();
        let summary = format!("Zuza · {} tarefas sem conclusão e {done} concluídas na consulta feita {}.", z.tasks.len() - done, z.task_age());
        let details = z.tasks.iter().take(32).map(|t| format!("{} · {} · {}", t.agent, t.title, t.status)).collect();
        self.answer(Reply { summary, details }.line("Até 32 itens neste resumo. Abra a aba Tarefas para navegar pela lista consultada."), false);
    }

    fn verify_zuza(&mut self) {
        let z = &self.st.zuza;
        if z.sending || z.loading || z.verifying || z.observing {
            self.st.command_status = "Aguarde a consulta em andamento.".into();
            return;
        }
        let Some(c) = z.connection.clone() else { return };
        let Some(to) = z.selected().cloned() else { return };
        let Some(from) = z.parent(&to).cloned() else {
            self.answer(Reply::new("Selecione uma sessão vinculada a uma origem no mesmo projeto."), false);
            return;
        };
        let generation = z.generation;
        let tenant = z.tenant.clone();
        self.st.dialog.dismiss();
        let revision = self.st.dialog.revision;
        self.st.zuza.verified = None;
        self.st.zuza.verifying = true;
        self.st.command_status = "Conferindo o vínculo na colaboração do Zuza…".into();
        let link = self.link.clone();
        util::thread("anton-zuza-binding", move || {
            let result = binding::lookup(&c, &tenant, &from, &to);
            link.send(Msg::Zuza(generation, Event::Executor(to.id, revision, result)));
        });
    }

    pub fn zuza_catalog(&mut self) {
        let z = &self.st.zuza;
        if !z.connected() || z.project.is_empty() {
            self.answer(Reply::new("Conecte o Zuza e escolha o projeto em Configurações → IA."), false);
            return;
        }
        let count = z.rows.len();
        self.answer(Reply::new(format!("Zuza · {} · {count} sessões no catálogo consultado.", z.project)), false);
        self.st.dialog.zuza_catalog = true;
    }

    pub fn prepare_zuza(&mut self, text: &str) {
        if self.prepare_pending_review(text) { return; }
        let z = &self.st.zuza;
        let Some(to) = z.selected().cloned() else {
            self.answer(Reply::new("Selecione novamente a conversa no Zuza. Nada enviado."), false);
            return;
        };
        let Some(from) = z.parent(&to).cloned() else {
            self.answer(Reply::new("Falta a sessão de origem no mesmo projeto."), false); return;
        };
        if from.status != "active" || to.status != "active" {
            self.answer(Reply::new("A origem ou o destino está em pausa ou arquivado. Mantive o rascunho sem retomar o trabalho."), false);
            return;
        }
        if z.sending || z.verifying || self.st.command_pending || !self.st.cfg.ai.execution {
            self.answer(Reply::new("O envio exige comandos habilitados em IA e nenhum envio em andamento."), false);
            return;
        }
        let folded = assistant::words(text);
        let handoff = Handoff::parse(text);
        let plan = if handoff.is_none() { mission::plan(text) } else { None };
        if handoff.is_none() && plan.is_none() && assistant::many_providers(&folded) {
            self.answer(Reply::new("Há mais de um agente. Especifique quem executa e quem revisa. Nenhuma conversa foi compartilhada."), false);
            return;
        }
        let binding = z.executor().cloned();
        let wanted = if let Some(h) = handoff { Some(h.target) }
            else if let Some(p) = &plan { p.executor } else { assistant::provider(&folded) };
        if let Some(wanted) = wanted {
            if binding.as_ref().map(|b| b.provider) != Some(wanted) {
                self.answer(Reply::new(format!("Sem vínculo atual confirmado com {} neste destino. Use “Ver agente”. O rascunho foi preservado.", wanted.name())), false);
                return;
            }
        }
        if binding.is_none() && (plan.is_some() || z.verified.as_ref().is_some_and(|(id, _, _)| id == &to.id)) {
            self.answer(Reply::new("Confira o vínculo atual com “Ver agente”. Nenhuma instrução enviada."), false);
            return;
        }
        if let Some(p) = &plan {
            if p.reviewer == binding.as_ref().map(|b| b.provider) || p.review_scope == ReviewScope::DiagnosisOnly {
                self.answer(Reply::new("Escolha um revisor independente. Para compartilhar só um diagnóstico, peça o repasse separado depois de conferir o resultado."), false);
                return;
            }
        }
        if binding.as_ref().is_some_and(|b| b.in_turn && (plan.is_some() || handoff.is_some()
            || folded.split_whitespace().any(|s| matches!(s, "continue" | "continuar" | "retome" | "retomar")))) {
            self.answer(Reply::new("Já há um turno em curso no destino verificado. Não solicitei nova execução."), false);
            return;
        }
        if binding.as_ref().is_some_and(|b| self.st.cfg.ai.zuza_receipts.iter().any(|r| r.native_target.as_ref()
            .is_some_and(|(p, id)| *p == b.provider && id.eq_ignore_ascii_case(&b.native_id)))
            || b.provider == Provider::Codex && self.st.cfg.ai.unconfirmed_sessions.iter().any(|id| id.eq_ignore_ascii_case(&b.native_id))) {
            self.answer(Reply::new("Já há uma entrega pendente nessa sessão nativa. Confira o envio anterior."), false);
            return;
        }
        if self.st.cfg.ai.zuza_receipts.iter().any(|r| r.to_session_id == to.id && r.tenant_id == z.tenant) {
            self.answer(Reply::new("Há uma mensagem aguardando resultado neste destino. Consulte “Entregas do Zuza” antes de enviar novamente."), false);
            return;
        }
        let pending = z.locked(&self.st.cfg.ai.zuza_pending, &to.id);
        let blocked = pending.is_some();
        let pair = plan.as_ref().and_then(|p| z.reviewer(&from, &to, binding.as_ref()?, p.reviewer)).cloned();
        let mut source = None;
        let mut outgoing = text.to_owned();
        if let Some(h) = handoff.filter(|_| !blocked) {
            let mut options = self.st.dialog.zuza_results.iter().filter(|entry| entry.eligible(z, &from, &to, h));
            let Some(entry) = options.next() else {
                self.answer(Reply::new("Falta um resultado de agente confirmado nesta mesma colaboração. Nada compartilhado."), false);
                return;
            };
            if options.next().is_some() {
                self.answer(Reply::new("Há vários resultados possíveis nesta colaboração. Confira os resumos no Zuza. Nenhum foi enviado."), false);
                return;
            }
            let Some(body) = h.instruction(&entry.summary) else {
                self.answer(Reply::new("O agente não publicou um resumo separado com o rótulo “Diagnóstico”. Não vou encaminhar o histórico."), false);
                return;
            };
            source = Some(entry.id.clone());
            outgoing = body;
        } else if let Some(p) = &plan {
            outgoing = p.execution_instruction();
        }
        let nonce = self.query_generation.wrapping_add(1);
        self.query_generation = nonce;
        let summary = if blocked { "Entrega incerta. Confira no Zuza se o pedido chegou antes de liberar este destino." }
            else if folded.contains("nao publique") || folded.contains("nao faca deploy") || folded.contains("interrompa") {
                "Atenção. O destino pode receber a restrição só depois do turno atual. Intervenha na origem se for urgente."
            }
            else { "Revise a mensagem entre as duas sessões. O destino poderá executar esta instrução." };
        let mut reply = Reply::new(summary)
            .line(format!("Organização {} · projeto {}", z.tenant, z.project))
            .line(format!("De {} · {}", from.title, from.id))
            .line(format!("Para {} · {}", to.title, to.id));
        if let Some(bound) = &binding {
            reply.details.push(format!("Vínculo consultado · {} · {}", bound.provider.name(), bound.native_id));
        } else {
            reply.details.push("Envio entre sessões do Zuza. Agente nativo não verificado.".into());
        }
        if let Some(entry) = pending {
            if let Some(key) = entry.split(':').nth(2).filter(|key| uuid(key)) {
                reply.details.push(format!("Correlação da tentativa anterior · {key}"));
            }
        } else {
            if let Some(id) = &source {
                reply.details.push(format!("Resumo da resposta {id}. Confirme que o trecho abaixo contém só o necessário."));
            }
            if let Some(p) = &plan {
                reply.details.push(p.preview());
                if let Some(q) = &p.query {
                    let answer = self.st.cfg.ai.team_tasks.then(|| assistant::query(q, &self.st.team,
                        &self.st.agent_sessions, &self.st.activity, util::now(), util::to_local)).flatten();
                    if let Some(answer) = answer {
                        reply.details.push(answer.summary);
                        reply.details.extend(answer.details);
                    } else { reply.details.push("A consulta paralela ficou sem resposta. Ela não será enviada ao executor.".into()); }
                }
                if let Some(next) = &pair {
                    reply.details.insert(0, next.description());
                    reply.details.insert(1, "Executar e revisar autoriza uma revisão de leitura do commit identificado. Enviarei só a referência e o SHA. Se houver falha confirmada, envio apenas um aviso fixo ao revisor, sem detalhes. Autorização única por até 8 h nesta conexão.".into());
                } else {
                    reply.details.push("Apenas execução. Para incluir revisão, primeiro selecione o revisor em “Ver agente”, marque “Usar na revisão” e volte ao executor.".into());
                }
            }
            reply.details.push(format!("Texto a enviar\n{outgoing}"));
            reply.details.push("Somente essa instrução. A entrega pode aguardar o fim do turno. O Anton consultará o recibo e o resumo da resposta correspondente.".into());
        }
        let pending_attempt = pending.filter(|key| self.st.cfg.ai.zuza_reviews.iter().any(|q| q.attempt.as_ref() == Some(*key))).cloned();
        if pending_attempt.is_some() {
            reply.details.insert(0, "Há uma tentativa ao revisor sem recibo. Registre apenas uma confirmação explícita da origem. Se houver dúvida, volte sem liberar.".into());
        }
        let review = Review { nonce, blocked, pending_attempt, generation: z.generation, from, to, binding, text: text.into(),
            outgoing, source, reviewer: plan.and_then(|p| p.reviewer), pair, ready: None,
            expires: Instant::now() + Duration::from_secs(90) };
        self.answer(reply, false);
        self.st.dialog.zuza_review = Some(review);
    }

    fn check_attempt(&mut self) {
        let z = &self.st.zuza;
        let Some(to) = z.selected() else { return };
        let Some(from) = z.parent(to) else { return };
        let Some(lock) = z.locked(&self.st.cfg.ai.zuza_pending, &to.id) else { return };
        if z.sending || z.loading || z.verifying || self.st.command_pending || !self.st.cfg.ai.execution {
            self.answer(Reply::new("Aguarde o envio em curso e confira se os comandos estão habilitados."), false);
            return;
        }
        let item = self.st.cfg.ai.zuza_reviews.iter().find(|q| q.attempt.as_ref() == Some(lock));
        let mut reply = Reply::new("Confira o recebimento na origem. Se houver dúvida, volte sem liberar.")
            .line(format!("{} · {} · sessão {}", z.project, to.title, to.id))
            .line(format!("Tentativa {}", lock.rsplit(':').next().unwrap_or_default()));
        if let Some(q) = item {
            reply.details.push(format!("Resultado {} · {}", q.message_id, q.sha.as_deref().unwrap_or("aviso de falha")));
            reply.details.push("Somente a recusa explícita devolve o pedido à lista de revisões. Nada será reenviado.".into());
        }
        self.query_generation = self.query_generation.wrapping_add(1);
        let review = Review { nonce: self.query_generation, blocked: true, pending_attempt: item.map(|_| lock.clone()),
            generation: z.generation, from: from.clone(), to: to.clone(), binding: z.executor().cloned(),
            text: self.st.draft(Field::AgentCommand).trim().into(), outgoing: String::new(),
            source: None, reviewer: None, pair: None, ready: None, expires: Instant::now() + Duration::from_secs(90) };
        self.answer(reply, false);
        self.st.dialog.zuza_review = Some(review);
    }

    fn confirm_zuza(&mut self, nonce: u64, decision: Decision) {
        let checked = matches!(decision, Decision::Received | Decision::Refused);
        let paired = decision == Decision::Both;
        let Some(r) = self.st.dialog.zuza_review.take() else { return };
        let z = &self.st.zuza;
        let Some(c) = z.connection.clone() else { return };
        let pending = z.locked(&self.st.cfg.ai.zuza_pending, &r.to.id).cloned();
        if r.nonce != nonce || Instant::now() >= r.expires || r.blocked != checked || !self.st.dialog.open
            || self.st.dialog.index != 0 || !self.st.cfg.ai.execution || self.st.command_pending || z.sending
            || self.st.draft(Field::AgentCommand).trim() != r.text || z.generation != r.generation
            || z.selected() != Some(&r.to) || z.parent(&r.to) != Some(&r.from) || z.executor() != r.binding.as_ref() || z.verifying
            || self.st.cfg.ai.zuza_receipts.iter().any(|saved| saved.tenant_id == z.tenant && saved.to_session_id == r.to.id)
            || pending.is_some() != checked {
            self.answer(Reply::new("Destino, texto ou permissão mudou. Revise de novo."), false);
            return;
        }
        let tenant = z.tenant.clone();
        if let Some(ready) = r.ready {
            if pending.is_some() || paired || checked { return; }
            if let Some(binding) = r.binding {
                self.st.dialog.dismiss();
                self.begin_review(ready, Reviewer { from: r.from, to: r.to, binding });
            }
            return;
        }
        if let Some(lock) = pending {
            // For an uncertain review, only a reported rejection may restore the result.
            let previous = self.st.cfg.ai.zuza_reviews.clone();
            let attempt = previous.iter().find(|q| q.attempt.as_ref() == Some(&lock));
            if attempt.and_then(|q| q.attempt.as_ref()) != r.pending_attempt.as_ref()
                || (decision == Decision::Refused && attempt.is_none()) { return; }
            self.set(|c| {
                c.ai.zuza_pending.retain(|k| k != &lock);
                if decision == Decision::Refused {
                    if let Some(q) = c.ai.zuza_reviews.iter_mut().find(|q| q.attempt.as_ref() == Some(&lock)) { q.attempt = None; }
                } else {
                    c.ai.zuza_reviews.retain(|q| q.attempt.as_ref() != Some(&lock));
                }
            });
            self.save();
            if self.unsaved.config {
                self.set(|c| { c.ai.zuza_pending.push(lock); c.ai.zuza_reviews = previous; });
                self.answer(Reply::new("A gravação falhou. Destino ainda suspenso."), false);
            } else {
                self.answer(Reply::new("Conferência manual registrada. Nada reenviado."), false);
            }
            return;
        }
        if paired && (r.pair.is_none() || r.pair != z.nominated) { return; }
        if let Some(source) = &r.source {
            let unchanged = Handoff::parse(&r.text).is_some_and(|h| {
                let mut matches = self.st.dialog.zuza_results.iter().filter(|entry| entry.eligible(z, &r.from, &r.to, h));
                matches.next().is_some_and(|entry| &entry.id == source && h.instruction(&entry.summary).as_ref() == Some(&r.outgoing))
                    && matches.next().is_none()
            });
            if !unchanged {
                self.answer(Reply::new("O resultado de origem mudou. Revise novamente antes de compartilhar."), false);
                return;
            }
        }
        let Some(key) = new_key() else { self.answer(Reply::new("Não gerei a identificação da mensagem. Nada enviado."), false); return };
        let lock = format!("{}:{key}", z.pending_key(&r.to.id));
        self.set(|c| c.ai.zuza_pending.push(lock.clone()));
        self.save();
        if self.unsaved.config {
            self.set(|c| c.ai.zuza_pending.retain(|k| k != &lock));
            self.answer(Reply::new("Não consegui salvar a reserva. Nada enviado."), false);
            return;
        }
        let cancel = Arc::new(AtomicBool::new(false));
        let mut reviewer = r.reviewer;
        if let Some(next) = r.pair.filter(|_| paired) {
            reviewer = Some(next.binding.provider);
            self.st.zuza.grants.push(Grant::new(&key, &r.to, next));
            self.st.zuza.nominated = None;
        }
        self.st.zuza.send_cancel = Some(cancel.clone());
        self.st.zuza.sending = true;
        self.st.dialog.dismiss();
        self.st.command_status = "Aguardando recibo do Zuza…".into();
        self.dirty |= topic::EDIT | topic::ACTIVITY;
        let link = self.link.clone();
        util::thread("anton-zuza-send", move || {
            let result = zuza_delivery::send(&c, &tenant, &r.from, &r.to, &key, &r.outgoing, r.binding.as_ref(), &cancel)
                .map(|mut receipt| {
                    receipt.forwarded = r.source.is_some();
                    receipt.reviewer = reviewer;
                    receipt
                });
            link.send(Msg::Zuza(r.generation, Event::Delivery(lock, r.to.id, r.text, r.source, result)));
        });
    }

    pub fn poll_zuza(&mut self, manual: bool) {
        if !self.can_show_summary() || !self.st.cfg.ai.execution || !self.st.zuza.connected() {
            if manual { self.answer(Reply::new("Para conferir entregas, conecte o Zuza no desktop ativo e habilite os comandos em IA."), false); }
            return;
        }
        if !manual && self.resume_authorized_review() { return; }
        let z = &mut self.st.zuza;
        let Some(c) = z.connection.clone() else { return };
        if z.observing || z.loading || z.sending || z.verifying {
            if manual { self.st.command_status = "Já há uma operação do Zuza em andamento.".into(); }
            return;
        }
        let selected = if manual && !self.st.dialog.zuza_catalog { z.target.as_deref() } else { None };
        let pending: Vec<_> = self.st.cfg.ai.zuza_receipts.iter()
            .filter(|r| selected.is_none_or(|id| r.to_session_id == id) && z.holds(r)).collect();
        if pending.is_empty() {
            let why = if selected.is_some() { "Nenhum recibo pendente nesta conversa." }
                else { "Nenhum recibo pendente no projeto carregado." };
            if manual { self.answer(Reply::new(why), false); }
            return;
        }
        let receipt = (*pending[z.cursor % pending.len()]).clone();
        z.cursor = z.cursor.wrapping_add(1);
        z.observing = true;
        let generation = z.generation;
        let tenant = z.tenant.clone();
        let request = manual.then_some(self.st.dialog.revision);
        if manual { self.st.command_status = "Conferindo a entrega no Zuza…".into(); }
        let link = self.link.clone();
        util::thread("anton-zuza-receipt", move || {
            let result = zuza_delivery::observe(&c, &tenant, &receipt);
            link.send(Msg::Zuza(generation, Event::Observation(receipt.delivery_id, request, result)));
        });
    }

    pub fn zuza_event(&mut self, generation: u64, event: Event) {
        if self.st.zuza.generation != generation {
            if let Event::Reviewed(lock, ready, result) = event {
                self.review_delivered(lock, ready, result, false);
            }
            return;
        }
        self.dirty |= topic::VIEW | topic::ACTIVITY;
        match event {
            Event::Reviewed(lock, ready, result) => self.review_delivered(lock, ready, result, true),
            Event::Paired(result) => {
                self.st.zuza.cancel = None;
                self.st.zuza.status = match result {
                    Ok(connection) => {
                        self.st.zuza.connection = Some(Arc::new(connection));
                        "Dispositivo autorizado. Selecione a organização e o projeto.".into()
                    }
                    Err(reason) => reason,
                };
            }
            Event::Catalog(tenant, project, result) => {
                let z = &mut self.st.zuza;
                z.loading = false;
                match result {
                    Err(reason) => z.status = reason,
                    Ok(rows) => {
                        z.rows = rows;
                        z.tenant = tenant;
                        z.project = project;
                        z.status = format!("{} · {} sessões visíveis. O status da sessão não atesta execução.", z.project, z.rows.len());
                    }
                }
            }
            Event::Tasks(tenant, workspace, result) => {
                let z = &mut self.st.zuza;
                z.reading_tasks = false;
                if !self.st.cfg.ai.team_tasks || !z.connected() || !z.tenant.is_empty() && z.tenant != tenant { return; }
                match result {
                    Ok(tasks) => {
                        z.status = format!("{} tarefas consultadas no espaço {workspace}. Abra Tarefas para conferir.", tasks.len());
                        z.tenant = tenant;
                        z.tasks = tasks;
                        z.workspace = workspace;
                        z.task_read_at = Some(Instant::now());
                        self.st.team_page = 0;
                    }
                    Err(reason) => z.status = reason,
                }
            }
            Event::Executor(id, revision, result) => {
                self.st.zuza.verifying = false;
                if self.st.zuza.target.as_ref() != Some(&id) || self.st.dialog.revision != revision { return; }
                let binding = match result {
                    Ok(b) => b,
                    Err(reason) => {
                        self.answer(Reply::new("Não foi possível confirmar o agente. Nenhuma instrução enviada.").line(reason), false);
                        return;
                    }
                };
                let state = if binding.in_turn { "turno em curso" } else { "sem turno ativo" };
                let mut reply = Reply::new(format!("{} · {state} na consulta ao Zuza", binding.provider.name()))
                    .line(format!("Conversa nativa · {}", binding.native_id))
                    .line(format!("Projeto {} · sessão do Zuza {id}", self.st.zuza.project));
                if let Some((input, output)) = binding.usage {
                    reply.details.push(format!("Tokens informados · entrada {input} · saída {output}"));
                }
                reply.details.push("O vínculo será conferido de novo antes do envio. Não foi enviada nenhuma instrução.".into());
                self.st.zuza.verified = Some((id, binding, Instant::now()));
                self.answer(reply, false);
            }
            Event::Delivery(lock, target, sent, source, result) => {
                self.st.zuza.sending = false;
                self.st.zuza.send_cancel = None;
                if result.is_err() {
                    self.st.zuza.grants.retain(|g| Some(g.key.as_str()) != lock.rsplit(':').next());
                }
                if !matches!(&result, Err(SendError::Refused(_))) {
                    if let Some(source) = &source {
                        self.st.dialog.zuza_results.retain(|entry| &entry.id != source);
                    }
                }
                let mut receipt = None;
                let mut message = match result {
                    Ok(r) => {
                        if self.st.zuza.target.as_ref() == Some(&target) && self.st.draft(Field::AgentCommand).trim() == sent {
                            self.st.drafts.remove(&Field::AgentCommand);
                            self.dirty |= topic::EDIT;
                        }
                        let summary = format!("Zuza aceitou a mensagem {}. Entrega {} ainda sem resultado confirmado.", r.message_id, r.delivery_id);
                        receipt = Some(r);
                        summary
                    }
                    Err(SendError::Refused(why)) => format!("Envio recusado. {why}"),
                    Err(SendError::Uncertain(why)) => {
                        self.zuza_reply(format!("Recebimento incerto. Nenhuma repetição automática. {why}"));
                        return;
                    }
                };
                self.set(|config| {
                    config.ai.zuza_pending.retain(|k| k != &lock);
                    if let Some(r) = receipt {
                        if !config.ai.zuza_receipts.iter().any(|v| v.delivery_id == r.delivery_id && v.tenant_id == r.tenant_id) {
                            config.ai.zuza_receipts.push(r);
                        }
                    }
                });
                self.save();
                if self.unsaved.config { message.push_str(" O registro ficou apenas na memória. Confira o destino após reiniciar."); }
                self.zuza_reply(message);
            }
            Event::Observation(id, request, result) => {
                self.st.zuza.observing = false;
                if !self.st.cfg.ai.execution { return; }
                let Some(receipt) = self.st.cfg.ai.zuza_receipts.iter().find(|r| r.delivery_id == id && self.st.zuza.holds(r)).cloned() else { return };
                let label = format!("Zuza · {} · sessão {} · entrega {id}", receipt.project_key, receipt.to_session_id);
                let mut hold = None;
                let mut report = None;
                let mut ready = None;
                let mut needs_attention = matches!(&result, Ok(Progress::Failed { .. } | Progress::Terminal(_))
                    | Ok(Progress::Reply { evidence: Some(ResultEvidence::Review { approved: false, .. }), .. }));
                let mut reply = match result {
                    Err(why) | Ok(Progress::Waiting(why)) => {
                        self.st.zuza.status = format!("{why} · {label}");
                        if request == Some(self.st.dialog.revision) && self.panel() == Some(&What::Home) {
                            self.answer(Reply::new(why).line(label), false);
                        }
                        return;
                    }
                    Ok(Progress::Reply { text, result, evidence }) => {
                        let mut answer = Reply::new("Resposta recebida do Zuza. Confira o resultado e as evidências.").line(label).line(text);
                        match evidence {
                            Some(ResultEvidence::Delivery { message_id, sha }) if !receipt.forwarded
                                && receipt.review_of.is_none() && receipt.native_target.is_some() && receipt.reviewer.is_some() => {
                                answer.summary = "O executor informou uma entrega com commit. Revisão ainda sem parecer.".into();
                                answer.details.push(format!("Resultado {message_id} · commit {sha}"));
                                ready = Some(PendingReview { source: receipt.clone(), message_id, sha: Some(sha), attempt: None });
                            }
                            Some(ResultEvidence::Review { message_id, sha, approved }) if receipt.review_of.as_ref().is_some_and(|(_, expected)| expected == &sha) => {
                                answer.summary = if approved { "O revisor aprovou o commit. Isso não autoriza publicação." }
                                    else { "O revisor solicitou alterações. Confira o parecer antes de prosseguir." }.into();
                                answer.details.push(format!("Parecer {message_id} · commit {sha}"));
                            }
                            _ if receipt.reviewer.is_some() => {
                                answer.details.push("Sem entrega estruturada com SHA verificável. Não solicitei revisão automática.".into());
                            }
                            _ => {}
                        }
                        if let Some((reply_id, summary)) = result.filter(|_| !receipt.forwarded && receipt.native_target.is_some() && ready.is_none()) {
                            report = Some(Reported { receipt: receipt.clone(), id: reply_id, summary });
                        }
                        answer
                    }
                    Ok(Progress::Failed { message_id }) => {
                        if !receipt.forwarded && receipt.reviewer.is_some() && receipt.native_target.is_some() {
                            ready = Some(PendingReview { source: receipt.clone(), message_id: message_id.clone(), sha: None, attempt: None });
                        }
                        Reply::new("O agente informou falha ou bloqueio. Nenhuma revisão foi iniciada.")
                            .line(label).line(format!("Resultado {message_id} · confira os impedimentos na origem."))
                    }
                    Ok(Progress::Informed) => {
                        Reply::new("O Zuza registrou a incorporação do aviso de falha. Sem confirmação de leitura.").line(label)
                    }
                    Ok(Progress::Terminal(reason)) => {
                        hold = Some(format!("{}:{}", self.st.zuza.pending_key(&receipt.to_session_id), receipt.correlation_id));
                        Reply::new("Entrega encerrada sem conclusão confirmada. Confira no Zuza antes de repetir.").line(label).line(reason)
                    }
                };
                self.set(|c| {
                    c.ai.zuza_receipts.retain(|r| r.delivery_id != id || r.tenant_id != receipt.tenant_id);
                    if let Some(r) = &ready {
                        if !c.ai.zuza_reviews.contains(r) { c.ai.zuza_reviews.push(r.clone()); }
                    }
                    if let Some(key) = &hold {
                        if !c.ai.zuza_pending.contains(key) { c.ai.zuza_pending.push(key.clone()); }
                    }
                });
                self.save();
                if self.unsaved.config {
                    self.set(|c| {
                        c.ai.zuza_receipts.push(receipt);
                        if let Some(r) = &ready { c.ai.zuza_reviews.retain(|v| v != r); }
                        if let Some(key) = &hold { c.ai.zuza_pending.retain(|k| k != key); }
                    });
                    self.st.command_status = "Não registrei a entrega. Vou conferir o mesmo recibo novamente.".into();
                    return;
                }
                let grant = self.st.zuza.grant_for(&receipt);
                if ready.is_none() { self.st.zuza.retire(&receipt); }
                if ready.is_some() && grant.is_none() {
                    needs_attention = true;
                    reply.details.push("Consulte “Revisões pendentes”. Selecione o revisor na mesma colaboração, use “Ver agente” e peça “Revisar entrega” ou “Notificar falha”.".into());
                }
                self.st.zuza.status = reply.summary.clone();
                if let Some(result) = report {
                    self.st.dialog.zuza_results.push_front(result);
                    self.st.dialog.zuza_results.truncate(16);
                }
                if request == Some(self.st.dialog.revision) && self.panel() == Some(&What::Home) {
                    self.answer(reply, false);
                } else {
                    self.agent_notice(reply, needs_attention);
                }
                if let (Some(ready), Some(next)) = (ready, grant) {
                    if self.review_available(&ready, &next) { self.begin_review(ready, next); }
                }
            }
        }
    }

    fn zuza_reply(&mut self, text: String) {
        if !self.st.cfg.ai.execution { return; }
        self.st.zuza.status = text.clone();
        self.st.command_status = text.clone();
        self.st.dialog.receive(Reply::new(text));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(id: &str, parent: Option<&str>) -> Session {
        Session { id: id.into(), project: "Aurora".into(), parent: parent.map(str::to_owned),
            title: "Revisão".into(), agent: "Zuza".into(), status: "active".into() }
    }

    #[test]
    fn receipt_requires_organization_project_and_exact_direct_link() {
        let mut workspace = Workspace::default();
        workspace.tenant = "organization".into();
        workspace.project = "Aurora".into();
        workspace.rows = vec![row("sender", None), row("recipient", Some("sender"))];
        let mut receipt = ZuzaReceipt { tenant_id: workspace.tenant.clone(), project_key: workspace.project.clone(),
            from_session_id: "sender".into(), to_session_id: "recipient".into(),
            delivery_id: "delivery".into(), message_id: "message".into(), correlation_id: "attempt".into(),
            native_target: None, forwarded: false, reviewer: None, review_of: None, notice_of: None };
        assert!(workspace.holds(&receipt));
        receipt.tenant_id = "other".into();
        assert!(!workspace.holds(&receipt));
        receipt.tenant_id = workspace.tenant.clone();
        receipt.project_key = "Other".into();
        assert!(!workspace.holds(&receipt));
        receipt.project_key = workspace.project.clone();
        workspace.rows[0].project = "Other".into();
        assert!(!workspace.holds(&receipt));
        workspace.rows[1].project = "Other".into();
        assert!(!workspace.holds(&receipt));
        workspace.rows = vec![row("sender", None), row("recipient", None)];
        assert!(!workspace.holds(&receipt));
    }

    #[test]
    fn reported_results_stay_in_the_assigned_collaboration_and_never_loop() {
        let mut z = Workspace::default();
        z.tenant = "tenant".into();
        z.project = "Aurora".into();
        let parent = row("root", None);
        let worker = row("worker", Some("root"));
        let reviewer = row("reviewer", Some("root"));
        z.rows = vec![parent.clone(), worker.clone(), reviewer.clone()];
        let mut entry = Reported { id: "report".into(), summary: "Resumo de teste".into(),
            receipt: ZuzaReceipt { tenant_id: z.tenant.clone(), project_key: z.project.clone(),
                from_session_id: parent.id.clone(), to_session_id: worker.id.clone(),
                delivery_id: "delivery".into(), message_id: "message".into(), correlation_id: "attempt".into(),
                native_target: Some((Provider::Codex, "native".into())), forwarded: false, reviewer: Some(Provider::Claude), review_of: None, notice_of: None } };
        let request = Handoff::parse("Peça ao Claude para revisar o resultado do Codex").unwrap();
        assert!(entry.eligible(&z, &parent, &reviewer, request));
        assert!(!entry.eligible(&z, &parent, &worker, request));
        assert!(!entry.eligible(&z, &worker, &reviewer, request));
        assert!(!entry.eligible(&z, &parent, &reviewer, Handoff { target: Provider::Antigravity, ..request }));
        entry.receipt.forwarded = true;
        assert!(!entry.eligible(&z, &parent, &reviewer, request));
    }

    #[test]
    fn uncertain_delivery_locks_only_matching_id_and_tenant_across_reconnect() {
        let mut z = Workspace::default();
        z.tenant = "tenant".into();
        let pending = vec!["tenant:abc:attempt".into(), "tenant:legacy".into()];
        assert_eq!(z.locked(&pending, "abc"), Some(&pending[0]));
        assert_eq!(z.locked(&pending, "legacy"), Some(&pending[1]));
        assert!(z.locked(&pending, "ab").is_none());
        z.tenant = "another".into();
        assert!(z.locked(&pending, "abc").is_none());
    }

    #[test]
    fn leaving_workspace_revokes_pairing_and_preflight() {
        let mut z = Workspace::default();
        let pair = Arc::new(AtomicBool::new(false));
        let send = Arc::new(AtomicBool::new(false));
        z.cancel = Some(pair.clone());
        z.send_cancel = Some(send.clone());
        drop(z);
        assert!(pair.load(Ordering::Acquire) && send.load(Ordering::Acquire));
    }

    #[test]
    fn generic_enter_must_not_authorize_a_pairing_unlock_or_send() {
        for action in [Action::Pair, Action::Confirm(1), Action::ConfirmPlan(1), Action::Checked(1), Action::Rejected(1)] {
            assert!(action.sensitive());
        }
        assert!(!Action::Browse.sensitive());
    }
}
