//! Passwortschutz für Abschnitte.
//!
//! Ein geschützter Ordner enthält `.locked.json`: Salz und Argon2id-Werte, dazu ein zufälliger
//! Datenschlüssel, verschlüsselt mit dem aus dem Passwort abgeleiteten Schlüssel. Jede Datei darin
//! ist `PNENC1` + Schlüssel-ID + Nonce + XChaCha20-Poly1305. Offen liegen nur Ordner- und
//! Dateinamen (also auch Seitentitel) und `.section.json`.
//!
//! Verschlüsselt wird beim Schreiben (`fsutil::write_atomic_bytes`) und entschlüsselt beim Lesen
//! ([`read`]). Die Datenschlüssel liegen nur im Arbeitsspeicher, solange der Ordner entsperrt ist.

use crate::fsutil::{write_atomic_bytes, write_atomic_raw};
use argon2::{Algorithm, Argon2, Params, Version};
use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{XChaCha20Poly1305, XNonce};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, RwLock};

pub const MARKER: &str = ".locked.json";
const MAGIC: &[u8] = b"PNENC1";
const ID_LEN: usize = 16;
const NONCE_LEN: usize = 24;
const HEADER: usize = MAGIC.len() + ID_LEN + NONCE_LEN;

type Id = [u8; ID_LEN];
type Key = [u8; 32];

static KEYS: LazyLock<RwLock<HashMap<Id, Key>>> = LazyLock::new(Default::default);

#[derive(Serialize, Deserialize)]
struct Marker {
    v: u32,
    id: String,
    salt: String,
    memory_kib: u32,
    passes: u32,
    nonce: String,
    key: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Unprotected,
    Locked,
    Unlocked,
}

fn denied() -> io::Error {
    io::Error::new(io::ErrorKind::PermissionDenied, "Der Abschnitt ist gesperrt.")
}

fn broken(what: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, what.to_string())
}

fn random<const N: usize>() -> io::Result<[u8; N]> {
    let mut out = [0u8; N];
    getrandom::fill(&mut out).map_err(|e| io::Error::other(e.to_string()))?;
    Ok(out)
}

fn key_of(id: &Id) -> Option<Key> {
    KEYS.read().unwrap_or_else(std::sync::PoisonError::into_inner).get(id).copied()
}

fn seal(key: &Key, nonce: &[u8], data: &[u8], aad: &[u8]) -> io::Result<Vec<u8>> {
    let nonce = XNonce::try_from(nonce).map_err(|_| broken("Nonce"))?;
    XChaCha20Poly1305::new(key.into()).encrypt(&nonce, Payload { msg: data, aad }).map_err(|_| broken("Verschlüsseln fehlgeschlagen."))
}

fn open(key: &Key, nonce: &[u8], data: &[u8], aad: &[u8]) -> Option<Vec<u8>> {
    let nonce = XNonce::try_from(nonce).ok()?;
    XChaCha20Poly1305::new(key.into()).decrypt(&nonce, Payload { msg: data, aad }).ok()
}

pub fn is_sealed(data: &[u8]) -> bool {
    data.len() >= HEADER && data.starts_with(MAGIC)
}

fn id_in(data: &[u8]) -> Option<Id> {
    is_sealed(data).then(|| data[MAGIC.len()..MAGIC.len() + ID_LEN].try_into().ok())?
}

fn decrypt(data: Vec<u8>) -> io::Result<Vec<u8>> {
    let Some(id) = id_in(&data) else { return Ok(data) };
    let key = key_of(&id).ok_or_else(denied)?;
    let nonce = &data[MAGIC.len() + ID_LEN..HEADER];
    open(&key, nonce, &data[HEADER..], &data[..MAGIC.len() + ID_LEN]).ok_or_else(|| broken("Die verschlüsselte Datei ist beschädigt."))
}

fn encrypt(id: &Id, key: &Key, data: &[u8]) -> io::Result<Vec<u8>> {
    let mut out = Vec::with_capacity(HEADER + data.len() + 16);
    out.extend_from_slice(MAGIC);
    out.extend_from_slice(id);
    let nonce: [u8; NONCE_LEN] = random()?;
    let sealed = seal(key, &nonce, data, &out)?;
    out.extend_from_slice(&nonce);
    out.extend(sealed);
    Ok(out)
}

/// Wie `std::fs::read`, entschlüsselt dabei. Gesperrt ergibt `PermissionDenied`.
pub fn read(path: &Path) -> io::Result<Vec<u8>> {
    decrypt(std::fs::read(path)?)
}

pub fn read_to_string(path: &Path) -> io::Result<String> {
    String::from_utf8(read(path)?).map_err(|_| broken("Kein Text."))
}

fn marker_at(dir: &Path) -> Option<io::Result<(Marker, Id)>> {
    let raw = match std::fs::read(dir.join(MARKER)) {
        Ok(raw) => raw,
        Err(e) if matches!(e.kind(), io::ErrorKind::NotFound | io::ErrorKind::NotADirectory) => return None,
        Err(e) => return Some(Err(e)),
    };
    let parsed = serde_json::from_slice::<Marker>(&raw).ok().and_then(|m| {
        let id: Id = hex::decode(&m.id).ok()?.try_into().ok()?;
        Some((m, id))
    });
    Some(parsed.ok_or_else(|| broken("Die Schutzdatei .locked.json ist beschädigt.")))
}

/// Der geschützte Ordner, in dem `path` liegt (oder `path` selbst).
pub fn protected_root(path: &Path) -> Option<PathBuf> {
    path.ancestors().find(|a| a.join(MARKER).is_file()).map(Path::to_path_buf)
}

pub fn state(path: &Path) -> State {
    let Some(root) = protected_root(path) else { return State::Unprotected };
    match marker_at(&root) {
        Some(Ok((_, id))) if key_of(&id).is_some() => State::Unlocked,
        _ => State::Locked,
    }
}

/// Die Schlüssel-ID, die eine neue Datei an diesem Ort bekommt. Eine beschädigte Schutzdatei ist
/// ein Fehler: lieber nicht schreiben als im Klartext.
fn wanted(path: &Path) -> io::Result<Option<Id>> {
    for dir in path.ancestors().skip(1) {
        if let Some(marker) = marker_at(dir) {
            return marker.map(|m| Some(m.1));
        }
    }
    Ok(None)
}

fn exempt(path: &Path) -> bool {
    path.file_name().is_some_and(|n| n == MARKER || n == ".section.json")
}

/// Was tatsächlich auf die Platte soll. Schon Verschlüsseltes (Kopie, Import) bleibt, wie es ist.
pub fn seal_for<'a>(path: &Path, data: &'a [u8]) -> io::Result<std::borrow::Cow<'a, [u8]>> {
    if is_sealed(data) || exempt(path) {
        return Ok(data.into());
    }
    match wanted(path)? {
        None => Ok(data.into()),
        Some(id) => Ok(encrypt(&id, &key_of(&id).ok_or_else(denied)?, data)?.into()),
    }
}

fn walk(path: &Path, f: &mut impl FnMut(&Path) -> io::Result<()>) -> io::Result<()> {
    let meta = match std::fs::symlink_metadata(path) {
        Ok(m) => m,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e),
    };
    if meta.is_dir() {
        for entry in std::fs::read_dir(path)? {
            walk(&entry?.path(), f)?;
        }
    } else if meta.is_file() && !exempt(path) && !path.to_string_lossy().contains(".tmp-") {
        f(path)?;
    }
    Ok(())
}

/// Bringt eine Datei oder einen Ordner in die Form, die ihr Ort verlangt: nach dem Verschieben,
/// nach dem Einschalten des Schutzes, oder wenn ein anderes Gerät Klartext hineingelegt hat.
pub fn conform(path: &Path) -> io::Result<()> {
    walk(path, &mut |file| {
        let want = wanted(file)?;
        let raw = std::fs::read(file)?;
        if id_in(&raw) == want {
            return Ok(());
        }
        let plain = decrypt(raw)?;
        match want {
            Some(_) => write_atomic_bytes(file, &plain),
            None => write_atomic_raw(file, &plain),
        }
    })
}

fn derive(password: &str, salt: &[u8], memory_kib: u32, passes: u32) -> io::Result<Key> {
    // Grenzen, damit eine manipulierte Schutzdatei weder den Speicher sprengt noch ewig rechnet.
    if !(8 * 1024..=1024 * 1024).contains(&memory_kib) || !(1..=16).contains(&passes) {
        return Err(broken("Die Schutzdatei .locked.json ist beschädigt."));
    }
    let params = Params::new(memory_kib, passes, 1, Some(32)).map_err(|e| io::Error::other(e.to_string()))?;
    let mut key = [0u8; 32];
    Argon2::new(Algorithm::Argon2id, Version::V0x13, params).hash_password_into(password.as_bytes(), salt, &mut key).map_err(|e| io::Error::other(e.to_string()))?;
    Ok(key)
}

/// Datenschlüssel aus der Schutzdatei holen; `None` bei falschem Passwort.
fn unwrap_key(dir: &Path, password: &str) -> io::Result<Option<(Id, Key)>> {
    let (m, id) = marker_at(dir).ok_or_else(|| broken("Dieser Ordner ist nicht geschützt."))??;
    let salt = hex::decode(&m.salt).map_err(|_| broken("Salz"))?;
    let nonce = hex::decode(&m.nonce).map_err(|_| broken("Nonce"))?;
    let sealed = hex::decode(&m.key).map_err(|_| broken("Schlüssel"))?;
    let kek = derive(password, &salt, m.memory_kib, m.passes)?;
    Ok(open(&kek, &nonce, &sealed, &id).and_then(|k| k.try_into().ok()).map(|k| (id, k)))
}

fn remember(id: Id, key: Key) {
    KEYS.write().unwrap_or_else(std::sync::PoisonError::into_inner).insert(id, key);
}

/// Entsperrt den Ordner; `false` bei falschem Passwort.
pub fn unlock(dir: &Path, password: &str) -> io::Result<bool> {
    let Some((id, key)) = unwrap_key(dir, password)? else { return Ok(false) };
    remember(id, key);
    conform(dir)?;
    Ok(true)
}

pub fn lock(dir: &Path) {
    if let Some(Ok((_, id))) = marker_at(dir) {
        KEYS.write().unwrap_or_else(std::sync::PoisonError::into_inner).remove(&id);
    }
}

pub fn lock_all() {
    KEYS.write().unwrap_or_else(std::sync::PoisonError::into_inner).clear();
}

/// Ob irgendetwas entsperrt ist.
pub fn any_unlocked() -> bool {
    !KEYS.read().unwrap_or_else(std::sync::PoisonError::into_inner).is_empty()
}

fn has_marker_below(dir: &Path) -> bool {
    std::fs::read_dir(dir).into_iter().flatten().flatten().any(|e| e.path().is_dir() && (e.path().join(MARKER).is_file() || has_marker_below(&e.path())))
}

/// Schützt den Ordner und verschlüsselt, was darin liegt.
pub fn protect(dir: &Path, password: &str) -> io::Result<()> {
    if protected_root(dir).is_some() || has_marker_below(dir) {
        return Err(io::Error::other("Hier ist schon ein Passwortschutz eingerichtet."));
    }
    if password.is_empty() {
        return Err(io::Error::other("Das Passwort darf nicht leer sein."));
    }
    let (salt, nonce, key, id) = (random::<16>()?, random::<NONCE_LEN>()?, random::<32>()?, random::<ID_LEN>()?);
    let (memory_kib, passes) = (64 * 1024, 3);
    let kek = derive(password, &salt, memory_kib, passes)?;
    let marker = Marker {
        v: 1,
        id: hex::encode(id),
        salt: hex::encode(salt),
        memory_kib,
        passes,
        nonce: hex::encode(nonce),
        key: hex::encode(seal(&kek, &nonce, &key, &id)?),
    };
    remember(id, key);
    write_atomic_raw(&dir.join(MARKER), &serde_json::to_vec_pretty(&marker)?)?;
    conform(dir)
}

/// Hebt den Schutz auf; `false` bei falschem Passwort. `trash` ist der Papierkorb des
/// Speicherorts: was von hier darin liegt, wäre ohne Schutzdatei für immer unlesbar.
pub fn unprotect(dir: &Path, password: &str, trash: &Path) -> io::Result<bool> {
    let Some((id, key)) = unwrap_key(dir, password)? else { return Ok(false) };
    remember(id, key);
    let mut open_file = |file: &Path| {
        let raw = std::fs::read(file)?;
        if id_in(&raw) == Some(id) {
            write_atomic_raw(file, &decrypt(raw)?)?;
        }
        Ok(())
    };
    walk(dir, &mut open_file)?;
    walk(trash, &mut open_file)?;
    // Zuletzt: bricht es vorher ab, lässt sich alles noch einmal mit dem Passwort öffnen.
    std::fs::remove_file(dir.join(MARKER))?;
    KEYS.write().unwrap_or_else(std::sync::PoisonError::into_inner).remove(&id);
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp() -> PathBuf {
        let dir = std::env::temp_dir().join(format!("pn-lock-{}", ulid::Ulid::generate()));
        std::fs::create_dir_all(dir.join("S/.strokes/p")).unwrap();
        std::fs::write(dir.join("S/A.page.json"), "geheim").unwrap();
        std::fs::write(dir.join("S/.strokes/p/c.json"), "striche").unwrap();
        dir
    }

    fn raw(p: &Path) -> Vec<u8> {
        std::fs::read(p).unwrap()
    }

    #[test]
    fn protect_lock_unlock_and_remove() {
        let root = tmp();
        let (dir, page, chunk) = (root.join("S"), root.join("S/A.page.json"), root.join("S/.strokes/p/c.json"));
        protect(&dir, "pässwort").unwrap();
        for f in [&page, &chunk] {
            assert!(is_sealed(&raw(f)));
        }
        assert!(!String::from_utf8_lossy(&raw(&page)).contains("geheim"));
        assert_eq!(read_to_string(&page).unwrap(), "geheim");
        write_atomic_bytes(&page, b"neu").unwrap();
        assert!(is_sealed(&raw(&page)));

        lock(&dir);
        assert_eq!(state(&page), State::Locked);
        assert_eq!(read(&page).unwrap_err().kind(), io::ErrorKind::PermissionDenied);
        // Gesperrt wird nie im Klartext geschrieben.
        assert!(write_atomic_bytes(&page, b"klartext").is_err());
        assert!(!unlock(&dir, "falsch").unwrap());
        assert_eq!(state(&page), State::Locked);

        // Ein anderes Gerät hat eine Klartextdatei dazugelegt.
        std::fs::write(dir.join("B.page.json"), "offen").unwrap();
        assert!(unlock(&dir, "pässwort").unwrap());
        assert!(is_sealed(&raw(&dir.join("B.page.json"))));
        assert_eq!(read(&page).unwrap(), b"neu");

        // Hinaus verschoben: im Klartext; in den Papierkorb gelegt: beim Aufheben mit entschlüsselt.
        std::fs::rename(dir.join("B.page.json"), root.join("B.page.json")).unwrap();
        conform(&root.join("B.page.json")).unwrap();
        assert_eq!(raw(&root.join("B.page.json")), b"offen");
        std::fs::create_dir_all(root.join(".trash")).unwrap();
        std::fs::copy(&chunk, root.join(".trash/alt.json")).unwrap();
        assert!(!unprotect(&dir, "falsch", &root.join(".trash")).unwrap());
        assert!(unprotect(&dir, "pässwort", &root.join(".trash")).unwrap());
        assert_eq!(state(&page), State::Unprotected);
        assert_eq!(raw(&page), b"neu");
        assert_eq!(raw(&root.join(".trash/alt.json")), b"striche");
        std::fs::remove_dir_all(root).ok();
    }

    #[test]
    fn tampering_is_noticed_and_protection_does_not_nest() {
        let root = tmp();
        let dir = root.join("S");
        protect(&dir, "x").unwrap();
        assert!(protect(&dir, "y").is_err());
        assert!(protect(&root, "y").is_err());
        let page = dir.join("A.page.json");
        let mut data = raw(&page);
        *data.last_mut().unwrap() ^= 1;
        std::fs::write(&page, data).unwrap();
        assert_eq!(read(&page).unwrap_err().kind(), io::ErrorKind::InvalidData);
        std::fs::write(dir.join(MARKER), "{}").unwrap();
        assert!(write_atomic_bytes(&page, b"klartext").is_err());
        assert_eq!(state(&page), State::Locked);
        std::fs::remove_dir_all(root).ok();
    }
}
