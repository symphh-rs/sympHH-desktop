//! The key songs are played in, for singing and playing along: higher or
//! lower than it comes, at the same tempo.

use symphh_engine::stretch::KEY_MOST;
use symphh_engine::words::semitones;

use super::*;

const CANNOT: &str = "The sound output songs are made for does not allow it.";

pub(super) fn slider(playback: &Playback, cx: &mut Context<Shell>) -> Entity<SliderState> {
    let key = playback.semitones;
    cx.new(|_| SliderState::new().min(-KEY_MOST).max(KEY_MOST).step(0.5).default_value(key))
}

/// What the row says under its name.
fn detail(can: bool) -> &'static str {
    match can {
        true => "Plays songs higher or lower at the same tempo, to sing or play along. It is a little quieter, by 3 dB.",
        false => CANNOT,
    }
}

impl Shell {
    /// Have the player play songs at the speed and in the key that are set.
    pub(super) fn apply_speed(&self) {
        if let Some(player) = &self.player {
            player.set_speed(self.speed(), self.settings.playback.keep_pitch);
            player.set_key(self.settings.playback.semitones);
        }
    }

    pub(super) fn watch_key(&mut self, cx: &mut Context<Self>) {
        self._subscriptions.push(cx.subscribe(&self.key_slider, |this, _, event: &SliderEvent, cx| {
            let (SliderEvent::Change(key) | SliderEvent::Release(key)) = event;
            this.settings.playback.semitones = single(*key);
            this.playback_changed(matches!(event, SliderEvent::Release(_)), cx);
        }));
    }

    /// The row under the speed.
    pub(super) fn key_row(&self, p: Palette, cx: &mut Context<Self>) -> Setting {
        let key = self.settings.playback.semitones;
        let can = self.player.as_ref().is_none_or(|player| player.snapshot().can_keep_pitch);
        setting_row(
            "Key",
            detail(can),
            h_flex()
                .gap_3()
                .items_center()
                // A disabled slider keeps its look, so the control is dimmed here.
                .when(!can, |row| row.opacity(0.5))
                .child(div().w(px(112.)).text_sm().text_right().child(semitones(key)))
                .child(div().w(px(220.)).child(Slider::new(&self.key_slider).accessibility_label("Key").disabled(!can)))
                .child(
                    Button::new("key-reset")
                        .ghost()
                        .rounded(ButtonRounded::Size(px(20.)))
                        .label("Reset")
                        .disabled(key == 0.)
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.settings.playback.semitones = 0.;
                            this.key_slider.update(cx, |slider, cx| slider.set_value(0., window, cx));
                            this.playback_changed(true, cx);
                        })),
                ),
            p,
        )
        .also("pitch transpose semitones karaoke sing tune higher lower")
    }
}

#[cfg(test)]
mod tests {
    use super::{CANNOT, KEY_MOST, Playback, detail, equal, semitones};

    #[test]
    fn songs_keep_their_key_until_another_is_chosen() {
        let playback = Playback::default();
        assert_eq!((playback.semitones, semitones(playback.semitones).as_str()), (0., "Normal"));
        let chosen = Playback { semitones: -2.5, ..playback.clone() };
        let read: Playback = serde_json::from_value(serde_json::to_value(&chosen).unwrap()).unwrap();
        assert_eq!(read, chosen, "it is saved");
        // The Playback tab's Reset takes it back: it is none of the equaliser's.
        assert_eq!(equal::with_equaliser_of(Playback::default(), &chosen), playback);
    }

    #[test]
    fn every_place_of_the_slider_is_a_key_the_engine_has() {
        for half in -12..=12 {
            let key = half as f32 * 0.5;
            assert!(key.abs() <= KEY_MOST);
            assert_eq!(Playback { semitones: key, ..Playback::default() }.tidied().semitones, key);
        }
    }

    #[test]
    fn it_says_that_it_is_quieter_or_that_it_cannot_be() {
        assert!(detail(true).contains("3 dB"));
        assert_eq!(detail(false), CANNOT);
    }
}
