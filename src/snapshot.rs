//! The builds of poe.ninja characters as this tool saw them, so `poe2 diff`
//! can show what changed since. Every command that loads a character saves
//! its build when it differs from the last one saved; a few are kept per
//! character.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result};

use crate::ninja::Character;

/// How many different builds are kept per character.
const KEEP: usize = 5;

pub struct Saved {
    /// The build code, as poe.ninja exports it.
    pub code: String,
    pub saved: SystemTime,
}

/// Save a character's build, unless it is the one saved last.
pub fn save(character: &Character) -> Result<()> {
    save_in(
        &dir(&character.name)?,
        &character.path_of_building_export,
        SystemTime::now(),
    )
}

/// The newest saved build of a character that differs from its current one.
pub fn previous(character: &Character) -> Result<Option<Saved>> {
    previous_in(&dir(&character.name)?, &character.path_of_building_export)
}

/// Character names are unique across the game, so they alone name the
/// directory.
fn dir(character: &str) -> Result<PathBuf> {
    let base =
        dirs::data_local_dir().context("cannot determine the user's local data directory")?;
    let name: String = character
        .to_lowercase()
        .chars()
        .map(|c| if c.is_alphanumeric() { c } else { '_' })
        .collect();
    Ok(base.join("poe2").join("snapshots").join(name))
}

/// The saved builds, newest first.
fn saved(dir: &Path) -> Result<Vec<(u64, PathBuf)>> {
    let mut files = Vec::new();

    let Ok(entries) = fs::read_dir(dir) else {
        return Ok(files);
    };

    for entry in entries {
        let path = entry?.path();
        let seconds = path
            .extension()
            .filter(|e| *e == "pob")
            .and_then(|_| path.file_stem()?.to_str()?.parse().ok());

        if let Some(seconds) = seconds {
            files.push((seconds, path));
        }
    }

    files.sort_by_key(|file| std::cmp::Reverse(file.0));
    Ok(files)
}

fn save_in(dir: &Path, code: &str, now: SystemTime) -> Result<()> {
    let files = saved(dir)?;
    let code = code.trim();

    if let Some((_, newest)) = files.first()
        && fs::read_to_string(newest)?.trim() == code
    {
        return Ok(());
    }

    fs::create_dir_all(dir).with_context(|| format!("cannot create {}", dir.display()))?;
    let seconds = now.duration_since(UNIX_EPOCH).unwrap_or_default().as_secs();
    fs::write(dir.join(format!("{seconds}.pob")), code)?;

    for (_, old) in files.iter().skip(KEEP - 1) {
        fs::remove_file(old)?;
    }

    Ok(())
}

fn previous_in(dir: &Path, current: &str) -> Result<Option<Saved>> {
    for (seconds, path) in saved(dir)? {
        let code = fs::read_to_string(&path)?;

        if code.trim() != current.trim() {
            return Ok(Some(Saved {
                code,
                saved: UNIX_EPOCH + Duration::from_secs(seconds),
            }));
        }
    }

    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_the_last_different_builds() {
        let dir = std::env::temp_dir().join(format!("poe2-snapshots-{}", std::process::id()));
        let at = |seconds| UNIX_EPOCH + Duration::from_secs(seconds);

        assert!(previous_in(&dir, "a").unwrap().is_none());

        save_in(&dir, "a", at(1)).unwrap();
        save_in(&dir, "a", at(2)).unwrap();
        assert_eq!(saved(&dir).unwrap().len(), 1);
        assert!(previous_in(&dir, "a").unwrap().is_none());

        save_in(&dir, "b", at(3)).unwrap();
        let previous = previous_in(&dir, "b").unwrap().unwrap();
        assert_eq!(previous.code, "a");
        assert_eq!(previous.saved, at(1));

        for (i, code) in ["c", "d", "e", "f", "g"].iter().enumerate() {
            save_in(&dir, code, at(10 + i as u64)).unwrap();
        }

        let files = saved(&dir).unwrap();
        fs::remove_dir_all(&dir).unwrap();
        assert_eq!(files.len(), KEEP);
        assert_eq!(files[0].0, 14);
    }
}
