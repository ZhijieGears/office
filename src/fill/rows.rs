//! Where rows go when some of them are repeated or left out.

use super::Render;
use super::data::Scope;
use crate::error::{Error, Limit};
use crate::formula::{Area, Sums};
use crate::write::ROWS;
use std::borrow::Cow;

/// Rows of a sheet that are repeated or kept together. The outermost has no mark and is the whole sheet.
#[derive(Clone, Debug, Default)]
pub(crate) struct Block {
    pub id: u32,
    /// None for rows that only hold marks: they always go away.
    pub mark: Option<u32>,
    /// Whether it goes through a list, and is not only there or not.
    pub each: bool,
    pub first: u32,
    pub last: u32,
    /// In their order; none has a row of another.
    pub kids: Vec<Self>,
    /// Without anything to repeat one empty row stays: a table of Excel cannot do without.
    pub keep: bool,
}

/// Where the rows of a block went, once for each time it is repeated.
#[derive(Clone, Debug)]
pub(crate) struct Laid {
    pub start: u32,
    pub kids: Vec<Repeat>,
}

#[derive(Clone, Debug)]
pub(crate) struct Repeat {
    pub start: u32,
    pub count: u32,
    pub total: u32,
    /// How high each is, if all are the same; otherwise they are listed.
    height: u32,
    each: Vec<Laid>,
    /// It is only there because there is nothing.
    pub blank: bool,
}

/// Which of its copies is meant for a row that is repeated outside of them, and what becomes of one that is gone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Pick {
    One,
    First,
    Last,
}

/// The copies a row is in: which block, and which of its repetitions.
pub(crate) type Path = [(u32, u32)];

impl Block {
    pub fn sheet() -> Self {
        Self {
            first: 1,
            last: ROWS,
            ..Self::default()
        }
    }

    pub fn moves(&self) -> bool {
        !self.kids.is_empty()
    }

    /// Whether all its repetitions are alike: nothing in it depends on data.
    fn alike(&self) -> bool {
        self.kids.iter().all(|k| k.mark.is_none())
    }

    /// The last block in it that does not begin behind a row.
    fn near(&self, row: u32) -> Option<usize> {
        self.kids.partition_point(|k| k.first <= row).checked_sub(1)
    }

    /// The block in it that has all of these rows.
    fn around(&self, rows: (u32, u32)) -> Option<usize> {
        let near = self.near(rows.0)?;
        self.kids
            .get(near)
            .is_some_and(|k| rows.1 <= k.last)
            .then_some(near)
    }

    /// The blocks these rows are in, the outermost first.
    pub fn chain(&self, rows: (u32, u32)) -> Vec<&Self> {
        let mut all = Vec::new();
        let mut block = self;
        while let Some(kid) = block.around(rows).and_then(|n| block.kids.get(n)) {
            all.push(kid);
            block = kid;
        }
        all
    }

    /// Adds one that ends after all that are here. False where it cuts through one of them.
    pub fn add(&mut self, mut new: Self) -> bool {
        let from = self.kids.partition_point(|k| k.last < new.first);
        let inside = |k: &Self| k.first >= new.first && k.last <= new.last && k.mark > new.mark;
        if !self.kids.iter().skip(from).all(inside) {
            return false;
        }
        new.kids = self.kids.split_off(from);
        self.kids.push(new);
        true
    }

    /// Lets a row go that holds only marks, in the innermost block it is in.
    pub fn drop_row(&mut self, row: u32) {
        let place = self.kids.partition_point(|k| k.last < row);
        match self.kids.get_mut(place) {
            Some(kid) if kid.first <= row => {
                if kid.mark.is_some() && kid.first < kid.last {
                    kid.drop_row(row);
                }
            }
            _ => {
                let gone = Self {
                    first: row,
                    last: row,
                    ..Self::default()
                };
                self.kids.insert(place, gone);
            }
        }
    }

    /// Its first row that is not dropped.
    pub fn begins(&self) -> u32 {
        let mut row = self.first;
        for kid in &self.kids {
            if kid.mark.is_some() || kid.first > row {
                break;
            }
            row = kid.last + 1;
        }
        row
    }

    /// Its last row that is not dropped.
    pub fn ends(&self) -> u32 {
        let mut row = self.last;
        for kid in self.kids.iter().rev() {
            if kid.mark.is_some() || kid.last < row {
                break;
            }
            row = kid.first - 1;
        }
        row
    }

    /// Gives each its number.
    pub fn number(&mut self, next: &mut u32) {
        self.id = *next;
        *next += 1;
        for kid in &mut self.kids {
            kid.number(next);
        }
    }

    pub fn each(&mut self, what: &mut dyn FnMut(&mut Self)) {
        self.each_in((0, u32::MAX), what);
    }

    /// Goes through the blocks that have some of these rows, outer ones first.
    pub fn each_in(&mut self, rows: (u32, u32), what: &mut dyn FnMut(&mut Self)) {
        let from = self.kids.partition_point(|k| k.last < rows.0);
        for kid in self.kids.iter_mut().skip(from) {
            if kid.first > rows.1 {
                break;
            }
            what(kid);
            kid.each_in(rows, what);
        }
    }

    /// Where its rows are if it begins at `start` and nothing in it depends on data; and how many they are.
    fn still(&self, start: u32) -> (Laid, u32) {
        let mut at = start;
        let mut from = self.first;
        let mut kids = Vec::with_capacity(self.kids.len());
        for kid in &self.kids {
            at += kid.first - from;
            kids.push(Repeat::none(at));
            from = kid.last + 1;
        }
        (Laid { start, kids }, at + (self.last + 1 - from) - start)
    }
}

impl Repeat {
    fn none(start: u32) -> Self {
        Self {
            start,
            count: 0,
            total: 0,
            height: 0,
            each: Vec::new(),
            blank: false,
        }
    }

    /// One of its repetitions.
    pub fn copy(&self, block: &Block, n: u32) -> Cow<'_, Laid> {
        self.each.get(n as usize).map_or_else(
            || Cow::Owned(block.still(self.start + n * self.height).0),
            Cow::Borrowed,
        )
    }
}

impl<'d> Render<'d> {
    /// Finds out where all rows of a block go, and how many they are.
    pub(super) fn lay(
        &mut self,
        block: &Block,
        start: u32,
        scope: &Scope<'_, 'd>,
    ) -> Result<(Laid, u32), Error> {
        let full = || Error::TooLarge(Limit::Rows);
        let mut at = start;
        let mut from = block.first;
        let mut kids = Vec::with_capacity(block.kids.len());
        for kid in &block.kids {
            at += kid.first - from;
            let mut repeat = Repeat::none(at);
            if let Some(mark) = kid.mark {
                let (times, list) = self.times(mark, scope)?;
                repeat.blank = times == 0 && kid.keep;
                let count = if repeat.blank { 1 } else { times };
                if count > ROWS as usize {
                    return Err(full());
                }
                repeat.count = count as u32;
                for _ in 0..count {
                    self.repeat()?;
                }
                if kid.alike() {
                    repeat.height = kid.still(0).1;
                    repeat.total = repeat.count.checked_mul(repeat.height).ok_or_else(full)?;
                } else {
                    for n in 0..count {
                        let inner = list.filter(|_| !repeat.blank).map(|l| scope.row(l, n));
                        let start = at + repeat.total;
                        let (laid, rows) = self.lay(kid, start, inner.as_ref().unwrap_or(scope))?;
                        repeat.each.push(laid);
                        repeat.total += rows;
                        if at + repeat.total > ROWS + 1 {
                            return Err(full());
                        }
                    }
                }
            }
            at = at
                .checked_add(repeat.total)
                .filter(|r| *r <= ROWS + 1)
                .ok_or_else(full)?;
            from = kid.last + 1;
            kids.push(repeat);
        }
        let rows = at + (block.last + 1 - from) - start;
        Ok((Laid { start, kids }, rows))
    }
}

/// Where a row of the template is now. None if it is gone; for the beginning of a range then the row that took its place, for the end the
/// one before.
pub(crate) fn find(laid: &Laid, block: &Block, row: u32, pick: Pick, path: &Path) -> Option<u32> {
    let near = block.near(row);
    let Some((kid, repeat)) = near.and_then(|n| block.kids.get(n).zip(laid.kids.get(n))) else {
        return Some(laid.start + row - block.first);
    };
    if row > kid.last {
        return Some(repeat.start + repeat.total + row - kid.last - 1);
    }
    let (n, rest) = match path.split_first() {
        Some(((id, n), rest)) if *id == kid.id => (*n, rest),
        _ if repeat.count == 0 => {
            return match pick {
                Pick::One => None,
                Pick::First => Some(repeat.start),
                Pick::Last => Some(repeat.start - 1),
            };
        }
        _ if pick == Pick::Last => (repeat.count - 1, path),
        _ => (0, path),
    };
    find(&repeat.copy(kid, n), kid, row, pick, rest)
}

/// Where rows are now, from the first that is left to the last; None if all are gone.
fn range(laid: &Laid, block: &Block, rows: (u32, u32), path: &Path) -> Option<(u32, u32)> {
    let first = find(laid, block, rows.0, Pick::First, path)?;
    let last = find(laid, block, rows.1, Pick::Last, path)?;
    (first <= last).then_some((first, last))
}

/// Where a place is now; None if all of its rows are gone.
pub(crate) fn area(laid: &Laid, block: &Block, area: &Area, path: &Path) -> Option<Area> {
    if !area.range && area.sums == Sums::No {
        let row = find(laid, block, area.rows.0, Pick::One, path)?;
        return Some(area.at((row, row)));
    }
    range(laid, block, area.rows, path).map(|rows| area.at(rows))
}

/// All repetitions of each block of a sheet, in their order, by the numbers of the blocks.
pub(crate) type Flat<'l> = Vec<Vec<&'l Repeat>>;

pub(crate) fn flat<'l>(laid: &'l Laid, block: &Block, out: &mut Flat<'l>) {
    for (kid, repeat) in block.kids.iter().zip(&laid.kids) {
        let id = kid.id as usize;
        if out.len() <= id {
            out.resize_with(id + 1, Vec::new);
        }
        if repeat.count > 0
            && let Some(all) = out.get_mut(id)
        {
            all.push(repeat);
        }
        for copy in &repeat.each {
            flat(copy, kid, out);
        }
    }
}

/// Finds all copies of rows, seen from the copies `path` is in, one after the other until `out` says that it is enough; those of a list
/// that lie one below the other as one, if `joined`.
pub(crate) fn copies(
    (laid, block, flat): (&Laid, &Block, &Flat<'_>),
    rows: (u32, u32),
    path: &Path,
    joined: bool,
    out: &mut dyn FnMut((u32, u32)) -> bool,
) {
    // Into the copies that are given.
    let (mut laid, mut block, mut path) = (Cow::Borrowed(laid), block, path);
    let mut outside = true;
    while let Some(n) = block.around(rows) {
        let (Some(kid), Some(repeat)) = (block.kids.get(n), laid.kids.get(n)) else {
            return;
        };
        match path.split_first() {
            Some(((id, n), rest)) if *id == kid.id => {
                let copy = repeat.copy(kid, *n).into_owned();
                (laid, block, path) = (Cow::Owned(copy), kid, rest);
                outside = false;
            }
            _ if outside => {
                // From outside of all of them, every copy of the innermost is meant.
                let Some(inner) = block.chain(rows).pop() else {
                    return;
                };
                for repeat in flat.get(inner.id as usize).into_iter().flatten() {
                    if !repeat.each_copy(inner, rows, joined, out) {
                        return;
                    }
                }
                return;
            }
            _ => {
                repeat.below(kid, rows, joined, out);
                return;
            }
        }
    }
    if let Some(found) = range(&laid, block, rows, &[]) {
        out(found);
    }
}

impl Repeat {
    /// The copies of rows in all repetitions of this one; false if it was enough.
    fn below(
        &self,
        block: &Block,
        rows: (u32, u32),
        joined: bool,
        out: &mut dyn FnMut((u32, u32)) -> bool,
    ) -> bool {
        let Some(n) = block.around(rows) else {
            return self.each_copy(block, rows, joined, out);
        };
        let kid = block.kids.get(n);
        self.each.iter().all(|laid| {
            kid.zip(laid.kids.get(n))
                .is_none_or(|(kid, repeat)| repeat.below(kid, rows, joined, out))
        })
    }

    /// The copies of rows that no block in this one has as a whole; false if it was enough.
    fn each_copy(
        &self,
        block: &Block,
        rows: (u32, u32),
        joined: bool,
        out: &mut dyn FnMut((u32, u32)) -> bool,
    ) -> bool {
        if !self.each.is_empty() {
            return self
                .each
                .iter()
                .filter_map(|laid| range(laid, block, rows, &[]))
                .all(out);
        }
        let Some((first, last)) = range(&block.still(self.start).0, block, rows, &[]) else {
            return true;
        };
        if joined && last - first + 1 == self.height && self.count > 0 {
            return out((first, last + (self.count - 1) * self.height));
        }
        (0..self.count)
            .map(|n| (first + n * self.height, last + n * self.height))
            .all(out)
    }
}
