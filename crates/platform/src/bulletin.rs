//! Fixed public sources only. Run on the opt-in desktop worker, never on a UI thread.
use serde::{Deserialize, Serialize};
use serde_json::Value;
use smooth_core::date::Date;
use std::collections::HashSet;
use std::time::{SystemTime, UNIX_EPOCH};
use windows::core::HSTRING;
use windows::Data::Xml::Dom::{XmlDocument, XmlLoadSettings};
use windows::Win32::System::WinRT::{RoInitialize, RoUninitialize, RO_INIT_MULTITHREADED};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Item {
    pub title: String,
    pub source: String,
    pub url: String,
    pub details: String,
}

const EBC: &str = "https://agenciabrasil.ebc.com.br/";
const TECH: &str = "https://tecnoblog.net/";
const GITHUB: &str = "https://github.blog/";
const GITHUB_BLOG: &str = "https://blog.github.com/";
const PNCP: &str = "https://pncp.gov.br/app/editais/";

/// Recheck at click time too, including for entries restored from cache.
pub fn safe_url(url: &str) -> bool {
    if url.len() > 1024 || url.chars().any(|c| c.is_control() || c.is_whitespace() || matches!(c, '\\' | '"' | '<' | '>')) {
        return false;
    }
    if let Some(path) = url.strip_prefix(PNCP) {
        let mut parts = path.split('/');
        let number = |s: &str| !s.is_empty() && s.bytes().all(|c| c.is_ascii_digit());
        return parts.next().is_some_and(|s| s.len() == 14 && number(s))
            && parts.next().is_some_and(|s| s.len() == 4 && number(s))
            && parts.next().is_some_and(|s| s.len() <= 10 && number(s))
            && parts.next().is_none();
    }
    [EBC, TECH, GITHUB, GITHUB_BLOG].iter().any(|prefix| url.strip_prefix(*prefix).is_some_and(|p| !p.is_empty() && !p.starts_with('/')))
}

fn text(s: &str, limit: usize) -> String {
    let clean = s.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut chars = clean.chars().filter(|c| !c.is_control() && !matches!(*c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}'));
    let mut out: String = chars.by_ref().take(limit).collect();
    if chars.next().is_some() {
        out.push('…');
    }
    out
}

fn download(url: &str, limit: usize) -> Option<Vec<u8>> {
    crate::web::fetch(url, limit, |_| {}).ok().filter(|body| !body.is_empty() && body.len() <= limit)
}

fn rss(host: &str, path: &str, source: &str) -> Option<Vec<Item>> {
    let bytes = download(&format!("{host}{path}"), 1_500_000)?;
    let settings = XmlLoadSettings::new().ok()?;
    settings.SetResolveExternals(false).ok()?;
    settings.SetProhibitDtd(true).ok()?;
    settings.SetMaxElementDepth(24).ok()?;
    let xml = XmlDocument::new().ok()?;
    xml.LoadXmlWithSettings(&HSTRING::from(std::str::from_utf8(&bytes).ok()?), &settings).ok()?;
    let entries = xml.SelectNodes(&HSTRING::from("/rss/channel/item")).ok()?;
    let mut items = Vec::new();
    for i in 0..entries.Length().ok()?.min(48) {
        let Ok(node) = entries.Item(i) else { continue };
        let read = |tag: &str| node.SelectSingleNode(&HSTRING::from(tag)).and_then(|el| el.InnerText()).map(|v| v.to_string_lossy()).unwrap_or_default();
        let url = read("link").trim().to_string();
        let title = text(&read("title"), 180);
        let origin = url.starts_with(host) || (host == GITHUB && url.starts_with(GITHUB_BLOG));
        if !origin || !safe_url(&url) || title.is_empty() || url.contains("/achados/") {
            continue;
        }
        items.push(Item { title, source: source.into(), url, details: text(&read("pubDate"), 48) });
    }
    Some(items)
}

fn headlines() -> Vec<Item> {
    // A new worker does not inherit the shell's apartment. Balance every successful initialization.
    if unsafe { RoInitialize(RO_INIT_MULTITHREADED) }.is_err() {
        return vec![];
    }
    struct Apartment;
    impl Drop for Apartment {
        fn drop(&mut self) {
            unsafe { RoUninitialize() };
        }
    }
    let _apartment = Apartment;
    let mut sources = [
        rss(TECH, "feed/", "Tecnoblog").unwrap_or_default(),
        rss(EBC, "rss/ultimasnoticias/feed.xml", "Agência Brasil").unwrap_or_default(),
        rss(GITHUB, "feed/", "GitHub").unwrap_or_default(),
    ];
    for list in &mut sources {
        list.sort_by_key(|it| {
            let title = it.title.to_lowercase();
            !["inteligência artificial", " ia ", " ai ", "segurança", "security", "software", "dados", "economia", "tecnologia", "programação", "ataque", "open source", "licitação"]
                .iter()
                .any(|w| title.contains(*w))
        });
    }
    let mut seen = HashSet::new();
    let mut news = Vec::new();
    for i in 0..5 {
        for list in &sources {
            if let Some(item) = list.get(i) {
                if seen.insert(&item.url) {
                    news.push(item.clone());
                }
            }
        }
    }
    news
}

// The consultation API supplies Brasília civil time, without a zone suffix.
fn stamp(s: &str) -> Option<i64> {
    let date = Date::parse(s.get(..10)?)?;
    let hh = s.get(11..13)?.parse::<i64>().ok()?;
    let mm = s.get(14..16)?.parse::<i64>().ok()?;
    let ss = s.get(17..19)?.parse::<i64>().ok()?;
    if !(2000..=2100).contains(&date.y) || !(0..24).contains(&hh) || !(0..60).contains(&mm) || !(0..60).contains(&ss) {
        return None;
    }
    let prefix = format!("{}T{hh:02}:{mm:02}:{ss:02}", date.key());
    let suffix = s.strip_prefix(&prefix)?;
    if !suffix.is_empty() && !suffix.strip_prefix('.').is_some_and(|v| !v.is_empty() && v.bytes().all(|c| c.is_ascii_digit())) {
        return None;
    }
    Some(date.at(hh * 60 + mm) + ss)
}

fn opportunity(row: &Value, now: i64) -> Option<(i64, Item)> {
    if row["situacaoCompraId"].as_u64()? != 1 || row["modalidadeId"].as_u64()? != 6 {
        return None;
    }
    let close = row["dataEncerramentoProposta"].as_str()?;
    let until = stamp(close)?;
    if until <= now || stamp(row["dataAberturaProposta"].as_str()?)? > now {
        return None;
    }
    let object = row["objetoCompra"].as_str()?;
    let lower = object.to_lowercase();
    let terms = [
        "software", "tecnologia da informação", "informática", "informatica", "sistema informatiz", "sistema integrado de gestão", "licença de uso de sistema", "computação em nuvem",
        "serviço de nuvem", "cibersegurança", "segurança da informação", "firewall", "desenvolvimento de sistemas", "computador", "notebook", "datacenter", "data center", "acesso à internet",
        "acesso a internet", "link de internet", "inteligência artificial", "infraestrutura de ti", "armazenamento em nuvem",
    ];
    if !terms.iter().any(|t| lower.contains(*t)) {
        return None;
    }
    let org = &row["orgaoEntidade"];
    let loc = &row["unidadeOrgao"];
    let url = format!("{PNCP}{}/{}/{}", org["cnpj"].as_str()?, row["anoCompra"].as_u64()?, row["sequencialCompra"].as_u64()?);
    if !safe_url(&url) {
        return None;
    }
    let title = text(object, 280);
    let source = format!("PNCP · {}/{}", text(loc["municipioNome"].as_str()?, 48), text(loc["ufSigla"].as_str()?, 2));
    let deadline = Date::of(until);
    let agency = text(org["razaoSocial"].as_str()?, 92);
    let published = Date::parse(row["dataPublicacaoPncp"].as_str()?)?;
    let details = format!(
        "Até {:02}/{:02}/{} {} BRT · {agency} · Pregão eletrônico · Publicado em {:02}/{:02}/{}",
        deadline.d, deadline.m, deadline.y, close.get(11..16)?, published.d, published.m, published.y
    );
    Some((until, Item { title, source, url, details }))
}

fn opportunities() -> Vec<Item> {
    let Ok(elapsed) = SystemTime::now().duration_since(UNIX_EPOCH) else { return vec![] };
    let now = elapsed.as_secs() as i64 - 3 * 3600;
    let end = Date::of(now).add(30).key().replace('-', "");
    let mut rows = vec![];
    let mut seen = HashSet::new();
    // Sample the opening and most recent pages, with at most three requests of 50 notices.
    let mut pages = vec![1u64];
    while let Some(page) = pages.pop() {
        let url = format!("https://pncp.gov.br/api/consulta/v1/contratacoes/proposta?dataFinal={end}&codigoModalidadeContratacao=6&pagina={page}&tamanhoPagina=50");
        let Some(bytes) = download(&url, 512 * 1024) else { continue };
        let Ok(response) = serde_json::from_slice::<Value>(&bytes) else { continue };
        if page == 1 {
            let total = response["totalPaginas"].as_u64().unwrap_or(1);
            if total >= 3 {
                pages.push(total - 1);
            }
            if total >= 2 {
                pages.push(total);
            }
        }
        for entry in response["data"].as_array().into_iter().flatten().take(50) {
            if let Some((until, item)) = opportunity(entry, now) {
                if seen.insert(item.url.clone()) {
                    rows.push((until, item));
                }
            }
        }
    }
    rows.sort_by_key(|(deadline, _)| *deadline);
    rows.into_iter().take(20).map(|(_, item)| item).collect()
}

/// No article bodies, credentials, private project data or account-specific queries.
pub fn fetch(news: bool, bids: bool) -> (Vec<Item>, Vec<Item>) {
    (if news { headlines() } else { vec![] }, if bids { opportunities() } else { vec![] })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_allowlisted_public_destinations() {
        assert!(safe_url("https://pncp.gov.br/app/editais/12345678000199/2026/7"));
        assert!(safe_url("https://tecnoblog.net/noticias/ia/"));
        for bad in ["https://pncp.gov.br/app/editais/../2026/7", "http://github.blog/news", "https://tecnoblog.net.evil.test/a", "https://github.blog/a\r\nb", "file:///a"] {
            assert!(!safe_url(bad));
        }
    }

    #[test]
    fn reject_closed_suspended_unrelated_and_future_notices() {
        let mut row = serde_json::json!({
            "situacaoCompraId":1,"modalidadeId":6,"dataAberturaProposta":"2026-12-12T12:30:01",
            "dataEncerramentoProposta":"2026-12-13T14:00:00","dataPublicacaoPncp":"2026-12-01T00:00:00",
            "objetoCompra":"Licença de software","orgaoEntidade":{"cnpj":"12345678000199","razaoSocial":"Exemplo"},
            "anoCompra":2026,"sequencialCompra":7,"unidadeOrgao":{"municipioNome":"Exemplo","ufSigla":"SP"}
        });
        let open = stamp("2026-12-12T12:30:01").unwrap();
        assert!(opportunity(&row, open).is_some());
        assert!(opportunity(&row, open - 1).is_none());
        assert!(opportunity(&row, stamp("2026-12-13T14:00:00").unwrap()).is_none());
        row["situacaoCompraId"] = 4.into();
        assert!(opportunity(&row, open).is_none());
        row["situacaoCompraId"] = 1.into();
        row["objetoCompra"] = "Merenda escolar".into();
        assert!(opportunity(&row, open).is_none());
        assert!(stamp("2026-12-12T12:30:01Z").is_none());
    }
}
