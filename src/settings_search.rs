//! Finding a setting by what is typed into the field on the Settings page.

/// Spellings the app uses, each with the American one that is found as well.
/// Parts of words, so that one line serves "equaliser" and "equalisers" alike.
const SPELLINGS: [(&str, &str); 7] = [
    ("colour", "color"),
    ("centre", "center"),
    ("levell", "level"),
    ("equalis", "equaliz"),
    ("normalis", "normaliz"),
    ("romanis", "romaniz"),
    ("visualis", "visualiz"),
];

/// What a setting is found by: its name, its description, its choices. Kept
/// in lower case, with the American spellings beside the app's own and words
/// with a hyphen also without it.
pub struct Words(String);

impl Words {
    pub fn new(parts: &[&str]) -> Self {
        let mut words = Self(String::new());
        for part in parts {
            words.add(part);
        }
        words
    }

    pub fn add(&mut self, part: &str) {
        let part = part.to_lowercase();
        let american = SPELLINGS.iter().fold(part.clone(), |text, (ours, theirs)| text.replace(ours, theirs));
        let joined = part.replace('-', "");
        for variant in [&american, &joined] {
            if *variant != part {
                self.push(variant);
            }
        }
        self.push(&part);
    }

    /// Parts are kept a space apart, so no word is found across two of them.
    fn push(&mut self, text: &str) {
        self.0.push_str(text);
        self.0.push(' ');
    }

    /// Whether every word of `query` is in these, whole or in part.
    pub fn found_by(&self, query: &str) -> bool {
        query.to_lowercase().split_whitespace().all(|word| self.0.contains(word) || self.0.contains(&word.replace('-', "")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn theme() -> Words {
        Words::new(&["Theme", "Black is dark with true-black surfaces, for OLED screens.", "System Light Dark Black"])
    }

    #[test]
    fn a_setting_is_found_by_its_name_its_description_and_its_choices() {
        for query in ["theme", "THEME", "oled", "Light", "  theme  "] {
            assert!(theme().found_by(query), "{query}");
        }
        assert!(!theme().found_by("crossfade"));
    }

    #[test]
    fn every_word_is_needed_and_their_order_is_not() {
        assert!(theme().found_by("oled theme"));
        assert!(!theme().found_by("theme crossfade"));
    }

    #[test]
    fn part_of_a_word_is_enough() {
        let crossfade = Words::new(&["Crossfade", "The end of one track overlaps the start of the next."]);
        assert!(crossfade.found_by("fade"));
        assert!(crossfade.found_by("cross fade"));
    }

    /// The page is searched with every letter typed, so a spelling has to be
    /// found all the way to its end and not only once it is whole.
    #[test]
    fn british_and_american_spellings_are_found_as_they_are_typed() {
        for (name, spellings) in [
            ("Colour style", ["colour", "color"]),
            ("Equaliser", ["equaliser", "equalizer"]),
            ("Visualiser colours", ["visualiser colours", "visualizer colors"]),
            ("Romanise Chinese, Japanese and Korean", ["romanise", "romanize"]),
            ("Volume levelling", ["levelling", "leveling"]),
            ("Centre", ["centre", "center"]),
        ] {
            let words = Words::new(&[name]);
            for spelling in spellings {
                for typed in 1..=spelling.len() {
                    assert!(words.found_by(&spelling[..typed]), "{} for {name}", &spelling[..typed]);
                }
            }
        }
    }

    #[test]
    fn hyphens_can_be_left_out_or_put_in() {
        assert!(Words::new(&["Pre-amp"]).found_by("preamp"));
        assert!(Words::new(&["Pre-amp"]).found_by("pre-amp"));
        assert!(Words::new(&["Crossfade"]).found_by("cross-fade"));
    }

    #[test]
    fn words_added_later_count_as_well() {
        let mut words = theme();
        assert!(!words.found_by("dark mode"));
        words.add("mode");
        assert!(words.found_by("dark mode"));
    }
}
