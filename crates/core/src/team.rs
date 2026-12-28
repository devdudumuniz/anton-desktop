//! Explicitly published team tasks. Session activity never implies task completion.
use crate::sessions::{clean_text, uuid, Provider};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

pub const MAX_BYTES: usize = 1024 * 1024;
pub const MAX_TASKS: usize = 1024;
pub const BEGIN: &str = "<!-- ANTON-TEAM:BEGIN -->";
pub const END: &str = "<!-- ANTON-TEAM:END -->";
const META: &str = " <!-- anton-task:";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    #[default]
    Pending,
    Running,
    Completed,
    Blocked,
}
impl Status {
    pub fn label(self) -> &'static str {
        match self {
            Self::Pending => "Pendente",
            Self::Running => "Em andamento",
            Self::Completed => "Concluída",
            Self::Blocked => "Bloqueada",
        }
    }
    fn mark(self) -> char {
        match self { Self::Pending => ' ', Self::Running => '>', Self::Completed => 'x', Self::Blocked => '!' }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Task {
    pub id: String,
    pub title: String,
    pub agent: String,
    #[serde(default)]
    pub provider: Option<Provider>,
    #[serde(default)]
    pub session_id: Option<String>,
    #[serde(default)]
    pub status: Status,
    #[serde(default)]
    pub dependencies: Vec<String>,
    #[serde(default)]
    pub updated_at: i64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Board {
    pub tasks: Vec<Task>,
    pub note: String,
}

#[derive(Deserialize)]
struct Published {
    version: u32,
    tasks: Vec<Task>,
}

fn identifier(s: &str) -> bool {
    !s.is_empty() && s.len() <= 96 && s.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b':'))
}
fn display(s: &str, max: usize) -> bool {
    !s.is_empty() && s.chars().count() <= max && s == clean_text(s, max)
}

pub fn validate(board: &Board) -> Result<(), String> {
    if board.tasks.len() > MAX_TASKS { return Err("team.json excede o número de tarefas aceito por leitura".into()); }
    let mut ids = BTreeSet::new();
    for task in &board.tasks {
        if !identifier(&task.id) || !ids.insert(task.id.as_str()) { return Err("ID de tarefa inválido ou repetido".into()); }
        if !display(&task.title, 500) || !display(&task.agent, 80) { return Err("Título ou agente inválido: use texto simples em uma linha".into()); }
        if task.session_id.as_deref().is_some_and(|id| !uuid(id)) || (task.session_id.is_some() && task.provider.is_none()) {
            return Err("Uma sessão requer provedor e UUID válidos".into());
        }
        if task.updated_at < 0 { return Err("Data de atualização inválida".into()); }
        let mut deps = BTreeSet::new();
        if task.dependencies.len() > 64 || task.dependencies.iter().any(|id| !identifier(id) || id == &task.id || !deps.insert(id)) {
            return Err("Dependências de tarefa inválidas ou repetidas".into());
        }
    }
    Ok(())
}

pub fn parse_json(text: &str) -> Result<Board, String> {
    if text.len() > MAX_BYTES { return Err("team.json excede 1 MiB".into()); }
    let published: Published = serde_json::from_str(text.trim_start_matches('\u{feff}')).map_err(|_| "team.json não contém JSON de tarefas válido".to_string())?;
    if published.version != 1 { return Err("Versão de team.json não suportada".into()); }
    let board = Board { tasks: published.tasks, note: "team.json · tarefas publicadas pela equipe".into() };
    validate(&board)?;
    Ok(board)
}

#[derive(Serialize, Deserialize)]
struct Metadata {
    id: String,
    #[serde(default)]
    provider: Option<Provider>,
    #[serde(default)]
    session_id: Option<String>,
    #[serde(default)]
    dependencies: Vec<String>,
    #[serde(default)]
    updated_at: i64,
}

fn escape(text: &str) -> String {
    let mut out = String::new();
    for c in text.chars() {
        if matches!(c, '\\' | '`' | '*' | '_' | '[' | ']' | '#' | '<' | '>' | '|') { out.push('\\'); }
        out.push(c);
    }
    out
}
fn unescape(text: &str) -> String {
    let mut out = String::new();
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\\' && chars.peek().is_some_and(|c| matches!(c, '\\' | '`' | '*' | '_' | '[' | ']' | '#' | '<' | '>' | '|')) {
            out.push(chars.next().unwrap());
        } else { out.push(c); }
    }
    out
}
fn text_id(agent: &str, title: &str) -> String {
    let mut hash = 0xcbf29ce484222325u64;
    for byte in agent.bytes().chain([0]).chain(title.bytes()) {
        hash ^= byte as u64;
        hash = hash.wrapping_mul(0x100000001b3);
    }
    format!("md-{hash:016x}")
}

/// Human fallback: `## Agent`, then `- [ ]`, `- [>]`, `- [x]` or `- [!]`.
/// Unsupported prose is left alone; it is never interpreted as an instruction.
pub fn parse_markdown(text: &str) -> Result<Board, String> {
    if text.len() > MAX_BYTES { return Err("todo.md excede 1 MiB".into()); }
    let mut board = Board { tasks: vec![], note: "todo.md · tarefas publicadas manualmente".into() };
    let mut agent = "Equipe".to_string();
    let mut repeats: BTreeMap<String, usize> = BTreeMap::new();
    let mut fenced = false;
    for raw in text.lines() {
        let line = raw.trim();
        if line.starts_with("```") || line.starts_with("~~~") { fenced = !fenced; continue; }
        if fenced { continue; }
        if let Some(name) = line.strip_prefix("## ") { agent = unescape(name); continue; }
        let Some(rest) = line.strip_prefix("- [") else { continue };
        let Some((mark, title)) = rest.split_once("] ") else { continue };
        let status = match mark { " " => Status::Pending, ">" => Status::Running, "x" | "X" => Status::Completed, "!" => Status::Blocked, _ => continue };
        let (title, metadata) = if let Some((title, metadata)) = title.rsplit_once(META) {
            let json = metadata.strip_suffix(" -->").ok_or_else(|| "Metadados de tarefa incompletos em todo.md".to_string())?;
            let metadata: Metadata = serde_json::from_str(json).map_err(|_| "Metadados inválidos em todo.md".to_string())?;
            (title, Some(metadata))
        } else { (title, None) };
        let title = unescape(title);
        let base = text_id(&agent, &title);
        let occurrence = repeats.entry(base.clone()).or_default();
        *occurrence += 1;
        let metadata = metadata.unwrap_or(Metadata { id: format!("{base}-{}", *occurrence), provider: None, session_id: None, dependencies: vec![], updated_at: 0 });
        board.tasks.push(Task {
            id: metadata.id, title, agent: agent.clone(), provider: metadata.provider, session_id: metadata.session_id,
            status, dependencies: metadata.dependencies, updated_at: metadata.updated_at,
        });
        if board.tasks.len() > MAX_TASKS { return Err("todo.md excede o número de tarefas aceito por leitura".into()); }
    }
    validate(&board)?;
    Ok(board)
}

/// Replace only our own managed block. Existing unmarked documents are never overwritten.
/// Everything outside the two markers is preserved byte for byte.
pub fn merge_markdown(existing: &str, board: &Board) -> Result<String, String> {
    validate(board)?;
    if existing.len() > MAX_BYTES { return Err("todo.md excede 1 MiB".into()); }
    let empty = existing.is_empty();
    let bounds = if empty { None } else {
        if existing.matches(BEGIN).count() != 1 || existing.matches(END).count() != 1 {
            return Err("todo.md preservado: faltam os marcadores exclusivos do Anton".into());
        }
        let start = existing.find(BEGIN).unwrap();
        let end = existing.find(END).unwrap();
        if end < start { return Err("Marcadores de todo.md fora de ordem".into()); }
        Some((start, end + END.len()))
    };
    let mut block = format!("{BEGIN}\n");
    let mut groups: BTreeMap<&str, Vec<&Task>> = BTreeMap::new();
    for task in &board.tasks { groups.entry(&task.agent).or_default().push(task); }
    for (agent, tasks) in groups {
        block.push_str(&format!("\n## {}\n", escape(agent)));
        for task in tasks {
            let metadata = Metadata { id: task.id.clone(), provider: task.provider, session_id: task.session_id.clone(), dependencies: task.dependencies.clone(), updated_at: task.updated_at };
            let json = serde_json::to_string(&metadata).map_err(|_| "Falha ao gerar metadados de tarefa".to_string())?;
            block.push_str(&format!("- [{}] {}{META}{json} -->\n", task.status.mark(), escape(&task.title)));
        }
    }
    block.push_str(END);
    let output = match bounds {
        Some((start, end)) => format!("{}{block}{}", &existing[..start], &existing[end..]),
        None => format!("# Equipe Anton\n\n{block}\n"),
    };
    if output.len() > MAX_BYTES { return Err("Exportação de todo.md excederia 1 MiB".into()); }
    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn task() -> Task { Task { id: "test-1".into(), title: "Concluir integração".into(), agent: "Codex".into(), ..Task::default() } }
    #[test]
    fn requires_version_valid_json_and_distinct_ids() {
        assert!(parse_json("{oops").is_err());
        assert!(parse_json(r#"{"version":2,"tasks":[]}"#).is_err());
        let row = serde_json::to_string(&task()).unwrap();
        assert!(parse_json(&format!(r#"{{"version":1,"tasks":[{row},{row}]}}"#)).is_err());
        assert_eq!(parse_json(&format!(r#"{{"version":1,"tasks":[{row}]}}"#)).unwrap().tasks, [task()]);
    }
    #[test]
    fn invalid_routes_and_control_characters_are_rejected() {
        for change in [0, 1, 2, 3] {
            let mut t = task();
            match change {
                0 => { t.provider = Some(Provider::Codex); t.session_id = Some("codex://threads/foo".into()); }
                1 => t.session_id = Some("00000000-0000-0000-0000-000000000000".into()),
                2 => t.title = "one\ntwo".into(),
                _ => t.agent = "safe\u{202e}agent".into(),
            }
            assert!(validate(&Board { tasks: vec![t], note: String::new() }).is_err());
        }
    }
    #[test]
    fn checkboxes_keep_each_distinct_state_and_ignore_code_examples() {
        let board = parse_markdown("## Anton\n- [ ] planejar\n- [>] executar\n- [x] entregar\n- [!] aguardar\n```md\n- [x] exemplo\n```\n").unwrap();
        assert_eq!(board.tasks.iter().map(|t| t.status).collect::<Vec<_>>(), [Status::Pending, Status::Running, Status::Completed, Status::Blocked]);
        assert!(board.tasks.iter().all(|t| t.agent == "Anton"));
    }
    #[test]
    fn generated_ids_are_stable_and_duplicate_labels_are_distinct() {
        let first = parse_markdown("## Codex\n- [ ] a\n- [ ] a\n").unwrap();
        let next = parse_markdown("## Codex\n- [x] before\n- [x] a\n- [>] a\n").unwrap();
        assert_ne!(first.tasks[0].id, first.tasks[1].id);
        assert_eq!(first.tasks[0].id, next.tasks[1].id);
        assert_eq!(first.tasks[1].id, next.tasks[2].id);
    }
    #[test]
    fn export_escapes_injection_and_round_trips_target_metadata() {
        let mut t = task();
        t.title = "</script> <!-- ANTON-TEAM:END --> [run](cmd.exe) `code`".into();
        t.agent = "## Other <!-- end -->".into();
        t.provider = Some(Provider::Claude);
        t.session_id = Some("00000000-0000-0000-0000-000000000000".into());
        t.status = Status::Running;
        let board = Board { tasks: vec![t.clone()], note: String::new() };
        let md = merge_markdown("", &board).unwrap();
        assert_eq!(md.matches(END).count(), 1);
        assert!(!md.contains("</script>"));
        assert_eq!(parse_markdown(&md).unwrap().tasks, [t]);
    }
    #[test]
    fn export_preserves_human_bytes_and_refuses_unmanaged_or_ambiguous_documents() {
        let existing = format!("Human before\r\n{BEGIN}\nold\n{END}\r\nHuman after");
        let updated = merge_markdown(&existing, &Board::default()).unwrap();
        assert!(updated.starts_with("Human before\r\n"));
        assert!(updated.ends_with("\r\nHuman after"));
        assert!(merge_markdown("# User-owned\n- [ ] keep", &Board::default()).is_err());
        assert!(merge_markdown(&format!("{BEGIN}{BEGIN}{END}"), &Board::default()).is_err());
        assert!(merge_markdown(&format!("{END}{BEGIN}"), &Board::default()).is_err());
    }
    #[test]
    fn dependencies_and_read_bounds_are_checked() {
        let mut t = task();
        t.dependencies = vec![t.id.clone()];
        assert!(validate(&Board { tasks: vec![t], note: String::new() }).is_err());
        assert!(parse_markdown(&"x".repeat(MAX_BYTES + 1)).is_err());
        assert!(parse_json(&" ".repeat(MAX_BYTES + 1)).is_err());
    }
}
