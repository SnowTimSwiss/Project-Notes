//! KI-Schlüssel im Schlüsselbund des Systems (Windows-Anmeldeinformationen, Secret Service unter
//! Linux, Schlüsselbund unter macOS) statt im Klartext in `settings.json`.
//!
//! Der Schlüsselbund kann langsam sein oder fehlen (z. B. kein Secret-Service-Dienst, oder eine
//! D-Bus-Aktivierung, die hängt). Deshalb läuft jeder Zugriff in einem eigenen Thread; die
//! Oberfläche liest nur den Zwischenspeicher. Ist der Schlüsselbund nicht nutzbar, bleiben die
//! Schlüssel wie bisher in `settings.json`.

use pn_core::settings::{AiSettings, Settings};
use std::collections::HashMap;
use std::sync::mpsc::{channel, Sender};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::Duration;

const SERVICE: &str = "Project Notes";

#[derive(Clone, Copy, PartialEq, Debug)]
enum Status {
    Probing,
    Ready,
    Unavailable,
}

struct Store {
    status: Mutex<Status>,
    ready: Condvar,
    cache: Mutex<HashMap<String, Option<String>>>,
    writer: Mutex<Sender<(String, Option<String>)>>,
    /// Ein Schreibzugriff ist gescheitert: die Schlüssel aus dem Zwischenspeicher müssen zurück
    /// in `settings.json`.
    failed: Mutex<bool>,
}

static STORE: OnceLock<Arc<Store>> = OnceLock::new();

fn entry(id: &str) -> Option<keyring::Entry> {
    keyring::Entry::new(SERVICE, &format!("ai-key:{id}")).ok()
}

fn read(id: &str) -> Result<Option<String>, ()> {
    let e = entry(id).ok_or(())?;
    match e.get_password() {
        Ok(k) => Ok(Some(k)),
        Err(keyring::Error::NoEntry) => Ok(None),
        Err(_) => Err(()),
    }
}

/// Schreibt, liest und löscht einen Probe-Eintrag: nur wenn alles klappt, wird der Schlüsselbund benutzt.
fn probe_write() -> bool {
    let Some(e) = entry("probe") else { return false };
    let r = e.set_password("ok").is_ok() && matches!(e.get_password().as_deref(), Ok("ok"));
    let _ = e.delete_credential();
    if !r {
        eprintln!("Schlüsselbund nicht nutzbar; KI-Schlüssel bleiben in settings.json");
    }
    r
}

/// Startet den Schlüsselbund-Thread und liest die Schlüssel der bekannten Profile vor.
pub fn init(settings: &Settings) {
    let ids: Vec<String> = settings.ai().profiles.iter().map(|p| p.id.clone()).collect();
    STORE.get_or_init(|| {
        let (tx, rx) = channel::<(String, Option<String>)>();
        let store = Arc::new(Store {
            status: Mutex::new(Status::Probing),
            ready: Condvar::new(),
            cache: Mutex::new(HashMap::new()),
            writer: Mutex::new(tx),
            failed: Mutex::new(false),
        });
        let s = store.clone();
        let _ = std::thread::Builder::new().name("keyring".into()).spawn(move || {
            // Probe: ein Lesezugriff zeigt, ob der Dienst wirklich antwortet.
            let mut ok = keyring::Entry::store_status().is_ok() && probe_write();
            if ok {
                let mut found = HashMap::new();
                for id in ids {
                    match read(&id) {
                        Ok(k) => {
                            found.insert(id, k);
                        }
                        Err(()) => {
                            ok = false;
                            break;
                        }
                    }
                }
                s.cache.lock().unwrap().extend(found);
            }
            *s.status.lock().unwrap() = if ok { Status::Ready } else { Status::Unavailable };
            s.ready.notify_all();
            if !ok {
                return;
            }
            // Schreiben der Reihe nach; jede Tasteneingabe im Schlüssel-Feld landet hier,
            // darum nur den jeweils letzten Wert eines Profils schreiben.
            while let Ok(first) = rx.recv() {
                let mut batch: Vec<(String, Option<String>)> = vec![first];
                std::thread::sleep(Duration::from_millis(400));
                batch.extend(rx.try_iter());
                let mut last: Vec<(String, Option<String>)> = Vec::new();
                for (id, k) in batch {
                    last.retain(|(i, _)| i != &id);
                    last.push((id, k));
                }
                for (id, k) in last {
                    let res = match entry(&id) {
                        None => Err("Eintrag nicht anlegbar".to_string()),
                        Some(e) => match &k {
                            Some(k) => e.set_password(k).map_err(|e| e.to_string()),
                            None => match e.delete_credential() {
                                Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
                                Err(e) => Err(e.to_string()),
                            },
                        },
                    };
                    if let Err(err) = res {
                        // Nicht verlieren: ab jetzt wieder settings.json benutzen (siehe `migrate`).
                        eprintln!("Schlüsselbund: Schreiben fehlgeschlagen ({err}); Schlüssel bleiben in settings.json");
                        *s.status.lock().unwrap() = Status::Unavailable;
                        *s.failed.lock().unwrap() = true;
                    }
                }
            }
        });
        store
    });
}

/// Wartet höchstens kurz auf die Probe; `true`, wenn der Schlüsselbund benutzt wird.
fn available() -> Option<&'static Arc<Store>> {
    let s = STORE.get()?;
    let guard = s.status.lock().unwrap();
    let (guard, _) = s.ready.wait_timeout_while(guard, Duration::from_millis(1500), |st| *st == Status::Probing).unwrap();
    (*guard == Status::Ready).then_some(s)
}

/// KI-Einstellungen mit den Schlüsseln aus dem Schlüsselbund.
pub fn load_ai(settings: &Settings) -> AiSettings {
    let mut ai = settings.ai();
    if let Some(s) = available() {
        let cache = s.cache.lock().unwrap();
        for p in &mut ai.profiles {
            if p.api_key.is_none() {
                p.api_key = cache.get(&p.id).cloned().flatten();
            }
        }
    }
    ai
}

/// Speichert die KI-Einstellungen; Schlüssel gehen in den Schlüsselbund, wenn er nutzbar ist.
pub fn save_ai(settings: &mut Settings, ai: &AiSettings) {
    let Some(s) = available() else {
        settings.set_ai(ai);
        return;
    };
    let mut stripped = ai.clone();
    {
        let mut cache = s.cache.lock().unwrap();
        let tx = s.writer.lock().unwrap();
        for p in &mut stripped.profiles {
            let key = p.api_key.take().filter(|k| !k.is_empty());
            let old = cache.get(&p.id).cloned().flatten();
            if old != key {
                cache.insert(p.id.clone(), key.clone());
                let _ = tx.send((p.id.clone(), key));
            }
        }
        // Gelöschte Profile: ihren Schlüssel auch aus dem Schlüsselbund entfernen.
        let gone: Vec<String> = cache.keys().filter(|id| !ai.profiles.iter().any(|p| &p.id == *id)).cloned().collect();
        for id in gone {
            if cache.remove(&id).flatten().is_some() {
                let _ = tx.send((id, None));
            }
        }
    }
    settings.set_ai(&stripped);
}

/// Schlüssel, die noch im Klartext in `settings.json` stehen, in den Schlüsselbund verschieben.
/// Wird einmal aufgerufen, sobald die Probe fertig ist (ohne die Oberfläche zu blockieren).
pub fn migrate(settings: &mut Settings) -> bool {
    let Some(s) = STORE.get() else { return true };
    recover(s, settings);
    match *s.status.lock().unwrap() {
        Status::Probing => return false,
        Status::Unavailable => return true,
        Status::Ready => {}
    }
    if settings.ai().profiles.iter().any(|p| p.api_key.as_deref().is_some_and(|k| !k.is_empty())) {
        let ai = load_ai(settings);
        save_ai(settings, &ai);
    }
    true
}

/// Nach einem Schreibfehler: die Schlüssel aus dem Zwischenspeicher zurück in `settings.json`.
fn recover(s: &Store, settings: &mut Settings) {
    if !std::mem::take(&mut *s.failed.lock().unwrap()) {
        return;
    }
    let mut ai = settings.ai();
    let cache = s.cache.lock().unwrap();
    for p in &mut ai.profiles {
        if p.api_key.is_none() {
            p.api_key = cache.get(&p.id).cloned().flatten();
        }
    }
    drop(cache);
    settings.set_ai(&ai);
}

/// Jeden Frame: billig, holt nach einem Schreibfehler die Schlüssel zurück.
pub fn poll(settings: &mut Settings) {
    if let Some(s) = STORE.get() {
        if *s.failed.lock().unwrap() {
            recover(s, settings);
        }
    }
}
