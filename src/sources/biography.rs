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
    let plain = entities(&without_tags(text));
    let settled = plain.split_whitespace().collect::<Vec<_>>().join(" ");
    // A full stop left over from a sentence that was all link says nothing.
    (settled.chars().filter(|c| c.is_alphanumeric()).count() >= 2).then_some(settled)
}

/// What ends a line or a block on a page. Their place is taken by a space.
const BREAKS: [&str; 13] = ["br", "p", "div", "li", "ul", "ol", "tr", "h1", "h2", "h3", "h4", "h5", "h6"];

/// `text` with its tags taken out, and with them the link that only says to
/// read more elsewhere (Last.fm ends every summary with one).
fn without_tags(text: &str) -> String {
    let mut plain = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find('<') {
        plain.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        let is_tag = after.starts_with(|c: char| c.is_ascii_alphabetic() || c == '/');
        let Some(end) = after.find('>').filter(|_| is_tag) else {
            // A lone "<", as in "<3".
            plain.push('<');
            rest = after;
            continue;
        };
        let name: String =
            after[..end].trim_start_matches('/').chars().take_while(char::is_ascii_alphanumeric).collect::<String>().to_lowercase();
        rest = &after[end + 1..];
        if name == "a" && !after.starts_with('/') {
            let said = rest.find("</").map_or(rest, |close| &rest[..close]);
            if said.trim_start().to_lowercase().starts_with("read more") {
                rest = &rest[said.len()..];
            }
        } else if BREAKS.contains(&name.as_str()) {
            plain.push(' ');
        }
    }
    plain.push_str(rest);
    plain
}

/// `text` with its entities written out: "&amp;" as "&", "&#39;" as "'".
/// One that is not known stays as it is.
fn entities(text: &str) -> String {
    let mut plain = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find('&') {
        plain.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        let known = after.find(';').filter(|end| *end <= 10).and_then(|end| Some((entity(&after[..end])?, end)));
        match known {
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
        return char::from_u32(code).filter(|c| !c.is_control());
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
    use super::{clean, listed_id};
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
