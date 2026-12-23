use crate::picture::Size;
use std::ops::Range;

/// Words of marks that may be said in another language.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Words {
    /// Before the colon of a picture: `{{image:photo}}`.
    pub image: String,
    /// Behind the point, for the value itself: `{{total.number}}`.
    pub number: String,
}

impl Default for Words {
    fn default() -> Self {
        Self {
            image: "image".into(),
            number: "number".into(),
        }
    }
}

/// Lengths in Office files are counted in these: 914400 are an inch.
pub(crate) const MILLIMETRE: f64 = 36_000.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Act {
    Text,
    Each,
    If,
    Unless,
    End,
    Picture(Size),
}

impl Act {
    pub fn opens(self) -> bool {
        matches!(self, Self::Each | Self::If | Self::Unless)
    }
}

/// What stands between the braces.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Said {
    pub act: Act,
    pub path: Vec<String>,
    /// The text that was asked for: `{{?status=paid}}`.
    pub is: Option<String>,
}

/// A mark in a text; `said` is none where it is unfinished or no mark.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Spot {
    pub at: Range<usize>,
    pub said: Option<Said>,
}

const LONGEST: usize = 300;

/// All marks of a text, in order.
pub(crate) fn find(text: &str, words: &Words) -> Vec<Spot> {
    let mut all = Vec::new();
    let mut from = 0;
    while let Some(open) = text.get(from..).and_then(|t| t.find("{{")) {
        // Of three braces the last two begin the mark.
        let extra = text
            .get(from + open + 2..)
            .map_or(0, |t| t.len() - t.trim_start_matches('{').len());
        let at = from + open + extra;
        let inside = text.get(at + 2..).unwrap_or_default();
        // No mark is longer: what is behind that need not be looked at for each beginning.
        let inside = inside.get(..edge(inside, LONGEST + 2)).unwrap_or(inside);
        let end = inside.find("}}");
        // Another one begins before this one ends.
        let next = inside.find("{{").unwrap_or(usize::MAX);
        match end.filter(|e| *e < next) {
            Some(end) => {
                let to = at + 2 + end + 2;
                all.push(Spot {
                    at: at..to,
                    said: inside.get(..end).and_then(|s| parse(s, words)),
                });
                from = to;
            }
            None => {
                let shown: usize = inside
                    .chars()
                    .take_while(|c| *c != '\n' && *c != '{')
                    .take(30)
                    .map(char::len_utf8)
                    .sum();
                all.push(Spot {
                    at: at..at + 2 + shown,
                    said: None,
                });
                from = at + 2;
            }
        }
    }
    all
}

/// The last place up to `most` that does not cut a letter.
fn edge(text: &str, most: usize) -> usize {
    let whole = |at: &usize| text.is_char_boundary(*at);
    (0..=most.min(text.len())).rev().find(whole).unwrap_or(0)
}

fn parse(text: &str, words: &Words) -> Option<Said> {
    let text = text.trim();
    for (signs, act) in [
        (["#", "＃"], Act::Each),
        (["?", "？"], Act::If),
        (["^", "……"], Act::Unless),
        (["/", "／"], Act::End),
    ] {
        if let Some(name) = signs.iter().find_map(|s| text.strip_prefix(s)) {
            // The end may say it again or not.
            let asks = matches!(act, Act::If | Act::Unless | Act::End);
            let (name, is) = match name.split_once(['=', '＝']) {
                Some((name, is)) if asks => (name, Some(is.trim().to_owned())),
                _ => (name, None),
            };
            return Some(Said {
                act,
                path: path(name)?,
                is,
            });
        }
    }
    let picture = text
        .strip_prefix(words.image.as_str())
        .map(str::trim_start)
        .and_then(|t| t.strip_prefix(':').or_else(|| t.strip_prefix('：')));
    if let Some(rest) = picture {
        let (name, size) = size(rest)?;
        return Some(Said {
            act: Act::Picture(size),
            path: path(name)?,
            is: None,
        });
    }
    Some(Said {
        act: Act::Text,
        path: path(text)?,
        is: None,
    })
}

fn path(name: &str) -> Option<Vec<String>> {
    let steps: Vec<String> = name
        .split(['.', '。'])
        .map(|s| s.trim().to_owned())
        .collect();
    let named = |s: &String| {
        !s.is_empty()
            && !s.chars().any(|c| {
                c.is_control()
                    || matches!(
                        c,
                        '{' | '}' | '#' | '?' | '^' | '/' | ':' | '＃' | '？' | '：' | '／'
                    )
            })
    };
    steps.iter().all(named).then_some(steps)
}

/// The name of a picture and the size behind it: `photo 30mm`, `photo 3cm x 20mm`.
fn size(text: &str) -> Option<(&str, Size)> {
    let text = text.trim();
    let none = Some((text, Size::default()));
    let Some((before, last)) = length(text) else {
        return none;
    };
    let shorter = before.trim_end();
    let crossed = shorter
        .strip_suffix(['x', 'X', '×', '*'])
        .and_then(|t| length(t.trim_end()));
    let (name, width, height) = match crossed {
        Some((name, width)) => (name, width, Some(last)),
        None => (before, last, None),
    };
    // Without a space it is part of the name.
    if !name.ends_with(char::is_whitespace) {
        return none;
    }
    let good = |mm: f64| (1.0..=2000.0).contains(&mm);
    if !good(width) || !height.is_none_or(good) {
        return None;
    }
    let units = |mm: f64| (mm * MILLIMETRE) as u32;
    Some((
        name.trim_end(),
        Size {
            width: Some(units(width)),
            height: height.map(units),
        },
    ))
}

/// Takes a length off the end of a text, in millimetres.
fn length(text: &str) -> Option<(&str, f64)> {
    let (rest, unit) = match text.strip_suffix("mm") {
        Some(rest) => (rest, 1.0),
        None => (text.strip_suffix("cm")?, 10.0),
    };
    let rest = rest.trim_end();
    let before = rest.trim_end_matches(|c: char| c.is_ascii_digit() || c == '.');
    let number: f64 = rest.get(before.len()..)?.parse().ok()?;
    Some((before, number * unit))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn say(text: &str, words: &Words) -> Vec<String> {
        find(text, words)
            .into_iter()
            .map(|s| {
                let is = s.said.map_or("none".to_owned(), |s| {
                    let is = s.is.map_or(String::new(), |i| format!(" is {i}"));
                    format!("{:?} {}{is}", s.act, s.path.join("|"))
                });
                format!("{} = {is}", text.get(s.at).unwrap())
            })
            .collect()
    }

    #[test]
    fn marks_are_found_in_a_text() {
        let words = Words::default();
        for (text, is) in [
            ("a {{b}} c", &["{{b}} = Text b"][..]),
            ("{{ b . c }}", &["{{ b . c }} = Text b|c"]),
            ("{{客户。城市}}", &["{{客户。城市}} = Text 客户|城市"]),
            ("{{first name}}", &["{{first name}} = Text first name"]),
            (
                "{{#a}}{{？b}}{{^c}}{{／a}}",
                &[
                    "{{#a}} = Each a",
                    "{{？b}} = If b",
                    "{{^c}} = Unless c",
                    "{{／a}} = End a",
                ],
            ),
            (
                "{{?a.b = not paid }}{{/a.b=not paid}}{{^c＝}}",
                &[
                    "{{?a.b = not paid }} = If a|b is not paid",
                    "{{/a.b=not paid}} = End a|b is not paid",
                    "{{^c＝}} = Unless c is ",
                ],
            ),
            ("{{{b}}}", &["{{b}} = Text b"]),
            ("{ {b}}", &[]),
            ("{{b}", &["{{b} = none"]),
            ("{{b {{c}}", &["{{b  = none", "{{c}} = Text c"]),
            (
                "{{}} {{a:b}} {{a..b}}",
                &["{{}} = none", "{{a:b}} = none", "{{a..b}} = none"],
            ),
            ("{{a\nb}}", &["{{a\nb}} = none"]),
            ("{{imagery}}", &["{{imagery}} = Text imagery"]),
        ] {
            assert_eq!(say(text, &words), is, "{text}");
        }
        let words = Words {
            image: "图".into(),
            number: "数".into(),
        };
        assert_eq!(
            say("{{图：照片 3cm}}", &words),
            ["{{图：照片 3cm}} = Picture(Size { width: Some(1080000), height: None }) 照片"]
        );
    }

    #[test]
    fn pictures_say_their_size() {
        let mm = |n: f64| Some((n * MILLIMETRE) as u32);
        for (text, name, width, height) in [
            ("photo", "photo", None, None),
            ("photo 30mm", "photo", mm(30.0), None),
            (" photo 3 cm × 12.5mm ", "photo", mm(30.0), mm(12.5)),
            ("photo 30mm x 20mm", "photo", mm(30.0), mm(20.0)),
            ("photo30mm", "photo30mm", None, None),
        ] {
            assert_eq!(size(text), Some((name, Size { width, height })), "{text}");
        }
        assert_eq!(size("photo 0mm"), None);
        assert_eq!(size("photo 5000mm"), None);
    }
}
