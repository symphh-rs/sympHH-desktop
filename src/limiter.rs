//! Keeps what sympHH hands on within full volume. The limiter turns the sound
//! down only where it would go over, so that loud passages are not cut flat.

use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

/// Decibels the limiter is holding back just now; 0.0 while it is idle.
/// The audio thread writes it and the interface reads it.
#[derive(Default)]
pub struct Held(AtomicU32);

impl Held {
    pub fn db(&self) -> f32 {
        f32::from_bits(self.0.load(Ordering::Relaxed))
    }

    fn set(&self, gain: f32) {
        let db = if gain < 1. { -20. * gain.log10() } else { 0. };
        self.0.store(db.to_bits(), Ordering::Relaxed);
    }
}

/// Seconds the limiter takes to let go after a loud passage.
pub const RELEASE: f32 = 0.2;

/// A source turned down, one gain for all its channels, only where it would
/// go over full volume. It comes after the resampler, whose overshoots it
/// catches, and before the deck's fade, which it would undo.
pub struct Limit<S> {
    source: S,
    held: Arc<Held>,
    /// The gain right now; exactly 1.0 while idle.
    gain: f32,
    /// What the gain climbs by each frame while it lets go.
    step: f32,
    /// Frames left until the gain is back at 1.0. Counted, so that it gets
    /// there even when a step is too small to change the gain.
    left: u32,
    /// One limited frame waiting to be handed out, and how much of it has been.
    frame: Vec<f32>,
    given: usize,
}

impl<S: rodio::Source> Limit<S> {
    pub fn new(source: S, held: Arc<Held>) -> Self {
        held.set(1.);
        Self { source, held, gain: 1., step: 0., left: 0, frame: Vec::new(), given: 0 }
    }

    /// Back to idle, holding nothing back.
    fn reset(&mut self) {
        self.gain = 1.;
        self.left = 0;
        self.held.set(1.);
    }

    /// Read and limit the next frame (one sample per channel). False at the end.
    fn fill(&mut self) -> bool {
        let channels = self.source.channels().get();
        for _ in 0..channels {
            match self.source.next() {
                Some(sample) => self.frame.push(sample),
                None if self.frame.is_empty() => {
                    self.reset();
                    return false;
                }
                None => self.frame.push(0.),
            }
        }
        // Zero, but for a seek that came in the middle of a frame.
        self.given %= channels as usize;

        if self.left > 0 {
            self.left -= 1;
            self.gain = 1. - self.step * self.left as f32;
        }
        let peak = self.frame.iter().filter(|x| x.is_finite()).fold(0f32, |peak, x| peak.max(x.abs()));
        if peak * self.gain > 1. {
            self.gain = 1. / peak;
            self.left = (RELEASE * self.source.sample_rate().get() as f32).round().max(1.) as u32;
            self.step = (1. - self.gain) / self.left as f32;
        }
        self.held.set(self.gain);

        for sample in &mut self.frame {
            if !sample.is_finite() {
                *sample = 0.;
            } else if self.gain < 1. {
                // The clamp is for rounding only: `x * (1.0 / x)` can come out just over 1.0.
                *sample = (*sample * self.gain).clamp(-1., 1.);
            }
        }
        true
    }
}

impl<S: rodio::Source> Iterator for Limit<S> {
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

impl<S: rodio::Source> rodio::Source for Limit<S> {
    fn current_span_len(&self) -> Option<usize> {
        self.source.current_span_len()
    }

    fn channels(&self) -> rodio::ChannelCount {
        self.source.channels()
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
        self.reset();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rodio::Source as _;
    use rodio::buffer::SamplesBuffer;
    use std::num::NonZero;

    const RATE: u32 = 44_100;

    fn buffer(channels: u16, samples: Vec<f32>) -> SamplesBuffer {
        SamplesBuffer::new(NonZero::new(channels).unwrap(), NonZero::new(RATE).unwrap(), samples)
    }

    /// A tone, the same on every channel.
    fn tone(hz: f32, amplitude: f32, channels: u16, secs: f32) -> SamplesBuffer {
        let samples = (0..(secs * RATE as f32).round() as u32)
            .flat_map(|i| {
                let value = amplitude * (2. * std::f32::consts::PI * hz * i as f32 / RATE as f32).sin();
                std::iter::repeat_n(value, channels as usize)
            })
            .collect();
        buffer(channels, samples)
    }

    fn limit(source: SamplesBuffer) -> (Vec<f32>, Arc<Held>) {
        let held = Arc::new(Held::default());
        (Limit::new(source, held.clone()).collect(), held)
    }

    #[test]
    fn nothing_over_full_volume_comes_out() {
        for channels in [2, 6] {
            let (out, _) = limit(tone(1000., 2., channels, 1.));
            assert_eq!(out.len(), (RATE * channels as u32) as usize);
            assert!(out.iter().all(|x| x.abs() <= 1.), "{channels} channels");
            let peak = out[out.len() / 2..].iter().fold(0f32, |peak, x| peak.max(x.abs()));
            assert!(peak >= 0.99, "{channels} channels: {peak}");
            for frame in out.chunks(channels as usize) {
                assert!(frame.iter().all(|x| *x == frame[0]), "one gain for the whole frame: {frame:?}");
            }
        }
    }

    /// The loudest channel sets the gain for all of them, so the stereo image stays put.
    #[test]
    fn a_loud_channel_turns_the_quiet_one_down_with_it() {
        let (out, _) = limit(buffer(2, vec![2., 0.5, -2., -0.5]));
        assert_eq!(out, [1., 0.25, -1., -0.25]);
    }

    #[test]
    fn sound_under_full_volume_is_untouched() {
        let mut input: Vec<f32> = tone(1000., 0.9, 1, 1.).collect();
        input.extend([1., -1.]);
        input.extend(tone(1000., 0.9, 1, 0.1));
        let (out, held) = limit(buffer(1, input.clone()));
        let bits = |samples: &[f32]| samples.iter().map(|x| x.to_bits()).collect::<Vec<_>>();
        assert_eq!(bits(&out), bits(&input));
        assert_eq!(held.db(), 0.);
    }

    #[test]
    fn lets_go_after_a_loud_passage() {
        let mut input: Vec<f32> = tone(1000., 2., 1, 0.1).collect();
        input.extend(tone(1000., 0.5, 1, 1.));
        let held = Arc::new(Held::default());
        let mut limited = Limit::new(buffer(1, input.clone()), held.clone());
        limited.by_ref().take(4_410).for_each(drop);
        assert!((5.5..6.5).contains(&held.db()), "{}", held.db());
        let out: Vec<f32> = limited.collect();
        let tail = |samples: &[f32]| samples[samples.len() - 4_410..].iter().map(|x| x.to_bits()).collect::<Vec<_>>();
        assert_eq!(tail(&out), tail(&input));
        assert_eq!(held.db(), 0.);
    }

    /// The barest trace over full volume still ends with the gain at exactly one.
    #[test]
    fn lets_go_of_the_slightest_overshoot() {
        let mut input = vec![1. + f32::EPSILON];
        input.extend(tone(1000., 0.5, 1, 0.5));
        let (out, held) = limit(buffer(1, input.clone()));
        assert_eq!(out[out.len() - 4_410..], input[input.len() - 4_410..]);
        assert_eq!(held.db(), 0.);
    }

    #[test]
    fn silences_what_is_not_a_number() {
        let (out, held) = limit(buffer(1, vec![0.5, f32::NAN, f32::INFINITY, 0.5]));
        assert_eq!(out, [0.5, 0., 0., 0.5]);
        assert_eq!(held.db(), 0.);
    }

    /// rodio seeks between any two samples, so the next one must be for the channel whose turn it is.
    #[test]
    fn a_seek_in_mid_frame_keeps_left_and_right() {
        let sides = buffer(2, (0..RATE).flat_map(|_| [0.5, -0.5]).collect());
        let mut limited = Limit::new(sides, Arc::new(Held::default()));
        let mut out: Vec<f32> = limited.by_ref().take(3).collect();
        limited.try_seek(Duration::from_millis(500)).unwrap();
        out.extend(limited.take(2_000));
        assert_eq!(out.len(), 2_003);
        for (i, sample) in out.iter().enumerate() {
            assert_eq!(*sample > 0., i % 2 == 0, "sample {i} is {sample}");
        }
    }

    #[test]
    fn keeps_the_sources_layout() {
        let source = tone(1000., 0.5, 6, 0.1);
        let limited = Limit::new(source.clone(), Arc::new(Held::default()));
        assert_eq!(limited.channels(), source.channels());
        assert_eq!(limited.sample_rate(), source.sample_rate());
        assert_eq!(limited.current_span_len(), source.current_span_len());
        assert_eq!(limited.total_duration(), source.total_duration());
    }
}
