//! Settings that only the desktop app has, in a file of their own beside the
//! engine's `settings.json`, as the phone app keeps its own. An older version
//! of sympHH does not know the file and leaves it as it is.

use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result};
use serde::{Deserialize, Serialize};

use crate::config;
use crate::equal::{Curve, Tuned};

/// What is missing in the file, or not there at all, is as here.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Own {
    /// Equaliser curves that were given a name, and profiles for headphones.
    pub curves: Vec<Curve>,
    /// Each output has an equaliser of its own.
    pub each_output: bool,
    pub tuned: Vec<Tuned>,
    /// With a crossfade, songs that follow each other on an album are joined.
    pub albums_whole: bool,
    /// Other songs of the library follow the last one of the queue.
    pub goes_on: bool,
    /// The sleep timer lets the song end.
    pub sleep_finishes: bool,
    /// Pause when headphones come out.
    pub unplug_pauses: bool,
    /// How many seconds later all lyrics come, besides each song's own timing.
    pub lyrics_delay: f32,
}

impl Default for Own {
    fn default() -> Self {
        Self {
            curves: Vec::new(),
            each_output: false,
            tuned: Vec::new(),
            albums_whole: true,
            goes_on: false,
            sleep_finishes: true,
            unplug_pauses: true,
            lyrics_delay: 0.,
        }
    }
}

/// The most that lyrics are moved for every song: Bluetooth takes up to about
/// a third of a second, a television some more.
pub const DELAY_MOST: f32 = 2.;

impl Own {
    pub fn load() -> Self {
        file().map(|file| Self::load_from(&file)).unwrap_or_default()
    }

    pub fn save(&self) -> Result<()> {
        self.save_to(&file()?)
    }

    fn load_from(file: &Path) -> Self {
        let Ok(text) = std::fs::read_to_string(file) else { return Self::default() };
        match serde_json::from_str::<Self>(&text) {
            Ok(own) => own.tidied(),
            Err(err) => {
                // It may hold curves that took an evening to make.
                let aside = file.with_extension("json.broken");
                log::warn!("{} could not be read ({err}) and is kept as {}", file.display(), aside.display());
                let _ = std::fs::rename(file, aside);
                Self::default()
            }
        }
    }

    fn save_to(&self, file: &Path) -> Result<()> {
        use std::io::Write as _;
        let tmp = file.with_extension("json.tmp");
        let write = || -> Result<()> {
            let mut to = std::fs::File::create(&tmp)?;
            to.write_all(serde_json::to_string_pretty(self)?.as_bytes())?;
            to.sync_all()?;
            Ok(std::fs::rename(&tmp, file)?)
        };
        write().with_context(|| format!("writing {}", file.display()))
    }

    /// These with what the Playback tab sets as `of` has it.
    pub fn with_playback_of(&self, of: &Self) -> Self {
        let Self { albums_whole, goes_on, sleep_finishes, unplug_pauses, .. } = *of;
        Self { albums_whole, goes_on, sleep_finishes, unplug_pauses, ..self.clone() }
    }

    /// With what is out of range brought into it.
    fn tidied(mut self) -> Self {
        let delay = self.lyrics_delay;
        self.lyrics_delay = if delay.is_finite() { delay.clamp(-DELAY_MOST, DELAY_MOST) } else { 0. };
        let bands = self.curves.iter_mut().map(|curve| &mut curve.bands).chain(self.tuned.iter_mut().map(|tuned| &mut tuned.bands));
        bands.flatten().for_each(|band| *band = band.tidied());
        self
    }
}

fn file() -> Result<PathBuf> {
    Ok(config::config_dir()?.join("desktop.json"))
}

#[cfg(test)]
mod tests {
    use super::Own;

    struct Folder(std::path::PathBuf);

    impl Folder {
        fn new(name: &str) -> Self {
            let folder = std::env::temp_dir().join(format!("symphh-own-{name}-{}", std::process::id()));
            std::fs::create_dir_all(&folder).unwrap();
            Self(folder)
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn a_file_with_less_in_it_keeps_what_it_says() {
        let folder = Folder::new("less");
        let file = folder.0.join("desktop.json");
        assert_eq!(Own::load_from(&file), Own::default());
        std::fs::write(&file, r#"{"goes_on": true, "lyrics_delay": 90, "of_a_later_version": 1}"#).unwrap();
        assert_eq!(Own::load_from(&file), Own { goes_on: true, lyrics_delay: 2., ..Own::default() });
    }

    #[test]
    fn what_is_written_is_read_again() {
        let folder = Folder::new("again");
        let file = folder.0.join("desktop.json");
        let own = Own { each_output: true, albums_whole: false, sleep_finishes: false, lyrics_delay: -0.3, ..Own::default() };
        own.save_to(&file).unwrap();
        assert_eq!(Own::load_from(&file), own);
        assert_eq!(std::fs::read_dir(&folder.0).unwrap().count(), 1, "nothing is left beside it");
    }

    #[test]
    fn a_broken_file_is_set_aside_and_not_written_over() {
        let folder = Folder::new("broken");
        let file = folder.0.join("desktop.json");
        std::fs::write(&file, "{\"curves\": [").unwrap();
        assert_eq!(Own::load_from(&file), Own::default());
        Own::default().save_to(&file).unwrap();
        assert_eq!(std::fs::read_to_string(folder.0.join("desktop.json.broken")).unwrap(), "{\"curves\": [");
    }
}
