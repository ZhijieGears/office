//! XML gone through element by element, each inside the other, without keeping any of it.

use crate::error::{Error, Limit};
use crate::tree::{Piece, Walk, tag};
use crate::xml::{self, Guide, Tag, Whose};

/// Elements inside one another before a file is refused.
const DEEPEST: u32 = 200;

pub(super) struct Walker<'b> {
    bytes: &'b [u8],
    walk: Walk,
    part: &'b str,
    /// The element whose tag was just read has something in it that nobody took yet.
    waits: bool,
    deep: u32,
    guide: Guide,
}

impl<'b> Walker<'b> {
    /// Goes to the element all is in.
    pub fn new(bytes: &'b [u8], part: &'b str) -> Result<Self, Error> {
        Self::root(bytes, part, &mut |_| {})
    }

    /// The same, and shows its tag.
    pub fn root(
        bytes: &'b [u8],
        part: &'b str,
        first: &mut dyn FnMut(Tag<'b>),
    ) -> Result<Self, Error> {
        let mut walker = Self {
            bytes,
            walk: Walk::default(),
            part,
            waits: false,
            deep: 0,
            guide: Guide::new(Whose::Office),
        };
        if bytes.starts_with(b"\xEF\xBB\xBF") {
            walker.walk.at = 3;
        }
        loop {
            match walker.piece()? {
                Piece::Tag(span) => {
                    let tag = tag(bytes, span);
                    walker.waits = !tag.empty();
                    first(tag);
                    return Ok(walker);
                }
                Piece::End => return Err(walker.damaged()),
                Piece::Text(_) | Piece::Raw(_) | Piece::Other(_) => {}
            }
        }
    }

    pub fn damaged(&self) -> Error {
        Error::damaged(self.part)
    }

    /// The next of what is to be read.
    fn piece(&mut self) -> Result<Piece, Error> {
        self.walk
            .own(self.bytes, &mut self.guide)
            .ok_or_else(|| self.damaged())
    }

    /// Calls `f` for each element right inside the one whose tag was read. What it does not go into is passed over.
    pub fn each(
        &mut self,
        f: &mut dyn FnMut(&mut Self, Tag<'b>) -> Result<(), Error>,
    ) -> Result<(), Error> {
        if !std::mem::take(&mut self.waits) {
            return Ok(());
        }
        self.deep += 1;
        if self.deep > DEEPEST {
            return Err(Error::TooLarge(Limit::Depth));
        }
        loop {
            match self.piece()? {
                Piece::Tag(span) => {
                    let tag = tag(self.bytes, span);
                    if tag.closes() {
                        break;
                    }
                    self.waits = !tag.empty();
                    f(self, tag)?;
                    if self.waits {
                        self.pass()?;
                    }
                }
                Piece::End => return Err(self.damaged()),
                Piece::Text(_) | Piece::Raw(_) | Piece::Other(_) => {}
            }
        }
        self.deep -= 1;
        Ok(())
    }

    fn pass(&mut self) -> Result<(), Error> {
        self.waits = false;
        let mut deep = 1;
        while deep > 0 {
            match self.piece()? {
                Piece::Tag(span) => {
                    let tag = tag(self.bytes, span);
                    if tag.closes() {
                        deep -= 1;
                    } else if !tag.empty() {
                        deep += 1;
                    }
                }
                Piece::End => return Err(self.damaged()),
                Piece::Text(_) | Piece::Raw(_) | Piece::Other(_) => {}
            }
        }
        Ok(())
    }

    /// The text of the element whose tag was read, that of the elements in it as well.
    pub fn text(&mut self, out: &mut String) -> Result<(), Error> {
        if !std::mem::take(&mut self.waits) {
            return Ok(());
        }
        let mut deep = 1;
        while deep > 0 {
            match self.piece()? {
                Piece::Tag(span) => {
                    let tag = tag(self.bytes, span);
                    if tag.closes() {
                        deep -= 1;
                    } else if !tag.empty() {
                        deep += 1;
                    }
                }
                Piece::Text(span) => {
                    if !xml::unescape(span.of(self.bytes), out) {
                        return Err(self.damaged());
                    }
                }
                Piece::Raw(span) => {
                    let text = std::str::from_utf8(span.of(self.bytes));
                    out.push_str(text.map_err(|_| self.damaged())?);
                }
                Piece::End => return Err(self.damaged()),
                Piece::Other(_) => {}
            }
        }
        Ok(())
    }
}

/// The value an element has in its attribute `val`.
pub(super) fn value(tag: Tag<'_>) -> String {
    tag.text(b"val").unwrap_or_default()
}

/// Whether an element that is there says yes, as `<w:b/>` does and `<w:b w:val="0"/>` does not.
pub(super) fn on(tag: Tag<'_>) -> bool {
    !matches!(tag.get(b"val"), Some(b"0" | b"false" | b"off" | b"none"))
}
