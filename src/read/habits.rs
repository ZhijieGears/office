//! Numbers and days as people of a country write them into text.

use jiff::civil::{Date, DateTime, Time};

/// Which comes first in a day whose year is at the end.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Order {
    /// 31.12.2026, as most of the world writes.
    #[default]
    DayFirst,
    /// 12/31/2026, as in the United States.
    MonthFirst,
}

/// How numbers and days are written in a file. Nothing in a file says it: 1.234 is a thousand and more in Germany, and one and a bit in China.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Habits {
    /// What stands before the decimals: `.` or `,`.
    pub decimal: char,
    /// Which comes first in a day whose year is at the end.
    pub order: Order,
    /// The last year two digits can mean: with 2049, `49` is 2049 and `50` is 1950.
    pub last_year: i16,
}

impl Default for Habits {
    fn default() -> Self {
        Self {
            decimal: '.',
            order: Order::default(),
            last_year: 2049,
        }
    }
}

/// What texts show of the habits behind them; `None` where they fit both, or some of them the one and some the other.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Seen {
    /// What stands before the decimals.
    pub decimal: Option<char>,
    /// Which comes first in a day.
    pub order: Option<Order>,
}

/// The digits of other scripts, the full-width signs of East Asia and the many sorts of space as ASCII has them.
fn plain(text: &str) -> String {
    text.trim()
        .chars()
        .map(|c| match c {
            '\u{0660}'..='\u{0669}' => digit(c, 0x0660),
            '\u{06F0}'..='\u{06F9}' => digit(c, 0x06F0),
            '\u{0966}'..='\u{096F}' => digit(c, 0x0966),
            '\u{FF01}'..='\u{FF5E}' => char::from_u32(u32::from(c) - 0xFF01 + 0x21).unwrap_or(c),
            '\u{2212}' | '\u{2012}' | '\u{2013}' => '-',
            '\u{066B}' => ',',
            '\u{066C}' | '\u{2019}' => '\'',
            c if c.is_whitespace() => ' ',
            c => c,
        })
        .collect()
}

fn digit(c: char, zero: u32) -> char {
    char::from_u32(u32::from(c) - zero + 0x30).unwrap_or(c)
}

/// A number without anything else, `decimal` before its decimals. Separators have to stand where separators do.
fn number(text: &str, decimal: char) -> Option<String> {
    let (whole, part) = match text.rsplit_once(decimal) {
        Some((whole, part)) => (whole, part),
        None => (text, ""),
    };
    if !part.bytes().all(|b| b.is_ascii_digit()) || (whole.is_empty() && part.is_empty()) {
        return None;
    }
    let between = whole.chars().find(|c| !c.is_ascii_digit());
    let mut digits = String::new();
    if let Some(between) = between {
        let usual = if decimal == ',' { '.' } else { ',' };
        if between != usual && !matches!(between, ' ' | '\'') {
            return None;
        }
        // Three digits each, or two in India; three at the end.
        let groups: Vec<&str> = whole.split(between).collect();
        let last = groups.len() - 1;
        let second = groups.get(1).map_or(0, |g| g.len());
        for (n, group) in groups.iter().enumerate() {
            let fits = match n {
                0 => (1..=3).contains(&group.len()),
                n if n == last => group.len() == 3,
                _ => group.len() == second && matches!(second, 2 | 3),
            };
            if !fits || !group.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            digits.push_str(group);
        }
    } else {
        digits.push_str(whole);
    }
    let digits = digits.trim_start_matches('0');
    let whole = if digits.is_empty() { "0" } else { digits };
    Some(if part.is_empty() {
        whole.to_owned()
    } else {
        format!("{whole}.{part}")
    })
}

impl Habits {
    /// A number as decimals are written, `-1234.50`: of `1.234,50-`, `(1 234,50)` or `−1’234,50` with a comma before the decimals. None for anything that is not a
    /// number alone, or has its separators in the wrong places: `1.5` with a comma.
    pub fn number(&self, text: &str) -> Option<String> {
        let (number, beside) = self.amount(text)?;
        beside.is_empty().then_some(number)
    }

    /// A number, and what stands beside it: `€` of `€ 12,50`, `CHF` of `12.50 CHF`, `%` of `19 %`.
    pub fn amount(&self, text: &str) -> Option<(String, String)> {
        let text = plain(text);
        let mut rest = text.as_str();
        let mut minus = false;
        if let Some(inside) = rest.strip_prefix('(').and_then(|r| r.strip_suffix(')')) {
            (minus, rest) = (true, inside.trim());
        }
        let number_like = |c: char| c.is_ascii_digit();
        let from = rest.find(|c| number_like(c) || c == self.decimal)?;
        let to = rest.rfind(number_like)? + 1;
        // `12.` is a number too.
        let point = rest.get(to..).is_some_and(|r| r.starts_with(self.decimal));
        let to = to + usize::from(point);
        let mut beside = String::new();
        for side in [rest.get(..from)?, rest.get(to..)?] {
            for sign in side.chars().filter(|c| matches!(c, '-' | '+')) {
                if sign == '-' && std::mem::replace(&mut minus, true) {
                    return None;
                }
            }
            let words = side.replace(['-', '+'], "");
            let words = words.trim();
            let digits = words.chars().any(|c| c.is_ascii_digit());
            if words.is_empty() {
                continue;
            }
            // Only one thing beside it, and a short one.
            if !beside.is_empty() || digits || words.chars().count() > 5 || words.contains(' ') {
                return None;
            }
            beside.push_str(words);
        }
        let digits = number(rest.get(from..to)?, self.decimal)?;
        let zero = digits.bytes().all(|b| matches!(b, b'0' | b'.'));
        let minus = if minus && !zero { "-" } else { "" };
        Some((format!("{minus}{digits}"), beside))
    }

    /// A day: `2026-12-31`, `20261231`, `2026年12月31日`; `31.12.2026`, `31/12/26` by [`Habits::order`]; `31-Dec-2026` and `Dec 31, 2026` with the names of
    /// months in English.
    pub fn date(&self, text: &str) -> Option<Date> {
        let text = plain(text);
        if text.len() == 8 && text.bytes().all(|b| b.is_ascii_digit()) {
            let n = |from: usize, to: usize| text.get(from..to)?.parse().ok();
            return self.day(n(0, 4)?, n(4, 6)?, n(6, 8)?);
        }
        let between = |c: char| matches!(c, '-' | '/' | '.' | ',' | ' ' | '年' | '月' | '日');
        let pieces: Vec<&str> = text.split(between).filter(|p| !p.is_empty()).collect();
        let [a, b, c] = pieces.as_slice() else {
            return None;
        };
        let number = |s: &str| {
            let fits = (1..=4).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_digit());
            fits.then(|| s.parse::<i16>().ok()).flatten()
        };
        if let Some(month) = month(b) {
            // A year of four digits in front, or a day.
            let (first, last) = (number(a)?, number(c)?);
            return if a.len() == 4 {
                self.day(first, month, last)
            } else {
                self.day(self.year(c)?, month, first)
            };
        }
        if let Some(month) = month(a) {
            return self.day(self.year(c)?, month, number(b)?);
        }
        let (first, second, third) = (number(a)?, number(b)?, number(c)?);
        if a.len() == 4 {
            return self.day(first, second, third);
        }
        let year = self.year(c)?;
        match self.order {
            Order::DayFirst => self.day(year, second, first),
            Order::MonthFirst => self.day(year, first, second),
        }
    }

    /// A day and a time: `31.12.2026 08:30`, `2026-12-31T08:30:15.250`, `12/31/2026 8:30 PM`. A day alone is midnight.
    pub fn date_time(&self, text: &str) -> Option<DateTime> {
        if let Some(day) = self.date(text) {
            return Some(day.to_datetime(Time::midnight()));
        }
        let text = plain(text);
        let colon = text.find(':')?;
        let from = text.get(..colon)?.rfind(|c: char| !c.is_ascii_digit())?;
        let day = self.date(text.get(..from)?.trim_end_matches(['T', ',', ' ']))?;
        let time = time(text.get(from + 1..)?)?;
        Some(day.to_datetime(time))
    }

    fn year(&self, text: &str) -> Option<i16> {
        let year: i16 = text.parse().ok()?;
        match text.len() {
            4 => Some(year),
            2 => {
                let year = self.last_year - self.last_year.rem_euclid(100) + year;
                Some(if year > self.last_year {
                    year - 100
                } else {
                    year
                })
            }
            _ => None,
        }
    }

    fn day(&self, year: i16, month: i16, day: i16) -> Option<Date> {
        let (month, day) = (i8::try_from(month).ok()?, i8::try_from(day).ok()?);
        // Before that, no calendar is the same everywhere.
        (year >= 1000)
            .then(|| Date::new(year, month, day).ok())
            .flatten()
    }

    /// Looks through texts for what fits only one habit: `12,5` or `31.12.2026`. Give it the cells of the columns that hold numbers and days, and ask people where it
    /// finds nothing.
    pub fn seen<'t>(texts: impl IntoIterator<Item = &'t str>) -> Seen {
        let with = |decimal, order| Self {
            decimal,
            order,
            ..Self::default()
        };
        let days = [with('.', Order::DayFirst), with('.', Order::MonthFirst)];
        let numbers = [with('.', Order::DayFirst), with(',', Order::DayFirst)];
        let (mut decimal, mut order) = ([false; 2], [false; 2]);
        for text in texts {
            // No number or day is longer.
            if text.len() > 60 || !text.contains(|c: char| c.is_numeric()) {
                continue;
            }
            let day = days.map(|h| h.date_time(text).is_some());
            if day != [false; 2] {
                only(day, &mut order);
                continue;
            }
            only(numbers.map(|h| h.amount(text).is_some()), &mut decimal);
        }
        Seen {
            decimal: match decimal {
                [true, false] => Some('.'),
                [false, true] => Some(','),
                [true, true] | [false, false] => None,
            },
            order: match order {
                [true, false] => Some(Order::DayFirst),
                [false, true] => Some(Order::MonthFirst),
                [true, true] | [false, false] => None,
            },
        }
    }
}

fn only(fits: [bool; 2], seen: &mut [bool; 2]) {
    if let [true, false] | [false, true] = fits {
        for (seen, fits) in seen.iter_mut().zip(fits) {
            *seen |= fits;
        }
    }
}

fn month(text: &str) -> Option<i16> {
    const NAMES: [&str; 12] = [
        "january",
        "february",
        "march",
        "april",
        "may",
        "june",
        "july",
        "august",
        "september",
        "october",
        "november",
        "december",
    ];
    let text = text.to_ascii_lowercase();
    let at = NAMES.iter().position(|n| {
        *n == text
            || (text.len() == 3 && n.starts_with(&text))
            || (text == "sept" && *n == "september")
    })?;
    Some(at as i16 + 1)
}

fn time(text: &str) -> Option<Time> {
    let small = text.trim().to_ascii_lowercase();
    let half = [("am", 0), ("pm", 12)]
        .into_iter()
        .find_map(|(word, more)| Some((small.strip_suffix(word)?, more)));
    let (clock, half) = half.map_or((small.as_str(), None), |(c, h)| (c.trim_end(), Some(h)));
    let mut pieces = clock.trim_end_matches('z').split(':');
    let two = |s: &str| {
        let fits = matches!(s.len(), 1 | 2) && s.bytes().all(|b| b.is_ascii_digit());
        fits.then(|| s.parse::<i8>().ok()).flatten()
    };
    let (hour, minute) = (two(pieces.next()?)?, two(pieces.next()?)?);
    let (second, nanos) = match pieces.next() {
        None => (0, 0),
        Some(s) => {
            let (second, part) = s.split_once(['.', ',']).unwrap_or((s, "0"));
            let digits = (1..=9).contains(&part.len()) && part.bytes().all(|b| b.is_ascii_digit());
            let nanos = digits
                .then(|| format!("{part:0<9}").parse().ok())
                .flatten()?;
            (two(second)?, nanos)
        }
    };
    if pieces.next().is_some() {
        return None;
    }
    let hour = match half {
        Some(half) if (1..=12).contains(&hour) => hour % 12 + half,
        Some(_) => return None,
        None => hour,
    };
    Time::new(hour, minute, second, nanos).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    use jiff::civil::date;

    const POINT: Habits = Habits {
        decimal: '.',
        order: Order::MonthFirst,
        last_year: 2049,
    };
    const COMMA: Habits = Habits {
        decimal: ',',
        order: Order::DayFirst,
        last_year: 2049,
    };

    #[test]
    fn numbers_are_read_by_habit() {
        for (text, point, comma) in [
            ("1234", Some("1234"), Some("1234")),
            ("1,234.50", Some("1234.50"), None),
            ("1.234,50", None, Some("1234.50")),
            ("1.234", Some("1.234"), Some("1234")),
            ("12.5", Some("12.5"), None),
            ("12,34,567.8", Some("1234567.8"), None),
            ("1 234 567,89", None, Some("1234567.89")),
            ("1\u{202F}234,5", None, Some("1234.5")),
            ("1’234.50", Some("1234.50"), None),
            ("100,00-", None, Some("-100.00")),
            ("(5)", Some("-5"), Some("-5")),
            ("\u{2212}7", Some("-7"), Some("-7")),
            ("+7", Some("7"), Some("7")),
            ("-0", Some("0"), Some("0")),
            ("007", Some("7"), Some("7")),
            (".5", Some("0.5"), None),
            ("5.", Some("5"), None),
            ("１２３", Some("123"), Some("123")),
            ("٣٫٥", None, Some("3.5")),
            ("1,23,45", None, None),
            ("1,2345", None, Some("1.2345")),
            ("1..2", None, None),
            ("--1", None, None),
            ("(-1)", None, None),
            ("", None, None),
            ("abc", None, None),
            ("1 2", None, None),
            ("5 pcs", None, None),
            ("1e5", None, None),
            ("10:30", None, None),
        ] {
            assert_eq!(POINT.number(text).as_deref(), point, "{text}");
            assert_eq!(COMMA.number(text).as_deref(), comma, "{text}");
        }
        let amount = |t| COMMA.amount(t).map(|(n, b)| format!("{n}|{b}"));
        assert_eq!(amount("€ 1.234,50").as_deref(), Some("1234.50|€"));
        assert_eq!(amount("-12,50 CHF").as_deref(), Some("-12.50|CHF"));
        assert_eq!(amount("19 %").as_deref(), Some("19|%"));
        assert_eq!(amount("EUR 5 net"), None);
        assert_eq!(amount("Room 12 B"), None);
    }

    #[test]
    fn days_are_read_by_habit() {
        let day = |y, m, d| Some(date(y, m, d));
        for (text, month_first, day_first) in [
            ("2026-12-31", day(2026, 12, 31), day(2026, 12, 31)),
            ("2026/1/5", day(2026, 1, 5), day(2026, 1, 5)),
            ("20261231", day(2026, 12, 31), day(2026, 12, 31)),
            ("2026年3月5日", day(2026, 3, 5), day(2026, 3, 5)),
            ("31.12.2026", None, day(2026, 12, 31)),
            ("12/31/26", day(2026, 12, 31), None),
            ("01/02/50", day(1950, 1, 2), day(1950, 2, 1)),
            ("05-MAR-49", day(2049, 3, 5), day(2049, 3, 5)),
            ("Sept 5, 2026", day(2026, 9, 5), day(2026, 9, 5)),
            ("30.02.2026", None, None),
            ("1.2.3", None, None),
            ("2026-12", None, None),
            ("12.5", None, None),
        ] {
            assert_eq!(POINT.date(text), month_first, "{text}");
            assert_eq!(COMMA.date(text), day_first, "{text}");
        }
        for (text, is) in [
            ("31.12.2026 08:30", "2026-12-31T08:30:00"),
            ("2026-12-31T08:30:15.250Z", "2026-12-31T08:30:15.25"),
            ("5/3/2026, 12:05 am", "2026-03-05T00:05:00"),
            ("5/3/2026 1:05 PM", "2026-03-05T13:05:00"),
            ("2026-12-31", "2026-12-31T00:00:00"),
        ] {
            let got = COMMA.date_time(text).map(|d| d.to_string());
            assert_eq!(got.as_deref(), Some(is), "{text}");
        }
        for bad in [
            "31.12.2026 25:00",
            "31.12.2026 13:00 PM",
            "08:30",
            "x 08:30",
            "31.12.2026 8:1:2:3",
        ] {
            assert_eq!(COMMA.date_time(bad), None, "{bad}");
        }
    }

    #[test]
    fn what_fits_only_one_habit_shows_it() {
        let seen = |t: &[&str]| {
            let s = Habits::seen(t.iter().copied());
            (s.decimal, s.order)
        };
        assert_eq!(seen(&["1.234", "01/02/2026", "x"]), (None, None));
        assert_eq!(
            seen(&["1.234", "12,5 €", "13.02.2026"]),
            (Some(','), Some(Order::DayFirst))
        );
        assert_eq!(
            seen(&["1,234.5", "02/13/2026 10:00"]),
            (Some('.'), Some(Order::MonthFirst))
        );
        assert_eq!(seen(&["12.5", "12,5", "13/2/26", "2/13/26"]), (None, None));
    }
}
