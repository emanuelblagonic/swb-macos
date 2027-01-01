//! The predefined counter styles, as tables and algorithms.
//!
//! The styles of CSS Counter Styles 3, sections 6 and 7
//! (<https://www.w3.org/TR/css-counter-styles-3/#predefined-counters>,
//! <https://www.w3.org/TR/css-counter-styles-3/#complex-predefined-counters>), and
//! those of the Ready-made Counter Styles note that Chrome 159 knows
//! (<https://www.w3.org/TR/predefined-counter-styles/>). Chrome does not know that
//! note's other styles (`binary`, `lower-norwegian`, ...): a page that uses one of
//! them defines it.
//!
//! Where the texts of the specification and of Chrome differ, they are Chrome's: the
//! Chinese and Korean styles go on above 9999, `hebrew` has a zero and reaches
//! 999 999, `armenian` goes on above 9999 with a circumflex on the letters, and
//! `square` is U+25A0. `tests/data/counter-styles.txt` has Chrome's texts of every style.

use super::{Digits, MAX_SYMBOLS, alphabetic, numeric};

/// A predefined style: how it makes a text and what its descriptors are.
#[derive(Debug, PartialEq)]
pub(super) struct Predefined {
    pub(super) algorithm: Algorithm,
    /// The values that the style has a text for. The others get that of `fallback`.
    pub(super) range: (i32, i32),
    /// The text before a negative value.
    pub(super) negative: &'static str,
    /// The number of characters that `0` fills a text to.
    pub(super) pad: u32,
    pub(super) suffix: &'static str,
    pub(super) fallback: &'static str,
}

/// How a predefined style makes the text of a value that is not negative.
#[derive(Debug, PartialEq)]
pub(super) enum Algorithm {
    /// The same text for every value.
    Symbol(&'static str),
    /// The digits of a positional system.
    Numeric(&'static str),
    /// Letters, and after the last one two letters.
    Alphabetic(&'static str),
    /// One symbol for each value from 1 on.
    Fixed(&'static str),
    Roman {
        upper: bool,
    },
    /// Letters for 1 to 9, 10 to 90 and so on. With `circumflex`, letters with one
    /// count ten thousands.
    Letters {
        letters: &'static str,
        circumflex: bool,
    },
    Hebrew,
    Ethiopic,
    EastAsian(&'static EastAsian),
}

/// The words of a Chinese, Japanese or Korean style.
#[derive(Debug, PartialEq)]
pub(super) struct EastAsian {
    /// The digits 0 to 9.
    digits: &'static str,
    /// Ten, hundred, thousand.
    units: &'static str,
    /// Ten thousand and a hundred million; empty for a style that ends at 9999.
    groups: &'static str,
    /// The word between two groups.
    space: &'static str,
    /// True if a zero is read between two other digits.
    zeros: bool,
    one: One,
}

/// Where a style writes the digit 1.
#[derive(Debug, PartialEq, Eq)]
enum One {
    /// Everywhere.
    Always,
    /// Not before the ten of a group of 10 to 19.
    NotInTeens,
    /// Only as the last digit of the number.
    Last,
}

const fn style(algorithm: Algorithm, range: (i32, i32), suffix: &'static str) -> Predefined {
    Predefined {
        algorithm,
        range,
        negative: "-",
        pad: 0,
        suffix,
        fallback: "decimal",
    }
}

/// A style with the digits `digits`.
const fn digits(digits: &'static str) -> Predefined {
    style(Algorithm::Numeric(digits), ALL, ". ")
}

/// A style that counts with the letters `letters`.
const fn letters(letters: &'static str) -> Predefined {
    style(Algorithm::Alphabetic(letters), FROM_ONE, ". ")
}

/// A style with the digits `digits` that has no negative values.
const fn from_zero(digits: &'static str) -> Predefined {
    style(Algorithm::Numeric(digits), (0, i32::MAX), ". ")
}

const fn kana(letters: &'static str) -> Predefined {
    style(Algorithm::Alphabetic(letters), FROM_ONE, "、")
}

const fn ethiopic(letters: &'static str) -> Predefined {
    style(Algorithm::Alphabetic(letters), FROM_ONE, "፦")
}

/// The names of a cycle of years or hours.
const fn branches(names: &'static str) -> Predefined {
    Predefined {
        fallback: "cjk-decimal",
        ..style(Algorithm::Fixed(names), FROM_ONE, "、")
    }
}

const fn symbol(symbol: &'static str) -> Predefined {
    style(Algorithm::Symbol(symbol), ALL, " ")
}

const fn roman(upper: bool) -> Predefined {
    style(Algorithm::Roman { upper }, (1, 3999), ". ")
}

const fn armenian(letters: &'static str) -> Predefined {
    let algorithm = Algorithm::Letters {
        letters,
        circumflex: true,
    };
    style(algorithm, (1, 99_999_999), ". ")
}

/// A Chinese style: it has a text for every value.
const fn chinese(words: &'static EastAsian, negative: &'static str) -> Predefined {
    Predefined {
        negative,
        ..style(Algorithm::EastAsian(words), ALL, "、")
    }
}

const fn japanese(words: &'static EastAsian) -> Predefined {
    Predefined {
        negative: "マイナス",
        fallback: "cjk-decimal",
        ..style(Algorithm::EastAsian(words), (-9999, 9999), "、")
    }
}

const fn korean(words: &'static EastAsian) -> Predefined {
    Predefined {
        negative: "마이너스 ",
        ..style(Algorithm::EastAsian(words), ALL, ", ")
    }
}

const ALL: (i32, i32) = (i32::MIN, i32::MAX);
const FROM_ONE: (i32, i32) = (1, i32::MAX);

const LATIN_LOWER: &str = "abcdefghijklmnopqrstuvwxyz";
const LATIN_UPPER: &str = "ABCDEFGHIJKLMNOPQRSTUVWXYZ";
const ARMENIAN_UPPER: &str = "ԱԲԳԴԵԶԷԸԹԺԻԼԽԾԿՀՁՂՃՄՅՆՇՈՉՊՋՌՍՎՏՐՑՒՓՔ";
const ARMENIAN_LOWER: &str = "աբգդեզէըթժիլխծկհձղճմյնշոչպջռսվտրցւփք";

const SIMPLIFIED: EastAsian = EastAsian {
    digits: "零一二三四五六七八九",
    units: "十百千",
    groups: "万亿",
    space: "",
    zeros: true,
    one: One::NotInTeens,
};
const SIMPLIFIED_FORMAL: EastAsian = EastAsian {
    digits: "零壹贰叁肆伍陆柒捌玖",
    units: "拾佰仟",
    one: One::Always,
    ..SIMPLIFIED
};
const TRADITIONAL: EastAsian = EastAsian {
    groups: "萬億",
    ..SIMPLIFIED
};
const TRADITIONAL_FORMAL: EastAsian = EastAsian {
    digits: "零壹貳參肆伍陸柒捌玖",
    units: "拾佰仟",
    one: One::Always,
    ..TRADITIONAL
};
const JAPANESE: EastAsian = EastAsian {
    digits: "〇一二三四五六七八九",
    groups: "",
    zeros: false,
    one: One::Last,
    ..SIMPLIFIED
};
const JAPANESE_FORMAL: EastAsian = EastAsian {
    digits: "零壱弐参四伍六七八九",
    units: "拾百阡",
    one: One::Always,
    ..JAPANESE
};
const HANGUL_FORMAL: EastAsian = EastAsian {
    digits: "영일이삼사오육칠팔구",
    units: "십백천",
    groups: "만억",
    space: " ",
    zeros: false,
    one: One::Always,
};
const HANJA: EastAsian = EastAsian {
    digits: "零一二三四五六七八九",
    units: "十百千",
    groups: "萬億",
    one: One::Last,
    ..HANGUL_FORMAL
};
const HANJA_FORMAL: EastAsian = EastAsian {
    digits: "零壹貳參四五六七八九",
    units: "拾百仟",
    one: One::Always,
    ..HANJA
};

/// The style that every other one falls back to.
pub(super) static DECIMAL: Predefined = digits("0123456789");

/// The predefined styles by name, in alphabetic order.
#[rustfmt::skip]
static STYLES: &[(&str, Predefined)] = &[
    ("arabic-indic", digits("٠١٢٣٤٥٦٧٨٩")),
    ("armenian", armenian(ARMENIAN_UPPER)),
    ("bengali", digits("০১২৩৪৫৬৭৮৯")),
    ("cambodian", digits("០១២៣៤៥៦៧៨៩")),
    ("circle", symbol("\u{25E6}")),
    ("cjk-decimal", Predefined { suffix: "、", ..from_zero("〇一二三四五六七八九") }),
    ("cjk-earthly-branch", branches("子丑寅卯辰巳午未申酉戌亥")),
    ("cjk-heavenly-stem", branches("甲乙丙丁戊己庚辛壬癸")),
    ("cjk-ideographic", chinese(&TRADITIONAL, "負")),
    ("decimal", digits("0123456789")),
    ("decimal-leading-zero", Predefined { pad: 2, ..digits("0123456789") }),
    ("devanagari", digits("०१२३४५६७८९")),
    ("disc", symbol("\u{2022}")),
    ("disclosure-closed", symbol("\u{25B8}")),
    ("disclosure-open", symbol("\u{25BE}")),
    ("ethiopic-halehame", ethiopic("ሀለሐመሠረሰቀበተኀነአከወዐዘየደገጠጰጸፀፈፐ")),
    ("ethiopic-halehame-am", ethiopic("ሀለሐመሠረሰሸቀበተቸኀነኘአከኸወዐዘዠየደጀገጠጨጰጸፀፈፐ")),
    ("ethiopic-halehame-ti-er", ethiopic("ሀለሐመረሰሸቀቐበተቸነኘአከኸወዐዘዠየደጀገጠጨጰጸፈፐ")),
    ("ethiopic-halehame-ti-et", ethiopic("ሀለሐመሠረሰሸቀቐበተቸኀነኘአከኸወዐዘዠየደጀገጠጨጰጸፀፈፐ")),
    ("ethiopic-numeric", style(Algorithm::Ethiopic, FROM_ONE, "/ ")),
    ("georgian", style(Algorithm::Letters { letters: "აბგდევზჱთიკლმნჲოპჟრსტჳფქღყშჩცძწჭხჴჯჰჵ", circumflex: false }, (1, 19_999), ". ")),
    ("gujarati", digits("૦૧૨૩૪૫૬૭૮૯")),
    ("gurmukhi", digits("੦੧੨੩੪੫੬੭੮੯")),
    ("hangul", letters("가나다라마바사아자차카타파하")),
    ("hangul-consonant", letters("ㄱㄴㄷㄹㅁㅂㅅㅇㅈㅊㅋㅌㅍㅎ")),
    ("hebrew", style(Algorithm::Hebrew, (0, 999_999), ". ")),
    ("hiragana", kana("あいうえおかきくけこさしすせそたちつてとなにぬねのはひふへほまみむめもやゆよらりるれろわゐゑをん")),
    ("hiragana-iroha", kana("いろはにほへとちりぬるをわかよたれそつねならむうゐのおくやまけふこえてあさきゆめみしゑひもせす")),
    ("japanese-formal", japanese(&JAPANESE_FORMAL)),
    ("japanese-informal", japanese(&JAPANESE)),
    ("kannada", digits("೦೧೨೩೪೫೬೭೮೯")),
    ("katakana", kana("アイウエオカキクケコサシスセソタチツテトナニヌネノハヒフヘホマミムメモヤユヨラリルレロワヰヱヲン")),
    ("katakana-iroha", kana("イロハニホヘトチリヌルヲワカヨタレソツネナラムウヰノオクヤマケフコエテアサキユメミシヱヒモセス")),
    ("khmer", digits("០១២៣៤៥៦៧៨៩")),
    ("korean-hangul-formal", korean(&HANGUL_FORMAL)),
    ("korean-hanja-formal", korean(&HANJA_FORMAL)),
    ("korean-hanja-informal", korean(&HANJA)),
    ("lao", digits("໐໑໒໓໔໕໖໗໘໙")),
    ("lower-alpha", letters(LATIN_LOWER)),
    ("lower-armenian", armenian(ARMENIAN_LOWER)),
    ("lower-greek", letters("αβγδεζηθικλμνξοπρστυφχψω")),
    ("lower-latin", letters(LATIN_LOWER)),
    ("lower-roman", roman(false)),
    ("malayalam", digits("൦൧൨൩൪൫൬൭൮൯")),
    ("mongolian", digits("᠐᠑᠒᠓᠔᠕᠖᠗᠘᠙")),
    ("myanmar", digits("၀၁၂၃၄၅၆၇၈၉")),
    ("oriya", digits("୦୧୨୩୪୫୬୭୮୯")),
    ("persian", digits("۰۱۲۳۴۵۶۷۸۹")),
    ("simp-chinese-formal", chinese(&SIMPLIFIED_FORMAL, "负")),
    ("simp-chinese-informal", chinese(&SIMPLIFIED, "负")),
    ("square", symbol("\u{25A0}")),
    ("tamil", digits("௦௧௨௩௪௫௬௭௮௯")),
    ("telugu", digits("౦౧౨౩౪౫౬౭౮౯")),
    ("thai", digits("๐๑๒๓๔๕๖๗๘๙")),
    ("tibetan", digits("༠༡༢༣༤༥༦༧༨༩")),
    ("trad-chinese-formal", chinese(&TRADITIONAL_FORMAL, "負")),
    ("trad-chinese-informal", chinese(&TRADITIONAL, "負")),
    ("upper-alpha", letters(LATIN_UPPER)),
    ("upper-armenian", armenian(ARMENIAN_UPPER)),
    ("upper-latin", letters(LATIN_UPPER)),
    ("upper-roman", roman(true)),
    ("urdu", digits("۰۱۲۳۴۵۶۷۸۹")),
];

/// The predefined style `name`, in lower case.
pub(super) fn find(name: &str) -> Option<&'static Predefined> {
    let index = STYLES.binary_search_by(|(n, _)| (*n).cmp(name)).ok()?;
    STYLES.get(index).map(|(_, style)| style)
}

impl Algorithm {
    /// Appends the text of `value`, which is not negative. False if there is none.
    pub(super) fn write(&self, value: u32, out: &mut String) -> bool {
        match self {
            Algorithm::Symbol(symbol) => out.push_str(symbol),
            Algorithm::Numeric(digits) => return push_all(digits, &numeric(value, 10), out),
            Algorithm::Alphabetic(letters) => {
                let count = letters.chars().count();
                return value > 0 && push_all(letters, &alphabetic(value, count), out);
            }
            Algorithm::Fixed(symbols) => {
                let symbol = (value as usize)
                    .checked_sub(1)
                    .and_then(|i| symbols.chars().nth(i));
                out.extend(symbol);
                return symbol.is_some();
            }
            Algorithm::Roman { upper } => return push_roman(value, *upper, out),
            Algorithm::Letters {
                letters,
                circumflex,
            } => return push_letters(value, letters, *circumflex, out),
            Algorithm::Hebrew => return push_hebrew(value, out),
            Algorithm::Ethiopic => return push_ethiopic(value, out),
            Algorithm::EastAsian(words) => return words.write(value, out),
        }
        true
    }
}

/// Appends the characters `indices` of `symbols`.
fn push_all(symbols: &str, indices: &Digits, out: &mut String) -> bool {
    out.extend(indices.iter().filter_map(|&i| symbols.chars().nth(i)));
    true
}

fn push_roman(mut value: u32, upper: bool, out: &mut String) -> bool {
    const TABLE: [(u32, &str); 13] = [
        (1000, "m"),
        (900, "cm"),
        (500, "d"),
        (400, "cd"),
        (100, "c"),
        (90, "xc"),
        (50, "l"),
        (40, "xl"),
        (10, "x"),
        (9, "ix"),
        (5, "v"),
        (4, "iv"),
        (1, "i"),
    ];
    if value == 0 || value as usize / 1000 > MAX_SYMBOLS {
        return false;
    }
    let start = out.len();
    for (weight, symbol) in TABLE {
        while value >= weight {
            out.push_str(symbol);
            value -= weight;
        }
    }
    if upper && let Some(text) = out.get_mut(start..) {
        text.make_ascii_uppercase();
    }
    true
}

/// The letter of each decimal digit that is not 0, from the highest: `letters` has nine
/// for each position.
fn push_letters(value: u32, letters: &str, circumflex: bool, out: &mut String) -> bool {
    if value == 0 {
        return false;
    }
    let mut groups = vec![(value, false)];
    if circumflex && value >= 10_000 {
        groups = vec![(value / 10_000, true), (value % 10_000, false)];
    }
    for (group, marked) in groups {
        let digits = numeric(group, 10);
        for (i, &digit) in digits.iter().enumerate() {
            let Some(digit) = digit.checked_sub(1) else {
                continue;
            };
            let position = digits.len() - 1 - i;
            let Some(letter) = letters.chars().nth(position * 9 + digit) else {
                return false;
            };
            out.push(letter);
            if marked {
                out.push('\u{302}');
            }
        }
    }
    true
}

/// Hebrew numerals: letters for hundreds, tens and units. Thousands come first, as the
/// letters of their number and a geresh.
fn push_hebrew(value: u32, out: &mut String) -> bool {
    const UNITS: &str = "אבגדהוזחט";
    const TENS: &str = "יכלמנסעפצ";
    const HUNDREDS: &str = "קרשת";
    if value > 999_999 {
        return false;
    }
    if value == 0 {
        out.push_str("אפס");
        return true;
    }
    let letter = |letters: &str, n: u32| {
        (n as usize)
            .checked_sub(1)
            .and_then(|i| letters.chars().nth(i))
    };
    for (mut group, thousands) in [(value / 1000, true), (value % 1000, false)] {
        if group == 0 {
            continue;
        }
        while group >= 400 {
            out.extend(letter(HUNDREDS, 4));
            group -= 400;
        }
        out.extend(letter(HUNDREDS, group / 100));
        group %= 100;
        // 15 and 16 would spell a name of God: 9 + 6 and 9 + 7.
        let (tens, units) = match group {
            15 | 16 => (9, group - 9),
            _ => (0, group),
        };
        if tens > 0 {
            out.extend(letter(UNITS, tens));
            out.extend(letter(UNITS, units));
        } else {
            out.extend(letter(TENS, group / 10));
            out.extend(letter(UNITS, units % 10));
        }
        if thousands {
            out.push('׳');
        }
    }
    true
}

/// <https://www.w3.org/TR/css-counter-styles-3/#ethiopic-numeric-counter-style>
fn push_ethiopic(value: u32, out: &mut String) -> bool {
    const UNITS: &str = "፩፪፫፬፭፮፯፰፱";
    const TENS: &str = "፲፳፴፵፶፷፸፹፺";
    if value == 0 {
        return false;
    }
    let letter = |letters: &str, n: usize| n.checked_sub(1).and_then(|i| letters.chars().nth(i));
    // Groups of two digits, from the highest.
    let groups = numeric(value, 100);
    for (i, &group) in groups.iter().enumerate() {
        let position = groups.len() - 1 - i;
        let odd = position % 2 == 1;
        let silent = group == 1 && (i == 0 || odd) && groups.len() > 1;
        if !silent {
            out.extend(letter(TENS, group / 10));
            out.extend(letter(UNITS, group % 10));
        }
        if odd && group != 0 {
            out.push('፻');
        } else if !odd && position > 0 {
            out.push('፼');
        }
    }
    true
}

impl EastAsian {
    fn write(&self, value: u32, out: &mut String) -> bool {
        let nth = |text: &str, n: usize| text.chars().nth(n);
        if value == 0 {
            out.extend(nth(self.digits, 0));
            return true;
        }
        let groups = numeric(value, 10_000);
        if groups.len() > self.groups.chars().count() + 1 {
            return false;
        }
        let start = out.len();
        // True after a zero that is read before the next digit: one between two digits
        // of a group, a whole group of zeros, or three zeros at the end of a group
        // (10001000, but not 1001000: Chrome 159).
        let mut zero = false;
        for (i, &group) in groups.iter().enumerate() {
            let position = groups.len() - 1 - i;
            if group == 0 {
                zero = true;
                continue;
            }
            if out.len() > start {
                out.push_str(self.space);
            }
            for (place, weight) in [(3, 1000), (2, 100), (1, 10), (0, 1)] {
                let digit = group / weight % 10;
                if digit == 0 {
                    zero = out.len() > start;
                    continue;
                }
                if std::mem::take(&mut zero) && self.zeros {
                    out.extend(nth(self.digits, 0));
                }
                let written = match self.one {
                    _ if digit != 1 => true,
                    One::Always => true,
                    One::NotInTeens => place != 1 || group >= 20,
                    One::Last => place == 0 && position == 0,
                };
                if written {
                    out.extend(nth(self.digits, digit));
                }
                if place > 0 {
                    out.extend(nth(self.units, place - 1));
                }
            }
            zero = group % 1000 == 0;
            if position > 0 {
                out.extend(nth(self.groups, position - 1));
            }
        }
        true
    }
}
