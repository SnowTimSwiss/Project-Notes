//! Den localStorage der Electron-Fassung lesen (Chromium: `<userData>/Local Storage/leveldb`).
//!
//! Dort lagen Spaltenbreiten, Stiftfarbe, Ausschnitt je Seite, „vorher fragen“ beim Assistenten
//! usw. Die Rust-Fassung hält das in `settings.json` unter `ui`; beim ersten Start wird es von hier
//! übernommen, damit das Update nicht alles auf die Vorgaben zurücksetzt.
//!
//! LevelDB wird nur gelesen, nicht geöffnet oder gesperrt: das Schreibprotokoll (`*.log`) und die
//! Tabellen (`*.ldb`/`*.sst`, Blöcke roh oder mit Snappy). Pro Schlüssel gilt der Eintrag mit der
//! höchsten Sequenznummer; ein Löschvermerk entfernt ihn.
//!
//! Chromiums Schlüssel: `_<origin>\0<schlüssel>`, wobei der Schlüssel mit `\x01` (Latin-1) oder
//! `\x00` (UTF-16LE) beginnt; Werte ebenso.

use std::collections::HashMap;
use std::path::Path;

/// Alle Einträge eines Ursprungs (z. B. `file://`). Fehlt der Ordner, ist das Ergebnis leer.
pub fn read_origin(dir: &Path, origin: &str) -> HashMap<String, String> {
    let mut out = HashMap::new();
    for (origin_of, key, value) in read_all(dir) {
        if origin_of == origin {
            out.insert(key, value);
        }
    }
    out
}

/// Alle Einträge aller Ursprünge: (Ursprung, Schlüssel, Wert).
pub fn read_all(dir: &Path) -> Vec<(String, String, String)> {
    let raw = read_leveldb(dir);
    let mut out = Vec::new();
    for (k, v) in raw {
        let Some(rest) = k.strip_prefix(b"_") else { continue };
        let Some(nul) = rest.iter().position(|b| *b == 0) else { continue };
        let origin = String::from_utf8_lossy(&rest[..nul]).to_string();
        let (Some(key), Some(value)) = (decode_string(&rest[nul + 1..]), decode_string(&v)) else { continue };
        out.push((origin, key, value));
    }
    out
}

fn decode_string(b: &[u8]) -> Option<String> {
    match b.first()? {
        1 => Some(b[1..].iter().map(|c| *c as char).collect()),
        0 => {
            let u: Vec<u16> = b[1..].chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
            String::from_utf16(&u).ok()
        }
        _ => None,
    }
}

/// Der jüngste Stand jedes Schlüssels in der Datenbank.
pub fn read_leveldb(dir: &Path) -> HashMap<Vec<u8>, Vec<u8>> {
    // Schlüssel → (Sequenz, Wert oder None = gelöscht)
    let mut latest: HashMap<Vec<u8>, (u64, Option<Vec<u8>>)> = HashMap::new();
    let mut put = |k: Vec<u8>, seq: u64, v: Option<Vec<u8>>| {
        if latest.get(&k).map(|(s, _)| seq >= *s).unwrap_or(true) {
            latest.insert(k, (seq, v));
        }
    };
    let Ok(entries) = std::fs::read_dir(dir) else { return HashMap::new() };
    for e in entries.flatten() {
        let name = e.file_name().to_string_lossy().to_string();
        let Ok(bytes) = std::fs::read(e.path()) else { continue };
        if name.ends_with(".log") {
            read_log(&bytes, &mut put);
        } else if name.ends_with(".ldb") || name.ends_with(".sst") {
            let _ = read_table(&bytes, &mut put);
        }
    }
    latest.into_iter().filter_map(|(k, (_, v))| v.map(|v| (k, v))).collect()
}

fn varint(b: &[u8], i: &mut usize) -> Option<u64> {
    let mut v = 0u64;
    let mut shift = 0;
    loop {
        let c = *b.get(*i)?;
        *i += 1;
        v |= ((c & 0x7f) as u64) << shift;
        if c & 0x80 == 0 {
            return Some(v);
        }
        shift += 7;
        if shift > 63 {
            return None;
        }
    }
}

fn slice<'a>(b: &'a [u8], i: &mut usize) -> Option<&'a [u8]> {
    let n = varint(b, i)? as usize;
    let s = b.get(*i..*i + n)?;
    *i += n;
    Some(s)
}

// ------------------------------------------------------------------ Schreibprotokoll

const BLOCK: usize = 32 * 1024;

/// Die Datensätze im Protokoll (Blöcke à 32 KiB, Datensätze ggf. über Blöcke verteilt).
fn read_log(b: &[u8], put: &mut impl FnMut(Vec<u8>, u64, Option<Vec<u8>>)) {
    let mut record: Vec<u8> = Vec::new();
    let mut pos = 0;
    while pos + 7 <= b.len() {
        let left = BLOCK - pos % BLOCK;
        if left < 7 {
            pos += left;
            continue;
        }
        let len = u16::from_le_bytes([b[pos + 4], b[pos + 5]]) as usize;
        let kind = b[pos + 6];
        let start = pos + 7;
        let Some(data) = b.get(start..start + len) else { break };
        pos = start + len;
        match kind {
            1 => {
                // vollständig
                read_batch(data, put);
                record.clear();
            }
            2 => {
                record.clear();
                record.extend_from_slice(data);
            }
            3 => record.extend_from_slice(data),
            4 => {
                record.extend_from_slice(data);
                read_batch(&record, put);
                record.clear();
            }
            _ => {
                // 0 = vorbelegter, leerer Rest eines Blocks
                pos += BLOCK - pos % BLOCK;
            }
        }
    }
}

/// Ein WriteBatch: Sequenz (8), Anzahl (4), dann Einträge (1 = setzen, 0 = löschen).
fn read_batch(b: &[u8], put: &mut impl FnMut(Vec<u8>, u64, Option<Vec<u8>>)) {
    if b.len() < 12 {
        return;
    }
    let seq = u64::from_le_bytes(b[..8].try_into().unwrap());
    let count = u32::from_le_bytes(b[8..12].try_into().unwrap()) as u64;
    let mut i = 12;
    for n in 0..count {
        let Some(tag) = b.get(i).copied() else { return };
        i += 1;
        let Some(k) = slice(b, &mut i) else { return };
        match tag {
            1 => {
                let Some(v) = slice(b, &mut i) else { return };
                put(k.to_vec(), seq + n, Some(v.to_vec()));
            }
            0 => put(k.to_vec(), seq + n, None),
            _ => return,
        }
    }
}

// ------------------------------------------------------------------ Tabellen

fn read_table(b: &[u8], put: &mut impl FnMut(Vec<u8>, u64, Option<Vec<u8>>)) -> Option<()> {
    if b.len() < 48 {
        return None;
    }
    let footer = &b[b.len() - 48..];
    if footer[40..] != 0xdb4775248b80fb57u64.to_le_bytes() {
        return None;
    }
    let mut i = 0;
    let _meta = (varint(footer, &mut i)?, varint(footer, &mut i)?);
    let index = (varint(footer, &mut i)? as usize, varint(footer, &mut i)? as usize);
    let index = block(b, index.0, index.1)?;
    for (_, handle) in block_entries(&index) {
        let mut j = 0;
        let (off, size) = (varint(&handle, &mut j)? as usize, varint(&handle, &mut j)? as usize);
        let Some(data) = block(b, off, size) else { continue };
        for (ikey, value) in block_entries(&data) {
            if ikey.len() < 8 {
                continue;
            }
            let (user, trailer) = ikey.split_at(ikey.len() - 8);
            let t = u64::from_le_bytes(trailer.try_into().unwrap());
            let (seq, kind) = (t >> 8, t & 0xff);
            put(user.to_vec(), seq, if kind == 1 { Some(value) } else { None });
        }
    }
    Some(())
}

/// Einen Block lesen; danach folgen 1 Byte Kompression und 4 Byte Prüfsumme.
fn block(b: &[u8], off: usize, size: usize) -> Option<Vec<u8>> {
    let raw = b.get(off..off + size)?;
    match *b.get(off + size)? {
        0 => Some(raw.to_vec()),
        1 => snap::raw::Decoder::new().decompress_vec(raw).ok(),
        _ => None,
    }
}

/// Die Einträge eines Blocks (Schlüssel mit gemeinsamem Präfix zum Vorgänger).
fn block_entries(b: &[u8]) -> Vec<(Vec<u8>, Vec<u8>)> {
    let mut out = Vec::new();
    if b.len() < 4 {
        return out;
    }
    let restarts = u32::from_le_bytes(b[b.len() - 4..].try_into().unwrap()) as usize;
    let Some(end) = b.len().checked_sub(4 + 4 * restarts) else { return out };
    let mut i = 0;
    let mut key: Vec<u8> = Vec::new();
    while i < end {
        let (Some(shared), Some(unshared), Some(vlen)) = (varint(b, &mut i), varint(b, &mut i), varint(b, &mut i)) else { break };
        let (shared, unshared, vlen) = (shared as usize, unshared as usize, vlen as usize);
        if shared > key.len() || i + unshared + vlen > end {
            break;
        }
        key.truncate(shared);
        key.extend_from_slice(&b[i..i + unshared]);
        i += unshared;
        out.push((key.clone(), b[i..i + vlen].to_vec()));
        i += vlen;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn latin1(s: &str) -> Vec<u8> {
        let mut v = vec![1u8];
        v.extend(s.bytes());
        v
    }

    fn key(origin: &str, k: &str) -> Vec<u8> {
        let mut v = format!("_{origin}").into_bytes();
        v.push(0);
        v.extend(latin1(k));
        v
    }

    fn batch(seq: u64, ops: &[(&[u8], Option<&[u8]>)]) -> Vec<u8> {
        let mut b = seq.to_le_bytes().to_vec();
        b.extend((ops.len() as u32).to_le_bytes());
        for (k, v) in ops {
            b.push(if v.is_some() { 1 } else { 0 });
            b.push(k.len() as u8);
            b.extend(*k);
            if let Some(v) = v {
                b.push(v.len() as u8);
                b.extend(*v);
            }
        }
        b
    }

    fn record(kind: u8, data: &[u8]) -> Vec<u8> {
        let mut r = vec![0, 0, 0, 0];
        r.extend((data.len() as u16).to_le_bytes());
        r.push(kind);
        r.extend(data);
        r
    }

    #[test]
    fn log_mit_ueberschreiben_und_loeschen() {
        let dir = std::env::temp_dir().join(format!("pn-ls-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (a, b, c) = (key("file://", "ui-theme"), key("file://", "ui-nb-width"), key("file://", "weg"));
        let mut log = record(1, &batch(1, &[(&a, Some(&latin1("light"))), (&c, Some(&latin1("x")))]));
        log.extend(record(1, &batch(3, &[(&a, Some(&latin1("dark"))), (&b, Some(&latin1("300"))), (&c, None)])));
        // UTF-16-Wert
        let mut utf16 = vec![0u8];
        utf16.extend("Größe".encode_utf16().flat_map(|u| u.to_le_bytes()));
        log.extend(record(1, &batch(6, &[(&key("file://", "u"), Some(&utf16)), (&key("http://localhost:5173", "ui-theme"), Some(&latin1("light")))])));
        std::fs::write(dir.join("000003.log"), log).unwrap();
        let m = read_origin(&dir, "file://");
        assert_eq!(m.get("ui-theme").map(String::as_str), Some("dark"));
        assert_eq!(m.get("ui-nb-width").map(String::as_str), Some("300"));
        assert_eq!(m.get("u").map(String::as_str), Some("Größe"));
        assert!(!m.contains_key("weg"));
        assert_eq!(m.len(), 3);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Gegen einen echten Chromium-Ordner: PN_LOCALSTORAGE_DIR=…/Local Storage/leveldb cargo test
    #[test]
    fn echter_chromium_ordner() {
        let Ok(dir) = std::env::var("PN_LOCALSTORAGE_DIR") else { return };
        let mut all = read_all(Path::new(&dir));
        all.sort();
        for (o, k, v) in &all {
            println!("{o} | {k} = {}", v.chars().take(80).collect::<String>());
        }
        assert!(!all.is_empty());
    }
}
