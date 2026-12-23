//! Days and times as workbooks keep them: a number, and a format that says it is one.

use jiff::civil::{Date, DateTime, Time, date};
use jiff::{SignedDuration, ToSpan};

/// What a number format shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Shows {
    #[default]
    Number,
    Day,
    /// A day and a time.
    Moment,
    Time,
    /// Hours, minutes or seconds that go on counting past a day.
    Lasting,
}

/// The formats workbooks have without writing them down (ISO/IEC 29500-1 18.8.30), those of East Asia as well.
pub(crate) fn builtin(id: u32) -> (&'static str, Shows) {
    let number = |s| (s, Shows::Number);
    match id {
        1 => number("0"),
        2 => number("0.00"),
        3 => number("#,##0"),
        4 => number("#,##0.00"),
        9 => number("0%"),
        10 => number("0.00%"),
        11 => number("0.00E+00"),
        12 => number("# ?/?"),
        13 => number("# ??/??"),
        14 => ("mm-dd-yy", Shows::Day),
        15 => ("d-mmm-yy", Shows::Day),
        16 => ("d-mmm", Shows::Day),
        17 => ("mmm-yy", Shows::Day),
        18 => ("h:mm AM/PM", Shows::Time),
        19 => ("h:mm:ss AM/PM", Shows::Time),
        20 => ("h:mm", Shows::Time),
        21 => ("h:mm:ss", Shows::Time),
        22 => ("m/d/yy h:mm", Shows::Moment),
        27..=31 | 36 | 50..=54 | 57 | 58 => ("", Shows::Day),
        32..=35 | 55 | 56 => ("", Shows::Time),
        37 | 38 => number("#,##0 ;(#,##0)"),
        39 | 40 => number("#,##0.00;(#,##0.00)"),
        45 => ("mm:ss", Shows::Time),
        46 => ("[h]:mm:ss", Shows::Lasting),
        47 => ("mmss.0", Shows::Time),
        48 => number("##0.0E+0"),
        49 => number("@"),
        _ => number(""),
    }
}

/// What a format somebody wrote shows, by its first section.
pub(crate) fn shows(format: &str) -> Shows {
    let (mut day, mut time, mut month) = (false, false, false);
    let mut chars = format.char_indices().peekable();
    while let Some((at, c)) = chars.next() {
        match c {
            ';' => break,
            '"' => {
                chars.by_ref().find(|(_, c)| *c == '"');
            }
            '\\' | '_' | '*' => {
                chars.next();
            }
            '[' => {
                let inside = chars.by_ref().map(|(_, c)| c);
                let inside: String = inside.take_while(|c| *c != ']').collect();
                let unit = inside.to_ascii_lowercase();
                if !unit.is_empty()
                    && (unit.bytes().all(|b| b == b'h')
                        || unit.bytes().all(|b| b == b'm')
                        || unit.bytes().all(|b| b == b's'))
                {
                    return Shows::Lasting;
                }
            }
            'y' | 'Y' | 'd' | 'D' | 'b' | 'B' => day = true,
            'h' | 'H' | 's' | 'S' => time = true,
            'm' | 'M' => month = true,
            // General, and the exponent of 0.00E+00; a lone e is the year in Japan and China.
            'G' | 'g'
                if format
                    .get(at..at + 7)
                    .is_some_and(|f| f.eq_ignore_ascii_case("general")) =>
            {
                return Shows::Number;
            }
            'E' | 'e' if matches!(chars.peek(), Some((_, '+' | '-'))) => return Shows::Number,
            'e' => day = true,
            '0' | '#' | '?' if !(day || time || month) => return Shows::Number,
            _ => {}
        }
    }
    match (day, time, month) {
        (true, true, _) => Shows::Moment,
        (true, false, _) | (false, false, true) => Shows::Day,
        (false, true, _) => Shows::Time,
        (false, false, false) => Shows::Number,
    }
}

const DAY: i64 = 86_400_000;

/// What the number of a cell is, by what its format shows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum When {
    Day(Date),
    Moment(DateTime),
    Time(Time),
    Lasting(SignedDuration),
}

/// None where there is no such day: before 1900, after 9999, and the 29 February 1900 that workbooks believe in.
pub(crate) fn when(value: f64, shows: Shows, from_1904: bool) -> Option<When> {
    if !value.is_finite() || value.abs() > 3_000_000.0 {
        return None;
    }
    // A float keeps a day in this century to about a microsecond: to the millisecond it is exact.
    let millis = (value * DAY as f64).round() as i64;
    if shows == Shows::Lasting {
        return Some(When::Lasting(SignedDuration::from_millis(millis)));
    }
    let (day, rest) = (millis.div_euclid(DAY), millis.rem_euclid(DAY));
    let time = clock(rest)?;
    if day == 0 && shows == Shows::Time {
        return Some(When::Time(time));
    }
    let first = if from_1904 {
        date(1904, 1, 1)
    } else if day > 60 {
        date(1899, 12, 30)
    } else if (1..60).contains(&day) {
        date(1899, 12, 31)
    } else {
        return None;
    };
    if day < 0 {
        return None;
    }
    let day = first.checked_add(day.days()).ok()?;
    if rest == 0 && shows != Shows::Moment {
        return Some(When::Day(day));
    }
    Some(When::Moment(day.to_datetime(time)))
}

fn clock(millis: i64) -> Option<Time> {
    let small = |n: i64| i8::try_from(n).unwrap_or(0);
    let seconds = millis / 1000;
    let nanos = i32::try_from(millis % 1000 * 1_000_000).ok()?;
    let (hour, minute) = (small(seconds / 3600), small(seconds / 60 % 60));
    Time::new(hour, minute, small(seconds % 60), nanos).ok()
}

/// The number of a day in a workbook that counts from 1900; none before that.
pub(crate) fn number(day: Date) -> Option<i64> {
    let since = i64::from(day.duration_since(date(1899, 12, 31)).as_hours() as i32 / 24);
    // Workbooks believe that there was a 29 February 1900.
    (since >= 1).then_some(if since >= 60 { since + 1 } else { since })
}

/// Milliseconds since midnight.
pub(crate) fn millis(time: Time) -> i64 {
    let seconds = i64::from(time.hour()) * 3600 + i64::from(time.minute()) * 60;
    (seconds + i64::from(time.second())) * 1000 + i64::from(time.subsec_nanosecond() / 1_000_000)
}

#[cfg(test)]
mod tests {
    use super::*;
    use jiff::civil::{datetime, time};

    #[test]
    fn formats_say_what_they_show() {
        for (format, is) in [
            ("General", Shows::Number),
            ("0.00E+00", Shows::Number),
            ("#,##0.00 \"days\"", Shows::Number),
            ("[Red]0.00;[Blue]-0.00", Shows::Number),
            ("@", Shows::Number),
            ("yyyy-mm-dd", Shows::Day),
            ("mmmm", Shows::Day),
            ("yyyy\"年\"m\"月\"d\"日\"", Shows::Day),
            ("[$-804]yyyy/m/d", Shows::Day),
            ("[$-411]ggge\"年\"m\"月\"d\"日\"", Shows::Day),
            ("dd/mm/yyyy hh:mm", Shows::Moment),
            ("h:mm AM/PM", Shows::Time),
            ("mm:ss.0", Shows::Time),
            ("[h]:mm:ss", Shows::Lasting),
            ("[mm]:ss", Shows::Lasting),
            ("\\d0", Shows::Number),
            ("[DBNum1][$-804]General", Shows::Number),
        ] {
            assert_eq!(shows(format), is, "{format}");
        }
    }

    #[test]
    fn numbers_are_days_and_back() {
        let day = |n, d| assert_eq!(when(n, Shows::Day, false), Some(When::Day(d)));
        day(1.0, date(1900, 1, 1));
        day(59.0, date(1900, 2, 28));
        day(61.0, date(1900, 3, 1));
        day(46085.0, date(2026, 3, 4));
        day(2_958_465.0, date(9999, 12, 31));
        for none in [60.0, 0.0, -1.0, 2_958_466.0, 1e300, f64::NAN] {
            assert_eq!(when(none, Shows::Day, false), None, "{none}");
        }
        assert_eq!(
            when(0.0, Shows::Day, true),
            Some(When::Day(date(1904, 1, 1)))
        );
        for (d, n) in [
            (date(1900, 1, 1), Some(1)),
            (date(1900, 2, 28), Some(59)),
            (date(1900, 3, 1), Some(61)),
            (date(2026, 3, 4), Some(46085)),
            (date(9999, 12, 31), Some(2_958_465)),
            (date(1899, 12, 31), None),
        ] {
            assert_eq!(number(d), n, "{d}");
        }
    }

    #[test]
    fn times_are_exact_to_the_millisecond() {
        let near = 46085.0 + 86_399.0 / 86_400.0;
        assert_eq!(
            when(near, Shows::Day, false),
            Some(When::Moment(datetime(2026, 3, 4, 23, 59, 59, 0)))
        );
        // Not quite the next day, by the smallest a float can say.
        assert_eq!(
            when(46_085.999_999_999_99, Shows::Moment, false),
            Some(When::Moment(datetime(2026, 3, 5, 0, 0, 0, 0)))
        );
        assert_eq!(
            when(0.5, Shows::Time, false),
            Some(When::Time(time(12, 0, 0, 0)))
        );
        assert_eq!(
            when(1.5, Shows::Lasting, false),
            Some(When::Lasting(SignedDuration::from_hours(36)))
        );
        assert_eq!(millis(time(23, 59, 59, 5_000_000)), 86_399_005);
    }
}
