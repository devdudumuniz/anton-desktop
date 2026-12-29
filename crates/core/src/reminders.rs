//! Explicit local alarms/reminders, pure civil-time state and a finite pt-BR grammar.
//!
//! Times have the same meaning as date/routines: Unix seconds shifted to the
//! user's local civil clock by the caller, not UTC or a timezone conversion.
//! Only the requested reminder text and schedule are stored, never the command,
//! transcript, agent context or inferred task. `due` claims occurrences before
//! returning them: persist its updated state before delivering notifications.
//! Delivery, sound, persistence and consent for microphone use belong to the shell.
use crate::assistant;
use crate::date::{self, Date, DAY};
use crate::routines::Routine;
use crate::sessions::clean_text;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

const MAX_ITEMS: usize = 64;
const MAX_INPUT: usize = 1024;
const MAX_TEXT: usize = 240;
const LAST_SECOND: i64 = 253_402_300_799; // 9999-12-31, local civil time.
const HELP: &str = "Use um horário local como “amanhã às 07:30”, “em 10 minutos” ou “dias úteis às 09:00”.";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind { Alarm, Reminder }
impl Kind {
    fn label(self) -> &'static str { match self { Self::Alarm => "Alarme", Self::Reminder => "Lembrete" } }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Repeat {
    #[default]
    Once,
    Daily,
    Weekdays,
    /// Monday = 0, Sunday = 6. Invalid persisted values never run.
    Weekly(u8),
}
impl Repeat {
    fn allows(self, day: i64) -> bool {
        let weekday = Date::from_days(day).weekday();
        match self { Self::Once | Self::Daily => true, Self::Weekdays => weekday < 5, Self::Weekly(w) => weekday == usize::from(w) }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Reminder {
    pub id: u64,
    pub kind: Kind,
    pub text: String,
    pub enabled: bool,
    /// Next concrete occurrence, including an explicitly deferred occurrence.
    pub at: i64,
    pub repeat: Repeat,
    /// Regular recurring time; deferral changes only `at`, not this baseline.
    pub minute: u16,
    pub deferred: bool,
    /// Claim watermark. A backwards clock cannot repeat a delivered occurrence.
    pub last_fired: Option<i64>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Reminders {
    pub items: Vec<Reminder>,
    /// Monotonic allocation; deleting an item never reuses its identifier.
    pub next_id: u64,
}

fn valid_time(now: i64) -> bool { (0..=LAST_SECOND).contains(&now) }
fn valid(items: &Reminders) -> bool {
    if items.items.len() > MAX_ITEMS { return false; }
    let mut ids = BTreeSet::new();
    items.items.iter().all(|r| r.id > 0 && ids.insert(r.id) && valid_time(r.at)
        && r.minute < 1440 && !matches!(r.repeat, Repeat::Weekly(w) if w > 6)
        && r.last_fired.is_none_or(valid_time) && !r.text.is_empty()
        && r.text.chars().count() <= MAX_TEXT && clean_text(&r.text, MAX_TEXT) == r.text
        && (r.deferred || r.repeat == Repeat::Once
            || r.at.rem_euclid(DAY) == i64::from(r.minute) * 60 && r.repeat.allows(r.at.div_euclid(DAY))))
}
fn next(repeat: Repeat, minute: u16, after: i64) -> Option<i64> {
    if !valid_time(after) || minute >= 1440 || repeat == Repeat::Once { return None; }
    for offset in 0..=7 {
        let day = after.div_euclid(DAY) + offset;
        let at = day * DAY + i64::from(minute) * 60;
        if valid_time(at) && at > after && repeat.allows(day) { return Some(at); }
    }
    None
}
fn when(at: i64) -> String {
    format!("{} às {}", Date::of(at).key(), date::clock(date::minutes(at), true))
}
fn recurrence(r: &Reminder) -> String {
    let frequency = match r.repeat {
        Repeat::Once => return "uma vez".into(),
        Repeat::Daily => "todos os dias",
        Repeat::Weekdays => "dias úteis",
        Repeat::Weekly(w) => ["toda segunda-feira", "toda terça-feira", "toda quarta-feira", "toda quinta-feira",
            "toda sexta-feira", "todo sábado", "todo domingo"].get(w as usize).copied().unwrap_or("frequência inválida"),
    };
    format!("{frequency} às {}", date::clock(i64::from(r.minute), true))
}
fn description(r: &Reminder, now: i64) -> String {
    let state = if r.enabled { if r.at <= now { "pendente do aviso" } else { "ativo" } }
        else if r.repeat == Repeat::Once && r.last_fired.is_some() { "avisado" } else { "suspenso" };
    format!("{} {} · {} · {} · {} · {}{}", r.kind.label(), r.id, r.text, state, when(r.at), recurrence(r),
        if r.deferred { " · apenas o próximo aviso foi alterado" } else { "" })
}

/// One line per valid item; no state is changed. Empty means no configured items.
pub fn summary(items: &Reminders, local_now: i64) -> Vec<String> {
    if !valid_time(local_now) || !valid(items) { return vec!["Não consegui validar a lista de lembretes. Nenhum aviso foi disparado.".into()]; }
    let mut rows: Vec<_> = items.items.iter().collect();
    rows.sort_by_key(|r| (!r.enabled, r.at, r.id));
    rows.into_iter().map(|r| description(r, local_now)).collect()
}

/// Active occurrences forecast for exactly this local civil day; no claiming,
/// catch-up, delivery or mutation. A suspended reminder is never an agenda item.
pub fn on_day(items: &Reminders, local_day_start: i64) -> Vec<String> {
    if !valid_time(local_day_start) || local_day_start.rem_euclid(DAY) != 0 || !valid(items) { return vec![]; }
    let day = local_day_start.div_euclid(DAY);
    let mut rows = vec![];
    for r in &items.items {
        if !r.enabled { continue; }
        let scheduled_day = r.at.div_euclid(DAY);
        let at = if day == scheduled_day { Some(r.at) }
            else if day > scheduled_day && r.repeat != Repeat::Once && r.repeat.allows(day) {
                Some(local_day_start + i64::from(r.minute) * 60)
            } else { None };
        if let Some(at) = at.filter(|at| valid_time(*at) && r.last_fired.is_none_or(|last| *at > last)) {
            rows.push((at, r.id, format!("{} {} · {} · previsto {}", r.kind.label(), r.id, r.text, when(at))));
        }
    }
    rows.sort_by_key(|(at, id, _)| (*at, *id));
    rows.into_iter().map(|(_, _, text)| text).collect()
}

/// Claims each eligible occurrence once. Recurrences catch up only on today's
/// allowed day, like Routine::due, rather than replaying missed past dates.
/// Explicit one-shot/deferred reminders can notify late after sleep/restart.
pub fn due(items: &mut Reminders, local_now: i64) -> Vec<String> {
    if !valid_time(local_now) || !valid(items) { return vec![]; }
    let mut notices = vec![];
    for r in &mut items.items {
        if !r.enabled || r.at > local_now || r.last_fired.is_some_and(|last| last >= local_now) { continue; }
        if r.repeat != Repeat::Once && !r.deferred {
            let mut routine = Routine { enabled: true, hour: (r.minute / 60) as u8, minute: (r.minute % 60) as u8,
                weekdays_only: r.repeat == Repeat::Weekdays, last_date: r.last_fired.map(|last| last.div_euclid(DAY)),
                ..Routine::default() };
            if !r.repeat.allows(local_now.div_euclid(DAY)) || !routine.due(local_now) {
                if let Some(at) = next(r.repeat, r.minute, local_now) { r.at = at; } else { r.enabled = false; }
                continue;
            }
        }
        let scheduled = if r.repeat != Repeat::Once && !r.deferred { Date::of(local_now).at(i64::from(r.minute)) } else { r.at };
        r.last_fired = Some(local_now);
        r.deferred = false;
        if r.repeat == Repeat::Once { r.enabled = false; }
        else {
            // Even an occurrence moved earlier consumes this day's occurrence.
            let end_of_today = local_now.div_euclid(DAY) * DAY + DAY - 1;
            if let Some(at) = next(r.repeat, r.minute, end_of_today) { r.at = at; } else { r.enabled = false; }
        }
        notices.push(format!("{} {} · {} · programado {}{}", r.kind.label(), r.id, r.text, when(scheduled),
            if r.repeat == Repeat::Once && local_now - scheduled >= 60 { " · aviso atrasado" } else { "" }));
    }
    notices
}

fn clock(raw: &str) -> Option<u16> {
    let normalized = raw.to_ascii_lowercase();
    let raw = normalized.as_str();
    let numeric = |s: &str| !s.is_empty() && s.len() <= 2 && s.bytes().all(|c| c.is_ascii_digit());
    let (h, m) = if let Some((h, m)) = raw.split_once(':') {
        if !numeric(h) || m.len() != 2 || !numeric(m) { return None; }
        (h.parse::<u16>().ok()?, m.parse::<u16>().ok()?)
    } else if let Some((h, m)) = raw.split_once('h') {
        if !numeric(h) || (!m.is_empty() && (m.len() != 2 || !numeric(m))) { return None; }
        (h.parse::<u16>().ok()?, if m.is_empty() { 0 } else { m.parse::<u16>().ok()? })
    } else { if !numeric(raw) { return None; } (raw.parse::<u16>().ok()?, 0) };
    (h < 24 && m < 60).then_some(h * 60 + m)
}
fn weekday(raw: &str) -> Option<u8> {
    let raw = raw.strip_suffix(" feira").unwrap_or(raw);
    ["segunda", "terca", "quarta", "quinta", "sexta", "sabado", "domingo"].iter().position(|d| *d == raw).map(|d| d as u8)
}
fn number(raw: &str) -> Option<i64> {
    if !raw.is_empty() && raw.len() <= 8 && raw.bytes().all(|c| c.is_ascii_digit()) { return raw.parse().ok(); }
    match raw { "um" | "uma" => Some(1), "dois" | "duas" => Some(2), "tres" => Some(3), "quatro" => Some(4),
        "cinco" => Some(5), "seis" => Some(6), "sete" => Some(7), "oito" => Some(8), "nove" => Some(9),
        "dez" => Some(10), "quinze" => Some(15), "vinte" => Some(20), "trinta" => Some(30), _ => None }
}
fn duration(raw: &[&str]) -> Option<i64> {
    let [amount, unit] = raw else { return None };
    // Check before word normalization strips a sign and turns "-10" into "10".
    if !amount.chars().all(char::is_alphanumeric) || !unit.chars().all(char::is_alphabetic) { return None; }
    let n = number(&assistant::words(amount))?;
    let scale = match assistant::words(unit).as_str() { "min" | "minuto" | "minutos" => 60, "h" | "hora" | "horas" => 3600,
        "dia" | "dias" => DAY, _ => return None };
    let seconds = n.checked_mul(scale)?;
    (1..=366 * DAY).contains(&seconds).then_some(seconds)
}
struct Schedule { at: i64, minute: u16, repeat: Repeat, explicit_repeat: bool }
fn schedule(mut raw: &[&str], now: i64) -> Result<Schedule, &'static str> {
    if raw.first().is_some_and(|s| assistant::words(s) == "para") { raw = &raw[1..]; }
    let words: Vec<_> = raw.iter().map(|s| assistant::words(s)).collect();
    let delay = if words.first().is_some_and(|s| s == "em") { Some(&raw[1..]) }
        else if words.get(..2).is_some_and(|w| w[0] == "daqui" && w[1] == "a") { Some(&raw[2..]) } else { None };
    if let Some(delay) = delay {
        let at = duration(delay).and_then(|d| now.checked_add(d)).filter(|at| valid_time(*at)).ok_or(HELP)?;
        return Ok(Schedule { at, minute: date::minutes(at) as u16, repeat: Repeat::Once, explicit_repeat: false });
    }
    let (minute, head) = match raw {
        [time] => (clock(time).ok_or(HELP)?, &raw[..0]),
        _ if raw.len() >= 2 && words[raw.len() - 2] == "as" => (clock(raw[raw.len() - 1]).ok_or(HELP)?, &raw[..raw.len() - 2]),
        _ => return Err(HELP),
    };
    let frequency = assistant::words(&head.join(" "));
    let repeat = match frequency.as_str() {
        "todos os dias" | "todo dia" | "diariamente" => Some(Repeat::Daily),
        "dias uteis" | "todos os dias uteis" | "todo dia util" | "de segunda a sexta" => Some(Repeat::Weekdays),
        _ => frequency.strip_prefix("toda ").or_else(|| frequency.strip_prefix("todo ")).and_then(weekday).map(Repeat::Weekly),
    };
    if let Some(repeat) = repeat {
        return Ok(Schedule { at: next(repeat, minute, now).ok_or(HELP)?, minute, repeat, explicit_repeat: true });
    }
    let today = Date::of(now);
    let date = match frequency.as_str() {
        "" => {
            let at = today.at(i64::from(minute));
            if at > now { today } else { today.add(1) }
        }
        "hoje" => today,
        "amanha" => today.add(1),
        _ => {
            let date = head.join(" ");
            let date = date.strip_prefix("dia ").or_else(|| date.strip_prefix("em ")).unwrap_or(&date);
            if date.len() != 10 { return Err(HELP); }
            Date::parse(date).filter(|d| d.y >= 1970 && d.y <= 9999).ok_or(HELP)?
        }
    };
    let at = date.at(i64::from(minute));
    if !valid_time(at) || at <= now { return Err("Esse horário local já passou. Informe uma data e um horário futuros. Nada foi alterado."); }
    Ok(Schedule { at, minute, repeat: Repeat::Once, explicit_repeat: false })
}
fn kind(raw: &str) -> Option<Kind> {
    match raw { "alarme" => Some(Kind::Alarm), "lembrete" => Some(Kind::Reminder), _ => None }
}
fn marker(raw: &[&str]) -> bool {
    let Some(first) = raw.first() else { return false };
    let first = assistant::words(first);
    match first.as_str() {
        "as" | "hoje" | "amanha" | "daqui" | "diariamente" => true,
        "dias" => raw.get(1).is_some_and(|s| assistant::words(s) == "uteis"),
        "todos" => raw.get(..3).is_some_and(|w| assistant::words(w[1]) == "os" && assistant::words(w[2]) == "dias"),
        "todo" | "toda" => raw.get(1).is_some_and(|s| assistant::words(s) == "dia" || weekday(&assistant::words(s)).is_some()),
        "para" => marker(&raw[1..]),
        "em" => raw.get(1).is_some_and(|n| n.len() == 10 || number(&assistant::words(n)).is_some()
            && raw.get(2).is_some_and(|u| matches!(assistant::words(u).as_str(), "min" | "minuto" | "minutos" | "h" | "hora" | "horas" | "dia" | "dias"))),
        "dia" => raw.get(1).is_some_and(|n| n.len() == 10),
        "de" => raw.get(1).is_some_and(|n| assistant::words(n) == "segunda"),
        _ => raw[0].len() == 10 && raw[0].as_bytes().get(4) == Some(&b'-'),
    }
}
fn withheld(text: &str) -> bool {
    let words = assistant::words(text);
    words.split_whitespace().any(|w| matches!(w, "mas" | "porem" | "talvez" | "aguarde" | "desconsidere" | "corrigindo" | "exceto" | "se"))
        || ["nao crie", "nao criar", "nao ative", "nao ativar", "nao agende", "nao agendar", "nao programe", "nao programar",
            "nao registre", "nao registrar", "nao quero", "nao desejo", "sem criar", "sem ativar"].iter().any(|s| words.contains(s))
}

/// Only explicit complete commands mutate state. Questions, quotations,
/// negations of an action and unknown syntax never imply consent or fuzzy IDs.
pub fn command(input: &str, items: &mut Reminders, local_now: i64) -> Option<String> {
    if input.len() > MAX_INPUT || input.chars().any(char::is_control) || assistant::quoted(input) || input.contains(';') { return None; }
    let question = input.contains('?');
    let input = assistant::request(input).trim().trim_end_matches(['.', '!', '?']).trim();
    let normalized = assistant::words(input);
    let query_kind = match normalized.as_str() {
        "listar lembretes" | "meus lembretes" | "mostrar lembretes" | "mostre meus lembretes" | "consultar lembretes"
        | "quais sao meus lembretes" | "quais sao os meus lembretes" => Some(Some(Kind::Reminder)),
        "listar alarmes" | "meus alarmes" | "mostrar alarmes" | "mostre meus alarmes" | "consultar alarmes"
        | "quais sao meus alarmes" | "quais sao os meus alarmes" => Some(Some(Kind::Alarm)),
        "listar alarmes e lembretes" | "listar lembretes e alarmes" | "meus alarmes e lembretes" | "consultar avisos" => Some(None),
        _ => None,
    };
    if let Some(filter) = query_kind {
        if !valid_time(local_now) || !valid(items) { return Some("Lista de lembretes inválida. Nada foi alterado.".into()); }
        let lines: Vec<_> = items.items.iter().filter(|r| filter.is_none_or(|k| r.kind == k)).map(|r| description(r, local_now)).collect();
        return Some(if lines.is_empty() { "Nenhum aviso configurado nessa lista.".into() } else { lines.join("\n") });
    }
    let raw: Vec<_> = input.split_whitespace().collect();
    let words: Vec<_> = raw.iter().map(|s| assistant::words(s)).collect();
    let first = words.first()?.as_str();
    let create = if words.get(..3).is_some_and(|w| w[0] == "me" && w[1] == "lembre" && w[2] == "de") { Some((Kind::Reminder, 3)) }
        else if words.get(..2).is_some_and(|w| matches!(w[0].as_str(), "lembre" | "lembre me") && w[1] == "de") { Some((Kind::Reminder, 2)) }
        else if matches!(first, "criar" | "crie" | "definir" | "defina" | "programar" | "programe" | "agendar" | "agende") {
            let at = 1 + usize::from(words.get(1).is_some_and(|w| matches!(w.as_str(), "um" | "o")));
            kind(words.get(at)?.as_str()).map(|k| (k, at + 1))
        } else { None };
    let control = matches!(first, "consultar" | "mostrar" | "mostre" | "suspender" | "suspenda" | "pausar" | "pause"
        | "retomar" | "retome" | "reativar" | "reative" | "excluir" | "exclua" | "cancelar" | "cancele" | "remover" | "remova"
        | "adiar" | "adie" | "reagendar" | "reagende" | "alterar" | "altere");
    if create.is_none() && !control { return None; }
    let read = matches!(first, "consultar" | "mostrar" | "mostre");
    if question && !read { return None; }
    if !valid_time(local_now) || !valid(items) { return Some("Lista ou horário local inválido. Nada foi alterado.".into()); }
    if withheld(input) { return Some("A frase contém uma condição ou ressalva. Nada foi alterado. Use um horário explícito em um pedido direto.".into()); }
    if let Some((kind, mut start)) = create {
        if words.get(start).is_some_and(|w| w == "de") { start += 1; }
        let (text, plan) = if kind == Kind::Alarm {
            match schedule(&raw[start..], local_now) { Ok(p) => ("Alarme".into(), p), Err(e) => return Some(e.into()) }
        } else {
            let Some(at) = (start..raw.len()).find(|&at| marker(&raw[at..])) else { return Some(HELP.into()) };
            let text = clean_text(&raw[start..at].join(" "), MAX_TEXT + 1);
            if text.is_empty() || text.chars().count() > MAX_TEXT { return Some("Informe apenas o texto do lembrete, com até 240 caracteres, seguido do horário.".into()); }
            let plan = match schedule(&raw[at..], local_now) { Ok(p) => p, Err(e) => return Some(e.into()) };
            (text, plan)
        };
        if items.items.len() == MAX_ITEMS { return Some("A lista local já possui 64 avisos. Exclua um identificador antes de criar outro.".into()); }
        let Some(minimum) = items.items.iter().map(|r| r.id).max().unwrap_or(0).checked_add(1) else {
            return Some("Não há identificadores disponíveis. Nada foi alterado.".into());
        };
        let id = items.next_id.max(minimum).max(1);
        let Some(next_id) = id.checked_add(1) else { return Some("Não há identificadores disponíveis. Nada foi alterado.".into()) };
        let reminder = Reminder { id, kind, text, enabled: true, at: plan.at, repeat: plan.repeat,
            minute: plan.minute, deferred: false, last_fired: None };
        let reply = format!("Criado · {}", description(&reminder, local_now));
        items.items.push(reminder);
        items.next_id = next_id;
        return Some(reply);
    }
    let at = 1 + usize::from(words.get(1).is_some_and(|w| matches!(w.as_str(), "o" | "um")));
    let kind = kind(words.get(at)?.as_str())?;
    let id = raw.get(at + 1).filter(|s| !s.is_empty() && s.len() <= 20 && s.bytes().all(|c| c.is_ascii_digit())).and_then(|s| s.parse::<u64>().ok());
    let Some(id) = id.filter(|id| *id > 0) else { return Some("Informe o tipo e o identificador exatos, como em “suspender lembrete 1”.".into()) };
    let Some(index) = items.items.iter().position(|r| r.id == id && r.kind == kind) else { return Some("Esse identificador não existe nessa lista. Consulte os avisos antes de alterar.".into()) };
    let rest = &raw[at + 2..];
    if read {
        return Some(if rest.is_empty() { description(&items.items[index], local_now) } else { "Consulte apenas um identificador por vez.".into() });
    }
    if matches!(first, "adiar" | "adie") {
        if rest.first().is_none_or(|s| assistant::words(s) != "por") { return Some("Diga “adiar lembrete 1 por 10 minutos”.".into()); }
        let Some(delay) = duration(&rest[1..]) else { return Some("Informe um intervalo positivo em minutos, horas ou dias.".into()) };
        let r = &mut items.items[index];
        let base = r.at.max(local_now);
        let Some(at) = base.checked_add(delay).filter(|at| valid_time(*at)) else { return Some("O novo horário excede o calendário aceito. Nada foi alterado.".into()) };
        r.at = at; r.deferred = true; r.enabled = true; r.last_fired = None;
        return Some(format!("Adiado · {}", description(r, local_now)));
    }
    if matches!(first, "reagendar" | "reagende" | "alterar" | "altere") {
        if rest.first().is_none_or(|s| assistant::words(s) != "para") { return Some(format!("Diga “reagendar lembrete 1 para amanhã às 11:00”. {HELP}")); }
        let plan = match schedule(&rest[1..], local_now) { Ok(p) => p, Err(e) => return Some(e.into()) };
        let r = &mut items.items[index];
        r.at = plan.at; r.enabled = true; r.last_fired = None;
        if plan.explicit_repeat { r.repeat = plan.repeat; r.minute = plan.minute; r.deferred = false; }
        else { r.deferred = true; }
        return Some(format!("Reagendado · {}", description(r, local_now)));
    }
    if !rest.is_empty() { return Some("Informe apenas uma ação e o identificador exato. Nada foi alterado.".into()); }
    if matches!(first, "excluir" | "exclua" | "cancelar" | "cancele" | "remover" | "remova") {
        items.items.remove(index);
        return Some(format!("{} {id} excluído. Nenhuma tarefa ou agente foi interrompido.", kind.label()));
    }
    let r = &mut items.items[index];
    if matches!(first, "suspender" | "suspenda" | "pausar" | "pause") { r.enabled = false; return Some(format!("{} {id} suspenso.", kind.label())); }
    if matches!(first, "retomar" | "retome" | "reativar" | "reative") {
        if !r.enabled && r.at <= local_now {
            if r.repeat == Repeat::Once { return Some("O horário desse aviso já passou. Reagende-o explicitamente antes de reativar.".into()); }
            let Some(at) = next(r.repeat, r.minute, local_now) else { return Some("Não há próxima ocorrência válida no calendário.".into()) };
            r.at = at; r.deferred = false;
        }
        r.enabled = true;
        return Some(format!("Reativado · {}", description(r, local_now)));
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    fn at(y: i32, m: u8, d: u8, hour: i64, minute: i64) -> i64 { Date::new(y, m, d).at(hour * 60 + minute) }

    #[test]
    fn midnight_explicit_dates_and_invalid_times_preserve_intent() {
        let now = at(2026, 12, 31, 23, 55);
        let mut items = Reminders::default();
        command("criar alarme para às 00:05", &mut items, now).unwrap();
        assert_eq!(items.items[0].at, at(2027, 1, 1, 0, 5));
        let saved = items.clone();
        for text in ["criar alarme para hoje às 23:00", "criar alarme para amanhã às 24:00",
            "criar alarme para 2027-02-30 às 12:00", "criar alarme para amanhã às 07:",
            "criar alarme para amanhã às 7:3", "me lembre de pagar a conta hoje às 23:00"] {
            assert!(command(text, &mut items, now).is_some());
            assert_eq!(items, saved, "{text}");
        }
        command("me lembre de pagar a conta amanhã às 08:00", &mut items, now).unwrap();
        assert_eq!(items.items[1].text, "pagar a conta");
        assert_eq!(items.items[1].at, at(2027, 1, 1, 8, 0));
    }

    #[test]
    fn no_question_example_negation_or_extra_action_is_consent() {
        let now = at(2026, 12, 28, 8, 0);
        let mut items = Reminders::default();
        for text in ["criar alarme para amanhã às 07:30?", "não criar alarme para amanhã às 07:30",
            "exemplo: criar alarme para amanhã às 07:30", "\"criar alarme para amanhã às 07:30\"",
            "me lembre de pagar a conta amanhã às 18:00 mas não ative ainda", "criar alarme para amanhã às 07:30 e desligue o computador",
            "me lembre de pagar a conta amanhã às 18:00\nexcluir alarme 1"] {
            command(text, &mut items, now);
            assert!(items.items.is_empty(), "{text}");
        }
        command("me lembre de não publicar o rascunho amanhã às 18:00", &mut items, now);
        // Example/draft delimiters are conservatively not executable commands.
        assert!(items.items.is_empty());
        command("me lembre de não publicar o relatório amanhã às 18:00", &mut items, now).unwrap();
        assert_eq!(items.items[0].text, "não publicar o relatório");
    }

    #[test]
    fn one_shot_claim_is_unique_after_reload_and_backwards_clock() {
        let now = at(2026, 12, 28, 23, 58);
        let mut items = Reminders::default();
        command("me lembre de beber água em 5 minutos", &mut items, now).unwrap();
        assert_eq!(items.items[0].at, at(2026, 12, 29, 0, 3));
        assert!(due(&mut items, now + 299).is_empty());
        assert_eq!(due(&mut items, now + 300).len(), 1);
        let mut restored: Reminders = serde_json::from_str(&serde_json::to_string(&items).unwrap()).unwrap();
        for time in [now, now + 300, now + DAY] { assert!(due(&mut restored, time).is_empty()); }
        assert!(command("retomar lembrete 1", &mut restored, now + 301).unwrap().contains("Reagende"));
    }

    #[test]
    fn recurrence_uses_civil_days_skips_weekends_and_does_not_replay() {
        let friday = at(2026, 12, 25, 8, 0);
        let mut items = Reminders::default();
        command("criar lembrete de revisar pendências dias úteis às 09:00", &mut items, friday).unwrap();
        assert_eq!(due(&mut items, friday + 3600).len(), 1);
        assert!(due(&mut items, friday + 3 * 3600).is_empty());
        assert!(due(&mut items, friday - DAY + 3600).is_empty());
        assert!(due(&mut items, friday + DAY + 12 * 3600).is_empty());
        assert_eq!(items.items[0].at, at(2026, 12, 28, 9, 0));
        let notice = due(&mut items, at(2027, 1, 4, 12, 0));
        assert_eq!(notice.len(), 1);
        assert!(notice[0].contains("2027-01-04"));
        assert_eq!(items.items[0].at, at(2027, 1, 5, 9, 0));
        command("criar alarme para toda segunda-feira às 07:30", &mut items, friday).unwrap();
        assert_eq!(items.items[1].at, at(2026, 12, 28, 7, 30));
    }

    #[test]
    fn deferral_reschedule_suspend_and_removal_require_exact_ids() {
        let now = at(2026, 12, 28, 8, 0);
        let mut items = Reminders::default();
        command("criar lembrete de revisar código todos os dias às 09:00", &mut items, now).unwrap();
        command("adiar lembrete 1 por 10 minutos", &mut items, now).unwrap();
        assert_eq!(items.items[0].at, now + 70 * 60);
        assert_eq!(items.items[0].minute, 9 * 60);
        assert!(due(&mut items, now + 3600).is_empty());
        assert_eq!(due(&mut items, now + 70 * 60).len(), 1);
        command("reagendar lembrete 1 para amanhã às 08:00", &mut items, now + 80 * 60).unwrap();
        assert_eq!(items.items[0].repeat, Repeat::Daily);
        assert_eq!(items.items[0].minute, 9 * 60);
        command("suspender lembrete 1", &mut items, now).unwrap();
        assert!(due(&mut items, now + 2 * DAY).is_empty());
        command("retomar lembrete 1", &mut items, now + 2 * DAY).unwrap();
        let saved = items.clone();
        for text in ["excluir lembrete 1?", "excluir alarme 1", "adiar lembrete 1 por -10 minutos", "excluir lembrete 1 e alarme 2",
            "reagendar lembrete 1 para em −10 minutos", "criar alarme em -5 minutos"] {
            command(text, &mut items, now);
            assert_eq!(items, saved, "{text}");
        }
        command("cancele o lembrete 1", &mut items, now).unwrap();
        assert!(items.items.is_empty());
        command("criar alarme para amanhã às 08:00", &mut items, now).unwrap();
        assert_eq!(items.items[0].id, 2);
    }

    #[test]
    fn forecast_and_summary_are_read_only_and_malformed_state_never_runs() {
        let now = at(2026, 12, 28, 8, 0);
        let mut items = Reminders::default();
        command("me lembre de revisar código amanhã às 10:00", &mut items, now).unwrap();
        command("criar alarme para todos os dias às 09:00", &mut items, now).unwrap();
        let saved = items.clone();
        assert_eq!(on_day(&items, Date::of(now).at(0)).len(), 1);
        assert_eq!(on_day(&items, Date::of(now).add(1).at(0)).len(), 2);
        assert_eq!(summary(&items, now).len(), 2);
        assert!(command("listar alarmes?", &mut items, now).unwrap().contains("Alarme 2"));
        assert_eq!(items, saved);
        items.items[1].repeat = Repeat::Weekly(9);
        assert!(due(&mut items, now + 3 * DAY).is_empty());
        assert!(on_day(&items, Date::of(now).at(0)).is_empty());
        assert!(serde_json::from_str::<Reminders>("{\"unexpected\":true}").is_err());
    }

    #[test]
    fn early_deferral_consumes_the_occurrence_and_titles_are_not_schedules() {
        let now = at(2026, 12, 28, 7, 0);
        let mut items = Reminders::default();
        command("criar lembrete de revisar todos os documentos todos os dias às 09:00", &mut items, now).unwrap();
        assert_eq!(items.items[0].text, "revisar todos os documentos");
        command("reagendar lembrete 1 para hoje às 08:00", &mut items, now).unwrap();
        assert_eq!(due(&mut items, now + 3600).len(), 1);
        assert!(due(&mut items, now + 2 * 3600).is_empty());
        assert_eq!(items.items[0].at, at(2026, 12, 29, 9, 0));
        command("suspender lembrete 1", &mut items, now + 2 * 3600).unwrap();
        command("adiar lembrete 1 por 10 minutos", &mut items, now + 2 * 3600).unwrap();
        assert_eq!(items.items[0].at, at(2026, 12, 29, 9, 10));
    }
}
