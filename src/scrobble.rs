//! Telling a track's server about the listening to it: that the track is on,
//! and when enough of it has been heard to count as played ("scrobbling").
//!
//! Enough is half the track or four minutes, whichever comes first. That is
//! the rule Last.fm set, and the one Navidrome's own player goes by.

use std::sync::mpsc;
use std::time::Duration;

use crate::config::SourceConfig;
use crate::library::{Locator, Track, TrackKey};
use crate::sources::PlayReport;

/// This much of a track heard counts as played, however long the track is.
const LONG_ENOUGH: Duration = Duration::from_secs(4 * 60);

/// The listening to one track of a server, from when it started to sound.
pub struct Listening {
    pub track: TrackKey,
    /// The track's length in seconds, 0 when it is not known.
    secs: u32,
    /// When it started to sound, in milliseconds since 1970.
    started: u64,
    /// Where in the track playback was at the last look.
    at: Duration,
    /// How much of the track has sounded. Pauses add nothing, and neither
    /// does what was skipped over.
    heard: Duration,
    /// Whether it has been said that the track counts as played.
    counted: bool,
}

impl Listening {
    /// A track starts to sound, `at` this point in it, `now` in milliseconds
    /// since 1970.
    pub fn begin(track: &Track, at: Duration, now: u64) -> Self {
        Self { track: track.key(), secs: track.secs, started: now, at, heard: Duration::ZERO, counted: false }
    }

    /// Whether there is a server to tell about it. A file on this computer
    /// has none; it is followed all the same, for the record kept here of
    /// what was played.
    pub fn for_server(&self) -> bool {
        !matches!(self.track.locator, Locator::File(_))
    }

    /// Playback has got to `position` by playing. Says so, once, when the
    /// track has been heard for long enough to count as played. An earlier
    /// position than the last is not believed: the player gives one while a
    /// track before this one fades out, and after this one has run out.
    pub fn reached(&mut self, position: Duration) -> Option<PlayReport> {
        if position > self.at {
            self.heard += position - self.at;
            self.at = position;
        }
        let half = self.secs > 0 && self.heard * 2 >= Duration::from_secs(self.secs as u64);
        if self.counted || !(half || self.heard >= LONG_ENOUGH) {
            return None;
        }
        self.counted = true;
        Some(PlayReport::Played { started: self.started })
    }

    /// Playback was moved to `position` by hand: nothing in between was heard.
    pub fn moved_to(&mut self, position: Duration) {
        self.at = position;
    }

    /// The track played to its end, which the last look at the player came
    /// a moment before.
    pub fn ended(&mut self) -> Option<PlayReport> {
        if self.secs == 0 {
            return None;
        }
        self.reached(Duration::from_secs(self.secs as u64))
    }

    fn seconds_in(&self) -> u32 {
        self.at.as_secs() as u32
    }

    pub fn started(&self) -> PlayReport {
        PlayReport::Started { at: self.seconds_in() }
    }

    /// It was paused, or goes on after a pause.
    pub fn paused(&self, paused: bool) -> PlayReport {
        PlayReport::Paused { at: self.seconds_in(), paused }
    }

    /// Nothing has changed since the server was last told.
    pub fn still(&self, paused: bool) -> PlayReport {
        PlayReport::Still { at: self.seconds_in(), paused }
    }

    /// It is over: it ended, or something else was put on.
    pub fn over(&self) -> PlayReport {
        PlayReport::Stopped { at: self.seconds_in() }
    }
}

/// A source, a song of it, what to say, and whether the song plays as a copy
/// its server converts.
type Job = (SourceConfig, Locator, PlayReport, bool);

/// Sends what servers are to be told, one thing after another in the order
/// given, away from the main thread: a server that is slow holds nothing up.
pub struct Reporter {
    jobs: mpsc::Sender<Job>,
}

impl Reporter {
    pub fn start() -> Self {
        Self::sending_with(|(source, locator, what, converted)| {
            if let Err(err) = crate::sources::report(&source, &locator, what, converted) {
                log::warn!("telling a server what is playing: {err:#}");
            }
        })
    }

    fn sending_with(send: impl Fn(Job) + Send + 'static) -> Self {
        let (jobs, waiting) = mpsc::channel::<Job>();
        let sender = std::thread::Builder::new().name("play reports".into()).spawn(move || {
            for job in waiting {
                send(job);
            }
        });
        if let Err(err) = sender {
            log::warn!("servers will not be told what is playing: {err}");
        }
        Self { jobs }
    }

    pub fn tell(&self, source: &SourceConfig, locator: &Locator, what: PlayReport, converted: bool) {
        let _ = self.jobs.send((source.clone(), locator.clone(), what, converted));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Some moment, in milliseconds since 1970.
    const NOW: u64 = 1_766_900_000_000;

    fn song(locator: serde_json::Value, secs: u32) -> Track {
        serde_json::from_value(serde_json::json!({
            "source_id": "src", "locator": locator,
            "title": "Song", "artist": "Art", "album": "Alb", "album_artist": "Art",
            "disc": 1, "number": 1, "secs": secs, "added": 0, "cover": null, "cover_id": null,
        }))
        .unwrap()
    }

    /// The listening to a server's song of this length, from its start.
    fn listening(secs: u32) -> Listening {
        Listening::begin(&song(serde_json::json!({"Subsonic": "s1"}), secs), Duration::ZERO, NOW)
    }

    fn at(secs: f32) -> Duration {
        Duration::from_secs_f32(secs)
    }

    const PLAYED: Option<PlayReport> = Some(PlayReport::Played { started: NOW });

    #[test]
    fn a_track_counts_as_played_once_half_of_it_was_heard() {
        let mut listening = listening(100);
        assert_eq!(listening.reached(at(49.9)), None);
        assert_eq!(listening.reached(at(50.)), PLAYED);
        // Said once.
        assert_eq!(listening.reached(at(99.)), None);
        assert_eq!(listening.ended(), None);
    }

    #[test]
    fn a_long_track_counts_after_four_minutes() {
        let mut listening = listening(600);
        assert_eq!(listening.reached(at(239.)), None);
        assert_eq!(listening.reached(at(240.)), PLAYED);
    }

    #[test]
    fn a_track_of_unknown_length_counts_after_four_minutes() {
        let mut listening = listening(0);
        assert_eq!(listening.reached(at(1.)), None);
        assert_eq!(listening.reached(at(239.)), None);
        assert_eq!(listening.ended(), None, "where its end is, is not known");
        assert_eq!(listening.reached(at(240.)), PLAYED);
    }

    #[test]
    fn what_was_skipped_over_was_not_heard() {
        let mut listening = listening(100);
        assert_eq!(listening.reached(at(10.)), None);
        listening.moved_to(at(80.));
        // Ten seconds at the start and twenty at the end.
        assert_eq!(listening.ended(), None);
        // Back to the start and on: what is heard again counts again.
        listening.moved_to(at(0.));
        assert_eq!(listening.reached(at(19.)), None);
        assert_eq!(listening.reached(at(20.)), PLAYED);
    }

    #[test]
    fn a_pause_adds_nothing() {
        let mut listening = listening(100);
        assert_eq!(listening.reached(at(49.)), None);
        // The player still says where it stopped, or where a track before this one was.
        assert_eq!(listening.reached(at(49.)), None);
        assert_eq!(listening.reached(at(0.)), None);
        assert_eq!(listening.reached(at(49.5)), None);
        assert_eq!(listening.reached(at(50.)), PLAYED);
    }

    #[test]
    fn a_track_that_ran_out_is_over_at_its_end() {
        let mut listening = listening(100);
        assert_eq!(listening.reached(at(98.7)), PLAYED);
        assert_eq!(listening.over(), PlayReport::Stopped { at: 98 });
        // The last look at the player came a moment before the end.
        assert_eq!(listening.ended(), None);
        assert_eq!(listening.over(), PlayReport::Stopped { at: 100 });

        // One so short that it ran out before a look found it half heard.
        let mut short = self::listening(3);
        assert_eq!(short.reached(at(1.2)), None);
        assert_eq!(short.ended(), PLAYED);
    }

    #[test]
    fn says_where_the_track_stands() {
        // Taken up where the last run left it, thirty seconds in.
        let track = song(serde_json::json!({"Jellyfin": "i1"}), 100);
        let mut listening = Listening::begin(&track, at(30.), NOW);
        assert_eq!(listening.track, track.key());
        assert_eq!(listening.started(), PlayReport::Started { at: 30 });
        assert_eq!(listening.reached(at(42.9)), None);
        assert_eq!(listening.paused(true), PlayReport::Paused { at: 42, paused: true });
        assert_eq!(listening.paused(false), PlayReport::Paused { at: 42, paused: false });
        assert_eq!(listening.still(true), PlayReport::Still { at: 42, paused: true });
        assert_eq!(listening.over(), PlayReport::Stopped { at: 42 });
        // Half of it heard, counted from where it was taken up.
        assert_eq!(listening.reached(at(79.9)), None);
        assert_eq!(listening.reached(at(80.)), PLAYED);
    }

    #[test]
    fn a_file_on_this_computer_is_followed_but_has_no_server_to_tell() {
        let file = song(serde_json::json!({"File": "/music/song.flac"}), 100);
        let mut on_disk = Listening::begin(&file, Duration::ZERO, NOW);
        assert!(!on_disk.for_server());
        assert!(listening(100).for_server());
        // It counts as played like any other, for the record kept here.
        assert_eq!(on_disk.reached(at(49.)), None);
        assert_eq!(on_disk.reached(at(50.)), PLAYED);
    }

    #[test]
    fn reports_go_out_one_after_another_in_the_order_given() {
        let (sent, arrived) = mpsc::channel();
        let reporter = Reporter::sending_with(move |(source, locator, what, _): Job| {
            // The first takes its time: the ones after it wait their turn.
            if what == (PlayReport::Started { at: 0 }) {
                std::thread::sleep(Duration::from_millis(50));
            }
            let _ = sent.send((source.id, locator, what, std::thread::current().id()));
        });
        let source: SourceConfig = serde_json::from_value(serde_json::json!({
            "id": "src", "kind": {"type": "subsonic", "url": "https://m.example", "username": "me"},
        }))
        .unwrap();
        let song = Locator::Subsonic("s1".into());
        let told = [PlayReport::Started { at: 0 }, PlayReport::Played { started: NOW }, PlayReport::Stopped { at: 100 }];
        for what in told {
            reporter.tell(&source, &song, what, false);
        }
        for what in told {
            let (id, locator, got, thread) = arrived.recv_timeout(Duration::from_secs(5)).expect("a report");
            assert_eq!((id.as_str(), &locator, got), ("src", &song, what));
            assert_ne!(thread, std::thread::current().id(), "not on the thread that asked");
        }
    }
}
