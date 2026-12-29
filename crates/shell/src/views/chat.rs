//! Native conversational panel. A provider tab filters metadata; only the explicit
//! destination button selects a conversation. No provider, session or model is synthesized.
use crate::chat::{self, Action, Filter, Menu, LINE};
use crate::state::*;
use crate::ui::*;
use smooth_core::date::minutes;
use smooth_core::health;
use smooth_core::sessions::{Provider, Session as Conversation, Status};
use smooth_core::{rect, Rect};

fn tool(ui: &mut Ui, r: Rect, glyph: char, label: &str, action: Act) {
    ui.icon_button(r, glyph, label, action).tip = Some(label.into());
}

pub fn context(ui: &mut Ui, mut a: Rect) {
    let (st, c) = (ui.st, ui.c);
    let next = st.reminders.as_ref().and_then(|list| list.items.iter()
        .filter(|r| r.enabled && r.at >= st.now).min_by_key(|r| r.at));
    if let Some(r) = next {
        ui.p.icon(g::BELL, a.cut_left(16.0), 12.0, c.accent);
        a.cut_left(4.0);
        let day = (r.at.div_euclid(86400) - st.now.div_euclid(86400)).max(0);
        let when = match day { 0 => String::new(), 1 => "Amanhã · ".into(), n => format!("Em {n} dias · ") };
        let time = format!("{when}{}", st.clock(minutes(r.at)));
        ui.text(&time, a.cut_left(ui.p.measure(&time, 12.0, 600) + 4.0), 12.0, 600, c.accent);
        ui.text(&format!("·  {}", r.text), a, 12.0, 400, c.dim);
    } else {
        ui.text("Agentes e equipe digital", a, 12.0, 400, c.dim);
    }
}

fn logo(ui: &mut Ui, provider: Provider, r: Rect) {
    let names: &[&str] = match provider {
        Provider::Codex => &["Codex", "OpenAI Codex"],
        Provider::Claude => &["Claude Code", "Claude"],
        Provider::Antigravity => &["Antigravity", "Google Antigravity"],
    };
    let app = names.iter().find_map(|name| ui.st.apps.iter().find(|a| a.name.eq_ignore_ascii_case(name)));
    if let Some(image) = app.and_then(|a| ui.st.icon(&a.id)) {
        ui.p.image_fit(&image, r, 1.0);
    } else {
        let initials = match provider { Provider::Codex => "CX", Provider::Claude => "CL", Provider::Antigravity => "AG" };
        ui.center(initials, r, 10.0, 600, ui.c.dim);
    }
}

pub fn toolbar(ui: &mut Ui, mut a: Rect) {
    let (st, c) = (ui.st, ui.c);
    let tight = a.w < 388.0;
    let w = if tight { 25.0 } else { 35.0 };
    tool(ui, a.cut_right(w), g::CLOSE, "Fechar painel", Act::Close);
    if !tight {
        tool(ui, a.cut_right(w), if st.chat.wide { '\u{E923}' } else { '\u{E740}' },
            if st.chat.wide { "Restaurar tamanho" } else { "Maximizar painel" }, Act::Chat(Action::Maximize));
    }
    tool(ui, a.cut_right(w), '\u{E10C}', "Mais opções", Act::Chat(Action::Menu(Menu::More)));
    tool(ui, a.cut_right(22.0), g::DOWN, "Escolher conversa", Act::Chat(Action::Menu(Menu::Target)));
    if !tight { tool(ui, a.cut_right(28.0), g::ADD, "Nova conversa local · preservar o histórico", Act::Chat(Action::New)); }
    a.w = a.w.min(256.0);
    ui.p.fill(a, 12.0, c.well);
    let mut tabs = a.inset(2.0, 2.0);
    let first = tabs.cut_left((tabs.w * 0.32).min(82.0));
    let all = st.activity_provider.is_none() && st.chat.menu.is_none();
    if all { ui.p.fill(first, 10.0, c.text.alpha(0.18)); }
    ui.center("Chat", first, 12.5, 600, c.text);
    ui.spot(first, "Chat · todas as sessões", 9.0, Act::Chat(Action::Chat)).role = Role::Radio(all);
    let providers = [Provider::Codex, Provider::Claude, Provider::Antigravity];
    for (p, cell) in providers.into_iter().zip(tabs.columns(3, 0.0)) {
        let active = st.activity_provider == Some(p) && st.chat.menu.is_none();
        if active { ui.p.fill(cell, 10.0, c.text.alpha(0.18)); }
        logo(ui, p, cell.center(20.0, 20.0));
        let tip = format!("Filtrar sessões de {}", p.name());
        let hit = ui.spot(cell, &tip, 9.0, Act::Chat(Action::Provider(Some(p))));
        hit.role = Role::Radio(active);
        hit.tip = Some(tip);
    }
}

pub fn sessions(ui: &mut Ui, r: Rect, preview: bool) {
    let (st, c) = (ui.st, ui.c);
    let mut a = r;
    let mut h = a.cut_top(30.0);
    let tight = a.w < 340.0;
    if !preview {
        if !tight { tool(ui, h.cut_right(31.0), '\u{E8A9}', "Alternar lista compacta", Act::Chat(Action::Compact)); }
        tool(ui, h.cut_right(31.0), '\u{E71C}', "Filtrar por estado", Act::Chat(Action::Menu(Menu::Filter)));
        tool(ui, h.cut_right(31.0), g::SEARCH, "Pesquisar sessões", Act::Chat(Action::Search));
        if !tight { tool(ui, h.cut_right(31.0), g::REFRESH, "Atualizar sessões", Act::Chat(Action::Refresh)); }
    }
    let rows = chat::catalog(st);
    let active = rows.iter().filter(|s| s.status.running()).count();
    let title = match st.chat.filter {
        Filter::All => "Sessões", Filter::Active => "Em andamento",
        Filter::Waiting => "Aguardando", Filter::Recent => "Recentes",
    };
    ui.text(title, h.cut_left(ui.p.measure(title, 14.0, 600) + 10.0), 14.0, 600, c.text);
    if h.w >= 58.0 {
        let text = format!("{active} {}", if active == 1 { "ativa" } else { "ativas" });
        let tag = h.cut_left((ui.p.measure(&text, 11.5, 600) + 14.0).min(h.w)).inset(0.0, 4.0);
        ui.p.fill(tag, 7.0, c.accent.alpha(0.16));
        ui.center(&text, tag, 11.5, 600, c.accent);
    }
    if st.chat.search && !preview {
        ui.field(a.cut_top(32.0), Field::SessionSearch, "Pesquisar por título, projeto ou agente", Some(g::SEARCH), 12.0);
    }
    if !st.cfg.home.sessions || rows.is_empty() {
        if preview { return; }
        let (message, action) = if !st.cfg.home.sessions {
            ("Sessões locais desativadas", Act::Open(What::Settings(Page::Ai)))
        } else if st.chat.search || st.activity_provider.is_some() || st.chat.filter != Filter::All {
            ("Nenhuma sessão encontrada", Act::Chat(Action::Chat))
        } else {
            ("Nenhuma sessão disponível", Act::Chat(Action::Refresh))
        };
        let mut block = a.center(a.w, 78.0);
        ui.center(message, block.cut_top(29.0), 13.0, 600, c.text);
        let label = match &action { Act::Open(_) => "Configurar IA", Act::Chat(Action::Chat) => "Limpar filtros", _ => "Atualizar" };
        ui.button(block.cut_top(30.0).center(138.0, 30.0), None, label, Kind::Quiet, action);
        return;
    }
    let row_h = if preview { 41.0 } else if st.chat.compact { 36.0 } else { 52.0 };
    let footer = if preview { Rect::default() } else { a.cut_bottom(26.0) };
    let section = if preview || st.chat.filter != Filter::All { 0.0 } else { 30.0 };
    let cap = ((a.h - section).max(0.0) / row_h).floor().max(1.0) as usize;
    let pages = rows.len().div_ceil(cap);
    let page = if preview { 0 } else { st.chat.page.min(pages - 1) };
    let mut split = false;
    for s in rows.iter().skip(page * cap).take(cap) {
        let recent = !s.status.open_turn();
        if preview && recent { break; }
        if recent && !split && st.chat.filter == Filter::All && a.h >= row_h + 30.0 {
            ui.text("Recentes", a.cut_top(30.0), 13.5, 600, c.text);
            split = true;
        }
        if a.h < row_h { break; }
        session_row(ui, a.cut_top(row_h), s, preview || st.chat.compact || recent && s.status == Status::Recent);
    }
    if !preview && pages > 1 {
        let mut foot = footer;
        if page + 1 < pages { tool(ui, foot.cut_right(27.0), g::RIGHT, "Próxima página", Act::Chat(Action::Page(page + 1))); }
        if page > 0 { tool(ui, foot.cut_right(27.0), g::LEFT, "Página anterior", Act::Chat(Action::Page(page - 1))); }
        ui.right(&format!("{} / {pages}", page + 1), foot, 11.0, 400, c.dim);
    }
}

fn session_row(ui: &mut Ui, mut row: Rect, s: &Conversation, compact: bool) {
    let (st, c) = (ui.st, ui.c);
    let label = s.status.description();
    let title = chat::title(s);
    let age = if s.updated_at > 0 && s.updated_at <= super::bar::utc(st) { super::home::ago(st, s.updated_at) } else { String::new() };
    let selected = st.agent_target.as_ref().is_some_and(|(p, id)| *p == s.provider && *id == s.id);
    if selected { ui.p.fill(row.inset(0.0, 2.0), 9.0, c.accent.alpha(0.09)); }
    let mark = row.cut_left(36.0);
    let icon_size = if compact { 18.0 } else { 24.0 };
    logo(ui, s.provider, mark.center(icon_size, icon_size));
    let select = format!("Usar como destino · {} · {title} · {age}", s.provider.name());
    let hit = ui.spot(mark, &select, 8.0, Act::SelectAgentSession(s.provider, s.id.clone()));
    hit.tip = Some(select.clone());
    hit.role = Role::Radio(selected);
    let body = row;
    let active = s.status.open_turn();
    let status = if compact && s.status == Status::Recent && !age.is_empty() { age.as_str() } else { label };
    let badge = row.cut_right((ui.p.measure(status, 11.5, 600) + 14.0).min(row.w * 0.42));
    let badge = badge.center(badge.w, 23.0);
    if active {
        ui.p.fill(badge, 7.0, c.accent.alpha(0.14));
        ui.center(status, badge, 11.5, 600, c.accent);
    } else { ui.right(status, badge, 11.5, 400, c.dim); }
    row.cut_right(6.0);
    let detail = if s.project.is_empty() || s.project == title || smooth_core::sessions::uuid(&s.project) { age }
        else if age.is_empty() { s.project.clone() } else { format!("{} · {age}", s.project) };
    if compact || detail.is_empty() { ui.text(title, row, 13.0, 400, c.text); }
    else {
        let mut line = row.center(row.w, 40.0);
        ui.text(title, line.cut_top(22.0), 13.5, 600, c.text);
        ui.text(&detail, line, 11.5, 400, c.dim);
    }
    let target = if s.exact_open { "Abrir conversa" } else { "Mostrar aplicativo · escolha a conversa nele" };
    let tip = format!("{target} · {} · {title} · {label} · {detail}", s.provider.name());
    let hit = ui.spot(body, &tip, 8.0, Act::OpenAgentSession(s.provider, s.id.clone()));
    hit.tip = Some(tip);
    hit.alt = Act::SelectAgentSession(s.provider, s.id.clone());
}

pub fn menu(ui: &mut Ui, mut a: Rect, which: Menu) {
    use crate::documents::Source;
    use crate::zuza::Action as Z;
    let st = ui.st;
    let mut head = a.cut_top(33.0);
    tool(ui, head.cut_left(29.0), g::BACK, "Voltar", Act::Chat(Action::Menu(which)));
    let name = match which {
        Menu::More => "Mais opções", Menu::Target => "Destino da mensagem", Menu::Context => "Adicionar contexto",
        Menu::Tools => "Ferramentas", Menu::Filter => "Filtrar sessões", Menu::Mode => "Modo e permissões",
    };
    ui.text(name, head, 14.0, 600, ui.c.text);
    let mut items = Vec::new();
    let mut add = |label: &str, icon: char, action: Act| items.push((label.to_owned(), icon, action));
    match which {
        Menu::More => {
            add("Tarefas da equipe", g::TODO, Act::HomeTab(HomeTab::Tasks));
            add("Ideias", g::EDIT, Act::HomeTab(HomeTab::Ideas));
            add("Conselho", g::PERSON, Act::HomeTab(HomeTab::Council));
            if st.cfg.home.activity { add("Atividade publicada", g::SPEED, Act::Chat(Action::Published)); }
            add("Nova conversa local", g::ADD, Act::Chat(Action::New));
            if !st.dialog.history.is_empty() { add("Histórico desta conversa", g::CLOCK, Act::AssistantHistory(0)); }
            add("Limpar conversa privada", g::DELETE, Act::AssistantClear);
            add("Configurações de IA", g::SETTINGS, Act::Open(What::Settings(Page::Ai)));
        }
        Menu::Filter => {
            for (status, label) in [(Filter::All, "Todas"), (Filter::Active, "Em andamento"),
                (Filter::Waiting, "Aguardando intervenção"), (Filter::Recent, "Recentes e outras")] {
                add(label, if st.chat.filter == status { g::CHECK } else { g::CLOCK }, Act::Chat(Action::Filter(status)));
            }
        }
        Menu::Target => {
            add("Automático · revisar antes de enviar", g::BOLT, Act::AgentAuto);
            add("Escolher pelo ícone da sessão", g::CODE, Act::ToggleHomeSessions);
            if st.zuza.connected() { add("Sessões do Zuza", g::LINK, Act::Zuza(Z::Browse)); }
            for p in [Provider::Codex, Provider::Claude, Provider::Antigravity] {
                let count = st.agent_sessions.sessions.iter().filter(|s| s.provider == p).count();
                if st.cfg.home.sessions && count > 0 {
                    add(&format!("{} · {count}", p.name()), g::RIGHT, Act::Chat(Action::Provider(Some(p))));
                }
            }
        }
        Menu::Tools => {
            if st.zuza.target.is_some() {
                add("Desmarcar destino", g::BACK, Act::Zuza(Z::ClearTarget));
                add("Conferir vínculo", g::LINK, Act::Zuza(Z::Verify));
                if st.zuza.executor().is_some_and(|b| !b.in_turn) {
                    add(if st.zuza.is_reviewer() { "Retirar revisor" } else { "Usar na revisão" }, g::CHECK, Act::Zuza(Z::Nominate));
                }
                if st.zuza.has_attempt(&st.cfg.ai.zuza_pending) { add("Conferir envio", g::CLOCK, Act::Zuza(Z::CheckAttempt)); }
                else { add("Ver entrega", g::CLOCK, Act::Zuza(Z::Refresh)); }
            } else if st.agent_target.is_some() {
                add("Continuar", g::PLAY, Act::AgentContinue);
                add("Me entregue status", g::INFO, Act::AgentStatus);
            }
            add("Principais consumidores de RAM", g::MEMORY, Act::Chat(Action::Memory));
            add("Resumir arquivo local", g::FILE, Act::ChooseDocument(Source::Text));
            add("Consultar exportação do VESTA", g::FOLDER, Act::ChooseDocument(Source::Vesta));
        }
        Menu::Context => {
            add("Referenciar arquivo pelo caminho", g::FILE, Act::Chat(Action::Pick(false)));
            add("Referenciar pasta pelo caminho", g::FOLDER, Act::Chat(Action::Pick(true)));
            add("Resumir texto localmente", g::TEXT, Act::ChooseDocument(Source::Text));
        }
        Menu::Mode => {
            ui.para("Modo interativo. O modelo é definido na conversa de destino. O Anton não troca o modelo dessa sessão.", a.cut_top(62.0), 12.5, ui.c.dim);
            ui.para(if st.cfg.ai.execution { "O envio exige conferência do destino e confirmação manual." } else { "Envio aos agentes desativado. As consultas locais continuam disponíveis." },
                a.cut_top(62.0), 12.5, ui.c.dim);
            add("Gerenciar permissões de IA", g::SHIELD, Act::Open(What::Settings(Page::Ai)));
        }
    }
    let height = (a.h / items.len().max(1) as f32).min(40.0);
    for (label, icon, action) in items {
        let row = a.cut_top(height).inset(0.0, 1.0);
        let mut text = row.inset(10.0, 0.0);
        ui.p.icon(icon, text.cut_left(24.0), 15.0, ui.c.dim);
        text.cut_left(6.0);
        ui.text(&label, text, 13.0, 400, ui.c.text);
        ui.spot(row, &label, 8.0, action).tip = Some(label.clone());
    }
}

pub fn composer(ui: &mut Ui, r: Rect) {
    let (st, c) = (ui.st, ui.c);
    ui.card(r);
    let mut a = r.inset(8.0, 6.0);
    let mut status = a.cut_top(25.0).inset(6.0, 0.0);
    let voice = st.speaking || st.voice_listening || st.voice_orb_mode == 2;
    let message = if st.speaking { "Respondendo" }
        else if !st.speech_error.is_empty() { &st.speech_error }
        else if !st.voice_preview.is_empty() { &st.voice_preview }
        else if st.voice_orb_mode == 6 || voice { &st.voice_status }
        else if st.command_pending { "Aguardando confirmação de entrega" }
        else if !st.command_status.is_empty() { &st.command_status }
        else { "Use # para incluir arquivos ou pastas." };
    let ink = if voice { smooth_core::color::rgb(0xc9b6ff) } else { c.dim };
    if voice { ui.p.icon(g::MIC, status.cut_left(22.0), 13.0, ink); }
    ui.text(message, status, 12.0, if voice { 600 } else { 400 }, ink);
    ui.spot(status, message, 4.0, Act::None).tip = Some(message.into());
    let mut bottom = a.cut_bottom(31.0);
    ui.p.fill(a, 10.0, c.raised);
    ui.p.stroke(a, 10.0, 1.0, if st.field == Some(Field::AgentCommand) { c.accent } else { c.track });
    let mut row = a.cut_bottom(37.0).inset(6.0, 2.0);
    message_box(ui, a.inset(11.0, 4.0));
    let send = row.cut_right(34.0).center(29.0, 29.0);
    ui.p.fill(send, 15.0, c.accent);
    ui.p.icon('\u{E74A}', send, 15.0, c.on_accent);
    ui.spot(send, "Enviar mensagem", 14.5, Act::AgentSend).tip = Some("Enviar · Enter".into());
    if st.speaking {
        tool(ui, row.cut_right(33.0), g::STOP, "Parar a fala sem interromper tarefas", Act::StopSpeaking);
    } else {
        let mic = row.cut_right(33.0);
        if st.voice_listening { ui.p.fill(mic, 16.0, c.accent.alpha(0.16)); }
        tool(ui, mic, g::MIC, if st.cfg.ai.voice { "Desligar microfone" } else { "Ativar voz local" }, Act::VoiceToggle);
    }
    tool(ui, row.cut_left(30.0), g::ADD, "Adicionar contexto", Act::Chat(Action::Menu(Menu::Context)));
    let target = st.agent_target.as_ref().and_then(|(p, id)| st.agent_sessions.sessions.iter().find(|s| s.provider == *p && s.id == *id));
    let label = if let Some(s) = st.zuza.selected() { format!("Zuza · {}", s.title) }
        else if let Some(s) = target { format!("{} · {}", s.provider.name(), chat::title(s)) }
        else if st.agent_target.is_some() { "Destino indisponível".into() } else { "Agente".into() };
    let w = (row.w - 36.0).clamp(50.0, if label == "Agente" { 100.0 } else { 190.0 });
    let dest = row.cut_left(w);
    let mut text = dest.inset(4.0, 0.0);
    ui.p.icon(g::DOWN, text.cut_right(16.0), 10.0, c.dim);
    if let Some(s) = target { logo(ui, s.provider, text.cut_left(23.0).center(17.0, 17.0)); }
    ui.text(&label, text, 12.5, 500, c.text);
    ui.spot(dest, &label, 8.0, Act::Chat(Action::Menu(Menu::Target))).tip = Some(label.clone());
    if row.w >= 148.0 {
        ui.button(row.cut_left(110.0), Some(g::DOWN), "Padrão", Kind::Quiet, Act::Chat(Action::Menu(Menu::Mode)))
            .tip = Some("Modelo da conversa de destino".into());
    }
    tool(ui, row.cut_left(34.0), '\u{E90F}', "Ferramentas e ações", Act::Chat(Action::Menu(Menu::Tools)));
    if bottom.w >= 300.0 {
        ui.button(bottom.cut_left(116.0), Some(g::TEXT), "Interativo", Kind::Quiet, Act::Chat(Action::Menu(Menu::Mode)));
    }
    ui.button(bottom.cut_left(185.0), Some(g::SHIELD), if st.cfg.ai.execution { "Permissões manuais" } else { "Somente local" },
        Kind::Quiet, Act::Open(What::Settings(Page::Ai)));
}

fn message_box(ui: &mut Ui, a: Rect) {
    let field = Field::AgentCommand;
    let tip = "Converse com o Anton";
    let spot = ui.spot(a, tip, 5.0, Act::Field(field));
    spot.role = Role::Field;
    spot.glow = None;
    spot.tip = Some("Enter envia · Shift+Enter insere uma linha".into());
    let empty = Default::default();
    let t = ui.st.drafts.get(&field).unwrap_or(&empty);
    let on = ui.st.field == Some(field);
    let s = if on { t.display_text() } else { t.text.clone() };
    let caret = if on { t.display_caret() } else { t.caret };
    let size = 14.0;
    ui.out.edits.push((field, a, size));
    let rows = chat::lines(ui.p.shared(), &s, a.w, size);
    let first = chat::first_row(&rows, caret, a.h);
    let current = rows.partition_point(|(at, _)| *at <= caret).saturating_sub(1);
    let (l, r) = t.preedit_range().unwrap_or_else(|| t.selection());
    ui.p.clip(a);
    for (index, &(start, line)) in rows.iter().enumerate().skip(first).take((a.h / LINE).floor().max(1.0) as usize) {
        let y = a.y + (index - first) as f32 * LINE;
        let row = rect(a.x, y, a.w, LINE);
        let x = |at: usize| ui.p.measure(&line.chars().take(at.saturating_sub(start)).collect::<String>(), size, 400);
        if on && l != r && r > start && l < start + line.chars().count() {
            let width = (x(r) - x(l)).max(1.0);
            let highlight = if t.composing() { rect(row.x + x(l), y + LINE - 2.0, width, 1.5) }
                else { rect(row.x + x(l), y, width, LINE) };
            ui.p.fill(highlight, 2.0, ui.c.accent.alpha(0.35));
        }
        if on && current == index { ui.out.caret = Some(rect(row.x + x(caret), y + 1.0, 1.5, LINE - 2.0)); }
        if s.is_empty() { ui.text(tip, row, size, 400, ui.c.faint); }
        else { ui.text(line, rect(row.x, row.y, row.w + size, LINE), size, 400, ui.c.text); }
    }
    ui.p.unclip();
}


/// The chart belongs to this answer, never a later tick or a different response.
pub fn reading(ui: &mut Ui, a: &mut Rect) {
    let (st, c) = (ui.st, ui.c);
    let Some((question, sample, history)) = &st.dialog.reading else { return };
    ui.text("Você", a.cut_top(18.0), 11.5, 600, c.dim);
    let text = a.cut_top(25.0);
    ui.text(question, text, 14.0, 600, c.text);
    ui.spot(text, question, 3.0, Act::None).tip = Some(question.clone());
    ui.text("Anton", a.cut_top(22.0), 12.0, 600, c.accent);
    if a.h < 144.0 { return; }
    let Some(query) = health::query(question) else { return };
    if query == health::Query::MemoryHistory {
        if history.len() > 1 { ui.p.chart(a.cut_bottom(45.0), history, 1.6, c.accent, true); }
        return;
    }
    if !matches!(query, health::Query::Memory | health::Query::TopMemory | health::Query::Overview) { return; }
    let (Some(total), Some(used), Some(available)) = (sample.memory.physical_total, sample.memory.used(), sample.memory.physical_available) else { return };
    if total == 0 { return; }
    let mut groups = Vec::new();
    if let Some((name, size)) = sample.top_memory(1).first().and_then(|top| {
        top.resident_private.filter(|&n| n > 0 && n <= used && top.resident_complete()).map(|n| (top.name().to_owned(), n))
    }) {
        groups.push((name, size, c.accent));
        groups.push(("Outros".into(), used - size, c.text.alpha(0.58)));
    } else {
        groups.push(("Em uso".into(), used, c.accent));
    }
    groups.push(("Disponível".into(), available, c.text.alpha(0.32)));
    let mut legend = a.cut_bottom(26.0);
    let bar = a.cut_bottom(7.0);
    a.cut_bottom(6.0);
    let mut offset = 0.0;
    let width = legend.w / groups.len() as f32;
    for (label, value, color) in groups {
        let w = bar.w * (value as f64 / total as f64) as f32;
        if w > 1.0 { ui.p.fill(rect(bar.x + offset, bar.y, w - 1.0, bar.h), 3.5, color); }
        offset += w;
        let mut item = legend.cut_left(width);
        ui.p.circle(item.x + 4.0, item.cy(), 3.3, color);
        item.cut_left(12.0);
        let detail = format!("{label}  {}", health::bytes(value));
        ui.text(&detail, item, 11.0, 400, c.dim);
        ui.spot(item, &detail, 3.0, Act::None).tip = Some(detail.clone());
    }
}
