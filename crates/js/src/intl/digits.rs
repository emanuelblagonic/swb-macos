//! The rounding of numbers for `Intl.NumberFormat` and `Intl.PluralRules`
//! (ECMA-402 §16.5.3 `FormatNumericToString`,
//! <https://tc39.es/ecma402/#sec-formatnumberstring>): fraction and
//! significant digits, the rounding mode, increment and priority, and the
//! display of trailing zeros. It works on decimal digits, so nothing is
//! lost in a double.

use std::cmp::Ordering;

use fixed_decimal::UnsignedDecimal;
use icu_plurals::PluralOperands;

use super::number::Decimal;

/// `roundingMode`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RoundingMode {
    /// `"ceil"`: to positive infinity.
    Ceil,
    /// `"floor"`: to negative infinity.
    Floor,
    /// `"expand"`: away from zero.
    Expand,
    /// `"trunc"`: to zero.
    Trunc,
    /// `"halfCeil"`: to the nearest, a half to positive infinity.
    HalfCeil,
    /// `"halfFloor"`: to the nearest, a half to negative infinity.
    HalfFloor,
    /// `"halfExpand"`: to the nearest, a half away from zero.
    HalfExpand,
    /// `"halfTrunc"`: to the nearest, a half to zero.
    HalfTrunc,
    /// `"halfEven"`: to the nearest, a half to the even digit.
    HalfEven,
}

impl RoundingMode {
    /// The values of the option.
    pub(crate) const NAMES: [&'static str; 9] = [
        "ceil",
        "floor",
        "expand",
        "trunc",
        "halfCeil",
        "halfFloor",
        "halfExpand",
        "halfTrunc",
        "halfEven",
    ];

    /// The mode of a value of the option.
    pub(crate) fn from_name(name: &str) -> RoundingMode {
        match name {
            "ceil" => RoundingMode::Ceil,
            "floor" => RoundingMode::Floor,
            "expand" => RoundingMode::Expand,
            "trunc" => RoundingMode::Trunc,
            "halfCeil" => RoundingMode::HalfCeil,
            "halfFloor" => RoundingMode::HalfFloor,
            "halfTrunc" => RoundingMode::HalfTrunc,
            "halfEven" => RoundingMode::HalfEven,
            _ => RoundingMode::HalfExpand,
        }
    }

    /// The value of the option.
    pub(crate) fn name(self) -> &'static str {
        Self::NAMES[self as usize]
    }

    /// Whether a value goes to the next unit away from zero; `odd` is
    /// whether the kept part is odd.
    fn is_up(self, rest: Rest, negative: bool, odd: bool) -> bool {
        let half = |up_at_half: bool| match rest {
            Rest::None | Rest::BelowHalf => false,
            Rest::Half => up_at_half,
            Rest::AboveHalf => true,
        };
        match self {
            RoundingMode::Ceil => rest != Rest::None && !negative,
            RoundingMode::Floor => rest != Rest::None && negative,
            RoundingMode::Expand => rest != Rest::None,
            RoundingMode::Trunc => false,
            RoundingMode::HalfCeil => half(!negative),
            RoundingMode::HalfFloor => half(negative),
            RoundingMode::HalfExpand => half(true),
            RoundingMode::HalfTrunc => half(false),
            RoundingMode::HalfEven => half(odd),
        }
    }
}

/// The part of a value after the last kept digit, compared with a half.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Rest {
    None,
    BelowHalf,
    Half,
    AboveHalf,
}

/// How a number is rounded (`roundingType` of §16.1.2): to a number of
/// fraction digits, of significant digits, or by both.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Rounding {
    /// The minimum and maximum number of fraction digits.
    Fraction(u8, u8),
    /// The minimum and maximum number of significant digits.
    Significant(u8, u8),
    /// Both ranges, fraction digits first; `true` takes the result with
    /// more precision (`roundingPriority`).
    Both((u8, u8), (u8, u8), bool),
}

/// The digit options of a format.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct DigitOptions {
    /// `minimumIntegerDigits`.
    pub(crate) min_integer: u8,
    /// The rounding.
    pub(crate) rounding: Rounding,
    /// `roundingIncrement`.
    pub(crate) increment: u16,
    /// `roundingMode`.
    pub(crate) mode: RoundingMode,
    /// Whether `trailingZeroDisplay` is `"stripIfInteger"`.
    pub(crate) strip_integer: bool,
}

impl DigitOptions {
    /// The options with only a rounding.
    pub(crate) fn new(min_integer: u8, rounding: Rounding) -> DigitOptions {
        DigitOptions {
            min_integer,
            rounding,
            increment: 1,
            mode: RoundingMode::HalfExpand,
            strip_integer: false,
        }
    }

    /// Whether significant digits decide or can decide.
    pub(crate) fn is_significant(&self) -> bool {
        !matches!(self.rounding, Rounding::Fraction(..))
    }

    /// The rounded value.
    pub(crate) fn round(&self, value: &Decimal) -> Rounded {
        let (mut rounded, min_fraction) = match self.rounding {
            Rounding::Fraction(min, max) => self.fixed(value, min, max),
            Rounding::Significant(min, max) => self.precise(value, min, max),
            Rounding::Both((min_f, max_f), (min_s, max_s), more) => {
                // The position of the last digit: a lower one is more
                // precise. Zero has one significant digit before the point.
                let exponent = if value.digits.is_empty() {
                    1
                } else {
                    i64::from(value.exponent)
                };
                let significant = exponent - i64::from(max_s);
                let fraction = -i64::from(max_f);
                if (significant > fraction) == more {
                    self.fixed(value, min_f, max_f)
                } else {
                    self.precise(value, min_s, max_s)
                }
            }
        };
        if !(self.strip_integer && rounded.fraction.is_empty()) {
            while rounded.fraction.len() < min_fraction {
                rounded.fraction.push('0');
            }
        }
        rounded
    }

    /// `ToRawFixed` (§16.5.10): the value and the least fraction digits.
    fn fixed(&self, value: &Decimal, min: u8, max: u8) -> (Rounded, usize) {
        let mut value = value.clone();
        if self.increment == 1 {
            let keep = i64::from(value.exponent) + i64::from(max);
            round_to(&mut value, keep, self.mode);
        } else {
            round_to_increment(&mut value, max, self.increment, self.mode);
        }
        (Rounded::new(&value), usize::from(min))
    }

    /// `ToRawPrecision` (§16.5.8).
    fn precise(&self, value: &Decimal, min: u8, max: u8) -> (Rounded, usize) {
        let mut value = value.clone();
        round_to(&mut value, i64::from(max), self.mode);
        let rounded = Rounded::new(&value);
        let shown = if rounded.zero {
            1
        } else if rounded.integer == "0" {
            rounded.fraction.trim_start_matches('0').len()
        } else {
            rounded.integer.len() + rounded.fraction.len()
        };
        let missing = usize::from(min).saturating_sub(shown);
        let fraction = rounded.fraction.len() + missing;
        (rounded, fraction)
    }
}

/// A rounded value as text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Rounded {
    /// The digits before the point, at least one.
    pub(crate) integer: String,
    /// The digits after the point.
    pub(crate) fraction: String,
    /// Whether the value is zero.
    pub(crate) zero: bool,
}

impl Rounded {
    /// The digits of a value without padding.
    fn new(value: &Decimal) -> Rounded {
        let zero = value.digits.is_empty();
        let exponent = i64::from(value.exponent);
        let digit = |index: i64| -> char {
            usize::try_from(index)
                .ok()
                .and_then(|index| value.digits.get(index))
                .map_or('0', |d| char::from(b'0' + d))
        };
        let mut integer: String = (0..exponent.max(0)).map(digit).collect();
        if integer.is_empty() || zero {
            "0".clone_into(&mut integer);
        }
        let length = if zero {
            0
        } else {
            (value.digits.len() as i64 - exponent).max(0)
        };
        let fraction = (0..length).map(|k| digit(exponent + k)).collect();
        Rounded {
            integer,
            fraction,
            zero,
        }
    }

    /// These digits with the point `power` places further to the right: the
    /// number that `1.5E3` stands for.
    pub(crate) fn times_power_of_ten(&self, power: i32) -> Rounded {
        let places = usize::try_from(power.unsigned_abs()).unwrap_or(usize::MAX);
        let digits = format!("{}{}", self.integer, self.fraction);
        let (integer, fraction) = if power >= 0 {
            let point = self.integer.len() + places;
            let digits = format!("{digits:0<point$}");
            let (integer, fraction) = digits.split_at(point);
            (integer.to_owned(), fraction.to_owned())
        } else {
            let width = digits.len().max(self.fraction.len() + places + 1);
            let digits = format!("{digits:0>width$}");
            let (integer, fraction) = digits.split_at(width - self.fraction.len() - places);
            (integer.to_owned(), fraction.to_owned())
        };
        let integer = match integer.trim_start_matches('0') {
            "" => "0".to_owned(),
            integer => integer.to_owned(),
        };
        Rounded {
            integer,
            fraction,
            zero: self.zero,
        }
    }

    /// The operands of the plural rules (UTS #35 part 3, "Plural Operand
    /// Meanings"); `exponent` is the one of the compact notation.
    pub(crate) fn plural_operands(&self, exponent: u8) -> PluralOperands {
        // The operands are 64-bit integers: only the last digits of a long
        // integer matter to the rules, and that it is not small.
        const LIMIT: usize = 30;
        let integer = match self.integer.len().checked_sub(LIMIT) {
            Some(cut) if cut > 0 => &format!("1{}", &self.integer[cut..]),
            _ => &self.integer,
        };
        let mut text = integer.clone();
        if !self.fraction.is_empty() {
            text.push('.');
            text.push_str(&self.fraction[..self.fraction.len().min(LIMIT)]);
        }
        match UnsignedDecimal::try_from_str(&text) {
            Ok(value) => PluralOperands::from_significand_and_exponent(&value, exponent),
            Err(_) => 0_u32.into(),
        }
    }
}

/// Removes the zeros at the end.
pub(crate) fn trim_zeros(mut digits: Vec<u8>) -> Vec<u8> {
    while digits.last() == Some(&0) {
        digits.pop();
    }
    digits
}

/// Rounds a value to its first `keep` digits; the digits are empty if the
/// value is zero after it.
pub(crate) fn round_to(value: &mut Decimal, keep: i64, mode: RoundingMode) {
    if value.digits.is_empty() || keep >= value.digits.len() as i64 {
        return;
    }
    let (rest, odd) = match usize::try_from(keep) {
        Err(_) => (Rest::BelowHalf, false),
        Ok(keep) => {
            let half = match value.digits[keep] {
                5 if keep + 1 == value.digits.len() => Rest::Half,
                0..=4 => Rest::BelowHalf,
                _ => Rest::AboveHalf,
            };
            let odd = keep > 0 && value.digits[keep - 1] % 2 == 1;
            (half, odd)
        }
    };
    let up = mode.is_up(rest, value.negative, odd);
    let kept = usize::try_from(keep).unwrap_or(0);
    value.digits.truncate(kept);
    if up {
        if keep <= 0 {
            // One unit of the last kept position.
            value.digits = vec![1];
            value.exponent = (i64::from(value.exponent) - keep + 1) as i32;
            return;
        }
        if add_one(&mut value.digits) {
            value.exponent += 1;
        }
    }
    value.digits = trim_zeros(std::mem::take(&mut value.digits));
}

/// Adds one to the last digit; whether the number got one digit more.
fn add_one(digits: &mut Vec<u8>) -> bool {
    for digit in digits.iter_mut().rev() {
        if *digit == 9 {
            *digit = 0;
        } else {
            *digit += 1;
            return false;
        }
    }
    digits.insert(0, 1);
    true
}

/// Rounds a value to a multiple of `increment` units of the last of
/// `places` fraction digits.
fn round_to_increment(value: &mut Decimal, places: u8, increment: u16, mode: RoundingMode) {
    if value.digits.is_empty() || increment == 0 {
        return;
    }
    let increment = u32::from(increment);
    // The digits before the last place, divided by the increment.
    let length = i64::from(value.exponent) + i64::from(places);
    let length = usize::try_from(length).unwrap_or(0);
    let mut quotient = Vec::with_capacity(length);
    let mut remainder = 0_u32;
    for index in 0..length {
        let digit = u32::from(value.digits.get(index).copied().unwrap_or(0));
        let dividend = remainder * 10 + digit;
        quotient.push((dividend / increment) as u8);
        remainder = dividend % increment;
    }
    // The remainder and the digits after the last place, in halves of a
    // unit of that place.
    let more = value.digits.get(length..).unwrap_or(&[]);
    let low = value.exponent + i32::from(places) < 0;
    let (halves, exact) = match more {
        [] => (0, true),
        _ if low => (0, false),
        [first, others @ ..] => (u32::from(*first >= 5), *first == 5 && others.is_empty()),
    };
    let rest = match (remainder * 2 + halves).cmp(&increment) {
        _ if remainder == 0 && more.is_empty() => Rest::None,
        Ordering::Less => Rest::BelowHalf,
        Ordering::Equal if exact => Rest::Half,
        _ => Rest::AboveHalf,
    };
    let odd = quotient.last().is_some_and(|digit| digit % 2 == 1);
    if mode.is_up(rest, value.negative, odd) {
        add_one(&mut quotient);
    }
    // The multiple of the increment.
    let mut carry = 0_u32;
    for digit in quotient.iter_mut().rev() {
        let product = u32::from(*digit) * increment + carry;
        *digit = (product % 10) as u8;
        carry = product / 10;
    }
    while carry > 0 {
        quotient.insert(0, (carry % 10) as u8);
        carry /= 10;
    }
    let leading = quotient.iter().take_while(|digit| **digit == 0).count();
    quotient.drain(..leading);
    value.exponent = quotient.len() as i32 - i32::from(places);
    value.digits = trim_zeros(quotient);
    if value.digits.is_empty() {
        value.exponent = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::intl::number::Number;

    fn text(options: DigitOptions, x: f64) -> String {
        let Number::Finite(value) = Number::from_f64(x) else {
            return String::new();
        };
        let rounded = options.round(&value);
        let sign = if value.negative { "-" } else { "" };
        let point = if rounded.fraction.is_empty() { "" } else { "." };
        format!("{sign}{}{point}{}", rounded.integer, rounded.fraction)
    }

    fn mode(mode: RoundingMode, x: f64) -> String {
        let mut options = DigitOptions::new(1, Rounding::Fraction(0, 0));
        options.mode = mode;
        text(options, x)
    }

    #[test]
    fn modes() {
        use RoundingMode as M;
        let cases = [
            (M::Ceil, ["2", "3", "-1", "-2", "1"]),
            (M::Floor, ["1", "2", "-2", "-3", "0"]),
            (M::Expand, ["2", "3", "-2", "-3", "1"]),
            (M::Trunc, ["1", "2", "-1", "-2", "0"]),
            (M::HalfCeil, ["2", "3", "-1", "-2", "0"]),
            (M::HalfFloor, ["1", "2", "-2", "-3", "0"]),
            (M::HalfExpand, ["2", "3", "-2", "-3", "0"]),
            (M::HalfTrunc, ["1", "2", "-1", "-2", "0"]),
            (M::HalfEven, ["2", "2", "-2", "-2", "0"]),
        ];
        for (rounding_mode, wanted) in cases {
            for (x, wanted) in [1.5, 2.5, -1.5, -2.5, 0.01].into_iter().zip(wanted) {
                assert_eq!(mode(rounding_mode, x), wanted, "{rounding_mode:?} {x}");
            }
        }
        assert_eq!(mode(M::HalfExpand, 9.5), "10");
        assert_eq!(mode(M::Ceil, 0.000_000_1), "1");
        assert_eq!(mode(M::HalfEven, 0.5), "0");
    }

    #[test]
    fn increments() {
        let mut options = DigitOptions::new(1, Rounding::Fraction(2, 2));
        options.increment = 5;
        assert_eq!(text(options, 1.23), "1.25");
        assert_eq!(text(options, 1.22), "1.20");
        assert_eq!(text(options, 1.225), "1.25");
        assert_eq!(text(options, 1.224), "1.20");
        assert_eq!(text(options, 0.01), "0.00");
        assert_eq!(text(options, 0.024), "0.00");
        assert_eq!(text(options, 0.026), "0.05");
        assert_eq!(text(options, 0.000_9), "0.00");
        options.rounding = Rounding::Fraction(0, 0);
        options.increment = 250;
        assert_eq!(text(options, 1124.0), "1000");
        assert_eq!(text(options, 1125.0), "1250");
        options.increment = 5000;
        assert_eq!(text(options, 98765.0), "100000");
    }

    #[test]
    fn priorities() {
        let both = |more| DigitOptions::new(1, Rounding::Both((0, 2), (1, 2), more));
        assert_eq!(text(both(true), 1.234), "1.23");
        assert_eq!(text(both(false), 1.234), "1.2");
        assert_eq!(text(both(true), 0.001_234), "0.0012");
        assert_eq!(text(both(false), 1234.0), "1200");
        let mut strip = DigitOptions::new(1, Rounding::Fraction(2, 2));
        strip.strip_integer = true;
        assert_eq!(text(strip, 3.0), "3");
        assert_eq!(text(strip, 3.1), "3.10");
    }
}
