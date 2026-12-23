//! The vector instructions (core specification section 4.3.4 and the
//! appendix of the instructions with the prefix 0xFD,
//! <https://webassembly.github.io/spec/core/appendix/index-instructions.html>):
//! the types of their operands and what they compute.
//!
//! A vector is a `u128` whose low byte is lane 0. A number that an
//! instruction takes or gives is in the low bits.

use crate::numeric::{
    f32_max, f32_min, f64_max, f64_min, i32_sat_f32, i32_sat_f64, u32_sat_f32, u32_sat_f64,
};
use crate::types::ValType;
use crate::types::ValType::{F32, F64, I32, I64, V128};

/// The operands of a vector instruction.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Shape {
    /// `v128.const`.
    Const,
    /// An operator; with `lanes` a lane index below it follows (32: the 16
    /// indices of `i8x16.shuffle`).
    Op {
        params: &'static [ValType],
        result: ValType,
        lanes: u8,
    },
    /// A load of a vector with this alignment at most.
    Load {
        align: u32,
    },
    Store,
    LoadLane {
        align: u32,
    },
    StoreLane {
        align: u32,
    },
}

/// The number of `i8x16.shuffle`.
pub(crate) const SHUFFLE: u16 = 13;

/// The shape of the instruction with this number.
pub(crate) fn shape(op: u16) -> Option<Shape> {
    const ONE: &[ValType] = &[V128];
    const TWO: &[ValType] = &[V128, V128];
    const THREE: &[ValType] = &[V128, V128, V128];
    let op_of = |params, result, lanes| Shape::Op {
        params,
        result,
        lanes,
    };
    Some(match op {
        0 => Shape::Load { align: 4 },
        1..=6 | 10 | 93 => Shape::Load { align: 3 },
        7 => Shape::Load { align: 0 },
        8 => Shape::Load { align: 1 },
        9 | 92 => Shape::Load { align: 2 },
        11 => Shape::Store,
        12 => Shape::Const,
        13 => op_of(TWO, V128, 32),
        15..=17 => op_of(&[I32], V128, 0),
        18 => op_of(&[I64], V128, 0),
        19 => op_of(&[F32], V128, 0),
        20 => op_of(&[F64], V128, 0),
        21 | 22 => op_of(ONE, I32, 16),
        23 => op_of(&[V128, I32], V128, 16),
        24 | 25 => op_of(ONE, I32, 8),
        26 => op_of(&[V128, I32], V128, 8),
        27 => op_of(ONE, I32, 4),
        28 => op_of(&[V128, I32], V128, 4),
        29 => op_of(ONE, I64, 2),
        30 => op_of(&[V128, I64], V128, 2),
        31 => op_of(ONE, F32, 4),
        32 => op_of(&[V128, F32], V128, 4),
        33 => op_of(ONE, F64, 2),
        34 => op_of(&[V128, F64], V128, 2),
        82 | 261..=268 | 275 => op_of(THREE, V128, 0),
        // `any_true`, `all_true`, `bitmask`.
        83 | 99 | 100 | 131 | 132 | 163 | 164 | 195 | 196 => op_of(ONE, I32, 0),
        84 => Shape::LoadLane { align: 0 },
        85 => Shape::LoadLane { align: 1 },
        86 => Shape::LoadLane { align: 2 },
        87 => Shape::LoadLane { align: 3 },
        88 => Shape::StoreLane { align: 0 },
        89 => Shape::StoreLane { align: 1 },
        90 => Shape::StoreLane { align: 2 },
        91 => Shape::StoreLane { align: 3 },
        // The shifts.
        107..=109 | 139..=141 | 171..=173 | 203..=205 => op_of(&[V128, I32], V128, 0),
        77
        | 94..=98
        | 103..=106
        | 116
        | 117
        | 122
        | 124..=129
        | 135..=138
        | 148
        | 160
        | 161
        | 167..=170
        | 192
        | 193
        | 199..=202
        | 224
        | 225
        | 227
        | 236
        | 237
        | 239
        | 248..=255
        | 257..=260 => op_of(ONE, V128, 0),
        154
        | 162
        | 165
        | 166
        | 175
        | 176
        | 178..=180
        | 187
        | 194
        | 197
        | 198
        | 207
        | 208
        | 210..=212
        | 226
        | 238 => return None,
        14 | 35..=274 => op_of(TWO, V128, 0),
        _ => return None,
    })
}

/// A vector as lanes of a type.
trait Lanes<T, const N: usize>: Sized {
    fn lanes(self) -> [T; N];
    fn vector(lanes: [T; N]) -> Self;
}

macro_rules! lanes {
    ($($ty:ty, $n:literal, $bits:ty;)*) => {
        $(impl Lanes<$ty, $n> for u128 {
            #[inline]
            fn lanes(self) -> [$ty; $n] {
                std::array::from_fn(|lane| {
                    (self >> (lane * (128 / $n))) as $bits as $ty
                })
            }

            #[inline]
            fn vector(lanes: [$ty; $n]) -> u128 {
                let mut vector = 0;
                for (lane, value) in lanes.into_iter().enumerate() {
                    vector |= u128::from(value as $bits) << (lane * (128 / $n));
                }
                vector
            }
        })*
    };
}

lanes! {
    i8, 16, u8;
    u8, 16, u8;
    i16, 8, u16;
    u16, 8, u16;
    i32, 4, u32;
    u32, 4, u32;
    i64, 2, u64;
    u64, 2, u64;
}

impl Lanes<f32, 4> for u128 {
    #[inline]
    fn lanes(self) -> [f32; 4] {
        <u128 as Lanes<u32, 4>>::lanes(self).map(f32::from_bits)
    }

    #[inline]
    fn vector(lanes: [f32; 4]) -> u128 {
        <u128 as Lanes<u32, 4>>::vector(lanes.map(f32::to_bits))
    }
}

impl Lanes<f64, 2> for u128 {
    #[inline]
    fn lanes(self) -> [f64; 2] {
        <u128 as Lanes<u64, 2>>::lanes(self).map(f64::from_bits)
    }

    #[inline]
    fn vector(lanes: [f64; 2]) -> u128 {
        <u128 as Lanes<u64, 2>>::vector(lanes.map(f64::to_bits))
    }
}

/// Applies `f` to each lane.
#[inline]
fn map<T, U, const N: usize>(a: u128, f: impl Fn(T) -> U) -> u128
where
    u128: Lanes<T, N> + Lanes<U, N>,
{
    let lanes: [T; N] = a.lanes();
    <u128 as Lanes<U, N>>::vector(lanes.map(f))
}

/// Applies `f` to each pair of lanes.
#[inline]
fn zip<T: Copy, U, const N: usize>(a: u128, b: u128, f: impl Fn(T, T) -> U) -> u128
where
    u128: Lanes<T, N> + Lanes<U, N>,
{
    let (a, b): ([T; N], [T; N]) = (a.lanes(), b.lanes());
    <u128 as Lanes<U, N>>::vector(std::array::from_fn(|lane| f(a[lane], b[lane])))
}

/// Applies `f` to each group of three lanes.
#[inline]
fn zip3<T: Copy, const N: usize>(a: u128, b: u128, c: u128, f: impl Fn(T, T, T) -> T) -> u128
where
    u128: Lanes<T, N>,
{
    let (a, b, c): ([T; N], [T; N], [T; N]) = (a.lanes(), b.lanes(), c.lanes());
    <u128 as Lanes<T, N>>::vector(std::array::from_fn(|lane| f(a[lane], b[lane], c[lane])))
}

/// A comparison of the lanes: all bits of the lane for true.
macro_rules! compare_lanes {
    ($ty:ty, $n:literal, $mask:ty, $a:expr, $b:expr, $test:expr) => {{
        let (a, b): ([$ty; $n], [$ty; $n]) = ($a.lanes(), $b.lanes());
        let test: fn(&$ty, &$ty) -> bool = $test;
        <u128 as Lanes<$mask, $n>>::vector(std::array::from_fn(|lane| {
            if test(&a[lane], &b[lane]) {
                <$mask>::MAX
            } else {
                0
            }
        }))
    }};
}

/// The ten integer comparisons in the order of the opcodes.
macro_rules! integer_compares {
    ($number:expr, $signed:ty, $unsigned:ty, $n:literal, $a:expr, $b:expr) => {
        match $number {
            0 => compare_lanes!($unsigned, $n, $unsigned, $a, $b, |x, y| x == y),
            1 => compare_lanes!($unsigned, $n, $unsigned, $a, $b, |x, y| x != y),
            2 => compare_lanes!($signed, $n, $unsigned, $a, $b, |x, y| x < y),
            3 => compare_lanes!($unsigned, $n, $unsigned, $a, $b, |x, y| x < y),
            4 => compare_lanes!($signed, $n, $unsigned, $a, $b, |x, y| x > y),
            5 => compare_lanes!($unsigned, $n, $unsigned, $a, $b, |x, y| x > y),
            6 => compare_lanes!($signed, $n, $unsigned, $a, $b, |x, y| x <= y),
            7 => compare_lanes!($unsigned, $n, $unsigned, $a, $b, |x, y| x <= y),
            8 => compare_lanes!($signed, $n, $unsigned, $a, $b, |x, y| x >= y),
            _ => compare_lanes!($unsigned, $n, $unsigned, $a, $b, |x, y| x >= y),
        }
    };
}

/// The six float comparisons in the order of the opcodes.
macro_rules! float_compares {
    ($number:expr, $ty:ty, $mask:ty, $n:literal, $a:expr, $b:expr) => {
        match $number {
            0 => compare_lanes!($ty, $n, $mask, $a, $b, |x, y| x == y),
            1 => compare_lanes!($ty, $n, $mask, $a, $b, |x, y| x != y),
            2 => compare_lanes!($ty, $n, $mask, $a, $b, |x, y| x < y),
            3 => compare_lanes!($ty, $n, $mask, $a, $b, |x, y| x > y),
            4 => compare_lanes!($ty, $n, $mask, $a, $b, |x, y| x <= y),
            _ => compare_lanes!($ty, $n, $mask, $a, $b, |x, y| x >= y),
        }
    };
}

/// Widens the lanes from `first` on.
macro_rules! extend {
    ($from:ty, $n:literal, $to:ty, $half:literal, $a:expr, $first:expr) => {{
        let a: [$from; $n] = $a.lanes();
        <u128 as Lanes<$to, $half>>::vector(std::array::from_fn(|lane| {
            <$to>::from(a[lane + $first])
        }))
    }};
}

/// Multiplies the lanes from `first` on into lanes of twice the width.
macro_rules! extend_multiply {
    ($from:ty, $n:literal, $to:ty, $half:literal, $a:expr, $b:expr, $first:expr) => {{
        let (a, b): ([$from; $n], [$from; $n]) = ($a.lanes(), $b.lanes());
        <u128 as Lanes<$to, $half>>::vector(std::array::from_fn(|lane| {
            <$to>::from(a[lane + $first]).wrapping_mul(<$to>::from(b[lane + $first]))
        }))
    }};
}

/// Adds the pairs of neighbours into lanes of twice the width.
macro_rules! extend_add {
    ($from:ty, $n:literal, $to:ty, $half:literal, $a:expr) => {{
        let a: [$from; $n] = $a.lanes();
        <u128 as Lanes<$to, $half>>::vector(std::array::from_fn(|lane| {
            <$to>::from(a[lane * 2]).wrapping_add(<$to>::from(a[lane * 2 + 1]))
        }))
    }};
}

/// Narrows the lanes of both vectors with saturation.
macro_rules! narrow {
    ($from:ty, $n:literal, $to:ty, $double:literal, $a:expr, $b:expr) => {{
        let (a, b): ([$from; $n], [$from; $n]) = ($a.lanes(), $b.lanes());
        <u128 as Lanes<$to, $double>>::vector(std::array::from_fn(|lane| {
            let value = if lane < $n { a[lane] } else { b[lane - $n] };
            value.clamp(<$from>::from(<$to>::MIN), <$from>::from(<$to>::MAX)) as $to
        }))
    }};
}

macro_rules! all_true {
    ($ty:ty, $n:literal, $a:expr) => {{
        let lanes: [$ty; $n] = $a.lanes();
        u128::from(lanes.iter().all(|&lane| lane != 0))
    }};
}

macro_rules! bitmask {
    ($ty:ty, $n:literal, $a:expr) => {{
        let lanes: [$ty; $n] = $a.lanes();
        lanes
            .iter()
            .enumerate()
            .fold(0u128, |mask, (lane, &value)| {
                mask | u128::from(value < 0) << lane
            })
    }};
}

/// Changes one lane.
fn replace(a: u128, lane: u16, bits: u32, value: u64) -> u128 {
    let shift = u32::from(lane) * bits;
    let mask = (u128::from(u64::MAX) >> (64 - bits)) << shift;
    (a & !mask) | (u128::from(value) << shift & mask)
}

/// `i8x16.swizzle`: a lane index past the end gives zero.
fn swizzle(a: u128, b: u128) -> u128 {
    let a = a.to_le_bytes();
    let lanes = b
        .to_le_bytes()
        .map(|index| a.get(usize::from(index)).copied().unwrap_or(0));
    u128::from_le_bytes(lanes)
}

/// `i8x16.shuffle`.
pub(crate) fn shuffle(a: u128, b: u128, indices: u128) -> u128 {
    let (a, b) = (a.to_le_bytes(), b.to_le_bytes());
    let lanes = indices.to_le_bytes().map(|index| {
        let index = usize::from(index);
        a.get(index)
            .or_else(|| b.get(index.wrapping_sub(16)))
            .copied()
            .unwrap_or(0)
    });
    u128::from_le_bytes(lanes)
}

/// The products of the pairs of signed bytes, added.
fn dot_bytes(a: u128, b: u128) -> [i16; 8] {
    let (a, b): ([i8; 16], [i8; 16]) = (a.lanes(), b.lanes());
    std::array::from_fn(|lane| {
        let product = |at: usize| i16::from(a[at]).wrapping_mul(i16::from(b[at]));
        product(lane * 2).saturating_add(product(lane * 2 + 1))
    })
}

/// The result of an operator that does not use the memory. `b` and `c` are
/// zero when it does not take them.
#[rustfmt::skip]
#[allow(clippy::too_many_lines, reason = "one arm per instruction")]
pub(crate) fn execute(op: u16, a: u128, b: u128, c: u128, lane: u16) -> u128 {
    let count = b as u32;
    let lane_bits = |bits: u32| (a >> (u32::from(lane) * bits)) as u64;
    match op {
        14 | 256 => swizzle(a, b),
        15 => u128::from(a as u8) * 0x0101_0101_0101_0101_0101_0101_0101_0101,
        16 => u128::from(a as u16) * 0x0001_0001_0001_0001_0001_0001_0001_0001,
        17 | 19 => u128::from(a as u32) * 0x0000_0001_0000_0001_0000_0001_0000_0001,
        18 | 20 => u128::from(a as u64) * 0x0000_0000_0000_0001_0000_0000_0000_0001,
        21 => u128::from(i32::from(lane_bits(8) as i8) as u32),
        22 => u128::from(lane_bits(8) as u8),
        24 => u128::from(i32::from(lane_bits(16) as i16) as u32),
        25 => u128::from(lane_bits(16) as u16),
        27 | 31 => u128::from(lane_bits(32) as u32),
        29 | 33 => u128::from(lane_bits(64)),
        23 => replace(a, lane, 8, b as u64),
        26 => replace(a, lane, 16, b as u64),
        28 | 32 => replace(a, lane, 32, b as u64),
        30 | 34 => replace(a, lane, 64, b as u64),
        35..=44 => integer_compares!(op - 35, i8, u8, 16, a, b),
        45..=54 => integer_compares!(op - 45, i16, u16, 8, a, b),
        55..=64 => integer_compares!(op - 55, i32, u32, 4, a, b),
        65..=70 => float_compares!(op - 65, f32, u32, 4, a, b),
        71..=76 => float_compares!(op - 71, f64, u64, 2, a, b),
        77 => !a,
        78 => a & b,
        79 => a & !b,
        80 => a | b,
        81 => a ^ b,
        82 | 265..=268 => (a & c) | (b & !c),
        83 => u128::from(a != 0),
        94 => {
            let a: [f64; 2] = a.lanes();
            <u128 as Lanes<f32, 4>>::vector([a[0] as f32, a[1] as f32, 0.0, 0.0])
        }
        95 => {
            let a: [f32; 4] = a.lanes();
            <u128 as Lanes<f64, 2>>::vector([f64::from(a[0]), f64::from(a[1])])
        }
        96 => map::<i8, i8, 16>(a, i8::wrapping_abs),
        97 => map::<i8, i8, 16>(a, i8::wrapping_neg),
        98 => map::<u8, u8, 16>(a, |x| x.count_ones() as u8),
        99 => all_true!(u8, 16, a),
        100 => bitmask!(i8, 16, a),
        101 => narrow!(i16, 8, i8, 16, a, b),
        102 => narrow!(i16, 8, u8, 16, a, b),
        103 => map::<f32, f32, 4>(a, f32::ceil),
        104 => map::<f32, f32, 4>(a, f32::floor),
        105 => map::<f32, f32, 4>(a, f32::trunc),
        106 => map::<f32, f32, 4>(a, f32::round_ties_even),
        107 => map::<u8, u8, 16>(a, |x| x.wrapping_shl(count & 7)),
        108 => map::<i8, i8, 16>(a, |x| x.wrapping_shr(count & 7)),
        109 => map::<u8, u8, 16>(a, |x| x.wrapping_shr(count & 7)),
        110 => zip::<u8, u8, 16>(a, b, u8::wrapping_add),
        111 => zip::<i8, i8, 16>(a, b, i8::saturating_add),
        112 => zip::<u8, u8, 16>(a, b, u8::saturating_add),
        113 => zip::<u8, u8, 16>(a, b, u8::wrapping_sub),
        114 => zip::<i8, i8, 16>(a, b, i8::saturating_sub),
        115 => zip::<u8, u8, 16>(a, b, u8::saturating_sub),
        116 => map::<f64, f64, 2>(a, f64::ceil),
        117 => map::<f64, f64, 2>(a, f64::floor),
        118 => zip::<i8, i8, 16>(a, b, Ord::min),
        119 => zip::<u8, u8, 16>(a, b, Ord::min),
        120 => zip::<i8, i8, 16>(a, b, Ord::max),
        121 => zip::<u8, u8, 16>(a, b, Ord::max),
        122 => map::<f64, f64, 2>(a, f64::trunc),
        123 => zip::<u8, u8, 16>(a, b, |x, y| (u16::from(x) + u16::from(y)).div_ceil(2) as u8),
        124 => extend_add!(i8, 16, i16, 8, a),
        125 => extend_add!(u8, 16, u16, 8, a),
        126 => extend_add!(i16, 8, i32, 4, a),
        127 => extend_add!(u16, 8, u32, 4, a),
        128 => map::<i16, i16, 8>(a, i16::wrapping_abs),
        129 => map::<i16, i16, 8>(a, i16::wrapping_neg),
        130 | 273 => zip::<i16, i16, 8>(a, b, |x, y| {
            let product = (i32::from(x) * i32::from(y) + 0x4000) >> 15;
            product.min(i32::from(i16::MAX)) as i16
        }),
        131 => all_true!(u16, 8, a),
        132 => bitmask!(i16, 8, a),
        133 => narrow!(i32, 4, i16, 8, a, b),
        134 => narrow!(i32, 4, u16, 8, a, b),
        135 => extend!(i8, 16, i16, 8, a, 0),
        136 => extend!(i8, 16, i16, 8, a, 8),
        137 => extend!(u8, 16, u16, 8, a, 0),
        138 => extend!(u8, 16, u16, 8, a, 8),
        139 => map::<u16, u16, 8>(a, |x| x.wrapping_shl(count & 15)),
        140 => map::<i16, i16, 8>(a, |x| x.wrapping_shr(count & 15)),
        141 => map::<u16, u16, 8>(a, |x| x.wrapping_shr(count & 15)),
        142 => zip::<u16, u16, 8>(a, b, u16::wrapping_add),
        143 => zip::<i16, i16, 8>(a, b, i16::saturating_add),
        144 => zip::<u16, u16, 8>(a, b, u16::saturating_add),
        145 => zip::<u16, u16, 8>(a, b, u16::wrapping_sub),
        146 => zip::<i16, i16, 8>(a, b, i16::saturating_sub),
        147 => zip::<u16, u16, 8>(a, b, u16::saturating_sub),
        148 => map::<f64, f64, 2>(a, f64::round_ties_even),
        149 => zip::<u16, u16, 8>(a, b, u16::wrapping_mul),
        150 => zip::<i16, i16, 8>(a, b, Ord::min),
        151 => zip::<u16, u16, 8>(a, b, Ord::min),
        152 => zip::<i16, i16, 8>(a, b, Ord::max),
        153 => zip::<u16, u16, 8>(a, b, Ord::max),
        155 => zip::<u16, u16, 8>(a, b, |x, y| (u32::from(x) + u32::from(y)).div_ceil(2) as u16),
        156 => extend_multiply!(i8, 16, i16, 8, a, b, 0),
        157 => extend_multiply!(i8, 16, i16, 8, a, b, 8),
        158 => extend_multiply!(u8, 16, u16, 8, a, b, 0),
        159 => extend_multiply!(u8, 16, u16, 8, a, b, 8),
        160 => map::<i32, i32, 4>(a, i32::wrapping_abs),
        161 => map::<i32, i32, 4>(a, i32::wrapping_neg),
        163 => all_true!(u32, 4, a),
        164 => bitmask!(i32, 4, a),
        167 => extend!(i16, 8, i32, 4, a, 0),
        168 => extend!(i16, 8, i32, 4, a, 4),
        169 => extend!(u16, 8, u32, 4, a, 0),
        170 => extend!(u16, 8, u32, 4, a, 4),
        171 => map::<u32, u32, 4>(a, |x| x.wrapping_shl(count)),
        172 => map::<i32, i32, 4>(a, |x| x.wrapping_shr(count)),
        173 => map::<u32, u32, 4>(a, |x| x.wrapping_shr(count)),
        174 => zip::<u32, u32, 4>(a, b, u32::wrapping_add),
        177 => zip::<u32, u32, 4>(a, b, u32::wrapping_sub),
        181 => zip::<u32, u32, 4>(a, b, u32::wrapping_mul),
        182 => zip::<i32, i32, 4>(a, b, Ord::min),
        183 => zip::<u32, u32, 4>(a, b, Ord::min),
        184 => zip::<i32, i32, 4>(a, b, Ord::max),
        185 => zip::<u32, u32, 4>(a, b, Ord::max),
        186 => {
            let (a, b): ([i16; 8], [i16; 8]) = (a.lanes(), b.lanes());
            let product = |at: usize| i32::from(a[at]) * i32::from(b[at]);
            <u128 as Lanes<i32, 4>>::vector(std::array::from_fn(|lane| {
                product(lane * 2).wrapping_add(product(lane * 2 + 1))
            }))
        }
        188 => extend_multiply!(i16, 8, i32, 4, a, b, 0),
        189 => extend_multiply!(i16, 8, i32, 4, a, b, 4),
        190 => extend_multiply!(u16, 8, u32, 4, a, b, 0),
        191 => extend_multiply!(u16, 8, u32, 4, a, b, 4),
        192 => map::<i64, i64, 2>(a, i64::wrapping_abs),
        193 => map::<i64, i64, 2>(a, i64::wrapping_neg),
        195 => all_true!(u64, 2, a),
        196 => bitmask!(i64, 2, a),
        199 => extend!(i32, 4, i64, 2, a, 0),
        200 => extend!(i32, 4, i64, 2, a, 2),
        201 => extend!(u32, 4, u64, 2, a, 0),
        202 => extend!(u32, 4, u64, 2, a, 2),
        203 => map::<u64, u64, 2>(a, |x| x.wrapping_shl(count)),
        204 => map::<i64, i64, 2>(a, |x| x.wrapping_shr(count)),
        205 => map::<u64, u64, 2>(a, |x| x.wrapping_shr(count)),
        206 => zip::<u64, u64, 2>(a, b, u64::wrapping_add),
        209 => zip::<u64, u64, 2>(a, b, u64::wrapping_sub),
        213 => zip::<u64, u64, 2>(a, b, u64::wrapping_mul),
        214 => compare_lanes!(i64, 2, u64, a, b, |x, y| x == y),
        215 => compare_lanes!(i64, 2, u64, a, b, |x, y| x != y),
        216 => compare_lanes!(i64, 2, u64, a, b, |x, y| x < y),
        217 => compare_lanes!(i64, 2, u64, a, b, |x, y| x > y),
        218 => compare_lanes!(i64, 2, u64, a, b, |x, y| x <= y),
        219 => compare_lanes!(i64, 2, u64, a, b, |x, y| x >= y),
        220 => extend_multiply!(i32, 4, i64, 2, a, b, 0),
        221 => extend_multiply!(i32, 4, i64, 2, a, b, 2),
        222 => extend_multiply!(u32, 4, u64, 2, a, b, 0),
        223 => extend_multiply!(u32, 4, u64, 2, a, b, 2),
        224 => map::<f32, f32, 4>(a, f32::abs),
        225 => map::<u32, u32, 4>(a, |x| x ^ 1 << 31),
        227 => map::<f32, f32, 4>(a, f32::sqrt),
        228 => zip::<f32, f32, 4>(a, b, |x, y| x + y),
        229 => zip::<f32, f32, 4>(a, b, |x, y| x - y),
        230 => zip::<f32, f32, 4>(a, b, |x, y| x * y),
        231 => zip::<f32, f32, 4>(a, b, |x, y| x / y),
        232 | 269 => zip::<f32, f32, 4>(a, b, f32_min),
        233 | 270 => zip::<f32, f32, 4>(a, b, f32_max),
        234 => zip::<f32, f32, 4>(a, b, |x, y| if y < x { y } else { x }),
        235 => zip::<f32, f32, 4>(a, b, |x, y| if x < y { y } else { x }),
        236 => map::<f64, f64, 2>(a, f64::abs),
        237 => map::<u64, u64, 2>(a, |x| x ^ 1 << 63),
        239 => map::<f64, f64, 2>(a, f64::sqrt),
        240 => zip::<f64, f64, 2>(a, b, |x, y| x + y),
        241 => zip::<f64, f64, 2>(a, b, |x, y| x - y),
        242 => zip::<f64, f64, 2>(a, b, |x, y| x * y),
        243 => zip::<f64, f64, 2>(a, b, |x, y| x / y),
        244 | 271 => zip::<f64, f64, 2>(a, b, f64_min),
        245 | 272 => zip::<f64, f64, 2>(a, b, f64_max),
        246 => zip::<f64, f64, 2>(a, b, |x, y| if y < x { y } else { x }),
        247 => zip::<f64, f64, 2>(a, b, |x, y| if x < y { y } else { x }),
        248 | 257 => map::<f32, u32, 4>(a, i32_sat_f32),
        249 | 258 => map::<f32, u32, 4>(a, u32_sat_f32),
        250 => map::<i32, f32, 4>(a, |x| x as f32),
        251 => map::<u32, f32, 4>(a, |x| x as f32),
        252 | 259 => {
            let a: [f64; 2] = a.lanes();
            <u128 as Lanes<u32, 4>>::vector([i32_sat_f64(a[0]), i32_sat_f64(a[1]), 0, 0])
        }
        253 | 260 => {
            let a: [f64; 2] = a.lanes();
            <u128 as Lanes<u32, 4>>::vector([u32_sat_f64(a[0]), u32_sat_f64(a[1]), 0, 0])
        }
        254 => {
            let a: [i32; 4] = a.lanes();
            <u128 as Lanes<f64, 2>>::vector([f64::from(a[0]), f64::from(a[1])])
        }
        255 => {
            let a: [u32; 4] = a.lanes();
            <u128 as Lanes<f64, 2>>::vector([f64::from(a[0]), f64::from(a[1])])
        }
        261 => zip3::<f32, 4>(a, b, c, f32::mul_add),
        262 => zip3::<f32, 4>(a, b, c, |x, y, z| (-x).mul_add(y, z)),
        263 => zip3::<f64, 2>(a, b, c, f64::mul_add),
        264 => zip3::<f64, 2>(a, b, c, |x, y, z| (-x).mul_add(y, z)),
        274 => <u128 as Lanes<i16, 8>>::vector(dot_bytes(a, b)),
        275 => {
            let products = dot_bytes(a, b);
            let c: [i32; 4] = c.lanes();
            <u128 as Lanes<i32, 4>>::vector(std::array::from_fn(|lane| {
                (i32::from(products[lane * 2]) + i32::from(products[lane * 2 + 1]))
                    .wrapping_add(c[lane])
            }))
        }
        _ => 0,
    }
}

/// The number of bytes that a load or store of the memory touches.
pub(crate) fn memory_size(op: u16) -> usize {
    match op {
        0 | 11 => 16,
        7 | 84 | 88 => 1,
        8 | 85 | 89 => 2,
        9 | 86 | 90 | 92 => 4,
        _ => 8,
    }
}

/// The vector that a load gives for the bytes that it read; `old` is the
/// vector whose lane a lane load changes.
pub(crate) fn load(op: u16, bytes: u128, old: u128, lane: u16) -> u128 {
    match op {
        1 => execute(135, bytes, 0, 0, 0),
        2 => execute(137, bytes, 0, 0, 0),
        3 => execute(167, bytes, 0, 0, 0),
        4 => execute(169, bytes, 0, 0, 0),
        5 => execute(199, bytes, 0, 0, 0),
        6 => execute(201, bytes, 0, 0, 0),
        7..=10 => execute(op + 8, bytes, 0, 0, 0),
        84..=87 => replace(old, lane, 8 << (op - 84), bytes as u64),
        _ => bytes,
    }
}

/// The bits that a store writes, in the low bits.
pub(crate) fn stored(op: u16, value: u128, lane: u16) -> u128 {
    match op {
        88..=91 => value >> (u32::from(lane) * (8 << (op - 88))),
        _ => value,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lanes_round_trip() {
        let vector = 0x0F0E_0D0C_0B0A_0908_0706_0504_0302_0100_u128;
        let bytes: [u8; 16] = vector.lanes();
        assert_eq!(bytes, std::array::from_fn(|lane| lane as u8));
        assert_eq!(<u128 as Lanes<u8, 16>>::vector(bytes), vector);
        let words: [i32; 4] = vector.lanes();
        assert_eq!(words[1], 0x0706_0504);
        assert_eq!(<u128 as Lanes<i32, 4>>::vector(words), vector);
    }

    #[test]
    fn some_operators() {
        let ones = u128::MAX;
        assert_eq!(execute(100, ones, 0, 0, 0), 0xFFFF);
        assert_eq!(execute(99, ones, 0, 0, 0), 1);
        assert_eq!(execute(99, ones << 8, 0, 0, 0), 0);
        assert_eq!(execute(21, 0x80, 0, 0, 0), u128::from(0xFFFF_FF80_u32));
        assert_eq!(execute(23, 0, 0x1FF, 0, 15), 0xFF << 120);
        assert_eq!(execute(110, ones, execute(15, 1, 0, 0, 0), 0, 0), 0);
        assert_eq!(shuffle(1, 2, 16), 0x0101_0101_0101_0101_0101_0101_0101_0102);
        assert_eq!(execute(101, 0x7FFF, 0x8000, 0, 0), 0x80 << 64 | 0x7F);
        assert_eq!(execute(102, 0x7FFF, 0x8000, 0, 0), 0xFF);
        assert_eq!(stored(89, 0xBEEF << 16, 1), 0xBEEF);
        assert_eq!(load(85, 0xBEEF, ones, 0), ones ^ 0x4110);
    }

    /// Every number that has a shape gives a result, and none panics.
    #[test]
    fn every_number_runs() {
        for op in 0..=600 {
            if let Some(Shape::Op { .. }) = shape(op) {
                for value in [0, u128::MAX, 0x7FC0_0000_8000_0000_FF80_0000_0000_0001] {
                    execute(op, value, value, value, 0);
                }
            }
        }
        assert!(shape(276).is_none() && shape(154).is_none());
    }
}
