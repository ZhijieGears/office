//! The little of XML that Office files need: tags with their attributes, text with its five entities and numbered characters. A
//! document type is refused, so nothing can be declared, let alone fetched.

use encoding_rs::{Encoding, UTF_8, UTF_16BE, UTF_16LE};

/// A tag without what is around it: `c r="A1"`, `/row`, `v/`.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Tag<'a>(pub &'a [u8]);

impl<'a> Tag<'a> {
    pub fn closes(self) -> bool {
        self.0.first() == Some(&b'/')
    }

    /// Whether it has nothing in it.
    pub fn empty(self) -> bool {
        self.0.last() == Some(&b'/')
    }

    /// Whether it may say what a prefix stands for.
    fn declares(self) -> bool {
        if self.closes() {
            return false;
        }
        let mut rest = self.0;
        // Calling for help takes longer than looking, and nearly all are short.
        while let Some(at) = rest.iter().position(|b| *b == b'x') {
            let from = rest.get(at..).unwrap_or_default();
            if from.starts_with(b"xmlns") {
                return true;
            }
            rest = from.get(1..).unwrap_or_default();
        }
        false
    }

    /// Its name with the prefix it has.
    pub fn name(self) -> &'a [u8] {
        let from = self.0.strip_prefix(b"/").unwrap_or(self.0);
        let end = from
            .iter()
            .position(|b| matches!(b, b' ' | b'\t' | b'\r' | b'\n' | b'/'));
        end.and_then(|e| from.get(..e)).unwrap_or(from)
    }

    /// Its name without the prefix: programs choose their own.
    pub fn local(self) -> &'a [u8] {
        local(self.name())
    }

    pub fn attributes(self) -> Attributes<'a> {
        let from = self.name().len() + usize::from(self.closes());
        Attributes(self.0.get(from..).unwrap_or_default())
    }

    /// The value of an attribute as it stands there, by its name without a prefix: one without any or with that of the tag, else another.
    pub fn get(self, name: &[u8]) -> Option<&'a [u8]> {
        let mut other = None;
        for (n, value) in self.attributes() {
            if local(n) != name {
                continue;
            }
            let before = prefix(n);
            if before.is_empty() || before == prefix(self.name()) {
                return Some(value);
            }
            other = other.or(Some(value));
        }
        other
    }

    pub fn text(self, name: &[u8]) -> Option<String> {
        let mut out = String::new();
        unescape(self.get(name)?, &mut out).then_some(out)
    }

    pub fn number(self, name: &[u8]) -> Option<u32> {
        digits(self.get(name)?)
    }

    /// Whether an attribute says yes; without it, it is `other`.
    pub fn yes(self, name: &[u8], other: bool) -> bool {
        self.get(name)
            .map_or(other, |v| matches!(v, b"1" | b"true" | b"on"))
    }
}

fn prefix(name: &[u8]) -> &[u8] {
    let at = name.iter().position(|b| *b == b':');
    at.and_then(|at| name.get(..at)).unwrap_or_default()
}

pub(crate) fn local(name: &[u8]) -> &[u8] {
    // Names are short: looking at each letter is faster than calling for help.
    name.iter()
        .position(|b| *b == b':')
        .and_then(|i| name.get(i + 1..))
        .unwrap_or(name)
}

pub(crate) fn digits(text: &[u8]) -> Option<u32> {
    if text.is_empty() || text.len() > 9 {
        return None;
    }
    text.iter().try_fold(0, |n, b| {
        b.is_ascii_digit().then(|| n * 10 + u32::from(b - b'0'))
    })
}

/// Whose elements of a part are read. Those of others are passed over with all that is in them: programs put there what they like, under
/// any name.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Whose {
    /// All of them, one after the other.
    #[default]
    All,
    /// Those of the language the first element is of.
    Same,
    /// Those of all languages of Office: a text has pictures in it, and boxes.
    Office,
}

/// What an element is to whoever reads the part.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Sort {
    Own,
    /// It offers the same thing in several ways, of which one is to be read (ISO/IEC 29500-3).
    Ways,
    Foreign,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Meaning {
    sort: Sort,
    /// Whether a way that asks for it can be read here.
    known: bool,
}

const WAYS: &str = "http://schemas.openxmlformats.org/markup-compatibility/2006";
/// Where the names of the languages of Office begin.
const OFFICE: [&str; 5] = [
    "http://schemas.openxmlformats.org/",
    "http://purl.oclc.org/ooxml/",
    "http://schemas.microsoft.com/office/",
    "urn:schemas-microsoft-com:",
    "http://purl.org/dc/",
];
/// Those of newer versions that are read here: shapes with text, and what is said of texts besides.
const NEWER: [&str; 9] = [
    "http://schemas.microsoft.com/office/word/2010/wordprocessingShape",
    "http://schemas.microsoft.com/office/word/2010/wordprocessingGroup",
    "http://schemas.microsoft.com/office/word/2010/wordprocessingCanvas",
    "http://schemas.microsoft.com/office/word/2010/wordprocessingDrawing",
    "http://schemas.microsoft.com/office/word/2010/wordml",
    "http://schemas.microsoft.com/office/word/2012/wordml",
    "http://schemas.microsoft.com/office/drawing/2010/main",
    "http://schemas.microsoft.com/office/powerpoint/2010/main",
    "http://schemas.microsoft.com/office/powerpoint/2012/main",
];

/// What the prefixes of a part stand for. Programs choose them, and may change them from element to element.
#[derive(Clone, Debug, Default)]
struct Names {
    whose: Whose,
    /// The language of the first element.
    first: String,
    /// Each prefix, how deep the element is that says it, and what it stands for; the last of a prefix holds.
    said: Vec<(Vec<u8>, u32, Meaning)>,
}

impl Names {
    fn meaning(&self, language: &str) -> Meaning {
        let first = language == self.first;
        let office =
            self.whose == Whose::Office && OFFICE.iter().any(|begin| language.starts_with(begin));
        Meaning {
            sort: match language {
                WAYS => Sort::Ways,
                _ if first || office => Sort::Own,
                _ => Sort::Foreign,
            },
            known: first || NEWER.contains(&language),
        }
    }

    fn of(&self, prefix: &[u8]) -> Option<Meaning> {
        let found = self.said.iter().rev().find(|(said, ..)| said == prefix);
        found.map(|(.., meaning)| *meaning)
    }

    /// Takes in what a tag says of prefixes: each, and the language it stands for.
    fn take(&mut self, tag: Tag<'_>, deep: u32) {
        for (name, value) in tag.attributes() {
            let Some(name) = name.strip_prefix(b"xmlns") else {
                continue;
            };
            let to = match name.split_first() {
                None => name,
                Some((b':', to)) => to,
                Some(_) => continue,
            };
            let mut language = String::new();
            unescape(value, &mut language);
            let meaning = self.meaning(language.trim());
            // Some programs say the same again and again.
            if self.of(to) != Some(meaning) {
                self.said.push((to.to_vec(), deep, meaning));
            }
        }
    }
}

/// What to do with a tag.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Say {
    Read,
    /// It is nothing itself, but what is in it is.
    Through,
    /// Neither it nor anything in it is to be read.
    Over,
}

/// Follows the elements of a part and tells which are to be read.
#[derive(Clone, Debug, Default)]
pub(crate) struct Guide {
    names: Names,
    /// The prefix of the first element.
    root: Vec<u8>,
    /// Whether every prefix stands for what it did there.
    calm: bool,
    /// How many elements are open.
    deep: u32,
    /// Elements that offer several ways: how deep they are, and whether one was taken.
    ways: Vec<(u32, bool)>,
    /// Whether these are passed over as well, for whoever only changes a part and leaves them as they stand.
    pub apart: bool,
}

impl Guide {
    pub fn new(whose: Whose) -> Self {
        let mut guide = Self::default();
        guide.names.whose = whose;
        guide
    }

    /// Whether the elements read have no prefix, so that they can be known by their bytes.
    pub fn bare(&self) -> bool {
        self.names.whose == Whose::All || (self.calm && self.root.is_empty())
    }

    /// Takes note of an element that was read by its bytes: that it opens, or closes.
    pub fn count(&mut self, opens: bool) {
        self.deep = if opens {
            self.deep + 1
        } else {
            self.deep.saturating_sub(1)
        };
    }

    /// Goes on somewhere right in the first element.
    pub fn jump(&mut self) {
        self.ways.clear();
        self.leave(1);
        self.deep = 1;
    }

    /// How many elements are open.
    #[cfg(any(feature = "edit", feature = "template"))]
    pub fn deep(&self) -> u32 {
        self.deep
    }

    /// Whether what stands so deep is one of several ways.
    #[cfg(any(feature = "edit", feature = "template"))]
    pub fn offers(&self, deep: u32) -> bool {
        self.ways.last().is_some_and(|(at, _)| at + 1 == deep)
    }

    pub fn tag(&mut self, tag: Tag<'_>) -> Say {
        if self.names.whose == Whose::All {
            return Say::Read;
        }
        let name = tag.name();
        // Nearly all are like the first and say nothing of prefixes.
        let sure = self.calm && self.deep > 0 && prefix(name) == self.root && !tag.declares();
        if tag.closes() {
            let own = sure || self.is(name) == Sort::Own;
            self.deep = self.deep.saturating_sub(1);
            if !self.calm {
                self.leave(self.deep);
            }
            if self.ways.last().is_some_and(|(at, _)| *at == self.deep) {
                self.ways.pop();
            }
            return if own { Say::Read } else { Say::Through };
        }
        if self.deep == 0 {
            self.begin(tag);
        } else if !sure {
            self.names.take(tag, self.deep);
            self.calm = self.names.said.last().is_none_or(|(_, at, _)| *at == 0);
        }
        // What newer versions put in for themselves.
        let own = local(name) != b"extLst";
        let say = match if sure { Sort::Own } else { self.is(name) } {
            Sort::Own if own => Say::Read,
            Sort::Ways if !self.apart => self.way(tag),
            Sort::Own | Sort::Ways | Sort::Foreign => Say::Over,
        };
        if say != Say::Over && !tag.empty() {
            self.deep += 1;
        } else if !self.calm {
            self.leave(self.deep);
        }
        say
    }

    fn is(&self, name: &[u8]) -> Sort {
        let meaning = self.names.of(prefix(name));
        meaning.map_or(Sort::Foreign, |m| m.sort)
    }

    /// The first element: all others are held against its language.
    fn begin(&mut self, tag: Tag<'_>) {
        let own = prefix(tag.name());
        own.clone_into(&mut self.root);
        self.names.said.clear();
        self.names.first.clear();
        let mut says = tag.attributes().filter(|(name, _)| {
            let to = name.strip_prefix(b"xmlns").unwrap_or(b"-");
            to.strip_prefix(b":").unwrap_or(to) == own
        });
        if let Some((_, language)) = says.next() {
            unescape(language, &mut self.names.first);
            self.names.first = self.names.first.trim().to_owned();
        }
        // One nobody declared stands for itself.
        let first = Meaning {
            sort: Sort::Own,
            known: true,
        };
        self.names.said.push((own.to_vec(), 0, first));
        self.names.take(tag, 0);
        self.calm = true;
    }

    fn way(&mut self, tag: Tag<'_>) -> Say {
        let last = tag.local() == b"Fallback";
        match tag.local() {
            b"AlternateContent" => {
                if !tag.empty() {
                    self.ways.push((self.deep, false));
                }
                Say::Through
            }
            b"Choice" | b"Fallback" => {
                let reads = last || self.understands(tag);
                match self.ways.last_mut() {
                    Some((at, taken)) if *at + 1 == self.deep && reads && !*taken => {
                        *taken = true;
                        Say::Through
                    }
                    _ => Say::Over,
                }
            }
            _ => Say::Over,
        }
    }

    /// Whether all a way asks for is known.
    fn understands(&self, way: Tag<'_>) -> bool {
        let all = way.text(b"Requires").unwrap_or_default();
        let known = |p: &str| self.names.of(p.as_bytes()).is_some_and(|m| m.known);
        !all.trim().is_empty() && all.split_ascii_whitespace().all(known)
    }

    /// Forgets what elements so deep or deeper said of prefixes.
    fn leave(&mut self, deep: u32) {
        let said = &mut self.names.said;
        while said.pop_if(|(_, at, _)| *at > 0 && *at >= deep).is_some() {}
        self.calm = said.last().is_none_or(|(_, at, _)| *at == 0);
    }
}

/// The encoding of XML that is not in UTF-8, and how long the mark before it is: by its first bytes, or by what it says of itself.
pub(crate) fn encoding(start: &[u8]) -> Option<(&'static Encoding, usize)> {
    match start {
        [0xFF, 0xFE, ..] => return Some((UTF_16LE, 2)),
        [0xFE, 0xFF, ..] => return Some((UTF_16BE, 2)),
        [b'<', 0, ..] => return Some((UTF_16LE, 0)),
        [0, b'<', ..] => return Some((UTF_16BE, 0)),
        _ => {}
    }
    let said = start.strip_prefix(b"<?xml")?;
    let said = Tag(said.get(..memchr::memmem::find(said, b"?>")?)?);
    let said = Encoding::for_label(Attributes(said.0).find(|(n, _)| *n == b"encoding")?.1)?;
    // Whoever wrote these two would have begun otherwise.
    (![UTF_8, UTF_16LE, UTF_16BE].contains(&said)).then_some((said, 0))
}

/// XML in UTF-8, whatever it was in; it does not say anything else of itself then.
pub(crate) fn narrow(bytes: Vec<u8>) -> Vec<u8> {
    let Some((encoding, mark)) = encoding(&bytes) else {
        return bytes;
    };
    let text = encoding
        .decode_without_bom_handling(bytes.get(mark..).unwrap_or_default())
        .0;
    let text = match text.strip_prefix("<?xml").and_then(|t| t.split_once("?>")) {
        Some((_, rest)) => rest.trim_start(),
        None => &text,
    };
    text.as_bytes().to_vec()
}

/// The attributes of a tag, as they stand there.
pub(crate) struct Attributes<'a>(&'a [u8]);

impl<'a> Iterator for Attributes<'a> {
    type Item = (&'a [u8], &'a [u8]);

    fn next(&mut self) -> Option<Self::Item> {
        let from = self
            .0
            .iter()
            .position(|b| !matches!(b, b' ' | b'\t' | b'\r' | b'\n' | b'/'))?;
        let rest = self.0.get(from..)?;
        let equals = rest.iter().position(|b| *b == b'=')?;
        let name = rest.get(..equals)?.trim_ascii_end();
        let rest = rest.get(equals + 1..)?.trim_ascii_start();
        let (quote, rest) = rest.split_first()?;
        if !matches!(quote, b'"' | b'\'') {
            return None;
        }
        let end = rest.iter().position(|b| b == quote)?;
        self.0 = rest.get(end + 1..)?;
        Some((name, rest.get(..end)?))
    }
}

/// Where the first entity or carriage return is. Most texts are short: calling for help takes longer than looking.
fn special(text: &[u8]) -> Option<usize> {
    if text.len() < 24 {
        return text.iter().position(|b| matches!(b, b'&' | b'\r'));
    }
    memchr::memchr2(b'&', b'\r', text)
}

/// Puts text without its entities behind `out`, every end of a line as a line feed; false where it is no text or has an entity nobody declared.
pub(crate) fn unescape(text: &[u8], out: &mut String) -> bool {
    let Ok(mut text) = std::str::from_utf8(text) else {
        return false;
    };
    while let Some(at) = special(text.as_bytes()) {
        let Some((before, rest)) = text.split_at_checked(at) else {
            return false;
        };
        out.push_str(before);
        if let Some(rest) = rest.strip_prefix('\r') {
            out.push('\n');
            text = rest.strip_prefix('\n').unwrap_or(rest);
            continue;
        }
        let Some((name, after)) = rest.get(1..).and_then(|r| r.split_once(';')) else {
            return false;
        };
        let c = match name {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            _ => name.strip_prefix('#').and_then(|n| {
                n.strip_prefix('x')
                    .map_or_else(|| n.parse().ok(), |x| u32::from_str_radix(x, 16).ok())
                    .and_then(char::from_u32)
            }),
        };
        let Some(c) = c else {
            return false;
        };
        out.push(c);
        text = after;
    }
    out.push_str(text);
    true
}

/// Whether XML can hold a character at all.
pub(crate) fn allowed(c: char) -> bool {
    !matches!(c, '\0'..='\x08' | '\x0B' | '\x0C' | '\x0E'..='\x1F' | '\u{FFFE}' | '\u{FFFF}')
}

/// Text as XML writes it, between tags and in attributes alike. What XML cannot hold at all is left out: one such letter would make the whole
/// file unreadable.
pub(crate) fn escape(text: &str, out: &mut Vec<u8>) {
    let mut from = 0;
    let bytes = text.as_bytes();
    for (i, b) in bytes.iter().enumerate() {
        let entity: &[u8] = match b {
            b'&' => b"&amp;",
            b'<' => b"&lt;",
            b'>' => b"&gt;",
            b'"' => b"&quot;",
            // A bare one is read as a line feed.
            b'\r' => b"&#13;",
            0..=0x08 | 0x0B | 0x0C | 0x0E..=0x1F => b"",
            // The three bytes of U+FFFE and U+FFFF.
            0xEF if matches!(bytes.get(i + 1..i + 3), Some([0xBF, 0xBE | 0xBF])) => {
                out.extend_from_slice(bytes.get(from..i).unwrap_or_default());
                from = i + 3;
                continue;
            }
            _ => continue,
        };
        out.extend_from_slice(bytes.get(from..i).unwrap_or_default());
        out.extend_from_slice(entity);
        from = i + 1;
    }
    out.extend_from_slice(bytes.get(from..).unwrap_or_default());
}

/// How far a tag goes that begins at the front of `bytes`: to its `>`, past those inside quotes.
pub(crate) fn tag_end(bytes: &[u8], from: &mut usize, quote: &mut u8) -> Option<usize> {
    for (i, b) in bytes.iter().enumerate().skip(*from) {
        if *quote != 0 {
            if b == quote {
                *quote = 0;
            }
        } else if *b == b'>' {
            return Some(i);
        } else if matches!(b, b'"' | b'\'') {
            *quote = *b;
        }
    }
    *from = bytes.len();
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tag_gives_its_name_and_attributes() {
        let tag = Tag(b"x:c r=\"A1\" t = 's' x:s=\"1 &gt; 0\"/");
        assert!(tag.empty() && !tag.closes());
        assert_eq!(tag.local(), b"c");
        assert_eq!(tag.get(b"r"), Some(&b"A1"[..]));
        assert_eq!(tag.get(b"t"), Some(&b"s"[..]));
        assert_eq!(tag.text(b"s").as_deref(), Some("1 > 0"));
        assert_eq!(tag.get(b"q"), None);
        assert_eq!(Tag(b"/x:row").local(), b"row");
        assert_eq!(Tag(b"a b=c").attributes().count(), 0);
    }

    #[test]
    fn text_loses_its_entities_and_gets_them_back() {
        let mut out = String::new();
        assert!(unescape(b"a &lt;b&gt; &amp; &#20013;&#x6587;", &mut out));
        assert_eq!(out, "a <b> & 中文");
        out.clear();
        assert!(unescape(b"1\r\n2\r3&#13;\n", &mut out));
        assert_eq!(out, "1\n2\n3\r\n");
        for bad in [&b"&nbsp;"[..], b"&amp", b"&#xD800;", b"\xFF"] {
            assert!(!unescape(bad, &mut String::new()));
        }
        let mut back = Vec::new();
        escape("\u{1}a <b> & \"\r\u{FFFF}\u{B}", &mut back);
        assert_eq!(back, b"a &lt;b&gt; &amp; &quot;&#13;");
    }
}
