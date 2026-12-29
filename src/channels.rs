//! Gives every song the channels the output has, so that rodio has nothing
//! to convert: its own conversion keeps the first two channels and drops the
//! rest, and can read a song out of step. A song with more than two channels
//! is mixed down here, the centre and the surrounds into both sides.

use std::sync::Arc;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::player::Shared;

/// How far a mix is turned down to make room for its channels adding up.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MixLevel {
    /// Full level on every channel at once comes out at full volume, no more.
    #[default]
    Safe,
    /// As loud as before for channels that carry different sounds; the same
    /// sound in several of them can go over.
    Louder,
    /// Not turned down at all.
    Loudest,
}

/// How songs with more than two channels are mixed. Saved with the settings.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Surround {
    pub level: MixLevel,
    /// Mix the LFE channel in too.
    pub lfe: bool,
}

/// What is done to a song's channels on their way to the output's.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Plan {
    /// Each channel goes to its own: there are as many as the output has.
    AsIs,
    /// A mono song on the output's first two channels, the same on both.
    MonoOnBoth,
    /// A stereo song on the first two channels of more.
    FrontPair,
    /// Three to eight channels mixed down to two.
    ToStereo,
    /// Anything mixed down to an output's one channel.
    ToMono,
    /// More than eight channels have no layout: only the first two play.
    FirstTwo,
}

impl Plan {
    /// Whether channels are added together or left out, which changes the sound.
    pub fn mixes(self) -> bool {
        matches!(self, Self::ToStereo | Self::ToMono | Self::FirstTwo)
    }
}

/// What a song of `song` channels needs for an output of `output`.
pub fn plan(song: u16, output: u16) -> Plan {
    match (song, output) {
        _ if song == output => Plan::AsIs,
        (9.., _) => Plan::FirstTwo,
        (_, 1) => Plan::ToMono,
        (1, _) => Plan::MonoOnBoth,
        (2, _) => Plan::FrontPair,
        _ => Plan::ToStereo,
    }
}

/// How many of the output's channels carry a song of `song` channels.
pub fn carrying(song: u16, output: u16) -> u16 {
    if song == output { output } else { output.min(2) }
}

/// What a channel is, in the layouts FLAC and Vorbis give each channel count.
#[derive(Clone, Copy)]
enum Place {
    Left,
    Right,
    Centre,
    Lfe,
    BackCentre,
    /// At the back or the side, on the left.
    SurroundLeft,
    SurroundRight,
}

/// The layout of a song with this many channels, where there is one to mix.
fn places(channels: u16) -> Option<&'static [Place]> {
    use Place::*;
    Some(match channels {
        3 => &[Left, Right, Centre],
        4 => &[Left, Right, SurroundLeft, SurroundRight],
        5 => &[Left, Right, Centre, SurroundLeft, SurroundRight],
        6 => &[Left, Right, Centre, Lfe, SurroundLeft, SurroundRight],
        7 => &[Left, Right, Centre, Lfe, BackCentre, SurroundLeft, SurroundRight],
        8 => &[Left, Right, Centre, Lfe, SurroundLeft, SurroundRight, SurroundLeft, SurroundRight],
        _ => return None,
    })
}

/// Rounding while a frame is added up must not carry a Safe mix over full
/// volume, so it is turned down by this much more: 0.00003 dB.
const SAFE: f64 = 1. - 4e-6;

/// The song as two sides: what the left and the right take of each channel.
fn sides(song: u16, surround: Surround) -> [Vec<f32>; 2] {
    let Some(places) = places(song) else {
        // A mono song is the same on both sides. Of anything else that has no
        // layout, only the first two channels are known for what they are.
        let (mut left, mut right) = (vec![0.; song as usize], vec![0.; song as usize]);
        left[0] = 1.;
        right[usize::from(song > 1)] = 1.;
        return [left, right];
    };
    // The centre and the surrounds 3 dB down, as broadcasters mix them (ITU-R BS.775).
    let part = std::f64::consts::FRAC_1_SQRT_2;
    let lfe = if surround.lfe { 0.5 } else { 0. };
    let (left, right): (Vec<f64>, Vec<f64>) = places
        .iter()
        .map(|place| match place {
            Place::Left => (1., 0.),
            Place::Right => (0., 1.),
            Place::Centre => (part, part),
            Place::Lfe => (lfe, lfe),
            Place::BackCentre => (0.5, 0.5),
            Place::SurroundLeft => (part, 0.),
            Place::SurroundRight => (0., part),
        })
        .unzip();
    let most = |of: fn(&[f64]) -> f64| of(&left).max(of(&right));
    let room = match surround.level {
        MixLevel::Safe => SAFE / most(|side| side.iter().sum()),
        MixLevel::Louder => 1. / most(|side| side.iter().map(|share| share * share).sum::<f64>().sqrt()),
        MixLevel::Loudest => 1.,
    };
    [left, right].map(|side| side.iter().map(|share| (share * room) as f32).collect())
}

/// What each of the output's channels takes of each of the song's: `output`
/// rows of `song` shares.
fn shares(song: u16, output: u16, surround: Surround) -> Vec<f32> {
    let (from, to) = (song as usize, output as usize);
    let mut shares = vec![0.; from * to];
    if from == to {
        for channel in 0..from {
            shares[channel * from + channel] = 1.;
        }
        return shares;
    }
    let [left, right] = sides(song, surround);
    if to == 1 {
        for (share, (left, right)) in shares.iter_mut().zip(left.iter().zip(&right)) {
            *share = (left + right) / 2.;
        }
    } else {
        // Which of the output's channels is which speaker is not known past
        // the first two, so the others stay silent.
        shares[..from].copy_from_slice(&left);
        shares[from..2 * from].copy_from_slice(&right);
    }
    shares
}

/// How one of the output's channels is made.
#[derive(Clone, Copy, PartialEq)]
enum Route {
    Silent,
    /// One of the song's channels as it is, so that it stays bit for bit.
    Copy(usize),
    /// Several added up by their shares.
    Mix,
}

fn routes(shares: &[f32], from: usize) -> Vec<Route> {
    shares
        .chunks(from)
        .map(|row| {
            let mut used = row.iter().enumerate().filter(|(_, share)| **share != 0.);
            match (used.next(), used.next()) {
                (None, _) => Route::Silent,
                (Some((channel, share)), None) if *share == 1. => Route::Copy(channel),
                _ => Route::Mix,
            }
        })
        .collect()
}

/// How long a change of the mix's settings takes, in seconds.
const GLIDE: f32 = 0.05;

/// A source in the output's channel count, whatever its own. It comes after
/// the resampler, which so converts a mono song once and still sees the song
/// as decoded, and before the limiter, since a mix is where sound can go over.
pub struct Fit<S> {
    source: S,
    /// The output's channel count.
    to: usize,
    shared: Arc<Shared>,
    seen: u64,
    surround: Surround,
    /// The channel count the shares are for; 0 before the first frame.
    from: usize,
    /// What each of the output's channels takes of each of the song's just
    /// now, where that is heading after a change of setting, and how many
    /// frames it still takes to get there.
    shares: Vec<f32>,
    goal: Vec<f32>,
    left: u32,
    routes: Vec<Route>,
    /// One frame as it was read, the frame made of it, and how much of that
    /// has been given.
    read: Vec<f32>,
    frame: Vec<f32>,
    given: usize,
}

impl<S: rodio::Source> Fit<S> {
    pub fn new(source: S, to: rodio::ChannelCount, shared: Arc<Shared>) -> Self {
        let mut seen = u64::MAX;
        let surround = shared.newer(&mut seen).unwrap_or_default().surround;
        Self {
            source,
            to: to.get() as usize,
            shared,
            seen,
            surround,
            from: 0,
            shares: Vec::new(),
            goal: Vec::new(),
            left: 0,
            routes: Vec::new(),
            read: Vec::new(),
            frame: Vec::new(),
            given: 0,
        }
    }

    /// Read the next frame and make the output's of it. False at the end.
    fn fill(&mut self) -> bool {
        // Asked first: with a frame's last sample the source may already tell of the next.
        let from = self.source.channels().get() as usize;
        self.read.clear();
        for _ in 0..from {
            match self.source.next() {
                Some(sample) => self.read.push(sample),
                None if self.read.is_empty() => return false,
                None => self.read.push(0.),
            }
        }

        // Pick up changed settings; never wait for the UI thread to finish writing them.
        let surround = self.shared.newer(&mut self.seen).map_or(self.surround, |effects| effects.surround);
        if from != self.from {
            // Another layout begins as it is set; only a change of setting glides.
            self.from = from;
            self.surround = surround;
            self.goal = shares(from as u16, self.to as u16, surround);
            self.shares.clone_from(&self.goal);
            self.left = 0;
            self.routes = routes(&self.goal, from);
        } else if surround != self.surround {
            self.surround = surround;
            self.goal = shares(from as u16, self.to as u16, surround);
            self.left = (GLIDE * self.source.sample_rate().get() as f32).round().max(1.) as u32;
            self.routes = routes(&self.goal, from);
        }
        if self.left > 0 {
            for (share, goal) in self.shares.iter_mut().zip(&self.goal) {
                *share += (goal - *share) / self.left as f32;
            }
            self.left -= 1;
            if self.left == 0 {
                self.shares.clone_from(&self.goal);
            }
        }

        for (row, route) in self.shares.chunks(from).zip(&self.routes) {
            self.frame.push(match route {
                Route::Silent => 0.,
                Route::Copy(channel) => self.read[*channel],
                Route::Mix => row.iter().zip(&self.read).map(|(share, sample)| share * sample).sum(),
            });
        }
        true
    }
}

impl<S: rodio::Source> Iterator for Fit<S> {
    type Item = rodio::Sample;

    fn next(&mut self) -> Option<Self::Item> {
        if self.frame.is_empty() && !self.fill() {
            return None;
        }
        let sample = self.frame[self.given];
        self.given += 1;
        if self.given == self.frame.len() {
            self.frame.clear();
            self.given = 0;
        }
        Some(sample)
    }
}

impl<S: rodio::Source> rodio::Source for Fit<S> {
    /// The source's span in frames of the output's, and what is left of the
    /// frame in hand, so that a span ends where a frame does.
    fn current_span_len(&self) -> Option<usize> {
        let waiting = self.frame.len().saturating_sub(self.given);
        let from = self.source.channels().get() as usize;
        let frames = self.source.current_span_len()?.div_ceil(from);
        // No longer than rodio reads before it looks again.
        let most = (crate::resample::LONGEST_SPAN / self.to).max(1) - usize::from(waiting > 0);
        Some(frames.min(most) * self.to + waiting)
    }

    fn channels(&self) -> rodio::ChannelCount {
        rodio::ChannelCount::new(self.to as u16).unwrap_or(self.source.channels())
    }

    fn sample_rate(&self) -> rodio::SampleRate {
        self.source.sample_rate()
    }

    fn total_duration(&self) -> Option<Duration> {
        self.source.total_duration()
    }

    fn try_seek(&mut self, pos: Duration) -> Result<(), rodio::source::SeekError> {
        self.source.try_seek(pos)?;
        // rodio may seek in the middle of a frame. What is left of it goes, but
        // `given` stays, so that the next sample is for the channel whose turn it is.
        self.frame.clear();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::limiter::{Held, Limit};
    use crate::player::Effects;
    use rodio::Source as _;
    use rodio::buffer::SamplesBuffer;
    use std::num::NonZero;

    const RATE: u32 = 48_000;
    /// The share of a centre or a surround: 3 dB down.
    const G: f32 = std::f32::consts::FRAC_1_SQRT_2;

    fn buffer(channels: u16, samples: Vec<f32>) -> SamplesBuffer {
        SamplesBuffer::new(NonZero::new(channels).unwrap(), NonZero::new(RATE).unwrap(), samples)
    }

    fn told(surround: Surround) -> Arc<Shared> {
        let shared = Arc::new(Shared::default());
        shared.set(&Effects { surround, ..Effects::default() });
        shared
    }

    fn fit<S: rodio::Source>(source: S, to: u16, surround: Surround) -> Fit<S> {
        Fit::new(source, NonZero::new(to).unwrap(), told(surround))
    }

    fn of(level: MixLevel) -> Surround {
        Surround { level, lfe: false }
    }

    /// Noise with values of its own for every sample, never over 0.5.
    fn noise(samples: usize) -> Vec<f32> {
        let mut state = 7u32;
        (0..samples)
            .map(|_| {
                state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                (state >> 8) as f32 / (1 << 24) as f32 - 0.5
            })
            .collect()
    }

    fn bits(samples: &[f32]) -> Vec<u32> {
        samples.iter().map(|sample| sample.to_bits()).collect()
    }

    /// What each of the output's channels takes of each of the song's: one
    /// frame out for each channel in turn at full level and the others silent.
    fn shares(song: u16, to: u16, surround: Surround) -> Vec<Vec<f32>> {
        let n = song as usize;
        let frames: Vec<f32> = (0..n).flat_map(|loud| (0..n).map(move |i| if i == loud { 1. } else { 0. })).collect();
        let out: Vec<f32> = fit(buffer(song, frames), to, surround).collect();
        assert_eq!(out.len(), n * to as usize, "{song} channels to {to}");
        // Turned round: a row for each of the output's channels.
        (0..to as usize).map(|side| out.chunks(to as usize).map(|frame| frame[side]).collect()).collect()
    }

    fn assert_close(got: &[f32], wanted: &[f32], what: &str) {
        assert_eq!(got.len(), wanted.len(), "{what}: {got:?}");
        for (a, b) in got.iter().zip(wanted) {
            assert!((a - b).abs() < 2e-5, "{what}: {got:?}, not {wanted:?}");
        }
    }

    /// Both sides of a mix at `Loudest`, to be compared with `wanted` turned down by `room`.
    fn assert_mix(song: u16, surround: Surround, room: f32, wanted: [&[f32]; 2]) {
        let got = shares(song, 2, surround);
        for (side, wanted) in wanted.into_iter().enumerate() {
            let wanted: Vec<f32> = wanted.iter().map(|share| share * room).collect();
            assert_close(&got[side], &wanted, &format!("{song} channels, side {side}, {surround:?}"));
        }
    }

    #[test]
    fn each_layout_has_its_plan() {
        assert_eq!(plan(2, 2), Plan::AsIs);
        assert_eq!(plan(1, 1), Plan::AsIs);
        assert_eq!(plan(6, 6), Plan::AsIs);
        assert_eq!(plan(12, 12), Plan::AsIs);
        assert_eq!(plan(1, 2), Plan::MonoOnBoth);
        assert_eq!(plan(1, 6), Plan::MonoOnBoth);
        assert_eq!(plan(2, 6), Plan::FrontPair);
        for song in 3..=8 {
            assert_eq!(plan(song, 2), Plan::ToStereo, "{song}");
        }
        assert_eq!(plan(6, 8), Plan::ToStereo);
        assert_eq!(plan(8, 6), Plan::ToStereo);
        assert_eq!(plan(2, 1), Plan::ToMono);
        assert_eq!(plan(6, 1), Plan::ToMono);
        assert_eq!(plan(9, 2), Plan::FirstTwo);
        assert_eq!(plan(12, 1), Plan::FirstTwo);
        assert_eq!(plan(12, 6), Plan::FirstTwo);

        let mixing: Vec<Plan> =
            [Plan::AsIs, Plan::MonoOnBoth, Plan::FrontPair, Plan::ToStereo, Plan::ToMono, Plan::FirstTwo]
                .into_iter()
                .filter(|plan| plan.mixes())
                .collect();
        assert_eq!(mixing, [Plan::ToStereo, Plan::ToMono, Plan::FirstTwo]);
    }

    #[test]
    fn the_copy_for_the_visualiser_knows_which_channels_carry_the_song() {
        assert_eq!(carrying(2, 2), 2);
        assert_eq!(carrying(1, 2), 2);
        assert_eq!(carrying(6, 2), 2);
        assert_eq!(carrying(6, 6), 6);
        assert_eq!(carrying(2, 6), 2);
        assert_eq!(carrying(1, 6), 2);
        assert_eq!(carrying(8, 6), 2);
        assert_eq!(carrying(2, 1), 1);
        assert_eq!(carrying(1, 1), 1);
    }

    #[test]
    fn the_outputs_channels_are_reported_from_the_start() {
        for (song, to) in [(1, 2), (2, 2), (6, 2), (2, 6), (6, 1)] {
            let mut fitted = fit(buffer(song, noise(song as usize * 100)), to, Surround::default());
            assert_eq!(fitted.channels().get(), to, "{song} to {to}, before the first sample");
            assert_eq!(fitted.sample_rate().get(), RATE);
            fitted.next();
            assert_eq!(fitted.channels().get(), to, "{song} to {to}");
            assert_eq!(fitted.count(), 100 * to as usize - 1, "{song} to {to}: as many frames out as in");
        }
    }

    #[test]
    fn a_song_with_the_outputs_channels_comes_out_bit_for_bit() {
        for channels in [1, 2, 6, 12] {
            let song = noise(channels as usize * 500);
            let out: Vec<f32> = fit(buffer(channels, song.clone()), channels, of(MixLevel::Loudest)).collect();
            assert!(bits(&out) == bits(&song), "{channels} channels");
        }
        // Negative nothing stays what it is.
        let out: Vec<f32> = fit(buffer(2, vec![-0., 0., -0., -0.]), 2, Surround::default()).collect();
        assert_eq!(bits(&out), bits(&[-0., 0., -0., -0.]));
    }

    #[test]
    fn a_mono_song_goes_to_both_sides_untouched() {
        let song = noise(500);
        let out: Vec<f32> = fit(buffer(1, song.clone()), 2, Surround::default()).collect();
        let both: Vec<f32> = song.iter().flat_map(|sample| [*sample; 2]).collect();
        assert!(bits(&out) == bits(&both));
        // On more than two, the others are silent.
        let out: Vec<f32> = fit(buffer(1, song.clone()), 6, Surround::default()).collect();
        let wanted: Vec<f32> = song.iter().flat_map(|x| [*x, *x, 0., 0., 0., 0.]).collect();
        assert!(bits(&out) == bits(&wanted));
    }

    #[test]
    fn a_stereo_song_takes_the_front_pair_of_more() {
        let song = noise(1_000);
        let out: Vec<f32> = fit(buffer(2, song.clone()), 6, Surround::default()).collect();
        let wanted: Vec<f32> = song.chunks(2).flat_map(|f| [f[0], f[1], 0., 0., 0., 0.]).collect();
        assert!(bits(&out) == bits(&wanted));
    }

    #[test]
    fn each_side_takes_its_front_the_centre_and_its_surrounds() {
        let loudest = of(MixLevel::Loudest);
        assert_mix(3, loudest, 1., [&[1., 0., G], &[0., 1., G]]);
        assert_mix(4, loudest, 1., [&[1., 0., G, 0.], &[0., 1., 0., G]]);
        assert_mix(5, loudest, 1., [&[1., 0., G, G, 0.], &[0., 1., G, 0., G]]);
        assert_mix(6, loudest, 1., [&[1., 0., G, 0., G, 0.], &[0., 1., G, 0., 0., G]]);
        assert_mix(7, loudest, 1., [&[1., 0., G, 0., 0.5, G, 0.], &[0., 1., G, 0., 0.5, 0., G]]);
        assert_mix(8, loudest, 1., [&[1., 0., G, 0., G, 0., G, 0.], &[0., 1., G, 0., 0., G, 0., G]]);
    }

    #[test]
    fn the_lfe_is_left_out_unless_asked_for() {
        let with = Surround { level: MixLevel::Loudest, lfe: true };
        assert_mix(6, with, 1., [&[1., 0., G, 0.5, G, 0.], &[0., 1., G, 0.5, 0., G]]);
        assert_mix(7, with, 1., [&[1., 0., G, 0.5, 0.5, G, 0.], &[0., 1., G, 0.5, 0.5, 0., G]]);
        assert_mix(8, with, 1., [&[1., 0., G, 0.5, G, 0., G, 0.], &[0., 1., G, 0.5, 0., G, 0., G]]);
        // Layouts without one are as they were.
        assert_mix(5, with, 1., [&[1., 0., G, G, 0.], &[0., 1., G, 0., G]]);
    }

    /// Decibels as a share.
    fn down(db: f32) -> f32 {
        10f32.powf(-db / 20.)
    }

    #[test]
    fn the_mix_level_makes_room() {
        let six: [&[f32]; 2] = [&[1., 0., G, 0., G, 0.], &[0., 1., G, 0., 0., G]];
        // Safe by the sum of the shares, Louder by the root of the sum of their squares.
        assert_mix(6, of(MixLevel::Safe), 1. / (1. + 2. * G), six);
        assert_mix(6, of(MixLevel::Louder), G, six);
        assert_mix(6, Surround::default(), 1. / (1. + 2. * G), six);
        // The figures the design gives, in decibels down.
        for (song, safe, louder) in [(3, 4.6, 1.8), (4, 4.6, 1.8), (5, 7.7, 3.0), (6, 7.7, 3.0), (7, 9.3, 3.5), (8, 9.9, 4.0)]
        {
            for (level, db) in [(MixLevel::Safe, safe), (MixLevel::Louder, louder), (MixLevel::Loudest, 0.)] {
                let front = shares(song, 2, of(level))[0][0];
                assert!((front - down(db)).abs() < 0.005, "{song} channels, {level:?}: {front}, not {db} dB down");
            }
        }
        let with = |level| Surround { level, lfe: true };
        assert!((shares(6, 2, with(MixLevel::Safe))[0][0] - down(9.3)).abs() < 0.005);
        assert!((shares(6, 2, with(MixLevel::Louder))[0][0] - down(3.5)).abs() < 0.005);
    }

    #[test]
    fn a_safe_mix_never_goes_over_full_volume() {
        for song in 3..=8u16 {
            for lfe in [false, true] {
                for to in [1, 2] {
                    // Every channel at full level, the same way. Half a second in
                    // all, so that the limiter's figure still tells of all of it.
                    let quarter = song as usize * RATE as usize / 4;
                    let full: Vec<f32> = [1f32, -1.].iter().flat_map(|x| vec![*x; quarter]).collect();
                    let held: Arc<Held> = Arc::default();
                    let surround = Surround { level: MixLevel::Safe, lfe };
                    let out: Vec<f32> = Limit::new(fit(buffer(song, full), to, surround), held.clone()).collect();
                    let loudest = out.iter().fold(0f32, |m, x| m.max(x.abs()));
                    assert!(loudest <= 1., "{song} channels, LFE {lfe}, to {to}: {loudest}");
                    assert!(loudest > 0.9999, "{song} channels, LFE {lfe}, to {to}: no more room than it takes, {loudest}");
                    assert_eq!(held.db(), 0., "{song} channels, LFE {lfe}, to {to}: the limiter stays idle");
                }
            }
        }
    }

    #[test]
    fn the_other_levels_can_go_over() {
        let full = || buffer(6, vec![1.; 6 * 100]);
        let out: Vec<f32> = fit(full(), 2, of(MixLevel::Louder)).collect();
        assert!(out.iter().all(|x| (x - (G + 1.)).abs() < 1e-5), "{}", out[0]);
        let out: Vec<f32> = fit(full(), 2, of(MixLevel::Loudest)).collect();
        assert!(out.iter().all(|x| (x - (1. + 2. * G)).abs() < 1e-5), "{}", out[0]);
    }

    #[test]
    fn more_than_eight_channels_play_their_first_two() {
        let song = noise(12 * 300);
        let out: Vec<f32> = fit(buffer(12, song.clone()), 2, Surround::default()).collect();
        let wanted: Vec<f32> = song.chunks(12).flat_map(|frame| [frame[0], frame[1]]).collect();
        assert!(bits(&out) == bits(&wanted));
    }

    #[test]
    fn a_mono_output_takes_the_mean_of_both_sides() {
        assert_close(&shares(2, 1, Surround::default())[0], &[0.5, 0.5], "stereo");
        let room = 1. / (1. + 2. * G);
        let wanted: Vec<f32> = [0.5, 0.5, G, 0., G / 2., G / 2.].iter().map(|share| share * room).collect();
        assert_close(&shares(6, 1, Surround::default())[0], &wanted, "5.1");
        assert_close(&shares(12, 1, Surround::default())[0][..3], &[0.5, 0.5, 0.], "twelve channels");
    }

    #[test]
    fn a_surround_song_on_another_surround_output_plays_as_stereo_in_front() {
        let room = 1. / (1. + 2. * G);
        let got = shares(6, 8, Surround::default());
        assert_close(&got[0], &[1., 0., G, 0., G, 0.].map(|share| share * room), "left");
        assert_close(&got[1], &[0., 1., G, 0., 0., G].map(|share| share * room), "right");
        for silent in &got[2..] {
            assert_eq!(bits(silent), bits(&[0.; 6]));
        }
    }

    /// A six-channel song whose left side is always above nothing and whose right is below.
    fn sides() -> SamplesBuffer {
        buffer(6, (0..RATE).flat_map(|_| [0.5, -0.5, 0.1, 0., 0.2, -0.3]).collect())
    }

    /// rodio seeks between any two samples, so the next one must be for the channel whose turn it is.
    #[test]
    fn a_seek_in_mid_frame_keeps_left_and_right() {
        for level in [MixLevel::Safe, MixLevel::Loudest] {
            let mut fitted = fit(sides(), 2, of(level));
            let mut out: Vec<f32> = fitted.by_ref().take(3).collect();
            fitted.try_seek(Duration::from_millis(500)).unwrap();
            out.extend(fitted.take(2_000));
            assert_eq!(out.len(), 2_003);
            for (i, sample) in out.iter().enumerate() {
                assert_eq!(*sample > 0., i % 2 == 0, "sample {i} is {sample}");
            }
        }
        // And a mono song put on both sides goes on with a whole frame of its own.
        let ramp: Vec<f32> = (0..RATE).map(|i| i as f32 / RATE as f32).collect();
        let mut fitted = fit(buffer(1, ramp), 2, Surround::default());
        assert_eq!(fitted.by_ref().take(3).count(), 3);
        fitted.try_seek(Duration::from_millis(500)).unwrap();
        let out: Vec<f32> = fitted.take(5).collect();
        assert_eq!(out[0], 0.5, "the right of the frame sought to");
        assert!(out[1] == out[2] && out[3] == out[4] && out[1] > out[0] && out[3] > out[1], "{out:?}");
    }

    #[test]
    fn spans_end_on_whole_frames() {
        for (song, to) in [(1, 2), (2, 2), (6, 2), (2, 6), (6, 1)] {
            let mut fitted = fit(buffer(song, noise(song as usize * 1_000)), to, Surround::default());
            let (to, mut samples) = (to as usize, 0);
            loop {
                let span = fitted.current_span_len().unwrap();
                // Asked in the middle of a frame too, it ends where a frame does.
                assert_eq!((samples + span) % to, 0, "{song} to {to}: {span} after {samples}");
                assert!(span <= 32_768, "{span}");
                assert_eq!(span == 0, fitted.is_exhausted());
                if fitted.next().is_none() {
                    assert_eq!(span, 0);
                    break;
                }
                assert!(span > 0);
                samples += 1;
            }
            assert_eq!(samples, 1_000 * to, "{song} to {to}");
        }
    }

    /// A span no longer than rodio reads at a time, cut to whole frames.
    #[test]
    fn a_long_span_is_cut_to_whole_frames() {
        let fitted = fit(buffer(1, vec![0.25; 100_000]), 6, Surround::default());
        assert_eq!(fitted.current_span_len(), Some(32_766));
    }

    /// Spans one after another, each with channels of its own.
    struct Spans(Vec<SamplesBuffer>);

    impl Iterator for Spans {
        type Item = f32;

        fn next(&mut self) -> Option<f32> {
            let sample = self.0[0].next();
            // Tells of the next span as soon as this one is used up, as the resampler does.
            if self.0.len() > 1 && self.0[0].len() == 0 {
                self.0.remove(0);
            }
            sample
        }
    }

    impl rodio::Source for Spans {
        fn current_span_len(&self) -> Option<usize> {
            Some(self.0[0].len())
        }
        fn channels(&self) -> rodio::ChannelCount {
            self.0[0].channels()
        }
        fn sample_rate(&self) -> rodio::SampleRate {
            self.0[0].sample_rate()
        }
        fn total_duration(&self) -> Option<Duration> {
            None
        }
    }

    #[test]
    fn a_change_of_channels_midway_plays_on() {
        let mono = || buffer(1, vec![0.1; 50]);
        let stereo = buffer(2, (0..50).flat_map(|_| [0.25, -0.25]).collect());
        let six = buffer(6, (0..50).flat_map(|_| [0.5, -0.5, 0., 0., 0., 0.]).collect());
        let mut fitted = fit(Spans(vec![mono(), stereo, six, mono()]), 2, of(MixLevel::Loudest));
        let mut out = Vec::new();
        while let Some(span) = fitted.current_span_len().filter(|span| *span > 0) {
            assert_eq!(span % 2, 0);
            assert_eq!(fitted.channels().get(), 2);
            out.extend(fitted.by_ref().take(span));
        }
        let wanted: Vec<f32> = [[0.1, 0.1], [0.25, -0.25], [0.5, -0.5], [0.1, 0.1]]
            .iter()
            .flat_map(|frame| frame.repeat(50))
            .collect();
        assert_eq!(out, wanted);
    }

    #[test]
    fn a_song_that_ends_in_mid_frame_ends_on_a_whole_one() {
        let out: Vec<f32> = fit(buffer(2, vec![0.25, -0.25, 0.5]), 2, Surround::default()).collect();
        assert_eq!(out, [0.25, -0.25, 0.5, 0.]);
        assert!(fit(buffer(6, Vec::new()), 2, Surround::default()).next().is_none());
    }

    /// Half a second of a 5.1 song with every channel at a steady 0.2.
    fn steady() -> SamplesBuffer {
        buffer(6, vec![0.2; 6 * RATE as usize / 2])
    }

    #[test]
    fn a_change_of_mix_level_glides() {
        let shared = told(of(MixLevel::Safe));
        let mut fitted = Fit::new(steady(), NonZero::new(2).unwrap(), shared.clone());
        let (safe, loudest) = (0.2, 0.2 * (1. + 2. * G));
        let mut out: Vec<f32> = fitted.by_ref().take(9_600).collect();
        assert!(out.iter().all(|x| (x - safe).abs() < 1e-5), "{}", out[0]);
        shared.set(&Effects { surround: of(MixLevel::Loudest), ..Effects::default() });
        let change = out.len();
        out.extend(fitted);
        // Part of the way after 25 ms, all of it after 50, and no jump on the way.
        let at = |ms: usize| out[change + RATE as usize * ms / 1_000 * 2];
        assert!((safe + 0.05..loudest - 0.05).contains(&at(25)), "{}", at(25));
        assert!((at(50) - loudest).abs() < 1e-5, "{}", at(50));
        assert!((out[out.len() - 1] - loudest).abs() < 1e-5);
        let step = out.chunks(2).map(|frame| frame[0]).collect::<Vec<_>>().windows(2).fold(0f32, |m, w| m.max((w[1] - w[0]).abs()));
        assert!(step < 0.001, "{step}");
        // Both sides move together.
        assert!(out.chunks(2).all(|frame| frame[0] == frame[1]));
    }

    #[test]
    fn a_song_starts_at_the_mix_level_set() {
        let mut fitted = fit(steady(), 2, of(MixLevel::Loudest));
        assert!((fitted.next().unwrap() - 0.2 * (1. + 2. * G)).abs() < 1e-5);
    }

    #[test]
    fn settings_from_before_load_safe_and_without_the_lfe() {
        let effects: Effects = serde_json::from_str(r#"{"eq_on":true}"#).unwrap();
        assert_eq!(effects.surround, Surround { level: MixLevel::Safe, lfe: false });
        let effects: Effects = serde_json::from_str(r#"{"surround":{"level":"louder","lfe":true}}"#).unwrap();
        assert_eq!(effects.surround, Surround { level: MixLevel::Louder, lfe: true });
        assert_eq!(serde_json::to_string(&of(MixLevel::Loudest)).unwrap(), r#"{"level":"loudest","lfe":false}"#);
    }
}
