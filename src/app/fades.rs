//! The short fades that take the place of a cut: when pausing, when skipping
//! to another track, and when jumping within one.

use super::*;
use crate::own::FADE;

/// How long a pause takes to be down, with a little for the output to get there.
pub(super) fn until_down(fade_secs: f32) -> Duration {
    Duration::from_secs_f32(fade_secs) + Duration::from_millis(20)
}

pub(super) fn slider(own: &Own, cx: &mut Context<Shell>) -> Entity<SliderState> {
    let secs = own.fade_secs;
    cx.new(|_| SliderState::new().min(*FADE.start()).max(*FADE.end()).step(0.05).default_value(secs))
}

impl Shell {
    /// Tell the player how skips and jumps are to sound.
    pub(super) fn set_cuts(&self) {
        if let Some(player) = &self.player {
            let (skip, jump) = self.own.cuts();
            player.set_cuts(skip, jump);
        }
    }

    pub(super) fn watch_fades(&mut self, cx: &mut Context<Self>) {
        self._subscriptions.push(cx.subscribe(&self.fade_slider, |this, _, event: &SliderEvent, cx| {
            let (SliderEvent::Change(secs) | SliderEvent::Release(secs)) = event;
            this.own.fade_secs = single(*secs);
            this.fades_changed(matches!(event, SliderEvent::Release(_)), cx);
        }));
    }

    fn fades_changed(&mut self, save: bool, cx: &mut Context<Self>) {
        self.playback_undo = None;
        self.set_cuts();
        if save {
            self.save_own();
        }
        cx.notify();
    }

    /// The rows under "Fade on pause".
    pub(super) fn fade_rows(&self, p: Palette, cx: &mut Context<Self>) -> [Setting; 3] {
        let toggle = |id: &'static str, on: bool, set: fn(&mut Own, bool), cx: &mut Context<Self>| {
            Switch::new(id).checked(on).on_click(cx.listener(move |this, on: &bool, _, cx| {
                set(&mut this.own, *on);
                this.fades_changed(true, cx);
            }))
        };
        let (secs, none) = (self.own.fade_secs, !self.own.fades(&self.settings.playback));
        let length = Slider::new(&self.fade_slider).accessibility_label("Fade length").disabled(none);
        [
            setting_row(
                "Fade on skip",
                "Fade the old track out briefly when you skip or pick another one, instead of cutting.",
                toggle("fade-skip", self.own.fade_skip, |own, on| own.fade_skip = on, cx),
                p,
            )
            .also("next previous click soft"),
            setting_row(
                "Fade on jump",
                "Fade out and in briefly when jumping within a track, instead of cutting.",
                toggle("fade-seek", self.own.fade_seek, |own, on| own.fade_seek = on, cx),
                p,
            )
            .also("seek click soft"),
            setting_row(
                "Fade length",
                if none { "All three fades are off." } else { "How long the fades on pause, skip and jump take." },
                h_flex()
                    .gap_3()
                    .items_center()
                    // A disabled slider keeps its look, so the control is dimmed here.
                    .when(none, |row| row.opacity(0.5))
                    .child(div().w(px(56.)).text_sm().text_right().child(format!("{secs:.2} s")))
                    .child(div().w(px(220.)).child(length)),
                p,
            )
            .also("seconds pause skip jump"),
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::until_down;

    #[test]
    fn a_pause_waits_for_its_fade() {
        assert_eq!(until_down(0.15).as_millis(), 170, "as it always was");
        assert_eq!(until_down(0.5).as_millis(), 520);
    }
}
