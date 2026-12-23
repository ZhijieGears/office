//! Finds out how a text file is written: its encoding from all of it, what stands between its columns from its first lines.

use std::io::{Read, Seek, SeekFrom};

use chardetng::{EncodingDetector, Iso2022JpDetection, Utf8Detection};
use encoding_rs::{Encoding, GB18030, GBK, UTF_8, UTF_16BE, UTF_16LE, WINDOWS_1252};

use crate::error::Error;
use crate::kind::Kind;

const CHUNK: usize = 64 << 10;

/// The encoding of a file and how long the mark in front of its text is.
pub(super) fn encoding<R: Read + Seek>(
    file: &mut R,
    said: Option<&str>,
    country: Option<&str>,
) -> Result<(&'static Encoding, u64), Error> {
    let mut chunk = vec![0; CHUNK];
    let first = fill(file, &mut chunk, 0)?;
    let start = chunk.get(..first).unwrap_or_default();
    // The mark says it for certain, whatever else was said.
    if let Some((encoding, mark)) = Encoding::for_bom(start) {
        return Ok((encoding, mark as u64));
    }
    if start.starts_with(&[0x84, 0x31, 0x95, 0x33]) {
        return Ok((GB18030, 4));
    }
    if let Some(name) = said {
        let encoding = Encoding::for_label(name.as_bytes());
        return encoding
            .map(|e| (e, 0))
            .ok_or_else(|| Error::UnknownEncoding(name.to_owned()));
    }
    if let Some(wide) = wide(start)? {
        return Ok((wide, 0));
    }
    if is_utf8(file, &mut chunk, first)? {
        return Ok((UTF_8, 0));
    }
    file.seek(SeekFrom::Start(0))?;
    let mut detector = EncodingDetector::new(Iso2022JpDetection::Allow);
    // A megabyte from the first letters on tells it as well as all of the file.
    let mut enough = 1 << 20;
    loop {
        let got = fill(file, &mut chunk, 0)?;
        let bytes = chunk.get(..got).unwrap_or_default();
        let last = got < CHUNK || enough == 0;
        if detector.feed(bytes, last) {
            enough = usize::saturating_sub(enough, got);
        }
        if last {
            break;
        }
    }
    let country = country.map(str::to_ascii_lowercase);
    let country = country.filter(|c| !c.is_empty() && c.bytes().all(|b| b.is_ascii_lowercase()));
    let guess = detector.guess(country.as_deref().map(str::as_bytes), Utf8Detection::Deny);
    // GBK is read as GB 18030, which has all of it: only one of the names is said.
    let guess = match guess {
        g if g == UTF_8 => WINDOWS_1252,
        g if g == GBK => GB18030,
        g => g,
    };
    Ok((guess, 0))
}

/// Fills a buffer from `from` on as far as the file goes; gives how long it is then.
fn fill<R: Read>(file: &mut R, buffer: &mut [u8], from: usize) -> Result<usize, Error> {
    let mut len = from;
    while let Some(room) = buffer.get_mut(len..).filter(|r| !r.is_empty()) {
        match file.read(room)? {
            0 => break,
            got => len += got,
        }
    }
    Ok(len)
}

/// Text in two bytes a letter has zeros on one side of its commas and line ends. Zeros on both sides are no text.
fn wide(start: &[u8]) -> Result<Option<&'static Encoding>, Error> {
    let mut zeros = [0_usize; 2];
    for (i, _) in start.iter().enumerate().filter(|(_, b)| **b == 0) {
        if let Some(n) = zeros.get_mut(i % 2) {
            *n += 1;
        }
    }
    match zeros {
        [0, 0] => Ok(None),
        [even, odd] if odd >= even * 20 => Ok(Some(UTF_16LE)),
        [even, odd] if even >= odd * 20 => Ok(Some(UTF_16BE)),
        _ => Err(Error::WrongKind(Kind::Other)),
    }
}

/// Whether all of a file is UTF-8. One that is for its first letters and then is not is taken for UTF-8 that was broken: no other
/// encoding looks like it for long.
fn is_utf8<R: Read>(file: &mut R, chunk: &mut [u8], first: usize) -> Result<bool, Error> {
    let mut len = first;
    let mut letters = 0;
    loop {
        let bytes = chunk.get(..len).unwrap_or_default();
        let (good, broken) = match std::str::from_utf8(bytes) {
            Ok(_) => (len, false),
            Err(e) => (e.valid_up_to(), e.error_len().is_some()),
        };
        if letters < 16 {
            let good = bytes.get(..good).unwrap_or_default();
            letters += good.iter().filter(|b| **b >= 0xC2).take(16).count();
        }
        if broken {
            return Ok(letters >= 16);
        }
        // A letter cut in two at the end of the chunk goes to the front of the next.
        chunk.copy_within(good..len, 0);
        let rest = len - good;
        len = fill(file, chunk, rest)?;
        if len == rest {
            return Ok(rest == 0 || letters >= 16);
        }
    }
}

const BETWEEN: [u8; 4] = *b",;\t|";

/// What stands between the columns, by the first lines: what gives rows of the same length whose cells look like cells. A comma
/// where nothing does.
pub(super) fn delimiter(text: &str, quote: u8, whole: bool) -> u8 {
    let mut best = (0.0, b',');
    for between in BETWEEN {
        let score = score(text, between, quote, whole);
        if score > best.0 {
            best = (score, between);
        }
    }
    best.1
}

fn score(text: &str, between: u8, quote: u8, whole: bool) -> f64 {
    let bytes = text.as_bytes();
    let mut rows: Vec<u32> = Vec::new();
    let (mut cells, mut clean, mut all) = (1, 0.0, 0.0);
    let (mut from, mut at) = (0, 0);
    while rows.len() < 100 {
        // To the end of the cell that begins at `from`, past what is inside quotes.
        if at == from && bytes.get(at) == Some(&quote) {
            at += 1;
            while let Some(b) = bytes.get(at) {
                at += 1;
                if *b == quote {
                    if bytes.get(at) == Some(&quote) {
                        at += 1;
                    } else {
                        break;
                    }
                }
            }
        }
        while bytes
            .get(at)
            .is_some_and(|b| *b != between && !matches!(b, b'\n' | b'\r'))
        {
            at += 1;
        }
        let ends = bytes.get(at).copied();
        if ends.is_none() && !whole {
            break;
        }
        all += 1.0;
        clean += likely(bytes.get(from..at).unwrap_or_default(), quote);
        if ends == Some(between) {
            cells += 1;
        } else {
            if cells > 1 || at > from {
                rows.push(cells);
            }
            cells = 1;
        }
        at += 1;
        if ends == Some(b'\r') && bytes.get(at) == Some(&b'\n') {
            at += 1;
        }
        from = at;
        if ends.is_none() {
            break;
        }
    }
    let mut sorted = rows.clone();
    sorted.sort_unstable();
    let usual = sorted
        .chunk_by(|a, b| a == b)
        .max_by_key(|run| (run.len(), run.first().copied()))
        .map(|run| (f64::from(run.first().copied().unwrap_or(1)), run.len()));
    let Some((width, times)) = usual.filter(|(width, _)| *width > 1.0) else {
        return 0.0;
    };
    let same = times as f64 / rows.len() as f64;
    same * same * (clean / all) * (1.0 - 0.5 / width)
}

/// How much a cell looks like one: something else that could stand between columns is only at home in quotes, in a number
/// (1.234,5) or before a space (Lee, Ann).
fn likely(cell: &[u8], quote: u8) -> f64 {
    let cell = cell.trim_ascii();
    if cell.first() == Some(&quote) && cell.last() == Some(&quote) {
        return 1.0;
    }
    let number = !cell.is_empty()
        && cell
            .iter()
            .all(|b| b.is_ascii_digit() || matches!(b, b'.' | b',' | b'-' | b'+' | b'%' | b' '));
    if number {
        return 1.0;
    }
    let odd = cell
        .iter()
        .enumerate()
        .any(|(i, b)| BETWEEN.contains(b) && cell.get(i + 1) != Some(&b' '));
    if odd { 0.3 } else { 0.9 }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_stands_between_is_what_makes_even_rows() {
        for (text, is) in [
            ("a,b,c\n1,2,3\n", b','),
            ("a;b\n1,5;2,5\n3,5;4,5\n", b';'),
            ("name\tcity\nLee, Ann\tParis, FR\n", b'\t'),
            ("a|b|c\n1|x, y|3\n", b'|'),
            ("name;note\nAnn;\"a,b,c\"\nBob;\"d;e\"\n", b';'),
            ("only one column\nand nothing else\n", b','),
            ("Lee, Ann;1\nRoe, Bo;2\nPoe, Al, Jr;3\n", b';'),
            ("", b','),
            ("a;b;c", b';'),
        ] {
            let got = delimiter(text, b'"', true);
            assert_eq!(char::from(got), char::from(is), "{text}");
        }
    }
}
