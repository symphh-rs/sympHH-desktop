//! The volume while the music is muted, and the button that mutes it.

use super::*;

/// Below this many per cent the button shows a speaker with one wave in place of two.
const LOW: u32 = 50;

/// It goes by the number that is shown: steps of the volume miss a round one
/// by next to nothing.
fn icon(volume: f32) -> Lucide {
    match (volume * 100.).round() as u32 {
        0 => Lucide::VolumeX,
        1..LOW => Lucide::Volume1,
        _ => Lucide::Volume2,
    }
}

/// The volume to remember for the next start: while muted the slider is at
/// nothing, and `before` is where it was.
fn to_remember(slider: f32, before: Option<f32>) -> f32 {
    before.unwrap_or(slider)
}

impl Shell {
    /// Mutes, or brings the volume back. The same wherever it stands.
    pub(super) fn mute_button(&self, id: &'static str, cx: &Context<Self>) -> Button {
        let says = if self.muted.is_some() { "Unmute" } else { "Mute" };
        icon_button(id, icon(single(self.volume.read(cx).value())), says)
            .on_click(cx.listener(|this, _, window, cx| this.toggle_mute(window, cx)))
    }

    pub(super) fn volume_to_remember(&self, cx: &App) -> f32 {
        to_remember(single(self.volume.read(cx).value()), self.muted)
    }
}

#[cfg(test)]
mod tests {
    use super::{icon, to_remember};

    #[test]
    fn a_muted_player_remembers_how_loud_it_was() {
        assert_eq!(to_remember(0., Some(0.7)), 0.7);
        assert_eq!(to_remember(0.4, None), 0.4);
        assert_eq!(to_remember(0., None), 0., "turned down by hand it stays down");
    }

    #[test]
    fn the_button_shows_how_loud_it_is() {
        let shown = [0., 0.01, 0.49, 0.5, 1.].map(|volume| format!("{:?}", icon(volume)));
        assert_eq!(shown, ["VolumeX", "Volume1", "Volume1", "Volume2", "Volume2"]);
        // Turned down from 30 per cent in six steps, and from 80 in as many.
        let stepped = |from: f32| (0..6).fold(from, |volume, _| volume - 0.05);
        assert!(stepped(0.3) > 0. && stepped(0.8) < 0.5);
        assert_eq!([0.3, 0.8].map(|from| format!("{:?}", icon(stepped(from)))), ["VolumeX", "Volume2"]);
    }
}
