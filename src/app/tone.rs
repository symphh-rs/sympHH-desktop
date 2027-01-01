//! The sliders of the Playback tab that shape the sound itself: bass and
//! treble. They work whether or not the equaliser is on.

use super::*;
use crate::player::Effects;

/// What one of these sliders sets.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Tone {
    Bass,
    Treble,
}

impl Tone {
    pub(super) const ALL: [Self; 2] = [Self::Bass, Self::Treble];

    fn name(self) -> &'static str {
        match self {
            Self::Bass => "Bass",
            Self::Treble => "Treble",
        }
    }

    fn detail(self) -> &'static str {
        match self {
            Self::Bass => "More or less of the low notes, with the equaliser on or off.",
            Self::Treble => "More or less of the highest notes, with the equaliser on or off.",
        }
    }

    /// Words it is found by that its row does not say.
    fn also(self) -> &'static str {
        "tone low high shelf boost equaliser"
    }

    /// The least and the most its slider goes to, and its steps.
    fn range(self) -> (f32, f32, f32) {
        (-EQ_RANGE, EQ_RANGE, 0.5)
    }

    /// Where its slider stands.
    pub(super) fn place(self, effects: &Effects) -> f32 {
        match self {
            Self::Bass => effects.bass,
            Self::Treble => effects.treble,
        }
    }

    /// Set what its slider says there.
    fn put(self, effects: &mut Effects, place: f32) {
        match self {
            Self::Bass => effects.bass = place,
            Self::Treble => effects.treble = place,
        }
    }

    fn said(self, effects: &Effects) -> String {
        equal::said_db(self.place(effects))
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
        let slider = Slider::new(&self.tone_sliders[tone as usize]).accessibility_label(tone.name());
        setting_row(
            tone.name(),
            tone.detail(),
            h_flex()
                .gap_3()
                .items_center()
                .child(div().w(px(72.)).text_sm().text_right().child(tone.said(&self.settings.playback.effects)))
                .child(div().w(px(220.)).child(slider)),
            p,
        )
        .also(tone.also())
    }
}

#[cfg(test)]
mod tests {
    // Not `super::*`: GPUI has a `test` attribute of its own.
    use super::{Effects, Tone};

    #[test]
    fn untouched_the_sliders_stand_where_the_sound_is_as_it_came() {
        let effects = Effects::default();
        assert_eq!(Tone::ALL.map(|tone| tone.place(&effects)), [0., 0.]);
        assert_eq!(Tone::ALL.map(|tone| tone.said(&effects)), ["0 dB", "0 dB"]);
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
