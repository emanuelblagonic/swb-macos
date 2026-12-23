//! The numbers and dates of input controls for scripts (HTML §4.10.5.4,
//! <https://html.spec.whatwg.org/multipage/input.html#common-input-element-apis>;
//! ADR 0173): `valueAsNumber`, `valueAsDate`, `stepUp()` and `stepDown()`.
//!
//! The unit of the API is milliseconds for dates and times and months for
//! `month`; the arithmetic of `min`, `max` and `step` is in the unit of
//! `values::native_value`. Measured in Chromium 159: a number becomes the
//! nearest month but the day, week or time that contains it; a time wraps
//! at midnight; an empty control steps from 0 and always gets a value; a
//! result has no more decimals than its operands (`0.1` two steps up is
//! `0.3`).

use std::fmt::Write as _;

use swb_dom::{ElementData, float_text, is_valid_float};
use swb_web::StepError;

use super::validity::{Bounds, bounds, is_whole, numeric};
use super::values::{civil_from_days, days_from_civil, native_value, range_bounds, range_step};
use super::{DateType, InputType};

const DAY_MS: f64 = 86_400_000.0;

/// `valueAsNumber` of a control with the value `value`: `None` for a type
/// without numbers and for a value that is none.
pub(crate) fn as_number(ty: InputType, value: &str) -> Option<f64> {
    match ty {
        InputType::Range => value.parse().ok(),
        InputType::Number => numeric(ty, value),
        InputType::Date(kind) => {
            let x = native_value(kind, value)?;
            Some(match kind {
                DateType::Date => x * DAY_MS,
                DateType::Month => x,
                // Week 0 has the Thursday 1970-01-01.
                DateType::Week => (x * 7.0 - 3.0) * DAY_MS,
                DateType::Time | DateType::DateTimeLocal => (x * 1000.0).round(),
            })
        }
        _ => None,
    }
}

/// `valueAsDate`, as milliseconds since 1970: `None` for a value that is no
/// date.
pub(crate) fn as_date(ty: InputType, value: &str) -> Option<f64> {
    let x = as_number(ty, value).filter(|_| has_dates(ty))?;
    if ty != InputType::Date(DateType::Month) {
        return Some(x);
    }
    let months = x as i64;
    let (year, month) = (1970 + months.div_euclid(12), months.rem_euclid(12));
    Some(days_from_civil(year, month as u32 + 1, 1) as f64 * DAY_MS)
}

/// True for the types with `valueAsNumber`.
pub(crate) fn has_numbers(ty: InputType) -> bool {
    matches!(
        ty,
        InputType::Number | InputType::Range | InputType::Date(_)
    )
}

/// True for the types with `valueAsDate`.
pub(crate) fn has_dates(ty: InputType) -> bool {
    matches!(ty, InputType::Date(kind) if kind != DateType::DateTimeLocal)
}

/// The value string of the number `x` in the unit of the API, not
/// sanitized; the empty string for NaN and for a date outside the range.
pub(crate) fn from_number(ty: InputType, x: f64) -> String {
    if !x.is_finite() {
        return String::new();
    }
    match ty {
        InputType::Date(DateType::Month) => month_text(x.round()),
        InputType::Date(kind) => date_text(kind, x),
        _ => float_text(x),
    }
}

/// The value string of a date in milliseconds since 1970.
pub(crate) fn from_date(ty: InputType, ms: f64) -> String {
    if !ms.is_finite() {
        return String::new();
    }
    match ty {
        InputType::Date(DateType::Month) => {
            let days = (ms / DAY_MS).floor();
            if days.abs() > MAX_DAYS {
                return String::new();
            }
            let (year, month, _) = civil_from_days(days as i64);
            month_text(((year - 1970) * 12 + i64::from(month) - 1) as f64)
        }
        InputType::Date(kind) => date_text(kind, ms),
        _ => String::new(),
    }
}

/// The days around 1970 that the arithmetic below takes: more than any date
/// that the sanitization accepts.
const MAX_DAYS: f64 = 2e8;

fn month_text(months: f64) -> String {
    if months.abs() > MAX_DAYS {
        return String::new();
    }
    let months = months as i64;
    let year = 1970 + months.div_euclid(12);
    format!("{year:04}-{:02}", months.rem_euclid(12) + 1)
}

fn date_text(kind: DateType, ms: f64) -> String {
    let days = (ms / DAY_MS).floor();
    let time = ms - days * DAY_MS;
    if kind == DateType::Time {
        return time_text(time);
    }
    if days.abs() > MAX_DAYS {
        return String::new();
    }
    let days = days as i64;
    let (year, month, day) = civil_from_days(days);
    match kind {
        DateType::Week => {
            // The Thursday of the week decides its week-year.
            let thursday = (days + 3).div_euclid(7) * 7;
            let (year, _, _) = civil_from_days(thursday);
            let week = (thursday - days_from_civil(year, 1, 1)) / 7 + 1;
            format!("{year:04}-W{week:02}")
        }
        DateType::DateTimeLocal => {
            format!("{year:04}-{month:02}-{day:02}T{}", time_text(time))
        }
        _ => format!("{year:04}-{month:02}-{day:02}"),
    }
}

/// A time of day in milliseconds as `HH:MM`, with the seconds and the three
/// digits of the milliseconds if they are not zero.
fn time_text(ms: f64) -> String {
    let ms = (ms.floor() as i64).rem_euclid(86_400_000);
    let mut out = format!("{:02}:{:02}", ms / 3_600_000, ms / 60_000 % 60);
    if ms % 60_000 != 0 {
        let _ = write!(out, ":{:02}", ms / 1000 % 60);
    }
    if ms % 1000 != 0 {
        let _ = write!(out, ".{:03}", ms % 1000);
    }
    out
}

/// The value string of the number `x` in the unit of `step`.
fn from_native(ty: InputType, x: f64) -> String {
    let x = match ty {
        InputType::Date(DateType::Date) => x * DAY_MS,
        InputType::Date(DateType::Week) => (x * 7.0 - 3.0) * DAY_MS,
        InputType::Date(DateType::Time | DateType::DateTimeLocal) => (x * 1000.0).round(),
        _ => x,
    };
    from_number(ty, x)
}

/// The decimals of a number string, for the rounding of a step.
fn decimals(text: &str) -> i32 {
    if !is_valid_float(text) {
        return 0;
    }
    let (mantissa, exponent) = text.split_once(['e', 'E']).unwrap_or((text, "0"));
    let fraction = mantissa.split_once('.').map_or(0, |(_, f)| f.len());
    let fraction = i32::try_from(fraction).unwrap_or(i32::MAX);
    fraction.saturating_sub(exponent.parse().unwrap_or(0))
}

/// `stepUp(count)`, or `stepDown(-count)`, of the control `e` with the value
/// `value`: the new value string, or `None` if the value stays.
/// <https://html.spec.whatwg.org/multipage/input.html#dom-input-stepup>
pub(crate) fn stepped(
    e: &ElementData,
    ty: InputType,
    value: &str,
    count: f64,
) -> Result<Option<String>, StepError> {
    if !has_numbers(ty) {
        return Err(StepError::NotSteppable);
    }
    let mut b = if ty == InputType::Range {
        let (min, max) = range_bounds(e);
        Bounds {
            min: Some(min),
            max: Some(max),
            step: range_step(e),
            base: min,
        }
    } else {
        bounds(e, ty)
    };
    let step = b.step.ok_or(StepError::NoStep)?;
    if ty == InputType::Date(DateType::Time) {
        b.min = b.min.or(Some(0.0));
        b.max = b.max.or(Some(86_399.999));
    }
    // The values that `min`, `max` and `step` allow, nearest to `x`.
    let above = |x: f64| {
        let q = (x - b.base) / step;
        b.base + if is_whole(q) { q.round() } else { q.ceil() } * step
    };
    let below = |x: f64| {
        let q = (x - b.base) / step;
        b.base + if is_whole(q) { q.round() } else { q.floor() } * step
    };
    let (min, max) = (b.min.map(above), b.max.map(below));
    if count == 0.0 || matches!((min, max), (Some(min), Some(max)) if min > max) {
        return Ok(None);
    }
    let before = if ty == InputType::Range {
        value.parse().ok()
    } else {
        numeric(ty, value)
    };
    let start = before.unwrap_or(0.0);
    let mut next = if is_whole((start - b.base) / step) {
        start + count * step
    } else if count > 0.0 {
        above(start)
    } else {
        below(start)
    };
    next = min.map_or(next, |min| next.max(min));
    next = max.map_or(next, |max| next.min(max));
    if before.is_some_and(|v| if count > 0.0 { next < v } else { next > v }) || !next.is_finite() {
        return Ok(None);
    }
    if matches!(ty, InputType::Number | InputType::Range) {
        let places = ["min", "step", "value"]
            .iter()
            .filter_map(|name| e.attr(name))
            .chain([value])
            .map(decimals)
            .max()
            .unwrap_or(0);
        if let Ok(places @ 0..=20) = usize::try_from(places) {
            next = format!("{next:.places$}").parse().unwrap_or(next);
        }
    }
    Ok(Some(from_native(ty, next)))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Extreme numbers of a script give an empty string or a text, and no
    /// overflow.
    #[test]
    fn extreme_numbers() {
        for kind in [
            DateType::Date,
            DateType::Month,
            DateType::Week,
            DateType::Time,
            DateType::DateTimeLocal,
        ] {
            let ty = InputType::Date(kind);
            for x in [f64::MAX, f64::MIN, 1e18, -1e18, 8.64e15, -8.64e15, f64::NAN] {
                let _ = (from_number(ty, x), from_date(ty, x));
            }
            assert_eq!(from_number(ty, f64::NAN), "");
        }
        assert_eq!(from_number(InputType::Date(DateType::Date), 1e20), "");
        assert_eq!(decimals("1e-3"), 3);
        assert_eq!(decimals("1.25e1"), 1);
        assert_eq!(decimals("1e99999999999"), 0);
    }
}
