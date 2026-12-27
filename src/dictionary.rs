//! The dictionaries sympHH can read Japanese lyrics with: which there are,
//! the files each is made of, and where they are kept on this computer. None
//! is inside the program; each is fetched when someone asks for it.

use std::io::{Read, Write as _};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use anyhow::{Context as _, Result, bail};
use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};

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

/// A dictionary is asked for: it is wanted from now on, and the one in use
/// if none was.
pub fn want(in_use: &mut Option<Dictionary>, wanted: &mut Vec<Dictionary>, dictionary: Dictionary) {
    if !wanted.contains(&dictionary) {
        wanted.push(dictionary);
    }
    in_use.get_or_insert(dictionary);
}

/// A dictionary is removed, or its download cancelled: it is no longer
/// wanted. If it was the one in use, another wanted one takes over, and
/// failing that none.
pub fn forget(in_use: &mut Option<Dictionary>, wanted: &mut Vec<Dictionary>, dictionary: Dictionary) {
    wanted.retain(|kept| *kept != dictionary);
    if *in_use == Some(dictionary) {
        *in_use = wanted.first().copied();
    }
}

/// The wanted dictionaries that are not on this computer in the version this
/// sympHH reads: the ones to fetch.
pub fn missing(root: &Path, wanted: &[Dictionary]) -> Vec<Dictionary> {
    wanted.iter().copied().filter(|dictionary| !is_installed(root, *dictionary)).collect()
}

/// The dictionary to read with now: the one in use, once it is here.
pub fn readable(root: &Path, in_use: Option<Dictionary>) -> Option<Dictionary> {
    in_use.filter(|dictionary| is_installed(root, *dictionary))
}

/// A dictionary is chosen to read with, or none is. One that is read with
/// is wanted too, or it would not be fetched again when it goes missing.
pub fn use_one(in_use: &mut Option<Dictionary>, wanted: &mut Vec<Dictionary>, dictionary: Option<Dictionary>) {
    if let Some(dictionary) = dictionary.filter(|dictionary| !wanted.contains(dictionary)) {
        wanted.push(dictionary);
    }
    *in_use = dictionary;
}

/// How long a download of `bytes` may take: enough for a line that manages
/// 20 kB a second, and never under ten minutes.
fn time_allowed(bytes: u64) -> std::time::Duration {
    std::time::Duration::from_secs((bytes / 20_000).max(10 * 60) + 60)
}

/// A download was stopped by whoever asked for it, which is not a failure.
#[derive(Debug)]
pub struct Cancelled;

impl std::fmt::Display for Cancelled {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("cancelled")
    }
}

impl std::error::Error for Cancelled {}

/// Fetch a dictionary and install it in the folder all of them are kept in.
/// `got` counts the bytes downloaded so far; setting `cancelled` stops it.
/// Blocking. Earlier versions of the dictionary go once this one is in place.
pub fn fetch(dictionary: Dictionary, got: &AtomicU64, cancelled: &AtomicBool) -> Result<()> {
    let root = root()?;
    let pin = dictionary.pin();
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(time_allowed(pin.bytes)))
        .user_agent(concat!("symphh/", env!("CARGO_PKG_VERSION")))
        .build()
        .into();
    let mut response = agent.get(pin.url).call().context("connecting to GitHub")?;
    install(&root, pin, &mut response.body_mut().as_reader(), got, cancelled)?;
    for old in other_versions(&root, dictionary) {
        let _ = std::fs::remove_dir_all(old);
    }
    Ok(())
}

/// Install the dictionary `pin` names from `source`, its zip, into `root`.
/// The zip is written out while its checksum is worked out, as the updater
/// does; only one that is whole and is the pinned file is unpacked, beside
/// its final place, and then given its name. Whatever goes wrong, and a
/// cancel at any time before that, leaves nothing behind.
pub fn install(root: &Path, pin: &Pin, source: &mut dyn Read, got: &AtomicU64, cancelled: &AtomicBool) -> Result<()> {
    // Names of this install's own, so that one being cancelled and one just
    // started for the same dictionary do not write each other's files.
    static INSTALLS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let nth = INSTALLS.fetch_add(1, Ordering::Relaxed);
    let part = root.join(format!("{}.{nth}.zip.part", pin.folder));
    let unpacked = root.join(format!("{}.{nth}.tmp", pin.folder));
    let stopped = || if cancelled.load(Ordering::Relaxed) { Err(Cancelled) } else { Ok(()) };
    let installed = (|| {
        download(&part, pin, source, got, cancelled)?;
        let _ = std::fs::remove_dir_all(&unpacked);
        unpack(&part, &unpacked, cancelled)?;
        // The last moment a cancel can still leave nothing behind.
        stopped()?;
        let dest = root.join(pin.folder);
        if dest.exists() {
            std::fs::remove_dir_all(&dest).with_context(|| format!("replacing {}", dest.display()))?;
        }
        std::fs::rename(&unpacked, &dest).with_context(|| format!("putting {} in place", dest.display()))
    })();
    let _ = std::fs::remove_file(&part);
    if installed.is_err() {
        let _ = std::fs::remove_dir_all(&unpacked);
    }
    installed
}

/// Write `source` to `part`, and fail unless it is the file `pin` names:
/// that long, with that checksum.
fn download(part: &Path, pin: &Pin, source: &mut dyn Read, got: &AtomicU64, cancelled: &AtomicBool) -> Result<()> {
    let mut file = std::fs::File::create(part).with_context(|| format!("creating {}", part.display()))?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0; 1 << 16];
    got.store(0, Ordering::Relaxed);
    loop {
        if cancelled.load(Ordering::Relaxed) {
            return Err(Cancelled.into());
        }
        let read = source.read(&mut buffer).context("downloading the dictionary")?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
        file.write_all(&buffer[..read]).with_context(|| format!("writing {}", part.display()))?;
        // More than the file holds is not the file: no need to take it all.
        if got.fetch_add(read as u64, Ordering::Relaxed) + read as u64 > pin.bytes {
            bail!("the download is larger than it should be");
        }
    }
    file.sync_all()?;
    if got.load(Ordering::Relaxed) != pin.bytes {
        bail!("the download was cut short");
    }
    let actual: String = hasher.finalize().iter().map(|byte| format!("{byte:02x}")).collect();
    if actual != pin.sha256 {
        bail!("the download does not match its checksum, so it was thrown away");
    }
    Ok(())
}

/// Unpack a dictionary's zip into `dest`. The zip holds one folder with the
/// dictionary's files in it, and that is all it may hold: a name that would
/// land anywhere else is refused.
fn unpack(zip: &Path, dest: &Path, cancelled: &AtomicBool) -> Result<()> {
    let file = std::fs::File::open(zip).with_context(|| format!("opening {}", zip.display()))?;
    let mut archive = zip::ZipArchive::new(file).context("the download is not a zip file")?;
    std::fs::create_dir_all(dest).with_context(|| format!("creating {}", dest.display()))?;
    let mut folder: Option<String> = None;
    for index in 0..archive.len() {
        if cancelled.load(Ordering::Relaxed) {
            return Err(Cancelled.into());
        }
        let mut entry = archive.by_index(index).context("reading the zip file")?;
        let name = entry.name().context("reading the zip file")?.into_owned();
        let Some((_, inside)) = entry_place(&name).filter(|(top, _)| folder.get_or_insert_with(|| top.to_string()) == top)
        else {
            bail!("unexpected file in the zip: {name}");
        };
        // The folder's own entry.
        if inside.is_empty() {
            continue;
        }
        let path = dest.join(inside);
        let mut out = std::fs::File::create(&path).with_context(|| format!("creating {}", path.display()))?;
        std::io::copy(&mut entry, &mut out).with_context(|| format!("unpacking {name}"))?;
        out.sync_all()?;
    }
    Ok(())
}

/// Where an entry of a dictionary's zip belongs: the folder it is in and its
/// file name there, which is empty for the folder's own entry. `None` for a
/// name of any other shape: loose, deeper, absolute, or with `..` in it.
fn entry_place(name: &str) -> Option<(&str, &str)> {
    let plain = |part: &str| part != "." && part != ".." && !part.contains(['/', '\\', ':']);
    let (top, inside) = name.split_once('/')?;
    (!top.is_empty() && plain(top) && plain(inside)).then_some((top, inside))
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

    /// A zip with these entries; a name ending in a slash is a folder.
    fn zipped(entries: &[(&str, &[u8])]) -> Vec<u8> {
        use std::io::Write as _;
        let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        let options = zip::write::SimpleFileOptions::default();
        for (name, bytes) in entries {
            if name.ends_with('/') {
                zip.add_directory(*name, options).unwrap();
            } else {
                zip.start_file(*name, options).unwrap();
                zip.write_all(bytes).unwrap();
            }
        }
        zip.finish().unwrap().into_inner()
    }

    /// The pin a file of these bytes would have.
    fn pin_of(bytes: &[u8]) -> Pin {
        use sha2::Digest as _;
        let sum: String = sha2::Sha256::digest(bytes).iter().map(|byte| format!("{byte:02x}")).collect();
        Pin { folder: "test-1.0", url: "", bytes: bytes.len() as u64, sha256: sum.leak(), on_disk_mb: 1 }
    }

    #[test]
    fn a_good_zip_becomes_the_dictionary_folder() {
        let root = scratch("install");
        let zip = zipped(&[("lindera-test/", b""), ("lindera-test/metadata.json", b"{}"), ("lindera-test/dict.words", b"words")]);
        let (got, cancelled) = (AtomicU64::new(0), AtomicBool::new(false));
        install(&root, &pin_of(&zip), &mut zip.as_slice(), &got, &cancelled).unwrap();
        assert_eq!(std::fs::read(root.join("test-1.0/dict.words")).unwrap(), b"words");
        assert_eq!(got.load(Ordering::Relaxed), zip.len() as u64);
        assert_eq!(std::fs::read_dir(&root).unwrap().count(), 1, "nothing else is left");
        // Installing again replaces what is there.
        install(&root, &pin_of(&zip), &mut zip.as_slice(), &got, &cancelled).unwrap();
        assert_eq!(std::fs::read_dir(root.join("test-1.0")).unwrap().count(), 2);
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_download_that_is_wrong_leaves_nothing() {
        let zip = zipped(&[("d/metadata.json", b"{}")]);
        let empty = |root: &Path| std::fs::read_dir(root).unwrap().count() == 0;
        let (got, go, stop) = (AtomicU64::new(0), AtomicBool::new(false), AtomicBool::new(true));
        // Not the pinned file.
        let root = scratch("wrong-sum");
        let other = Pin { sha256: "0000000000000000000000000000000000000000000000000000000000000000", ..pin_of(&zip) };
        assert!(install(&root, &other, &mut zip.as_slice(), &got, &go).is_err() && empty(&root));
        // Cut off: the connection dropped.
        let root = scratch("cut-off");
        assert!(install(&root, &pin_of(&zip), &mut &zip[..zip.len() / 2], &got, &go).is_err() && empty(&root));
        // Cancelled.
        let root = scratch("cancelled");
        let err = install(&root, &pin_of(&zip), &mut zip.as_slice(), &got, &stop).unwrap_err();
        assert!(err.is::<Cancelled>() && empty(&root));
        // Nowhere to write: the folder is a file.
        let root = scratch("unwritable").join("file");
        std::fs::write(&root, b"").unwrap();
        assert!(install(&root, &pin_of(&zip), &mut zip.as_slice(), &got, &go).is_err());
    }

    #[test]
    fn a_cancel_while_unpacking_installs_nothing() {
        /// A download whose switch is thrown just as it ends.
        struct ThenCancel<'a>(&'a [u8], &'a AtomicBool);
        impl Read for ThenCancel<'_> {
            fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
                let read = self.0.read(buffer)?;
                if read == 0 {
                    self.1.store(true, Ordering::Relaxed);
                }
                Ok(read)
            }
        }
        let zip = zipped(&[("d/metadata.json", b"{}"), ("d/dict.words", b"words")]);
        let root = scratch("cancel-late");
        let (got, cancelled) = (AtomicU64::new(0), AtomicBool::new(false));
        let err = install(&root, &pin_of(&zip), &mut ThenCancel(&zip, &cancelled), &got, &cancelled).unwrap_err();
        assert!(err.is::<Cancelled>(), "{err:#}");
        assert_eq!(std::fs::read_dir(&root).unwrap().count(), 0);
    }

    #[test]
    fn a_download_longer_than_pinned_is_dropped_early() {
        let zip = zipped(&[("d/metadata.json", b"{}")]);
        let root = scratch("too-long");
        let (got, go) = (AtomicU64::new(0), AtomicBool::new(false));
        // What is sent goes on for ten megabytes after the file.
        let mut endless = zip.as_slice().chain(std::io::repeat(0).take(10 << 20));
        assert!(install(&root, &pin_of(&zip), &mut endless, &got, &go).is_err());
        assert!(got.load(Ordering::Relaxed) < zip.len() as u64 + (1 << 17), "it stops soon after the pinned size");
        assert_eq!(std::fs::read_dir(&root).unwrap().count(), 0);
    }

    #[test]
    fn a_large_dictionary_is_given_longer_to_arrive() {
        let (small, large) = (Dictionary::Ipadic.pin().bytes, Dictionary::Sudachi.pin().bytes);
        // A slow line gets there too: 20 kB a second is enough.
        assert!(time_allowed(large) >= std::time::Duration::from_secs(large / 20_000));
        assert!(time_allowed(small) >= std::time::Duration::from_secs(10 * 60));
        assert!(time_allowed(large) > time_allowed(small));
    }

    #[test]
    fn using_a_dictionary_keeps_it_wanted() {
        use Dictionary::{Ipadic, Sudachi};
        let (mut in_use, mut wanted) = (Some(Ipadic), vec![Ipadic]);
        use_one(&mut in_use, &mut wanted, Some(Sudachi));
        assert_eq!((in_use, wanted.clone()), (Some(Sudachi), vec![Ipadic, Sudachi]));
        use_one(&mut in_use, &mut wanted, None);
        assert_eq!((in_use, wanted), (None, vec![Ipadic, Sudachi]), "reading with none forgets nothing");
    }

    #[test]
    fn only_plain_names_in_one_folder_are_unpacked() {
        assert_eq!(entry_place("lindera-ipadic/dict.words"), Some(("lindera-ipadic", "dict.words")));
        assert_eq!(entry_place("lindera-ipadic/"), Some(("lindera-ipadic", "")), "the folder's own entry");
        for bad in ["../evil", "/abs", "a/b/c", "loose", "a/..", "a/.", "./x", "a\\b/x", "a/b\\c", "C:/x", "a/c:x", ""] {
            assert_eq!(entry_place(bad), None, "{bad}");
        }
    }

    #[test]
    fn a_zip_that_reaches_outside_its_folder_is_refused() {
        for names in [&["../evil"][..], &["/abs"], &["a/b/c"], &["a/x", "b/y"], &["loose"]] {
            let entries: Vec<(&str, &[u8])> = names.iter().map(|n| (*n, &b"x"[..])).collect();
            let zip = zipped(&entries);
            let root = scratch("unsafe");
            let (got, go) = (AtomicU64::new(0), AtomicBool::new(false));
            assert!(install(&root, &pin_of(&zip), &mut zip.as_slice(), &got, &go).is_err(), "{names:?}");
            assert_eq!(std::fs::read_dir(&root).unwrap().count(), 0, "{names:?}");
        }
    }

    /// Downloads 10 MB into the real dictionaries folder; run with `--ignored`.
    /// `XDG_DATA_HOME` names another place for it on Linux.
    #[test]
    #[ignore]
    fn fetches_the_real_ipadic() {
        let (got, go) = (AtomicU64::new(0), AtomicBool::new(false));
        fetch(Dictionary::Ipadic, &got, &go).unwrap();
        assert_eq!(got.load(Ordering::Relaxed), Dictionary::Ipadic.pin().bytes);
        assert!(is_installed(&root().unwrap(), Dictionary::Ipadic));
    }

    /// Downloads 131 MB and unpacks 565 MB into the real dictionaries folder;
    /// run with `--ignored`.
    #[test]
    #[ignore]
    fn fetches_the_real_sudachidict() {
        let (got, go) = (AtomicU64::new(0), AtomicBool::new(false));
        fetch(Dictionary::Sudachi, &got, &go).unwrap();
        assert_eq!(got.load(Ordering::Relaxed), Dictionary::Sudachi.pin().bytes);
        assert!(is_installed(&root().unwrap(), Dictionary::Sudachi));
    }

    #[test]
    fn getting_and_removing_move_the_one_in_use() {
        use Dictionary::{Ipadic, Sudachi};
        let (mut in_use, mut wanted) = (None, Vec::new());
        want(&mut in_use, &mut wanted, Ipadic);
        assert_eq!((in_use, wanted.clone()), (Some(Ipadic), vec![Ipadic]), "the first one got is the one in use");
        want(&mut in_use, &mut wanted, Sudachi);
        want(&mut in_use, &mut wanted, Sudachi);
        assert_eq!((in_use, wanted.clone()), (Some(Ipadic), vec![Ipadic, Sudachi]), "a second one changes nothing in use");
        forget(&mut in_use, &mut wanted, Ipadic);
        assert_eq!((in_use, wanted.clone()), (Some(Sudachi), vec![Sudachi]), "the other takes over");
        forget(&mut in_use, &mut wanted, Sudachi);
        assert_eq!((in_use, wanted.clone()), (None, vec![]));
        // Removing one that is not in use leaves the one in use alone.
        let (mut in_use, mut wanted) = (Some(Sudachi), vec![Ipadic, Sudachi]);
        forget(&mut in_use, &mut wanted, Ipadic);
        assert_eq!((in_use, wanted), (Some(Sudachi), vec![Sudachi]));
    }

    #[test]
    fn what_is_wanted_but_not_there_is_fetched_and_not_read_with() {
        let root = scratch("missing");
        std::fs::create_dir_all(folder(&root, Dictionary::Ipadic)).unwrap();
        std::fs::write(folder(&root, Dictionary::Ipadic).join("metadata.json"), b"{}").unwrap();
        // A folder of another version does not count.
        std::fs::create_dir_all(root.join("sudachidict-7.0.0")).unwrap();
        assert_eq!(missing(&root, &[Dictionary::Ipadic, Dictionary::Sudachi]), [Dictionary::Sudachi]);
        assert_eq!(readable(&root, Some(Dictionary::Ipadic)), Some(Dictionary::Ipadic));
        assert_eq!(readable(&root, Some(Dictionary::Sudachi)), None, "not arrived yet: as with none");
        assert_eq!(readable(&root, None), None);
        std::fs::remove_dir_all(&root).unwrap();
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
