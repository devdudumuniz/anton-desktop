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

pub fn size(st: &State, ctx: Ctx) -> (f32, f32) {
    let available = ((ctx.w - 24.0).max(240.0), (ctx.h - 90.0).max(360.0));
    if st.chat.wide { available } else { (560.0_f32.min(available.0), 760.0_f32.min(available.1)) }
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
    ui.text(smooth_core::APP, head.cut_top(26.0), 20.0, 600, c.text);
    super::chat::context(ui, head);
    let controls = a.cut_bottom(158.0);
    a.cut_bottom(12.0);
    // Only the upper pane scrolls. Voice, send and the draft stay in the same place.
    if a.h < 356.0 { ui.out.body = Some((a, 440.0)); } else { content(ui, a); }
    super::chat::composer(ui, controls);
}

fn content(ui: &mut Ui, mut a: Rect) {
    let st = ui.st;
    if st.chat.team && !st.dialog.open && st.chat.menu.is_none() {
        ui.segments(a.cut_top(32.0), &[
            ("Chat".into(), false, Act::Chat(crate::chat::Action::Chat)),
            ("Tarefas".into(), st.home_tab == HomeTab::Tasks, Act::HomeTab(HomeTab::Tasks)),
            ("Ideias".into(), st.home_tab == HomeTab::Ideas, Act::HomeTab(HomeTab::Ideas)),
            ("Conselho".into(), st.home_tab == HomeTab::Council, Act::HomeTab(HomeTab::Council)),
        ]);
        a.cut_top(10.0);
        match st.home_tab {
            HomeTab::Tasks => team_tasks(ui, a),
            HomeTab::Ideas => ideas(ui, a),
            HomeTab::Council => council(ui, a),
        }
    } else {
        ui.card(a);
        ui.p.stroke(a, 16.0, 1.0, ui.c.text.alpha(0.1));
        let mut inside = a.inset(12.0, 10.0);
        super::chat::toolbar(ui, inside.cut_top(34.0));
        inside.cut_top(9.0);
        if let Some(which) = st.chat.menu {
            super::chat::menu(ui, inside, which);
        } else if st.dialog.open {
            if st.dialog.index == 0 && st.dialog.reading.is_some() && inside.h > 355.0 {
                let open = crate::chat::catalog(st).iter().filter(|s| s.status.open_turn()).count().min(3);
                super::chat::sessions(ui, inside.cut_top(34.0 + open as f32 * 41.0), true);
                ui.p.fill(inside.cut_top(1.0), 0.0, ui.c.track);
            }
            response(ui, inside);
        } else if st.home_sessions && st.cfg.home.activity {
            activity(ui, inside);
        } else {
            super::chat::sessions(ui, inside, false);
        }
    }
}

/// A read-only answer, distinct from the explicit action that confirms a prepared send.
fn response(ui: &mut Ui, r: Rect) {
    let (st, c) = (ui.st, ui.c);
    let mut a = r.inset(2.0, 3.0);
    let mut head = a.cut_top(28.0);
    ui.button(head.cut_left(74.0), Some(g::BACK), "Voltar", Kind::Quiet, Act::AssistantBack);
    head.cut_left(6.0);
    ui.icon_button(head.cut_right(28.0), g::DELETE, "Limpar conversa privada", Act::AssistantClear)
        .tip = Some("Limpa as respostas e o rascunho deste painel. Tarefas em andamento continuam.".into());
    ui.text("Anton", head, 14.0, 600, c.text);
    a.cut_top(8.0);

    let count = st.dialog.history.len();
    let index = st.dialog.index.min(count.saturating_sub(1));
    let mut history = a.cut_bottom(26.0);
    if index + 1 < count {
        ui.icon_button(history.cut_right(26.0), g::LEFT, "Resposta mais antiga", Act::AssistantHistory(1));
    }
    if index > 0 {
        ui.icon_button(history.cut_right(26.0), g::RIGHT, "Resposta mais recente", Act::AssistantHistory(-1));
    }
    let position = if count == 0 { "Conversa privada".into() } else { format!("Resposta {} de {count}", index + 1) };
    ui.text(&position, history, 10.5, 400, c.faint);
    a.cut_bottom(6.0);

    // History is read-only. Even an outstanding confirmation belongs only to the
    // newest answer, never to whichever older reply the user happens to be reading.
    let latest = st.dialog.index == 0;
    if latest && st.dialog.zuza_catalog {
        zuza_sessions(ui, a);
        return;
    }
    if let Some(r) = st.dialog.zuza_review.as_ref().filter(|_| latest) {
        use crate::zuza::Action;
        let row = a.cut_bottom(32.0);
        if r.pending_attempt.is_some() {
            let buttons = row.columns(2, 6.0);
            ui.button(buttons[0], None, "Confirmei o recebimento", Kind::Quiet, Act::Zuza(Action::Checked(r.nonce)));
            ui.button(buttons[1], None, "Confirmei a recusa", Kind::Quiet, Act::Zuza(Action::Rejected(r.nonce)));
        } else if r.has_pair() {
            let buttons = row.columns(2, 6.0);
            ui.button(buttons[0], None, "Só executar", Kind::Quiet, Act::Zuza(Action::Confirm(r.nonce)));
            ui.button(buttons[1], Some(g::CHECK), "Executar e revisar", Kind::Primary, Act::Zuza(Action::ConfirmPlan(r.nonce)));
        } else {
            let (label, action) = if r.blocked { ("Conferi no Zuza · liberar sem enviar", Action::Checked(r.nonce)) }
                else if r.notifying() { ("Confirmar aviso de falha", Action::Confirm(r.nonce)) }
                else if r.resuming() { ("Confirmar revisão deste commit", Action::Confirm(r.nonce)) }
                else { ("Confirmar envio pelo Zuza", Action::Confirm(r.nonce)) };
            ui.button(row, Some(g::CHECK), label, Kind::Primary, Act::Zuza(action));
        }
        a.cut_bottom(8.0);
    }
    if let Some(review) = st.dialog.interrupt.as_ref().filter(|r| latest && !r.turn.is_empty()) {
        ui.button(a.cut_bottom(32.0), Some(g::STOP), "Confirmar interrupção deste turno", Kind::Quiet, Act::InterruptTurn(review.nonce));
        a.cut_bottom(8.0);
    }
    if let Some(id) = st.dialog.check_receipt.as_ref().filter(|_| latest) {
        let choices = a.cut_bottom(32.0).columns(2, 6.0);
        ui.button(choices[0], Some(g::CHECK), "Confirmei o recebimento", Kind::Quiet, Act::AgentReceiptChecked((id.clone(), true)));
        ui.button(choices[1], None, "Confirmei a recusa", Kind::Quiet, Act::AgentReceiptChecked((id.clone(), false)));
        a.cut_bottom(8.0);
    }
    if latest && st.dialog.confirm.is_some() {
        let mut confirm = a.cut_bottom(58.0);
        ui.text("Revise o destino e a instrução antes de enviar.", confirm.cut_top(20.0), 10.5, 400, c.dim);
        confirm.cut_top(4.0);
        ui.button(confirm.cut_top(32.0), Some(g::CHECK), "Confirmar envio", Kind::Primary, Act::AgentConfirm);
        a.cut_bottom(8.0);
    }

    if latest && !st.dialog.choices.is_empty() {
        // Keep room for the answer on short displays. Remaining destinations are
        // still reachable through the existing selector in the composer.
        let capacity = (((a.h - 154.0).max(0.0) / 36.0).floor() as usize).clamp(1, 5);
        let shown = capacity.min(st.dialog.choices.len());
        let more = shown < st.dialog.choices.len();
        let mut choices = a.cut_bottom(24.0 + shown as f32 * 36.0 + if more { 24.0 } else { 0.0 });
        ui.text("Qual conversa você quer usar?", choices.cut_top(24.0), 11.0, 600, c.text);
        for (provider, id) in st.dialog.choices.iter().take(shown) {
            let row = choices.cut_top(36.0).inset(0.0, 2.0);
            let session = st.agent_sessions.sessions.iter().find(|s| s.provider == *provider && s.id == *id);
            let title = session.map(|s| if s.project.is_empty() { s.title.as_str() } else { s.project.as_str() })
                .filter(|title| !title.is_empty()).unwrap_or("Sessão sem projeto identificado");
            let label = format!("{} · {title}", provider.name());
            ui.p.fill(row, 8.0, c.track);
            ui.text(&label, row.inset(9.0, 0.0), 11.0, 400, if session.is_some() { c.text } else { c.faint });
            if session.is_some() {
                ui.spot(row, &label, 8.0, Act::SelectAgentSession(*provider, id.clone())).tip = Some(label.clone());
            }
        }
        if more {
            ui.button(choices.cut_top(22.0), Some(g::DOWN), "Mais destinos", Kind::Quiet, Act::ToggleHomeSessions)
                .tip = Some("O seletor abaixo contém os demais agentes e sessões.".into());
        }
        a.cut_bottom(8.0);
    }

    let Some(reply) = st.dialog.history.get(index) else {
        ui.empty(a, g::TEXT, "A conversa está pronta", "Pergunte ao Anton por voz ou pelo campo abaixo.");
        return;
    };
    if latest && st.dialog.reading.is_some() && a.h > 146.0 {
        super::chat::reading(ui, &mut a);
    }
    answer_text(ui, a, reply);
}

fn zuza_sessions(ui: &mut Ui, mut a: Rect) {
    use crate::zuza::Action;
    let z = &ui.st.zuza;
    let c = ui.c;
    let pages = z.rows.len().max(1).div_ceil(3);
    let index = z.page.min(pages - 1);
    let mut nav = a.cut_bottom(30.0);
    ui.button(nav.cut_left(122.0), Some(g::CLOCK), "Ver retorno", Kind::Quiet, Act::Zuza(Action::Refresh));
    if index + 1 < pages { ui.icon_button(nav.cut_right(30.0), g::RIGHT, "Próximas sessões", Act::Zuza(Action::Page(1))); }
    if index > 0 { ui.icon_button(nav.cut_right(30.0), g::LEFT, "Sessões anteriores", Act::Zuza(Action::Page(-1))); }
    ui.right(&format!("{} / {pages}", index + 1), nav, 11.0, 400, c.faint);
    ui.text(&format!("Zuza · {} · {} sessões", z.project, z.rows.len()), a.cut_top(30.0), 13.0, 600, c.text);
    if z.rows.is_empty() {
        ui.empty(a, g::TEXT, "Nenhuma sessão carregada", "Confira o projeto em Configurações → IA.");
        return;
    }
    let height = (a.h / 3.0).min(72.0);
    for s in z.rows.iter().skip(index * 3).take(3) {
        let row = a.cut_top(height).inset(0.0, 3.0);
        let name = if s.title.is_empty() { "Sem título" } else { &s.title };
        let source = if s.parent.is_some() { "Vinculada" } else { "Raiz" };
        let label = format!("{source} · {} · {}", s.agent, s.status);
        ui.p.fill(row, 10.0, c.track);
        let mut body = row.inset(12.0, 3.0);
        let mut first = body.cut_top(body.h * 0.52);
        if z.target.as_ref() == Some(&s.id) { ui.right("Selecionada", first.cut_right(84.0), 10.0, 600, c.good); }
        ui.text(name, first, 12.0, 600, c.text);
        ui.text(&label, body, 10.5, 400, c.dim);
        ui.spot(row, name, 10.0, Act::Zuza(Action::Select(s.id.clone()))).tip = Some(format!("{} · {} · {}", s.title, s.project, s.id));
    }
}

/// Native DirectWrite wrapping, with line-aligned vertical pages. Long paragraphs,
/// explicit newlines and long unbroken paths remain readable across every page.
fn answer_text(ui: &mut Ui, mut a: Rect, reply: &smooth_core::assistant::Reply) {
    let (st, c) = (ui.st, ui.c);
    let mut footer = a.cut_bottom(24.0);
    a.cut_bottom(6.0);
    let size = 12.0;
    let line = ui.p.height("Ág", size, 400, a.w.max(1.0)).max(14.0);
    let height = ((a.h / line).floor().max(1.0) * line).min(a.h.max(0.0));
    if height <= 0.0 || a.w <= 0.0 { return; }
    let mut blocks = Vec::new();
    let mut total = 0.0;
    for (text, summary) in std::iter::once((reply.summary.as_str(), true)).chain(reply.details.iter().map(|text| (text.as_str(), false))) {
        if !blocks.is_empty() { total += line; }
        // Split only existing line breaks, leaving native wrapping responsible for
        // words/graphemes. No excerpt, byte slicing or ellipsis replaces the answer.
        for text in text.split('\n') {
            let text = text.strip_suffix('\r').unwrap_or(text);
            let measured = ui.p.height(text, size, 400, a.w);
            let h = (((measured / line) - 0.001).ceil().max(1.0)) * line;
            blocks.push((text, total, h, summary));
            total += h;
        }
    }
    let pages = ((total / height).ceil() as usize).max(1);
    let page = st.dialog.page.min(pages - 1);
    let offset = page as f32 * height;
    let viewport = rect(a.x, a.y, a.w, height);
    ui.p.clip(viewport);
    for (text, top, h, summary) in blocks {
        if top + h <= offset || top >= offset + height { continue; }
        ui.para(text, rect(a.x, a.y + top - offset, a.w, h), size, if summary { c.text } else { c.dim });
    }
    ui.p.unclip();
    if page + 1 < pages {
        ui.icon_button(footer.cut_right(24.0), g::RIGHT, "Próxima página da resposta", Act::AssistantPage(1, pages));
    }
    if page > 0 {
        ui.icon_button(footer.cut_right(24.0), g::LEFT, "Página anterior da resposta", Act::AssistantPage(-1, pages));
    }
    ui.right(&format!("{}/{}", page + 1, pages), footer.cut_right(48.0), 10.0, 400, c.dim);
    ui.text(if page == 0 { "Resumo e detalhes" } else { "Continuação" }, footer, 10.0, 400, c.faint);
}

fn team_tasks(ui: &mut Ui, r: Rect) {
    use smooth_core::team::Status;
    let (st, c) = (ui.st, ui.c);
    ui.card(r);
    let mut a = r.inset(12.0, 10.0);
    let mut head = a.cut_top(26.0);
    ui.icon_button(head.cut_right(28.0), g::DOWNLOAD, "Exportar tarefas locais para todo.md", Act::ExportTeamTasks);
    ui.text("Checklist da equipe digital", head, 13.0, 600, c.text);
    let remote = &st.zuza.tasks;
    let done = st.team.tasks.iter().filter(|t| t.status == Status::Completed).count() + remote.iter().filter(|t| t.done).count();
    let pending = st.team.tasks.len() + remote.len() - done;
    let mut summary = a.cut_top(28.0);
    let filter = summary.cut_right(132.0);
    ui.text(&format!("{pending} sem conclusão · {done} concluídas"), summary, 11.0, 400, c.dim);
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
    let external: Vec<_> = remote.iter().filter(|t| t.done == st.team_completed).collect();
    if tasks.is_empty() && external.is_empty() {
        let hint = if !st.cfg.ai.team_tasks { "Ative Tarefas da equipe em IA" } else if !st.team.note.is_empty() { &st.team.note } else { "Nenhuma tarefa publicada nesta lista" };
        ui.empty(a, g::TODO, "Checklist geral da equipe", hint);
        return;
    }
    let capacity = ((a.h / 44.0).floor() as usize).max(1);
    if a.h < 44.0 { return; }
    let pages = (tasks.len() + external.len()).div_ceil(capacity);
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
    // Keep remote identifiers and permissions out of local edit, dispatch and export paths.
    let first_remote = (page * capacity).saturating_sub(tasks.len());
    let local_on_page = tasks.len().saturating_sub(page * capacity).min(capacity);
    for task in external.iter().skip(first_remote).take(capacity - local_on_page) {
        let mut row = a.cut_top(44.0);
        let ink = if task.done { c.good } else { c.dim };
        let check = row.cut_left(24.0).center(15.0, 15.0);
        ui.p.stroke(check, 4.0, 1.2, ink);
        if task.done { ui.p.icon(g::CHECK, check, 12.0, ink); }
        let w = (ui.p.measure(&task.status, 10.0, 600) + 12.0).min(row.w * 0.46);
        let badge = rect(row.right() - w, row.y + 1.0, w, 19.0);
        ui.p.fill(badge, 7.0, ink.alpha(0.13));
        ui.center(&task.status, badge, 10.0, 600, ink);
        ui.text(&task.title, rect(row.x + 4.0, row.y, (row.w - w - 10.0).max(0.0), 21.0), 12.0, 600, c.text);
        let detail = format!("Zuza · {} · {}", task.agent, task.role);
        ui.text(&detail, rect(row.x + 4.0, row.y + 21.0, row.w - 8.0, 18.0), 11.0, 400, c.dim);
        ui.spot(row, &task.title, 8.0, Act::Zuza(crate::zuza::Action::Task(task.id.clone()))).tip =
            Some(format!("{detail} · {} · {}", task.status, task.updated));
    }
    if pages > 1 {
        ui.icon_button(footer.cut_right(24.0), g::RIGHT, tr("Next page"), Act::TeamPage(1, capacity));
        ui.icon_button(footer.cut_right(24.0), g::LEFT, tr("Previous page"), Act::TeamPage(-1, capacity));
        ui.right(&format!("{}/{}", page + 1, pages), footer.cut_right(40.0), 10.0, 400, c.dim);
    }
    let caption = if st.zuza.task_read_at.is_some() {
        format!("Equipe · Zuza consultado {}", st.zuza.task_age())
    } else { "Todos os agentes e projetos · tarefas publicadas".into() };
    ui.text(&caption, footer, 9.5, 400, c.faint);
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
    ui.text(council_message(st, "Selecione uma proposta para abrir o Conselho"), footer, 10.0, 400, c.dim);
}

fn council_message<'a>(st: &'a State, fallback: &'a str) -> &'a str {
    if !st.council_read_error.is_empty() { &st.council_read_error }
    else if !st.council_error.is_empty() { &st.council_error }
    else { fallback }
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
        ui.empty(a, g::PERSON, "Escolha uma ideia para avaliar", council_message(st, "Registre ou selecione uma proposta na aba Ideias."));
        return;
    };
    ui.text(&proposal.title, a.cut_top(25.0), 12.5, 600, c.text);
    ui.text(&format!("{} · {} pareceres registrados", proposal.status.label(), proposal.reviews.len()), a.cut_top(20.0), 10.5, 400, c.dim);
    let mut request = a.cut_top(30.0);
    let action = request.cut_right(194.0);
    if !proposal.status.is_final() { ui.button(action, Some(g::PERSON), "Solicitar parecer ao agente", Kind::Normal, Act::IdeaReview(proposal.id.clone())); }
    if !proposal.status.is_final() { ui.text("Destino escolhido abaixo", request, 10.0, 400, c.dim); }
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
    let note = if !st.council_read_error.is_empty() { st.council_read_error.clone() }
        else if !st.council_error.is_empty() { st.council_error.clone() }
        else if let Some(decision) = proposal.decisions.last() { format!("Decisão de {}: {}", decision.author, decision.rationale) }
        else { "Aprovar ou rejeitar exige parecer registrado e decisão sua.".into() };
    let line = decisions.cut_top(22.0);
    ui.text(&note, line, 10.0, 400, c.dim);
    ui.spot(line, &note, 4.0, Act::None).tip = Some(note.clone());
    if !st.council_read_error.is_empty() { return; }
    if proposal.status.is_final() {
        if proposal.status == smooth_core::council::Status::Approved {
            ui.button(decisions.cut_top(30.0), Some(g::TODO), "Vincular à checklist", Kind::Primary, Act::IdeaToTask(proposal.id.clone()));
            ui.text("Preserva a decisão e não inicia uma execução.", decisions, 10.0, 400, c.dim);
        }
        return;
    }
    ui.field(decisions.cut_top(31.0), Field::CouncilReason, "Sua justificativa para a decisão…", None, 11.0);
    decisions.cut_top(6.0);
    let buttons = decisions.cut_top(29.0).columns(3, 6.0);
    for (cell, label, choice) in [(buttons[0], "Aprovar", Choice::Approve), (buttons[1], "Rejeitar", Choice::Reject), (buttons[2], "Adiar", Choice::Defer)] {
        if proposal.can_decide(choice) { ui.button(cell, None, label, Kind::Normal, Act::IdeaDecide(proposal.id.clone(), choice)); }
        else { ui.center(label, cell, 11.0, 400, c.faint); }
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
        if i == 0 && !st.stats.cpu_valid || i == 1 && !sampled {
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
    let total = snapshot.activities.len();
    let mut a = r.inset(3.0, 4.0);
    let mut head = a.cut_top(26.0);
    ui.right(&total.to_string(), head.cut_right(36.0), 12.0, 600, c.dim);
    ui.text("Atividade publicada", head, 13.0, 600, c.text);
    if total == 0 {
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
        let row = a.cut_top(ACTIVITY_ROW);
        let item = snapshot.activities[index];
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
    ui.text(tr("Heartbeat: up to 120 s"), footer, 10.5, 400, c.faint);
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
