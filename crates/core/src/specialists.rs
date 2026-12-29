//! Bounded public metadata from the two explicitly selected specialist manifests.
//!
//! No file access, YAML evaluation, code loading, runtime binding, policy import or dispatch.
//! Registry `active` means declared active, not a running agent or an execution permission.
use crate::assistant::{self, words};
use crate::sessions::clean_text;
use serde::Deserialize;

const MAX_AGENTS_BYTES: usize = 64 * 1024;
const MAX_SKILLS_BYTES: usize = 512 * 1024;
const MAX_AGENTS: usize = 128;
const MAX_SKILLS: usize = 256;
const MAX_DESCRIPTION: usize = 1200;
const MAX_ROWS: usize = 12;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Specialist {
    pub id: String,
    pub name: String,
    pub description: String,
    pub intents: Vec<String>,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Skill {
    pub name: String,
    pub group: String,
    pub description: String,
    pub version: String,
}
#[derive(Default, Clone, Debug)]
pub struct Catalog {
    pub specialists: Vec<Specialist>,
    pub skills: Vec<Skill>,
}
fn plain(value: &str, limit: usize) -> bool {
    !value.is_empty() && value.trim() == value && value.chars().count() <= limit
        && clean_text(value, limit) == value
}
fn token(value: &str) -> bool {
    !value.is_empty() && value.len() <= 80
        && value.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
}
fn text(value: String, limit: usize, label: &str) -> Result<String, String> {
    if plain(&value, limit) { Ok(value) } else { Err(format!("Metadado inválido ou acima do limite em {label}.")) }
}

#[derive(Default)]
struct Agent {
    id: Option<String>,
    name: Option<String>,
    role: Option<String>,
    status: Option<String>,
    description: Option<String>,
    intents: Option<Vec<String>>,
}
fn scalar(raw: &str) -> Result<String, String> {
    let raw = raw.trim();
    if raw.len() > MAX_DESCRIPTION * 4 { return Err("Valor YAML acima do limite de metadados.".into()); }
    if raw.starts_with('"') {
        return serde_json::from_str::<String>(raw).map_err(|_| "String YAML fora do subconjunto suportado.".into());
    }
    if raw.starts_with('\'') {
        let body = raw.strip_prefix('\'').and_then(|s| s.strip_suffix('\''))
            .ok_or("String YAML com aspas incompletas.")?;
        let mut chars = body.chars().peekable();
        let mut out = String::new();
        while let Some(ch) = chars.next() {
            if ch == '\'' && chars.next_if_eq(&'\'').is_none() { return Err("Escape YAML não suportado.".into()); }
            out.push(ch);
        }
        return Ok(out);
    }
    if raw.starts_with(['[', ']', '{', '}', '&', '*', '!', '|', '>', '`']) {
        return Err("O catálogo aceita somente escalares e listas inline de metadados YAML.".into());
    }
    let end = raw.char_indices().find_map(|(i, ch)| (ch == '#' && (i == 0 || raw[..i].ends_with(char::is_whitespace))).then_some(i))
        .unwrap_or(raw.len());
    Ok(raw[..end].trim_end().to_owned())
}
fn intents(raw: &str) -> Result<Vec<String>, String> {
    let raw = raw.trim();
    let body = raw.strip_prefix('[').and_then(|s| s.strip_suffix(']'))
        .ok_or("routing_intents precisa ser uma lista YAML inline, sem referências.")?;
    if body.trim().is_empty() { return Ok(vec![]); }
    let mut out = vec![];
    for value in body.split(',') {
        if out.len() == 32 { return Err("Há mais de 32 intenções em um especialista.".into()); }
        let value = scalar(value)?;
        if !token(&value) || out.iter().any(|s: &String| s.eq_ignore_ascii_case(&value)) {
            return Err("Intenção de roteamento inválida ou duplicada.".into());
        }
        out.push(value);
    }
    Ok(out)
}
impl Agent {
    fn field(&mut self, raw: &str) -> Result<(), String> {
        let (key, value) = raw.split_once(':').ok_or("Campo YAML de agente sem separador.")?;
        let key = key.trim();
        if key == "routing_intents" {
            if self.intents.is_some() { return Err("routing_intents duplicado no mesmo agente.".into()); }
            self.intents = Some(intents(value)?);
            return Ok(());
        }
        let slot = match key {
            "id" => &mut self.id,
            "name" => &mut self.name,
            "role" => &mut self.role,
            "status" => &mut self.status,
            "description" => &mut self.description,
            // Paths, policies, context, executable gates and any unknown fields are discarded.
            _ => return Ok(()),
        };
        if slot.is_some() { return Err("Campo de metadados duplicado no mesmo agente.".into()); }
        *slot = Some(scalar(value)?);
        Ok(())
    }
    fn finish(self, ids: &mut Vec<String>, rows: &mut Vec<Specialist>) -> Result<(), String> {
        let id = self.id.ok_or("Agente sem id explícito.")?;
        if !token(&id) || ids.iter().any(|old| old.eq_ignore_ascii_case(&id)) {
            return Err("ID de agente inválido ou duplicado.".into());
        }
        ids.push(id.clone());
        let status = self.status.ok_or("Agente sem status explícito; atividade não foi presumida.")?;
        if !token(&status) { return Err("Status de agente inválido.".into()); }
        let role = self.role.ok_or("Agente sem role explícito.")?;
        if !token(&role) { return Err("Role de agente inválido.".into()); }
        if status != "active" || role != "specialist" { return Ok(()); }
        let name = text(self.name.ok_or("Especialista ativo sem nome.")?, 160, "agents.yaml/name")?;
        let description = match self.description {
            None => String::new(),
            Some(description) => text(description, MAX_DESCRIPTION, "agents.yaml/description")?,
        };
        let intents = self.intents.ok_or("Especialista ativo sem routing_intents explícito.")?;
        if intents.is_empty() { return Err("Especialista ativo sem áreas declaradas.".into()); }
        rows.push(Specialist { id, name, description, intents });
        Ok(())
    }
}
fn agents(input: &str) -> Result<Vec<Specialist>, String> {
    if input.len() > MAX_AGENTS_BYTES || input.contains('\t') || input.chars().any(|c| c.is_control() && !matches!(c, '\r' | '\n')) {
        return Err("agents.yaml acima do limite ou fora do subconjunto de texto suportado.".into());
    }
    let mut version = None;
    let mut section = false;
    let mut had_section = false;
    let mut current: Option<Agent> = None;
    let mut ids = vec![];
    let mut rows = vec![];
    for (index, line) in input.lines().enumerate() {
        if index >= 4096 || line.len() > MAX_DESCRIPTION * 4 { return Err("agents.yaml excede os limites de linhas de metadados.".into()); }
        let line = line.trim_end();
        let content = line.trim_start_matches(' ');
        if content.is_empty() || content.starts_with('#') { continue; }
        let indent = line.len() - content.len();
        if indent == 0 {
            if let Some(entry) = current.take() { entry.finish(&mut ids, &mut rows)?; }
            section = false;
            let (key, value) = content.split_once(':').ok_or("Cabeçalho YAML fora do subconjunto suportado.")?;
            match key {
                "schema_version" => {
                    if version.is_some() { return Err("schema_version duplicado em agents.yaml.".into()); }
                    version = Some(value.trim());
                }
                "agents" => {
                    if had_section || !value.trim().is_empty() { return Err("Seção agents duplicada ou fora do formato suportado.".into()); }
                    had_section = true;
                    section = true;
                }
                _ => {}
            }
            continue;
        }
        if !section { continue; }
        if indent == 2 {
            let first = content.strip_prefix("- id:").ok_or("Cada registro YAML precisa começar com ‘- id:’." )?;
            if let Some(entry) = current.take() { entry.finish(&mut ids, &mut rows)?; }
            if ids.len() == MAX_AGENTS { return Err("Há mais de 128 registros de agentes.".into()); }
            let mut entry = Agent::default();
            entry.field(&format!("id:{first}"))?;
            current = Some(entry);
        } else if indent == 4 {
            current.as_mut().ok_or("Campo YAML fora de um registro de agente.")?.field(content)?;
        } else {
            return Err("Indentação YAML não suportada no catálogo de agentes.".into());
        }
    }
    if let Some(entry) = current { entry.finish(&mut ids, &mut rows)?; }
    if version != Some("1") || !had_section { return Err("agents.yaml exige schema_version: 1 e uma seção agents explícita.".into()); }
    rows.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()).then(a.id.cmp(&b.id)));
    Ok(rows)
}

#[derive(Deserialize)]
struct Manifest {
    schema_version: String,
    #[serde(deserialize_with = "skill_rows")]
    skills: Vec<SkillWire>,
}
#[derive(Deserialize)]
struct SkillWire {
    name: String,
    group: String,
    description: String,
    version: String,
}
fn skill_rows<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Vec<SkillWire>, D::Error> {
    struct Rows;
    impl<'de> serde::de::Visitor<'de> for Rows {
        type Value = Vec<SkillWire>;
        fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { write!(f, "até {MAX_SKILLS} habilidades declaradas") }
        fn visit_seq<A: serde::de::SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
            if seq.size_hint().is_some_and(|n| n > MAX_SKILLS) { return Err(serde::de::Error::custom("Limite de habilidades excedido.")); }
            let mut rows = vec![];
            while let Some(row) = seq.next_element()? {
                if rows.len() == MAX_SKILLS { return Err(serde::de::Error::custom("Limite de habilidades excedido.")); }
                rows.push(row);
            }
            Ok(rows)
        }
    }
    d.deserialize_seq(Rows)
}
fn skills(input: &str) -> Result<Vec<Skill>, String> {
    if input.len() > MAX_SKILLS_BYTES { return Err("skills.manifest.json excede 512 KiB.".into()); }
    let manifest: Manifest = serde_json::from_str(input).map_err(|_| "skills.manifest.json fora do contrato limitado de metadados.".to_string())?;
    if manifest.schema_version != "1.0.0" { return Err("skills.manifest.json exige schema_version 1.0.0.".into()); }
    let mut rows: Vec<Skill> = vec![];
    for skill in manifest.skills {
        if !token(&skill.name) || !token(&skill.group) || rows.iter().any(|old| old.name.eq_ignore_ascii_case(&skill.name)) {
            return Err("Nome/grupo de habilidade inválido ou nome duplicado.".into());
        }
        let description = text(skill.description, MAX_DESCRIPTION, "skills.manifest.json/description")?;
        if !plain(&skill.version, 48) || !skill.version.bytes().all(|b| b.is_ascii_alphanumeric() || b".+-".contains(&b)) {
            return Err("Versão de habilidade inválida.".into());
        }
        rows.push(Skill { name: skill.name, group: skill.group, description, version: skill.version });
    }
    rows.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    Ok(rows)
}

/// Parse only the supplied public manifest texts. Unknown executable/runtime fields are skipped,
/// not retained. No paths in either document are followed.
pub fn parse(agent_manifest: &str, skill_manifest: &str) -> Result<Catalog, String> {
    Ok(Catalog { specialists: agents(agent_manifest)?, skills: skills(skill_manifest)? })
}

enum Query { Specialists(Option<String>), Skills(Option<String>) }
fn query(input: &str) -> Option<Query> {
    if input.len() > 512 || input.contains(['\n', '\r', ';']) || input.chars().any(char::is_control) || assistant::quoted(input) { return None; }
    let raw = assistant::request(input).trim().trim_end_matches(['?', '.', '!']).trim();
    if raw.contains(['?', '!']) || raw.contains(". ") { return None; }
    let text = words(raw);
    match text.as_str() {
        "liste especialistas" | "listar especialistas" | "quais especialistas" | "consulte especialistas" => return Some(Query::Specialists(None)),
        "liste habilidades" | "listar habilidades" | "quais habilidades" | "consulte habilidades" => return Some(Query::Skills(None)),
        _ => {}
    }
    let (topic, skill) = if let Some(topic) = ["qual especialista para ", "quais especialistas para "].iter().find_map(|prefix| text.strip_prefix(*prefix)) {
        (topic, false)
    } else if let Some(topic) = ["habilidades para ", "quais habilidades para "].iter().find_map(|prefix| text.strip_prefix(*prefix)) {
        (topic, true)
    } else { return None; };
    if topic.is_empty() || topic.split_whitespace().count() > 12 || topic.split_whitespace().any(|word| matches!(word,
        "nao" | "nunca" | "execute" | "executa" | "configure" | "configura" | "reinicie" | "reinicia" |
        "apague" | "apaga" | "publique" | "publica" | "instale" | "instala" | "conecte" | "conecta" |
        "envie" | "envia" | "rode" | "roda" | "crie" | "cria" | "altere" | "altera" | "corrija" |
        "corrige" | "ative" | "ativa" | "desative" | "cancele" | "pause" | "retome" | "continue" |
        "abra" | "abre" | "feche" | "fecha" | "minimize" | "restaure" | "mova" | "copie" | "renomeie" |
        "acesse" | "entregue" | "mostre" | "liste" | "analise" | "verifique" | "teste" | "faca" |
        "depois" | "entao" | "apos" | "enquanto" | "quando")) { return None; }
    Some(if skill { Query::Skills(Some(topic.into())) } else { Query::Specialists(Some(topic.into())) })
}
/// Recognize a query before loading manifests. Pass the original text so quotes and statement
/// boundaries remain available; recognition needs no configured catalog or file access.
pub fn is_query(input: &str) -> bool { query(input).is_some() }
fn aliases(word: &str) -> Vec<&str> {
    let terms: &[&str] = match word {
        "rede" | "redes" | "network" | "networking" | "conectividade" => &["rede", "redes", "network", "networking", "connectivity"],
        "mikrotik" | "winbox" | "routeros" => &["mikrotik", "network", "networking"],
        "servidor" | "servidores" | "server" | "servers" => &["server", "servers", "host", "ssh"],
        "seguranca" | "security" | "appsec" => &["security", "secure", "appsec", "seguranca"],
        "privacidade" | "privacy" => &["privacy", "privacidade"],
        "infra" | "infraestrutura" | "infrastructure" => &["infraestrutura", "infrastructure", "docker", "server", "network"],
        "docker" | "containers" | "container" | "conteiners" => &["docker", "container", "containers", "compose"],
        "codigo" | "codigos" | "programacao" | "desenvolvimento" => &["code", "coding", "development", "software", "codigos"],
        "revisao" | "revisar" | "review" => &["review", "qa", "verification", "revisao"],
        "banco" | "bancos" | "dados" | "database" | "migracao" => &["database", "databases", "migration", "sql"],
        "design" | "interface" | "interfaces" | "designer" => &["design", "designer", "ui", "ux", "interface"],
        "acessibilidade" | "accessibility" => &["accessibility", "accessible", "acessibilidade"],
        "agente" | "agentes" | "orquestracao" => &["agent", "agents", "orchestration", "orchestrator"],
        "financeiro" | "financas" | "finance" => &["finance", "financial", "budgeting", "financeiro"],
        "custos" | "custo" | "cost" => &["cost", "costs", "budgeting"],
        "administracao" | "administrativo" => &["administracao", "administrative", "admin"],
        "licitacoes" | "editais" | "compras" => &["procurement", "supplier", "tender", "bidding"],
        "vendas" | "comercial" | "sales" => &["sales", "revenue", "crm"],
        "marketing" | "campanhas" | "campanha" => &["marketing", "campaign", "campaigns"],
        _ => return vec![word],
    };
    terms.to_vec()
}
fn score(topic: &str, main: &str, description: &str) -> usize {
    let main = words(main);
    let description = words(description);
    topic.split_whitespace().filter(|w| !matches!(*w,
        "a" | "o" | "as" | "os" | "de" | "do" | "da" | "dos" | "das" | "e" | "para" | "em" | "com" |
        "um" | "uma" | "sobre" | "configurar" | "resolver" | "gerenciar" | "fazer" | "usar"))
        .map(|word| {
            let family = aliases(word);
            if main.split_whitespace().any(|w| family.contains(&w)) { 3 }
            else if description.split_whitespace().any(|w| family.contains(&w)) { 1 }
            else { 0 }
        }).sum()
}
fn short(value: &str) -> String {
    let mut text: String = value.chars().take(240).collect();
    if value.chars().count() > 240 { text.push('…'); }
    text
}
impl Catalog {
    /// Answers only finite explicit capability queries. These answers never select a runtime,
    /// consume an execution request or imply that a specialist/session is currently working.
    pub fn answer(&self, input: &str) -> Option<Vec<String>> {
        let query = query(input)?;
        let (topic, mut matches, kind, source) = match query {
            Query::Specialists(topic) => {
                let matches: Vec<_> = self.specialists.iter().filter_map(|s| {
                    let rank = topic.as_ref().map_or(1, |q| score(q, &format!("{} {} {}", s.id, s.name, s.intents.join(" ")), &s.description));
                    (rank > 0).then(|| (rank, s.name.clone(), format!("{} · {} · áreas: {}. Fonte: agents.yaml.", s.name, s.id, s.intents.join(", "))))
                }).collect();
                (topic, matches, "especialista(s) ativo(s) declarados", "agents.yaml")
            }
            Query::Skills(topic) => {
                let matches: Vec<_> = self.skills.iter().filter_map(|s| {
                    let rank = topic.as_ref().map_or(1, |q| score(q, &format!("{} {}", s.name, s.group), &s.description));
                    (rank > 0).then(|| (rank, s.name.clone(), format!("{} · grupo {} · v{}. {} Fonte: skills.manifest.json.", s.name, s.group, s.version, short(&s.description))))
                }).collect();
                (topic, matches, "habilidade(s) declaradas", "skills.manifest.json")
            }
        };
        matches.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
        let scope = topic.as_ref().map_or(String::new(), |topic| format!(" para “{topic}”"));
        let mut out = vec![format!("{} {kind}{scope} no catálogo {source}.", matches.len())];
        out.extend(matches.iter().take(MAX_ROWS).map(|(_, _, line)| line.clone()));
        if matches.len() > MAX_ROWS { out.push(format!("Mostrando {MAX_ROWS} de {}. Consulte uma área para reduzir a lista.", matches.len())); }
        if matches.is_empty() { out.push("Não encontrei correspondência nos metadados fornecidos; isso não comprova ausência de capacidade fora desses manifests.".into()); }
        out.push("Consulta de catálogo; não confirma sessão em execução nem aciona especialistas ou ferramentas.".into());
        Some(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    // Fictional metadata only. No corporate names, paths, descriptions or registry copies.
    const AGENTS: &str = "schema_version: 1\nagents:\n  - id: test-net\n    name: Network Example\n    role: specialist\n    status: active\n    routing_intents: [network, dns]\n  - id: test-old\n    name: Old Example\n    role: specialist\n    status: deprecated\n  - id: test-future\n    name: Future Example\n    role: specialist\n    status: candidate\n  - id: test-coordinator\n    name: Example Coordinator\n    role: master\n    status: active\n";
    const SKILLS: &str = r#"{"schema_version":"1.0.0","skills":[{"name":"example-network","group":"infra","description":"Explain network configuration and DNS.","version":"1.0.0","runtime_binding":{"ignored":"never execute"}},{"name":"example-design","group":"design","description":"Describe accessible user interfaces.","version":"1.0.0"}]}"#;

    #[test]
    fn only_declared_active_specialists_are_retained() {
        let catalog = parse(AGENTS, SKILLS).unwrap();
        assert_eq!(catalog.specialists.len(), 1);
        assert_eq!(catalog.specialists[0].id, "test-net");
        assert_eq!(catalog.skills.len(), 2);
        let listed = catalog.answer("liste especialistas").unwrap().join("\n");
        assert!(!listed.contains("Old Example") && !listed.contains("Future Example") && !listed.contains("Example Coordinator"));
        assert!(listed.contains("declarados") && listed.contains("agents.yaml"));
    }
    #[test]
    fn portuguese_queries_match_public_english_metadata() {
        let catalog = parse(AGENTS, SKILLS).unwrap();
        let answer = catalog.answer("Anton, qual especialista para redes?").unwrap().join("\n");
        assert!(answer.contains("Network Example"));
        let answer = catalog.answer("habilidades para redes").unwrap().join("\n");
        assert!(answer.contains("example-network") && !answer.contains("example-design ·"));
        assert!(catalog.answer("habilidades para acessibilidade").unwrap().join("\n").contains("example-design"));
    }
    #[test]
    fn concrete_compound_quoted_or_negative_requests_are_not_consumed() {
        let catalog = parse(AGENTS, SKILLS).unwrap();
        for input in ["configure a rede", "chame o especialista de redes", "execute habilidades para redes",
            "liste especialistas e configure a rede", "qual especialista para redes e reinicie o servidor",
            "habilidades para redes; execute agora", "habilidades para redes. Configure o sistema",
            "habilidades para redes e me entregue status", "qual especialista para redes e abra o painel",
            "não liste especialistas", "Exemplo: liste especialistas", "“liste especialistas”", "se eu disser liste especialistas"] {
            assert!(catalog.answer(input).is_none(), "{input}");
        }
    }
    #[test]
    fn unsupported_schema_versions_and_duplicate_public_ids_fail_closed() {
        assert!(parse(&AGENTS.replace("schema_version: 1", "schema_version: 2"), SKILLS).is_err());
        assert!(parse(AGENTS, &SKILLS.replace("\"schema_version\":\"1.0.0\"", "\"schema_version\":\"2.0.0\"")).is_err());
        assert!(parse(&format!("{AGENTS}  - id: test-net\n    role: specialist\n    status: active\n"), SKILLS).is_err());
        assert!(parse(AGENTS, &SKILLS.replace("example-design", "example-network")).is_err());
    }
    #[test]
    fn yaml_tags_references_block_scalars_and_duplicate_status_are_not_evaluated() {
        for field in ["    name: !include file\n", "    name: &alias Example\n", "    name: *alias\n", "    description: |\n      run something\n"] {
            let raw = format!("schema_version: 1\nagents:\n  - id: sample\n    role: specialist\n    status: active\n    routing_intents: [network]\n{field}");
            assert!(parse(&raw, SKILLS).is_err());
        }
        let duplicate = AGENTS.replace("    status: active", "    status: active\n    status: candidate");
        assert!(parse(&duplicate, SKILLS).is_err());
        assert!(parse(&AGENTS.replace("    routing_intents: [network, dns]", "    routing_intents: &tag [network]"), SKILLS).is_err());
    }
    #[test]
    fn unknown_paths_policies_and_runtime_bindings_are_not_retained() {
        let raw = AGENTS.replace("    name: Network Example", "    name: Network Example\n    target_path: ignored/never-follow.md\n    capability_gate: ignored/never-run.ps1\n    required_policies: [IGNORED]");
        let catalog = parse(&raw, SKILLS).unwrap();
        let snapshot = format!("{catalog:?}");
        assert!(!snapshot.contains("never-follow") && !snapshot.contains("never-run") && !snapshot.contains("never execute"));
    }
    #[test]
    fn missing_explicit_status_or_active_metadata_is_not_inferred() {
        assert!(parse(&AGENTS.replacen("    status: active\n", "", 1), SKILLS).is_err());
        assert!(parse(&AGENTS.replacen("    routing_intents: [network, dns]\n", "", 1), SKILLS).is_err());
        assert!(parse(&AGENTS.replacen("    name: Network Example\n", "", 1), SKILLS).is_err());
    }
    #[test]
    fn bounded_inputs_lists_and_display_rows_do_not_claim_complete_execution() {
        assert!(parse(&"x".repeat(MAX_AGENTS_BYTES + 1), SKILLS).is_err());
        assert!(parse(AGENTS, &"x".repeat(MAX_SKILLS_BYTES + 1)).is_err());
        let row = serde_json::json!({"name":"example","group":"test","description":"Example metadata.","version":"1.0.0"});
        let manifest = serde_json::json!({"schema_version":"1.0.0","skills":vec![row; MAX_SKILLS + 1]});
        assert!(parse(AGENTS, &manifest.to_string()).is_err());
        let mut catalog = Catalog::default();
        for i in 0..20 { catalog.specialists.push(Specialist { id: format!("example-{i}"), name: format!("Example {i}"), description: String::new(), intents: vec!["test".into()] }); }
        let answer = catalog.answer("liste especialistas").unwrap().join("\n");
        assert!(answer.contains("Mostrando 12 de 20") && answer.contains("não confirma sessão"));
    }
    #[test]
    fn no_match_is_scoped_to_the_supplied_catalog() {
        let catalog = parse(AGENTS, SKILLS).unwrap();
        let answer = catalog.answer("qual especialista para astronomia").unwrap().join("\n");
        assert!(answer.contains("0 especialista") && answer.contains("não comprova ausência"));
    }
    #[test]
    fn query_recognition_does_not_need_a_loaded_catalog() {
        for input in ["liste especialistas", "qual especialista para redes", "habilidades para docker"] {
            assert!(is_query(input));
            assert!(Catalog::default().answer(input).is_some());
        }
        assert!(!is_query("“liste especialistas”"));
        assert!(!is_query("habilidades para redes; configure a interface"));
    }
    #[test]
    fn quoted_yaml_text_and_inline_intents_use_only_the_limited_scalar_grammar() {
        assert_eq!(scalar("'Example''s label'").unwrap(), "Example's label");
        assert_eq!(scalar("\"Example label\"").unwrap(), "Example label");
        assert_eq!(scalar("Example # comment").unwrap(), "Example");
        assert_eq!(intents("[network, 'dns']").unwrap(), vec!["network", "dns"]);
        assert!(intents("[network, network]").is_err());
    }
}
