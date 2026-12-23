//! Rich Text: das erlaubte HTML-Subset der Electron-Fassung (siehe `util/sanitize.ts`) als
//! Blöcke mit formatierten Läufen. Lesen, Layout mit egui und Zurückschreiben in HTML.

use super::theme;
use egui::text::{LayoutJob, TextFormat};
use egui::{Color32, FontId, Galley};
use std::sync::Arc;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Style {
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub strike: bool,
    pub sup: bool,
    pub sub: bool,
    pub code: bool,
    pub color: Option<String>,
    pub bg: Option<String>,
    /// Schriftgrösse in px (None = Grösse des Blocks).
    pub size: Option<f32>,
    pub link: Option<String>,
    /// Mitgelieferte Schrift („serif“, „mono“, „hand“); None = Inter.
    pub font: Option<&'static str>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Run {
    pub text: String,
    pub style: Style,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum BlockKind {
    #[default]
    Div,
    P,
    H1,
    H2,
    H3,
    Pre,
    Quote,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ListKind {
    Bullet,
    Number,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Block {
    pub kind: BlockKind,
    /// Verschachtelte Listen: Art je Ebene (leer = kein Listenpunkt).
    pub list: Vec<ListKind>,
    /// Laufende Nummer in einer nummerierten Liste (1-basiert).
    pub number: u32,
    pub tag: Option<String>,
    pub align: Option<String>,
    /// Einzug (margin-left) in px.
    pub indent: f32,
    pub runs: Vec<Run>,
}

impl Block {
    pub fn text(&self) -> String {
        self.runs.iter().map(|r| r.text.as_str()).collect()
    }
    pub fn base_size(&self, base: f32) -> f32 {
        match self.kind {
            BlockKind::H1 => base * 2.0,
            BlockKind::H2 => base * 1.5,
            BlockKind::H3 => base * 1.17,
            _ => base,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct RichDoc {
    pub blocks: Vec<Block>,
}

/* ---------------- HTML lesen ---------------- */

fn decode_entities(s: &str) -> String {
    if !s.contains('&') {
        return s.to_string();
    }
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        rest = &rest[i..];
        // Höchstens 12 Byte weit nach dem `;` suchen – aber nie mitten in einem Zeichen schneiden
        // („& Söhne“ wäre sonst ein Absturz).
        let lim = (0..=rest.len().min(12)).rev().find(|&i| rest.is_char_boundary(i)).unwrap_or(0);
        if let Some(end) = rest[..lim].find(';') {
            let ent = &rest[1..end];
            let rep = match ent {
                "amp" => Some('&'),
                "lt" => Some('<'),
                "gt" => Some('>'),
                "quot" => Some('"'),
                "apos" | "#39" => Some('\''),
                "nbsp" => Some('\u{a0}'),
                _ if ent.starts_with("#x") || ent.starts_with("#X") => u32::from_str_radix(&ent[2..], 16).ok().and_then(char::from_u32),
                _ if ent.starts_with('#') => ent[1..].parse::<u32>().ok().and_then(char::from_u32),
                _ => None,
            };
            if let Some(c) = rep {
                out.push(c);
                rest = &rest[end + 1..];
                continue;
            }
        }
        out.push('&');
        rest = &rest[1..];
    }
    out.push_str(rest);
    out
}

fn attr(attrs: &str, name: &str) -> Option<String> {
    let lower = attrs.to_ascii_lowercase();
    let mut from = 0;
    while let Some(i) = lower[from..].find(name) {
        let at = from + i;
        let before_ok = at == 0 || lower.as_bytes()[at - 1].is_ascii_whitespace();
        let after = &attrs[at + name.len()..];
        let after_trim = after.trim_start();
        if before_ok && after_trim.starts_with('=') {
            let v = after_trim[1..].trim_start();
            let (q, body) = match v.chars().next() {
                Some('"') => ('"', &v[1..]),
                Some('\'') => ('\'', &v[1..]),
                _ => (' ', v),
            };
            let end = body.find(|c| c == q || (q == ' ' && c == '>')).unwrap_or(body.len());
            return Some(decode_entities(&body[..end]));
        }
        from = at + name.len();
    }
    None
}

fn style_prop(style: &str, prop: &str) -> Option<String> {
    for decl in style.split(';') {
        let mut kv = decl.splitn(2, ':');
        let k = kv.next()?.trim().to_ascii_lowercase();
        if k == prop {
            return kv.next().map(|v| v.trim().to_string());
        }
    }
    None
}

fn px(v: &str) -> Option<f32> {
    let v = v.trim();
    if let Some(n) = v.strip_suffix("px") {
        return n.trim().parse().ok();
    }
    if let Some(n) = v.strip_suffix("em") {
        return n.trim().parse::<f32>().ok().map(|e| e * 16.0);
    }
    if let Some(n) = v.strip_suffix("pt") {
        return n.trim().parse::<f32>().ok().map(|e| e * 4.0 / 3.0);
    }
    v.parse().ok()
}

/// Gespeichert wird die allgemeine CSS-Familie, damit die Seite auch anderswo lesbar bleibt.
const FONT_CSS: [(&str, &str); 3] = [("serif", "serif"), ("mono", "monospace"), ("hand", "cursive")];

fn font_of_css(v: &str) -> Option<&'static str> {
    FONT_CSS.iter().find(|(_, css)| v.eq_ignore_ascii_case(css)).map(|(f, _)| *f)
}

/// `<font size>` 1–7 wie im Browser.
fn font_size_attr(n: &str) -> Option<f32> {
    match n.trim() {
        "1" => Some(10.0),
        "2" => Some(13.0),
        "3" => Some(16.0),
        "4" => Some(18.0),
        "5" => Some(24.0),
        "6" => Some(32.0),
        "7" => Some(48.0),
        _ => None,
    }
}

struct Parser {
    doc: RichDoc,
    styles: Vec<Style>,
    open: Vec<String>,
    /// Blockzustand, der für den nächsten Block gilt.
    kinds: Vec<BlockKind>,
    lists: Vec<(ListKind, u32)>,
    tags: Vec<Option<String>>,
    aligns: Vec<Option<String>>,
    indents: Vec<f32>,
    current: Option<Block>,
}

impl Parser {
    fn style(&self) -> Style {
        self.styles.last().cloned().unwrap_or_default()
    }
    fn flush(&mut self) {
        if let Some(b) = self.current.take() {
            self.doc.blocks.push(b);
        }
    }
    fn new_block(&mut self, number: u32) {
        self.flush();
        self.current = Some(Block {
            kind: *self.kinds.last().unwrap_or(&BlockKind::Div),
            list: self.lists.iter().map(|l| l.0).collect(),
            number,
            tag: self.tags.iter().rev().find_map(|t| t.clone()),
            align: self.aligns.iter().rev().find_map(|a| a.clone()),
            indent: self.indents.iter().sum(),
            runs: Vec::new(),
        });
    }
    fn ensure_block(&mut self) {
        if self.current.is_none() {
            self.new_block(0);
        }
    }
    fn push_text(&mut self, t: &str) {
        let kind = *self.kinds.last().unwrap_or(&BlockKind::Div);
        let text = if kind == BlockKind::Pre {
            decode_entities(t)
        } else {
            // Leerraum zusammenfassen wie im Browser.
            let d = decode_entities(t);
            let mut s = String::with_capacity(d.len());
            let mut ws = false;
            for c in d.chars() {
                if c.is_whitespace() && c != '\u{a0}' {
                    if !ws {
                        s.push(' ');
                    }
                    ws = true;
                } else {
                    s.push(c);
                    ws = false;
                }
            }
            s
        };
        if text.is_empty() {
            return;
        }
        if text.trim().is_empty() && self.current.is_none() {
            return;
        }
        self.ensure_block();
        let style = self.style();
        let b = self.current.as_mut().unwrap();
        // Führender Leerraum am Blockanfang fällt weg.
        let text = if b.runs.is_empty() || b.runs.last().map(|r| r.text.ends_with(' ') || r.text.ends_with('\n')).unwrap_or(false) {
            if kind == BlockKind::Pre { text } else { text.trim_start_matches(' ').to_string() }
        } else {
            text
        };
        if text.is_empty() {
            return;
        }
        if let Some(last) = b.runs.last_mut() {
            if last.style == style {
                last.text.push_str(&text);
                return;
            }
        }
        b.runs.push(Run { text, style });
    }
}

pub fn parse_html(html: &str) -> RichDoc {
    let mut p = Parser {
        doc: RichDoc::default(),
        styles: vec![Style::default()],
        open: Vec::new(),
        kinds: vec![BlockKind::Div],
        lists: Vec::new(),
        tags: vec![None],
        aligns: vec![None],
        indents: vec![0.0],
        current: None,
    };
    let mut rest = html;
    while !rest.is_empty() {
        let Some(lt) = rest.find('<') else {
            p.push_text(rest);
            break;
        };
        if lt > 0 {
            p.push_text(&rest[..lt]);
        }
        rest = &rest[lt..];
        if rest.starts_with("<!--") {
            rest = rest.find("-->").map(|e| &rest[e + 3..]).unwrap_or("");
            continue;
        }
        let Some(gt) = rest.find('>') else {
            p.push_text(rest);
            break;
        };
        let inner = &rest[1..gt];
        rest = &rest[gt + 1..];
        let closing = inner.starts_with('/');
        let inner = inner.trim_start_matches('/').trim_end_matches('/');
        let name_end = inner.find(|c: char| c.is_whitespace()).unwrap_or(inner.len());
        let name = inner[..name_end].to_ascii_lowercase();
        let attrs = &inner[name_end..];
        if closing {
            close_tag(&mut p, &name);
        } else {
            open_tag(&mut p, &name, attrs);
        }
    }
    p.flush();
    // Leerer Text = ein leerer Block, damit der Cursor einen Platz hat.
    if p.doc.blocks.is_empty() {
        p.doc.blocks.push(Block::default());
    }
    p.doc
}

fn is_block(name: &str) -> bool {
    matches!(name, "div" | "p" | "h1" | "h2" | "h3" | "li" | "pre" | "blockquote" | "ul" | "ol")
}

fn open_tag(p: &mut Parser, name: &str, attrs: &str) {
    if name == "br" {
        p.ensure_block();
        let style = p.style();
        let b = p.current.as_mut().unwrap();
        b.runs.push(Run { text: "\n".into(), style });
        return;
    }
    let style_attr = attr(attrs, "style").unwrap_or_default();
    let mut st = p.style();
    match name {
        "b" | "strong" => st.bold = true,
        "i" | "em" => st.italic = true,
        "u" => st.underline = true,
        "s" | "strike" | "del" => st.strike = true,
        "sup" => st.sup = true,
        "sub" => st.sub = true,
        "code" => st.code = true,
        "a" => st.link = attr(attrs, "href"),
        "font" => {
            if let Some(c) = attr(attrs, "color") {
                st.color = Some(c);
            }
            if let Some(s) = attr(attrs, "size").and_then(|s| font_size_attr(&s)) {
                st.size = Some(s);
            }
        }
        _ => {}
    }
    if let Some(c) = style_prop(&style_attr, "color") {
        st.color = Some(c);
    }
    if let Some(c) = style_prop(&style_attr, "background-color").or_else(|| style_prop(&style_attr, "background")) {
        st.bg = Some(c);
    }
    if let Some(f) = style_prop(&style_attr, "font-family") {
        st.font = font_of_css(&f);
    }
    if let Some(s) = style_prop(&style_attr, "font-size").and_then(|v| px(&v)) {
        st.size = Some(s);
    }
    if let Some(w) = style_prop(&style_attr, "font-weight") {
        st.bold = w == "bold" || w.parse::<u32>().map(|n| n >= 600).unwrap_or(false);
    }
    if style_prop(&style_attr, "font-style").as_deref() == Some("italic") {
        st.italic = true;
    }
    if let Some(d) = style_prop(&style_attr, "text-decoration").or_else(|| style_prop(&style_attr, "text-decoration-line")) {
        if d.contains("underline") {
            st.underline = true;
        }
        if d.contains("line-through") {
            st.strike = true;
        }
    }

    if is_block(name) {
        let kind = match name {
            "p" => BlockKind::P,
            "h1" => BlockKind::H1,
            "h2" => BlockKind::H2,
            "h3" => BlockKind::H3,
            "pre" => BlockKind::Pre,
            "blockquote" => BlockKind::Quote,
            "li" => *p.kinds.last().unwrap_or(&BlockKind::Div),
            _ => BlockKind::Div,
        };
        let inherit_kind = if matches!(name, "ul" | "ol") { *p.kinds.last().unwrap_or(&BlockKind::Div) } else { kind };
        p.kinds.push(inherit_kind);
        p.tags.push(attr(attrs, "data-tag"));
        p.aligns.push(style_prop(&style_attr, "text-align"));
        let indent = style_prop(&style_attr, "margin-left").or_else(|| style_prop(&style_attr, "padding-left")).and_then(|v| px(&v)).unwrap_or(0.0)
            + if name == "blockquote" { 40.0 } else { 0.0 };
        p.indents.push(indent);
        match name {
            "ul" | "ol" => {
                p.flush();
                p.lists.push((if name == "ul" { ListKind::Bullet } else { ListKind::Number }, 0));
            }
            "li" => {
                let n = if let Some(l) = p.lists.last_mut() {
                    l.1 += 1;
                    l.1
                } else {
                    0
                };
                p.new_block(n);
            }
            _ => {
                // Ein div direkt in einem li gehört zum Listenpunkt, solange dieser noch leer ist.
                let in_empty_li = p.open.last().map(|t| t == "li").unwrap_or(false) && p.current.as_ref().map(|b| b.runs.is_empty()).unwrap_or(false);
                if in_empty_li {
                    if let Some(b) = p.current.as_mut() {
                        b.kind = kind;
                        if let Some(t) = attr(attrs, "data-tag") {
                            b.tag = Some(t);
                        }
                    }
                } else {
                    let number = p.current.as_ref().map(|b| b.number).unwrap_or(0);
                    let in_li = p.open.iter().any(|t| t == "li");
                    p.new_block(if in_li { number } else { 0 });
                    if in_li {
                        // Fortsetzung im selben Listenpunkt: kein zweites Aufzählungszeichen.
                        if let Some(b) = p.current.as_mut() {
                            b.number = u32::MAX;
                        }
                    }
                }
            }
        }
        p.open.push(name.to_string());
        p.styles.push(st);
    } else if matches!(name, "b" | "strong" | "i" | "em" | "u" | "s" | "strike" | "del" | "sup" | "sub" | "code" | "a" | "font" | "span") {
        p.open.push(name.to_string());
        p.styles.push(st);
    }
}

fn close_tag(p: &mut Parser, name: &str) {
    let Some(pos) = p.open.iter().rposition(|t| t == name) else { return };
    while p.open.len() > pos {
        let t = p.open.pop().unwrap();
        p.styles.pop();
        if is_block(&t) {
            p.kinds.pop();
            p.tags.pop();
            p.aligns.pop();
            p.indents.pop();
            if t == "ul" || t == "ol" {
                p.lists.pop();
            }
            p.flush();
        }
    }
}

/* ---------------- HTML schreiben ---------------- */

pub fn escape(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => o.push_str("&amp;"),
            '<' => o.push_str("&lt;"),
            '>' => o.push_str("&gt;"),
            '"' => o.push_str("&quot;"),
            '\u{a0}' => o.push_str("&nbsp;"),
            _ => o.push(c),
        }
    }
    o
}

fn runs_html(runs: &[Run], out: &mut String) {
    for r in runs {
        let s = &r.style;
        let mut open = String::new();
        let mut close = Vec::new();
        let mut wrap = |o: String, c: &'static str| {
            open.push_str(&o);
            close.push(c);
        };
        if let Some(l) = &s.link {
            wrap(format!("<a href=\"{}\">", escape(l)), "</a>");
        }
        let mut css = String::new();
        if let Some(c) = &s.color {
            css.push_str(&format!("color: {c}; "));
        }
        if let Some(c) = &s.bg {
            css.push_str(&format!("background-color: {c}; "));
        }
        if let Some((_, family)) = FONT_CSS.iter().find(|(f, _)| Some(*f) == s.font) {
            css.push_str(&format!("font-family: {family}; "));
        }
        if let Some(z) = s.size {
            css.push_str(&format!("font-size: {}px; ", z));
        }
        if !css.is_empty() {
            wrap(format!("<span style=\"{}\">", css.trim_end()), "</span>");
        }
        if s.bold {
            wrap("<b>".into(), "</b>");
        }
        if s.italic {
            wrap("<i>".into(), "</i>");
        }
        if s.underline {
            wrap("<u>".into(), "</u>");
        }
        if s.strike {
            wrap("<s>".into(), "</s>");
        }
        if s.code {
            wrap("<code>".into(), "</code>");
        }
        if s.sup {
            wrap("<sup>".into(), "</sup>");
        }
        if s.sub {
            wrap("<sub>".into(), "</sub>");
        }
        out.push_str(&open);
        let mut first = true;
        for part in r.text.split('\n') {
            if !first {
                out.push_str("<br>");
            }
            out.push_str(&escape(part));
            first = false;
        }
        for c in close.iter().rev() {
            out.push_str(c);
        }
    }
}

fn block_attrs(b: &Block) -> String {
    let mut a = String::new();
    if let Some(t) = &b.tag {
        a.push_str(&format!(" data-tag=\"{}\"", escape(t)));
    }
    let mut css = String::new();
    if let Some(al) = &b.align {
        css.push_str(&format!("text-align: {al}; "));
    }
    if b.indent > 0.0 && b.list.is_empty() {
        css.push_str(&format!("margin-left: {}px; ", b.indent));
    }
    if !css.is_empty() {
        a.push_str(&format!(" style=\"{}\"", css.trim_end()));
    }
    a
}

pub fn to_html(doc: &RichDoc) -> String {
    let mut out = String::new();
    // Eine einzige schlichte Zeile steht ohne <div> da — so legt Chromium getippten Text an.
    if let [b] = doc.blocks.as_slice() {
        if b.kind == BlockKind::Div && b.list.is_empty() && b.tag.is_none() && b.align.is_none() && b.indent == 0.0 && !b.runs.is_empty() {
            runs_html(&b.runs, &mut out);
            return out;
        }
    }
    let mut open_lists: Vec<ListKind> = Vec::new();
    let mut li_open = false;
    for b in &doc.blocks {
        // Listen auf die Tiefe dieses Blocks bringen.
        let common = open_lists.iter().zip(b.list.iter()).take_while(|(a, c)| a == c).count();
        let continuing = b.number == u32::MAX && !b.list.is_empty() && common == b.list.len() && open_lists.len() == b.list.len();
        if !continuing {
            if li_open {
                out.push_str("</li>");
                li_open = false;
            }
            while open_lists.len() > common {
                let l = open_lists.pop().unwrap();
                out.push_str(if l == ListKind::Bullet { "</ul>" } else { "</ol>" });
                if !open_lists.is_empty() {
                    out.push_str("</li>");
                }
            }
            for l in &b.list[common..] {
                if open_lists.len() > 0 && !li_open && common < open_lists.len() + 1 {
                    // Verschachtelte Liste ohne eigenen Punkt davor: in einen leeren li.
                }
                out.push_str(if *l == ListKind::Bullet { "<ul>" } else { "<ol>" });
                open_lists.push(*l);
            }
        }
        let tag = match b.kind {
            BlockKind::Div => "div",
            BlockKind::P => "p",
            BlockKind::H1 => "h1",
            BlockKind::H2 => "h2",
            BlockKind::H3 => "h3",
            BlockKind::Pre => "pre",
            BlockKind::Quote => "blockquote",
        };
        let mut inner = String::new();
        runs_html(&b.runs, &mut inner);
        if b.list.is_empty() {
            if inner.is_empty() {
                inner.push_str("<br>");
            }
            out.push_str(&format!("<{tag}{}>{inner}</{tag}>", block_attrs(b)));
        } else if continuing {
            out.push_str(&format!("<div>{}</div>", if inner.is_empty() { "<br>".into() } else { inner }));
        } else {
            let body = if b.kind == BlockKind::Div { inner } else { format!("<{tag}>{inner}</{tag}>") };
            out.push_str(&format!("<li{}>{}", block_attrs(b), if body.is_empty() { "<br>".to_string() } else { body }));
            li_open = true;
        }
    }
    if li_open {
        out.push_str("</li>");
    }
    while let Some(l) = open_lists.pop() {
        out.push_str(if l == ListKind::Bullet { "</ul>" } else { "</ol>" });
        if !open_lists.is_empty() {
            out.push_str("</li>");
        }
    }
    out
}

/* ---------------- Layout ---------------- */

pub struct LayoutOpts {
    pub base: f32,
    pub line_height: f32,
    pub width: f32,
    /// Farbe des Fliesstexts (schon für Hell/Dunkel umgerechnet).
    pub text: Color32,
    pub link: Color32,
    pub map_color: fn(Color32, bool) -> Color32,
    pub dark: bool,
    /// Zoomfaktor: `base`, `line_height` und `width` sind schon skaliert; feste Masse
    /// (Einzüge, explizite Schriftgrössen) skaliert das Layout selbst.
    pub scale: f32,
}

pub struct LaidBlock {
    pub galley: Arc<Galley>,
    /// Linker Rand des Textes relativ zum Block.
    pub x: f32,
    pub y: f32,
    #[allow(dead_code)] // Gesamthöhe des Blocks; Layout rechnet über y der Nachfolger.
    pub height: f32,
    pub marker: Option<String>,
    pub tag: Option<String>,
}

pub struct Laid {
    pub blocks: Vec<LaidBlock>,
    pub height: f32,
}

pub fn font_for(style: &Style, block_bold: bool, size: f32) -> FontId {
    let bold = style.bold || block_bold;
    let font = if style.code { Some("mono") } else { style.font };
    let family = theme::face(font, bold, style.italic);
    FontId::new(size, family)
}

fn color_of(c: &Option<String>, fallback: Color32, o: &LayoutOpts) -> Color32 {
    match c.as_deref().and_then(theme::parse_css_color) {
        Some(c) => (o.map_color)(c, o.dark),
        None => fallback,
    }
}

/// Ein Block als LayoutJob (ohne Marker/Einzug).
pub fn block_job(b: &Block, o: &LayoutOpts, wrap: f32) -> LayoutJob {
    let mut job = LayoutJob::default();
    job.wrap.max_width = wrap.max(10.0);
    job.halign = match b.align.as_deref() {
        Some("center") => egui::Align::Center,
        Some("right") => egui::Align::RIGHT,
        _ => egui::Align::LEFT,
    };
    let heading = matches!(b.kind, BlockKind::H1 | BlockKind::H2 | BlockKind::H3);
    let base = b.base_size(o.base);
    let done = b.tag.as_deref() == Some("done");
    for r in &b.runs {
        let size = r.style.size.map(|z| z * o.scale).unwrap_or(base) * if r.style.sup || r.style.sub { 0.75 } else { 1.0 };
        let mut color = if r.style.link.is_some() { o.link } else { color_of(&r.style.color, o.text, o) };
        if done {
            color = (o.map_color)(Color32::from_rgb(0x8a, 0x87, 0x85), o.dark);
        }
        let fmt = TextFormat {
            font_id: font_for(&r.style, heading, size),
            color,
            background: r.style.bg.as_deref().and_then(theme::parse_css_color).map(|c| (o.map_color)(c, o.dark)).unwrap_or(Color32::TRANSPARENT),
            underline: if r.style.underline || (r.style.link.as_deref().map(|l| !l.starts_with("note:")).unwrap_or(false)) {
                egui::Stroke::new(1.0, color)
            } else {
                egui::Stroke::NONE
            },
            strikethrough: if r.style.strike || done { egui::Stroke::new(1.0, color) } else { egui::Stroke::NONE },
            valign: if r.style.sup { egui::Align::TOP } else if r.style.sub { egui::Align::BOTTOM } else { egui::Align::Center },
            // Hoch/tief: eigene (natürliche) Zeilenhöhe, sonst zentriert egui und ignoriert valign.
            line_height: if r.style.sup || r.style.sub { None } else { Some(o.line_height) },
            ..Default::default()
        };
        job.append(&r.text, 0.0, fmt);
    }
    if job.text.is_empty() {
        // Leerer Block: eine Zeile hoch.
        job.append(
            "",
            0.0,
            TextFormat { font_id: font_for(&Style::default(), heading, base), color: o.text, line_height: Some(o.line_height), ..Default::default() },
        );
    }
    job
}

/// Bloecke untereinander setzen (Ränder wie im Browser bzw. styles.css).
pub fn layout(fonts: &mut egui::epaint::FontsView<'_>, doc: &RichDoc, o: &LayoutOpts) -> Laid {
    let mut y = 0.0;
    let mut out = Vec::new();
    let mut prev_margin: f32 = 0.0;
    for (i, b) in doc.blocks.iter().enumerate() {
        let (mt, mb) = match b.kind {
            BlockKind::H1 | BlockKind::H2 | BlockKind::H3 => (0.0, 4.0 * o.scale),
            BlockKind::P | BlockKind::Pre | BlockKind::Quote if b.list.is_empty() => (o.base, o.base),
            _ => (0.0, 0.0),
        };
        // Ränder zwischen Blöcken fallen zusammen.
        if i > 0 {
            y += mt.max(prev_margin) - prev_margin;
        }
        let list_indent = b.list.len() as f32 * 22.0 * o.scale;
        let tag_indent = if b.tag.is_some() { 26.0 * o.scale } else { 0.0 };
        let x = b.indent * o.scale + list_indent + tag_indent;
        let job = block_job(b, o, o.width - x);
        let galley = fonts.layout_job(job);
        let h = galley.size().y.max(o.line_height);
        let marker = if b.list.is_empty() || b.tag.is_some() || b.number == u32::MAX {
            None
        } else {
            match b.list.last() {
                Some(ListKind::Bullet) => Some(match b.list.len() {
                    1 => "•".to_string(),
                    2 => "◦".to_string(),
                    _ => "▪".to_string(),
                }),
                Some(ListKind::Number) => Some(format!("{}.", b.number)),
                None => None,
            }
        };
        out.push(LaidBlock { galley, x, y, height: h, marker, tag: b.tag.clone() });
        y += h + mb;
        prev_margin = mb;
    }
    // Der letzte untere Rand ragt nicht aus dem Block (contenteditable: ja doch — wie im Browser).
    Laid { blocks: out, height: y }
}

/// Reiner Text (für Suche, KI und Barrierefreiheit).
pub fn plain_text(html: &str) -> String {
    parse_html(html).blocks.iter().map(|b| b.text()).collect::<Vec<_>>().join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_demo() {
        let d = parse_html("<h1>Ableitungen</h1><div>Die <b>Ableitung</b> einer &amp; Funktion</div><ul><li>Potenz: x<sup>n</sup></li><li>Produkt</li></ul><div data-tag=\"todo\">Blatt</div>");
        assert_eq!(d.blocks.len(), 5);
        assert_eq!(d.blocks[0].kind, BlockKind::H1);
        assert_eq!(d.blocks[1].runs[1].text, "Ableitung");
        assert!(d.blocks[1].runs[1].style.bold);
        assert_eq!(d.blocks[1].runs[2].text, " einer & Funktion");
        assert_eq!(d.blocks[2].list, vec![ListKind::Bullet]);
        assert_eq!(d.blocks[3].number, 2);
        assert!(d.blocks[2].runs[1].style.sup);
        assert_eq!(d.blocks[4].tag.as_deref(), Some("todo"));
    }

    #[test]
    fn roundtrip() {
        let html = "<h1>Titel</h1><div>Text <b>fett</b></div><ul><li>a</li><li>b</li></ul><div data-tag=\"done\">x</div>";
        let d = parse_html(html);
        let back = to_html(&d);
        assert_eq!(parse_html(&back), d);
        assert_eq!(back, html);
    }

    #[test]
    fn chosen_font_survives_saving() {
        let html = r#"<div><span style="font-family: serif;">a</span><span style="font-family: cursive;">b</span>c</div>"#;
        let doc = parse_html(html);
        let fonts: Vec<_> = doc.blocks[0].runs.iter().map(|r| r.style.font).collect();
        assert_eq!(fonts, [Some("serif"), Some("hand"), None]);
        assert_eq!(parse_html(&to_html(&doc)), doc);
    }

    #[test]
    fn entities_next_to_umlauts_do_not_panic() {
        // Byte 12 nach dem `&` liegt mitten im „ü“ – früher ein Absturz.
        assert_eq!(decode_entities("Müller & Söhne über alles"), "Müller & Söhne über alles");
        assert_eq!(decode_entities("&amp;äöüäöüäöü"), "&äöüäöüäöü");
        for n in 0..20 {
            let s = format!("&{}ü;x", "a".repeat(n));
            let _ = decode_entities(&s);
        }
    }

}
