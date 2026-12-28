//! What a server writes about an artist, made fit to show: servers send it
//! as a web page would have it, with tags, entities and a link to read on.

use crate::library::SourceArtist;

/// The server's own id for the artist it lists as `name`, if it lists them
/// and has an id for them. Names are matched the way pictures are: without
/// regard to case or the spaces around them.
pub fn listed_id<'a>(listed: &'a [SourceArtist], name: &str) -> Option<&'a str> {
    let key = |name: &str| name.trim().to_lowercase();
    let wanted = key(name);
    listed.iter().filter(|artist| key(&artist.name) == wanted).find_map(|artist| artist.id.as_deref())
}

/// A biography as plain text on one line, or `None` if nothing is left of it.
pub fn clean(text: &str) -> Option<String> {
    let plain = entities(&without_tags(start_of(text, MOST_READ)));
    let mut settled = plain.split_whitespace().collect::<Vec<_>>().join(" ");
    if let Some((end, _)) = settled.char_indices().nth(MOST) {
        // Cut at a word, and say that there was more.
        let cut = settled[..end].rfind(' ').unwrap_or(end);
        settled.truncate(cut);
        settled.push('…');
    }
    // A full stop left over from a sentence that was all link says nothing.
    (settled.chars().filter(|c| c.is_alphanumeric()).count() >= 2).then_some(settled)
}

/// The most characters of a biography that are kept. What servers send is a
/// few paragraphs; this is several pages.
pub const MOST: usize = 6000;

/// How much of what a server sent is read at all, in bytes.
const MOST_READ: usize = 256 * 1024;

/// The first `most` bytes of `text`, or fewer so as not to split a character.
fn start_of(text: &str, most: usize) -> &str {
    let mut end = most.min(text.len());
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

/// What ends a line or a block on a page. Their place is taken by a space.
const BREAKS: [&str; 13] = ["br", "p", "div", "li", "ul", "ol", "tr", "h1", "h2", "h3", "h4", "h5", "h6"];

/// `text` with its tags taken out, and with them what a page would not show
/// (scripts, styles, comments) and the link that only says to read more
/// elsewhere (Last.fm ends every summary with one).
///
/// The text is gone through once, whatever is in it: a reply of nothing but
/// brackets must not keep a thread busy for minutes.
fn without_tags(text: &str) -> String {
    let mut plain = String::with_capacity(text.len());
    let mut rest = text;
    // Once no ">" is left, no "<" after it opens a tag, and it is not looked for again.
    let mut closers_left = true;
    while let Some(start) = rest.find('<') {
        plain.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        if let Some(comment) = after.strip_prefix("!--") {
            rest = comment.find("-->").map_or("", |end| &comment[end + 3..]);
            continue;
        }
        let opens = closers_left && after.starts_with(|c: char| c.is_ascii_alphabetic() || c == '/');
        let Some(end) = opens.then(|| after.find('>')).flatten() else {
            // A lone "<", as in "<3", or a tag that never ends.
            closers_left &= !opens;
            plain.push('<');
            rest = after;
            continue;
        };
        let closing = after.starts_with('/');
        let name: String = after[..end]
            .trim_start_matches('/')
            .chars()
            .take_while(char::is_ascii_alphanumeric)
            .collect::<String>()
            .to_lowercase();
        rest = &after[end + 1..];
        if closing {
            if BREAKS.contains(&name.as_str()) {
                plain.push(' ');
            }
        } else if name == "script" || name == "style" {
            // Up to its end; the closing tag goes as any tag does.
            rest = closing_tag(rest, &name).map_or("", |at| &rest[at..]);
        } else if name == "a" {
            // Only the start of what it says is looked at.
            let says: String = rest.trim_start().chars().take(9).collect::<String>().to_lowercase();
            if says == "read more" {
                rest = rest.find("</").map_or("", |close| &rest[close..]);
            }
        } else if BREAKS.contains(&name.as_str()) {
            plain.push(' ');
        }
    }
    plain.push_str(rest);
    plain
}

/// Where the closing tag of `name` starts in `text`, in whatever case.
fn closing_tag(text: &str, name: &str) -> Option<usize> {
    text.match_indices("</").map(|(at, _)| at).find(|at| {
        text[at + 2..].bytes().zip(name.bytes()).filter(|(found, wanted)| found.eq_ignore_ascii_case(wanted)).count()
            == name.len()
    })
}

/// `text` with its entities written out: "&amp;" as "&", "&#39;" as "'".
/// One that is not known stays as it is.
fn entities(text: &str) -> String {
    let mut plain = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find('&') {
        plain.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        // No entity is longer than this, so no further is looked.
        let end = after.bytes().take(11).position(|byte| byte == b';');
        match end.and_then(|end| Some((entity(&after[..end])?, end))) {
            Some((character, end)) => {
                plain.push(character);
                rest = &after[end + 1..];
            }
            None => {
                plain.push('&');
                rest = after;
            }
        }
    }
    plain.push_str(rest);
    plain
}

/// The character an entity stands for, by its name or its number.
fn entity(name: &str) -> Option<char> {
    if let Some(number) = name.strip_prefix('#') {
        let code = match number.strip_prefix(['x', 'X']) {
            Some(hex) => u32::from_str_radix(hex, 16).ok()?,
            None => number.parse().ok()?,
        };
        // A line break written out as a number is white space like any other.
        return char::from_u32(code).map(|c| if c.is_control() { ' ' } else { c });
    }
    Some(match name {
        "amp" => '&',
        "lt" => '<',
        "gt" => '>',
        "quot" => '"',
        "apos" => '\'',
        "nbsp" => '\u{a0}',
        "ndash" => '–',
        "mdash" => '—',
        "hellip" => '…',
        "lsquo" => '‘',
        "rsquo" => '’',
        "ldquo" => '“',
        "rdquo" => '”',
        "eacute" => 'é',
        "egrave" => 'è',
        "ecirc" => 'ê',
        "aacute" => 'á',
        "agrave" => 'à',
        "acirc" => 'â',
        "auml" => 'ä',
        "aring" => 'å',
        "oacute" => 'ó',
        "ouml" => 'ö',
        "oslash" => 'ø',
        "uacute" => 'ú',
        "uuml" => 'ü',
        "iacute" => 'í',
        "ntilde" => 'ñ',
        "ccedil" => 'ç',
        "szlig" => 'ß',
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::{MOST, clean, listed_id};
    use crate::library::SourceArtist;

    fn artist(name: &str, id: Option<&str>) -> SourceArtist {
        SourceArtist { name: name.into(), id: id.map(str::to_string), picture_id: None, picture: None }
    }

    #[test]
    fn a_biography_is_plain_text() {
        let sent = "Tuki is a <b>singer</b>&#39;s name &amp; more.\n\n  Second   line. <a target=\"_blank\" href=\"https://www.last.fm/music/tuki.\">Read more on Last.fm</a>";
        assert_eq!(clean(sent).as_deref(), Some("Tuki is a singer's name & more. Second line."));
        assert_eq!(clean("caf&eacute; &quot;x&quot; &lt;3 &#x41;&nbsp;B").as_deref(), Some("café \"x\" <3 A B"));
        // What ends a line or a paragraph on a page leaves a space here.
        assert_eq!(clean("<p>One.</p><p>Two.<br>Three.</p>").as_deref(), Some("One. Two. Three."));
        // A link in the text keeps its words; an entity nobody knows stays as it is.
        assert_eq!(clean("By <a href=\"x\">Ado</a> &bogus; &amp;amp;").as_deref(), Some("By Ado &bogus; &amp;"));
    }

    #[test]
    fn a_careless_servers_biography_is_still_fit_to_show() {
        // Line breaks written as entities are white space.
        assert_eq!(clean("One.&#10;&#13;Two.&#9;Three.").as_deref(), Some("One. Two. Three."));
        // What a page would not show is not shown here either.
        let hidden = "A<script>alert(1)</script>B <style>p { color: red }</style><!-- a note -->C";
        assert_eq!(clean(hidden).as_deref(), Some("AB C"));
        // Far more than anyone writes about an artist is cut short, at a word.
        let kept = clean(&"word ".repeat(10_000)).unwrap();
        assert!(kept.chars().count() <= MOST + 1 && kept.ends_with("word…"), "{} characters", kept.chars().count());
        assert_eq!(clean(&"word ".repeat(40)).unwrap(), "word ".repeat(40).trim_end());
    }

    #[test]
    fn a_reply_of_nothing_but_brackets_is_read_through_once() {
        let started = std::time::Instant::now();
        for hostile in ["<", "&", "<a>", "<a href=", "&amp"] {
            clean(&hostile.repeat(30_000));
        }
        assert!(started.elapsed() < std::time::Duration::from_secs(3), "{:?}", started.elapsed());
    }

    #[test]
    fn a_biography_with_nothing_in_it_is_none() {
        for sent in ["", "   \n", "<a href=\"https://www.last.fm/music/x\">Read more on Last.fm</a>", "<p></p>", " . "] {
            assert_eq!(clean(sent), None, "{sent:?}");
        }
    }

    #[test]
    fn an_artist_is_found_whatever_the_case() {
        let listed = [artist("Tuki. ", Some("ar-1")), artist("Other", Some("ar-2")), artist("NoId", None)];
        assert_eq!(listed_id(&listed, "tuki."), Some("ar-1"));
        assert_eq!(listed_id(&listed, "NOID"), None);
        assert_eq!(listed_id(&listed, "nobody"), None);
        // Listed twice, once without an id: the one that has it.
        let twice = [artist("Ado", None), artist("ado", Some("ar-9"))];
        assert_eq!(listed_id(&twice, "Ado"), Some("ar-9"));
    }
}
