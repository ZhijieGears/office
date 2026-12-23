use std::ops::Range;

use crate::xml::{self, Tag, tag_end};

/// A stretch of the bytes a tree is about.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Span {
    pub from: u32,
    pub to: u32,
}

impl Span {
    pub fn new(from: usize, to: usize) -> Self {
        // No part is longer than its limit, far below four gigabytes.
        Self {
            from: from as u32,
            to: to as u32,
        }
    }

    pub fn range(self) -> Range<usize> {
        self.from as usize..self.to as usize
    }

    pub fn is_empty(self) -> bool {
        self.from >= self.to
    }

    pub fn of(self, bytes: &[u8]) -> &[u8] {
        bytes.get(self.range()).unwrap_or_default()
    }
}

/// What comes next in XML that is all in memory.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Piece {
    /// With its brackets.
    Tag(Span),
    Text(Span),
    /// What is inside.
    Raw(Span),
    /// Comments and instructions.
    Other(Span),
    End,
}

/// Goes through XML piece by piece; None where it is broken or declares something.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Walk {
    pub at: usize,
}

impl Walk {
    pub fn next(&mut self, bytes: &[u8]) -> Option<Piece> {
        let from = self.at;
        let rest = bytes.get(from..)?;
        if rest.first() != Some(&b'<') {
            if rest.is_empty() {
                return Some(Piece::End);
            }
            self.at = memchr::memchr(b'<', rest).map_or(bytes.len(), |n| from + n);
            return Some(Piece::Text(Span::new(from, self.at)));
        }
        let mut until = |end: &[u8], skip: usize| {
            let at = memchr::memmem::find(rest.get(skip..)?, end)?;
            self.at = from + skip + at + end.len();
            Some(Span::new(from + skip, from + skip + at))
        };
        if rest.starts_with(b"<![CDATA[") {
            return until(b"]]>", 9).map(Piece::Raw);
        }
        if rest.starts_with(b"<!--") {
            until(b"-->", 4)?;
            return Some(Piece::Other(Span::new(from, self.at)));
        }
        if rest.starts_with(b"<?") {
            until(b"?>", 2)?;
            return Some(Piece::Other(Span::new(from, self.at)));
        }
        if rest.starts_with(b"<!") {
            return None;
        }
        let end = tag_end(rest, &mut 1, &mut 0)?;
        self.at = from + end + 1;
        Some(Piece::Tag(Span::new(from, self.at)))
    }
}

/// The tag in a stretch that has its brackets.
pub(crate) fn tag(bytes: &[u8], span: Span) -> Tag<'_> {
    let inside = span.of(bytes);
    let inside = inside.strip_prefix(b"<").unwrap_or(inside);
    Tag(inside.strip_suffix(b">").unwrap_or(inside))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum What {
    /// Its tag, and the one that closes it: empty where the first does both.
    Element(Span, Span),
    Text(Span),
    /// Bytes to be left as they are.
    Bytes(Span),
    /// A place for data, by its number.
    Slot(u32),
    /// What is repeated or kept, by the number of the mark that opens it.
    Section(u32),
    Gone,
}

#[derive(Clone, Debug)]
pub(crate) struct Node {
    pub up: u32,
    pub what: What,
    pub kids: Vec<u32>,
}

/// XML as a tree over its own bytes. What is changed is put behind them; what is not stays where it is.
#[derive(Clone, Debug)]
pub(crate) struct Tree {
    pub bytes: Vec<u8>,
    pub nodes: Vec<Node>,
}

const DEEPEST: usize = 400;
/// Pieces of one part: a document of a thousand pages has some hundred thousand, and each takes more memory than it may take letters.
const PIECES: usize = 5_000_000;

impl Tree {
    /// None where it is not well formed.
    pub fn parse(bytes: Vec<u8>) -> Option<Self> {
        std::str::from_utf8(&bytes).ok()?;
        let mut nodes = vec![Node {
            up: 0,
            what: What::Bytes(Span::default()),
            kids: Vec::new(),
        }];
        let mut walk = Walk::default();
        let mut open: Vec<u32> = vec![0];
        loop {
            let up = *open.last()?;
            let (what, opens) = match walk.next(&bytes)? {
                Piece::End => break,
                Piece::Text(span) => (What::Text(span), false),
                Piece::Raw(span) => (
                    What::Bytes(Span::new(span.range().start - 9, walk.at)),
                    false,
                ),
                Piece::Other(span) => (What::Bytes(span), false),
                Piece::Tag(span) => {
                    let t = tag(&bytes, span);
                    if t.closes() {
                        let node = nodes.get_mut(up as usize)?;
                        let What::Element(first, last) = &mut node.what else {
                            return None;
                        };
                        if tag(&bytes, *first).name() != t.name() {
                            return None;
                        }
                        *last = span;
                        open.pop();
                        continue;
                    }
                    (What::Element(span, Span::default()), !t.empty())
                }
            };
            let id = nodes.len() as u32;
            if nodes.len() > PIECES {
                return None;
            }
            nodes.push(Node {
                up,
                what,
                kids: Vec::new(),
            });
            nodes.get_mut(up as usize)?.kids.push(id);
            if opens {
                open.push(id);
                if open.len() > DEEPEST {
                    return None;
                }
            }
        }
        (open.len() == 1).then_some(Self { bytes, nodes })
    }

    pub fn what(&self, id: u32) -> What {
        self.nodes.get(id as usize).map_or(What::Gone, |n| n.what)
    }

    pub fn up(&self, id: u32) -> u32 {
        self.nodes.get(id as usize).map_or(0, |n| n.up)
    }

    pub fn kids(&self, id: u32) -> &[u32] {
        self.nodes.get(id as usize).map_or(&[], |n| &n.kids)
    }

    /// The tag of an element; an empty one for anything else.
    pub fn tag(&self, id: u32) -> Tag<'_> {
        match self.what(id) {
            What::Element(open, _) => tag(&self.bytes, open),
            What::Text(_) | What::Bytes(_) | What::Slot(_) | What::Section(_) | What::Gone => {
                Tag(b"")
            }
        }
    }

    pub fn local(&self, id: u32) -> &[u8] {
        self.tag(id).local()
    }

    /// The element all is in.
    pub fn root(&self) -> u32 {
        self.elements(0).next().unwrap_or(0)
    }

    pub fn elements(&self, id: u32) -> impl Iterator<Item = u32> + '_ {
        let is = |k: &u32| matches!(self.what(*k), What::Element(..));
        self.kids(id).iter().copied().filter(is)
    }

    pub fn child(&self, id: u32, local: &[u8]) -> Option<u32> {
        self.elements(id).find(|k| self.local(*k) == local)
    }

    /// All elements below one, in order, and itself.
    pub fn all(&self, id: u32) -> Vec<u32> {
        let mut all = Vec::new();
        let mut waiting = vec![id];
        while let Some(id) = waiting.pop() {
            if matches!(self.what(id), What::Element(..)) || id == 0 {
                all.push(id);
            }
            waiting.extend(self.kids(id).iter().rev());
        }
        all
    }

    /// The text right inside an element; None where it has an entity nobody declared.
    pub fn text(&self, id: u32) -> Option<String> {
        let mut out = String::new();
        for kid in self.kids(id) {
            match self.what(*kid) {
                What::Text(span) => {
                    if !xml::unescape(span.of(&self.bytes), &mut out) {
                        return None;
                    }
                }
                What::Bytes(span) => {
                    let raw = span.of(&self.bytes).strip_prefix(b"<![CDATA[");
                    if let Some(raw) = raw.and_then(|r| r.strip_suffix(b"]]>")) {
                        out.push_str(std::str::from_utf8(raw).ok()?);
                    }
                }
                What::Element(..) | What::Slot(_) | What::Section(_) | What::Gone => {}
            }
        }
        Some(out)
    }

    /// Puts bytes behind the others.
    pub fn add(&mut self, bytes: &[u8]) -> Span {
        let from = self.bytes.len();
        self.bytes.extend_from_slice(bytes);
        Span::new(from, self.bytes.len())
    }

    pub fn node(&mut self, up: u32, what: What, kids: Vec<u32>) -> u32 {
        let id = self.nodes.len() as u32;
        for kid in &kids {
            if let Some(kid) = self.nodes.get_mut(*kid as usize) {
                kid.up = id;
            }
        }
        self.nodes.push(Node { up, what, kids });
        id
    }

    /// Puts bytes behind all that is in an element, or before the first of its elements that is one of these; gives their node.
    pub fn insert(&mut self, id: u32, bytes: &[u8], before: &[&[u8]]) -> u32 {
        if let What::Element(open, close) = self.what(id)
            && close.is_empty()
        {
            // One without anything in it closed itself.
            let tag = open.of(&self.bytes).to_vec();
            let tag = tag.strip_suffix(b"/>").unwrap_or(&tag).to_vec();
            let name = self.tag(id).name().to_vec();
            let open = self.add(&[&tag, &b">"[..]].concat());
            let close = self.add(&[&b"</"[..], &name, b">"].concat());
            if let Some(node) = self.nodes.get_mut(id as usize) {
                node.what = What::Element(open, close);
            }
        }
        let span = self.add(bytes);
        let new = self.node(id, What::Bytes(span), Vec::new());
        let kids = self.kids(id);
        let at = kids.iter().position(|k| before.contains(&self.local(*k)));
        let at = at.unwrap_or(kids.len());
        if let Some(node) = self.nodes.get_mut(id as usize) {
            node.kids.insert(at, new);
        }
        new
    }

    /// Puts others where one was, below the same element.
    pub fn replace(&mut self, id: u32, by: &[u32]) {
        let up = self.up(id);
        for new in by {
            if let Some(node) = self.nodes.get_mut(*new as usize) {
                node.up = up;
            }
        }
        if let Some(node) = self.nodes.get_mut(up as usize)
            && let Some(at) = node.kids.iter().position(|k| *k == id)
        {
            node.kids.splice(at..=at, by.iter().copied());
        }
    }

    pub fn remove(&mut self, id: u32) {
        self.replace(id, &[]);
    }

    pub fn set_kids(&mut self, id: u32, kids: Vec<u32>) {
        for kid in &kids {
            if let Some(kid) = self.nodes.get_mut(*kid as usize) {
                kid.up = id;
            }
        }
        if let Some(node) = self.nodes.get_mut(id as usize) {
            node.kids = kids;
        }
    }

    /// Makes a text all there is in an element.
    pub fn set_text(&mut self, id: u32, text: &str) {
        let mut bytes = Vec::with_capacity(text.len());
        xml::escape(text, &mut bytes);
        let span = self.add(&bytes);
        let kid = self.node(id, What::Bytes(span), Vec::new());
        self.set_kids(id, vec![kid]);
    }

    /// Gives an attribute another value, or adds it.
    pub fn set(&mut self, id: u32, name: &str, value: &str) {
        let What::Element(open, close) = self.what(id) else {
            return;
        };
        let new = {
            let tag = tag(&self.bytes, open);
            let mut out = vec![b'<'];
            out.extend_from_slice(tag.name());
            let mut there = false;
            let mut put = |name: &[u8], write: &dyn Fn(&mut Vec<u8>)| {
                out.push(b' ');
                out.extend_from_slice(name);
                out.extend_from_slice(b"=\"");
                write(&mut out);
                out.push(b'"');
            };
            for (n, old) in tag.attributes() {
                if n == name.as_bytes() {
                    there = true;
                    put(n, &|out| xml::escape(value, out));
                } else {
                    put(n, &|out| quoted(old, out));
                }
            }
            if !there {
                put(name.as_bytes(), &|out| xml::escape(value, out));
            }
            out.extend_from_slice(if tag.empty() { b"/>" } else { b">" });
            out
        };
        let open = self.add(&new);
        if let Some(node) = self.nodes.get_mut(id as usize) {
            node.what = What::Element(open, close);
        }
    }

    /// Everything from the beginning of an element to its end. Only for one below which nothing was changed.
    pub fn span(&self, id: u32) -> Span {
        match self.what(id) {
            What::Element(open, close) if close.is_empty() => open,
            What::Element(open, close) => Span {
                from: open.from,
                to: close.to,
            },
            What::Text(span) | What::Bytes(span) => span,
            What::Slot(_) | What::Section(_) | What::Gone => Span::default(),
        }
    }

    pub fn write(&self, id: u32, out: &mut Vec<u8>) {
        match self.what(id) {
            What::Element(open, close) => {
                out.extend_from_slice(open.of(&self.bytes));
                for kid in self.kids(id) {
                    self.write(*kid, out);
                }
                out.extend_from_slice(close.of(&self.bytes));
            }
            What::Text(span) => out.extend_from_slice(span.of(&self.bytes)),
            What::Bytes(span) => {
                out.extend_from_slice(span.of(&self.bytes));
                for kid in self.kids(id) {
                    self.write(*kid, out);
                }
            }
            What::Slot(_) | What::Section(_) | What::Gone => {}
        }
    }

    pub fn written(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(self.bytes.len());
        self.write(0, &mut out);
        out
    }
}

/// The value of an attribute as it stood there, between double quotes now.
pub(crate) fn quoted(value: &[u8], out: &mut Vec<u8>) {
    for b in value {
        if *b == b'"' {
            out.extend_from_slice(b"&quot;");
        } else {
            out.push(*b);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tree_is_written_as_it_was_read() {
        let text = "<?xml version='1.0'?><!-- a --><w:a x='1\"' y=\"2\"><b/>t &amp; u<![CDATA[<v>]]></w:a>\n";
        let mut tree = Tree::parse(text.into()).unwrap();
        assert_eq!(tree.written(), text.as_bytes());
        let root = tree.root();
        assert_eq!(tree.local(root), b"a");
        assert_eq!(tree.text(root).unwrap(), "t & u<v>");
        tree.set(root, "y", "<3>");
        tree.set(root, "z", "4");
        tree.set_text(root, "a&b");
        let after = "<w:a x=\"1&quot;\" y=\"&lt;3&gt;\" z=\"4\">a&amp;b</w:a>\n";
        assert!(String::from_utf8(tree.written()).unwrap().ends_with(after));
    }

    #[test]
    fn what_is_broken_is_no_tree() {
        for bad in [
            "<a>",
            "<a></b>",
            "</a>",
            "<a",
            "<!DOCTYPE a><a/>",
            "<a><!-- </a>",
            "<a><![CDATA[</a>",
        ] {
            assert!(Tree::parse(bad.into()).is_none(), "{bad}");
        }
        let deep = "<a>".repeat(500) + &"</a>".repeat(500);
        assert!(Tree::parse(deep.into()).is_none());
        assert!(Tree::parse(b"<a>\xFF</a>".to_vec()).is_none());
    }
}
