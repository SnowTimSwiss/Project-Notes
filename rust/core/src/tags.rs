//! Tags in Textblöcken (shared/tags.ts, main/tags.ts): alle Zeilen mit `data-tag` im Vault
//! finden und eine Aufgabe auf der Platte abhaken.

use crate::search::flatten_sections;
use crate::types::*;
use crate::vault::Vault;
use regex::{Captures, Regex};
use std::sync::OnceLock;

pub const TAG_IDS: [&str; 6] = ["todo", "done", "important", "question", "idea", "definition"];

#[derive(Clone, Debug, PartialEq)]
pub struct FoundTag {
    pub tag: String,
    pub text: String,
    /// Laufende Nummer unter den getaggten Zeilen des Blocks.
    pub index: usize,
}

#[derive(Clone, Debug, PartialEq)]
pub struct TagEntry {
    pub found: FoundTag,
    pub file: String,
    pub el_id: String,
    pub title: String,
    pub space: String,
    pub notebook: String,
    pub notebook_path: String,
    pub section: String,
}

fn tagged_line() -> &'static [Regex; 4] {
    static RE: OnceLock<[Regex; 4]> = OnceLock::new();
    // Der JS-Ausdruck nutzt eine Rückreferenz (<\/\1>), die das regex-Crate nicht kennt: je ein
    // Ausdruck pro Tagname.
    RE.get_or_init(|| {
        let mk = |n: &str| Regex::new(&format!(r#"(?is)<({n})\b[^>]*\sdata-tag="(\w+)"[^>]*>(.*?)</{n}>"#)).unwrap();
        [mk("div"), mk("p"), mk("li"), mk("h[1-3]")]
    })
}

/// Treffer aller vier Ausdrücke, nach Position sortiert und ohne Überlappung (wie ein einziger
/// Ausdruck mit Alternativen).
fn tagged_matches(html: &str) -> Vec<(usize, usize, String, String)> {
    let mut all: Vec<(usize, usize, String, String)> = Vec::new();
    for re in tagged_line() {
        for c in re.captures_iter(html) {
            let m = c.get(0).unwrap();
            all.push((m.start(), m.end(), c[2].to_string(), c[3].to_string()));
        }
    }
    all.sort_by_key(|m| m.0);
    let mut out: Vec<(usize, usize, String, String)> = Vec::new();
    for m in all {
        if out.last().map(|l| m.0 < l.1).unwrap_or(false) {
            continue;
        }
        out.push(m);
    }
    out
}

fn plain(html: &str) -> String {
    static RE: OnceLock<[Regex; 3]> = OnceLock::new();
    let re = RE.get_or_init(|| [Regex::new(r"(?i)<br\s*/?>").unwrap(), Regex::new(r"<[^>]+>").unwrap(), Regex::new(r"\s+").unwrap()]);
    let s = re[0].replace_all(html, " ");
    let s = re[1].replace_all(&s, "");
    let s = s.replace("&nbsp;", " ").replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&#39;", "'").replace("&amp;", "&");
    re[2].replace_all(&s, " ").trim().to_string()
}

pub fn extract_tags(html: &str) -> Vec<FoundTag> {
    let mut out = Vec::new();
    for (_, _, tag, inner) in tagged_matches(html) {
        if !TAG_IDS.contains(&tag.as_str()) {
            continue;
        }
        let index = out.len();
        out.push(FoundTag { tag, text: plain(&inner), index });
    }
    out
}

/// Tag der `index`-ten getaggten Zeile setzen; None, wenn es sie nicht gibt.
pub fn set_tag_at(html: &str, index: usize, tag: &str) -> Option<String> {
    static ATTR: OnceLock<Regex> = OnceLock::new();
    let attr = ATTR.get_or_init(|| Regex::new(r#"\sdata-tag="\w+""#).unwrap());
    let mut i = 0;
    for (start, end, current, _) in tagged_matches(html) {
        if !TAG_IDS.contains(&current.as_str()) {
            continue;
        }
        if i == index {
            let whole = &html[start..end];
            let replaced = attr.replacen(whole, 1, |_: &Captures| format!(" data-tag=\"{tag}\""));
            return Some(format!("{}{}{}", &html[..start], replaced, &html[end..]));
        }
        i += 1;
    }
    None
}

pub fn list_tags(vault: &Vault, tree: &VaultTree) -> Vec<TagEntry> {
    let mut out = Vec::new();
    for nb in &tree.notebooks {
        for (sec, trail) in flatten_sections(&nb.sections, "") {
            for r in &sec.pages {
                let Ok(loaded) = vault.read_page(&r.file, false) else { continue };
                for el in &loaded.page.elements {
                    if let PageElement::Text(t) = el {
                        for found in extract_tags(&t.html) {
                            out.push(TagEntry {
                                found,
                                file: r.file.clone(),
                                el_id: t.id.clone(),
                                title: r.title.clone(),
                                space: nb.space_name.clone(),
                                notebook: nb.name.clone(),
                                notebook_path: nb.path.clone(),
                                section: trail.clone(),
                            });
                        }
                    }
                }
            }
        }
    }
    out
}

/// Tag einer Zeile in einer nicht geöffneten Seite ändern.
pub fn retag_on_disk(vault: &Vault, file: &str, el_id: &str, index: usize, tag: &str) -> anyhow::Result<bool> {
    let mut loaded = vault.read_page(file, true)?;
    let Some(PageElement::Text(t)) = loaded.page.elements.iter_mut().find(|e| e.id() == el_id) else { return Ok(false) };
    let Some(html) = set_tag_at(&t.html, index, tag) else { return Ok(false) };
    if html == t.html {
        return Ok(false);
    }
    t.html = html;
    let mut written = Vec::new();
    vault.write_page(file, &loaded.page, Some(loaded.mtime_ms), &mut written)?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extract_and_set() {
        let html = r#"<div data-tag="todo">Blatt <b>3</b></div><li data-tag="idea">x</li><div data-tag="done">Skript</div>"#;
        let t = extract_tags(html);
        assert_eq!(t.len(), 3);
        assert_eq!(t[0].text, "Blatt 3");
        assert_eq!(t[1].tag, "idea");
        let h = set_tag_at(html, 2, "todo").unwrap();
        assert!(h.ends_with(r#"<div data-tag="todo">Skript</div>"#));
        assert!(set_tag_at(html, 3, "todo").is_none());
    }
}
