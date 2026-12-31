//! Math functions: `calc()`, `min()`, `max()`, `clamp()` and the functions of [`MathFunction`].
//! <https://www.w3.org/TR/css-values-4/#math>
//!
//! One parser serves three domains ([`MathDomain`]): lengths, resolved at computed-value or used time,
//! and values without a context (numbers, percentages, times and angles), evaluated at parse time. The
//! arithmetic is that of IEEE 754.
//!
//! Values with units can be multiplied and divided by each other (`calc(100px / 1px)`), so the parser
//! tracks the power of each unit ([`Units`]); the result of the whole must be a type of CSS.
//! <https://www.w3.org/TR/css-values-4/#calc-type-checking>
//!
//! A length that depends on the element or the window can also give a number or an angle
//! (`opacity: calc(1em / 32px)`), which swb evaluates at parse time. Such a declaration waits for the
//! element as one with `var()` does; then its lengths are known ([`with_known_lengths`]).

use swb_css::{BlockKind, ComponentValue, ParseError, Parser};

use super::{ParseResult, angle_to_degrees};
use crate::values::{
    CalcNode, Length, LengthContext, LengthUnit, MathFunction, Rounding, Signature,
    SpecifiedLengthPercentage,
};

/// True for the name of a math function.
pub(super) fn is_math_function(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    matches!(
        name.as_str(),
        "calc" | "-webkit-calc" | "-moz-calc" | "min" | "max" | "clamp"
    ) || MathFunction::from_name(&name).is_some()
}

/// The type of a whole math expression.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CalcKind {
    /// A plain number.
    Number,
    /// A length.
    Length,
    /// A percentage.
    Percentage,
    /// A length that depends on a percentage.
    LengthPercentage,
    /// A time, in seconds.
    Time,
    /// An angle, in degrees.
    Angle,
    /// An angle that depends on a percentage of one turn (only in [`MathDomain::Angles`]).
    AnglePercentage,
}

/// What a math expression is for: which percentages it takes and how it computes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum MathDomain {
    /// Values that can depend on the element, and percentages of lengths, which resolve later
    /// ([`ComputedCalc::resolve`](crate::values::ComputedCalc::resolve)).
    Lengths,
    /// Values without a context, evaluated at once ([`parse_context_free_math`]).
    ContextFree,
    /// As `ContextFree`; percentages are of one turn ([`parse_angle_math`]) and in degrees, so that
    /// they add to angles.
    Angles,
}

/// The power of each unit in a value, and what its percentages did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Units {
    length: i8,
    percent: i8,
    angle: i8,
    time: i8,
    /// A percentage is in the value.
    has_percentage: bool,
    /// A percentage was added to a length or an angle, so that it is one.
    joined: bool,
}

impl Units {
    const NUMBER: Units = Units {
        length: 0,
        percent: 0,
        angle: 0,
        time: 0,
        has_percentage: false,
        joined: false,
    };
    const LENGTH: Units = Units {
        length: 1,
        ..Units::NUMBER
    };
    const PERCENTAGE: Units = Units {
        percent: 1,
        has_percentage: true,
        ..Units::NUMBER
    };
    const ANGLE: Units = Units {
        angle: 1,
        ..Units::NUMBER
    };
    const TIME: Units = Units {
        time: 1,
        ..Units::NUMBER
    };

    fn powers(self) -> [i8; 4] {
        [self.length, self.percent, self.angle, self.time]
    }

    /// The type with percentages as what they are of: a length, or an angle.
    fn join(self, domain: MathDomain) -> Option<Units> {
        let (length, angle) = match domain {
            MathDomain::Lengths => (self.length.checked_add(self.percent)?, self.angle),
            MathDomain::Angles => (self.length, self.angle.checked_add(self.percent)?),
            MathDomain::ContextFree => return None,
        };
        Some(Units {
            length,
            angle,
            percent: 0,
            ..self
        })
    }

    fn is_number(self, domain: MathDomain) -> bool {
        let number = |units: Units| units.powers() == [0; 4];
        number(self) || self.join(domain).is_some_and(number)
    }

    /// `other`, with what the percentages of `self` did.
    fn give(self, other: Units) -> Units {
        Units {
            has_percentage: self.has_percentage,
            joined: self.joined,
            ..other
        }
    }

    /// The type of a sum, or `None` if the values cannot be added.
    fn add(self, other: Units, domain: MathDomain) -> Option<Units> {
        let merged = |a: Units, b: Units, joined: bool| Units {
            has_percentage: a.has_percentage || b.has_percentage,
            joined: a.joined || b.joined || joined,
            ..a
        };
        if self.powers() == other.powers() {
            return Some(merged(self, other, false));
        }
        let (a, b) = (self.join(domain)?, other.join(domain)?);
        (a.powers() == b.powers()).then(|| merged(a, b, true))
    }

    /// The type of a product or a quotient; `None` for a power that no page needs.
    fn times(self, other: Units, divide: bool) -> Option<Units> {
        let power = |a: i8, b: i8| {
            if divide {
                a.checked_sub(b)
            } else {
                a.checked_add(b)
            }
        };
        Some(Units {
            length: power(self.length, other.length)?,
            percent: power(self.percent, other.percent)?,
            angle: power(self.angle, other.angle)?,
            time: power(self.time, other.time)?,
            has_percentage: self.has_percentage || other.has_percentage,
            joined: self.joined || other.joined,
        })
    }

    /// The type of CSS that this is, if it is one.
    fn kind(self, domain: MathDomain) -> Option<CalcKind> {
        Some(match self.powers() {
            // A number that comes from a length and a percentage of it has no value here.
            [0, 0, 0, 0] if !self.joined => CalcKind::Number,
            [0, 1, 0, 0] if !self.joined => CalcKind::Percentage,
            [1, 0, 0, 0] if !self.has_percentage => CalcKind::Length,
            [1, 0, 0, 0] => CalcKind::LengthPercentage,
            [0, 1, 0, 0] if domain == MathDomain::Lengths => CalcKind::LengthPercentage,
            [0, 0, 1, 0] if !self.has_percentage => CalcKind::Angle,
            [0, 0, 1, 0] | [0, 1, 0, 0] if domain == MathDomain::Angles => {
                CalcKind::AnglePercentage
            }
            [0, 0, 0, 1] => CalcKind::Time,
            _ => return None,
        })
    }
}

/// A parsed math expression and its type.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct MathExpr {
    /// The expression.
    pub(crate) node: CalcNode,
    /// Its type.
    pub(crate) kind: CalcKind,
}

impl MathExpr {
    /// The value, if the expression is a plain number that does not depend on the element.
    pub(crate) fn as_number(&self) -> Option<f32> {
        (self.kind == CalcKind::Number)
            .then(|| self.value())
            .flatten()
    }

    /// The value of a number or percentage expression (a percentage as a
    /// fraction, `50%` is 0.5), for properties that take
    /// `<number> | <percentage>`.
    pub(crate) fn as_number_or_percentage(&self) -> Option<f32> {
        matches!(self.kind, CalcKind::Number | CalcKind::Percentage)
            .then(|| self.value())
            .flatten()
    }

    /// The value with percentages as fractions; `None` if it depends on the element.
    fn value(&self) -> Option<f32> {
        let known = self.node.is_absolute();
        known.then(|| self.node.compute(&LengthContext::DEFAULT).resolve(1.0))
    }

    /// Converts to a specified length-percentage. Fails for numbers, and
    /// for percentages unless `allow_percentage`.
    pub(super) fn into_length_percentage(
        self,
        allow_percentage: bool,
    ) -> ParseResult<SpecifiedLengthPercentage> {
        match self.kind {
            CalcKind::Length => {}
            CalcKind::Percentage | CalcKind::LengthPercentage if allow_percentage => {}
            _ => return Err(ParseError::Invalid),
        }
        Ok(match self.node {
            CalcNode::Length(l) => SpecifiedLengthPercentage::Length(l),
            CalcNode::Percentage(p) => SpecifiedLengthPercentage::Percentage(p),
            node => SpecifiedLengthPercentage::Calc(Box::new(node)),
        })
    }
}

/// Consumes a math function whose value can depend on the element.
pub(crate) fn parse_math_function(p: &mut Parser<'_>) -> ParseResult<MathExpr> {
    whole(p, MathDomain::Lengths, &[])
}

/// True if `value` is a number or a math function that gives one.
pub(crate) fn is_number(value: &[ComponentValue]) -> bool {
    match value {
        [ComponentValue::Number(_)] => true,
        [ComponentValue::Function(_)] => Parser::new(value)
            .parse_entirely(parse_math_function)
            .is_ok_and(|expr| expr.kind == CalcKind::Number),
        _ => false,
    }
}

/// Consumes a math function without a context (numbers, percentages, times, angles) and
/// evaluates it in `f64`: the value (a percentage as a fraction, a time in
/// seconds; possibly infinite or NaN) and its type. The values of the
/// animation properties and of the easing functions have no context, so
/// they compute at parse time.
pub(crate) fn parse_context_free_math(p: &mut Parser<'_>) -> ParseResult<(f64, CalcKind)> {
    let expr = whole(p, MathDomain::ContextFree, &[])?;
    Ok((evaluate(&expr.node), expr.kind))
}

/// Consumes a math function of angles and percentages of one turn: the
/// number of degrees and the type of the expression.
pub(crate) fn parse_angle_math(p: &mut Parser<'_>) -> ParseResult<(f64, CalcKind)> {
    let expr = whole(p, MathDomain::Angles, &[])?;
    Ok((evaluate(&expr.node), expr.kind))
}

/// The names of the numbers that a math function can use, with their values.
pub(crate) type Channels<'a> = &'a [(&'static str, f32)];

/// Consumes a math function of a relative color, in which `channels` are numbers: its value (a percentage
/// as a fraction, an angle in degrees) and its type.
/// <https://www.w3.org/TR/css-color-5/#relative-colors>
pub(crate) fn parse_channel_math(
    p: &mut Parser<'_>,
    channels: Channels<'_>,
) -> ParseResult<(f64, CalcKind)> {
    let expr = whole(p, MathDomain::ContextFree, channels)?;
    Ok((evaluate(&expr.node), expr.kind))
}

/// The nesting of functions and blocks that [`with_known_lengths`] looks into.
const MAX_KNOWN_DEPTH: usize = 64;

/// `tokens` with the lengths that depend on the element in px, in math functions only. `None` if there
/// are none.
pub(crate) fn with_known_lengths(
    tokens: &[ComponentValue],
    lengths: &LengthContext,
) -> Option<Vec<ComponentValue>> {
    let mut known = tokens.to_vec();
    let mut found = false;
    replace_lengths(&mut known, lengths, false, MAX_KNOWN_DEPTH, &mut found);
    found.then_some(known)
}

fn replace_lengths(
    tokens: &mut [ComponentValue],
    lengths: &LengthContext,
    in_math: bool,
    depth: usize,
    found: &mut bool,
) {
    let Some(depth) = depth.checked_sub(1) else {
        return;
    };
    for token in tokens {
        match token {
            ComponentValue::Dimension { number, unit } if in_math => {
                if let Some(known) = LengthUnit::from_name(unit)
                    && !known.is_absolute()
                {
                    let value = number.value;
                    let px = Length { value, unit: known }.to_px(lengths);
                    number.value = px;
                    number.value_f64 = px.into();
                    number.int_value = None;
                    *unit = "px".into();
                    *found = true;
                }
            }
            ComponentValue::Function(f) => {
                let in_math = in_math || is_math_function(&f.name);
                replace_lengths(&mut f.arguments, lengths, in_math, depth, found);
            }
            ComponentValue::Block(b) => {
                replace_lengths(&mut b.contents, lengths, in_math, depth, found);
            }
            _ => {}
        }
    }
}

/// The value of an expression without a context, with IEEE-754 arithmetic; `min()`,
/// `max()` and `clamp()` propagate NaN.
fn evaluate(node: &CalcNode) -> f64 {
    let nan_or = |a: f64, b: f64, f: fn(f64, f64) -> f64| {
        if a.is_nan() || b.is_nan() {
            f64::NAN
        } else {
            f(a, b)
        }
    };
    match node {
        CalcNode::Number(v) | CalcNode::Percentage(v) => f64::from(*v),
        // Only units that do not depend on the element (`parse_value`).
        CalcNode::Length(l) => f64::from(l.to_px(&LengthContext::DEFAULT)),
        CalcNode::Sum(items) => items.iter().map(evaluate).sum(),
        CalcNode::Product(a, b) => evaluate(a) * evaluate(b),
        CalcNode::Quotient(a, b) => evaluate(a) / evaluate(b),
        CalcNode::Min(items) => items
            .iter()
            .map(evaluate)
            .fold(f64::INFINITY, |a, b| nan_or(a, b, f64::min)),
        CalcNode::Max(items) => items
            .iter()
            .map(evaluate)
            .fold(f64::NEG_INFINITY, |a, b| nan_or(a, b, f64::max)),
        CalcNode::Clamp(lo, v, hi) => {
            let v = nan_or(evaluate(v), evaluate(hi), f64::min);
            nan_or(evaluate(lo), v, f64::max)
        }
        CalcNode::Function(function, args) => {
            let args: Vec<f64> = args.iter().map(evaluate).collect();
            function.apply(&args)
        }
    }
}

/// The operators of one product. Each makes the expression one level deeper, and what reads or drops an
/// expression calls itself for each level.
const MAX_FACTORS: usize = 256;

/// A part of an expression during its parsing.
struct Typed {
    node: CalcNode,
    units: Units,
}

/// What the parts of an expression see.
#[derive(Clone, Copy)]
struct Math<'a> {
    domain: MathDomain,
    channels: Channels<'a>,
}

fn whole(p: &mut Parser<'_>, domain: MathDomain, channels: Channels<'_>) -> ParseResult<MathExpr> {
    let math = Math { domain, channels };
    p.try_parse(|p| {
        let Typed { node, units } = math.function(p)?;
        let kind = units.kind(domain).ok_or(ParseError::Invalid)?;
        Ok(MathExpr { node, kind })
    })
}

impl Math<'_> {
    fn function(self, p: &mut Parser<'_>) -> ParseResult<Typed> {
        let sum = |p: &mut Parser<'_>| self.sum(p);
        p.try_parse(|p| {
            let (name, mut args) = p.expect_function()?;
            let name = name.to_ascii_lowercase();
            match name.as_str() {
                "calc" | "-webkit-calc" | "-moz-calc" => args.parse_entirely(sum),
                "min" | "max" => {
                    let items = args.parse_comma_separated(sum)?;
                    let units = self.common_units(&items)?;
                    let nodes = nodes(items);
                    let node = if name == "min" {
                        CalcNode::Min(nodes)
                    } else {
                        CalcNode::Max(nodes)
                    };
                    Ok(Typed { node, units })
                }
                "clamp" => self.clamp(&mut args),
                _ => {
                    let function = MathFunction::from_name(&name).ok_or(ParseError::Unexpected)?;
                    self.named_function(function, &mut args)
                }
            }
        })
    }

    /// The arguments of `clamp()`: `[ <calc-sum> | none ], <calc-sum>, [ <calc-sum> | none ]`.
    fn clamp(self, args: &mut Parser<'_>) -> ParseResult<Typed> {
        let items = args.parse_comma_separated(|p| {
            if p.expect_ident_matching("none").is_ok() {
                return Ok(None);
            }
            self.sum(p).map(Some)
        })?;
        let [low, value, high]: [Option<Typed>; 3] =
            items.try_into().map_err(|_| ParseError::Invalid)?;
        let value = value.ok_or(ParseError::Invalid)?;
        let mut units = value.units;
        for end in [&low, &high].into_iter().flatten() {
            units = self.add(units, end.units)?;
        }
        let node = match (low, high) {
            (Some(low), Some(high)) => CalcNode::Clamp(
                Box::new(low.node),
                Box::new(value.node),
                Box::new(high.node),
            ),
            (Some(low), None) => CalcNode::Max(vec![low.node, value.node]),
            (None, Some(high)) => CalcNode::Min(vec![value.node, high.node]),
            (None, None) => value.node,
        };
        Ok(Typed { node, units })
    }

    /// The arguments of a function of [`MathFunction`].
    fn named_function(self, function: MathFunction, args: &mut Parser<'_>) -> ParseResult<Typed> {
        let mut function = function;
        if matches!(function, MathFunction::Round(_)) {
            let strategy: ParseResult<Rounding> = args.try_parse(|p| {
                let name = p.expect_ident()?.to_ascii_lowercase();
                let strategy = Rounding::from_name(&name).ok_or(ParseError::Unexpected)?;
                p.expect_comma()?;
                Ok(strategy)
            });
            if let Ok(strategy) = strategy {
                function = MathFunction::Round(strategy);
            }
        }
        let items = args.parse_comma_separated(|p| self.sum(p))?;
        if !function.takes(items.len()) {
            return Err(ParseError::Invalid);
        }
        let common = self.common_units(&items)?;
        let numbers = items.iter().all(|item| item.units.is_number(self.domain));
        let allowed = match (function, function.signature()) {
            (_, Signature::AngleToNumber) if common.powers() == Units::ANGLE.powers() => {
                function = function.of_degrees();
                true
            }
            (_, Signature::AngleToNumber | Signature::Numbers | Signature::NumbersToAngle) => {
                numbers
            }
            // Only a number can leave out the step.
            (MathFunction::Round(_), _) if items.len() == 1 => numbers,
            // Chrome does not mix lengths and percentages here (`progress(10%, 0px, 90px)`).
            (MathFunction::Progress, _) => items
                .iter()
                .all(|item| item.units.powers() == common.powers()),
            _ => true,
        };
        if !allowed {
            return Err(ParseError::Invalid);
        }
        let units = match function.signature() {
            Signature::Same => common,
            Signature::NumbersToAngle | Signature::SameToAngle => common.give(Units::ANGLE),
            Signature::AngleToNumber | Signature::Numbers | Signature::SameToNumber => {
                common.give(Units::NUMBER)
            }
        };
        Ok(Typed {
            node: CalcNode::Function(function, nodes(items)),
            units,
        })
    }

    fn add(self, a: Units, b: Units) -> ParseResult<Units> {
        a.add(b, self.domain).ok_or(ParseError::Invalid)
    }

    /// The type of values of one type.
    fn common_units(self, items: &[Typed]) -> ParseResult<Units> {
        let mut iter = items.iter();
        let first = iter.next().ok_or(ParseError::EndOfInput)?.units;
        iter.try_fold(first, |acc, item| self.add(acc, item.units))
    }

    /// `<calc-sum> = <calc-product> [ [ '+' | '-' ] <calc-product> ]*`. The
    /// operators must have whitespace on both sides.
    fn sum(self, p: &mut Parser<'_>) -> ParseResult<Typed> {
        let first = self.product(p)?;
        let mut units = first.units;
        let mut terms = vec![first.node];
        while let Ok((negate, rhs)) = p.try_parse(|p| {
            if !p.skip_whitespace() {
                return Err(ParseError::Unexpected);
            }
            let negate = match p.next_including_whitespace() {
                Some(v) if v.is_delim('+') => false,
                Some(v) if v.is_delim('-') => true,
                _ => return Err(ParseError::Unexpected),
            };
            if !p.skip_whitespace() {
                return Err(ParseError::Invalid);
            }
            Ok((negate, self.product(p)?))
        }) {
            units = self.add(units, rhs.units)?;
            terms.push(if negate {
                negate_node(rhs.node)
            } else {
                rhs.node
            });
        }
        let node = if terms.len() == 1 {
            terms.pop().ok_or(ParseError::EndOfInput)?
        } else {
            CalcNode::Sum(terms)
        };
        Ok(Typed { node, units })
    }

    /// `<calc-product> = <calc-value> [ [ '*' | '/' ] <calc-value> ]*`.
    fn product(self, p: &mut Parser<'_>) -> ParseResult<Typed> {
        let mut acc = self.value(p)?;
        for _ in 0..=MAX_FACTORS {
            let op = p.try_parse(|p| match p.next() {
                Some(v) if v.is_delim('*') => Ok(false),
                Some(v) if v.is_delim('/') => Ok(true),
                _ => Err(ParseError::Unexpected),
            });
            let Ok(divide) = op else {
                return Ok(acc);
            };
            let rhs = self.value(p)?;
            let units = acc
                .units
                .times(rhs.units, divide)
                .ok_or(ParseError::Invalid)?;
            let (a, b) = (Box::new(acc.node), Box::new(rhs.node));
            let node = if divide {
                CalcNode::Quotient(a, b)
            } else {
                CalcNode::Product(a, b)
            };
            acc = Typed { node, units };
        }
        Err(ParseError::Invalid)
    }

    /// `<calc-value>`: a number, dimension, percentage, constant, nested math
    /// function or parenthesized sum. Literals are `f32` (the tokenizer
    /// saturates them to the `f32` range, as Chromium: `calc(1e999s)` is
    /// `calc(3.40282e+38s)`).
    fn value(self, p: &mut Parser<'_>) -> ParseResult<Typed> {
        let value = p.peek().ok_or(ParseError::EndOfInput)?;
        let typed = match value {
            ComponentValue::Number(n) => Typed {
                node: CalcNode::Number(n.value),
                units: Units::NUMBER,
            },
            ComponentValue::Percentage(n) => Typed {
                node: if self.domain == MathDomain::Angles {
                    // In degrees, so that it adds to angles.
                    CalcNode::Number(n.value * 3.6)
                } else {
                    CalcNode::Percentage(n.value / 100.0)
                },
                units: Units::PERCENTAGE,
            },
            ComponentValue::Dimension { number, unit } => self.dimension(number.value, unit)?,
            ComponentValue::Ident(name) => Typed {
                node: CalcNode::Number(self.constant(name).ok_or(ParseError::Unexpected)?),
                units: Units::NUMBER,
            },
            ComponentValue::Function(_) => return self.function(p),
            ComponentValue::Block(b) if b.kind == BlockKind::Paren => {
                let typed = Parser::new(&b.contents).parse_entirely(|p| self.sum(p))?;
                p.next();
                return Ok(typed);
            }
            _ => return Err(ParseError::Unexpected),
        };
        p.next();
        Ok(typed)
    }

    fn dimension(self, value: f32, unit: &str) -> ParseResult<Typed> {
        if let Some(unit) = LengthUnit::from_name(unit) {
            // Without a context only the units that do not depend on the element have a size.
            if self.domain != MathDomain::Lengths && !unit.is_absolute() {
                return Err(ParseError::Invalid);
            }
            return Ok(Typed {
                node: CalcNode::Length(Length { value, unit }),
                units: Units::LENGTH,
            });
        }
        let (value, units) = if let Some(degrees) = angle_to_degrees(value, unit) {
            (degrees, Units::ANGLE)
        } else if unit.eq_ignore_ascii_case("s") {
            (value, Units::TIME)
        } else if unit.eq_ignore_ascii_case("ms") {
            (value / 1000.0, Units::TIME)
        } else {
            return Err(ParseError::Unexpected);
        };
        Ok(Typed {
            node: CalcNode::Number(value),
            units,
        })
    }

    /// The number that a keyword is.
    fn constant(self, name: &str) -> Option<f32> {
        let channel = |(channel, _): &&(&str, f32)| channel.eq_ignore_ascii_case(name);
        if let Some((_, value)) = self.channels.iter().find(channel) {
            return Some(*value);
        }
        Some(match name.to_ascii_lowercase().as_str() {
            "e" => std::f32::consts::E,
            "pi" => std::f32::consts::PI,
            "infinity" => f32::INFINITY,
            "-infinity" => f32::NEG_INFINITY,
            "nan" => f32::NAN,
            _ => return None,
        })
    }
}

fn nodes(items: Vec<Typed>) -> Vec<CalcNode> {
    items.into_iter().map(|item| item.node).collect()
}

fn negate_node(node: CalcNode) -> CalcNode {
    match node {
        CalcNode::Number(n) => CalcNode::Number(-n),
        CalcNode::Percentage(n) => CalcNode::Percentage(-n),
        CalcNode::Length(l) => CalcNode::Length(Length {
            value: -l.value,
            unit: l.unit,
        }),
        other => CalcNode::Product(Box::new(CalcNode::Number(-1.0)), Box::new(other)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse::test_util::parse_all;

    #[test]
    fn long_products_are_invalid() {
        let product = |n: usize| {
            let css = format!("calc(1px{})", " * 1".repeat(n));
            parse_all(&css, parse_math_function).is_ok()
        };
        assert!(product(MAX_FACTORS));
        assert!(!product(MAX_FACTORS + 1));
        assert!(!product(1_000_000));
    }
}
