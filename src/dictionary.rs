//! The dictionaries sympHH can read Japanese lyrics with: which there are,
//! the files each is made of, and where they are kept on this computer. None
//! is inside the program; each is fetched when someone asks for it.

use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result};
use serde::{Deserialize, Serialize};

/// A dictionary for reading the kanji in Japanese lyrics.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Dictionary {
    /// Small, and the one sympHH read with while it had one built in.
    Ipadic,
    /// Large; knows more rare words.
    Sudachi,
}

/// The one file a dictionary is fetched as. lindera publishes each built
/// dictionary as a zip on its GitHub releases and pins its checksum in that
/// dictionary's crate (`prebuilt.json`); these are those pins.
#[derive(Clone, Debug)]
pub struct Pin {
    /// The folder it is kept in: its short name and the version of its file.
    pub folder: &'static str,
    pub url: &'static str,
    /// The size of the zip.
    pub bytes: u64,
    pub sha256: &'static str,
    /// What it takes unpacked, in megabytes.
    pub on_disk_mb: u32,
}

const IPADIC: Pin = Pin {
    folder: "ipadic-7.4.2",
    url: "https://github.com/lindera/lindera/releases/download/v7.4.2/lindera-ipadic-7.4.2.zip",
    bytes: 10_519_913,
    sha256: "351e03fb1b03381e61c44166dfb1b6b496c016a69d8c261b2cfe19d3a30b6446",
    on_disk_mb: 46,
};

const SUDACHI: Pin = Pin {
    folder: "sudachidict-7.4.3",
    url: "https://github.com/lindera/lindera/releases/download/v7.4.3/lindera-sudachidict-7.4.3.zip",
    bytes: 131_412_463,
    sha256: "de4a39b078110b337a5e43ec021dbc5cbbb53e6ae7770efc75f931fd0439fe3b",
    on_disk_mb: 565,
};

impl Dictionary {
    pub const ALL: [Dictionary; 2] = [Dictionary::Ipadic, Dictionary::Sudachi];

    /// Its name as shown.
    pub fn name(self) -> &'static str {
        match self {
            Dictionary::Ipadic => "IPADIC",
            Dictionary::Sudachi => "SudachiDict",
        }
    }

    /// What sets it apart, in a few words.
    pub fn blurb(self) -> &'static str {
        match self {
            Dictionary::Ipadic => "Small. The one sympHH has always used.",
            Dictionary::Sudachi => "Large. Knows more rare words.",
        }
    }

    /// What getting it costs: "10 MB download, 46 MB on disk".
    pub fn sizes(self) -> String {
        let pin = self.pin();
        format!("{} MB download, {} MB on disk", pin.bytes / 1_000_000, pin.on_disk_mb)
    }

    pub fn pin(self) -> &'static Pin {
        match self {
            Dictionary::Ipadic => &IPADIC,
            Dictionary::Sudachi => &SUDACHI,
        }
    }

    /// What its folders' names begin with, whatever their version.
    fn prefix(self) -> &'static str {
        let folder = self.pin().folder;
        &folder[..=folder.find('-').unwrap_or(folder.len() - 1)]
    }
}

/// The folder all dictionaries are kept in.
pub fn root() -> Result<PathBuf> {
    let dir = crate::config::data_dir()?.join("dictionaries");
    std::fs::create_dir_all(&dir).with_context(|| format!("creating {}", dir.display()))?;
    Ok(dir)
}

/// Where a dictionary is kept, in the version this sympHH reads.
pub fn folder(root: &Path, dictionary: Dictionary) -> PathBuf {
    root.join(dictionary.pin().folder)
}

/// Whether a dictionary is there to read with. Its folder only gets its name
/// once everything is in it, so one file stands for all.
pub fn is_installed(root: &Path, dictionary: Dictionary) -> bool {
    folder(root, dictionary).join("metadata.json").is_file()
}

/// Folders of a dictionary in other versions than the one this sympHH reads,
/// left by an earlier sympHH.
pub fn other_versions(root: &Path, dictionary: Dictionary) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(root) else { return Vec::new() };
    let pinned = dictionary.pin().folder;
    let mut others: Vec<PathBuf> = entries
        .flatten()
        .filter(|entry| entry.path().is_dir())
        .filter(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            name.starts_with(dictionary.prefix()) && name != pinned && !name.ends_with(".tmp")
        })
        .map(|entry| entry.path())
        .collect();
    others.sort();
    others
}

/// Remove what a download that never finished left behind: the zip it was
/// writing and the folder it was unpacking into.
pub fn clear_leftovers(root: &Path) {
    let Ok(entries) = std::fs::read_dir(root) else { return };
    for path in entries.flatten().map(|entry| entry.path()) {
        match path.extension().and_then(|ext| ext.to_str()) {
            Some("part") if path.is_file() => drop(std::fs::remove_file(&path)),
            Some("tmp") if path.is_dir() => drop(std::fs::remove_dir_all(&path)),
            _ => {}
        }
    }
}

/// Delete a dictionary from this computer, earlier versions of it too.
pub fn remove(root: &Path, dictionary: Dictionary) -> Result<()> {
    let mut folders = other_versions(root, dictionary);
    folders.push(folder(root, dictionary));
    for dir in folders.into_iter().filter(|dir| dir.exists()) {
        std::fs::remove_dir_all(&dir).with_context(|| format!("removing {}", dir.display()))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A folder of its own for a test's files.
    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("symphh-dictionary-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn ipadic_is_pinned_at_the_version_the_tests_read() {
        let lock = include_str!("../Cargo.lock");
        let entry = lock.split("[[package]]").find(|p| p.contains("name = \"lindera-ipadic\"")).unwrap();
        let version = entry.lines().find_map(|l| l.strip_prefix("version = \"")).unwrap().trim_end_matches('"');
        let pin = Dictionary::Ipadic.pin();
        assert_eq!(pin.folder, format!("ipadic-{version}"));
        assert!(pin.url.ends_with(&format!("v{version}/lindera-ipadic-{version}.zip")), "{}", pin.url);
    }

    #[test]
    fn says_what_each_dictionary_costs() {
        assert_eq!(Dictionary::Ipadic.sizes(), "10 MB download, 46 MB on disk");
        assert_eq!(Dictionary::Sudachi.sizes(), "131 MB download, 565 MB on disk");
        assert_eq!((Dictionary::Ipadic.name(), Dictionary::Sudachi.name()), ("IPADIC", "SudachiDict"));
        assert_eq!(serde_json::to_string(&Dictionary::Sudachi).unwrap(), "\"sudachi\"");
    }

    #[test]
    fn installed_means_the_pinned_folder_is_whole() {
        let root = scratch("installed");
        assert!(!is_installed(&root, Dictionary::Ipadic));
        std::fs::create_dir_all(folder(&root, Dictionary::Ipadic)).unwrap();
        assert!(!is_installed(&root, Dictionary::Ipadic), "an empty folder is not a dictionary");
        std::fs::write(folder(&root, Dictionary::Ipadic).join("metadata.json"), b"{}").unwrap();
        assert!(is_installed(&root, Dictionary::Ipadic) && !is_installed(&root, Dictionary::Sudachi));
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn finds_and_clears_what_is_left_from_before() {
        let root = scratch("leftovers");
        for dir in ["ipadic-7.4.2", "ipadic-7.3.0", "sudachidict-7.4.3", "ipadic-7.4.2.tmp"] {
            std::fs::create_dir_all(root.join(dir)).unwrap();
        }
        std::fs::write(root.join("ipadic-7.4.2.zip.part"), b"half").unwrap();
        assert_eq!(other_versions(&root, Dictionary::Ipadic), [root.join("ipadic-7.3.0")]);
        assert!(other_versions(&root, Dictionary::Sudachi).is_empty());
        clear_leftovers(&root);
        assert!(!root.join("ipadic-7.4.2.tmp").exists() && !root.join("ipadic-7.4.2.zip.part").exists());
        assert!(root.join("ipadic-7.4.2").exists(), "installed ones are left alone");
        remove(&root, Dictionary::Ipadic).unwrap();
        assert!(!root.join("ipadic-7.4.2").exists() && !root.join("ipadic-7.3.0").exists());
        assert!(root.join("sudachidict-7.4.3").exists());
        std::fs::remove_dir_all(&root).unwrap();
    }
}
