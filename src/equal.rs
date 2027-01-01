//! The equaliser apart from how it looks: curves that are kept, one for each
//! output, where a band stands on the picture, and what is said and typed of
//! it. As in the phone app, whose curves are read here and the other way round.

use serde::{Deserialize, Serialize};
use symphh_engine::equaliser::{Band, HZ, Q, Shape};

use crate::channels::Crossfeed;
use crate::config::Playback;
use crate::player::Effects;

/// An equaliser curve with a name.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Curve {
    pub name: String,
    /// Decibels for each of the ten fixed bands.
    pub gains: [f32; 10],
    /// In place of those ten, bands that stand anywhere, and the pre-amp that
    /// goes with them.
    #[serde(default)]
    pub bands: Vec<Band>,
    #[serde(default)]
    pub preamp: Option<f32>,
}

impl Curve {
    /// What is set now, under this name.
    pub fn of(name: String, effects: &Effects) -> Self {
        match effects.parametric {
            true => Self { name, gains: [0.; 10], bands: effects.bands.clone(), preamp: Some(effects.preamp) },
            false => Self { name, gains: effects.eq, bands: Vec::new(), preamp: None },
        }
    }

    /// It has bands that stand anywhere, and not the ten fixed ones.
    pub fn is_free(&self) -> bool {
        !self.bands.is_empty()
    }

    pub fn is_on(&self, effects: &Effects) -> bool {
        match self.is_free() {
            true => effects.parametric && self.bands == effects.bands,
            false => !effects.parametric && self.gains == effects.eq,
        }
    }

    /// A curve is picked to be heard, so the equaliser goes on with it.
    pub fn set(&self, effects: &mut Effects) {
        effects.parametric = self.is_free();
        match self.is_free() {
            true => effects.bands = self.bands.clone(),
            false => effects.eq = self.gains,
        }
        effects.preamp = self.preamp.unwrap_or(effects.preamp);
        effects.eq_on = true;
    }
}

/// Put it among the others, in the place of one of the same name.
pub fn keep(curves: &mut Vec<Curve>, new: Curve) {
    match curves.iter_mut().find(|curve| curve.name == new.name) {
        Some(old) => *old = new,
        None => curves.push(new),
    }
}

/// How the sound was set for one output.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Tuned {
    /// The output, by its `outputs::Place::key`.
    pub output: String,
    pub on: bool,
    pub gains: [f32; 10],
    pub parametric: bool,
    pub bands: Vec<Band>,
    pub preamp: f32,
    pub balance: f32,
    /// Not there in what was noted before there were these.
    #[serde(default)]
    pub bass: f32,
    #[serde(default)]
    pub treble: f32,
    #[serde(default = "as_it_came")]
    pub width: f32,
    #[serde(default)]
    pub crossfeed: Crossfeed,
}

fn as_it_came() -> f32 {
    Effects::default().width
}

impl Tuned {
    pub fn of(output: String, effects: &Effects) -> Self {
        Self {
            output,
            on: effects.eq_on,
            gains: effects.eq,
            parametric: effects.parametric,
            bands: effects.bands.clone(),
            preamp: effects.preamp,
            balance: effects.balance,
            bass: effects.bass,
            treble: effects.treble,
            width: effects.width,
            crossfeed: effects.crossfeed,
        }
    }

    pub fn set(&self, effects: &mut Effects) {
        (effects.eq_on, effects.eq) = (self.on, self.gains);
        (effects.parametric, effects.bands) = (self.parametric, self.bands.clone());
        (effects.preamp, effects.balance) = (self.preamp, self.balance);
        (effects.bass, effects.treble) = (self.bass, self.treble);
        (effects.width, effects.crossfeed) = (self.width, self.crossfeed);
    }
}

/// Note how the sound is set for an output, in the place of what was noted.
pub fn note(tuned: &mut Vec<Tuned>, now: Tuned) {
    match tuned.iter_mut().find(|tuned| tuned.output == now.output) {
        Some(before) => *before = now,
        None => tuned.push(now),
    }
}

/// The settings with the equaliser and pre-amp that `of` has.
pub fn with_equaliser_of(playback: Playback, of: &Playback) -> Playback {
    let Effects { eq_on, eq, parametric, bands, preamp, .. } = of.effects.clone();
    let effects = Effects { eq_on, eq, parametric, bands, preamp, ..playback.effects.clone() };
    Playback { effects, ..playback }
}

/// The bands that the parametric equaliser begins with. They change nothing yet.
pub fn first_bands() -> Vec<Band> {
    let peak = |hz| Band::peak(hz, 0., 1.);
    let shelf = |shape, hz| Band { shape, hz, gain: 0., q: 0.7 };
    vec![shelf(Shape::LowShelf, 100.), peak(300.), peak(1000.), peak(3000.), shelf(Shape::HighShelf, 10_000.)]
}

/// Where a new band is of most use: in the middle of the widest gap, by how
/// far apart frequencies sound.
pub fn widest_gap(bands: &[Band]) -> f32 {
    let mut at: Vec<f32> = bands.iter().map(|band| band.hz).chain([HZ.0, HZ.1]).collect();
    at.sort_by(f32::total_cmp);
    let gap = at.windows(2).max_by(|a, b| (a[1] / a[0]).total_cmp(&(b[1] / b[0])));
    let hz = gap.map_or(1000., |gap| (gap[0] * gap[1]).sqrt());
    // To two digits: 1,300 and not 1,284.
    let step = 10f32.powf(hz.log10().floor() - 1.);
    (hz / step).round() * step
}

/// The place of the band that stands nearest to a frequency, or 0.
pub fn closest(bands: &[Band], hz: f32) -> usize {
    let far = |band: &Band| (band.hz / hz).ln().abs();
    (0..bands.len()).min_by(|a, b| far(&bands[*a]).total_cmp(&far(&bands[*b]))).unwrap_or(0)
}

/// How far along a frequency stands, 0..=1, by how far apart they sound.
pub fn part_of(hz: f32) -> f32 {
    ((hz / HZ.0).ln() / (HZ.1 / HZ.0).ln()).clamp(0., 1.)
}

/// The frequency there, to a number that can be said.
pub fn hz_at(part: f32) -> f32 {
    let hz = HZ.0 * (HZ.1 / HZ.0).powf(part.clamp(0., 1.));
    let step = match hz {
        low if low < 200. => 1.,
        low if low < 1000. => 5.,
        middle if middle < 5000. => 10.,
        _ => 50.,
    };
    ((hz / step).round() * step).clamp(HZ.0, HZ.1)
}

/// "105", "3.1k".
pub fn called(hz: f32) -> String {
    if hz >= 1000. { format!("{}k", (hz / 100.).round() / 10.) } else { format!("{}", hz.round()) }
}

/// "105 Hz", "3,070 Hz".
pub fn said_hz(hz: f32) -> String {
    format!("{} Hz", crate::words::thousands(hz.round() as usize))
}

/// "+6.5 dB", "−2.7 dB", "0 dB".
pub fn said_db(db: f32) -> String {
    match tenth(db) {
        0. => "0 dB".into(),
        up if up > 0. => format!("+{up:.1} dB"),
        down => format!("−{:.1} dB", -down),
    }
}

pub fn tenth(db: f32) -> f32 {
    (db * 10.).round() / 10.
}

/// The next tenth of a decibel that is not below it.
pub fn tenth_up(db: f32) -> f32 {
    (db * 10. - 0.01).ceil() / 10.
}

/// How wide a peak of this Q is between the points where half its gain is
/// left, in octaves.
pub fn octaves(q: f32) -> f32 {
    2. * (1. / (2. * q)).asinh() / std::f32::consts::LN_2
}

/// The Q of a peak that is so many octaves wide.
fn q_of_octaves(octaves: f32) -> f32 {
    1. / (2. * (octaves * std::f32::consts::LN_2 / 2.).sinh())
}

/// Q from its power of ten, to two digits after the point.
pub fn q_of(power: f32) -> f32 {
    hundredth(10f32.powf(power))
}

fn hundredth(q: f32) -> f32 {
    ((q * 100.).round() / 100.).clamp(Q.0, Q.1)
}

/// "2.4 octaves" for a peak, "Q 0.70" for a shelf, whose Q says how steep it is.
pub fn said_width(band: &Band) -> String {
    match (band.shape, octaves(band.q)) {
        (Shape::Peak, wide) if wide < 1. => format!("{wide:.2} octaves"),
        (Shape::Peak, wide) => format!("{wide:.1} octaves"),
        _ => format!("Q {:.2}", band.q),
    }
}

/// The number at the start of what was typed, and what comes after it.
/// Points and commas are read as people write them: "3,070", "1.2", "−2,5".
fn number(text: &str) -> Option<(f32, String)> {
    let text = text.trim().to_lowercase().replace('−', "-").replace(' ', "");
    let end = text.find(|c: char| !(c.is_ascii_digit() || matches!(c, '-' | '+' | '.' | ','))).unwrap_or(text.len());
    let (digits, rest) = text.split_at(end);
    // A comma with three digits after it sets thousands apart, any other is a point.
    let thousands = digits.rsplit_once(',').is_some_and(|(_, after)| after.len() == 3 && !digits.starts_with("0,"));
    let digits = if thousands { digits.replace(',', "") } else { digits.replace(',', ".") };
    let value: f32 = digits.parse().ok()?;
    value.is_finite().then(|| (value, rest.to_string()))
}

/// "125", "125 Hz", "3,070", "1.2k", "1.2 kHz".
pub fn typed_hz(text: &str) -> Option<f32> {
    let (value, unit) = number(text)?;
    let hz = match unit.as_str() {
        "" | "hz" | "h" => value,
        "k" | "khz" => value * 1000.,
        _ => return None,
    };
    (hz > 0.).then(|| hz.clamp(HZ.0, HZ.1))
}

/// "-2.7", "+6 dB".
pub fn typed_db(text: &str) -> Option<f32> {
    let (value, unit) = number(text)?;
    matches!(unit.as_str(), "" | "db" | "d").then(|| tenth(value))
}

/// The Q of what was typed as a width: "2.4", "2.4 octaves", "Q 0.55", and for
/// a shelf, which has no octaves, a bare number is a Q.
pub fn typed_width(text: &str, shape: Shape) -> Option<f32> {
    let text = text.trim().to_lowercase();
    let as_q = text.strip_prefix('q').map(|rest| rest.trim_start_matches([' ', '=', ':']));
    let (value, unit) = number(as_q.unwrap_or(&text))?;
    let known = unit.is_empty() || "octaves".starts_with(&unit);
    if value <= 0. || !known {
        return None;
    }
    let is_q = as_q.is_some() || (unit.is_empty() && shape != Shape::Peak);
    Some(hundredth(if is_q { value } else { q_of_octaves(value) }))
}

/// Whose profile a file holds, by its name: AutoEq calls them
/// "Sennheiser HD 600 ParametricEQ.txt".
pub fn name_of_file(stem: &str) -> String {
    let mut name = stem.replace('_', " ");
    for kind in ["ParametricEQ", "GraphicEQ", "FixedBandEQ"] {
        name = name.replace(kind, "");
    }
    let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
    if name.is_empty() { "Profile".into() } else { name }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn free(name: &str, gain: f32) -> Curve {
        Curve { name: name.into(), gains: [0.; 10], bands: vec![Band::peak(1000., gain, 1.)], preamp: Some(-gain) }
    }

    #[test]
    fn a_curve_of_either_kind_is_set_and_known_again() {
        let mut effects = Effects { preamp: -2., ..Default::default() };
        let (profile, ten) = (free("IEM", 5.), Curve { name: "Warm".into(), gains: [2.; 10], bands: vec![], preamp: None });
        profile.set(&mut effects);
        assert!(profile.is_on(&effects) && !ten.is_on(&effects) && effects.eq_on);
        assert_eq!(effects.preamp, -5.);
        assert_eq!(Curve::of("IEM".into(), &effects), profile);
        ten.set(&mut effects);
        assert!(ten.is_on(&effects) && !profile.is_on(&effects));
        assert_eq!(effects.preamp, -5., "ten bands say nothing of it");
        assert_eq!(Curve::of("Warm".into(), &effects), ten);
    }

    #[test]
    fn a_curve_takes_the_place_of_its_namesake() {
        let mut curves = vec![free("A", 1.), free("B", 2.)];
        keep(&mut curves, free("A", 3.));
        keep(&mut curves, free("C", 4.));
        assert_eq!(curves, [free("A", 3.), free("B", 2.), free("C", 4.)]);
    }

    #[test]
    fn each_output_has_its_own() {
        let speakers = Effects { balance: 0.2, bass: 3., ..Default::default() };
        let (mut tuned, mut effects) = (Vec::new(), speakers.clone());
        note(&mut tuned, Tuned::of("speakers".into(), &effects));
        free("IEM", 5.).set(&mut effects);
        (effects.bass, effects.treble, effects.width) = (-1.5, 2., 1.4);
        effects.crossfeed = Crossfeed::Medium;
        note(&mut tuned, Tuned::of("ears".into(), &effects));
        note(&mut tuned, Tuned::of("ears".into(), &effects));
        assert_eq!(tuned.len(), 2);
        let before = effects.clone();
        tuned[0].set(&mut effects);
        assert_eq!(effects, speakers);
        tuned[1].set(&mut effects);
        assert_eq!(effects, before);
    }

    #[test]
    fn what_was_noted_for_an_output_before_there_was_more_to_set_is_read() {
        let old = r#"{"output":"ears","on":true,"gains":[1,1,1,1,1,1,1,1,1,1],"parametric":false,"bands":[],
            "preamp":-2.0,"balance":0.1}"#;
        let tuned: Tuned = serde_json::from_str(old).unwrap();
        let mut effects = Effects { bass: 6., treble: 6., width: 0., crossfeed: Crossfeed::Strong, ..Default::default() };
        tuned.set(&mut effects);
        assert_eq!(effects, Effects { eq_on: true, eq: [1.; 10], preamp: -2., balance: 0.1, ..Default::default() });
    }

    #[test]
    fn a_reset_of_the_playback_tab_leaves_the_equaliser() {
        let mut playback = Playback { crossfade: 3., ..Playback::default() };
        free("IEM", 5.).set(&mut playback.effects);
        playback.effects.mono = true;
        (playback.effects.bass, playback.effects.treble, playback.effects.width) = (3., -3., 0.5);
        playback.effects.crossfeed = Crossfeed::Light;
        let reset = with_equaliser_of(Playback::default(), &playback);
        assert_eq!((reset.crossfade, reset.effects.mono), (0., false));
        let Effects { bass, treble, width, crossfeed, .. } = reset.effects;
        assert_eq!((bass, treble, width, crossfeed), (0., 0., 1., Crossfeed::Off), "they stand on that tab");
        assert!(free("IEM", 5.).is_on(&reset.effects) && reset.effects.eq_on);
        assert_eq!(reset.effects.preamp, -5.);
    }

    #[test]
    fn a_new_band_goes_where_there_is_none() {
        assert_eq!(widest_gap(&[]), 630.);
        assert_eq!(widest_gap(&[Band::peak(630., 0., 1.)]), 3500.);
        let mut bands = first_bands();
        let new = widest_gap(&bands);
        assert!(bands.iter().all(|band| band.hz != new));
        bands.push(Band::peak(new, 0., 1.));
        assert_ne!(widest_gap(&bands), new);
    }

    #[test]
    fn the_nearest_band_is_the_one_that_sounds_nearest() {
        let bands = [Band::peak(100., 0., 1.), Band::peak(1000., 0., 1.), Band::peak(4000., 0., 1.)];
        assert_eq!([90., 400., 1900., 2100., 20_000.].map(|hz| closest(&bands, hz)), [0, 1, 1, 2, 2]);
        assert_eq!(closest(&[], 100.), 0);
    }

    #[test]
    fn a_frequency_comes_back_from_its_place() {
        for hz in [20., 105., 440., 1000., 3070., 10_000., 20_000.] {
            assert_eq!(hz_at(part_of(hz)), hz);
        }
        assert_eq!((hz_at(-1.), hz_at(2.)), (20., 20_000.));
        assert_eq!([105., 1000., 3071., 16_000.].map(called), ["105", "1k", "3.1k", "16k"]);
    }

    #[test]
    fn a_band_says_what_it_is_set_to() {
        assert_eq!([said_hz(105.), said_hz(3070.)], ["105 Hz", "3,070 Hz"]);
        assert_eq!([6.5, -2.7, 0., -0.04].map(said_db), ["+6.5 dB", "−2.7 dB", "0 dB", "0 dB"]);
        let shelf = Band { shape: Shape::LowShelf, q: 0.7, ..Band::default() };
        let wide = [Band::peak(125., 0., 0.55), Band::peak(125., 0., 4.32), shelf].map(|band| said_width(&band));
        assert_eq!(wide, ["2.4 octaves", "0.33 octaves", "Q 0.70"]);
        assert_eq!([q_of(0.), q_of(-1.), q_of(1.), q_of(9.)], [1., 0.1, 10., 10.]);
        assert_eq!([tenth_up(6.), tenth_up(6.03), tenth_up(5.96)], [6., 6.1, 6.]);
    }

    #[test]
    fn what_is_typed_is_understood() {
        let hertz = ["125", "125 Hz", "3,070 Hz", "1.2k", "1,2 kHz", "5", "99999"].map(typed_hz);
        assert_eq!(hertz, [125., 125., 3070., 1200., 1200., 20., 20_000.].map(Some));
        assert_eq!(["", "loud", "-5", "12 dB", "0"].map(typed_hz), [None; 5]);
        assert_eq!(["-2.7", "−2,7 dB", "+6", " 3 dB "].map(typed_db), [-2.7, -2.7, 6., 3.].map(Some));
        assert_eq!(["", "-", "2 Hz", "1.2.3"].map(typed_db), [None; 4]);
    }

    #[test]
    fn a_width_is_typed_as_octaves_or_as_a_q() {
        let peak = |text| typed_width(text, Shape::Peak);
        assert_eq!([peak("Q 0.55"), peak("q=1.41"), peak("q4,32")], [Some(0.55), Some(1.41), Some(4.32)]);
        let one = peak("1 octave").unwrap();
        assert!((octaves(one) - 1.).abs() < 0.01 && peak("1") == Some(one) && peak("1 oct") == Some(one));
        assert_eq!([peak("0"), peak("wide"), peak("-1"), peak("2 dB")], [None; 4]);
        assert_eq!(typed_width("0.7", Shape::LowShelf), Some(0.7));
        assert_eq!([peak("q 99"), peak("q 0.01")], [Some(10.), Some(0.1)]);
    }

    #[test]
    fn what_a_band_says_can_be_typed_back() {
        for q in [0.1, 0.55, 0.7, 1., 1.41, 3.] {
            let band = Band::peak(3070., -2.7, q);
            assert_eq!(typed_hz(&said_hz(band.hz)), Some(band.hz));
            assert_eq!(typed_db(&said_db(band.gain)), Some(band.gain));
            let back = Band { q: typed_width(&said_width(&band), Shape::Peak).unwrap(), ..band };
            assert_eq!(said_width(&back), said_width(&band));
        }
    }

    #[test]
    fn a_file_gives_a_profile_its_name() {
        let names = ["Sennheiser HD 600 ParametricEQ", "Moondrop_Aria_GraphicEQ", "my curve", "ParametricEQ"].map(name_of_file);
        assert_eq!(names, ["Sennheiser HD 600", "Moondrop Aria", "my curve", "Profile"]);
    }

    #[test]
    fn a_curve_of_the_phone_app_is_read() {
        let curve: Curve = serde_json::from_str(r#"{"name":"Warm","gains":[1,1,1,1,1,1,1,1,1,1]}"#).unwrap();
        assert_eq!(curve, Curve { name: "Warm".into(), gains: [1.; 10], bands: vec![], preamp: None });
    }
}
