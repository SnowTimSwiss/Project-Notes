//! Welche Ansicht passt zur Breite? Handy: eins nach dem anderen. Tablet: Spalten nebeneinander.

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Layout {
    /// Liste oder Seite, mit Zurück-Knopf.
    Phone,
    /// Eine Leiste (Abschnitte und Seiten) neben der Seite.
    Tablet,
    /// Abschnitte, Seiten und Seite nebeneinander.
    Wide,
}

/// Breite in Punkten (dp), nicht in Pixeln.
pub fn for_width(width: f32) -> Layout {
    match width {
        w if w < 600.0 => Layout::Phone,
        w if w < 960.0 => Layout::Tablet,
        _ => Layout::Wide,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn breakpoints() {
        assert_eq!(for_width(392.0), Layout::Phone);
        assert_eq!(for_width(800.0), Layout::Tablet);
        assert_eq!(for_width(1280.0), Layout::Wide);
    }
}
