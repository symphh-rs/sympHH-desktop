//! How the app begins where it was left: songs asked for with Play next are
//! next again, and the music goes on by itself if that is wanted.

use std::borrow::Borrow;
use std::fs::File;
use std::path::Path;

use serde::{Deserialize, Serialize};

use super::*;

/// How many songs behind the playing one were asked for with Play next. The
/// engine's session has no place for it, so it has a file of its own.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(super) struct Asked {
    /// The song they were to follow, and its place in the queue.
    after: TrackKey,
    at: usize,
    songs: usize,
}

impl Asked {
    const FILE: &str = "asked.json";

    /// So many `songs` were asked for to follow the one at this place.
    fn noted<T: Borrow<Track>>(queue: &[T], at: usize, songs: usize) -> Option<Self> {
        queue.get(at).filter(|_| songs > 0).map(|track| Self { after: track.borrow().key(), at, songs })
    }

    fn load(folder: &Path) -> Option<Self> {
        let text = std::fs::read_to_string(folder.join(Self::FILE)).ok()?;
        serde_json::from_str(&text).ok()
    }

    /// With nothing asked for there is no file.
    fn save(asked: Option<&Self>, folder: &Path) -> anyhow::Result<()> {
        let file = folder.join(Self::FILE);
        match asked {
            Some(asked) => kept::write(&file, &serde_json::to_string(asked)?),
            None => match std::fs::remove_file(&file) {
                Err(err) if err.kind() != std::io::ErrorKind::NotFound => Err(err.into()),
                _ => Ok(()),
            },
        }
    }

    /// How many are still asked for, of those that `stays` leaves in the
    /// queue. None where the queue was another when it was noted.
    fn left_in(&self, queue: &[Track], position: usize, stays: impl Fn(&Track) -> bool) -> usize {
        if position != self.at || queue.get(position).is_none_or(|track| track.key() != self.after) {
            return 0;
        }
        queue.iter().skip(position + 1).take(self.songs).filter(|track| stays(track)).count()
    }
}

/// Where the song at `position` is once only those that `stays` leaves are in
/// the queue. None if it went itself.
pub(super) fn place_left(queue: &[Track], position: usize, stays: impl Fn(&Track) -> bool) -> Option<usize> {
    stays(queue.get(position)?).then(|| queue[..position].iter().filter(|track| stays(track)).count())
}

/// Mark this copy of the app as running, for as long as the file is held open.
/// `None` when another one is. Where that cannot be told, this is the only one.
fn only_copy(folder: &Path) -> Option<Option<File>> {
    let open = || File::options().create(true).truncate(false).write(true).open(folder.join("running"));
    let Ok(file) = open() else { return Some(None) };
    match file.try_lock() {
        Err(std::fs::TryLockError::WouldBlock) => None,
        _ => Some(Some(file)),
    }
}

/// Whether the music starts by itself once the app is there.
#[derive(Debug, PartialEq)]
enum Starts {
    Now,
    /// The library is still being read.
    Later,
    No,
}

/// `untouched`: nothing was played or asked for yet. `status` is how the
/// song's source is doing, and `is_there` whether the song is still in it.
fn starts(untouched: bool, status: Option<&Status>, is_there: bool) -> Starts {
    match status {
        Some(Status::Syncing) if untouched => Starts::Later,
        Some(Status::Ready) if untouched && is_there => Starts::Now,
        _ => Starts::No,
    }
}

impl Shell {
    /// The songs asked for, from a queue as it was saved.
    pub(super) fn restore_asked(&mut self, queue: &[Track], position: usize) {
        let Ok(folder) = config::config_dir() else { return };
        let asked = Asked::load(&folder);
        self.asked = asked.as_ref().map_or(0, |asked| asked.left_in(queue, position, |track| self.is_enabled(&track.source_id)));
        self.saved_asked = asked;
    }

    pub(super) fn save_asked(&mut self) {
        // While somebody else chooses the songs, one's own are what comes back.
        let asked = match self.company.kept() {
            Some(own) => Asked::noted(&own.queue, own.position, own.asked),
            None => Asked::noted(&self.queue, self.position, self.asked),
        };
        if asked == self.saved_asked {
            return;
        }
        if let Err(err) = config::config_dir().and_then(|folder| Asked::save(asked.as_ref(), &folder)) {
            log::warn!("saving what was asked for: {err:#}");
        }
        self.saved_asked = asked;
    }

    /// Have the music go on where it was left, if that is wanted and another
    /// copy of the app is not at it already.
    pub(super) fn plan_start(&mut self) {
        let only = config::config_dir().map_or(Some(None), |folder| only_copy(&folder));
        self.starts_itself = self.own.plays_on_start && only.is_some();
        self.running = only.flatten();
    }

    /// Start it once the song's source has been read.
    pub(super) fn start_by_itself(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(track) = self.current() else {
            self.starts_itself = false;
            return;
        };
        let untouched = self.generation == 0 && !self.is_going() && !self.loading;
        let is_there = self.library.by_key.contains_key(&track.key());
        match starts(untouched, self.status.get(&track.source_id), is_there) {
            Starts::Later => return,
            Starts::Now => self.toggle_play(window, cx),
            Starts::No => {}
        }
        self.starts_itself = false;
    }
}

#[cfg(test)]
mod tests {
    use super::{Asked, Locator, Starts, Status, Track, only_copy, place_left, starts};
    use crate::kept::Folder;

    fn songs(names: &str) -> Vec<Track> {
        let song = |name: char| {
            serde_json::from_value(serde_json::json!({
                "source_id": "home", "locator": Locator::Subsonic(name.into()), "title": name, "artist": "", "album": "",
                "album_artist": "", "disc": 1, "number": 1, "secs": 60, "added": 0, "cover": null, "cover_id": null,
            }))
        };
        names.chars().map(|name| song(name).unwrap()).collect()
    }

    #[test]
    fn songs_asked_for_are_next_after_a_restart() {
        let folder = Folder::new("asked");
        assert_eq!(Asked::load(&folder.0), None);
        let queue = songs("abcde");
        let asked = Asked::noted(&queue, 1, 2).unwrap();
        assert_eq!(asked, Asked { after: queue[1].key(), at: 1, songs: 2 });
        assert!(Asked::noted(&queue, 1, 0).is_none() && Asked::noted::<Track>(&[], 0, 2).is_none());
        Asked::save(Some(&asked), &folder.0).unwrap();
        let read = Asked::load(&folder.0).unwrap();
        assert_eq!(read, asked);
        assert_eq!(read.left_in(&queue, 1, |_| true), 2);
        // Songs of a source that was switched off are not in the queue any more.
        assert_eq!(read.left_in(&queue, 1, |track| track.key() != queue[2].key()), 1);
        assert_eq!(read.left_in(&queue[..3], 1, |_| true), 1);
        // Noted for another song, or at another place.
        assert_eq!(read.left_in(&queue, 2, |_| true), 0);
        assert_eq!(read.left_in(&songs("azcde"), 1, |_| true), 0);
        assert_eq!(read.left_in(&[], 0, |_| true), 0);

        Asked::save(None, &folder.0).unwrap();
        Asked::save(None, &folder.0).unwrap();
        assert_eq!(Asked::load(&folder.0), None);
    }

    #[test]
    fn a_song_that_is_in_the_queue_twice_is_found_where_it_was() {
        let queue = songs("abacd");
        assert_eq!(place_left(&queue, 2, |_| true), Some(2), "what was asked for follows that one");
        let without = |gone: usize| {
            let gone = queue[gone].key();
            move |track: &Track| track.key() != gone
        };
        assert_eq!(place_left(&queue, 3, without(0)), Some(1));
        assert_eq!(place_left(&queue, 2, without(0)), None, "its source was switched off");
        assert_eq!(place_left(&queue, 5, |_| true), None);
        assert_eq!(place_left(&[], 0, |_| true), None);
    }

    #[test]
    fn a_second_copy_of_the_app_knows_of_the_first() {
        let folder = Folder::new("running");
        let first = only_copy(&folder.0);
        assert!(first.as_ref().is_some_and(Option::is_some));
        assert!(only_copy(&folder.0).is_none());
        drop(first);
        assert!(only_copy(&folder.0).is_some());
        // No folder to note it in.
        assert!(only_copy(&folder.0.join("none")).is_some_and(|file| file.is_none()));
    }

    #[test]
    fn the_music_starts_once_its_song_is_there() {
        assert_eq!(starts(true, Some(&Status::Syncing), false), Starts::Later);
        assert_eq!(starts(true, Some(&Status::Ready), true), Starts::Now);
        assert_eq!(starts(true, Some(&Status::Ready), false), Starts::No, "the song is gone");
        assert_eq!(starts(true, Some(&Status::Failed("away".into())), true), Starts::No);
        assert_eq!(starts(true, None, true), Starts::No, "its source is switched off");
        assert_eq!(starts(false, Some(&Status::Syncing), false), Starts::No, "something else was played");
        assert_eq!(starts(false, Some(&Status::Ready), true), Starts::No);
    }
}
