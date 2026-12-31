//! Die Werkzeuge, die das Modell aufrufen darf (main/ai/tools.ts) — als Treppe von billig nach teuer.

use super::bridge::{Bbox, Bridge};
use super::journal::{Change, Journal};
use super::ops::{apply_ops, build_ops, describe_ops, text_diffs, is_destructive, num};
use super::provider::{Cancel, ChatImage, ChatMessage, Provider, Role, ToolSpec};
use crate::ui::doc::{element_box, Op};
use base64::Engine;
use pn_core::ai::{cached_transcripts, group_ink, page_digest, page_handles, tag_prefix_of, DigestOptions, PageHandles};
use pn_core::office::{append_paragraphs, append_row, office_kind, office_replace, office_suggest, office_text, read_zip, write_zip, OfficeKind, Replacement};
use pn_core::search::{flatten_sections, SearchCache};
use pn_core::settings::AiProfile;
use pn_core::types::*;
use pn_core::vault::Vault;
use serde_json::{json, Map, Value};
use std::collections::HashMap;
use std::sync::atomic::Ordering;
use std::sync::Mutex;

pub struct ToolResult {
    pub text: String,
    pub images: Vec<ChatImage>,
}

impl ToolResult {
    fn text(t: impl Into<String>) -> ToolResult {
        ToolResult { text: t.into(), images: vec![] }
    }
}

pub struct Ctx<'a> {
    pub vault: &'a mut Vault,
    pub bridge: &'a Bridge,
    pub cancel: &'a Cancel,
    pub profile: &'a AiProfile,
    pub journal: &'a Mutex<Journal>,
    pub search: &'a mut SearchCache,
}

impl Ctx<'_> {
    fn record(&self, c: Change) {
        self.journal.lock().unwrap_or_else(std::sync::PoisonError::into_inner).record(c);
    }
    fn aborted(&self) -> bool {
        self.cancel.load(Ordering::Relaxed)
    }
}

type Args = Map<String, Value>;
type R = Result<ToolResult, String>;

/* ---------- Argumente ---------- */

fn str_arg(a: &Args, key: &str) -> Result<String, String> {
    match a.get(key) {
        Some(Value::String(s)) if !s.trim().is_empty() => Ok(s.trim().to_string()),
        _ => Err(format!("Argument „{key}“ fehlt.")),
    }
}
fn opt_str(a: &Args, key: &str) -> Option<String> {
    a.get(key).and_then(|v| v.as_str()).map(|s| s.trim().to_string()).filter(|s| !s.is_empty())
}
fn opt_num(a: &Args, key: &str) -> Option<f64> {
    let v = num(a.get(key), f64::NAN);
    if v.is_nan() { None } else { Some(v) }
}
fn str_list(a: &Args, key: &str) -> Option<Vec<String>> {
    a.get(key).and_then(|v| v.as_array()).map(|l| l.iter().filter_map(|x| x.as_str().map(String::from)).collect())
}
fn page_file_raw(raw: &str) -> String {
    if raw.ends_with(PAGE_SUFFIX) { raw.to_string() } else { format!("{raw}{PAGE_SUFFIX}") }
}
fn page_file(a: &Args) -> Result<String, String> {
    Ok(page_file_raw(&str_arg(a, "file")?))
}
fn base_name(a: &Args, key: &str) -> String {
    opt_str(a, key).unwrap_or_default().rsplit('/').next().unwrap_or("").to_string()
}
pub fn location_of(file: &str) -> String {
    let parts: Vec<&str> = file.split('/').collect();
    parts[..parts.len().saturating_sub(1)].join(" / ")
}
fn section_of(file: &str) -> String {
    file.rsplit_once('/').map(|(s, _)| s.to_string()).unwrap_or_default()
}
fn ext_of(name: &str) -> String {
    name.rsplit('.').next().unwrap_or("").to_lowercase()
}
fn js(v: Option<&Value>) -> String {
    match v {
        Some(Value::String(s)) => s.clone(),
        None | Some(Value::Null) => "undefined".into(),
        Some(o) => o.to_string(),
    }
}
fn e(err: impl std::fmt::Display) -> String {
    err.to_string()
}

const TEXT_EXT: [&str; 26] = ["txt", "md", "markdown", "csv", "tsv", "json", "log", "xml", "yml", "yaml", "tex", "srt", "ts", "tsx", "js", "jsx", "py", "java", "c", "h", "cpp", "css", "html", "sh", "ini", "conf"];

fn read(ctx: &Ctx, file: &str) -> Result<LoadedPage, String> {
    ctx.vault.read_page(file, true).map_err(e)
}

fn section_paths(ctx: &mut Ctx) -> Vec<String> {
    let tree = ctx.vault.read_tree();
    tree.notebooks.iter().flat_map(|nb| flatten_sections(&nb.sections, "").into_iter().map(|(s, _)| s.path.clone()).collect::<Vec<_>>()).collect()
}

fn require_section(ctx: &mut Ctx, raw: &str) -> Result<String, String> {
    let known = section_paths(ctx);
    if known.iter().any(|k| k == raw) {
        return Ok(raw.to_string());
    }
    let inside: Vec<&String> = known.iter().filter(|p| p.starts_with(&format!("{raw}/"))).collect();
    if !inside.is_empty() {
        return Err(format!(
            "„{raw}“ ist ein Notizbuch, kein Abschnitt — eine Seite dort wäre im Fenster unsichtbar. Abschnitte darin: {}. Oder lege mit create_section einen neuen an.",
            inside.iter().map(|s| s.as_str()).collect::<Vec<_>>().join(", ")
        ));
    }
    Err(format!(
        "„{raw}“ ist kein Abschnitt. Bekannt sind: {}. Neue legst du mit create_section an, ein neues Notizbuch mit create_notebook.",
        if known.is_empty() { "(keiner)".to_string() } else { known.join(", ") }
    ))
}

fn element_of(h: &PageHandles, handle: &str) -> Result<PageElement, String> {
    h.element(handle).cloned().ok_or_else(|| format!("Kein Element „{handle}“ auf dieser Seite. read_page zeigt die gültigen Kürzel."))
}

/* ---------- Handschrift (main/ai/ink.ts) ---------- */

const MAX_NEW_PER_CALL: usize = 12;
const PROMPT_TEXT: &str = "Auf dem Bild ist ein Ausschnitt einer handschriftlichen Notiz, nur die Tinte, ohne Hintergrund.\nGib den Inhalt wieder. Halte dich genau an folgendes Format, ohne weitere Worte:\nErste Zeile: TEXT   wenn es lesbare Schrift ist,\n             ZEICHNUNG   wenn es eine Skizze, ein Diagramm oder ein Bild ist.\nDanach: bei TEXT die abgeschriebenen Worte, Zeilenumbrüche beibehalten.\n        bei ZEICHNUNG ein bis zwei Sätze, was zu sehen ist.\nRate nicht: was du nicht entziffern kannst, schreibst du als […].";

pub fn parse_transcript(raw: &str) -> (String, String) {
    let trimmed = raw.trim();
    let mut it = trimmed.splitn(2, '\n');
    let first = it.next().unwrap_or("").trim().to_uppercase();
    let rest = it.next().unwrap_or("").trim().to_string();
    if first.starts_with("ZEICHNUNG") || first.starts_with("DRAWING") {
        return ("drawing".into(), if rest.is_empty() { trimmed.to_string() } else { rest });
    }
    if first.starts_with("TEXT") {
        return ("text".into(), rest);
    }
    ("text".into(), trimmed.to_string())
}

fn ensure_transcripts(ctx: &Ctx, file: &str, page: &Page, only: Option<&[String]>) -> Result<(Vec<InkTranscript>, Vec<String>), String> {
    let model = ctx.profile.vision_model.clone().filter(|m| !m.is_empty()).unwrap_or_else(|| ctx.profile.model.clone());
    let job = Transcriber { vault: ctx.vault, bridge: ctx.bridge, cancel: ctx.cancel, provider: Provider::for_profile(ctx.profile), model };
    job.run(file, page, only, MAX_NEW_PER_CALL)
}

/// Schreibt Tintenblöcke ab — für den Assistenten wie für die Abschrift im Hintergrund.
pub struct Transcriber<'a> {
    pub vault: &'a Vault,
    pub bridge: &'a Bridge,
    pub cancel: &'a Cancel,
    pub provider: Provider,
    pub model: String,
}

impl Transcriber<'_> {
    /// Höchstens `max_new` neue Blöcke; was schon abgeschrieben ist, kommt aus dem Sidecar.
    /// Der zweite Wert sind die Kürzel, die noch ausstehen.
    pub fn run(&self, file: &str, page: &Page, only: Option<&[String]>, max_new: usize) -> Result<(Vec<InkTranscript>, Vec<String>), String> {
        let blocks = group_ink(&page.strokes);
        let cache = self.vault.read_ink(file);
        let wanted: Vec<_> = blocks.iter().filter(|b| only.map(|o| o.is_empty() || o.contains(&b.handle)).unwrap_or(true)).collect();
        let mut result = Vec::new();
        let mut fresh: Vec<InkTranscript> = Vec::new();
        let mut deferred = Vec::new();
        for b in wanted {
            if let Some(hit) = cache.blocks.iter().find(|t| t.hash == b.hash) {
                let mut t = hit.clone();
                t.handle = b.handle.clone();
                t.bbox = b.bbox;
                result.push(t);
                continue;
            }
            if self.cancel.load(Ordering::Relaxed) || fresh.len() >= max_new {
                deferred.push(b.handle.clone());
                continue;
            }
            let image = self.bridge.raster(file, Some(b.bbox), true, Some(900.0))?;
            let mut msg = ChatMessage::new(Role::User, PROMPT_TEXT);
            msg.images.push(ChatImage { data: image, mime: "image/png".into() });
            let answer = self.provider.chat(&self.model, &[msg], &[], self.cancel, &mut |_| {})?;
            let (kind, text) = parse_transcript(&answer.content);
            let entry = InkTranscript { handle: b.handle.clone(), hash: b.hash.clone(), bbox: b.bbox, kind, text, model: self.model.clone(), at: chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true) };
            result.push(entry.clone());
            fresh.push(entry);
        }
        if !fresh.is_empty() {
            let live: Vec<&String> = blocks.iter().map(|b| &b.hash).collect();
            let mut kept: Vec<InkTranscript> = cache.blocks.into_iter().filter(|b| live.contains(&&b.hash) && !fresh.iter().any(|f| f.hash == b.hash)).collect();
            kept.extend(fresh);
            self.vault.write_ink(file, &InkCache { v: 1, blocks: kept }).map_err(e)?;
        }
        Ok((result, deferred))
    }
}

/* ---------- Ändern ---------- */

/// Über das Fenster, wenn die Seite offen ist (Undo-Schritt), sonst direkt auf die Platte.
fn apply_to_page(ctx: &Ctx, file: &str, loaded: &LoadedPage, ops: Vec<Op>, label: String) -> Result<bool, String> {
    if ops.iter().any(is_destructive) {
        let ids: Vec<String> = ops
            .iter()
            .filter_map(|o| match o {
                Op::UpdEl { after, .. } => Some(after.id().to_string()),
                Op::DelEl(el) => Some(el.id().to_string()),
                _ => None,
            })
            .collect();
        let ok = ctx.bridge.confirm(file, &loaded.page.title, describe_ops(&loaded.page, &ops), text_diffs(&loaded.page, &ops), ids)?;
        if ctx.aborted() {
            return Err("Abgebrochen.".into());
        }
        if !ok {
            return Err("Der Benutzer hat diese Änderung abgelehnt. Nicht noch einmal versuchen — frag nach, was er stattdessen möchte.".into());
        }
    }
    // Der Stand vor der KI-Änderung bleibt im Verlauf.
    ctx.vault.keep_version(file, &loaded.page).map_err(e)?;
    let applied = ctx.bridge.edit_open_page(file, ops.clone(), false)?;
    if !applied {
        let mut w = Vec::new();
        ctx.vault.write_page(file, &apply_ops(&loaded.page, &ops), Some(loaded.mtime_ms), &mut w).map_err(e)?;
    }
    ctx.record(Change::Ops { file: file.into(), ops, label });
    Ok(applied)
}

const CLOSED_NOTE: &str = "\n(Die Seite war nicht geöffnet und wurde direkt gespeichert; zurücknehmen lässt sich das über „Änderungen zurücknehmen“ im Panel.)";

/* ---------- Ansehen ---------- */

const MAX_VIEWS_PER_CALL: usize = 4;
const MAX_DIRECT_BYTES: usize = 2_500_000;

fn region_handles(raw: Option<&Value>) -> Vec<String> {
    let is_handle = |v: &Value| v.as_str().map(|s| {
        let s = s.trim();
        let letters = s.trim_end_matches(|c: char| c.is_ascii_digit());
        !letters.is_empty() && letters.len() < s.len() && letters.chars().all(|c| c.is_ascii_alphabetic())
    }).unwrap_or(false);
    match raw {
        Some(v @ Value::String(_)) if is_handle(v) => vec![v.as_str().unwrap().trim().to_string()],
        Some(Value::Array(a)) if !a.is_empty() && a.iter().all(is_handle) => a.iter().map(|v| v.as_str().unwrap().trim().to_string()).collect(),
        _ => vec![],
    }
}

fn resolve_region(raw: Option<&Value>, page: &Page) -> Result<Option<Bbox>, String> {
    let Some(raw) = raw else { return Ok(None) };
    let nums: Vec<f64> = match raw {
        Value::Array(a) => a.iter().map(|v| num(Some(v), f64::NAN)).collect(),
        Value::String(s) => s.split(|c: char| c == ',' || c.is_whitespace()).filter(|t| !t.is_empty()).map(|t| t.parse().unwrap_or(f64::NAN)).collect(),
        Value::Null => return Ok(None),
        _ => vec![],
    };
    if nums.len() == 4 && nums.iter().all(|n| n.is_finite()) {
        return Ok(Some([nums[0], nums[1], nums[2], nums[3]]));
    }
    let Some(s) = raw.as_str().map(|s| s.trim()).filter(|s| !s.is_empty()) else { return Ok(None) };
    let h = page_handles(page);
    if let Some(b) = h.ink_block(s) {
        return Ok(Some(b.bbox));
    }
    if let Some(el) = h.element(s) {
        let (w, hh) = element_box(el);
        return Ok(Some([el.x(), el.y(), el.x() + w, el.y() + hh]));
    }
    Err(format!("„{}“ ist weder ein bekanntes Kürzel noch ein Kasten \"x0,y0,x1,y1\".", js(Some(raw))))
}

fn direct_image(ctx: &Ctx, file: &str, page: &Page, handle: &str) -> Option<ChatImage> {
    let h = page_handles(page);
    let PageElement::Image(img) = h.element(handle)? else { return None };
    let mime = match ext_of(&img.asset).as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "bmp" => "image/bmp",
        _ => return None,
    };
    let bytes = ctx.vault.read_asset(&section_of(file), &img.asset).ok()?;
    if bytes.len() > MAX_DIRECT_BYTES {
        return None;
    }
    Some(ChatImage { data: base64::engine::general_purpose::STANDARD.encode(bytes), mime: mime.into() })
}

/* ---------- Beschreibungen ---------- */

fn spec(name: &'static str, description: &str, parameters: Value) -> ToolSpec {
    ToolSpec { name, description: description.to_string(), parameters }
}

pub fn specs() -> Vec<ToolSpec> {
    vec![
        spec("read_context", "Sagt dir, was der Benutzer gerade vor sich hat: welche Seite offen ist, welchen Ausschnitt der Seite er sieht, was er ausgewählt hat und welches Werkzeug aktiv ist. Nimm es, wenn die Frage sich auf „hier“, „das da“, „was ich sehe“ oder „das Ausgewählte“ bezieht — sonst rätst du, welche Stelle gemeint ist.", json!({"type": "object", "properties": {}})),
        spec("search_notes", "Durchsucht alle Notizen (Titel und Text, inklusive transkribierter Handschrift). Mehrere Wörter in beliebiger Reihenfolge, Umlaute und kleine Tippfehler werden toleriert, die besten Treffer kommen zuerst. Erster Anlaufpunkt, wenn unklar ist, wo etwas steht. Findet es nichts, versuch es mit einem anderen Wort (Synonym, Oberbegriff).", json!({"type": "object", "properties": {"query": {"type": "string", "description": "Suchwörter."}, "scope": {"type": "string", "description": "Optional: nur in diesem Notizbuch/Abschnitt (Pfad-Anfang)."}, "limit": {"type": "number", "description": "Höchstzahl an Treffern, Standard 10."}}, "required": ["query"]})),
        spec("recent_pages", "Die zuletzt geänderten Seiten, neueste zuerst. Für Fragen wie „woran habe ich diese Woche gearbeitet“ oder um ohne Suchbegriff einen Einstieg zu finden.", json!({"type": "object", "properties": {"limit": {"type": "number", "description": "Höchstzahl, Standard 10."}}})),
        spec("list_pages", "Listet Notizbücher, Abschnitte und Seiten auf. Ohne Argument den ganzen Baum, mit `section` nur diesen Abschnitt. Nützlich, um sich zu orientieren, bevor man Seiten liest.", json!({"type": "object", "properties": {"section": {"type": "string", "description": "Pfad eines Abschnitts, z. B. \"Mathe/Analysis\"."}}})),
        spec("read_page", "Liest eine Seite als kompakte Textübersicht: alle Elemente mit Kürzel (t1, tb2, s3 …), Position und Inhalt, dazu die Tintenblöcke (ink1, ink2 …). Die Kürzel sind stabil und werden für edit_page, read_ink und view_page gebraucht. Handschrift steht hier nur, soweit sie schon transkribiert wurde — sonst read_ink oder view_page nutzen.", json!({"type": "object", "properties": {"file": {"type": "string", "description": "Pfad der Seite, z. B. \"Mathe/Analysis/Ableitungen.page.json\"."}}, "required": ["file"]})),
        spec("read_pages", "Liest mehrere Seiten in EINEM Aufruf als kompakte Textübersicht — für Zusammenfassungen ganzer Abschnitte, Vergleiche oder Lernzettel. Entweder `files` (Liste) oder `section` (alle Seiten eines Abschnitts, mit Unterabschnitten). Höchstens 12 Seiten; bei mehr in Runden lesen. Für die Details einer einzelnen Seite danach read_page.", json!({"type": "object", "properties": {"files": {"type": "array", "items": {"type": "string"}, "description": "Pfade der Seiten."}, "section": {"type": "string", "description": "Pfad eines Abschnitts."}, "offset": {"type": "number", "description": "Bei section: ab der wievielten Seite (für weitere Runden)."}}})),
        spec("read_ink", "Liest handschriftliche Tintenblöcke einer Seite als Text. Blöcke, die noch nicht transkribiert sind, werden dabei einmalig durch das Vision-Modell geschickt und das Ergebnis gemerkt — ein zweiter Aufruf ist deshalb billig. Ohne `ids` werden alle Blöcke der Seite gelesen.", json!({"type": "object", "properties": {"file": {"type": "string", "description": "Pfad der Seite."}, "ids": {"type": "array", "items": {"type": "string"}, "description": "Kürzel der gewünschten Blöcke, z. B. [\"ink1\",\"ink3\"]."}}, "required": ["file"]})),
        spec("view_page", "Rendert eine Seite oder einen Ausschnitt als Bild und zeigt es dir. Nimm es, wenn es aufs Aussehen ankommt (Skizze, Diagramm, Formel, Anordnung) und immer dann, wenn der Inhalt in einem Bild oder auf einer PDF-Seite steckt — dann region auf dessen Kürzel setzen, also region=\"img1\". Ein Ausschnitt ist schärfer und billiger als die ganze Seite. Reiner Text steht schon in read_page, Handschrift billiger in read_ink.", json!({"type": "object", "properties": {"file": {"type": "string", "description": "Pfad der Seite."}, "region": {"type": "string", "description": "Kürzel eines Elements oder Tintenblocks (z. B. \"img1\"), mehrere als Liste ([\"img1\",\"img2\"]) — dann kommen alle in einer Antwort zurück, höchstens vier. Auch möglich: vier Zahlen als \"x0,y0,x1,y1\" in Seitenkoordinaten. Ohne Angabe die ganze Seite."}}, "required": ["file"]})),
        spec("read_pdf", "Liest den Text einer eingefügten PDF-Seite — die Textebene des Dokuments, nicht ein Bild. Immer das hier vor view_page nehmen, wenn im Digest ein pdf-Element steht: es ist genauer und viel billiger. Nur wenn nichts zurückkommt, ist die PDF ein Scan und muss angesehen werden. Mit `pages` liest du zusätzliche Seiten des Dokuments.", json!({"type": "object", "properties": {"file": {"type": "string", "description": "Pfad der Notizseite."}, "id": {"type": "string", "description": "Kürzel des PDF-Elements, z. B. \"pdf1\"."}, "pages": {"type": "string", "description": "Optionaler Bereich im Dokument, z. B. \"7-9\". Ohne Angabe die eingefügte Seite."}}, "required": ["file", "id"]})),
        spec("read_attachment", "Liest eine an die Seite angehängte Datei (Kürzel f1, f2 …) als Text: Textformate (.txt, .md, .csv, .json, Quelltext) und Office-Dateien — Word und .odt werden zu Absätzen, PowerPoint und .odp zu Folien samt Notizen, Excel und .ods zu Zeilen. Für PDF gibt es read_pdf, für Bilder view_page.", json!({"type": "object", "properties": {"file": {"type": "string", "description": "Pfad der Notizseite."}, "id": {"type": "string", "description": "Kürzel der Anlage, z. B. \"f1\"."}}, "required": ["file", "id"]})),
        spec("list_tasks", "Listet Aufgaben (Kästchen) und andere markierte Zeilen (Wichtig, Frage, Idee, Definition) aus allen Notizen. Für „was steht noch an?“, „welche offenen Fragen habe ich?“ und vor set_task. Jede Zeile trägt eine ref, mit der set_task sie abhakt.", json!({"type": "object", "properties": {"status": {"type": "string", "enum": ["open", "done", "all"], "description": "Nur für Aufgaben: offene (Standard), erledigte oder alle."}, "tag": {"type": "string", "enum": ["todo", "important", "question", "idea", "definition", "any"], "description": "Welche Markierung. Standard: todo (Aufgaben)."}, "scope": {"type": "string", "description": "Optional: nur in diesem Notizbuch/Abschnitt (Pfad-Anfang) oder auf dieser Seite."}}})),
        spec("edit_page", "Ändert eine Seite. Alle Änderungen eines Aufrufs werden gemeinsam angewendet und lassen sich mit einem einzigen Strg+Z zurücknehmen — also lieber eine Liste schicken als mehrere Aufrufe. Elemente werden über ihre Kürzel aus read_page angesprochen. Vor dem Ändern immer erst read_page aufrufen, sonst stimmen die Kürzel nicht.\nMögliche Einträge in `ops`:\n  {\"op\":\"add_text\",\"text\":\"...\"}  — ohne x/y landet der Block unter dem bisherigen Inhalt.\n        Mit \"x\",\"y\" an eine feste Stelle, \"w\" setzt die Breite (Standard 380).\n        Der Text darf #, ##, -, 1., **fett** und Aufgaben „[ ] …“ enthalten.\n  {\"op\":\"set_text\",\"id\":\"t1\",\"text\":\"...\"}\n  {\"op\":\"move\",\"id\":\"t1\",\"x\":100,\"y\":200}  — auch für Tintenblöcke (ink1 …)\n  {\"op\":\"delete\",\"id\":\"t1\"}  — geht auch für Handschrift: {\"op\":\"delete\",\"id\":\"ink1\"}\n  {\"op\":\"add_table\",\"rows\":[[\"a\",\"b\"],[\"c\",\"d\"]]}  — erste Zeile ist die Kopfzeile\n  {\"op\":\"set_cell\",\"id\":\"tb1\",\"row\":0,\"col\":1,\"text\":\"...\"}  — 0-basiert\n  {\"op\":\"add_shape\",\"w\":160,\"h\":100,\"shape\":\"rect\"}  — rect, rounded, ellipse, triangle,\n        diamond, line, arrow", json!({"type": "object", "properties": {"file": {"type": "string", "description": "Pfad der Seite."}, "ops": {"type": "array", "items": {"type": "object"}, "description": "Liste der Änderungen, siehe Beschreibung."}}, "required": ["file", "ops"]})),
        spec("set_task", "Hakt Aufgaben ab oder öffnet sie wieder. `refs` kommen aus list_tasks. Mehrere auf einmal sind ein einziger Aufruf.", json!({"type": "object", "properties": {"refs": {"type": "array", "items": {"type": "string"}, "description": "Kennungen aus list_tasks."}, "done": {"type": "boolean", "description": "true = erledigt (Standard), false = wieder offen."}}, "required": ["refs"]})),
        spec("convert_ink", "Wandelt Handschrift in getippten Text um: liest die Tintenblöcke (wie read_ink) und setzt den Text als Textblock auf die Seite. mode \"beside\" (Standard) stellt ihn rechts neben die Tinte, \"below\" darunter, \"replace\" ersetzt die Tinte durch den Text (die Striche werden gelöscht, Strg+Z holt sie zurück). Zeichnungen bleiben unangetastet. Ohne `ids` alle Blöcke der Seite — ist Handschrift ausgewählt, nimm deren Blöcke. `tidy`: true glättet den Text (Rechtschreibung, Satzzeichen, Aufzählungen) statt ihn wörtlich zu übernehmen; dann gibst du die geglätteten Texte selbst in `texts` mit (gleiche Reihenfolge wie ids).", json!({"type": "object", "properties": {"file": {"type": "string", "description": "Pfad der Seite."}, "ids": {"type": "array", "items": {"type": "string"}, "description": "Tintenblöcke, z. B. [\"ink1\",\"ink2\"]."}, "mode": {"type": "string", "enum": ["beside", "below", "replace"], "description": "Wohin der Text kommt."}, "texts": {"type": "array", "items": {"type": "string"}, "description": "Optional: eigene (geglättete) Fassung je Block statt der wörtlichen Abschrift."}}, "required": ["file"]})),
        spec("edit_attachment", "Schreibt eine angehängte Textdatei neu — der übergebene Text ersetzt ihren ganzen Inhalt. Vorher read_attachment, sonst überschreibst du, was du nicht kennst. Die alte Fassung bleibt als Datei im Vault liegen, weil Anlagen über ihren Inhalt benannt sind.", json!({"type": "object", "properties": {"file": {"type": "string", "description": "Pfad der Notizseite."}, "id": {"type": "string", "description": "Kürzel der Anlage, z. B. \"f1\"."}, "text": {"type": "string", "description": "Der vollständige neue Inhalt."}}, "required": ["file", "id", "text"]})),
        spec("edit_office", "Ändert eine angehängte Office-Datei (.docx, .pptx, .xlsx sowie .odt, .ods, .odp), ohne sie neu zu bauen: `replace` tauscht Textstellen aus, `append` hängt bei einem Textdokument Absätze und bei einer Tabelle eine Zeile ans Ende. Immer erst read_attachment — du musst den Wortlaut kennen, den du ersetzt, und er muss exakt stimmen. Formatierung, Bilder und Layout bleiben unberührt; die ersetzte Stelle übernimmt die Schrift der Stelle, an der sie beginnt.", json!({"type": "object", "properties": {"file": {"type": "string", "description": "Pfad der Notizseite."}, "id": {"type": "string", "description": "Kürzel der Anlage, z. B. \"f1\"."}, "replace": {"type": "array", "items": {"type": "object"}, "description": "Liste von {\"find\":\"alter Wortlaut\",\"replace\":\"neuer Wortlaut\"}."}, "append": {"type": "string", "description": "Bei .docx/.odt: Text, der als Absätze ans Ende kommt (je Zeile einer). Bei .xlsx/.ods: EINE neue Zeile ans Ende der Tabelle, Zellen mit | getrennt — genau so, wie read_attachment sie zeigt, z. B. \"Anna | 1 | Anmerkung\"."}}, "required": ["file", "id"]})),
        spec("create_page", "Legt eine neue Seite in einem **Abschnitt** an — nicht in einem Notizbuch, dort wäre sie unsichtbar. Welche Abschnitte es gibt, sagt list_pages; fehlt der passende, erst create_section. Gib den Inhalt gleich als `text` mit, dann steht die Seite in einem Zug da.", json!({"type": "object", "properties": {"section": {"type": "string", "description": "Pfad des Abschnitts, z. B. \"Mathe/Analysis\"."}, "title": {"type": "string", "description": "Titel der Seite."}, "text": {"type": "string", "description": "Erster Textblock der Seite. Darf #, ##, -, 1. und **fett** enthalten. Weglassen für eine leere Seite."}}, "required": ["section", "title"]})),
        spec("create_section", "Legt einen Abschnitt in einem Notizbuch an — oder einen Unterabschnitt, wenn `parent` ein Abschnitt ist. Erst darin können Seiten liegen.", json!({"type": "object", "properties": {"parent": {"type": "string", "description": "Pfad des Notizbuchs oder Abschnitts."}, "name": {"type": "string", "description": "Name des Abschnitts."}}, "required": ["parent", "name"]})),
        spec("create_notebook", "Legt ein neues Notizbuch an. Seiten passen nicht direkt hinein — dafür braucht es darin mindestens einen Abschnitt (create_section). Ist mehr als ein Speicherort eingerichtet, den gewünschten mit `space` nennen.", json!({"type": "object", "properties": {"name": {"type": "string", "description": "Name des Notizbuchs."}, "space": {"type": "string", "description": "Name des Speicherorts, z. B. „Nextcloud“. Ohne Angabe der erste erreichbare."}}, "required": ["name"]})),
        spec("rename_page", "Benennt eine Seite um. Der Dateipfad ändert sich dabei mit.", json!({"type": "object", "properties": {"file": {"type": "string", "description": "Pfad der Seite."}, "title": {"type": "string", "description": "Neuer Titel."}}, "required": ["file", "title"]})),
        spec("move_page", "Verschiebt eine Seite in einen anderen Abschnitt; ihre Anlagen ziehen mit um.", json!({"type": "object", "properties": {"file": {"type": "string", "description": "Pfad der Seite."}, "section": {"type": "string", "description": "Zielabschnitt."}}, "required": ["file", "section"]})),
        spec("trash_page", "Verschiebt eine Seite in den Papierkorb des Vaults (.trash). Nur mit confirm=true, und nur, wenn der Benutzer genau diese Seite ausdrücklich weghaben will — nie „zum Aufräumen“ von dir aus.", json!({"type": "object", "properties": {"file": {"type": "string", "description": "Pfad der Seite."}, "confirm": {"type": "boolean", "description": "Muss true sein."}}, "required": ["file", "confirm"]})),
        spec("open_page", "Öffnet eine Seite im Fenster, sodass der Benutzer sie vor sich hat. Nimm es, wenn er sagt „zeig mir …“ oder wenn du gerade etwas auf einer anderen Seite angelegt hast.", json!({"type": "object", "properties": {"file": {"type": "string", "description": "Pfad der Seite."}}, "required": ["file"]})),
        spec("open_attachment", "Öffnet eine Anlage im Standardprogramm des Rechners — für alles, was sich hier nicht lesen lässt (Videos, Bildbearbeitung, alte .doc/.ppt). Das Programm läuft danach unabhängig weiter; du kannst es weder steuern noch wieder schliessen. Sag ihm das dazu, statt zu tun, als hättest du die Datei „geöffnet und bearbeitet“.", json!({"type": "object", "properties": {"file": {"type": "string", "description": "Pfad der Notizseite."}, "id": {"type": "string", "description": "Kürzel der Anlage."}}, "required": ["file", "id"]})),
    ]
}

/// Kurzer Text fürs Panel; None = unbekanntes Werkzeug.
pub fn describe(name: &str, a: &Args) -> Option<String> {
    let q = |k: &str| opt_str(a, k).unwrap_or_default();
    Some(match name {
        "read_context" => "sieht nach, wo du gerade bist".into(),
        "search_notes" => format!("sucht nach „{}“", q("query")),
        "recent_pages" => "sieht nach, was zuletzt geändert wurde".into(),
        "list_pages" => match opt_str(a, "section") {
            Some(s) => format!("listet „{s}“ auf"),
            None => "sieht sich den Notizbuch-Baum an".into(),
        },
        "read_page" => format!("liest „{}“", base_name(a, "file")),
        "read_pages" => match opt_str(a, "section") {
            Some(s) => format!("liest den Abschnitt „{}“", s.rsplit('/').next().unwrap_or("")),
            None => format!("liest {} Seiten", a.get("files").and_then(|f| f.as_array()).map(|f| f.len()).unwrap_or(0)),
        },
        "read_ink" => format!("entziffert Handschrift in „{}“", base_name(a, "file")),
        "view_page" => match a.get("region").and_then(|r| r.as_str()).map(|s| s.trim()).filter(|s| !s.is_empty()) {
            Some(r) => format!("sieht sich {r} in „{}“ an", base_name(a, "file")),
            None => format!("sieht sich „{}“ an", base_name(a, "file")),
        },
        "read_pdf" => format!("liest {} als Text", opt_str(a, "id").unwrap_or_else(|| "die PDF".into())),
        "read_attachment" => format!("öffnet Anlage {}", q("id")),
        "list_tasks" => if opt_str(a, "tag").map(|t| t != "todo").unwrap_or(false) { "sieht markierte Zeilen durch".into() } else { "sieht die Aufgaben durch".into() },
        "edit_page" => format!("ändert „{}“ ({})", base_name(a, "file"), a.get("ops").and_then(|o| o.as_array()).map(|o| o.len()).unwrap_or(0)),
        "set_task" => {
            let n = a.get("refs").and_then(|r| r.as_array()).map(|r| r.len()).unwrap_or(0);
            if a.get("done") == Some(&Value::Bool(false)) { format!("öffnet {n} Aufgabe(n) wieder") } else { format!("hakt {n} Aufgabe(n) ab") }
        }
        "convert_ink" => format!("wandelt Handschrift in „{}“ in Text um", base_name(a, "file")),
        "edit_attachment" => format!("schreibt Anlage {} neu", q("id")),
        "edit_office" => format!("ändert Office-Datei {}", q("id")),
        "create_page" => format!("legt „{}“ an", opt_str(a, "title").unwrap_or_else(|| "Seite".into())),
        "create_section" => format!("legt Abschnitt „{}“ an", q("name")),
        "create_notebook" => format!("legt Notizbuch „{}“ an", q("name")),
        "rename_page" => format!("benennt in „{}“ um", q("title")),
        "move_page" => format!("verschiebt nach „{}“", q("section")),
        "trash_page" => format!("legt „{}“ in den Papierkorb", base_name(a, "file")),
        "open_page" => format!("öffnet „{}“", base_name(a, "file")),
        "open_attachment" => format!("öffnet {} im Standardprogramm", opt_str(a, "id").unwrap_or_else(|| "die Anlage".into())),
        _ => return None,
    })
}

pub fn run(name: &str, a: &Args, ctx: &mut Ctx) -> R {
    match name {
        "read_context" => read_context(ctx),
        "search_notes" => search_notes(a, ctx),
        "recent_pages" => recent_pages(a, ctx),
        "list_pages" => list_pages(a, ctx),
        "read_page" => read_page(a, ctx),
        "read_pages" => read_pages(a, ctx),
        "read_ink" => read_ink(a, ctx),
        "view_page" => view_page(a, ctx),
        "read_pdf" => read_pdf(a, ctx),
        "read_attachment" => read_attachment(a, ctx),
        "list_tasks" => list_tasks(a, ctx),
        "edit_page" => edit_page(a, ctx),
        "set_task" => set_task(a, ctx),
        "convert_ink" => convert_ink(a, ctx),
        "edit_attachment" => edit_attachment(a, ctx),
        "edit_office" => edit_office(a, ctx),
        "create_page" => create_page(a, ctx),
        "create_section" => create_section(a, ctx),
        "create_notebook" => create_notebook(a, ctx),
        "rename_page" => rename_page(a, ctx),
        "move_page" => move_page(a, ctx),
        "trash_page" => trash_page(a, ctx),
        "open_page" => open_page(a, ctx),
        "open_attachment" => open_attachment(a, ctx),
        _ => Err(format!("Es gibt kein Werkzeug „{name}“.")),
    }
}

/* ---------- Lesen ---------- */

fn read_context(ctx: &mut Ctx) -> R {
    let info = ctx.bridge.context()?;
    let Some(file) = info.file.clone() else { return Ok(ToolResult::text("Gerade ist keine Seite geöffnet.")) };
    let mut lines = vec![
        format!("offen: {file}  („{}“, {})", info.title.clone().unwrap_or_default(), location_of(&file)),
        format!("werkzeug: {}   zoom: {} %", info.tool, pn_core::ai::js_round(info.zoom * 100.0)),
    ];
    if let Some([x0, y0, x1, y1]) = info.visible {
        lines.push(format!("sichtbarer Ausschnitt: {x0},{y0},{x1},{y1} — genau so an view_page als region übergebbar, um zu sehen, was er sieht."));
    }
    if !info.selection.is_empty() || info.selected_strokes > 0 {
        let mut parts = Vec::new();
        if !info.selection.is_empty() {
            parts.push(info.selection.join(", "));
        }
        if info.selected_strokes > 0 {
            parts.push(format!("{} Striche", info.selected_strokes));
        }
        lines.push(format!("ausgewählt: {}", parts.join(" + ")));
    } else {
        lines.push("ausgewählt: nichts".into());
    }
    if let Some(ed) = info.editing {
        lines.push(format!("schreibt gerade in: {ed}"));
    }
    Ok(ToolResult::text(lines.join("\n")))
}

fn search_notes(a: &Args, ctx: &mut Ctx) -> R {
    let query = str_arg(a, "query")?;
    let limit = opt_num(a, "limit").unwrap_or(10.0).min(25.0).max(1.0) as usize;
    let tree = ctx.vault.read_tree();
    let hits = ctx.search.search(ctx.vault, &tree, &query, opt_str(a, "scope").as_deref(), Some(limit));
    if hits.is_empty() {
        return Ok(ToolResult::text(format!("Keine Treffer für „{query}“.")));
    }
    Ok(ToolResult::text(
        hits.iter()
            .map(|h| format!("- {}\n  {} / {} — „{}“{}", h.file, h.notebook, h.section, h.title, if h.snippet.is_empty() { String::new() } else { format!("\n  …{}…", h.snippet) }))
            .collect::<Vec<_>>()
            .join("\n"),
    ))
}

fn recent_pages(a: &Args, ctx: &mut Ctx) -> R {
    let limit = opt_num(a, "limit").unwrap_or(10.0).min(30.0).max(0.0) as usize;
    let tree = ctx.vault.read_tree();
    let mut pages: Vec<(f64, String, String, String)> = Vec::new();
    for nb in &tree.notebooks {
        for (sec, trail) in flatten_sections(&nb.sections, "") {
            for p in &sec.pages {
                pages.push((p.modified, p.file.clone(), p.title.clone(), format!("{} / {trail}", nb.name)));
            }
        }
    }
    if pages.is_empty() {
        return Ok(ToolResult::text("Der Vault ist leer."));
    }
    pages.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
    Ok(ToolResult::text(
        pages
            .iter()
            .take(limit)
            .map(|(m, f, t, w)| {
                let d = chrono::DateTime::from_timestamp_millis(*m as i64).map(|d| d.format("%Y-%m-%d %H:%M").to_string()).unwrap_or_default();
                format!("- {d}  {f}\n  „{t}“ — {w}")
            })
            .collect::<Vec<_>>()
            .join("\n"),
    ))
}

fn list_pages(a: &Args, ctx: &mut Ctx) -> R {
    let tree = ctx.vault.read_tree();
    let filter = opt_str(a, "section");
    let mut lines = Vec::new();
    for nb in &tree.notebooks {
        let secs: Vec<_> = flatten_sections(&nb.sections, "")
            .into_iter()
            .filter(|(s, _)| filter.as_ref().map(|f| &s.path == f || s.path.starts_with(&format!("{f}/"))).unwrap_or(true))
            .collect();
        if filter.is_some() && secs.is_empty() {
            continue;
        }
        if filter.is_none() {
            lines.push(format!("# {}  (Speicherort „{}“, {})", nb.name, nb.space_name, nb.path));
        }
        for (s, trail) in secs {
            lines.push(format!("## {trail}  ({})  — {} Seiten", s.path, s.pages.len()));
            for p in &s.pages {
                lines.push(format!("   {}", p.file));
            }
        }
    }
    if lines.is_empty() {
        return Ok(ToolResult::text(match filter {
            Some(f) => format!("Abschnitt „{f}“ nicht gefunden."),
            None => "Vault ist leer.".into(),
        }));
    }
    Ok(ToolResult::text(lines.join("\n")))
}

fn digest_of(ctx: &Ctx, file: &str, page: &Page) -> String {
    let ink = cached_transcripts(page, &ctx.vault.read_ink(file));
    let loc = location_of(file);
    page_digest(page, &DigestOptions { file, location: Some(&loc), ink_text: Some(&ink), max_chars: None })
}

fn read_page(a: &Args, ctx: &mut Ctx) -> R {
    let file = page_file(a)?;
    let loaded = read(ctx, &file)?;
    Ok(ToolResult::text(digest_of(ctx, &file, &loaded.page)))
}

const READ_PAGES_BUDGET: usize = 7000;
const READ_PAGES_MAX: usize = 12;

fn read_pages(a: &Args, ctx: &mut Ctx) -> R {
    let mut files: Vec<String> = str_list(a, "files").unwrap_or_default().iter().map(|f| page_file_raw(f)).collect();
    let mut total = files.len();
    let offset = opt_num(a, "offset").unwrap_or(0.0).max(0.0).floor() as usize;
    let section = opt_str(a, "section");
    if files.is_empty() {
        if let Some(sec) = &section {
            let tree = ctx.vault.read_tree();
            let all: Vec<String> = tree
                .notebooks
                .iter()
                .flat_map(|nb| flatten_sections(&nb.sections, "").into_iter().filter(|(s, _)| &s.path == sec || s.path.starts_with(&format!("{sec}/"))).flat_map(|(s, _)| s.pages.iter().map(|p| p.file.clone()).collect::<Vec<_>>()).collect::<Vec<_>>())
                .collect();
            if all.is_empty() {
                return Err(format!("Im Abschnitt „{sec}“ gibt es keine Seiten (oder den Abschnitt nicht)."));
            }
            total = all.len();
            files = all.into_iter().skip(offset).take(READ_PAGES_MAX).collect();
        }
    }
    if files.is_empty() {
        return Err("Gib `files` oder `section` an.".into());
    }
    let batch: Vec<String> = files.into_iter().take(READ_PAGES_MAX).collect();
    let per = READ_PAGES_BUDGET / batch.len();
    let parts: Vec<String> = batch
        .iter()
        .map(|f| match ctx.vault.read_page(f, true) {
            Ok(l) => {
                let d = digest_of(ctx, f, &l.page);
                if d.chars().count() > per { format!("{}\n… (gekürzt — Details mit read_page)", d.chars().take(per).collect::<String>()) } else { d }
            }
            Err(err) => format!("{f}: nicht lesbar ({err})"),
        })
        .collect();
    let shown = if section.is_some() { offset + batch.len() } else { batch.len() };
    let more = if total > shown { format!("\n\n({} weitere Seiten — nächste Runde mit offset={shown}.)", total - shown) } else { String::new() };
    Ok(ToolResult::text(parts.join("\n\n════════\n\n") + &more))
}

fn read_ink(a: &Args, ctx: &mut Ctx) -> R {
    let file = page_file(a)?;
    let ids = str_list(a, "ids");
    let loaded = read(ctx, &file)?;
    if loaded.page.strokes.is_empty() {
        return Ok(ToolResult::text("Auf dieser Seite steht keine Handschrift."));
    }
    let (ts, deferred) = ensure_transcripts(ctx, &file, &loaded.page, ids.as_deref())?;
    if ts.is_empty() && deferred.is_empty() {
        return Ok(ToolResult::text("Keine passenden Tintenblöcke gefunden."));
    }
    let mut lines: Vec<String> = ts.iter().map(|t| if t.kind == "drawing" { format!("[{}] (Zeichnung) {}", t.handle, t.text) } else { format!("[{}] {}", t.handle, if t.text.is_empty() { "(nicht entzifferbar)" } else { &t.text }) }).collect();
    if !deferred.is_empty() {
        lines.push(format!("(Noch nicht gelesen: {} — ein weiterer read_ink-Aufruf holt sie nach.)", deferred.join(", ")));
    }
    Ok(ToolResult::text(lines.join("\n\n")))
}

fn view_page(a: &Args, ctx: &mut Ctx) -> R {
    let file = page_file(a)?;
    let loaded = read(ctx, &file)?;
    let wanted = region_handles(a.get("region"));
    if !wanted.is_empty() {
        let mut images = Vec::new();
        let mut lines = Vec::new();
        for handle in wanted.iter().take(MAX_VIEWS_PER_CALL) {
            if let Some(img) = direct_image(ctx, &file, &loaded.page, handle) {
                images.push(img);
                lines.push(format!("{handle}: Originaldatei"));
                continue;
            }
            let bx = resolve_region(Some(&Value::String(handle.clone())), &loaded.page)?;
            let png = ctx.bridge.raster(&file, bx, false, None)?;
            if png.is_empty() {
                return Err(format!("{handle} liess sich nicht rastern."));
            }
            images.push(ChatImage { data: png, mime: "image/png".into() });
            lines.push(format!("{handle}: gerendert"));
        }
        let rest = wanted.len().saturating_sub(images.len());
        return Ok(ToolResult {
            text: format!("{} Bild(er) aus „{}“ — {}.{}", images.len(), loaded.page.title, lines.join(", "), if rest > 0 { format!(" ({rest} weitere in einem zweiten Aufruf.)") } else { String::new() }),
            images,
        });
    }
    let region = resolve_region(a.get("region"), &loaded.page)?;
    if region.is_none() {
        let tiles = ctx.bridge.raster_tiles(&file)?;
        if tiles.len() > 1 {
            let desc: Vec<String> = tiles.iter().enumerate().map(|(i, (r, _))| format!("{}: {}", i + 1, r.iter().map(|v| pn_core::ai::js_round(*v).to_string()).collect::<Vec<_>>().join(","))).collect();
            return Ok(ToolResult {
                text: format!("Die Seite „{}“ ist lang und kommt in {} Ausschnitten, von oben nach unten: {}. Für Feinheiten einen Ausschnitt mit region noch einmal einzeln ansehen.", loaded.page.title, tiles.len(), desc.join("; ")),
                images: tiles.into_iter().map(|(_, png)| ChatImage { data: png, mime: "image/png".into() }).collect(),
            });
        }
    }
    let image = ctx.bridge.raster(&file, region, false, None)?;
    if image.is_empty() {
        return Err("Die Seite liess sich nicht rastern.".into());
    }
    let fmt = |r: Bbox| r.iter().map(|v| v.to_string()).collect::<Vec<_>>().join(",");
    Ok(ToolResult {
        text: format!("Bild von „{}“{}.", loaded.page.title, region.map(|r| format!(" (Ausschnitt {})", fmt(r))).unwrap_or_default()),
        images: vec![ChatImage { data: image, mime: "image/png".into() }],
    })
}

fn read_pdf(a: &Args, ctx: &mut Ctx) -> R {
    let file = page_file(a)?;
    let loaded = read(ctx, &file)?;
    let id = str_arg(a, "id")?;
    let el = element_of(&page_handles(&loaded.page), &id)?;
    let PageElement::Pdf(pd) = el else { return Err(format!("„{}“ ist keine PDF-Seite.", js(a.get("id")))) };
    let range = regex::Regex::new(r"^(\d+)\s*[-–bis ]+\s*(\d+)$").unwrap();
    let pages = opt_str(a, "pages").unwrap_or_default();
    let (from, to) = match range.captures(&pages) {
        Some(c) => (c[1].parse().unwrap_or(pd.page), c[2].parse().unwrap_or(pd.page)),
        None => (pd.page, pd.page),
    };
    let path = ctx.vault.asset_file(&section_of(&file), &pd.asset).map_err(e)?;
    let text = crate::ui::pdf::pdf_text(&path, from, to.min(from + 9))?;
    let body = regex::Regex::new(r"--- Seite[^\n]*\n").unwrap().replace_all(&text, "");
    if body.trim().is_empty() {
        let id = js(a.get("id"));
        return Ok(ToolResult::text(format!("In {id} steht keine Textebene — die PDF ist vermutlich ein Scan. Mit view_page und region=\"{id}\" ansehen.")));
    }
    Ok(ToolResult::text(text))
}

fn attachment(a: &Args, ctx: &Ctx, file: &str, page: &Page) -> Result<FileElement, String> {
    let el = element_of(&page_handles(page), &str_arg(a, "id")?)?;
    let _ = file;
    match el {
        PageElement::File(f) => Ok(f),
        _ => Err(format!("„{}“ ist keine angehängte Datei.", js(a.get("id")))),
    }
    .map(|f| {
        let _ = ctx;
        f
    })
}

fn read_attachment(a: &Args, ctx: &mut Ctx) -> R {
    let file = page_file(a)?;
    let loaded = read(ctx, &file)?;
    let el = attachment(a, ctx, &file, &loaded.page)?;
    let ext = ext_of(&el.name);
    let bytes = ctx.vault.read_asset(&section_of(&file), &el.asset).map_err(e)?;
    if let Some(kind) = office_kind(&ext) {
        let entries = read_zip(&bytes).map_err(e)?;
        return Ok(ToolResult::text(format!("{}:\n\n{}", el.name, office_text(kind, &entries).map_err(e)?)));
    }
    if !TEXT_EXT.contains(&ext.as_str()) {
        return Err(format!("„{}“ ist kein lesbares Format (.{ext}). Lesbar sind Textdateien ({}), .docx, .pptx und .xlsx. Sonst hilft open_attachment.", el.name, TEXT_EXT.join(", ")));
    }
    Ok(ToolResult::text(format!("{} ({} Bytes):\n\n{}", el.name, bytes.len(), String::from_utf8_lossy(&bytes))))
}

/* ---------- Aufgaben ---------- */

fn list_tasks(a: &Args, ctx: &mut Ctx) -> R {
    let status = opt_str(a, "status").unwrap_or_else(|| "open".into());
    let tag = opt_str(a, "tag").unwrap_or_else(|| "todo".into());
    let scope = opt_str(a, "scope");
    let tree = ctx.vault.read_tree();
    let all = pn_core::tags::list_tags(ctx.vault, &tree);
    let picked: Vec<_> = all
        .into_iter()
        .filter(|t| {
            if let Some(s) = &scope {
                if !t.file.starts_with(s.as_str()) {
                    return false;
                }
            }
            let tg = t.found.tag.as_str();
            match tag.as_str() {
                "any" => true,
                "todo" => match status.as_str() {
                    "open" => tg == "todo",
                    "done" => tg == "done",
                    _ => tg == "todo" || tg == "done",
                },
                other => tg == other,
            }
        })
        .collect();
    if picked.is_empty() {
        return Ok(ToolResult::text("Keine passenden Einträge gefunden."));
    }
    let mut lines: Vec<String> = picked
        .iter()
        .take(150)
        .map(|t| {
            let p = tag_prefix_of(&t.found.tag);
            format!("{}{}\n   {} / {} / {}  (ref: {}#{}:{})", if p.is_empty() { "- " } else { p }, t.found.text, t.notebook, t.section, t.title, t.file, t.el_id, t.found.index)
        })
        .collect();
    if picked.len() > 150 {
        lines.push(format!("… und {} weitere (mit scope eingrenzen).", picked.len() - 150));
    }
    Ok(ToolResult::text(lines.join("\n")))
}

fn set_task(a: &Args, ctx: &mut Ctx) -> R {
    let refs = str_list(a, "refs").unwrap_or_default();
    if refs.is_empty() {
        return Err("Argument „refs“ fehlt.".into());
    }
    let tag = if a.get("done") == Some(&Value::Bool(false)) { "todo" } else { "done" };
    let re = regex::Regex::new(r"^(.+)#([^#:]+):(\d+)$").unwrap();
    let mut by_file: Vec<(String, Vec<(String, usize)>)> = Vec::new();
    for raw in &refs {
        let c = re.captures(raw.trim()).ok_or(format!("„{raw}“ ist keine gültige Aufgaben-Kennung — list_tasks zeigt sie (ref: …)."))?;
        let item = (c[2].to_string(), c[3].parse().unwrap_or(0));
        match by_file.iter_mut().find(|(f, _)| f == &c[1]) {
            Some((_, v)) => v.push(item),
            None => by_file.push((c[1].to_string(), vec![item])),
        }
    }
    let mut done = Vec::new();
    let mut missing = Vec::new();
    for (file, items) in by_file {
        let loaded = read(ctx, &file)?;
        let mut page = loaded.page.clone();
        let mut ops = Vec::new();
        for (el_id, index) in items {
            let step = page.elements.iter().find(|e| e.id() == el_id).and_then(|el| match el {
                PageElement::Text(t) => pn_core::tags::set_tag_at(&t.html, index, tag).filter(|h| *h != t.html).map(|html| {
                    let mut after = t.clone();
                    after.html = html;
                    Op::UpdEl { before: el.clone(), after: PageElement::Text(after) }
                }),
                _ => None,
            });
            match step {
                Some(op) => {
                    page = apply_ops(&page, std::slice::from_ref(&op));
                    ops.push(op);
                }
                None => missing.push(format!("{file}#{el_id}:{index}")),
            }
        }
        if ops.is_empty() {
            continue;
        }
        let n = ops.len();
        apply_to_page(ctx, &file, &loaded, ops, format!("{n} Aufgabe(n) in {file}"))?;
        done.push(format!("{n} in {}", file.rsplit('/').next().unwrap_or("")));
    }
    Ok(ToolResult::text(format!(
        "{}{}",
        if done.is_empty() { "Nichts geändert.".to_string() } else { format!("Erledigt: {}.", done.join(", ")) },
        if missing.is_empty() { String::new() } else { format!(" Nicht gefunden (Seite inzwischen geändert? list_tasks neu aufrufen): {}", missing.join(", ")) }
    )))
}

/* ---------- Ändern ---------- */

fn edit_page(a: &Args, ctx: &mut Ctx) -> R {
    let file = page_file(a)?;
    let loaded = read(ctx, &file)?;
    let res = build_ops(&loaded.page, a.get("ops").unwrap_or(&Value::Null))?;
    let n = res.ops.len();
    let applied = apply_to_page(ctx, &file, &loaded, res.ops, format!("{n} Änderung(en) an {file}"))?;
    Ok(ToolResult::text(format!("{n} Änderung(en) angewendet:\n{}{}", res.notes.iter().map(|n| format!("- {n}")).collect::<Vec<_>>().join("\n"), if applied { "" } else { CLOSED_NOTE })))
}

fn convert_ink(a: &Args, ctx: &mut Ctx) -> R {
    let file = page_file(a)?;
    let mode = opt_str(a, "mode").unwrap_or_else(|| "beside".into());
    let ids = str_list(a, "ids");
    let own = str_list(a, "texts");
    let loaded = read(ctx, &file)?;
    if loaded.page.strokes.is_empty() {
        return Ok(ToolResult::text("Auf dieser Seite steht keine Handschrift."));
    }
    let handles = page_handles(&loaded.page);
    let wanted: Vec<String> = ids.clone().unwrap_or_else(|| handles.ink.iter().map(|b| b.handle.clone()).collect());
    let (ts, deferred) = ensure_transcripts(ctx, &file, &loaded.page, Some(&wanted))?;
    let ts: HashMap<String, InkTranscript> = ts.into_iter().map(|t| (t.handle.clone(), t)).collect();
    let mut raw = Vec::new();
    let mut done = Vec::new();
    let mut skipped = Vec::new();
    for (i, handle) in wanted.iter().enumerate() {
        let (Some(block), Some(t)) = (handles.ink_block(handle), ts.get(handle)) else { continue };
        let text = own.as_ref().and_then(|o| o.get(i)).map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).unwrap_or_else(|| t.text.trim().to_string());
        if t.kind == "drawing" || text.is_empty() {
            skipped.push(handle.clone());
            continue;
        }
        let [x0, y0, x1, y1] = block.bbox;
        let width = (x1 - x0).round().clamp(220.0, 600.0);
        let r = |v: f64| pn_core::ai::js_round(v);
        let at = match mode.as_str() {
            "replace" => json!({"x": r(x0), "y": r(y0), "w": width}),
            "below" => json!({"x": r(x0), "y": r(y1 + 16.0), "w": width}),
            _ => json!({"x": r(x1 + 32.0), "y": r(y0), "w": 380}),
        };
        let mut op = json!({"op": "add_text", "text": text});
        for (k, v) in at.as_object().unwrap() {
            op[k] = v.clone();
        }
        raw.push(op);
        if mode == "replace" {
            raw.push(json!({"op": "delete", "id": handle}));
        }
        done.push(handle.clone());
    }
    if raw.is_empty() {
        return Ok(ToolResult::text(format!(
            "Nichts umgewandelt{}{}",
            if skipped.is_empty() { ".".to_string() } else { format!(" — {} sind Zeichnungen oder unleserlich.", skipped.join(", ")) },
            if deferred.is_empty() { String::new() } else { format!(" Noch nicht gelesen: {} (nochmal aufrufen).", deferred.join(", ")) }
        )));
    }
    let res = build_ops(&loaded.page, &Value::Array(raw))?;
    let applied = apply_to_page(ctx, &file, &loaded, res.ops, format!("Handschrift → Text in {file}"))?;
    Ok(ToolResult::text(format!(
        "Umgewandelt: {}{}.{}{}{}",
        done.join(", "),
        if mode == "replace" { " (Tinte ersetzt)" } else { "" },
        if skipped.is_empty() { String::new() } else { format!(" Ausgelassen (Zeichnung/unleserlich): {}.", skipped.join(", ")) },
        if deferred.is_empty() { String::new() } else { format!(" Noch nicht gelesen: {} — nochmal aufrufen.", deferred.join(", ")) },
        if applied { "" } else { CLOSED_NOTE }
    )))
}

fn swap_asset(ctx: &Ctx, file: &str, loaded: &LoadedPage, el: &FileElement, bytes: &[u8], ext: &str, label: String) -> Result<(), String> {
    let asset = ctx.vault.import_asset(&section_of(file), bytes, ext).map_err(e)?;
    let mut after = el.clone();
    after.asset = asset;
    after.size = bytes.len() as f64;
    let ops = vec![Op::UpdEl { before: PageElement::File(el.clone()), after: PageElement::File(after) }];
    ctx.vault.keep_version(file, &loaded.page).map_err(e)?;
    if !ctx.bridge.edit_open_page(file, ops.clone(), false)? {
        let mut w = Vec::new();
        ctx.vault.write_page(file, &apply_ops(&loaded.page, &ops), Some(loaded.mtime_ms), &mut w).map_err(e)?;
    }
    ctx.record(Change::Ops { file: file.into(), ops, label });
    Ok(())
}

fn edit_attachment(a: &Args, ctx: &mut Ctx) -> R {
    let file = page_file(a)?;
    let loaded = read(ctx, &file)?;
    let el = attachment(a, ctx, &file, &loaded.page)?;
    let ext = ext_of(&el.name);
    if office_kind(&ext).is_some() {
        return Err(format!("„{}“ ist eine Office-Datei — die schreibt man nicht als Ganzes neu. Dafür gibt es edit_office.", el.name));
    }
    if !TEXT_EXT.contains(&ext.as_str()) {
        return Err(format!("„{}“ ist kein Textformat (.{ext}).", el.name));
    }
    let bytes = str_arg(a, "text")?.into_bytes();
    swap_asset(ctx, &file, &loaded, &el, &bytes, &ext, format!("{} neu geschrieben", el.name))?;
    Ok(ToolResult::text(format!("{} neu geschrieben ({} Bytes).", el.name, bytes.len())))
}

fn edit_office(a: &Args, ctx: &mut Ctx) -> R {
    let file = page_file(a)?;
    let loaded = read(ctx, &file)?;
    let el = attachment(a, ctx, &file, &loaded.page)?;
    let ext = ext_of(&el.name);
    let kind = office_kind(&ext).ok_or(format!("„{}“ ist keine Office-Datei. Für Textdateien: edit_attachment.", el.name))?;
    let pairs: Vec<Replacement> = a
        .get("replace")
        .and_then(|r| r.as_array())
        .map(|l| {
            l.iter()
                .filter_map(|x| {
                    let find = x.get("find").and_then(|f| f.as_str()).unwrap_or("");
                    if find.is_empty() {
                        return None;
                    }
                    Some(Replacement { find: find.into(), replace: x.get("replace").and_then(|f| f.as_str()).unwrap_or("").into() })
                })
                .collect()
        })
        .unwrap_or_default();
    let append = opt_str(a, "append");
    if pairs.is_empty() && append.is_none() {
        return Err("Weder `replace` noch `append` angegeben.".into());
    }
    let mut entries = read_zip(&ctx.vault.read_asset(&section_of(&file), &el.asset).map_err(e)?).map_err(e)?;
    let mut notes = Vec::new();
    if !pairs.is_empty() {
        let (next, counts) = office_replace(kind, &entries, &pairs).map_err(e)?;
        entries = next;
        for (p, n) in pairs.iter().zip(&counts) {
            notes.push(if *n > 0 { format!("„{}“ {n}× ersetzt", p.find) } else { format!("„{}“ NICHT gefunden — Wortlaut prüfen", p.find) });
        }
        if counts.iter().all(|n| *n == 0) {
            let near = office_suggest(kind, &entries, &pairs[0].find);
            return Err(format!(
                "Keine der gesuchten Stellen kommt vor; die Datei wurde nicht angefasst. {}{}",
                if matches!(kind, OfficeKind::Ods | OfficeKind::Xlsx) { "In einer Tabelle steht jede Zelle für sich — „A | B | C“ aus read_attachment ist nur die Darstellung. Suche nach dem Inhalt EINER Zelle, oder hänge mit `append` eine ganze Zeile an. " } else { "" },
                if near.is_empty() { String::new() } else { format!("Tatsächlich vorhanden ist z. B.: {}.", near.iter().map(|t| format!("„{t}“")).collect::<Vec<_>>().join(", ")) }
            ));
        }
    }
    if let Some(app) = &append {
        match kind {
            OfficeKind::Docx | OfficeKind::Odt => {
                entries = append_paragraphs(kind, &entries, app).map_err(e)?;
                notes.push(format!("{} Absatz/Absätze angehängt", app.split('\n').count()));
            }
            OfficeKind::Ods | OfficeKind::Xlsx => {
                let cells: Vec<String> = app.split('|').map(|c| c.trim().to_string()).collect();
                entries = append_row(kind, &entries, &cells).map_err(e)?;
                notes.push(format!("Zeile mit {} Zelle(n) angehängt", cells.len()));
            }
            _ => return Err("`append` geht bei Textdokumenten (.docx, .odt) und Tabellen (.xlsx, .ods), aber nicht bei Präsentationen — eine neue Folie legt man im Programm an.".into()),
        }
    }
    let bytes = write_zip(&entries);
    swap_asset(ctx, &file, &loaded, &el, &bytes, &ext, format!("{} geändert", el.name))?;
    Ok(ToolResult::text(format!("{}: {}.", el.name, notes.join("; "))))
}

/* ---------- Ordnen ---------- */

fn create_page(a: &Args, ctx: &mut Ctx) -> R {
    let section = require_section(ctx, &str_arg(a, "section")?)?;
    let title = str_arg(a, "title")?;
    let text = opt_str(a, "text");
    let file = ctx.vault.create_page(&section, &title).map_err(e)?;
    ctx.record(Change::Created { path: file.clone(), label: format!("Seite „{title}“") });
    let Some(text) = text else { return Ok(ToolResult::text(format!("Angelegt: {file}\n(Noch leer — mit edit_page füllen.)"))) };
    let loaded = read(ctx, &file)?;
    let res = build_ops(&loaded.page, &json!([{"op": "add_text", "text": text}]))?;
    let mut w = Vec::new();
    ctx.vault.write_page(&file, &apply_ops(&loaded.page, &res.ops), Some(loaded.mtime_ms), &mut w).map_err(e)?;
    Ok(ToolResult::text(format!("Angelegt und gefüllt: {file}")))
}

fn create_section(a: &Args, ctx: &mut Ctx) -> R {
    let name = str_arg(a, "name")?;
    let path = ctx.vault.create_section(&str_arg(a, "parent")?, &name).map_err(e)?;
    ctx.record(Change::Created { path: path.clone(), label: format!("Abschnitt „{name}“") });
    Ok(ToolResult::text(format!("Abschnitt angelegt: {path}")))
}

fn create_notebook(a: &Args, ctx: &mut Ctx) -> R {
    let name = str_arg(a, "name")?;
    let tree = ctx.vault.read_tree();
    let spaces: Vec<_> = tree.spaces.iter().filter(|s| s.available).collect();
    if spaces.is_empty() {
        return Err("Kein Speicherort ist gerade erreichbar.".into());
    }
    let space = match opt_str(a, "space") {
        None => spaces[0],
        Some(w) => *spaces.iter().find(|s| s.id == w || s.name.to_lowercase() == w.to_lowercase()).ok_or(format!(
            "Speicherort „{w}“ kenne ich nicht. Erreichbar sind: {}.",
            spaces.iter().map(|s| s.name.as_str()).collect::<Vec<_>>().join(", ")
        ))?,
    };
    let path = ctx.vault.create_notebook(&name, &space.id).map_err(e)?;
    ctx.record(Change::Created { path: path.clone(), label: format!("Notizbuch „{name}“") });
    Ok(ToolResult::text(format!("Notizbuch angelegt: {path} (Speicherort „{}“)", space.name)))
}

fn rename_page(a: &Args, ctx: &mut Ctx) -> R {
    let file = page_file(a)?;
    if ctx.bridge.current_file()?.as_deref() == Some(file.as_str()) {
        return Err("Diese Seite ist gerade geöffnet; umbenennen geht nur über den Titel im Fenster.".into());
    }
    let title = str_arg(a, "title")?;
    let next = ctx.vault.rename_entry(&file, &title).map_err(e)?;
    ctx.record(Change::Renamed { from: file.clone(), to: next.clone(), label: format!("Umbenennung von {file}") });
    Ok(ToolResult::text(format!("Heisst jetzt „{title}“: {next}")))
}

fn move_page(a: &Args, ctx: &mut Ctx) -> R {
    let file = page_file(a)?;
    let section = require_section(ctx, &str_arg(a, "section")?)?;
    let next = ctx.vault.move_page(&file, &section).map_err(e)?;
    ctx.record(Change::Moved { from_section: section_of(&file), to: next.clone(), label: format!("Verschieben von {file}") });
    Ok(ToolResult::text(format!("Verschoben: {next}")))
}

fn trash_page(a: &Args, ctx: &mut Ctx) -> R {
    if a.get("confirm") != Some(&Value::Bool(true)) {
        return Err("Ohne confirm=true wird nichts gelöscht. Frag den Benutzer zuerst.".into());
    }
    let file = page_file(a)?;
    let trashed = ctx.vault.trash_entry(&file).map_err(e)?;
    ctx.record(Change::Trashed { trashed, original: file.clone(), label: format!("Papierkorb: {file}") });
    Ok(ToolResult::text(format!("In den Papierkorb verschoben: {file} (liegt unter .trash und ist wiederherstellbar).")))
}

fn open_page(a: &Args, ctx: &mut Ctx) -> R {
    let file = page_file(a)?;
    read(ctx, &file)?;
    let ok = ctx.bridge.open_page(&file)?;
    Ok(ToolResult::text(if ok { format!("Geöffnet: {file}") } else { "Die Seite liess sich nicht öffnen.".into() }))
}

/// Ausführbares öffnet der Assistent nie von sich aus (Electron prüfte das hier nicht).
const RISKY: [&str; 18] = ["exe", "msi", "bat", "cmd", "com", "scr", "ps1", "sh", "bash", "run", "bin", "desktop", "appimage", "jar", "js", "vbs", "py", "pl"];

fn open_attachment(a: &Args, ctx: &mut Ctx) -> R {
    let file = page_file(a)?;
    let loaded = read(ctx, &file)?;
    let el = element_of(&page_handles(&loaded.page), &str_arg(a, "id")?)?;
    let Some(asset) = el.asset().map(String::from) else { return Err(format!("„{}“ ist keine Datei.", js(a.get("id")))) };
    let name = match &el {
        PageElement::File(f) => f.name.clone(),
        PageElement::Video(v) => v.name.clone(),
        _ => asset.clone(),
    };
    if RISKY.contains(&ext_of(&name).as_str()) {
        return Err(format!("„{name}“ ist eine ausführbare Datei; die öffnet der Assistent nicht. Der Benutzer kann sie per Doppelklick selbst öffnen."));
    }
    let path = ctx.vault.asset_file(&section_of(&file), &asset).map_err(e)?;
    pn_core::platform::open_path(&path).map_err(e)?;
    Ok(ToolResult::text("Geöffnet."))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn transcript_format() {
        assert_eq!(parse_transcript("TEXT\nHallo\nWelt"), ("text".into(), "Hallo\nWelt".into()));
        assert_eq!(parse_transcript("ZEICHNUNG\nEin Haus"), ("drawing".into(), "Ein Haus".into()));
        assert_eq!(parse_transcript("einfach so"), ("text".into(), "einfach so".into()));
    }

    #[test]
    fn regions() {
        assert_eq!(region_handles(Some(&json!("img1"))), vec!["img1"]);
        assert_eq!(region_handles(Some(&json!(["img1", "ink2"]))), vec!["img1", "ink2"]);
        assert!(region_handles(Some(&json!("40,120,600,400"))).is_empty());
        let page: Page = serde_json::from_value(json!({"v": 2, "id": "", "title": "", "created": "", "modified": "", "background": "blank", "elements": [], "strokes": []})).unwrap();
        assert_eq!(resolve_region(Some(&json!("40, 120 600,400")), &page).unwrap(), Some([40.0, 120.0, 600.0, 400.0]));
        assert!(resolve_region(Some(&json!("t9")), &page).is_err());
        assert_eq!(specs().len(), 24);
    }
}
