//! The curve of the parametric equaliser: a point for each band, which the
//! mouse moves to another frequency and up and down.

use std::cell::Cell;
use std::rc::Rc;

use gpui_kit::component::v_flex;
use gpui_kit::prelude::*;
use gpui_kit::*;
use symphh_engine::equaliser::{self, Band, GAIN};

use crate::equal::{called, hz_at, part_of, tenth};
use crate::material::Palette;

/// How many points the curve is drawn through.
const POINTS: usize = 600;
/// How far from a band's point the mouse still takes hold of it.
const REACH: f32 = 16.;
/// How far the mouse goes before it moves the band: a click only picks it.
const SLACK: f32 = 3.;
/// The room for the decibels at the left.
const SIDE: Pixels = px(30.);

/// What the mouse does to a band.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Touch {
    Picked(usize),
    Moved(usize, Band),
    /// Let go: it is time to save it.
    Done(usize, Band),
}

/// The mouse on one of the points.
#[derive(Clone, Copy)]
struct Held {
    n: usize,
    /// Where it took hold, and how the band was then.
    from: Point<Pixels>,
    band: Band,
    /// How the band is now.
    now: Band,
    /// It has gone far enough to move the band.
    pulls: bool,
    /// The most decibels that showed. The scale stays as it is meanwhile.
    most: f32,
}

/// Who has hold of which band. The page keeps it, since what is drawn is made
/// anew with each frame.
#[derive(Clone, Default)]
pub struct Grasp(Rc<Cell<Option<Held>>>);

/// How many decibels up and down there have to be room for.
fn most_of(bands: &[Band], curve: &[f32]) -> f32 {
    let all = bands.iter().map(|band| band.gain).chain(curve.iter().copied());
    if all.fold(0f32, |most, db| most.max(db.abs())) <= 12. { 12. } else { GAIN.1 }
}

/// Where each band's point stands on a picture of this size.
fn places(bands: &[Band], most: f32, size: Size<Pixels>) -> Vec<Point<Pixels>> {
    let at = |band: &Band| point(size.width * part_of(band.hz), size.height * down(band.gain, most));
    bands.iter().map(at).collect()
}

/// How far down so many decibels stand, 0..=1.
fn down(db: f32, most: f32) -> f32 {
    0.5 - (db / most).clamp(-1., 1.) / 2.
}

/// The band whose point is nearest, if one is near enough. The chosen one
/// comes first where several lie on each other.
fn nearest(places: &[Point<Pixels>], at: Point<Pixels>, chosen: usize) -> Option<usize> {
    let far = |n: usize| {
        let by = places[n] - at;
        f32::from(by.x).hypot(f32::from(by.y)) - if n == chosen { REACH / 3. } else { 0. }
    };
    let n = (0..places.len()).min_by(|a, b| far(*a).total_cmp(&far(*b)))?;
    (far(n) <= REACH).then_some(n)
}

/// How a band is after the mouse went `by` on a picture of this size.
fn moved(band: Band, most: f32, by: Point<Pixels>, size: Size<Pixels>) -> Band {
    let aside = f32::from(by.x) / f32::from(size.width).max(1.);
    // Going straight up leaves the frequency what it was, to the last digit.
    let hz = if aside == 0. { band.hz } else { hz_at(part_of(band.hz) + aside) };
    let gain = band.gain - f32::from(by.y) / f32::from(size.height).max(1.) * most * 2.;
    Band { hz, gain: tenth(gain.clamp(-most, most)), ..band }
}

/// `chosen` is the band whose own part of the curve is shown. `on` is told
/// what the mouse does.
pub fn graph(
    grasp: &Grasp,
    bands: &[Band],
    chosen: usize,
    lit: bool,
    high: Pixels,
    p: Palette,
    on: impl Fn(Touch, &mut Window, &mut App) + 'static,
) -> Div {
    let at = equaliser::spread(POINTS);
    let curve = equaliser::curve(bands, &at);
    let holds = grasp.0.get();
    let alone = bands.get(chosen).map(|band| equaliser::curve(&[*band], &at)).unwrap_or_default();
    let most = holds.map_or_else(|| most_of(bands, &curve), |held| held.most);
    let strength = if lit { 1. } else { 0.4 };

    let shown = bands.to_vec();
    let picture = canvas(
        |_, _, _| (),
        move |bounds, _, window, _| {
            let (left, top, size) = (bounds.origin.x, bounds.origin.y, bounds.size);
            let y = |db: f32| top + size.height * down(db, most);
            let x = |n: usize| left + size.width * (n as f32 / (POINTS - 1) as f32);
            for (db, clear) in [(most, 0.35), (most / 2., 0.35), (0., 0.9), (-most / 2., 0.35), (-most, 0.35)] {
                let across = Bounds::new(point(left, y(db) - px(0.5)), gpui_kit::size(size.width, px(1.)));
                window.paint_quad(fill(across, p.outline_variant.opacity(clear)));
            }
            for hz in [50., 100., 200., 500., 1000., 2000., 5000., 10_000.] {
                let up = Bounds::new(
                    point(left + size.width * part_of(hz) - px(0.5), top),
                    gpui_kit::size(px(1.), size.height),
                );
                window.paint_quad(fill(up, p.outline_variant.opacity(0.35)));
            }
            let mut under = |curve: &[f32], colour: Hsla| {
                let mut area = PathBuilder::fill();
                area.move_to(point(left, y(0.)));
                curve.iter().enumerate().for_each(|(n, db)| area.line_to(point(x(n), y(*db))));
                area.line_to(point(left + size.width, y(0.)));
                area.close();
                if let Ok(area) = area.build() {
                    window.paint_path(area, colour);
                }
            };
            under(&curve, p.primary.opacity(0.16 * strength));
            under(&alone, p.on_secondary_container.opacity(0.16 * strength));
            let mut over = PathBuilder::stroke(px(2.));
            for (n, db) in curve.iter().enumerate() {
                let to = point(x(n), y(*db));
                if n == 0 { over.move_to(to) } else { over.line_to(to) }
            }
            if let Ok(over) = over.build() {
                window.paint_path(over, p.primary.opacity(strength));
            }
            let places = places(&shown, most, size);
            let mut dot = |at: Point<Pixels>, wide: f32, colour: Hsla| {
                let corner = point(left + at.x - px(wide / 2.), top + at.y - px(wide / 2.));
                let round = Bounds::new(corner, gpui_kit::size(px(wide), px(wide)));
                window.paint_quad(fill(round, colour).corner_radii(px(wide / 2.)));
            };
            for (_, at) in places.iter().enumerate().filter(|(n, _)| *n != chosen) {
                dot(*at, 13., p.surface_container_low);
                dot(*at, 9., p.primary.opacity(strength));
            }
            if let Some(at) = places.get(chosen) {
                let wide = if holds.is_some() { 19. } else { 15. };
                dot(*at, wide + 4., p.surface_container_low);
                dot(*at, wide, p.on_secondary_container.opacity(strength));
            }
        },
    )
    .size_full();

    let small = |text: String| {
        div().text_size(px(10.5)).line_height(px(14.)).whitespace_nowrap().text_color(p.on_surface_variant).child(text)
    };
    let decibels = [most, most / 2., 0., -most / 2., -most].map(|db| {
        let said = match db {
            0. => "0".to_string(),
            up if up > 0. => format!("+{up}"),
            low => format!("−{}", -low),
        };
        small(said).absolute().right(px(8.)).top(relative(down(db, most))).mt(px(-7.))
    });
    const WORD: f32 = 40.;
    let hertz = [50., 100., 200., 500., 1000., 2000., 5000., 10_000.].map(|hz| {
        small(called(hz)).absolute().top_0().left(relative(part_of(hz))).ml(px(-WORD / 2.)).w(px(WORD)).text_center()
    });
    // They only show that a point can be taken: the layer over them does it.
    let hands = bands.iter().map(|band| {
        div()
            .absolute()
            .left(relative(part_of(band.hz)))
            .top(relative(down(band.gain, most)))
            .ml(px(-REACH / 2.))
            .mt(px(-REACH / 2.))
            .size(px(REACH))
            .cursor_pointer()
    });
    v_flex()
        .w_full()
        .gap(px(6.))
        .child(
            h_line()
                .h(high)
                .child(div().relative().flex_none().w(SIDE).h_full().children(decibels))
                .child(
                    div()
                        .relative()
                        .flex_1()
                        .min_w_0()
                        .h_full()
                        .child(picture)
                        .children(hands)
                        .child(layer(grasp, bands.to_vec(), chosen, most, on)),
                ),
        )
        .child(
            h_line()
                .h(px(14.))
                .child(div().flex_none().w(SIDE))
                .child(div().relative().flex_1().min_w_0().h_full().children(hertz)),
        )
}

fn h_line() -> Div {
    div().flex().w_full()
}

/// What lies over the picture and follows the mouse, also where it leaves it.
fn layer(
    grasp: &Grasp,
    bands: Vec<Band>,
    chosen: usize,
    most: f32,
    on: impl Fn(Touch, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let grasp = grasp.0.clone();
    let listen = move |bounds: Bounds<Pixels>, hitbox: Hitbox, window: &mut Window, _: &mut App| {
        let on = Rc::new(on);
        window.on_mouse_event({
            let (grasp, on) = (grasp.clone(), on.clone());
            move |event: &MouseDownEvent, phase, window, cx| {
                if !phase.bubble() || event.button != MouseButton::Left || !hitbox.is_hovered(window) {
                    return;
                }
                let there = places(&bands, most, bounds.size);
                let Some(n) = nearest(&there, event.position - bounds.origin, chosen) else { return };
                cx.stop_propagation();
                let band = bands[n];
                grasp.set(Some(Held { n, from: event.position, band, now: band, pulls: false, most }));
                on(Touch::Picked(n), window, cx);
            }
        });
        window.on_mouse_event({
            let (grasp, on) = (grasp.clone(), on.clone());
            move |event: &MouseMoveEvent, phase, window, cx| {
                let Some(mut held) = grasp.get().filter(|_| phase.bubble()) else { return };
                if event.pressed_button != Some(MouseButton::Left) {
                    // It was let go where nothing told of it.
                    grasp.set(None);
                    on(Touch::Done(held.n, held.now), window, cx);
                    return;
                }
                let by = event.position - held.from;
                held.pulls |= f32::from(by.x).hypot(f32::from(by.y)) >= SLACK;
                if held.pulls {
                    held.now = moved(held.band, held.most, by, bounds.size);
                    grasp.set(Some(held));
                    on(Touch::Moved(held.n, held.now), window, cx);
                }
            }
        });
        window.on_mouse_event(move |event: &MouseUpEvent, phase, window, cx| {
            if phase.bubble()
                && event.button == MouseButton::Left
                && let Some(held) = grasp.take()
            {
                on(Touch::Done(held.n, held.now), window, cx);
            }
        });
    };
    canvas(|bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal), listen)
        .absolute()
        .top_0()
        .left_0()
        .size_full()
}

#[cfg(test)]
mod tests {
    use super::{Band, most_of, moved, nearest, places};
    use crate::equal::part_of;
    use gpui_kit::{point, px, size};

    #[test]
    fn the_mouse_takes_the_band_it_is_on() {
        let bands = [Band::peak(100., 6., 1.), Band::peak(10_000., 0., 1.), Band::peak(10_000., 0., 2.)];
        let there = places(&bands, 12., size(px(300.), px(200.)));
        assert_eq!(there[0], point(px(300. * part_of(100.)), px(50.)));
        assert_eq!(nearest(&there, there[0] + point(px(9.), px(9.)), 0), Some(0));
        assert_eq!(nearest(&there, there[1], 2), Some(2), "of two on one place the chosen one");
        assert_eq!(nearest(&there, there[1], 0), Some(1));
        assert_eq!(nearest(&there, point(px(150.), px(190.)), 0), None);
        assert_eq!(nearest(&[], point(px(0.), px(0.)), 0), None);
    }

    #[test]
    fn a_band_goes_where_the_mouse_goes() {
        let picture = size(px(300.), px(240.));
        let band = Band::peak(3071., 2., 1.4);
        let to = |x: f32, y: f32| moved(band, 12., point(px(x), px(y)), picture);
        assert_eq!(to(0., -10.), Band::peak(3071., 3., 1.4));
        assert_eq!(to(-100., 0.).hz, 305.);
        assert_eq!(to(999., 999.), Band::peak(20_000., -12., 1.4));
    }

    #[test]
    fn there_is_room_for_what_is_loud() {
        assert_eq!(most_of(&[Band::peak(100., 6., 1.)], &[5.]), 12.);
        assert_eq!(most_of(&[Band::peak(100., -14., 1.)], &[]), 20.);
        assert_eq!(most_of(&[], &[13.]), 20.);
    }
}
