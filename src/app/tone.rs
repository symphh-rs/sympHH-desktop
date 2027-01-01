//! What shapes the sound itself on the Playback tab: bass and treble, which
//! work whether or not the equaliser is on, the stereo width and the crossfeed.

use super::*;
use crate::channels::Crossfeed;
use crate::player::{Effects, WIDEST};

const MONO: &str = "Mono is on, which plays the same on both sides.";

const CROSSFEEDS: [(Crossfeed, &str); 4] = [
    (Crossfeed::Off, "Off"),
    (Crossfeed::Light, "Light"),
    (Crossfeed::Medium, "Medium"),
    (Crossfeed::Strong, "Strong"),
];

/// Why the crossfeed does nothing just now, if that is so.
fn nothing_to_feed(effects: &Effects) -> Option<&'static str> {
    if effects.mono {
        return Some(MONO);
    }
    (effects.width == 0.).then_some("The stereo width is 0%, which plays the same on both sides.")
}

/// What one of these sliders sets.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Tone {
    Bass,
    Treble,
    /// In percent, so that 100 is exactly the sound as it came.
    Width,
}

impl Tone {
    pub(super) const ALL: [Self; 3] = [Self::Bass, Self::Treble, Self::Width];

    fn name(self) -> &'static str {
        match self {
            Self::Bass => "Bass",
            Self::Treble => "Treble",
            Self::Width => "Stereo width",
        }
    }

    fn detail(self) -> &'static str {
        match self {
            Self::Bass => "More or less of the low notes, with the equaliser on or off.",
            Self::Treble => "More or less of the highest notes, with the equaliser on or off.",
            Self::Width => "How far apart left and right sound. 100% is as the song came.",
        }
    }

    /// Words it is found by that its row does not say.
    fn also(self) -> &'static str {
        match self {
            Self::Bass | Self::Treble => "tone low high shelf boost equaliser",
            Self::Width => "wide narrow wider narrower widen",
        }
    }

    /// The least and the most its slider goes to, and its steps.
    fn range(self) -> (f32, f32, f32) {
        match self {
            Self::Bass | Self::Treble => (-EQ_RANGE, EQ_RANGE, 0.5),
            Self::Width => (0., WIDEST * 100., 5.),
        }
    }

    /// Where its slider stands.
    pub(super) fn place(self, effects: &Effects) -> f32 {
        match self {
            Self::Bass => effects.bass,
            Self::Treble => effects.treble,
            Self::Width => (effects.width * 100.).round(),
        }
    }

    /// Set what its slider says there.
    fn put(self, effects: &mut Effects, place: f32) {
        match self {
            Self::Bass => effects.bass = place,
            Self::Treble => effects.treble = place,
            Self::Width => effects.width = place / 100.,
        }
    }

    fn said(self, effects: &Effects) -> String {
        match self {
            Self::Bass | Self::Treble => equal::said_db(self.place(effects)),
            Self::Width => format!("{}%", self.place(effects)),
        }
    }

    /// Why it does nothing just now, if that is so.
    fn idle(self, effects: &Effects) -> Option<&'static str> {
        (self == Self::Width && effects.mono).then_some(MONO)
    }

    pub(super) fn slider(self, effects: &Effects, cx: &mut Context<Shell>) -> Entity<SliderState> {
        let (least, most, step) = self.range();
        let place = self.place(effects);
        cx.new(|_| SliderState::new().min(least).max(most).step(step).default_value(place))
    }
}

impl Shell {
    /// Follow what is done to these sliders.
    pub(super) fn watch_tone(&mut self, cx: &mut Context<Self>) {
        for (tone, slider) in Tone::ALL.into_iter().zip(self.tone_sliders.clone()) {
            self._subscriptions.push(cx.subscribe(&slider, move |this, _, event: &SliderEvent, cx| {
                let (place, done) = match event {
                    SliderEvent::Change(place) => (single(*place), false),
                    SliderEvent::Release(place) => (single(*place), true),
                };
                tone.put(&mut this.settings.playback.effects, place);
                this.playback_changed(done, cx);
            }));
        }
    }

    /// A row of the Sound card.
    pub(super) fn tone_row(&self, tone: Tone, p: Palette) -> Setting {
        let effects = &self.settings.playback.effects;
        let idle = tone.idle(effects);
        let slider = Slider::new(&self.tone_sliders[tone as usize]).accessibility_label(tone.name());
        setting_row(
            tone.name(),
            idle.unwrap_or(tone.detail()),
            h_flex()
                .gap_3()
                .items_center()
                // A disabled slider keeps its look, so the control is dimmed here.
                .when(idle.is_some(), |row| row.opacity(0.5))
                .child(div().w(px(72.)).text_sm().text_right().child(tone.said(effects)))
                .child(div().w(px(220.)).child(slider.disabled(idle.is_some()))),
            p,
        )
        .also(tone.also())
    }

    /// The row under the stereo width.
    pub(super) fn crossfeed_row(&self, p: Palette, cx: &mut Context<Self>) -> Setting {
        let effects = &self.settings.playback.effects;
        let idle = nothing_to_feed(effects);
        setting_row(
            "Crossfeed",
            idle.unwrap_or("Lets each ear hear a little of the other side, as from loudspeakers. For headphones."),
            choices(
                "crossfeed",
                &CROSSFEEDS,
                effects.crossfeed,
                idle.is_none(),
                cx.listener(|this, strength: &Crossfeed, _, cx| {
                    this.settings.playback.effects.crossfeed = *strength;
                    this.playback_changed(true, cx);
                }),
            ),
            p,
        )
        .also("headphones earphones earbuds speakers cross-feed")
    }
}

#[cfg(test)]
mod tests {
    // Not `super::*`: GPUI has a `test` attribute of its own.
    use super::{CROSSFEEDS, Crossfeed, Effects, Tone, nothing_to_feed};

    #[test]
    fn untouched_the_sliders_stand_where_the_sound_is_as_it_came() {
        let effects = Effects::default();
        assert_eq!(Tone::ALL.map(|tone| tone.place(&effects)), [0., 0., 100.]);
        assert_eq!(Tone::ALL.map(|tone| tone.said(&effects)), ["0 dB", "0 dB", "100%"]);
    }

    #[test]
    fn the_width_goes_from_one_sound_to_twice_as_wide() {
        let mut effects = Effects::default();
        for (place, width, said) in [(0., 0., "0%"), (55., 0.55, "55%"), (100., 1., "100%"), (200., 2., "200%")] {
            Tone::Width.put(&mut effects, place);
            assert_eq!((effects.width, Tone::Width.said(&effects).as_str()), (width, said));
        }
    }

    #[test]
    fn mono_leaves_nothing_for_the_width_to_do() {
        let mut effects = Effects { width: 1.5, ..Effects::default() };
        assert!(Tone::ALL.iter().all(|tone| tone.idle(&effects).is_none()));
        effects.mono = true;
        assert_eq!(Tone::ALL.map(|tone| tone.idle(&effects).is_some()), [false, false, true]);
    }

    #[test]
    fn the_crossfeed_is_off_until_it_is_chosen_and_kept_under_its_name() {
        assert_eq!(Effects::default().crossfeed, CROSSFEEDS[0].0);
        for (strength, name) in CROSSFEEDS {
            let kept = serde_json::to_value(Effects { crossfeed: strength, ..Effects::default() }).unwrap();
            assert_eq!(kept["crossfeed"], name.to_lowercase());
            assert_eq!(serde_json::from_value::<Effects>(kept).unwrap().crossfeed, strength);
        }
    }

    #[test]
    fn with_the_same_on_both_sides_there_is_nothing_to_feed() {
        let with = |mono, width| nothing_to_feed(&Effects { mono, width, crossfeed: Crossfeed::Light, ..Effects::default() });
        assert!(with(false, 1.).is_none() && with(false, 0.05).is_none());
        assert!(with(false, 0.).is_some_and(|why| why.contains("width")));
        assert!(with(true, 0.).is_some_and(|why| why.starts_with("Mono")));
    }

    #[test]
    fn a_slider_sets_its_own_and_nothing_else() {
        for tone in Tone::ALL {
            let (least, most, step) = tone.range();
            let mut effects = Effects::default();
            for n in 0..=((most - least) / step) as usize {
                let place = least + n as f32 * step;
                tone.put(&mut effects, place);
                assert_eq!(tone.place(&effects), place, "{tone:?}, or its slider would be moved on and on");
                assert_eq!(effects.clone().tidied(), effects, "{tone:?} at {place} is in the engine's range");
                let others = Tone::ALL.into_iter().filter(|other| *other != tone);
                others.for_each(|other| assert_eq!(other.place(&effects), other.place(&Effects::default())));
            }
            tone.put(&mut effects, tone.place(&Effects::default()));
            assert_eq!(effects, Effects::default(), "{tone:?} back in the middle is as if it was never moved");
        }
    }
}
