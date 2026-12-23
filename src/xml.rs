//! The little of XML that Office files need: tags with their attributes, text with its five entities and numbered characters. A
//! document type is refused, so nothing can be declared, let alone fetched.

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

    /// The value of an attribute as it stands there, by its name without a prefix.
    pub fn get(self, name: &[u8]) -> Option<&'a [u8]> {
        self.attributes()
            .find(|(n, _)| local(n) == name)
            .map(|(_, v)| v)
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

/// Text as XML writes it, between tags and in attributes alike.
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
        escape("a <b> & \"\r", &mut back);
        assert_eq!(back, b"a &lt;b&gt; &amp; &quot;&#13;");
    }
}
