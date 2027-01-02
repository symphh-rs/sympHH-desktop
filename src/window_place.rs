//! Where the window was, and where it opens the next time. Plain rules over
//! places and screens, so that they can be tested with any screens.

use gpui_kit::{Bounds, Pixels, Size, WindowBounds, point, px, size};
use serde::{Deserialize, Serialize};

/// The smallest the window can be made.
pub const LEAST: Size<Pixels> = Size { width: px(960.), height: px(600.) };
/// How large it opens when nothing is remembered.
pub const USUAL: Size<Pixels> = Size { width: px(1200.), height: px(800.) };
/// So much of it, each way, has to be on a screen for its place to count.
const SEEN: f32 = 100.;

/// The window as it was, in the units the system gives its screens in.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct WindowPlace {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    /// It filled the screen. The size is the one it has otherwise.
    pub maximised: bool,
}

impl WindowPlace {
    fn of(bounds: Bounds<Pixels>, maximised: bool) -> Self {
        let [x, y] = [bounds.origin.x, bounds.origin.y].map(f32::from);
        let [width, height] = [bounds.size.width, bounds.size.height].map(f32::from);
        Self { x, y, width, height, maximised }
    }

    /// Where the window opens, given the `screens` there are now, and on which
    /// of them. Without any, as where the system does not tell, only the size
    /// counts. A place that is on none of them is given up for the middle of
    /// `main`.
    pub fn opens_at(&self, screens: &[Bounds<Pixels>], main: usize) -> (Bounds<Pixels>, Option<usize>) {
        // `max` also takes the other number where one is none at all.
        let least = LEAST.map(f32::from);
        let wanted = Bounds::new(
            point(px(self.x), px(self.y)),
            size(px(self.width.max(least.width)), px(self.height.max(least.height))),
        );
        let on = |n: &usize| {
            let both = screens[*n].intersect(&wanted).size.map(f32::from);
            (both.width >= SEEN && both.height >= SEEN).then_some((*n, both.width * both.height))
        };
        // macOS counts on each screen from its own corner, so the window seems to
        // be on all of them: then it is the main one.
        let most = |a: &(usize, f32), b: &(usize, f32)| a.1.total_cmp(&b.1).then((a.0 == main).cmp(&(b.0 == main)));
        let there = (0..screens.len()).filter_map(|n| on(&n)).max_by(most).map(|(n, _)| n);
        let Some(screen) = there.or(Some(main)).filter(|n| *n < screens.len()) else {
            return (Bounds::new(point(px(0.), px(0.)), wanted.size), None);
        };
        let room = screens[screen];
        let size = wanted.size.min(&room.size);
        let mut bounds = Bounds::centered_at(room.center(), size);
        if there.is_some() {
            // Cut to the screen in one direction, it fills it there.
            if size.width == wanted.size.width {
                bounds.origin.x = wanted.origin.x;
            }
            if size.height == wanted.size.height {
                bounds.origin.y = wanted.origin.y;
            }
        }
        (bounds, Some(screen))
    }
}

/// How the window stands at one moment.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Stands {
    Free(Bounds<Pixels>),
    Maximised(Bounds<Pixels>),
    FullScreen,
}

impl Stands {
    /// X11 gives the size of a full screen as if it were the window's own.
    pub fn now(bounds: WindowBounds, full_screen: bool) -> Self {
        match bounds {
            _ if full_screen => Self::FullScreen,
            WindowBounds::Fullscreen(_) => Self::FullScreen,
            WindowBounds::Maximized(bounds) => Self::Maximised(bounds),
            WindowBounds::Windowed(bounds) => Self::Free(bounds),
        }
    }
}

/// Follows the window, to remember its place once it has stood still.
#[derive(Default)]
pub struct Follower {
    last: Option<Stands>,
    /// How many looks in a row found it like that, after the first.
    still: u32,
    /// How it came to stand when it was opened at the remembered place. Until
    /// it is changed nothing new is remembered: the system may have put it a
    /// little to the side, or its screen may be away only for today.
    opened: Option<Stands>,
    settled: bool,
    /// How large it was drawn as it last filled the screen. X11 and Windows say
    /// of one that is minimised then that it is not maximised, and only this
    /// tells it from one that was made smaller again.
    filled: Option<Size<Pixels>>,
}

impl Follower {
    /// Looks are half a second apart, so that is one second.
    const STILL: u32 = 2;

    /// One look at the window, which is `drawn` this large. Gives the place to
    /// remember in place of the one that is `known`, if it is another.
    pub fn look(&mut self, stands: Stands, drawn: Size<Pixels>, known: Option<WindowPlace>) -> Option<WindowPlace> {
        if matches!(stands, Stands::Free(_)) && self.filled == Some(drawn) {
            return None;
        }
        self.still = if self.last == Some(stands) { self.still + 1 } else { 0 };
        self.last = Some(stands);
        match stands {
            // Not on the first look, which may fall in the middle of a change.
            Stands::Maximised(_) if self.still > 0 => self.filled = Some(drawn),
            Stands::Free(_) => self.filled = None,
            _ => {}
        }
        if self.still < Self::STILL || stands == Stands::FullScreen {
            return None;
        }
        if !std::mem::replace(&mut self.settled, true) && known.is_some() {
            self.opened = Some(stands);
        }
        self.found(known)
    }

    /// What is to be remembered of the last look, as the window closes.
    pub fn found(&mut self, known: Option<WindowPlace>) -> Option<WindowPlace> {
        let stands = self.last.filter(|_| self.settled)?;
        if self.opened == Some(stands) {
            return None;
        }
        self.opened = None;
        let place = match stands {
            Stands::FullScreen => return None,
            Stands::Free(bounds) => WindowPlace::of(bounds, false),
            Stands::Maximised(bounds) => {
                let usual = || WindowPlace::of(Bounds::centered_at(bounds.center(), USUAL.min(&bounds.size)), true);
                WindowPlace { maximised: true, ..known.unwrap_or_else(usual) }
            }
        };
        (known != Some(place)).then_some(place)
    }

    /// Forget how it was opened: its place is to be remembered from now on.
    pub fn begin(&mut self) {
        self.opened = None;
    }
}

#[cfg(test)]
mod tests {
    use super::{Bounds, Follower, Pixels, Stands, WindowBounds, WindowPlace, point, px, size};

    fn at(x: f32, y: f32, width: f32, height: f32) -> Bounds<Pixels> {
        Bounds::new(point(px(x), px(y)), size(px(width), px(height)))
    }

    fn place(x: f32, y: f32, width: f32, height: f32) -> WindowPlace {
        WindowPlace { x, y, width, height, maximised: false }
    }

    #[test]
    fn it_opens_where_it_was_while_that_is_on_a_screen() {
        let one = [at(0., 0., 1920., 1080.)];
        assert_eq!(place(300., 200., 1000., 700.).opens_at(&one, 0), (at(300., 200., 1000., 700.), Some(0)));
        // A corner of 100 by 100 is enough to get hold of it, and less is not.
        assert_eq!(place(1820., 980., 1000., 700.).opens_at(&one, 0).0, at(1820., 980., 1000., 700.));
        let middle = at(460., 190., 1000., 700.);
        assert_eq!(place(1821., 980., 1000., 700.).opens_at(&one, 0).0, middle);
        assert_eq!(place(300., -601., 1000., 700.).opens_at(&one, 0).0, middle);
    }

    #[test]
    fn a_window_whose_screen_is_gone_opens_in_the_middle_of_another() {
        let right = place(2100., 100., 1400., 900.);
        let both = [at(0., 0., 1920., 1080.), at(1920., 0., 2560., 1440.)];
        assert_eq!(right.opens_at(&both, 0), (at(2100., 100., 1400., 900.), Some(1)));
        assert_eq!(right.opens_at(&both[..1], 0), (at(260., 90., 1400., 900.), Some(0)));
    }

    #[test]
    fn screens_can_lie_to_the_left_and_above() {
        let screens = [at(0., 0., 1920., 1080.), at(-2560., -400., 2560., 1440.)];
        assert_eq!(place(-2000., -300., 1200., 800.).opens_at(&screens, 0), (at(-2000., -300., 1200., 800.), Some(1)));
        // Across two it is on the one that has more of it.
        assert_eq!(place(-300., 100., 1200., 800.).opens_at(&screens, 1).1, Some(0));
        // On none, it is in the middle of the main one.
        assert_eq!(place(-9000., 0., 1000., 640.).opens_at(&screens, 1), (at(-1780., 0., 1000., 640.), Some(1)));
    }

    #[test]
    fn on_several_screens_at_once_it_is_on_the_main_one() {
        let screens = [at(0., 25., 1440., 875.), at(0., 25., 2560., 1415.), at(0., 25., 1920., 1055.)];
        for main in 0..3 {
            assert_eq!(place(100., 60., 1200., 800.).opens_at(&screens, main), (at(100., 60., 1200., 800.), Some(main)));
        }
    }

    #[test]
    fn it_is_never_larger_than_the_screen() {
        let small = [at(0., 0., 1366., 768.)];
        assert_eq!(place(100., 50., 1300., 1200.).opens_at(&small, 0).0, at(100., 0., 1300., 768.));
        assert_eq!(place(5000., 50., 2400., 1200.).opens_at(&small, 0).0, at(0., 0., 1366., 768.));
        assert_eq!(place(0., 0., 1200., 800.).opens_at(&[at(0., 0., 800., 500.)], 0).0, at(0., 0., 800., 500.));
    }

    #[test]
    fn numbers_that_make_no_sense_do_no_harm() {
        let one = [at(0., 0., 1920., 1080.)];
        let middle = at(480., 240., 960., 600.);
        let none = f32::NAN;
        for odd in [place(none, none, none, none), place(5000., 0., -3., 0.), place(f32::INFINITY, 0., 1., 1.)] {
            assert_eq!(odd.opens_at(&one, 0), (middle, Some(0)), "{odd:?}");
        }
        assert_eq!(place(0., 0., 1e30, 1e30).opens_at(&one, 0).0, one[0]);
        // No screens, as where the system does not tell of them.
        assert_eq!(place(70., 70., 1300., 900.).opens_at(&[], 0), (at(0., 0., 1300., 900.), None));
        assert_eq!(place(9000., 70., 1300., 900.).opens_at(&one, 7), (at(0., 0., 1300., 900.), None));
    }

    /// A look at a window that is drawn as large as is said of it.
    fn look(follower: &mut Follower, stands: Stands, known: Option<WindowPlace>) -> Option<WindowPlace> {
        let drawn = match stands {
            Stands::Free(bounds) | Stands::Maximised(bounds) => bounds.size,
            Stands::FullScreen => size(px(1920.), px(1080.)),
        };
        follower.look(stands, drawn, known)
    }

    /// Three looks, in which the window stands still.
    fn stays(follower: &mut Follower, stands: Stands, known: Option<WindowPlace>) -> [Option<WindowPlace>; 3] {
        [(); 3].map(|()| look(follower, stands, known))
    }

    #[test]
    fn a_place_is_remembered_once_the_window_stands_still() {
        let mut follower = Follower::default();
        let here = place(10., 20., 1000., 700.);
        for x in 0..9 {
            assert_eq!(look(&mut follower, Stands::Free(at(x as f32, 20., 1000., 700.)), None), None, "it is being moved");
        }
        assert_eq!(stays(&mut follower, Stands::Free(at(10., 20., 1000., 700.)), None), [None, None, Some(here)]);
        assert_eq!(look(&mut follower, Stands::Free(at(10., 20., 1000., 700.)), Some(here)), None, "once");
        // Closed just after it was moved.
        assert_eq!(look(&mut follower, Stands::Free(at(50., 20., 1000., 700.)), Some(here)), None);
        assert_eq!(follower.found(Some(here)), Some(place(50., 20., 1000., 700.)));
    }

    #[test]
    fn the_size_of_the_screen_is_not_taken_for_the_windows_own() {
        let mut follower = Follower::default();
        let (here, screen) = (place(10., 20., 1000., 700.), at(0., 0., 1920., 1080.));
        assert_eq!(stays(&mut follower, Stands::Free(at(10., 20., 1000., 700.)), None)[2], Some(here));
        assert_eq!(stays(&mut follower, Stands::FullScreen, Some(here)), [None; 3]);
        assert_eq!(follower.found(Some(here)), None);
        let filled = WindowPlace { maximised: true, ..here };
        assert_eq!(stays(&mut follower, Stands::Maximised(screen), Some(here))[2], Some(filled));
        // Minimised, X11 says that it is a window of the size of the screen.
        assert_eq!(stays(&mut follower, Stands::Free(screen), Some(filled)), [None; 3]);
        assert_eq!(stays(&mut follower, Stands::Free(at(10., 20., 1000., 700.)), Some(filled))[2], Some(here));
        // Never seen otherwise, it has the usual size in the middle.
        let first = stays(&mut Follower::default(), Stands::Maximised(screen), None)[2];
        assert_eq!(first, Some(WindowPlace { maximised: true, ..place(360., 140., 1200., 800.) }));
        assert_eq!(Stands::now(WindowBounds::Windowed(screen), true), Stands::FullScreen);
    }

    /// Wayland and Windows give the size a window has otherwise while it fills
    /// the screen, so that it is no other once it is made smaller again.
    #[test]
    fn a_window_that_no_longer_fills_the_screen_is_remembered_so() {
        let (own, small, full) = (at(10., 20., 1000., 700.), size(px(1000.), px(700.)), size(px(1920.), px(1080.)));
        let here = place(10., 20., 1000., 700.);
        let filled = Some(WindowPlace { maximised: true, ..here });
        let thrice = |follower: &mut Follower, stands, drawn, known| [(); 3].map(|()| follower.look(stands, drawn, known))[2];
        let mut follower = Follower::default();
        assert_eq!(thrice(&mut follower, Stands::Free(own), small, None), Some(here));
        assert_eq!(thrice(&mut follower, Stands::Maximised(own), full, Some(here)), filled);
        // Minimised on Windows, it is still drawn for the whole screen.
        assert_eq!(thrice(&mut follower, Stands::Free(own), full, filled), None);
        assert_eq!(follower.found(filled), None, "closed like that");
        assert_eq!(thrice(&mut follower, Stands::Free(own), small, filled), Some(here));
        // The same when it opened filling the screen.
        let mut follower = Follower::default();
        assert_eq!(thrice(&mut follower, Stands::Maximised(own), full, filled), None);
        assert_eq!(thrice(&mut follower, Stands::Free(own), small, filled), Some(here));
    }

    #[test]
    fn a_window_that_is_left_where_it_opened_keeps_its_place() {
        let known = Some(place(5000., 20., 1000., 700.));
        let mut follower = Follower::default();
        // Its screen is not there today, so it is in the middle of another.
        let opened = Stands::Free(at(460., 190., 1000., 700.));
        assert_eq!(look(&mut follower, opened, known), None);
        assert_eq!(follower.found(known), None, "closed at once");
        assert_eq!(stays(&mut follower, opened, known), [None; 3]);
        assert_eq!(follower.found(known), None);
        let moved = Stands::Free(at(400., 190., 1000., 700.));
        assert_eq!(stays(&mut follower, moved, known)[2], Some(place(400., 190., 1000., 700.)));
        // Remembering was switched off and on again: where it is now counts.
        let mut follower = Follower::default();
        stays(&mut follower, opened, known);
        follower.begin();
        assert_eq!(look(&mut follower, opened, None), Some(place(460., 190., 1000., 700.)));
    }
}
