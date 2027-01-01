//! Änderungswünsche des Modells → Seiten-Ops (main/ai/ops.ts) und deren Beschreibung.

use crate::ui::doc::{element_box, new_id, Op};
use pn_core::ai::{element_text, page_handles, text_to_html};
use pn_core::search::strip_html;
use pn_core::types::*;
use serde_json::Value;
use std::sync::Arc;

#[derive(Debug)]
pub struct EditResult {
    pub ops: Vec<Op>,
    pub notes: Vec<String>,
}

const SHAPES: [&str; 7] = ["rect", "rounded", "ellipse", "triangle", "diamond", "line", "arrow"];
const MARGIN: f64 = 40.0;
const GAP: f64 = 24.0;

pub fn num(raw: Option<&Value>, fallback: f64) -> f64 {
    match raw {
        Some(Value::Number(n)) => n.as_f64().filter(|f| f.is_finite()).unwrap_or(fallback),
        Some(Value::String(s)) if !s.trim().is_empty() => s.trim().parse::<f64>().ok().filter(|f| f.is_finite()).unwrap_or(fallback),
        _ => fallback,
    }
}

fn require_str(raw: Option<&Value>, what: &str) -> Result<String, String> {
    match raw {
        Some(Value::String(s)) if !s.trim().is_empty() => Ok(s.trim().to_string()),
        _ => Err(format!("„{what}“ fehlt.")),
    }
}

/// Anzeigetext eines Werts wie JS `String(v)` für Handles in Meldungen.
fn js_str(v: Option<&Value>) -> String {
    match v {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Null) | None => "undefined".into(),
        Some(o) => o.to_string(),
    }
}

fn height_of(el: &PageElement) -> f64 {
    match el {
        PageElement::Text(t) => {
            let text = strip_html(&t.html);
            let per_line = ((t.w / 8.0).floor() as usize).max(1);
            let lines: usize = text.split('\n').map(|l| ((l.encode_utf16().count() as f64 / per_line as f64).ceil() as usize).max(1)).sum();
            (lines as f64 * 28.0 + 16.0).max(60.0)
        }
        _ => element_box(el).1,
    }
}

fn present(v: Option<&Value>) -> bool {
    !matches!(v, None | Some(Value::Null)) && v != Some(&Value::String(String::new()))
}

fn placement(args: &serde_json::Map<String, Value>, laid: &[PageElement]) -> (f64, f64) {
    let has_x = present(args.get("x"));
    let has_y = present(args.get("y"));
    if (has_x && has_y) || laid.is_empty() {
        return (num(args.get("x"), MARGIN), num(args.get("y"), MARGIN));
    }
    let left = laid.iter().map(|e| e.x()).fold(f64::INFINITY, f64::min);
    let bottom = laid.iter().map(|e| e.y() + height_of(e)).fold(f64::NEG_INFINITY, f64::max);
    (if has_x { num(args.get("x"), left) } else { left }, if has_y { num(args.get("y"), bottom + GAP) } else { bottom + GAP })
}

fn shape_kind(name: &str) -> Option<ShapeKind> {
    serde_json::from_value(Value::String(name.to_string())).ok()
}

fn fmt_num(n: f64) -> String {
    if n.fract() == 0.0 && n.abs() < 1e15 {
        format!("{}", n as i64)
    } else {
        format!("{n}")
    }
}

pub fn build_ops(page: &Page, raw_ops: &Value) -> Result<EditResult, String> {
    let list = raw_ops.as_array().filter(|a| !a.is_empty()).ok_or("`ops` muss eine nichtleere Liste von Änderungen sein.")?;
    let handles = page_handles(page);
    let mut ops = Vec::new();
    let mut notes = Vec::new();
    let mut z = page.elements.iter().map(|e| e.z()).fold(0.0, f64::max) + 1.0;
    let mut laid: Vec<PageElement> = page.elements.clone();

    let resolve = |raw: Option<&Value>| -> Result<PageElement, String> {
        let handle = require_str(raw, "id")?;
        if let Some(el) = handles.element(&handle) {
            return Ok(el.clone());
        }
        if handles.ink_block(&handle).is_some() {
            return Err(format!("„{handle}“ ist Handschrift. Löschen und Verschieben gehen, Text ändern nicht — Striche haben keinen Text, den man setzen könnte."));
        }
        let known: Vec<&str> = handles.elements.iter().map(|(h, _)| h.as_str()).collect();
        Err(format!("Kein Element „{handle}“ auf dieser Seite. Bekannt sind: {}.", if known.is_empty() { "(keine)".to_string() } else { known.join(", ") }))
    };
    let ink_strokes = |raw: Option<&Value>| -> Option<(Vec<Stroke>, [f64; 4])> {
        let handle = raw.and_then(|v| v.as_str()).map(|s| s.trim()).unwrap_or("");
        let block = handles.ink_block(handle)?;
        Some((page.strokes.iter().filter(|s| block.stroke_ids.contains(&s.id)).cloned().collect(), block.bbox))
    };

    for (i, entry) in list.iter().enumerate() {
        let args = entry.as_object().ok_or(format!("Änderung {} ist kein Objekt.", i + 1))?;
        let kind = require_str(args.get("op"), "op")?;
        let id_text = js_str(args.get("id"));
        match kind.as_str() {
            "add_text" => {
                let (x, y) = placement(args, &laid);
                let el = PageElement::Text(TextElement { id: new_id(), x, y, w: num(args.get("w"), 380.0), z, html: text_to_html(&require_str(args.get("text"), "text")?), extra: Default::default() });
                z += 1.0;
                notes.push(format!("Textblock bei {},{} eingefügt", fmt_num(x), fmt_num(y)));
                laid.push(el.clone());
                ops.push(Op::AddEl(el));
            }
            "set_text" => {
                let el = resolve(args.get("id"))?;
                let PageElement::Text(t) = &el else { return Err(format!("„{id_text}“ ist kein Textblock.")) };
                let mut after = t.clone();
                after.html = text_to_html(&require_str(args.get("text"), "text")?);
                ops.push(Op::UpdEl { before: el.clone(), after: PageElement::Text(after) });
                notes.push(format!("Text in {id_text} ersetzt"));
            }
            "move" => {
                if let Some((strokes, bbox)) = ink_strokes(args.get("id")) {
                    if strokes.is_empty() {
                        return Err(format!("Zu „{id_text}“ gibt es keine Striche mehr."));
                    }
                    let dx = num(args.get("x"), bbox[0]) - bbox[0];
                    let dy = num(args.get("y"), bbox[1]) - bbox[1];
                    for s in strokes {
                        let mut moved = s.clone();
                        for (k, v) in moved.points.iter_mut().enumerate() {
                            match k % 3 {
                                0 => *v += dx,
                                1 => *v += dy,
                                _ => {}
                            }
                        }
                        moved.bbox = [s.bbox[0] + dx, s.bbox[1] + dy, s.bbox[2] + dx, s.bbox[3] + dy];
                        ops.push(Op::DelStroke(Arc::new(s)));
                        ops.push(Op::AddStroke(Arc::new(moved)));
                    }
                    notes.push(format!("{id_text} um {},{} verschoben", pn_core::ai::js_round(dx), pn_core::ai::js_round(dy)));
                    continue;
                }
                let el = resolve(args.get("id"))?;
                let x = num(args.get("x"), el.x());
                let y = num(args.get("y"), el.y());
                let mut after = el.clone();
                after.set_pos(x, y);
                ops.push(Op::UpdEl { before: el, after });
                notes.push(format!("{id_text} nach {},{} verschoben", fmt_num(x), fmt_num(y)));
            }
            "delete" => {
                if let Some((strokes, _)) = ink_strokes(args.get("id")) {
                    if strokes.is_empty() {
                        return Err(format!("Zu „{id_text}“ gibt es keine Striche mehr."));
                    }
                    let n = strokes.len();
                    ops.extend(strokes.into_iter().map(|s| Op::DelStroke(Arc::new(s))));
                    notes.push(format!("{id_text} gelöscht ({n} Striche)"));
                    continue;
                }
                let el = resolve(args.get("id"))?;
                ops.push(Op::DelEl(el));
                notes.push(format!("{id_text} gelöscht"));
            }
            "add_table" => {
                let rows = args.get("rows").and_then(|r| r.as_array()).filter(|r| !r.is_empty()).ok_or("`rows` fehlt oder ist leer.")?;
                let cell = |v: &Value| text_to_html(&match v {
                    Value::String(s) => s.clone(),
                    Value::Null => String::new(),
                    o => o.to_string(),
                });
                let cells: Vec<Vec<String>> = rows.iter().map(|r| match r.as_array() { Some(a) => a.iter().map(cell).collect(), None => vec![cell(r)] }).collect();
                let cols = cells.iter().map(|r| r.len()).max().unwrap_or(1);
                let normalized: Vec<Vec<String>> = cells.into_iter().map(|mut r| {
                    r.resize(cols, String::new());
                    r
                }).collect();
                let (x, y) = placement(args, &laid);
                let n = normalized.len();
                let el = PageElement::Table(TableElement { id: new_id(), x, y, z, col_widths: vec![160.0; cols], rows: normalized, extra: Default::default() });
                z += 1.0;
                laid.push(el.clone());
                ops.push(Op::AddEl(el));
                notes.push(format!("Tabelle {n}×{cols} eingefügt"));
            }
            "set_cell" => {
                let el = resolve(args.get("id"))?;
                let PageElement::Table(t) = &el else { return Err(format!("„{id_text}“ ist keine Tabelle.")) };
                let row = num(args.get("row"), -1.0);
                let col = num(args.get("col"), -1.0);
                let ok = row >= 0.0 && col >= 0.0 && row.fract() == 0.0 && col.fract() == 0.0 && t.rows.get(row as usize).and_then(|r| r.get(col as usize)).is_some();
                if !ok {
                    return Err(format!("Zelle {},{} gibt es nicht — die Tabelle ist {}×{} (0-basiert).", fmt_num(row), fmt_num(col), t.rows.len(), t.col_widths.len()));
                }
                let mut after = t.clone();
                let text = match args.get("text") {
                    Some(Value::String(s)) => s.clone(),
                    None | Some(Value::Null) => String::new(),
                    Some(o) => o.to_string(),
                };
                after.rows[row as usize][col as usize] = text_to_html(&text);
                ops.push(Op::UpdEl { before: el.clone(), after: PageElement::Table(after) });
                notes.push(format!("Zelle {},{} in {id_text} gesetzt", row as i64, col as i64));
            }
            "add_shape" => {
                let shape = require_str(args.get("shape"), "shape")?;
                if !SHAPES.contains(&shape.as_str()) {
                    return Err(format!("„{shape}“ ist keine Form. Möglich: {}.", SHAPES.join(", ")));
                }
                let (x, y) = placement(args, &laid);
                let el = PageElement::Shape(ShapeElement {
                    id: new_id(),
                    x,
                    y,
                    w: num(args.get("w"), 160.0).max(12.0),
                    h: num(args.get("h"), 100.0).max(12.0),
                    z,
                    shape: shape_kind(&shape).unwrap(),
                    stroke: args.get("stroke").and_then(|v| v.as_str()).unwrap_or("#201e1d").to_string(),
                    fill: args.get("fill").and_then(|v| v.as_str()).map(String::from),
                    stroke_width: num(args.get("strokeWidth"), 2.0).max(1.0),
                    flip_x: None,
                    flip_y: None,
                    extra: Default::default(),
                });
                z += 1.0;
                laid.push(el.clone());
                ops.push(Op::AddEl(el));
                notes.push(format!("Form {shape} eingefügt"));
            }
            other => return Err(format!("Unbekannte Änderung „{other}“. Möglich: add_text, set_text, move, delete, add_table, set_cell, add_shape.")),
        }
    }
    Ok(EditResult { ops, notes })
}

/// Was Vorhandenes überschreibt oder wegnimmt (dann fragt das Panel vorher).
pub fn is_destructive(op: &Op) -> bool {
    match op {
        Op::DelEl(_) | Op::DelStroke(_) | Op::UpdStroke { .. } => true,
        Op::UpdEl { before, after } => match (before, after) {
            (PageElement::Text(a), PageElement::Text(b)) => a.html != b.html,
            (PageElement::Table(a), PageElement::Table(b)) => a.rows != b.rows,
            _ => false,
        },
        _ => false,
    }
}

fn short(text: &str, max: usize) -> String {
    let t = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if t.chars().count() > max {
        format!("{}…", t.chars().take(max).collect::<String>())
    } else {
        t
    }
}

fn kind_name(el: &PageElement) -> &'static str {
    match el {
        PageElement::Text(_) => "Textblock",
        PageElement::Table(_) => "Tabelle",
        PageElement::Shape(_) => "Form",
        PageElement::Image(_) => "Bild",
        PageElement::Pdf(_) => "PDF-Seite",
        PageElement::File(_) => "Anlage",
        PageElement::Audio(_) => "Aufnahme",
        PageElement::Video(_) => "Video",
        #[allow(unreachable_patterns)]
        _ => "Element",
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum DiffKind {
    Same,
    Removed,
    Added,
}

/// Vorher/Nachher eines Elements, Wort für Wort.
#[derive(Clone, Debug, PartialEq)]
pub struct TextDiff {
    pub handle: String,
    pub parts: Vec<(DiffKind, String)>,
}

/// Wörter samt folgendem Leerraum, damit Zeilenumbrüche erhalten bleiben.
fn words(text: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut start = 0;
    let mut space = false;
    for (i, c) in text.char_indices() {
        if space && !c.is_whitespace() {
            out.push(&text[start..i]);
            start = i;
        }
        space = c.is_whitespace();
    }
    if start < text.len() {
        out.push(&text[start..]);
    }
    out
}

/// Längste gemeinsame Wortfolge; der Rest ist gestrichen oder neu.
pub fn word_diff(before: &str, after: &str) -> Vec<(DiffKind, String)> {
    let (a, b) = (words(before.trim()), words(after.trim()));
    let mut out: Vec<(DiffKind, String)> = Vec::new();
    let mut push = |kind: DiffKind, word: &str| match out.last_mut() {
        Some((k, s)) if *k == kind => s.push_str(word),
        _ => out.push((kind, word.to_string())),
    };
    let head = a.iter().zip(&b).take_while(|(x, y)| x.trim_end() == y.trim_end()).count();
    let tail = a[head..].iter().rev().zip(b[head..].iter().rev()).take_while(|(x, y)| x.trim_end() == y.trim_end()).count();
    let (am, bm) = (&a[head..a.len() - tail], &b[head..b.len() - tail]);
    for w in &b[..head] {
        push(DiffKind::Same, w);
    }
    // Sehr grosse Umbauten: alles alt, alles neu (die Tabelle würde sonst riesig).
    if am.len() * bm.len() > 4_000_000 {
        am.iter().for_each(|w| push(DiffKind::Removed, w));
        bm.iter().for_each(|w| push(DiffKind::Added, w));
    } else {
        let n = bm.len() + 1;
        let mut lcs = vec![0u32; (am.len() + 1) * n];
        for i in (0..am.len()).rev() {
            for j in (0..bm.len()).rev() {
                lcs[i * n + j] = if am[i].trim_end() == bm[j].trim_end() { lcs[(i + 1) * n + j + 1] + 1 } else { lcs[(i + 1) * n + j].max(lcs[i * n + j + 1]) };
            }
        }
        let (mut i, mut j) = (0, 0);
        while i < am.len() || j < bm.len() {
            if i < am.len() && j < bm.len() && am[i].trim_end() == bm[j].trim_end() {
                push(DiffKind::Same, bm[j]);
                (i, j) = (i + 1, j + 1);
            } else if i < am.len() && (j == bm.len() || lcs[(i + 1) * n + j] >= lcs[i * n + j + 1]) {
                push(DiffKind::Removed, am[i]);
                i += 1;
            } else {
                push(DiffKind::Added, bm[j]);
                j += 1;
            }
        }
    }
    for w in &b[b.len() - tail..] {
        push(DiffKind::Same, w);
    }
    out
}

/// Was sich an Texten ändert oder wegfällt, in voller Länge.
pub fn text_diffs(page: &Page, ops: &[Op]) -> Vec<TextDiff> {
    let h = page_handles(page);
    ops.iter()
        .filter_map(|op| {
            let (id, before, after) = match op {
                Op::UpdEl { before, after } => {
                    let current = page.elements.iter().find(|e| e.id() == after.id()).unwrap_or(before);
                    (after.id(), element_text(current), element_text(after))
                }
                Op::DelEl(el) => (el.id(), element_text(el), String::new()),
                _ => return None,
            };
            if before == after {
                return None;
            }
            let handle = h.handle_of.get(id).cloned().unwrap_or_else(|| id.to_string());
            Some(TextDiff { handle, parts: word_diff(&before, &after) })
        })
        .collect()
}

/// Die Änderungen in Worten, für die Bestätigung im Panel.
pub fn describe_ops(page: &Page, ops: &[Op]) -> Vec<String> {
    let h = page_handles(page);
    let mut out = Vec::new();
    let (mut added, mut removed, mut moved) = (0, 0, 0);
    for op in ops {
        match op {
            Op::AddEl(el) => {
                let t = element_text(el);
                out.push(format!("+ neu: {}{}", kind_name(el), if t.is_empty() { String::new() } else { format!(" „{}“", short(&t, 70)) }));
            }
            Op::DelEl(el) => {
                let t = element_text(el);
                out.push(format!("− löscht {}{}", h.handle_of.get(el.id()).map(|s| s.as_str()).unwrap_or(kind_name(el)), if t.is_empty() { String::new() } else { format!(" „{}“", short(&t, 70)) }));
            }
            Op::UpdEl { before, after } => {
                let handle = h.handle_of.get(after.id()).cloned().unwrap_or_else(|| after.id().to_string());
                let current = page.elements.iter().find(|e| e.id() == after.id()).unwrap_or(before);
                let text_changed = match (before, after) {
                    (PageElement::Text(a), PageElement::Text(b)) => a.html != b.html,
                    (PageElement::Table(a), PageElement::Table(b)) => a.rows != b.rows,
                    _ => false,
                };
                if text_changed {
                    out.push(format!("✎ {handle}: „{}“ → „{}“", short(&element_text(current), 50), short(&element_text(after), 50)));
                } else if before.x() != after.x() || before.y() != after.y() {
                    out.push(format!("↔ verschiebt {handle}"));
                } else {
                    out.push(format!("✎ ändert {handle}"));
                }
            }
            Op::AddStroke(_) => added += 1,
            Op::DelStroke(_) => removed += 1,
            Op::UpdStroke { .. } => moved += 1,
        }
    }
    if removed > 0 {
        out.push(format!("− löscht {removed} Striche Handschrift"));
    }
    if moved > 0 {
        out.push(format!("↔ verschiebt {moved} Striche"));
    }
    if added > 0 {
        out.push(format!("+ {added} Striche"));
    }
    out
}

/// Ops auf eine Seite anwenden (shared/ops.ts: applyOps), für geschlossene Seiten.
pub fn apply_ops(page: &Page, ops: &[Op]) -> Page {
    let mut p = page.clone();
    for op in ops {
        match op {
            Op::AddStroke(s) => p.strokes.push((**s).clone()),
            Op::DelStroke(s) => p.strokes.retain(|x| x.id != s.id),
            Op::UpdStroke { after, .. } => {
                if let Some(x) = p.strokes.iter_mut().find(|x| x.id == after.id) {
                    *x = (**after).clone();
                }
            }
            Op::AddEl(e) => p.elements.push(e.clone()),
            Op::DelEl(e) => p.elements.retain(|x| x.id() != e.id()),
            Op::UpdEl { after, .. } => {
                if let Some(x) = p.elements.iter_mut().find(|x| x.id() == after.id()) {
                    *x = after.clone();
                }
            }
        }
    }
    p
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn diff_marks_only_what_changed() {
        use DiffKind::{Added, Removed, Same};
        let d = word_diff("der alte Hund\nschläft", "der junge Hund\nschläft tief");
        let d: Vec<_> = d.iter().map(|(k, s)| (*k, s.trim())).collect();
        assert_eq!(d, [(Same, "der"), (Removed, "alte"), (Added, "junge"), (Same, "Hund\nschläft"), (Added, "tief")]);
        assert_eq!(word_diff("a b", ""), [(Removed, "a b".to_string())]);
    }

    fn page() -> Page {
        serde_json::from_value(json!({
            "v": 2, "id": "p", "title": "T", "created": "", "modified": "", "background": "lines",
            "elements": [{"kind": "text", "id": "A", "x": 40, "y": 40, "w": 380, "z": 3, "html": "<p>hallo</p>"}],
            "strokes": [{"id": "s1", "tool": "pen", "color": "#000", "size": 2, "points": [500, 50, 0.5, 520, 60, 0.5], "bbox": [500, 50, 520, 60]}]
        }))
        .unwrap()
    }

    #[test]
    fn builds_and_places() {
        let p = page();
        let r = build_ops(&p, &json!([{"op": "add_text", "text": "# Neu"}, {"op": "add_text", "text": "zwei"}, {"op": "set_text", "id": "t1", "text": "x"}, {"op": "move", "id": "ink1", "x": 600, "y": 50}])).unwrap();
        assert_eq!(r.ops.len(), 5);
        let Op::AddEl(PageElement::Text(a)) = &r.ops[0] else { panic!() };
        assert_eq!((a.x, a.y, a.z), (40.0, 124.0, 4.0));
        assert_eq!(a.html, "<h1>Neu</h1>");
        let Op::AddEl(PageElement::Text(b)) = &r.ops[1] else { panic!() };
        assert_eq!(b.y, 124.0 + 60.0 + 24.0);
        assert!(is_destructive(&r.ops[2]));
        assert_eq!(r.notes[3], "ink1 um 100,0 verschoben");
        let d = describe_ops(&p, &r.ops);
        assert_eq!(d[2], "✎ t1: „hallo“ → „x“");
        assert!(build_ops(&p, &json!([{"op": "set_text", "id": "ink1", "text": "x"}])).unwrap_err().contains("Handschrift"));
        let after = apply_ops(&p, &r.ops);
        assert_eq!(after.elements.len(), 3);
        assert_eq!(after.strokes[0].bbox[0], 600.0);
    }
}
