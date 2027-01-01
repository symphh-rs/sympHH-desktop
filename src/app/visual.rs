//! How the visualiser answers to the sound, how large it is drawn and when its
//! controls go: the Drawing and Controls groups of its options. The same names
//! and arithmetic as in the phone app.

use super::*;

/// How long the controls stay up without the pointer on them: seconds, 0
/// being for good.
pub(super) const HIDES: [(u32, &str); 4] = [(0, "Never"), (3, "3 s"), (5, "5 s"), (10, "10 s")];

/// How long the way to unlock them shows, after they were locked.
const UNLOCK_SHOWS: Duration = Duration::from_secs(3);

/// How long the controls stay up this time. `None`: for good.
pub(super) fn controls_stay(hides_after: u32, locked: bool) -> Option<Duration> {
    match (locked, hides_after) {
        (true, _) => Some(UNLOCK_SHOWS),
        (false, 0) => None,
        (false, seconds) => Some(Duration::from_secs(seconds.into())),
    }
}

/// How it answers to the sound.
#[derive(Clone, Copy, Debug)]
pub(super) struct Feel {
    strength: f32,
    /// 0..=1. More, and it follows more slowly.
    smoothness: f32,
}

impl Feel {
    pub(super) fn of(own: &Own) -> Self {
        Self { strength: own.visual_strength as f32 / 100., smoothness: own.visual_smoothness as f32 / 100. }
    }

    /// Move the levels that are shown on by `seconds`, to those the sound has now.
    pub(super) fn follow(self, shown: &mut [f32], levels: &[f32], seconds: f32) {
        let share = match self.smoothness > 0. {
            true => 1. - (-seconds * (26. - 22. * self.smoothness)).exp(),
            false => 1.,
        };
        for (shown, level) in shown.iter_mut().zip(levels) {
            let level = (level * self.strength).min(1.);
            *shown = if share < 1. { *shown + (level - *shown) * share } else { level };
        }
    }

    /// What a layer of the Wave style is multiplied by. It is scaled by its
    /// own recent peak, so the strength counts only after that: up to the
    /// edge and no further, where it would be cut flat.
    pub(super) fn wave_scale(self, height: f32, peak: f32) -> f32 {
        (height * self.strength).clamp(-1., 1.) / peak.max(0.01)
    }
}

/// What a slider of the Drawing group sets, in percent.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Amount {
    Strength,
    Smoothness,
    Size,
}

impl Amount {
    pub(super) const ALL: [Self; 3] = [Self::Strength, Self::Smoothness, Self::Size];

    fn name(self) -> &'static str {
        match self {
            Self::Strength => "Strength",
            Self::Smoothness => "Smoothness",
            Self::Size => "Size",
        }
    }

    /// Whether `style` has any use for it. The Wave follows the sound at a
    /// pace of its own.
    fn counts(self, style: Visualizer) -> bool {
        self != Self::Smoothness || style != Visualizer::Wave
    }

    fn of(self, own: &Own) -> u32 {
        match self {
            Self::Strength => own.visual_strength,
            Self::Smoothness => own.visual_smoothness,
            Self::Size => own.visual_size,
        }
    }

    fn put(self, own: &mut Own, percent: u32) {
        match self {
            Self::Strength => own.visual_strength = percent,
            Self::Smoothness => own.visual_smoothness = percent,
            Self::Size => own.visual_size = percent,
        }
    }

    pub(super) fn slider(self, own: &Own, cx: &mut Context<Shell>) -> Entity<SliderState> {
        let range = match self {
            Self::Strength => own::VISUAL_STRENGTH,
            Self::Smoothness => own::VISUAL_SMOOTHNESS,
            Self::Size => own::VISUAL_SIZE,
        };
        let (least, most, percent) = (*range.start() as f32, *range.end() as f32, self.of(own) as f32);
        cx.new(|_| SliderState::new().min(least).max(most).step(5.).default_value(percent))
    }
}

impl Shell {
    /// Follow what is done to the sliders of the Drawing group.
    pub(super) fn watch_visual(&mut self, cx: &mut Context<Self>) {
        for (amount, slider) in Amount::ALL.into_iter().zip(self.visual_sliders.clone()) {
            self._subscriptions.push(cx.subscribe(&slider, move |this, _, event: &SliderEvent, cx| {
                let (percent, done) = match event {
                    SliderEvent::Change(percent) => (single(*percent), false),
                    SliderEvent::Release(percent) => (single(*percent), true),
                };
                this.change_visual(|own| amount.put(own, percent.round() as u32), done, cx);
            }));
        }
    }

    /// Change one of these options; `save` also writes them to disk.
    fn change_visual(&mut self, change: impl FnOnce(&mut Own), save: bool, cx: &mut Context<Self>) {
        change(&mut self.own);
        self.visual_undo = None;
        if save {
            self.save_own();
        }
        cx.notify();
    }

    /// Put the cover, the lyrics, the drawing and the controls back to how
    /// they came or, right after that, back to how they were.
    pub(super) fn reset_visual(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let settings = &mut self.settings;
        let before = (settings.visual_layout, settings.visual_lyrics, self.own.clone());
        let own = match self.visual_undo.take() {
            Some((layout, lyrics, own)) => {
                (settings.visual_layout, settings.visual_lyrics) = (layout, lyrics);
                own
            }
            None => {
                settings.reset_visual_layout();
                self.visual_undo = Some(before);
                Own::default()
            }
        };
        self.own = self.own.with_visual_of(&own);
        // The sliders say nothing when they are moved from here.
        for (amount, slider) in Amount::ALL.into_iter().zip(&self.visual_sliders) {
            slider.update(cx, |slider, cx| slider.set_value(amount.of(&self.own) as f32, window, cx));
        }
        self.save_settings();
        self.save_own();
        // They no longer stay for good if they did, and the way back is among them.
        self.show_visual_controls(cx);
        cx.notify();
    }

    /// The sliders of the Drawing group, each under its name and number.
    pub(super) fn visual_amounts(&self, p: Palette) -> [Div; 3] {
        Amount::ALL.map(|amount| {
            let counts = amount.counts(self.settings.visualizer);
            let slider = Slider::new(&self.visual_sliders[amount as usize])
                .accessibility_label(amount.name())
                .disabled(!counts);
            v_flex()
                .gap_1p5()
                // A disabled slider keeps its look.
                .when(!counts, |row| row.opacity(0.5))
                .child(
                    h_flex()
                        .justify_between()
                        .text_sm()
                        .child(div().text_color(p.on_surface_variant).child(amount.name()))
                        .child(format!("{}%", amount.of(&self.own))),
                )
                .child(slider)
        })
    }

    pub(super) fn visual_hides(&self, cx: &mut Context<Self>) -> Choice {
        choices("visual-hides", &HIDES, self.own.visual_hides_after, true, cx.listener(|this, after: &u32, _, cx| {
            let after = *after;
            this.change_visual(|own| own.visual_hides_after = after, true, cx);
        }))
    }

    pub(super) fn visual_fullscreen(&self, cx: &mut Context<Self>) -> Switch {
        Switch::new("visual-fullscreen").checked(self.own.visual_fullscreen).on_click(cx.listener(
            |this, on: &bool, _, cx| {
                let on = *on;
                this.change_visual(|own| own.visual_fullscreen = on, true, cx);
            },
        ))
    }
}

#[cfg(test)]
mod tests {
    // Not `super::*`: GPUI has a `test` attribute of its own.
    use super::{Amount, Duration, Feel, Own, STYLES, Visualizer, WAVE_LAYERS, controls_stay};

    /// Levels as the sound might give them, some of them at the very top.
    fn levels() -> Vec<f32> {
        (0..48).map(|n| ((n as f32 * 0.37).sin().abs() * 1.3).min(1.)).collect()
    }

    fn feel(visual_strength: u32, visual_smoothness: u32) -> Feel {
        Feel::of(&Own { visual_strength, visual_smoothness, ..Own::default() })
    }

    #[test]
    fn untouched_the_levels_are_drawn_as_they_are() {
        let feel = Feel::of(&Own::default());
        let mut shown = vec![0.3; 48];
        feel.follow(&mut shown, &levels(), 1. / 60.);
        assert_eq!(shown, levels(), "to the last bit");
        for (layer, peak) in WAVE_LAYERS.iter().zip([0.2, 0.9, 0.001]) {
            assert_eq!(feel.wave_scale(layer.height, peak), layer.height / peak.max(0.01));
        }
    }

    #[test]
    fn strength_lifts_the_levels_up_to_the_top() {
        let follow = |strength| {
            let mut shown = vec![0.; 48];
            feel(strength, 0).follow(&mut shown, &levels(), 1. / 60.);
            shown
        };
        for (level, (weak, strong)) in levels().into_iter().zip(follow(50).into_iter().zip(follow(200))) {
            assert_eq!((weak, strong), (level * 0.5, (level * 2.).min(1.)));
        }
    }

    /// The loudest point of a layer reaches `height` of the way to the edge.
    #[test]
    fn strength_counts_for_the_wave_too_which_scales_itself() {
        let reaches = |strength, height: f32, peak: f32| feel(strength, 0).wave_scale(height, peak) * peak;
        for peak in [0.02, 0.5] {
            assert!((reaches(50, 0.7, peak) - 0.35).abs() < 1e-6);
            assert!((reaches(200, -0.4, peak) + 0.8).abs() < 1e-6, "upside down it stays");
            assert!((reaches(200, 0.7, peak) - 1.).abs() < 1e-6, "not over the edge");
        }
    }

    #[test]
    fn smoothness_slows_it_on_the_way_up_and_down() {
        let after = |smoothness, from: f32, to: f32| {
            let mut shown = [from];
            (0..6).for_each(|_| feel(100, smoothness).follow(&mut shown, &[to], 1. / 60.));
            shown[0]
        };
        assert!(after(5, 0., 1.) > after(50, 0., 1.) && after(50, 0., 1.) > after(100, 0., 1.));
        assert!(after(100, 1., 0.) > 0.5 && after(100, 0., 1.) > 0.2, "it does get there");
        // Half as many frames a second look the same.
        let mut slow = [0.];
        (0..3).for_each(|_| feel(100, 60).follow(&mut slow, &[1.], 1. / 30.));
        assert!((slow[0] - after(60, 0., 1.)).abs() < 1e-5);
    }

    #[test]
    fn the_controls_go_when_they_are_told_to() {
        let secs = |secs| Some(Duration::from_secs(secs));
        assert_eq!([3, 10, 0].map(|after| controls_stay(after, false)), [secs(3), secs(10), None]);
        assert_eq!([3, 10, 0].map(|after| controls_stay(after, true)), [secs(3); 3], "locked they always go");
    }

    #[test]
    fn a_slider_that_does_nothing_to_a_style_cannot_be_moved() {
        for (style, name) in STYLES {
            let counts = Amount::ALL.map(|amount| amount.counts(style));
            assert_eq!(counts, [true, style != Visualizer::Wave, true], "{name}");
        }
    }

    #[test]
    fn a_slider_sets_its_own_and_nothing_else() {
        for amount in Amount::ALL {
            let mut own = Own::default();
            amount.put(&mut own, 75);
            assert_eq!(amount.of(&own), 75);
            amount.put(&mut own, amount.of(&Own::default()));
            assert_eq!(own, Own::default());
        }
    }
}
