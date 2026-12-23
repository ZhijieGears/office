//! Numbers as decimals are written: a minus, digits, a point and digits.

use std::fmt::Write;

/// The digits a workbook vouches for.
const DIGITS: usize = 15;

/// Whether it is a decimal as written here: `-12.50`, not `1e3`, `.5` or `+1`.
pub(crate) fn is_decimal(text: &str) -> bool {
    let text = text.strip_prefix('-').unwrap_or(text);
    let (whole, part) = text.split_once('.').unwrap_or((text, "0"));
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    digits(whole) && digits(part)
}

/// How many digits count: those in front of the first that is not zero do not.
pub(crate) fn weight(text: &str) -> usize {
    let mut seen = false;
    text.bytes()
        .filter(|b| {
            seen |= matches!(b, b'1'..=b'9');
            seen && b.is_ascii_digit()
        })
        .count()
}

/// Whether a workbook keeps all of a number: 15 digits are enough to write it, without the zeros at its end.
pub(crate) fn fits(text: &str) -> bool {
    if text.len() <= DIGITS {
        return true;
    }
    let zeros = |t: &str| t.trim_end_matches('0').len();
    let mut end = text.len();
    if let Some(point) = text.find('.') {
        end = zeros(text);
        if end == point + 1 {
            end = point;
        }
    }
    let mut short = text.get(..end).unwrap_or_default();
    if !short.contains('.') {
        short = short.trim_end_matches('0');
    }
    // Beyond what a double reaches, up or down, nothing would be left of it.
    let nothing = weight(text) == 0;
    weight(short) <= DIGITS
        && text
            .parse::<f64>()
            .is_ok_and(|n| n.is_finite() && (nothing || n.abs() >= f64::MIN_POSITIVE))
}

/// The same of a whole number.
pub(crate) fn fits_whole(n: i64) -> bool {
    let mut n = n.unsigned_abs();
    while n >= 10_u64.pow(DIGITS as u32) {
        if !n.is_multiple_of(10) {
            return false;
        }
        n /= 10;
    }
    true
}

/// Writes the number a workbook keeps as `text` the way people see it: at most 15 digits that count, so 0.30000000000000004 is
/// 0.3; whole numbers up to 2^53, which are kept exactly, stay as they are. False where it is no number.
pub(crate) fn plain(text: &str, out: &mut String) -> bool {
    if is_plain(text.as_bytes()) {
        out.push_str(text);
        return true;
    }
    let text = text.trim();
    if is_decimal(text) && (weight(text) <= DIGITS || exact(text)) {
        shorten(text, out);
        return true;
    }
    // Not `inf` and `nan`, which Rust reads as well.
    if !text
        .bytes()
        .all(|b| matches!(b, b'0'..=b'9' | b'.' | b'-' | b'+' | b'e' | b'E'))
    {
        return false;
    }
    match text.parse::<f64>() {
        Ok(value) if value.is_finite() => {
            from_float(value, out);
            true
        }
        _ => false,
    }
}

/// Whether it is short and stands there as it should already, as nearly all do.
fn is_plain(text: &[u8]) -> bool {
    let digits = text.strip_prefix(b"-").unwrap_or(text);
    let mut point = None;
    for (i, b) in digits.iter().enumerate() {
        match b {
            b'0'..=b'9' => {}
            b'.' if point.is_none() => point = Some(i),
            _ => return false,
        }
    }
    let whole = point.unwrap_or(digits.len());
    let zero = digits.first() == Some(&b'0');
    (1..=DIGITS).contains(&digits.len())
        && whole > 0
        && (!zero || (whole == 1 && (point.is_some() || digits.len() == text.len())))
        && (point.is_none() || matches!(digits.last(), Some(b'1'..=b'9')))
}

fn exact(text: &str) -> bool {
    text.trim_start_matches('-')
        .parse::<u64>()
        .is_ok_and(|n| n <= 1 << 53)
}

/// Without zeros nobody needs: 0012.50 is 12.5, -0 is 0.
fn shorten(text: &str, out: &mut String) {
    let (minus, text) = text.strip_prefix('-').map_or(("", text), |t| ("-", t));
    let (whole, part) = text.split_once('.').unwrap_or((text, ""));
    let whole = whole.trim_start_matches('0');
    let part = part.trim_end_matches('0');
    if whole.is_empty() && part.is_empty() {
        out.push('0');
        return;
    }
    out.push_str(minus);
    out.push_str(if whole.is_empty() { "0" } else { whole });
    if !part.is_empty() {
        out.push('.');
        out.push_str(part);
    }
}

pub(crate) fn from_float(value: f64, out: &mut String) {
    // d.dddddddddddddde±x, rounded where the 16th digit would be.
    let mut text = String::with_capacity(24);
    let _ = write!(text, "{value:.*e}", DIGITS - 1); // Writing into a String never fails.
    let (digits, power) = text.split_once('e').unwrap_or((&text, "0"));
    let (minus, digits) = digits.strip_prefix('-').map_or(("", digits), |t| ("-", t));
    let digits: String = digits.chars().filter(|c| *c != '.').collect();
    let point = power.parse::<i32>().unwrap_or(0) + 1;
    let mut long = String::from(minus);
    if point <= 0 {
        long.push_str("0.");
        long.extend(std::iter::repeat_n('0', point.unsigned_abs() as usize));
        long.push_str(&digits);
    } else {
        let point = point as usize;
        let split = point.min(digits.len());
        long.push_str(digits.get(..split).unwrap_or_default());
        long.extend(std::iter::repeat_n('0', point - split));
        long.push('.');
        long.push_str(digits.get(split..).unwrap_or_default());
        long.push('0');
    }
    shorten(&long, out);
}

/// Writes a whole number: several times faster than formatting it, which half of all cells need.
pub(crate) fn whole(mut n: u64, out: &mut Vec<u8>) {
    let mut digits = [0; 20];
    let mut from = digits.len();
    for b in digits.iter_mut().rev() {
        *b = b'0' + (n % 10) as u8;
        n /= 10;
        from -= 1;
        if n == 0 {
            break;
        }
    }
    out.extend_from_slice(digits.get(from..).unwrap_or_default());
}

pub(crate) fn int(n: i64, out: &mut Vec<u8>) {
    if n < 0 {
        out.push(b'-');
    }
    whole(n.unsigned_abs(), out);
}

/// An amount in the smallest unit of its currency, with the point where it belongs.
pub(crate) fn scaled(amount: i64, decimals: u8, out: &mut Vec<u8>) {
    let decimals = u32::from(decimals.min(18));
    let unit = 10_u64.pow(decimals);
    let all = amount.unsigned_abs();
    if amount < 0 {
        out.push(b'-');
    }
    whole(all / unit, out);
    if decimals > 0 {
        out.push(b'.');
        let part = all % unit;
        for place in (0..decimals).rev() {
            out.push(b'0' + (part / 10_u64.pow(place) % 10) as u8);
        }
    }
}

/// How many decimals a currency has (ISO 4217); those that differ from two are named. None where it is no
/// currency code.
pub(crate) fn decimals(currency: &str) -> Option<u8> {
    if currency.len() != 3 || !currency.bytes().all(|b| b.is_ascii_uppercase()) {
        return None;
    }
    Some(match currency {
        "BIF" | "CLP" | "DJF" | "GNF" | "ISK" | "JPY" | "KMF" | "KRW" | "PYG" | "RWF" | "UGX"
        | "UYI" | "VND" | "VUV" | "XAF" | "XOF" | "XPF" => 0,
        "BHD" | "IQD" | "JOD" | "KWD" | "LYD" | "OMR" | "TND" => 3,
        "CLF" | "UYW" => 4,
        _ => 2,
    })
}

/// What a cell adds to the total of its column.
#[derive(Clone, Debug)]
pub(crate) enum Add {
    /// A number as a decimal is written, and its currency.
    Number(Box<str>, Option<[u8; 3]>),
    Other,
}

/// A decimal: a whole number, and how many of its digits stand behind the point.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Exact {
    value: i128,
    scale: u32,
}

impl Exact {
    fn parse(text: &str) -> Option<Self> {
        let (whole, part) = text.split_once('.').unwrap_or((text, ""));
        let value = [whole, part].concat().parse().ok()?;
        let scale = part.len() as u32;
        Some(Self { value, scale })
    }

    fn scaled(self, scale: u32) -> Option<i128> {
        let more = 10_i128.checked_pow(scale.checked_sub(self.scale)?)?;
        self.value.checked_mul(more)
    }

    fn plus(self, other: Self) -> Option<Self> {
        let scale = self.scale.max(other.scale);
        let value = self.scaled(scale)?.checked_add(other.scaled(scale)?)?;
        Some(Self { value, scale })
    }

    fn below(self, other: Self) -> Option<bool> {
        let scale = self.scale.max(other.scale);
        Some(self.scaled(scale)? < other.scaled(scale)?)
    }

    fn float(self) -> f64 {
        self.value as f64 / 10_f64.powi(self.scale as i32)
    }

    fn written(self) -> String {
        let digits = self.value.unsigned_abs().to_string();
        let scale = self.scale as usize;
        let digits = format!("{digits:0>width$}", width = scale + 1);
        let (whole, part) = digits
            .split_at_checked(digits.len() - scale)
            .unwrap_or_default();
        let minus = if self.value < 0 { "-" } else { "" };
        let mut out = String::new();
        plain(&format!("{minus}{whole}.{part}0"), &mut out);
        out
    }
}

/// The total of a column while its rows are written. Exact, unlike sums of floats.
#[derive(Debug, Default)]
pub(crate) struct Tally {
    all: u64,
    numbers: u64,
    sum: Exact,
    least: Option<Exact>,
    most: Option<Exact>,
    /// Too large to be reckoned here; the program that opens the file does it.
    lost: bool,
    pub currency: Option<[u8; 3]>,
}

impl Tally {
    pub fn add(&mut self, add: Add) {
        self.all += 1;
        let Add::Number(text, currency) = add else {
            return;
        };
        self.numbers += 1;
        self.currency = self.currency.or(currency);
        let done = Exact::parse(&text).and_then(|n| {
            self.sum = self.sum.plus(n)?;
            if self.least.map_or(Some(true), |l| n.below(l))? {
                self.least = Some(n);
            }
            if self.most.map_or(Some(true), |m| m.below(n))? {
                self.most = Some(n);
            }
            Some(())
        });
        self.lost |= done.is_none();
    }

    /// None where a program that reckons finds no number either.
    pub fn of(&self, total: crate::Total) -> Option<String> {
        use crate::Total;
        if total == Total::Count {
            return Some(self.all.to_string());
        }
        if self.lost {
            return None;
        }
        match total {
            Total::Sum => Some(self.sum.written()),
            Total::Least => Some(self.least.unwrap_or_default().written()),
            Total::Most => Some(self.most.unwrap_or_default().written()),
            Total::Average | Total::Count => (self.numbers > 0).then(|| {
                let mut out = String::new();
                from_float(self.sum.float() / self.numbers as f64, &mut out);
                out
            }),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_are_what_people_see_in_the_cell() {
        for (kept, seen) in [
            ("12.5", "12.5"),
            ("12.50", "12.5"),
            ("0.30000000000000004", "0.3"),
            ("1.1000000000000001", "1.1"),
            ("1234.5600000000001", "1234.56"),
            ("-0", "0"),
            ("007", "7"),
            ("1E3", "1000"),
            ("1.5e-7", "0.00000015"),
            ("-2.5E+16", "-25000000000000000"),
            ("4503599627370497", "4503599627370497"),
            ("9007199254740992", "9007199254740992"),
            ("12345678901234567890", "12345678901234600000"),
            ("0.1", "0.1"),
            ("100", "100"),
            ("99999.99999999999999", "100000"),
        ] {
            let mut out = String::new();
            assert!(plain(kept, &mut out), "{kept}");
            assert_eq!(out, seen, "{kept}");
        }
        for bad in ["", "abc", "inf", "NaN", "1e999", "1,5", "--1", "1 2"] {
            assert!(!plain(bad, &mut String::new()), "{bad}");
        }
    }

    #[test]
    fn amounts_have_the_decimals_of_their_currency() {
        let say = |n, currency| {
            let mut out = Vec::new();
            scaled(n, decimals(currency).unwrap(), &mut out);
            String::from_utf8(out).unwrap()
        };
        assert_eq!(say(1250, "EUR"), "12.50");
        assert_eq!(say(-5, "USD"), "-0.05");
        assert_eq!(say(1250, "JPY"), "1250");
        assert_eq!(say(1250, "KWD"), "1.250");
        assert_eq!(say(i64::MIN, "EUR"), "-92233720368547758.08");
        assert_eq!((decimals("eur"), decimals("EURO")), (None, None));
    }
}
