//! Reads the XML of a part while it is unpacked: only what is being looked at is in memory.

use std::io::{Read, Seek};

use crate::error::{Error, Limit};
use crate::xml::{Tag, tag_end};
use crate::zip::{Entry, Stream};

const WINDOW: usize = 64 << 10;

/// What was found; what is in it is asked of the scanner, until the next is asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Token {
    Tag,
    Text,
    /// Text in which nothing stands for something else.
    Raw,
    End,
}

#[derive(Debug)]
pub(crate) struct Scan<R> {
    pub stream: Stream<R>,
    window: Vec<u8>,
    at: usize,
    end: usize,
    found: (usize, usize),
    /// The longest a tag or a text may be.
    most: usize,
}

impl<R: Read + Seek> Scan<R> {
    pub fn new(stream: Stream<R>, most: usize) -> Self {
        Self {
            stream,
            window: vec![0; WINDOW],
            at: 0,
            end: 0,
            found: (0, 0),
            most,
        }
    }

    pub fn open(&mut self, entry: &Entry) -> Result<(), Error> {
        self.stream.open(entry)?;
        (self.at, self.end, self.found) = (0, 0, (0, 0));
        // Only UTF-8 is read, which every program writes; the mark before it is no part of the text.
        self.more()?;
        while self.end < 3 && self.more()? {}
        if self.window.starts_with(b"\xEF\xBB\xBF") {
            self.at = 3;
        }
        Ok(())
    }

    /// Gets more bytes behind those not looked at yet; false at the end of the part.
    #[cold]
    fn more(&mut self) -> Result<bool, Error> {
        if self.at > 0 {
            self.window.copy_within(self.at..self.end, 0);
            self.end -= self.at;
            self.at = 0;
        }
        if self.end == self.window.len() {
            if self.end >= self.most.max(WINDOW) {
                return Err(Error::TooLarge(Limit::Cell));
            }
            self.window.resize(self.end * 2, 0);
        }
        let room = self.window.get_mut(self.end..).unwrap_or_default();
        let got = self.stream.fill(room)?;
        self.end += got;
        Ok(got > 0)
    }

    /// What is in memory behind what was read: at least something, unless the part ends.
    pub fn rest(&self) -> &[u8] {
        self.window.get(self.at..self.end).unwrap_or_default()
    }

    pub fn next(&mut self) -> Result<Token, Error> {
        loop {
            let mut seen = 0;
            // Text up to the next tag.
            loop {
                let rest = self.rest();
                if let Some(i) = memchr::memchr(b'<', rest.get(seen..).unwrap_or_default()) {
                    seen += i;
                    break;
                }
                seen = rest.len();
                if !self.more()? {
                    // What stands behind the last tag is only space.
                    self.at = self.end;
                    return Ok(Token::End);
                }
            }
            if seen > 0 {
                self.found = (self.at, self.at + seen);
                self.at += seen;
                return Ok(Token::Text);
            }
            let (mut from, mut quote) = (1, 0);
            loop {
                match self.rest().get(1) {
                    Some(b'!' | b'?') => break,
                    Some(_) => {}
                    None => {
                        if !self.more()? {
                            return Err(self.stream.damaged());
                        }
                        continue;
                    }
                }
                if let Some(end) = tag_end(self.rest(), &mut from, &mut quote) {
                    self.found = (self.at + 1, self.at + end);
                    self.at += end + 1;
                    return Ok(Token::Tag);
                }
                if !self.more()? {
                    return Err(self.stream.damaged());
                }
            }
            if let Some(token) = self.special()? {
                return Ok(token);
            }
        }
    }

    /// Comments and instructions are passed over; a document type is refused.
    fn special(&mut self) -> Result<Option<Token>, Error> {
        while self.rest().len() < 9 && self.more()? {}
        let (open, close): (usize, &[u8]) = if self.rest().starts_with(b"<!--") {
            (4, b"-->")
        } else if self.rest().starts_with(b"<![CDATA[") {
            (9, b"]]>")
        } else if self.rest().starts_with(b"<?") {
            (2, b"?>")
        } else {
            return Err(self.stream.damaged());
        };
        let mut from = open;
        loop {
            let rest = self.rest();
            if let Some(i) = memchr::memmem::find(rest.get(from..).unwrap_or_default(), close) {
                self.found = (self.at + open, self.at + from + i);
                self.at += from + i + close.len();
                return Ok((open == 9).then_some(Token::Raw));
            }
            from = rest.len().saturating_sub(close.len()).max(open);
            if !self.more()? {
                return Err(self.stream.damaged());
            }
        }
    }

    /// What nearly every cell is, behind its tag: one text between `open` and `close`, with nothing else. False, and nothing is read,
    /// where it is something else or the window ends before it does.
    pub fn between(&mut self, open: &[u8], close: &[u8]) -> bool {
        let Some(inside) = self.rest().strip_prefix(open) else {
            return false;
        };
        let Some(end) = memchr::memchr(b'<', inside) else {
            return false;
        };
        if !inside.get(end..).is_some_and(|b| b.starts_with(close)) {
            return false;
        }
        let from = self.at + open.len();
        self.found = (from, from + end);
        self.at = from + end + close.len();
        true
    }

    /// The next so many bytes, for parts that are not XML. None at the end of the part.
    #[cfg(feature = "formats")]
    pub fn take(&mut self, bytes: usize) -> Result<Option<&[u8]>, Error> {
        while self.rest().len() < bytes {
            if !self.more()? {
                return Ok(None);
            }
        }
        self.found = (self.at, self.at + bytes);
        self.at += bytes;
        Ok(Some(self.bytes()))
    }

    /// Goes on behind so many bytes of `rest`.
    pub fn pass(&mut self, bytes: usize) {
        self.at = (self.at + bytes).min(self.end);
    }

    pub fn bytes(&self) -> &[u8] {
        self.window
            .get(self.found.0..self.found.1)
            .unwrap_or_default()
    }

    pub fn tag(&self) -> Tag<'_> {
        Tag(self.bytes())
    }

    /// Goes on, without looking at anything between, to right in front of the next tag of this name, one that closes too; false where there is none.
    pub fn behind(&mut self, name: &[u8]) -> Result<bool, Error> {
        loop {
            let rest = self.rest();
            for at in memchr::memmem::find_iter(rest, name) {
                let before = rest.get(..at).unwrap_or_default();
                let Some(open) = memchr::memrchr(b'<', before) else {
                    continue;
                };
                // Only a prefix may stand between; else it is part of a text.
                let prefix = before.get(open + 1..).unwrap_or_default();
                let prefix = prefix.strip_prefix(b"/").unwrap_or(prefix);
                let letters = prefix.strip_suffix(b":").unwrap_or(prefix);
                if letters.iter().all(u8::is_ascii_alphanumeric)
                    && (prefix.is_empty() || prefix.len() > letters.len())
                {
                    self.at += open;
                    return Ok(true);
                }
            }
            self.at = self.end.saturating_sub(64).max(self.at);
            if !self.more()? {
                return Ok(false);
            }
        }
    }

    /// Passes over everything in the element whose tag was just read.
    pub fn skip(&mut self) -> Result<(), Error> {
        let mut deep = i32::from(!self.tag().empty());
        while deep > 0 {
            match self.next()? {
                Token::Tag if self.tag().closes() => deep -= 1,
                Token::Tag if !self.tag().empty() => deep += 1,
                Token::Tag | Token::Text | Token::Raw => {}
                Token::End => return Err(self.stream.damaged()),
            }
        }
        Ok(())
    }
}
