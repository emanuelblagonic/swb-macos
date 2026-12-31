//! The text of math functions in specified and computed values: simplified where the terms allow it (CSS
//! Values 4 section 10.10.1, <https://www.w3.org/TR/css-values-4/#calc-simplification>), in the order
//! and with the parentheses of Chrome 159 (measured: `crates/engine/tests/data/math-*.txt`).
//!
//! - Values whose size does not depend on the element are computed: `calc(1in + 1px)` is `calc(97px)`,
//!   `calc(100px * sin(30deg))` is `calc(50px)`.
//! - Sums keep a term for each unit, sorted (the number, the percentage, then the units), and after them
//!   the parts that wait for the element, as written: `calc(4px + min(1em, 20px))`.
//! - Products of numbers are flat, with the constant first: `calc(2 * hypot(3em, 4em))`. A product or a
//!   quotient of two values with units keeps each step: `calc((10px * 2px) / 1px)`.

use swb_css::{BlockKind, ComponentValue, Function, trim_whitespace};

use super::value::{Style, Zero, format_number, split_commas, write_list};
use crate::values::{ComputedCalc, MathFunction, Rounding, Signature};

/// True for the name (in lower case) of a math function.
pub(super) fn is_math(lower: &str) -> bool {
    matches!(lower, "calc" | "min" | "max" | "clamp" | "-webkit-calc")
        || MathFunction::from_name(lower).is_some()
}

/// Writes the math function `f`, whose name in lower case is `lower`.
pub(super) fn write_math(f: &Function, lower: &str, style: Style, out: &mut String) {
    if let Some(sum) = simplified(f, lower) {
        sum.write_whole(out);
        return;
    }
    // Something that swb does not compute: as written, with the spacing normalized.
    out.push_str(if lower == "-webkit-calc" {
        "calc"
    } else {
        lower
    });
    out.push('(');
    for (i, part) in split_commas(&f.arguments).iter().enumerate() {
        if i > 0 {
            out.push_str(", ");
        }
        if let Some(sum) = parse_sum(part) {
            sum.write(out);
            continue;
        }
        // Its numbers are numbers, whatever a bare 0 is around the function.
        let numbers = Style {
            zero: Zero::Number,
            quirky_lengths: false,
            ..style
        };
        write_list(part, numbers, out);
    }
    out.push(')');
}

/// The text of a computed value that depends on a percentage. Lengths are in px there, and functions of
/// percentages alone are computed: `hypot(30%, 40%)` is `50%`.
pub(super) fn computed(calc: &ComputedCalc) -> String {
    let mut sum = computed_sum(calc);
    // `1px * (10% / 1px)` is `10%`: a value that grows with the percentage from a base.
    if sum.is_typed() {
        let at = |basis: f32| f64::from(calc.resolve(basis));
        let (fixed, step) = (at(0.0), at(100.0) - at(0.0));
        let grows = |basis: f32| {
            let want = fixed + step * f64::from(basis) / 100.0;
            (at(basis) - want).abs() <= 1e-5 * want.abs().max(100.0)
        };
        if [200.0, 1000.0, 1e5].into_iter().all(grows) {
            sum = Sum::single("%", step);
            if fixed != 0.0 {
                sum = sum.add(Sum::single("px", fixed), false);
            }
        }
    }
    if sum.terms.iter().any(|(_, value)| value.is_nan()) {
        return "0%".to_owned();
    }
    // `calc(0% + 0px)`, measured in Chromium 148.
    if sum.terms.len() > 1 && sum.parts.is_empty() && sum.terms.iter().all(|term| term.1 == 0.0) {
        return "0px".to_owned();
    }
    // `calc(10% + 0px)` is `10%`, but `calc(0% + 5px)` keeps its percentage.
    if sum.terms.iter().any(|(unit, _)| unit == "%") {
        sum.terms
            .retain(|(unit, value)| unit == "%" || *value != 0.0);
    }
    for (_, value) in &mut sum.terms {
        *value = value.clamp(f32::MIN.into(), f32::MAX.into());
    }
    let mut out = String::new();
    match (sum.terms.as_slice(), sum.parts.as_slice()) {
        ([_], []) => sum.write(&mut out),
        _ => sum.write_whole(&mut out),
    }
    out
}

fn computed_sum(calc: &ComputedCalc) -> Sum {
    let sums = |items: &[ComputedCalc]| items.iter().map(computed_sum).collect::<Vec<_>>();
    match calc {
        ComputedCalc::Px(v) => Sum::single("px", f64::from(*v)),
        ComputedCalc::Percent(v) => Sum::single("%", f64::from(*v) * 100.0),
        ComputedCalc::Number(v) => Sum::single("", f64::from(*v)),
        ComputedCalc::Sum(items) => items
            .iter()
            .map(computed_sum)
            .reduce(|a, b| a.add(b, false))
            .unwrap_or_default(),
        ComputedCalc::Product(a, b) => computed_sum(a).combine(computed_sum(b), false),
        ComputedCalc::Quotient(a, b) => computed_sum(a).combine(computed_sum(b), true),
        ComputedCalc::Min(items) => Choice::Min.of(&sums(items), Stage::Computed),
        ComputedCalc::Max(items) => Choice::Max.of(&sums(items), Stage::Computed),
        ComputedCalc::Clamp(low, value, high) => {
            let sums = [low, value, high].map(|part| computed_sum(part));
            Choice::Clamp.of(&sums, Stage::Computed)
        }
        ComputedCalc::Function(function, args) => {
            function_of(*function, sums(args), Stage::Computed)
        }
    }
}

/// Where the text is.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Stage {
    /// In a declaration: a function of percentages stays.
    Specified,
    /// In a computed value: a function of percentages is one.
    Computed,
}

/// A sum during its simplification.
#[derive(Clone, Debug, Default)]
struct Sum {
    /// The value of each unit ("" for numbers, "%" for percentages), in the order of their appearance.
    terms: Vec<(String, f64)>,
    /// The parts that wait for the element.
    parts: Vec<Part>,
}

/// A part of a sum that depends on the element.
#[derive(Clone, Debug)]
struct Part {
    /// True if it is subtracted.
    negative: bool,
    /// The power of its unit: 0 for a number, 1 for a length, an angle and so on.
    power: i32,
    form: Form,
}

#[derive(Clone, Debug)]
enum Form {
    /// A function or a keyword. Chrome writes some functions without `calc()` around them (`bare`).
    Function { text: String, bare: bool },
    /// Numbers, of which one can have a unit: the constant, then the others (true: divided by it).
    Product {
        by: (String, f64),
        factors: Vec<(bool, String)>,
    },
    /// A product or a quotient of values with units, or a sum with one.
    Typed(Operand),
}

/// A text that grows at its end, with parentheses that are written once: each step of
/// `1em / 1px + 1 + 1 ...` puts all that is before it in parentheses.
#[derive(Clone, Debug, Default)]
struct Operand {
    /// The parentheses that open before the text.
    opens: usize,
    text: String,
}

impl Operand {
    /// The operand ` <operator> right` after this one.
    fn followed_by(mut self, operator: char, right: &Operand) -> Operand {
        self.text.push(' ');
        self.text.push(operator);
        self.text.push(' ');
        right.write(&mut self.text);
        self
    }

    fn in_parentheses(mut self) -> Operand {
        self.opens += 1;
        self.text.push(')');
        self
    }

    fn write(&self, out: &mut String) {
        out.extend(std::iter::repeat_n('(', self.opens));
        out.push_str(&self.text);
    }
}

impl Sum {
    fn single(unit: &str, value: f64) -> Sum {
        Sum {
            terms: vec![(unit.to_owned(), value)],
            parts: Vec::new(),
        }
    }

    fn part(power: i32, form: Form) -> Sum {
        Sum {
            terms: Vec::new(),
            parts: vec![Part {
                negative: false,
                power,
                form,
            }],
        }
    }

    fn add(mut self, other: Sum, negate: bool) -> Sum {
        // Chrome leaves a sum in the order of the source once a step with units is in it.
        if self.is_typed() || other.is_typed() {
            let sign = if negate { '-' } else { '+' };
            let power = self.power();
            let text = self.into_operand().followed_by(sign, &other.into_operand());
            return Sum::part(power, Form::Typed(text));
        }
        for (unit, value) in other.terms {
            let value = if negate { -value } else { value };
            match self.terms.iter_mut().find(|(u, _)| *u == unit) {
                Some(term) => term.1 += value,
                None => self.terms.push((unit, value)),
            }
        }
        self.parts.extend(other.parts.into_iter().map(|part| Part {
            negative: part.negative != negate,
            ..part
        }));
        self
    }

    /// The number if the sum is a plain number.
    fn number(&self) -> Option<f64> {
        match self.terms.as_slice() {
            [(unit, value)] if unit.is_empty() && self.parts.is_empty() => Some(*value),
            _ => None,
        }
    }

    /// The unit and the value if the sum is one term whose size does not depend on the element: a
    /// number, or a dimension with a unit that [`canonical`] knows.
    fn constant(&self) -> Option<(&str, f64)> {
        match self.terms.as_slice() {
            [(unit, value)]
                if self.parts.is_empty() && matches!(unit.as_str(), "" | "px" | "deg" | "s") =>
            {
                Some((unit, *value))
            }
            _ => None,
        }
    }

    fn power(&self) -> i32 {
        match (self.terms.first(), self.parts.first()) {
            (Some((unit, _)), _) => i32::from(!unit.is_empty()),
            (None, Some(part)) => part.power,
            (None, None) => 0,
        }
    }

    /// True if a step of values with units is in the sum: `add` makes one part of such a sum.
    fn is_typed(&self) -> bool {
        matches!(
            self.parts.as_slice(),
            [Part {
                form: Form::Typed(_),
                ..
            }]
        )
    }

    /// `self * other`, or `self / other`.
    fn combine(self, other: Sum, divide: bool) -> Sum {
        match (self.number(), other.number()) {
            // After a step with units a divisor is a factor: `(100vw / 1px) * 0.5`.
            (_, Some(n)) if divide && self.is_typed() => {
                self.times(Sum::single("", 1.0 / n), false)
            }
            (_, Some(n)) if divide => self.scale(1.0 / n),
            (_, Some(n)) if !self.is_typed() => self.scale(n),
            (Some(n), None) if !divide && !other.is_typed() => other.scale(n),
            _ => self.times(other, divide),
        }
    }

    fn scale(mut self, factor: f64) -> Sum {
        if self.parts.is_empty() {
            for term in &mut self.terms {
                term.1 *= factor;
            }
            return self;
        }
        if factor == 1.0 {
            return self;
        }
        self.times(Sum::single("", factor), false)
    }

    /// `self * other`, or `self / other`, of which at least one is not constant.
    fn times(self, other: Sum, divide: bool) -> Sum {
        let (power, other_power) = (self.power(), other.power());
        let power = if divide {
            power.saturating_sub(other_power)
        } else {
            power.saturating_add(other_power)
        };
        let flat = !self.is_typed()
            && !other.is_typed()
            && (other_power == 0 || (!divide && self.power() == 0));
        if !flat {
            let sign = if divide { '/' } else { '*' };
            let text = self.into_operand().followed_by(sign, &other.into_operand());
            return Sum::part(power, Form::Typed(text));
        }
        let mut by = (String::new(), 1.0);
        let mut factors = Vec::new();
        self.collect_factors(false, &mut by, &mut factors);
        other.collect_factors(divide, &mut by, &mut factors);
        // A lone function with the factor 1 is the function: `0.5 * (2 * abs(1em))`.
        if by.0.is_empty()
            && by.1 == 1.0
            && let Some((_, text)) =
                factors.pop_if(|(divide, text)| !*divide && !text.starts_with('('))
        {
            if factors.is_empty() {
                let bare = is_bare(&text);
                return Sum::part(power, Form::Function { text, bare });
            }
            factors.push((false, text));
        }
        Sum::part(power, Form::Product { by, factors })
    }

    fn collect_factors(
        mut self,
        divide: bool,
        by: &mut (String, f64),
        factors: &mut Vec<(bool, String)>,
    ) {
        if let ([(unit, value)], []) = (self.terms.as_slice(), self.parts.as_slice()) {
            by.1 = if divide { by.1 / value } else { by.1 * value };
            by.0.push_str(unit);
            return;
        }
        if self.terms.is_empty()
            && !divide
            && let [
                Part {
                    form:
                        Form::Product {
                            by: inner,
                            factors: more,
                        },
                    negative: false,
                    ..
                },
            ] = self.parts.as_mut_slice()
        {
            by.1 *= inner.1;
            by.0.push_str(&inner.0);
            if factors.is_empty() {
                // The left side of a long product is not copied at each step.
                *factors = std::mem::take(more);
            } else {
                factors.append(more);
            }
            return;
        }
        let mut text = String::new();
        self.into_operand().write(&mut text);
        factors.push((divide, text));
    }

    /// The text as an operand: in parentheses if it has an operator.
    fn into_operand(mut self) -> Operand {
        if self.is_typed()
            && let Some(Part {
                form: Form::Typed(text),
                ..
            }) = self.parts.pop()
        {
            return text.in_parentheses();
        }
        let mut text = Operand::default();
        self.write(&mut text.text);
        let plain = match (self.terms.as_slice(), self.parts.as_slice()) {
            ([_], []) => true,
            ([], [part]) => !part.negative && matches!(part.form, Form::Function { .. }),
            _ => false,
        };
        if plain { text } else { text.in_parentheses() }
    }

    /// Writes the sum in `calc()`, or as the function that it is.
    fn write_whole(&self, out: &mut String) {
        if let (
            [],
            [
                Part {
                    form: Form::Function { text, bare: true },
                    ..
                },
            ],
        ) = (self.terms.as_slice(), self.parts.as_slice())
        {
            out.push_str(text);
            return;
        }
        out.push_str("calc(");
        self.write(out);
        out.push(')');
    }

    /// The terms in the order of CSS Values 4 section 10.13: the number, the percentage, then the
    /// dimensions by unit; after them the parts that depend on the element.
    fn write(&self, out: &mut String) {
        if self.terms.is_empty() && self.parts.is_empty() {
            out.push('0');
            return;
        }
        let mut terms: Vec<&(String, f64)> = self.terms.iter().collect();
        terms.sort_by_key(|(unit, _)| rank(unit));
        for (i, (unit, value)) in terms.into_iter().enumerate() {
            let mut value = *value;
            if i > 0 {
                out.push_str(if value < 0.0 { " - " } else { " + " });
                value = value.abs();
            }
            write_constant(unit, value, out);
        }
        let single = self.terms.len() + self.parts.len() == 1;
        for (i, part) in self.parts.iter().enumerate() {
            let first = i == 0 && self.terms.is_empty();
            out.push_str(match (first, part.negative) {
                (true, false) => "",
                (true, true) => "-1 * ",
                (false, false) => " + ",
                (false, true) => " - ",
            });
            part.write(!single, out);
        }
    }
}

impl Part {
    /// Writes the part without its sign; a product is in parentheses if `inner`.
    fn write(&self, inner: bool, out: &mut String) {
        let inner = inner || self.negative;
        match &self.form {
            Form::Typed(text) if inner => {
                out.push('(');
                text.write(out);
                out.push(')');
            }
            Form::Typed(text) => text.write(out),
            Form::Function { text, .. } => out.push_str(text),
            Form::Product { by, factors } => {
                if inner {
                    out.push('(');
                }
                let mut first = true;
                // The constant 1 is left out, but not before a divisor.
                if !by.0.is_empty() || by.1 != 1.0 || factors.first().is_none_or(|f| f.0) {
                    write_constant(&by.0, by.1, out);
                    first = false;
                }
                for (divide, text) in factors {
                    if !first {
                        out.push_str(if *divide { " / " } else { " * " });
                    }
                    first = false;
                    out.push_str(text);
                }
                if inner {
                    out.push(')');
                }
            }
        }
    }
}

/// Writes a constant term: `5px`, `infinity * 1px` (CSS Values 4 section 10.13).
fn write_constant(unit: &str, value: f64, out: &mut String) {
    if value.is_finite() {
        out.push_str(&format_number(value));
        out.push_str(unit);
        return;
    }
    out.push_str(match value {
        f64::INFINITY => "infinity",
        f64::NEG_INFINITY => "-infinity",
        _ => "NaN",
    });
    if !unit.is_empty() {
        out.push_str(" * 1");
        out.push_str(unit);
    }
}

/// The canonical unit of the kind of `unit` (lower case; CSS Values 4 section 10.10.1) and the
/// size of `unit` in it, for the units whose size does not depend on the element. Others stay.
fn canonical(unit: &str) -> (&str, f64) {
    match unit {
        "in" => ("px", 96.0),
        "cm" => ("px", 96.0 / 2.54),
        "mm" => ("px", 96.0 / 25.4),
        "q" => ("px", 96.0 / 101.6),
        "pt" => ("px", 96.0 / 72.0),
        "pc" => ("px", 16.0),
        "grad" => ("deg", 0.9),
        "rad" => ("deg", 180.0 / std::f64::consts::PI),
        "turn" => ("deg", 360.0),
        "ms" => ("s", 0.001),
        other => (other, 1.0),
    }
}

fn rank(unit: &str) -> (u8, String) {
    match unit {
        "" => (0, String::new()),
        "%" => (1, String::new()),
        other => (2, other.to_owned()),
    }
}

/// True for the text of a function that Chrome writes without `calc()` around it: not the functions
/// that take or give only numbers and angles (`sin()`, `atan2()`, `pow()`, ...).
fn is_bare(text: &str) -> bool {
    let name = text.split('(').next().unwrap_or_default();
    text.contains('(')
        && MathFunction::from_name(name).is_none_or(|function| {
            matches!(
                function.signature(),
                Signature::Same | Signature::SameToNumber
            )
        })
}

/// The simplified function `f` (`lower` is its name); `None` if it has something that swb does not know.
fn simplified(f: &Function, lower: &str) -> Option<Sum> {
    if matches!(lower, "calc" | "-webkit-calc") {
        return parse_sum(trim_whitespace(&f.arguments));
    }
    let mut parts = split_commas(&f.arguments);
    let choice = match lower {
        "min" => Choice::Min,
        "max" => Choice::Max,
        // A `clamp()` with one end is a `min()` or `max()`, and without ends it is its value.
        "clamp" => {
            let no_high = parts.pop_if(|part| is_none(part)).is_some();
            let no_low = parts.first().is_some_and(|part| is_none(part));
            if no_low {
                parts.remove(0);
            }
            match (no_low, no_high) {
                (false, false) => Choice::Clamp,
                (false, true) => Choice::Max,
                (true, false) => Choice::Min,
                (true, true) => return parse_sum(parts.first()?),
            }
        }
        _ => {
            let mut function = MathFunction::from_name(lower)?;
            if let (MathFunction::Round(_), Some([ComponentValue::Ident(word)])) =
                (function, parts.first())
                && let Some(rounding) = Rounding::from_name(&word.to_ascii_lowercase())
            {
                function = MathFunction::Round(rounding);
                parts.remove(0);
            }
            return Some(function_of(function, sums(&parts)?, Stage::Specified));
        }
    };
    Some(choice.of(&sums(&parts)?, Stage::Specified))
}

fn sums(parts: &[&[ComponentValue]]) -> Option<Vec<Sum>> {
    parts.iter().map(|part| parse_sum(part)).collect()
}

/// The functions that choose one of their values.
#[derive(Clone, Copy)]
enum Choice {
    Min,
    Max,
    Clamp,
}

impl Choice {
    /// The function of `sums`.
    fn of(self, sums: &[Sum], stage: Stage) -> Sum {
        let value = |values: &[f64]| match (self, values) {
            (Self::Min, _) => values.iter().copied().reduce(|a, b| or_nan(a, b, f64::min)),
            (Self::Max, _) => values.iter().copied().reduce(|a, b| or_nan(a, b, f64::max)),
            (Self::Clamp, [low, value, high]) => {
                Some(or_nan(or_nan(*value, *high, f64::min), *low, f64::max))
            }
            (Self::Clamp, _) => None,
        };
        if let Some((unit, values)) = constants(sums, stage == Stage::Computed)
            && let Some(value) = value(&values)
        {
            return Sum::single(&unit, value);
        }
        let name = match self {
            Self::Min => "min",
            Self::Max => "max",
            Self::Clamp => "clamp",
        };
        unresolved(name, sums, sums.first().map_or(0, Sum::power))
    }
}

/// A function of [`MathFunction`].
fn function_of(mut function: MathFunction, mut sums: Vec<Sum>, stage: Stage) -> Sum {
    let signature = function.signature();
    // Chrome computes `progress()` of percentages also in a declaration.
    let percentages = function == MathFunction::Progress
        || (signature == Signature::Same && stage == Stage::Computed);
    if let Some((unit, values)) = constants(&sums, percentages) {
        if unit == "deg" {
            function = function.of_degrees();
        }
        let unit = match signature {
            Signature::Same => unit.as_str(),
            Signature::NumbersToAngle | Signature::SameToAngle => "deg",
            _ => "",
        };
        return Sum::single(unit, function.apply(&values));
    }
    let mut name = format!("{}(", function.name());
    if let MathFunction::Round(rounding) = function {
        if rounding != Rounding::Nearest {
            name.push_str(rounding.name());
            name.push_str(", ");
        }
        // `round(x, 1)` is `round(x)`.
        if sums.get(1).and_then(Sum::number) == Some(1.0) {
            sums.truncate(1);
        }
    }
    let power = match signature {
        Signature::Same => sums.first().map_or(0, Sum::power),
        Signature::NumbersToAngle | Signature::SameToAngle => 1,
        _ => 0,
    };
    unresolved_from(name, &sums, power)
}

/// A function that waits for the element or the layout.
fn unresolved(name: &str, sums: &[Sum], power: i32) -> Sum {
    unresolved_from(format!("{name}("), sums, power)
}

/// As `unresolved`; `text` is the text before the values.
fn unresolved_from(mut text: String, sums: &[Sum], power: i32) -> Sum {
    for (i, sum) in sums.iter().enumerate() {
        if i > 0 {
            text.push_str(", ");
        }
        sum.write(&mut text);
    }
    text.push(')');
    let bare = is_bare(&text);
    Sum::part(power, Form::Function { text, bare })
}

/// True for the keyword `none` as an end of `clamp()`.
fn is_none(part: &[ComponentValue]) -> bool {
    matches!(part, [value] if value.is_ident("none"))
}

/// `choose(a, b)`, or NaN if one of them is NaN, as the functions pass it on.
fn or_nan(a: f64, b: f64, choose: fn(f64, f64) -> f64) -> f64 {
    if a.is_nan() || b.is_nan() {
        f64::NAN
    } else {
        choose(a, b)
    }
}

/// The unit and the values of `sums`; `None` if one of them depends on the element, or on a percentage
/// without `percentages`, or their units differ.
fn constants(sums: &[Sum], percentages: bool) -> Option<(String, Vec<f64>)> {
    let constant = |sum: &Sum| match sum.terms.as_slice() {
        [(unit, value)] if percentages && unit == "%" && sum.parts.is_empty() => {
            Some(("%".to_owned(), *value))
        }
        _ => sum.constant().map(|(unit, value)| (unit.to_owned(), value)),
    };
    let constants: Vec<(String, f64)> = sums.iter().map(constant).collect::<Option<_>>()?;
    let unit = constants.first()?.0.clone();
    if constants.iter().any(|(other, _)| *other != unit) {
        return None;
    }
    Some((
        unit,
        constants.into_iter().map(|(_, value)| value).collect(),
    ))
}

/// Parses a sum of products. `None` if a part of it is unknown (`var()`, a function that is not math).
fn parse_sum(values: &[ComponentValue]) -> Option<Sum> {
    let tokens: Vec<&ComponentValue> = values
        .iter()
        .filter(|v| !matches!(v, ComponentValue::Whitespace))
        .collect();
    let mut pos = 0;
    let sum = sum_at(&tokens, &mut pos)?;
    (pos == tokens.len()).then_some(sum)
}

/// More than the units of CSS.
const MAX_UNITS: usize = 100;

fn sum_at(tokens: &[&ComponentValue], pos: &mut usize) -> Option<Sum> {
    let mut sum = product_at(tokens, pos)?;
    loop {
        let negate = match tokens.get(*pos) {
            Some(ComponentValue::Delim('+')) => false,
            Some(ComponentValue::Delim('-')) => true,
            _ => return Some(sum),
        };
        *pos += 1;
        sum = sum.add(product_at(tokens, pos)?, negate);
        // More units than there are: names that are none.
        if sum.terms.len() > MAX_UNITS {
            return None;
        }
    }
}

fn product_at(tokens: &[&ComponentValue], pos: &mut usize) -> Option<Sum> {
    let mut value = factor_at(tokens, pos)?;
    loop {
        let divide = match tokens.get(*pos) {
            Some(ComponentValue::Delim('*')) => false,
            Some(ComponentValue::Delim('/')) => true,
            _ => return Some(value),
        };
        *pos += 1;
        let right = factor_at(tokens, pos)?;
        value = value.combine(right, divide);
    }
}

fn factor_at(tokens: &[&ComponentValue], pos: &mut usize) -> Option<Sum> {
    let token = tokens.get(*pos)?;
    *pos += 1;
    match token {
        ComponentValue::Number(n) => Some(Sum::single("", f64::from(n.value))),
        ComponentValue::Percentage(n) => Some(Sum::single("%", f64::from(n.value))),
        ComponentValue::Dimension { number, unit } => {
            let lower = unit.to_ascii_lowercase();
            let (unit, size) = canonical(&lower);
            Some(Sum::single(unit, f64::from(number.value) * size))
        }
        ComponentValue::Ident(name) => {
            let name = name.to_ascii_lowercase();
            Some(match name.as_str() {
                "infinity" => Sum::single("", f64::INFINITY),
                "-infinity" => Sum::single("", f64::NEG_INFINITY),
                "nan" => Sum::single("", f64::NAN),
                "pi" => Sum::single("", std::f64::consts::PI),
                "e" => Sum::single("", std::f64::consts::E),
                // A channel of a relative color.
                _ => Sum::part(
                    0,
                    Form::Function {
                        text: name,
                        bare: false,
                    },
                ),
            })
        }
        ComponentValue::Block(block) if block.kind == BlockKind::Paren => {
            parse_sum(&block.contents)
        }
        ComponentValue::Function(f) => {
            let lower = f.name.to_ascii_lowercase();
            is_math(&lower).then(|| simplified(f, &lower)).flatten()
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The text that Chrome 159 gives; more lines are in `crates/engine/tests/data/math-*.txt`.
    #[test]
    fn functions_that_wait_for_the_element() {
        for (css, text) in [
            ("calc(hypot(3em, 4em) / 2)", "calc(0.5 * hypot(3em, 4em))"),
            ("calc(0.5 * (2 * abs(1em)))", "abs(1em)"),
            ("calc(1em - 2 * abs(-2em))", "calc(1em - (2 * abs(-2em)))"),
            (
                "calc((1em + 10px) * sign(1em) * 2)",
                "calc(2 * (1em + 10px) * sign(1em))",
            ),
            ("calc(10px * 2px / 1px)", "calc((10px * 2px) / 1px)"),
            (
                "calc(1px * (100vw / 1px / 2))",
                "calc(1px * ((100vw / 1px) * 0.5))",
            ),
            ("calc(2 / sign(1em) * 3)", "calc(6 / sign(1em))"),
            ("calc(1 / sign(1em))", "calc(1 / sign(1em))"),
            (
                "calc(10px - (1em - 2 * abs(1em)))",
                "calc(-1em + 10px + (2 * abs(1em)))",
            ),
            (
                "calc((2 + 1em / 1px + 3) * 1px)",
                "calc(((2 + (1em / 1px)) + 3) * 1px)",
            ),
            ("calc(1px * (2in / 1in))", "calc(1px * (192px / 96px))"),
            ("round(nearest, 1em, 1px)", "round(1em, 1px)"),
            ("round(up, 1em / 3px, 1)", "round(up, 1em / 3px)"),
            ("sin(1em / 1px)", "calc(sin(1em / 1px))"),
            ("calc(2 * (b + 5))", "calc(2 * (5 + b))"),
            ("calc(r)", "calc(r)"),
            ("clamp(none, min(1em, 10%), none)", "min(1em, 10%)"),
            ("max(1px, var(--a, 2px))", "max(1px, var(--a, 2px))"),
        ] {
            assert_eq!(text_of(css), text, "{css}");
        }
    }

    fn text_of(css: &str) -> String {
        let values = swb_css::parse_component_values(css);
        let [ComponentValue::Function(f)] = values.as_slice() else {
            panic!("{css:.80}");
        };
        let mut out = String::new();
        write_math(f, &f.name.to_ascii_lowercase(), Style::LENGTH, &mut out);
        out
    }

    /// Work that grows with the square of the length takes minutes here.
    #[test]
    fn long_sums_and_products_take_linear_time() {
        let long = |first: &str, step: &str| {
            text_of(&format!("calc({first}{})", step.repeat(100_000))).len()
        };
        assert!(long("10px * 2px / 1px", " + 1px") > 700_000);
        assert!(long("1em / 1px", " * (1em / 1px)") > 1_000_000);
        assert!(long("sign(1em)", " * sign(1em)") > 1_000_000);
        assert!(long("abs(1em)", " + abs(1em)") > 1_000_000);
        assert!(long("abs(1em)", " * 2 * 0.5") > 5);
    }
}
