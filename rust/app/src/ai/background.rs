//! Handschrift im Hintergrund abschreiben, damit die Suche sie findet. Läuft in einem eigenen
//! Thread und nur, wenn gerade niemand schreibt und der Assistent nichts tut: eine Seite nach der
//! anderen, ein Block nach dem anderen, zuletzt Geändertes zuerst. Abgeschrieben wird nur, was
//! sich geändert hat (der Block-Hash steht im `.ink.json`).

use super::bridge::Bridge;
use super::provider::{Cancel, Provider};
use super::tools::Transcriber;
use super::provider::is_local;
use pn_core::ai::group_ink;
use pn_core::settings::{AiProfile, AiSettings};
use pn_core::vault::Vault;
use pn_core::PAGE_SUFFIX;
use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};

/// So lange muss Ruhe sein, bevor das Modell Rechenleistung bekommt.
const IDLE: Duration = Duration::from_secs(30);
const RESCAN: Duration = Duration::from_secs(300);
const TICK: Duration = Duration::from_secs(5);
const TIMEOUT: Duration = Duration::from_secs(300);
const MAX_BACKOFF: Duration = Duration::from_secs(1800);

/// Womit und wo abgeschrieben wird.
#[derive(Clone)]
pub struct Config {
    pub vault: Arc<Vault>,
    pub profile: AiProfile,
    /// Vom Benutzer festgelegter Modellname; leer = selbst wählen.
    pub model: String,
    /// Ohne ausdrückliche Wahl darf nichts den Rechner verlassen.
    pub local_only: bool,
    /// (Speicherort-ID, Ordner)
    pub spaces: Vec<(String, PathBuf)>,
}

struct Shared {
    config: Mutex<Option<Config>>,
    last_input: Mutex<Instant>,
    assistant_busy: AtomicBool,
    cancel: Cancel,
    status: Mutex<Status>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Status {
    pub waiting: usize,
    /// Das Modell, das gerade benutzt wird.
    pub model: Option<String>,
    pub error: Option<String>,
}

pub struct Background {
    shared: Arc<Shared>,
    bridge: Option<Bridge>,
}

impl Background {
    pub fn new() -> Background {
        let shared = Shared {
            config: Mutex::new(None),
            last_input: Mutex::new(Instant::now()),
            assistant_busy: AtomicBool::new(false),
            cancel: Arc::new(AtomicBool::new(false)),
            status: Mutex::new(Status::default()),
        };
        Background { shared: Arc::new(shared), bridge: None }
    }

    /// Der Thread startet erst, wenn die Abschrift zum ersten Mal eingeschaltet ist.
    pub fn configure(&mut self, config: Option<Config>, bridge: impl FnOnce() -> Bridge) {
        let on = config.is_some();
        *lock(&self.shared.config) = config;
        self.shared.cancel.store(!on, Ordering::Relaxed);
        if on && self.bridge.is_none() {
            let bridge = bridge();
            self.bridge = Some(bridge.clone());
            let shared = self.shared.clone();
            let _ = std::thread::Builder::new().name("abschrift".into()).spawn(move || work(shared, bridge));
        }
    }

    pub fn activity(&self) {
        *lock(&self.shared.last_input) = Instant::now();
    }

    pub fn set_assistant_busy(&self, busy: bool) {
        self.shared.assistant_busy.store(busy, Ordering::Relaxed);
    }

    pub fn status(&self) -> Status {
        lock(&self.shared.status).clone()
    }
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn backoff(failures: u32) -> Duration {
    Duration::from_secs(60 << failures.saturating_sub(1).min(10)).min(MAX_BACKOFF)
}

struct Candidate {
    file: String,
    ink_changed: SystemTime,
}

fn newest_in(dir: &Path) -> Option<SystemTime> {
    std::fs::read_dir(dir).ok()?.flatten().filter_map(|e| e.metadata().ok()?.modified().ok()).max()
}

/// Modelle, die ein lokales Ollama nur an die Cloud weiterreicht.
pub fn is_cloud_model(name: &str) -> bool {
    name.ends_with(":cloud") || name.ends_with("-cloud")
}

/// Das Profil für die Abschrift. Ohne Wahl nur eines auf diesem Rechner, bevorzugt das aktive.
/// Ein gelöschtes, fest gewähltes Profil fällt nicht still auf ein anderes zurück.
pub fn pick_profile<'a>(ai: &'a AiSettings, chosen: &str) -> Option<&'a AiProfile> {
    if !chosen.is_empty() {
        return ai.profiles.iter().find(|p| p.id == chosen);
    }
    let local = |p: &&AiProfile| is_local(&p.base_url);
    ai.profiles.iter().filter(local).find(|p| p.id == ai.active_id).or_else(|| ai.profiles.iter().find(local))
}

/// Der eingestellte Name, wenn er Bilder lesen kann; sonst das kleinste installierte, das es
/// kann (schont Arbeitsspeicher und Akku).
fn pick_model(preferred: &str, local_only: bool, installed: &[String], vision: impl Fn(&str) -> Option<bool>) -> Option<String> {
    let allowed = |m: &str| !local_only || !is_cloud_model(m);
    let known = installed.iter().any(|m| m == preferred || m.strip_suffix(":latest") == Some(preferred));
    if known && allowed(preferred) && vision(preferred) != Some(false) {
        return Some(preferred.to_string());
    }
    installed.iter().find(|m| allowed(m) && vision(m) == Some(true)).cloned()
}

fn resolve_model(config: &Config) -> Result<String, String> {
    let profile = &config.profile;
    if !config.model.is_empty() {
        if config.local_only && is_cloud_model(&config.model) {
            return Err("Dieses Modell läuft in der Cloud. Wähle dafür das Profil ausdrücklich aus.".into());
        }
        return Ok(config.model.clone());
    }
    let preferred = profile.vision_model.clone().filter(|m| !m.is_empty()).unwrap_or_else(|| profile.model.clone());
    if profile.provider != "ollama" {
        return Ok(preferred);
    }
    let provider = Provider::for_profile(profile);
    let installed: Vec<String> = provider.ollama_installed()?.into_iter().map(|m| m.0).collect();
    pick_model(&preferred, config.local_only, &installed, |m| provider.ollama_vision(m))
        .ok_or_else(|| "Kein installiertes Modell kann Bilder lesen. Installiere eines, zum Beispiel mit `ollama pull gemma4`.".to_string())
}

/// Seiten mit Strichen, die seit dem letzten Durchgang neu sind; zuletzt Geändertes zuerst.
fn scan(spaces: &[(String, PathBuf)], done: &HashMap<String, SystemTime>) -> VecDeque<Candidate> {
    fn walk(dir: &Path, rel: &str, done: &HashMap<String, SystemTime>, out: &mut Vec<Candidate>) {
        let Ok(entries) = std::fs::read_dir(dir) else { return };
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            if name.starts_with('.') || name == "assets" {
                continue;
            }
            let path = entry.path();
            let rel = format!("{rel}/{name}");
            if path.is_dir() {
                walk(&path, &rel, done, out);
            } else if name.ends_with(PAGE_SUFFIX) {
                let Some(id) = pn_core::inkstore::peek_page_id(&path) else { continue };
                let Some(changed) = newest_in(&pn_core::inkstore::strokes_dir(&path, &id)) else { continue };
                if done.get(&rel) != Some(&changed) {
                    out.push(Candidate { file: rel, ink_changed: changed });
                }
            }
        }
    }
    let mut out = Vec::new();
    for (id, path) in spaces {
        walk(path, id, done, &mut out);
    }
    out.sort_by_key(|c| std::cmp::Reverse(c.ink_changed));
    out.into()
}

enum Step {
    /// Alles schon abgeschrieben; es wurde kein Modell gefragt.
    Nothing,
    /// Nicht lesbar, also auch nicht erledigt.
    Skip,
    Done,
    More,
}

/// Ein Block einer Seite.
fn step(config: &Config, bridge: &Bridge, cancel: &Cancel, model: &mut Option<String>, file: &str) -> Result<Step, String> {
    // Gesperrt (oder für ein Modell im Netz tabu): später noch einmal ansehen.
    if config.vault.abs(file).is_err() || config.vault.lock_state(file) == pn_core::lock::State::Locked {
        return Ok(Step::Skip);
    }
    let page = config.vault.read_page(file, true).map_err(|e| e.to_string())?.page;
    let cache = config.vault.read_ink(file);
    if group_ink(&page.strokes).iter().all(|b| cache.blocks.iter().any(|t| t.hash == b.hash)) {
        return Ok(Step::Nothing);
    }
    if model.is_none() {
        *model = Some(resolve_model(config)?);
    }
    let mut provider = Provider::for_profile(&config.profile);
    provider.timeout = Some(TIMEOUT);
    let job = Transcriber { vault: &config.vault, bridge, cancel, provider, model: model.clone().unwrap_or_default() };
    Ok(if job.run(file, &page, None, 1)?.1.is_empty() { Step::Done } else { Step::More })
}

/// Ein Panic wird zum Fehler (die Einzelheiten stehen dann in crash.log).
fn survive<T>(f: impl FnOnce() -> Result<T, String>) -> Result<T, String> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(f))
        .unwrap_or_else(|_| Err("Die Abschrift ist abgestürzt. Details stehen in der Datei crash.log im Datenordner.".into()))
}

fn work(shared: Arc<Shared>, bridge: Bridge) {
    let mut queue: VecDeque<Candidate> = VecDeque::new();
    let mut done: HashMap<String, SystemTime> = HashMap::new();
    let mut scanned: Option<Instant> = None;
    let (mut failures, mut pause_until) = (0u32, Instant::now());
    let mut setup = String::new();
    let mut model = None;
    // Nach einer Seite ohne Arbeit geht es ohne Pause weiter.
    let mut skip_wait = false;
    loop {
        if !std::mem::take(&mut skip_wait) {
            std::thread::sleep(TICK);
        }
        let Some(config) = lock(&shared.config).clone() else {
            scanned = None;
            continue;
        };
        // Anderes Modell oder andere Ordner: Fehler vergessen und neu nachsehen.
        let now_setup = format!("{:?}|{}|{:?}", config.profile, config.model, config.spaces);
        if now_setup != setup {
            setup = now_setup;
            (failures, pause_until, scanned, model) = (0, Instant::now(), None, None);
            queue.clear();
            *lock(&shared.status) = Status::default();
        }
        let busy = shared.assistant_busy.load(Ordering::Relaxed) || lock(&shared.last_input).elapsed() < IDLE;
        if busy || Instant::now() < pause_until {
            continue;
        }
        if queue.is_empty() && scanned.is_none_or(|t| t.elapsed() >= RESCAN) {
            queue = scan(&config.spaces, &done);
            scanned = Some(Instant::now());
        }
        lock(&shared.status).waiting = queue.len();
        let Some(next) = queue.front() else { continue };
        // Gerade erst geschrieben (vielleicht von einem anderen Gerät): später.
        if next.ink_changed.elapsed().is_ok_and(|a| a < IDLE) {
            queue.rotate_left(1);
            continue;
        }
        // Auch ein Absturz beim Abschreiben darf den Thread nicht still beenden.
        let result = survive(|| step(&config, &bridge, &shared.cancel, &mut model, &next.file));
        match result {
            Ok(step) => {
                if !matches!(step, Step::Nothing | Step::Skip) {
                    failures = 0;
                    let mut status = lock(&shared.status);
                    status.error = None;
                    status.model = model.clone();
                }
                skip_wait = matches!(step, Step::Nothing | Step::Skip);
                if matches!(step, Step::Skip) {
                    queue.pop_front();
                }
                if !matches!(step, Step::More | Step::Skip) {
                    if let Some(c) = queue.pop_front() {
                        done.insert(c.file, c.ink_changed);
                    }
                }
            }
            Err(e) => {
                failures += 1;
                pause_until = Instant::now() + backoff(failures);
                lock(&shared.status).error = Some(e);
                model = None;
                // Liegt es an der Seite, soll sie die anderen nicht aufhalten.
                queue.rotate_left(1);
            }
        }
        lock(&shared.status).waiting = queue.len();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_panic_becomes_an_error() {
        assert!(survive::<()>(|| panic!("Testabsturz")).unwrap_err().contains("crash.log"));
        assert_eq!(survive(|| Ok(1)), Ok(1));
    }

    #[test]
    fn backoff_grows_and_stays_bounded() {
        assert_eq!(backoff(1), Duration::from_secs(60));
        assert_eq!(backoff(3), Duration::from_secs(240));
        assert_eq!(backoff(40), MAX_BACKOFF);
    }

    #[test]
    fn scan_takes_only_pages_with_new_ink() {
        let root = std::env::temp_dir().join(format!("pn-scan-{}", std::process::id()));
        let sec = root.join("N/S");
        std::fs::create_dir_all(sec.join(".strokes/p1")).unwrap();
        std::fs::write(sec.join("Ink.page.json"), r#"{"v":2,"id":"p1"}"#).unwrap();
        std::fs::write(sec.join("Typed.page.json"), r#"{"v":2,"id":"p2"}"#).unwrap();
        std::fs::write(sec.join(".strokes/p1/a.json"), "{}").unwrap();
        let spaces = vec![("ID".to_string(), root.clone())];
        let found = scan(&spaces, &HashMap::new());
        assert_eq!(found.iter().map(|c| c.file.as_str()).collect::<Vec<_>>(), ["ID/N/S/Ink.page.json"]);
        let done = found.iter().map(|c| (c.file.clone(), c.ink_changed)).collect();
        assert!(scan(&spaces, &done).is_empty());
        std::fs::remove_dir_all(root).ok();
    }

    #[test]
    fn local_addresses() {
        assert!(is_local("http://localhost:11434"));
        assert!(is_local("http://127.0.0.1:1234/v1"));
        assert!(!is_local("https://ollama.com"));
        assert!(!is_local("https://localhost.example.org"));
    }

    fn profile(id: &str, url: &str) -> AiProfile {
        AiProfile { id: id.into(), base_url: url.into(), ..AiProfile::default_local() }
    }

    #[test]
    fn automatic_choice_never_leaves_the_computer() {
        let mut ai = AiSettings { profiles: vec![profile("cloud", "https://ollama.com"), profile("home", "http://localhost:11434")], active_id: "cloud".into() };
        assert_eq!(pick_profile(&ai, "").map(|p| p.id.as_str()), Some("home"));
        assert_eq!(pick_profile(&ai, "cloud").map(|p| p.id.as_str()), Some("cloud"));
        assert_eq!(pick_profile(&ai, "gone"), None);
        ai.profiles.truncate(1);
        assert_eq!(pick_profile(&ai, ""), None);
    }

    #[test]
    fn model_must_read_images() {
        let installed: Vec<String> = ["text:7b", "see-cloud", "small-vision", "big-vision"].map(String::from).into();
        let vision = |m: &str| Some(m != "text:7b");
        assert_eq!(pick_model("big-vision", true, &installed, vision).as_deref(), Some("big-vision"));
        assert_eq!(pick_model("text:7b", true, &installed, vision).as_deref(), Some("small-vision"));
        assert_eq!(pick_model("see-cloud", true, &installed, vision).as_deref(), Some("small-vision"));
        assert_eq!(pick_model("missing", false, &installed, vision).as_deref(), Some("see-cloud"));
        assert_eq!(pick_model("text:7b", true, &installed[..1], vision), None);
    }
}
