//! The orders the Tracks, Albums and Artists pages can be in. Each can be
//! turned round. What an order cannot tell apart stays as the library has it:
//! by artist, album, disc and number.

use std::cmp::Reverse;
use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use crate::history::History;
use crate::library::Library;

/// The settings keep each by its name here, in small letters.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TrackSort {
    #[default]
    Title,
    Artist,
    Album,
    Added,
    Length,
    Year,
    Plays,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AlbumSort {
    #[default]
    Added,
    Title,
    Artist,
    Year,
    Songs,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ArtistSort {
    #[default]
    Name,
    Added,
    Songs,
}

/// Each with its name, as its page offers them.
pub const TRACK_SORTS: [(TrackSort, &str); 7] = [
    (TrackSort::Title, "Title"),
    (TrackSort::Artist, "Artist"),
    (TrackSort::Album, "Album"),
    (TrackSort::Added, "Recently added"),
    (TrackSort::Length, "Length"),
    (TrackSort::Year, "Year"),
    (TrackSort::Plays, "Most played"),
];
pub const ALBUM_SORTS: [(AlbumSort, &str); 5] = [
    (AlbumSort::Added, "Recently added"),
    (AlbumSort::Title, "Title"),
    (AlbumSort::Artist, "Artist"),
    (AlbumSort::Year, "Year"),
    (AlbumSort::Songs, "Most tracks"),
];
pub const ARTIST_SORTS: [(ArtistSort, &str); 3] =
    [(ArtistSort::Name, "Name"), (ArtistSort::Added, "Recently added"), (ArtistSort::Songs, "Most tracks")];

/// What a direction is called, as the order has it and turned round.
const NAMES: [&str; 2] = ["A to Z", "Z to A"];
const DATES: [&str; 2] = ["Newest first", "Oldest first"];
const COUNTS: [&str; 2] = ["Most first", "Fewest first"];

/// The places `0..count` in the order of their values, `back` for the other
/// way round. Those without a value come last either way, and those with the
/// same one stay as they are.
fn sorted<V: Ord>(count: usize, back: bool, value: impl Fn(usize) -> Option<V>) -> Vec<usize> {
    let mut places: Vec<(Option<V>, usize)> = (0..count).map(|place| (value(place), place)).collect();
    places.sort_by(|(a, _), (b, _)| match (a, b) {
        (Some(a), Some(b)) if back => b.cmp(a),
        (Some(a), Some(b)) => a.cmp(b),
        _ => b.is_some().cmp(&a.is_some()),
    });
    places.into_iter().map(|(_, place)| place).collect()
}

/// For sorting by name, which goes by the letters and not their case.
fn name(text: &str) -> Option<String> {
    Some(text.to_lowercase())
}

/// The newest first. 0 says that nobody knows when it was added.
fn newest(added: i64) -> Option<Reverse<i64>> {
    (added != 0).then_some(Reverse(added))
}

/// How often each track of the library was played, by its place there. Those
/// that never were are left out.
pub fn plays(lib: &Library, history: &History) -> HashMap<usize, u32> {
    history.played.iter().filter_map(|played| Some((*lib.by_key.get(&played.track)?, played.count))).collect()
}

impl TrackSort {
    /// The library's tracks in this order. `plays` is only needed for the one
    /// that goes by them.
    pub fn places(self, back: bool, lib: &Library, plays: &HashMap<usize, u32>) -> Vec<usize> {
        let (count, tracks) = (lib.shown_tracks, &lib.tracks);
        match self {
            Self::Title => sorted(count, back, |n| name(&tracks[n].title)),
            Self::Artist => sorted(count, back, |n| name(&tracks[n].album_artist)),
            Self::Album => sorted(count, back, |n| name(&tracks[n].album)),
            Self::Added => sorted(count, back, |n| newest(tracks[n].added)),
            Self::Length => sorted(count, back, |n| (tracks[n].secs > 0).then_some(Reverse(tracks[n].secs))),
            Self::Year => sorted(count, back, |n| tracks[n].year.map(Reverse)),
            Self::Plays => sorted(count, back, |n| Some(Reverse(plays.get(&n).copied().unwrap_or(0)))),
        }
    }

    /// Which way round it is.
    pub fn said(self, back: bool) -> &'static str {
        match self {
            Self::Title | Self::Artist | Self::Album => NAMES[back as usize],
            Self::Added | Self::Year => DATES[back as usize],
            Self::Length => ["Longest first", "Shortest first"][back as usize],
            Self::Plays => ["Most played first", "Least played first"][back as usize],
        }
    }
}

impl AlbumSort {
    /// The library's albums in this order.
    pub fn places(self, back: bool, lib: &Library) -> Vec<usize> {
        let (count, albums) = (lib.shown_albums, &lib.albums);
        match self {
            Self::Added => sorted(count, back, |n| newest(albums[n].added)),
            Self::Title => sorted(count, back, |n| name(&albums[n].title)),
            Self::Artist => sorted(count, back, |n| name(&albums[n].artist)),
            Self::Year => sorted(count, back, |n| albums[n].year.map(Reverse)),
            Self::Songs => sorted(count, back, |n| Some(Reverse(albums[n].tracks.len()))),
        }
    }

    pub fn said(self, back: bool) -> &'static str {
        match self {
            Self::Title | Self::Artist => NAMES[back as usize],
            Self::Added | Self::Year => DATES[back as usize],
            Self::Songs => COUNTS[back as usize],
        }
    }
}

impl ArtistSort {
    /// The library's artists in this order.
    pub fn places(self, back: bool, lib: &Library) -> Vec<usize> {
        let (count, artists) = (lib.artists.len(), &lib.artists);
        let albums = |n: usize| artists[n].albums.iter().map(|&album| &lib.albums[album]);
        match self {
            Self::Name => sorted(count, back, |n| name(&artists[n].name)),
            Self::Added => sorted(count, back, |n| newest(albums(n).map(|album| album.added).max().unwrap_or(0))),
            Self::Songs => sorted(count, back, |n| Some(Reverse(albums(n).map(|album| album.tracks.len()).sum::<usize>()))),
        }
    }

    pub fn said(self, back: bool) -> &'static str {
        match self {
            Self::Name => NAMES[back as usize],
            Self::Added => DATES[back as usize],
            Self::Songs => COUNTS[back as usize],
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::{ALBUM_SORTS, ARTIST_SORTS, AlbumSort, ArtistSort, TRACK_SORTS, TrackSort, plays};
    use crate::history::History;
    use crate::library::{Library, Locator, Track};

    /// A song, by its artist, album, number and title.
    fn song(artist: &str, album: &str, number: u32, title: &str) -> Track {
        serde_json::from_value(serde_json::json!({
            "source_id": "src",
            "locator": Locator::Subsonic(title.into()),
            "title": title,
            "artist": artist,
            "album": album,
            "album_artist": artist,
            "disc": 1,
            "number": number,
            "secs": 0,
            "added": 0,
            "cover": null,
            "cover_id": null,
        }))
        .unwrap()
    }

    /// In the library's own order: Early and Late by Ann, Middle by bob, and
    /// Alone by Cy. The last song of Late says nothing about itself.
    fn library() -> Library {
        let of = |track: Track, secs, added, year| Track { secs, added, year, ..track };
        let mut aside = song("Aside", "Aside", 1, "aside");
        aside.added = 99;
        Library::build_with(
            vec![
                of(song("bob", "Middle", 1, "echo"), 200, 20, Some(2001)),
                of(song("Ann", "Late", 2, "Alpha"), 0, 0, None),
                of(song("Ann", "Early", 2, "delta"), 100, 30, Some(1999)),
                of(song("Ann", "Early", 1, "Bravo"), 200, 30, Some(1999)),
                of(song("Ann", "Late", 1, "charlie"), 300, 10, Some(2001)),
                of(song("Cy", "Alone", 1, "bravo"), 100, 20, None),
            ],
            vec![aside],
        )
    }

    fn tracks(sort: TrackSort, back: bool) -> Vec<String> {
        let lib = library();
        let mut history = History::default();
        for title in ["delta", "echo", "delta", "Bravo", "no longer there"] {
            history.record(&song("", "", 1, title).key(), 1);
        }
        let places = sort.places(back, &lib, &plays(&lib, &history));
        places.into_iter().map(|n| lib.tracks[n].title.clone()).collect()
    }

    fn albums(sort: AlbumSort, back: bool) -> Vec<String> {
        let lib = library();
        sort.places(back, &lib).into_iter().map(|n| lib.albums[n].title.clone()).collect()
    }

    fn artists(sort: ArtistSort, back: bool) -> Vec<String> {
        let lib = library();
        sort.places(back, &lib).into_iter().map(|n| lib.artists[n].name.clone()).collect()
    }

    #[test]
    fn the_orders_there_were_are_as_they_were() {
        let (lib, none) = (library(), HashMap::new());
        let mut by_title: Vec<usize> = (0..lib.shown_tracks).collect();
        by_title.sort_by_cached_key(|&n| lib.tracks[n].title.to_lowercase());
        assert_eq!(TrackSort::default().places(false, &lib, &none), by_title);
        assert_eq!(TrackSort::Added.places(false, &lib, &none), lib.recent_tracks);
        assert!(TrackSort::Artist.places(false, &lib, &none).into_iter().eq(0..lib.shown_tracks));

        assert_eq!(AlbumSort::default().places(false, &lib), lib.recent_albums);
        let mut by_title: Vec<usize> = (0..lib.shown_albums).collect();
        by_title.sort_by_cached_key(|&n| lib.albums[n].title.to_lowercase());
        assert_eq!(AlbumSort::Title.places(false, &lib), by_title);
        assert!(AlbumSort::Artist.places(false, &lib).into_iter().eq(0..lib.shown_albums));

        assert!(ArtistSort::default().places(false, &lib).into_iter().eq(0..lib.artists.len()));
    }

    /// Ties stay by artist, album and number either way, and what is not
    /// known is last either way.
    #[test]
    fn tracks_go_by_each_order_and_back() {
        for (sort, forward, back) in [
            (TrackSort::Title, "Alpha Bravo bravo charlie delta echo", "echo delta charlie Bravo bravo Alpha"),
            (TrackSort::Artist, "Bravo delta charlie Alpha echo bravo", "bravo echo Bravo delta charlie Alpha"),
            (TrackSort::Album, "bravo Bravo delta charlie Alpha echo", "echo charlie Alpha Bravo delta bravo"),
            (TrackSort::Added, "Bravo delta echo bravo charlie Alpha", "charlie echo bravo Bravo delta Alpha"),
            (TrackSort::Length, "charlie Bravo echo delta bravo Alpha", "delta bravo Bravo echo charlie Alpha"),
            (TrackSort::Year, "charlie echo Bravo delta Alpha bravo", "Bravo delta charlie echo Alpha bravo"),
            (TrackSort::Plays, "delta Bravo echo charlie Alpha bravo", "charlie Alpha bravo Bravo echo delta"),
        ] {
            assert_eq!(tracks(sort, false).join(" "), forward, "{sort:?}");
            assert_eq!(tracks(sort, true).join(" "), back, "{sort:?} back");
        }
    }

    #[test]
    fn albums_go_by_each_order_and_back() {
        for (sort, forward, back) in [
            (AlbumSort::Added, "Early Middle Alone Late", "Late Middle Alone Early"),
            (AlbumSort::Title, "Alone Early Late Middle", "Middle Late Early Alone"),
            (AlbumSort::Artist, "Early Late Middle Alone", "Alone Middle Early Late"),
            (AlbumSort::Year, "Late Middle Early Alone", "Early Late Middle Alone"),
            (AlbumSort::Songs, "Early Late Middle Alone", "Middle Alone Early Late"),
        ] {
            assert_eq!(albums(sort, false).join(" "), forward, "{sort:?}");
            assert_eq!(albums(sort, true).join(" "), back, "{sort:?} back");
        }
    }

    #[test]
    fn artists_go_by_each_order_and_back() {
        for (sort, forward, back) in [
            (ArtistSort::Name, "Ann bob Cy", "Cy bob Ann"),
            (ArtistSort::Added, "Ann bob Cy", "bob Cy Ann"),
            (ArtistSort::Songs, "Ann bob Cy", "bob Cy Ann"),
        ] {
            assert_eq!(artists(sort, false).join(" "), forward, "{sort:?}");
            assert_eq!(artists(sort, true).join(" "), back, "{sort:?} back");
        }
    }

    /// Each is offered once, by the word the settings keep it under.
    #[test]
    fn every_order_is_offered_and_has_a_word_of_its_own() {
        fn words<T: serde::Serialize>(sorts: &[(T, &str)]) -> String {
            let word = |(sort, _): &(T, &str)| serde_json::to_value(sort).unwrap().as_str().unwrap().to_string();
            sorts.iter().map(word).collect::<Vec<_>>().join(" ")
        }
        assert_eq!(words(&TRACK_SORTS), "title artist album added length year plays");
        assert_eq!(words(&ALBUM_SORTS), "added title artist year songs");
        assert_eq!(words(&ARTIST_SORTS), "name added songs");
    }
}
