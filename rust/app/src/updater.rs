//! Updates (main/updater.ts), so unauffällig wie dort — und über dieselben Release-Dateien, die
//! electron-builder bei GitHub ablegt (latest.yml, latest-linux.yml mit SHA-512). Damit kann die
//! Electron-Fassung auf diese Fassung aktualisieren, und diese sich selbst weiter.
//!
//! - Windows (NSIS) und AppImage: im Hintergrund laden, beim Beenden installieren; der Hinweis
//!   bietet an, es sofort zu tun.
//! - deb und rpm: im Hintergrund laden, auf Klick mit pkexec installieren (Passwortabfrage), mit
//!   SHA-512-Prüfung durch root, danach Neustart anbieten.
//! - Flatpak und alles andere: nur nachsehen und auf die neue Version hinweisen.

use base64::Engine;
use sha2::{Digest, Sha512};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const REPO: &str = "SnowTimSwiss/Project-Notes";

/// Öffentlicher Update-Schlüssel (siehe `update-key.pub`); leer = Signaturen nicht prüfen.
const UPDATE_KEY_FILE: &str = include_str!("../update-key.pub");

fn update_key(file: &str) -> Option<[u8; 32]> {
    let line = file.lines().map(str::trim).find(|l| !l.is_empty() && !l.starts_with('#'))?;
    let raw = base64::engine::general_purpose::STANDARD.decode(line).ok()?;
    raw.try_into().ok()
}

/// Prüft die Ed25519-Signatur (Base64, 64 Byte) über die exakten Bytes der Feed-Datei.
fn verify_feed(key: &[u8; 32], feed: &[u8], sig_b64: &str) -> Result<(), String> {
    use ed25519_dalek::{Signature, Verifier, VerifyingKey};
    let vk = VerifyingKey::from_bytes(key).map_err(|_| "Update-Schlüssel ungültig".to_string())?;
    let raw = base64::engine::general_purpose::STANDARD.decode(sig_b64.trim()).map_err(|_| "Update-Signatur nicht lesbar".to_string())?;
    let sig = Signature::from_slice(&raw).map_err(|_| "Update-Signatur nicht lesbar".to_string())?;
    vk.verify(feed, &sig).map_err(|_| "Update-Signatur passt nicht".to_string())
}
const FIRST_CHECK: Duration = Duration::from_secs(15);
const INTERVAL: Duration = Duration::from_secs(6 * 60 * 60);
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

#[derive(Clone, Debug, PartialEq)]
pub enum Status {
    Downloading { version: String, percent: f64, transferred: u64, total: u64, bytes_per_second: f64 },
    Ready { version: String, needs_password: bool, error: Option<String> },
    Installing { version: String, auth: bool },
    Installed { version: String },
    Available { version: String, url: String, flatpak: bool },
}

impl Status {
    pub fn kind(&self) -> &'static str {
        match self {
            Status::Downloading { .. } => "downloading",
            Status::Ready { .. } => "ready",
            Status::Installing { .. } => "installing",
            Status::Installed { .. } => "installed",
            Status::Available { .. } => "available",
        }
    }
    pub fn version(&self) -> &str {
        match self {
            Status::Downloading { version, .. } | Status::Ready { version, .. } | Status::Installing { version, .. } | Status::Installed { version } | Status::Available { version, .. } => version,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Windows,
    AppImage,
    Deb,
    Rpm,
    Flatpak,
    Other,
}

/// Wie ist diese Kopie installiert? Die Pakete legen wie bei electron-builder eine Datei
/// `resources/package-type` neben das Programm.
pub fn install_kind() -> Kind {
    if let Ok(k) = std::env::var("PROJECT_NOTES_PACKAGE_TYPE") {
        return kind_from(&k);
    }
    if cfg!(debug_assertions) {
        return Kind::Other;
    }
    if std::env::var_os("FLATPAK_ID").is_some() {
        return Kind::Flatpak;
    }
    if std::env::var_os("APPIMAGE").is_some() {
        return Kind::AppImage;
    }
    let Some(dir) = std::env::current_exe().ok().and_then(|e| e.parent().map(Path::to_path_buf)) else { return Kind::Other };
    for f in [dir.join("resources").join("package-type"), dir.join("package-type")] {
        if let Ok(t) = std::fs::read_to_string(&f) {
            return kind_from(t.trim());
        }
    }
    Kind::Other
}

fn kind_from(s: &str) -> Kind {
    match s {
        "nsis" | "windows" => Kind::Windows,
        "appimage" => Kind::AppImage,
        "deb" => Kind::Deb,
        "rpm" => Kind::Rpm,
        "flatpak" => Kind::Flatpak,
        _ => Kind::Other,
    }
}

impl Kind {
    fn self_updating(self) -> bool {
        matches!(self, Kind::Windows | Kind::AppImage | Kind::Deb | Kind::Rpm)
    }
    fn needs_password(self) -> bool {
        matches!(self, Kind::Deb | Kind::Rpm)
    }
    fn feed(self) -> &'static str {
        if self == Kind::Windows { "latest.yml" } else { "latest-linux.yml" }
    }
    fn ext(self) -> &'static str {
        match self {
            Kind::Windows => ".exe",
            Kind::AppImage => ".AppImage",
            Kind::Deb => ".deb",
            Kind::Rpm => ".rpm",
            _ => "",
        }
    }
}

/// "v26.7.0" / "26.7.0" → neuer als die laufende Version?
pub fn is_newer(tag: &str, current: &str) -> bool {
    let parse = |v: &str| -> Vec<i64> {
        let v = v.trim_start_matches(['v', 'V']);
        v.split(['.', '-']).take(3).map(|n| n.chars().take_while(|c| c.is_ascii_digit()).collect::<String>().parse().unwrap_or(0)).collect()
    };
    let a = parse(tag);
    let b = parse(current);
    for i in 0..3 {
        let (x, y) = (a.get(i).copied().unwrap_or(0), b.get(i).copied().unwrap_or(0));
        if x != y {
            return x > y;
        }
    }
    false
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct FeedFile {
    pub url: String,
    pub sha512: String,
    pub size: u64,
}

/// Das Nötige aus latest(-linux).yml: Version und Dateien.
pub fn parse_feed(yml: &str) -> (String, Vec<FeedFile>) {
    let mut version = String::new();
    let mut files: Vec<FeedFile> = Vec::new();
    let mut in_files = false;
    let unq = |s: &str| s.trim().trim_matches(|c| c == '\'' || c == '"').to_string();
    for line in yml.lines() {
        let indented = line.starts_with(' ') || line.starts_with('-');
        let t = line.trim();
        if !indented {
            in_files = t.starts_with("files:");
            if let Some(v) = t.strip_prefix("version:") {
                version = unq(v);
            }
            continue;
        }
        if !in_files {
            continue;
        }
        let t = if let Some(rest) = t.strip_prefix("- ") {
            files.push(FeedFile::default());
            rest.trim()
        } else {
            t
        };
        let Some(f) = files.last_mut() else { continue };
        if let Some(v) = t.strip_prefix("url:") {
            f.url = unq(v);
        } else if let Some(v) = t.strip_prefix("sha512:") {
            f.sha512 = unq(v);
        } else if let Some(v) = t.strip_prefix("size:") {
            f.size = unq(v).parse().unwrap_or(0);
        }
    }
    (version, files)
}

struct Inner {
    status: Option<Status>,
    file: Option<PathBuf>,
    sha512_hex: Option<String>,
    busy: bool,
}

#[derive(Clone)]
pub struct Updater {
    pub kind: Kind,
    inner: Arc<Mutex<Inner>>,
    wake: Arc<dyn Fn() + Send + Sync>,
}

fn agent() -> ureq::Agent {
    ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(60 * 30))).user_agent("project-notes-updater").build().into()
}

/// Für Tests: eine andere Quelle als GitHub (API-Antwort unter <feed>/releases/latest,
/// Dateien unter <feed>/download/<tag>/<datei>).
fn feed_base() -> Option<String> {
    std::env::var("PROJECT_NOTES_UPDATE_FEED").ok().filter(|s| !s.is_empty())
}

fn cache_dir() -> PathBuf {
    let base = if cfg!(windows) {
        std::env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_else(std::env::temp_dir)
    } else {
        std::env::var_os("XDG_CACHE_HOME").map(PathBuf::from).or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".cache"))).unwrap_or_else(std::env::temp_dir)
    };
    // Derselbe Ordner wie bei electron-updater („<name>-updater/pending“).
    base.join("project-notes-updater").join("pending")
}

impl Updater {
    pub fn start(wake: Arc<dyn Fn() + Send + Sync>) -> Updater {
        let u = Updater { kind: install_kind(), inner: Arc::new(Mutex::new(Inner { status: None, file: None, sha512_hex: None, busy: false })), wake };
        if u.kind != Kind::Other || feed_base().is_some() {
            let me = u.clone();
            std::thread::spawn(move || {
                let first = std::env::var("PROJECT_NOTES_UPDATE_DELAY_MS").ok().and_then(|v| v.parse().ok()).map(Duration::from_millis).unwrap_or(FIRST_CHECK);
                std::thread::sleep(first);
                loop {
                    me.check();
                    std::thread::sleep(INTERVAL);
                }
            });
        }
        u
    }

    pub fn status(&self) -> Option<Status> {
        self.inner.lock().unwrap_or_else(std::sync::PoisonError::into_inner).status.clone()
    }

    fn set(&self, s: Status) {
        self.inner.lock().unwrap_or_else(std::sync::PoisonError::into_inner).status = Some(s);
        (self.wake)();
    }

    fn check(&self) {
        {
            let i = self.inner.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if i.busy || matches!(i.status, Some(Status::Installed { .. }) | Some(Status::Installing { .. }) | Some(Status::Ready { .. })) {
                return;
            }
        }
        let Some((tag, html_url)) = self.latest_release() else { return };
        if !is_newer(&tag, VERSION) {
            return;
        }
        let version = tag.trim_start_matches(['v', 'V']).to_string();
        if !self.kind.self_updating() {
            self.set(Status::Available { version, url: html_url, flatpak: self.kind == Kind::Flatpak });
            return;
        }
        self.inner.lock().unwrap_or_else(std::sync::PoisonError::into_inner).busy = true;
        let res = self.download(&tag, &version);
        self.inner.lock().unwrap_or_else(std::sync::PoisonError::into_inner).busy = false;
        if res.is_err() {
            // Klappt das Selbst-Update nicht, bleibt wenigstens der Hinweis mit Download-Link.
            self.set(Status::Available { version, url: html_url, flatpak: false });
        }
    }

    fn latest_release(&self) -> Option<(String, String)> {
        let url = match feed_base() {
            Some(b) => format!("{b}/releases/latest"),
            None => format!("https://api.github.com/repos/{REPO}/releases/latest"),
        };
        let mut resp = agent().get(&url).header("Accept", "application/vnd.github+json").call().ok()?;
        let v: serde_json::Value = serde_json::from_reader(resp.body_mut().as_reader()).ok()?;
        if v["draft"].as_bool() == Some(true) || v["prerelease"].as_bool() == Some(true) {
            return None;
        }
        let tag = v["tag_name"].as_str()?.to_string();
        let html = v["html_url"].as_str().map(String::from).unwrap_or_else(|| format!("https://github.com/{REPO}/releases/latest"));
        Some((tag, html))
    }

    fn asset_url(tag: &str, name: &str) -> String {
        match feed_base() {
            Some(b) => format!("{b}/download/{tag}/{name}"),
            None => format!("https://github.com/{REPO}/releases/download/{tag}/{name}"),
        }
    }

    fn download(&self, tag: &str, version: &str) -> Result<(), String> {
        let a = agent();
        let yml = a.get(&Self::asset_url(tag, self.kind.feed())).call().map_err(|e| e.to_string())?.body_mut().read_to_string().map_err(|e| e.to_string())?;
        // Signierte Releases: die Feed-Datei (mit den SHA-512-Summen) muss vom Update-Schlüssel
        // signiert sein, sonst wird nichts geladen (es bleibt beim Hinweis mit Download-Link).
        if let Some(key) = update_key(UPDATE_KEY_FILE) {
            let sig_name = format!("{}.sig", self.kind.feed());
            let sig = a
                .get(&Self::asset_url(tag, &sig_name))
                .call()
                .map_err(|e| format!("{sig_name} fehlt: {e}"))?
                .body_mut()
                .read_to_string()
                .map_err(|e| e.to_string())?;
            verify_feed(&key, yml.as_bytes(), &sig).inspect_err(|e| eprintln!("Update {version}: {e}"))?;
        }
        let (_, files) = parse_feed(&yml);
        let ext = self.kind.ext();
        let file = files.into_iter().find(|f| f.url.ends_with(ext)).ok_or("keine passende Datei im Release")?;
        let want = base64::engine::general_purpose::STANDARD.decode(file.sha512.trim()).map_err(|e| e.to_string())?;
        let dir = cache_dir();
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let name = file.url.rsplit('/').next().unwrap_or("update").to_string();
        let target = dir.join(&name);

        // Schon geladen (früherer Lauf)? Dann nur prüfen.
        let ok_existing = std::fs::read(&target).map(|b| Sha512::digest(&b).as_slice() == want.as_slice()).unwrap_or(false);
        if !ok_existing {
            let url = if file.url.starts_with("http") { file.url.clone() } else { Self::asset_url(tag, &file.url) };
            let mut resp = a.get(&url).call().map_err(|e| e.to_string())?;
            let total = resp.headers().get("content-length").and_then(|v| v.to_str().ok()).and_then(|v| v.parse().ok()).unwrap_or(file.size);
            let tmp = dir.join(format!("{name}.part"));
            let mut out = std::fs::File::create(&tmp).map_err(|e| e.to_string())?;
            let mut reader = resp.body_mut().as_reader();
            let mut hasher = Sha512::new();
            let mut buf = vec![0u8; 64 * 1024];
            let mut done: u64 = 0;
            let start = Instant::now();
            let mut last = Instant::now() - Duration::from_secs(1);
            loop {
                let n = reader.read(&mut buf).map_err(|e| e.to_string())?;
                if n == 0 {
                    break;
                }
                out.write_all(&buf[..n]).map_err(|e| e.to_string())?;
                hasher.update(&buf[..n]);
                done += n as u64;
                if last.elapsed() > Duration::from_millis(250) {
                    last = Instant::now();
                    let secs = start.elapsed().as_secs_f64().max(0.001);
                    self.set(Status::Downloading {
                        version: version.into(),
                        percent: if total > 0 { done as f64 * 100.0 / total as f64 } else { 0.0 },
                        transferred: done,
                        total,
                        bytes_per_second: done as f64 / secs,
                    });
                }
            }
            drop(out);
            if hasher.finalize().as_slice() != want.as_slice() {
                let _ = std::fs::remove_file(&tmp);
                return Err("Prüfsumme stimmt nicht".into());
            }
            std::fs::rename(&tmp, &target).map_err(|e| e.to_string())?;
        }
        let hex: String = want.iter().map(|b| format!("{b:02x}")).collect();
        {
            let mut i = self.inner.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            i.file = Some(target);
            i.sha512_hex = Some(hex);
        }
        self.set(Status::Ready { version: version.into(), needs_password: self.kind.needs_password(), error: None });
        Ok(())
    }

    /// „Installieren“ bzw. „Jetzt neu starten“. Liefert true, wenn die App jetzt beenden soll
    /// (Windows/AppImage: die neue Version startet von selbst).
    pub fn install_now(&self) -> bool {
        let (status, file) = {
            let i = self.inner.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (i.status.clone(), i.file.clone())
        };
        let Some(Status::Ready { version, .. }) = status else { return false };
        let Some(file) = file else { return false };
        match self.kind {
            Kind::Deb | Kind::Rpm => {
                let me = self.clone();
                std::thread::spawn(move || me.install_package(&version, &file));
                false
            }
            Kind::Windows | Kind::AppImage => {
                let ok = self.install_self(&file, true).is_ok();
                if ok {
                    // Nicht beim Beenden ein zweites Mal einspielen.
                    self.inner.lock().unwrap_or_else(std::sync::PoisonError::into_inner).file = None;
                }
                ok
            }
            _ => false,
        }
    }

    /// Beim Beenden: ein geladenes Windows-/AppImage-Update einspielen (autoInstallOnAppQuit).
    pub fn on_quit(&self) {
        if !matches!(self.kind, Kind::Windows | Kind::AppImage) {
            return;
        }
        let (status, file) = {
            let i = self.inner.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (i.status.clone(), i.file.clone())
        };
        if let (Some(Status::Ready { .. }), Some(f)) = (status, file) {
            let _ = self.install_self(&f, false);
        }
    }

    fn install_self(&self, file: &Path, run_after: bool) -> Result<(), String> {
        match self.kind {
            Kind::Windows => {
                // Ohne Installer-Fenster; „--updated“ wie bei electron-updater.
                let mut cmd = std::process::Command::new(file);
                cmd.arg("/S").arg("--updated");
                if run_after {
                    cmd.arg("--force-run");
                }
                cmd.spawn().map(|_| ()).map_err(|e| e.to_string())
            }
            Kind::AppImage => {
                let target = PathBuf::from(std::env::var_os("APPIMAGE").ok_or("APPIMAGE fehlt")?);
                let tmp = target.with_extension("update");
                std::fs::copy(file, &tmp).map_err(|e| e.to_string())?;
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    let _ = std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o755));
                }
                std::fs::rename(&tmp, &target).map_err(|e| e.to_string())?;
                let _ = std::fs::remove_file(file);
                if run_after {
                    relaunch_later(&target)?;
                }
                Ok(())
            }
            _ => Err("nicht unterstützt".into()),
        }
    }

    /// Nach einem installierten deb/rpm-Update die neue Version starten.
    pub fn restart(&self) -> bool {
        if !matches!(self.status(), Some(Status::Installed { .. })) {
            return false;
        }
        std::env::current_exe().ok().map(|exe| relaunch_later(&exe).is_ok()).unwrap_or(false)
    }

    fn install_package(&self, version: &str, file: &Path) {
        {
            let mut i = self.inner.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if i.busy {
                return;
            }
            i.busy = true;
        }
        let ready_err = |e: &str| Status::Ready { version: version.into(), needs_password: true, error: Some(e.into()) };
        let sha = self.inner.lock().unwrap_or_else(std::sync::PoisonError::into_inner).sha512_hex.clone().filter(|s| s.len() == 128 && s.chars().all(|c| c.is_ascii_hexdigit()));
        let finish = |s: Status| {
            self.inner.lock().unwrap_or_else(std::sync::PoisonError::into_inner).busy = false;
            self.set(s);
        };
        let Some(sha) = sha else {
            finish(ready_err("Für dieses Update fehlt die Prüfsumme. Bitte lade es von der Download-Seite herunter und installiere es von Hand."));
            return;
        };
        let Some(script) = install_script(self.kind) else {
            finish(ready_err("Keine bekannte Paketverwaltung gefunden. Bitte installiere das Update von Hand."));
            return;
        };
        let as_root = is_root();
        let pkexec = if as_root { None } else { find_bin("pkexec") };
        if !as_root && pkexec.is_none() {
            finish(ready_err("pkexec fehlt. Bitte installiere das Update von Hand."));
            return;
        }
        self.set(Status::Installing { version: version.into(), auth: !as_root });
        let mut cmd = match &pkexec {
            Some(p) => {
                let mut c = std::process::Command::new(p);
                c.arg("--disable-internal-agent").arg("/bin/sh");
                c
            }
            None => std::process::Command::new("/bin/sh"),
        };
        cmd.arg("-c").arg(&script).arg("sh").arg(file).arg(&sha);
        cmd.stdin(std::process::Stdio::null()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped());
        let Ok(mut child) = cmd.spawn() else {
            finish(ready_err("Die Installation ist fehlgeschlagen."));
            return;
        };
        // Sobald die Paketverwaltung etwas ausgibt, ist die Passwortabfrage vorbei.
        let tail = Arc::new(Mutex::new(String::new()));
        let mut readers = Vec::new();
        for pipe in [child.stdout.take().map(|p| Box::new(p) as Box<dyn Read + Send>), child.stderr.take().map(|p| Box::new(p) as Box<dyn Read + Send>)].into_iter().flatten() {
            let tail = tail.clone();
            let me = self.clone();
            let version = version.to_string();
            readers.push(std::thread::spawn(move || {
                let mut pipe = pipe;
                let mut buf = [0u8; 4096];
                while let Ok(n) = pipe.read(&mut buf) {
                    if n == 0 {
                        break;
                    }
                    let mut t = tail.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                    t.push_str(&String::from_utf8_lossy(&buf[..n]));
                    let cut = t.len().saturating_sub(2000);
                    let cut = (cut..t.len()).find(|i| t.is_char_boundary(*i)).unwrap_or(t.len());
                    t.drain(..cut);
                    drop(t);
                    if matches!(me.status(), Some(Status::Installing { auth: true, .. })) {
                        me.set(Status::Installing { version: version.clone(), auth: false });
                    }
                }
            }));
        }
        let code = child.wait().ok().and_then(|s| s.code());
        for r in readers {
            let _ = r.join();
        }
        let out = tail.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        match code {
            Some(0) => finish(Status::Installed { version: version.into() }),
            Some(BAD_CHECKSUM) => {
                let _ = std::fs::remove_file(file);
                self.inner.lock().unwrap_or_else(std::sync::PoisonError::into_inner).file = None;
                finish(ready_err("Die heruntergeladene Datei passt nicht zum Release und wurde deshalb nicht installiert. Sie wird neu heruntergeladen."));
                self.inner.lock().unwrap_or_else(std::sync::PoisonError::into_inner).status = None;
                let me = self.clone();
                std::thread::spawn(move || me.check());
            }
            Some(126) => finish(ready_err("Die Passwortabfrage wurde abgebrochen.")),
            Some(127) => finish(ready_err("Keine Berechtigung, das Update zu installieren.")),
            _ => {
                let last = out.lines().map(str::trim).filter(|l| !l.is_empty()).last().map(|l| l.chars().take(160).collect::<String>());
                finish(ready_err(&match last {
                    Some(l) => format!("Die Installation ist fehlgeschlagen: {l}"),
                    None => "Die Installation ist fehlgeschlagen.".into(),
                }));
            }
        }
    }
}

const BAD_CHECKSUM: i32 = 3;

/// Die neue Version erst starten, wenn diese beendet ist — sonst reicht die Einzelinstanz-Sperre
/// den Start nur an das alte Fenster weiter.
fn relaunch_later(exe: &Path) -> Result<(), String> {
    #[cfg(unix)]
    {
        std::process::Command::new("/bin/sh").arg("-c").arg("sleep 1; exec \"$0\"").arg(exe).spawn().map(|_| ()).map_err(|e| e.to_string())
    }
    #[cfg(not(unix))]
    {
        std::process::Command::new("cmd").args(["/C", "timeout", "/T", "1", "/NOBREAK", ">NUL", "&", "start", ""]).arg(exe).spawn().map(|_| ()).map_err(|e| e.to_string())
    }
}

fn is_root() -> bool {
    #[cfg(unix)]
    {
        std::process::Command::new("id").arg("-u").output().map(|o| String::from_utf8_lossy(&o.stdout).trim() == "0").unwrap_or(false)
    }
    #[cfg(not(unix))]
    {
        false
    }
}

fn find_bin(name: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH").unwrap_or_default();
    std::env::split_paths(&path).chain(["/usr/bin", "/bin", "/usr/sbin", "/sbin"].iter().map(PathBuf::from)).map(|d| d.join(name)).find(|p| p.exists())
}

/// Das Skript, das als root läuft (wie in updater.ts): erst in einen eigenen Ordner kopieren,
/// dort die SHA-512 aus dem Release prüfen und nur diese Kopie installieren.
fn install_script(kind: Kind) -> Option<String> {
    let install = match kind {
        Kind::Rpm => {
            if find_bin("zypper").is_some() {
                "zypper --non-interactive --no-refresh install --allow-unsigned-rpm -f \"$pkg\""
            } else if find_bin("dnf").is_some() {
                "dnf install --nogpgcheck -y \"$pkg\""
            } else if find_bin("yum").is_some() {
                "yum install --nogpgcheck -y \"$pkg\""
            } else if find_bin("rpm").is_some() {
                "rpm -Uvh --replacepkgs --replacefiles \"$pkg\""
            } else {
                return None;
            }
        }
        Kind::Deb => {
            find_bin("dpkg")?;
            "DEBIAN_FRONTEND=noninteractive dpkg -i \"$pkg\" || DEBIAN_FRONTEND=noninteractive apt-get install -f -y"
        }
        _ => return None,
    };
    let ext = if kind == Kind::Rpm { "rpm" } else { "deb" };
    Some(
        [
            "set -u".to_string(),
            "dir=$(mktemp -d) || exit 1".into(),
            "trap 'rm -rf \"$dir\"' EXIT".into(),
            format!("pkg=\"$dir/update.{ext}\""),
            "cp -- \"$1\" \"$pkg\" || exit 1".into(),
            format!("echo \"$2  $pkg\" | sha512sum -c --status || {{ echo \"checksum mismatch\" >&2; exit {BAD_CHECKSUM}; }}"),
            install.into(),
        ]
        .join("\n"),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions() {
        assert!(is_newer("v27.0.1", "27.0.0"));
        assert!(!is_newer("v26.8.3", "27.0.0"));
        assert!(!is_newer("27.0.0", "27.0.0"));
        assert!(is_newer("28.0.0-beta.1", "27.9.9"));
    }

    const OPENSSL_PUB: &str = "fSAKWm/sxtjus3YMw8wBb43hlPPBvQBt1+5mm+q2jYM=";
    const OPENSSL_FEED: &str = "version: 27.0.1\nfiles:\n  - url: x.AppImage\n    sha512: abc==\n";
    const OPENSSL_SIG: &str = "C/vb6npYkMR+GY6BKoJsgV9k2b7uOgnHuSvnA+pihWjP1vjSJELhmYNkJmzoUU4/i+odCBIIkkaoq6rRTzCOCQ==";

    #[test]
    fn feed_signature() {
        // Mit OpenSSL erzeugt (so wie im Release-Workflow):
        //   openssl genpkey -algorithm ed25519 -out k.pem
        //   openssl pkey -in k.pem -pubout -outform DER | tail -c 32 | base64
        //   openssl pkeyutl -sign -rawin -inkey k.pem -in feed.yml | base64 -w0
        let key = update_key(&format!("# Kommentar\n\n{}\n", OPENSSL_PUB)).unwrap();
        assert!(verify_feed(&key, OPENSSL_FEED.as_bytes(), OPENSSL_SIG).is_ok());
        assert!(verify_feed(&key, OPENSSL_FEED.replace("27.0.1", "27.0.2").as_bytes(), OPENSSL_SIG).is_err());
        assert!(verify_feed(&key, OPENSSL_FEED.as_bytes(), "kaputt").is_err());
        assert_eq!(update_key("# nur Kommentar\n"), None);
        assert_eq!(update_key(UPDATE_KEY_FILE).is_some(), UPDATE_KEY_FILE.lines().any(|l| !l.trim().is_empty() && !l.starts_with('#')));
    }

    #[test]
    fn feed() {
        let yml = "version: 27.0.1\nfiles:\n  - url: Project-Notes-27.0.1.AppImage\n    sha512: abc==\n    size: 10\n    blockMapSize: 5\n  - url: project-notes_27.0.1_amd64.deb\n    sha512: 'def=='\n    size: 20\npath: Project-Notes-27.0.1.AppImage\nsha512: abc==\nreleaseDate: '2026-12-11T10:00:00.000Z'\n";
        let (v, f) = parse_feed(yml);
        assert_eq!(v, "27.0.1");
        assert_eq!(f.len(), 2);
        assert_eq!(f[1], FeedFile { url: "project-notes_27.0.1_amd64.deb".into(), sha512: "def==".into(), size: 20 });
    }
}
