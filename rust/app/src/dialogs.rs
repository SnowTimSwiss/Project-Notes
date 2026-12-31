//! Dateidialoge des Systems (Electron `dialog.show*Dialog`): zenity/kdialog unter Linux,
//! PowerShell unter Windows, osascript unter macOS. Laufen in einem eigenen Thread, damit das
//! Fenster weiterzeichnet; das Ergebnis kommt über einen Kanal.

use std::path::PathBuf;
use std::process::Command;
use std::sync::mpsc::{channel, Receiver};

/// Dateityp-Filter: (Beschreibung, Endung ohne Punkt).
pub type Filter = (&'static str, &'static str);

pub fn spawn<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static, wake: impl Fn() + Send + 'static) -> Receiver<T> {
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        let _ = tx.send(f());
        wake();
    });
    rx
}

fn lines(b: &[u8]) -> Vec<PathBuf> {
    String::from_utf8_lossy(b).lines().map(|l| l.trim()).filter(|l| !l.is_empty()).map(PathBuf::from).collect()
}

/// Läuft das Programm? (None = nicht installiert → nächstes versuchen)
fn run(cmd: &str, args: &[String]) -> Option<Vec<PathBuf>> {
    let o = Command::new(cmd).args(args).output().ok()?;
    Some(if o.status.success() { lines(&o.stdout) } else { Vec::new() })
}

#[cfg(target_os = "windows")]
fn ps(script: &str) -> Vec<PathBuf> {
    let full = format!("Add-Type -AssemblyName System.Windows.Forms; {script}");
    match Command::new("powershell").args(["-NoProfile", "-STA", "-Command", &full]).output() {
        Ok(o) => lines(&o.stdout),
        Err(_) => Vec::new(),
    }
}

#[cfg(target_os = "macos")]
fn osa(script: &str) -> Vec<PathBuf> {
    match Command::new("osascript").args(["-e", script]).output() {
        Ok(o) => lines(&o.stdout),
        Err(_) => Vec::new(),
    }
}

/// Eine oder mehrere Dateien öffnen.
pub fn open_files(title: &str, filter: Option<(&str, &[&str])>, multiple: bool) -> Vec<PathBuf> {
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let mut z = vec!["--file-selection".to_string(), format!("--title={title}")];
        if multiple {
            z.extend(["--multiple".into(), "--separator=\n".into()]);
        }
        // Kameras schreiben Endungen gross (.MP4), und diese Filter unterscheiden das.
        let globs = |exts: &[&str]| exts.iter().map(|e| format!("*.{e} *.{}", e.to_uppercase())).collect::<Vec<_>>().join(" ");
        if let Some((name, exts)) = filter {
            z.push(format!("--file-filter={name} | {}", globs(exts)));
        }
        if let Some(r) = run("zenity", &z) {
            return r;
        }
        let mut k = vec!["--title".to_string(), title.to_string(), "--getopenfilename".into(), ".".into()];
        if let Some((name, exts)) = filter {
            k.push(format!("{}|{name}", globs(exts)));
        }
        if multiple {
            k.extend(["--multiple".into(), "--separate-output".into()]);
        }
        run("kdialog", &k).unwrap_or_default()
    }
    #[cfg(target_os = "windows")]
    {
        let f = filter
            .map(|(n, exts)| {
                let globs = exts.iter().map(|e| format!("*.{e}")).collect::<Vec<_>>().join(";");
                format!("$d.Filter = '{n}|{globs}';")
            })
            .unwrap_or_default();
        ps(&format!(
            "$d = New-Object System.Windows.Forms.OpenFileDialog; $d.Title = '{}'; {f} $d.Multiselect = ${}; if ($d.ShowDialog() -eq 'OK') {{ $d.FileNames -join \"`n\" }}",
            title.replace('\'', "''"),
            multiple
        ))
    }
    #[cfg(target_os = "macos")]
    {
        let t = filter.map(|(_, exts)| format!(" of type {{{}}}", exts.iter().map(|e| format!("\"{e}\"")).collect::<Vec<_>>().join(", "))).unwrap_or_default();
        let m = if multiple { " with multiple selections allowed" } else { "" };
        osa(&format!(
            "set fs to choose file with prompt \"{}\"{t}{m}\nif class of fs is not list then set fs to {{fs}}\nset out to \"\"\nrepeat with f in fs\nset out to out & POSIX path of f & linefeed\nend repeat\nreturn out",
            title.replace('"', "")
        ))
    }
}

/// Speicherort für eine neue Datei wählen.
pub fn save_file(title: &str, default_name: &str, filter: Option<Filter>) -> Option<PathBuf> {
    let mut picked: Option<PathBuf> = {
        #[cfg(all(unix, not(target_os = "macos")))]
        {
            let home = dirs_home();
            let mut z = vec!["--file-selection".to_string(), "--save".into(), "--confirm-overwrite".into(), format!("--title={title}"), format!("--filename={}", home.join(default_name).display())];
            if let Some((name, ext)) = filter {
                z.push(format!("--file-filter={name} | *.{ext}"));
            }
            match run("zenity", &z) {
                Some(r) => r.into_iter().next(),
                None => {
                    let mut k = vec!["--title".to_string(), title.to_string(), "--getsavefilename".into(), home.join(default_name).display().to_string()];
                    if let Some((name, ext)) = filter {
                        k.push(format!("*.{ext}|{name}"));
                    }
                    run("kdialog", &k).and_then(|r| r.into_iter().next())
                }
            }
        }
        #[cfg(target_os = "windows")]
        {
            let f = filter.map(|(n, e)| format!("$d.Filter = '{n} (*.{e})|*.{e}';")).unwrap_or_default();
            ps(&format!(
                "$d = New-Object System.Windows.Forms.SaveFileDialog; $d.Title = '{}'; $d.FileName = '{}'; {f} if ($d.ShowDialog() -eq 'OK') {{ $d.FileName }}",
                title.replace('\'', "''"),
                default_name.replace('\'', "''")
            ))
            .into_iter()
            .next()
        }
        #[cfg(target_os = "macos")]
        {
            osa(&format!("POSIX path of (choose file name with prompt \"{}\" default name \"{}\")", title.replace('"', ""), default_name.replace('"', ""))).into_iter().next()
        }
    };
    // Endung ergänzen, wenn sie beim Tippen weggelassen wurde (wie Electron mit Filtern).
    if let (Some(p), Some((_, ext))) = (&mut picked, filter) {
        if p.extension().map(|e| !e.eq_ignore_ascii_case(ext)).unwrap_or(true) {
            let mut s = p.as_os_str().to_owned();
            s.push(format!(".{ext}"));
            *p = PathBuf::from(s);
        }
    }
    picked
}

/// Ordner wählen.
pub fn pick_directory(title: &str) -> Option<PathBuf> {
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        if let Some(r) = run("zenity", &["--file-selection".into(), "--directory".into(), format!("--title={title}")]) {
            return r.into_iter().next();
        }
        run("kdialog", &["--title".into(), title.into(), "--getexistingdirectory".into(), ".".into()]).and_then(|r| r.into_iter().next())
    }
    #[cfg(target_os = "windows")]
    {
        ps(&format!("$d = New-Object System.Windows.Forms.FolderBrowserDialog; $d.Description = '{}'; if ($d.ShowDialog() -eq 'OK') {{ $d.SelectedPath }}", title.replace('\'', "''"))).into_iter().next()
    }
    #[cfg(target_os = "macos")]
    {
        osa(&format!("POSIX path of (choose folder with prompt \"{}\")", title.replace('"', ""))).into_iter().next()
    }
}

#[cfg(all(unix, not(target_os = "macos")))]
fn dirs_home() -> PathBuf {
    std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."))
}
