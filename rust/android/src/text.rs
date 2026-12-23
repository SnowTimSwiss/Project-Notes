//! Textblöcke sind HTML. Der Prototyp bearbeitet nur solche ohne Formatierung, damit nichts
//! verloren geht; alle anderen werden nur angezeigt.

/// Nur Zeilenumbrüche und Zeichenverweise: dann ist Klartext verlustfrei.
pub fn is_plain(html: &str) -> bool {
    let mut rest = html;
    while let Some(start) = rest.find('<') {
        let Some(end) = rest[start..].find('>') else { return false };
        let tag = rest[start + 1..start + end].trim_end_matches('/').trim().to_ascii_lowercase();
        if !matches!(tag.as_str(), "br" | "div" | "/div" | "p" | "/p") {
            return false;
        }
        rest = &rest[start + end + 1..];
    }
    true
}

pub fn to_plain(html: &str) -> String {
    let lines = html.replace("<div><br></div>", "<div></div>").replace("<br/>", "\n").replace("<br />", "\n").replace("<br>", "\n");
    let mut out = String::new();
    let mut rest = lines.as_str();
    while let Some(start) = rest.find('<') {
        out.push_str(&rest[..start]);
        let Some(end) = rest[start..].find('>') else { break };
        let tag = &rest[start + 1..start + end];
        if (tag.starts_with("div") || tag == "p") && !out.is_empty() {
            out.push('\n');
        }
        rest = &rest[start + end + 1..];
    }
    out.push_str(rest);
    out.replace("&nbsp;", " ").replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&amp;", "&")
}

pub fn to_html(plain: &str) -> String {
    plain.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('\n', "<br>")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_text_survives_a_round_trip() {
        let t = "a < b & c\n\nd 中文";
        assert_eq!(to_plain(&to_html(t)), t);
        assert!(is_plain(&to_html(t)));
        assert_eq!(to_plain("eins<div>zwei</div><div><br></div><div>drei</div>"), "eins\nzwei\n\ndrei");
        assert!(!is_plain("<b>fett</b>"));
        assert!(!is_plain("<div data-tag=\"todo\">x</div>"));
    }
}
