//! How large the parts of the now-playing page are for a pane of a given
//! size, in each of its two layouts. Plain numbers, apart from the drawing.

/// The cover on top, with the song's name and the controls under it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stacked {
    /// How wide the player's column is.
    pub side: f32,
    /// The cover's width and height.
    pub art: f32,
    /// The pane is too short for the roomy arrangement: what is under the
    /// cover closes up, so that the cover can be larger.
    pub tight: bool,
}

/// The cover on the left, as high as the page allows, the rest beside it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Beside {
    /// The cover's width and height.
    pub art: f32,
    /// How wide the side with the name, the controls and the panel is.
    pub column: f32,
    /// Volume and speed fit beside the transport, also with the button for the
    /// pitch. Otherwise they have a row of their own under it.
    pub pills_beside: bool,
}

/// The stacked layout for a pane of `(width, height)`. `alone`: no panel
/// beside the player, which then has the whole width.
pub fn stacked((width, height): (f32, f32), alone: bool) -> Stacked {
    /// What the page needs around the cover with room to spare: the header's
    /// 72, and 360 under the cover for the name, the seek bar, the transport
    /// and the row of volume and speed.
    const ROOMY: f32 = 432.;
    /// The same closed up: artist and album on one line, volume and speed
    /// between the times, a smaller play button, smaller gaps.
    const TIGHT: f32 = 308.;
    /// The cover the roomy arrangement must manage, or the tight one is
    /// used; and the largest the tight one makes it, so that the two meet
    /// at one size and the cover does not jump as the window is dragged.
    const ENOUGH: f32 = 300.;
    // About 42% of the pane beside a panel, all of it alone.
    let side = if alone { width } else { (width * 0.42).clamp(384., 760.) };
    let tight = height - ROOMY < ENOUGH;
    let art = if tight { (height - TIGHT).min(ENOUGH) } else { height - ROOMY };
    Stacked { side, art: art.min(side - 64.).clamp(200., 640.), tight }
}

/// The layout with the cover on the left, for a pane of `(width, height)`.
pub fn beside((width, height): (f32, f32)) -> Beside {
    /// The header's 72 above the cover and 24 under it.
    const AROUND: f32 = 96.;
    /// 24 at each edge of the page and 28 between the cover and the rest.
    const BETWEEN: f32 = 76.;
    /// The least the other side is left with.
    const REST: f32 = 360.;
    let art = (height - AROUND).min(width * 0.5).min(width - BETWEEN - REST).clamp(200., 720.);
    /// The transport's 256, the two pills' 188 with 89 for the button that keeps
    /// the pitch, the gaps between them, and some room to spare.
    const IN_A_ROW: f32 = 588.;
    let column = width - BETWEEN - art;
    Beside { art, column, pills_beside: column >= IN_A_ROW }
}

/// Whether the header of a pane this wide has room for the song's quality in
/// words. `names`: its other buttons have their names on them.
pub fn quality_fits(width: f32, names: bool) -> bool {
    width >= if names { 900. } else { 720. }
}

#[cfg(test)]
mod tests {
    use super::{Beside, beside, quality_fits, stacked};

    #[test]
    fn the_stack_tightens_in_a_short_pane_without_a_jump() {
        // The window a 1080p screen at 150% gives.
        let short = stacked((1180., 608.), false);
        assert!((short.side - 495.6).abs() < 0.01, "{short:?}");
        assert_eq!((short.art, short.tight), (300., true));
        // A window with room is as it always was.
        let roomy = stacked((1180., 800.), false);
        assert_eq!((roomy.art, roomy.tight), (368., false));
        // So is the window the app opens in: 1200 by 800 leaves a pane 736 high.
        let opened = stacked((1100., 736.), false);
        assert_eq!((opened.art, opened.tight), (304., false));
        // Where the two meet, the cover is the same size.
        assert_eq!((stacked((1180., 732.), false).art, stacked((1180., 732.), false).tight), (300., false));
        assert_eq!((stacked((1180., 731.), false).art, stacked((1180., 731.), false).tight), (300., true));
        let sizes: Vec<f32> = (500..=900).map(|height| stacked((1180., height as f32), false).art).collect();
        for pair in sizes.windows(2) {
            assert!(pair[1] >= pair[0] && pair[1] - pair[0] <= 1., "{pair:?}");
        }
        // Never smaller than this, never wider than its column allows.
        assert_eq!(stacked((1180., 400.), false).art, 200.);
        assert_eq!(stacked((900., 1200.), false).art, 320.);
        // With no panel beside it, the player has the whole pane.
        assert_eq!(stacked((1180., 1200.), true).side, 1180.);
        assert_eq!(stacked((1180., 1200.), true).art, 640.);
    }

    #[test]
    fn the_cover_on_the_left_leaves_room_for_the_rest() {
        assert_eq!(beside((1180., 608.)), Beside { art: 512., column: 592., pills_beside: true });
        // A tall window: half the width at most. The transport and the two
        // pills are given 588, which is not there: the pills go under the
        // transport.
        assert_eq!(beside((1175., 1230.)), Beside { art: 587.5, column: 511.5, pills_beside: false });
        // The narrowest window: the other side keeps 360.
        assert_eq!(beside((860., 508.)), Beside { art: 412., column: 372., pills_beside: false });
        assert_eq!(beside((700., 300.)), Beside { art: 204., column: 420., pills_beside: false });
        assert!(beside((1180., 600.)).pills_beside && !beside((1180., 620.)).pills_beside, "588 is the least");
        assert_eq!(beside((700., 200.)).art, 200.);
        assert_eq!(beside((3000., 2000.)).art, 720.);
    }

    #[test]
    fn the_quality_gives_way_to_its_icon_in_a_narrow_header() {
        assert!(quality_fits(720., false));
        assert!(!quality_fits(719., false));
        // With names on them, the header's own buttons are wider.
        assert!(quality_fits(900., true));
        assert!(!quality_fits(899., true));
    }
}
