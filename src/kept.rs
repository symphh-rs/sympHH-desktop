//! Our own files as the app starts: what is said of one that cannot be read,
//! and that nothing is saved over it.

use std::fmt::Display;
use std::path::Path;

use anyhow::{Context as _, Result};

use crate::config::{self, Broken, Unread};

/// What is in each of them, as a notice says it.
pub const SETTINGS: &str = "Your settings";
pub const MORE_SETTINGS: &str = "Some of your settings";
pub const PLAYLISTS: &str = "Your playlists";
pub const SOURCES: &str = "Your sources";
pub const QUEUE: &str = "Your queue";
pub const PLAYS: &str = "Your play history";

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

    /// The settings, the queue and the play history, where the engine could
    /// not read them. It sets damaged ones aside by itself. Settings that could
    /// be read in part are still in their place, though: true where they are to
    /// be saved as they were read, or this would be said with every start.
    #[must_use]
    pub fn unread(&mut self, files: Vec<Unread>) -> bool {
        let in_part = files.iter().any(|file| file.partly && file.kept.is_ok());
        for Unread { path, partly, kept } in files {
            let what = match path.file_name().and_then(|name| name.to_str()) {
                Some("session.json") => QUEUE,
                Some("history.json") => PLAYS,
                _ => SETTINGS,
            };
            match kept {
                Ok(kept) => self.set_aside(if partly { MORE_SETTINGS } else { what }, &kept),
                // Then none of it is saved, whatever could be read.
                Err(why) => self.leave_alone(what, why),
            }
        }
        in_part
    }

    pub fn set_aside(&mut self, what: &'static str, kept: &Path) {
        self.note(format!("{what} could not be read. The file is kept as {}.", kept.display()));
    }

    pub fn leave_alone(&mut self, what: &'static str, why: impl Display) {
        self.left_alone.push(what);
        let them = if matches!(what, QUEUE | PLAYS) { "it" } else { "them" };
        self.note(format!("{what} could not be read, so changes to {them} are not saved this time: {why}"));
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
    fn files_that_are_well_are_not_spoken_of() {
        let mut files = Files::default();
        assert!(!files.unread(Vec::new()));
        assert_eq!(files.take(SOURCES, Ok(vec![1, 2])), [1, 2]);
        assert_eq!((files.said(), files.leaves(SOURCES), files.leaves(SETTINGS)), (None, false, false));
    }

    #[test]
    fn what_the_engine_could_not_read_is_told_by_what_is_in_it() {
        let unread = |name: &str, partly, kept: std::result::Result<&str, &str>| Unread {
            path: Path::new("/cfg").join(name),
            partly,
            kept: kept.map(|name| Path::new("/cfg").join(name)).map_err(String::from),
        };
        let mut files = Files::default();
        let in_part = files.unread(vec![
            unread("settings.json", true, Ok("settings.json.broken")),
            unread("session.json", false, Ok("session.json.broken-2")),
            unread("history.json", false, Err("reading /cfg/history.json: Permission denied")),
        ]);
        assert!(in_part, "what could be read of the settings is saved, or the next start says it again");
        let said = files.said().unwrap();
        let wanted = [
            "Some of your settings could not be read. The file is kept as /cfg/settings.json.broken.",
            "Your queue could not be read. The file is kept as /cfg/session.json.broken-2.",
            "Your play history could not be read, so changes to it are not saved this time: \
             reading /cfg/history.json: Permission denied",
        ];
        assert_eq!(said.lines().collect::<Vec<_>>(), wanted);
        let left = [SETTINGS, MORE_SETTINGS, QUEUE, PLAYS].map(|what| files.leaves(what));
        assert_eq!(left, [false, false, false, true], "what was set aside is saved anew");

        // No copy of it could be made, so the file stays as it is.
        assert!(!files.unread(vec![unread("settings.json", true, Err("Permission denied"))]));
        assert!(files.leaves(SETTINGS) && !files.leaves(MORE_SETTINGS));
        assert!(files.said().unwrap().starts_with("Your settings could not be read, so changes to them are not saved"));
        // One of which nothing could be read is out of its place by itself.
        assert!(!files.unread(vec![unread("settings.json", false, Ok("settings.json.broken"))]));
    }
}
