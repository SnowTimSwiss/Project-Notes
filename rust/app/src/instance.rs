//! Nur eine laufende App (Electron `requestSingleInstanceLock`): ein zweiter Start reicht seine
//! Argumente (z. B. eine doppelt angeklickte .projectnotes-Datei) an die erste weiter und endet.
//!
//! Die erste Instanz lauscht auf 127.0.0.1 an einem zufälligen Port; Port und ein zufälliges
//! Kennwort stehen in einer Datei im Benutzerordner der App, die nur der Benutzer lesen kann.

use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver};
use std::time::Duration;

const FILE: &str = "instance.lock";

pub struct Instance {
    pub rx: Receiver<Vec<String>>,
    file: PathBuf,
    token: String,
}

impl Drop for Instance {
    fn drop(&mut self) {
        // Nur die eigene Datei entfernen (nicht die einer neueren Instanz).
        if std::fs::read_to_string(&self.file).map(|s| s.contains(&self.token)).unwrap_or(false) {
            let _ = std::fs::remove_file(&self.file);
        }
    }
}

fn token() -> String {
    use std::hash::{BuildHasher, Hasher};
    let mut out = String::new();
    for i in 0..4 {
        let mut h = std::collections::hash_map::RandomState::new().build_hasher();
        h.write_u64(i ^ std::process::id() as u64);
        h.write_u128(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0));
        out.push_str(&format!("{:016x}", h.finish()));
    }
    out
}

/// Ok(Some) = wir sind die erste Instanz; Ok(None) = weitergereicht, bitte beenden.
pub fn acquire(dir: &Path, args: &[String], wake: impl Fn() + Send + 'static) -> Option<Instance> {
    let file = dir.join(FILE);
    // Lässt sich der alte Port belegen, hört dort niemand mehr zu (die App wurde abgeschossen).
    // Das ist sofort klar; ein Verbindungsversuch liefe unter Windows in die volle Wartezeit.
    let mut reused = None;
    if let Ok(s) = std::fs::read_to_string(&file) {
        let mut parts = s.split_whitespace();
        if let (Some(port), Some(tok)) = (parts.next().and_then(|p| p.parse::<u16>().ok()), parts.next()) {
            reused = TcpListener::bind(("127.0.0.1", port)).ok();
            let connect = || TcpStream::connect_timeout(&([127, 0, 0, 1], port).into(), Duration::from_millis(500)).ok();
            if let Some(mut c) = if reused.is_some() { None } else { connect() } {
                let _ = c.set_read_timeout(Some(Duration::from_secs(2)));
                let mut msg = format!("{tok}\n");
                for a in args {
                    msg.push_str(&a.replace('\n', " "));
                    msg.push('\n');
                }
                msg.push('\n');
                if c.write_all(msg.as_bytes()).is_ok() {
                    // Auf die Bestätigung warten: sonst war es ein fremder Dienst am alten Port.
                    let mut ok = String::new();
                    if BufReader::new(&c).read_line(&mut ok).is_ok() && ok.trim() == "ok" {
                        return None;
                    }
                }
            }
        }
    }
    // Erste Instanz
    let listener = reused.or_else(|| TcpListener::bind(("127.0.0.1", 0)).ok());
    let (tx, rx) = channel();
    let tok = token();
    if let Some(l) = listener {
        let port = l.local_addr().map(|a| a.port()).unwrap_or(0);
        let _ = std::fs::create_dir_all(dir);
        let _ = write_private(&file, &format!("{port} {tok}\n"));
        let tok2 = tok.clone();
        std::thread::spawn(move || {
            for c in l.incoming().flatten() {
                let _ = c.set_read_timeout(Some(Duration::from_secs(2)));
                let mut r = BufReader::new(&c);
                let mut first = String::new();
                if r.read_line(&mut first).is_err() || first.trim() != tok2 {
                    continue;
                }
                let mut args = Vec::new();
                loop {
                    let mut l = String::new();
                    match r.read_line(&mut l) {
                        Ok(0) => break,
                        Ok(_) if l.trim_end_matches(['\n', '\r']).is_empty() => break,
                        Ok(_) => args.push(l.trim_end_matches(['\n', '\r']).to_string()),
                        Err(_) => break,
                    }
                }
                let _ = (&c).write_all(b"ok\n");
                if tx.send(args).is_err() {
                    return;
                }
                wake();
            }
        });
    }
    Some(Instance { rx, file, token: tok })
}

fn write_private(path: &Path, s: &str) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        let mut f = std::fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(path)?;
        f.write_all(s.as_bytes())
    }
    #[cfg(not(unix))]
    {
        std::fs::write(path, s)
    }
}

/// .projectnotes-Dateien unter den Argumenten (index.ts `archivesIn`).
pub fn archives_in(args: &[String]) -> Vec<PathBuf> {
    args.iter().filter(|a| !a.starts_with('-') && a.to_lowercase().ends_with(".projectnotes")).map(PathBuf::from).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stale_lock_does_not_delay_the_start() {
        let dir = std::env::temp_dir().join(format!("pn-inst-alt-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        // Ein eben noch belegter Port, an dem jetzt niemand mehr zuhört.
        let port = TcpListener::bind(("127.0.0.1", 0)).unwrap().local_addr().unwrap().port();
        std::fs::write(dir.join(FILE), format!("{port} altes-kennwort\n")).unwrap();
        let t = std::time::Instant::now();
        let first = acquire(&dir, &[], || {}).expect("erste");
        assert!(t.elapsed() < Duration::from_millis(300), "{:?}", t.elapsed());
        assert!(acquire(&dir, &["/x/b.projectnotes".into()], || {}).is_none());
        assert_eq!(first.rx.recv_timeout(Duration::from_secs(2)).unwrap().len(), 1);
        drop(first);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn second_instance_hands_over() {
        let dir = std::env::temp_dir().join(format!("pn-inst-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let first = acquire(&dir, &[], || {}).expect("erste");
        assert!(acquire(&dir, &["/x/a.projectnotes".into()], || {}).is_none());
        let got = first.rx.recv_timeout(Duration::from_secs(2)).unwrap();
        assert_eq!(archives_in(&got), vec![PathBuf::from("/x/a.projectnotes")]);
        drop(first);
        assert!(!dir.join(FILE).exists());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
