//! Where rows go when some of them are repeated or left out.

use super::Render;
use super::data::Scope;
use super::formula::{Area, Sums};
use crate::error::{Error, Limit};
use crate::write::ROWS;
use std::borrow::Cow;

/// Rows of a sheet that are repeated or kept together. The outermost has no mark and is the whole sheet.
#[derive(Clone, Debug, Default)]
pub(crate) struct Block {
    pub id: u32,
    /// None for rows that only hold marks: they always go away.
    pub mark: Option<u32>,
    pub first: u32,
    pub last: u32,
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

    /// Adds one that ends after all that are here. False where it cuts through one of them.
    pub fn add(&mut self, mut new: Self) -> bool {
        let inside = |k: &Self| k.first >= new.first && k.last <= new.last && k.mark > new.mark;
        let beside = |k: &Self| k.last < new.first || k.first > new.last;
        if !self.kids.iter().all(|k| inside(k) || beside(k)) {
            return false;
        }
        let (kids, mut rest): (Vec<_>, Vec<_>) = std::mem::take(&mut self.kids)
            .into_iter()
            .partition(|k| k.first >= new.first && k.last <= new.last);
        new.kids = kids;
        rest.push(new);
        rest.sort_by_key(|k| k.first);
        self.kids = rest;
        true
    }

    /// Lets a row go that holds only marks, in the innermost block it is in.
    pub fn drop_row(&mut self, row: u32) {
        match self
            .kids
            .iter_mut()
            .find(|k| k.first <= row && row <= k.last)
        {
            Some(kid) if kid.mark.is_none() => {}
            Some(kid) if kid.first < kid.last => kid.drop_row(row),
            Some(_) => {}
            None => {
                self.kids.push(Self {
                    first: row,
                    last: row,
                    ..Self::default()
                });
                self.kids.sort_by_key(|k| k.first);
            }
        }
    }

    pub fn number(&mut self, next: &mut u32) {
        self.id = *next;
        *next += 1;
        for kid in &mut self.kids {
            kid.number(next);
        }
    }

    pub fn each(&mut self, what: &mut dyn FnMut(&mut Self)) {
        for kid in &mut self.kids {
            what(kid);
            kid.each(what);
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
    let mut at = laid.start;
    let mut from = block.first;
    for (kid, repeat) in block.kids.iter().zip(&laid.kids) {
        if row < kid.first {
            break;
        }
        at += kid.first - from;
        if row <= kid.last {
            let (n, rest) = match path.split_first() {
                Some(((id, n), rest)) if *id == kid.id => (*n, rest),
                _ if repeat.count == 0 => {
                    return match pick {
                        Pick::One => None,
                        Pick::First => Some(at),
                        Pick::Last => Some(at - 1),
                    };
                }
                _ if pick == Pick::Last => (repeat.count - 1, path),
                _ => (0, path),
            };
            return find(&repeat.copy(kid, n), kid, row, pick, rest);
        }
        at += repeat.total;
        from = kid.last + 1;
    }
    Some(at + row - from)
}

/// Where a place is now; None if all of its rows are gone.
pub(crate) fn area(laid: &Laid, block: &Block, area: &Area, path: &Path) -> Option<Area> {
    let mut out = area.clone();
    let one = !area.range && area.sums == Sums::No;
    if one {
        let row = find(laid, block, area.rows.0, Pick::One, path)?;
        out.rows = (row, row);
    } else {
        let first = find(laid, block, area.rows.0, Pick::First, path)?;
        let last = find(laid, block, area.rows.1, Pick::Last, path)?;
        if first > last {
            return None;
        }
        out.rows = (first, last);
        out.range = area.range || first != last;
        if !area.range && out.range {
            out.fixed = [area.fixed[0], area.fixed[1], area.fixed[0], area.fixed[1]];
        }
    }
    Some(out)
}

/// All copies of a place that lies within repeated rows, seen from the copies `path` is in; one below the other put together if `joined`.
pub(crate) fn copies(
    laid: &Laid,
    block: &Block,
    place: &Area,
    given: &Path,
    joined: bool,
) -> Vec<Area> {
    let mut out: Vec<Area> = Vec::new();
    let mut path = Vec::new();
    walk(
        (laid, block),
        laid,
        block,
        place,
        given,
        &mut path,
        &mut |found| {
            if joined
                && let Some(last) = out.last_mut()
                && last.columns == found.columns
                && last.rows.1 + 1 == found.rows.0
            {
                last.rows.1 = found.rows.1;
                last.range = true;
                return;
            }
            out.push(found);
        },
    );
    out
}

fn walk(
    top: (&Laid, &Block),
    laid: &Laid,
    block: &Block,
    place: &Area,
    given: &Path,
    path: &mut Vec<(u32, u32)>,
    out: &mut dyn FnMut(Area),
) {
    let around = |k: &Block| k.first <= place.rows.0 && place.rows.1 <= k.last;
    let kid = block.kids.iter().zip(&laid.kids).find(|(k, _)| around(k));
    let Some((kid, repeat)) = kid else {
        // As a range, whose ends may be rows that are gone.
        let whole = Area {
            range: true,
            ..place.clone()
        };
        if let Some(mut found) = area(top.0, top.1, &whole, path) {
            found.range = place.range || found.rows.0 != found.rows.1;
            out(found);
        }
        return;
    };
    let (copies, given) = match given.split_first() {
        Some(((id, n), rest)) if *id == kid.id => (*n..*n + 1, rest),
        _ => (0..repeat.count, &[][..]),
    };
    for n in copies {
        path.push((kid.id, n));
        walk(top, &repeat.copy(kid, n), kid, place, given, path, out);
        path.pop();
    }
}
