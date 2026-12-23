//! Places a sheet says something of, to be asked again and again which of them has a cell.

use std::collections::HashMap;

/// A row from 1 and a column from 0.
pub(crate) type Place = (u32, usize);

/// Areas of a sheet. Whether one of them has a cell is found in the same time however many there are.
#[derive(Clone, Debug, Default)]
pub(crate) struct Areas {
    /// By a stretch of rows, which begins at a multiple of its length, a power of two: the columns of the areas that have all of these rows.
    /// Every area is in the longest stretches it has, forty at most.
    all: HashMap<(u32, u32), Vec<(usize, usize)>>,
    sorted: bool,
}

/// The longest stretch: more rows than any sheet has.
const LONGEST: u32 = 20;

impl Areas {
    pub fn add(&mut self, (first, left): Place, (last, right): Place) {
        self.sorted = false;
        let (mut row, end) = (first.min(last), first.max(last).min((1 << LONGEST) + 1));
        while row <= end {
            let most = (end - row + 1).ilog2();
            let long = row.trailing_zeros().min(most).min(LONGEST);
            let columns = (left.min(right), left.max(right));
            self.all
                .entry((long, row >> long))
                .or_default()
                .push(columns);
            row += 1 << long;
        }
    }

    /// Has to be called when all are there.
    pub fn sort(&mut self) {
        for columns in self.all.values_mut() {
            columns.sort_unstable();
            // Each reaches as far as the furthest before it: one look at the last that begins in time is enough.
            let mut far = 0;
            for (_, right) in columns {
                far = far.max(*right);
                *right = far;
            }
        }
        self.sorted = true;
    }

    pub fn has(&self, (row, column): Place) -> bool {
        debug_assert!(self.sorted || self.all.is_empty());
        (0..=LONGEST).any(|long| {
            let Some(columns) = self.all.get(&(long, row >> long)) else {
                return false;
            };
            let begun = columns.partition_point(|(left, _)| *left <= column);
            let last = begun.checked_sub(1).and_then(|n| columns.get(n));
            last.is_some_and(|(_, right)| *right >= column)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cell_is_found_in_areas_of_any_shape() {
        let list = [
            ((1, 0), (1, 3)),
            ((2, 1), (9, 1)),
            ((5, 0), (6, 4)),
            ((7, 9), (1_048_576, 9)),
            ((1_048_576, 0), (1_048_576, 2)),
        ];
        let mut areas = Areas::default();
        for (first, last) in list {
            areas.add(first, last);
        }
        areas.sort();
        for row in (1..40).chain(1_048_570..=1_048_576) {
            for column in 0..12 {
                let is = list.iter().any(|((top, left), (bottom, right))| {
                    (*top..=*bottom).contains(&row) && (*left..=*right).contains(&column)
                });
                assert_eq!(areas.has((row, column)), is, "{row} {column}");
            }
        }
        assert!(!Areas::default().has((1, 0)));
    }
}
