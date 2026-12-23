use std::collections::BTreeMap;
use std::ops::Range;

use crate::xml::{self, Guide, Say, Tag, Whose, tag_end};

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

impl Walk {
    /// The next of what the guide has to be read. What is passed over is one piece, as comments are.
    pub fn own(&mut self, bytes: &[u8], guide: &mut Guide) -> Option<Piece> {
        loop {
            let piece = self.next(bytes)?;
            let Piece::Tag(span) = piece else {
                return Some(piece);
            };
            let first = tag(bytes, span);
            match guide.tag(first) {
                Say::Read => return Some(piece),
                Say::Through => {}
                Say::Over => {
                    self.over(bytes, first)?;
                    return Some(Piece::Other(Span::new(span.range().start, self.at)));
                }
            }
        }
    }

    /// Goes over what is in a cell whose tag was just read, if that is one value or text and nothing else, as in nearly every cell.
    #[cfg(feature = "edit")]
    pub fn value(&mut self, bytes: &[u8], guide: &mut Guide) {
        if !guide.bare() {
            return;
        }
        let rest = bytes.get(self.at..).unwrap_or_default();
        let forms: [(&[u8], &[u8]); 2] = [(b"<v>", b"</v></c>"), (b"<is><t>", b"</t></is></c>")];
        for (open, shut) in forms {
            if let Some(inside) = rest.strip_prefix(open)
                && let Some(end) = memchr::memchr(b'<', inside)
                && inside.get(end..).is_some_and(|b| b.starts_with(shut))
            {
                self.at += open.len() + end + shut.len();
                guide.count(false);
                return;
            }
        }
    }

    /// Goes to the end of an element whose first tag was read.
    pub fn over(&mut self, bytes: &[u8], first: Tag<'_>) -> Option<()> {
        let mut deep = u32::from(!first.empty());
        while deep > 0 {
            match self.next(bytes)? {
                Piece::Tag(span) => {
                    let tag = tag(bytes, span);
                    deep += u32::from(!tag.closes() && !tag.empty());
                    deep -= u32::from(tag.closes());
                }
                Piece::End => return None,
                Piece::Text(_) | Piece::Raw(_) | Piece::Other(_) => {}
            }
        }
        Some(())
    }
}

/// What an element says of prefixes: the attribute, and what it stands for.
#[cfg(any(feature = "edit", feature = "template"))]
type Prefixes = BTreeMap<Vec<u8>, Vec<u8>>;

/// A sheet whose rows and cells stand there in one way only, the one that is read, where it offered several (ISO/IEC 29500-3): two ways of
/// one cell cannot both be changed.
#[cfg(any(feature = "edit", feature = "template"))]
pub(crate) fn one_way(bytes: Vec<u8>) -> Option<Vec<u8>> {
    if memchr::memmem::find(&bytes, b"AlternateContent").is_none() {
        return Some(bytes);
    }
    let mut guide = Guide::new(Whose::Same);
    let mut walk = Walk::default();
    let mut out = Vec::new();
    let mut copied = 0;
    let mut rows = false;
    // What was taken away around the place we are at: how deep it was, and what it said of prefixes.
    let mut around: Vec<(u32, Prefixes)> = Vec::new();
    loop {
        let from = walk.at;
        let Piece::Tag(span) = walk.next(&bytes)? else {
            if from == bytes.len() {
                break;
            }
            continue;
        };
        let tag = tag(&bytes, span);
        let deep = guide.deep();
        let say = guide.tag(tag);
        if say == Say::Over {
            walk.over(&bytes, tag)?;
        }
        if tag.local() == b"sheetData" && say == Say::Read {
            rows = !tag.closes() && !tag.empty();
        }
        if !rows {
            continue;
        }
        // The ways themselves are always read through or passed over.
        let way = say == Say::Through || (say == Say::Over && guide.offers(deep));
        if way {
            out.extend_from_slice(bytes.get(copied..from)?);
            copied = walk.at;
        }
        if tag.closes() {
            around.pop_if(|(at, _)| *at + 1 == deep);
        } else if way && say == Say::Through && !tag.empty() {
            let mut said = around
                .last()
                .map(|(_, said)| said.clone())
                .unwrap_or_default();
            let names = tag
                .attributes()
                .filter(|(name, _)| name.starts_with(b"xmlns"));
            said.extend(names.map(|(name, value)| (name.to_vec(), value.to_vec())));
            around.push((deep, said));
        } else if !way && let Some((_, said)) = around.last().filter(|(at, _)| *at + 1 == deep) {
            // What it stands in no longer says what its prefixes are.
            let name = from + 1 + tag.name().len();
            out.extend_from_slice(bytes.get(copied..name)?);
            for (name, value) in said {
                if tag.attributes().all(|(n, _)| n != name) {
                    out.push(b' ');
                    out.extend_from_slice(name);
                    out.extend_from_slice(b"=\"");
                    quoted(value, &mut out);
                    out.push(b'"');
                }
            }
            copied = name;
        }
    }
    out.extend_from_slice(bytes.get(copied..)?);
    Some(out)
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
    /// There is none of this number.
    Gone,
}

/// What it is, and its place among the others by their numbers; 0, the number of what all is in, stands for none.
#[derive(Clone, Debug)]
struct Node {
    what: What,
    up: u32,
    before: u32,
    next: u32,
    first: u32,
    last: u32,
}

impl Node {
    fn new(up: u32, what: What) -> Self {
        Self {
            what,
            up,
            before: 0,
            next: 0,
            first: 0,
            last: 0,
        }
    }
}

/// XML as a tree over its own bytes. What is changed is put behind them; what is not stays where it is. To put something in, to take it out
/// or to put others around it costs the same however much stands beside it.
#[derive(Clone, Debug)]
pub(crate) struct Tree {
    pub bytes: Vec<u8>,
    nodes: Vec<Node>,
}

const DEEPEST: usize = 400;
/// Pieces of one part: a document of a thousand pages has some hundred thousand, and each takes more memory than it may take letters.
const PIECES: usize = 5_000_000;

impl Tree {
    /// None where it is not well formed.
    pub fn parse(bytes: Vec<u8>) -> Option<Self> {
        Self::of(bytes, Guide::default())
    }

    /// The same, with nothing in it but what is in the language of the first element: all else is kept as bytes.
    pub fn own(bytes: Vec<u8>) -> Option<Self> {
        let mut guide = Guide::new(Whose::Same);
        guide.apart = true;
        Self::of(bytes, guide)
    }

    /// What stands within an element of a part, which the guide has come to.
    #[cfg(feature = "template")]
    pub fn part(bytes: Vec<u8>, guide: &Guide) -> Option<Self> {
        Self::of(bytes, guide.clone())
    }

    fn of(bytes: Vec<u8>, mut guide: Guide) -> Option<Self> {
        let bytes = xml::narrow(bytes);
        std::str::from_utf8(&bytes).ok()?;
        let mut tree = Self {
            bytes: Vec::new(),
            nodes: vec![Node::new(0, What::Bytes(Span::default()))],
        };
        let mut walk = Walk::default();
        let mut open: Vec<u32> = vec![0];
        loop {
            let up = *open.last()?;
            let (what, opens) = match walk.own(&bytes, &mut guide)? {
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
                        let node = tree.nodes.get_mut(up as usize)?;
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
            if tree.nodes.len() > PIECES {
                return None;
            }
            let id = tree.node(up, what);
            tree.append(up, id);
            if opens {
                open.push(id);
                if open.len() > DEEPEST {
                    return None;
                }
            }
        }
        tree.bytes = bytes;
        (open.len() == 1).then_some(tree)
    }

    fn get(&self, id: u32) -> Option<&Node> {
        self.nodes.get(id as usize)
    }

    pub fn what(&self, id: u32) -> What {
        self.get(id).map_or(What::Gone, |n| n.what)
    }

    pub fn up(&self, id: u32) -> u32 {
        self.get(id).map_or(0, |n| n.up)
    }

    /// The one behind it in the same element; 0 where there is none.
    pub fn next(&self, id: u32) -> u32 {
        self.get(id).map_or(0, |n| n.next)
    }

    fn along(&self, from: u32, step: fn(&Node) -> u32) -> impl Iterator<Item = u32> + '_ {
        let some = |id: u32| (id != 0).then_some(id);
        std::iter::successors(some(from), move |id| self.get(*id).map(step).and_then(some))
    }

    /// What is right inside an element.
    pub fn kids(&self, id: u32) -> impl Iterator<Item = u32> + '_ {
        self.along(self.get(id).map_or(0, |n| n.first), |n| n.next)
    }

    /// The same from its end.
    #[cfg(feature = "template")]
    pub fn kids_back(&self, id: u32) -> impl Iterator<Item = u32> + '_ {
        self.along(self.get(id).map_or(0, |n| n.last), |n| n.before)
    }

    /// What stands beside a node on one side, the nearest first.
    #[cfg(feature = "template")]
    pub fn beside(&self, id: u32, before: bool) -> impl Iterator<Item = u32> + '_ {
        let step: fn(&Node) -> u32 = if before { |n| n.before } else { |n| n.next };
        self.along(self.get(id).map_or(0, step), step)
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
        self.kids(id).filter(is)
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
            let from = waiting.len();
            waiting.extend(self.kids(id));
            if let Some(kids) = waiting.get_mut(from..) {
                kids.reverse();
            }
        }
        all
    }

    /// The text right inside an element; None where it has an entity nobody declared.
    pub fn text(&self, id: u32) -> Option<String> {
        let mut out = String::new();
        for kid in self.kids(id) {
            match self.what(kid) {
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

    /// A new one that says what it is in and that nothing leads to yet.
    pub fn node(&mut self, up: u32, what: What) -> u32 {
        self.nodes.push(Node::new(up, what));
        self.nodes.len() as u32 - 1
    }

    fn change(&mut self, id: u32, how: impl FnOnce(&mut Node)) {
        if let Some(node) = self.nodes.get_mut(id as usize) {
            how(node);
        }
    }

    /// Puts one between two neighbours; 0 where there is none on that side.
    fn between(&mut self, up: u32, before: u32, id: u32, next: u32) {
        self.change(id, |n| (n.up, n.before, n.next) = (up, before, next));
        if before == 0 {
            self.change(up, |n| n.first = id);
        } else {
            self.change(before, |n| n.next = id);
        }
        if next == 0 {
            self.change(up, |n| n.last = id);
        } else {
            self.change(next, |n| n.before = id);
        }
    }

    /// Puts one, which stands nowhere yet, behind all that is in an element.
    pub fn append(&mut self, up: u32, id: u32) {
        let last = self.get(up).map_or(0, |n| n.last);
        self.between(up, last, id, 0);
    }

    /// Puts one, which stands nowhere yet, in front of another; for 0 behind all that is in `up`.
    pub fn put(&mut self, up: u32, id: u32, next: u32) {
        if next == 0 {
            self.append(up, id);
        } else {
            let before = self.get(next).map_or(0, |n| n.before);
            self.between(up, before, id, next);
        }
    }

    /// Puts bytes into an element in front of one that is in it, for 0 behind all; gives their node.
    pub fn insert(&mut self, id: u32, bytes: &[u8], next: u32) -> u32 {
        if let What::Element(open, close) = self.what(id)
            && close.is_empty()
        {
            // One without anything in it closed itself.
            let tag = open.of(&self.bytes).to_vec();
            let tag = tag.strip_suffix(b"/>").unwrap_or(&tag).to_vec();
            let name = self.tag(id).name().to_vec();
            let open = self.add(&[&tag, &b">"[..]].concat());
            let close = self.add(&[&b"</"[..], &name, b">"].concat());
            self.change(id, |n| n.what = What::Element(open, close));
        }
        let span = self.add(bytes);
        let new = self.node(id, What::Bytes(span));
        self.put(id, new, next);
        new
    }

    /// Puts others, which stand nowhere else any more, where one was.
    pub fn replace(&mut self, id: u32, by: &[u32]) {
        let up = self.up(id);
        for new in by {
            self.put(up, *new, id);
        }
        self.remove(id);
    }

    /// Takes one out, with all that is in it; nothing where it is out already.
    pub fn remove(&mut self, id: u32) {
        let Some(&Node {
            up, before, next, ..
        }) = self.get(id)
        else {
            return;
        };
        if before == 0 && self.get(up).is_none_or(|n| n.first != id) {
            return;
        }
        self.change(id, |n| (n.before, n.next) = (0, 0));
        if before == 0 {
            self.change(up, |n| n.first = next);
        } else {
            self.change(before, |n| n.next = next);
        }
        if next == 0 {
            self.change(up, |n| n.last = before);
        } else {
            self.change(next, |n| n.before = before);
        }
    }

    /// Makes these, which stand nowhere else any more, all there is in an element.
    pub fn set_kids(&mut self, id: u32, kids: &[u32]) {
        self.change(id, |n| (n.first, n.last) = (0, 0));
        for kid in kids {
            self.append(id, *kid);
        }
    }

    /// Puts something around neighbours, from the first to the last, and gives it; None where the last does not stand behind the first.
    #[cfg(feature = "template")]
    pub fn around(&mut self, from: u32, to: u32, what: What) -> Option<u32> {
        let inside: Vec<u32> = {
            let mut found = false;
            let all = self.along(from, |n| n.next);
            let inside = all.take_while(|id| !std::mem::replace(&mut found, *id == to));
            inside.collect()
        };
        if inside.last() != Some(&to) {
            return None;
        }
        let up = self.up(from);
        let before = self.get(from).map_or(0, |n| n.before);
        let next = self.next(to);
        let id = self.node(up, what);
        self.between(up, before, id, next);
        self.set_kids(id, &inside);
        Some(id)
    }

    /// Another of the same, to be changed on its own; it stands nowhere yet.
    pub fn copy(&mut self, id: u32) -> u32 {
        let new = self.node(self.up(id), self.what(id));
        let mut waiting = vec![(id, new)];
        while let Some((from, to)) = waiting.pop() {
            let mut kid = self.get(from).map_or(0, |n| n.first);
            while kid != 0 {
                let copy = self.node(to, self.what(kid));
                self.append(to, copy);
                waiting.push((kid, copy));
                kid = self.next(kid);
            }
        }
        new
    }

    /// Makes a text all there is in an element.
    pub fn set_text(&mut self, id: u32, text: &str) {
        let mut bytes = Vec::with_capacity(text.len());
        xml::escape(text, &mut bytes);
        let span = self.add(&bytes);
        let kid = self.node(id, What::Bytes(span));
        self.set_kids(id, &[kid]);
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
        self.change(id, |n| n.what = What::Element(open, close));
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
        let mut at = id;
        loop {
            let what = self.what(at);
            if let What::Element(span, _) | What::Text(span) | What::Bytes(span) = what {
                out.extend_from_slice(span.of(&self.bytes));
            }
            let first = self.get(at).map_or(0, |n| n.first);
            if first != 0 {
                at = first;
                continue;
            }
            // Out of all that end here, to what stands behind them.
            loop {
                if let What::Element(_, close) = self.what(at) {
                    out.extend_from_slice(close.of(&self.bytes));
                }
                if at == id {
                    return;
                }
                let next = self.next(at);
                if next != 0 {
                    at = next;
                    break;
                }
                at = self.up(at);
            }
        }
    }

    /// What is in an element, without its own two tags.
    pub fn write_inside(&self, id: u32, out: &mut Vec<u8>) {
        for kid in self.kids(id) {
            self.write(kid, out);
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
