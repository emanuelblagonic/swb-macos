//! The height of balanced columns (CSS Multicol 1 §7.1,
//! <https://www.w3.org/TR/css-multicol-1/#cf>): the smallest height at which
//! the content fits in the columns without a break that must be avoided.
//!
//! The search starts at the height of the content divided by the number of
//! columns and grows by the smallest height that changes a break. Each step
//! walks the strip once, without making fragments. After
//! [`MAX_STEPS`] steps it doubles the steps until the content fits and then
//! halves the interval, so that it ends after a fixed number of walks,
//! whatever the content is.

use super::Units;
use super::slice::Report;

/// The most steps by the smallest shortage.
const MAX_STEPS: usize = 12;
/// The most doublings and the most halvings: enough for 1/64 px in a strip of 10^7 px.
const MAX_HALVINGS: usize = 30;
/// The most columns that [`lowest`] gives to the runs one by one.
const MAX_EXTRA: usize = 1000;

/// The heights of the content between the forced `breaks` in a strip of
/// `total` px. A break has the end of the content before it and the start
/// of the content after it.
pub(super) fn runs(breaks: &[(f32, f32)], total: f32) -> Vec<f32> {
    let mut breaks = breaks.to_vec();
    breaks.sort_by(|a, b| a.1.total_cmp(&b.1));
    breaks.push((total, total));
    let mut top = 0.0;
    breaks
        .into_iter()
        .map(|(end, next)| {
            let height = (end - top).max(0.0);
            top = next;
            height
        })
        .collect()
}

/// The least height of `count` columns for the content `runs`, which start
/// in a new column each: the runs with the highest columns get the columns
/// that are left.
pub(super) fn lowest(runs: &[f32], count: usize) -> f32 {
    let mut columns = vec![1_usize; runs.len()];
    let height = |columns: &[usize]| {
        runs.iter()
            .zip(columns)
            .map(|(run, n)| run / *n as f32)
            .enumerate()
            .fold((0, 0.0), |a, b| if b.1 > a.1 { b } else { a })
    };
    // Each step visits all runs: many runs and more columns are rare.
    for _ in 0..count.saturating_sub(runs.len()).min(MAX_EXTRA) {
        let (index, _) = height(&columns);
        if let Some(n) = columns.get_mut(index) {
            *n += 1;
        }
    }
    height(&columns).1
}

/// The smallest height from `low` to `high` that `measure` finds good, in
/// whole layout units. `high` always counts as good.
pub(super) fn search(
    (low, high): (f32, f32),
    units: Units,
    measure: &mut dyn FnMut(f32) -> Report,
    good: &dyn Fn(&Report) -> bool,
) -> f32 {
    let unit = units.one();
    let mut height = units.ceil(low);
    for _ in 0..MAX_STEPS {
        if height >= high {
            return high;
        }
        let report = measure(height);
        if good(&report) {
            return height;
        }
        let step = if report.shortage.is_finite() {
            report.shortage
        } else {
            0.0
        };
        height = units.ceil(height + step.max(unit));
    }
    // `height - unit` or less was not good. The next good height is near in
    // most cases: look for it with steps that double.
    let (mut bad, mut best) = (height - unit, high);
    let mut step = (height - units.ceil(low)).max(unit);
    for _ in 0..MAX_HALVINGS {
        let next = units.ceil(bad + step);
        if next >= high {
            break;
        }
        if good(&measure(next)) {
            best = next;
            break;
        }
        bad = next;
        step *= 2.0;
    }
    for _ in 0..MAX_HALVINGS {
        if best - bad <= unit {
            break;
        }
        let middle = units.ceil(bad.midpoint(best));
        if middle >= best {
            break;
        }
        if good(&measure(middle)) {
            best = middle;
        } else {
            bad = middle;
        }
    }
    best
}

#[cfg(test)]
mod tests {
    use super::*;

    fn report(columns: usize, shortage: f32) -> Report {
        Report {
            columns,
            violated: false,
            too_high: None,
            shortage,
        }
    }

    #[test]
    fn finds_the_first_good_height() {
        let mut walks = 0;
        let mut measure = |h: f32| {
            walks += 1;
            report(if h < 40.0 { 4 } else { 3 }, 10.0)
        };
        let height = search((20.0, 90.0), Units::at(1.0), &mut measure, &|r| {
            r.columns <= 3
        });
        assert_eq!(height, 40.0);
        assert_eq!(walks, 3);
    }

    #[test]
    fn many_small_steps_end_in_a_bisection() {
        let mut walks = 0;
        let mut measure = |h: f32| {
            walks += 1;
            report(if h < 777.25 { 4 } else { 3 }, 0.001)
        };
        let height = search((1.0, 100_000.0), Units::at(1.0), &mut measure, &|r| {
            r.columns <= 3
        });
        assert_eq!(height, 777.25);
        assert!(walks < 60, "{walks}");
    }

    #[test]
    fn the_highest_value_needs_no_walk() {
        let height = search((5.0, 5.0), Units::at(1.0), &mut |_| unreachable!(), &|_| {
            false
        });
        assert_eq!(height, 5.0);
    }
}
