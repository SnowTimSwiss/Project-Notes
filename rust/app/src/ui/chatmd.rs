//! Das bisschen Markdown im Chat (util/chatMarkdown.tsx) samt LaTeX → Unicode (util/mathText.ts).
//! Es entsteht nie Markup: nur Textabschnitte mit Schriftauszeichnung.

use regex::{Captures, Regex};
use std::sync::LazyLock;

pub(crate) fn blackboard(c: &str) -> Option<&'static str> {
    Some(match c {
        "N" => "ℕ",
        "Z" => "ℤ",
        "Q" => "ℚ",
        "R" => "ℝ",
        "C" => "ℂ",
        "P" => "ℙ",
        "H" => "ℍ",
        "E" => "𝔼",
        _ => return None,
    })
}

const SYMBOLS: &[(&str, &str)] = &[
    ("cdot", "·"), ("times", "×"), ("div", "÷"), ("pm", "±"), ("mp", "∓"), ("leq", "≤"), ("le", "≤"), ("geq", "≥"), ("ge", "≥"),
    ("neq", "≠"), ("ne", "≠"), ("approx", "≈"), ("equiv", "≡"), ("sim", "∼"), ("propto", "∝"), ("in", "∈"), ("notin", "∉"), ("ni", "∋"),
    ("subset", "⊂"), ("subseteq", "⊆"), ("supset", "⊃"), ("supseteq", "⊇"), ("cup", "∪"), ("cap", "∩"), ("setminus", "∖"),
    ("emptyset", "∅"), ("varnothing", "∅"), ("forall", "∀"), ("exists", "∃"), ("nexists", "∄"), ("land", "∧"), ("lor", "∨"),
    ("neg", "¬"), ("lnot", "¬"), ("to", "→"), ("rightarrow", "→"), ("longrightarrow", "⟶"), ("leftarrow", "←"),
    ("leftrightarrow", "↔"), ("Rightarrow", "⇒"), ("Leftarrow", "⇐"), ("Leftrightarrow", "⇔"), ("mapsto", "↦"), ("infty", "∞"),
    ("partial", "∂"), ("nabla", "∇"), ("sum", "∑"), ("prod", "∏"), ("int", "∫"), ("oint", "∮"), ("cdots", "⋯"), ("ldots", "…"),
    ("dots", "…"), ("vdots", "⋮"), ("angle", "∠"), ("perp", "⊥"), ("parallel", "∥"), ("deg", "°"), ("alpha", "α"), ("beta", "β"),
    ("gamma", "γ"), ("delta", "δ"), ("epsilon", "ε"), ("varepsilon", "ε"), ("zeta", "ζ"), ("eta", "η"), ("theta", "θ"), ("iota", "ι"),
    ("kappa", "κ"), ("lambda", "λ"), ("mu", "μ"), ("nu", "ν"), ("xi", "ξ"), ("pi", "π"), ("rho", "ρ"), ("sigma", "σ"), ("tau", "τ"),
    ("upsilon", "υ"), ("phi", "φ"), ("varphi", "φ"), ("chi", "χ"), ("psi", "ψ"), ("omega", "ω"), ("Gamma", "Γ"), ("Delta", "Δ"),
    ("Theta", "Θ"), ("Lambda", "Λ"), ("Xi", "Ξ"), ("Pi", "Π"), ("Sigma", "Σ"), ("Phi", "Φ"), ("Psi", "Ψ"), ("Omega", "Ω"),
];

/// Unicode-Zeichen eines TeX-Kommandos (`leq` → „≤“).
pub(crate) fn symbol(cmd: &str) -> Option<&'static str> {
    SYMBOLS.iter().find(|(k, _)| *k == cmd).map(|(_, v)| *v)
}

const SUPER: &[(char, char)] = &[
    ('0', '⁰'), ('1', '¹'), ('2', '²'), ('3', '³'), ('4', '⁴'), ('5', '⁵'), ('6', '⁶'), ('7', '⁷'), ('8', '⁸'), ('9', '⁹'),
    ('+', '⁺'), ('-', '⁻'), ('=', '⁼'), ('(', '⁽'), (')', '⁾'), ('n', 'ⁿ'), ('i', 'ⁱ'),
];
const SUB: &[(char, char)] = &[
    ('0', '₀'), ('1', '₁'), ('2', '₂'), ('3', '₃'), ('4', '₄'), ('5', '₅'), ('6', '₆'), ('7', '₇'), ('8', '₈'), ('9', '₉'),
    ('+', '₊'), ('-', '₋'), ('=', '₌'), ('(', '₍'), (')', '₎'), ('a', 'ₐ'), ('e', 'ₑ'), ('i', 'ᵢ'), ('j', 'ⱼ'), ('k', 'ₖ'),
    ('m', 'ₘ'), ('n', 'ₙ'), ('o', 'ₒ'), ('p', 'ₚ'), ('r', 'ᵣ'), ('s', 'ₛ'), ('t', 'ₜ'), ('u', 'ᵤ'), ('x', 'ₓ'),
];

fn shift(body: &str, table: &[(char, char)], mark: &str) -> String {
    let out: Option<String> = body.chars().map(|c| table.iter().find(|(k, _)| *k == c).map(|(_, v)| *v)).collect();
    match out {
        Some(s) if !body.is_empty() => s,
        _ => {
            if body.chars().count() > 1 {
                format!("{mark}({body})")
            } else {
                format!("{mark}{body}")
            }
        }
    }
}

macro_rules! re {
    ($name:ident, $pat:expr) => {
        static $name: LazyLock<Regex> = LazyLock::new(|| Regex::new($pat).unwrap());
    };
}

re!(SIZING, r"\\(left|right|big|Big|bigg|Bigg|displaystyle|limits)\b");
re!(SPACING, r"\\[,;!: ]");
re!(BB, r"\\mathbb\{([A-Z])\}");
re!(TEXTLIKE, r"\\(?:mathrm|mathbf|mathit|mathcal|mathsf|text|textbf|textit|operatorname)\{([^{}]*)\}");
re!(FRAC, r"\\frac\{([^{}]*)\}\{([^{}]*)\}");
re!(SQRT, r"\\sqrt\{([^{}]*)\}");
re!(OVERLINE, r"\\overline\{([^{}]*)\}");
re!(SUP_GROUP, r"\^\{([^{}]*)\}");
re!(SUP_ONE, r"\^(\w)");
re!(SUB_GROUP, r"_\{([^{}]*)\}");
re!(SUB_ONE, r"_(\w)");
re!(COMMAND, r"\\([A-Za-z]+)");
re!(BRACES, r"[{}]");
re!(SPACES, r"\s{2,}");
re!(DISPLAY, r"\$\$([\s\S]+?)\$\$");
re!(PAREN, r"\\\(([\s\S]+?)\\\)");
re!(INLINE, r"\$([^$\n]+?)\$");
re!(FORMULA_ONLY, r"^[A-Za-z0-9^_{}()+\-*/=<>,.\s|]+$");

fn convert(tex: &str) -> String {
    let mut out = SIZING.replace_all(tex, "").into_owned();
    out = SPACING.replace_all(&out, " ").into_owned();
    out = BB.replace_all(&out, |c: &Captures| blackboard(&c[1]).unwrap_or(&c[1]).to_string()).into_owned();
    out = TEXTLIKE.replace_all(&out, "$1").into_owned();
    out = FRAC.replace_all(&out, "($1)/($2)").into_owned();
    out = SQRT.replace_all(&out, "√($1)").into_owned();
    out = OVERLINE.replace_all(&out, "${1}\u{0304}").into_owned();
    out = SUP_GROUP.replace_all(&out, |c: &Captures| shift(&c[1], SUPER, "^")).into_owned();
    out = SUP_ONE.replace_all(&out, |c: &Captures| shift(&c[1], SUPER, "^")).into_owned();
    out = SUB_GROUP.replace_all(&out, |c: &Captures| shift(&c[1], SUB, "_")).into_owned();
    out = SUB_ONE.replace_all(&out, |c: &Captures| shift(&c[1], SUB, "_")).into_owned();
    out = COMMAND
        .replace_all(&out, |c: &Captures| SYMBOLS.iter().find(|(k, _)| *k == &c[1]).map(|(_, v)| v.to_string()).unwrap_or_else(|| c[1].to_string()))
        .into_owned();
    out = BRACES.replace_all(&out, "").into_owned();
    SPACES.replace_all(&out, " ").trim().to_string()
}

pub fn math_to_unicode(text: &str) -> String {
    if !text.contains('$') && !text.contains("\\(") {
        return text.to_string();
    }
    let a = DISPLAY.replace_all(text, |c: &Captures| convert(&c[1]));
    let b = PAREN.replace_all(&a, |c: &Captures| convert(&c[1]));
    INLINE
        .replace_all(&b, |c: &Captures| {
            let body = &c[1];
            if body.contains('\\') || FORMULA_ONLY.is_match(body) { convert(body) } else { c[0].to_string() }
        })
        .into_owned()
}

/* ---------- Inline ---------- */

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Style {
    Plain,
    Bold,
    Italic,
    Code,
}

/// **fett**, *kursiv*, `code` — der Rest bleibt Text.
pub fn inline(raw: &str) -> Vec<(Style, String)> {
    let text = math_to_unicode(raw);
    let chars: Vec<char> = text.chars().collect();
    let mut out: Vec<(Style, String)> = Vec::new();
    let mut plain = String::new();
    let mut i = 0;
    let flush = |plain: &mut String, out: &mut Vec<(Style, String)>| {
        if !plain.is_empty() {
            out.push((Style::Plain, std::mem::take(plain)));
        }
    };
    let find = |from: usize, pat: &[char], stop_newline: bool| -> Option<usize> {
        let mut j = from;
        while j + pat.len() <= chars.len() {
            if stop_newline && chars[j] == '\n' {
                return None;
            }
            if chars[j..j + pat.len()] == *pat {
                return Some(j);
            }
            j += 1;
        }
        None
    };
    while i < chars.len() {
        let c = chars[i];
        if c == '*' && chars.get(i + 1) == Some(&'*') {
            if let Some(end) = find(i + 2, &['*', '*'], false) {
                let body: String = chars[i + 2..end].iter().collect();
                if !body.is_empty() && !body.contains('*') {
                    flush(&mut plain, &mut out);
                    out.push((Style::Bold, body));
                    i = end + 2;
                    continue;
                }
            }
        } else if c == '`' {
            if let Some(end) = find(i + 1, &['`'], false) {
                if end > i + 1 {
                    flush(&mut plain, &mut out);
                    out.push((Style::Code, chars[i + 1..end].iter().collect()));
                    i = end + 1;
                    continue;
                }
            }
        } else if c == '*' {
            let prev_ok = i == 0 || !(chars[i - 1] == '*' || chars[i - 1].is_alphanumeric() || chars[i - 1] == '_');
            if prev_ok {
                if let Some(end) = find(i + 1, &['*'], true) {
                    if end > i + 1 && chars.get(end + 1) != Some(&'*') {
                        flush(&mut plain, &mut out);
                        out.push((Style::Italic, chars[i + 1..end].iter().collect()));
                        i = end + 1;
                        continue;
                    }
                }
            }
        }
        plain.push(c);
        i += 1;
    }
    flush(&mut plain, &mut out);
    out
}

/* ---------- Blöcke ---------- */

#[derive(Clone, Debug, PartialEq)]
pub enum Block {
    P(Vec<String>),
    H(u8, String),
    Ul(Vec<String>),
    Ol(Vec<String>),
    Code(Vec<String>),
    Hr,
    /// Abgesetzte Formel (TeX ohne `$$`)
    Math(String),
}

re!(HR, r"^(-{3,}|\*{3,}|_{3,})$");
re!(HEADING, r"^(#{1,3})\s+(.*)$");
re!(BULLET, r"^\s*[-*+]\s+(.*)$");
re!(NUMBERED, r"^\s*\d+[.)]\s+(.*)$");
re!(FENCE, r"^\s*```");

pub fn blocks_of(text: &str) -> Vec<Block> {
    let mut blocks: Vec<Block> = Vec::new();
    let mut fence = false;
    // Offene abgesetzte Formel: (Inhalt, schliessendes Zeichen)
    let mut math: Option<(String, &str)> = None;
    for raw in text.replace("\r\n", "\n").replace('\r', "\n").split('\n') {
        let line = raw.trim_end();
        if !fence {
            let t = line.trim();
            if let Some((body, close)) = &mut math {
                if let Some(rest) = t.strip_suffix(*close) {
                    body.push(' ');
                    body.push_str(rest);
                    blocks.push(Block::Math(body.trim().to_string()));
                    math = None;
                } else {
                    body.push(' ');
                    body.push_str(t);
                }
                continue;
            }
            let mut handled = false;
            for (open, close) in [("$$", "$$"), ("\\[", "\\]")] {
                if let Some(rest) = t.strip_prefix(open) {
                    if let Some(inner) = rest.strip_suffix(close) {
                        if !inner.trim().is_empty() {
                            blocks.push(Block::Math(inner.trim().to_string()));
                            handled = true;
                        }
                    } else if !rest.contains(close) {
                        math = Some((rest.to_string(), close));
                        handled = true;
                    }
                    break;
                }
            }
            if handled {
                continue;
            }
        }
        if FENCE.is_match(line) {
            if fence {
                fence = false;
            } else {
                fence = true;
                blocks.push(Block::Code(Vec::new()));
            }
            continue;
        }
        if fence {
            if let Some(Block::Code(l)) = blocks.last_mut() {
                l.push(raw.to_string());
            }
            continue;
        }
        if line.trim().is_empty() {
            continue;
        }
        if HR.is_match(line.trim()) {
            blocks.push(Block::Hr);
            continue;
        }
        if let Some(c) = HEADING.captures(line.trim()) {
            blocks.push(Block::H(c[1].len() as u8, c[2].to_string()));
            continue;
        }
        if let Some(c) = BULLET.captures(line) {
            match blocks.last_mut() {
                Some(Block::Ul(l)) => l.push(c[1].to_string()),
                _ => blocks.push(Block::Ul(vec![c[1].to_string()])),
            }
            continue;
        }
        if let Some(c) = NUMBERED.captures(line) {
            match blocks.last_mut() {
                Some(Block::Ol(l)) => l.push(c[1].to_string()),
                _ => blocks.push(Block::Ol(vec![c[1].to_string()])),
            }
            continue;
        }
        match blocks.last_mut() {
            Some(Block::P(l)) => l.push(line.trim().to_string()),
            _ => blocks.push(Block::P(vec![line.trim().to_string()])),
        }
    }
    if let Some((body, close)) = math {
        let open = if close == "$$" { "$$" } else { "\\[" };
        blocks.push(Block::P(vec![format!("{open}{body}")]));
    }
    blocks
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn math() {
        assert_eq!(math_to_unicode("$\\mathbb{N}$ und $x^2$"), "ℕ und x²");
        assert_eq!(math_to_unicode("12 $ pro Monat"), "12 $ pro Monat");
        assert_eq!(math_to_unicode("$a_{i}$"), "aᵢ");
        assert_eq!(math_to_unicode("$\\frac{1}{2} \\leq x$"), "(1)/(2) ≤ x");
    }

    #[test]
    fn display_math_blocks() {
        let b = blocks_of("Die Lösung:\n$$x = \\frac{1}{2}$$\nund\n$$\n\\sum_{i=1}^n i\n= 3\n$$\n\\[a^2\\]\nText $$a$$ mitten drin");
        assert_eq!(b[1], Block::Math("x = \\frac{1}{2}".into()));
        assert_eq!(b[3], Block::Math("\\sum_{i=1}^n i = 3".into()));
        assert_eq!(b[4], Block::Math("a^2".into()));
        assert!(matches!(&b[5], Block::P(_)));
        // nicht geschlossen: bleibt Text
        assert!(matches!(&blocks_of("$$x = 1")[0], Block::P(_)));
    }

    #[test]
    fn markdown() {
        assert_eq!(inline("a **b** *c* `d`"), vec![(Style::Plain, "a ".into()), (Style::Bold, "b".into()), (Style::Plain, " ".into()), (Style::Italic, "c".into()), (Style::Plain, " ".into()), (Style::Code, "d".into())]);
        assert_eq!(inline("2*3*4"), vec![(Style::Plain, "2*3*4".into())]);
        let b = blocks_of("# Titel\nText\nweiter\n\n- a\n- b\n1. x\n```\ncode\n```\n---");
        assert_eq!(
            b,
            vec![Block::H(1, "Titel".into()), Block::P(vec!["Text".into(), "weiter".into()]), Block::Ul(vec!["a".into(), "b".into()]), Block::Ol(vec!["x".into()]), Block::Code(vec!["code".into()]), Block::Hr]
        );
    }
}
