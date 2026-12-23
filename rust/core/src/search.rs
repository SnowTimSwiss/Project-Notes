//! Volltextsuche über den Vault (main/search.ts): unscharf (Tippfehler, Umlaute, Wortanfänge),
//! Titel zählt mehr, Text pro Seite gecacht bis sich die Datei ändert.

use crate::types::*;
use crate::vault::Vault;
use std::collections::HashMap;
use std::path::Path;
use unicode_normalization::UnicodeNormalization;

#[derive(Clone, Debug, PartialEq)]
pub struct SearchHit {
    pub file: String,
    pub title: String,
    pub space: String,
    pub notebook: String,
    pub section: String,
    pub snippet: String,
}

const MAX_HITS: usize = 40;

/// Kleinschreibung, ohne Akzente, ß→ss, ae/oe/ue→a/o/u — „Übung“ findet „uebung“ und umgekehrt.
pub fn fold(word: &str) -> String {
    let lower: String = word.to_lowercase().nfd().filter(|c| !('\u{300}'..='\u{36f}').contains(c)).collect();
    lower.replace('ß', "ss").replace("ae", "a").replace("oe", "o").replace("ue", "u")
}

struct Word {
    folded: String,
    /// Position des Wortanfangs (Zeichen) im Text.
    start: usize,
}

fn words(text: &str) -> Vec<Word> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut start = 0;
    for (i, c) in text.chars().enumerate() {
        if c.is_alphanumeric() {
            if cur.is_empty() {
                start = i;
            }
            cur.push(c);
        } else if !cur.is_empty() {
            out.push(Word { folded: fold(&cur), start });
            cur.clear();
        }
    }
    if !cur.is_empty() {
        out.push(Word { folded: fold(&cur), start });
    }
    out
}

/// Liegen `a` und `b` höchstens `max` Bearbeitungen auseinander (Levenshtein mit Abbruch)?
pub fn within_edits(a: &str, b: &str, max: usize) -> bool {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    if a.len().abs_diff(b.len()) > max {
        return false;
    }
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    for i in 1..=a.len() {
        let mut cur = vec![i; b.len() + 1];
        let mut row_min = i;
        for j in 1..=b.len() {
            cur[j] = (prev[j] + 1).min(cur[j - 1] + 1).min(prev[j - 1] + if a[i - 1] == b[j - 1] { 0 } else { 1 });
            row_min = row_min.min(cur[j]);
        }
        if row_min > max {
            return false;
        }
        prev = cur;
    }
    prev[b.len()] <= max
}

fn allowed_edits(token: &str) -> usize {
    let n = token.chars().count();
    if n >= 8 {
        2
    } else if n >= 5 {
        1
    } else {
        0
    }
}

/// Chinesische, japanische und koreanische Zeichen (Koreanisch nach `fold` als einzelne Jamo).
fn is_cjk(c: char) -> bool {
    matches!(c, '\u{1100}'..='\u{11ff}' | '\u{3040}'..='\u{30ff}' | '\u{3400}'..='\u{9fff}' | '\u{ac00}'..='\u{d7af}' | '\u{f900}'..='\u{faff}' | '\u{20000}'..='\u{3ffff}')
}

fn match_token(token: &str, list: &[Word]) -> Option<(f64, usize)> {
    let mut best: Option<(f64, usize)> = None;
    let tlen = token.chars().count();
    // Ohne Leerzeichen zwischen den Wörtern zählt auch ein kurzer Teil aus der Mitte.
    let unspaced = token.chars().any(is_cjk);
    for w in list {
        let score = if w.folded == token {
            3.0
        } else if w.folded.starts_with(token) {
            2.0
        } else if (tlen >= 3 || unspaced) && w.folded.contains(token) {
            1.0
        } else {
            continue;
        };
        if best.map(|b| score > b.0).unwrap_or(true) {
            best = Some((score, w.start));
        }
        if score == 3.0 {
            return best;
        }
    }
    if best.is_some() {
        return best;
    }
    let edits = allowed_edits(token);
    if edits == 0 {
        return None;
    }
    for w in list {
        let wl = w.folded.chars().count();
        if wl + edits >= tlen {
            let prefix: String = w.folded.chars().take(tlen + edits).collect();
            if within_edits(token, &prefix, edits) {
                return Some((0.6, w.start));
            }
        }
    }
    None
}

/// Punktzahl einer Seite und Position des ersten Treffers im Text.
pub fn score_page(tokens: &[String], title: &str, body: &str) -> Option<(f64, Option<usize>)> {
    let tw = words(title);
    let bw = words(body);
    let mut score = 0.0;
    let mut matched = 0;
    let mut at = None;
    for t in tokens {
        let in_title = match_token(t, &tw);
        let in_body = match_token(t, &bw);
        if in_title.is_none() && in_body.is_none() {
            continue;
        }
        matched += 1;
        score += in_title.map(|m| m.0 * 2.5).unwrap_or(0.0) + in_body.map(|m| m.0).unwrap_or(0.0);
        if let (Some(b), None) = (in_body, at) {
            at = Some(b.1);
        }
    }
    let needed = if tokens.len() >= 3 { (tokens.len() as f64 * 0.6).ceil() as usize } else { tokens.len() };
    if matched < needed {
        return None;
    }
    Some((score + if matched == tokens.len() { 10.0 } else { 0.0 }, at))
}

/// Ausschnitt um den Treffer (30 Zeichen davor, 90 danach).
pub fn snippet_at(text: &str, at: Option<usize>) -> String {
    let mut flat = String::with_capacity(text.len());
    let mut last_ws = false;
    for c in text.chars() {
        if c.is_whitespace() {
            if !last_ws {
                flat.push(' ');
            }
            last_ws = true;
        } else {
            flat.push(c);
            last_ws = false;
        }
    }
    let chars: Vec<char> = flat.chars().collect();
    let Some(at) = at else { return chars.iter().take(90).collect() };
    // `at` zählt im ungeglätteten Text — nach dem Zusammenziehen von Leerraum ungefähr gleich.
    let at = at.min(chars.len());
    let start = at.saturating_sub(30);
    let end = (at + 90).min(chars.len());
    let mut s = String::new();
    if start > 0 {
        s.push('…');
    }
    s.extend(&chars[start..end]);
    if end < chars.len() {
        s.push('…');
    }
    s
}

pub fn tag_prefix(id: &str) -> &'static str {
    match id {
        "todo" => "[ ] ",
        "done" => "[x] ",
        "important" => "(Wichtig) ",
        "question" => "(Frage) ",
        "idea" => "(Idee) ",
        "definition" => "(Definition) ",
        _ => "",
    }
}

/// HTML → Text (shared/digest.ts `stripHtml`), Tags als Textmarke vor der Zeile.
pub fn strip_html(html: &str) -> String {
    use regex::Regex;
    use std::sync::OnceLock;
    static RE: OnceLock<[Regex; 6]> = OnceLock::new();
    let re = RE.get_or_init(|| {
        [
            Regex::new(r#"(?i)<(div|p|li|h[1-3])\b[^>]*\sdata-tag="(\w+)"[^>]*>"#).unwrap(),
            Regex::new(r"(?is)<script[^>]*>.*?</script>|<style[^>]*>.*?</style>").unwrap(),
            Regex::new(r"(?i)</(p|div|li|h1|h2|h3|tr)>|<br\s*/?>").unwrap(),
            Regex::new(r"<[^>]+>").unwrap(),
            Regex::new(r"[ \t]+").unwrap(),
            Regex::new(r"\n{3,}").unwrap(),
        ]
    });
    let s = re[0].replace_all(html, |c: &regex::Captures| format!("<{}>{}", &c[1], tag_prefix(&c[2])));
    let s = re[1].replace_all(&s, " ");
    let s = re[2].replace_all(&s, "\n");
    let s = re[3].replace_all(&s, " ");
    let s = s.replace("&nbsp;", " ").replace("&amp;", "&").replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&#39;", "'");
    let s = re[4].replace_all(&s, " ");
    let s = re[5].replace_all(&s, "\n\n");
    s.trim().to_string()
}

/// Durchsuchbarer Text einer Seite.
pub fn page_text(page: &Page) -> String {
    page.elements
        .iter()
        .map(|e| match e {
            PageElement::Text(t) => strip_html(&t.html),
            PageElement::Table(t) => t.rows.iter().flatten().map(|c| strip_html(c)).collect::<Vec<_>>().join(" "),
            _ => String::new(),
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn mtime(p: &Path) -> f64 {
    std::fs::metadata(p).and_then(|m| m.modified()).ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_secs_f64()).unwrap_or(0.0)
}

/// Seitentexte samt abgeschriebener Handschrift, gültig bis sich Seite oder `.ink.json` ändern.
#[derive(Default)]
pub struct SearchCache {
    texts: HashMap<String, ((f64, f64), String)>,
}

impl SearchCache {
    fn text(&mut self, vault: &Vault, file: &str) -> String {
        let Ok(abs) = vault.abs(file) else { return String::new() };
        if crate::lock::state(&abs) == crate::lock::State::Locked {
            self.texts.remove(file);
            return String::new();
        }
        let ink = abs.to_string_lossy().strip_suffix(PAGE_SUFFIX).map(|s| format!("{s}{INK_SUFFIX}"));
        let key = (mtime(&abs), ink.map(|p| mtime(Path::new(&p))).unwrap_or(0.0));
        if let Some((k, t)) = self.texts.get(file) {
            if *k == key {
                return t.clone();
            }
        }
        let mut text = vault.read_page(file, false).map(|l| page_text(&l.page)).unwrap_or_default();
        // Ohne die Striche zu laden: das Sidecar wird beim Abschreiben jeweils aufgeräumt.
        for block in vault.read_ink(file).blocks {
            text.push(' ');
            text.push_str(&block.text);
        }
        self.texts.insert(file.to_string(), (key, text.clone()));
        text
    }

    /// Suchen; `scope` beschränkt auf Dateien mit diesem Pfadanfang.
    pub fn search(&mut self, vault: &Vault, tree: &VaultTree, query: &str, scope: Option<&str>, limit: Option<usize>) -> Vec<SearchHit> {
        let mut tokens: Vec<String> = Vec::new();
        for w in words(query) {
            if !tokens.contains(&w.folded) {
                tokens.push(w.folded);
            }
        }
        if tokens.is_empty() {
            return Vec::new();
        }
        let mut hits: Vec<(f64, SearchHit)> = Vec::new();
        for nb in &tree.notebooks {
            for (sec, trail) in flatten_sections(&nb.sections, "") {
                // Von gesperrten Abschnitten tauchen auch die Titel nicht auf.
                if vault.lock_state(&sec.path) == crate::lock::State::Locked {
                    continue;
                }
                for r in &sec.pages {
                    if scope.map(|s| !r.file.starts_with(s)).unwrap_or(false) {
                        continue;
                    }
                    let body = self.text(vault, &r.file);
                    if let Some((score, at)) = score_page(&tokens, &r.title, &body) {
                        hits.push((
                            score,
                            SearchHit {
                                file: r.file.clone(),
                                title: r.title.clone(),
                                space: nb.space_name.clone(),
                                notebook: nb.name.clone(),
                                section: trail.clone(),
                                snippet: if at.is_some() { snippet_at(&body, at) } else { String::new() },
                            },
                        ));
                    }
                }
            }
        }
        hits.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
        hits.into_iter().take(limit.unwrap_or(MAX_HITS)).map(|h| h.1).collect()
    }
}

/// Abschnitte samt Unterabschnitten mit Pfad „A / B“ (shared/tree.ts).
pub fn flatten_sections<'a>(sections: &'a [SectionNode], parent: &str) -> Vec<(&'a SectionNode, String)> {
    let mut out = Vec::new();
    for s in sections {
        let trail = if parent.is_empty() { s.name.clone() } else { format!("{parent} / {}", s.name) };
        out.push((s, trail.clone()));
        out.extend(flatten_sections(&s.sections, &trail));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folding() {
        assert_eq!(fold("Übung"), "ubung");
        assert_eq!(fold("Uebung"), "ubung");
        assert_eq!(fold("Straße"), "strasse");
    }

    #[test]
    fn scoring() {
        let t = vec![fold("ableitng")];
        // Tippfehler: 8 Zeichen → 2 Bearbeitungen erlaubt
        assert!(score_page(&t, "Ableitungen", "").is_some());
        let t = vec![fold("kettenregel")];
        let (s, at) = score_page(&t, "Analysis", "Die Kettenregel gilt").unwrap();
        assert!(s > 10.0);
        assert_eq!(at, Some(4));
        assert!(score_page(&[fold("xyz")], "Analysis", "Text").is_none());
    }

    #[test]
    fn strip() {
        assert_eq!(strip_html("<div data-tag=\"todo\">A&amp;B</div><div>c</div>"), "[ ] A&B\n c");
    }
}
