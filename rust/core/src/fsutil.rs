//! Kleine Dateihilfen: atomar schreiben, mtime in ms (wie Node `mtimeMs`), Verschieben über
//! Dateisystemgrenzen.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

pub fn mtime_ms(path: &Path) -> Option<f64> {
    let m = std::fs::metadata(path).ok()?.modified().ok()?;
    let d = m.duration_since(UNIX_EPOCH).ok()?;
    Some(d.as_secs_f64() * 1000.0)
}

pub fn write_atomic(path: &Path, data: &str) -> std::io::Result<()> {
    write_atomic_bytes(path, data.as_bytes())
}

pub fn write_atomic_bytes(path: &Path, data: &[u8]) -> std::io::Result<()> {
    // In geschützten Abschnitten wird hier verschlüsselt.
    write_atomic_raw(path, &crate::lock::seal_for(path, data)?)
}

/// Schreibt die Bytes so, wie sie sind.
pub(crate) fn write_atomic_raw(path: &Path, data: &[u8]) -> std::io::Result<()> {
    let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    let stamp = std::time::SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0);
    let tmp = path.with_file_name(format!("{name}.tmp-{}-{stamp}", std::process::id()));
    // Erst auf die Platte, dann umbenennen: sonst kann nach einem Stromausfall eine leere Datei
    // unter dem richtigen Namen liegen.
    let written = std::fs::File::create(&tmp).and_then(|mut f| {
        f.write_all(data)?;
        sync(&f)
    });
    match written.and_then(|_| std::fs::rename(&tmp, path)) {
        Ok(()) => {
            sync_dir(path);
            Ok(())
        }
        Err(e) => {
            let _ = std::fs::remove_file(&tmp);
            Err(e)
        }
    }
}

/// Kopiert `from` in eine Zwischendatei in `dir` und berechnet dabei die SHA-256-Summe.
pub(crate) fn copy_hashed(from: &Path, dir: &Path) -> std::io::Result<(Vec<u8>, PathBuf)> {
    use sha2::{Digest, Sha256};
    use std::io::Read;
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let mut src = std::fs::File::open(from)?;
    let tmp = dir.join(format!("import.tmp-{}-{n}", std::process::id()));
    let mut copy = || -> std::io::Result<Vec<u8>> {
        let mut out = std::fs::File::create(&tmp)?;
        let mut sum = Sha256::new();
        let mut buf = vec![0u8; 1 << 20];
        loop {
            let k = src.read(&mut buf)?;
            if k == 0 {
                break;
            }
            sum.update(&buf[..k]);
            out.write_all(&buf[..k])?;
        }
        sync(&out)?;
        Ok(sum.finalize().to_vec())
    };
    match copy() {
        Ok(sum) => Ok((sum, tmp)),
        Err(e) => {
            let _ = std::fs::remove_file(&tmp);
            Err(e)
        }
    }
}

/// Wie `File::sync_all`; Dateisysteme, die das gar nicht kennen, sind kein Fehler.
pub fn sync(file: &std::fs::File) -> std::io::Result<()> {
    match file.sync_all() {
        Err(e) if matches!(e.kind(), std::io::ErrorKind::Unsupported | std::io::ErrorKind::InvalidInput) => Ok(()),
        other => other,
    }
}

/// Damit auch das Umbenennen selbst einen Stromausfall übersteht (nur unter Unix möglich).
pub fn sync_dir(of: &Path) {
    #[cfg(unix)]
    if let Some(dir) = of.parent().and_then(|d| std::fs::File::open(d).ok()) {
        let _ = dir.sync_all();
    }
    #[cfg(not(unix))]
    let _ = of;
}

pub fn read_json<T: serde::de::DeserializeOwned>(path: &Path) -> Option<T> {
    let raw = crate::lock::read_to_string(path).ok()?;
    serde_json::from_str(&raw).ok()
}

/// rename() scheitert über Dateisystemgrenzen (EXDEV) — dann kopieren und das Original entfernen.
pub fn move_file(from: &Path, to: &Path) -> std::io::Result<()> {
    match std::fs::rename(from, to) {
        Ok(()) => Ok(()),
        Err(e) if is_cross_device(&e) => {
            std::fs::copy(from, to)?;
            std::fs::remove_file(from)
        }
        Err(e) => Err(e),
    }
}

pub fn is_cross_device(e: &std::io::Error) -> bool {
    e.kind() == std::io::ErrorKind::CrossesDevices || e.raw_os_error() == Some(18)
}

pub fn copy_dir_all(from: &Path, to: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(to)?;
    for e in std::fs::read_dir(from)? {
        let e = e?;
        let dest = to.join(e.file_name());
        if e.file_type()?.is_dir() {
            copy_dir_all(&e.path(), &dest)?;
        } else if !dest.exists() {
            std::fs::copy(e.path(), dest)?;
        }
    }
    Ok(())
}

pub fn move_dir(from: &Path, to: &Path, keep_source: bool) -> std::io::Result<()> {
    if let Some(p) = to.parent() {
        std::fs::create_dir_all(p)?;
    }
    if !keep_source && !to.exists() {
        match std::fs::rename(from, to) {
            Ok(()) => return Ok(()),
            Err(e) if is_cross_device(&e) => {}
            Err(e) => return Err(e),
        }
    }
    std::fs::create_dir_all(to)?;
    for e in std::fs::read_dir(from)? {
        let e = e?;
        let dest = to.join(e.file_name());
        if !dest.exists() {
            std::fs::copy(e.path(), dest)?;
        }
    }
    if !keep_source {
        std::fs::remove_dir_all(from)?;
    }
    Ok(())
}

/// Hängt " 2", " 3" … an, bis der Name frei ist.
pub fn unique_path(dir: &Path, base: &str, suffix: &str) -> PathBuf {
    let mut candidate = dir.join(format!("{base}{suffix}"));
    let mut n = 2;
    while candidate.exists() || placeholder_exists(&candidate) {
        candidate = dir.join(format!("{base} {n}{suffix}"));
        n += 1;
    }
    candidate
}

fn placeholder_exists(p: &Path) -> bool {
    let mut s = p.as_os_str().to_owned();
    s.push(crate::placeholders::PLACEHOLDER_SUFFIX);
    Path::new(&s).exists()
}

/// Zeitstempel wie `new Date().toISOString().replace(/[:.]/g, '-').slice(0, 19)`.
pub fn stamp() -> String {
    let iso = crate::types::now_iso().replace([':', '.'], "-");
    iso.chars().take(19).collect()
}

/// Wie `localeCompare(b, 'de')` für Ordnernamen: ohne Gross/Klein, Umlaute wie Grundbuchstaben.
pub fn de_collate(a: &str, b: &str) -> std::cmp::Ordering {
    fn key(s: &str) -> String {
        s.chars()
            .map(|c| match c {
                'ä' | 'Ä' => 'a',
                'ö' | 'Ö' => 'o',
                'ü' | 'Ü' => 'u',
                'é' | 'è' | 'ê' | 'É' => 'e',
                'à' | 'â' => 'a',
                'ß' => 's',
                c => c.to_lowercase().next().unwrap_or(c),
            })
            .collect()
    }
    key(a).cmp(&key(b)).then_with(|| a.cmp(b))
}

/// JSON wie `JSON.stringify` in der Electron-Fassung: ganze Zahlen ohne `.0`.
/// So bleiben Dateien Byte für Byte gleich, wenn beide Fassungen dieselbe Seite schreiben.
struct JsFmt<F>(F);

impl<F: serde_json::ser::Formatter> serde_json::ser::Formatter for JsFmt<F> {
    fn write_f64<W: ?Sized + std::io::Write>(&mut self, w: &mut W, value: f64) -> std::io::Result<()> {
        if value.is_finite() && value.fract() == 0.0 && value.abs() < 1e21 {
            // -0 schreibt JS als 0
            let i = if value == 0.0 { 0 } else { value as i64 };
            if (i as f64) == value || value == 0.0 {
                return write!(w, "{i}");
            }
        }
        if !value.is_finite() {
            return w.write_all(b"null");
        }
        self.0.write_f64(w, value)
    }
    fn begin_array<W: ?Sized + std::io::Write>(&mut self, w: &mut W) -> std::io::Result<()> {
        self.0.begin_array(w)
    }
    fn end_array<W: ?Sized + std::io::Write>(&mut self, w: &mut W) -> std::io::Result<()> {
        self.0.end_array(w)
    }
    fn begin_array_value<W: ?Sized + std::io::Write>(&mut self, w: &mut W, first: bool) -> std::io::Result<()> {
        self.0.begin_array_value(w, first)
    }
    fn end_array_value<W: ?Sized + std::io::Write>(&mut self, w: &mut W) -> std::io::Result<()> {
        self.0.end_array_value(w)
    }
    fn begin_object<W: ?Sized + std::io::Write>(&mut self, w: &mut W) -> std::io::Result<()> {
        self.0.begin_object(w)
    }
    fn end_object<W: ?Sized + std::io::Write>(&mut self, w: &mut W) -> std::io::Result<()> {
        self.0.end_object(w)
    }
    fn begin_object_key<W: ?Sized + std::io::Write>(&mut self, w: &mut W, first: bool) -> std::io::Result<()> {
        self.0.begin_object_key(w, first)
    }
    fn end_object_key<W: ?Sized + std::io::Write>(&mut self, w: &mut W) -> std::io::Result<()> {
        self.0.end_object_key(w)
    }
    fn begin_object_value<W: ?Sized + std::io::Write>(&mut self, w: &mut W) -> std::io::Result<()> {
        self.0.begin_object_value(w)
    }
    fn end_object_value<W: ?Sized + std::io::Write>(&mut self, w: &mut W) -> std::io::Result<()> {
        self.0.end_object_value(w)
    }
}

pub fn to_json<T: serde::Serialize + ?Sized>(v: &T) -> serde_json::Result<String> {
    let mut out = Vec::new();
    let mut ser = serde_json::Serializer::with_formatter(&mut out, JsFmt(serde_json::ser::CompactFormatter));
    v.serialize(&mut ser)?;
    Ok(String::from_utf8(out).unwrap_or_default())
}

pub fn to_json_pretty<T: serde::Serialize + ?Sized>(v: &T) -> serde_json::Result<String> {
    let mut out = Vec::new();
    let mut ser = serde_json::Serializer::with_formatter(&mut out, JsFmt(serde_json::ser::PrettyFormatter::with_indent(b"  ")));
    v.serialize(&mut ser)?;
    Ok(String::from_utf8(out).unwrap_or_default())
}

#[cfg(test)]
mod json_tests {
    #[test]
    fn atomic_write_replaces_or_keeps_the_old_file_and_leaves_no_temp() {
        use super::write_atomic;
        let dir = std::env::temp_dir().join(format!("pn-atomic-{}", ulid::Ulid::generate()));
        std::fs::create_dir_all(dir.join("ziel")).unwrap();
        let file = dir.join("a.json");
        write_atomic(&file, "alt").unwrap();
        write_atomic(&file, "neu").unwrap();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "neu");
        // Ein Ordner lässt sich nicht überschreiben: Fehler, und nichts bleibt liegen.
        std::fs::write(dir.join("ziel/x"), "x").unwrap();
        assert!(write_atomic(&dir.join("ziel"), "y").is_err());
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 2);
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn js_numbers() {
        let v = serde_json::json!({"a": 112.0, "b": 0.5, "c": -0.0, "d": [1.0, 2.25], "e": 3});
        assert_eq!(super::to_json(&v).unwrap(), r#"{"a":112,"b":0.5,"c":0,"d":[1,2.25],"e":3}"#);
    }
}
