//! Latin-script pronunciation for Chinese, Japanese and Korean lyric lines,
//! shown under the original line.
//!
//! - Korean: Revised Romanization, syllable by syllable, with the common
//!   carry-over of a final consonant onto a following vowel.
//! - Chinese: pinyin with tone marks (the most common reading of each character).
//! - Japanese: words are split and read with a dictionary (so kanji get their
//!   reading), then written in Hepburn-style romaji. Which dictionary is the
//!   user's choice, and may be none: kana are then still read, kanji are not.

use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, RwLock};

use anyhow::{Result, anyhow};
use pinyin::ToPinyin as _;

use crate::dictionary::Dictionary;

fn is_hangul(c: char) -> bool {
    ('\u{AC00}'..='\u{D7A3}').contains(&c)
}

fn is_kana(c: char) -> bool {
    ('\u{3041}'..='\u{3096}').contains(&c) || ('\u{30A1}'..='\u{30FA}').contains(&c) || c == 'ー'
}

fn is_han(c: char) -> bool {
    ('\u{4E00}'..='\u{9FFF}').contains(&c) || ('\u{3400}'..='\u{4DBF}').contains(&c)
}

/// Does any of these lines contain kana? Then Han characters in them are
/// Japanese kanji, not Chinese.
pub fn looks_japanese<'a>(lines: impl IntoIterator<Item = &'a str>) -> bool {
    lines.into_iter().any(|line| line.chars().any(|c| is_kana(c) && c != 'ー'))
}

/// A dictionary opened for reading Japanese with.
pub struct Reader {
    kind: Dictionary,
    segmenter: lindera::segmenter::Segmenter,
}

/// What Japanese lines are read with, and how many times that has changed.
static READER: RwLock<Option<Arc<Reader>>> = RwLock::new(None);
static GENERATION: AtomicU64 = AtomicU64::new(0);

/// In the tests the reader starts as the real IPADIC, built into the test
/// program, so that they need nothing installed.
#[cfg(test)]
static TESTS_START: std::sync::Once = std::sync::Once::new();

#[cfg(test)]
fn current_reader_for_tests() -> Option<Reader> {
    let dictionary = lindera::dictionary::load_dictionary("embedded://ipadic").ok()?;
    let segmenter = lindera::segmenter::Segmenter::new(lindera::mode::Mode::Normal, dictionary, None);
    Some(Reader { kind: Dictionary::Ipadic, segmenter })
}

/// Open the dictionary kept in `folder`. Its large parts are mapped from the
/// files, not read into memory.
pub fn open(kind: Dictionary, folder: &Path) -> Result<Reader> {
    let dictionary = lindera::dictionary::load_fs_dictionary(folder)
        .map_err(|err| anyhow!("opening the dictionary in {}: {err}", folder.display()))?;
    let segmenter = lindera::segmenter::Segmenter::new(lindera::mode::Mode::Normal, dictionary, None);
    Ok(Reader { kind, segmenter })
}

/// Read Japanese with `reader` from now on, or with none.
pub fn set_reader(reader: Option<Reader>) {
    #[cfg(test)]
    TESTS_START.call_once(|| {});
    if let Ok(mut current) = READER.write() {
        *current = reader.map(Arc::new);
    }
    GENERATION.fetch_add(1, Ordering::SeqCst);
}

/// Which dictionary is being read with.
#[cfg(test)]
pub fn reader_kind() -> Option<Dictionary> {
    reader().map(|reader| reader.kind)
}

/// A number that goes up each time the reader is changed. Readings worked
/// out before a change are out of date after it.
pub fn generation() -> u64 {
    GENERATION.load(Ordering::SeqCst)
}

fn reader() -> Option<Arc<Reader>> {
    #[cfg(test)]
    TESTS_START.call_once(|| {
        if let Ok(mut current) = READER.write() {
            *current = current_reader_for_tests().map(Arc::new);
        }
    });
    READER.read().ok()?.clone()
}

/// A Japanese line split into words, each with its entry's fields laid out
/// as IPADIC has them, and with the readings the dictionary gets wrong put
/// right.
fn japanese_words(reader: &Reader, line: &str) -> Option<Vec<(String, Vec<String>)>> {
    Some(correct_readings(in_ipadics_shape(reader.kind, entries(reader, line)?)))
}

/// What the dictionary gives for a line, untouched: each word with its
/// entry's fields.
///
/// ASCII punctuation is kept out of the dictionary's sight. It does not know
/// it and takes it for a noun, which makes the word after it look like the end
/// of a compound: the 心 (こころ) in "(hey!)心" would be read しん, as in 好奇心.
fn entries(reader: &Reader, line: &str) -> Option<Vec<(String, Vec<String>)>> {
    let segmenter = &reader.segmenter;
    let mut words = Vec::new();
    let mut rest = line;
    while let Some(first) = rest.chars().next() {
        let punctuation = first.is_ascii_punctuation();
        let end = rest.find(|c: char| c.is_ascii_punctuation() != punctuation).unwrap_or(rest.len());
        let (part, after) = rest.split_at(end);
        rest = after;
        if punctuation {
            words.push((part.to_string(), Vec::new()));
            continue;
        }
        // The splitter leaves out spaces; put back whatever it skipped.
        let mut done = 0;
        for token in segmenter.segment(std::borrow::Cow::Borrowed(part)).ok()?.iter_mut() {
            if token.byte_start > done {
                words.push((part[done..token.byte_start].to_string(), Vec::new()));
            }
            done = token.byte_end;
            let details = token.details().iter().map(|d| d.to_string()).collect();
            words.push((token.surface.to_string(), details));
        }
        if done < part.len() {
            words.push((part[done..].to_string(), Vec::new()));
        }
    }
    Some(words)
}

/// A dictionary's words in the shape the rules here read, which is IPADIC's:
/// word class first, its kind second, the reading eighth.
fn in_ipadics_shape(kind: Dictionary, words: Vec<(String, Vec<String>)>) -> Vec<(String, Vec<String>)> {
    match kind {
        Dictionary::Ipadic => words,
        Dictionary::Sudachi => sudachis_in_ipadics_shape(words),
    }
}

/// What 何 keeps its なん before: で, だ, と, の, て, なら, and counters. Before
/// anything else, and at the end, it is なに.
const AFTER_NAN: [&str; 17] =
    ["で", "だ", "と", "の", "て", "なら", "度", "回", "人", "年", "日", "時", "分", "枚", "本", "個", "歳"];

/// SudachiDict's words as the rules here read them, with its common
/// misreadings of lyrics put right.
///
/// An entry of its has the form shown first, then the class, three
/// sub-classes, the conjugation type and form, the reading and the normal
/// form. Its tags are UniDic's: a suffix is a class of its own (接尾辞), and a
/// verb or adjective that may lean on the word before it is 非自立可能 whether
/// it does so here or not. It does after the joining て, で and ば: 歩いて+いる.
fn sudachis_in_ipadics_shape(words: Vec<(String, Vec<String>)>) -> Vec<(String, Vec<String>)> {
    let mut out: Vec<(String, Vec<String>)> = Vec::with_capacity(words.len());
    let mut words = words.into_iter().peekable();
    while let Some((surface, details)) = words.next() {
        // Text the splitter skipped, and punctuation, have no entry.
        if details.is_empty() {
            out.push((surface, details));
            continue;
        }
        let field = |i: usize| details.get(i).cloned().unwrap_or_else(|| "*".to_string());
        let (mut class, mut kind, mut reading) = (field(1), field(2), field(7));
        let next = words.peek().map_or("", |(next, _)| next.as_str());
        let after = |tag: &str| out.last().is_some_and(|(_, before)| before.get(1).is_some_and(|kind| kind == tag));
        let after_word = |word: &str| out.last().is_some_and(|(before, _)| before == word);
        // Only after the て, で and ば that join verbs, and after じゃ. Not after
        // other joining particles (泣いたけど 来た), nor the で that is "by" (車で 来た).
        let leans = after_word("じゃ") || after("接続助詞") && ["て", "で", "ば"].iter().any(|word| after_word(word));
        if class == "接尾辞" {
            (class, kind) = ("名詞".to_string(), "接尾".to_string());
        } else if kind == "非自立可能" && (class == "動詞" || class == "形容詞") && leans {
            kind = "非自立".to_string();
        } else if class == "助動詞" && (surface == "じゃ" || surface == "だ" && next == "って") {
            // じゃない and だって are words of their own after what they follow,
            // not endings of it: 夢 じゃない, いつ だって.
            (class, kind) = ("助詞".to_string(), "副助詞".to_string());
        } else if surface == "って" && class == "助詞" && after_word("だ") {
            kind = "接続助詞".to_string();
        } else if surface == "て" && class == "助詞" && after_word("翔") {
            // 翔て: the て of a verb, which it took for a particle after a name.
            kind = "接続助詞".to_string();
        }
        // A word that stands by itself, read as the end of a compound or as a
        // stem: 鏡 as in 望遠鏡, 形 as in 三日月形, 悪 as in 悪い.
        let alone = |class: &mut String, kind: &mut String, reading: &mut String, as_read: &str| {
            (*class, *kind, *reading) = ("名詞".to_string(), "一般".to_string(), as_read.to_string());
        };
        match (surface.as_str(), reading.as_str()) {
            ("何", "ナン") if !AFTER_NAN.iter().any(|word| next.starts_with(word)) => reading = "ナニ".to_string(),
            // The formal words, which no song means.
            ("私", "ワタクシ") => reading = "ワタシ".to_string(),
            ("明日", "アス") => reading = "アシタ".to_string(),
            ("身体", "シンタイ") => reading = "カラダ".to_string(),
            ("灯火", "トウカ") => reading = "トモシビ".to_string(),
            ("欠片", "ケッペン") => reading = "カケラ".to_string(),
            ("鏡", "キョウ") => alone(&mut class, &mut kind, &mut reading, "カガミ"),
            ("形", "ガタ") => alone(&mut class, &mut kind, &mut reading, "カタチ"),
            ("悪", "ワル") => alone(&mut class, &mut kind, &mut reading, "アク"),
            // 翔 before a verb's ending is 翔ける, not the name しょう.
            ("翔", "ショウ") if next.starts_with(['て', 'け', 'る', 'っ']) => {
                (class, kind, reading) = ("動詞".to_string(), "自立".to_string(), "カケ".to_string());
            }
            // Stars 瞬く as またたく, and people 集う as つどう, in every form.
            (word, _) if word.starts_with('瞬') && reading.starts_with("シバタタ") => {
                reading = reading.replacen("シバタタ", "マタタ", 1);
            }
            (word, _) if word.starts_with('集') && reading.starts_with("スダ") => {
                reading = reading.replacen("スダ", "ツド", 1);
            }
            _ => {}
        }
        let shaped = vec![class, kind, field(3), field(4), field(5), field(6), field(8), reading.clone(), reading];
        out.push((surface, shaped));
    }
    out
}

/// The reading of a small count of people or days, which has a word of its
/// own: 二人 is ふたり, not にん after に.
fn counted(number: &str, counter: char) -> Option<&'static str> {
    let number = match number {
        "一" | "1" | "１" => 1,
        "二" | "2" | "２" => 2,
        "三" | "3" | "３" => 3,
        "四" | "4" | "４" => 4,
        "五" | "5" | "５" => 5,
        "六" | "6" | "６" => 6,
        "七" | "7" | "７" => 7,
        "八" | "8" | "８" => 8,
        "九" | "9" | "９" => 9,
        "十" => 10,
        _ => return None,
    };
    Some(match (counter, number) {
        ('人', 1) => "ヒトリ",
        ('人', 2) => "フタリ",
        ('人', 4) => "ヨニン",
        // 一日 is いちにち (a whole day) far more often than ついたち in lyrics.
        ('日', 2) => "フツカ",
        ('日', 3) => "ミッカ",
        ('日', 4) => "ヨッカ",
        ('日', 5) => "イツカ",
        ('日', 6) => "ムイカ",
        ('日', 7) => "ナノカ",
        ('日', 8) => "ヨウカ",
        ('日', 9) => "ココノカ",
        ('日', 10) => "トオカ",
        _ => return None,
    })
}

/// Words IPADIC cuts into pieces, with the reading of the whole. Some it has
/// no entry for and reads piece by piece: 兎に角 as a rabbit and a horn.
const SPLIT_WORDS: [(&[&str], &str); 6] = [
    (&["高", "鳴り"], "タカナリ"),
    (&["エン", "タメ"], "エンタメ"),
    (&["偶", "々"], "タマタマ"),
    (&["所", "謂"], "イワユル"),
    // Its entry for 或 is read ある already, and the る was then said again.
    (&["或", "る"], "アル"),
    (&["兎", "に", "角"], "トニカク"),
];

/// Words it has only as nouns, which lyrics use as verbs: the reading of the
/// verb's stem, and the kana its endings begin with. 彷徨 is ほうこう, but
/// 彷徨う and 彷徨って are さまよう.
const VERB_STEMS: [(&str, &str, &str); 1] = [("彷徨", "サマヨ", "うわいっえお")];

/// Words IPADIC does not have at all, with their readings. It hands such a
/// word back without one, which left its kanji standing in the middle of a
/// line that was otherwise read.
const MISSING_WORDS: [(&str, &str); 9] = [
    ("此方", "コチラ"),
    ("其方", "ソチラ"),
    ("其処", "ソコ"),
    ("此奴", "コイツ"),
    ("其奴", "ソイツ"),
    ("此度", "コタビ"),
    ("此岸", "シガン"),
    ("屹度", "キット"),
    ("檸檬", "レモン"),
];

/// Kanji it does not have either, with how each is read before the kana that
/// follow it in a word: 此れ, 遙か, 倖せ, 嗤う. Each has one reading there.
const MISSING_STEMS: [(&str, &str); 10] = [
    ("此", "コ"),
    ("其", "ソ"),
    ("遙", "ハル"),
    ("倖", "シアワ"),
    ("嗤", "ワラ"),
    ("煌", "キラメ"),
    ("歎", "ナゲ"),
    ("偶", "タマ"),
    ("溢", "コボ"),
    ("癒", "イ"),
];

/// Kana that follow a word as a particle and never as part of it, so they do
/// not make one word with a kanji from `MISSING_STEMS`.
const PARTICLES: [&str; 7] = ["を", "が", "は", "へ", "も", "と", "で"];

/// Put right readings that IPADIC's word scores get wrong, and give one to
/// the words it does not have. It knows 一人 and 二人 as ひとり and ふたり, but
/// scores a number and a counter as far likelier; and for 間 and この間 it
/// scores the less common reading higher.
fn correct_readings(words: Vec<(String, Vec<String>)>) -> Vec<(String, Vec<String>)> {
    const READING: usize = 7;
    // The entry of a word read as `reading`, as the dictionary would give it.
    let read_as = |reading: &str| {
        let mut details = vec!["*".to_string(); READING + 1];
        details[0] = "名詞".to_string();
        details[1] = "一般".to_string();
        details[READING] = reading.to_string();
        details
    };
    let mut out: Vec<(String, Vec<String>)> = Vec::with_capacity(words.len());
    let mut words = words.into_iter().peekable();
    while let Some((mut surface, mut details)) = words.next() {
        let whole = SPLIT_WORDS.iter().find(|(pieces, _)| {
            surface == pieces[0] && words.clone().map(|(next, _)| next).take(pieces.len() - 1).eq(pieces[1..].iter().copied())
        });
        if let Some((pieces, reading)) = whole {
            for piece in &pieces[1..] {
                surface.push_str(piece);
                words.next();
            }
            out.push((surface, read_as(reading)));
            continue;
        }
        // A noun with a verb's ending after it is that verb.
        if let Some((_, stem, endings)) = VERB_STEMS.iter().find(|(noun, _, _)| surface == *noun)
            && let Some((ending, ending_details)) = words.peek()
            && ending.chars().all(is_kana)
            && ending.chars().next().is_some_and(|first| endings.contains(first))
        {
            let said = ending_details.get(READING).filter(|reading| *reading != "*").unwrap_or(ending);
            let reading = format!("{stem}{said}");
            let negative = ending == "わ";
            surface.push_str(ending);
            out.push((surface, read_as(&reading)));
            words.next();
            // The ない after it belongs to the verb: seen after a noun, it was
            // taken for the adjective and would stand as a word of its own.
            if negative
                && let Some((next, next_details)) = words.peek_mut()
                && next.starts_with('な')
                && next_details.first().is_some_and(|class| class == "形容詞")
            {
                next_details[0] = "助動詞".to_string();
            }
            continue;
        }
        // A word the dictionary does not have comes without a reading.
        if details.get(READING).is_none_or(|reading| reading == "*") {
            if let Some((_, reading)) = MISSING_WORDS.iter().find(|(word, _)| surface == *word) {
                out.push((surface, read_as(reading)));
                continue;
            }
            // A kanji with the kana that end its word, which the dictionary gave as a word of their own.
            if let Some((_, stem)) = MISSING_STEMS.iter().find(|(kanji, _)| surface == *kanji)
                && let Some((ending, ending_details)) = words.peek()
                && !ending.is_empty()
                && ending.chars().all(is_kana)
                && !PARTICLES.contains(&ending.as_str())
            {
                let said = ending_details.get(READING).filter(|reading| *reading != "*").unwrap_or(ending);
                let reading = format!("{stem}{said}");
                surface.push_str(ending);
                out.push((surface, read_as(&reading)));
                words.next();
                continue;
            }
        }
        let is = |details: &[String], field: usize, value: &str| details.get(field).is_some_and(|d| d == value);
        // Part of a longer number (十二人) or an ordinal (第二) is read plainly.
        let in_number = out.last().is_some_and(|(_, d)| is(d, 1, "数") || is(d, 1, "数接続"));
        if is(&details, 1, "数")
            && !in_number
            && let Some((next, next_details)) = words.peek().cloned()
            && let Some(counter) = next.chars().next()
            && let Some(reading) = counted(&surface, counter)
        {
            // What follows the counter within the same word: 二人組 is split as 二 and 人組.
            let plain = if counter == '人' { "ニン" } else { "ニチ" };
            let rest = &next[counter.len_utf8()..];
            let rest_reading = match rest {
                "" => Some(""),
                _ => next_details.get(READING).and_then(|r| r.strip_prefix(plain)),
            };
            // Set words that keep the plain reading, such as 一人前.
            let after = words.clone().skip(1).map(|(s, _)| s).next().unwrap_or_default();
            let set_word = counter == '人' && (if rest.is_empty() { after.as_str() } else { rest }).starts_with(['前', '称']);
            if let (Some(rest_reading), false) = (rest_reading, set_word) {
                let mut merged = next_details.clone();
                merged.resize(merged.len().max(READING + 1), "*".to_string());
                merged[0] = "名詞".to_string();
                merged[1] = "一般".to_string();
                merged[READING] = format!("{reading}{rest_reading}");
                surface.push_str(&next);
                details = merged;
                words.next();
            }
        } else if let Some(reading) = details.get_mut(READING) {
            let before_ta_or_te = words.peek().is_some_and(|(next, _)| next.starts_with(['た', 'て']));
            // あいだ when what comes before says which: 二人の間, 長い間, 巡る間.
            // On its own it is ま (間が悪い, 間もない), as in 知らぬ間に.
            let described = out.last().is_some_and(|(before, d)| {
                before == "の" || before != "ぬ" && ["動詞", "形容詞", "助動詞"].iter().any(|class| is(d, 0, class))
            });
            match surface.as_str() {
                "間" if reading == "マ" && described => *reading = "アイダ".to_string(),
                "この間" => *reading = "コノアイダ".to_string(),
                "その間" => *reading = "ソノアイダ".to_string(),
                // It has きじょ, the formal word, which no song means.
                "貴女" => *reading = "アナタ".to_string(),
                // Taken for うろつい, of 彷徨く, which is only that before た or て.
                "彷徨い" if reading == "ウロツイ" && !before_ta_or_te => *reading = "サマヨイ".to_string(),
                _ => {}
            }
        }
        out.push((surface, details));
    }
    // By itself 彼方 is かなた, the far distance. Beside 此方 the two are
    // あちら and こちら: over there and over here.
    if out.iter().any(|(surface, _)| surface == "此方") {
        for (_, details) in out.iter_mut().filter(|(surface, _)| surface == "彼方") {
            if let Some(reading) = details.get_mut(READING) {
                *reading = "アチラ".to_string();
            }
        }
    }
    out
}

/// A Japanese line read word by word with the dictionary.
fn japanese_line(reader: &Reader, line: &str) -> Option<String> {
    Some(read_words(japanese_words(reader, line)?))
}

/// A line's words, as `japanese_words` gives them, written out in Latin
/// letters.
fn read_words(entries: Vec<(String, Vec<String>)>) -> String {
    // Words as (kana reading or literal text, is it Japanese). Endings that
    // belong to the word before them are appended to it.
    let mut words: Vec<(String, bool)> = Vec::new();
    for (surface, details) in entries {
        let field = |i: usize| details.get(i).map(String::as_str).filter(|d| *d != "*");
        let japanese = surface.chars().any(|c| is_kana(c) || is_han(c));
        if !japanese {
            words.push((surface, false));
            continue;
        }
        let (class, kind) = (field(0).unwrap_or(""), field(1).unwrap_or(""));
        // Particles written with one kana but said differently.
        let reading = match (class, surface.as_str()) {
            ("助詞", "は") => "ワ".to_string(),
            ("助詞", "へ") => "エ".to_string(),
            ("助詞", "を") => "オ".to_string(),
            // IPADIC keeps the reading in its eighth field; unknown words have none.
            _ => field(7).map(str::to_string).unwrap_or_else(|| surface.clone()),
        };
        // Verb endings and the like continue the previous word: 行っ+た, 食べ+て; 好き+です and 一人+で stay apart.
        let continues = class == "助動詞" && reading != "デス" && surface != "で" || kind == "接続助詞" || kind == "接尾" || kind == "非自立";
        match words.last_mut() {
            Some((previous, true)) if continues => previous.push_str(&reading),
            _ => words.push((reading, true)),
        }
    }
    let mut out = String::new();
    for (word, japanese) in words {
        if japanese {
            let chars: Vec<char> = word.chars().collect();
            // Anything still not kana (a kanji the dictionary did not know) is kept as it is.
            let mut i = 0;
            let mut read = String::new();
            while i < chars.len() {
                if is_kana(chars[i]) {
                    let end = (i..chars.len()).find(|&j| !is_kana(chars[j])).unwrap_or(chars.len());
                    read.push_str(&kana(&chars[i..end]));
                    i = end;
                } else {
                    read.push(chars[i]);
                    i += 1;
                }
            }
            push_word(&mut out, &read);
        } else {
            let literal = word.replace('\u{3000}', " ");
            if literal.chars().next().is_some_and(|c| c.is_alphanumeric()) {
                push_word(&mut out, &literal);
            } else {
                out.push_str(&literal);
            }
        }
    }
    out
}

/// A piece of a Japanese line: its text, and for kanji the hiragana reading
/// to print above it.
#[derive(Clone, Debug, PartialEq)]
pub struct Ruby {
    pub text: String,
    pub reading: Option<String>,
}

fn to_hiragana(text: &str) -> String {
    text.chars()
        .map(|c| match c {
            // Katakana sits exactly 0x60 above hiragana.
            '\u{30A1}'..='\u{30F6}' => char::from_u32(c as u32 - 0x60).unwrap_or(c),
            other => other,
        })
        .collect()
}

/// Split a word with kana between its kanji (詰め込, reading つめこ) so each
/// kanji run gets only its own part of the reading: 詰(つ) め 込(こ).
/// Falls back to one piece when the inner kana can't be found in the reading.
fn split_at_inner_kana(core: &str, reading: &str) -> Vec<Ruby> {
    let word: Vec<char> = core.chars().collect();
    let said: Vec<char> = reading.chars().collect();
    let whole = || vec![Ruby { text: core.to_string(), reading: Some(reading.to_string()) }];
    // The first run of kana that has kanji before it.
    let Some(start) = (1..word.len()).find(|&i| is_kana(word[i])) else { return whole() };
    let end = (start..word.len()).find(|&i| !is_kana(word[i])).unwrap_or(word.len());
    if end == word.len() {
        return whole();
    }
    let inner: Vec<char> = to_hiragana(&word[start..end].iter().collect::<String>()).chars().collect();
    // Each kanji before it is at least one kana long, and something must be left after it.
    let found = (start..said.len().saturating_sub(inner.len())).find(|&at| said[at..at + inner.len()] == inner[..]);
    let Some(at) = found else { return whole() };
    let text = |chars: &[char]| chars.iter().collect::<String>();
    let mut pieces = vec![
        Ruby { text: text(&word[..start]), reading: Some(text(&said[..at])) },
        Ruby { text: text(&word[start..end]), reading: None },
    ];
    pieces.extend(split_at_inner_kana(&text(&word[end..]), &text(&said[at + inner.len()..])));
    pieces
}

/// A Japanese line split so each run of kanji carries its reading (furigana).
/// Kana that the word already spells out (okurigana) are left outside the
/// reading. `None` when the line has no kanji or the dictionary is unavailable.
pub fn furigana(line: &str) -> Option<Vec<Ruby>> {
    furigana_with(reader().as_deref(), line)
}

/// `furigana` with a given dictionary. Without one there are none.
fn furigana_with(reader: Option<&Reader>, line: &str) -> Option<Vec<Ruby>> {
    let reader = reader?;
    if !line.chars().any(is_han) {
        return None;
    }
    let mut out: Vec<Ruby> = Vec::new();
    let plain = |out: &mut Vec<Ruby>, text: &str| {
        if text.is_empty() {
            return;
        }
        match out.last_mut() {
            Some(Ruby { text: last, reading: None }) => last.push_str(text),
            _ => out.push(Ruby { text: text.to_string(), reading: None }),
        }
    };
    for (surface, details) in japanese_words(reader, line)? {
        let reading = details.get(7).filter(|d| *d != "*");
        let (Some(reading), true) = (reading, surface.chars().any(is_han)) else {
            plain(&mut out, &surface);
            continue;
        };
        let word: Vec<char> = surface.chars().collect();
        let said: Vec<char> = to_hiragana(reading).chars().collect();
        let same = |a: char, b: char| is_kana(a) && to_hiragana(&a.to_string()) == b.to_string();
        // Peel kana the word shares with its reading off both ends.
        let mut head = 0;
        while head < word.len() && head < said.len() && same(word[head], said[head]) {
            head += 1;
        }
        let mut tail = 0;
        while tail < word.len() - head
            && tail < said.len() - head
            && same(word[word.len() - 1 - tail], said[said.len() - 1 - tail])
        {
            tail += 1;
        }
        let core: String = word[head..word.len() - tail].iter().collect();
        let over: String = said[head..said.len() - tail].iter().collect();
        plain(&mut out, &word[..head].iter().collect::<String>());
        if over.is_empty() {
            plain(&mut out, &core);
        } else {
            for piece in split_at_inner_kana(&core, &over) {
                match piece.reading {
                    Some(_) => out.push(piece),
                    None => plain(&mut out, &piece.text),
                }
            }
        }
        plain(&mut out, &word[word.len() - tail..].iter().collect::<String>());
    }
    Some(out)
}

/// The romanised line, or `None` when there is nothing to romanise.
/// `japanese` says how to treat Han characters (see `looks_japanese`).
pub fn romanize(line: &str, japanese: bool) -> Option<String> {
    romanize_with(reader().as_deref(), line, japanese)
}

/// `romanize` with a given dictionary. Without one, kana are still read and
/// kanji are left as they are.
fn romanize_with(reader: Option<&Reader>, line: &str, japanese: bool) -> Option<String> {
    if !line.chars().any(|c| is_hangul(c) || is_kana(c) || is_han(c)) {
        return None;
    }
    if japanese && !line.chars().any(is_hangul) {
        if let Some(out) = reader.and_then(|reader| japanese_line(reader, line)) {
            let out = out.split_whitespace().collect::<Vec<_>>().join(" ");
            return (out != line.trim() && !out.is_empty()).then_some(out);
        }
    }
    let chars: Vec<char> = line.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if is_hangul(c) {
            let end = (i..chars.len()).find(|&j| !is_hangul(chars[j])).unwrap_or(chars.len());
            push_word(&mut out, &hangul(&chars[i..end]));
            i = end;
        } else if is_kana(c) {
            let end = (i..chars.len()).find(|&j| !is_kana(chars[j])).unwrap_or(chars.len());
            push_word(&mut out, &kana(&chars[i..end]));
            i = end;
        } else if is_han(c) && !japanese {
            match c.to_pinyin() {
                Some(reading) => push_word(&mut out, reading.with_tone()),
                None => out.push(c),
            }
            i += 1;
        } else {
            // Latin text, punctuation, spaces and (for Japanese) kanji pass through.
            if is_han(c) && out.chars().last().is_some_and(|p| p.is_ascii_alphabetic()) {
                out.push(' ');
            }
            let fullwidth_space = c == '\u{3000}';
            out.push(if fullwidth_space { ' ' } else { c });
            i += 1;
        }
    }
    let out = out.split_whitespace().collect::<Vec<_>>().join(" ");
    (out != line.trim() && !out.is_empty()).then_some(out)
}

/// Append a romanised word, separated from a preceding word by a space.
fn push_word(out: &mut String, word: &str) {
    if out.chars().last().is_some_and(|c| c.is_alphanumeric()) {
        out.push(' ');
    }
    out.push_str(word);
}

const INITIALS: [&str; 19] =
    ["g", "kk", "n", "d", "tt", "r", "m", "b", "pp", "s", "ss", "", "j", "jj", "ch", "k", "t", "p", "h"];
const MEDIALS: [&str; 21] = [
    "a", "ae", "ya", "yae", "eo", "e", "yeo", "ye", "o", "wa", "wae", "oe", "yo", "u", "wo", "we", "wi", "yu", "eu",
    "ui", "i",
];
/// Finals as pronounced at the end of a syllable.
const FINALS: [&str; 28] = [
    "", "k", "k", "k", "n", "n", "n", "t", "l", "k", "m", "l", "l", "l", "p", "l", "m", "p", "p", "t", "t", "ng", "t",
    "t", "k", "t", "p", "t",
];
/// Finals as pronounced when carried onto a following vowel ("" = no carry-over).
const LINKED: [&str; 28] = [
    "", "g", "kk", "", "n", "", "", "d", "r", "", "", "", "", "", "", "", "m", "b", "", "s", "ss", "", "j", "ch", "k",
    "t", "p", "",
];

/// One run of Hangul syllables.
fn hangul(run: &[char]) -> String {
    let parts: Vec<(usize, usize, usize)> = run
        .iter()
        .map(|&c| {
            let n = c as usize - 0xAC00;
            (n / 588, n % 588 / 28, n % 28)
        })
        .collect();
    let mut out = String::new();
    for (i, &(initial, medial, last)) in parts.iter().enumerate() {
        // A final consonant before a vowel-initial syllable moves onto it.
        let carried = i > 0 && initial == 11 && !LINKED[parts[i - 1].2].is_empty();
        if !carried {
            // "r" after an "l" final is pronounced (and written) "l".
            let after_l = i > 0 && FINALS[parts[i - 1].2] == "l" && initial == 5;
            out.push_str(if after_l { "l" } else { INITIALS[initial] });
        }
        out.push_str(MEDIALS[medial]);
        let next_takes_it = parts.get(i + 1).is_some_and(|next| next.0 == 11) && !LINKED[last].is_empty();
        out.push_str(if next_takes_it { LINKED[last] } else { FINALS[last] });
    }
    out
}

/// Hepburn reading of one hiragana (katakana is folded onto hiragana first).
fn kana_base(c: char) -> Option<&'static str> {
    Some(match c {
        'あ' => "a", 'い' => "i", 'う' => "u", 'え' => "e", 'お' => "o",
        'か' => "ka", 'き' => "ki", 'く' => "ku", 'け' => "ke", 'こ' => "ko",
        'が' => "ga", 'ぎ' => "gi", 'ぐ' => "gu", 'げ' => "ge", 'ご' => "go",
        'さ' => "sa", 'し' => "shi", 'す' => "su", 'せ' => "se", 'そ' => "so",
        'ざ' => "za", 'じ' => "ji", 'ず' => "zu", 'ぜ' => "ze", 'ぞ' => "zo",
        'た' => "ta", 'ち' => "chi", 'つ' => "tsu", 'て' => "te", 'と' => "to",
        'だ' => "da", 'ぢ' => "ji", 'づ' => "zu", 'で' => "de", 'ど' => "do",
        'な' => "na", 'に' => "ni", 'ぬ' => "nu", 'ね' => "ne", 'の' => "no",
        'は' => "ha", 'ひ' => "hi", 'ふ' => "fu", 'へ' => "he", 'ほ' => "ho",
        'ば' => "ba", 'び' => "bi", 'ぶ' => "bu", 'べ' => "be", 'ぼ' => "bo",
        'ぱ' => "pa", 'ぴ' => "pi", 'ぷ' => "pu", 'ぺ' => "pe", 'ぽ' => "po",
        'ま' => "ma", 'み' => "mi", 'む' => "mu", 'め' => "me", 'も' => "mo",
        'や' => "ya", 'ゆ' => "yu", 'よ' => "yo",
        'ら' => "ra", 'り' => "ri", 'る' => "ru", 'れ' => "re", 'ろ' => "ro",
        'わ' => "wa", 'ゐ' => "i", 'ゑ' => "e", 'を' => "o", 'ん' => "n", 'ゔ' => "vu",
        'ぁ' => "a", 'ぃ' => "i", 'ぅ' => "u", 'ぇ' => "e", 'ぉ' => "o",
        'ゃ' => "ya", 'ゅ' => "yu", 'ょ' => "yo", 'ゎ' => "wa",
        _ => return None,
    })
}

/// One run of kana.
fn kana(run: &[char]) -> String {
    // Katakana sits exactly 0x60 above hiragana.
    let fold = |c: char| match c {
        '\u{30A1}'..='\u{30F6}' => char::from_u32(c as u32 - 0x60).unwrap_or(c),
        other => other,
    };
    let run: Vec<char> = run.iter().map(|&c| fold(c)).collect();
    let mut out = String::new();
    let mut double_next = false;
    let mut i = 0;
    while i < run.len() {
        let c = run[i];
        if c == 'っ' {
            double_next = true;
            i += 1;
            continue;
        }
        if c == 'ー' {
            // A long-vowel mark repeats the previous vowel.
            if let Some(vowel) = out.chars().last().filter(|v| "aiueo".contains(*v)) {
                out.push(vowel);
            }
            i += 1;
            continue;
        }
        let Some(base) = kana_base(c) else {
            out.push(c);
            i += 1;
            continue;
        };
        // A small ya/yu/yo (or vowel) after an i-row or other kana makes one syllable.
        let small = run.get(i + 1).copied();
        let mut syllable = match (base, small) {
            (b, Some(y @ ('ゃ' | 'ゅ' | 'ょ'))) if b.ends_with('i') && b.len() > 1 => {
                let vowel = &kana_base(y).unwrap_or("ya")[1..];
                i += 1;
                match b {
                    "shi" | "chi" | "ji" => format!("{}{vowel}", &b[..b.len() - 1]),
                    _ => format!("{}y{vowel}", &b[..b.len() - 1]),
                }
            }
            (b, Some(v @ ('ぁ' | 'ぃ' | 'ぇ' | 'ぉ'))) if b.len() > 1 && (b.ends_with('u') || b.ends_with('e')) => {
                // Loanword sounds such as ファ (fa), ティ (ti), ウェ (we).
                i += 1;
                let stem = match b {
                    "fu" => "f",
                    "te" => "t",
                    "de" => "d",
                    "vu" => "v",
                    other => &other[..other.len() - 1],
                };
                format!("{stem}{}", kana_base(v).unwrap_or("a"))
            }
            (b, _) => b.to_string(),
        };
        if std::mem::take(&mut double_next) {
            // A small tsu doubles the next consonant ("tch" before "ch").
            let first = if syllable.starts_with("ch") { 't' } else { syllable.chars().next().unwrap_or('t') };
            syllable.insert(0, first);
        }
        // "n" before a vowel or "y" needs an apostrophe to stay distinct.
        if out.ends_with('n') && syllable.starts_with(['a', 'i', 'u', 'e', 'o', 'y']) && i > 0 && run[i - 1] == 'ん' {
            out.push('\'');
        }
        out.push_str(&syllable);
        i += 1;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn leaves_latin_alone() {
        assert_eq!(romanize("Hello, world", false), None);
        assert_eq!(romanize("", false), None);
    }

    #[test]
    fn korean() {
        assert_eq!(romanize("안녕하세요", false).as_deref(), Some("annyeonghaseyo"));
        assert_eq!(romanize("음악", false).as_deref(), Some("eumak"));
        assert_eq!(romanize("먹어", false).as_deref(), Some("meogeo"));
        assert_eq!(romanize("사랑해 love", false).as_deref(), Some("saranghae love"));
        assert_eq!(romanize("별이 빛나는 밤", false).as_deref(), Some("byeori bitnaneun bam"));
    }

    #[test]
    fn chinese() {
        assert_eq!(romanize("你好", false).as_deref(), Some("nǐ hǎo"));
        assert_eq!(romanize("月亮，代表我的心", false).as_deref(), Some("yuè liàng，dài biǎo wǒ de xīn"));
    }

    #[test]
    fn kana_runs() {
        let read = |text: &str| kana(&text.chars().collect::<Vec<_>>());
        assert_eq!(read("ありがとう"), "arigatou");
        assert_eq!(read("コーヒー"), "koohii");
        assert_eq!(read("ファンタジー"), "fantajii");
        assert_eq!(read("まっちゃ"), "matcha");
        assert_eq!(read("しんや"), "shin'ya");
        assert_eq!(read("がっこう"), "gakkou");
    }

    #[test]
    fn japanese_with_kanji() {
        assert_eq!(romanize("君の名は", true).as_deref(), Some("kimi no na wa"));
        assert_eq!(romanize("東京へ行った", true).as_deref(), Some("toukyou e itta"));
        assert_eq!(romanize("私は音楽が好きです", true).as_deref(), Some("watashi wa ongaku ga suki desu"));
        assert_eq!(romanize("ありがとう、world", true).as_deref(), Some("arigatou、world"));
    }

    #[test]
    fn punctuation_does_not_change_the_word_after_it() {
        // Alone this is こころ; しん is how it reads at the end of a compound.
        assert_eq!(romanize("(hey!)心を開いて", true).as_deref(), Some("(hey!)kokoro o hiraite"));
        assert_eq!(furigana("(hey!)心").unwrap().last().unwrap().reading.as_deref(), Some("こころ"));
        assert_eq!(romanize("好奇心", true).as_deref(), Some("koukishin"));
    }

    #[test]
    fn people_and_days_have_their_own_words() {
        for (line, read) in [
            ("二人の間 通り過ぎた風は", "futari no aida toorisugita kaze wa"),
            ("一人で", "hitori de"),
            ("今日は一人", "kyou wa hitori"),
            ("一人一人", "hitori hitori"),
            ("二人組", "futarigumi"),
            ("三人", "sannin"),
            ("四人", "yonin"),
            ("十二人", "juu ninin"),
            ("二人三脚", "nininsankyaku"),
            ("第二人生", "dai ni jinsei"),
            ("二日", "futsuka"),
            ("一日", "ichinichi"),
        ] {
            assert_eq!(romanize(line, true).as_deref(), Some(read), "{line}");
        }
        // One reading over the whole word, since it can't be divided.
        let whole = Ruby { text: "二人".into(), reading: Some("ふたり".into()) };
        assert_eq!(furigana("二人の").unwrap()[0], whole);
    }

    #[test]
    fn reads_words_the_dictionary_does_not_have() {
        // It left these in kanji, in the middle of a line otherwise read.
        assert_eq!(romanize("此方へほら", true).as_deref(), Some("kochira e hora"));
        assert_eq!(romanize("其処にいる", true).as_deref(), Some("soko ni iru"));
        assert_eq!(romanize("屹度", true).as_deref(), Some("kitto"));
        assert_eq!(romanize("檸檬", true).as_deref(), Some("remon"));
        let here = Ruby { text: "此方".into(), reading: Some("こちら".into()) };
        assert_eq!(furigana("此方へ").unwrap()[0], here);
    }

    #[test]
    fn reads_rare_kanji_with_the_kana_after_them() {
        assert_eq!(romanize("此れは", true).as_deref(), Some("kore wa"));
        assert_eq!(romanize("其れは", true).as_deref(), Some("sore wa"));
        assert_eq!(romanize("遙か", true).as_deref(), Some("haruka"));
        assert_eq!(romanize("倖せ", true).as_deref(), Some("shiawase"));
        assert_eq!(romanize("嗤う", true).as_deref(), Some("warau"));
        assert_eq!(romanize("偶に", true).as_deref(), Some("tamani"));
        assert_eq!(romanize("偶々", true).as_deref(), Some("tamatama"));
        // The kana are not said again over the kanji.
        let far = Ruby { text: "遙".into(), reading: Some("はる".into()) };
        assert_eq!(furigana("遙か").unwrap()[0], far);
        // Without kana after it there is no telling how it is read, so it is left alone.
        assert_eq!(romanize("遙", true), None);
        // A particle after it is not part of its word.
        assert_eq!(romanize("倖を", true).as_deref(), Some("倖 o"));
    }

    #[test]
    fn over_there_and_over_here_go_together() {
        assert_eq!(romanize("彼方へほら此方へほら", true).as_deref(), Some("achira e hora kochira e hora"));
        let there = Ruby { text: "彼方".into(), reading: Some("あちら".into()) };
        assert_eq!(furigana("彼方へほら此方へほら").unwrap()[0], there);
        // On its own it is the far distance.
        assert_eq!(romanize("空の彼方へ", true).as_deref(), Some("sora no kanata e"));
    }

    #[test]
    fn set_words_the_dictionary_takes_apart_are_read_whole() {
        assert_eq!(romanize("所謂", true).as_deref(), Some("iwayuru"));
        assert_eq!(romanize("或る日", true).as_deref(), Some("aruhi"));
        // Not a rabbit and a horn.
        assert_eq!(romanize("兎に角", true).as_deref(), Some("tonikaku"));
        let show = |line: &str| -> Vec<(String, Option<String>)> {
            furigana(line).unwrap().into_iter().map(|r| (r.text, r.reading)).collect()
        };
        let r = |t: &str, k: &str| (t.to_string(), Some(k.to_string()));
        let t = |t: &str| (t.to_string(), None);
        assert_eq!(show("所謂"), [r("所謂", "いわゆる")]);
        assert_eq!(show("或る"), [r("或", "あ"), t("る")]);
        assert_eq!(show("兎に角"), [r("兎", "と"), t("に"), r("角", "かく")]);
    }

    #[test]
    fn wandering_is_a_verb_when_it_ends_like_one() {
        assert_eq!(romanize("彷徨う", true).as_deref(), Some("samayou"));
        assert_eq!(romanize("彷徨って", true).as_deref(), Some("samayotte"));
        assert_eq!(romanize("彷徨い", true).as_deref(), Some("samayoi"));
        // The dictionary's other verb, 彷徨く, is left as it is.
        assert_eq!(romanize("彷徨いた", true).as_deref(), Some("urotsuita"));
        assert_eq!(romanize("彷徨わない", true).as_deref(), Some("samayowanai"));
        let stem = Ruby { text: "彷徨".into(), reading: Some("さまよ".into()) };
        assert_eq!(furigana("彷徨う").unwrap()[0], stem);
        // As a noun it keeps the reading the dictionary has.
        assert_eq!(romanize("彷徨を", true).as_deref(), Some("houkou o"));
        assert_eq!(romanize("彷徨する", true).as_deref(), Some("houkou suru"));
    }

    #[test]
    fn you_is_anata_for_a_woman_too() {
        assert_eq!(romanize("貴女と", true).as_deref(), Some("anata to"));
        assert_eq!(romanize("貴方と", true).as_deref(), Some("anata to"));
        let you = Ruby { text: "貴女".into(), reading: Some("あなた".into()) };
        assert_eq!(furigana("貴女").unwrap()[0], you);
    }

    #[test]
    fn without_a_dictionary_kana_are_read_and_kanji_left() {
        assert_eq!(romanize_with(None, "君の名は", true).as_deref(), Some("君 no 名 ha"));
        assert_eq!(romanize_with(None, "ありがとう", true).as_deref(), Some("arigatou"));
        assert_eq!(furigana_with(None, "君の名は"), None);
    }

    #[test]
    fn a_change_of_dictionary_is_counted() {
        let before = generation();
        // The same one again: the count still moves, which is what callers watch.
        set_reader(current_reader_for_tests());
        assert!(generation() > before);
        assert_eq!(reader_kind(), Some(Dictionary::Ipadic));
    }

    #[test]
    fn a_broken_dictionary_folder_does_not_open() {
        let dir = std::env::temp_dir().join(format!("symphh-broken-dictionary-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("metadata.json"), b"{}").unwrap();
        assert!(open(Dictionary::Ipadic, &dir).is_err());
        assert!(open(Dictionary::Ipadic, &dir.join("missing")).is_err());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// Needs IPADIC installed (see `dictionary::tests::fetches_the_real_ipadic`);
    /// run with `--ignored`.
    #[test]
    #[ignore]
    fn the_installed_ipadic_reads_as_the_embedded_one() {
        let root = crate::dictionary::root().unwrap();
        let opened = open(Dictionary::Ipadic, &crate::dictionary::folder(&root, Dictionary::Ipadic)).unwrap();
        for line in ["君の名は", "東京へ行った", "私は音楽が好きです", "彼方へほら此方へほら", "二人で歩いた道", "胸の高鳴りを聞け"] {
            assert_eq!(romanize_with(Some(&opened), line, true), romanize(line, true), "{line}");
            assert_eq!(furigana_with(Some(&opened), line), furigana(line), "{line}");
        }
    }

    /// Phrases written for the SudachiDict tests, never lines of lyrics.
    const SUDACHI_PHRASES: [&str; 39] = [
        "東京へ行った", "歩いている", "食べてしまった", "行かない", "好きです", "君を見ていた", "二人で歩いた",
        "何すればいい", "何を見ているの", "夢は何", "何で泣くの", "何度も言った", "何だろう", "私は歩く",
        "明日もまた会える", "鏡よ", "形になる", "悪か正義か", "今は眠ろう", "時が過ぎた", "身体が動く", "彷徨う心",
        "此方へ来て", "鏡よ鏡", "道を　形にする", "空を翔て", "星は瞬く", "夜の灯火", "ここに集いし者", "夢の欠片",
        "夢じゃない", "嘘じゃなくて", "いつだって", "誰だって笑う", "遠いから見えない", "泣いたけど来た", "寒いので帰る",
        "何色の空", "車で来た",
    ];

    /// Prints what the installed SudachiDict gives for each phrase, as the
    /// lines of `recorded`. Needs SudachiDict installed; run with
    /// `--ignored --nocapture`.
    #[test]
    #[ignore]
    fn prints_sudachidict_entries() {
        let root = crate::dictionary::root().unwrap();
        let opened = open(Dictionary::Sudachi, &crate::dictionary::folder(&root, Dictionary::Sudachi)).unwrap();
        for phrase in SUDACHI_PHRASES {
            let words: Vec<String> = entries(&opened, phrase)
                .unwrap()
                .iter()
                .map(|(surface, details)| format!("({surface:?}, {:?})", details.join(",")))
                .collect();
            println!("            {phrase:?} => &[{}],", words.join(", "));
        }
    }

    /// What SudachiDict 7.4.3 gives for the phrases above, recorded with
    /// `prints_sudachidict_entries` and cut after the fields the rules read:
    /// display form, class, three sub-classes, conjugation type and form,
    /// reading, normal form.
    fn recorded(phrase: &str) -> Vec<(String, Vec<String>)> {
        #[rustfmt::skip]
        const ENTRIES: &[(&str, &[(&str, &str)])] = &[
            ("東京へ行った", &[
                ("東京", "東京,名詞,固有名詞,地名,一般,*,*,トウキョウ,東京"),
                ("へ", "へ,助詞,格助詞,*,*,*,*,ヘ,へ"),
                ("行っ", "行っ,動詞,非自立可能,*,*,五段-カ行,連用形-促音便,イッ,行く"),
                ("た", "た,助動詞,*,*,*,助動詞-タ,終止形-一般,タ,た"),
            ]),
            ("歩いている", &[
                ("歩い", "歩い,動詞,一般,*,*,五段-カ行,連用形-イ音便,アルイ,歩く"),
                ("て", "て,助詞,接続助詞,*,*,*,*,テ,て"),
                ("いる", "いる,動詞,非自立可能,*,*,上一段-ア行,終止形-一般,イル,居る"),
            ]),
            ("食べてしまった", &[
                ("食べ", "食べ,動詞,一般,*,*,下一段-バ行,連用形-一般,タベ,食べる"),
                ("て", "て,助詞,接続助詞,*,*,*,*,テ,て"),
                ("しまっ", "しまっ,動詞,非自立可能,*,*,五段-ワア行,連用形-促音便,シマッ,仕舞う"),
                ("た", "た,助動詞,*,*,*,助動詞-タ,終止形-一般,タ,た"),
            ]),
            ("行かない", &[
                ("行か", "行か,動詞,非自立可能,*,*,五段-カ行,未然形-一般,イカ,行く"),
                ("ない", "ない,助動詞,*,*,*,助動詞-ナイ,終止形-一般,ナイ,ない"),
            ]),
            ("好きです", &[
                ("好き", "好き,形状詞,一般,*,*,*,*,スキ,好き"),
                ("です", "です,助動詞,*,*,*,助動詞-デス,終止形-一般,デス,です"),
            ]),
            ("君を見ていた", &[
                ("君", "君,代名詞,*,*,*,*,*,キミ,君"),
                ("を", "を,助詞,格助詞,*,*,*,*,ヲ,を"),
                ("見", "見,動詞,非自立可能,*,*,上一段-マ行,連用形-一般,ミ,見る"),
                ("て", "て,助詞,接続助詞,*,*,*,*,テ,て"),
                ("い", "い,動詞,非自立可能,*,*,上一段-ア行,連用形-一般,イ,居る"),
                ("た", "た,助動詞,*,*,*,助動詞-タ,終止形-一般,タ,た"),
            ]),
            ("二人で歩いた", &[
                ("二人", "二人,名詞,普通名詞,副詞可能,*,*,*,フタリ,二人"),
                ("で", "で,助詞,格助詞,*,*,*,*,デ,で"),
                ("歩い", "歩い,動詞,一般,*,*,五段-カ行,連用形-イ音便,アルイ,歩く"),
                ("た", "た,助動詞,*,*,*,助動詞-タ,終止形-一般,タ,た"),
            ]),
            ("何すればいい", &[
                ("何", "何,代名詞,*,*,*,*,*,ナン,何"),
                ("すれ", "すれ,動詞,非自立可能,*,*,サ行変格,仮定形-一般,スレ,為る"),
                ("ば", "ば,助詞,接続助詞,*,*,*,*,バ,ば"),
                ("いい", "いい,形容詞,非自立可能,*,*,形容詞,終止形-一般,イイ,良い"),
            ]),
            ("何を見ているの", &[
                ("何", "何,代名詞,*,*,*,*,*,ナン,何"),
                ("を", "を,助詞,格助詞,*,*,*,*,ヲ,を"),
                ("見", "見,動詞,非自立可能,*,*,上一段-マ行,連用形-一般,ミ,見る"),
                ("て", "て,助詞,接続助詞,*,*,*,*,テ,て"),
                ("いる", "いる,動詞,非自立可能,*,*,上一段-ア行,連体形-一般,イル,居る"),
                ("の", "の,助詞,終助詞,*,*,*,*,ノ,の"),
            ]),
            ("夢は何", &[
                ("夢", "夢,名詞,普通名詞,一般,*,*,*,ユメ,夢"),
                ("は", "は,助詞,係助詞,*,*,*,*,ハ,は"),
                ("何", "何,代名詞,*,*,*,*,*,ナン,何"),
            ]),
            ("何で泣くの", &[
                ("何", "何,代名詞,*,*,*,*,*,ナン,何"),
                ("で", "で,助詞,格助詞,*,*,*,*,デ,で"),
                ("泣く", "泣く,動詞,一般,*,*,五段-カ行,連体形-一般,ナク,泣く"),
                ("の", "の,助詞,準体助詞,*,*,*,*,ノ,の"),
            ]),
            ("何度も言った", &[
                ("何度", "何度,名詞,普通名詞,一般,*,*,*,ナンド,何度"),
                ("も", "も,助詞,係助詞,*,*,*,*,モ,も"),
                ("言っ", "言っ,動詞,一般,*,*,五段-ワア行,連用形-促音便,イッ,言う"),
                ("た", "た,助動詞,*,*,*,助動詞-タ,終止形-一般,タ,た"),
            ]),
            ("何だろう", &[
                ("何", "何,代名詞,*,*,*,*,*,ナン,何"),
                ("だろう", "だろう,助動詞,*,*,*,助動詞-ダ,意志推量形,ダロウ,だ"),
            ]),
            ("私は歩く", &[
                ("私", "私,代名詞,*,*,*,*,*,ワタクシ,私"),
                ("は", "は,助詞,係助詞,*,*,*,*,ハ,は"),
                ("歩く", "歩く,動詞,一般,*,*,五段-カ行,終止形-一般,アルク,歩く"),
            ]),
            ("明日もまた会える", &[
                ("明日", "明日,名詞,普通名詞,副詞可能,*,*,*,アス,明日"),
                ("も", "も,助詞,係助詞,*,*,*,*,モ,も"),
                ("また", "また,副詞,*,*,*,*,*,マタ,又"),
                ("会える", "会える,動詞,一般,*,*,下一段-ア行,終止形-一般,アエル,会う"),
            ]),
            ("鏡よ", &[
                ("鏡", "鏡,名詞,普通名詞,一般,*,*,*,カガミ,鏡"),
                ("よ", "よ,助詞,終助詞,*,*,*,*,ヨ,よ"),
            ]),
            ("形になる", &[
                ("形", "形,名詞,普通名詞,一般,*,*,*,カタチ,形"),
                ("に", "に,助詞,格助詞,*,*,*,*,ニ,に"),
                ("なる", "なる,動詞,非自立可能,*,*,五段-ラ行,終止形-一般,ナル,成る"),
            ]),
            ("悪か正義か", &[
                ("悪", "悪,形容詞,一般,*,*,形容詞,語幹-一般,ワル,悪い"),
                ("か", "か,助詞,副助詞,*,*,*,*,カ,か"),
                ("正義", "正義,名詞,普通名詞,一般,*,*,*,セイギ,正義"),
                ("か", "か,助詞,終助詞,*,*,*,*,カ,か"),
            ]),
            ("今は眠ろう", &[
                ("今", "今,名詞,普通名詞,副詞可能,*,*,*,イマ,今"),
                ("は", "は,助詞,係助詞,*,*,*,*,ハ,は"),
                ("眠ろう", "眠ろう,動詞,一般,*,*,五段-ラ行,意志推量形,ネムロウ,眠る"),
            ]),
            ("時が過ぎた", &[
                ("時", "時,名詞,普通名詞,副詞可能,*,*,*,トキ,時"),
                ("が", "が,助詞,格助詞,*,*,*,*,ガ,が"),
                ("過ぎ", "過ぎ,動詞,非自立可能,*,*,上一段-ガ行,連用形-一般,スギ,過ぎる"),
                ("た", "た,助動詞,*,*,*,助動詞-タ,終止形-一般,タ,た"),
            ]),
            ("身体が動く", &[
                ("身体", "身体,名詞,普通名詞,一般,*,*,*,シンタイ,身体"),
                ("が", "が,助詞,格助詞,*,*,*,*,ガ,が"),
                ("動く", "動く,動詞,一般,*,*,五段-カ行,終止形-一般,ウゴク,動く"),
            ]),
            ("彷徨う心", &[
                ("彷徨う", "彷徨う,動詞,一般,*,*,五段-ワア行,連体形-一般,サマヨウ,さ迷う"),
                ("心", "心,名詞,普通名詞,サ変可能,*,*,*,ココロ,心"),
            ]),
            ("此方へ来て", &[
                ("此方", "此方,代名詞,*,*,*,*,*,コチラ,此方"),
                ("へ", "へ,助詞,格助詞,*,*,*,*,ヘ,へ"),
                ("来", "来,動詞,非自立可能,*,*,カ行変格,連用形-一般,キ,来る"),
                ("て", "て,助詞,接続助詞,*,*,*,*,テ,て"),
            ]),
            ("鏡よ鏡", &[
                ("鏡", "鏡,名詞,普通名詞,一般,*,*,*,カガミ,鏡"),
                ("よ", "よ,形容詞,非自立可能,*,*,形容詞,語幹-一般,ヨ,良い"),
                ("鏡", "鏡,接尾辞,名詞的,一般,*,*,*,キョウ,鏡"),
            ]),
            ("道を\u{3000}形にする", &[
                ("道", "道,名詞,普通名詞,一般,*,*,*,ミチ,道"),
                ("を", "を,助詞,格助詞,*,*,*,*,ヲ,を"),
                ("\u{3000}", "*,名詞,普通名詞,サ変可能,*,*,*,*,*"),
                ("形", "形,接尾辞,名詞的,一般,*,*,*,ガタ,形"),
                ("に", "に,助詞,格助詞,*,*,*,*,ニ,に"),
                ("する", "する,動詞,非自立可能,*,*,サ行変格,終止形-一般,スル,為る"),
            ]),
            ("空を翔て", &[
                ("空", "空,名詞,普通名詞,一般,*,*,*,ソラ,空"),
                ("を", "を,助詞,格助詞,*,*,*,*,ヲ,を"),
                ("翔", "翔,名詞,固有名詞,人名,名,*,*,ショウ,翔"),
                ("て", "て,助詞,副助詞,*,*,*,*,テ,って"),
            ]),
            ("星は瞬く", &[
                ("星", "星,名詞,普通名詞,一般,*,*,*,ホシ,星"),
                ("は", "は,助詞,係助詞,*,*,*,*,ハ,は"),
                ("瞬く", "瞬く,動詞,一般,*,*,五段-カ行,終止形-一般,シバタタク,瞬く"),
            ]),
            ("夜の灯火", &[
                ("夜", "夜,名詞,普通名詞,副詞可能,*,*,*,ヨル,夜"),
                ("の", "の,助詞,格助詞,*,*,*,*,ノ,の"),
                ("灯火", "灯火,名詞,普通名詞,一般,*,*,*,トウカ,灯火"),
            ]),
            ("ここに集いし者", &[
                ("ここ", "ここ,代名詞,*,*,*,*,*,ココ,此処"),
                ("に", "に,助詞,格助詞,*,*,*,*,ニ,に"),
                ("集い", "集い,動詞,一般,*,*,五段-カ行,連用形-イ音便,スダイ,集く"),
                ("し", "し,助動詞,*,*,*,文語助動詞-キ,連体形-一般,シ,き"),
                ("者", "者,名詞,普通名詞,一般,*,*,*,モノ,者"),
            ]),
            ("夢の欠片", &[
                ("夢", "夢,名詞,普通名詞,一般,*,*,*,ユメ,夢"),
                ("の", "の,助詞,格助詞,*,*,*,*,ノ,の"),
                ("欠片", "欠片,名詞,普通名詞,一般,*,*,*,カケラ,欠片"),
            ]),
            ("夢じゃない", &[
                ("夢", "夢,名詞,普通名詞,一般,*,*,*,ユメ,夢"),
                ("じゃ", "じゃ,助動詞,*,*,*,助動詞-ダ,連用形-融合,ジャ,だ"),
                ("ない", "ない,形容詞,非自立可能,*,*,形容詞,終止形-一般,ナイ,無い"),
            ]),
            ("嘘じゃなくて", &[
                ("嘘", "嘘,名詞,普通名詞,一般,*,*,*,ウソ,嘘"),
                ("じゃ", "じゃ,助動詞,*,*,*,助動詞-ダ,連用形-融合,ジャ,だ"),
                ("なく", "なく,形容詞,非自立可能,*,*,形容詞,連用形-一般,ナク,無い"),
                ("て", "て,助詞,接続助詞,*,*,*,*,テ,て"),
            ]),
            ("いつだって", &[
                ("いつ", "いつ,代名詞,*,*,*,*,*,イツ,いつ"),
                ("だ", "だ,助動詞,*,*,*,助動詞-ダ,終止形-一般,ダ,だ"),
                ("って", "って,助詞,副助詞,*,*,*,*,ッテ,って"),
            ]),
            ("誰だって笑う", &[
                ("誰", "誰,代名詞,*,*,*,*,*,ダレ,誰"),
                ("だ", "だ,助動詞,*,*,*,助動詞-ダ,終止形-一般,ダ,だ"),
                ("って", "って,助詞,副助詞,*,*,*,*,ッテ,って"),
                ("笑う", "笑う,動詞,一般,*,*,五段-ワア行,終止形-一般,ワラウ,笑う"),
            ]),
            ("遠いから見えない", &[
                ("遠い", "遠い,形容詞,一般,*,*,形容詞,終止形-一般,トオイ,遠い"),
                ("から", "から,助詞,接続助詞,*,*,*,*,カラ,から"),
                ("見え", "見え,動詞,一般,*,*,下一段-ア行,未然形-一般,ミエ,見える"),
                ("ない", "ない,助動詞,*,*,*,助動詞-ナイ,終止形-一般,ナイ,ない"),
            ]),
            ("泣いたけど来た", &[
                ("泣い", "泣い,動詞,一般,*,*,五段-カ行,連用形-イ音便,ナイ,泣く"),
                ("た", "た,助動詞,*,*,*,助動詞-タ,終止形-一般,タ,た"),
                ("けど", "けど,助詞,接続助詞,*,*,*,*,ケド,けれど"),
                ("来", "来,動詞,非自立可能,*,*,カ行変格,連用形-一般,キ,来る"),
                ("た", "た,助動詞,*,*,*,助動詞-タ,終止形-一般,タ,た"),
            ]),
            ("寒いので帰る", &[
                ("寒い", "寒い,形容詞,一般,*,*,形容詞,連体形-一般,サムイ,寒い"),
                ("の", "の,助詞,準体助詞,*,*,*,*,ノ,の"),
                ("で", "で,助動詞,*,*,*,助動詞-ダ,連用形-一般,デ,だ"),
                ("帰る", "帰る,動詞,一般,*,*,五段-ラ行,終止形-一般,カエル,帰る"),
            ]),
            ("何色の空", &[
                ("何色", "何色,名詞,普通名詞,一般,*,*,*,ナニイロ,何色"),
                ("の", "の,助詞,格助詞,*,*,*,*,ノ,の"),
                ("空", "空,名詞,普通名詞,一般,*,*,*,ソラ,空"),
            ]),
            ("車で来た", &[
                ("車", "車,名詞,普通名詞,一般,*,*,*,クルマ,車"),
                ("で", "で,助詞,格助詞,*,*,*,*,デ,で"),
                ("来", "来,動詞,非自立可能,*,*,カ行変格,連用形-一般,キ,来る"),
                ("た", "た,助動詞,*,*,*,助動詞-タ,終止形-一般,タ,た"),
            ]),
        ];
        let (_, words) = ENTRIES.iter().find(|(known, _)| *known == phrase).expect("a recorded phrase");
        let fields = |details: &str| details.split(',').map(str::to_string).collect();
        words.iter().map(|(surface, details)| (surface.to_string(), fields(details))).collect()
    }

    /// A recorded SudachiDict line, read by the rules.
    fn sudachi(phrase: &str) -> String {
        read_words(correct_readings(in_ipadics_shape(Dictionary::Sudachi, recorded(phrase))))
    }

    #[test]
    fn sudachidict_reads_plain_lines_as_ipadic_does() {
        let same = [
            "東京へ行った", "歩いている", "食べてしまった", "行かない", "好きです", "君を見ていた", "二人で歩いた",
            "何すればいい", "何を見ているの", "夢は何", "何度も言った", "私は歩く", "明日もまた会える", "鏡よ", "形になる",
            "今は眠ろう", "時が過ぎた", "彷徨う心", "此方へ来て", "夢の欠片", "夢じゃない", "嘘じゃなくて", "いつだって",
            "誰だって笑う",
        ];
        for phrase in same {
            assert_eq!(Some(sudachi(phrase)), romanize(phrase, true), "{phrase}");
        }
    }

    #[test]
    fn sudachidicts_misreadings_are_put_right() {
        // 何 is なに unless what follows makes it なん.
        assert_eq!(sudachi("夢は何"), "yume wa nani");
        assert_eq!(sudachi("何だろう"), "nandarou");
        assert_eq!(sudachi("何で泣くの"), "nan de naku no");
        assert_eq!(sudachi("私は歩く"), "watashi wa aruku");
        assert_eq!(sudachi("明日もまた会える"), "ashita mo mata aeru");
        assert_eq!(sudachi("身体が動く"), "karada ga ugoku");
        assert_eq!(sudachi("悪か正義か"), "aku ka seigi ka");
        // Taken for the end of a compound, as in 望遠鏡 and 三日月形.
        assert_eq!(sudachi("鏡よ鏡"), "kagami yo kagami");
        assert_eq!(sudachi("道を\u{3000}形にする"), "michi o katachi ni suru");
        assert_eq!(sudachi("空を翔て"), "sora o kakete");
        assert_eq!(sudachi("星は瞬く"), "hoshi wa matataku");
        assert_eq!(sudachi("夜の灯火"), "yoru no tomoshibi");
        assert_eq!(sudachi("ここに集いし者"), "koko ni tsudoishi mono");
    }

    #[test]
    fn sudachidict_words_lean_on_the_one_before_only_after_te_and_ba() {
        // 来る may lean on a verb before it (持って来た), but not across けど.
        assert_eq!(sudachi("泣いたけど来た"), "naitakedo kita");
        assert_eq!(sudachi("遠いから見えない"), "tooikara mienai");
        assert_eq!(sudachi("歩いている"), "aruiteiru");
        // Nor after the で that is "by": 車で 来た.
        assert_eq!(sudachi("車で来た"), "kuruma de kita");
        // One word to it, and なに.
        assert_eq!(sudachi("何色の空"), "naniiro no sora");
    }

    /// Reads the lines of the dictionary trial (kept outside the repository,
    /// see the design) with the installed SudachiDict and with IPADIC, and
    /// prints where they differ, most frequent first. Run with
    /// `--ignored --nocapture`; it does nothing where there is no trial.
    #[test]
    #[ignore]
    fn sudachidict_on_the_trials_lines() {
        let Some(home) = dirs::cache_dir() else { return };
        let Ok(trial) = std::fs::read_to_string(home.join("symphh-dictionary-trial/out-ipadic.tsv")) else { return };
        let root = crate::dictionary::root().unwrap();
        let opened = open(Dictionary::Sudachi, &crate::dictionary::folder(&root, Dictionary::Sudachi)).unwrap();
        let (mut lines, mut differ) = (0, 0);
        let mut words: std::collections::HashMap<(String, String), usize> = Default::default();
        for line in trial.lines().filter_map(|row| row.split('\t').next()) {
            lines += 1;
            let (ours, theirs) = (romanize(line, true).unwrap_or_default(), romanize_with(Some(&opened), line, true).unwrap_or_default());
            if ours == theirs {
                continue;
            }
            differ += 1;
            let (a, b): (Vec<&str>, Vec<&str>) = (ours.split(' ').collect(), theirs.split(' ').collect());
            if a.len() == b.len() {
                for (a, b) in a.iter().zip(&b).filter(|(a, b)| a != b) {
                    *words.entry((a.to_string(), b.to_string())).or_default() += 1;
                }
            } else {
                *words.entry(("(split differently)".into(), String::new())).or_default() += 1;
            }
        }
        let mut most: Vec<_> = words.into_iter().collect();
        most.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
        println!("{differ} of {lines} lines differ");
        for ((ipadic, sudachi), count) in most.iter().take(70) {
            println!("{count:4}  {ipadic} -> {sudachi}");
        }
    }

    #[test]
    fn keeps_whole_words_whole() {
        assert_eq!(romanize("胸の高鳴りを聞け", true).as_deref(), Some("mune no takanari o kike"));
        assert_eq!(romanize("人生(エンタメ)", true).as_deref(), Some("jinsei(entame)"));
        assert_eq!(romanize("高鳴る鼓動", true).as_deref(), Some("takanaru kodou"));
        let heart = Ruby { text: "高鳴".into(), reading: Some("たかな".into()) };
        assert_eq!(furigana("高鳴りを").unwrap()[0], heart);
    }

    #[test]
    fn reads_aida_except_in_set_phrases() {
        for (line, read) in [
            ("長い間", "nagai aida"),
            ("君との間に", "kimi to no aida ni"),
            ("この間", "konoaida"),
            ("巡る間の", "meguru aida no"),
            ("束の間", "tsukanoma"),
            ("間が悪い", "ma ga warui"),
            ("間もない", "ma mo nai"),
            ("出会って間もない", "deatte ma mo nai"),
            ("知らぬ間に", "shiranu ma ni"),
            ("いつの間にか", "itsunomanika"),
            ("時間", "jikan"),
        ] {
            assert_eq!(romanize(line, true).as_deref(), Some(read), "{line}");
        }
    }

    #[test]
    fn spaces_survive() {
        let text = |line: &str| furigana(line).unwrap().into_iter().map(|r| r.text).collect::<String>();
        for line in ["廻れ 廻れ時代の", "(Hey you, hey!) 心 ", "君と  going home 東京　へ"] {
            assert_eq!(text(line), line);
        }
        assert_eq!(romanize("廻れ 廻れ時代の", true).as_deref(), Some("maware maware jidai no"));
        assert_eq!(romanize("(one, two) 心", true).as_deref(), Some("(one, two) kokoro"));
    }

    #[test]
    fn furigana_sits_over_kanji_only() {
        let show = |line: &str| -> Vec<(String, Option<String>)> {
            furigana(line).unwrap().into_iter().map(|r| (r.text, r.reading)).collect()
        };
        let r = |t: &str, k: &str| (t.to_string(), Some(k.to_string()));
        let t = |t: &str| (t.to_string(), None);
        assert_eq!(show("君の名は"), [r("君", "きみ"), t("の"), r("名", "な"), t("は")]);
        // The kana ending of 行った is not repeated in the reading.
        assert_eq!(show("東京へ行った"), [r("東京", "とうきょう"), t("へ"), r("行", "い"), t("った")]);
        assert_eq!(show("好きです"), [r("好", "す"), t("きです")]);
        // Kana between kanji splits the reading, so each kanji gets its own.
        assert_eq!(show("詰め込んだ"), [r("詰", "つ"), t("め"), r("込", "こ"), t("んだ")]);
        assert_eq!(show("綺麗なもの"), [r("綺麗", "きれい"), t("なもの")]);
        assert_eq!(furigana("ありがとう"), None);
        assert_eq!(furigana("hello"), None);
    }

    #[test]
    fn detects_japanese() {
        assert!(looks_japanese(["君の名は"]));
        assert!(!looks_japanese(["你好", "hello"]));
    }
}
