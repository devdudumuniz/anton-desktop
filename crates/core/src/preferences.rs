//! Explicit, correctable project aliases and agent preferences, never execution authority.
//!
//! Call `command` only for the current user's explicit request, not a recovered chat, agent
//! output or unconfirmed dictation. `Selection::subject` is for search only: send the original
//! request unchanged. This module performs no I/O and discovers no projects or agents.
use crate::assistant::{self, words};
use crate::sessions::Provider;
use serde::{Deserialize, Serialize};

pub const MAX_PROJECTS: usize = 64;
pub const MAX_ALIASES: usize = 128;
const MAX_NAME_CHARS: usize = 96;
const MAX_INPUT_BYTES: usize = 8192;
const MAX_COMMAND_BYTES: usize = 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Source { ExplicitUser }

/// Records an explicit preference, not an authenticated identity or agent recommendation.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Origin {
    pub source: Source,
    pub revision: u64,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProjectPreference {
    pub project: String,
    pub provider: Provider,
    pub origin: Origin,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProjectAlias {
    pub alias: String,
    pub project: String,
    pub origin: Origin,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "RawPreferences")]
pub struct Preferences {
    pub version: u8,
    pub revision: u64,
    pub projects: Vec<ProjectPreference>,
    pub aliases: Vec<ProjectAlias>,
}
impl Default for Preferences {
    fn default() -> Self { Self { version: 1, revision: 0, projects: vec![], aliases: vec![] } }
}
#[derive(Deserialize)]
#[serde(default, deny_unknown_fields)]
struct RawPreferences {
    version: u8,
    revision: u64,
    #[serde(deserialize_with = "read_projects")]
    projects: Vec<ProjectPreference>,
    #[serde(deserialize_with = "read_aliases")]
    aliases: Vec<ProjectAlias>,
}
impl Default for RawPreferences {
    fn default() -> Self { Self { version: 1, revision: 0, projects: vec![], aliases: vec![] } }
}
impl TryFrom<RawPreferences> for Preferences {
    type Error = String;
    fn try_from(raw: RawPreferences) -> Result<Self, Self::Error> {
        let prefs = Self { version: raw.version, revision: raw.revision, projects: raw.projects, aliases: raw.aliases };
        prefs.validate()?;
        Ok(prefs)
    }
}
fn bounded<'de, D, T, const LIMIT: usize>(deserializer: D) -> Result<Vec<T>, D::Error>
where D: serde::Deserializer<'de>, T: Deserialize<'de> {
    struct List<T, const N: usize>(std::marker::PhantomData<T>);
    impl<'de, T: Deserialize<'de>, const N: usize> serde::de::Visitor<'de> for List<T, N> {
        type Value = Vec<T>;
        fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { write!(f, "no máximo {N} registros") }
        fn visit_seq<A: serde::de::SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
            if seq.size_hint().is_some_and(|n| n > N) { return Err(serde::de::Error::custom("Limite de preferências excedido.")); }
            let mut out = Vec::new();
            while let Some(item) = seq.next_element()? {
                if out.len() == N { return Err(serde::de::Error::custom("Limite de preferências excedido.")); }
                out.push(item);
            }
            Ok(out)
        }
    }
    deserializer.deserialize_seq(List::<T, LIMIT>(std::marker::PhantomData))
}
fn read_projects<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Vec<ProjectPreference>, D::Error> {
    bounded::<D, ProjectPreference, MAX_PROJECTS>(d)
}
fn read_aliases<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Vec<ProjectAlias>, D::Error> {
    bounded::<D, ProjectAlias, MAX_ALIASES>(d)
}
fn name(value: &str) -> bool {
    let normalized = words(value);
    !value.is_empty() && value.trim() == value && value.chars().count() <= MAX_NAME_CHARS
        && value.chars().all(|c| c.is_alphanumeric() || matches!(c, ' ' | '-' | '_' | '.' | '/'))
        && !normalized.is_empty() && normalized.split_whitespace().count() <= 12
        && !normalized.split_whitespace().any(|w| matches!(w,
            "nao" | "nunca" | "sem" | "publique" | "apague" | "exclua" | "ative" | "desative" |
            "envie" | "execute" | "salve" | "esqueca" | "corrija" | "prefira" | "consulte" |
            "continue" | "retome" | "implemente" | "crie" | "rode" | "teste" | "cancele" | "pause"))
        && !matches!(normalized.as_str(), "codex" | "claude" | "claude code" | "antigravity" | "projeto" | "anton")
}
impl Preferences {
    pub fn validate(&self) -> Result<(), String> {
        if self.version != 1 { return Err("Versão de preferências não suportada; o conteúdo foi preservado.".into()); }
        if self.projects.len() > MAX_PROJECTS || self.aliases.len() > MAX_ALIASES {
            return Err("Limite de preferências ou aliases excedido.".into());
        }
        let origin = |o: &Origin| o.revision > 0 && o.revision <= self.revision;
        let mut projects = Vec::new();
        for p in &self.projects {
            if !name(&p.project) || !origin(&p.origin) { return Err("Preferência com nome ou origem inválida.".into()); }
            let key = words(&p.project);
            if projects.contains(&key) { return Err("Há preferências duplicadas para o mesmo projeto.".into()); }
            projects.push(key);
        }
        let mut aliases = Vec::new();
        for a in &self.aliases {
            if !name(&a.alias) || !name(&a.project) || !origin(&a.origin) {
                return Err("Alias com nome, projeto ou origem inválida.".into());
            }
            let key = words(&a.alias);
            if aliases.contains(&key) || projects.contains(&key) || key == words(&a.project) {
                return Err("Alias duplicado ou em conflito com um projeto canônico.".into());
            }
            aliases.push(key);
        }
        if self.aliases.iter().any(|a| aliases.contains(&words(&a.project))) {
            return Err("Aliases não podem formar cadeias ou substituir outro projeto canônico.".into());
        }
        Ok(())
    }
    fn canonical(&self, value: &str) -> String {
        let key = words(value);
        self.aliases.iter().find(|a| words(&a.alias) == key).map(|a| a.project.clone())
            .or_else(|| self.projects.iter().find(|p| words(&p.project) == key).map(|p| p.project.clone()))
            .or_else(|| self.aliases.iter().find(|a| words(&a.project) == key).map(|a| a.project.clone()))
            .unwrap_or_else(|| value.to_owned())
    }
    fn next_origin(&mut self) -> Result<Origin, String> {
        self.revision = self.revision.checked_add(1).ok_or("O contador de preferências atingiu seu limite.")?;
        Ok(Origin { source: Source::ExplicitUser, revision: self.revision })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Selection {
    pub project: String,
    /// Routing hint only; never replaces observed task ownership or session/transport checks.
    pub provider: Option<Provider>,
    /// Alias substitution for search only; this is not an outgoing instruction.
    pub subject: String,
}
fn named_provider(value: &str) -> Option<Provider> {
    match words(value).as_str() {
        "codex" | "o codex" => Some(Provider::Codex),
        "claude" | "o claude" | "claude code" | "o claude code" => Some(Provider::Claude),
        "antigravity" | "o antigravity" => Some(Provider::Antigravity),
        _ => None,
    }
}
fn strip<'a>(raw: &'a str, prefixes: &[&str]) -> Option<&'a str> {
    let lower = raw.to_lowercase();
    prefixes.iter().find_map(|p| lower.starts_with(p).then(|| &raw[p.len()..]))
}
fn split<'a>(raw: &'a str, delimiter: &str) -> Option<(&'a str, &'a str)> {
    // These command delimiters are ASCII. Names are never sliced by a folded byte offset.
    let at = raw.to_ascii_lowercase().find(delimiter)?;
    Some((&raw[..at], &raw[at + delimiter.len()..]))
}
fn remember_provider(prefs: &mut Preferences, project: &str, provider: Provider) -> Result<String, String> {
    if !name(project) { return Err("Informe apenas um nome de projeto válido, sem outras instruções.".into()); }
    let project = prefs.canonical(project);
    let at = prefs.projects.iter().position(|p| words(&p.project) == words(&project));
    if at.is_some_and(|i| prefs.projects[i].provider == provider) {
        return Ok(format!("{} já é a preferência explícita para {project}.", provider.name()));
    }
    if at.is_none() && prefs.projects.len() == MAX_PROJECTS { return Err("Limite de projetos atingido. Esqueça uma preferência antes de incluir outra.".into()); }
    let origin = prefs.next_origin()?;
    let row = ProjectPreference { project: project.clone(), provider, origin };
    if let Some(i) = at { prefs.projects[i] = row; } else { prefs.projects.push(row); }
    Ok(format!("Preferência explícita: {} para {project}. Pedidos que indiquem outro agente têm prioridade.", provider.name()))
}
fn remember_alias(prefs: &mut Preferences, alias: &str, project: &str, correcting: bool) -> Result<String, String> {
    if !name(alias) || !name(project) { return Err("Use apenas nomes de alias e projeto, sem outras instruções.".into()); }
    let project = prefs.canonical(project);
    let at = prefs.aliases.iter().position(|a| words(&a.alias) == words(alias));
    if let Some(i) = at {
        if words(&prefs.aliases[i].project) == words(&project) {
            return Ok(format!("O alias {alias} já corresponde ao projeto {project}."));
        }
        if !correcting { return Err(format!("O alias {alias} já aponta para outro projeto. Use “corrija o alias … para o projeto …”.")); }
    } else {
        if correcting { return Err("Esse alias não existe. Use “defina o alias … para o projeto …”.".into()); }
        if prefs.aliases.len() == MAX_ALIASES { return Err("Limite de aliases atingido. Esqueça um antes de incluir outro.".into()); }
    }
    let origin = prefs.next_origin()?;
    let row = ProjectAlias { alias: alias.to_owned(), project: project.clone(), origin };
    if let Some(i) = at { prefs.aliases[i] = row; } else { prefs.aliases.push(row); }
    Ok(format!("Alias explícito: {alias} corresponde ao projeto {project}. Só a busca usa essa substituição."))
}
fn origin_text(origin: &Origin) -> String { format!("Origem: declaração explícita do usuário no Anton, revisão {}.", origin.revision) }

/// Supported examples: `prefira Codex para o projeto Aurora`,
/// `corrija o agente do projeto Aurora para Claude`,
/// `defina o alias Farol para o projeto Aurora`, `corrija o alias Farol para o projeto Horizonte`,
/// `consulte o agente do projeto Aurora`, `consulte o alias Farol`,
/// `esqueça o agente do projeto Aurora`, `esqueça o alias Farol`, `liste preferências`.
/// Questions, quotes, examples, compound commands and negative directives never mutate state.
pub fn command(input: &str, current: &mut Preferences) -> Option<String> {
    if input.len() > MAX_COMMAND_BYTES || input.contains(['?', ';', '\n', '\r'])
        || input.chars().any(char::is_control) || assistant::quoted(input) { return None; }
    let raw = assistant::request(input).trim().trim_end_matches(['.', '!']).trim();
    let text = words(raw);
    let mut next = current.clone();
    let result = if matches!(text.as_str(), "liste preferencias" | "consultar preferencias" | "minhas preferencias") {
        if let Err(error) = current.validate() { return Some(error); }
        let mut lines = vec![format!("{} preferência(s) de agente e {} alias(es) explícitos.", current.projects.len(), current.aliases.len())];
        lines.extend(current.projects.iter().take(8).map(|p| format!("{}: {}. {}", p.project, p.provider.name(), origin_text(&p.origin))));
        lines.extend(current.aliases.iter().take(8).map(|a| format!("{} → {}. {}", a.alias, a.project, origin_text(&a.origin))));
        if current.projects.len() > 8 || current.aliases.len() > 8 { lines.push("Consulte um projeto ou alias pelo nome para ver sua origem.".into()); }
        return Some(lines.join("\n"));
    } else if let Some(rest) = strip(raw, &["prefira "]) {
        let (agent, project) = split(rest, " para o projeto ").or_else(|| split(rest, " no projeto "))?;
        let Some(provider) = named_provider(agent) else { return Some("Escolha um único agente: Codex, Claude Code ou Antigravity.".into()); };
        current.validate().and_then(|_| remember_provider(&mut next, project, provider))
    } else if let Some(rest) = strip(raw, &["corrija o agente do projeto "]) {
        let (project, agent) = split(rest, " para ")?;
        let Some(provider) = named_provider(agent) else { return Some("Escolha um único agente: Codex, Claude Code ou Antigravity.".into()); };
        current.validate().and_then(|_| remember_provider(&mut next, project, provider))
    } else if let Some(rest) = strip(raw, &["defina o alias ", "corrija o alias "]) {
        let (alias, project) = split(rest, " para o projeto ")?;
        let correcting = text.starts_with("corrija ");
        current.validate().and_then(|_| remember_alias(&mut next, alias, project, correcting))
    } else if let Some(project) = strip(raw, &["consulte o agente do projeto ", "qual agente do projeto "]) {
        if let Err(error) = current.validate() { return Some(error); }
        if !name(project) { return Some("Informe apenas o nome do projeto.".into()); }
        let project = current.canonical(project);
        return Some(current.projects.iter().find(|p| words(&p.project) == words(&project))
            .map(|p| format!("{}: {}. {}", p.project, p.provider.name(), origin_text(&p.origin)))
            .unwrap_or_else(|| format!("Sem preferência explícita de agente para {project}.")));
    } else if let Some(alias) = strip(raw, &["consulte o alias "]) {
        if let Err(error) = current.validate() { return Some(error); }
        if !name(alias) { return Some("Informe apenas o nome do alias.".into()); }
        return Some(current.aliases.iter().find(|a| words(&a.alias) == words(alias))
            .map(|a| format!("{} → {}. {}", a.alias, a.project, origin_text(&a.origin)))
            .unwrap_or_else(|| "Alias não encontrado nas declarações explícitas.".into()));
    } else if let Some(project) = strip(raw, &["esqueça o agente do projeto ", "esqueca o agente do projeto "]) {
        if let Err(error) = current.validate() { return Some(error); }
        if !name(project) { return Some("Informe apenas o nome do projeto a esquecer.".into()); }
        let project = current.canonical(project);
        let old = next.projects.len();
        next.projects.retain(|p| words(&p.project) != words(&project));
        if old == next.projects.len() { return Some("Não havia preferência de agente para esse projeto.".into()); }
        next.next_origin().map(|_| format!("Preferência de agente esquecida para {project}. Os aliases e tarefas foram preservados."))
    } else if let Some(alias) = strip(raw, &["esqueça o alias ", "esqueca o alias "]) {
        if let Err(error) = current.validate() { return Some(error); }
        if !name(alias) { return Some("Informe apenas o alias a esquecer.".into()); }
        let old = next.aliases.len();
        next.aliases.retain(|a| words(&a.alias) != words(alias));
        if old == next.aliases.len() { return Some("Não havia esse alias explícito.".into()); }
        next.next_origin().map(|_| "Alias esquecido. Preferências de agente e tarefas foram preservadas.".into())
    } else { return None; };
    Some(match result.and_then(|message| next.validate().map(|_| message)) {
        Ok(message) => { *current = next; message }
        Err(error) => error,
    })
}

struct Token {
    value: String,
    start: usize,
    end: usize,
}
fn tokens(input: &str) -> Vec<Token> {
    let mut out = Vec::new();
    let mut start = None;
    for (at, ch) in input.char_indices().chain(std::iter::once((input.len(), ' '))) {
        if ch.is_alphanumeric() { start.get_or_insert(at); }
        else if let Some(from) = start.take() {
            out.push(Token { value: words(&input[from..at]), start: from, end: at });
        }
    }
    out
}
fn negative(before: &[&str]) -> bool {
    ["sem", "exceto", "evite", "evite o", "nao use", "nao use o", "nunca use", "nunca use o",
        "nao mande ao", "nao envie ao", "sem usar", "sem usar o", "nao com", "nao para o", "nao o"]
        .iter().any(|p| before.ends_with(&p.split_whitespace().collect::<Vec<_>>()))
}

/// Resolve project metadata for search without modifying or granting authority to the request.
/// An explicit positive agent choice wins. A negated choice cannot silently fall back to the
/// same preferred agent. Multiple distinct project/agent destinations require clarification.
pub fn resolve(input: &str, prefs: &Preferences) -> Result<Option<Selection>, String> {
    prefs.validate()?;
    if input.len() > MAX_INPUT_BYTES || input.chars().any(|c| c.is_control() && !c.is_whitespace()) {
        return Err("Pedido grande demais ou com caracteres de controle.".into());
    }
    if assistant::quoted(input) { return Ok(None); }
    let tokens = tokens(input);
    let mut names: Vec<(Vec<String>, String, bool)> = prefs.projects.iter()
        .map(|p| (words(&p.project).split_whitespace().map(str::to_owned).collect(), p.project.clone(), false)).collect();
    for a in &prefs.aliases {
        names.push((words(&a.alias).split_whitespace().map(str::to_owned).collect(), a.project.clone(), true));
        names.push((words(&a.project).split_whitespace().map(str::to_owned).collect(), a.project.clone(), false));
    }
    let mut project: Option<String> = None;
    let mut replacements = Vec::new();
    let mut covered = vec![false; tokens.len()];
    let mut i = 0;
    while i < tokens.len() {
        let mut longest: Option<&(Vec<String>, String, bool)> = None;
        for entry in &names {
            if tokens.get(i..i + entry.0.len()).is_some_and(|part| part.iter().map(|t| &t.value).eq(entry.0.iter()))
                && longest.is_none_or(|old| old.0.len() < entry.0.len()) { longest = Some(entry); }
        }
        let Some((key, canonical, alias)) = longest else { i += 1; continue };
        if project.as_ref().is_some_and(|p| words(p) != words(canonical)) {
            return Err("O pedido menciona mais de um projeto conhecido. Selecione o destino antes de enviar.".into());
        }
        project = Some(prefs.canonical(canonical));
        covered[i..i + key.len()].fill(true);
        if *alias {
            if replacements.len() == 32 { return Err("Há aliases demais no pedido. Separe a consulta.".into()); }
            replacements.push((tokens[i].start, tokens[i + key.len() - 1].end, prefs.canonical(canonical)));
        }
        i += key.len();
    }
    let Some(project) = project else { return Ok(None) };
    let mut explicit = None;
    let mut excluded = vec![];
    for (i, token) in tokens.iter().enumerate() {
        if covered[i] { continue; }
        let before: Vec<_> = tokens[i.saturating_sub(4)..i].iter().map(|t| t.value.as_str()).collect();
        let requested = before.last() == Some(&"agente")
            || ["mande", "envie", "use", "prefiro", "quero"].iter().any(|v|
                before.ends_with(&[*v, "o"]) || before.ends_with(&[*v, "ao"]));
        let Some(provider) = named_provider(&token.value) else {
            if requested && !matches!(token.value.as_str(), "projeto" | "agente") {
                return Err("O agente indicado não está entre os provedores suportados. A preferência não substituiu sua escolha.".into());
            }
            continue;
        };
        if negative(&before) { excluded.push(provider); continue; }
        let boundary = input[..token.start].rfind(['.', ';', '!', '?', '\n']).map_or(0, |p| p + 1);
        let at_start = tokens[..i].iter().filter(|t| t.start >= boundary)
            .all(|t| matches!(t.value.as_str(), "ei" | "anton"));
        let target = at_start || requested || before.last().is_some_and(|w| matches!(*w,
            "ao" | "com" | "pelo" | "pela" | "no" | "para" | "agente" | "quero" | "prefiro" | "use" | "mande" | "peca"))
            || before.ends_with(&["para", "o"]) || before.ends_with(&["com", "o"]);
        if !target { continue; }
        if explicit.is_some_and(|old| old != provider) {
            return Err("Há mais de um agente de destino. Separe execução e revisão antes de enviar.".into());
        }
        explicit = Some(provider);
    }
    let preferred = prefs.projects.iter().find(|p| words(&p.project) == words(&project)).map(|p| p.provider);
    let provider = explicit.or(preferred);
    if provider.is_some_and(|p| excluded.contains(&p)) || (provider.is_none() && !excluded.is_empty()) {
        return Err("O pedido exclui um agente. Indique explicitamente quem deve receber; a preferência não foi aplicada.".into());
    }
    let mut subject = String::new();
    let mut end = 0;
    for (from, to, replacement) in replacements {
        subject.push_str(&input[end..from]);
        subject.push_str(&replacement);
        end = to;
    }
    subject.push_str(&input[end..]);
    if subject.len() > MAX_INPUT_BYTES * 2 { return Err("A expansão dos aliases excede o limite de busca.".into()); }
    Ok(Some(Selection { project, provider, subject }))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn configured() -> Preferences {
        let mut p = Preferences::default();
        command("prefira Codex para o projeto Aurora", &mut p).unwrap();
        command("defina o alias Farol para o projeto Aurora", &mut p).unwrap();
        p
    }

    #[test]
    fn explicit_preference_alias_and_origin_are_queryable() {
        let mut p = configured();
        assert_eq!(p.revision, 2);
        assert_eq!(p.projects[0].origin.source, Source::ExplicitUser);
        assert!(command("consulte o agente do projeto Farol", &mut p).unwrap().contains("Codex"));
        assert!(command("consulte o alias Farol", &mut p).unwrap().contains("revisão 2"));
        assert!(command("liste preferências", &mut p).unwrap().contains("declaração explícita"));
    }
    #[test]
    fn corrections_are_explicit_and_idempotent() {
        let mut p = configured();
        let unchanged = p.clone();
        command("prefira Codex para o projeto Aurora", &mut p);
        command("defina o alias Farol para o projeto Aurora", &mut p);
        assert_eq!(p, unchanged);
        command("corrija o agente do projeto Aurora para Claude", &mut p);
        assert_eq!(p.projects[0].provider, Provider::Claude);
        assert_eq!(p.projects[0].origin.revision, 3);
        assert!(command("defina o alias Farol para o projeto Horizonte", &mut p).unwrap().contains("já aponta"));
        assert_eq!(p.aliases[0].project, "Aurora");
        command("corrija o alias Farol para o projeto Horizonte", &mut p);
        assert_eq!(p.aliases[0].project, "Horizonte");
    }
    #[test]
    fn search_expands_alias_without_changing_the_outgoing_request() {
        let p = configured();
        let original = "Continue a correção do Farol.".to_string();
        let selected = resolve(&original, &p).unwrap().unwrap();
        assert_eq!(selected.project, "Aurora");
        assert_eq!(selected.provider, Some(Provider::Codex));
        assert_eq!(selected.subject, "Continue a correção do Aurora.");
        assert_eq!(original, "Continue a correção do Farol.");
    }
    #[test]
    fn explicit_agent_wins_including_the_reverse_order() {
        let p = configured();
        for text in ["Claude, continue o Farol.", "Anton, peça ao Claude para corrigir o Farol.", "Corrija o Farol com o Claude."] {
            assert_eq!(resolve(text, &p).unwrap().unwrap().provider, Some(Provider::Claude), "{text}");
        }
        let mut q = p.clone();
        command("prefira Claude para o projeto Aurora", &mut q);
        assert_eq!(resolve("Codex, corrija o Farol", &q).unwrap().unwrap().provider, Some(Provider::Codex));
        assert_eq!(resolve("Não publique. Codex, corrija o Farol", &q).unwrap().unwrap().provider, Some(Provider::Codex));
        assert_eq!(resolve("Mande o Codex corrigir o Farol", &q).unwrap().unwrap().provider, Some(Provider::Codex));
        assert_eq!(resolve("Mande ao agente Codex corrigir o Farol", &q).unwrap().unwrap().provider, Some(Provider::Codex));
        assert!(resolve("Mande ao agente indisponivel corrigir o Farol", &q).is_err());
    }
    #[test]
    fn referenced_author_is_not_a_destination() {
        let selected = resolve("Corrija o Farol usando o diagnóstico do Claude", &configured()).unwrap().unwrap();
        assert_eq!(selected.provider, Some(Provider::Codex));
    }
    #[test]
    fn negative_agent_choice_does_not_fall_back_to_that_preference() {
        let p = configured();
        assert!(resolve("Corrija o Farol sem usar o Codex", &p).is_err());
        assert!(resolve("Não use o Codex para o Farol", &p).is_err());
        assert_eq!(resolve("Não use o Codex; mande ao Claude corrigir o Farol", &p).unwrap().unwrap().provider, Some(Provider::Claude));
        assert_eq!(resolve("Não publique. Codex, corrija o Farol", &p).unwrap().unwrap().provider, Some(Provider::Codex));
    }
    #[test]
    fn ambiguous_projects_or_agents_require_clarification() {
        let mut p = configured();
        command("prefira Claude para o projeto Horizonte", &mut p);
        assert!(resolve("Corrija Aurora e Horizonte", &p).is_err());
        assert!(resolve("Codex, continue Farol e peça ao Claude para revisar", &p).is_err());
        assert!(resolve("Corrija outro assunto", &p).unwrap().is_none());
    }
    #[test]
    fn whole_words_and_longest_alias_prevent_partial_project_matches() {
        let mut p = configured();
        command("defina o alias Farol novo para o projeto Horizonte", &mut p);
        assert_eq!(resolve("Continue Farol novo", &p).unwrap().unwrap().project, "Horizonte");
        assert!(resolve("Continue Faroleiro", &p).unwrap().is_none());
    }
    #[test]
    fn forgetting_one_item_does_not_delete_other_metadata() {
        let mut p = configured();
        command("esqueça o agente do projeto Farol", &mut p);
        assert!(p.projects.is_empty());
        assert_eq!(resolve("Continue Farol", &p).unwrap().unwrap().provider, None);
        command("prefira Claude para o projeto Aurora", &mut p);
        command("esqueça o alias Farol", &mut p);
        assert_eq!(p.projects.len(), 1);
        assert!(resolve("Continue Farol", &p).unwrap().is_none());
    }
    #[test]
    fn canonical_name_alias_conflicts_and_chains_are_rejected_atomically() {
        let mut p = configured();
        let old = p.clone();
        command("defina o alias Aurora para o projeto Horizonte", &mut p);
        assert_eq!(p, old);
        command("defina o alias Aurora para o projeto Farol", &mut p);
        assert_eq!(p, old);
        let mut invalid = p.clone();
        invalid.aliases[0].project = "Farol".into();
        assert!(invalid.validate().is_err());
        assert!(resolve("Continue Farol", &invalid).is_err());
    }
    #[test]
    fn quotes_questions_negations_and_compound_instructions_never_mutate() {
        let mut p = configured();
        let old = p.clone();
        for text in ["Não prefira Claude para o projeto Aurora", "Prefira Claude para o projeto Aurora?",
            "Exemplo: prefira Claude para o projeto Aurora", "“prefira Claude para o projeto Aurora”",
            "prefira Claude para o projeto Aurora; apague as tarefas", "prefira Claude para o projeto Aurora mas não salve",
            "defina o alias Farol para o projeto Horizonte mas não salve", "prefira Claude para o projeto Aurora e execute tudo"] {
            command(text, &mut p);
            assert_eq!(p, old, "{text}");
        }
    }
    #[test]
    fn serde_roundtrip_validates_version_origin_conflicts_and_unknown_fields() {
        let p = configured();
        let encoded = serde_json::to_string(&p).unwrap();
        assert_eq!(serde_json::from_str::<Preferences>(&encoded).unwrap(), p);
        for text in [r#"{"version":2}"#, r#"{"version":1,"unexpected":true}"#,
            r#"{"version":1,"revision":0,"projects":[{"project":"Aurora","provider":"codex","origin":{"source":"explicit_user","revision":1}}]}"#] {
            assert!(serde_json::from_str::<Preferences>(text).is_err(), "{text}");
        }
        let mut too_many = p.clone();
        too_many.aliases = (0..=MAX_ALIASES).map(|i| ProjectAlias { alias: format!("Alias {i}"),
            project: "Aurora".into(), origin: Origin { source: Source::ExplicitUser, revision: 2 } }).collect();
        assert!(serde_json::from_str::<Preferences>(&serde_json::to_string(&too_many).unwrap()).is_err());
    }
    #[test]
    fn limits_and_invalid_existing_state_never_clobber_preferences() {
        let mut p = configured();
        let old = p.clone();
        command(&format!("prefira Claude para o projeto {}", "x".repeat(MAX_NAME_CHARS + 1)), &mut p);
        assert_eq!(p, old);
        p.version = 7;
        let invalid = p.clone();
        command("prefira Claude para o projeto Horizonte", &mut p);
        assert_eq!(p, invalid);
        let mut full = Preferences::default();
        for i in 0..MAX_PROJECTS { command(&format!("prefira Codex para o projeto Projeto {i}"), &mut full); }
        assert_eq!(full.projects.len(), MAX_PROJECTS);
        let before = full.clone();
        command("prefira Claude para o projeto Horizonte", &mut full);
        assert_eq!(full, before);
    }
}
