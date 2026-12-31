//! Sprache der Oberfläche (Deutsch/Englisch).
//!
//! Die deutschen Texte im Code sind zugleich die Schlüssel: `tr("Seite")` liefert auf Deutsch
//! denselben Text zurück und auf Englisch die Übersetzung aus `translations.rs`. Fehlt eine
//! Übersetzung, bleibt der deutsche Text stehen. Nutzerinhalte (Seitentitel, Namen, …) laufen
//! nicht durch `tr` und werden deshalb nie versehentlich übersetzt.
//!
//! Für zusammengesetzte Texte (`format!("Seite {} fehlt", n)`) stehen in `translations::EN_TPL`
//! Vorlagen mit Platzhaltern (`{}` bzw. `{name}`). `tr` erkennt sie an den festen Textteilen und
//! setzt die eingesetzten Werte in die englische Vorlage ein.

mod translations;

use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::OnceLock;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lang {
    De,
    En,
}

impl Lang {
    pub fn code(self) -> &'static str {
        match self {
            Lang::De => "de",
            Lang::En => "en",
        }
    }

    pub fn from_code(s: &str) -> Option<Lang> {
        match s.to_ascii_lowercase().as_str() {
            "de" | "de-de" | "de-at" | "de-ch" => Some(Lang::De),
            "en" | "en-gb" | "en-us" | "en-au" => Some(Lang::En),
            _ => None,
        }
    }
}

static LANG: AtomicU8 = AtomicU8::new(0);

pub fn lang() -> Lang {
    if LANG.load(Ordering::Relaxed) == 1 { Lang::En } else { Lang::De }
}

pub fn set_lang(l: Lang) {
    LANG.store(match l {
        Lang::De => 0,
        Lang::En => 1,
    }, Ordering::Relaxed);
}

/// Sprache aus den Einstellungen; beim ersten Start die Systemsprache, sonst Deutsch.
pub fn initial_lang(settings: &pn_core::settings::Settings) -> Lang {
    settings
        .ui("language")
        .and_then(|v| v.as_str())
        .and_then(Lang::from_code)
        .unwrap_or_else(system_lang)
}

/// Grobe Erkennung der Systemsprache über die üblichen Umgebungsvariablen. Auf Deutsch, wenn
/// nichts anderes bekannt ist (die App war bisher deutsch).
pub fn system_lang() -> Lang {
    let raw = ["LC_ALL", "LC_MESSAGES", "LANG", "LANGUAGE"]
        .iter()
        .find_map(|k| std::env::var(k).ok().filter(|v| !v.trim().is_empty()));
    let Some(raw) = raw else { return Lang::De };
    // LANGUAGE kann eine Liste sein (z. B. "de:en"); die erste Sprache zählt.
    let first = raw.split(':').next().unwrap_or("").trim().to_ascii_lowercase();
    if first.starts_with("en") {
        Lang::En
    } else {
        Lang::De
    }
}

fn en_map() -> &'static HashMap<&'static str, &'static str> {
    static MAP: OnceLock<HashMap<&'static str, &'static str>> = OnceLock::new();
    MAP.get_or_init(|| translations::EN.iter().copied().collect())
}

/// Feste Textteile und Platzhalter einer Vorlage: `lits[0] ph[0] lits[1] ph[1] … lits[n]`.
struct Pattern {
    lits: Vec<String>,
    phs: Vec<String>,
    en_lits: Vec<String>,
    en_phs: Vec<String>,
    lit_len: usize,
}

impl Pattern {
    fn new(de: &str, en: &str) -> Pattern {
        let (lits, phs) = parse_template(de);
        let (en_lits, en_phs) = parse_template(en);
        let lit_len = lits.iter().map(|s| s.len()).sum();
        Pattern { lits, phs, en_lits, en_phs, lit_len }
    }

    /// Passt der eingegebene Text auf die deutsche Vorlage? Liefert die Werte der Platzhalter.
    fn match_input(&self, input: &str) -> Option<Vec<String>> {
        let n = self.phs.len();
        debug_assert_eq!(self.lits.len(), n + 1);
        if n == 0 || !input.starts_with(&self.lits[0]) {
            return None;
        }
        let mut caps = Vec::with_capacity(n);
        let mut cur = self.lits[0].len();
        for i in 0..n {
            let next_lit = &self.lits[i + 1];
            if i + 1 == n {
                if next_lit.is_empty() {
                    caps.push(input[cur..].to_string());
                    cur = input.len();
                } else {
                    if input.len() < cur + next_lit.len() || !input.ends_with(next_lit.as_str()) {
                        return None;
                    }
                    let end = input.len() - next_lit.len();
                    if end < cur {
                        return None;
                    }
                    caps.push(input[cur..end].to_string());
                    cur = input.len();
                }
            } else {
                let idx = input[cur..].find(next_lit.as_str())?;
                caps.push(input[cur..cur + idx].to_string());
                cur += idx + next_lit.len();
            }
        }
        if cur != input.len() {
            return None;
        }
        Some(caps)
    }

    fn render(&self, caps: &[String]) -> String {
        let mut out = String::with_capacity(self.lit_len + caps.iter().map(|c| c.len()).sum::<usize>());
        let mut positional = 0usize;
        for (i, lit) in self.en_lits.iter().enumerate() {
            out.push_str(lit);
            if i < self.en_phs.len() {
                let key = &self.en_phs[i];
                let val = if key.is_empty() {
                    let v = caps.get(positional);
                    positional += 1;
                    v
                } else {
                    self.phs.iter().position(|p| p == key).and_then(|p| caps.get(p))
                };
                if let Some(v) = val {
                    // Fehlertexte (`{e}`) kommen deutsch aus dem Kern und werden selbst übersetzt.
                    // Alles andere sind Namen und Titel und bleibt, wie es ist.
                    if key == "e" {
                        out.push_str(&tr(v));
                    } else {
                        out.push_str(v);
                    }
                }
            }
        }
        out
    }
}

/// Zerlegt `"a {} b {name} c"` in `(["a ", " b ", " c"], ["", "name"])`.
fn parse_template(s: &str) -> (Vec<String>, Vec<String>) {
    let mut lits = Vec::new();
    let mut phs = Vec::new();
    let mut cur = String::new();
    let mut it = s.chars().peekable();
    while let Some(c) = it.next() {
        match c {
            '{' if it.peek() == Some(&'{') => {
                it.next();
                cur.push('{');
            }
            '}' if it.peek() == Some(&'}') => {
                it.next();
                cur.push('}');
            }
            '{' => {
                let mut tok = String::new();
                for d in it.by_ref() {
                    if d == '}' {
                        break;
                    }
                    tok.push(d);
                }
                // Formatangaben (`{n:.1}`) gehören nicht zum Namen.
                let key = tok.split(':').next().unwrap_or("").trim().to_string();
                lits.push(std::mem::take(&mut cur));
                phs.push(key);
            }
            '}' => cur.push('}'),
            _ => cur.push(c),
        }
    }
    lits.push(cur);
    (lits, phs)
}

struct TplTable {
    patterns: Vec<Pattern>,
}

fn tpl_table() -> &'static TplTable {
    static TABLE: OnceLock<TplTable> = OnceLock::new();
    TABLE.get_or_init(|| {
        let mut patterns: Vec<Pattern> = translations::EN_TPL.iter().map(|(de, en)| Pattern::new(de, en)).collect();
        // Spezifischere Vorlagen zuerst, damit z. B. „… ist verfügbar.“ vor einer kürzeren greift.
        patterns.sort_by(|a, b| b.lit_len.cmp(&a.lit_len));
        TplTable { patterns }
    })
}

fn translate_template(s: &str) -> Option<String> {
    for p in &tpl_table().patterns {
        if let Some(caps) = p.match_input(s) {
            return Some(p.render(&caps));
        }
    }
    None
}

/// Übersetzt einen deutschen Oberflächentext. Fehlt die Übersetzung, bleibt der Text deutsch.
pub fn tr(s: &str) -> Cow<'_, str> {
    if lang() == Lang::De {
        return Cow::Borrowed(s);
    }
    if let Some(en) = en_map().get(s) {
        return Cow::Borrowed(*en);
    }
    match translate_template(s) {
        Some(en) => Cow::Owned(en),
        None => Cow::Borrowed(s),
    }
}

/// Wie [`tr`] für literale Texte, die `'static` bleiben müssen (z. B. Filtertypen in Dateidialogen).
pub fn tr_static(s: &'static str) -> &'static str {
    if lang() == Lang::De {
        return s;
    }
    en_map().get(s).copied().unwrap_or(s)
}

/// Wie [`tr`], aber mit Argumenten für `{}`-Platzhalter. Die Reihenfolge bleibt beim Übersetzen
/// erhalten; für die wenigen Sonderfälle mit anderer Wortstellung gibt es eigene Vorlagen.
pub fn tr_fmt(template: &str, args: &[&str]) -> String {
    let mut out = tr(template).into_owned();
    for arg in args {
        let Some(pos) = out.find("{}") else { break };
        out.replace_range(pos..pos + 2, arg);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    pub(super) static LANG_LOCK: Mutex<()> = Mutex::new(());

    #[test]
    fn tabelle_hat_keine_doppelten_schluessel() {
        let mut seen = std::collections::HashSet::new();
        for (de, en) in translations::EN {
            assert!(seen.insert(*de), "doppelter Schlüssel: {de}");
            assert!(!de.is_empty() && !en.is_empty(), "leerer Eintrag: {de:?}");
            assert!(!en.contains('\t'), "Tabulator in Übersetzung: {de:?}");
            assert!(!de.contains('{'), "Vorlage steht in EN statt EN_TPL: {de:?}");
        }
    }

    #[test]
    fn vorlagen_haben_passende_platzhalter() {
        for (de, en) in translations::EN_TPL {
            assert!(de.contains('{'), "feste Zeichenkette in EN_TPL: {de:?}");
            let (_, dph) = parse_template(de);
            let (_, eph) = parse_template(en);
            let mut dnames: Vec<&str> = dph.iter().filter(|p| !p.is_empty()).map(|s| s.as_str()).collect();
            let mut enames: Vec<&str> = eph.iter().filter(|p| !p.is_empty()).map(|s| s.as_str()).collect();
            dnames.sort_unstable();
            enames.sort_unstable();
            let d_pos = dph.iter().filter(|p| p.is_empty()).count();
            let e_pos = eph.iter().filter(|p| p.is_empty()).count();
            assert_eq!(d_pos, e_pos, "Anzahl der Platzhalter weicht ab: {de:?} => {en:?}");
            assert_eq!(dnames, enames, "Platzhalternamen weichen ab: {de:?} => {en:?}");
            assert!(d_pos == 0 || dnames.is_empty(), "Mischung aus {{}} und benannten Platzhaltern: {de:?}");
            assert!(e_pos == 0 || enames.is_empty(), "Mischung aus {{}} und benannten Platzhaltern: {de:?} => {en:?}");
        }
    }

    #[test]
    fn vorlage_setzt_werte_ein() {
        let _guard = LANG_LOCK.lock().unwrap();
        set_lang(Lang::En);
        let mapped = translations::EN_TPL.iter().find(|(de, _)| de.contains("Seite konnte nicht geöffnet werden:"));
        let (de, en) = mapped.expect("Vorlage fehlt in translations.rs");
        assert!(en.contains("{}") || en.contains("{e}"));
        let input = de.replace("{}", "kaputt").replace("{e}", "kaputt");
        let out = tr(&input);
        assert_ne!(out.as_ref(), input, "Vorlage wurde nicht erkannt: {input:?}");
        assert!(out.contains("kaputt"), "Wert fehlt: {out:?}");
        set_lang(Lang::De);
    }

    #[test]
    fn tr_laesst_unbekanntes_stehen() {
        let _guard = LANG_LOCK.lock().unwrap();
        set_lang(Lang::En);
        assert_eq!(tr("Mein eigener Seitentitel"), "Mein eigener Seitentitel");
        set_lang(Lang::De);
    }

    #[test]
    fn setup_text_and_folder_errors_are_translated() {
        let _guard = LANG_LOCK.lock().unwrap();
        set_lang(Lang::En);
        assert_eq!(tr("Willkommen bei Project Notes"), "Welcome to Project Notes");
        assert_eq!(
            tr_fmt("Ordner konnte nicht eingerichtet werden: {}", &["permission denied"]),
            "Could not set up folder: permission denied"
        );
        set_lang(Lang::De);
        assert_eq!(tr("Willkommen bei Project Notes"), "Willkommen bei Project Notes");
    }
}

#[cfg(test)]
mod coverage {
    use super::*;
    use std::path::Path;

    /// Dateien, deren Texte die Oberfläche zeigt.
    const UI_DIRS: &[&str] = &["src/ui"];
    const UI_FILES: &[&str] = &["src/audio.rs", "src/updater.rs", "src/video.rs"];
    /// Deutsche Wörter in Quelltext, die nie angezeigt werden.
    const ALLOWED: &[&str] = &["Schriften", "Einzelinstanz", "Suchthread", "Baum gelesen", "Seite gelesen", "PDF-Thread", "März", "Mär", "„{}“"];

    fn literals(src: &str) -> Vec<String> {
        // Git checkt unter Windows mit CRLF aus.
        let src = src.replace("\r\n", "\n");
        let src = src.split("\n#[cfg(test)]\nmod ").next().unwrap_or("");
        let re = regex::Regex::new(r#""((?:[^"\\\n]|\\.)*)""#).unwrap();
        src.lines()
            .filter(|l| !l.trim_start().starts_with("//") && !l.contains("eprintln") && !l.contains("panic!"))
            .flat_map(|l| re.captures_iter(l).map(|c| c[1].to_string()).collect::<Vec<_>>())
            .collect()
    }

    /// Jeder Text mit Umlaut oder typisch deutschem Wort braucht eine Übersetzung. Findet nicht
    /// alles (einzelne Wörter wie „Datei“ stehen darum in der Liste), aber die üblichen Lücken.
    #[test]
    fn oberflaechentexte_sind_uebersetzt() {
        let german = regex::Regex::new(r"[äöüÄÖÜ„]|\b(Seite|Seiten|Datei|Ordner|Notiz\w*|nicht|oder|und|der|die|das|Kein|Keine|Neu|Zeichnen|Ansicht|Suchen|Fragen|Fehler|Heute|Gestern|Stift)\b").unwrap();
        // Platzhalter mit einem Beispielwert füllen und wie im Betrieb durch `tr` schicken.
        let placeholder = regex::Regex::new(r"\{[^{}]*\}").unwrap();
        let _guard = super::tests::LANG_LOCK.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        set_lang(Lang::En);
        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
        let mut files: Vec<_> = UI_FILES.iter().map(|f| root.join(f)).collect();
        for dir in UI_DIRS {
            files.extend(std::fs::read_dir(root.join(dir)).unwrap().map(|e| e.unwrap().path()));
        }
        let mut missing = Vec::new();
        for file in files {
            for lit in literals(&std::fs::read_to_string(&file).unwrap()) {
                if !german.is_match(&lit) || ALLOWED.contains(&lit.as_str()) {
                    continue;
                }
                let text = lit.replace("\\n", "\n").replace("\\\"", "\"");
                let shown = placeholder.replace_all(&text, "7");
                if tr(&shown) == shown {
                    missing.push(format!("{}: {lit}", file.file_name().unwrap().to_string_lossy()));
                }
            }
        }
        set_lang(Lang::De);
        assert!(missing.is_empty(), "ohne Übersetzung:\n{}", missing.join("\n"));
    }
}
