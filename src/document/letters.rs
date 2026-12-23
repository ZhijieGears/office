//! Numbers as lists count, and the signs of typefaces that have pictures instead of letters.

/// A number in one of the ways Word counts (ISO/IEC 29500-1 17.18.59). What is not known here is given in digits.
pub(super) fn count(n: u32, format: &str) -> String {
    let nth = |all: &str| {
        let all: Vec<char> = all.chars().collect();
        let at = (n as usize).checked_sub(1)?;
        all.get(at % all.len().max(1)).map(char::to_string)
    };
    let known = match format {
        "none" => Some(String::new()),
        "decimalZero" => Some(format!("{n:02}")),
        "upperRoman" => Some(roman(n)),
        "lowerRoman" => Some(roman(n).to_lowercase()),
        "upperLetter" => Some(alphabet(n)),
        "lowerLetter" => Some(alphabet(n).to_lowercase()),
        "ordinal" => Some(format!("{n}{}", ending(n))),
        "decimalFullWidth" | "decimalFullWidth2" => {
            let wide = |c: char| char::from_u32(u32::from(c) + 0xFEE0).unwrap_or(c);
            Some(n.to_string().chars().map(wide).collect())
        }
        "decimalEnclosedCircle" | "decimalEnclosedCircleChinese" => match n {
            1..=20 => char::from_u32(0x2460 + n - 1).map(String::from),
            21..=35 => char::from_u32(0x3251 + n - 21).map(String::from),
            36..=50 => char::from_u32(0x32B1 + n - 36).map(String::from),
            _ => None,
        },
        "decimalEnclosedParen" => Some(format!("({n})")),
        "decimalEnclosedFullstop" => Some(format!("{n}.")),
        "chineseCounting"
        | "chineseCountingThousand"
        | "japaneseCounting"
        | "taiwaneseCounting"
        | "taiwaneseCountingThousand" => {
            Some(chinese(n, "〇一二三四五六七八九", "十百千万", false))
        }
        "chineseLegalSimplified" => Some(chinese(n, "零壹贰叁肆伍陆柒捌玖", "拾佰仟万", true)),
        "ideographLegalTraditional" | "japaneseLegal" => {
            Some(chinese(n, "零壹貳參肆伍陸柒捌玖", "拾佰仟萬", true))
        }
        "ideographDigital" | "japaneseDigitalTenThousand" | "taiwaneseDigital" => {
            let digits: Vec<char> = "〇一二三四五六七八九".chars().collect();
            let digit = |b: u8| digits.get(usize::from(b - b'0')).copied();
            Some(n.to_string().bytes().filter_map(digit).collect())
        }
        "ideographTraditional" => nth("甲乙丙丁戊己庚辛壬癸"),
        "ideographZodiac" => nth("子丑寅卯辰巳午未申酉戌亥"),
        "ganada" => nth("가나다라마바사아자차카타파하"),
        "aiueo" | "aiueoFullWidth" => nth(
            "アイウエオカキクケコサシスセソタチツテトナニヌネノハヒフヘホマミムメモヤユヨラリルレロワヲン",
        ),
        "iroha" | "irohaFullWidth" => nth(
            "イロハニホヘトチリヌルヲワカヨタレソツネナラムウヰノオクヤマケフコエテアサキユメミシヱヒモセスン",
        ),
        "russianLower" => nth("абвгдежзиклмнопрстуфхцчшщэюя"),
        "russianUpper" => nth("АБВГДЕЖЗИКЛМНОПРСТУФХЦЧШЩЭЮЯ"),
        "arabicAlpha" => nth("أبتثجحخدذرزسشصضطظعغفقكلمنهوي"),
        "arabicAbjad" => nth("أبجدهوزحطيكلمنسعفصقرشتثخذضظغ"),
        "hebrew2" => nth("אבגדהוזחטיכלמנסעפצקרשת"),
        _ => None,
    };
    known.unwrap_or_else(|| n.to_string())
}

fn roman(mut n: u32) -> String {
    if n == 0 || n > 32_767 {
        return n.to_string();
    }
    let mut out = String::new();
    for (value, letters) in [
        (1000, "M"),
        (900, "CM"),
        (500, "D"),
        (400, "CD"),
        (100, "C"),
        (90, "XC"),
        (50, "L"),
        (40, "XL"),
        (10, "X"),
        (9, "IX"),
        (5, "V"),
        (4, "IV"),
        (1, "I"),
    ] {
        while n >= value {
            out.push_str(letters);
            n -= value;
        }
    }
    out
}

/// A to Z, then AA, BB: not as columns of a sheet are counted.
fn alphabet(n: u32) -> String {
    let Some(at) = n.checked_sub(1).filter(|n| *n < 780) else {
        return n.to_string();
    };
    let letter = char::from(b'A' + (at % 26) as u8);
    std::iter::repeat_n(letter, at as usize / 26 + 1).collect()
}

fn ending(n: u32) -> &'static str {
    match (n % 100, n % 10) {
        (11..=13, _) => "th",
        (_, 1) => "st",
        (_, 2) => "nd",
        (_, 3) => "rd",
        _ => "th",
    }
}

/// Below a hundred thousand: 二十一, 一百〇五.
fn chinese(n: u32, digits: &str, units: &str, legal: bool) -> String {
    let digits: Vec<char> = digits.chars().collect();
    let units: Vec<char> = units.chars().collect();
    if n == 0 || n > 99_999 {
        return n.to_string();
    }
    let mut out = String::new();
    let mut gap = false;
    for power in (0..5).rev() {
        let digit = n / 10_u32.pow(power) % 10;
        if digit == 0 {
            gap = !out.is_empty();
            continue;
        }
        if std::mem::take(&mut gap) {
            out.extend(digits.first());
        }
        // Ten to nineteen are said without the one, but not on cheques.
        if !(power == 1 && digit == 1 && out.is_empty() && !legal) {
            out.extend(digits.get(digit as usize));
        }
        if let Some(unit) = (power as usize).checked_sub(1) {
            out.extend(units.get(unit));
        }
    }
    out
}

/// A sign of Symbol, Wingdings or Wingdings 2 as the letter that looks like it. None for one that is not known.
pub(super) fn sign(c: char, font: &str) -> Option<char> {
    let n = u32::from(c);
    // Office keeps them in a range of their own.
    let n = if (0xF000..=0xF0FF).contains(&n) {
        n - 0xF000
    } else {
        n
    };
    let font = font.to_ascii_lowercase();
    let find = |all: &[(u32, char)]| all.iter().find(|(k, _)| *k == n).map(|(_, c)| *c);
    if font == "wingdings" {
        return find(&[
            (0x6C, '●'),
            (0x6E, '■'),
            (0x6F, '□'),
            (0x71, '❑'),
            (0x72, '❒'),
            (0x76, '❖'),
            (0x9F, '•'),
            (0xA7, '▪'),
            (0xA8, '☐'),
            (0xB7, '•'),
            (0xD8, '➢'),
            (0xDF, '←'),
            (0xE0, '→'),
            (0xE8, '➔'),
            (0xF0, '⇨'),
            (0xFB, '✗'),
            (0xFC, '✓'),
            (0xFD, '☒'),
            (0xFE, '☑'),
        ]);
    }
    if font == "wingdings 2" {
        return find(&[
            (0x4F, '✗'),
            (0x50, '✓'),
            (0x51, '☒'),
            (0x52, '☑'),
            (0x53, '☒'),
            (0x97, '●'),
            (0xA3, '☐'),
        ]);
    }
    if font != "symbol" {
        return None;
    }
    const GREEK: &str = "ΑΒΧΔΕΦΓΗΙϑΚΛΜΝΟΠΘΡΣΤΥςΩΞΨΖ";
    const SMALL: &str = "αβχδεφγηιϕκλμνοπθρστυϖωξψζ";
    match n {
        0x41..=0x5A => GREEK.chars().nth(n as usize - 0x41),
        0x61..=0x7A => SMALL.chars().nth(n as usize - 0x61),
        _ => find(&[
            (0xA3, '≤'),
            (0xA5, '∞'),
            (0xAB, '↔'),
            (0xAC, '←'),
            (0xAE, '→'),
            (0xB0, '°'),
            (0xB1, '±'),
            (0xB3, '≥'),
            (0xB4, '×'),
            (0xB7, '•'),
            (0xB8, '÷'),
            (0xB9, '≠'),
            (0xBB, '≈'),
            (0xD6, '√'),
            (0xD7, '⋅'),
            (0xE5, '∑'),
            (0xF2, '∫'),
        ])
        .or_else(|| char::from_u32(n).filter(|_| (0x20..0x7F).contains(&n))),
    }
}

/// What a list shows in front of its items, where that is no number.
pub(super) fn bullet(text: &str, font: &str) -> String {
    let shown = |c: char| match c {
        // Courier's o is meant as a ring.
        'o' if font.to_ascii_lowercase().starts_with("courier") => '◦',
        '\u{F000}'..='\u{F0FF}' => sign(c, font).unwrap_or('•'),
        c if font.to_ascii_lowercase().starts_with("wingdings") || font == "Symbol" => {
            sign(c, font).unwrap_or('•')
        }
        c => c,
    };
    text.trim().chars().map(shown).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_are_counted_as_word_does() {
        for (n, format, is) in [
            (4, "decimal", "4"),
            (4, "decimalZero", "04"),
            (1994, "upperRoman", "MCMXCIV"),
            (9, "lowerRoman", "ix"),
            (27, "lowerLetter", "aa"),
            (28, "upperLetter", "BB"),
            (12, "ordinal", "12th"),
            (23, "ordinal", "23rd"),
            (21, "decimalEnclosedCircle", "㉑"),
            (12, "chineseCounting", "十二"),
            (20, "chineseCountingThousand", "二十"),
            (105, "japaneseCounting", "一百〇五"),
            (1010, "chineseCountingThousand", "一千〇一十"),
            (15, "chineseLegalSimplified", "壹拾伍"),
            (30, "ideographDigital", "三〇"),
            (2, "ideographTraditional", "乙"),
            (3, "nobody knows", "3"),
            (3, "none", ""),
        ] {
            assert_eq!(count(n, format), is, "{n} {format}");
        }
    }

    #[test]
    fn signs_are_letters_that_look_like_them() {
        assert_eq!(sign('\u{F0FE}', "Wingdings"), Some('☑'));
        assert_eq!(sign('\u{F06D}', "Symbol"), Some('μ'));
        assert_eq!(sign('\u{F0B7}', "Symbol"), Some('•'));
        assert_eq!(sign('\u{F001}', "Wingdings"), None);
        assert_eq!(bullet("\u{F0B7}", "Symbol"), "•");
        assert_eq!(bullet("o", "Courier New"), "◦");
        assert_eq!(bullet("–", "Arial"), "–");
    }
}
