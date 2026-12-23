//! `Intl.DurationFormat` without the object plumbing (ECMA-402 §13,
//! <https://tc39.es/ecma402/#durationformat-objects>): durations, their ISO
//! 8601 form, and the parts of the text, made of numbers with units and of
//! a list (ADR 0166).

use super::cldr::Section;
use super::digits::{DigitOptions, Rounding, RoundingMode};
use super::list::{ListFormat, PREFIX};
use super::locale::Resolved;
use super::number::{
    Decimal, Grouping, Notation, Number, NumberFormat, SignDisplay, Style, UnitDisplay,
};

/// The units, from the largest one.
pub(crate) const UNITS: [&str; 10] = [
    "years",
    "months",
    "weeks",
    "days",
    "hours",
    "minutes",
    "seconds",
    "milliseconds",
    "microseconds",
    "nanoseconds",
];

/// The indexes in [`UNITS`] that the rules name.
pub(crate) const HOURS: usize = 4;
/// See [`HOURS`].
pub(crate) const MINUTES: usize = 5;
/// See [`HOURS`].
pub(crate) const SECONDS: usize = 6;
/// See [`HOURS`].
pub(crate) const MILLISECONDS: usize = 7;

/// The nanoseconds of the units from the days down.
const NANOSECONDS: [i128; 7] = [
    86_400_000_000_000,
    3_600_000_000_000,
    60_000_000_000,
    1_000_000_000,
    1_000_000,
    1_000,
    1,
];

/// The style of a unit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum UnitStyle {
    /// `"long"`, `"short"` or `"narrow"`.
    Text(UnitDisplay),
    /// `"numeric"`.
    Numeric,
    /// `"2-digit"`.
    TwoDigit,
    /// `"numeric"` of a unit below the seconds: a part of the fraction of
    /// the unit before.
    Fractional,
}

impl UnitStyle {
    /// Whether the unit is part of the digital clock.
    pub(crate) fn is_numeric(self) -> bool {
        matches!(self, UnitStyle::Numeric | UnitStyle::TwoDigit)
    }

    /// The name in `resolvedOptions`.
    pub(crate) fn name(self) -> &'static str {
        match self {
            UnitStyle::Text(UnitDisplay::Long) => "long",
            UnitStyle::Text(UnitDisplay::Short) => "short",
            UnitStyle::Text(UnitDisplay::Narrow) => "narrow",
            UnitStyle::Numeric | UnitStyle::Fractional => "numeric",
            UnitStyle::TwoDigit => "2-digit",
        }
    }
}

/// `Intl.DurationFormat`.
#[derive(Debug)]
pub(crate) struct DurationFormat {
    /// The locale.
    pub(crate) locale: Resolved,
    /// `style`.
    pub(crate) style: String,
    /// The style of each unit and whether its display is `"always"`.
    pub(crate) units: [(UnitStyle, bool); 10],
    /// `fractionalDigits`.
    pub(crate) fraction: Option<u8>,
    /// The list that joins the units.
    pub(crate) list: ListFormat,
}

/// A valid duration: integers of one sign, in the order of [`UNITS`].
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Duration([f64; 10]);

/// A duration that is not valid (`IsValidDuration`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct InvalidDuration;

/// The value in nanoseconds of the units from the days down. The product
/// stays at the limit of the type when it is too large; all values have the
/// same sign, so the sum does too.
fn nanoseconds(values: &[f64], units: &[i128]) -> i128 {
    let products = values.iter().zip(units);
    products.fold(0, |sum: i128, (value, unit)| {
        sum.saturating_add((*value as i128).saturating_mul(*unit))
    })
}

impl Duration {
    /// The duration of integers (`IsValidDuration`, Temporal §7.5.16).
    pub(crate) fn new(values: [f64; 10]) -> Result<Duration, InvalidDuration> {
        /// The first number of years, months or weeks that is too large.
        const CALENDAR: f64 = 4_294_967_296.0;
        /// The first number of seconds that is too large.
        const TIME: i128 = 1 << 53;
        let mixed = values.iter().any(|x| *x < 0.0) && values.iter().any(|x| *x > 0.0);
        let calendar = values.iter().take(3).any(|x| x.abs() >= CALENDAR);
        let finite = values.iter().all(|x| x.is_finite());
        let time = nanoseconds(&values[3..], &NANOSECONDS).unsigned_abs();
        if mixed || calendar || !finite || time >= (TIME * 1_000_000_000).unsigned_abs() {
            return Err(InvalidDuration);
        }
        Ok(Duration(values))
    }

    /// The duration of an ISO 8601 text (`-P1Y2M3W4DT5H6M7.8S`; Temporal
    /// §13.36, `ParseTemporalDurationString`).
    pub(crate) fn parse(text: &str) -> Option<Duration> {
        /// The designators of the units; `T` stands before the hours.
        const DESIGNATORS: [char; 7] = ['Y', 'M', 'W', 'D', 'H', 'M', 'S'];
        /// More digits do not fit into a valid duration.
        const MOST_DIGITS: usize = 40;
        let (sign, text) = match text.strip_prefix(['-', '+']) {
            Some(rest) if text.starts_with('-') => (-1.0, rest),
            Some(rest) => (1.0, rest),
            None => (1.0, text),
        };
        let text = text.strip_prefix(['P', 'p'])?;
        let mut rest = text;
        let mut values = [0.0; 10];
        let mut next = 0;
        let mut any = false;
        while !rest.is_empty() {
            if let Some(time) = rest.strip_prefix(['T', 't']) {
                if next > HOURS || time.is_empty() {
                    return None;
                }
                (rest, next) = (time, HOURS);
                // A second `T` fails below: it is not a number.
            }
            let end = rest.find(|c: char| !c.is_ascii_digit())?;
            let (integer, after) = rest.split_at_checked(end)?;
            let (fraction, after) = match after.strip_prefix(['.', ',']) {
                Some(after) => {
                    let end = after.find(|c: char| !c.is_ascii_digit())?;
                    let (fraction, after) = after.split_at_checked(end)?;
                    if !(1..=9).contains(&end) {
                        return None;
                    }
                    (Some(fraction), after)
                }
                None => (None, after),
            };
            let designator = after.chars().next()?.to_ascii_uppercase();
            rest = after.get(1..)?;
            // The units of the date before the `T`, those of the time after.
            let last = if next >= HOURS { SECONDS } else { HOURS - 1 };
            let unit = (next..=last).find(|unit| DESIGNATORS[*unit] == designator)?;
            if integer.is_empty() || integer.len() > MOST_DIGITS {
                return None;
            }
            values[unit] = sign * integer.parse::<f64>().ok()?;
            (next, any) = (unit + 1, true);
            if next == HOURS && !rest.is_empty() && !rest.starts_with(['T', 't']) {
                return None;
            }
            if let Some(fraction) = fraction {
                // Only the last unit, and one of the time.
                if unit < HOURS || !rest.is_empty() {
                    return None;
                }
                let digits: i128 = format!("{fraction:0<9}").parse().ok()?;
                let mut left = digits * NANOSECONDS[unit - 3] / 1_000_000_000;
                for smaller in unit + 1..UNITS.len() {
                    let length = NANOSECONDS[smaller - 3];
                    values[smaller] = sign * (left / length) as f64;
                    left %= length;
                }
            }
        }
        // Zeros of a negative duration are not negative.
        let values = values.map(|x| if x == 0.0 { 0.0 } else { x });
        any.then(|| Duration::new(values).ok())?
    }
}

/// A part of the text: the type, the text and the unit.
pub(crate) type DurationPart = (&'static str, String, Option<&'static str>);

/// The name of a unit in the parts.
fn singular(unit: usize) -> &'static str {
    UNITS[unit].strip_suffix('s').unwrap_or(UNITS[unit])
}

impl DurationFormat {
    /// The parts of a duration (`PartitionDurationFormatPattern`,
    /// §13.5.10).
    pub(crate) fn format(&self, duration: &Duration) -> Vec<DurationPart> {
        let values = &duration.0;
        let negative = values.iter().any(|x| *x < 0.0);
        let mut signed = true;
        let mut items: Vec<Vec<DurationPart>> = Vec::new();
        for unit in 0..UNITS.len() {
            let (style, always) = self.units[unit];
            let UnitStyle::Text(display) = style else {
                // The digital clock takes all smaller units.
                items.extend(self.clock(values, unit, negative, &mut signed));
                break;
            };
            let next = self.units.get(unit + 1).map(|next| next.0);
            let last = next == Some(UnitStyle::Fractional);
            let number = if last {
                fractional(values, unit)
            } else {
                Number::from_f64(values[unit])
            };
            if always || !is_zero(&number) {
                let style = Style::Unit(singular(unit).to_owned(), display);
                let mut digits = DigitOptions::new(1, Rounding::Fraction(0, 0));
                if last {
                    digits = self.fraction_digits(1);
                }
                let grouping = Grouping::Auto;
                items.push(self.number(
                    number,
                    unit,
                    style,
                    digits,
                    grouping,
                    negative,
                    &mut signed,
                ));
            }
            if last {
                break;
            }
        }
        items.retain(|item| !item.is_empty());
        self.join(items)
    }

    /// The digits of a number with a fraction.
    fn fraction_digits(&self, integer: u8) -> DigitOptions {
        let (min, max) = self.fraction.map_or((0, 9), |digits| (digits, digits));
        let mut digits = DigitOptions::new(integer, Rounding::Fraction(min, max));
        digits.mode = RoundingMode::Trunc;
        digits
    }

    /// The parts of one number; only the first one shows the sign.
    #[expect(clippy::too_many_arguments, reason = "the options of one number")]
    fn number(
        &self,
        number: Number,
        unit: usize,
        style: Style,
        digits: DigitOptions,
        grouping: Grouping,
        negative: bool,
        signed: &mut bool,
    ) -> Vec<DurationPart> {
        let mut number = number;
        let first = std::mem::replace(signed, false);
        if let Number::Finite(value) = &mut number {
            // The sign of the duration also stands before a zero.
            value.negative = negative;
        }
        let format = NumberFormat {
            locale: self.locale.clone(),
            style,
            notation: Notation::Standard,
            digits,
            grouping,
            sign: if first {
                SignDisplay::Auto
            } else {
                SignDisplay::Never
            },
        };
        let parts = format.format_to_parts(&number).into_iter();
        parts
            .map(|(kind, text)| (kind, text, Some(singular(unit))))
            .collect()
    }

    /// The digital clock (`FormatNumericUnits`, §13.5.9) from the first
    /// numeric unit.
    fn clock(
        &self,
        values: &[f64; 10],
        first: usize,
        negative: bool,
        signed: &mut bool,
    ) -> Option<Vec<DurationPart>> {
        let fraction = self.units[MILLISECONDS].0 == UnitStyle::Fractional;
        let number = |unit: usize| {
            if unit == SECONDS && fraction {
                fractional(values, unit)
            } else {
                Number::from_f64(values[unit])
            }
        };
        let shown = |unit: usize| unit >= first && (self.units[unit].1 || !is_zero(&number(unit)));
        let both = shown(HOURS) && shown(SECONDS);
        let separator = self.separator();
        let mut parts: Vec<DurationPart> = Vec::new();
        for unit in HOURS.max(first)..=SECONDS {
            if !(shown(unit) || unit == MINUTES && both) {
                continue;
            }
            if !parts.is_empty() {
                parts.push(("literal", separator.to_owned(), None));
            }
            let integer = if self.units[unit].0 == UnitStyle::TwoDigit {
                2
            } else {
                1
            };
            let digits = if unit == SECONDS {
                self.fraction_digits(integer)
            } else {
                DigitOptions::new(integer, Rounding::Fraction(0, 0))
            };
            let (style, grouping) = (Style::Decimal, Grouping::Off);
            parts.extend(self.number(
                number(unit),
                unit,
                style,
                digits,
                grouping,
                negative,
                signed,
            ));
        }
        (!parts.is_empty()).then_some(parts)
    }

    /// The text between the hours and the minutes: that of the pattern of
    /// the time.
    fn separator(&self) -> &'static str {
        let pack = self.locale.language.cldr;
        let pattern = pack.get(Section::Dates, "sk.Hms").unwrap_or("HH:mm:ss");
        let text = pattern.trim_matches('H').split('m').next();
        text.filter(|text| matches!(*text, "." | ":"))
            .unwrap_or(":")
    }

    /// Joins the texts of the units with the list format.
    fn join(&self, items: Vec<Vec<DurationPart>>) -> Vec<DurationPart> {
        let prefix = |item: &Vec<DurationPart>| {
            let text: String = item.iter().map(|part| part.1.as_str()).collect();
            text.chars().take(PREFIX).collect::<String>()
        };
        let prefixes: Vec<String> = items.iter().map(prefix).collect();
        if prefixes.is_empty() {
            return Vec::new();
        }
        let mut items = items.into_iter();
        let mut parts = Vec::new();
        for literal in self.list.literals(&prefixes) {
            if !literal.is_empty() {
                parts.push(("literal", literal, None));
            }
            parts.extend(items.next().into_iter().flatten());
        }
        parts
    }
}

/// Whether a number is zero.
fn is_zero(number: &Number) -> bool {
    matches!(number, Number::Finite(value) if value.digits.is_empty())
}

/// The value of a unit from the seconds down with the smaller units as its
/// fraction (`DurationToFractional`, §13.5.7).
fn fractional(values: &[f64; 10], unit: usize) -> Number {
    let units = &NANOSECONDS[unit - 3..];
    let sum = nanoseconds(&values[unit..], units);
    let places = units.len() as i32 * 3 - 3;
    let mut digits: Vec<u8> = Vec::new();
    let mut left = sum.unsigned_abs();
    while left > 0 {
        digits.push((left % 10) as u8);
        left /= 10;
    }
    digits.reverse();
    let exponent = digits.len() as i32 - places;
    Number::Finite(Decimal {
        negative: sum < 0,
        digits: super::digits::trim_zeros(digits),
        exponent,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn iso_texts() {
        let parse = |text: &str| Duration::parse(text).map(|duration| duration.0);
        let all = parse("P1Y2M3W4DT5H6M7.008009010S");
        assert_eq!(all, Some([1., 2., 3., 4., 5., 6., 7., 8., 9., 10.]));
        let half = parse("-PT1.5H");
        assert_eq!(half, Some([0., 0., 0., 0., -1., -30., 0., 0., 0., 0.]));
        assert!(parse("+p1w").is_some());
        for bad in [
            "",
            "P",
            "PT",
            "P1",
            "P1H",
            "PT1D",
            "P1DT",
            "P1.5D",
            "PT1.5H2M",
            "PT1H1H",
            "P1D2D",
            "PT1.S",
            "PT.5S",
            "PTT1S",
            "P-1D",
            "P1D ",
            "PT1M2H",
            "P1DT1D",
            "PT1.0000000001S",
        ] {
            assert_eq!(parse(bad), None, "{bad}");
        }
        assert_eq!(parse(&format!("PT{}S", "9".repeat(5000))), None);
    }

    #[test]
    fn valid_durations() {
        let of = |unit: usize, value: f64| {
            let mut values = [0.0; 10];
            values[unit] = value;
            Duration::new(values).is_ok()
        };
        assert!(of(0, 4_294_967_295.0) && !of(0, 4_294_967_296.0));
        assert!(of(SECONDS, 9_007_199_254_740_991.0) && !of(SECONDS, 9_007_199_254_740_992.0));
        assert!(!of(3, 1e300) && !of(9, -1e300) && of(9, 1e24));
        assert!(Duration::new([1., -1., 0., 0., 0., 0., 0., 0., 0., 0.]).is_err());
    }
}
