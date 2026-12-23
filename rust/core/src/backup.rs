//! Automatische Sicherungen: je Speicherort eine `.projectnotes`-Datei, wenn die letzte zu alt
//! ist. Ältere werden bis auf eine feste Anzahl gelöscht.

use crate::archive::export_space;
use crate::types::SpaceInfo;
use crate::vault::Vault;
use anyhow::Result;
use chrono::NaiveDateTime;
use std::path::{Path, PathBuf};

const STAMP: &str = "%Y-%m-%d_%H%M";
const EXT: &str = ".projectnotes";

/// Die Speicherort-ID im Namen trennt gleichnamige Orte voneinander.
fn suffix(space_id: &str) -> String {
    let id: String = space_id.chars().filter(|c| c.is_ascii_alphanumeric()).collect();
    format!(" [{id}] ")
}

fn safe(name: &str) -> String {
    name.chars().map(|c| if "/\\:*?\"<>|[]".contains(c) || c.is_control() { '_' } else { c }).take(60).collect()
}

/// Vorhandene Sicherungen eines Speicherorts, älteste zuerst.
fn existing(dir: &Path, space_id: &str) -> Vec<(NaiveDateTime, PathBuf)> {
    let suffix = suffix(space_id);
    let mut out: Vec<(NaiveDateTime, PathBuf)> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().to_string();
            let (_, stamp) = name.strip_suffix(EXT)?.split_once(&suffix)?;
            Some((NaiveDateTime::parse_from_str(stamp, STAMP).ok()?, e.path()))
        })
        .collect();
    out.sort();
    out
}

/// Sichert jeden erreichbaren Speicherort, dessen letzte Sicherung mindestens `every_days` alt
/// ist, und behält die `keep` neusten. Liefert die Zahl neuer Sicherungen; ein Fehler bei einem
/// Ort hält die anderen nicht auf.
pub fn run_due(vault: &Vault, spaces: &[SpaceInfo], dir: &Path, every_days: u32, keep: usize, now: NaiveDateTime) -> Result<usize> {
    if every_days == 0 {
        return Ok(0);
    }
    let mut made = 0;
    let mut failed = None;
    for space in spaces.iter().filter(|s| s.available) {
        let old = existing(dir, &space.id);
        // Eine Stunde Spielraum, damit „täglich“ nicht jeden Tag etwas später wird.
        if old.last().is_some_and(|(t, _)| now - *t < chrono::Duration::hours(i64::from(every_days) * 24 - 1)) {
            continue;
        }
        let file = dir.join(format!("{}{}{}{EXT}", safe(&space.name), suffix(&space.id), now.format(STAMP)));
        let res = std::fs::create_dir_all(dir).map_err(anyhow::Error::from).and_then(|_| export_space(vault, &space.id, &space.name, &file));
        match res {
            Ok(()) => {
                made += 1;
                // Erst nach geglückter Sicherung aufräumen.
                let all = existing(dir, &space.id);
                for (_, path) in all.iter().take(all.len().saturating_sub(keep.max(1))) {
                    let _ = std::fs::remove_file(path);
                }
            }
            Err(e) => failed = Some(e),
        }
    }
    match failed {
        Some(e) => Err(e),
        None => Ok(made),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vault::SpaceEntry;

    #[test]
    fn backs_up_when_due_and_keeps_the_newest() {
        let base = std::env::temp_dir().join(format!("pn-backup-{}", ulid::Ulid::generate()));
        let root = base.join("vault");
        let dir = base.join("backups");
        std::fs::create_dir_all(&root).unwrap();
        let mut v = Vault::new("dev");
        v.configure_spaces(&[SpaceEntry { id: "S".into(), name: "Uni".into(), path: root.to_string_lossy().into() }]);
        v.create_notebook("N", "S").unwrap();
        let spaces = v.space_infos();
        let day = |d: u32| chrono::NaiveDate::from_ymd_opt(2026, 1, d).unwrap().and_hms_opt(12, 0, 0).unwrap();
        let run = |d: u32| run_due(&v, &spaces, &dir, 1, 2, day(d)).unwrap();

        assert_eq!(run(1), 1);
        assert_eq!(run(1), 0);
        assert_eq!(run(2), 1);
        assert_eq!(run(3), 1);
        let kept: Vec<_> = existing(&dir, "S").into_iter().map(|b| b.0).collect();
        assert_eq!(kept, [day(2), day(3)]);
        assert_eq!(run_due(&v, &spaces, &dir, 0, 2, day(9)).unwrap(), 0);
        std::fs::remove_dir_all(base).ok();
    }
}
