//! Formulas as far as rows that move are concerned (ISO/IEC 29500-1 18.17).

use crate::write::{ROWS, letters};
use crate::xml::escape;

const COLUMNS: u32 = 16_384;

/// A cell, a range or whole rows, from 1.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Area {
    /// The sheet as it is written, with its `!`; empty for the sheet the formula is in.
    pub sheet: String,
    /// Which sheet that is; none for its own.
    pub of: Option<usize>,
    pub rows: (u32, u32),
    /// None for whole rows.
    pub columns: Option<(u32, u32)>,
    pub range: bool,
    /// `$` before the first column and row and the last column and row.
    pub fixed: [bool; 4],
    /// Alone among the arguments of a function that adds up or counts.
    pub sums: Sums,
    pub reach: Reach,
    /// In a formula of a list, the whole list is meant and not its own row: `C$5:C$5`.
    pub all: bool,
}

/// Which rows of a list are meant where a place in it is named, as far as that is known of the template.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Reach {
    /// All between the first and the last.
    #[default]
    Whole,
    /// Each copy by itself: between them stands what is not to be added again.
    Apart,
    /// A formula of the list itself that goes on from the row before: what the first and the last row of the place are.
    Runs(End, End),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum End {
    /// Where it is for the row the formula is in.
    Own,
    /// Where it is for the first row of the list.
    First,
    /// The row above the list, and for all rows but its first the one before.
    Before,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Bit {
    Text(String),
    Area(Area),
    /// Whole columns, `$A:C`, which rows that move leave alone.
    Columns(Columns),
}

/// Whole columns, from 1, with the `$` before each and the sheet as it is written.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Columns {
    pub sheet: String,
    pub columns: (u32, u32),
    pub fixed: [bool; 2],
}

impl Columns {
    pub fn written(&self) -> String {
        let dollar = |fixed: bool| if fixed { "$" } else { "" };
        let [a, b] = self.fixed;
        let (first, last) = self.columns;
        let name = |n: u32| letters((n as usize).saturating_sub(1));
        format!(
            "{}{}{}:{}{}",
            self.sheet,
            dollar(a),
            name(first),
            dollar(b),
            name(last)
        )
    }
}

/// What a place is to the function it is an argument of, if it stands alone there. To those that add up or count, a cell that is repeated
/// means all of its repetitions, and one that is gone an empty one.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Sums {
    #[default]
    No,
    /// It takes one place, or as many as others it is held against.
    One,
    /// The same, and it counts what is empty.
    Blank,
    /// It takes as many places as there are.
    Many,
    /// The same, and it passes over cells that have such a function themselves.
    Nested,
}

const NESTED: [&str; 2] = ["SUBTOTAL", "AGGREGATE"];
const MANY: [&str; 36] = [
    "SUM",
    "COUNT",
    "COUNTA",
    "AVERAGE",
    "AVERAGEA",
    "MAX",
    "MAXA",
    "MIN",
    "MINA",
    "PRODUCT",
    "SUMSQ",
    "MEDIAN",
    "MODE",
    "MODE.SNGL",
    "STDEV",
    "STDEV.S",
    "STDEV.P",
    "STDEVP",
    "STDEVA",
    "STDEVPA",
    "VAR",
    "VAR.S",
    "VAR.P",
    "VARP",
    "VARA",
    "VARPA",
    "AVEDEV",
    "DEVSQ",
    "GEOMEAN",
    "HARMEAN",
    "SKEW",
    "SKEW.P",
    "KURT",
    "GCD",
    "LCM",
    "NPV",
];
const ONE: [&str; 30] = [
    "COUNTIF",
    "COUNTIFS",
    "SUMIF",
    "SUMIFS",
    "AVERAGEIF",
    "AVERAGEIFS",
    "MAXIFS",
    "MINIFS",
    "SUMPRODUCT",
    "LARGE",
    "SMALL",
    "PERCENTILE",
    "PERCENTILE.INC",
    "PERCENTILE.EXC",
    "QUARTILE",
    "QUARTILE.INC",
    "QUARTILE.EXC",
    "RANK",
    "RANK.EQ",
    "RANK.AVG",
    "PERCENTRANK",
    "PERCENTRANK.INC",
    "PERCENTRANK.EXC",
    "TRIMMEAN",
    "IRR",
    "CONCAT",
    "TEXTJOIN",
    "AND",
    "OR",
    "XOR",
];

fn sums(function: &str) -> Sums {
    // Newer functions are kept with this before their names.
    let function = match function.split_at_checked(6) {
        Some((mark, name)) if mark.eq_ignore_ascii_case("_xlfn.") => name,
        _ => function,
    };
    let among = |all: &[&str]| all.iter().any(|f| f.eq_ignore_ascii_case(function));
    if among(&NESTED) {
        Sums::Nested
    } else if among(&MANY) {
        Sums::Many
    } else if among(&ONE) {
        Sums::One
    } else if among(&["COUNTBLANK"]) {
        Sums::Blank
    } else {
        Sums::No
    }
}

/// Whether a formula is nothing but a SUBTOTAL or AGGREGATE, which others of its sort pass over.
pub(crate) fn nested(formula: &str) -> bool {
    let formula = formula.trim();
    let Some((name, _)) = formula.split_once('(') else {
        return false;
    };
    if sums(name) != Sums::Nested || !formula.ends_with(')') {
        return false;
    }
    // Its brackets close at the end and not before.
    let bytes = formula.as_bytes();
    let (mut at, mut deep) = (name.len(), 0_u32);
    while let Some(b) = bytes.get(at) {
        match b {
            b'"' | b'\'' => {
                at = quoted(bytes, at, *b);
                continue;
            }
            b'(' => deep += 1,
            b')' if deep == 1 => return at + 1 == bytes.len(),
            b')' => deep -= 1,
            _ => {}
        }
        at += 1;
    }
    false
}

fn word(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'_' | b'$' | b'\\') || b >= 0x80
}

fn words(bytes: &[u8], from: usize) -> usize {
    let rest = bytes.get(from..).unwrap_or_default();
    from + rest.iter().take_while(|b| word(**b) || **b == b'.').count()
}

/// The end of something in quotes, where a quote is written twice.
fn quoted(bytes: &[u8], from: usize, quote: u8) -> usize {
    let mut at = from + 1;
    while let Some(b) = bytes.get(at) {
        at += 1;
        if *b == quote {
            if bytes.get(at) != Some(&quote) {
                return at;
            }
            at += 1;
        }
    }
    bytes.len()
}

fn row(bytes: &[u8], from: usize) -> Option<(u32, bool, usize)> {
    let fixed = bytes.get(from) == Some(&b'$');
    let from = from + usize::from(fixed);
    let mut at = from;
    let mut n = 0;
    while let Some(b @ b'0'..=b'9') = bytes.get(at) {
        n = n * 10 + u32::from(b - b'0');
        at += 1;
        if n > ROWS {
            return None;
        }
    }
    (n > 0).then_some((n, fixed, at))
}

fn column(bytes: &[u8], from: usize) -> Option<(u32, bool, usize)> {
    let fixed = bytes.get(from) == Some(&b'$');
    let mut at = from + usize::from(fixed);
    let mut column = 0;
    while let Some(b) = bytes.get(at).filter(|b| b.is_ascii_alphabetic()) {
        column = column * 26 + u32::from(b.to_ascii_uppercase() - b'A') + 1;
        at += 1;
        if column > COLUMNS {
            return None;
        }
    }
    (column > 0).then_some((column, fixed, at))
}

fn cell(bytes: &[u8], from: usize) -> Option<(u32, u32, [bool; 2], usize)> {
    let (column, fixed, at) = column(bytes, from)?;
    let (row, below, at) = row(bytes, at)?;
    Some((column, row, [fixed, below], at))
}

fn columns(bytes: &[u8], from: usize) -> Option<(Columns, usize)> {
    let (first, a, at) = column(bytes, from)?;
    if bytes.get(at) != Some(&b':') {
        return None;
    }
    let (last, b, end) = column(bytes, at + 1)?;
    let whole = Columns {
        sheet: String::new(),
        columns: (first, last),
        fixed: [a, b],
    };
    ends(bytes, end).then_some((whole, end))
}

fn ends(bytes: &[u8], at: usize) -> bool {
    bytes
        .get(at)
        .is_none_or(|b| !word(*b) && !matches!(b, b'(' | b'.' | b'!' | b'['))
}

fn area(bytes: &[u8], from: usize) -> Option<(Area, usize)> {
    let made = |rows, columns, range, fixed| Area {
        sheet: String::new(),
        of: None,
        rows,
        columns,
        range,
        fixed,
        sums: Sums::No,
        reach: Reach::Whole,
        all: false,
    };
    if let Some((c1, r1, [a, b], at)) = cell(bytes, from) {
        if bytes.get(at) == Some(&b':')
            && let Some((c2, r2, [c, d], end)) = cell(bytes, at + 1)
            && ends(bytes, end)
        {
            return Some((made((r1, r2), Some((c1, c2)), true, [a, b, c, d]), end));
        }
        return ends(bytes, at).then(|| (made((r1, r1), Some((c1, c1)), false, [a, b, a, b]), at));
    }
    let (r1, a, at) = row(bytes, from)?;
    if bytes.get(at) != Some(&b':') {
        return None;
    }
    let (r2, b, end) = row(bytes, at + 1)?;
    ends(bytes, end).then(|| (made((r1, r2), None, true, [false, a, false, b]), end))
}

impl Area {
    /// One that stands alone, as in `ref="A1:B2"`.
    pub fn parse(text: &str) -> Option<Self> {
        let (area, end) = area(text.as_bytes(), 0)?;
        (end == text.len()).then_some(area)
    }

    /// The first cell of a row.
    pub fn cell(row: u32) -> Self {
        Self {
            sheet: String::new(),
            of: None,
            rows: (row, row),
            columns: Some((1, 1)),
            range: false,
            fixed: [false; 4],
            sums: Sums::No,
            reach: Reach::Whole,
            all: false,
        }
    }

    /// The same columns of other rows.
    pub fn at(&self, rows: (u32, u32)) -> Self {
        let mut out = self.clone();
        out.rows = rows;
        if rows.0 != rows.1 && !out.range {
            out.range = true;
            let [a, b, _, _] = self.fixed;
            out.fixed = [a, b, a, b];
        }
        out
    }

    pub fn write(&self, out: &mut String) {
        out.push_str(&self.sheet);
        let [a, b, c, d] = self.fixed;
        let put = |out: &mut String, column: Option<u32>, row: u32, across: bool, below: bool| {
            let dollar = |fixed: bool| if fixed { "$" } else { "" };
            if let Some(column) = column {
                out.push_str(dollar(across));
                out.push_str(&letters(column as usize - 1));
            }
            out.push_str(dollar(below));
            out.push_str(&row.to_string());
        };
        put(out, self.columns.map(|c| c.0), self.rows.0, a, b);
        if self.range {
            out.push(':');
            put(out, self.columns.map(|c| c.1), self.rows.1, c, d);
        }
    }

    pub fn written(&self) -> String {
        let mut out = String::new();
        self.write(&mut out);
        out
    }

    /// Moved as the formula of a cell is that shares it with another; false where it leaves the sheet.
    fn shift(&mut self, down: i64, right: i64) -> bool {
        let moved = |n: &mut u32, fixed: bool, by: i64, most: u32| {
            if !fixed {
                let to = i64::from(*n) + by;
                *n = u32::try_from(to).unwrap_or(0);
            }
            (1..=most).contains(n)
        };
        let [a, b, c, d] = self.fixed;
        let mut stays =
            moved(&mut self.rows.0, b, down, ROWS) && moved(&mut self.rows.1, d, down, ROWS);
        if let Some((first, last)) = &mut self.columns {
            stays &= moved(first, a, right, COLUMNS) && moved(last, c, right, COLUMNS);
        }
        stays
    }
}

/// Takes a formula apart into the places whose rows can move and what is between them. `sheet` finds a sheet by its name. Texts, names of
/// tables, other workbooks and ranges over several sheets are left as they stand.
pub(crate) fn parse(formula: &str, sheet: &dyn Fn(&str) -> Option<usize>) -> Vec<Bit> {
    let bytes = formula.as_bytes();
    let part = |from: usize, to: usize| formula.get(from..to).unwrap_or_default();
    let mut bits: Vec<Bit> = Vec::new();
    let mut text = String::new();
    // The functions whose arguments we are in.
    let mut inside: Vec<Sums> = Vec::new();
    let mut before = "";
    let mut other = false;
    let mut at = 0;
    while let Some(b) = bytes.get(at) {
        let from = at;
        let mut found: Option<(Area, usize)> = None;
        let mut whole: Option<(Columns, usize)> = None;
        match b {
            b'"' => at = quoted(bytes, at, b'"'),
            b'[' => {
                let mut deep = 0;
                while let Some(b) = bytes.get(at) {
                    at += 1;
                    match b {
                        b'[' => deep += 1,
                        b']' => deep -= 1,
                        _ => {}
                    }
                    if deep == 0 {
                        break;
                    }
                }
                text.push_str(part(from, at));
                other = true;
                continue;
            }
            b'\'' => {
                at = quoted(bytes, at, b'\'');
                if bytes.get(at) == Some(&b'!') {
                    let name = part(from + 1, at - 1);
                    at += 1;
                    let one = !other && !name.contains([':', '[', ']']);
                    let of = sheet(&name.replace("''", "'"));
                    found = far(bytes, from, at, of.filter(|_| one), formula);
                    if found.is_none() {
                        whole = far_columns(bytes, from, at, of.filter(|_| one), formula);
                        if let Some((_, end)) = area(bytes, at) {
                            at = end;
                        }
                    }
                }
            }
            b if word(*b) => {
                at = words(bytes, at);
                let mut one = !other;
                if bytes.get(at) == Some(&b':') {
                    let second = words(bytes, at + 1);
                    if second > at + 1 && bytes.get(second) == Some(&b'!') {
                        (at, one) = (second, false);
                    }
                }
                if bytes.get(at) == Some(&b'!') {
                    let of = sheet(part(from, at));
                    at += 1;
                    found = far(bytes, from, at, of.filter(|_| one), formula);
                    if found.is_none() {
                        whole = far_columns(bytes, from, at, of.filter(|_| one), formula);
                        if let Some((_, end)) = area(bytes, at) {
                            at = end;
                        }
                    }
                } else if !other && let Some(own) = area(bytes, from) {
                    found = Some(own);
                } else if !other && let Some(own) = columns(bytes, from) {
                    whole = Some(own);
                } else {
                    before = part(from, at);
                }
            }
            b'(' => {
                at += 1;
                inside.push(sums(before));
            }
            b')' => {
                at += 1;
                inside.pop();
            }
            _ => {
                at += 1;
                while !formula.is_char_boundary(at) {
                    at += 1;
                }
            }
        }
        other = false;
        if !bytes.get(from).is_some_and(|b| word(*b)) {
            before = "";
        }
        if let Some((columns, end)) = whole {
            if !text.is_empty() {
                bits.push(Bit::Text(std::mem::take(&mut text)));
            }
            bits.push(Bit::Columns(columns));
            at = end;
            continue;
        }
        match found {
            Some((mut area, end)) => {
                // Only where it stands alone: `SUM(D5*2)` is about one cell.
                let last = text.trim_end().as_bytes().last().copied();
                let next = part(end, bytes.len())
                    .trim_start()
                    .as_bytes()
                    .first()
                    .copied();
                if matches!(last, Some(b'(' | b',')) && matches!(next, Some(b')' | b',')) {
                    area.sums = inside.last().copied().unwrap_or_default();
                }
                if !text.is_empty() {
                    bits.push(Bit::Text(std::mem::take(&mut text)));
                }
                bits.push(Bit::Area(area));
                at = end;
            }
            None => text.push_str(part(from, at)),
        }
    }
    if !text.is_empty() {
        bits.push(Bit::Text(text));
    }
    bits
}

/// A place in a sheet that is named before it.
fn far(
    bytes: &[u8],
    from: usize,
    at: usize,
    of: Option<usize>,
    formula: &str,
) -> Option<(Area, usize)> {
    let of = of?;
    let (mut area, end) = area(bytes, at)?;
    area.sheet = formula.get(from..at)?.to_owned();
    area.of = Some(of);
    Some((area, end))
}

fn far_columns(
    bytes: &[u8],
    from: usize,
    at: usize,
    of: Option<usize>,
    formula: &str,
) -> Option<(Columns, usize)> {
    of?;
    let (mut whole, end) = columns(bytes, at)?;
    whole.sheet = formula.get(from..at)?.to_owned();
    Some((whole, end))
}

/// The formula of a cell that shares it with one above or left of it.
pub(crate) fn shared(bits: &[Bit], down: i64, right: i64) -> Vec<Bit> {
    bits.iter()
        .map(|bit| match bit {
            Bit::Text(_) => bit.clone(),
            Bit::Columns(whole) => {
                let mut whole = whole.clone();
                let (first, last) = whole.columns;
                let moved = |n: u32, fixed: bool| {
                    let to = i64::from(n) + if fixed { 0 } else { right };
                    u32::try_from(to).unwrap_or(0)
                };
                let [a, b] = whole.fixed;
                whole.columns = (moved(first, a), moved(last, b));
                let (first, last) = whole.columns;
                if (1..=COLUMNS).contains(&first) && (1..=COLUMNS).contains(&last) {
                    Bit::Columns(whole)
                } else {
                    Bit::Text(format!("{}#REF!", whole.sheet))
                }
            }
            Bit::Area(area) => {
                let mut moved = area.clone();
                if moved.shift(down, right) {
                    Bit::Area(moved)
                } else {
                    Bit::Text(format!("{}#REF!", area.sheet))
                }
            }
        })
        .collect()
}

fn escaped(text: &str) -> String {
    let mut bytes = Vec::with_capacity(text.len());
    escape(text, &mut bytes);
    String::from_utf8(bytes).unwrap_or_default()
}

/// Makes texts of all places that stay where they are, and puts texts together, ready for XML.
pub(crate) fn settle(bits: Vec<Bit>, moves: &dyn Fn(&Area) -> bool) -> Vec<Bit> {
    let mut out: Vec<Bit> = Vec::new();
    for bit in bits {
        let text = match bit {
            Bit::Area(mut area) if moves(&area) => {
                area.sheet = escaped(&area.sheet);
                out.push(Bit::Area(area));
                continue;
            }
            Bit::Area(area) => escaped(&area.written()),
            Bit::Columns(whole) => escaped(&whole.written()),
            Bit::Text(text) => escaped(&text),
        };
        if let Some(Bit::Text(last)) = out.last_mut() {
            last.push_str(&text);
        } else {
            out.push(Bit::Text(text));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sheets(name: &str) -> Option<usize> {
        ["data", "my sheet"]
            .iter()
            .position(|s| s.eq_ignore_ascii_case(name))
    }

    fn say(formula: &str) -> String {
        parse(formula, &sheets)
            .iter()
            .map(|b| match b {
                Bit::Text(s) => s.clone(),
                Bit::Columns(c) => format!("<{}>", c.written()),
                Bit::Area(a) => {
                    let of = a.of.map_or(String::new(), |n| format!("{n}:"));
                    let sums = match a.sums {
                        Sums::No => "",
                        Sums::One | Sums::Blank => "?",
                        Sums::Many | Sums::Nested => "+",
                    };
                    format!("<{of}{}{sums}>", a.written())
                }
            })
            .collect()
    }

    #[test]
    fn places_are_found_in_formulas() {
        for (formula, is) in [
            ("A1+$B$2*c3", "<A1>+<$B$2>*<C3>"),
            ("SUM(D5:D5, E1)", "SUM(<D5:D5+>, <E1+>)"),
            ("SUM(D5*2)+IF(D5>1,D6,0)", "SUM(<D5>*2)+IF(<D5>>1,<D6>,0)"),
            ("SUM(IF(A1,B1))", "SUM(IF(<A1>,<B1>))"),
            ("COUNTIF(A1:A2,B1)", "COUNTIF(<A1:A2?>,<B1?>)"),
            (
                "Data!A1&'My Sheet'!$1:$3",
                "<0:Data!A1>&<1:'My Sheet'!$1:$3>",
            ),
            ("Other!A1+'It''s'!B2", "Other!A1+'It''s'!B2"),
            ("[1]Data!A1+Data:Other!A1", "[1]Data!A1+Data:Other!A1"),
            (
                "Table1[[#Totals],[A1]]+LOG10(2)",
                "Table1[[#Totals],[A1]]+LOG10(2)",
            ),
            ("\"A1 \"\"B2\"&A1", "\"A1 \"\"B2\"&<A1>"),
            (
                "A:$C+Data!$B:B+XFE1+A1048577+R1C1+A1.b",
                "<A:$C>+<Data!$B:B>+XFE1+A1048577+R1C1+A1.b",
            ),
            ("金额A1+单价!B1", "金额A1+单价!B1"),
        ] {
            assert_eq!(say(formula), is, "{formula}");
        }
    }

    #[test]
    fn a_shared_formula_moves_with_its_cell() {
        let bits = shared(&parse("A1+$B$2+C$3+$D4", &sheets), 2, 1);
        let area = |a: &Area| a.rows.0 > 5;
        assert_eq!(
            settle(bits, &|_| false),
            [Bit::Text("B3+$B$2+D$3+$D6".into())]
        );
        let bits = shared(&parse("B:$B&data!A:A", &sheets), 5, 1);
        assert_eq!(
            settle(bits, &|_| false),
            [Bit::Text("C:$B&amp;data!B:B".into())]
        );
        let bits = shared(&parse("A1&\"<\"", &sheets), 0, -1);
        assert_eq!(
            settle(bits, &area),
            [Bit::Text("#REF!&amp;&quot;&lt;&quot;".into())]
        );
    }
}
