//! Bounded reads of a user-selected file. Nothing is indexed here or sent to agents.
use std::fs::OpenOptions;
use std::io::Read;
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::path::Path;
use windows::core::HSTRING;
use windows::Win32::Storage::FileSystem::GetDriveTypeW;

pub(crate) fn local_root(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() > 3 && b[0].is_ascii_alphabetic() && !b[0].eq_ignore_ascii_case(&b'G')
        && b[1..3] == *b":\\" && !s[3..].contains([':', '/', '"', '*', '?'])
        && !s.chars().any(char::is_control)
        && s[3..].split('\\').all(|p| {
            let stem = p.split('.').next().unwrap_or_default().trim().to_ascii_uppercase();
            !p.is_empty() && !p.ends_with(['.', ' ']) && !matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$")
                && !(stem.len() == 4 && stem.ends_with(|c: char| c.is_ascii_digit()) && (stem.starts_with("COM") || stem.starts_with("LPT")))
        })
}

pub(crate) fn read(path: &Path, cap: u64) -> Option<String> {
    let raw = path.to_str()?;
    if !local_root(raw) || unsafe { GetDriveTypeW(&HSTRING::from(&raw[..3])) } != 3 { return None; }
    // Reject reparse points, offline files and placeholders that could trigger a download.
    const INDIRECT: u32 = 0x400 | 0x1000 | 0x40000 | 0x400000;
    for p in path.ancestors().collect::<Vec<_>>().into_iter().rev() {
        if std::fs::symlink_metadata(p).ok()?.file_attributes() & INDIRECT != 0 { return None; }
    }
    let file = OpenOptions::new().read(true).share_mode(1).custom_flags(0x00200000).open(path).ok()?;
    let meta = file.metadata().ok()?;
    if !meta.is_file() || meta.file_attributes() & INDIRECT != 0 || !(1..=cap).contains(&meta.len()) { return None; }
    let mut text = String::new();
    file.take(cap + 1).read_to_string(&mut text).ok()?;
    (text.len() as u64 == meta.len()).then_some(text)
}

pub fn document(path: &str) -> Result<Vec<String>, String> {
    let path = Path::new(path);
    let Some(ext) = path.extension().and_then(|e| e.to_str()) else { return Err("Escolha um arquivo TXT ou Markdown.".into()) };
    if !matches!(ext.to_ascii_lowercase().as_str(), "txt" | "md") { return Err("Escolha um arquivo TXT ou Markdown.".into()); }
    let body = read(path, 256 * 1024).ok_or("Escolha um arquivo UTF-8 local, sem redirecionamento e de até 256 KiB.")?;
    smooth_core::document::summarize(body.trim_start_matches('\u{feff}'))
}

pub fn vesta(path: &str) -> Result<Vec<String>, String> {
    let path = Path::new(path);
    if !path.extension().and_then(|ext| ext.to_str()).is_some_and(|ext| ext.eq_ignore_ascii_case("json")) {
        return Err("Selecione a exportação JSON do VESTA.".into());
    }
    let body = read(path, 256 * 1024).ok_or("Selecione um JSON UTF-8 local de até 256 KiB, sem redirecionamento.")?;
    smooth_core::vesta::inspect(body.trim_start_matches('\u{feff}'))
}

#[cfg(test)]
mod tests {
    #[test]
    fn rejects_shares_devices_streams_and_traversal() {
        assert!(super::local_root(r"D:\Projetos\Laboratório"));
        for bad in [r"\\server\share", r"\\?\D:\app", r"D:\x:ads", r"D:\x\..\y", r"D:\x.\y", r"G:\app", "", r"C:\NUL.txt", r"D:\test\com1.md"] {
            assert!(!super::local_root(bad));
        }
    }
}
