//! What an artist's page says and in what order, apart from how it is drawn.

use crate::app::plural;
use crate::library::{Artist, Library};

/// The line under the artist's name: "2 albums · 2 songs · 6 min". The time
/// is left out when nothing is known of it.
pub fn counts(albums: usize, songs: usize, secs: u32) -> String {
    let mut line = format!("{} · {}", plural(albums, "album"), plural(songs, "song"));
    if secs > 0 {
        // To the nearest minute, and never "0 min" for a few seconds of music.
        let minutes = ((secs + 30) / 60).max(1);
        let time = match (minutes / 60, minutes % 60) {
            (0, minutes) => format!("{minutes} min"),
            (hours, 0) => format!("{hours} hr"),
            (hours, minutes) => format!("{hours} hr {minutes} min"),
        };
        line = format!("{line} · {time}");
    }
    line
}

/// The line under an album's title on its artist's page.
pub fn album_line(year: Option<u32>, songs: usize) -> String {
    let songs = plural(songs, "song");
    match year {
        Some(year) => format!("{year} · {songs}"),
        None => songs,
    }
}

/// The artist's albums as the page shows them: the newest first, and those
/// with no year after the ones that have one, in the library's order.
pub fn albums_newest_first(library: &Library, artist: &Artist) -> Vec<usize> {
    let mut albums = artist.albums.clone();
    // Stable, so equal years stay as they were; no year sorts below any.
    albums.sort_by_key(|&album| std::cmp::Reverse(library.albums[album].year));
    albums
}

/// The songs of `albums`, album by album.
pub fn songs(library: &Library, albums: &[usize]) -> Vec<usize> {
    albums.iter().flat_map(|&album| library.albums[album].tracks.iter().copied()).collect()
}

/// Whether `text` needs more than `lines` lines of `width` pixels, at the
/// size the page's text has. A guess from the characters, not a measurement,
/// and one that would sooner say yes: "More" on text that just fits costs
/// nothing, while text cut short with no "More" cannot be read to its end.
pub fn runs_over(text: &str, width: f32, lines: usize) -> bool {
    // A letter of the page's text is about this wide; a wide character, as
    // of Chinese, Japanese or Korean, twice that.
    const LETTER: f32 = 7.;
    let wide = |c: char| {
        matches!(u32::from(c),
            0x1100..=0x115F | 0x2E80..=0xA4CF | 0xAC00..=0xD7A3 | 0xF900..=0xFAFF | 0xFE30..=0xFE4F | 0xFF00..=0xFF60 | 0xFFE0..=0xFFE6)
    };
    // Lines break at words, so none of them is full to its end.
    const FULL: f32 = 0.88;
    let needed: f32 = text.chars().map(|c| if wide(c) { LETTER * 2. } else { LETTER }).sum();
    needed > width * lines as f32 * FULL
}

/// The most albums and songs the page lists. Someone credited on thousands,
/// as "Various Artists" is, would otherwise make a page too heavy to scroll.
pub const MOST_ALBUMS: usize = 60;
pub const MOST_SONGS: usize = 200;

/// The line under a list that does not show everything: how much it shows,
/// and `rest`, which says where the others are. `None` when all is shown.
pub fn cut_note(shown: usize, total: usize, noun: &str, rest: &str) -> Option<String> {
    (shown < total).then(|| format!("Showing {shown} of {}. {rest}", plural(total, noun)))
}

/// Whether the banner has the artist's colours behind it. The true-black
/// theme is for black, so there it has none. This is not the visualiser's
/// own choice of a backdrop, which says nothing about pages.
pub fn banner_in_colour(theme: crate::config::ThemeChoice) -> bool {
    theme != crate::config::ThemeChoice::Black
}

/// The sizes of the banner at the top of the page.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Banner {
    pub height: f32,
    /// The round picture's width.
    pub picture: f32,
    /// The size the name is written in.
    pub name: f32,
}

/// The banner for a pane this high: lower in a short window, and then with a
/// smaller picture and name.
pub fn banner(pane_height: f32) -> Banner {
    let height = (pane_height * 0.42).clamp(220., 316.);
    if height < 280. {
        Banner { height, picture: 140., name: 44. }
    } else {
        Banner { height, picture: 188., name: 60. }
    }
}

#[cfg(test)]
mod tests {
    use super::{Banner, album_line, albums_newest_first, banner, banner_in_colour, counts, cut_note, runs_over, songs};
    use crate::config::ThemeChoice;
    use crate::library::{Library, Locator, Track};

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

    #[test]
    fn the_counts_read_as_a_sentence() {
        assert_eq!(counts(2, 2, 378), "2 albums · 2 songs · 6 min");
        assert_eq!(counts(1, 1, 200), "1 album · 1 song · 3 min");
        assert_eq!(counts(12, 140, 4350), "12 albums · 140 songs · 1 hr 13 min");
        assert_eq!(counts(1, 3, 7200), "1 album · 3 songs · 2 hr");
        assert_eq!(counts(1, 2, 20), "1 album · 2 songs · 1 min");
        assert_eq!(counts(1, 2, 0), "1 album · 2 songs");
    }

    #[test]
    fn a_list_cut_short_says_so() {
        let note = cut_note(200, 1234, "song", "Play takes them all.");
        assert_eq!(note.as_deref(), Some("Showing 200 of 1,234 songs. Play takes them all."));
        assert_eq!(cut_note(5, 5, "song", "Play takes them all."), None);
    }

    #[test]
    fn an_album_says_its_year_when_it_has_one() {
        assert_eq!(album_line(Some(2024), 1), "2024 · 1 song");
        assert_eq!(album_line(None, 12), "12 songs");
    }

    #[test]
    fn the_banner_is_lower_in_a_short_window() {
        assert_eq!(banner(1160.), Banner { height: 316., picture: 188., name: 60. });
        let low = banner(608.);
        assert!((low.height - 255.36).abs() < 0.01, "{low:?}");
        assert_eq!((low.picture, low.name), (140., 44.));
        assert_eq!(banner(300.).height, 220.);
    }

    #[test]
    fn the_newest_album_comes_first() {
        let library = Library::build(vec![
            track("a", "a1", Some(2021)),
            track("b", "b1", None),
            track("c", "c1", Some(2025)),
            track("c", "c2", Some(2025)),
            track("d", "d1", Some(2021)),
        ]);
        let albums = albums_newest_first(&library, &library.artists[0]);
        let titles: Vec<&str> = albums.iter().map(|&album| library.albums[album].title.as_str()).collect();
        assert_eq!(titles, ["c", "a", "d", "b"], "a year of none last, and equal years as the library has them");
        let listed: Vec<&str> = songs(&library, &albums).into_iter().map(|song| library.tracks[song].title.as_str()).collect();
        assert_eq!(listed, ["c1", "c2", "a1", "d1", "b1"]);
    }

    #[test]
    fn more_is_offered_only_for_long_text() {
        // 700 wide holds a hundred letters a line, or fifty wide characters,
        // if no room were lost where the lines break. Some always is, so
        // text that comes near three full lines counts as running over:
        // "More" on text that just fits costs nothing, and text that is cut
        // with no "More" cannot be read to its end.
        assert!(!runs_over(&"a".repeat(250), 700., 3));
        assert!(runs_over(&"a".repeat(280), 700., 3));
        assert!(runs_over(&"a".repeat(301), 700., 3));
        assert!(!runs_over(&"あ".repeat(125), 700., 3));
        assert!(runs_over(&"あ".repeat(140), 700., 3));
        assert!(runs_over(&format!("{}{}", "a".repeat(200), "月".repeat(51)), 700., 3));
        assert!(!runs_over("", 700., 3));
    }

    #[test]
    fn only_the_black_theme_has_no_colour_behind_the_banner() {
        assert!(!banner_in_colour(ThemeChoice::Black));
        for theme in [ThemeChoice::System, ThemeChoice::Light, ThemeChoice::Dark] {
            assert!(banner_in_colour(theme), "{theme:?}");
        }
    }
}
