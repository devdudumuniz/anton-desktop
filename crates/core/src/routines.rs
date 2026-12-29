//! One explicitly configured local pending-task summary, without a scheduler or data access.
//!
//! `local_seconds` is Unix time already shifted to the user's local civil time by the caller.
//! The shell owns persistence, the timer and the actual authorized task source. A due routine
//! does not imply that any source was available or that a summary was delivered.
use serde::{Deserialize, Serialize};

const DAY: i64 = 86_400;
const MAX_COMMAND: usize = 512;
const MAX_PROJECT: usize = 120;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Routine {
    pub enabled: bool,
    pub hour: u8,
    pub minute: u8,
    pub weekdays_only: bool,
    pub project: String,
    /// Local civil day (`local_seconds.div_euclid(86400)`) already claimed by the shell.
    pub last_date: Option<i64>,
}

impl Default for Routine {
    fn default() -> Self {
        Self { enabled: false, hour: 9, minute: 0, weekdays_only: false,
            project: String::new(), last_date: None }
    }
}

impl Routine {
    /// Claims today's occurrence once, including a late start today, never missed past dates.
    /// Persist the updated routine before delivering a summary; an error must not claim success.
    /// A backwards clock/date change cannot repeat an already claimed day.
    pub fn due(&mut self, local_seconds: i64) -> bool {
        if !self.enabled || self.hour > 23 || self.minute > 59 || !valid_project(&self.project) {
            return false;
        }
        let date = local_seconds.div_euclid(DAY);
        let elapsed = local_seconds.rem_euclid(DAY);
        let scheduled = i64::from(self.hour) * 3600 + i64::from(self.minute) * 60;
        // 1970-01-01 was Thursday (Monday = 0).
        let weekday = (date + 3).rem_euclid(7);
        if elapsed < scheduled || (self.weekdays_only && weekday >= 5)
            || self.last_date.is_some_and(|last| last >= date) {
            return false;
        }
        self.last_date = Some(date);
        true
    }

    pub fn project(&self) -> &str { &self.project }

    fn description(&self) -> String {
        let frequency = if self.weekdays_only { "dias úteis" } else { "todos os dias" };
        let state = if self.enabled { "ativa" } else { "suspensa" };
        let scope = if self.project.is_empty() { String::new() }
            else { format!(", projeto {}", self.project) };
        format!("Rotina {state}: resumo de pendências, {frequency} às {:02}:{:02}{scope}.", self.hour, self.minute)
    }
}

fn fold(value: &str) -> String {
    value.chars().flat_map(char::to_lowercase).map(|c| match c {
        'á' | 'à' | 'â' | 'ã' | 'ä' => 'a',
        'é' | 'è' | 'ê' | 'ë' => 'e',
        'í' | 'ì' | 'î' | 'ï' => 'i',
        'ó' | 'ò' | 'ô' | 'õ' | 'ö' => 'o',
        'ú' | 'ù' | 'û' | 'ü' => 'u',
        'ç' => 'c',
        _ => c,
    }).collect()
}

fn valid_project(project: &str) -> bool {
    project.chars().count() <= MAX_PROJECT
        && project.trim() == project
        && project.chars().all(|c| c.is_alphanumeric() || matches!(c, ' ' | '-' | '_' | '.' | '/'))
}

struct Schedule {
    hour: u8,
    minute: u8,
    weekdays_only: bool,
    project: Option<String>,
}

fn time(value: &str) -> Option<(u8, u8)> {
    let numeric = |s: &str| !s.is_empty() && s.len() <= 2 && s.bytes().all(|b| b.is_ascii_digit());
    let (hour, minute) = if let Some((h, m)) = value.split_once(':') {
        if !numeric(h) || m.len() != 2 || !numeric(m) { return None; }
        (h.parse::<u8>().ok()?, m.parse::<u8>().ok()?)
    } else if let Some((h, m)) = value.split_once('h') {
        if !numeric(h) || (!m.is_empty() && (m.len() != 2 || !numeric(m))) { return None; }
        (h.parse::<u8>().ok()?, if m.is_empty() { 0 } else { m.parse::<u8>().ok()? })
    } else {
        if !numeric(value) { return None; }
        (value.parse::<u8>().ok()?, 0)
    };
    (hour <= 23 && minute <= 59).then_some((hour, minute))
}

const NOUNS: &[&[&str]] = &[
    &["resuma", "minhas", "pendencias"],
    &["resuma", "as", "pendencias"],
    &["resumir", "minhas", "pendencias"],
    &["resumo", "de", "pendencias"],
    &["resumo", "das", "pendencias"],
];

fn noun_at(words: &[String]) -> Option<(usize, usize)> {
    for (start, _) in words.iter().enumerate() {
        for noun in NOUNS {
            if words.get(start..start + noun.len()).is_some_and(|part|
                part.iter().map(String::as_str).eq(noun.iter().copied())) {
                return Some((start, noun.len()));
            }
        }
    }
    None
}

fn schedule(text: &str) -> Result<Schedule, &'static str> {
    let original: Vec<&str> = text.split_whitespace().map(|word| word.trim_matches(',')).filter(|s| !s.is_empty()).collect();
    let mut words: Vec<String> = original.iter().map(|s| fold(s)).collect();
    let mut project = None;
    if let Some(index) = words.windows(2).position(|pair| pair[0] == "do" && pair[1] == "projeto") {
        let name = original[index + 2..].join(" ");
        if crate::assistant::needs_review(&name) {
            return Err("Informe apenas o projeto. A rotina não foi alterada.");
        }
        if name.is_empty() || !valid_project(&name) {
            return Err("Use um nome de projeto de até 120 caracteres, em uma linha, com letras, números, espaço, ponto, hífen, barra ou sublinhado.");
        }
        project = Some(name);
        words.truncate(index);
    } else if words.ends_with(&["sem".to_string(), "projeto".to_string()]) {
        project = Some(String::new());
        words.truncate(words.len() - 2);
    }
    if let Some((start, len)) = noun_at(&words) { words.drain(start..start + len); }
    let at: Vec<usize> = words.iter().enumerate().filter_map(|(i, word)| (word == "as").then_some(i)).collect();
    if at.is_empty() {
        return Err("Qual horário local? Diga, por exemplo: todos os dias às 09:00 ou dias úteis às 09:00.");
    }
    if at.len() != 1 { return Err("Informe apenas um horário para a rotina de resumo."); }
    let index = at[0];
    let (hour, minute) = words.get(index + 1).and_then(|value| time(value))
        .ok_or("Informe um horário local válido entre 00:00 e 23:59.")?;
    words.drain(index..index + 2);
    let frequency = words.join(" ");
    let weekdays_only = match frequency.as_str() {
        "todos os dias" | "todo dia" | "diariamente" => false,
        "todo dia util" | "todos os dias uteis" | "dias uteis" | "de segunda a sexta" => true,
        _ => return Err("Escolha uma frequência: todos os dias ou dias úteis, com um horário explícito."),
    };
    Ok(Schedule { hour, minute, weekdays_only, project })
}

/// Only the finite routine grammar is handled here. Quotes, examples, negations and unrelated
/// conversation are not orders. A recognized but incomplete command returns a clarification
/// without changing the existing routine; it never infers the current task or its contents.
pub fn command(text: &str, current: &mut Option<Routine>) -> Option<String> {
    if text.len() > MAX_COMMAND || text.chars().any(char::is_control) { return None; }
    let question = text.contains('?');
    let text = text.trim().trim_end_matches(['.', '?', '!']).trim();
    let normalized = fold(&text.split_whitespace().collect::<Vec<_>>().join(" "));
    match normalized.as_str() {
        "consultar rotina" | "consultar rotina de pendencias" | "mostrar rotina" | "mostre a rotina"
        | "qual e a rotina de pendencias" => return Some(current.as_ref().map_or_else(
            || "Nenhuma rotina de resumo está configurada.".into(), Routine::description)),
        _ if question => return None,
        "suspender rotina" | "suspender rotina de pendencias" | "suspenda a rotina" => {
            return Some(if let Some(routine) = current { routine.enabled = false; "Rotina suspensa. As tarefas continuam.".into() }
                else { "Nenhuma rotina de resumo está configurada.".into() });
        }
        "retomar rotina" | "retomar rotina de pendencias" | "retome a rotina" => {
            return Some(if let Some(routine) = current { routine.enabled = true; routine.description() }
                else { "Nenhuma rotina de resumo está configurada.".into() });
        }
        "excluir rotina" | "excluir rotina de pendencias" | "exclua a rotina" => {
            return Some(if current.take().is_some() { "Rotina excluída. As tarefas foram preservadas.".into() }
                else { "Nenhuma rotina de resumo está configurada.".into() });
        }
        "criar rotina" | "crie uma rotina" | "alterar rotina" | "alterar rotina para"
        | "altere a rotina para" | "mudar rotina para" => {
            return Some("Escolha a frequência e o horário local: todos os dias às 09:00 ou dias úteis às 09:00.".into());
        }
        _ => {}
    }
    let original_words: Vec<&str> = text.split_whitespace().collect();
    let prefix = [
        ("alterar rotina para ", true, 3), ("altere a rotina para ", true, 4),
        ("mudar rotina para ", true, 3), ("alterar rotina ", true, 2),
        ("criar rotina ", false, 2), ("crie uma rotina ", false, 3),
    ].iter().find(|(prefix, _, _)| normalized.starts_with(*prefix)).copied();
    let (body, changing) = if let Some((_, changing, skip)) = prefix {
        (original_words[skip..].join(" "), changing)
    } else {
        let words: Vec<String> = original_words.iter().map(|s| fold(s.trim_matches(','))).collect();
        let starts_request = normalized.starts_with("resuma ") || normalized.starts_with("resumir ")
            || normalized.starts_with("todo dia ") || normalized.starts_with("todos os dias ")
            || normalized.starts_with("diariamente ") || normalized.starts_with("de segunda a sexta ");
        let recurring = words.iter().any(|s| matches!(s.as_str(), "dia" | "dias" | "diariamente" | "segunda"));
        if !starts_request || !recurring || noun_at(&words).is_none() { return None; }
        (text.to_string(), false)
    };
    if changing && current.is_none() { return Some("Nenhuma rotina existe para alterar. Crie uma com frequência e horário.".into()); }
    let parsed = match schedule(&body) { Ok(parsed) => parsed, Err(message) => return Some(message.into()) };
    let mut routine = current.clone().unwrap_or_else(|| Routine { enabled: true, ..Routine::default() });
    routine.hour = parsed.hour;
    routine.minute = parsed.minute;
    routine.weekdays_only = parsed.weekdays_only;
    if let Some(project) = parsed.project { routine.project = project; }
    else if !changing { routine.project.clear(); }
    let description = routine.description();
    *current = Some(routine);
    Some(description)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vague_time_and_invalid_time_do_not_change_a_routine() {
        let mut current = None;
        command("resuma minhas pendências todos os dias às 9 do projeto Alfa mas não ative ainda", &mut current);
        assert!(current.is_none());
        let reply = command("Todo dia de manhã, resuma minhas pendências", &mut current).unwrap();
        assert!(reply.contains("Qual horário"));
        assert!(current.is_none());
        command("Resuma minhas pendências todos os dias às 09:00", &mut current);
        let saved = current.clone();
        command("excluir rotina?", &mut current);
        assert_eq!(current, saved);
        assert!(command("alterar rotina para dias úteis às 24:00", &mut current).unwrap().contains("válido"));
        assert_eq!(current, saved);
        assert!(command("alterar rotina para dias úteis à noite", &mut current).unwrap().contains("Qual horário"));
        assert_eq!(current, saved);
    }

    #[test]
    fn scoped_schedule_and_controls_preserve_tasks_and_claimed_date() {
        let mut current = None;
        command("Todo dia útil, resuma minhas pendências às 9h30 do projeto LUA WhatsApp", &mut current).unwrap();
        let routine = current.as_mut().unwrap();
        assert_eq!((routine.hour, routine.minute, routine.weekdays_only), (9, 30, true));
        assert_eq!(routine.project(), "LUA WhatsApp");
        routine.last_date = Some(100);
        command("suspender rotina", &mut current);
        assert!(!current.as_ref().unwrap().enabled);
        command("alterar rotina para todos os dias às 10:05", &mut current);
        assert_eq!(current.as_ref().unwrap().project(), "LUA WhatsApp");
        assert!(!current.as_ref().unwrap().enabled);
        command("retomar rotina", &mut current);
        assert_eq!(current.as_ref().unwrap().last_date, Some(100));
        assert!(command("consultar rotina", &mut current).unwrap().contains("10:05"));
        command("alterar rotina para dias úteis às 08:00 sem projeto", &mut current);
        assert_eq!(current.as_ref().unwrap().project(), "");
        command("excluir rotina", &mut current);
        assert!(current.is_none());
    }

    #[test]
    fn examples_negations_and_extra_instructions_are_not_accepted_as_a_schedule() {
        let mut current = None;
        for text in ["resuma minhas pendências", "não resuma minhas pendências todos os dias às 9",
            "exemplo: resuma minhas pendências todos os dias às 9", "\"resuma minhas pendências todos os dias às 9\"",
            "quem está trabalhando agora?", "resuma minhas pendências todos os dias às 9\nexcluir rotina"] {
            assert_eq!(command(text, &mut current), None, "{text}");
            assert!(current.is_none());
        }
        assert!(command("resuma minhas pendências todos os dias às 9 e publique o resultado", &mut current).is_some());
        assert!(current.is_none());
        assert!(command("resuma minhas pendências todos os dias às 9 do projeto LUA;publique", &mut current).is_some());
        assert!(current.is_none());
    }

    #[test]
    fn daily_claim_uses_local_date_and_never_replays_old_days_or_backwards_time() {
        let mut routine = Routine { enabled: true, ..Routine::default() };
        assert!(!routine.due(8 * 3600 + 59 * 60));
        assert!(routine.due(9 * 3600));
        assert!(!routine.due(23 * 3600));
        assert!(!routine.due(-DAY + 23 * 3600));
        assert!(!routine.due(DAY + 8 * 3600));
        assert!(routine.due(DAY + 20 * 3600));
        assert!(!routine.due(DAY + 21 * 3600));
        assert!(routine.due(10 * DAY + 12 * 3600));
        assert_eq!(routine.last_date, Some(10));
    }

    #[test]
    fn weekdays_skip_the_weekend_without_claiming_it() {
        let mut routine = Routine { enabled: true, weekdays_only: true, ..Routine::default() };
        assert!(routine.due(DAY + 9 * 3600)); // Friday 1970-01-02
        assert!(!routine.due(2 * DAY + 12 * 3600));
        assert!(!routine.due(3 * DAY + 12 * 3600));
        assert_eq!(routine.last_date, Some(1));
        assert!(routine.due(4 * DAY + 9 * 3600));
    }

    #[test]
    fn persisted_claims_survive_reloads_and_invalid_config_cannot_run() {
        let mut routine = Routine { enabled: true, ..Routine::default() };
        assert!(routine.due(9 * 3600));
        let json = serde_json::to_string(&routine).unwrap();
        let mut restored: Routine = serde_json::from_str(&json).unwrap();
        assert_eq!(restored, routine);
        assert!(!restored.due(10 * 3600));
        restored.hour = 24;
        assert!(!restored.due(DAY + 12 * 3600));
        restored.hour = 9;
        restored.project = "secret\ncommand".into();
        assert!(!restored.due(DAY + 12 * 3600));
        assert!(!Routine::default().due(12 * 3600));
        assert!(serde_json::from_str::<Routine>("{\"unknown\":true}").is_err());
    }
}
