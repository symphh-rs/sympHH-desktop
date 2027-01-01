//! Our own files as the app starts: what is said of one that cannot be read,
//! and that nothing is saved over it.

use std::fmt::Display;
use std::io::ErrorKind;
use std::path::Path;

use anyhow::{Context as _, Result};

use crate::config::{self, Broken};

/// What is in each of them, as a notice says it.
pub const SETTINGS: &str = "Your settings";
pub const MORE_SETTINGS: &str = "Some of your settings";
pub const PLAYLISTS: &str = "Your playlists";
pub const SOURCES: &str = "Your sources";

/// How reading them went.
#[derive(Default)]
pub struct Files {
    notes: Vec<String>,
    /// Those that are there and could not be read. They stay as they are
    /// until the next start: what is in them is not known.
    left_alone: Vec<&'static str>,
}

impl Files {
    /// What was read, or nothing. A file that makes no sense is moved out of
    /// the way, so that a new one can be saved and the old one is still there.
    pub fn take<T: Default>(&mut self, what: &'static str, read: Result<T>) -> T {
        read.unwrap_or_else(|err| {
            match err.downcast_ref::<Broken>().map(|broken| config::set_aside(&broken.path)) {
                Some(Ok(kept)) => self.set_aside(what, &kept),
                _ => self.leave_alone(what, format!("{err:#}")),
            }
            T::default()
        })
    }

    /// The engine reads its settings by itself, and tells nobody when it could not.
    pub fn look_at(&mut self, what: &'static str, file: &Path) {
        if let Err(err) = std::fs::read(file)
            && err.kind() != ErrorKind::NotFound
        {
            self.leave_alone(what, format!("reading {}: {err}", file.display()));
        }
    }

    pub fn set_aside(&mut self, what: &'static str, kept: &Path) {
        self.note(format!("{what} could not be read. The file is kept as {}.", kept.display()));
    }

    pub fn leave_alone(&mut self, what: &'static str, why: impl Display) {
        self.left_alone.push(what);
        self.note(format!("{what} could not be read, so changes to them are not saved this time: {why}"));
    }

    pub fn note(&mut self, text: String) {
        log::warn!("{text}");
        self.notes.push(text);
    }

    /// Whether nothing is to be saved there. That has been said.
    pub fn leaves(&self, what: &str) -> bool {
        self.left_alone.contains(&what)
    }

    /// All there is to say, once.
    pub fn said(&mut self) -> Option<String> {
        let notes = std::mem::take(&mut self.notes);
        (!notes.is_empty()).then(|| notes.join("\n"))
    }
}

/// Write a file so that it is whole, or as it was before.
pub fn write(file: &Path, text: &str) -> Result<()> {
    use std::io::Write as _;
    let tmp = file.with_extension("json.tmp");
    let write = || -> Result<()> {
        let mut to = std::fs::File::create(&tmp)?;
        to.write_all(text.as_bytes())?;
        to.sync_all()?;
        Ok(std::fs::rename(&tmp, file)?)
    };
    write().with_context(|| format!("writing {}", file.display()))
}

/// A folder for the files of one test.
#[cfg(test)]
pub struct Folder(pub std::path::PathBuf);

#[cfg(test)]
impl Folder {
    pub fn new(name: &str) -> Self {
        let folder = std::env::temp_dir().join(format!("symphh-own-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        Self(folder)
    }

    /// What is in it, by name.
    pub fn holds(&self) -> Vec<String> {
        let name = |entry: std::io::Result<std::fs::DirEntry>| entry.unwrap().file_name().into_string().unwrap();
        let mut names: Vec<String> = std::fs::read_dir(&self.0).unwrap().map(name).collect();
        names.sort();
        names
    }
}

#[cfg(test)]
impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn broken(file: &Path) -> Result<Vec<u32>> {
        Err(Broken { path: file.to_path_buf(), line: 1, column: 5 }.into())
    }

    #[test]
    fn a_file_that_makes_no_sense_is_kept_and_named() {
        let folder = Folder::new("sense");
        let file = folder.0.join("collections.json");
        std::fs::write(&file, "{\"liked\": [").unwrap();
        let mut files = Files::default();
        assert_eq!(files.take(PLAYLISTS, broken(&file)), Vec::<u32>::new());
        let kept = folder.0.join("collections.json.broken");
        assert_eq!(std::fs::read_to_string(&kept).unwrap(), "{\"liked\": [");
        assert_eq!(folder.holds(), ["collections.json.broken"]);
        assert!(!files.leaves(PLAYLISTS), "a new one can be saved");
        assert_eq!(files.said(), Some(format!("Your playlists could not be read. The file is kept as {}.", kept.display())));
        assert_eq!(files.said(), None, "it is said once");
    }

    #[test]
    fn a_file_that_cannot_be_read_is_not_saved_over() {
        let mut files = Files::default();
        let read: Result<Vec<u32>> = Err(anyhow::anyhow!("Permission denied").context("reading sources.json"));
        assert!(files.take(SOURCES, read).is_empty());
        assert_eq!((files.leaves(SOURCES), files.leaves(PLAYLISTS)), (true, false));
        // One that makes no sense and cannot be moved either.
        let folder = Folder::new("stays");
        assert!(files.take(PLAYLISTS, broken(&folder.0.join("gone.json"))).is_empty());
        assert!(files.leaves(PLAYLISTS));
        let said = files.said().unwrap();
        assert_eq!(said.lines().count(), 2, "one does not take the other's place: {said}");
        assert!(said.contains("Your sources") && said.contains("sources.json: Permission denied"), "{said}");
    }

    #[test]
    fn files_that_are_well_or_not_there_are_not_spoken_of() {
        let folder = Folder::new("well");
        let file = folder.0.join("settings.json");
        let mut files = Files::default();
        files.look_at(SETTINGS, &file);
        std::fs::write(&file, "{}").unwrap();
        files.look_at(SETTINGS, &file);
        assert_eq!(files.take(SOURCES, Ok(vec![1, 2])), [1, 2]);
        assert_eq!((files.said(), files.leaves(SETTINGS)), (None, false));
        // A folder in its place is there and cannot be read.
        files.look_at(SETTINGS, &folder.0);
        assert!(files.leaves(SETTINGS));
    }
}
