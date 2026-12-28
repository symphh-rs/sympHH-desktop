//! Home's sections: which there are, the order the user has them in, and
//! what each of them shows. Plain functions over the library, the record of
//! what was played and the user's own lists, apart from how they are drawn.

use serde::{Deserialize, Serialize};

use crate::history::History;
use crate::library::{Library, TrackKey};

/// A part of the Home page.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Section {
    Featured,
    JumpBackIn,
    RecentlyAdded,
    RecentlyPlayed,
    MostPlayed,
    RecentlyReleased,
    Explore,
    Artists,
    Playlists,
    LikedLately,
    NewTracks,
}

impl Section {
    /// Every section, in the order they come in until the user says otherwise.
    pub const ALL: [Section; 11] = [
        Section::Featured,
        Section::JumpBackIn,
        Section::RecentlyAdded,
        Section::RecentlyPlayed,
        Section::MostPlayed,
        Section::RecentlyReleased,
        Section::Explore,
        Section::Artists,
        Section::Playlists,
        Section::LikedLately,
        Section::NewTracks,
    ];

    /// What it is called on the page.
    pub fn name(self) -> &'static str {
        match self {
            Section::Featured => "Featured banner",
            Section::JumpBackIn => "Jump back in",
            Section::RecentlyAdded => "Recently added",
            Section::RecentlyPlayed => "Recently played",
            Section::MostPlayed => "Most played",
            Section::RecentlyReleased => "Recently released",
            Section::Explore => "Explore your library",
            Section::Artists => "Artists",
            Section::Playlists => "Playlists",
            Section::LikedLately => "Liked lately",
            Section::NewTracks => "New tracks",
        }
    }

    /// One line on what it shows, for the list the user arranges them in.
    pub fn what(self) -> &'static str {
        match self {
            Section::Featured => "One album at a time on its own colours, with Play and Add to queue.",
            Section::JumpBackIn => "Tiles of the albums you played last.",
            Section::RecentlyAdded => "Albums, newest in your library first.",
            Section::RecentlyPlayed => "Albums in the order you last listened to them.",
            Section::MostPlayed => "Your five most played songs, with how often.",
            Section::RecentlyReleased => "Albums by the year they came out, newest first.",
            Section::Explore => "A random handful of albums.",
            Section::Artists => "A row of artists, picked at random.",
            Section::Playlists => "Liked songs, your playlists and your server's.",
            Section::LikedLately => "The last few songs you liked.",
            Section::NewTracks => "Songs, newest in your library first.",
        }
    }

    /// What it is called in the settings file. Text, so that a section
    /// this version does not know can be passed over.
    fn key(self) -> &'static str {
        match self {
            Section::Featured => "featured",
            Section::JumpBackIn => "jump_back_in",
            Section::RecentlyAdded => "recently_added",
            Section::RecentlyPlayed => "recently_played",
            Section::MostPlayed => "most_played",
            Section::RecentlyReleased => "recently_released",
            Section::Explore => "explore",
            Section::Artists => "artists",
            Section::Playlists => "playlists",
            Section::LikedLately => "liked_lately",
            Section::NewTracks => "new_tracks",
        }
    }

    /// The banner stays at the top: it can be switched off, not moved.
    pub fn moves(self) -> bool {
        self != Section::Featured
    }
}

/// A section as the settings file has it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Saved {
    pub section: String,
    pub on: bool,
}

/// The saved sections as the settings file has them, for serde. Whatever in
/// it is not a section with a name is passed over, and a section that does
/// not say is shown: a list edited by hand, or written by a later version,
/// must never cost the user their other settings.
pub fn lenient<'de, D: serde::Deserializer<'de>>(from: D) -> Result<Vec<Saved>, D::Error> {
    let serde_json::Value::Array(items) = serde_json::Value::deserialize(from)? else { return Ok(Vec::new()) };
    let named = items.iter().filter_map(|item| {
        let section = item.get("section")?.as_str()?.to_string();
        Some(Saved { section, on: item.get("on").and_then(serde_json::Value::as_bool).unwrap_or(true) })
    });
    Ok(named.collect())
}

/// Every section once, in the user's order, each with whether it is shown.
/// What was saved comes first, as far as it is known; sections it does not
/// name follow in their usual order, switched on.
pub fn arranged(saved: &[Saved]) -> Vec<(Section, bool)> {
    let known = saved.iter().filter_map(|item| {
        let section = Section::ALL.into_iter().find(|section| section.key() == item.section)?;
        Some((section, item.on))
    });
    let mut sections: Vec<(Section, bool)> = Vec::with_capacity(Section::ALL.len());
    for (section, on) in known.chain(Section::ALL.into_iter().map(|section| (section, true))) {
        // The first mention of a section counts.
        if !sections.iter().any(|(found, _)| *found == section) {
            sections.push((section, on));
        }
    }
    // The banner first, whatever was saved; the others keep their order.
    sections.sort_by_key(|(section, _)| section.moves());
    sections
}

/// `sections` as they are to be saved.
pub fn saved(sections: &[(Section, bool)]) -> Vec<Saved> {
    sections.iter().map(|(section, on)| Saved { section: section.key().to_string(), on: *on }).collect()
}

/// `sections` with `section` one place further up or down, if it can move
/// and there is a place for it to go.
pub fn moved(sections: &[(Section, bool)], section: Section, up: bool) -> Vec<(Section, bool)> {
    let mut sections = sections.to_vec();
    let Some(at) = sections.iter().position(|(found, _)| *found == section).filter(|_| section.moves()) else {
        return sections;
    };
    let to = if up { at.checked_sub(1) } else { Some(at + 1).filter(|to| *to < sections.len()) };
    // Not past the banner either.
    if let Some(to) = to.filter(|to| sections[*to].0.moves()) {
        sections.swap(at, to);
    }
    sections
}

/// `sections` with `section` shown or not.
pub fn switched(sections: &[(Section, bool)], section: Section, on: bool) -> Vec<(Section, bool)> {
    sections.iter().map(|(found, was)| (*found, if *found == section { on } else { *was })).collect()
}

/// The widest Home's column of sections gets. Stretched further, the hero
/// and the tiles under it are mostly empty; past this the column stays as it
/// is, in the middle of the page.
pub const WIDEST: f32 = 1320.;

/// How wide Home's column is in a window `viewport` wide: what the rail (88),
/// the pane's margin (12) and the page's own padding (64) leave, up to
/// `WIDEST`.
pub fn room(viewport: f32) -> f32 {
    (viewport - 88. - 12. - 64.).clamp(0., WIDEST)
}

/// The gap between two tiles of Jump back in.
pub const TILE_GAP: f32 = 8.;

/// Jump back in's tiles in `room`: how many to a row, and how wide each, so
/// that a row ends where the page does. A tile is at least 240 wide, and
/// another fits before one gets much wider.
pub fn tiles_in_a_row(room: f32) -> (usize, f32) {
    const NARROWEST: f32 = 240.;
    let in_a_row = (((room + TILE_GAP) / (NARROWEST + TILE_GAP)).floor() as usize).max(1);
    (in_a_row, ((room + TILE_GAP) / in_a_row as f32 - TILE_GAP).max(0.))
}

/// How many of the `have` tiles there are to show, `in_a_row` to a row: two
/// whole rows, or one, or the few there are. Never one alone under a row.
pub fn whole_rows(have: usize, in_a_row: usize) -> usize {
    let in_a_row = in_a_row.max(1);
    if have < in_a_row { have } else { (have / in_a_row).min(2) * in_a_row }
}

/// The albums played last, the latest first: an album counts as played
/// when any of its songs was. At most `most` of them.
pub fn recent_albums(library: &Library, history: &History, most: usize) -> Vec<usize> {
    let mut latest: std::collections::HashMap<usize, i64> = std::collections::HashMap::new();
    for (track, played) in shown(library, history) {
        let last = latest.entry(library.album_of[track]).or_insert(played.last);
        *last = (*last).max(played.last);
    }
    let mut albums: Vec<(i64, usize)> = latest.into_iter().map(|(album, last)| (last, album)).collect();
    albums.sort_unstable_by(|a, b| b.cmp(a));
    albums.into_iter().take(most).map(|(_, album)| album).collect()
}

/// The songs of the record that the library shows, each with its entry.
/// What was played and has since gone, or is from a source that is switched
/// off, is passed over. Songs are found by key, so a library read anew
/// finds them wherever they are now.
fn shown<'a>(library: &'a Library, history: &'a History) -> impl Iterator<Item = (usize, &'a crate::history::Played)> {
    history.played.iter().filter_map(|played| {
        let track = *library.by_key.get(&played.track)?;
        (track < library.shown_tracks).then_some((track, played))
    })
}

/// The songs played most, with how often, the most played first. At most
/// `most` of them.
pub fn most_played(library: &Library, history: &History, most: usize) -> Vec<(usize, u32)> {
    // Of two played as often, the one played later comes first.
    let mut songs: Vec<(u32, i64, usize)> =
        shown(library, history).map(|(track, played)| (played.count, played.last, track)).collect();
    songs.sort_unstable_by(|a, b| b.cmp(a));
    songs.into_iter().take(most).map(|(count, _, track)| (track, count)).collect()
}

/// The albums that say when they came out, the newest first. At most `most`.
pub fn released(library: &Library, most: usize) -> Vec<usize> {
    let mut albums: Vec<usize> = (0..library.shown_albums).filter(|&album| library.albums[album].year.is_some()).collect();
    // Stable: albums of one year stay in the library's order.
    albums.sort_by_key(|&album| std::cmp::Reverse(library.albums[album].year));
    albums.truncate(most);
    albums
}

/// The songs liked last, the latest first. `liked` has the newest like last.
pub fn liked_lately(library: &Library, liked: &[TrackKey], most: usize) -> Vec<usize> {
    let found = liked.iter().rev().filter_map(|key| library.by_key.get(key).copied());
    found.filter(|&track| track < library.shown_tracks).take(most).collect()
}

/// What to play when a row of "Liked lately" is clicked: every liked song,
/// the latest first, and the place of `track` among them. That is not the
/// row's own number: the liked songs include those the row leaves out.
pub fn liked_from(library: &Library, liked: &[TrackKey], track: usize) -> (Vec<usize>, usize) {
    let queue: Vec<usize> = liked.iter().rev().filter_map(|key| library.by_key.get(key).copied()).collect();
    match queue.iter().position(|found| *found == track) {
        Some(at) => (queue, at),
        None => (vec![track], 0),
    }
}

/// Where each of `picked` is among `now`, in the order they were picked.
/// `None` if any of them is gone, or nothing was picked: then others are
/// to be picked.
pub fn found_again<K: Eq + std::hash::Hash>(picked: &[K], now: impl Iterator<Item = K>) -> Option<Vec<usize>> {
    if picked.is_empty() {
        return None;
    }
    let places: std::collections::HashMap<K, usize> = now.enumerate().map(|(at, key)| (key, at)).collect();
    picked.iter().map(|key| places.get(key).copied()).collect()
}

/// `most` different numbers below `count`, or all of them when there are
/// fewer, in a random order. `random` gives a number below the one it gets.
pub fn picks(count: usize, most: usize, mut random: impl FnMut(usize) -> usize) -> Vec<usize> {
    let mut all: Vec<usize> = (0..count).collect();
    let wanted = most.min(count);
    // Each place in turn gets one of those not placed yet.
    for place in 0..wanted {
        all.swap(place, place + random(count - place));
    }
    all.truncate(wanted);
    all
}

#[cfg(test)]
mod tests {
    #[test]
    fn home_stops_growing_at_its_widest() {
        // The smallest window leaves 796 beside the rail and inside the page's padding.
        assert_eq!(room(960.), 796.);
        assert_eq!(room(1484.), WIDEST);
        assert_eq!(room(2560.), WIDEST);
        assert_eq!(room(100.), 0.);
    }

    #[test]
    fn a_row_of_jump_back_in_ends_where_the_page_does() {
        let (in_a_row, wide) = tiles_in_a_row(796.);
        assert_eq!(in_a_row, 3);
        assert!((3. * wide + 2. * TILE_GAP - 796.).abs() < 0.01, "{wide}");
        assert_eq!(tiles_in_a_row(WIDEST).0, 5);
        // Whatever the window, the tiles fill the row and none is stretched:
        // another fits before one gets much wider than it need be.
        for room in 796..=WIDEST as usize {
            let (in_a_row, wide) = tiles_in_a_row(room as f32);
            assert!((240.0..323.).contains(&wide), "{room}: {wide}");
            assert!((in_a_row as f32 * (wide + TILE_GAP) - TILE_GAP - room as f32).abs() < 0.01, "{room}");
        }
        // No room at all is still one tile, not a division by nothing.
        assert_eq!(tiles_in_a_row(0.).0, 1);
    }

    #[test]
    fn jump_back_in_never_leaves_a_tile_alone_under_a_row() {
        // Two whole rows when there are albums enough, else one, else the few there are.
        assert_eq!(whole_rows(12, 5), 10);
        assert_eq!(whole_rows(10, 5), 10);
        assert_eq!(whole_rows(6, 5), 5);
        assert_eq!(whole_rows(7, 4), 4);
        assert_eq!(whole_rows(6, 3), 6);
        assert_eq!(whole_rows(2, 3), 2);
        assert_eq!(whole_rows(0, 3), 0);
        for have in 0..=20 {
            for in_a_row in 1..=6 {
                let shown = whole_rows(have, in_a_row);
                assert!(shown <= have && shown <= 2 * in_a_row);
                assert!(shown % in_a_row == 0 || shown == have, "{have} tiles, {in_a_row} to a row: {shown}");
            }
        }
    }

    use super::{
        Saved, Section, TILE_GAP, WIDEST, arranged, found_again, liked_from, liked_lately, most_played, moved, picks,
        recent_albums, released, room, saved, switched, tiles_in_a_row, whole_rows,
    };
    use crate::history::History;
    use crate::library::{Library, Locator, Track, TrackKey};

    fn track(album: &str, title: &str, year: Option<u32>) -> Track {
        Track {
            source_id: "s".into(),
            locator: Locator::Subsonic(title.into()),
            title: title.into(),
            artist: "X".into(),
            album: album.into(),
            album_artist: "X".into(),
            disc: 1,
            number: 1,
            secs: 60,
            added: 0,
            cover: None,
            cover_id: None,
            bitrate: None,
            format: None,
            bit_depth: None,
            sample_rate: None,
            gain_track: None,
            gain_album: None,
            year,
        }
    }

    fn key(title: &str) -> TrackKey {
        TrackKey { source_id: "s".into(), locator: Locator::Subsonic(title.into()) }
    }

    fn library() -> Library {
        Library::build(vec![
            track("a", "a1", Some(2021)),
            track("a", "a2", Some(2021)),
            track("b", "b1", None),
            track("c", "c1", Some(2025)),
            track("d", "d1", Some(2023)),
        ])
    }

    fn titles(library: &Library, albums: &[usize]) -> Vec<String> {
        albums.iter().map(|&album| library.albums[album].title.clone()).collect()
    }

    fn songs(library: &Library, tracks: &[usize]) -> Vec<String> {
        tracks.iter().map(|&track| library.tracks[track].title.clone()).collect()
    }

    #[test]
    fn albums_come_in_the_order_they_were_played() {
        let library = library();
        let mut history = History::default();
        for (title, when) in [("a1", 10), ("c1", 20), ("b1", 30), ("a2", 40)] {
            history.record(&key(title), when);
        }
        // "a" was played first and last: it counts by its latest song.
        assert_eq!(titles(&library, &recent_albums(&library, &history, 12)), ["a", "b", "c"]);
        assert_eq!(titles(&library, &recent_albums(&library, &history, 2)), ["a", "b"]);
        assert!(recent_albums(&library, &History::default(), 12).is_empty());
    }

    #[test]
    fn the_most_played_come_first() {
        let library = library();
        let mut history = History::default();
        for (title, when) in [("a1", 1), ("c1", 2), ("c1", 3), ("d1", 4), ("d1", 5), ("b1", 6), ("c1", 7)] {
            history.record(&key(title), when);
        }
        let most = most_played(&library, &history, 3);
        // Three, two, and of the two played once the one played later.
        assert_eq!(songs(&library, &most.iter().map(|(track, _)| *track).collect::<Vec<_>>()), ["c1", "d1", "b1"]);
        assert_eq!(most.iter().map(|(_, count)| *count).collect::<Vec<_>>(), [3, 2, 1]);
    }

    #[test]
    fn the_record_finds_a_song_again_after_the_library_is_read_anew() {
        let mut history = History::default();
        history.record(&key("d1"), 5);
        history.record(&key("gone"), 9);
        // Read anew with more in it: every position has changed, and one
        // song of the record is not in it at all.
        let mut tracks: Vec<Track> = ["a0", "a1", "a2"].iter().map(|title| track("a", title, None)).collect();
        tracks.push(track("0", "first", None));
        tracks.push(track("d", "d1", None));
        let library = Library::build(tracks);
        assert_eq!(titles(&library, &recent_albums(&library, &history, 12)), ["d"]);
        assert_eq!(songs(&library, &[most_played(&library, &history, 5)[0].0]), ["d1"]);
        assert_eq!(most_played(&library, &history, 5).len(), 1, "what is gone is left out");
    }

    #[test]
    fn the_newest_release_comes_first() {
        let library = library();
        assert_eq!(titles(&library, &released(&library, 12)), ["c", "d", "a"], "one with no year is not in it");
        assert_eq!(titles(&library, &released(&library, 1)), ["c"]);
    }

    #[test]
    fn the_last_liked_comes_first() {
        let library = library();
        let liked = [key("a1"), key("gone"), key("c1"), key("b1")];
        assert_eq!(songs(&library, &liked_lately(&library, &liked, 2)), ["b1", "c1"]);
        assert_eq!(songs(&library, &liked_lately(&library, &liked, 9)), ["b1", "c1", "a1"]);
    }

    #[test]
    fn a_liked_song_plays_from_its_own_place_among_the_liked() {
        // "x" is liked but set aside (a server playlist brought it in from a
        // library that is not shown): the Liked page has it, Home's row not.
        let library = Library::build_with(vec![track("a", "a1", None), track("c", "c1", None)], vec![track("z", "x", None)]);
        let liked = [key("a1"), key("x"), key("c1")];
        let lately = liked_lately(&library, &liked, 4);
        assert_eq!(songs(&library, &lately), ["c1", "a1"]);
        // Clicking the second row plays "a1", which is third among the liked.
        let (queue, at) = liked_from(&library, &liked, lately[1]);
        assert_eq!(songs(&library, &queue), ["c1", "x", "a1"]);
        assert_eq!(songs(&library, &[queue[at]]), ["a1"]);
        // One that is not among them plays alone.
        assert_eq!(liked_from(&library, &[], lately[0]), (vec![lately[0]], 0));
        // What was played from a library that is not shown is not on Home.
        let mut history = History::default();
        history.record(&key("x"), 5);
        assert!(recent_albums(&library, &history, 12).is_empty() && most_played(&library, &history, 5).is_empty());
    }

    #[test]
    fn what_was_picked_is_found_again_after_the_library_is_read_anew() {
        let now = ["a", "b", "c", "d"];
        assert_eq!(found_again(&["d", "b"], now.iter().copied()), Some(vec![3, 1]));
        assert_eq!(found_again(&["d", "gone"], now.iter().copied()), None, "one is gone: others are to be picked");
        assert_eq!(found_again(&[] as &[&str], now.iter().copied()), None, "nothing was picked yet");
    }

    #[test]
    fn the_saved_order_is_made_whole() {
        // Nothing saved: every section, in its usual place, on.
        let all: Vec<(Section, bool)> = Section::ALL.iter().map(|section| (*section, true)).collect();
        assert_eq!(arranged(&[]), all);
        // Saved with one unknown, one twice and most missing.
        let item = |section: &str, on: bool| Saved { section: section.into(), on };
        let odd = [item("new_tracks", true), item("from_the_future", true), item("explore", false), item("new_tracks", false)];
        let whole = arranged(&odd);
        assert_eq!(whole.len(), Section::ALL.len());
        assert_eq!(whole[0], (Section::Featured, true), "the banner is first whatever was saved");
        assert_eq!(&whole[1..3], [(Section::NewTracks, true), (Section::Explore, false)]);
        assert_eq!(whole[3], (Section::JumpBackIn, true), "the rest follow as usual");
        for section in Section::ALL {
            assert_eq!(whole.iter().filter(|(found, _)| *found == section).count(), 1, "{section:?}");
        }
        // What is saved is read back the same.
        assert_eq!(arranged(&saved(&whole)), whole);
    }

    #[test]
    fn a_section_moves_one_place_and_the_banner_not_at_all() {
        let all = arranged(&[]);
        let order = |sections: &[(Section, bool)]| sections.iter().map(|(section, _)| *section).collect::<Vec<_>>();
        let down = moved(&all, Section::JumpBackIn, false);
        assert_eq!(&order(&down)[..3], [Section::Featured, Section::RecentlyAdded, Section::JumpBackIn]);
        assert_eq!(moved(&down, Section::JumpBackIn, true), all);
        // Nowhere to go: the first under the banner up, the last down, the banner at all.
        assert_eq!(moved(&all, Section::JumpBackIn, true), all);
        assert_eq!(moved(&all, Section::NewTracks, false), all);
        assert_eq!(moved(&all, Section::Featured, false), all);
        // Switching one off leaves the others, and its place.
        let off = switched(&all, Section::Explore, false);
        assert_eq!(order(&off), order(&all));
        assert_eq!(off.iter().filter(|(_, on)| !on).map(|(section, _)| *section).collect::<Vec<_>>(), [Section::Explore]);
    }

    #[test]
    fn a_random_row_has_each_once() {
        let mut state = 7u64;
        let mut random = |below: usize| {
            state = state.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (state >> 33) as usize % below.max(1)
        };
        let twelve = picks(100, 12, &mut random);
        assert_eq!(twelve.len(), 12);
        assert!(twelve.iter().all(|pick| *pick < 100));
        let mut sorted = twelve.clone();
        sorted.sort_unstable();
        sorted.dedup();
        assert_eq!(sorted.len(), 12, "none twice");
        // Fewer than asked for: all of them. None: none.
        let mut few = picks(3, 12, &mut random);
        few.sort_unstable();
        assert_eq!(few, [0, 1, 2]);
        assert_eq!(picks(1, 12, &mut random), [0]);
        assert!(picks(0, 12, &mut random).is_empty());
    }
}
