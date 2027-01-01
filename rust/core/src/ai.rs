//! Was der Assistent von einer Seite sieht und wie er hineinschreibt — ohne Netz und ohne UI.
//!
//! Ports von `shared/inkgroup.ts` (Tintenblöcke), `shared/digest.ts` (Kürzel und Textsicht) und
//! `shared/markup.ts` (Text des Modells → HTML eines Textblocks).

use crate::search::{strip_html, tag_prefix};
use crate::types::{Page, PageElement, Stroke};
use regex::Regex;
use std::collections::{BTreeMap, HashMap};
use std::sync::OnceLock;

pub type Bbox = [f64; 4];

/* ---------- Tintenblöcke (inkgroup.ts) ---------- */

#[derive(Clone, Debug, PartialEq)]
pub struct InkBlock {
    pub handle: String,
    pub stroke_ids: Vec<String>,
    pub bbox: Bbox,
    pub hash: String,
}

const PAD_X: f64 = 42.0;
const PAD_Y: f64 = 12.0;

fn inflated(s: &Stroke) -> Bbox {
    let [x0, y0, x1, y1] = s.bbox;
    let pad = s.size / 2.0;
    [x0 - pad - PAD_X, y0 - pad - PAD_Y, x1 + pad + PAD_X, y1 + pad + PAD_Y]
}

fn overlaps(a: &Bbox, b: &Bbox) -> bool {
    !(a[2] < b[0] || b[2] < a[0] || a[3] < b[1] || b[3] < a[1])
}

fn union(a: Bbox, b: Bbox) -> Bbox {
    [a[0].min(b[0]), a[1].min(b[1]), a[2].max(b[2]), a[3].max(b[3])]
}

/// FNV-1a über UTF-16-Einheiten wie `charCodeAt` — die Hashes stehen in `.ink.json` und müssen
/// mit der Electron-Fassung übereinstimmen.
pub fn hash_of<S: AsRef<str>>(parts: &[S]) -> String {
    let mut h: u32 = 0x811c9dc5;
    for part in parts {
        for unit in part.as_ref().encode_utf16() {
            h ^= unit as u32;
            h = h.wrapping_mul(0x01000193);
        }
    }
    format!("{h:08x}")
}

pub fn group_ink(strokes: &[Stroke]) -> Vec<InkBlock> {
    if strokes.is_empty() {
        return vec![];
    }
    struct Group {
        bbox: Bbox,
        members: Vec<usize>,
    }
    // Farbflächen sind keine Handschrift.
    let mut order: Vec<(usize, Bbox)> = strokes.iter().enumerate().filter(|(_, s)| !s.is_fill()).map(|(i, s)| (i, inflated(s))).collect();
    order.sort_by(|a, b| a.1[0].partial_cmp(&b.1[0]).unwrap_or(std::cmp::Ordering::Equal));

    let mut closed: Vec<Group> = Vec::new();
    let mut groups: Vec<Group> = Vec::new();
    for (i, bx) in order {
        let mut still = Vec::new();
        for g in groups.drain(..) {
            if g.bbox[2] < bx[0] {
                closed.push(g);
            } else {
                still.push(g);
            }
        }
        groups = still;
        let touching: Vec<usize> = (0..groups.len()).filter(|g| overlaps(&groups[*g].bbox, &bx)).collect();
        if touching.is_empty() {
            groups.push(Group { bbox: bx, members: vec![i] });
            continue;
        }
        let t0 = touching[0];
        groups[t0].bbox = union(groups[t0].bbox, bx);
        groups[t0].members.push(i);
        for k in (1..touching.len()).rev() {
            let merged = groups.remove(touching[k]);
            groups[t0].bbox = union(groups[t0].bbox, merged.bbox);
            groups[t0].members.extend(merged.members);
        }
    }

    let mut blocks: Vec<(Vec<String>, Bbox, String)> = closed
        .into_iter()
        .chain(groups)
        .map(|g| {
            let members: Vec<&Stroke> = g.members.iter().map(|i| &strokes[*i]).collect();
            let mut bbox = members[0].bbox;
            for s in &members[1..] {
                bbox = union(bbox, s.bbox);
            }
            let mut keys: Vec<String> = members.iter().map(|s| format!("{}:{}", s.id, s.points.len())).collect();
            keys.sort_by(|a, b| a.encode_utf16().cmp(b.encode_utf16()));
            (members.iter().map(|s| s.id.clone()).collect(), bbox, hash_of(&keys))
        })
        .collect();
    blocks.sort_by(|a, b| {
        let d = a.1[1] - b.1[1];
        let d = if d != 0.0 { d } else { a.1[0] - b.1[0] };
        d.partial_cmp(&0.0).unwrap_or(std::cmp::Ordering::Equal)
    });
    blocks
        .into_iter()
        .enumerate()
        .map(|(i, (stroke_ids, bbox, hash))| InkBlock { handle: format!("ink{}", i + 1), stroke_ids, bbox, hash })
        .collect()
}

/* ---------- Kürzel und Textsicht (digest.ts) ---------- */

fn prefix(el: &PageElement) -> &'static str {
    match el {
        PageElement::Text(_) => "t",
        PageElement::Table(_) => "tb",
        PageElement::Shape(_) => "s",
        PageElement::Image(_) => "img",
        PageElement::Pdf(_) => "pdf",
        PageElement::File(_) => "f",
        PageElement::Audio(_) => "au",
        PageElement::Video(_) => "v",
        #[allow(unreachable_patterns)]
        _ => "x",
    }
}

#[derive(Clone, Debug, Default)]
pub struct PageHandles {
    /// Kürzel → Element, in Lesereihenfolge.
    pub elements: Vec<(String, PageElement)>,
    pub ink: Vec<InkBlock>,
    /// Element-ID → Kürzel.
    pub handle_of: HashMap<String, String>,
}

impl PageHandles {
    pub fn element(&self, handle: &str) -> Option<&PageElement> {
        self.elements.iter().find(|(h, _)| h == handle).map(|(_, e)| e)
    }
    pub fn ink_block(&self, handle: &str) -> Option<&InkBlock> {
        self.ink.iter().find(|b| b.handle == handle)
    }
}

/// Oben nach unten, dann links nach rechts.
pub fn reading_order(elements: &[PageElement]) -> Vec<PageElement> {
    let mut v = elements.to_vec();
    v.sort_by(|a, b| {
        let d = a.y() - b.y();
        let d = if d != 0.0 { d } else { a.x() - b.x() };
        d.partial_cmp(&0.0).unwrap_or(std::cmp::Ordering::Equal)
    });
    v
}

pub fn page_handles(page: &Page) -> PageHandles {
    let mut out = PageHandles::default();
    let mut counters: HashMap<&'static str, u32> = HashMap::new();
    for el in reading_order(&page.elements) {
        let p = prefix(&el);
        let n = counters.entry(p).or_insert(0);
        *n += 1;
        let handle = format!("{p}{n}");
        out.handle_of.insert(el.id().to_string(), handle.clone());
        out.elements.push((handle, el));
    }
    out.ink = group_ink(&page.strokes);
    out
}

/// JS `Math.round`: halbe Werte Richtung +∞.
pub fn js_round(n: f64) -> i64 {
    (n + 0.5).floor() as i64
}

fn cut_chars(s: &str, n: usize) -> &str {
    match s.char_indices().nth(n) {
        Some((i, _)) => &s[..i],
        None => s,
    }
}

fn table_lines(rows: &[Vec<String>], limit: usize) -> Vec<String> {
    let mut out: Vec<String> = rows
        .iter()
        .take(limit)
        .map(|row| {
            let cells: Vec<String> = row
                .iter()
                .map(|c| {
                    let t = strip_html(c).replace('\n', " ");
                    if t.is_empty() { " ".to_string() } else { t }
                })
                .collect();
            format!("  | {} |", cells.join(" | "))
        })
        .collect();
    if rows.len() > limit {
        out.push(format!("  … {} weitere Zeilen", rows.len() - limit));
    }
    out
}

const TEXT_LIMIT: usize = 700;
const TABLE_ROW_LIMIT: usize = 12;

pub fn shape_name(el: &crate::types::ShapeElement) -> String {
    serde_json::to_value(el.shape).ok().and_then(|v| v.as_str().map(|s| s.to_string())).unwrap_or_default()
}

fn element_lines(handle: &str, el: &PageElement) -> Vec<String> {
    let at = format!("@{},{}", js_round(el.x()), js_round(el.y()));
    match el {
        PageElement::Text(t) => {
            let text = strip_html(&t.html);
            let body = if text.chars().count() > TEXT_LIMIT { format!("{} … (gekürzt)", cut_chars(&text, TEXT_LIMIT)) } else { text };
            vec![format!("[{handle} text {at} w{}] {}", js_round(t.w), if body.is_empty() { "(leer)".to_string() } else { body })]
        }
        PageElement::Table(t) => {
            let mut v = vec![format!("[{handle} tabelle {at} {}×{}]", t.rows.len(), t.col_widths.len())];
            v.extend(table_lines(&t.rows, TABLE_ROW_LIMIT));
            v
        }
        PageElement::Shape(s) => vec![format!("[{handle} form {} {at} {}×{} strich {}]", shape_name(s), js_round(s.w), js_round(s.h), s.stroke)],
        PageElement::Image(i) => vec![format!("[{handle} bild {at} {}×{} {}]", js_round(i.w), js_round(i.h), i.asset)],
        PageElement::Pdf(p) => vec![format!("[{handle} pdf {at} {}×{} {} S.{}]", js_round(p.w), js_round(p.h), p.asset, p.page)],
        PageElement::File(f) => vec![format!("[{handle} anlage {at} „{}\"]", f.name)],
        PageElement::Audio(a) => vec![format!("[{handle} aufnahme {at} {}s vom {}]", js_round(a.duration), cut_chars(&a.created, 10))],
        PageElement::Video(v) => vec![format!("[{handle} video {at} {}×{} {}s „{}\"]", js_round(v.w), js_round(v.h), js_round(v.duration), v.name)],
        #[allow(unreachable_patterns)]
        _ => vec![format!("[{handle} {at}]")],
    }
}

fn ink_line(block: &InkBlock, text: Option<&str>) -> String {
    let [x0, y0, x1, y1] = block.bbox;
    let head = format!(
        "[{} tinte @{},{} {}×{} {} striche]",
        block.handle,
        js_round(x0),
        js_round(y0),
        js_round(x1 - x0),
        js_round(y1 - y0),
        block.stroke_ids.len()
    );
    match text {
        Some(t) if !t.is_empty() => format!("{head} „{t}\""),
        _ => format!("{head} (nicht transkribiert — read_ink oder view_page nutzen)"),
    }
}

/// Kürzel → Fingerabdruck des Inhalts (für „was hat sich seit vorhin geändert?").
pub fn page_fingerprint(page: &Page) -> BTreeMap<String, String> {
    let h = page_handles(page);
    let mut out = BTreeMap::new();
    for (handle, el) in &h.elements {
        out.insert(handle.clone(), hash_of(&[serde_json::to_string(el).unwrap_or_default()]));
    }
    for b in &h.ink {
        out.insert(b.handle.clone(), b.hash.clone());
    }
    out
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct PageChanges {
    pub added: Vec<String>,
    pub changed: Vec<String>,
    pub removed: Vec<String>,
}

pub fn diff_fingerprints(before: &BTreeMap<String, String>, after: &BTreeMap<String, String>) -> PageChanges {
    let mut c = PageChanges::default();
    for (h, hash) in after {
        match before.get(h) {
            None => c.added.push(h.clone()),
            Some(b) if b != hash => c.changed.push(h.clone()),
            _ => {}
        }
    }
    c.removed = before.keys().filter(|h| !after.contains_key(*h)).cloned().collect();
    c
}

pub struct DigestOptions<'a> {
    pub file: &'a str,
    pub location: Option<&'a str>,
    pub ink_text: Option<&'a HashMap<String, String>>,
    pub max_chars: Option<usize>,
}

const DEFAULT_MAX: usize = 6000;

pub fn page_digest(page: &Page, opts: &DigestOptions) -> String {
    let handles = page_handles(page);
    let bg = serde_json::to_value(page.background).ok().and_then(|v| v.as_str().map(|s| s.to_string())).unwrap_or_default();
    let head = vec![
        format!("# {}{}", page.title, opts.location.filter(|l| !l.is_empty()).map(|l| format!(" — {l}")).unwrap_or_default()),
        format!("file: {}   hintergrund: {}   {} elemente, {} striche", opts.file, bg, page.elements.len(), page.strokes.len()),
        String::new(),
    ];
    struct Row {
        y: f64,
        x: f64,
        lines: Vec<String>,
    }
    let mut rows: Vec<Row> = Vec::new();
    for (handle, el) in &handles.elements {
        rows.push(Row { y: el.y(), x: el.x(), lines: element_lines(handle, el) });
    }
    for b in &handles.ink {
        let t = opts.ink_text.and_then(|m| m.get(&b.handle)).map(|s| s.as_str());
        rows.push(Row { y: b.bbox[1], x: b.bbox[0], lines: vec![ink_line(b, t)] });
    }
    rows.sort_by(|a, b| {
        let d = a.y - b.y;
        let d = if d != 0.0 { d } else { a.x - b.x };
        d.partial_cmp(&0.0).unwrap_or(std::cmp::Ordering::Equal)
    });

    let max = opts.max_chars.unwrap_or(DEFAULT_MAX);
    let mut used = head.join("\n").encode_utf16().count();
    let mut body: Vec<String> = Vec::new();
    let mut dropped = 0;
    for row in &rows {
        let chunk = row.lines.join("\n");
        let len = chunk.encode_utf16().count();
        if used + len > max {
            dropped += 1;
            continue;
        }
        body.push(chunk);
        used += len + 1;
    }
    if dropped > 0 {
        body.push(format!("… {dropped} weitere Elemente ausgelassen (Seite zu lang)."));
    }
    if rows.is_empty() {
        body.push("(leere Seite)".into());
    }
    let blind: Vec<String> = handles
        .elements
        .iter()
        .filter(|(_, e)| matches!(e, PageElement::Image(_) | PageElement::Pdf(_)))
        .map(|(h, _)| h.clone())
        .collect();
    let unread: Vec<String> = handles
        .ink
        .iter()
        .filter(|b| opts.ink_text.and_then(|m| m.get(&b.handle)).map(|t| t.is_empty()).unwrap_or(true))
        .map(|b| b.handle.clone())
        .collect();
    if !blind.is_empty() || !unread.is_empty() {
        body.push(String::new());
        let mut parts = Vec::new();
        if !blind.is_empty() {
            parts.push(format!("{} → view_page mit region={}", blind.join(", "), blind[0]));
        }
        if !unread.is_empty() {
            parts.push(format!("{} → read_ink", unread.join(", ")));
        }
        body.push(format!("Nur als Bild vorhanden, Inhalt hier nicht enthalten: {}", parts.join("; ")));
    }
    let mut all = head;
    all.extend(body);
    all.join("\n")
}

/// Transkriptionen aus dem Sidecar ohne Modellaufruf (ink.ts: cachedTranscripts).
pub fn cached_transcripts(page: &Page, cache: &crate::types::InkCache) -> HashMap<String, String> {
    let mut out = HashMap::new();
    if cache.blocks.is_empty() {
        return out;
    }
    for b in group_ink(&page.strokes) {
        if let Some(hit) = cache.blocks.iter().find(|t| t.hash == b.hash) {
            if !hit.text.is_empty() {
                out.insert(b.handle, hit.text.clone());
            }
        }
    }
    out
}

/* ---------- Text → HTML (markup.ts) ---------- */

fn escape_html(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

fn inline(escaped: &str) -> String {
    static RE: OnceLock<[Regex; 3]> = OnceLock::new();
    let re = RE.get_or_init(|| [Regex::new(r"\*\*(.+?)\*\*").unwrap(), Regex::new(r"`([^`]+?)`").unwrap(), Regex::new(r"\*([^*]+?)\*").unwrap()]);
    let s = re[0].replace_all(escaped, "<b>$1</b>").into_owned();
    // `(^|[^*])\*([^*]+?)\*(?!\*)` ohne Lookahead: Treffer einzeln prüfen.
    let mut out = String::new();
    let mut last = 0;
    for m in re[2].find_iter(&s) {
        let before_ok = m.start() == 0 || !s[..m.start()].ends_with('*');
        let after_ok = !s[m.end()..].starts_with('*');
        if before_ok && after_ok {
            out.push_str(&s[last..m.start()]);
            out.push_str("<i>");
            out.push_str(&s[m.start() + 1..m.end() - 1]);
            out.push_str("</i>");
            last = m.end();
        }
    }
    out.push_str(&s[last..]);
    re[1].replace_all(&out, "<code>$1</code>").into_owned()
}

fn tagged_line(line: &str) -> Option<(String, String)> {
    static RE: OnceLock<[Regex; 2]> = OnceLock::new();
    let re = RE.get_or_init(|| [Regex::new(r"^(?:[-*]\s+)?\[( |x|X)\]\s+(.*)$").unwrap(), Regex::new(r"(?i)^\((Wichtig|Frage|Idee|Definition)\)\s+(.*)$").unwrap()]);
    if let Some(c) = re[0].captures(line) {
        return Some((if &c[1] == " " { "todo" } else { "done" }.into(), c[2].to_string()));
    }
    if let Some(c) = re[1].captures(line) {
        let tag = match c[1].to_lowercase().as_str() {
            "wichtig" => "important",
            "frage" => "question",
            "idee" => "idea",
            _ => "definition",
        };
        return Some((tag.into(), c[2].to_string()));
    }
    None
}

pub fn text_to_html(text: &str) -> String {
    static RE: OnceLock<[Regex; 3]> = OnceLock::new();
    let re = RE.get_or_init(|| [Regex::new(r"^(#{1,3})\s+(.*)$").unwrap(), Regex::new(r"^[-*]\s+(.*)$").unwrap(), Regex::new(r"^\d+[.)]\s+(.*)$").unwrap()]);
    let text = text.replace("\r\n", "\n").replace('\r', "\n");
    let mut out: Vec<String> = Vec::new();
    let mut list: Option<&str> = None;
    fn close(out: &mut Vec<String>, list: &mut Option<&str>) {
        if let Some(l) = list.take() {
            out.push(format!("</{l}>"));
        }
    }
    for raw in text.split('\n') {
        let line = raw.trim();
        if line.is_empty() {
            close(&mut out, &mut list);
            continue;
        }
        if let Some((tag, t)) = tagged_line(line) {
            close(&mut out, &mut list);
            out.push(format!("<div data-tag=\"{tag}\">{}</div>", inline(&escape_html(&t))));
            continue;
        }
        if let Some(c) = re[0].captures(line) {
            close(&mut out, &mut list);
            let level = c[1].len();
            out.push(format!("<h{level}>{}</h{level}>", inline(&escape_html(&c[2]))));
            continue;
        }
        if let Some(c) = re[1].captures(line) {
            if list != Some("ul") {
                close(&mut out, &mut list);
                out.push("<ul>".into());
                list = Some("ul");
            }
            out.push(format!("<li>{}</li>", inline(&escape_html(&c[1]))));
            continue;
        }
        if let Some(c) = re[2].captures(line) {
            if list != Some("ol") {
                close(&mut out, &mut list);
                out.push("<ol>".into());
                list = Some("ol");
            }
            out.push(format!("<li>{}</li>", inline(&escape_html(&c[1]))));
            continue;
        }
        close(&mut out, &mut list);
        out.push(format!("<p>{}</p>", inline(&escape_html(line))));
    }
    close(&mut out, &mut list);
    out.concat()
}

/// Für Meldungen: Text eines Elements (tools.ts: elText).
pub fn element_text(el: &PageElement) -> String {
    match el {
        PageElement::Text(t) => strip_html(&t.html),
        PageElement::Table(t) => t.rows.iter().flatten().map(|c| strip_html(c)).collect::<Vec<_>>().join(" · "),
        _ => String::new(),
    }
}

pub fn tag_prefix_of(tag: &str) -> &'static str {
    tag_prefix(tag)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stroke(id: &str, bbox: Bbox, n: usize) -> Stroke {
        serde_json::from_value(serde_json::json!({"id": id, "tool": "pen", "color": "#000", "size": 2, "points": vec![0.0; n], "bbox": bbox})).unwrap()
    }

    #[test]
    fn hash_matches_js() {
        // hashOf(["a:3"]) in der Electron-Fassung
        assert_eq!(hash_of(&["a:3"]), {
            let mut h: u32 = 0x811c9dc5;
            for c in "a:3".bytes() {
                h ^= c as u32;
                h = h.wrapping_mul(0x01000193);
            }
            format!("{h:08x}")
        });
        assert_eq!(hash_of::<&str>(&[]), "811c9dc5");
    }

    #[test]
    fn groups_lines_apart() {
        let s = vec![
            stroke("a", [0.0, 0.0, 50.0, 20.0], 9),
            stroke("b", [80.0, 0.0, 120.0, 20.0], 9),
            stroke("c", [0.0, 100.0, 50.0, 120.0], 6),
        ];
        let g = group_ink(&s);
        assert_eq!(g.len(), 2);
        assert_eq!(g[0].handle, "ink1");
        assert_eq!(g[0].stroke_ids.len(), 2);
        assert_eq!(g[1].stroke_ids, vec!["c".to_string()]);
        assert_eq!(g[1].hash, hash_of(&["c:6"]));
    }

    #[test]
    fn markup() {
        assert_eq!(text_to_html("# Titel\n- a\n- **b**\n\n1. x\n[ ] tun\n(Frage) warum?\n*kursiv* <b>"), "<h1>Titel</h1><ul><li>a</li><li><b>b</b></li></ul><ol><li>x</li></ol><div data-tag=\"todo\">tun</div><div data-tag=\"question\">warum?</div><p><i>kursiv</i> &lt;b&gt;</p>");
    }

    #[test]
    fn digest_lists_handles() {
        let page: Page = serde_json::from_value(serde_json::json!({
            "v": 2, "id": "p", "title": "T", "created": "", "modified": "", "background": "lines",
            "elements": [
                {"kind": "text", "id": "B", "x": 40, "y": 200, "w": 380, "z": 1, "html": "<p>unten</p>"},
                {"kind": "text", "id": "A", "x": 40, "y": 40, "w": 380, "z": 2, "html": "<div data-tag=\"todo\">oben</div>"},
                {"kind": "image", "id": "C", "x": 500, "y": 40, "w": 100, "h": 80, "z": 3, "asset": "x.png", "naturalW": 100, "naturalH": 80}
            ],
            "strokes": []
        }))
        .unwrap();
        let h = page_handles(&page);
        assert_eq!(h.handle_of["A"], "t1");
        assert_eq!(h.handle_of["B"], "t2");
        let d = page_digest(&page, &DigestOptions { file: "N/S/T.page.json", location: Some("N / S"), ink_text: None, max_chars: None });
        assert!(d.starts_with("# T — N / S\nfile: N/S/T.page.json   hintergrund: lines   3 elemente, 0 striche\n\n[t1 text @40,40 w380] [ ] oben\n[img1 bild @500,40 100×80 x.png]\n[t2 text @40,200 w380] unten"), "{d}");
        assert!(d.ends_with("Nur als Bild vorhanden, Inhalt hier nicht enthalten: img1 → view_page mit region=img1"));
    }
}
