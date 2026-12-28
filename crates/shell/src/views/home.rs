//! Team-wide checklist, proposals and recorded council decisions. Sessions are destinations, not tabs.
use super::bar::{load_color, percent, utc};
use crate::state::*;
use crate::ui::*;
use smooth_core::activity::{Freshness, Phase as ActivityPhase};
use smooth_core::date::minutes;
use smooth_core::i18n::tr;
use smooth_core::{rect, Rect};

const PAD: f32 = 18.0;
pub const RESOURCES: f32 = 100.0;
const ACTIVITY_ROW: f32 = 42.0;
const ACTIVITY_ROWS: usize = 3;

pub fn size(_st: &State, ctx: Ctx) -> (f32, f32) {
    (560.0_f32.min((ctx.w - 24.0).max(240.0)), 760.0_f32.min((ctx.h - 90.0).max(360.0)))
}

pub fn draw(ui: &mut Ui) {
    let (st, c) = (ui.st, ui.c);
    let mut a = ui.p.area().inset(PAD, PAD);
    let mut head = a.cut_top(50.0);
    a.cut_top(10.0);
    ui.icon_button(head.cut_right(36.0).center(34.0, 34.0), g::SETTINGS, "Configurações de IA", Act::Open(What::Settings(Page::Ai)));
    let time = st.clock(minutes(st.now));
    let width = ui.p.measure(&time, 27.0, 600) + 12.0;
    ui.right(&time, head.cut_right(width), 27.0, 600, c.text);
    ui.text(smooth_core::APP, rect(head.x, head.y + 1.0, head.w, 26.0), 20.0, 600, c.text);
    ui.text("Agentes e equipe digital", rect(head.x, head.y + 28.0, head.w, 18.0), 12.0, 400, c.dim);
    ui.segments(a.cut_top(32.0), &[
        ("Tarefas".into(), st.home_tab == HomeTab::Tasks, Act::HomeTab(HomeTab::Tasks)),
        ("Ideias".into(), st.home_tab == HomeTab::Ideas, Act::HomeTab(HomeTab::Ideas)),
        ("Conselho".into(), st.home_tab == HomeTab::Council, Act::HomeTab(HomeTab::Council)),
    ]);
    a.cut_top(10.0);
    if a.h < 500.0 {
        ui.out.body = Some((a, 600.0));
    } else {
        content(ui, a);
    }
}

fn content(ui: &mut Ui, mut a: Rect) {
    let st = ui.st;
    let controls = a.cut_bottom(142.0_f32.min(a.h * 0.45));
    a.cut_bottom(10.0);
    let sessions = st.cfg.home.sessions || st.cfg.home.activity;
    match st.home_tab {
        HomeTab::Tasks if sessions && st.home_sessions && a.h >= 300.0 => {
            let destinations = a.cut_bottom(140.0);
            a.cut_bottom(10.0);
            team_tasks(ui, a);
            activity(ui, destinations);
        }
        HomeTab::Tasks if sessions && st.home_sessions => activity(ui, a),
        HomeTab::Tasks => team_tasks(ui, a),
        HomeTab::Ideas => ideas(ui, a),
        HomeTab::Council => council(ui, a),
    }
    command(ui, controls);
}

fn team_tasks(ui: &mut Ui, r: Rect) {
    use smooth_core::team::Status;
    let (st, c) = (ui.st, ui.c);
    ui.card(r);
    let mut a = r.inset(12.0, 10.0);
    let mut head = a.cut_top(26.0);
    ui.icon_button(head.cut_right(28.0), g::DOWNLOAD, "Exportar todo.md", Act::ExportTeamTasks);
    ui.text("Checklist da equipe digital", head, 13.0, 600, c.text);
    let done = st.team.tasks.iter().filter(|t| t.status == Status::Completed).count();
    let pending = st.team.tasks.len() - done;
    let mut summary = a.cut_top(28.0);
    let filter = summary.cut_right(132.0);
    ui.text(&format!("{pending} pendentes · {done} concluídas"), summary, 11.0, 400, c.dim);
    ui.button(filter, Some(g::DOWN), if st.team_completed { "Concluídas" } else { "Pendentes" }, Kind::Quiet, Act::Open(What::Menu(Menu::TeamStatus)));
    a.cut_top(6.0);
    let mut footer = a.cut_bottom(20.0);
    if st.cfg.ai.team_tasks && a.h >= 90.0 {
        let mut add = a.cut_bottom(32.0);
        let button = add.cut_right(34.0);
        add.cut_right(6.0);
        ui.field(add, Field::TeamTitle, "Adicionar correção ou tarefa definida…", None, 11.0);
        ui.icon_button(button, g::ADD, "Adicionar à checklist", Act::TeamCreate);
        a.cut_bottom(6.0);
    }
    let tasks: Vec<_> = st.team.tasks.iter().filter(|t| (t.status == Status::Completed) == st.team_completed).collect();
    if tasks.is_empty() {
        let hint = if !st.cfg.ai.team_tasks { "Ative Tarefas da equipe em IA" } else if !st.team.note.is_empty() { &st.team.note } else { "Nenhuma tarefa publicada nesta lista" };
        ui.empty(a, g::TODO, "Checklist geral da equipe", hint);
        return;
    }
    let capacity = ((a.h / 44.0).floor() as usize).max(1);
    if a.h < 44.0 { return; }
    let pages = tasks.len().div_ceil(capacity);
    let page = st.team_page.min(pages - 1);
    for task in tasks.iter().skip(page * capacity).take(capacity) {
        let mut row = a.cut_top(44.0);
        if st.team_task.as_ref() == Some(&task.id) { ui.p.fill(row, 8.0, c.accent.alpha(0.1)); }
        let ink = match task.status { Status::Completed => c.good, Status::Running => c.accent, Status::Blocked => c.warn, Status::Pending => c.dim };
        let check = row.cut_left(24.0).center(15.0, 15.0);
        ui.p.stroke(check, 4.0, 1.2, ink);
        if task.status == Status::Completed { ui.p.icon(g::CHECK, check, 12.0, ink); }
        if task.id.starts_with("manual-") && task.agent == "Usuário" {
            let hit = ui.spot(check.inset(-3.0, -3.0), &format!("Marcar tarefa: {}", task.title), 5.0, Act::TeamToggle(task.id.clone()));
            hit.role = Role::Toggle(task.status == Status::Completed);
            hit.tip = Some("Checklist marcada por você; não confirma execução de um agente".into());
        }
        let badge_w = ui.p.measure(task.status.label(), 10.0, 600) + 12.0;
        let badge = rect(row.right() - badge_w, row.y + 1.0, badge_w, 19.0);
        ui.p.fill(badge, 7.0, ink.alpha(0.13));
        ui.center(task.status.label(), badge, 10.0, 600, ink);
        ui.text(&task.title, rect(row.x + 4.0, row.y, (row.w - badge_w - 10.0).max(0.0), 21.0), 12.0, 600, c.text);
        let detail = if task.dependencies.is_empty() { task.agent.clone() } else { format!("{} · {} dependências", task.agent, task.dependencies.len()) };
        ui.text(&detail, rect(row.x + 4.0, row.y + 21.0, row.w - 8.0, 18.0), 11.0, 400, c.dim);
        ui.spot(row, &task.title, 8.0, Act::SelectTeamTask(task.id.clone())).tip = Some(format!("{} · {}", task.agent, task.status.label()));
    }
    if pages > 1 {
        ui.icon_button(footer.cut_right(24.0), g::RIGHT, tr("Next page"), Act::TeamPage(1, capacity));
        ui.icon_button(footer.cut_right(24.0), g::LEFT, tr("Previous page"), Act::TeamPage(-1, capacity));
        ui.right(&format!("{}/{}", page + 1, pages), footer.cut_right(40.0), 10.0, 400, c.dim);
    }
    ui.text("Todos os agentes e projetos · tarefas publicadas", footer, 9.5, 400, c.faint);
}

fn ideas(ui: &mut Ui, r: Rect) {
    use smooth_core::council::Kind as ProposalKind;
    let (st, c) = (ui.st, ui.c);
    ui.card(r);
    let mut a = r.inset(12.0, 10.0);
    ui.text("Novas ideias e projetos", a.cut_top(24.0), 13.0, 600, c.text);
    ui.text("Propostas precisam de análise; correções seguem direto.", a.cut_top(21.0), 11.0, 400, c.dim);
    ui.field(a.cut_top(34.0), Field::IdeaTitle, "Qual problema ou oportunidade você quer avaliar?", Some(g::ADD), 11.5);
    a.cut_top(6.0);
    let buttons = a.cut_top(29.0).columns(2, 6.0);
    ui.button(buttons[0], None, "Registrar ideia", Kind::Normal, Act::IdeaCreate(ProposalKind::Idea));
    ui.button(buttons[1], None, "Propor projeto", Kind::Normal, Act::IdeaCreate(ProposalKind::Project));
    a.cut_top(10.0);
    let mut footer = a.cut_bottom(20.0);
    if st.council.proposals.is_empty() {
        ui.empty(a, g::BOLT, "Nenhuma proposta registrada", "As ideias ainda não são tarefas aprovadas.");
    } else {
        let capacity = ((a.h / 46.0).floor() as usize).max(1);
        let pages = st.council.proposals.len().div_ceil(capacity);
        let page = st.council_page.min(pages - 1);
        for proposal in st.council.proposals.iter().rev().skip(page * capacity).take(capacity) {
            let row = a.cut_top(46.0);
            ui.text(&proposal.title, rect(row.x + 3.0, row.y, row.w - 6.0, 23.0), 12.0, 600, c.text);
            ui.text(&format!("{} · {} · {} pareceres", proposal.kind.label(), proposal.status.label(), proposal.reviews.len()), rect(row.x + 3.0, row.y + 23.0, row.w - 6.0, 18.0), 10.5, 400, c.dim);
            ui.spot(row, &proposal.title, 8.0, Act::IdeaSelect(proposal.id.clone())).tip = Some("Ver avaliação no Conselho".into());
        }
        if pages > 1 {
            ui.icon_button(footer.cut_right(24.0), g::RIGHT, tr("Next page"), Act::CouncilPage(1, capacity));
            ui.icon_button(footer.cut_right(24.0), g::LEFT, tr("Previous page"), Act::CouncilPage(-1, capacity));
            ui.right(&format!("{}/{}", page + 1, pages), footer.cut_right(40.0), 10.0, 400, c.dim);
        }
    }
    ui.text(if st.council_error.is_empty() { "Selecione uma proposta para abrir o Conselho" } else { &st.council_error }, footer, 10.0, 400, c.dim);
}

fn council(ui: &mut Ui, r: Rect) {
    use smooth_core::council::Choice;
    let (st, c) = (ui.st, ui.c);
    ui.card(r);
    let mut a = r.inset(12.0, 10.0);
    let mut head = a.cut_top(26.0);
    ui.icon_button(head.cut_right(28.0), g::REFRESH, "Atualizar pareceres publicados", Act::CouncilRefresh);
    ui.text("Conselho da equipe digital", head, 13.0, 600, c.text);
    let proposal = st.council_selected.as_ref().and_then(|id| st.council.proposals.iter().find(|p| &p.id == id));
    let Some(proposal) = proposal else {
        ui.empty(a, g::PERSON, "Escolha uma ideia para avaliar", if st.council_error.is_empty() { "Registre ou selecione uma proposta na aba Ideias." } else { &st.council_error });
        return;
    };
    ui.text(&proposal.title, a.cut_top(25.0), 12.5, 600, c.text);
    ui.text(&format!("{} · {} pareceres registrados", proposal.status.label(), proposal.reviews.len()), a.cut_top(20.0), 10.5, 400, c.dim);
    let mut request = a.cut_top(30.0);
    let action = request.cut_right(194.0);
    if !proposal.status.is_final() { ui.button(action, Some(g::PERSON), "Solicitar parecer ao agente", Kind::Normal, Act::IdeaReview(proposal.id.clone())); }
    ui.text("Destino escolhido abaixo", request, 10.0, 400, c.dim);
    a.cut_top(8.0);
    let mut decisions = a.cut_bottom(112.0_f32.min(a.h * 0.5));
    a.cut_bottom(8.0);
    if proposal.reviews.is_empty() {
        ui.empty(a, g::INFO, "Aguardando avaliação real", "Nenhum agente respondeu. Sem parecer ou consenso inventado.");
    } else {
        let mut pagination = a.cut_bottom(22.0);
        let capacity = ((a.h / 62.0).floor() as usize).max(1);
        let pages = proposal.reviews.len().div_ceil(capacity);
        let page = st.council_review_page.min(pages - 1);
        for review in proposal.reviews.iter().rev().skip(page * capacity).take(capacity) {
            let row = a.cut_top(62.0);
            ui.text(&format!("{} · {}", review.author, review.verdict.label()), rect(row.x, row.y, row.w, 20.0), 11.5, 600, c.text);
            ui.text(&review.rationale, rect(row.x, row.y + 20.0, row.w, 19.0), 10.5, 400, c.dim);
            ui.text(&review.evidence, rect(row.x, row.y + 39.0, row.w, 18.0), 10.0, 400, c.faint);
            ui.spot(row, &review.author, 7.0, Act::None).tip = Some(format!("{}\nEvidência: {}\nReferência: {}", review.rationale, review.evidence, review.reference));
        }
        if pages > 1 {
            ui.icon_button(pagination.cut_right(24.0), g::RIGHT, tr("Next page"), Act::CouncilReviewPage(1, capacity));
            ui.icon_button(pagination.cut_right(24.0), g::LEFT, tr("Previous page"), Act::CouncilReviewPage(-1, capacity));
            ui.right(&format!("{}/{}", page + 1, pages), pagination.cut_right(40.0), 10.0, 400, c.dim);
        }
    }
    let note = if !st.council_error.is_empty() { st.council_error.clone() }
        else if let Some(decision) = proposal.decisions.last() { format!("Decisão de {}: {}", decision.author, decision.rationale) }
        else { "Aprovar ou rejeitar exige parecer registrado e decisão sua.".into() };
    ui.text(&note, decisions.cut_top(22.0), 10.0, 400, c.dim);
    ui.field(decisions.cut_top(31.0), Field::CouncilReason, "Sua justificativa para a decisão…", None, 11.0);
    decisions.cut_top(6.0);
    let buttons = decisions.cut_top(29.0).columns(3, 6.0);
    for (cell, label, choice) in [(buttons[0], "Aprovar", Choice::Approve), (buttons[1], "Rejeitar", Choice::Reject), (buttons[2], "Adiar", Choice::Defer)] {
        if proposal.can_decide(choice) { ui.button(cell, None, label, Kind::Normal, Act::IdeaDecide(proposal.id.clone(), choice)); }
        else { ui.center(label, cell, 11.0, 400, c.faint); }
    }
}

fn command(ui: &mut Ui, r: Rect) {
    let (st, c) = (ui.st, ui.c);
    ui.card(r);
    let mut a = r.inset(12.0, 9.0);
    let mut head = a.cut_top(23.0);
    let microphone = head.cut_right(28.0);
    if st.voice_listening { ui.p.fill(microphone, 10.0, c.good.alpha(0.2)); }
    ui.icon_button(microphone, g::MIC, if st.cfg.ai.voice { "Desligar voz" } else { "Ativar voz local" }, Act::VoiceToggle);
    let target = st.agent_target.as_ref().and_then(|(p, id)| st.agent_sessions.sessions.iter().find(|s| s.provider == *p && &s.id == id));
    let label = target.map(|s| format!("{} · {}", s.provider.name(), &s.id[..8])).unwrap_or_else(|| "Selecione uma sessão para dar instruções".into());
    ui.button(head, Some(g::DOWN), &label, Kind::Quiet, Act::ToggleHomeSessions);
    let mut field = a.cut_top(32.0);
    let send = field.cut_right(66.0);
    field.cut_right(6.0);
    ui.field(field, Field::AgentCommand, "Uma instrução para o agente…", None, 12.0);
    ui.button(send, None, if st.command_pending { "…" } else { "Enviar" }, Kind::Primary, Act::AgentSend);
    a.cut_top(6.0);
    let buttons = a.cut_top(28.0).columns(2, 6.0);
    ui.button(buttons[0], Some(g::PLAY), "Continuar", Kind::Normal, Act::AgentContinue);
    ui.button(buttons[1], Some(g::INFO), "Me entregue status", Kind::Normal, Act::AgentStatus);
    let status = if !st.command_status.is_empty() { &st.command_status } else if !st.voice_status.is_empty() { &st.voice_status } else { "Somente ações explícitas · voz opcional" };
    ui.text(status, a, 10.0, 400, c.dim);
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
    if st.cfg.home.sessions {
        let filter = head.cut_right(140.0);
        let label = st.activity_provider.map_or("Todos os agentes", |p| p.name());
        ui.button(filter, Some(g::DOWN), label, Kind::Quiet, Act::Open(What::Menu(Menu::ActivityProvider)));
    }
    ui.text(if st.cfg.home.sessions { "Sessões dos agentes" } else { tr("Activity") }, head, 13.0, 600, c.text);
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
    if a.h < ACTIVITY_ROW { ui.text("Abra o aplicativo para consultar as sessões", a, 11.0, 400, c.dim); return; }
    let pages = total.div_ceil(capacity);
    let page = st.activity_page.min(pages - 1);
    let start = page * capacity;
    for index in start..(start + capacity).min(total) {
        let mut row = a.cut_top(ACTIVITY_ROW);
        if index < session_count {
            let item = &sessions[index];
            let select = row.cut_right(30.0);
            let selected = st.agent_target.as_ref().is_some_and(|(p, id)| *p == item.provider && id == &item.id);
            if selected { ui.p.fill(select, 8.0, c.accent.alpha(0.18)); }
            ui.icon_button(select.center(26.0, 28.0), if selected { g::CHECK } else { g::BOLT }, "Usar esta sessão para instruções", Act::SelectAgentSession(item.provider, item.id.clone()));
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
            ui.text(title, rect(row.x, row.y + 20.0, row.w, 18.0), 11.0, 400, c.dim);
            let hit = ui.spot(row, &format!("{target} · {} · {title}", item.provider.name()), 7.0, Act::OpenAgentSession(item.provider, item.id.clone()));
            hit.tip = Some(if item.exact_open { target.to_owned() } else { format!("{target} · {}", tr("This app does not expose a verified existing-session link")) });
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

pub fn ago(st: &State, utc: i64) -> String {
    let s = (super::bar::utc(st) - utc).max(0);
    match s {
        0..=59 => tr("now").into(),
        60..=3599 => format!("{} {}", s / 60, tr("min")),
        3600..=86399 => format!("{} {}", s / 3600, tr("h")),
        _ => smooth_core::i18n::plural((s / 86400) as u64, "day", "days"),
    }
}

pub fn body(ui: &mut Ui) { let area = ui.p.area(); content(ui, area); }

/// Also used by the media widget outside the dedicated agent panel.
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
    if let Some(cmd) = prev { ui.icon_button(p, g::PREV, tr("Previous"), Act::Media(cmd)); }
    if let Some(cmd) = toggle {
        ui.p.circle(k.cx(), k.cy(), 16.0, c.text);
        let ink = if c.dark { smooth_core::color::rgb(0x111114) } else { smooth_core::color::Color::WHITE };
        ui.p.icon(if playing { g::PAUSE } else { g::PLAY }, k, 14.0, ink);
        ui.spot(k, if playing { tr("Pause") } else { tr("Play") }, 16.0, Act::Media(cmd));
    }
    if let Some(cmd) = next { ui.icon_button(n, g::NEXT, tr("Next"), Act::Media(cmd)); }
}
