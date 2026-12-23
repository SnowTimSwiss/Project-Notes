//! Brücke zur Bildschirmtastatur. winit reicht unter Android keinen Text durch, darum liest die
//! App den Zustand von GameTextInput selbst: Text und Auswahl, gezählt in UTF-16-Einheiten.

/// Zeichenposition → UTF-16-Position (Java).
pub fn to_utf16(text: &str, chars: usize) -> usize {
    text.chars().take(chars).map(char::len_utf16).sum()
}

/// UTF-16-Position → Zeichenposition; mitten in einem Ersatzpaar wird aufgerundet.
pub fn to_chars(text: &str, utf16: usize) -> usize {
    let mut units = 0;
    text.chars().take_while(|c| {
        let before = units;
        units += c.len_utf16();
        before < utf16
    })
    .count()
}

#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Field {
    pub text: String,
    /// Auswahl in Zeichen; Anfang gleich Ende ist die Schreibmarke.
    pub start: usize,
    pub end: usize,
}

/// Wer hat sich seit dem letzten Bild geändert?
#[derive(PartialEq, Eq, Debug)]
pub enum Sync {
    Nothing,
    /// Die Tastatur hat getippt: ins Textfeld übernehmen.
    FromKeyboard,
    /// Im Textfeld wurde getippt oder die Marke versetzt: an die Tastatur melden.
    ToKeyboard,
}

/// `last` ist der Stand, auf dem beide zuletzt übereinstimmten. Die Tastatur gewinnt.
pub fn decide(last: &Field, keyboard: &Field, widget: &Field) -> Sync {
    if keyboard != last {
        Sync::FromKeyboard
    } else if widget != last {
        Sync::ToKeyboard
    } else {
        Sync::Nothing
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn utf16_positions() {
        let t = "a😀中b";
        assert_eq!(to_utf16(t, 2), 3);
        assert_eq!(to_chars(t, 3), 2);
        assert_eq!(to_chars(t, 2), 2);
        assert_eq!(to_chars(t, 99), 4);
    }

    #[test]
    fn keyboard_wins() {
        let f = |t: &str| Field { text: t.into(), start: 0, end: 0 };
        assert_eq!(decide(&f("a"), &f("a"), &f("a")), Sync::Nothing);
        assert_eq!(decide(&f("a"), &f("ab"), &f("ac")), Sync::FromKeyboard);
        assert_eq!(decide(&f("a"), &f("a"), &f("ac")), Sync::ToKeyboard);
    }
}
