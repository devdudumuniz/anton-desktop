//! Read-only Portuguese queries and route proposals. Never an execution authority.
use crate::activity::{Feed, Phase};
use crate::sessions::{Catalog, Provider, Session};
use crate::team::{Board, Status, Task};

pub type Target = (Provider, String);

/// The identifiers are enough for reconciliation. Never put credentials, message bodies,
/// summaries, drafts or provider output in the durable receipt.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ZuzaReceipt {
    pub message_id: String,
    pub delivery_id: String,
    pub from_session_id: String,
    pub to_session_id: String,
    pub correlation_id: String,
    pub project_key: String,
    pub tenant_id: String,
    #[serde(default)]
    pub native_target: Option<Target>,
    #[serde(default)]
    pub forwarded: bool,
    #[serde(default)]
    pub reviewer: Option<Provider>,
    #[serde(default)]
    pub review_of: Option<(String, String)>,
    #[serde(default)]
    pub notice_of: Option<String>,
}

/// A reference is enough for the worker to read back the exact result after reconnection.
/// This record never carries a permission to send, a summary, or a user's instruction.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PendingReview {
    pub source: ZuzaReceipt,
    pub message_id: String,
    /// None is a verified failure notification, never a request to review.
    pub sha: Option<String>,
    /// An outstanding attempt prevents redirection to any other reviewer too.
    #[serde(default)]
    pub attempt: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Watch {
    pub thread: String,
    pub turn: String,
    pub requested: i64,
}

/// Preserve punctuation, percentages, paths and clock times following a typed wake phrase.
pub fn request(input: &str) -> &str {
    let split = |c: char| c.is_whitespace() || matches!(c, ',' | ':' | '!' | '.');
    let input = input.trim();
    let first = input.split(split).next().unwrap_or_default();
    let rest = if first.eq_ignore_ascii_case("ei") { input[first.len()..].trim_start_matches(split) } else { input };
    let name = rest.split(split).next().unwrap_or_default();
    if name.eq_ignore_ascii_case("anton") { rest[name.len()..].trim_start_matches(split) } else { input }
}

#[derive(Debug, PartialEq, Eq)]
pub struct Computer {
    pub app: Option<String>,
    pub volume: Option<u8>,
    pub ask_volume: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DesktopAction {
    Window { name: String, minimize: bool },
    Playback(bool),
    Undo,
}

pub fn desktop_action(input: &str) -> Option<DesktopAction> {
    if needs_review(input) { return None; }
    let raw = request(input).trim_end_matches(['.', '!']).to_lowercase();
    match words(&raw).as_str() {
        "pause a musica" | "pause a midia" | "pausar reproducao" => return Some(DesktopAction::Playback(false)),
        "retome a musica" | "retome a midia" | "retomar reproducao" => return Some(DesktopAction::Playback(true)),
        "desfaca o controle de janela" | "desfaca o controle de midia" => return Some(DesktopAction::Undo),
        _ => {}
    }
    let (verb, target) = raw.split_once(' ')?;
    let minimize = match verb { "minimize" | "minimizar" => true, "restaure" | "restaurar" => false, _ => return None };
    let target = target.strip_prefix("a janela do ").or_else(|| target.strip_prefix("a janela da "))
        .or_else(|| target.strip_prefix("o ")).or_else(|| target.strip_prefix("a ")).unwrap_or(target);
    if target.is_empty() || target.len() > 100 || target.contains(" e ")
        || !target.chars().all(|c| c.is_alphanumeric() || " -+".contains(c)) { return None; }
    let name = match target { "vs code" | "vscode" => "visual studio code", _ => target };
    Some(DesktopAction::Window { name: name.into(), minimize })
}

/// Commands must match as a whole. The app part is only a search term for installed apps.
/// Never pass it as a launch ID, URI or command line.
pub fn computer(input: &str) -> Option<Computer> {
    if input.contains('?') || quoted(input) { return None; }
    let raw = request(input).trim_end_matches(['.', '!']).to_lowercase();
    let (app, volume) = if let Some(name) = raw.strip_prefix("abra ") {
        let name = name.strip_prefix("o ").or_else(|| name.strip_prefix("a ")).unwrap_or(name);
        let (name, volume) = name.split_once(" e ").map_or((name, None), |(a,b)| (a, Some(b)));
        if name.is_empty() || name.len() > 100 || !name.chars().all(|c| c.is_alphanumeric() || " -+".contains(c)) { return None; }
        (Some(match name { "vs code" | "vscode" => "visual studio code", _ => name }.to_string()), volume)
    } else { (None, Some(raw.as_str())) };
    let mut result = Computer { app, volume: None, ask_volume: false };
    if let Some(v) = volume {
        let rest = ["ajuste o volume", "defina o volume", "volume"].iter().find_map(|s| v.strip_prefix(*s))?;
        if rest.is_empty() { result.ask_volume = true; }
        else {
            let rest = rest.strip_prefix(" para ").or_else(|| rest.strip_prefix(" em ")).or_else(|| rest.strip_prefix(' '))?;
            let num = rest.strip_suffix('%').or_else(|| rest.strip_suffix(" por cento")).unwrap_or(rest);
            if !num.bytes().all(|b| b.is_ascii_digit()) { return None; }
            let pct = num.parse::<u8>().ok()?;
            if pct > 100 { return None; }
            result.volume = Some(pct);
        }
    }
    Some(result)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reply {
    pub summary: String,
    pub details: Vec<String>,
}
impl Reply {
    pub fn new(summary: impl Into<String>) -> Self { Self { summary: summary.into(), details: vec![] } }
    pub fn line(mut self, line: impl Into<String>) -> Self {
        self.details.push(line.into());
        self
    }
    pub fn full_text(&self) -> String {
        std::iter::once(self.summary.as_str()).chain(self.details.iter().map(String::as_str)).collect::<Vec<_>>().join("\n")
    }
    pub fn spoken(&self, detail: bool) -> String {
        let mut speech = self.summary.clone();
        if detail {
            for line in &self.details {
                if speech.chars().count() + line.chars().count() > 850 { break; }
                speech.push_str(". ");
                speech.push_str(line);
            }
        }
        speech
    }
}

/// Bounded utterances preserve every byte of a requested full reading, including UTF-8.
pub fn speech_fragment(text: &str) -> (&str, &str) {
    const MAX: usize = 3072;
    if text.len() <= MAX { return (text, ""); }
    let mut end = MAX;
    while !text.is_char_boundary(end) { end -= 1; }
    if let Some(pause) = text[..end].rfind(char::is_whitespace).filter(|p| *p > MAX / 2) { end = pause; }
    text.split_at(end)
}

pub fn words(input: &str) -> String {
    let folded: String = input.to_lowercase().chars().map(|c| match c {
        'á' | 'à' | 'ã' | 'â' => 'a', 'é' | 'ê' => 'e', 'í' => 'i',
        'ó' | 'ô' | 'õ' => 'o', 'ú' | 'ü' => 'u', 'ç' => 'c',
        c if c.is_alphanumeric() => c, _ => ' ',
    }).collect();
    folded.split_whitespace().collect::<Vec<_>>().join(" ")
}
fn has(text: &str, word: &str) -> bool { text.split_whitespace().any(|w| w == word) }

/// A strong delimiter or an example marker makes a phrase unsuitable for direct commands.
pub fn quoted(input: &str) -> bool {
    let text = words(request(input));
    input.contains(['"', '“', '”', '‘', '’', '\'', CHAR_TICK])
        || ["exemplo", "citacao", "ditado", "rascunho", "transcreva", "hipotese"].iter().any(|w| has(&text, w))
        || text.starts_with("se ") || text.starts_with("imagine ")
}

/// Avoid storing a correction, withheld consent or second instruction as a task/project name.
pub fn needs_review(input: &str) -> bool {
    let normalized = words(input);
    quoted(input) || input.contains(['?', ';', '\n', '\r'])
        || normalized.split_whitespace().any(|w| matches!(w, "nao" | "nunca" | "jamais" | "mas" | "porem"
            | "exceto" | "se" | "cancelar" | "cancele" | "talvez" | "corrigindo" | "aguarde" | "desconsidere"))
}

pub fn timer_duration(input: &str) -> Option<i64> {
    if needs_review(input) || input.contains(['-', '+', '−', '–', '—']) { return None; }
    crate::quickadd::duration(input)
}
const CHAR_TICK: char = '\u{60}';

pub fn provider(text: &str) -> Option<Provider> {
    [("codex", Provider::Codex), ("claude", Provider::Claude), ("antigravity", Provider::Antigravity)]
        .into_iter().find_map(|(word, value)| has(text, word).then_some(value))
}
pub fn many_providers(text: &str) -> bool {
    ["codex", "claude", "antigravity"].iter().filter(|word| has(text, word)).count() > 1
}
fn terms(text: &str) -> Vec<&str> {
    text.split_whitespace().filter(|w| !matches!(*w,
        "a" | "o" | "os" | "as" | "um" | "uma" | "de" | "da" | "do" | "das" | "dos" | "no" | "na" | "em" | "ao" | "e" | "para" |
        "aquele" | "aquela" | "me" | "sobre" | "por" | "favor" | "porfavor" | "esta" | "esse" | "essa" | "atual" | "anton" | "ei" |
        "continue" | "continuar" | "retome" | "retomar" | "correcao" | "corrija" | "peca" | "mande" | "revisar" | "revisao" | "revise" |
        "projeto" | "tarefa" | "tarefas" | "sessao" | "sessoes" | "conversa" | "conversas" | "chat" | "trabalho" |
        "codex" | "claude" | "code" | "antigravity" | "agente" | "pendente" | "pendentes" | "pendencias"
    )).take(24).collect()
}
fn contains_all(text: &str, query: &[&str]) -> bool {
    let text = words(text);
    query.iter().all(|term| has(&text, term))
}
fn bound<'a>(task: &Task, catalog: &'a Catalog) -> Option<&'a Session> {
    catalog.sessions.iter().find(|s| Some(s.provider) == task.provider && Some(&s.id) == task.session_id.as_ref())
}
fn matches_task(t: &Task, catalog: &Catalog, query: &[&str]) -> bool {
    let project = bound(t, catalog).map_or("", |s| s.project.as_str());
    contains_all(&format!("{} {} {}", t.title, t.agent, project), query)
}
fn age(now: i64, at: i64) -> String {
    if at <= 0 || at > now { return "horário não confirmado".into(); }
    match (now - at) / 60 {
        0 => "há menos de 1 min".into(),
        n @ 1..=59 => format!("há {n} min"),
        n => format!("há {} h · pode estar desatualizado", n / 60),
    }
}
pub fn task_line(t: &Task, catalog: &Catalog, now: i64) -> String {
    let source = bound(t, catalog).map(session_label).unwrap_or_else(|| t.agent.clone());
    let deps = if t.dependencies.is_empty() { String::new() } else { format!(" · depende de {}", t.dependencies.join(", ")) };
    format!("{} · {} · {} · {}{}", t.title, source, t.status.label(), age(now, t.updated_at), deps)
}
pub fn session_label(s: &Session) -> String {
    let title = s.display_title();
    let project = s.project.trim();
    if project.is_empty() || title == project || crate::sessions::uuid(project) {
        format!("{} · {title}", s.provider.name())
    } else {
        format!("{} · {project} · {title}", s.provider.name())
    }
}
pub fn pending(board: &Board, catalog: &Catalog, scope: &str, now: i64) -> Reply {
    let scope = words(scope);
    let query: Vec<_> = scope.split_whitespace().collect();
    let mut rows = board.tasks.iter().filter(|t| t.status != Status::Completed && matches_task(t, catalog, &query));
    let mut details: Vec<_> = rows.by_ref().map(|t| task_line(t, catalog, now)).collect();
    let count = details.len();
    let project = if scope.is_empty() { String::new() } else { format!(" para “{scope}”") };
    let summary = if count == 0 && !board.note.is_empty() { format!("Sem confirmação das pendências{project}. Verifique as fontes da checklist.") }
        else if count == 0 { format!("Não encontrei pendências publicadas{project}.") }
        else if !board.note.is_empty() { format!("Leitura parcial. Encontrei {count} pendência(s){project}.") }
        else { format!("Encontrei {count} pendência(s) na checklist{project}.") };
    if !board.note.is_empty() { details.push(board.note.clone()); }
    Reply { summary, details }
}
fn after<'a>(text: &'a str, options: &[&str]) -> Option<&'a str> {
    options.iter().find_map(|p| text.strip_prefix(p).filter(|v| v.is_empty() || v.starts_with(' '))).map(str::trim)
}
pub fn query(text: &str, board: &Board, catalog: &Catalog, feed: &Feed, now: i64, local: fn(i64) -> i64) -> Option<Reply> {
    let text = words(text);
    let text = text.strip_prefix("ei anton ").or_else(|| text.strip_prefix("anton ")).unwrap_or(&text);
    let text = text.strip_prefix("me diga ").unwrap_or(text);
    if let Some(scope) = after(text, &["o que mudou desde ontem", "mudancas desde ontem", "atualizacoes desde ontem"]) {
        let subject = terms(scope);
        let since = crate::date::Date::of(local(now)).add(-1).at(0);
        let recent = |at: i64| at > 0 && at <= now && local(at) >= since;
        let mut rows: Vec<_> = board.tasks.iter()
            .filter(|t| recent(t.updated_at) && matches_task(t, catalog, &subject))
            .map(|t| (t.updated_at, task_line(t, catalog, now))).collect();
        rows.extend(catalog.sessions.iter()
            .filter(|s| recent(s.updated_at) && contains_all(&format!("{} {}", s.project, s.title), &subject))
            .map(|s| (s.updated_at, format!("Conversa · {} · {} · {}", session_label(s), s.status.description(), age(now, s.updated_at)))));
        rows.sort_by_key(|row| std::cmp::Reverse(row.0));
        let mut reply = Reply::new(format!("{} registros atualizados desde ontem. Disponho apenas do último estado publicado.", rows.len()));
        reply.details = rows.into_iter().map(|(_, line)| line).collect();
        reply.details.extend([&board.note, &catalog.note].into_iter().filter(|s| !s.is_empty()).cloned());
        return Some(reply);
    }
    if let Some(scope) = after(text, &["por que isso parou", "por que parou", "o que esta bloqueado", "tarefas bloqueadas"]) {
        let subject = terms(scope);
        let mut details = Vec::new();
        for task in board.tasks.iter().filter(|t| t.status != Status::Completed && matches_task(t, catalog, &subject)) {
            let deps: Vec<_> = task.dependencies.iter().filter(|id| !board.tasks.iter()
                .any(|t| t.id == **id && t.status == Status::Completed)).cloned().collect();
            if task.status == Status::Blocked || !deps.is_empty() {
                let note = if deps.is_empty() { "Motivo não publicado".into() }
                    else { format!("Sem entrega confirmada de {}", deps.join(", ")) };
                details.push(format!("{} · {note}", task_line(task, catalog, now)));
            }
        }
        return Some(Reply { summary: if details.is_empty() { "Não há causa confirmada nas fontes disponíveis.".into() }
            else { format!("{} registros de bloqueio ou dependência. Confira a causa com o responsável.", details.len()) }, details });
    }
    if let Some(scope) = after(text, &["o que esta pendente", "quais as pendencias", "quais sao as pendencias", "liste as pendencias", "minhas pendencias", "pendencias"]) {
        let scope = after(scope, &["do projeto", "no projeto", "do", "da", "de", "no", "na"]).unwrap_or(scope);
        return Some(pending(board, catalog, scope, now));
    }
    if matches!(text, "quem esta trabalhando" | "quem esta trabalhando agora" | "quais agentes estao trabalhando agora" | "agentes ativos") {
        let mut details: Vec<_> = feed.visible(now).iter().filter(|a| a.state == Phase::Running)
            .map(|a| format!("{} · {} · {}", a.agent, a.task, age(now, a.heartbeat_at))).collect();
        for s in &catalog.sessions {
            if s.status.running() && s.updated_at > 0 && (0..=120).contains(&(now.saturating_sub(s.updated_at))) {
                details.push(format!("{} · {} · {}", session_label(s), s.status.description(), age(now, s.updated_at)));
            }
        }
        return Some(Reply {
            summary: if details.is_empty() { "Nenhuma atividade recente confirmada pelas fontes ativas.".into() }
                else { format!("{} registros recentes de trabalho.", details.len()) },
            details,
        });
    }
    if matches!(text, "o que depende de mim" | "qual tarefa depende de mim" | "quais tarefas dependem de mim") {
        let details: Vec<_> = catalog.sessions.iter().filter(|s| s.status.waiting())
            .map(|s| format!("{} · {} · {}", session_label(s), s.status.description(), age(now, s.updated_at)))
            .chain(feed.visible(now).iter().filter(|a| a.state == Phase::Waiting).map(|a| format!("{} · {}", a.agent, a.task))).collect();
        return Some(Reply { summary: format!("{} registros de espera. Confira a decisão no aplicativo de origem.", details.len()), details });
    }
    if let Some(subject) = after(text, &["quem esta cuidando", "quem cuida", "quem e responsavel", "quem esta responsavel", "status", "como esta"]) {
        let q = terms(subject);
        if q.is_empty() { return Some(Reply::new("Qual tarefa ou projeto?")); }
        let mut matches: Vec<_> = board.tasks.iter().filter(|t| matches_task(t, catalog, &q)).collect();
        matches.sort_by_key(|t| std::cmp::Reverse(t.updated_at));
        let mut reply = Reply::new("Não encontrei responsável confirmado na checklist.");
        if let Some(t) = matches.first() {
            reply.summary = format!("{} · {} · {}", t.agent, t.status.label(), age(now, t.updated_at));
            reply.details = matches.into_iter().map(|t| task_line(t, catalog, now)).collect();
        }
        return Some(reply);
    }
    if let Some(subject) = after(text, &["buscar sessoes", "busque conversas", "buscar conversas", "procure conversas", "buscar chats", "listar sessoes", "sessoes"]) {
        let agent = provider(subject);
        let q = terms(subject);
        let details: Vec<_> = catalog.sessions.iter().filter(|s| agent.is_none_or(|p| s.provider == p)
            && contains_all(&format!("{} {} {}", s.title, s.project, s.id), &q))
            .map(|s| format!("{} · {} · {}", session_label(s), s.status.description(), age(now, s.updated_at))).collect();
        return Some(Reply { summary: format!("{} sessões por título, projeto ou identificador.", details.len()), details });
    }
    None
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Route {
    Choose(Vec<Target>),
    Suggest(Target, String),
    Hold(String),
}
/// Recommend an existing owner. No recency tiebreaker. A recommendation never sends.
pub fn route(text: &str, board: &Board, catalog: &Catalog) -> Route {
    let text = words(text);
    if many_providers(&text) {
        return Route::Hold("Há mais de um agente. É preciso separar execução e revisão antes do envio.".into());
    }
    let explicit = provider(&text);
    let subject = terms(&text);
    if subject.is_empty() { return Route::Hold("Escolha o projeto ou a conversa.".into()); }
    let rows: Vec<_> = board.tasks.iter().filter(|t| matches_task(t, catalog, &subject)).collect();
    if rows.len() == 1 {
        let t = rows[0];
        if matches!(t.status, Status::Running | Status::Completed | Status::Blocked) {
            return Route::Hold(match t.status {
                Status::Running => format!("{} já consta em andamento com {}. Consulte o estado antes de retomar.", t.title, t.agent),
                Status::Completed => format!("{} consta concluída. Verifique a entrega antes de retomar.", t.title),
                _ => format!("{} tem um bloqueio registrado. Verifique a pendência antes de prosseguir.", t.title),
            });
        }
        if !t.dependencies.iter().all(|id| board.tasks.iter().any(|d| d.id == *id && d.status == Status::Completed)) {
            return Route::Hold("Há dependências sem conclusão confirmada na checklist.".into());
        }
        if let Some(s) = bound(t, catalog) {
            if explicit.is_none_or(|p| p == s.provider) {
                return Route::Suggest((s.provider, s.id.clone()), format!("Responsável registrado por “{}”", t.title));
            }
            return Route::Hold(format!("{} já é responsável. Deseja um parecer, colaboração ou transferência?", s.provider.name()));
        }
        return Route::Hold(format!("{} consta como responsável, sem conversa vinculada disponível.", t.agent));
    }
    let sessions: Vec<_> = catalog.sessions.iter().filter(|s| explicit.is_none_or(|p| p == s.provider)
        && (contains_all(&format!("{} {}", s.title, s.project), &subject) || rows.iter().any(|t| bound(t, catalog) == Some(*s))))
        .map(|s| (s.provider, s.id.clone())).collect();
    if rows.len() > 1 && sessions.len() < 2 {
        return Route::Hold("Encontrei várias tarefas. Selecione uma na checklist.".into());
    }
    match sessions.as_slice() {
        [] => Route::Hold(match explicit {
            Some(Provider::Antigravity) => "Não consegui retomar a conversa no Antigravity. Você pode iniciar outra com um resumo autorizado, sem continuar a sessão nativa.".into(),
            Some(p) => format!("Não encontrei a conversa de {} para esse assunto. Nenhum outro agente foi escolhido.", p.name()),
            None => "Sem conversa identificada. Escolha a sessão ou especifique o projeto.".into(),
        }),
        [only] => Route::Suggest(only.clone(), "Assunto e projeto coincidem com uma única sessão".into()),
        _ => Route::Choose(sessions),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn window_and_playback_require_one_direct_request() {
        assert_eq!(desktop_action("Anton, minimize o VS Code"), Some(DesktopAction::Window { name: "visual studio code".into(), minimize: true }));
        assert_eq!(desktop_action("Retome a música."), Some(DesktopAction::Playback(true)));
        for s in ["não minimize o VS Code", "Minimize o editor e a agenda", "Pause a mídia?", "exemplo: retome a música", "minimize cmd /c x"] {
            assert_eq!(desktop_action(s), None, "{s}");
        }
    }

    #[test]
    fn consent_and_signs_are_preserved() {
        assert!(needs_review("Anote comprar café, mas não salve ainda"));
        assert!(needs_review("Ei Anton, se eu pedir, agende"));
        assert!(needs_review("anote reunião?"));
        assert_eq!(timer_duration("-10 minutos"), None);
        assert_eq!(timer_duration("−10 min"), None);
        assert_eq!(timer_duration("10 min"), Some(600));
    }

    #[test]
    fn full_reading_is_lossless_at_utf8_boundaries() {
        let all = Reply::new("Resumo").line("ação 💬".repeat(901)).line("fim").full_text();
        let mut copied = String::new();
        let mut rest = all.as_str();
        while !rest.is_empty() {
            let (first, next) = speech_fragment(rest);
            assert!(!first.is_empty() && first.len() <= 3072);
            copied.push_str(first);
            rest = next;
        }
        assert_eq!(copied, all);
    }
    fn catalog() -> Catalog {
        Catalog { sessions: ["LUA", "Atendimento"].into_iter().enumerate().map(|(i, p)| Session {
            id: format!("{i:08}-0000-0000-0000-000000000000"), title: "Correção do WhatsApp".into(), project: p.into(),
            provider: Provider::Codex, updated_at: 4000 - i as i64, ..Session::default()
        }).collect(), ..Catalog::default() }
    }
    #[test]
    fn desktop_controls_do_not_guess_volume_or_execute_fragments() {
        assert_eq!(request("Ei, Anton, ajuste às 08:15"), "ajuste às 08:15");
        let pair = computer("Abra o VS Code e ajuste o volume.").unwrap();
        assert_eq!(pair.app.as_deref(), Some("visual studio code"));
        assert!(pair.ask_volume && pair.volume.is_none());
        assert_eq!(computer("Anton, ajuste o volume para 28%").unwrap().volume, Some(28));
        for text in ["não abra o VS Code", "Abra o VS Code e publique", "Abra cmd /c algo", "volume 101%", "volume -2", "ajuste o volume para 1,5%", "abra o VS Code?"] {
            assert_eq!(computer(text), None, "{text}");
        }
    }
    #[test]
    fn never_replace_a_named_agent_or_route_by_recency() {
        let c = catalog();
        let b = Board::default();
        assert!(matches!(route("Anton, mande o Claude revisar a LUA.", &b, &c), Route::Hold(s) if s.contains("Claude")));
        assert!(matches!(route("Continue aquela correção do WhatsApp.", &b, &c), Route::Choose(ids) if ids.len() == 2));
        assert!(matches!(route("Continue a correção do chat da Lua", &b, &c), Route::Suggest((Provider::Codex, _), _)));
        assert!(matches!(route("Codex execute e Claude revise", &b, &c), Route::Hold(_)));
    }
    #[test]
    fn task_truth_precedes_title_and_does_not_duplicate_an_active_job() {
        let c = catalog();
        let mut b = Board::default();
        b.tasks.push(Task { title: "Correção do WhatsApp".into(), provider: Some(Provider::Codex),
            session_id: Some(c.sessions[1].id.clone()), updated_at: 100, ..Task::default() });
        assert!(matches!(route("continue o WhatsApp", &b, &c), Route::Suggest((_, id), _) if id == c.sessions[1].id));
        for status in [Status::Completed, Status::Running, Status::Blocked] {
            b.tasks[0].status = status;
            assert!(matches!(route("continue o WhatsApp", &b, &c), Route::Hold(_)));
        }
        b.tasks[0].status = Status::Pending;
        b.tasks[0].dependencies.push("unknown".into());
        assert!(matches!(route("continue o WhatsApp", &b, &c), Route::Hold(_)));
    }
    #[test]
    fn question_is_observational_and_includes_freshness() {
        let c = catalog();
        let mut b = Board::default();
        b.tasks.push(Task { title: "Login do aplicativo".into(), agent: "Equipe Web".into(), updated_at: 100, ..Task::default() });
        let ask = |q| query(q, &b, &c, &Feed::default(), 4200, |time| time).unwrap();
        let answer = ask("Quem está cuidando do login?");
        assert!(answer.summary.contains("Equipe Web") && answer.summary.contains("desatualizado"));
        assert_eq!(ask("Quem está trabalhando agora?").details.len(), 0);
        assert_eq!(ask("Buscar conversas do WhatsApp").details.len(), 2);
        assert_eq!(b.tasks.len(), 1);
        assert!(quoted("Exemplo: publique"));
        assert!(quoted("“continue”"));
    }

    #[test]
    fn reports_local_calendar_boundary_and_unresolved_dependencies_only() {
        let mut board = Board::default();
        for (id, stamp) in [("anterior", 97_199), ("ontem", 97_200), ("futuro", 244_000)] {
            board.tasks.push(Task { title: id.into(), updated_at: stamp, ..Task::default() });
        }
        board.tasks[1].dependencies.push("pendente".into());
        let ask = |q| query(q, &board, &Catalog::default(), &Feed::default(), 200_000, |time| time - 10800).unwrap();
        let changed = ask("O que mudou desde ontem?");
        assert_eq!(changed.details.len(), 1);
        assert!(changed.details[0].contains("ontem"));
        assert!(ask("Por que isso parou?").details[0].contains("pendente"));
    }
}
