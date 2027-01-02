//! What plays after what. Plain rules over places in the queue, with nothing
//! in them of the sound or the window, so that they can be tested as they are.

use std::borrow::Borrow;
use std::collections::HashSet;
use std::ops::{Deref, DerefMut};
use std::sync::atomic::{AtomicU64, Ordering};

use crate::config::Repeat;
use crate::library::Track;

/// The number of a song in the queue.
pub type Id = u64;

/// A song in the queue. It has a number of its own, which no other has or
/// gets: places change, and a song can be in the queue twice.
#[derive(Clone, Debug)]
pub struct Entry {
    pub id: Id,
    pub track: Track,
}

impl From<Track> for Entry {
    fn from(track: Track) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        Self { id: NEXT.fetch_add(1, Ordering::Relaxed), track }
    }
}

impl Deref for Entry {
    type Target = Track;

    fn deref(&self) -> &Track {
        &self.track
    }
}

impl DerefMut for Entry {
    fn deref_mut(&mut self) -> &mut Track {
        &mut self.track
    }
}

impl Borrow<Track> for Entry {
    fn borrow(&self) -> &Track {
        &self.track
    }
}

pub fn ids(queue: &[Entry]) -> Vec<Id> {
    queue.iter().map(|entry| entry.id).collect()
}

/// Which songs of the queue were on, and in which order.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Heard {
    /// The way the music took. Songs can come up in it again.
    way: Vec<Id>,
    /// Where on it the song is that is on: Previous goes back on it.
    at: usize,
    /// Those that had their turn since all had.
    once: HashSet<Id>,
    /// A song that Play next brings on. It has its turn and begins no round.
    asked: Option<Id>,
}

impl Heard {
    /// How many songs back the way is known.
    const MOST: usize = 1000;

    /// This song was asked for with Play next, and is about to be on.
    pub fn asked_for(&mut self, id: Id) {
        self.asked = Some(id);
    }

    /// The song with this number is on now.
    pub fn began(&mut self, id: Id, queue: &[Id]) {
        let asked = self.asked.take() == Some(id);
        if self.way.get(self.at) == Some(&id) {
            return;
        }
        if let Some(next) = self.next_on_way(queue, self.way.get(self.at)).filter(|next| self.way[*next] == id) {
            self.at = next;
            return;
        }
        // All had their turn, so a new round begins with this one.
        if !asked && queue.iter().all(|id| self.once.contains(id)) {
            self.once.clear();
        }
        self.once.insert(id);
        self.at = (self.at + 1).min(self.way.len());
        self.way.insert(self.at, id);
        if self.way.len() > Self::MOST && self.at > 0 {
            self.way.remove(0);
            self.at -= 1;
        }
    }

    /// Where on the way the next song is that is still in the queue, and not
    /// the one that is on.
    fn next_on_way(&self, queue: &[Id], playing: Option<&Id>) -> Option<usize> {
        (self.at + 1..self.way.len()).find(|n| Some(&self.way[*n]) != playing && queue.contains(&self.way[*n]))
    }

    /// The place in the queue of the song that was on before this one. None
    /// where there was none, or none that is still there.
    pub fn go_back(&mut self, queue: &[Id]) -> Option<usize> {
        let playing = self.way.get(self.at).copied();
        let before = (0..self.at).rev().find(|n| Some(self.way[*n]) != playing && queue.contains(&self.way[*n]))?;
        self.at = before;
        queue.iter().position(|id| *id == self.way[before])
    }

    /// A song is picked by hand: what was on after this one is not gone
    /// through again.
    pub fn leave_way(&mut self) {
        self.way.truncate(self.at + 1);
    }
}

/// What decides which song follows.
#[derive(Clone, Copy)]
pub struct Order<'a> {
    pub queue: &'a [Id],
    pub heard: &'a Heard,
    pub shuffle: bool,
    /// Shuffle plays every song once before one comes again.
    pub once: bool,
    pub repeat: Repeat,
}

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

/// Whether Previous starts the song over, `elapsed` seconds into it, and does
/// not go back yet.
pub fn starts_over(elapsed: u32, restarts: bool) -> bool {
    restarts && elapsed > 3
}

/// Where Previous goes, `elapsed` seconds into the song at `position`. As in
/// most players the song starts over first, if it `restarts`, and a second
/// press goes back.
pub fn before(len: usize, position: usize, elapsed: u32, restarts: bool) -> usize {
    match position {
        _ if starts_over(elapsed, restarts) => position,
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
pub fn in_order<T: Borrow<Track>>(queue: &[T], n: usize, shuffle: bool) -> bool {
    let follow =
        |first: usize| matches!(queue.get(first..first + 2), Some([song, next]) if follows_on(song.borrow(), next.borrow()));
    !shuffle && (follow(n) || n.checked_sub(1).is_some_and(follow))
}

/// The song to play next because it was asked for, if there is one.
fn asked_first(position: usize, asked: usize, len: usize) -> Option<usize> {
    (asked > 0 && position + 1 < len).then_some(position + 1)
}

impl Places {
    /// The songs one of which follows the playing one: several where chance
    /// picks. `auto` is for a song ending on its own; a skip by hand ignores
    /// repeat-one, and goes round at the end.
    fn followers(&self, order: &Order, auto: bool) -> Vec<usize> {
        let Order { queue, heard, shuffle, once, repeat } = *order;
        let len = queue.len();
        if len == 0 {
            return Vec::new();
        }
        if auto && repeat == Repeat::One {
            return vec![self.position];
        }
        if let Some(asked) = asked_first(self.position, self.asked, len) {
            return vec![asked];
        }
        let round = repeat == Repeat::All || !auto;
        if shuffle && len > 1 {
            // After Previous it goes on the way it went before.
            let next = heard.next_on_way(queue, queue.get(self.position)).map(|n| heard.way[n]);
            if let Some(next) = next.and_then(|next| queue.iter().position(|id| *id == next)) {
                return vec![next];
            }
            let others = (0..len).filter(|n| *n != self.position);
            if !once {
                return others.collect();
            }
            let left: Vec<usize> = others.clone().filter(|n| !heard.once.contains(&queue[*n])).collect();
            return if left.is_empty() && round { others.collect() } else { left };
        }
        if self.position + 1 < len {
            return vec![self.position + 1];
        }
        if round { vec![0] } else { Vec::new() }
    }

    /// Where the queue goes from the playing song. `random` gives a number
    /// below the one it gets.
    pub fn follower(&self, order: &Order, auto: bool, random: impl FnOnce(usize) -> usize) -> Option<usize> {
        let of = self.followers(order, auto);
        if of.len() > 1 { of.get(random(of.len())).copied() } else { of.first().copied() }
    }

    /// Whether the song that is next up is still right. Under shuffle that is
    /// any that chance could have picked.
    pub fn next_stays(&self, order: &Order) -> bool {
        self.next_up.is_some_and(|next| self.followers(order, true).contains(&next))
    }

    /// The song at `next` has its turn. Gives whether it was asked for.
    pub fn go_on_to(&mut self, next: usize) -> bool {
        let asked = self.asked > 0 && next == self.position + 1;
        if next != self.position {
            self.asked = if next == self.position + 1 { self.asked.saturating_sub(1) } else { 0 };
            self.position = next;
        }
        asked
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

    /// Move a song that is not the playing one, so that it is at `to` then.
    /// Among those asked for it is one of them.
    pub fn move_to<T>(&mut self, queue: &mut Vec<T>, from: usize, to: usize) {
        if from == self.position || from == to || from.max(to) >= queue.len() {
            return;
        }
        let was_next = self.next_up == Some(from);
        let was_asked = (self.position + 1..=self.position + self.asked).contains(&from);
        let song = self.take_out(queue, from);
        // The last of them stays one where it was one before.
        let last = self.position + self.asked + usize::from(was_asked);
        if to > self.position {
            self.asked += usize::from(to <= last);
        }
        self.put_in(queue, to, song);
        if was_next {
            self.next_up = Some(to);
        }
    }

    /// Take out all that follows the playing song, but for the one at `stays`.
    /// Gives them with the places they had.
    pub fn clear<T>(&mut self, queue: &mut Vec<T>, stays: Option<usize>) -> Vec<(usize, T)> {
        let mut taken = Vec::new();
        for n in (self.position + 1..queue.len()).rev().filter(|n| Some(*n) != stays) {
            taken.push((n, self.take_out(queue, n)));
        }
        taken.reverse();
        taken
    }

    /// Songs that are to be put back were taken out while the one numbered
    /// `after` was on, and only the `known` were left. What has come behind it
    /// since, and is on or was asked for, stays in front of them.
    pub fn leave_room<T>(&self, queue: &[Id], after: Id, known: &[Id], songs: &mut [(usize, T)]) {
        let Some(home) = queue.iter().position(|id| *id == after) else { return };
        let end = self.position + self.asked + 1;
        // Where the songs are that came since. They move as the others go in.
        let mut since: Vec<usize> = (home + 1..end.min(queue.len())).filter(|n| !known.contains(&queue[*n])).collect();
        for (at, _) in songs.iter_mut().filter(|(at, _)| *at > home) {
            // Only those it would come in front of: behind songs that were
            // there before, and are over by now, it has its own place.
            for place in &since {
                *at += usize::from(place <= at);
            }
            since.iter_mut().for_each(|place| *place += usize::from(*place >= *at));
        }
    }

    /// Put songs back that had these places, which go up. The first `asked` of
    /// them were asked for, to follow the song that is on. They are so again
    /// where no song stands between that was not, as those asked for are the
    /// ones right behind the playing one.
    pub fn put_back<T>(&mut self, queue: &mut Vec<T>, songs: Vec<(usize, T)>, asked: usize) {
        for (n, (at, song)) in songs.into_iter().enumerate() {
            let at = at.min(queue.len());
            if let Some(behind) = at.checked_sub(self.position + 1) {
                self.asked = match n < asked {
                    true if behind <= self.asked => self.asked + 1,
                    true => self.asked,
                    false => self.asked.min(behind),
                };
            }
            self.put_in(queue, at, song);
        }
    }

    /// Put a song in at this place, in front of the playing one where that is
    /// its own.
    fn put_in<T>(&mut self, queue: &mut Vec<T>, at: usize, song: T) {
        self.position += usize::from(at <= self.position);
        self.next_up = self.next_up.map(|next| next + usize::from(next >= at));
        queue.insert(at, song);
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

    /// Songs that are numbered as they stand, none of which was heard yet.
    fn follower(
        places: &Places,
        len: usize,
        shuffle: bool,
        repeat: Repeat,
        auto: bool,
        random: impl FnOnce(usize) -> usize,
    ) -> Option<usize> {
        places.follower(&Order { queue: &numbered(len), heard: &Heard::default(), shuffle, once: false, repeat }, auto, random)
    }

    fn next_stays(places: &Places, len: usize, shuffle: bool, repeat: Repeat) -> bool {
        places.next_stays(&Order { queue: &numbered(len), heard: &Heard::default(), shuffle, once: false, repeat })
    }

    fn numbered(len: usize) -> Vec<Id> {
        (0..len as Id).collect()
    }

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
        assert!(!super::in_order::<Track>(&[], 0, false) && !super::in_order(&album, 9, false), "no such song");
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
        assert_eq!(follower(&at(0), 3, false, Repeat::Off, true, never), Some(1));
        assert_eq!(follower(&at(2), 3, false, Repeat::Off, true, never), None);
        assert_eq!(follower(&at(2), 3, false, Repeat::All, true, never), Some(0));
        assert_eq!(follower(&at(2), 3, false, Repeat::Off, false, never), Some(0), "Next goes round by hand");
        assert_eq!(follower(&at(0), 0, false, Repeat::All, true, never), None);
    }

    #[test]
    fn shuffle_never_picks_the_playing_song() {
        for pick in 0..3 {
            let next = follower(&Places { position: 2, ..HERE }, 4, true, Repeat::Off, true, |below| {
                assert_eq!(below, 3);
                pick
            });
            assert_ne!(next, Some(2));
        }
        assert_eq!(follower(&HERE, 1, true, Repeat::Off, true, never), None, "one song cannot be shuffled");
    }

    #[test]
    fn songs_asked_for_play_in_order_under_shuffle_and_then_chance_picks() {
        let (mut places, mut songs) = queue("abcde", 'b', None);
        places.play_next(&mut songs, vec!['x', 'y', 'z']);
        assert_eq!(told(&places, &songs), ("abxyzcde".into(), 'b', None, 3));
        for expected in ['x', 'y', 'z'] {
            let next = follower(&places, songs.len(), true, Repeat::Off, true, never).expect("one follows");
            assert_eq!(songs[next], expected);
            places.go_on_to(next);
        }
        assert_eq!(places.asked, 0);
        assert_eq!(follower(&places, songs.len(), true, Repeat::Off, true, |_| 0), Some(0));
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
            assert_eq!(follower(&places, 4, shuffle, Repeat::One, true, never), Some(1));
            assert_eq!(follower(&places, 4, shuffle, Repeat::One, false, never), Some(2));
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
            assert_eq!(follower(&places, 2, shuffle, Repeat::Off, true, never), Some(1));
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
        assert!(next_stays(&places, 4, false, Repeat::Off));
    }

    #[test]
    fn a_lined_up_song_stays_only_while_it_is_the_right_one() {
        let (places, songs) = queue("abcd", 'b', Some('c'));
        let stays = |places: &Places, len, shuffle, repeat| next_stays(places, len, shuffle, repeat);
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

    #[test]
    fn a_song_is_moved_across_the_playing_one_and_back() {
        let moved = |from, to| {
            let (mut places, mut songs) = queue("abcde", 'c', Some('d'));
            places.move_to(&mut songs, from, to);
            told(&places, &songs)
        };
        assert_eq!(moved(0, 4), ("bcdea".into(), 'c', Some('d'), 0));
        assert_eq!(moved(0, 2), ("bcade".into(), 'c', Some('d'), 0), "right behind it");
        assert_eq!(moved(0, 1), ("bacde".into(), 'c', Some('d'), 0));
        assert_eq!(moved(4, 0), ("eabcd".into(), 'c', Some('d'), 0));
        assert_eq!(moved(4, 2), ("abecd".into(), 'c', Some('d'), 0), "right before it");
        assert_eq!(moved(3, 0), ("dabce".into(), 'c', Some('d'), 0), "the one that is next up");
        assert_eq!(moved(3, 4), ("abced".into(), 'c', Some('d'), 0));
        for (from, to) in [(2, 0), (1, 1), (0, 5), (9, 0)] {
            assert_eq!(moved(from, to), ("abcde".into(), 'c', Some('d'), 0), "the playing one stays, and the rest is nothing");
        }
    }

    #[test]
    fn a_song_moved_among_those_asked_for_is_one_of_them() {
        let moved = |from, to| {
            let (mut places, mut songs) = queue("abcde", 'b', None);
            places.play_next(&mut songs, vec!['x', 'y']);
            places.move_to(&mut songs, from, to);
            told(&places, &songs)
        };
        assert_eq!(moved(5, 2), ("abdxyce".into(), 'b', None, 3));
        assert_eq!(moved(5, 3), ("abxdyce".into(), 'b', None, 3));
        assert_eq!(moved(5, 4), ("abxydce".into(), 'b', None, 2), "behind the last of them");
        assert_eq!(moved(2, 3), ("abyxcde".into(), 'b', None, 2), "one of them is so still");
        assert_eq!(moved(2, 4), ("abycxde".into(), 'b', None, 1), "and no longer out there");
        assert_eq!(moved(0, 3), ("bxyacde".into(), 'b', None, 2));
        assert_eq!(moved(0, 1), ("baxycde".into(), 'b', None, 3));
        assert_eq!(moved(3, 0), ("yabxcde".into(), 'b', None, 1));
    }

    #[test]
    fn what_follows_is_cleared_and_put_back() {
        let (mut places, mut songs) = queue("abcde", 'b', Some('c'));
        places.play_next(&mut songs, vec!['x']);
        let before = told(&places, &songs);
        let taken = places.clear(&mut songs, None);
        assert_eq!(told(&places, &songs), ("ab".into(), 'b', None, 0));
        assert_eq!(taken, [(2, 'x'), (3, 'c'), (4, 'd'), (5, 'e')]);
        places.put_back(&mut songs, taken, 1);
        assert_eq!(told(&places, &songs), (before.0, before.1, None, before.3), "what is next is decided anew");
        // One that is in the player already stays, also in front of others.
        let taken = Places { next_up: Some(4), ..places }.clear(&mut songs, Some(4));
        assert_eq!((songs.iter().collect::<String>().as_str(), taken.len()), ("abd", 3));
        // With nothing behind it there is nothing to take.
        let (mut last, mut songs) = queue("ab", 'b', None);
        assert_eq!(last.clear(&mut songs, None), []);
    }

    #[test]
    fn what_was_taken_out_comes_back_after_the_song_has_changed() {
        // All that followed was cleared, and the first song is on since.
        let (mut places, mut songs) = queue("abcde", 'c', None);
        let taken = places.clear(&mut songs, None);
        places.go_on_to(0);
        songs.push('z');
        places.put_back(&mut songs, taken, 0);
        assert_eq!(told(&places, &songs), ("abcdez".into(), 'a', None, 0));
        // One in front of the playing song, and one behind it that would have
        // been next.
        for (gone, now) in [(0, 'd'), (3, 'e')] {
            let (mut places, mut songs) = queue("abcde", 'c', None);
            let taken = vec![(gone, places.take_out(&mut songs, gone))];
            places.go_on_to(places.position + 1);
            places.put_back(&mut songs, taken, 0);
            assert_eq!(told(&places, &songs), ("abcde".into(), now, None, 0));
        }
    }

    #[test]
    fn only_what_was_asked_for_is_so_again_once_it_is_put_back() {
        let asked_for = || {
            let (mut places, mut songs) = queue("abcd", 'a', None);
            places.play_next(&mut songs, vec!['x', 'y']);
            (places, songs)
        };
        // The second of two is taken out. Another song and the first one again
        // are put on by hand, which ends what was asked for.
        let (mut places, mut songs) = asked_for();
        let taken = vec![(2, places.take_out(&mut songs, 2))];
        places.jump_to(3);
        places.jump_to(0);
        places.put_back(&mut songs, taken, 1);
        assert_eq!(told(&places, &songs), ("axybcd".into(), 'a', None, 0), "x is not, and y stands behind it");
        // With nothing of that in between both are.
        let (mut places, mut songs) = asked_for();
        let taken = vec![(1, places.take_out(&mut songs, 1))];
        places.put_back(&mut songs, taken, 1);
        assert_eq!(told(&places, &songs), ("axybcd".into(), 'a', None, 2));
        // What was not ends the count, also where one that was stands behind it.
        let (mut places, mut songs) = asked_for();
        let taken = places.clear(&mut songs, None);
        places.play_next(&mut songs, vec!['z']);
        places.put_back(&mut songs, taken, 2);
        assert_eq!(told(&places, &songs), ("axybcdz".into(), 'a', None, 2), "b was not asked for");
    }

    #[test]
    fn what_was_asked_for_since_stays_in_front_of_what_comes_back() {
        // The songs are their own numbers here.
        let ids = |songs: &[char]| songs.iter().map(|song| *song as Id).collect::<Vec<_>>();
        let put_back = |places: &mut Places, songs: &mut Vec<char>, known: &[Id], mut taken: Vec<(usize, char)>, asked| {
            places.leave_room(&ids(songs), 'b' as Id, known, &mut taken);
            places.put_back(songs, taken, asked);
            told(places, songs)
        };
        let cleared = || {
            let (mut places, mut songs) = queue("abcd", 'b', None);
            places.play_next(&mut songs, vec!['x', 'y']);
            let taken = places.clear(&mut songs, None);
            let known = ids(&songs);
            places.play_next(&mut songs, vec!['z']);
            (places, songs, known, taken)
        };
        let (mut places, mut songs, known, taken) = cleared();
        assert_eq!(put_back(&mut places, &mut songs, &known, taken, 2), ("abzxycd".into(), 'b', None, 3));
        // It is on by now: the others follow it, and are not all behind it.
        let (mut places, mut songs, known, taken) = cleared();
        places.go_on_to(2);
        assert_eq!(put_back(&mut places, &mut songs, &known, taken, 0), ("abzxycd".into(), 'z', None, 0));
        // One that only went to the end stays there.
        let (mut places, mut songs) = queue("abcd", 'b', None);
        let taken = places.clear(&mut songs, None);
        let known = ids(&songs);
        songs.push('z');
        assert_eq!(put_back(&mut places, &mut songs, &known, taken, 0), ("abcdz".into(), 'b', None, 0));
        // One from in front of the playing song goes back to its own place, and
        // without a song between nothing changes.
        for (gone, now) in [(0, "abzcd"), (2, "abzcd"), (3, "abzcd")] {
            let (mut places, mut songs) = queue("abcd", 'b', None);
            let taken = vec![(gone, places.take_out(&mut songs, gone))];
            let known = ids(&songs);
            places.play_next(&mut songs, vec!['z']);
            assert_eq!(put_back(&mut places, &mut songs, &known, taken, 0), (now.into(), 'b', None, 1));
        }
        // The music went on to one that was left, and another was asked for
        // there: what comes back is not put between the two.
        for (gone, now) in [(2, "abcdze"), (4, "abcdze")] {
            let (mut places, mut songs) = queue("abcde", 'b', None);
            let taken = vec![(gone, places.take_out(&mut songs, gone))];
            let known = ids(&songs);
            let d = songs.iter().position(|song| *song == 'd').unwrap();
            places.jump_to(d);
            places.play_next(&mut songs, vec!['z']);
            assert_eq!(put_back(&mut places, &mut songs, &known, taken, 0), (now.into(), 'd', None, 1));
        }
        // One that was left is asked for: it is no longer among the known ones.
        let (mut places, mut songs) = queue("abcde", 'b', None);
        let taken = vec![(2, places.take_out(&mut songs, 2))];
        let known: Vec<Id> = ids(&songs).into_iter().filter(|id| *id != 'e' as Id).collect();
        places.move_up(&mut songs, 3);
        assert_eq!(put_back(&mut places, &mut songs, &known, taken, 0), ("abecd".into(), 'b', None, 1));
        // One stayed when all was cleared, as it was in the player, and is on.
        let (mut places, mut songs) = queue("abcdef", 'b', Some('e'));
        let taken = places.clear(&mut songs, Some(4));
        let known = ids(&songs);
        places.go_on_to(2);
        places.play_next(&mut songs, vec!['z']);
        assert_eq!(put_back(&mut places, &mut songs, &known, taken, 0), ("abcdezf".into(), 'e', Some('e'), 1));
    }

    /// A queue that is played under shuffle, with a repeatable stand-in for
    /// the player's random numbers.
    struct Played {
        queue: Vec<Id>,
        places: Places,
        heard: Heard,
        once: bool,
        repeat: Repeat,
        rng: u64,
    }

    impl Played {
        fn new(len: usize, once: bool, repeat: Repeat) -> Self {
            let mut this = Self { queue: numbered(len), places: HERE, heard: Heard::default(), once, repeat, rng: 0x9E37_79B9_7F4A_7C15 };
            this.begins();
            this
        }

        fn playing(&self) -> Id {
            self.queue[self.places.position]
        }

        fn begins(&mut self) {
            self.heard.began(self.playing(), &self.queue);
        }

        /// The next song starts, as one ends or, not `auto`, by hand.
        fn next(&mut self, auto: bool) -> Option<Id> {
            let Self { queue, places, heard, once, repeat, rng } = self;
            let order = Order { queue, heard, shuffle: true, once: *once, repeat: *repeat };
            let next = places.follower(&order, auto, |below| {
                *rng ^= *rng << 13;
                *rng ^= *rng >> 7;
                *rng ^= *rng << 17;
                (*rng % below as u64) as usize
            })?;
            if self.places.go_on_to(next) {
                self.heard.asked_for(self.playing());
            }
            self.begins();
            Some(self.playing())
        }

        fn previous(&mut self) -> Option<Id> {
            let before = self.heard.go_back(&self.queue)?;
            self.places.jump_to(before);
            self.begins();
            Some(self.playing())
        }

        fn rest(&mut self) -> Vec<Id> {
            std::iter::from_fn(|| self.next(true)).take(1000).collect()
        }
    }

    fn sorted(mut ids: Vec<Id>) -> Vec<Id> {
        ids.sort_unstable();
        ids
    }

    #[test]
    fn shuffle_can_play_every_song_once() {
        let mut played = Played::new(100, true, Repeat::Off);
        let rest = played.rest();
        assert_ne!(rest, sorted(rest.clone()), "by chance");
        assert_eq!(sorted(rest), (1..100).collect::<Vec<_>>());
        // By hand it goes round, and then each has its turn again.
        let first = played.next(false).expect("one follows");
        let again = played.rest();
        assert_eq!(again.len(), 99);
        assert!(!again.contains(&first));
        // Without it songs come twice, and it never ends.
        assert_eq!(Played::new(100, false, Repeat::Off).rest().len(), 1000);
    }

    #[test]
    fn a_heard_song_asked_for_at_the_end_begins_no_new_round() {
        for auto in [true, false] {
            let mut played = Played::new(10, true, Repeat::Off);
            played.rest();
            for n in [2, 5] {
                let from = (played.places.position + n) % 10;
                let asked = played.queue[from];
                played.places.move_up(&mut played.queue, from);
                assert_eq!(played.next(auto), Some(asked));
            }
            assert_eq!(played.next(true), None, "all were on");
            // By hand it goes round, with all of them again.
            assert!(played.next(false).is_some());
            assert_eq!(played.rest().len(), 9);
        }
    }

    #[test]
    fn repeating_the_queue_starts_it_over_with_another_song() {
        for seed in 1..50 {
            let mut played = Played::new(5, true, Repeat::All);
            played.rng = seed;
            let mut all = vec![0];
            all.extend((0..24).map(|_| played.next(true).expect("it goes on")));
            assert!(all.windows(2).all(|two| two[0] != two[1]), "{all:?}");
            for round in all.chunks(5) {
                assert_eq!(sorted(round.to_vec()), [0, 1, 2, 3, 4], "{all:?}");
            }
        }
    }

    #[test]
    fn a_changed_queue_still_has_every_song_once() {
        let mut played = Played::new(20, true, Repeat::Off);
        let mut all = vec![played.playing()];
        all.extend((0..8).map(|_| played.next(true).unwrap()));
        // Songs are added, one that was heard is moved, and one is taken out
        // that was not.
        played.queue.extend([100, 101]);
        let heard = played.queue.iter().position(|id| *id == all[3]).unwrap();
        let heard = if heard == played.places.position { 0 } else { heard };
        played.places.move_to(&mut played.queue, heard, 12);
        let gone = (0..20).find(|id| !all.contains(id)).unwrap();
        let at = played.queue.iter().position(|id| *id == gone).unwrap();
        played.places.take_out(&mut played.queue, at);
        all.extend(played.rest());
        let wanted: Vec<Id> = (0..20).filter(|id| *id != gone).chain([100, 101]).collect();
        assert_eq!(sorted(all), wanted);
    }

    #[test]
    fn previous_goes_the_way_back_and_next_forward_again() {
        for once in [false, true] {
            let mut played = Played::new(50, once, Repeat::Off);
            let way: Vec<Id> = std::iter::once(0).chain((0..6).map(|_| played.next(true).unwrap())).collect();
            let back: Vec<Id> = (0..3).map(|_| played.previous().unwrap()).collect();
            assert_eq!(back, [way[5], way[4], way[3]]);
            let forward: Vec<Id> = [false, true, false].map(|auto| played.next(auto).unwrap()).into();
            assert_eq!(forward, way[4..]);
            // Then it picks anew.
            let next = played.next(true).unwrap();
            assert!(!once || !way.contains(&next));
            // All the way back, and no further.
            let back: Vec<Id> = std::iter::from_fn(|| played.previous()).collect();
            assert_eq!(back, way.iter().rev().copied().collect::<Vec<_>>());
        }
    }

    #[test]
    fn a_song_that_is_gone_is_left_out_on_the_way() {
        let mut played = Played::new(50, true, Repeat::Off);
        let way: Vec<Id> = (0..4).map(|_| played.next(true).unwrap()).collect();
        for gone in [way[2], way[1]] {
            let at = played.queue.iter().position(|id| *id == gone).unwrap();
            played.places.take_out(&mut played.queue, at);
        }
        assert_eq!(played.previous(), Some(way[0]));
        assert_eq!(played.next(false), Some(way[3]));
    }

    #[test]
    fn a_song_asked_for_on_the_way_back_comes_in_between() {
        let mut played = Played::new(50, true, Repeat::Off);
        let way: Vec<Id> = (0..3).map(|_| played.next(true).unwrap()).collect();
        played.previous();
        played.places.play_next(&mut played.queue, vec![100]);
        assert_eq!([(); 2].map(|()| played.next(true).unwrap()), [100, way[2]]);
        // One that is picked by hand leaves the way.
        played.previous();
        played.previous();
        assert_eq!(played.playing(), way[1]);
        played.heard.leave_way();
        let other = (1..50).find(|id| !way.contains(id)).unwrap();
        played.places.jump_to(played.queue.iter().position(|id| *id == other).unwrap());
        played.begins();
        let next = played.next(true).unwrap();
        assert!(next != 100 && !way.contains(&next), "they were heard");
        assert_eq!([(); 2].map(|()| played.previous().unwrap()), [other, way[1]]);
    }

    #[test]
    fn a_repeated_song_has_one_turn() {
        let mut played = Played::new(3, true, Repeat::One);
        assert_eq!([(); 3].map(|()| played.next(true)), [Some(0); 3]);
        played.repeat = Repeat::Off;
        assert_eq!(sorted(played.rest()), [1, 2]);
        // At the very end as well.
        played.repeat = Repeat::One;
        played.next(true);
        played.repeat = Repeat::Off;
        assert_eq!(played.next(true), None);
    }

    #[test]
    fn what_was_picked_early_counts_as_heard_once_it_starts() {
        let played = Played::new(3, true, Repeat::Off);
        let order = Order { queue: &played.queue, heard: &played.heard, shuffle: true, once: true, repeat: Repeat::Off };
        let first = played.places.follower(&order, true, |_| 0);
        assert_eq!(played.places.follower(&order, true, |_| 0), first);
        let up = Places { next_up: first, ..played.places };
        assert!(up.next_stays(&order));
        // One that was heard would not be picked.
        let mut heard = played.heard.clone();
        heard.began(1, &played.queue);
        assert!(!Places { position: 1, next_up: Some(0), asked: 0 }.next_stays(&Order { heard: &heard, ..order }));
        assert!(Places { position: 1, next_up: Some(2), asked: 0 }.next_stays(&Order { heard: &heard, ..order }));
    }

    #[test]
    fn every_entry_has_a_number_of_its_own() {
        let song = on(1, 1, "Live");
        let queue = [Entry::from(song.clone()), Entry::from(song)];
        assert_ne!(queue[0].id, queue[1].id, "also for the same song");
        assert_eq!(ids(&queue), [queue[0].id, queue[1].id]);
    }
}
