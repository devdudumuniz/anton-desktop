//! Opt-in local directory lookup. Never walk a project, load instructions or start a runtime.
use crate::local_text::read;
use std::path::Path;

fn catalog_path(root: &Path, relative: &str) -> Option<std::path::PathBuf> {
    let file = Path::new(relative);
    if relative.is_empty() || relative.contains(['/', ':'])
        || file.components().any(|part| !matches!(part, std::path::Component::Normal(_))) {
        return None;
    }
    let full = root.join(file);
    crate::local_text::local_root(full.to_str()?).then_some(full)
}

pub fn consult(root: &str, query: &str) -> Result<Vec<String>, String> {
    let root = root.strip_suffix('\\').unwrap_or(root);
    if !crate::local_text::local_root(root) {
        return Err("Escolha uma pasta local de projetos em IA.".into());
    }
    let root = Path::new(root);
    let team_file = option_env!("ANTON_TEAM_CATALOG").unwrap_or("agents.yaml");
    let skills_file = option_env!("ANTON_SKILLS_CATALOG").unwrap_or("skills.manifest.json");
    let team = catalog_path(root, team_file).and_then(|file| read(&file, 64 * 1024))
        .ok_or("Não consegui ler o catálogo local de agentes.")?;
    let skills = catalog_path(root, skills_file).and_then(|file| read(&file, 256 * 1024))
        .ok_or("Não consegui ler as habilidades locais do Zuza.")?;
    smooth_core::specialists::parse(&team, &skills)?.answer(query)
        .ok_or_else(|| "Especifique o assunto da consulta de especialistas.".to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn catalog_files_stay_under_the_selected_folder() {
        let root = Path::new(r"C:\Catalog");
        assert_eq!(catalog_path(root, r"team\agents.yaml"), Some(root.join(r"team\agents.yaml")));
        for item in ["", r"..\elsewhere", r"C:\other", r"\other", r"\\server\share", "a:b", "CON", "elsewhere/../agents.yaml"] {
            assert!(catalog_path(root, item).is_none());
        }
    }
}
