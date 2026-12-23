//! Handy-Ansicht: immer nur eine Spalte (Notizbücher → Seiten → Seite).

/// Unter dieser Breite (in Punkten) gilt die Handy-Ansicht.
pub const BREAKPOINT: f32 = 600.0;

/// Bedienung mit dem Finger: auf Android, am Desktop zum Ausprobieren mit `PN_TOUCH=1`.
pub fn touch() -> bool {
    static TOUCH: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *TOUCH.get_or_init(|| cfg!(target_os = "android") || std::env::var_os("PN_TOUCH").is_some())
}

#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub enum Pane {
    #[default]
    Notebooks,
    Pages,
    Page,
}

/// Was in einer Liste angetippt wurde (auch wenn es schon gewählt war).
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Activated {
    Section,
    Page,
}

#[derive(Default)]
pub struct Compact {
    pub pane: Pane,
    section: Option<String>,
    file: Option<String>,
    started: bool,
}

impl Compact {
    /// Der Auswahl folgen: ein gewählter Abschnitt zeigt seine Seiten, eine geöffnete Seite sich selbst.
    pub fn follow(&mut self, section: Option<&str>, file: Option<&str>, activated: Option<Activated>, loading: bool) {
        if loading {
            return;
        }
        let section_changed = self.section.as_deref() != section;
        let file_changed = self.file.as_deref() != file;
        self.section = section.map(String::from);
        self.file = file.map(String::from);
        if !std::mem::replace(&mut self.started, true) {
            // Beim Start dort weitermachen, wo man war.
            self.pane = if file.is_some() { Pane::Page } else { Pane::Notebooks };
            return;
        }
        match activated {
            Some(Activated::Section) => self.pane = Pane::Pages,
            Some(Activated::Page) => self.pane = Pane::Page,
            // Suche, Verweise, Markierungen: eine andere Seite ging auf.
            None if file_changed && file.is_some() && !section_changed => self.pane = Pane::Page,
            None if file_changed && file.is_some() && self.pane == Pane::Page => {}
            None => {}
        }
    }

    /// Eine Ebene zurück; `false`, wenn es nichts mehr zum Zurückgehen gibt.
    pub fn back(&mut self) -> bool {
        match self.pane {
            Pane::Page => self.pane = Pane::Pages,
            Pane::Pages => self.pane = Pane::Notebooks,
            Pane::Notebooks => return false,
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selection_drives_pane_and_back_walks_up() {
        let mut c = Compact::default();
        c.follow(None, None, None, true);
        c.follow(None, None, None, false);
        assert_eq!(c.pane, Pane::Notebooks);
        // Abschnitt wählen öffnet nebenbei eine Seite: trotzdem zuerst die Liste.
        c.follow(Some("a"), Some("a/1"), Some(Activated::Section), false);
        assert_eq!(c.pane, Pane::Pages);
        c.follow(Some("a"), Some("a/1"), Some(Activated::Page), false);
        assert_eq!(c.pane, Pane::Page);
        assert!(c.back() && c.back());
        assert!(!c.back());
        // Aus der Suche: neue Seite, neuer Abschnitt.
        c.follow(Some("a"), Some("a/2"), None, false);
        assert_eq!(c.pane, Pane::Page);
    }
}
