//! The operators on numbers whose result Rust's own operators do not give
//! (core specification section 4.3,
//! <https://webassembly.github.io/spec/core/exec/numerics.html>).

use crate::error::Trap;

/// `fmin` and `fmax`: NaN if one operand is NaN, and -0 is less than +0.
macro_rules! min_max {
    ($min:ident, $max:ident, $ty:ty) => {
        #[inline]
        pub(crate) fn $min(a: $ty, b: $ty) -> $ty {
            if a < b {
                a
            } else if b < a {
                b
            } else if a == b {
                // The sign decides between the two zeros.
                <$ty>::from_bits(a.to_bits() | b.to_bits())
            } else {
                a + b
            }
        }

        #[inline]
        pub(crate) fn $max(a: $ty, b: $ty) -> $ty {
            if a > b {
                a
            } else if b > a {
                b
            } else if a == b {
                <$ty>::from_bits(a.to_bits() & b.to_bits())
            } else {
                a + b
            }
        }
    };
}

min_max!(f32_min, f32_max, f32);
min_max!(f64_min, f64_max, f64);

/// The conversions of a float to an integer, as the slot bits: the one that
/// saturates and the one that traps. `$low` is the largest float whose
/// truncation is too small, `$high` the smallest whose truncation is too
/// large.
macro_rules! truncate {
    ($sat:ident, $trap:ident, $float:ty, $int:ty, $bits:ty, $low:expr, $high:expr) => {
        #[inline]
        pub(crate) fn $sat(value: $float) -> $bits {
            // The conversion of Rust saturates and gives 0 for NaN.
            value as $int as $bits
        }

        #[inline]
        pub(crate) fn $trap(value: $float) -> Result<$bits, Trap> {
            if value > $low && value < $high {
                Ok(value as $int as $bits)
            } else {
                Err(Trap::FloatUnrepresentable)
            }
        }
    };
}

truncate!(
    i32_sat_f32,
    i32_trunc_f32,
    f32,
    i32,
    u32,
    -2_147_483_904.0,
    2_147_483_648.0
);
truncate!(
    u32_sat_f32,
    u32_trunc_f32,
    f32,
    u32,
    u32,
    -1.0,
    4_294_967_296.0
);
truncate!(
    i32_sat_f64,
    i32_trunc_f64,
    f64,
    i32,
    u32,
    -2_147_483_649.0,
    2_147_483_648.0
);
truncate!(
    u32_sat_f64,
    u32_trunc_f64,
    f64,
    u32,
    u32,
    -1.0,
    4_294_967_296.0
);
truncate!(
    i64_sat_f32,
    i64_trunc_f32,
    f32,
    i64,
    u64,
    -9_223_373_136_366_403_584.0,
    9_223_372_036_854_775_808.0
);
truncate!(
    u64_sat_f32,
    u64_trunc_f32,
    f32,
    u64,
    u64,
    -1.0,
    18_446_744_073_709_551_616.0
);
truncate!(
    i64_sat_f64,
    i64_trunc_f64,
    f64,
    i64,
    u64,
    -9_223_372_036_854_777_856.0,
    9_223_372_036_854_775_808.0
);
truncate!(
    u64_sat_f64,
    u64_trunc_f64,
    f64,
    u64,
    u64,
    -1.0,
    18_446_744_073_709_551_616.0
);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn minimum_and_maximum() {
        assert!(f32_min(0.0, -0.0).is_sign_negative());
        assert!(f32_max(-0.0, 0.0).is_sign_positive());
        assert!(f64_min(f64::NAN, 1.0).is_nan() && f64_max(1.0, f64::NAN).is_nan());
        assert_eq!(f64_min(1.0, 2.0), 1.0);
        assert_eq!(f64_max(1.0, 2.0), 2.0);
        assert_eq!(f64_min(-1.0, -1.0), -1.0);
    }

    #[test]
    fn truncation_limits() {
        assert_eq!(i32_trunc_f64(-2_147_483_648.9), Ok(0x8000_0000));
        assert!(i32_trunc_f64(-2_147_483_649.0).is_err());
        assert_eq!(i32_trunc_f64(2_147_483_647.9), Ok(0x7FFF_FFFF));
        assert!(i32_trunc_f64(2_147_483_648.0).is_err());
        assert_eq!(i32_trunc_f32(-2_147_483_648.0), Ok(0x8000_0000));
        assert_eq!(u32_trunc_f64(-0.9), Ok(0));
        assert!(u32_trunc_f64(-1.0).is_err());
        assert!(i32_trunc_f32(f32::NAN).is_err());
        assert_eq!(i64_trunc_f64(-9_223_372_036_854_775_808.0), Ok(1 << 63));
        assert_eq!(i64_trunc_f32(-9_223_372_036_854_775_808.0), Ok(1 << 63));
        assert!(i64_trunc_f64(9_223_372_036_854_775_808.0).is_err());
        assert_eq!(i32_sat_f32(f32::NAN), 0);
        assert_eq!(u32_sat_f64(1e30), u32::MAX);
        assert_eq!(i64_sat_f64(f64::NEG_INFINITY), 1 << 63);
    }
}
