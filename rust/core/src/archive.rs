//! `.projectnotes` — ein Notizbuch in einer einzigen Datei (archive.ts, byte-kompatibel).
//!
//! Aufbau (alles gzip-komprimiert):
//!   "PROJECTNOTES1\n" · 4 Byte Länge L des Kopfes (big endian) · Kopf (JSON, L Byte) · Dateiinhalte
//! Der Kopf nennt Name und die Dateien (relativer Pfad + Länge) in der Reihenfolge, in der ihre
//! Bytes danach folgen.

use crate::placeholders::PLACEHOLDER_SUFFIX;
use crate::vault::Vault;
use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::io::{Read, Write};
use std::path::{Component, Path, PathBuf};

const MAGIC: &[u8] = b"PROJECTNOTES1\n";

#[derive(Serialize, Deserialize)]
struct FileEntry {
    path: String,
    size: u64,
}

#[derive(Serialize, Deserialize)]
struct Header {
    format: String,
    v: u32,
    kind: String,
    name: String,
    files: Vec<FileEntry>,
}

fn list_files(root: &Path, dir: &str, out: &mut Vec<FileEntry>) -> Result<()> {
    let mut entries: Vec<_> = std::fs::read_dir(root.join(dir))?.flatten().collect();
    entries.sort_by_key(|e| e.file_name());
    for e in entries {
        let name = e.file_name().to_string_lossy().to_string();
        let rel = if dir.is_empty() { name.clone() } else { format!("{dir}/{name}") };
        let ft = e.file_type()?;
        if ft.is_dir() {
            if name != ".trash" {
                list_files(root, &rel, out)?;
            }
        } else if ft.is_file() {
            if name.ends_with(PLACEHOLDER_SUFFIX) {
                bail!("Das Notizbuch enthält Nextcloud-Dateien, die noch nicht heruntergeladen sind. Warte bitte, bis alles synchronisiert ist.");
            }
            out.push(FileEntry { path: rel, size: e.metadata()?.len() });
        }
    }
    Ok(())
}

/// Schreibt ein Notizbuch (Vault-Pfad) als .projectnotes-Datei.
pub fn export_notebook(vault: &Vault, notebook: &str, dest: &Path) -> Result<()> {
    let root = vault.abs(notebook)?;
    let mut files = Vec::new();
    list_files(&root, "", &mut files)?;
    let name = root.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    let header = Header { format: "project-notes".into(), v: 1, kind: "notebook".into(), name, files };
    let head = serde_json::to_vec(&header)?;
    let tmp = dest.with_extension("projectnotes.part");
    let res = (|| -> Result<()> {
        let mut gz = flate2::write::GzEncoder::new(std::io::BufWriter::new(std::fs::File::create(&tmp)?), flate2::Compression::default());
        gz.write_all(MAGIC)?;
        gz.write_all(&(head.len() as u32).to_be_bytes())?;
        gz.write_all(&head)?;
        for f in &header.files {
            let data = std::fs::read(root.join(&f.path))?;
            if data.len() as u64 != f.size {
                bail!("Eine Datei hat sich während des Exports geändert: {}", f.path);
            }
            gz.write_all(&data)?;
        }
        gz.finish()?.flush()?;
        Ok(())
    })();
    match res {
        Ok(()) => {
            std::fs::rename(&tmp, dest)?;
            Ok(())
        }
        Err(e) => {
            let _ = std::fs::remove_file(&tmp);
            Err(e)
        }
    }
}

/// Legt den Inhalt einer .projectnotes-Datei als neues Notizbuch im Speicherort an; liefert
/// den Vault-Pfad des neuen Notizbuchs.
pub fn import_notebook(vault: &Vault, file: &Path, space_id: &str) -> Result<String> {
    let invalid = || anyhow::anyhow!("Das ist keine gültige .projectnotes-Datei.");
    let raw = std::fs::read(file).context("Die Datei lässt sich nicht lesen.")?;
    let mut data = Vec::new();
    flate2::read::GzDecoder::new(&raw[..]).read_to_end(&mut data).map_err(|_| invalid())?;
    if !data.starts_with(MAGIC) || data.len() < MAGIC.len() + 4 {
        return Err(invalid());
    }
    let mut pos = MAGIC.len();
    let hl = u32::from_be_bytes(data[pos..pos + 4].try_into().unwrap()) as usize;
    pos += 4;
    let header: Header = data.get(pos..pos + hl).and_then(|h| serde_json::from_slice(h).ok()).ok_or_else(|| anyhow::anyhow!("Unbekanntes Archivformat."))?;
    pos += hl;
    if header.format != "project-notes" || header.kind != "notebook" {
        bail!("Unbekanntes Archivformat.");
    }
    let name = if header.name.trim().is_empty() { "Importiert".to_string() } else { header.name.clone() };
    let nb = vault.create_notebook(&name, space_id)?;
    let root = vault.abs(&nb)?;
    let res = (|| -> Result<()> {
        for f in &header.files {
            // Archive stammen von Fremden: nichts darf aus dem neuen Notizbuch ausbrechen.
            let rel = PathBuf::from(&f.path);
            if rel.is_absolute() || rel.components().any(|c| !matches!(c, Component::Normal(_) | Component::CurDir)) || f.path.contains('\\') && f.path.contains("..") {
                bail!("Ungültiger Pfad im Archiv: {}", f.path);
            }
            let size = f.size as usize;
            if pos + size > data.len() {
                bail!("Das Archiv ist beschädigt.");
            }
            let target = root.join(&rel);
            if let Some(parent) = target.parent() {
                std::fs::create_dir_all(parent)?;
            }
            std::fs::write(&target, &data[pos..pos + size])?;
            pos += size;
        }
        Ok(())
    })();
    if let Err(e) = res {
        let _ = std::fs::remove_dir_all(&root);
        return Err(e);
    }
    Ok(nb)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vault::SpaceEntry;

    fn vault_at(dir: &Path) -> Vault {
        let mut v = Vault::new("t");
        v.configure_spaces(&[SpaceEntry { id: "S".into(), name: "S".into(), path: dir.to_string_lossy().to_string() }]);
        v
    }

    #[test]
    fn roundtrip_and_traversal() {
        let dir = std::env::temp_dir().join(format!("pn-arch-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("NB/Sec/assets")).unwrap();
        std::fs::create_dir_all(dir.join("NB/.trash")).unwrap();
        std::fs::write(dir.join("NB/Sec/A.page.json"), "{\"v\":2}").unwrap();
        std::fs::write(dir.join("NB/Sec/assets/x.bin"), [0u8, 1, 2, 255]).unwrap();
        std::fs::write(dir.join("NB/.trash/old.page.json"), "x").unwrap();
        let v = vault_at(&dir);
        let out = dir.join("nb.projectnotes");
        export_notebook(&v, "S/NB", &out).unwrap();
        let nb = import_notebook(&v, &out, "S").unwrap();
        assert_ne!(nb, "S/NB");
        let r = v.abs(&nb).unwrap();
        assert_eq!(std::fs::read(r.join("Sec/assets/x.bin")).unwrap(), vec![0u8, 1, 2, 255]);
        assert!(!r.join(".trash").exists());

        // Bösartiges Archiv
        let head = br#"{"format":"project-notes","v":1,"kind":"notebook","name":"Evil","files":[{"path":"../../evil.txt","size":1}]}"#;
        let mut plain = MAGIC.to_vec();
        plain.extend((head.len() as u32).to_be_bytes());
        plain.extend(head);
        plain.push(b'x');
        let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
        gz.write_all(&plain).unwrap();
        std::fs::write(dir.join("evil.projectnotes"), gz.finish().unwrap()).unwrap();
        assert!(import_notebook(&v, &dir.join("evil.projectnotes"), "S").is_err());
        assert!(!dir.join("Evil").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Ein von der Electron-Fassung geschriebenes Archiv (Node zlib) lässt sich lesen.
    #[test]
    fn reads_node_archive() {
        let p = Path::new(env!("CARGO_MANIFEST_DIR")).join("testdata/electron.projectnotes");
        if !p.exists() {
            return;
        }
        let dir = std::env::temp_dir().join(format!("pn-arch2-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let v = vault_at(&dir);
        let nb = import_notebook(&v, &p, "S").unwrap();
        assert!(v.abs(&nb).unwrap().read_dir().unwrap().count() > 0);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
