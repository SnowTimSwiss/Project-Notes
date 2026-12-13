//! Kleiner Formelsatz für den Chat: abgesetzte Formeln (`$$…$$`, `\[…\]`) werden wirklich
//! gesetzt (Brüche gestapelt, Wurzeln mit Strich, Hoch-/Tiefstellungen, Summen mit Grenzen,
//! mitwachsende Klammern). Was der Parser nicht kennt (Umgebungen, Zeilenumbrüche), meldet er
//! als Fehler; dann zeigt der Chat die bisherige Unicode-Übersetzung.

use super::theme;
use egui::{pos2, vec2, Color32, FontFamily, FontId, Galley, Pos2, Sense, Ui};
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    /// Variable: kursiv
    Var,
    /// Zahl, Klammer, Funktionsname: aufrecht
    Upright,
    /// Rechen- oder Vergleichszeichen: Abstand links und rechts
    Op,
    /// Grosser Operator (∑ ∏ ∫)
    Big,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Node {
    Text(String, Kind),
    Row(Vec<Node>),
    Frac(Box<Node>, Box<Node>),
    Sqrt(Option<Box<Node>>, Box<Node>),
    /// `limits`: Grenzen über/unter statt rechts daneben (∑, ∏, lim)
    Scripts { base: Box<Node>, sup: Option<Box<Node>>, sub: Option<Box<Node>>, limits: bool },
    Delim(String, Box<Node>, String),
    Over(Box<Node>, Accent),
    Space(f32),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Accent {
    Line,
    Arrow,
    Hat,
    Tilde,
    Dot,
}

/* ---------- Parser ---------- */

struct Parser {
    s: Vec<char>,
    i: usize,
}

type R<T> = Result<T, ()>;

const OPS: &str = "+−-=<>±∓×÷·≤≥≠≈≡∼∝∈∉∋⊂⊆⊃⊇∪∩∖∧∨→←↔⇒⇐⇔↦⟶:";
const FUNCS: &[&str] = &["sin", "cos", "tan", "cot", "log", "ln", "exp", "lim", "max", "min", "sup", "inf", "det", "dim", "arg", "deg", "gcd", "sinh", "cosh", "tanh", "arcsin", "arccos", "arctan", "ker"];

impl Parser {
    fn peek(&self) -> Option<char> {
        self.s.get(self.i).copied()
    }
    fn skip_ws(&mut self) {
        while self.peek().is_some_and(|c| c.is_whitespace()) {
            self.i += 1;
        }
    }
    fn command(&mut self) -> String {
        // nach dem Backslash
        let start = self.i;
        if self.peek().is_some_and(|c| c.is_ascii_alphabetic()) {
            while self.peek().is_some_and(|c| c.is_ascii_alphabetic()) {
                self.i += 1;
            }
        } else if self.peek().is_some() {
            self.i += 1;
        }
        self.s[start..self.i].iter().collect()
    }
    /// Zeichen bis zur passenden schliessenden Klammer, roh (für \text{…}).
    fn raw_group(&mut self) -> R<String> {
        self.skip_ws();
        if self.peek() != Some('{') {
            return Err(());
        }
        self.i += 1;
        let mut depth = 1;
        let mut out = String::new();
        while let Some(c) = self.peek() {
            self.i += 1;
            match c {
                '{' => depth += 1,
                '}' => {
                    depth -= 1;
                    if depth == 0 {
                        return Ok(out);
                    }
                }
                _ => {}
            }
            out.push(c);
        }
        Err(())
    }
    /// Ein Argument: `{…}` oder ein einzelnes Zeichen/Kommando.
    fn arg(&mut self) -> R<Node> {
        self.skip_ws();
        match self.peek() {
            Some('{') => {
                self.i += 1;
                let row = self.row(Stop::Brace)?;
                Ok(row)
            }
            Some(_) => self.atom()?.ok_or(()),
            None => Err(()),
        }
    }
    fn delimiter(&mut self) -> R<String> {
        self.skip_ws();
        match self.peek() {
            Some('\\') => {
                self.i += 1;
                let c = self.command();
                Ok(match c.as_str() {
                    "{" | "lbrace" => "{".into(),
                    "}" | "rbrace" => "}".into(),
                    "|" | "Vert" => "‖".into(),
                    "langle" => "⟨".into(),
                    "rangle" => "⟩".into(),
                    "lfloor" => "⌊".into(),
                    "rfloor" => "⌋".into(),
                    "lceil" => "⌈".into(),
                    "rceil" => "⌉".into(),
                    _ => return Err(()),
                })
            }
            Some('.') => {
                self.i += 1;
                Ok(String::new())
            }
            Some(c) => {
                self.i += 1;
                Ok(c.to_string())
            }
            None => Err(()),
        }
    }
    fn atom(&mut self) -> R<Option<Node>> {
        self.skip_ws();
        let Some(c) = self.peek() else { return Ok(None) };
        self.i += 1;
        Ok(Some(match c {
            '\\' => {
                let cmd = self.command();
                match cmd.as_str() {
                    "frac" | "dfrac" | "tfrac" => {
                        let a = self.arg()?;
                        let b = self.arg()?;
                        Node::Frac(Box::new(a), Box::new(b))
                    }
                    "sqrt" => {
                        self.skip_ws();
                        let index = if self.peek() == Some('[') {
                            self.i += 1;
                            Some(Box::new(self.row(Stop::Bracket)?))
                        } else {
                            None
                        };
                        Node::Sqrt(index, Box::new(self.arg()?))
                    }
                    "left" => {
                        let l = self.delimiter()?;
                        let inner = self.row(Stop::Right)?;
                        let r = self.delimiter()?;
                        Node::Delim(l, Box::new(inner), r)
                    }
                    "text" | "textrm" | "mathrm" | "textbf" | "mathbf" | "operatorname" | "textit" | "mathit" | "mathsf" | "mathcal" => {
                        let t = self.raw_group()?;
                        Node::Text(t, if cmd == "mathit" || cmd == "textit" { Kind::Var } else { Kind::Upright })
                    }
                    "mathbb" => {
                        let t = self.raw_group()?;
                        Node::Text(t.chars().map(|c| super::chatmd::blackboard(&c.to_string()).map(String::from).unwrap_or(c.to_string())).collect(), Kind::Upright)
                    }
                    "overline" | "bar" => Node::Over(Box::new(self.arg()?), Accent::Line),
                    "vec" | "overrightarrow" => Node::Over(Box::new(self.arg()?), Accent::Arrow),
                    "hat" | "widehat" => Node::Over(Box::new(self.arg()?), Accent::Hat),
                    "tilde" | "widetilde" => Node::Over(Box::new(self.arg()?), Accent::Tilde),
                    "dot" => Node::Over(Box::new(self.arg()?), Accent::Dot),
                    "," | ":" | ">" => Node::Space(0.17),
                    ";" => Node::Space(0.28),
                    " " => Node::Space(0.25),
                    "!" => Node::Space(-0.1),
                    "quad" => Node::Space(1.0),
                    "qquad" => Node::Space(2.0),
                    "{" | "}" | "|" | "%" | "#" | "&" | "_" | "$" => Node::Text(if cmd == "|" { "‖".into() } else { cmd.clone() }, Kind::Upright),
                    "right" => return Err(()),
                    "displaystyle" | "textstyle" | "limits" | "nolimits" | "big" | "Big" | "bigg" | "Bigg" | "bigl" | "bigr" | "Bigl" | "Bigr" => {
                        return self.atom();
                    }
                    "begin" | "end" | "\\" | "cr" | "newline" | "hline" => return Err(()),
                    "sum" | "prod" | "coprod" | "bigcup" | "bigcap" => Node::Text(
                        match cmd.as_str() {
                            "sum" => "∑",
                            "prod" => "∏",
                            "coprod" => "∐",
                            "bigcup" => "⋃",
                            _ => "⋂",
                        }
                        .into(),
                        Kind::Big,
                    ),
                    "int" | "oint" | "iint" => Node::Text(
                        match cmd.as_str() {
                            "int" => "∫",
                            "oint" => "∮",
                            _ => "∬",
                        }
                        .into(),
                        Kind::Big,
                    ),
                    _ if FUNCS.contains(&cmd.as_str()) => Node::Text(cmd.clone(), Kind::Upright),
                    _ => match super::chatmd::symbol(&cmd) {
                        Some(sym) => {
                            let kind = if sym.chars().all(|c| OPS.contains(c)) {
                                Kind::Op
                            } else if sym.chars().all(|c| c.is_alphabetic()) && cmd.chars().next().is_some_and(|c| c.is_lowercase()) {
                                Kind::Var
                            } else {
                                Kind::Upright
                            };
                            Node::Text(sym.to_string(), kind)
                        }
                        None => Node::Text(cmd.clone(), Kind::Upright),
                    },
                }
            }
            '{' => self.row(Stop::Brace)?,
            '}' | ']' => return Err(()),
            '^' | '_' => return Err(()),
            '&' => return Err(()),
            '-' => Node::Text("−".into(), Kind::Op),
            '*' => Node::Text("∗".into(), Kind::Op),
            '\'' => Node::Text("′".into(), Kind::Upright),
            c if c.is_ascii_digit() || c == '.' => {
                let mut s = c.to_string();
                while self.peek().is_some_and(|d| d.is_ascii_digit() || d == '.' || d == ',') {
                    // „1,5“ als Zahl, „f(x, y)“ nicht: Komma nur vor einer Ziffer.
                    if self.peek() == Some(',') && !self.s.get(self.i + 1).is_some_and(|d| d.is_ascii_digit()) {
                        break;
                    }
                    s.push(self.peek().unwrap());
                    self.i += 1;
                }
                Node::Text(s, Kind::Upright)
            }
            c if c.is_alphabetic() => Node::Text(c.to_string(), Kind::Var),
            c if OPS.contains(c) => Node::Text(c.to_string(), Kind::Op),
            c => Node::Text(c.to_string(), Kind::Upright),
        }))
    }
    fn row(&mut self, stop: Stop) -> R<Node> {
        let mut items: Vec<Node> = Vec::new();
        loop {
            self.skip_ws();
            match (self.peek(), stop) {
                (None, Stop::End) => break,
                (None, _) => return Err(()),
                (Some('}'), Stop::Brace) => {
                    self.i += 1;
                    break;
                }
                (Some(']'), Stop::Bracket) => {
                    self.i += 1;
                    break;
                }
                (Some('\\'), Stop::Right) if self.s[self.i..].starts_with(&['\\', 'r', 'i', 'g', 'h', 't']) => {
                    self.i += 6;
                    break;
                }
                (Some('^') | Some('_'), _) => {
                    let base = items.pop().unwrap_or(Node::Text(String::new(), Kind::Upright));
                    let (mut sup, mut sub) = (None, None);
                    while let Some(c @ ('^' | '_')) = {
                        self.skip_ws();
                        self.peek()
                    } {
                        self.i += 1;
                        let a = Box::new(self.arg()?);
                        if c == '^' {
                            if sup.is_some() {
                                return Err(());
                            }
                            sup = Some(a);
                        } else {
                            if sub.is_some() {
                                return Err(());
                            }
                            sub = Some(a);
                        }
                    }
                    let limits = matches!(&base, Node::Text(t, k) if (*k == Kind::Big && t != "∫" && t != "∮" && t != "∬") || t == "lim" || t == "max" || t == "min" || t == "sup" || t == "inf");
                    items.push(Node::Scripts { base: Box::new(base), sup, sub, limits });
                }
                _ => match self.atom()? {
                    Some(n) => items.push(n),
                    None => break,
                },
            }
        }
        Ok(if items.len() == 1 { items.pop().unwrap() } else { Node::Row(items) })
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Stop {
    End,
    Brace,
    Bracket,
    Right,
}

pub fn parse(tex: &str) -> Option<Node> {
    let mut p = Parser { s: tex.trim().chars().collect(), i: 0 };
    let n = p.row(Stop::End).ok()?;
    Some(n)
}

/* ---------- Satz ---------- */

pub enum Item {
    /// Galley mit ihrer linken oberen Ecke (relativ zum Ursprung: links, Grundlinie).
    Text(Pos2, Arc<Galley>),
    Line(Pos2, Pos2, f32),
    Poly(Vec<Pos2>, f32),
}

pub struct MathBox {
    pub w: f32,
    pub asc: f32,
    pub desc: f32,
    pub items: Vec<Item>,
}

impl MathBox {
    fn empty() -> MathBox {
        MathBox { w: 0.0, asc: 0.0, desc: 0.0, items: Vec::new() }
    }
    fn place(&mut self, other: MathBox, dx: f32, dy: f32) {
        for it in other.items {
            self.items.push(match it {
                Item::Text(p, g) => Item::Text(p + vec2(dx, dy), g),
                Item::Line(a, b, w) => Item::Line(a + vec2(dx, dy), b + vec2(dx, dy), w),
                Item::Poly(ps, w) => Item::Poly(ps.into_iter().map(|p| p + vec2(dx, dy)).collect(), w),
            });
        }
    }
}

type Layouter<'a> = dyn FnMut(String, FontId) -> Arc<Galley> + 'a;

fn axis(size: f32) -> f32 {
    size * 0.28
}

fn text_box(lay: &mut Layouter, s: &str, font: FontId) -> MathBox {
    let size = font.size;
    let g = lay(s.to_string(), font);
    let baseline = g.rows.first().and_then(|r| r.row.glyphs.first()).map(|gl| gl.pos.y).unwrap_or(size * 0.8);
    let gs = g.size();
    // Die Galley reicht von Oberlänge bis Zeilenabstand; für den Satz zählt die Tinte
    // (Versalhöhe/Klammern ≈ 0,78 em, Unterlänge ≈ 0,24 em).
    let asc = baseline.min(size * 0.78);
    let desc = (gs.y - baseline).max(0.0).min(size * 0.24);
    MathBox { w: gs.x, asc, desc, items: vec![Item::Text(pos2(0.0, -baseline), g)] }
}

fn smaller(size: f32, f: f32) -> f32 {
    (size * f).max(8.0)
}

pub fn layout(n: &Node, size: f32, lay: &mut Layouter) -> MathBox {
    match n {
        Node::Text(t, kind) => {
            let family = if *kind == Kind::Var { FontFamily::Name(theme::ITALIC.into()) } else { FontFamily::Proportional };
            if *kind == Kind::Big {
                let mut b = text_box(lay, t, FontId::new(size * 1.6, family));
                // Grosse Operatoren auf die Achse zentrieren.
                let mid = (b.asc - b.desc) / 2.0;
                let shift = mid - axis(size);
                let mut out = MathBox { w: b.w, asc: b.asc - shift, desc: b.desc + shift, items: Vec::new() };
                let items = std::mem::take(&mut b.items);
                out.place(MathBox { items, ..MathBox::empty() }, 0.0, shift);
                return out;
            }
            let mut b = text_box(lay, t, FontId::new(size, family));
            if *kind == Kind::Var {
                // Kursive ragen rechts über: etwas Luft.
                b.w += size * 0.04;
            }
            b
        }
        Node::Space(em) => MathBox { w: em * size, ..MathBox::empty() },
        Node::Row(items) => {
            let mut out = MathBox::empty();
            let mut prev_op = true; // am Anfang: Vorzeichen, kein Abstand
            let is_func = |n: &Node| match n {
                Node::Text(t, Kind::Upright) => t.chars().count() > 1 && t.chars().all(|c| c.is_alphabetic()),
                Node::Scripts { base, .. } => matches!(&**base, Node::Text(t, Kind::Upright) if t.chars().count() > 1 && t.chars().all(|c| c.is_alphabetic())),
                _ => false,
            };
            for (i, it) in items.iter().enumerate() {
                let is_op = matches!(it, Node::Text(_, Kind::Op));
                let b = layout(it, size, lay);
                let mut gap = if is_op && !prev_op && i + 1 < items.len() { size * 0.22 } else { 0.0 };
                // „sin x“, „lim f“: dünner Abstand nach Funktionsnamen
                if i > 0 && is_func(&items[i - 1]) && !is_op && !matches!(it, Node::Text(t, _) if t == "(" || t == "," || t == ")") {
                    out.w += size * 0.17;
                }
                if is_op && prev_op {
                    gap = 0.0;
                }
                let x = out.w + gap;
                out.asc = out.asc.max(b.asc);
                out.desc = out.desc.max(b.desc);
                out.w = x + b.w + gap;
                out.place(b, x, 0.0);
                prev_op = is_op || matches!(it, Node::Text(t, _) if t == "(" || t == "[" || t == ",");
            }
            out
        }
        Node::Frac(a, b) => {
            let cs = smaller(size, 0.85);
            let num = layout(a, cs, lay);
            let den = layout(b, cs, lay);
            let t = (size * 0.06).max(1.0);
            let gap = size * 0.16;
            let pad = size * 0.12;
            let w = num.w.max(den.w) + pad * 2.0;
            let ax = axis(size);
            let mut out = MathBox::empty();
            out.w = w + pad;
            let ny = -ax - t / 2.0 - gap - num.desc;
            let dy = -ax + t / 2.0 + gap + den.asc;
            out.asc = -ny + num.asc;
            out.desc = dy + den.desc;
            let (nw, dw) = (num.w, den.w);
            out.place(num, pad / 2.0 + (w - nw) / 2.0, ny);
            out.place(den, pad / 2.0 + (w - dw) / 2.0, dy);
            out.items.push(Item::Line(pos2(pad / 2.0, -ax), pos2(pad / 2.0 + w, -ax), t));
            out
        }
        Node::Sqrt(index, c) => {
            let body = layout(c, size, lay);
            let t = (size * 0.06).max(1.0);
            let pad = size * 0.14;
            let top = -(body.asc + pad);
            let bot = body.desc + pad * 0.4;
            let hh = bot - top;
            let sw = size * 0.55;
            let mut out = MathBox::empty();
            let mut x0 = 0.0;
            if let Some(ix) = index {
                let ib = layout(ix, smaller(size, 0.55), lay);
                let iw = ib.w;
                let y = bot - hh * 0.5 - ib.desc - size * 0.05;
                out.place(ib, 0.0, y);
                x0 = (iw - sw * 0.3).max(0.0);
            }
            let pts = vec![
                pos2(x0, bot - hh * 0.42),
                pos2(x0 + sw * 0.25, bot - hh * 0.5),
                pos2(x0 + sw * 0.55, bot),
                pos2(x0 + sw, top),
                pos2(x0 + sw + body.w + pad, top),
            ];
            out.items.push(Item::Poly(pts, t));
            out.asc = -top + t;
            out.desc = bot;
            let bw = body.w;
            out.place(body, x0 + sw + pad * 0.5, 0.0);
            out.w = x0 + sw + bw + pad * 1.4;
            out
        }
        Node::Scripts { base, sup, sub, limits } => {
            let b = layout(base, size, lay);
            let ss = smaller(size, 0.7);
            let sup = sup.as_ref().map(|s| layout(s, ss, lay));
            let sub = sub.as_ref().map(|s| layout(s, ss, lay));
            let mut out = MathBox::empty();
            if *limits {
                let gap = size * 0.12;
                let w = b.w.max(sup.as_ref().map_or(0.0, |s| s.w)).max(sub.as_ref().map_or(0.0, |s| s.w));
                out.w = w;
                out.asc = b.asc;
                out.desc = b.desc;
                if let Some(s) = sup {
                    let y = -b.asc - gap - s.desc;
                    out.asc = -y + s.asc;
                    let sw = s.w;
                    out.place(s, (w - sw) / 2.0, y);
                }
                if let Some(s) = sub {
                    let y = b.desc + gap + s.asc;
                    out.desc = y + s.desc;
                    let sw = s.w;
                    out.place(s, (w - sw) / 2.0, y);
                }
                let bw = b.w;
                out.place(b, (w - bw) / 2.0, 0.0);
                out.w += size * 0.1;
                return out;
            }
            let x = b.w + size * 0.03;
            out.w = b.w;
            out.asc = b.asc;
            out.desc = b.desc;
            let (basc, bdesc) = (b.asc, b.desc);
            out.place(b, 0.0, 0.0);
            let mut right = x;
            if let Some(s) = sup {
                let up = (basc - ss * 0.45).max(size * 0.36).max(s.desc + size * 0.22);
                out.asc = out.asc.max(up + s.asc);
                right = right.max(x + s.w);
                out.place(s, x, -up);
            }
            if let Some(s) = sub {
                let down = (bdesc + ss * 0.05).max(size * 0.16).max(s.asc - size * 0.4);
                out.desc = out.desc.max(down + s.desc);
                right = right.max(x + s.w);
                out.place(s, x, down);
            }
            out.w = right + size * 0.04;
            out
        }
        Node::Delim(l, c, r) => {
            let body = layout(c, size, lay);
            let ax = axis(size);
            // Klammern so gross wie der Inhalt, um die Achse zentriert.
            let half = (body.asc - ax).max(body.desc + ax).max(size * 0.5);
            let ds = (half * 2.0 / 1.15).max(size);
            let mut out = MathBox::empty();
            let mut x = 0.0;
            let mut put = |out: &mut MathBox, d: &str, x: &mut f32| {
                if d.is_empty() {
                    return;
                }
                let b = text_box(lay, d, FontId::new(ds, FontFamily::Proportional));
                // Mitte der Klammer (etwa 0,3 em über der Grundlinie) auf die Achse.
                let dy = -ax + ds * 0.3;
                out.asc = out.asc.max(b.asc - dy);
                out.desc = out.desc.max(b.desc + dy);
                let w = b.w;
                out.place(b, *x, dy);
                *x += w;
            };
            put(&mut out, l, &mut x);
            out.asc = out.asc.max(body.asc);
            out.desc = out.desc.max(body.desc);
            let bw = body.w;
            out.place(body, x + size * 0.05, 0.0);
            x += bw + size * 0.1;
            put(&mut out, r, &mut x);
            out.w = x;
            out
        }
        Node::Over(c, accent) => {
            let body = layout(c, size, lay);
            let t = (size * 0.06).max(1.0);
            let mut out = MathBox::empty();
            out.w = body.w;
            out.desc = body.desc;
            let top = -body.asc - size * 0.1;
            match accent {
                Accent::Line => {
                    out.items.push(Item::Line(pos2(size * 0.05, top), pos2(body.w, top), t));
                    out.asc = -top + t;
                }
                _ => {
                    let sym = match accent {
                        Accent::Arrow => "→",
                        Accent::Hat => "^",
                        Accent::Tilde => "~",
                        _ => "·",
                    };
                    let ss = smaller(size, 0.7);
                    let a = text_box(lay, sym, FontId::new(ss, FontFamily::Proportional));
                    // Grundlinie des Akzents so, dass seine Tinte knapp über dem Inhalt sitzt
                    // (→ ~ · liegen mittig, ^ liegt oben im Geviert).
                    let y = top + ss * if *accent == Accent::Hat { 0.5 } else { 0.3 };
                    out.asc = (-top + ss * 0.3).max(body.asc);
                    let aw = a.w;
                    out.place(a, (body.w - aw) / 2.0 + size * 0.05, y);
                }
            }
            out.place(body, 0.0, 0.0);
            out
        }
    }
}

/// Zeigt eine abgesetzte Formel zentriert. `false`, wenn sie sich nicht setzen lässt.
pub fn show(ui: &mut Ui, color: Color32, tex: &str, size: f32, max_w: f32) -> bool {
    let Some(node) = parse(tex) else { return false };
    let lay_at = |size: f32, ui: &mut Ui| {
        ui.fonts_mut(|f| {
            let mut lay = |s: String, font: FontId| f.layout_no_wrap(s, font, Color32::PLACEHOLDER);
            layout(&node, size, &mut lay)
        })
    };
    let mut b = lay_at(size, ui);
    if b.w > max_w && b.w > 0.0 {
        b = lay_at((size * max_w / b.w).max(size * 0.55), ui);
    }
    let h = b.asc + b.desc;
    let (rect, _) = ui.allocate_exact_size(vec2(max_w, h + 6.0), Sense::hover());
    let origin = pos2(rect.left() + ((max_w - b.w) / 2.0).max(0.0), rect.top() + 3.0 + b.asc);
    let painter = ui.painter().with_clip_rect(rect.expand(2.0));
    for it in b.items {
        match it {
            Item::Text(p, g) => painter.galley(origin + p.to_vec2(), g, color),
            Item::Line(a, c, w) => {
                painter.line_segment([origin + a.to_vec2(), origin + c.to_vec2()], egui::Stroke::new(w, color));
            }
            Item::Poly(ps, w) => {
                painter.add(egui::Shape::line(ps.into_iter().map(|p| origin + p.to_vec2()).collect(), egui::Stroke::new(w, color)));
            }
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_common_formulas() {
        for ok in [
            r"\frac{a}{b}",
            r"x^2 + y^2 = z^2",
            r"\sqrt[3]{x+1}",
            r"\sum_{i=1}^{n} i = \frac{n(n+1)}{2}",
            r"\int_0^1 x^2 \, dx = \frac{1}{3}",
            r"\left( \frac{a}{b} \right)^2",
            r"\lim_{x \to 0} \frac{\sin x}{x} = 1",
            r"\mathbb{R} \setminus \{0\}",
            r"\vec{v} \cdot \overline{AB}",
            r"x_{1,2} = \frac{-b \pm \sqrt{b^2-4ac}}{2a}",
        ] {
            assert!(parse(ok).is_some(), "{ok}");
        }
        for bad in [r"\begin{pmatrix} a & b \end{pmatrix}", r"\frac{a}", r"a \\ b", r"x^"] {
            assert!(parse(bad).is_none(), "{bad}");
        }
        assert!(matches!(parse(r"\sum_{i}^{n}"), Some(Node::Scripts { limits: true, .. })));
        assert!(matches!(parse(r"\int_0^1"), Some(Node::Scripts { limits: false, .. })));
    }

    #[test]
    fn fraction_is_stacked() {
        let ctx = egui::Context::default();
        theme::install_fonts_now(&ctx);
        let mut out = None;
        let mut frame = ctx.run_ui(Default::default(), |ui| {
            let n = parse(r"\frac{1}{2}").unwrap();
            let flat = parse("12").unwrap();
            ui.fonts_mut(|f| {
                let mut lay = |s: String, font: FontId| f.layout_no_wrap(s, font, Color32::PLACEHOLDER);
                out = Some((layout(&n, 16.0, &mut lay), layout(&flat, 16.0, &mut lay)));
            });
        });
        frame.textures_delta.clear();
        let (frac, flat) = out.unwrap();
        // gestapelt: deutlich höher als eine Zeile, Bruchstrich vorhanden
        assert!(frac.asc + frac.desc > (flat.asc + flat.desc) * 1.6);
        assert!(frac.items.iter().any(|i| matches!(i, Item::Line(..))));
        assert!(frac.w < flat.w * 1.5);
    }
}
