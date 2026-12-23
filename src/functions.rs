//! Functions newer than the format: a workbook keeps them under longer names than people see ([MS-XLSX] 2.2.2). A name without that is
//! one no program knows.

use std::borrow::Cow;

/// Those since Excel 2010.
#[rustfmt::skip]
const NEWER: [&str; 163] = [
    "ACOT", "ACOTH", "AGGREGATE", "ANCHORARRAY", "ARABIC", "ARRAYTOTEXT", "BASE", "BETA.DIST", "BETA.INV", "BINOM.DIST",
    "BINOM.DIST.RANGE", "BINOM.INV", "BITAND", "BITLSHIFT", "BITOR", "BITRSHIFT", "BITXOR", "BYCOL", "BYROW", "CEILING.MATH",
    "CEILING.PRECISE", "CHISQ.DIST", "CHISQ.DIST.RT", "CHISQ.INV", "CHISQ.INV.RT", "CHISQ.TEST", "CHOOSECOLS", "CHOOSEROWS",
    "COMBINA", "CONCAT", "CONFIDENCE.NORM", "CONFIDENCE.T", "COT", "COTH", "COVARIANCE.P", "COVARIANCE.S", "CSC", "CSCH", "DAYS",
    "DECIMAL", "DETECTLANGUAGE", "DROP", "ERF.PRECISE", "ERFC.PRECISE", "EXPAND", "EXPON.DIST", "F.DIST", "F.DIST.RT", "F.INV",
    "F.INV.RT", "F.TEST", "FILTERXML", "FLOOR.MATH", "FLOOR.PRECISE", "FORECAST.ETS", "FORECAST.ETS.CONFINT",
    "FORECAST.ETS.SEASONALITY", "FORECAST.ETS.STAT", "FORECAST.LINEAR", "FORMULATEXT", "GAMMA", "GAMMA.DIST", "GAMMA.INV",
    "GAMMALN.PRECISE", "GAUSS", "GROUPBY", "HSTACK", "HYPGEOM.DIST", "IFNA", "IFS", "IMAGE", "IMCOSH", "IMCOT", "IMCSC", "IMCSCH",
    "IMSEC", "IMSECH", "IMSINH", "IMTAN", "ISFORMULA", "ISOMITTED", "ISOWEEKNUM", "LAMBDA", "LET", "LOGNORM.DIST", "LOGNORM.INV",
    "MAKEARRAY", "MAP", "MAXIFS", "MINIFS", "MODE.MULT", "MODE.SNGL", "MUNIT", "NEGBINOM.DIST", "NORM.DIST", "NORM.INV",
    "NORM.S.DIST", "NORM.S.INV", "NUMBERVALUE", "PDURATION", "PERCENTILE.EXC", "PERCENTILE.INC", "PERCENTOF", "PERCENTRANK.EXC",
    "PERCENTRANK.INC", "PERMUTATIONA", "PHI", "PIVOTBY", "POISSON.DIST", "QUARTILE.EXC", "QUARTILE.INC", "QUERYSTRING", "RANDARRAY",
    "RANK.AVG", "RANK.EQ", "REDUCE", "REGEXEXTRACT", "REGEXREPLACE", "REGEXTEST", "RRI", "SCAN", "SEC", "SECH", "SEQUENCE", "SHEET",
    "SHEETS", "SINGLE", "SKEW.P", "SORTBY", "STDEV.P", "STDEV.S", "STOCKHISTORY", "SWITCH", "T.DIST", "T.DIST.2T", "T.DIST.RT",
    "T.INV", "T.INV.2T", "T.TEST", "TAKE", "TEXTAFTER", "TEXTBEFORE", "TEXTJOIN", "TEXTSPLIT", "TOCOL", "TOROW", "TRANSLATE",
    "TRIMRANGE", "UNICHAR", "UNICODE", "UNIQUE", "VALUETOTEXT", "VAR.P", "VAR.S", "VSTACK", "WEBSERVICE", "WEIBULL.DIST",
    "WRAPCOLS", "WRAPROWS", "XLOOKUP", "XMATCH", "XOR", "Z.TEST",
];
/// Two that older programs had as something else.
const SHEETS: [&str; 2] = ["FILTER", "SORT"];

/// A stretch of a formula, from one byte to another.
#[derive(Clone, Copy)]
struct Word {
    from: usize,
    to: usize,
    /// A bracket opens right behind it.
    called: bool,
}

/// A bracket that is open: what stands before it, and its arguments so far, by the words and bytes they begin at.
struct Open {
    names: Names,
    words: usize,
    arguments: Vec<(usize, usize)>,
}

/// Which arguments of a function are names it gives.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Names {
    None,
    /// Every other one: LET.
    Other,
    /// All but the last: LAMBDA.
    But,
}

/// A formula as a workbook keeps it. What is written so already stays.
pub(crate) fn kept(formula: &str) -> Cow<'_, str> {
    let bytes = formula.as_bytes();
    let mut words: Vec<Word> = Vec::new();
    let mut open: Vec<Open> = Vec::new();
    // Words that are names a function gives itself.
    let mut own: Vec<bool> = Vec::new();
    let mut newer = false;
    let mut at = 0;
    while let Some(b) = bytes.get(at) {
        match b {
            b'"' | b'\'' => {
                // A quote within is written twice, which is one ending and one beginning.
                let rest = bytes.get(at + 1..).unwrap_or_default();
                at += memchr::memchr(*b, rest).map_or(rest.len() + 1, |n| n + 2);
            }
            // The columns of a table; not a parameter that may be left out.
            b'[' if open
                .last()
                .is_none_or(|o| o.names != Names::But || !may_miss(bytes, at)) =>
            {
                let mut deep = 0;
                while let Some(b) = bytes.get(at) {
                    match b {
                        b'\'' => at += 1,
                        b'[' => deep += 1,
                        b']' => deep -= 1,
                        _ => {}
                    }
                    at += 1;
                    if deep == 0 {
                        break;
                    }
                }
            }
            b'(' => {
                let before = words.last().filter(|w| w.called && w.to == at);
                let name = before.and_then(|w| formula.get(w.from..w.to));
                let name = name.map(|n| n.strip_prefix("_xlfn.").unwrap_or(n));
                let is = |f: &str| name.is_some_and(|n| n.eq_ignore_ascii_case(f));
                open.push(Open {
                    names: if is("LET") {
                        Names::Other
                    } else if is("LAMBDA") {
                        Names::But
                    } else {
                        Names::None
                    },
                    words: words.len(),
                    arguments: vec![(words.len(), at + 1)],
                });
                at += 1;
            }
            b',' => {
                if let Some(open) = open.last_mut() {
                    open.arguments.push((words.len(), at + 1));
                }
                at += 1;
            }
            b')' => {
                if let Some(open) = open.pop() {
                    own.resize(words.len(), false);
                    names(formula, &open, at, &words, &mut own);
                }
                at += 1;
            }
            b'A'..=b'Z' | b'a'..=b'z' | b'_' | b'\\' | 0x80.. => {
                let from = at;
                let part = |b: &u8| {
                    b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b'\\' | b'?' | 0x80..)
                };
                while bytes.get(at).is_some_and(part) {
                    at += 1;
                }
                let called = bytes.get(at) == Some(&b'(');
                // One of a sheet or of another workbook is somebody's own.
                let of = from.checked_sub(1).and_then(|n| bytes.get(n)) == Some(&b'!');
                if !of {
                    let word = Word {
                        from,
                        to: at,
                        called,
                    };
                    newer |= called && before(formula, word).is_some();
                    words.push(word);
                }
            }
            b'0'..=b'9' => {
                // Letters behind digits belong to a number, or a name.
                while bytes
                    .get(at)
                    .is_some_and(|b| b.is_ascii_alphanumeric() || *b == b'.')
                {
                    at += 1;
                }
            }
            _ => at += 1,
        }
    }
    if !newer && !own.contains(&true) {
        return Cow::Borrowed(formula);
    }
    own.resize(words.len(), false);
    let mut out = String::with_capacity(formula.len() + 64);
    let mut copied = 0;
    for (word, own) in words.iter().zip(own) {
        let more = if own {
            Some("_xlpm.")
        } else {
            before(formula, *word).filter(|_| word.called)
        };
        if let Some(more) = more {
            out.push_str(formula.get(copied..word.from).unwrap_or_default());
            out.push_str(more);
            copied = word.from;
        }
    }
    out.push_str(formula.get(copied..).unwrap_or_default());
    Cow::Owned(out)
}

/// Whether a bracket is around an argument as a whole, as `[x]` in `LAMBDA(a,[x],a+x)`.
fn may_miss(formula: &[u8], at: usize) -> bool {
    let (before, behind) = formula.split_at_checked(at).unwrap_or_default();
    let end = memchr::memchr(b']', behind).map_or(behind.len(), |n| n + 1);
    let behind = behind.get(end..).unwrap_or_default().trim_ascii_start();
    matches!(before.trim_ascii_end().last(), Some(b'(' | b',')) && behind.starts_with(b",")
}

/// What has to stand before the name of a function.
fn before(formula: &str, word: Word) -> Option<&'static str> {
    let name = formula.get(word.from..word.to)?;
    if name.len() > 24 || !name.is_ascii() {
        return None;
    }
    let name = name.to_ascii_uppercase();
    if NEWER.binary_search(&name.as_str()).is_ok() {
        Some("_xlfn.")
    } else if SHEETS.contains(&name.as_str()) {
        Some("_xlfn._xlws.")
    } else {
        None
    }
}

/// Marks the names a function gives, wherever they stand in it.
fn names(formula: &str, open: &Open, end: usize, words: &[Word], own: &mut [bool]) {
    let last = open.arguments.len() - 1;
    let mut given: Vec<&str> = Vec::new();
    for (n, (first, from)) in open.arguments.iter().enumerate().take(last) {
        let is = match open.names {
            Names::None => return,
            Names::Other => n % 2 == 0,
            Names::But => true,
        };
        let to = open.arguments.get(n + 1).map_or(end, |(_, at)| at - 1);
        let text = formula.get(*from..to).unwrap_or_default().trim();
        let text = text
            .strip_prefix('[')
            .and_then(|t| t.strip_suffix(']'))
            .unwrap_or(text);
        let word = words.get(*first).and_then(|w| formula.get(w.from..w.to));
        if let Some(word) = word.filter(|w| is && *w == text && !w.starts_with("_xlpm.")) {
            given.push(word);
        }
    }
    if given.is_empty() {
        return;
    }
    for (word, own) in words.iter().zip(own).skip(open.words) {
        let name = formula.get(word.from..word.to).unwrap_or_default();
        *own |= given
            .iter()
            .any(|g| g.to_lowercase() == name.to_lowercase());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn newer_functions_get_the_names_a_workbook_keeps() {
        assert!(NEWER.is_sorted());
        for (seen, is) in [
            ("SUM(A1:A9)*2", "SUM(A1:A9)*2"),
            ("xlookup(A2,B:B,C:C)", "_xlfn.xlookup(A2,B:B,C:C)"),
            (
                "IF(A1,STDEV.S(B1:B3),IFS(A1>1,2))",
                "IF(A1,_xlfn.STDEV.S(B1:B3),_xlfn.IFS(A1>1,2))",
            ),
            (
                "SORT(FILTER(A1:B9,B1:B9>1))",
                "_xlfn._xlws.SORT(_xlfn._xlws.FILTER(A1:B9,B1:B9>1))",
            ),
            // Written so already.
            ("_xlfn.XLOOKUP(1,A:A,B:B)", "_xlfn.XLOOKUP(1,A:A,B:B)"),
            ("_xlfn._xlws.SORT(A1:A9)", "_xlfn._xlws.SORT(A1:A9)"),
            // In a text, the name of a sheet, a table and a name of somebody else.
            (
                "\"IFS(1)\"&'IFS(a)'!A1&T[SORT(x)]",
                "\"IFS(1)\"&'IFS(a)'!A1&T[SORT(x)]",
            ),
            ("\"a\"\"IFS(\"&IFNA(A1,1)", "\"a\"\"IFS(\"&_xlfn.IFNA(A1,1)"),
            (
                "MYIFS(1)+IFS+Sheet1!SORT(1)+DAYS",
                "MYIFS(1)+IFS+Sheet1!SORT(1)+DAYS",
            ),
            (
                "LET(x,A1,y,x+1,x*y)",
                "_xlfn.LET(_xlpm.x,A1,_xlpm.y,_xlpm.x+1,_xlpm.x*_xlpm.y)",
            ),
            (
                "MAP(A1:A3,LAMBDA(a,LET( b , a*2 ,b&\"b\")))&b",
                "_xlfn.MAP(A1:A3,_xlfn.LAMBDA(_xlpm.a,_xlfn.LET( _xlpm.b , _xlpm.a*2 ,_xlpm.b&\"b\")))&b",
            ),
            (
                "LAMBDA([x],y,x+Y)(1,2)",
                "_xlfn.LAMBDA([_xlpm.x],_xlpm.y,_xlpm.x+_xlpm.Y)(1,2)",
            ),
            (
                "LET(f,LAMBDA(z,z+1),f(3))",
                "_xlfn.LET(_xlpm.f,_xlfn.LAMBDA(_xlpm.z,_xlpm.z+1),_xlpm.f(3))",
            ),
            (
                "_xlfn.LET(_xlpm.x,1,_xlpm.x+1)",
                "_xlfn.LET(_xlpm.x,1,_xlpm.x+1)",
            ),
            ("IFS(", "_xlfn.IFS("),
            ("'open", "'open"),
        ] {
            assert_eq!(kept(seen), is);
        }
    }
}
