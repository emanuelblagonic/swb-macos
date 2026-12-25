//! `Intl.NumberFormat` without the object plumbing (ECMA-402 §15,
//! <https://tc39.es/ecma402/#numberformat-objects>): exact decimal values,
//! rounding, grouping and the patterns of the styles `decimal`, `percent`,
//! `currency` and `unit` in the four notations, and ranges (ADR 0027
//! section 10, ADR 0166).
//!
//! A number is kept as decimal digits, so a `BigInt` or a numeric string
//! formats exactly and `1.005` rounds to `1.01` (the digits of a double are
//! the shortest ones that read back, as in `Number.prototype.toString`).

use super::cldr::Section;
use super::data::{CURRENCY_DIGITS, DEFAULT_CURRENCY_DIGITS};
use super::digits::{DigitOptions, Rounded, trim_zeros};
use super::info::NumberInfo;
use super::locale::{EXTENDED, Resolved};
use super::plural;

use icu_plurals::PluralCategory;

/// A finite decimal value: `0.d1d2d3... * 10^exponent`; no digits is zero.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Decimal {
    /// Whether the sign is minus (also for zero).
    pub(crate) negative: bool,
    /// The digits, 0 to 9, without a leading zero.
    pub(crate) digits: Vec<u8>,
    /// The position of the decimal point relative to the digits.
    pub(crate) exponent: i32,
}

/// The most digits that the text of a number may have: the text of a
/// larger number is not made (a `RangeError`; Chromium formats up to the
/// string limit of 2^29 characters, ADR 0027 section 10). It applies to an
/// exact `BigInt` and to a tiny number with significant digits; a numeric
/// string is cut to [`KEPT_DIGITS`] digits and has at most 309 places
/// before the point.
pub(crate) const MAX_DIGITS: usize = 1 << 20;

/// A number to format.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Number {
    /// NaN.
    Nan,
    /// Infinity, with its sign.
    Infinite(bool),
    /// A finite value.
    Finite(Decimal),
}

impl Number {
    /// Whether the number has more than [`MAX_DIGITS`] digits (a `BigInt`).
    pub(crate) fn has_too_many_digits(&self) -> bool {
        matches!(self, Number::Finite(value) if value.digits.len() > MAX_DIGITS)
    }

    /// The value of a double.
    pub(crate) fn from_f64(x: f64) -> Number {
        if x.is_nan() {
            return Number::Nan;
        }
        let negative = x.is_sign_negative();
        if x.is_infinite() {
            return Number::Infinite(negative);
        }
        if x == 0.0 {
            return Number::Finite(Decimal {
                negative,
                digits: Vec::new(),
                exponent: 0,
            });
        }
        let (text, exponent) = swb_js_text::number::shortest_digits(x.abs());
        Number::Finite(Decimal {
            negative,
            digits: text.bytes().map(|b| b - b'0').collect(),
            exponent,
        })
    }

    /// The value of a decimal literal (`-123.45e-6`, no white space) read
    /// from code units, or `None` if the text is not one. The units are
    /// read once and no copy of the text is made.
    ///
    /// `exact` is for the text of a `BigInt`: all digits are kept. A
    /// numeric string is read as a number string of `ToIntlMathematicalValue`
    /// (§15.5.1) as Chromium 148 does it (measured): a value whose
    /// `Number` is infinite is the infinity (`1e400`), and only the digits
    /// that a rounding can need (`KEPT_DIGITS`) are kept, so the length of
    /// the text does not matter (ADR 0027 section 10).
    pub(crate) fn parse_decimal(units: impl Iterator<Item = u16>, exact: bool) -> Option<Number> {
        let mut units = units.peekable();
        let negative = match units.peek() {
            Some(&unit) if unit == u16::from(b'-') => {
                units.next();
                true
            }
            Some(&unit) if unit == u16::from(b'+') => {
                units.next();
                false
            }
            _ => false,
        };
        if units.peek() == Some(&u16::from(b'I')) {
            let word: Vec<u16> = units.by_ref().take(9).collect();
            let infinity = word.iter().copied().eq("Infinity".bytes().map(u16::from));
            return (infinity && units.next().is_none()).then_some(Number::Infinite(negative));
        }
        let keep = if exact { usize::MAX } else { KEPT_DIGITS };
        let mut reader = Reader {
            digits: Vec::new(),
            keep,
            leading: 0,
        };
        let int_len = reader.read_digits(&mut units);
        let mut any = int_len > 0;
        if units.peek() == Some(&u16::from(b'.')) {
            units.next();
            any |= reader.read_digits(&mut units) > 0;
        }
        if !any {
            return None;
        }
        let mut exp: i64 = 0;
        if matches!(units.peek(), Some(&u) if u == u16::from(b'e') || u == u16::from(b'E')) {
            units.next();
            exp = read_exponent(&mut units)?;
        }
        if units.next().is_some() {
            return None;
        }
        Some(reader.finish(negative, int_len, exp, exact))
    }
}

/// The significant digits of a numeric string that are kept: more than the
/// 309 before the point and the 100 after it that a number below 10^309
/// can show, and more than a rounding to 21 significant digits needs.
const KEPT_DIGITS: usize = 1024;

/// The exponent (the value is `0.d1d2... * 10^exponent`) from which a
/// finite double cannot be: 10^309 is more than the largest double.
const INFINITE_EXPONENT: i64 = 310;

/// The digits of a decimal literal while it is read.
struct Reader {
    /// The significant digits kept so far.
    digits: Vec<u8>,
    /// The most digits to keep.
    keep: usize,
    /// The zeros before the first significant digit (integer and fraction
    /// part together).
    leading: i64,
}

impl Reader {
    /// Reads decimal digits; returns how many.
    fn read_digits(&mut self, units: &mut std::iter::Peekable<impl Iterator<Item = u16>>) -> i64 {
        let mut count = 0;
        while let Some(&unit) = units.peek() {
            let Some(digit) = unit.checked_sub(u16::from(b'0')).filter(|d| *d < 10) else {
                break;
            };
            units.next();
            count += 1;
            if self.digits.is_empty() && digit == 0 {
                self.leading += 1;
            } else if self.digits.len() < self.keep {
                self.digits.push(digit as u8);
            }
        }
        count
    }

    /// The number: `int_len` digits before the point, the exponent `exp`
    /// of the literal.
    fn finish(self, negative: bool, int_len: i64, exp: i64, exact: bool) -> Number {
        let digits = trim_zeros(self.digits);
        if digits.is_empty() {
            return Number::Finite(Decimal {
                negative,
                digits,
                exponent: 0,
            });
        }
        let exponent = (int_len - self.leading).saturating_add(exp);
        if !exact
            && (exponent >= INFINITE_EXPONENT
                || exponent == INFINITE_EXPONENT - 1 && overflows(&digits))
        {
            return Number::Infinite(negative);
        }
        let limit = i64::from(i32::MAX / 2);
        Number::Finite(Decimal {
            negative,
            digits,
            exponent: exponent.clamp(-limit, limit) as i32,
        })
    }
}

/// Whether digits `0.d1d2...` times 10^309 are not a finite double (the
/// `Number` of the text is infinite).
fn overflows(digits: &[u8]) -> bool {
    let text: String = digits
        .iter()
        .take(800)
        .map(|d| char::from(b'0' + d))
        .collect();
    format!("0.{text}e309")
        .parse::<f64>()
        .is_ok_and(f64::is_infinite)
}

/// The value of an exponent part after `e`: a sign and at least one digit
/// (saturated at 2^40).
fn read_exponent(units: &mut std::iter::Peekable<impl Iterator<Item = u16>>) -> Option<i64> {
    let negative = match units.peek() {
        Some(&unit) if unit == u16::from(b'-') => {
            units.next();
            true
        }
        Some(&unit) if unit == u16::from(b'+') => {
            units.next();
            false
        }
        _ => false,
    };
    let mut value: i64 = 0;
    let mut any = false;
    while let Some(&unit) = units.peek() {
        let Some(digit) = unit.checked_sub(u16::from(b'0')).filter(|d| *d < 10) else {
            break;
        };
        units.next();
        any = true;
        value = (value * 10 + i64::from(digit)).min(1 << 40);
    }
    any.then_some(if negative { -value } else { value })
}

/// `useGrouping`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Grouping {
    /// `false`.
    Off,
    /// `"auto"`.
    Auto,
    /// `"always"`.
    Always,
    /// `"min2"`.
    Min2,
}

/// `signDisplay`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SignDisplay {
    /// `"auto"`.
    Auto,
    /// `"never"`.
    Never,
    /// `"always"`.
    Always,
    /// `"exceptZero"`.
    ExceptZero,
    /// `"negative"`.
    Negative,
}

/// `currencyDisplay`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CurrencyDisplay {
    /// `"symbol"`.
    Symbol,
    /// `"narrowSymbol"`.
    Narrow,
    /// `"code"`.
    Code,
    /// `"name"`.
    Name,
}

/// `unitDisplay`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum UnitDisplay {
    /// `"short"`.
    Short,
    /// `"narrow"`.
    Narrow,
    /// `"long"`.
    Long,
}

/// The style.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Style {
    /// `"decimal"`.
    Decimal,
    /// `"percent"`.
    Percent,
    /// `"currency"`: the code (upper case), the display and whether the
    /// sign is `"accounting"`.
    Currency(String, CurrencyDisplay, bool),
    /// `"unit"`: the unit and the display.
    Unit(String, UnitDisplay),
}

/// The part types of `formatToParts`.
pub(crate) type Part = (&'static str, String);

/// `notation`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Notation {
    /// `"standard"`.
    Standard,
    /// `"scientific"`.
    Scientific,
    /// `"engineering"`.
    Engineering,
    /// `"compact"`; `true` for `compactDisplay: "long"`.
    Compact(bool),
}

/// A number format.
#[derive(Clone, Debug)]
pub(crate) struct NumberFormat {
    /// The locale.
    pub(crate) locale: Resolved,
    /// The style.
    pub(crate) style: Style,
    /// `notation`.
    pub(crate) notation: Notation,
    /// The digits and the rounding.
    pub(crate) digits: DigitOptions,
    /// `useGrouping`.
    pub(crate) grouping: Grouping,
    /// `signDisplay`.
    pub(crate) sign: SignDisplay,
}

/// The symbol, the narrow symbol and the names of a currency.
struct CurrencyText {
    symbol: &'static str,
    narrow: &'static str,
    /// The names for the categories of [`plural::CATEGORIES`].
    names: [&'static str; 6],
}

/// The data of a currency; another code shows as the code.
fn currency(locale: &Resolved, code: &str) -> Option<CurrencyText> {
    if let Some(data) = locale.language.english
        && let Some(found) = data.numbers.currencies.iter().find(|c| c.code == code)
    {
        let [one, other] = found.names;
        return Some(CurrencyText {
            symbol: found.symbol,
            narrow: found.narrow,
            names: [other, one, other, other, other, other],
        });
    }
    if locale.language.english.is_some() && !EXTENDED {
        return None;
    }
    let pack = locale.language.cldr;
    let [symbol, narrow, name, zero, one, two, few, many, other] =
        pack.fields(Section::Currencies, code)?;
    let or = |text: &'static str, default| if text.is_empty() { default } else { text };
    let symbol = or(symbol, "");
    let other = or(other, name);
    Some(CurrencyText {
        symbol,
        narrow: or(narrow, symbol),
        names: [zero, one, two, few, many, other].map(|name| or(name, other)),
    })
}

/// The fraction digits of a currency: the ISO 4217 minor units of CLDR
/// (`currencyData/fractions`), 2 for a code that the table does not list.
pub(crate) fn currency_digits(code: &str) -> u8 {
    CURRENCY_DIGITS
        .binary_search_by(|(listed, _)| (*listed).cmp(code))
        .map_or(DEFAULT_CURRENCY_DIGITS, |at| CURRENCY_DIGITS[at].1)
}

/// The pattern (`{0} km`) of a unit for a plural category.
fn unit_pattern(locale: &Resolved, name: &str, display: UnitDisplay, category: &str) -> String {
    let (row, width) = match display {
        UnitDisplay::Long => (0, "l"),
        UnitDisplay::Short => (1, "s"),
        UnitDisplay::Narrow => (2, "n"),
    };
    if let Some(data) = locale.language.english
        && let Ok(at) = data
            .numbers
            .units
            .binary_search_by(|unit| unit.name.cmp(name))
    {
        let index = usize::from(category != "one");
        return data.numbers.units[at].patterns[row][index].to_owned();
    }
    let pack = locale.language.cldr;
    let get = |key: String| pack.get(Section::Units, &key);
    let simple = |name: &str, category: &str| {
        get(format!("{name}.{width}.{category}")).or_else(|| get(format!("{name}.{width}.other")))
    };
    if let Some(pattern) = simple(name, category) {
        return pattern.to_owned();
    }
    // A compound unit (UTS #35 part 2, "Compound Units"): the pattern of
    // the first unit, in the `per` pattern of the second one. English has
    // it only on macOS (docs/macos-port.md).
    let compound = EXTENDED || locale.language.english.is_none();
    let Some((first, second)) = name.split_once("-per-").filter(|_| compound) else {
        return format!("{{0}} {name}");
    };
    let first = simple(first, category).map_or_else(|| format!("{{0}} {first}"), str::to_owned);
    if let Some(per) = get(format!("{second}.{width}.per")) {
        return per.replace("{0}", &first);
    }
    let second = simple(second, "one").map_or(second, |pattern| pattern.trim());
    let second = second.replace("{0}", "");
    let per = get(format!("per.{width}")).unwrap_or("{0}/{1}");
    per.replace("{1}", second.trim()).replace("{0}", &first)
}

/// Whether a currency symbol that ends (or starts) with this character
/// stands next to the digits without a space: only for a symbol (`$`), not
/// for a letter or a full stop (UTS #35 part 3, "Currencies",
/// `currencySpacing`).
fn is_symbol(c: char) -> bool {
    matches!(c, '$' | '+' | '<'..='>' | '^' | '`' | '|' | '~' | '¢'..='©' | '¬'
        | '®'..='±' | '´' | '¸' | '×' | '÷' | '֏' | '؋' | '৲' | '৳' | '૱' | '௹' | '฿' | '៛'
        | '\u{20a0}'..='\u{20cf}' | '\u{2100}'..='\u{214f}' | '\u{2190}'..='\u{23ff}' | '﷼'
        | '\u{fe69}' | '\u{ff04}' | '\u{ffe0}'..='\u{ffe6}')
}

/// The digits of a finite number as they are shown, and what the affixes
/// need.
struct Shown {
    negative: bool,
    zero: bool,
    nan: bool,
    /// The digits with separators and the exponent.
    parts: Vec<Part>,
    /// The compact pattern: the text before and after the digits.
    compact: Option<(String, String)>,
    /// The plural category (of the whole number: 1.2M is 1200000).
    category: PluralCategory,
    /// Whether the last character next to a currency is a digit.
    digits: bool,
}

/// The sign that an affix shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Sign {
    /// None.
    None,
    /// The plus sign.
    Plus,
    /// The minus sign.
    Minus,
    /// The sign of a range whose ends look the same, before the minus sign
    /// if the flag is set.
    Approximately(bool),
}

impl NumberFormat {
    /// Whether the text of the number would have more than [`MAX_DIGITS`]
    /// digits: the digits of an exact `BigInt`, or the zeros after the
    /// point of a tiny number with significant digits (a rounding to
    /// fraction digits shows at most 100 places).
    pub(crate) fn is_too_long(&self, number: &Number) -> bool {
        let Number::Finite(value) = number else {
            return false;
        };
        let tiny = self.digits.is_significant()
            && value.exponent < 0
            && value.exponent.unsigned_abs() as usize > MAX_DIGITS;
        number.has_too_many_digits() || tiny
    }

    /// The text of the number.
    pub(crate) fn format(&self, number: &Number) -> String {
        self.format_to_parts(number)
            .into_iter()
            .map(|part| part.1)
            .collect()
    }

    /// `FormatNumericToParts` (§15.5.5): the parts of the number.
    pub(crate) fn format_to_parts(&self, number: &Number) -> Vec<Part> {
        let shown = self.shown(number);
        let sign = self.sign_of(&shown);
        let (mut out, after) = self.affixes(&shown, shown.category, sign).join();
        if self.unit_has_number(shown.category) {
            out.extend(shown.parts);
        }
        out.extend(after);
        out
    }

    /// Whether the text of a unit has the number: `يومان` is two days.
    fn unit_has_number(&self, category: PluralCategory) -> bool {
        match &self.style {
            Style::Unit(name, display) if self.locale.language.english.is_none() => {
                unit_pattern(&self.locale, name, *display, plural::name(category)).contains("{0}")
            }
            _ => true,
        }
    }

    /// `PartitionNumberRangePattern` (§15.5.19): the parts of a range, each
    /// with its source (`startRange`, `endRange`, `shared`). The unit is
    /// shown once; a currency, a sign and the text of the compact notation
    /// are shown once if both numbers have the same and it has more than
    /// one character (measured in Chromium 159: `€3 – €5`, `3–5 km`).
    pub(crate) fn format_range(&self, start: &Number, end: &Number) -> Vec<(Part, &'static str)> {
        let (a, b) = (self.shown(start), self.shown(end));
        let info = self.locale.numbers;
        let a_affixes = self.affixes(&a, a.category, self.sign_of(&a));
        let b_affixes = self.affixes(&b, b.category, self.sign_of(&b));
        let source = |parts: Vec<Part>, source: &'static str| {
            parts.into_iter().map(move |part| (part, source))
        };
        if a_affixes == b_affixes && a.parts == b.parts {
            let sign = Sign::Approximately(self.sign_of(&a) == Sign::Minus);
            let (mut out, after) = self.affixes(&a, a.category, sign).join();
            out.extend(a.parts);
            out.extend(after);
            return source(out, "shared").collect();
        }
        let scientific = |shown: &Shown| shown.parts.iter().any(|part| part.0 == "exponentInteger");
        let inner = &a_affixes.inner;
        let characters: usize = inner
            .iter()
            .flatten()
            .map(|part| part.1.chars().count())
            .sum();
        let share_inner = characters > 1 && *inner == b_affixes.inner && !scientific(&a);
        let category = self.range_category(&a, &b);
        let outer = self.affixes(&a, category, Sign::None).outer;
        let spaced = !share_inner && characters > 0 || scientific(&a);
        let mut range = info.range.to_owned();
        if spaced && !range.starts_with(char::is_whitespace) {
            range = format!(" {range} ");
        }
        let [before, after] = outer;
        let mut out: Vec<_> = source(before, "shared").collect();
        let [a_before, a_after] = a_affixes.inner;
        let [b_before, b_after] = b_affixes.inner;
        let (first, last) = if share_inner {
            ("shared", "shared")
        } else {
            ("startRange", "endRange")
        };
        out.extend(source(a_before, first));
        out.extend(source(a.parts, "startRange"));
        if !share_inner {
            out.extend(source(a_after, first));
        }
        out.extend(source(vec![("literal", range)], "shared"));
        if !share_inner {
            out.extend(source(b_before, last));
        }
        out.extend(source(b.parts, "endRange"));
        out.extend(source(b_after, last));
        out.extend(source(after, "shared"));
        out
    }

    /// Whether the text depends on the plural category.
    fn has_plurals(&self) -> bool {
        matches!(self.notation, Notation::Compact(_))
            || matches!(
                self.style,
                Style::Currency(_, CurrencyDisplay::Name, _) | Style::Unit(..)
            )
    }

    fn category(&self, rounded: &Rounded, power: u8) -> PluralCategory {
        if !self.has_plurals() {
            return PluralCategory::Other;
        }
        plural::category(&self.locale.found, rounded, power)
    }

    /// The plural category of a range, from those of its ends.
    fn range_category(&self, a: &Shown, b: &Shown) -> PluralCategory {
        if !self.has_plurals() {
            return PluralCategory::Other;
        }
        plural::range_category(&self.locale.found, a.category, b.category)
    }

    /// The digits of a number in the notation of the format.
    fn shown(&self, number: &Number) -> Shown {
        let info = self.locale.numbers;
        let special = |negative, nan, part| Shown {
            negative,
            zero: false,
            nan,
            parts: vec![part],
            compact: None,
            category: PluralCategory::Other,
            digits: false,
        };
        let mut value = match number {
            Number::Nan => return special(false, true, ("nan", info.nan.to_owned())),
            Number::Infinite(negative) => {
                return special(*negative, false, ("infinity", info.infinity.to_owned()));
            }
            Number::Finite(value) => value.clone(),
        };
        if self.style == Style::Percent && !value.digits.is_empty() {
            value.exponent += 2;
        }
        let (rounded, power) = match self.notation {
            Notation::Standard => (self.digits.round(&value), 0),
            Notation::Compact(long) => self.compact(&value, long),
            Notation::Scientific => self.with_exponent(&value, 1),
            Notation::Engineering => self.with_exponent(&value, 3),
        };
        let category = match self.notation {
            Notation::Standard => self.category(&rounded, 0),
            Notation::Compact(_) => self.category(&rounded, u8::try_from(power).unwrap_or(0)),
            // `1E4 bits`: the words follow the number, not its digits.
            Notation::Scientific | Notation::Engineering => {
                self.category(&rounded.times_power_of_ten(power), 0)
            }
        };
        let pattern = match self.notation {
            Notation::Compact(long) if power > 0 => {
                // The pattern is that of the digits: `1,2 tisuće`.
                let shown = self.category(&rounded, 0);
                let one = rounded.integer == "1" && rounded.fraction.is_empty();
                one.then(|| self.exact_compact_pattern(long, power, "1"))
                    .flatten()
                    .or_else(|| self.compact_pattern(long, power, plural::name(shown)))
            }
            _ => None,
        };
        // A pattern can be without digits (`mille`).
        let mut parts = match pattern {
            Some(pattern) if !pattern.contains('0') => Vec::new(),
            _ => self.digit_parts(&rounded),
        };
        if matches!(self.notation, Notation::Scientific | Notation::Engineering) {
            parts.push(("exponentSeparator", info.exponent.to_owned()));
            if power < 0 {
                parts.push(("exponentMinusSign", info.minus.to_owned()));
            }
            parts.push(("exponentInteger", self.localized(&power.abs().to_string())));
        }
        Shown {
            negative: value.negative,
            zero: rounded.zero,
            nan: false,
            parts,
            compact: pattern.map(split_compact),
            category,
            digits: true,
        }
    }

    /// ASCII digits in the numbering system of the format.
    fn localized(&self, digits: &str) -> String {
        match &self.locale.numbers.digits {
            None => digits.to_owned(),
            Some(system) => localized_digits(digits, system),
        }
    }

    /// The integer digits with separators, and the fraction.
    fn digit_parts(&self, rounded: &Rounded) -> Vec<Part> {
        let info = self.locale.numbers;
        let (decimal, separator, secondary) = match &self.style {
            Style::Currency(_, CurrencyDisplay::Name, _) => {
                let [decimal, group] = info.currency_symbols;
                (decimal, group, info.secondary[0])
            }
            Style::Currency(_, _, accounting) => {
                let [decimal, group] = info.currency_symbols;
                (decimal, group, info.secondary[1 + usize::from(*accounting)])
            }
            Style::Percent => (info.decimal, info.group, info.secondary[3]),
            _ => (info.decimal, info.group, info.secondary[0]),
        };
        let min_integer = usize::from(self.digits.min_integer);
        let missing = min_integer.saturating_sub(rounded.integer.len());
        let integer = format!("{}{}", "0".repeat(missing), rounded.integer);
        let mut parts = Vec::new();
        let pieces = group(&integer, self.grouping, info.min_grouping, secondary);
        for (index, piece) in pieces.into_iter().enumerate() {
            if index > 0 {
                parts.push(("group", separator.to_owned()));
            }
            parts.push(("integer", self.localized(piece)));
        }
        if !rounded.fraction.is_empty() {
            parts.push(("decimal", decimal.to_owned()));
            parts.push(("fraction", self.localized(&rounded.fraction)));
        }
        parts
    }

    /// The digits and the exponent of the scientific notation (`step` 1) or
    /// the engineering notation (3).
    fn with_exponent(&self, value: &Decimal, step: i32) -> (Rounded, i32) {
        let mut power = if value.digits.is_empty() {
            0
        } else {
            (value.exponent - 1).div_euclid(step) * step
        };
        loop {
            let mut scaled = value.clone();
            scaled.exponent -= power;
            let rounded = self.digits.round(&scaled);
            // 9.9996 rounds to 10.000: one step more.
            if rounded.integer.len() as i32 <= step || rounded.zero {
                return (rounded, power);
            }
            power += step;
        }
    }

    /// The compact pattern for 10 to the power of `power`.
    fn compact_pattern(&self, long: bool, power: i32, category: &str) -> Option<&'static str> {
        self.exact_compact_pattern(long, power, category)
            .or_else(|| self.exact_compact_pattern(long, power, "other"))
    }

    fn exact_compact_pattern(&self, long: bool, power: i32, key: &str) -> Option<&'static str> {
        let width = if long { "l" } else { "s" };
        let key = format!("{width}.{power}.{key}");
        self.locale.language.cldr.get(Section::Numbers, &key)
    }

    /// The digits of the compact notation and the power of ten of the
    /// pattern: 12345 with the pattern `00K` of 10^4 is 12 and 3
    /// (UTS #35 part 3, "Compact Number Formats").
    fn compact(&self, value: &Decimal, long: bool) -> (Rounded, i32) {
        /// The largest power that has a pattern.
        const LARGEST: i32 = 14;
        let mut magnitude = if value.digits.is_empty() {
            0
        } else {
            value.exponent - 1
        };
        loop {
            let power = magnitude.min(LARGEST);
            let pattern = match power {
                0.. => self.compact_pattern(long, power, "other").unwrap_or("0"),
                _ => "0",
            };
            // A pattern of zeros alone is a number without compaction.
            let zeros = pattern.chars().filter(|c| *c == '0').count() as i32;
            let plain = pattern.chars().all(|c| c == '0');
            let shift = if plain { 0 } else { power + 1 - zeros };
            let mut scaled = value.clone();
            scaled.exponent -= shift;
            let rounded = self.digits.round(&scaled);
            let shown = rounded.integer.len() as i32 - 1 + shift;
            if rounded.zero || shown <= magnitude || magnitude >= LARGEST {
                return (rounded, if plain { 0 } else { power });
            }
            // 999,999 rounds to 1000K, which is 1M.
            magnitude = shown;
        }
    }

    /// The sign of a number (`signDisplay`).
    fn sign_of(&self, shown: &Shown) -> Sign {
        let signed = |plus: bool| if plus { Sign::Plus } else { Sign::Minus };
        match self.sign {
            SignDisplay::Always => signed(!shown.negative || shown.nan),
            SignDisplay::ExceptZero if !shown.zero && !shown.nan => signed(!shown.negative),
            SignDisplay::Auto if shown.negative && !shown.nan => Sign::Minus,
            SignDisplay::Negative if shown.negative && !shown.zero && !shown.nan => Sign::Minus,
            _ => Sign::None,
        }
    }

    /// The parts before and after the digits: the sign, the currency, the
    /// unit, the percent sign and the text of the compact notation.
    fn affixes(&self, shown: &Shown, category: PluralCategory, sign: Sign) -> Affixed {
        let info = self.locale.numbers;
        let mut before = Vec::new();
        let mut after = Vec::new();
        let mut outer = [Vec::new(), Vec::new()];
        // The innermost text is that of the compact notation.
        if let Some((start, end)) = &shown.compact {
            push_spaced(&mut before, start, "compact");
            push_spaced(&mut after, end, "compact");
        }
        match &self.style {
            Style::Decimal => {
                let mut signs = Vec::new();
                add_sign(&mut signs, sign, info);
                before.splice(0..0, signs);
            }
            Style::Percent => {
                let (start, end) = info.percent_affixes;
                let mut front = Vec::new();
                add_sign(&mut front, sign, info);
                push_affix(&mut front, start, "", sign, info);
                before.splice(0..0, front);
                push_affix(&mut after, end, "", sign, info);
            }
            Style::Currency(code, CurrencyDisplay::Name, _) => {
                let mut signs = Vec::new();
                add_sign(&mut signs, sign, info);
                before.splice(0..0, signs);
                let name = currency(&self.locale, code)
                    .map_or(code.as_str(), |c| c.names[category as usize]);
                let between = match self.locale.language.english {
                    Some(data) => data
                        .numbers
                        .currency_name
                        .trim_start_matches("{0}")
                        .trim_end_matches("{1}"),
                    None => info.before_name[category as usize],
                };
                push_literal(&mut outer[1], between);
                outer[1].push(("currency", name.to_owned()));
            }
            Style::Currency(code, display, accounting) => {
                let data = currency(&self.locale, code);
                let symbol = match (display, &data) {
                    (CurrencyDisplay::Narrow, Some(data)) => data.narrow,
                    (CurrencyDisplay::Symbol, Some(data)) => data.symbol,
                    _ => "",
                };
                let symbol = if symbol.is_empty() { code } else { symbol };
                let [mut positive, negative] = info.currency_affixes[usize::from(*accounting)];
                let compact = shown.compact.is_some();
                if compact {
                    positive = info.compact_currency;
                }
                let has_sign = negative.0.contains('-') || negative.1.contains('-');
                let mut front = Vec::new();
                let (start, end) = match sign {
                    Sign::None => positive,
                    // The compact pattern has no form for negative numbers.
                    _ if compact => {
                        add_sign(&mut front, sign, info);
                        positive
                    }
                    Sign::Minus => negative,
                    // Another sign takes the place of the minus sign.
                    _ if has_sign => negative,
                    _ => {
                        add_sign(&mut front, sign, info);
                        positive
                    }
                };
                push_affix(&mut front, start, symbol, sign, info);
                // A space stands only next to a digit (`USDNaN`), but on
                // macOS only (docs/macos-port.md).
                let digits = shown.digits || !EXTENDED;
                let digit_first = digits && before.is_empty();
                if start.ends_with('¤') && !symbol.ends_with(is_symbol) && digit_first {
                    push_literal(&mut front, "\u{a0}");
                }
                before.splice(0..0, front);
                let digit_last = digits && after.is_empty();
                if end.starts_with('¤') && !symbol.starts_with(is_symbol) && digit_last {
                    push_literal(&mut after, "\u{a0}");
                }
                push_affix(&mut after, end, symbol, sign, info);
            }
            Style::Unit(name, display) => {
                let pattern = unit_pattern(&self.locale, name, *display, plural::name(category));
                let (start, end) = pattern.split_once("{0}").unwrap_or(("", &pattern));
                let mut signs = Vec::new();
                add_sign(&mut signs, sign, info);
                before.splice(0..0, signs);
                push_spaced(&mut outer[0], start, "unit");
                push_spaced(&mut outer[1], end, "unit");
            }
        }
        Affixed {
            outer,
            inner: [before, after],
        }
    }
}

/// The parts around the digits, before and after them: the outer ones (the
/// unit, the name of a currency) and the inner ones.
#[derive(PartialEq, Eq)]
struct Affixed {
    outer: [Vec<Part>; 2],
    inner: [Vec<Part>; 2],
}

impl Affixed {
    /// All the parts before the digits, and all after them.
    fn join(self) -> (Vec<Part>, Vec<Part>) {
        let [mut before, end] = self.outer;
        let [inner, mut after] = self.inner;
        before.extend(inner);
        for (kind, text) in end {
            if kind == "literal" {
                push_literal(&mut after, &text);
            } else {
                after.push((kind, text));
            }
        }
        (before, after)
    }
}

/// ASCII digits in another numbering system.
pub(crate) fn localized_digits(text: &str, system: &[char; 10]) -> String {
    let digit = |c: char| c.to_digit(10).map_or(c, |digit| system[digit as usize]);
    text.chars().map(digit).collect()
}

/// The pieces of the integer digits between the group separators.
fn group(digits: &str, grouping: Grouping, min_grouping: usize, secondary: usize) -> Vec<&str> {
    const PRIMARY: usize = 3;
    let least = match grouping {
        Grouping::Off => return vec![digits],
        Grouping::Auto => min_grouping,
        Grouping::Always => 1,
        Grouping::Min2 => min_grouping.max(2),
    };
    if digits.len() < PRIMARY + least {
        return vec![digits];
    }
    let (mut rest, last) = digits.split_at(digits.len() - PRIMARY);
    let mut groups = vec![last];
    while rest.len() > secondary {
        let (head, piece) = rest.split_at(rest.len() - secondary);
        groups.push(piece);
        rest = head;
    }
    groups.push(rest);
    groups.reverse();
    groups
}

/// The text before and after the zeros of a compact pattern, without the
/// quotes.
fn split_compact(pattern: &str) -> (String, String) {
    let plain = pattern.replace('\'', "");
    let Some(start) = plain.find('0') else {
        return (plain, String::new());
    };
    let end = plain.rfind('0').map_or(start, |at| at + 1);
    (plain[..start].to_owned(), plain[end..].to_owned())
}

/// Adds a literal, joined to a literal before it.
fn push_literal(parts: &mut Vec<Part>, text: &str) {
    match parts.last_mut() {
        _ if text.is_empty() => {}
        Some(("literal", last)) => last.push_str(text),
        _ => parts.push(("literal", text.to_owned())),
    }
}

/// Adds a text of a kind; the white space around it is a literal.
fn push_spaced(parts: &mut Vec<Part>, text: &str, kind: &'static str) {
    let start = text.len() - text.trim_start().len();
    push_literal(parts, &text[..start]);
    let inner = text.trim();
    if !inner.is_empty() {
        parts.push((kind, inner.to_owned()));
        push_literal(parts, &text[start + inner.len()..]);
    }
}

/// Adds a symbol of a kind; the marks of the text direction around it are
/// literals.
fn push_symbol(parts: &mut Vec<Part>, symbol: &str, kind: &'static str) {
    let is_mark = |c: char| matches!(c, '\u{200e}' | '\u{200f}' | '\u{61c}');
    let core = symbol.trim_matches(is_mark);
    let start = symbol.find(core).unwrap_or(0);
    push_literal(parts, &symbol[..start]);
    parts.push((kind, core.to_owned()));
    push_literal(parts, &symbol[start + core.len()..]);
}

/// Adds the sign.
fn add_sign(parts: &mut Vec<Part>, sign: Sign, info: &NumberInfo) {
    match sign {
        Sign::None => {}
        Sign::Plus => push_symbol(parts, info.plus, "plusSign"),
        Sign::Minus => push_symbol(parts, info.minus, "minusSign"),
        Sign::Approximately(negative) => {
            push_symbol(parts, info.approximately, "approximatelySign");
            if negative {
                push_symbol(parts, info.minus, "minusSign");
            }
        }
    }
}

/// Adds the text of an affix of a pattern (see [`info::Affixes`]).
///
/// [`info::Affixes`]: super::info::Affixes
fn push_affix(parts: &mut Vec<Part>, text: &str, symbol: &str, sign: Sign, info: &NumberInfo) {
    let mark = |c: char| matches!(c, '\u{200e}' | '\u{200f}' | '\u{61c}');
    for c in text.chars() {
        let mut buffer = [0; 4];
        match c {
            '¤' => parts.push(("currency", symbol.to_owned())),
            '%' => parts.push(("percentSign", info.percent.trim_matches(mark).to_owned())),
            '-' if sign == Sign::None => add_sign(parts, Sign::Minus, info),
            '-' => add_sign(parts, sign, info),
            other => push_literal(parts, other.encode_utf8(&mut buffer)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::intl::digits::Rounding;
    use crate::intl::locale;

    fn format(style: Style, rounding: Rounding, x: f64) -> String {
        let nf = NumberFormat {
            locale: locale::resolve(&["en-US".to_owned()]),
            style,
            digits: DigitOptions::new(1, rounding),
            notation: Notation::Standard,
            grouping: Grouping::Auto,
            sign: SignDisplay::Auto,
        };
        nf.format_to_parts(&Number::from_f64(x))
            .into_iter()
            .map(|p| p.1)
            .collect()
    }

    #[test]
    fn decimals() {
        let r = Rounding::Fraction(0, 3);
        assert_eq!(format(Style::Decimal, r, 1_234_567.891), "1,234,567.891");
        assert_eq!(format(Style::Decimal, r, 1.005), "1.005");
        assert_eq!(format(Style::Decimal, r, 0.0005), "0.001");
        assert_eq!(format(Style::Decimal, r, -0.0001), "-0");
        assert_eq!(format(Style::Decimal, r, 999.9995), "1,000");
        assert_eq!(
            format(Style::Decimal, Rounding::Fraction(2, 2), 2.5),
            "2.50"
        );
        assert_eq!(
            format(Style::Decimal, Rounding::Significant(1, 3), 123_456.0),
            "123,000"
        );
        assert_eq!(
            format(Style::Decimal, Rounding::Significant(5, 21), 0.0),
            "0.0000"
        );
        assert_eq!(
            format(Style::Decimal, Rounding::Significant(2, 4), 0.000_123_45),
            "0.0001235"
        );
        assert_eq!(format(Style::Decimal, r, f64::NAN), "NaN");
        assert_eq!(format(Style::Decimal, r, f64::NEG_INFINITY), "-∞");
    }

    fn parse(text: &str, exact: bool) -> Option<Number> {
        Number::parse_decimal(text.encode_utf16(), exact)
    }

    #[test]
    fn number_strings() {
        let text = |s: &str| {
            let nf = NumberFormat {
                locale: locale::resolve(&["en-US".to_owned()]),
                style: Style::Decimal,
                digits: DigitOptions::new(1, Rounding::Fraction(0, 3)),
                notation: Notation::Standard,
                grouping: Grouping::Off,
                sign: SignDisplay::Auto,
            };
            nf.format(&parse(s, false).expect("a number string"))
        };
        assert_eq!(text("0e999999999"), "0");
        assert_eq!(text("-0e999999999"), "-0");
        assert_eq!(text("1e400"), "∞");
        assert_eq!(text("-1e1000000000"), "-∞");
        assert_eq!(text("1e99999999999"), "∞");
        assert_eq!(text("1e-999999999"), "0");
        assert_eq!(text("1.7976931348623157e308").len(), 309);
        assert_eq!(text("1.7976931348623159e308"), "∞");
        assert_eq!(text("1e309"), "∞");
        assert_eq!(text(&"9".repeat(400)), "∞");
        assert_eq!(text(&format!("0.{}5", "0".repeat(3000))), "0");
        assert_eq!(text(&format!("1.0005{}", "0".repeat(5000))), "1.001");
        assert_eq!(text("12.5e1"), "125");
        assert_eq!(parse("1e", false), None);
        assert_eq!(parse("e5", false), None);
        assert_eq!(parse(".", false), None);
        assert_eq!(parse("1 2", false), None);
        // The text of a BigInt keeps all its digits.
        let big = "1".repeat(2000);
        let Some(Number::Finite(value)) = parse(&big, true) else {
            panic!("a finite number");
        };
        assert_eq!(value.digits.len(), 2000);
    }

    #[test]
    fn plural_depends_on_the_value() {
        let minutes = Style::Unit("minute".into(), UnitDisplay::Long);
        let mut nf = NumberFormat {
            locale: locale::resolve(&["en-US".to_owned()]),
            style: minutes,
            digits: DigitOptions::new(2, Rounding::Fraction(0, 3)),
            notation: Notation::Standard,
            grouping: Grouping::Auto,
            sign: SignDisplay::Auto,
        };
        let text = |nf: &NumberFormat, x: f64| nf.format(&Number::from_f64(x));
        assert_eq!(text(&nf, 1.0), "01 minute");
        assert_eq!(text(&nf, 2.0), "02 minutes");
        nf.digits.rounding = Rounding::Fraction(1, 3);
        assert_eq!(text(&nf, 1.0), "01.0 minutes");
    }

    /// The words of a number with an exponent are those of the whole number
    /// (Chrome 159). A library that many pages load replaces `Intl.NumberFormat` by
    /// its own if the first case is not `1E4 bits`.
    #[test]
    fn plural_of_a_number_with_an_exponent() {
        let mut nf = NumberFormat {
            locale: locale::resolve(&["en-US".to_owned()]),
            style: Style::Unit("bit".into(), UnitDisplay::Long),
            digits: DigitOptions::new(1, Rounding::Fraction(0, 3)),
            notation: Notation::Scientific,
            grouping: Grouping::Auto,
            sign: SignDisplay::Auto,
        };
        let text = |nf: &NumberFormat, x: f64| nf.format(&Number::from_f64(x));
        assert_eq!(text(&nf, 10_000.0), "1E4 bits");
        assert_eq!(text(&nf, 1.0), "1E0 bit");
        assert_eq!(text(&nf, 0.1), "1E-1 bits");
        nf.notation = Notation::Engineering;
        assert_eq!(text(&nf, 1_000_000.0), "1E6 bits");
        assert_eq!(text(&nf, 0.012), "12E-3 bits");
        nf.locale = locale::resolve(&["hr".to_owned()]);
        let words = if EXTENDED { "bitova" } else { "bits" };
        assert_eq!(text(&nf, 2000.0), format!("2E3 {words}"));
    }

    #[test]
    fn currency_digits_are_the_minor_units() {
        assert_eq!(currency_digits("USD"), 2);
        assert_eq!(currency_digits("JPY"), 0);
        assert_eq!(currency_digits("CLP"), 0);
        assert_eq!(currency_digits("KWD"), 3);
        assert_eq!(currency_digits("CLF"), 4);
        assert_eq!(currency_digits("ZZZ"), 2);
    }

    #[test]
    fn styles() {
        assert_eq!(
            format(Style::Percent, Rounding::Fraction(0, 0), 0.256),
            "26%"
        );
        let usd = Style::Currency("USD".into(), CurrencyDisplay::Symbol, false);
        assert_eq!(
            format(usd.clone(), Rounding::Fraction(2, 2), -5.0),
            "-$5.00"
        );
        let code = Style::Currency("USD".into(), CurrencyDisplay::Code, false);
        assert_eq!(format(code, Rounding::Fraction(2, 2), 1.0), "USD\u{a0}1.00");
        let name = Style::Currency("USD".into(), CurrencyDisplay::Name, false);
        assert_eq!(
            format(name, Rounding::Fraction(2, 2), 1.0),
            "1.00 US dollars"
        );
        let minutes = Style::Unit("minute".into(), UnitDisplay::Long);
        assert_eq!(
            format(minutes.clone(), Rounding::Fraction(0, 0), 1.0),
            "1 minute"
        );
        assert_eq!(format(minutes, Rounding::Fraction(0, 0), 5.0), "5 minutes");
    }
}
