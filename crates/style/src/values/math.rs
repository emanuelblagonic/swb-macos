//! The math functions of CSS Values 4 sections 10.3 to 10.8 besides `min()`, `max()` and `clamp()`:
//! rounding, trigonometry, powers, signs and `progress()`.
//! <https://www.w3.org/TR/css-values-4/#math>
//!
//! One definition serves the values that compute at parse time, the ones that wait for the element or
//! the layout, and the text of a declaration. Angles are in degrees everywhere.

/// How `round()` chooses between the two multiples around a value.
/// <https://www.w3.org/TR/css-values-4/#funcdef-round>
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rounding {
    /// The nearer one, the upper one in the middle.
    Nearest,
    /// The upper one.
    Up,
    /// The lower one.
    Down,
    /// The one nearer to zero.
    ToZero,
}

impl Rounding {
    /// The strategy that a keyword (in lower case) names.
    pub(crate) fn from_name(name: &str) -> Option<Self> {
        Some(match name {
            "nearest" => Self::Nearest,
            "up" => Self::Up,
            "down" => Self::Down,
            "to-zero" => Self::ToZero,
            _ => return None,
        })
    }

    /// Its keyword.
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Nearest => "nearest",
            Self::Up => "up",
            Self::Down => "down",
            Self::ToZero => "to-zero",
        }
    }
}

/// The unit of the argument of `sin()`, `cos()` and `tan()`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AngleUnit {
    /// A plain number.
    Radians,
    /// An angle, which is in degrees.
    Degrees,
}

/// A math function. `apply` gives its value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MathFunction {
    /// `sin()`.
    Sin(AngleUnit),
    /// `cos()`.
    Cos(AngleUnit),
    /// `tan()`.
    Tan(AngleUnit),
    /// `asin()`, an angle.
    Asin,
    /// `acos()`, an angle.
    Acos,
    /// `atan()`, an angle.
    Atan,
    /// `atan2(y, x)`, an angle.
    Atan2,
    /// `pow(base, exponent)`.
    Pow,
    /// `sqrt()`.
    Sqrt,
    /// `hypot()` of one or more values.
    Hypot,
    /// `log()`: natural, or to the base of the second argument.
    Log,
    /// `exp()`.
    Exp,
    /// `abs()`.
    Abs,
    /// `sign()`: -1, 0 or 1.
    Sign,
    /// `round()` to a multiple of the second argument.
    Round(Rounding),
    /// `mod()`: the remainder with the sign of the divisor.
    Mod,
    /// `rem()`: the remainder with the sign of the dividend.
    Rem,
    /// `progress(value, start, end)`: the place between the ends, from 0 to 1.
    Progress,
}

/// What a function takes and gives.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Signature {
    /// A number or an angle; gives a number.
    AngleToNumber,
    /// Numbers; gives a number.
    Numbers,
    /// Numbers; gives an angle.
    NumbersToAngle,
    /// Values of one type; gives an angle.
    SameToAngle,
    /// Values of one type; gives a number.
    SameToNumber,
    /// Values of one type; gives a value of that type.
    Same,
}

impl MathFunction {
    /// The function with this name (in lower case); `round()` with the strategy `nearest`.
    pub(crate) fn from_name(name: &str) -> Option<Self> {
        Some(match name {
            "sin" => Self::Sin(AngleUnit::Radians),
            "cos" => Self::Cos(AngleUnit::Radians),
            "tan" => Self::Tan(AngleUnit::Radians),
            "asin" => Self::Asin,
            "acos" => Self::Acos,
            "atan" => Self::Atan,
            "atan2" => Self::Atan2,
            "pow" => Self::Pow,
            "sqrt" => Self::Sqrt,
            "hypot" => Self::Hypot,
            "log" => Self::Log,
            "exp" => Self::Exp,
            "abs" => Self::Abs,
            "sign" => Self::Sign,
            "round" => Self::Round(Rounding::Nearest),
            "mod" => Self::Mod,
            "rem" => Self::Rem,
            "progress" => Self::Progress,
            _ => return None,
        })
    }

    /// The name of the function.
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Sin(_) => "sin",
            Self::Cos(_) => "cos",
            Self::Tan(_) => "tan",
            Self::Asin => "asin",
            Self::Acos => "acos",
            Self::Atan => "atan",
            Self::Atan2 => "atan2",
            Self::Pow => "pow",
            Self::Sqrt => "sqrt",
            Self::Hypot => "hypot",
            Self::Log => "log",
            Self::Exp => "exp",
            Self::Abs => "abs",
            Self::Sign => "sign",
            Self::Round(_) => "round",
            Self::Mod => "mod",
            Self::Rem => "rem",
            Self::Progress => "progress",
        }
    }

    /// This function for an argument that is an angle.
    pub(crate) fn of_degrees(self) -> Self {
        match self {
            Self::Sin(_) => Self::Sin(AngleUnit::Degrees),
            Self::Cos(_) => Self::Cos(AngleUnit::Degrees),
            Self::Tan(_) => Self::Tan(AngleUnit::Degrees),
            other => other,
        }
    }

    /// What it takes and gives.
    pub(crate) fn signature(self) -> Signature {
        match self {
            Self::Sin(_) | Self::Cos(_) | Self::Tan(_) => Signature::AngleToNumber,
            Self::Asin | Self::Acos | Self::Atan => Signature::NumbersToAngle,
            Self::Atan2 => Signature::SameToAngle,
            Self::Pow | Self::Sqrt | Self::Log | Self::Exp => Signature::Numbers,
            Self::Sign | Self::Progress => Signature::SameToNumber,
            Self::Hypot | Self::Abs | Self::Round(_) | Self::Mod | Self::Rem => Signature::Same,
        }
    }

    /// True if the function takes `count` arguments. The second one of `round()` can be left out for
    /// numbers only, which the parser checks.
    pub(crate) fn takes(self, count: usize) -> bool {
        match self {
            Self::Hypot => count >= 1,
            Self::Log | Self::Round(_) => count == 1 || count == 2,
            Self::Atan2 | Self::Pow | Self::Mod | Self::Rem => count == 2,
            Self::Progress => count == 3,
            _ => count == 1,
        }
    }

    /// The value for `args` with the arithmetic of IEEE 754: NaN goes through, infinite values have the
    /// results of the specification. NaN too for a count of arguments that the function does not take.
    pub(crate) fn apply(self, args: &[f64]) -> f64 {
        if args.iter().any(|v| v.is_nan()) {
            return f64::NAN;
        }
        match (self, args) {
            (Self::Sin(unit), [v]) => sin_cos(*v, unit).0,
            (Self::Cos(unit), [v]) => sin_cos(*v, unit).1,
            (Self::Tan(unit), [v]) => tan(*v, unit),
            (Self::Asin, [v]) => v.asin().to_degrees(),
            (Self::Acos, [v]) => v.acos().to_degrees(),
            (Self::Atan, [v]) => v.atan().to_degrees(),
            (Self::Atan2, [y, x]) => y.atan2(*x).to_degrees(),
            (Self::Pow, [base, exponent]) => base.powf(*exponent),
            (Self::Sqrt, [v]) => v.sqrt(),
            (Self::Hypot, values) => values.iter().copied().fold(0.0, f64::hypot),
            (Self::Log, [v]) => v.ln(),
            (Self::Log, [v, base]) => v.ln() / base.ln(),
            (Self::Exp, [v]) => v.exp(),
            (Self::Abs, [v]) => v.abs(),
            // `signum()` of zero is 1 or -1.
            (Self::Sign, [v]) if *v == 0.0 => *v,
            (Self::Sign, [v]) => v.signum(),
            (Self::Round(strategy), [v]) => round(strategy, *v, 1.0),
            (Self::Round(strategy), [v, step]) => round(strategy, *v, *step),
            (Self::Mod, [v, by]) => modulo(*v, *by),
            // The remainder of Rust is the one of `rem()`, also for infinite values.
            (Self::Rem, [v, by]) => remainder(*v, *by),
            (Self::Progress, [v, start, end]) => {
                let place = (v - start) / (end - start);
                // `clamp` keeps NaN (equal ends and value).
                place.clamp(0.0, 1.0)
            }
            _ => f64::NAN,
        }
    }
}

/// The sine and cosine, exact at the multiples of 90 degrees.
fn sin_cos(v: f64, unit: AngleUnit) -> (f64, f64) {
    if unit == AngleUnit::Radians {
        return v.sin_cos();
    }
    let turn = v % 360.0;
    if turn == 0.0 {
        (0.0, 1.0)
    } else if turn == 90.0 || turn == -270.0 {
        (1.0, 0.0)
    } else if turn.abs() == 180.0 {
        (0.0, -1.0)
    } else if turn == 270.0 || turn == -90.0 {
        (-1.0, 0.0)
    } else {
        turn.to_radians().sin_cos()
    }
}

/// The tangent: infinite at 90 degrees, exact at the multiples of 45 degrees.
fn tan(v: f64, unit: AngleUnit) -> f64 {
    if unit == AngleUnit::Radians {
        return v.tan();
    }
    let half = v % 180.0;
    match half.abs() {
        0.0 => 0.0,
        45.0 => half.signum(),
        135.0 => -half.signum(),
        // 90 degrees and -270 degrees are up, -90 and 270 degrees down.
        90.0 => sin_cos(v, unit).0 * f64::INFINITY,
        _ => half.to_radians().tan(),
    }
}

/// `round(<strategy>, v, step)`.
/// <https://www.w3.org/TR/css-values-4/#round-infinities>
fn round(strategy: Rounding, v: f64, step: f64) -> f64 {
    let step = step.abs();
    if step == 0.0 || (v.is_infinite() && step.is_infinite()) {
        return f64::NAN;
    }
    if v.is_infinite() {
        return v;
    }
    if step.is_infinite() {
        return match strategy {
            Rounding::Up if v > 0.0 => f64::INFINITY,
            Rounding::Down if v < 0.0 => f64::NEG_INFINITY,
            _ => 0.0_f64.copysign(v),
        };
    }
    // Chrome takes the remainder of the division away, which shows for steps that are no binary
    // fractions: `round(down, 1, 0.1)` is 0.9.
    let (v, step) = (decimal(v), decimal(step));
    let rest = v % step;
    let to_zero = v - rest;
    let (low, high) = if rest < 0.0 {
        (to_zero - step, to_zero)
    } else if rest > 0.0 {
        (to_zero, to_zero + step)
    } else {
        (v, v)
    };
    match strategy {
        Rounding::Nearest if v - low < high - v => low,
        Rounding::Nearest | Rounding::Up => high,
        Rounding::Down => low,
        Rounding::ToZero => to_zero,
    }
}

/// The number that a page wrote or would write for `v`: 0.1 for the `f32` that is nearest to it.
/// Remainders of the two differ.
fn decimal(v: f64) -> f64 {
    let single = v as f32;
    if f64::from(single) == v {
        single.to_string().parse().unwrap_or(v)
    } else {
        v
    }
}

/// `rem(v, by)`: the remainder has the sign of `v`.
/// <https://www.w3.org/TR/css-values-4/#funcdef-rem>
fn remainder(v: f64, by: f64) -> f64 {
    decimal(v) % decimal(by)
}

/// `mod(v, by)`: the remainder has the sign of `by`.
/// <https://www.w3.org/TR/css-values-4/#funcdef-mod>
fn modulo(v: f64, by: f64) -> f64 {
    if by.is_infinite() {
        // Measured: Chrome gives NaN for two signs, as the specification says.
        return if v.is_infinite() || (v != 0.0 && v.is_sign_negative() != by.is_sign_negative()) {
            f64::NAN
        } else {
            v
        };
    }
    let rest = remainder(v, by);
    if rest != 0.0 && rest.is_sign_negative() != by.is_sign_negative() {
        rest + by
    } else {
        rest
    }
}

#[cfg(test)]
mod tests {
    use super::Rounding::{Down, Nearest, ToZero, Up};
    use super::*;

    fn value(name: &str, args: &[f64]) -> f64 {
        MathFunction::from_name(name).unwrap().apply(args)
    }

    fn close(name: &str, args: &[f64], want: f64) {
        let got = value(name, args);
        assert!((got - want).abs() < 1e-9, "{name}({args:?}) = {got}");
    }

    #[test]
    fn angles_are_exact_at_the_quarters() {
        for (angle, sin, cos) in [
            (0.0, 0.0, 1.0),
            (90.0, 1.0, 0.0),
            (-180.0, 0.0, -1.0),
            (630.0, -1.0, 0.0),
        ] {
            assert_eq!(MathFunction::Sin(AngleUnit::Degrees).apply(&[angle]), sin);
            assert_eq!(MathFunction::Cos(AngleUnit::Degrees).apply(&[angle]), cos);
        }
        let tan = |v| MathFunction::Tan(AngleUnit::Degrees).apply(&[v]);
        assert_eq!(tan(45.0), 1.0);
        assert_eq!(tan(135.0), -1.0);
        assert_eq!(tan(-45.0), -1.0);
        assert_eq!(tan(90.0), f64::INFINITY);
        assert_eq!(tan(270.0), f64::NEG_INFINITY);
        assert_eq!(tan(-90.0), f64::NEG_INFINITY);
        assert_eq!(value("asin", &[1.0]), 90.0);
        assert_eq!(value("atan2", &[1.0, -1.0]), 135.0);
        close("sin", &[1.0], 1.0_f64.sin());
    }

    #[test]
    fn rounding() {
        let round = |strategy, v, step| MathFunction::Round(strategy).apply(&[v, step]);
        assert_eq!(round(Nearest, 2.5, 1.0), 3.0);
        assert_eq!(round(Nearest, -2.5, 1.0), -2.0);
        assert_eq!(round(Nearest, 7.0, -5.0), 5.0);
        assert_eq!(round(Up, 7.0, 5.0), 10.0);
        assert_eq!(round(Down, -7.0, 5.0), -10.0);
        assert_eq!(round(ToZero, -7.0, 5.0), -5.0);
        assert!(round(Nearest, 7.0, 0.0).is_nan());
        assert_eq!(round(Nearest, 7.0, f64::INFINITY), 0.0);
        assert_eq!(round(Up, 7.0, f64::INFINITY), f64::INFINITY);
        assert_eq!(round(Down, -7.0, f64::INFINITY), f64::NEG_INFINITY);
        assert_eq!(round(Nearest, f64::INFINITY, 5.0), f64::INFINITY);
        assert_eq!(value("round", &[2.4]), 2.0);
    }

    #[test]
    fn remainders() {
        close("mod", &[18.0, 5.0], 3.0);
        close("mod", &[-18.0, 5.0], 2.0);
        close("mod", &[18.0, -5.0], -2.0);
        close("rem", &[-18.0, 5.0], -3.0);
        close("rem", &[18.0, -5.0], 3.0);
        assert_eq!(value("mod", &[18.0, f64::INFINITY]), 18.0);
        assert!(value("mod", &[-18.0, f64::INFINITY]).is_nan());
        assert_eq!(value("rem", &[-18.0, f64::INFINITY]), -18.0);
        assert!(value("mod", &[18.0, 0.0]).is_nan());
        assert!(value("rem", &[f64::INFINITY, 5.0]).is_nan());
    }

    #[test]
    fn powers_signs_and_progress() {
        close("log", &[8.0, 2.0], 3.0);
        close("hypot", &[1.0, 2.0, 2.0], 3.0);
        close("hypot", &[-3.0], 3.0);
        assert!(value("pow", &[-8.0, 1.0 / 3.0]).is_nan());
        assert!(value("pow", &[f64::NAN, 0.0]).is_nan());
        assert_eq!(value("log", &[0.0]), f64::NEG_INFINITY);
        assert_eq!(value("sign", &[0.0]), 0.0);
        assert_eq!(value("sign", &[-7.0]), -1.0);
        assert_eq!(value("progress", &[15.0, 0.0, 10.0]), 1.0);
        assert_eq!(value("progress", &[5.0, 10.0, 0.0]), 0.5);
        assert!(value("progress", &[5.0, 5.0, 5.0]).is_nan());
        // A wrong count of arguments has no value (and does not panic).
        assert!(value("pow", &[2.0]).is_nan());
        assert!(value("sin", &[]).is_nan());
    }
}
