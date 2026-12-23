//! Notizen im privaten Ordner der App, im selben Format wie am Desktop.

use pn_core::vault::{SpaceEntry, Vault};
use std::path::Path;

pub fn open(dir: &Path) -> anyhow::Result<Vault> {
    let root = dir.join("Notizen");
    let fresh = !root.join("vault.json").exists();
    if fresh {
        std::fs::create_dir_all(&root)?;
        Vault::init_space(&root)?;
    }
    let mut vault = Vault::new("android");
    vault.configure_spaces(&[SpaceEntry { id: "lokal".into(), name: "Auf diesem Gerät".into(), path: root.to_string_lossy().into() }]);
    if fresh {
        seed(&vault)?;
    }
    Ok(vault)
}

fn seed(vault: &Vault) -> anyhow::Result<()> {
    let notebook = vault.create_notebook("Ausprobieren", "lokal")?;
    let section = vault.create_section(&notebook, "Erste Schritte")?;
    let file = vault.create_page(&section, "Willkommen")?;
    let mut page = vault.read_page(&file, true)?.page;
    page.elements.push(text_element(24.0, 24.0, "Tippe auf diesen Text, um ihn zu bearbeiten.<br>Mit dem Stift kannst du überall schreiben."));
    vault.write_page(&file, &page, None, &mut Vec::new())?;
    Ok(())
}

pub fn text_element(x: f64, y: f64, html: &str) -> pn_core::PageElement {
    pn_core::PageElement::Text(pn_core::TextElement { id: ulid::Ulid::generate().to_string(), x, y, w: 320.0, z: 1.0, html: html.into(), extra: Default::default() })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn creates_a_vault_the_desktop_app_understands() {
        let dir = std::env::temp_dir().join(format!("pn-android-{}", ulid::Ulid::generate()));
        let mut vault = open(&dir).unwrap();
        let tree = vault.read_tree();
        let page = &tree.notebooks[0].sections[0].pages[0];
        assert_eq!(page.title, "Willkommen");
        assert_eq!(vault.read_page(&page.file, true).unwrap().page.elements.len(), 1);
        // Ein zweiter Start legt nichts doppelt an.
        assert_eq!(open(&dir).unwrap().read_tree().notebooks.len(), 1);
        std::fs::remove_dir_all(dir).ok();
    }
}
