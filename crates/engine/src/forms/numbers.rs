//! The numbers and dates of input controls for scripts (HTML §4.10.5.4,
//! <https://html.spec.whatwg.org/multipage/input.html#common-input-element-apis>;
//! ADR 0013 amendment of M26 step 5b): `valueAsNumber`, `valueAsDate`,
//! `stepUp()` and `stepDown()`.
//!
//! The unit of the API is milliseconds for dates and times and months for
//! `month`; the arithmetic of `min`, `max` and `step` is in the unit of
//! `values::native_value`. Measured in Chromium 148 (probe
//! `dom-control-members`): a number becomes the nearest month (halves away
//! from 0) and the day, week or millisecond that contains it (a
//! `datetime-local` rounds to the millisecond); a time wraps at midnight; an
//! empty control steps from 0 and always gets a value; a result has no more
//! decimals than its operands (`0.1` two steps up is `0.3`). A value that is
//! not on a step goes to the next step in the direction and that counts as
//! one step; the value of a number stays in the range of a double; the
//! dates stay in the range that a date can have (`0001-01-01` to
//! `275760-09-13`).

use std::fmt::Write as _;

use swb_dom::{ElementData, float_text, is_valid_float};
use swb_web::StepError;

use super::validity::{Bounds, bounds, is_whole, numeric};
use super::values::{
    civil_from_days, days_from_civil, native_value, range_base, range_bounds, range_step,
};
use super::{DateType, InputType};

const DAY_MS: f64 = 86_400_000.0;

/// `valueAsNumber` of a control with the value `value`: `None` for a type
/// without numbers and for a value that is none.
pub(crate) fn as_number(ty: InputType, value: &str) -> Option<f64> {
    // `+ 0.0` turns -0 into 0.
    number_of(ty, value).map(|x| x + 0.0)
}

fn number_of(ty: InputType, value: &str) -> Option<f64> {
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
    // A `datetime-local` takes the nearest millisecond (halves away from 0).
    let ms = if kind == DateType::DateTimeLocal {
        ms.round()
    } else {
        ms
    };
    // `rem_euclid` of a double is exact (fmod), also for 1e20.
    let time = ms.rem_euclid(DAY_MS);
    if kind == DateType::Time {
        return time_text(time, true);
    }
    let days = ((ms - time) / DAY_MS).round();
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
            format!("{year:04}-{month:02}-{day:02}T{}", time_text(time, false))
        }
        _ => format!("{year:04}-{month:02}-{day:02}"),
    }
}

/// A time of day in milliseconds as `HH:MM`, with the seconds if they are
/// not zero and the milliseconds if they are not zero: three digits for a
/// `time` (`10:00:00.500`), without the trailing zeros for a `datetime-local`
/// (`10:00:00.5`; both measured in Chromium 148).
pub(super) fn time_text(ms: f64, padded: bool) -> String {
    let ms = (ms.floor() as i64).rem_euclid(86_400_000);
    let mut out = format!("{:02}:{:02}", ms / 3_600_000, ms / 60_000 % 60);
    if ms % 60_000 != 0 {
        let _ = write!(out, ":{:02}", ms / 1000 % 60);
    }
    if ms % 1000 != 0 {
        if padded {
            let _ = write!(out, ".{:03}", ms % 1000);
        } else {
            let fraction = format!("{:03}", ms % 1000);
            let _ = write!(out, ".{}", fraction.trim_end_matches('0'));
        }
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

/// The least and the greatest value that stepping can reach, in the unit of
/// `step`, when `min` and `max` do not say: the numbers of a double and the
/// dates and times that a control can have (measured in Chromium 148).
fn implicit_limits(ty: InputType) -> (f64, f64) {
    let native = |kind, min: &str, max: &str| {
        (
            native_value(kind, min).unwrap_or(f64::MIN),
            native_value(kind, max).unwrap_or(f64::MAX),
        )
    };
    match ty {
        InputType::Date(kind @ DateType::Date) => native(kind, "0001-01-01", "275760-09-13"),
        InputType::Date(kind @ DateType::Month) => native(kind, "0001-01", "275760-09"),
        InputType::Date(kind @ DateType::Week) => native(kind, "0001-W01", "275760-W37"),
        InputType::Date(kind @ DateType::DateTimeLocal) => {
            native(kind, "0001-01-01T00:00", "275760-09-13T00:00")
        }
        InputType::Date(DateType::Time) => (0.0, 86_399.999),
        _ => (-f64::MAX, f64::MAX),
    }
}

/// `stepUp(count)`, or `stepDown(-count)`, of the control `e` with the value
/// `value`: the new value string, or `None` if the value stays.
/// <https://html.spec.whatwg.org/multipage/input.html#dom-input-stepup>
///
/// Differs from the standard in what Chromium 148 does (measured): a value
/// that is not on a step goes to the next step in the direction, which
/// counts as one step, and is then written even if that moves it against the
/// direction (`10` with `max=10` and `step=3` steps up to `9`); a value on a
/// step is not stepped against the direction; a result that clamps or
/// changes is written, an equal one is not.
pub(crate) fn stepped(
    e: &ElementData,
    ty: InputType,
    value: &str,
    count: f64,
) -> Result<Option<String>, StepError> {
    if !has_numbers(ty) {
        return Err(StepError::NotSteppable);
    }
    let b = if ty == InputType::Range {
        let (min, max) = range_bounds(e);
        Bounds {
            min: Some(min),
            max: Some(max),
            step: range_step(e),
            base: range_base(e),
        }
    } else {
        bounds(e, ty)
    };
    let step = b.step.ok_or(StepError::NoStep)?;
    Ok(steps_from(e, ty, value, count, (b, step)))
}

/// The value that an arrow gives a number field (`<input type=number>`): one step more
/// than `value`, or one less (`down`). `None` if the value stays. Without steps
/// (`step=any`) an arrow adds or takes 1 (measured in Chrome 159).
pub(crate) fn stepped_by_user(e: &ElementData, value: &str, down: bool) -> Option<String> {
    let ty = InputType::Number;
    let mut b = bounds(e, ty);
    let step = b.step.unwrap_or_else(|| {
        b.base = numeric(ty, value).unwrap_or(0.0);
        1.0
    });
    let count = if down { -1.0 } else { 1.0 };
    // At a limit nothing happens.
    steps_from(e, ty, value, count, (b, step))
        .filter(|next| numeric(ty, next) != numeric(ty, value))
}

/// The value `count` steps from `value` within the bounds; `None` if it stays.
fn steps_from(
    e: &ElementData,
    ty: InputType,
    value: &str,
    count: f64,
    (mut b, step): (Bounds, f64),
) -> Option<String> {
    let (least, greatest) = implicit_limits(ty);
    b.min = b.min.or(Some(least));
    b.max = b.max.or(Some(greatest));
    // The distance of `x` from the base in steps (the difference of two
    // doubles overflows for `-1.7e308` and `5e307`).
    let steps_from_base = |x: f64| {
        let d = x - b.base;
        if d.is_finite() {
            d / step
        } else {
            x / step - b.base / step
        }
    };
    // The values that `min`, `max` and `step` allow, nearest to `x`.
    let above = |x: f64| {
        let q = steps_from_base(x);
        // `mul_add` has no overflow in between (`-1e308 + 2 * 1e308`).
        (if is_whole(q) { q.round() } else { q.ceil() }).mul_add(step, b.base)
    };
    let below = |x: f64| {
        let q = steps_from_base(x);
        (if is_whole(q) { q.round() } else { q.floor() }).mul_add(step, b.base)
    };
    let (min, max) = (b.min.map(above), b.max.map(below));
    if count == 0.0 || matches!((min, max), (Some(min), Some(max)) if min > max) {
        return None;
    }
    let before = if ty == InputType::Range {
        value.parse().ok()
    } else {
        numeric(ty, value)
    };
    let start = before.unwrap_or(0.0);
    let up = count > 0.0;
    let aligned = is_whole(steps_from_base(start));
    let mut next = if aligned {
        count.mul_add(step, start)
    } else {
        let snapped = if up { above(start) } else { below(start) };
        (count - count.signum()).mul_add(step, snapped)
    };
    let mut clamped = false;
    if let Some(min) = min.filter(|&min| next < min) {
        (next, clamped) = (min, true);
    }
    if let Some(max) = max.filter(|&max| next > max) {
        (next, clamped) = (max, true);
    }
    let against = |v: f64| if up { next < v } else { next > v };
    if !next.is_finite()
        || before.is_some_and(|v| (aligned && against(v)) || (!clamped && next == v))
    {
        return None;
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
    Some(from_native(ty, next))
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

    fn input(attrs: &[(&str, &str)]) -> ElementData {
        use swb_dom::{Attribute, LocalName, QualName, ns};
        let attrs = attrs
            .iter()
            .map(|(name, value)| Attribute {
                name: QualName::new(None, ns!(), LocalName::from(*name)),
                value: (*value).to_owned(),
            })
            .collect();
        let name = QualName::new(None, ns!(html), LocalName::from("input"));
        ElementData::new(name, attrs)
    }

    fn step(attrs: &[(&str, &str)], ty: InputType, count: f64) -> Option<String> {
        let e = input(attrs);
        let value = e.attr("value").unwrap_or("").to_owned();
        stepped(&e, ty, &value, count).unwrap()
    }

    /// A step past the range of a double stops at the last step that fits.
    #[test]
    fn steps_stay_in_the_range_of_a_double() {
        let n = InputType::Number;
        let a = [("value", "-1e308"), ("step", "1e308")];
        assert_eq!(step(&a, n, 2.0).as_deref(), Some("1e+308"));
        let b = [("value", "5e307"), ("step", "1e308")];
        assert_eq!(step(&b, n, 8.0).as_deref(), Some("1.5e+308"));
        assert_eq!(step(&b, n, -8.0).as_deref(), Some("-1.5e+308"));
    }
}
