//! Texteditor für Textblöcke und Tabellenzellen: Schreibmarke, Auswahl, Tippen und Formatieren
//! auf dem `RichDoc`-Modell. Was in Electron `contenteditable` plus `execCommand` war, ist hier
//! explizit — mit denselben Regeln (Tags erben, leere Listenpunkte rücken aus, „- “ wird zur
//! Aufzählung, Tab rückt ein …).

use super::richtext::{self, Block, BlockKind, ListKind, RichDoc, Run, Style};
use egui::{pos2, vec2, Galley, Pos2, Rect, Vec2};
use std::sync::Arc;

/// Stelle im Text: Block und Zeichen (nicht Byte) darin.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct TPos {
    pub b: usize,
    pub c: usize,
}

impl TPos {
    pub fn new(b: usize, c: usize) -> TPos {
        TPos { b, c }
    }
}

/// Einzugsschritt und Höchststufe für normale Zeilen (lists.ts).
pub const INDENT_STEP: f32 = 28.0;
pub const INDENT_MAX: i32 = 8;

/* ---------------- Modell-Operationen ---------------- */

pub fn block_len(b: &Block) -> usize {
    b.runs.iter().map(|r| r.text.chars().count()).sum()
}

fn byte_at(s: &str, c: usize) -> usize {
    s.char_indices().nth(c).map(|(i, _)| i).unwrap_or(s.len())
}

/// Sorgt dafür, dass bei Zeichen `c` ein Lauf beginnt, und gibt dessen Index zurück
/// (== runs.len(), wenn `c` am Ende liegt).
pub fn split_at(b: &mut Block, c: usize) -> usize {
    let mut acc = 0;
    for i in 0..b.runs.len() {
        let n = b.runs[i].text.chars().count();
        if c == acc {
            return i;
        }
        if c < acc + n {
            let at = byte_at(&b.runs[i].text, c - acc);
            let tail = b.runs[i].text.split_off(at);
            let style = b.runs[i].style.clone();
            b.runs.insert(i + 1, Run { text: tail, style });
            return i + 1;
        }
        acc += n;
    }
    b.runs.len()
}

/// Leere Läufe weg, gleiche Nachbarn zusammen.
pub fn normalize(b: &mut Block) {
    b.runs.retain(|r| !r.text.is_empty());
    let mut i = 1;
    while i < b.runs.len() {
        if b.runs[i].style == b.runs[i - 1].style {
            let t = std::mem::take(&mut b.runs[i].text);
            b.runs[i - 1].text.push_str(&t);
            b.runs.remove(i);
        } else {
            i += 1;
        }
    }
}

/// Format des Zeichens vor `c` (am Zeilenanfang: des ersten Zeichens) — so tippt der Browser weiter.
pub fn style_at(b: &Block, c: usize) -> Style {
    let mut acc = 0;
    let target = c.saturating_sub(1);
    for r in &b.runs {
        let n = r.text.chars().count();
        if target < acc + n {
            let mut s = r.style.clone();
            // Am Ende eines Links tippt man nicht im Link weiter.
            if c > 0 && c == acc + n && s.link.is_some() {
                s.link = None;
            }
            return s;
        }
        acc += n;
    }
    b.runs.last().map(|r| {
        let mut s = r.style.clone();
        s.link = None;
        s
    }).unwrap_or_default()
}

pub fn insert_text(doc: &mut RichDoc, at: TPos, text: &str, style: &Style) -> TPos {
    if doc.blocks.is_empty() {
        doc.blocks.push(Block::default());
    }
    let b = &mut doc.blocks[at.b];
    let i = split_at(b, at.c);
    b.runs.insert(i, Run { text: text.to_string(), style: style.clone() });
    normalize(b);
    TPos::new(at.b, at.c + text.chars().count())
}

/// Text (mehrzeilig) einfügen: jede Zeile ein neuer Block.
pub fn insert_multiline(doc: &mut RichDoc, at: TPos, text: &str, style: &Style) -> TPos {
    let mut pos = at;
    for (i, line) in text.split('\n').enumerate() {
        if i > 0 {
            pos = split_block(doc, pos);
        }
        if !line.is_empty() {
            pos = insert_text(doc, pos, line, style);
        }
    }
    pos
}

/// Löscht [a, b).
pub fn delete_range(doc: &mut RichDoc, a: TPos, b: TPos) -> TPos {
    let (a, b) = if a <= b { (a, b) } else { (b, a) };
    if a == b || doc.blocks.is_empty() {
        return a;
    }
    if a.b == b.b {
        let blk = &mut doc.blocks[a.b];
        split_at(blk, b.c);
        let i = split_at(blk, a.c);
        // Lauf, der bei b beginnt (nach beiden Teilungen neu bestimmt).
        let j = {
            let mut acc = 0;
            let mut k = blk.runs.len();
            for (idx, r) in blk.runs.iter().enumerate() {
                if acc == b.c {
                    k = idx;
                    break;
                }
                acc += r.text.chars().count();
            }
            k
        };
        blk.runs.drain(i..j);
        normalize(blk);
        return a;
    }
    // Über Blöcke: Ende von b an a hängen.
    let tail = {
        let bb = &mut doc.blocks[b.b];
        let j = split_at(bb, b.c);
        bb.runs.split_off(j)
    };
    {
        let ab = &mut doc.blocks[a.b];
        let i = split_at(ab, a.c);
        ab.runs.truncate(i);
        ab.runs.extend(tail);
        normalize(ab);
    }
    doc.blocks.drain(a.b + 1..=b.b);
    a
}

/// Enter: Block an der Stelle teilen. Die neue Zeile erbt Liste und Tag (erledigt → offen).
pub fn split_block(doc: &mut RichDoc, at: TPos) -> TPos {
    if doc.blocks.is_empty() {
        doc.blocks.push(Block::default());
    }
    let len = block_len(&doc.blocks[at.b]);
    let cur = &mut doc.blocks[at.b];
    let i = split_at(cur, at.c);
    let rest = cur.runs.split_off(i);
    let mut nb = Block { kind: cur.kind, list: cur.list.clone(), number: 0, tag: cur.tag.clone(), align: cur.align.clone(), indent: cur.indent, runs: rest };
    if nb.number == u32::MAX {
        nb.number = 0;
    }
    if nb.tag.as_deref() == Some("done") {
        nb.tag = Some("todo".into());
    }
    // Am Ende einer Überschrift geht es mit normalem Text weiter (Chromium: <div>).
    if at.c >= len && matches!(cur.kind, BlockKind::H1 | BlockKind::H2 | BlockKind::H3) {
        nb.kind = BlockKind::Div;
    }
    normalize(cur);
    normalize(&mut nb);
    doc.blocks.insert(at.b + 1, nb);
    renumber(doc);
    TPos::new(at.b + 1, 0)
}

/// Nummern nummerierter Listen neu zählen.
pub fn renumber(doc: &mut RichDoc) {
    let mut kinds: Vec<ListKind> = Vec::new();
    let mut counters: Vec<u32> = Vec::new();
    for b in doc.blocks.iter_mut() {
        if b.list.is_empty() {
            kinds.clear();
            counters.clear();
            continue;
        }
        if b.number == u32::MAX {
            continue;
        }
        let common = kinds.iter().zip(b.list.iter()).take_while(|(a, c)| a == c).count();
        kinds.truncate(common);
        counters.truncate(common);
        if counters.len() == b.list.len() {
            *counters.last_mut().unwrap() += 1;
        } else {
            while counters.len() < b.list.len() {
                kinds.push(b.list[counters.len()]);
                counters.push(1);
            }
        }
        b.number = *counters.last().unwrap();
    }
}

/// Inline-Format über einen Bereich ändern.
pub fn map_style(doc: &mut RichDoc, a: TPos, b: TPos, mut f: impl FnMut(&mut Style)) {
    let (a, b) = if a <= b { (a, b) } else { (b, a) };
    for bi in a.b..=b.b.min(doc.blocks.len().saturating_sub(1)) {
        let blk = &mut doc.blocks[bi];
        let from = if bi == a.b { a.c } else { 0 };
        let to = if bi == b.b { b.c } else { block_len(blk) };
        if from >= to {
            continue;
        }
        split_at(blk, to);
        let i = split_at(blk, from);
        let mut acc = from;
        let mut k = i;
        while k < blk.runs.len() && acc < to {
            acc += blk.runs[k].text.chars().count();
            f(&mut blk.runs[k].style);
            k += 1;
        }
        normalize(blk);
    }
}

/// Gilt `pred` für jedes Zeichen im Bereich?
pub fn all_style(doc: &RichDoc, a: TPos, b: TPos, pred: impl Fn(&Style) -> bool) -> bool {
    let (a, b) = if a <= b { (a, b) } else { (b, a) };
    let mut any = false;
    for bi in a.b..=b.b.min(doc.blocks.len().saturating_sub(1)) {
        let blk = &doc.blocks[bi];
        let from = if bi == a.b { a.c } else { 0 };
        let to = if bi == b.b { b.c } else { block_len(blk) };
        let mut acc = 0;
        for r in &blk.runs {
            let n = r.text.chars().count();
            let (s, e) = (acc.max(from), (acc + n).min(to));
            if s < e {
                any = true;
                if !pred(&r.style) {
                    return false;
                }
            }
            acc += n;
        }
    }
    any
}

/// Teilstück [a, b) als eigenes Dokument (für die Zwischenablage).
pub fn slice(doc: &RichDoc, a: TPos, b: TPos) -> RichDoc {
    let (a, b) = if a <= b { (a, b) } else { (b, a) };
    let mut out = RichDoc { blocks: doc.blocks[a.b..=b.b].to_vec() };
    let last = out.blocks.len() - 1;
    {
        let lb = &mut out.blocks[last];
        let j = split_at(lb, b.c);
        lb.runs.truncate(j);
    }
    {
        let fb = &mut out.blocks[0];
        let i = split_at(fb, a.c);
        fb.runs.drain(..i);
    }
    out
}

/// Ein Teilstück an `at` einfügen: erster Block in die Zeile, der Rest als eigene Blöcke.
pub fn insert_doc(doc: &mut RichDoc, at: TPos, frag: &RichDoc) -> TPos {
    if frag.blocks.is_empty() {
        return at;
    }
    if doc.blocks.is_empty() {
        doc.blocks.push(Block::default());
    }
    let n = frag.blocks.len();
    // Erste Zeile: Läufe einsetzen.
    let mut pos = at;
    {
        let blk = &mut doc.blocks[pos.b];
        let i = split_at(blk, pos.c);
        let runs = frag.blocks[0].runs.clone();
        let len: usize = runs.iter().map(|r| r.text.chars().count()).sum();
        for (k, r) in runs.into_iter().enumerate() {
            blk.runs.insert(i + k, r);
        }
        normalize(blk);
        pos.c += len;
    }
    if n == 1 {
        return pos;
    }
    // Rest der Zeile hinter das Eingefügte schieben.
    let tail = {
        let blk = &mut doc.blocks[pos.b];
        let i = split_at(blk, pos.c);
        blk.runs.split_off(i)
    };
    let mut insert_at = pos.b + 1;
    for fb in &frag.blocks[1..] {
        doc.blocks.insert(insert_at, fb.clone());
        insert_at += 1;
    }
    let last = insert_at - 1;
    let end_c = block_len(&doc.blocks[last]);
    doc.blocks[last].runs.extend(tail);
    normalize(&mut doc.blocks[last]);
    renumber(doc);
    TPos::new(last, end_c)
}

/* ---------------- Wortgrenzen ---------------- */

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

pub fn word_left(text: &[char], c: usize) -> usize {
    let mut i = c;
    while i > 0 && !is_word(text[i - 1]) {
        i -= 1;
    }
    while i > 0 && is_word(text[i - 1]) {
        i -= 1;
    }
    i
}

pub fn word_right(text: &[char], c: usize) -> usize {
    let mut i = c;
    while i < text.len() && !is_word(text[i]) {
        i += 1;
    }
    while i < text.len() && is_word(text[i]) {
        i += 1;
    }
    i
}

/* ---------------- Editor ---------------- */

/// Lage des gesetzten Textes auf dem Bildschirm (vom letzten Bild).
#[derive(Clone)]
pub struct Geo {
    /// Bildschirmposition des Textursprungs.
    pub origin: Pos2,
    /// Galerie-Einheiten → Bildschirm.
    pub k: f32,
    pub blocks: Vec<(Vec2, Arc<Galley>)>,
}

impl Geo {
    fn galley_pos(&self, b: usize) -> Pos2 {
        self.origin + self.blocks[b].0 * self.k
    }

    /// Bildschirmrechteck der Schreibmarke an `p`.
    pub fn caret_rect(&self, p: TPos) -> Option<Rect> {
        let (off, g) = self.blocks.get(p.b)?;
        let r = g.pos_from_cursor(egui::text::CCursor::new(p.c));
        let o = self.origin + *off * self.k;
        Some(Rect::from_min_max(o + r.min.to_vec2() * self.k, o + r.max.to_vec2() * self.k))
    }

    /// Nächste Textstelle zu einem Bildschirmpunkt.
    pub fn hit(&self, pt: Pos2) -> TPos {
        if self.blocks.is_empty() {
            return TPos::default();
        }
        // Block, dessen Höhe den Punkt enthält, sonst der nächstliegende.
        let mut best = 0;
        let mut best_d = f32::MAX;
        for (i, (off, g)) in self.blocks.iter().enumerate() {
            let top = self.origin.y + off.y * self.k;
            let bot = top + g.size().y.max(1.0) * self.k;
            let d = if pt.y < top {
                top - pt.y
            } else if pt.y > bot {
                pt.y - bot
            } else {
                0.0
            };
            if d < best_d {
                best_d = d;
                best = i;
            }
        }
        let o = self.galley_pos(best);
        let local = (pt - o) / self.k;
        let cur = self.blocks[best].1.cursor_from_pos(local);
        TPos::new(best, cur.index.0)
    }

    /// Eine Zeile hoch/runter, mit gemerkter x-Position.
    pub fn vertical(&self, p: TPos, down: bool, x: Option<f32>) -> (TPos, f32) {
        let Some(r) = self.caret_rect(p) else { return (p, 0.0) };
        let x = x.unwrap_or(r.center().x);
        let (_, g) = &self.blocks[p.b];
        let lay = g.layout_from_cursor(egui::text::CCursor::new(p.c));
        if down {
            if lay.row + 1 < g.rows.len() {
                let y = r.bottom() + 2.0;
                let mut t = self.hit(pos2(x, y));
                t.b = p.b;
                let o = self.galley_pos(p.b);
                let row = &g.rows[lay.row + 1];
                let local = vec2((x - o.x) / self.k, row.rect().center().y);
                t.c = g.cursor_from_pos(local).index.0;
                return (t, x);
            }
            if p.b + 1 < self.blocks.len() {
                let (_, ng) = &self.blocks[p.b + 1];
                let o = self.galley_pos(p.b + 1);
                let row = &ng.rows[0];
                let c = ng.cursor_from_pos(vec2((x - o.x) / self.k, row.rect().center().y)).index.0;
                return (TPos::new(p.b + 1, c), x);
            }
            let end = g.end().index.0;
            (TPos::new(p.b, end), x)
        } else {
            if lay.row > 0 {
                let o = self.galley_pos(p.b);
                let row = &g.rows[lay.row - 1];
                let c = g.cursor_from_pos(vec2((x - o.x) / self.k, row.rect().center().y)).index.0;
                return (TPos::new(p.b, c), x);
            }
            if p.b > 0 {
                let (_, pg) = &self.blocks[p.b - 1];
                let o = self.galley_pos(p.b - 1);
                let row = pg.rows.last().unwrap();
                let c = pg.cursor_from_pos(vec2((x - o.x) / self.k, row.rect().center().y)).index.0;
                return (TPos::new(p.b - 1, c), x);
            }
            (TPos::new(0, 0), x)
        }
    }

    pub fn row_home_end(&self, p: TPos, end: bool) -> TPos {
        let Some((_, g)) = self.blocks.get(p.b) else { return p };
        let cur = egui::text::CCursor::new(p.c);
        let c = if end { g.cursor_end_of_row(&cur) } else { g.cursor_begin_of_row(&cur) };
        TPos::new(p.b, c.index.0)
    }

    /// Auswahlrechtecke (Bildschirm) für [a, b).
    pub fn selection_rects(&self, a: TPos, b: TPos) -> Vec<Rect> {
        let (a, b) = if a <= b { (a, b) } else { (b, a) };
        let mut out = Vec::new();
        for bi in a.b..=b.b {
            let Some((_, g)) = self.blocks.get(bi) else { break };
            let o = self.galley_pos(bi);
            let from = if bi == a.b { a.c } else { 0 };
            let to = if bi == b.b { b.c } else { usize::MAX };
            // Zeichen über die Zeilen der Galerie verteilen.
            let mut idx = 0usize;
            for row in &g.rows {
                let n = row.char_count_excluding_newline().0;
                let row_end = idx + n;
                let s = from.max(idx);
                let e = to.min(row_end);
                let rr = row.rect();
                if s < e || (s == e && to > row_end && s <= row_end && from <= row_end) {
                    let x0 = row.x_offset(egui::text::CharIndex(s - idx));
                    let mut x1 = row.x_offset(egui::text::CharIndex(e - idx));
                    // Zeilenumbruch mit markieren (Browser: ein Leerzeichen breit).
                    if to > row_end {
                        x1 += 5.0;
                    }
                    let r = Rect::from_min_max(pos2(rr.min.x + x0, rr.min.y), pos2(rr.min.x + x1, rr.max.y));
                    out.push(Rect::from_min_max(o + r.min.to_vec2() * self.k, o + r.max.to_vec2() * self.k));
                }
                idx = row_end + row.char_count_including_newline().0 - n;
                let _ = row_end;
            }
        }
        out
    }
}

/// Wo der Editor schreibt.
#[derive(Clone, Debug, PartialEq)]
pub struct Target {
    pub el_id: String,
    /// Tabellenzelle (Zeile, Spalte); None = Textblock.
    pub cell: Option<(usize, usize)>,
}

#[derive(Clone)]
struct Snap {
    doc: RichDoc,
    anchor: TPos,
    head: TPos,
}

pub struct Editor {
    pub target: Target,
    pub doc: RichDoc,
    pub anchor: TPos,
    pub head: TPos,
    /// Format für das nächste getippte Zeichen (Strg+B ohne Auswahl).
    pub typing: Option<Style>,
    /// HTML beim Betreten (für den Undo-Eintrag beim Verlassen).
    pub start_html: String,
    /// Grundschriftgrösse (Textblock 16, Zelle 14).
    pub base: f32,
    pub geo: Option<Geo>,
    undo: Vec<Snap>,
    redo: Vec<Snap>,
    /// Letzte Änderung war Tippen (für das Zusammenfassen im Undo).
    coalesce: bool,
    h_pos: Option<f32>,
    pub preedit: Option<String>,
    pub blink_epoch: f64,
    /// Änderung seit dem letzten Zurückschreiben.
    pub changed: bool,
    /// Seit Betreten etwas geändert.
    pub modified: bool,
    /// Zuletzt ins Element geschriebenes HTML.
    pub synced_html: String,
}

/// Was der Editor dem Rest der App mitteilen will.
#[derive(Debug, PartialEq)]
pub enum EditorOut {
    None,
    /// Bearbeiten beenden (Esc).
    Leave,
    /// „@“ getippt: Verknüpfungsauswahl öffnen.
    LinkPicker,
}

impl Editor {
    pub fn new(target: Target, html: &str, base: f32) -> Editor {
        let mut doc = richtext::parse_html(html);
        if doc.blocks.is_empty() {
            doc.blocks.push(Block::default());
        }
        let end = TPos::new(doc.blocks.len() - 1, block_len(doc.blocks.last().unwrap()));
        Editor {
            target,
            doc,
            anchor: end,
            head: end,
            typing: None,
            start_html: html.to_string(),
            base,
            geo: None,
            undo: Vec::new(),
            redo: Vec::new(),
            coalesce: false,
            h_pos: None,
            preedit: None,
            blink_epoch: 0.0,
            changed: false,
            modified: false,
            synced_html: html.to_string(),
        }
    }

    pub fn html(&self) -> String {
        // Leerer Block: wie Electron (sanitize von „<div><br></div>“ bleibt; ganz leer bleibt leer)
        if self.is_empty() {
            return String::new();
        }
        richtext::to_html(&self.doc)
    }

    pub fn is_empty(&self) -> bool {
        self.doc.blocks.iter().all(|b| b.text().trim().is_empty())
    }

    pub fn has_selection(&self) -> bool {
        self.anchor != self.head
    }

    pub fn ordered(&self) -> (TPos, TPos) {
        if self.anchor <= self.head {
            (self.anchor, self.head)
        } else {
            (self.head, self.anchor)
        }
    }

    fn clamp(&self, p: TPos) -> TPos {
        if self.doc.blocks.is_empty() {
            return TPos::default();
        }
        let b = p.b.min(self.doc.blocks.len() - 1);
        TPos::new(b, p.c.min(block_len(&self.doc.blocks[b])))
    }

    pub fn set_caret(&mut self, p: TPos, extend: bool) {
        let p = self.clamp(p);
        self.head = p;
        if !extend {
            self.anchor = p;
        }
        self.typing = None;
        self.coalesce = false;
    }

    fn snapshot(&mut self, coalesce: bool) {
        if coalesce && self.coalesce {
            return;
        }
        self.undo.push(Snap { doc: self.doc.clone(), anchor: self.anchor, head: self.head });
        if self.undo.len() > 300 {
            self.undo.remove(0);
        }
        self.redo.clear();
        self.coalesce = coalesce;
    }

    fn touched(&mut self) {
        self.changed = true;
        self.modified = true;
        self.h_pos = None;
    }

    pub fn undo(&mut self) {
        if let Some(s) = self.undo.pop() {
            self.redo.push(Snap { doc: self.doc.clone(), anchor: self.anchor, head: self.head });
            self.doc = s.doc;
            self.anchor = s.anchor;
            self.head = s.head;
            self.coalesce = false;
            self.touched();
        }
    }

    pub fn redo(&mut self) {
        if let Some(s) = self.redo.pop() {
            self.undo.push(Snap { doc: self.doc.clone(), anchor: self.anchor, head: self.head });
            self.doc = s.doc;
            self.anchor = s.anchor;
            self.head = s.head;
            self.coalesce = false;
            self.touched();
        }
    }

    /// Auswahl löschen (falls vorhanden); gibt die Schreibmarke zurück.
    fn delete_selection(&mut self) -> TPos {
        let (a, b) = self.ordered();
        if a != b {
            let p = delete_range(&mut self.doc, a, b);
            renumber(&mut self.doc);
            self.anchor = p;
            self.head = p;
        }
        self.head
    }

    pub fn type_text(&mut self, text: &str) -> EditorOut {
        if text.is_empty() {
            return EditorOut::None;
        }
        self.snapshot(true);
        let style = self.typing.clone().unwrap_or_else(|| {
            let (a, _) = self.ordered();
            style_at(&self.doc.blocks[a.b.min(self.doc.blocks.len() - 1)], a.c)
        });
        let at = self.delete_selection();
        let p = insert_multiline(&mut self.doc, at, text, &style);
        self.anchor = p;
        self.head = p;
        self.touched();
        if text == " " || text == "\u{a0}" {
            self.auto_list();
        }
        if text == "@" {
            return EditorOut::LinkPicker;
        }
        EditorOut::None
    }

    /// „- “, „* “, „• “ → Aufzählung; „1. “ → Nummerierung.
    fn auto_list(&mut self) {
        let p = self.head;
        let blk = &self.doc.blocks[p.b];
        if !blk.list.is_empty() {
            return;
        }
        let head: String = blk.text().chars().take(p.c).collect();
        let bullet = matches!(head.as_str(), "- " | "* " | "• " | "-\u{a0}" | "*\u{a0}");
        let number = {
            let t = head.trim_end_matches([' ', '\u{a0}']);
            head.len() > t.len() && t.len() >= 2 && t.len() <= 4 && (t.ends_with('.') || t.ends_with(')')) && t[..t.len() - 1].chars().all(|c| c.is_ascii_digit())
        };
        if !bullet && !number {
            return;
        }
        self.snapshot(false);
        delete_range(&mut self.doc, TPos::new(p.b, 0), p);
        let blk = &mut self.doc.blocks[p.b];
        blk.list = vec![if bullet { ListKind::Bullet } else { ListKind::Number }];
        blk.indent = 0.0;
        renumber(&mut self.doc);
        self.anchor = TPos::new(p.b, 0);
        self.head = self.anchor;
        self.touched();
    }

    pub fn enter(&mut self, shift: bool) {
        self.snapshot(false);
        if shift {
            let style = style_at(&self.doc.blocks[self.head.b], self.head.c);
            let at = self.delete_selection();
            let p = insert_text(&mut self.doc, at, "\n", &style);
            self.anchor = p;
            self.head = p;
            self.touched();
            return;
        }
        let at = self.delete_selection();
        let blk = &mut self.doc.blocks[at.b];
        let empty = blk.text().trim().is_empty();
        // Leere getaggte Zeile: Tag weg statt weiterzuvererben.
        if empty && blk.tag.is_some() {
            blk.tag = None;
            self.touched();
            return;
        }
        // Leerer Listenpunkt: ausrücken.
        if empty && !blk.list.is_empty() {
            blk.list.pop();
            if blk.number == u32::MAX {
                blk.number = 0;
            }
            renumber(&mut self.doc);
            self.touched();
            return;
        }
        let p = split_block(&mut self.doc, at);
        self.anchor = p;
        self.head = p;
        self.touched();
    }

    pub fn backspace(&mut self, word: bool) {
        if self.has_selection() {
            self.snapshot(false);
            self.delete_selection();
            self.touched();
            return;
        }
        let p = self.head;
        if p.c == 0 {
            let blk = &mut self.doc.blocks[p.b];
            // Am Anfang eines Listenpunkts: erst die Liste weg (Chromium).
            if !blk.list.is_empty() && blk.number != u32::MAX {
                self.snapshot(false);
                let blk = &mut self.doc.blocks[p.b];
                blk.list.pop();
                renumber(&mut self.doc);
                self.touched();
                return;
            }
            if blk.indent > 0.0 && blk.list.is_empty() {
                self.snapshot(false);
                let blk = &mut self.doc.blocks[p.b];
                blk.indent = ((blk.indent / INDENT_STEP).round() - 1.0).max(0.0) * INDENT_STEP;
                self.touched();
                return;
            }
            if p.b == 0 {
                return;
            }
            self.snapshot(false);
            let prev_len = block_len(&self.doc.blocks[p.b - 1]);
            // Leere vorige Zeile: die aktuelle behält ihre Art (Überschrift usw.).
            if self.doc.blocks[p.b - 1].text().is_empty() {
                self.doc.blocks.remove(p.b - 1);
                self.anchor = TPos::new(p.b - 1, 0);
            } else {
                delete_range(&mut self.doc, TPos::new(p.b - 1, prev_len), p);
                self.anchor = TPos::new(p.b - 1, prev_len);
            }
            renumber(&mut self.doc);
            self.head = self.anchor;
            self.touched();
            return;
        }
        self.snapshot(!word);
        let chars: Vec<char> = self.doc.blocks[p.b].text().chars().collect();
        let from = if word { word_left(&chars, p.c) } else { p.c - 1 };
        let q = delete_range(&mut self.doc, TPos::new(p.b, from), p);
        self.anchor = q;
        self.head = q;
        self.touched();
    }

    pub fn delete_forward(&mut self, word: bool) {
        if self.has_selection() {
            self.snapshot(false);
            self.delete_selection();
            self.touched();
            return;
        }
        let p = self.head;
        let len = block_len(&self.doc.blocks[p.b]);
        if p.c >= len {
            if p.b + 1 >= self.doc.blocks.len() {
                return;
            }
            self.snapshot(false);
            delete_range(&mut self.doc, p, TPos::new(p.b + 1, 0));
            renumber(&mut self.doc);
            self.touched();
            return;
        }
        self.snapshot(false);
        let chars: Vec<char> = self.doc.blocks[p.b].text().chars().collect();
        let to = if word { word_right(&chars, p.c) } else { p.c + 1 };
        delete_range(&mut self.doc, p, TPos::new(p.b, to));
        self.touched();
    }

    pub fn select_all(&mut self) {
        let last = self.doc.blocks.len() - 1;
        self.anchor = TPos::new(0, 0);
        self.head = TPos::new(last, block_len(&self.doc.blocks[last]));
        self.typing = None;
    }

    pub fn select_word_at(&mut self, p: TPos) {
        let chars: Vec<char> = self.doc.blocks[p.b].text().chars().collect();
        let mut a = p.c.min(chars.len());
        let mut b = a;
        if a < chars.len() && is_word(chars[a]) || a > 0 && is_word(chars[a - 1]) {
            while a > 0 && is_word(chars[a - 1]) {
                a -= 1;
            }
            while b < chars.len() && is_word(chars[b]) {
                b += 1;
            }
        } else if b < chars.len() {
            b += 1;
        }
        self.anchor = TPos::new(p.b, a);
        self.head = TPos::new(p.b, b);
    }

    pub fn select_block(&mut self, b: usize) {
        let b = b.min(self.doc.blocks.len() - 1);
        self.anchor = TPos::new(b, 0);
        self.head = TPos::new(b, block_len(&self.doc.blocks[b]));
    }

    /// Pfeiltasten & Co. `word` = Strg.
    pub fn move_caret(&mut self, key: egui::Key, shift: bool, word: bool) {
        let p = self.head;
        let collapse_to = |s: &Self, left: bool| if left { s.ordered().0 } else { s.ordered().1 };
        let keep_h = matches!(key, egui::Key::ArrowUp | egui::Key::ArrowDown);
        let np = match key {
            egui::Key::ArrowLeft => {
                if self.has_selection() && !shift {
                    collapse_to(self, true)
                } else if p.c > 0 {
                    let c = if word {
                        let chars: Vec<char> = self.doc.blocks[p.b].text().chars().collect();
                        word_left(&chars, p.c)
                    } else {
                        p.c - 1
                    };
                    TPos::new(p.b, c)
                } else if p.b > 0 {
                    TPos::new(p.b - 1, block_len(&self.doc.blocks[p.b - 1]))
                } else {
                    p
                }
            }
            egui::Key::ArrowRight => {
                let len = block_len(&self.doc.blocks[p.b]);
                if self.has_selection() && !shift {
                    collapse_to(self, false)
                } else if p.c < len {
                    let c = if word {
                        let chars: Vec<char> = self.doc.blocks[p.b].text().chars().collect();
                        word_right(&chars, p.c)
                    } else {
                        p.c + 1
                    };
                    TPos::new(p.b, c)
                } else if p.b + 1 < self.doc.blocks.len() {
                    TPos::new(p.b + 1, 0)
                } else {
                    p
                }
            }
            egui::Key::ArrowUp | egui::Key::ArrowDown => match &self.geo {
                Some(g) => {
                    let (np, x) = g.vertical(p, key == egui::Key::ArrowDown, self.h_pos);
                    self.h_pos = Some(x);
                    np
                }
                None => p,
            },
            egui::Key::Home => {
                if word {
                    TPos::new(0, 0)
                } else {
                    self.geo.as_ref().map(|g| g.row_home_end(p, false)).unwrap_or(TPos::new(p.b, 0))
                }
            }
            egui::Key::End => {
                if word {
                    let last = self.doc.blocks.len() - 1;
                    TPos::new(last, block_len(&self.doc.blocks[last]))
                } else {
                    self.geo.as_ref().map(|g| g.row_home_end(p, true)).unwrap_or(TPos::new(p.b, block_len(&self.doc.blocks[p.b])))
                }
            }
            _ => p,
        };
        let np = self.clamp(np);
        self.head = np;
        if !shift {
            self.anchor = np;
        }
        self.typing = None;
        self.coalesce = false;
        if !keep_h {
            self.h_pos = None;
        }
    }

    /* ---------- Zwischenablage ---------- */

    pub fn selected_doc(&self) -> Option<RichDoc> {
        let (a, b) = self.ordered();
        (a != b).then(|| slice(&self.doc, a, b))
    }

    pub fn selected_text(&self) -> String {
        self.selected_doc().map(|d| d.blocks.iter().map(|b| b.text()).collect::<Vec<_>>().join("\n")).unwrap_or_default()
    }

    pub fn cut(&mut self) {
        if self.has_selection() {
            self.snapshot(false);
            self.delete_selection();
            self.touched();
        }
    }

    pub fn paste_doc(&mut self, frag: &RichDoc) {
        self.snapshot(false);
        let at = self.delete_selection();
        let p = insert_doc(&mut self.doc, at, frag);
        self.anchor = p;
        self.head = p;
        self.touched();
    }

    pub fn paste_text(&mut self, text: &str) {
        let t = text.trim();
        // Eine nackte Webadresse wird zum Link (wie onPaste in TextBlock.tsx).
        if !t.is_empty() && !t.contains(char::is_whitespace) && (t.starts_with("http://") || t.starts_with("https://") || t.starts_with("www.")) {
            let url = if t.starts_with("www.") { format!("https://{t}") } else { t.to_string() };
            let mut style = style_at(&self.doc.blocks[self.head.b], self.head.c);
            style.link = Some(url);
            let frag = RichDoc { blocks: vec![Block { runs: vec![Run { text: t.to_string(), style }, Run { text: "\u{a0}".into(), style: Style::default() }], ..Default::default() }] };
            self.paste_doc(&frag);
            return;
        }
        self.snapshot(false);
        let style = style_at(&self.doc.blocks[self.head.b], self.head.c);
        let at = self.delete_selection();
        let p = insert_multiline(&mut self.doc, at, &text.replace('\r', ""), &style);
        renumber(&mut self.doc);
        self.anchor = p;
        self.head = p;
        self.touched();
    }

    /// Verknüpfung an der Schreibmarke einsetzen; `consume_at` entfernt das getippte „@“.
    pub fn insert_link(&mut self, label: &str, href: &str, consume_at: bool) {
        self.snapshot(false);
        if consume_at && !self.has_selection() && self.head.c > 0 {
            let chars: Vec<char> = self.doc.blocks[self.head.b].text().chars().collect();
            if chars.get(self.head.c - 1) == Some(&'@') {
                let p = self.head;
                delete_range(&mut self.doc, TPos::new(p.b, p.c - 1), p);
                self.head = TPos::new(p.b, p.c - 1);
                self.anchor = self.head;
            }
        }
        let at = self.delete_selection();
        let mut style = style_at(&self.doc.blocks[at.b], at.c);
        style.link = Some(href.to_string());
        let frag = RichDoc { blocks: vec![Block { runs: vec![Run { text: label.to_string(), style }, Run { text: "\u{a0}".into(), style: Style::default() }], ..Default::default() }] };
        let p = insert_doc(&mut self.doc, at, &frag);
        self.anchor = p;
        self.head = p;
        self.touched();
    }

    /* ---------- Formatieren ---------- */

    /// Inline-Format umschalten: mit Auswahl auf den Text, ohne für das nächste Tippen.
    fn toggle(&mut self, get: fn(&Style) -> bool, set: fn(&mut Style, bool)) {
        let (a, b) = self.ordered();
        if a == b {
            let mut s = self.typing.clone().unwrap_or_else(|| style_at(&self.doc.blocks[a.b], a.c));
            let v = !get(&s);
            set(&mut s, v);
            self.typing = Some(s);
            return;
        }
        self.snapshot(false);
        let on = !all_style(&self.doc, a, b, get);
        map_style(&mut self.doc, a, b, |s| set(s, on));
        self.touched();
    }

    fn set_inline(&mut self, f: impl Fn(&mut Style)) {
        let (a, b) = self.ordered();
        if a == b {
            let mut s = self.typing.clone().unwrap_or_else(|| style_at(&self.doc.blocks[a.b], a.c));
            f(&mut s);
            self.typing = Some(s);
            return;
        }
        self.snapshot(false);
        map_style(&mut self.doc, a, b, f);
        self.touched();
    }

    /// Betroffene Zeilen (Blockindizes) der Auswahl.
    fn lines(&self) -> std::ops::RangeInclusive<usize> {
        let (a, b) = self.ordered();
        // Auswahl endet am Anfang einer Zeile: die zählt nicht mit (Browserverhalten).
        let end = if b.b > a.b && b.c == 0 { b.b - 1 } else { b.b };
        a.b..=end
    }

    pub fn current_size(&self) -> f32 {
        let (a, _) = self.ordered();
        let s = self.typing.clone().unwrap_or_else(|| style_at(&self.doc.blocks[a.b], a.c + if a.c == 0 { 1 } else { 0 }));
        s.size.unwrap_or_else(|| self.doc.blocks[a.b].base_size(self.base)).round()
    }

    /// Aktuelles Inline-Format an der Schreibmarke (für die Hervorhebung im Menüband).
    pub fn current_style(&self) -> Style {
        let (a, _) = self.ordered();
        self.typing.clone().unwrap_or_else(|| style_at(&self.doc.blocks[a.b], if self.has_selection() { a.c + 1 } else { a.c }))
    }

    pub fn current_block(&self) -> &Block {
        &self.doc.blocks[self.head.b.min(self.doc.blocks.len() - 1)]
    }

    pub fn format(&mut self, cmd: &super::FormatCmd) {
        use super::FormatCmd as F;
        match cmd {
            F::Bold => self.toggle(|s| s.bold, |s, v| s.bold = v),
            F::Italic => self.toggle(|s| s.italic, |s, v| s.italic = v),
            F::Underline => self.toggle(|s| s.underline, |s, v| s.underline = v),
            F::Strike => self.toggle(|s| s.strike, |s, v| s.strike = v),
            F::Color(c) => {
                let c = c.clone();
                self.set_inline(move |s| s.color = Some(c.clone()));
            }
            F::Highlight(c) => {
                let c = c.clone();
                let none = c == "transparent" || c.is_empty();
                self.set_inline(move |s| s.bg = if none { None } else { Some(c.clone()) });
            }
            F::FontSize(px) => {
                let px = *px as f32;
                self.set_inline(move |s| s.size = Some(px));
            }
            F::StepSize(dir) => {
                let cur = self.current_size() as u32;
                let sizes = super::ribbon::FONT_SIZES;
                let next = if *dir > 0 { sizes.iter().find(|&&s| s > cur).copied() } else { sizes.iter().rev().find(|&&s| s < cur).copied() };
                if let Some(n) = next {
                    let px = n as f32;
                    self.set_inline(move |s| s.size = Some(px));
                }
            }
            F::ClearFormat => self.set_inline(|s| {
                let link = s.link.take();
                *s = Style { link, ..Default::default() };
            }),
            F::Block(tag) => {
                self.snapshot(false);
                let kind = match *tag {
                    "H1" => BlockKind::H1,
                    "H2" => BlockKind::H2,
                    "H3" => BlockKind::H3,
                    "PRE" => BlockKind::Pre,
                    "BLOCKQUOTE" => BlockKind::Quote,
                    "DIV" => BlockKind::Div,
                    _ => BlockKind::P,
                };
                for i in self.lines() {
                    self.doc.blocks[i].kind = kind;
                }
                self.touched();
            }
            F::BulletList | F::NumberList => {
                let want = if matches!(cmd, F::BulletList) { ListKind::Bullet } else { ListKind::Number };
                self.snapshot(false);
                let lines: Vec<usize> = self.lines().collect();
                let all = lines.iter().all(|&i| self.doc.blocks[i].list.last() == Some(&want));
                for &i in &lines {
                    let b = &mut self.doc.blocks[i];
                    if all {
                        b.list.pop();
                    } else if b.list.is_empty() {
                        b.list.push(want);
                        b.indent = 0.0;
                    } else {
                        *b.list.last_mut().unwrap() = want;
                    }
                    if b.number == u32::MAX {
                        b.number = 0;
                    }
                }
                renumber(&mut self.doc);
                self.touched();
            }
            F::Indent(dir) => self.indent(*dir),
            F::Align(a) => {
                self.snapshot(false);
                for i in self.lines() {
                    self.doc.blocks[i].align = if *a == "left" { None } else { Some(a.to_string()) };
                }
                self.touched();
            }
            F::Tag(t) => self.apply_tag(t),
        }
    }

    pub fn indent(&mut self, dir: i32) {
        self.snapshot(false);
        let lines: Vec<usize> = self.lines().collect();
        let order: Vec<usize> = if dir > 0 { lines.clone() } else { lines.iter().rev().copied().collect() };
        for i in order {
            let has_prev_item = i > 0 && self.doc.blocks[i - 1].list.len() >= self.doc.blocks[i].list.len();
            let b = &mut self.doc.blocks[i];
            if !b.list.is_empty() {
                if dir > 0 {
                    // Einrücken nur unter einen vorhergehenden Punkt.
                    if has_prev_item {
                        let k = *b.list.last().unwrap();
                        b.list.push(k);
                    }
                } else {
                    b.list.pop();
                }
                continue;
            }
            let level = ((b.indent / INDENT_STEP).round() as i32 + dir).clamp(0, INDENT_MAX);
            b.indent = level as f32 * INDENT_STEP;
        }
        renumber(&mut self.doc);
        self.touched();
    }

    pub fn apply_tag(&mut self, tag: &str) {
        self.snapshot(false);
        let lines: Vec<usize> = self.lines().collect();
        let is_todo = |t: Option<&str>| matches!(t, Some("todo") | Some("done"));
        let same = |t: Option<&str>| if tag == "todo" { is_todo(t) } else { t == Some(tag) };
        let remove = lines.iter().all(|&i| same(self.doc.blocks[i].tag.as_deref()));
        for i in lines {
            let b = &mut self.doc.blocks[i];
            if remove {
                b.tag = None;
            } else if !(tag == "todo" && b.tag.as_deref() == Some("done")) {
                b.tag = Some(tag.to_string());
            }
        }
        self.touched();
    }

    /// Aufgabe ↔ erledigt für eine Zeile.
    pub fn toggle_todo(&mut self, b: usize) -> bool {
        let Some(blk) = self.doc.blocks.get_mut(b) else { return false };
        let next = match blk.tag.as_deref() {
            Some("todo") => "done",
            Some("done") => "todo",
            _ => return false,
        };
        self.undo.push(Snap { doc: self.doc.clone(), anchor: self.anchor, head: self.head });
        self.doc.blocks[b].tag = Some(next.into());
        self.touched();
        true
    }

    /* ---------- Tastatur ---------- */

    /// Alle Eingaben eines Bildes verarbeiten. Gibt Kopiertext und Ausgaben zurück.
    pub fn handle_events(&mut self, events: &[egui::Event], clip: &mut Clip) -> Vec<EditorOut> {
        use egui::{Event, Key};
        let mut out = Vec::new();
        for ev in events {
            match ev {
                Event::Text(t) => {
                    if self.preedit.is_some() {
                        continue;
                    }
                    let r = self.type_text(t);
                    if r != EditorOut::None {
                        out.push(r);
                    }
                }
                Event::Ime(egui::ImeEvent::Preedit { text: t, .. }) => {
                    self.preedit = if t.is_empty() { None } else { Some(t.clone()) };
                }
                Event::Ime(egui::ImeEvent::Commit(t)) => {
                    self.preedit = None;
                    self.type_text(t);
                }
                Event::Ime(egui::ImeEvent::Disabled) => self.preedit = None,
                Event::Copy => {
                    if let Some(d) = self.selected_doc() {
                        clip.set(d, self.selected_text());
                    }
                }
                Event::Cut => {
                    if let Some(d) = self.selected_doc() {
                        clip.set(d, self.selected_text());
                        self.cut();
                    }
                }
                Event::Paste(t) => match clip.matching(t) {
                    Some(d) => self.paste_doc(&d),
                    None => self.paste_text(t),
                },
                Event::Key { key, pressed: true, modifiers, .. } => {
                    let ctrl = modifiers.ctrl || modifiers.command;
                    let shift = modifiers.shift;
                    match key {
                        Key::ArrowLeft | Key::ArrowRight | Key::ArrowUp | Key::ArrowDown | Key::Home | Key::End => self.move_caret(*key, shift, ctrl),
                        Key::Enter => self.enter(shift),
                        Key::Backspace => self.backspace(ctrl),
                        Key::Delete => self.delete_forward(ctrl),
                        Key::Tab => self.indent(if shift { -1 } else { 1 }),
                        Key::A if ctrl => self.select_all(),
                        Key::B if ctrl => self.format(&super::FormatCmd::Bold),
                        Key::I if ctrl => self.format(&super::FormatCmd::Italic),
                        Key::U if ctrl => self.format(&super::FormatCmd::Underline),
                        Key::Z if ctrl && shift => self.redo(),
                        Key::Z if ctrl => self.undo(),
                        Key::Y if ctrl => self.redo(),
                        Key::Escape => out.push(EditorOut::Leave),
                        _ => continue,
                    }
                    self.blink_epoch = -1.0;
                }
                _ => {}
            }
        }
        out
    }
}

/// Eigene Zwischenablage für formatierten Text: Was wir selbst kopiert haben, fügen wir mit
/// Format wieder ein (die Systemzwischenablage trägt den reinen Text).
#[derive(Default)]
pub struct Clip {
    pub doc: Option<(RichDoc, String)>,
    /// Text, der in die Systemzwischenablage soll.
    pub out_text: Option<String>,
    pub out_html: Option<String>,
}

impl Clip {
    fn set(&mut self, d: RichDoc, text: String) {
        self.out_html = Some(richtext::to_html(&d));
        self.out_text = Some(text.clone());
        self.doc = Some((d, text));
    }

    fn matching(&self, t: &str) -> Option<RichDoc> {
        let (d, text) = self.doc.as_ref()?;
        (text.replace("\r\n", "\n") == t).then(|| d.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn doc(html: &str) -> RichDoc {
        richtext::parse_html(html)
    }

    #[test]
    fn insert_and_delete() {
        let mut d = doc("<div>Hallo <b>Welt</b></div>");
        let p = insert_text(&mut d, TPos::new(0, 6), "liebe ", &Style::default());
        assert_eq!(p, TPos::new(0, 12));
        assert_eq!(richtext::to_html(&d), "Hallo liebe <b>Welt</b>");
        delete_range(&mut d, TPos::new(0, 4), TPos::new(0, 14));
        assert_eq!(richtext::to_html(&d), "Hall<b>lt</b>");
    }

    #[test]
    fn split_and_merge() {
        let mut d = doc("<div data-tag=\"done\">abcdef</div>");
        let p = split_block(&mut d, TPos::new(0, 3));
        assert_eq!(p, TPos::new(1, 0));
        assert_eq!(richtext::to_html(&d), "<div data-tag=\"done\">abc</div><div data-tag=\"todo\">def</div>");
        delete_range(&mut d, TPos::new(0, 3), TPos::new(1, 0));
        assert_eq!(richtext::to_html(&d), "<div data-tag=\"done\">abcdef</div>");
    }

    #[test]
    fn bold_toggle_range() {
        let mut e = Editor::new(Target { el_id: "x".into(), cell: None }, "<div>eins zwei</div>", 16.0);
        e.anchor = TPos::new(0, 0);
        e.head = TPos::new(0, 4);
        e.format(&crate::ui::FormatCmd::Bold);
        assert_eq!(e.html(), "<b>eins</b> zwei");
        e.format(&crate::ui::FormatCmd::Bold);
        assert_eq!(e.html(), "eins zwei");
    }

    #[test]
    fn lists_and_numbers() {
        let mut e = Editor::new(Target { el_id: "x".into(), cell: None }, "<div>a</div><div>b</div>", 16.0);
        e.anchor = TPos::new(0, 0);
        e.head = TPos::new(1, 1);
        e.format(&crate::ui::FormatCmd::NumberList);
        assert_eq!(e.html(), "<ol><li>a</li><li>b</li></ol>");
        assert_eq!(e.doc.blocks[1].number, 2);
        // Enter am Ende von b, dann Enter auf leerem Punkt: Liste endet.
        e.set_caret(TPos::new(1, 1), false);
        e.enter(false);
        assert_eq!(e.doc.blocks.len(), 3);
        e.enter(false);
        assert!(e.doc.blocks[2].list.is_empty());
    }

    #[test]
    fn auto_bullet() {
        let mut e = Editor::new(Target { el_id: "x".into(), cell: None }, "", 16.0);
        e.type_text("-");
        e.type_text(" ");
        e.type_text("x");
        assert_eq!(e.html(), "<ul><li>x</li></ul>");
    }

    #[test]
    fn slice_paste() {
        let d = doc("<div>ab<b>cd</b></div><div>ef</div>");
        let s = slice(&d, TPos::new(0, 1), TPos::new(1, 1));
        assert_eq!(richtext::to_html(&s), "<div>b<b>cd</b></div><div>e</div>");
        let mut t = doc("<div>XY</div>");
        let p = insert_doc(&mut t, TPos::new(0, 1), &s);
        assert_eq!(richtext::to_html(&t), "<div>Xb<b>cd</b></div><div>eY</div>");
        assert_eq!(p, TPos::new(1, 1));
    }
}

#[cfg(test)]
mod seq_tests {
    use super::*;
    #[test]
    fn typing_sequence() {
        let mut e = Editor::new(Target { el_id: "x".into(), cell: None }, "", 16.0);
        for c in "Neuer Block".chars() { e.type_text(&c.to_string()); }
        e.enter(false);
        for c in "- Punkt eins".chars() { e.type_text(&c.to_string()); }
        e.enter(false);
        for c in "Punkt zwei".chars() { e.type_text(&c.to_string()); }
        assert_eq!(e.html(), "<div>Neuer Block</div><ul><li>Punkt eins</li><li>Punkt zwei</li></ul>");
    }

    /// Zufällige Bearbeitungen mit Umlauten, Emojis, Listen, Formaten, Rückgängig …: darf nie
    /// abstürzen, Cursor und Auswahl bleiben gültig, das HTML lässt sich wieder einlesen.
    #[test]
    fn random_editing_never_panics() {
        struct Rng(u64);
        impl Rng {
            fn next(&mut self) -> u64 {
                self.0 ^= self.0 << 13;
                self.0 ^= self.0 >> 7;
                self.0 ^= self.0 << 17;
                self.0
            }
            fn pick(&mut self, n: usize) -> usize {
                (self.next() % n as u64) as usize
            }
        }
        let texts = ["a", "ä", "ß", "Müller & Söhne", "😀", "e\u{301}", " ", "#tag", "1. ", "- ", "&amp;", "<b>", "x\ny", "Ünïcødé 中文"];
        let starts = [
            "",
            "<div>Hallo Welt</div>",
            "<ul><li>eins</li><li>zwei<ul><li>drei</li></ul></li></ul>",
            "<ol><li>a</li><li>b</li></ol><div data-tag=\"todo\">Aufgabe</div>",
            "<h2>Titel</h2><p><b>fett</b> <i>kursiv</i> &amp; mehr</p>",
        ];
        let keys = [egui::Key::ArrowLeft, egui::Key::ArrowRight, egui::Key::ArrowUp, egui::Key::ArrowDown, egui::Key::Home, egui::Key::End];
        let seeds: u64 = std::env::var("PN_FUZZ_SEEDS").ok().and_then(|s| s.parse().ok()).unwrap_or(300);
        for seed in 1..=seeds {
            let mut r = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15));
            let mut e = Editor::new(Target { el_id: "x".into(), cell: None }, starts[r.pick(starts.len())], 16.0);
            let mut clip: Option<RichDoc> = None;
            for step in 0..400 {
                match r.pick(22) {
                    0..=4 => {
                        let _ = e.type_text(texts[r.pick(texts.len())]);
                    }
                    5 => e.enter(r.pick(2) == 0),
                    6 | 7 => e.backspace(r.pick(3) == 0),
                    8 => e.delete_forward(r.pick(3) == 0),
                    9 | 10 => e.move_caret(keys[r.pick(keys.len())], r.pick(2) == 0, r.pick(3) == 0),
                    11 => e.select_all(),
                    12 => {
                        let b = r.pick(e.doc.blocks.len().max(1));
                        let c = r.pick(block_len(&e.doc.blocks[b.min(e.doc.blocks.len() - 1)]) + 1);
                        e.select_word_at(TPos::new(b.min(e.doc.blocks.len() - 1), c));
                    }
                    13 => {
                        let cmds = [
                            super::super::FormatCmd::Bold,
                            super::super::FormatCmd::Italic,
                            super::super::FormatCmd::Underline,
                            super::super::FormatCmd::Strike,
                            super::super::FormatCmd::BulletList,
                            super::super::FormatCmd::NumberList,
                            super::super::FormatCmd::Indent(1),
                            super::super::FormatCmd::Indent(-1),
                            super::super::FormatCmd::Block("H1"),
                            super::super::FormatCmd::Block("P"),
                            super::super::FormatCmd::Align("center"),
                            super::super::FormatCmd::Tag("todo"),
                            super::super::FormatCmd::ClearFormat,
                            super::super::FormatCmd::StepSize(1),
                            super::super::FormatCmd::Color("#dc2626".into()),
                        ];
                        e.format(&cmds[r.pick(cmds.len())]);
                    }
                    14 => e.indent(if r.pick(2) == 0 { 1 } else { -1 }),
                    15 => {
                        clip = e.selected_doc();
                        e.cut();
                    }
                    16 => {
                        if let Some(c) = &clip {
                            e.paste_doc(c);
                        } else {
                            e.paste_text("eingefügt\nzweite Zeile äöü");
                        }
                    }
                    17 => e.undo(),
                    18 => e.redo(),
                    19 => {
                        let b = r.pick(e.doc.blocks.len().max(1)).min(e.doc.blocks.len().saturating_sub(1));
                        let _ = e.toggle_todo(b);
                    }
                    20 => e.insert_link("Link ä", "note:x", r.pick(2) == 0),
                    _ => e.apply_tag("todo"),
                }
                let n = e.doc.blocks.len();
                for (what, p) in [("anchor", e.anchor), ("head", e.head)] {
                    assert!(p.b < n.max(1), "seed {seed} step {step}: {what} {p:?} ausserhalb ({n} Blöcke)");
                    if n > 0 {
                        assert!(p.c <= block_len(&e.doc.blocks[p.b]), "seed {seed} step {step}: {what} {p:?} hinter dem Blockende");
                    }
                }
                let html = e.html();
                let _ = richtext::to_html(&richtext::parse_html(&html));
            }
        }
    }

}
