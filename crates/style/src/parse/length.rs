//! Lengths and percentages.
//!
//! - `<length>`, `<percentage>`, `<length-percentage>`:
//!   <https://www.w3.org/TR/css-values-4/#lengths>
//! - The unitless length quirk (quirky lengths):
//!   <https://www.w3.org/TR/css-values-4/#quirky-lengths>

use swb_css::{ComponentValue, ParseError, Parser};

use super::ParseResult;
use super::math::{is_math_function, parse_math_function};
use crate::values::{Length, LengthUnit, SpecifiedLengthPercentage};

/// What a length parser accepts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct LengthOptions {
    /// Accept percentages.
    pub(crate) percentage: bool,
    /// Accept negative values.
    pub(crate) negative: bool,
    /// Accept unitless numbers as px (the quirks mode unitless length
    /// quirk).
    pub(crate) quirky: bool,
}

impl LengthOptions {
    /// `<length>`.
    pub(crate) const LENGTH: Self = LengthOptions {
        percentage: false,
        negative: true,
        quirky: false,
    };
    /// `<length [0,∞]>`.
    pub(crate) const NON_NEGATIVE_LENGTH: Self = LengthOptions {
        percentage: false,
        negative: false,
        quirky: false,
    };
    /// `<length-percentage>`.
    pub(crate) const LENGTH_PERCENTAGE: Self = LengthOptions {
        percentage: true,
        negative: true,
        quirky: false,
    };
    /// `<length-percentage [0,∞]>`.
    pub(crate) const NON_NEGATIVE: Self = LengthOptions {
        percentage: true,
        negative: false,
        quirky: false,
    };

    /// These options with quirky lengths allowed or not.
    pub(crate) fn with_quirks(self, quirky: bool) -> Self {
        LengthOptions { quirky, ..self }
    }
}

/// Converts a length dimension. Returns `None` for unknown units.
fn length_from_dimension(value: f32, unit: &str) -> Option<Length> {
    LengthUnit::from_name(unit).map(|unit| Length { value, unit })
}

/// Consumes a `<length>` or `<length-percentage>`, depending on `opts`.
pub(crate) fn parse_length_percentage(
    p: &mut Parser<'_>,
    opts: LengthOptions,
) -> ParseResult<SpecifiedLengthPercentage> {
    p.try_parse(|p| {
        if p.peek()
            .and_then(ComponentValue::as_function)
            .is_some_and(|f| is_math_function(&f.name))
        {
            return parse_math_function(p)?.into_length_percentage(opts.percentage);
        }
        let value = p.next().ok_or(ParseError::EndOfInput)?;
        let negative_ok = |v: f32| opts.negative || v >= 0.0;
        match value {
            ComponentValue::Dimension { number, unit } => {
                let length =
                    length_from_dimension(number.value, unit).ok_or(ParseError::Unexpected)?;
                if !negative_ok(number.value) {
                    return Err(ParseError::Invalid);
                }
                Ok(SpecifiedLengthPercentage::Length(length))
            }
            ComponentValue::Number(n) if n.value == 0.0 => {
                Ok(SpecifiedLengthPercentage::Length(Length::px(0.0)))
            }
            ComponentValue::Number(n) if opts.quirky => {
                if !negative_ok(n.value) {
                    return Err(ParseError::Invalid);
                }
                Ok(SpecifiedLengthPercentage::Length(Length::px(n.value)))
            }
            ComponentValue::Percentage(n) if opts.percentage => {
                if !negative_ok(n.value) {
                    return Err(ParseError::Invalid);
                }
                Ok(SpecifiedLengthPercentage::Percentage(n.value / 100.0))
            }
            _ => Err(ParseError::Unexpected),
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse::test_util::parse_all;
    use crate::values::{LengthContext, LengthPercentage};

    fn lp(css: &str, opts: LengthOptions) -> Option<LengthPercentage> {
        parse_all(css, |p| parse_length_percentage(p, opts))
            .ok()
            .map(|v| v.compute(&LengthContext::DEFAULT))
    }

    #[test]
    fn simple_lengths() {
        let o = LengthOptions::LENGTH_PERCENTAGE;
        let cases: &[(&str, Option<LengthPercentage>)] = &[
            ("10px", Some(LengthPercentage::Px(10.0))),
            ("2em", Some(LengthPercentage::Px(32.0))),
            ("1in", Some(LengthPercentage::Px(96.0))),
            ("50%", Some(LengthPercentage::Percent(0.5))),
            ("0", Some(LengthPercentage::Px(0.0))),
            ("-5px", Some(LengthPercentage::Px(-5.0))),
            ("10", None),
            ("10foo", None),
            ("auto", None),
            ("1vw", Some(LengthPercentage::Px(8.0))),
            ("2cqw", Some(LengthPercentage::Px(16.0))),
        ];
        for (css, expected) in cases {
            assert_eq!(lp(css, o), *expected, "{css}");
        }
        assert_eq!(lp("50%", LengthOptions::LENGTH), None);
        assert_eq!(lp("-1px", LengthOptions::NON_NEGATIVE), None);
        assert_eq!(lp("-1%", LengthOptions::NON_NEGATIVE), None);
        assert_eq!(
            lp("12", o.with_quirks(true)),
            Some(LengthPercentage::Px(12.0))
        );
    }

    #[test]
    fn calc_expressions() {
        let o = LengthOptions::LENGTH_PERCENTAGE;
        let px = |v| Some(LengthPercentage::Px(v));
        assert_eq!(lp("calc(10px + 2em)", o), px(42.0));
        assert_eq!(lp("calc(10px - 2px)", o), px(8.0));
        assert_eq!(lp("calc(2 * 3px)", o), px(6.0));
        assert_eq!(lp("calc(3px * 2)", o), px(6.0));
        assert_eq!(lp("calc(10px / 4)", o), px(2.5));
        assert_eq!(lp("calc((1px + 2px) * 2)", o), px(6.0));
        assert_eq!(lp("calc(calc(1px + 1px) * 2)", o), px(4.0));
        assert_eq!(lp("min(10px, 5px)", o), px(5.0));
        assert_eq!(lp("max(10px, 5px, 1em)", o), px(16.0));
        assert_eq!(lp("clamp(1px, 5px, 3px)", o), px(3.0));
        assert_eq!(lp("calc(50%)", o), Some(LengthPercentage::Percent(0.5)));
        assert_eq!(lp("-webkit-calc(1px + 1px)", o), px(2.0));
        let mixed = lp("calc(100% - 20px)", o).expect("valid calc");
        assert_eq!(mixed.resolve(200.0), 180.0);
        let nested = lp("max(1em, min(50%, 300px))", o).expect("valid max");
        assert_eq!(nested.resolve(1000.0), 300.0);
        assert_eq!(nested.resolve(20.0), 16.0);
        // Invalid expressions.
        for css in [
            "calc(10px+2px)",
            "calc(10px -2px)",
            "calc(10px * 2px)",
            "calc(10px / 2px)",
            "calc(1 + 1px)",
            "calc(5)",
            "calc()",
            "clamp(1px, 2px)",
            "calc(1px +)",
            "round(1px)",
        ] {
            assert_eq!(lp(css, o), None, "{css}");
        }
        assert_eq!(lp("calc(50% + 1px)", LengthOptions::LENGTH), None);
    }

    #[test]
    fn numbers_in_calc() {
        let n = |css| {
            parse_all(css, parse_math_function)
                .ok()
                .and_then(|e| e.as_number())
        };
        assert_eq!(n("calc(1 + 2 * 3)"), Some(7.0));
        assert_eq!(n("calc(pi * 0)"), Some(0.0));
        assert_eq!(n("min(3, 2, 5)"), Some(2.0));
        assert_eq!(n("calc(1px)"), None);
    }
}
