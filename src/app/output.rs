//! When there is no output to play on: it went away, or there was none as the
//! app started. Another one is looked for until there is one, and the music
//! goes on there from where it was.
//!
//! Until then nothing may be played or sought: the player would wait for the
//! output that stopped, for ever, and the window with it. So all is as after a
//! start of the app, with no song in the player and a place to take it up at.

use std::time::Instant;

use super::*;
use crate::outputs::Kind;

const NO_OUTPUT: &str = "No sound output. Waiting for one.";

/// There is no output.
pub(super) struct Gone {
    /// How often another one was looked for in vain, and when it is next.
    tries: u32,
    next: Instant,
    /// One is being looked for just now. The player is away for that.
    looking: bool,
    /// The music goes on by itself once there is one.
    goes_on: bool,
    /// The notice was closed.
    dismissed: bool,
}

/// How long to wait before looking again, after so many times in vain.
fn rest(tries: u32) -> Duration {
    Duration::from_millis(match tries {
        0 => 500,
        1 => 1000,
        2 => 2000,
        _ => 5000,
    })
}

impl Gone {
    fn now(goes_on: bool) -> Self {
        Self { tries: 0, next: Instant::now() + rest(0), looking: false, goes_on, dismissed: false }
    }

    /// There was none as the app started, which was the first try.
    pub(super) fn at_start() -> Self {
        let mut gone = Self::now(false);
        gone.in_vain(Instant::now());
        gone
    }

    fn in_vain(&mut self, now: Instant) {
        self.tries += 1;
        self.next = now + rest(self.tries);
        self.looking = false;
    }

    fn is_due(&self, now: Instant) -> bool {
        !self.looking && now >= self.next
    }

    /// The music is to go on, or not to. Who wants to hear it does not wait.
    fn set_going(&mut self, on: bool, now: Instant) {
        self.goes_on = on;
        if on {
            self.next = now;
        }
    }

    /// One that is back at the first try is not worth a word.
    fn says(&self) -> Option<&'static str> {
        (self.tries > 0 && !self.dismissed).then_some(NO_OUTPUT)
    }
}

/// An output can stop and not say so: PipeWire's does when PipeWire is started
/// again. It shows in the song, which no longer gets on.
#[derive(Default)]
pub(super) struct Steps {
    at: Duration,
    /// How many looks in a row found it where it was.
    still: u32,
}

impl Steps {
    /// Two seconds. A disk that has to wake up takes about as long.
    const STUCK: u32 = 20;

    /// `at` is where the song is, if it has to get on.
    fn look(&mut self, at: Option<Duration>) {
        self.still = if at == Some(self.at) { self.still + 1 } else { 0 };
        self.at = at.unwrap_or_default();
    }

    fn are_stuck(&self) -> bool {
        self.still >= Self::STUCK
    }

    /// It is known from elsewhere that nothing gets on.
    fn stop(&mut self) {
        self.still = Self::STUCK;
    }
}

/// The song as the output went.
#[derive(Clone, Copy)]
struct Scene {
    playing: bool,
    /// It was on its way, and to start at `wanted`.
    loading: bool,
    wanted: Option<u32>,
    /// How far it was, if it was in the player.
    heard: Option<Duration>,
    /// Where it was to be taken up, if it was not.
    resume_at: Option<u32>,
    /// It was heard through headphones, and the music stops when they go.
    stops: bool,
}

impl Scene {
    /// Whether the music goes on with another output, and where in the song.
    fn left(self) -> (bool, Option<u32>) {
        let at = match (self.loading, self.heard) {
            (true, _) => self.wanted,
            (false, Some(at)) => Some(at.as_secs() as u32),
            (false, None) => self.resume_at,
        };
        ((self.playing || self.loading) && !self.stops, at.filter(|at| *at > 0))
    }
}

/// Open an output, for the player that lost its own or for a first one. It can
/// take its time, so this is not for where the window is drawn. `by_system`:
/// there was a sound system before. It is waited for, as the cards themselves
/// can be had meanwhile, and would be taken away from it.
fn open(player: Option<Player>, by_system: bool) -> (Option<Player>, anyhow::Result<()>) {
    if by_system && !outputs::answers() {
        return (player, Err(anyhow::anyhow!("the sound system does not answer")));
    }
    match player {
        Some(player) => {
            let opened = player.reopen_output().and_then(|()| match is_read(&player, Duration::from_secs(1)) {
                true => Ok(()),
                false => Err(anyhow::anyhow!("the output was opened and does not play")),
            });
            (Some(player), opened)
        }
        None => match Player::open() {
            Ok(player) => (Some(player), Ok(())),
            Err(err) => (None, Err(err)),
        },
    }
}

/// Whether a player that was told to stop has nothing in it any more. It takes
/// an output that reads on, so it is a moment until then, or for ever.
fn is_read(player: &Player, patience: Duration) -> bool {
    let by = Instant::now() + patience;
    while !player.finished() {
        if Instant::now() >= by {
            return false;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    true
}

impl Shell {
    /// Whether the music plays, or does so as soon as there is an output.
    pub(super) fn is_going(&self) -> bool {
        self.playing || self.gone.as_ref().is_some_and(|gone| gone.goes_on)
    }

    /// Say whether the music goes on once there is an output. False while
    /// there is one.
    pub(super) fn set_going(&mut self, on: bool) -> bool {
        let Some(gone) = &mut self.gone else { return false };
        gone.set_going(on, Instant::now());
        true
    }

    /// Headphones that are gone must not be followed by the speakers. On Linux
    /// the sound system itself tells of those, see `output_heard`: there an
    /// output only goes when that is started again, with the headphones in.
    fn stops_with_output(&self) -> bool {
        let place = self.equaliser.place.as_ref().filter(|_| !cfg!(target_os = "linux"));
        let ears = place.is_some_and(|place| place.kind == Kind::Headphones);
        ears && self.own.unplug_pauses
    }

    /// Whether the output that is open has stopped for good.
    pub(super) fn has_stopped(&self) -> bool {
        self.steps.are_stuck() || self.player.as_ref().is_some_and(Player::output_lost)
    }

    /// Before a song is put on in place of one that was stopped: the player
    /// waits for the output to let go of that one. An output that has stopped
    /// unnoticed, in a pause, never does.
    pub(super) fn look_if_read(&mut self) {
        if let Some(player) = self.player.as_ref().filter(|_| !self.has_stopped())
            && !is_read(player, Duration::from_millis(500))
        {
            self.steps.stop();
        }
    }

    /// The sound system hung up. While the music plays it shows whether that
    /// was the one it plays through.
    pub(super) fn sound_system_went(&mut self, cx: &mut Context<Self>) {
        if !self.playing && self.gone.is_none() {
            self.steps.stop();
            self.is_silenced(cx);
        }
    }

    /// Whether there is no output. Asked before each call that would wait for it.
    pub(super) fn is_silenced(&mut self, cx: &mut Context<Self>) -> bool {
        if self.gone.is_none() && self.has_stopped() {
            let scene = Scene {
                playing: self.playing,
                loading: self.loading,
                wanted: self.pending_seek,
                heard: self.player.as_ref().filter(|player| !player.finished()).map(Player::position),
                resume_at: self.resume_at,
                stops: self.stops_with_output(),
            };
            let (goes_on, at) = scene.left();
            log::warn!("the sound output is gone");
            self.wait_for_output(goes_on, at, cx);
        }
        self.gone.is_some()
    }

    /// Look after the output with every look at the music. False while there is none.
    pub(super) fn tend_output(&mut self, cx: &mut Context<Self>) -> bool {
        let moves = |player: &&Player| !player.waiting() && !player.finished() && !player.broken_off();
        let playing = self.player.as_ref().filter(|_| self.playing && !self.loading && self.gone.is_none());
        self.steps.look(playing.filter(moves).map(Player::position));
        // A song that has just joined on comes first: the place is its own.
        let joined = self.playing && self.gapless_queued && self.player.as_ref().is_some_and(|player| player.loaded() <= 1);
        if (joined && self.gone.is_none()) || !self.is_silenced(cx) {
            return true;
        }
        if let Some(gone) = self.gone.as_mut().filter(|gone| gone.is_due(Instant::now())) {
            gone.looking = true;
            let (player, by_system) = (self.player.take(), self.equaliser.place.is_some());
            let looked = cx.background_executor().spawn(async move { open(player, by_system) });
            cx.spawn(async move |this, cx| {
                let (player, opened) = looked.await;
                this.update(cx, |this, cx| this.output_looked_for(player, opened, cx)).ok();
            })
            .detach();
        }
        false
    }

    fn output_looked_for(&mut self, player: Option<Player>, opened: anyhow::Result<()>, cx: &mut Context<Self>) {
        self.player = player;
        self.steps = Steps::default();
        match opened {
            Ok(()) => {
                self.equip_player(cx);
                if self.gone.take().is_some_and(|gone| gone.goes_on) {
                    self.take_up(cx);
                }
            }
            Err(err) => {
                log::info!("still no sound output: {err:#}");
                if let Some(gone) = &mut self.gone {
                    gone.in_vain(Instant::now());
                }
            }
        }
        cx.notify();
    }

    /// Tell the player what is set: a new one knows nothing of it.
    pub(super) fn equip_player(&self, cx: &App) {
        self.apply_volume(single(self.volume.read(cx).value()));
        if let Some(player) = &self.player {
            player.set_effects(&self.settings.playback.effects);
            player.set_speed(self.settings.playback.speed, self.settings.playback.keep_pitch);
        }
    }

    /// Have the current song wait for an output, to go on `at` this second of
    /// it. What was lined up behind it is so again once it plays.
    pub(super) fn wait_for_output(&mut self, goes_on: bool, at: Option<u32>, cx: &mut Context<Self>) {
        if let Some(player) = &self.player {
            player.stop();
        }
        if self.playing
            && let Some(what) = self.listening.as_ref().map(|listening| listening.paused(true))
        {
            self.tell(what);
        }
        // A song that is being fetched is not to start.
        self.generation += 1;
        self.waiting = None;
        (self.playing, self.loading) = (false, false);
        (self.next_up, self.gapless_queued, self.lined_up) = (None, false, None);
        self.blend_next = None;
        self.put_at(at.unwrap_or(0));
        self.gone.get_or_insert_with(|| Gone::now(goes_on)).goes_on = goes_on;
        self.publish_media();
        cx.notify();
    }

    /// With no song in the player, have Play take the current one up here.
    pub(super) fn put_at(&mut self, secs: u32) {
        self.elapsed = secs;
        self.resume_at = Some(secs).filter(|at| *at > 0);
    }

    /// Go on with the current song where it was left, opened anew. Its
    /// listening goes on too, so that it does not count as played twice.
    pub(super) fn take_up(&mut self, cx: &mut Context<Self>) {
        let Some(track) = self.current().cloned() else { return };
        self.generation += 1;
        self.pending_seek = self.resume_at.take();
        match self.ready_audio(self.position) {
            Some((audio, song)) => {
                self.keep_hold(song);
                self.launch(audio, 0., cx);
            }
            None => self.fetch_current(track, cx),
        }
    }

    pub(super) fn output_notice(&self) -> Option<&'static str> {
        self.gone.as_ref()?.says()
    }

    pub(super) fn dismiss_output_notice(&mut self) {
        if let Some(gone) = &mut self.gone {
            gone.dismissed = true;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Duration, Gone, Instant, Scene, Steps};

    #[test]
    fn an_output_is_looked_for_less_and_less_often() {
        let mut now = Instant::now();
        let mut gone = Gone { next: now + super::rest(0), ..Gone::now(true) };
        let mut waited = Vec::new();
        for _ in 0..6 {
            let wait = gone.next - now;
            assert!(!gone.is_due(now) && gone.is_due(now + wait));
            waited.push(wait.as_millis());
            now += wait;
            gone.looking = true;
            assert!(!gone.is_due(now + Duration::from_secs(60)), "one look at a time");
            gone.in_vain(now);
        }
        assert_eq!(waited, [500, 1000, 2000, 5000, 5000, 5000]);
    }

    #[test]
    fn play_looks_at_once_and_pause_waits() {
        let now = Instant::now();
        let mut gone = Gone::at_start();
        assert!(!gone.goes_on && !gone.is_due(now));
        gone.set_going(true, now);
        assert!(gone.goes_on && gone.is_due(now));
        gone.in_vain(now);
        gone.set_going(false, now);
        assert!(!gone.goes_on && !gone.is_due(now));
    }

    #[test]
    fn it_is_said_once_and_not_of_an_output_that_is_back_at_once() {
        let mut gone = Gone::now(true);
        assert_eq!(gone.says(), None);
        gone.in_vain(Instant::now());
        assert!(gone.says().is_some());
        gone.dismissed = true;
        gone.in_vain(Instant::now());
        assert_eq!(gone.says(), None);
        assert!(Gone::at_start().says().is_some());
    }

    #[test]
    fn a_song_that_does_not_get_on_shows_an_output_that_stopped() {
        let secs = Duration::from_secs_f32;
        let mut steps = Steps::default();
        let looks = |steps: &mut Steps, at: Option<Duration>, many: u32| (0..many).for_each(|_| steps.look(at));
        (1..100).for_each(|n| steps.look(Some(secs(n as f32 / 10.))));
        assert!(!steps.are_stuck());
        // A pause, or a song that is waited for, is no standstill.
        looks(&mut steps, None, 100);
        assert!(!steps.are_stuck());
        looks(&mut steps, Some(secs(10.)), 19);
        steps.look(Some(secs(10.2)));
        looks(&mut steps, Some(secs(10.2)), 19);
        assert!(!steps.are_stuck(), "a hitch");
        steps.look(Some(secs(10.2)));
        assert!(steps.are_stuck());
        steps.look(Some(secs(10.3)));
        assert!(!steps.are_stuck(), "it was only late");
    }

    #[test]
    fn the_song_is_left_where_it_was() {
        let secs = Duration::from_secs_f32;
        let playing = Scene { playing: true, loading: false, wanted: None, heard: Some(secs(83.7)), resume_at: None, stops: false };
        assert_eq!(playing.left(), (true, Some(83)));
        assert_eq!(Scene { playing: false, ..playing }.left(), (false, Some(83)), "paused, it stays so");
        assert_eq!(Scene { stops: true, ..playing }.left(), (false, Some(83)), "the headphones went");
        // In a crossfade the player tells the place of the one that comes in.
        assert_eq!(Scene { heard: Some(secs(0.4)), ..playing }.left(), (true, None));
        // On its way, over whatever was heard before.
        let loading = Scene { playing: false, loading: true, wanted: Some(20), ..playing };
        assert_eq!(loading.left(), (true, Some(20)));
        // Not played yet since the app started.
        let untouched = Scene { playing: false, heard: None, resume_at: Some(41), ..playing };
        assert_eq!(untouched.left(), (false, Some(41)));
    }
}
