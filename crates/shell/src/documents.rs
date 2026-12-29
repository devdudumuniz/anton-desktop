//! Local file inquiries have no path to an agent transport. Content requires a fresh
//! choice in the native file picker. Name searches reuse the existing Windows index.
use crate::app::App;
use crate::jobs::Msg;
use crate::state::What;
use crate::views::topic;
use smooth_core::assistant::{self, Reply};
use smooth_platform::{files, local_text, util};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Source { Text, Vesta, Index }

fn request(input: &str) -> Option<(Source, String)> {
    if assistant::quoted(input) { return None; }
    let folded = assistant::words(input);
    match folded.as_str() {
        "resumir arquivo" | "resuma um arquivo" | "resumir documento" | "resuma um documento"
            | "resuma o documento" | "resuma o arquivo" => Some((Source::Text, String::new())),
        "consultar vesta" | "consulte o vesta" | "abrir exportacao do vesta" | "consultar contexto do vesta" =>
            Some((Source::Vesta, String::new())),
        _ => {
            let raw = input.trim().trim_end_matches(['.', '?', '!']).to_lowercase();
            ["localizar arquivo ", "encontre o arquivo ", "procure o arquivo ", "busque o arquivo "]
                .iter().find_map(|p| raw.strip_prefix(*p)).map(|name| (Source::Index, name.trim().to_owned()))
        }
    }
}

fn valid_name(name: &str) -> bool {
    (2..=100).contains(&name.chars().count()) && name.chars().filter(|c| c.is_alphanumeric()).count() >= 2
        && name.chars().all(|c| c.is_alphanumeric() || matches!(c, ' ' | '.' | '-' | '_'))
        && !name.contains("..") && !name.starts_with('.') && !name.contains(" e ")
}

impl App {
    fn start_file_request(&mut self, source: Source) -> u64 {
        self.st.dialog.dismiss();
        self.query_generation = self.query_generation.wrapping_add(1);
        self.st.dialog.file_query = Some((self.query_generation, source));
        self.dirty |= topic::ACTIVITY | topic::VIEW;
        self.query_generation
    }

    pub fn document_request(&mut self, input: &str, voice: bool) -> bool {
        let Some((source, name)) = request(input) else {
            let folded = assistant::words(input);
            if ["resuma o arquivo ", "resuma o documento ", "resumir arquivo ", "consultar vesta "]
                .iter().any(|prefix| folded.starts_with(*prefix)) {
                self.answer(Reply::new("Escolha um único arquivo pelo seletor do Windows. Use “Resuma um arquivo” ou “Consultar VESTA”, sem caminho ou outras ações."), false);
                return true;
            }
            return false;
        };
        if source != Source::Index {
            if input.contains('?') {
                self.answer(Reply::new("Use “Resuma um arquivo” ou “Consultar VESTA” e escolha o arquivo no Windows."), true);
            } else {
                self.choose_document(source);
            }
            return true;
        }
        if !self.st.cfg.search.files {
            self.answer(Reply::new("Ative a busca de arquivos nas configurações de pesquisa para consultar o índice do Windows."), true);
            return true;
        }
        if !valid_name(&name) {
            self.answer(Reply::new("Informe apenas um nome ou parte do nome do arquivo, sem caminho nem outra ação."), true);
            return true;
        }
        if voice && !self.st.cfg.ai.voice_send { return false; }
        let id = self.start_file_request(source);
        self.st.command_status = "Consultando nomes no índice do seu perfil do Windows…".into();
        let link = self.link.clone();
        util::thread("anton-file-names", move || {
            let reply = match files::search(&name, 10) {
                Ok(hits) => {
                    let mut details: Vec<_> = hits.into_iter().filter(|hit| !hit.folder)
                        .filter(|hit| !hit.path.chars().any(char::is_control)).map(|hit| hit.path).collect();
                    let summary = if details.is_empty() { "Nenhum arquivo nas primeiras correspondências do índice.".into() }
                        else { format!("{} arquivo(s) entre os primeiros resultados.", details.len()) };
                    details.push("Busca por nome no perfil do Windows. Nenhum conteúdo foi aberto. Use “Resuma um arquivo” para escolher um texto.".into());
                    Reply { summary, details }
                }
                Err(_) => Reply::new("O índice do Windows está indisponível. Você ainda pode escolher um arquivo pelo painel."),
            };
            link.send(Msg::FileReply(id, source, reply));
        });
        true
    }

    pub fn choose_document(&mut self, source: Source) {
        if !self.can_show_summary() || source == Source::Index { return; }
        let id = self.start_file_request(source);
        self.st.command_status = "Escolha um único arquivo local no Windows.".into();
        let link = self.link.clone();
        util::thread("anton-pick-file", move || {
            let path = crate::pick::local_file(source == Source::Vesta);
            link.send(Msg::FileChoice(id, source, path));
        });
    }

    pub fn document_chosen(&mut self, id: u64, source: Source, path: Option<String>) {
        if self.st.dialog.file_query != Some((id, source)) || !self.can_show_summary() { return; }
        let Some(path) = path else {
            self.st.dialog.file_query = None;
            self.st.command_status = "Seleção encerrada sem abrir o arquivo.".into();
            self.dirty |= topic::ACTIVITY;
            return;
        };
        self.st.command_status = "Lendo o arquivo escolhido localmente…".into();
        let link = self.link.clone();
        util::thread("anton-file-preview", move || {
            let result = match source {
                Source::Text => local_text::document(&path),
                Source::Vesta => local_text::vesta(&path),
                Source::Index => return,
            };
            let reply = match result {
                Ok(mut details) => {
                    let summary = if source == Source::Vesta { "Contexto declarado na exportação do VESTA." }
                        else { "Trechos selecionados do documento. Consulte as linhas na origem." };
                    let name = std::path::Path::new(&path).file_name().and_then(|n| n.to_str())
                        .filter(|s| !s.chars().any(|ch| ch.is_control() || matches!(ch, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')))
                        .unwrap_or("arquivo escolhido");
                    details.insert(0, format!("Origem local · {name}"));
                    details.push("Consulta local. Nenhuma instrução executada ou encaminhada.".into());
                    Reply { summary: summary.into(), details }
                }
                Err(reason) => Reply::new(reason),
            };
            link.send(Msg::FileReply(id, source, reply));
        });
    }

    pub fn document_result(&mut self, id: u64, source: Source, reply: Reply) {
        if self.st.dialog.file_query != Some((id, source)) { return; }
        self.st.dialog.file_query = None;
        if !self.can_show_summary() || source == Source::Index && !self.st.cfg.search.files { return; }
        if self.panel() != Some(&What::Home) && source != Source::Index {
            self.open(What::Home, None, None);
        }
        self.answer(reply, false);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn normalize_local_commands_but_never_run_examples_or_forced_paths() {
        assert_eq!(request("Resuma um arquivo"), Some((Source::Text, String::new())));
        assert_eq!(request("Consultar VESTA"), Some((Source::Vesta, String::new())));
        assert!(request("Não resuma um arquivo").is_none());
        assert!(request("“Consultar VESTA”").is_none());
        assert!(request(r"resuma o arquivo C:\secreto.txt").is_none());
        assert!(request("resuma o arquivo e envie ao Claude").is_none());
    }
    #[test]
    fn index_uses_a_file_name_and_never_a_query_expression() {
        assert!(valid_name("relatório-semanal.md"));
        for raw in [r"\\site\arquivo", "kind:docs", "../dados", "*.exe", "nome e envie", "..", ".env", "a\nb"] {
            assert!(!valid_name(raw));
        }
    }
}
