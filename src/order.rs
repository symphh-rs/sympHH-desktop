//! What plays after what. Plain rules over places in the queue, with nothing
//! in them of the sound or the window, so that they can be tested as they are.

use crate::config::Repeat;
use crate::library::Track;

/// Where things are in the queue. They move along when songs are put in or
/// taken out.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Places {
    /// The playing song.
    pub position: usize,
    /// The one that is to follow it on its own, once that is decided.
    pub next_up: Option<usize>,
    /// How many songs right behind the playing one were asked for with Play
    /// next. They come first, whatever chance would pick.
    pub asked: usize,
}

/// Where Previous goes, `elapsed` seconds into the song at `position`. As in
/// most players the song starts over first, if it `restarts`, and a second
/// press goes back.
pub fn before(len: usize, position: usize, elapsed: u32, restarts: bool) -> usize {
    match position {
        _ if restarts && elapsed > 3 => position,
        0 => len.saturating_sub(1),
        _ => position - 1,
    }
}

/// Whether `next` comes right after `song` on the album both are on.
pub fn follows_on(song: &Track, next: &Track) -> bool {
    let of = |track: &Track| (track.source_id.clone(), track.album.clone(), track.album_artist.clone());
    let number = match song.disc == next.disc {
        true => next.number == song.number + 1,
        false => next.disc == song.disc + 1 && next.number <= 1,
    };
    number && !song.album.is_empty() && of(song) == of(next)
}

/// Whether the song at `n` plays as part of its album: the one in front of it or
/// behind it in the queue is its neighbour there too, and is not picked by chance.
pub fn in_order(queue: &[Track], n: usize, shuffle: bool) -> bool {
    let follow = |first: usize| matches!(queue.get(first..first + 2), Some([song, next]) if follows_on(song, next));
    !shuffle && (follow(n) || n.checked_sub(1).is_some_and(follow))
}

/// The song to play next because it was asked for, if there is one.
fn asked_first(position: usize, asked: usize, len: usize) -> Option<usize> {
    (asked > 0 && position + 1 < len).then_some(position + 1)
}

impl Places {
    /// Where a queue of `len` songs goes from the playing one. `auto` is for a
    /// song ending on its own; a skip by hand ignores repeat-one, and goes
    /// round at the end. `random` gives a number below the one it gets.
    pub fn follower(
        &self,
        len: usize,
        shuffle: bool,
        repeat: Repeat,
        auto: bool,
        random: impl FnOnce(usize) -> usize,
    ) -> Option<usize> {
        if len == 0 {
            return None;
        }
        if auto && repeat == Repeat::One {
            return Some(self.position);
        }
        if let Some(asked) = asked_first(self.position, self.asked, len) {
            return Some(asked);
        }
        if shuffle && len > 1 {
            let pick = random(len - 1);
            return Some(if pick >= self.position { pick + 1 } else { pick });
        }
        if self.position + 1 < len {
            return Some(self.position + 1);
        }
        (repeat == Repeat::All || !auto).then_some(0)
    }

    /// Whether the song that is next up is still right. Under shuffle that is
    /// any that chance could have picked.
    pub fn next_stays(&self, len: usize, shuffle: bool, repeat: Repeat) -> bool {
        self.next_up.is_some_and(|next| {
            let the_same = |_| next - usize::from(next > self.position);
            self.follower(len, shuffle, repeat, true, the_same) == Some(next)
        })
    }

    /// The song at `next` has its turn.
    pub fn go_on_to(&mut self, next: usize) {
        if next != self.position {
            self.asked = if next == self.position + 1 { self.asked.saturating_sub(1) } else { 0 };
            self.position = next;
        }
    }

    /// The song at `position` is put on by hand. What was asked for was to
    /// follow the one before.
    pub fn jump_to(&mut self, position: usize) {
        if position != self.position {
            self.asked = 0;
            self.position = position;
        }
    }

    /// Put songs right behind the playing one, in front of those asked for before.
    pub fn play_next<T>(&mut self, queue: &mut Vec<T>, songs: Vec<T>) {
        let at = self.position + 1;
        self.next_up = self.next_up.map(|next| if next >= at { next + songs.len() } else { next });
        self.asked += songs.len();
        queue.splice(at..at, songs);
    }

    /// The same for a song that is in the queue already.
    pub fn move_up<T>(&mut self, queue: &mut Vec<T>, from: usize) {
        if from == self.position {
            return;
        }
        let was_next = self.next_up == Some(from);
        let song = self.take_out(queue, from);
        self.play_next(queue, vec![song]);
        if was_next {
            self.next_up = Some(self.position + 1);
        }
    }

    /// Take a song out that is not the playing one.
    pub fn take_out<T>(&mut self, queue: &mut Vec<T>, from: usize) -> T {
        if from > self.position && from <= self.position + self.asked {
            self.asked -= 1;
        }
        self.next_up = self.next_up.filter(|next| *next != from).map(|next| next - usize::from(next > from));
        self.position -= usize::from(self.position > from);
        queue.remove(from)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{Levelling, Playback};
    use crate::library::Locator;

    const HERE: Places = Places { position: 0, next_up: None, asked: 0 };

    fn never(_: usize) -> usize {
        panic!("nothing random was wanted")
    }

    /// A song of an album, by its disc and number there.
    fn on(disc: u32, number: u32, album: &str) -> Track {
        serde_json::from_value(serde_json::json!({
            "source_id": "src",
            "locator": Locator::Subsonic(format!("{album} {number}")),
            "title": "a",
            "artist": "a",
            "album": album,
            "album_artist": "a",
            "disc": disc,
            "number": number,
            "secs": 0,
            "added": 0,
            "cover": null,
            "cover_id": null,
            "gain_track": -9.,
            "gain_album": -4.,
        }))
        .unwrap()
    }

    /// A queue of letters with the playing one, and the next one if it is
    /// lined up, picked out by name.
    fn queue(songs: &str, playing: char, next: Option<char>) -> (Places, Vec<char>) {
        let songs: Vec<char> = songs.chars().collect();
        let at = |song| songs.iter().position(|s| *s == song).expect("it is in the queue");
        (Places { position: at(playing), next_up: next.map(at), asked: 0 }, songs)
    }

    /// The queue again, the playing song, the next one, and how many were asked for.
    fn told(places: &Places, queue: &[char]) -> (String, char, Option<char>, usize) {
        (queue.iter().collect(), queue[places.position], places.next_up.map(|next| queue[next]), places.asked)
    }

    #[test]
    fn only_the_next_song_of_the_same_album_follows_on() {
        let first = on(1, 3, "Live");
        assert!(follows_on(&first, &on(1, 4, "Live")));
        assert!(follows_on(&first, &on(2, 1, "Live")), "from one disc to the next");
        for other in [on(1, 5, "Live"), on(1, 2, "Live"), on(2, 2, "Live"), on(1, 4, "Studio")] {
            assert!(!follows_on(&first, &other));
        }
        assert!(!follows_on(&on(0, 0, ""), &on(0, 1, "")), "songs with no album are on none together");
        assert!(!follows_on(&first, &Track { source_id: "other".into(), ..on(1, 4, "Live") }));
    }

    #[test]
    fn a_song_is_in_order_beside_its_neighbour_on_the_album() {
        let in_order = |queue: &[Track], shuffle| (0..queue.len()).map(|n| in_order(queue, n, shuffle)).collect::<Vec<_>>();
        let album = [1, 2, 3].map(|number| on(1, number, "Live"));
        assert_eq!(in_order(&album, false), [true; 3]);
        assert_eq!(in_order(&album, true), [false; 3], "chance picks what follows");
        // The last song of an album still belongs to the one before it, and a
        // song on its own to none, also where others of its album are near.
        let mixed = [on(1, 7, "Studio"), on(1, 2, "Live"), on(1, 3, "Live"), on(1, 9, "Studio"), on(1, 1, "Live"), on(1, 3, "Live")];
        assert_eq!(in_order(&mixed, false), [false, true, true, false, false, false]);
        assert_eq!(in_order(&album[..1], false), [false]);
        assert!(!super::in_order(&[], 0, false) && !super::in_order(&album, 9, false), "no such song");
    }

    #[test]
    fn a_song_out_of_order_is_levelled_by_itself_only_where_that_is_chosen() {
        let queue = [on(1, 1, "Live"), on(1, 2, "Live"), on(1, 1, "Studio")];
        let gains = |album_in_order_only, shuffle| {
            let playback = Playback { levelling: Levelling::Album, album_in_order_only, ..Playback::default() };
            [0, 1, 2].map(|n| playback.levelling_in(&queue[n], in_order(&queue, n, shuffle)).db)
        };
        assert_eq!(gains(false, false), [-4.; 3], "as it comes");
        assert_eq!(gains(false, true), [-4.; 3]);
        assert_eq!(gains(true, false), [-4., -4., -9.]);
        assert_eq!(gains(true, true), [-9.; 3]);
    }

    #[test]
    fn previous_starts_the_song_again_or_goes_back() {
        assert_eq!(before(3, 2, 10, true), 2);
        assert_eq!(before(3, 2, 3, true), 1);
        assert_eq!(before(3, 0, 2, true), 2, "from the first song to the last");
        assert_eq!(before(3, 2, 10, false), 1);
        assert_eq!(before(3, 0, 10, false), 2);
        assert_eq!(before(1, 0, 10, false), 0);
    }

    #[test]
    fn a_queue_ends_or_goes_round() {
        let at = |position| Places { position, ..HERE };
        assert_eq!(at(0).follower(3, false, Repeat::Off, true, never), Some(1));
        assert_eq!(at(2).follower(3, false, Repeat::Off, true, never), None);
        assert_eq!(at(2).follower(3, false, Repeat::All, true, never), Some(0));
        assert_eq!(at(2).follower(3, false, Repeat::Off, false, never), Some(0), "Next goes round by hand");
        assert_eq!(at(0).follower(0, false, Repeat::All, true, never), None);
    }

    #[test]
    fn shuffle_never_picks_the_playing_song() {
        for pick in 0..3 {
            let next = Places { position: 2, ..HERE }.follower(4, true, Repeat::Off, true, |below| {
                assert_eq!(below, 3);
                pick
            });
            assert_ne!(next, Some(2));
        }
        assert_eq!(HERE.follower(1, true, Repeat::Off, true, never), None, "one song cannot be shuffled");
    }

    #[test]
    fn songs_asked_for_play_in_order_under_shuffle_and_then_chance_picks() {
        let (mut places, mut songs) = queue("abcde", 'b', None);
        places.play_next(&mut songs, vec!['x', 'y', 'z']);
        assert_eq!(told(&places, &songs), ("abxyzcde".into(), 'b', None, 3));
        for expected in ['x', 'y', 'z'] {
            let next = places.follower(songs.len(), true, Repeat::Off, true, never).expect("one follows");
            assert_eq!(songs[next], expected);
            places.go_on_to(next);
        }
        assert_eq!(places.asked, 0);
        assert_eq!(places.follower(songs.len(), true, Repeat::Off, true, |_| 0), Some(0));
    }

    #[test]
    fn the_last_one_asked_for_comes_first() {
        let (mut places, mut songs) = queue("abcd", 'b', None);
        places.play_next(&mut songs, vec!['x']);
        places.play_next(&mut songs, vec!['y']);
        places.move_up(&mut songs, 0);
        assert_eq!(told(&places, &songs), ("bayxcd".into(), 'b', None, 3));
        // One that was asked for already is not counted twice.
        places.move_up(&mut songs, 3);
        assert_eq!(told(&places, &songs), ("bxaycd".into(), 'b', None, 3));
    }

    #[test]
    fn a_song_asked_for_can_be_taken_out_again() {
        let (mut places, mut songs) = queue("abcde", 'c', None);
        places.play_next(&mut songs, vec!['x', 'y']);
        assert_eq!(places.take_out(&mut songs, 3), 'x');
        assert_eq!(told(&places, &songs), ("abcyde".into(), 'c', None, 1));
        // Others leave it as it is.
        places.take_out(&mut songs, 4);
        places.take_out(&mut songs, 0);
        assert_eq!(told(&places, &songs), ("bcye".into(), 'c', None, 1));
        places.take_out(&mut songs, 2);
        assert_eq!(told(&places, &songs), ("bce".into(), 'c', None, 0));
    }

    #[test]
    fn repeating_a_song_goes_before_what_was_asked_for_until_next_is_pressed() {
        let places = Places { position: 1, next_up: None, asked: 1 };
        for shuffle in [false, true] {
            assert_eq!(places.follower(4, shuffle, Repeat::One, true, never), Some(1));
            assert_eq!(places.follower(4, shuffle, Repeat::One, false, never), Some(2));
        }
        let mut again = places;
        again.go_on_to(1);
        assert_eq!(again, places, "the same song again uses up none");
    }

    #[test]
    fn a_song_put_on_by_hand_ends_what_was_asked_for() {
        let places = Places { position: 1, next_up: None, asked: 2 };
        let mut moved = places;
        moved.jump_to(4);
        assert_eq!((moved.position, moved.asked), (4, 0));
        let mut started_over = places;
        started_over.jump_to(1);
        assert_eq!(started_over, places, "they are still right behind it");
    }

    #[test]
    fn a_song_asked_for_follows_the_only_one() {
        for shuffle in [false, true] {
            let (mut places, mut songs) = queue("a", 'a', None);
            places.play_next(&mut songs, vec!['x']);
            assert_eq!(places.follower(2, shuffle, Repeat::Off, true, never), Some(1));
            places.go_on_to(1);
            assert_eq!(told(&places, &songs), ("ax".into(), 'x', None, 0));
        }
    }

    #[test]
    fn a_lined_up_song_is_followed_through_every_change() {
        let changed = |change: fn(&mut Places, &mut Vec<char>)| {
            let (mut places, mut songs) = queue("abcde", 'b', Some('d'));
            change(&mut places, &mut songs);
            told(&places, &songs)
        };
        assert_eq!(changed(|p, q| p.play_next(q, vec!['x', 'y'])), ("abxycde".into(), 'b', Some('d'), 2));
        assert_eq!(changed(|p, q| p.move_up(q, 4)), ("abecd".into(), 'b', Some('d'), 1));
        assert_eq!(changed(|p, q| p.move_up(q, 0)), ("bacde".into(), 'b', Some('d'), 1));
        assert_eq!(changed(|p, q| p.move_up(q, 3)), ("abdce".into(), 'b', Some('d'), 1), "itself");
        assert_eq!(changed(|p, q| p.move_up(q, 1)), ("abcde".into(), 'b', Some('d'), 0), "the playing one stays");
        let without = |from| {
            let (mut places, mut songs) = queue("abcde", 'b', Some('d'));
            places.take_out(&mut songs, from);
            told(&places, &songs)
        };
        assert_eq!(without(0), ("bcde".into(), 'b', Some('d'), 0));
        assert_eq!(without(2), ("abde".into(), 'b', Some('d'), 0));
        assert_eq!(without(4), ("abcd".into(), 'b', Some('d'), 0));
        assert_eq!(without(3), ("abce".into(), 'b', None, 0));
        // Going round: it is in front of the playing one.
        let (mut places, mut songs) = queue("abc", 'c', Some('a'));
        places.play_next(&mut songs, vec!['x']);
        assert_eq!(told(&places, &songs), ("abcx".into(), 'c', Some('a'), 1));
        // It cannot be taken back, so what was asked for comes behind it.
        places.move_up(&mut songs, 0);
        assert_eq!(told(&places, &songs), ("bcax".into(), 'c', Some('a'), 2));
        assert!(places.next_stays(4, false, Repeat::Off));
    }

    #[test]
    fn a_lined_up_song_stays_only_while_it_is_the_right_one() {
        let (places, songs) = queue("abcd", 'b', Some('c'));
        let stays = |places: &Places, len, shuffle, repeat| places.next_stays(len, shuffle, repeat);
        assert!(stays(&places, 4, false, Repeat::Off));
        assert!(!stays(&places, 4, false, Repeat::One), "the playing one is to be repeated now");
        // Put behind the last song, or asked for: another one follows.
        let last = Places { position: 3, next_up: Some(0), asked: 0 };
        assert!(stays(&last, 4, false, Repeat::All));
        assert!(!stays(&last, 5, false, Repeat::All));
        assert!(!stays(&last, 4, false, Repeat::Off));
        let (mut asked, mut with) = (places, songs.clone());
        asked.play_next(&mut with, vec!['x']);
        assert!(!stays(&asked, 5, false, Repeat::Off) && !stays(&asked, 5, true, Repeat::Off));
        // Taken out: there is none.
        let (mut without, mut left) = (places, songs);
        without.take_out(&mut left, 2);
        assert!(!stays(&without, 3, false, Repeat::Off));
        // Under shuffle chance could have picked any but the playing one.
        for next in 0..4 {
            let picked = Places { position: 1, next_up: Some(next), asked: 0 };
            assert_eq!(stays(&picked, 4, true, Repeat::Off), next != 1, "{next}");
        }
    }
}
