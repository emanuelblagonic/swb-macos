//! Tokens of the parser (GLSL ES 3.00 §3.1 phase 11, §3.7 to §3.9, §4.1.3,
//! §4.1.4; <https://registry.khronos.org/OpenGL/specs/es/3.0/GLSL_ES_Specification_3.00.pdf>).
//!
//! Turns the preprocessor's tokens into keywords, identifiers, constants and
//! operators. The messages copy Chromium's where it was measured (cases
//! `compile` and `front-end` of `tools/probes/webgl-design.json`).

use crate::Version;
use crate::diag::{Diagnostic, Location};
use crate::names::{NameId, Names};
use crate::pp::lexer::{PpKind, PpToken, Punct};
use crate::tree::{BasicType, Precision};

/// The keywords of GLSL ES 3.00 §3.8 and of GLSL ES 1.00 §3.6, but `true`
/// and `false`.
#[allow(missing_docs)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Keyword {
    Const,
    Uniform,
    Layout,
    Centroid,
    Flat,
    Smooth,
    Break,
    Continue,
    Do,
    For,
    While,
    Switch,
    Case,
    Default,
    If,
    Else,
    In,
    Out,
    InOut,
    Invariant,
    Discard,
    Return,
    Precision(Precision),
    PrecisionStmt,
    Struct,
    Type(BasicType),
    /// GLSL ES 1.00: `attribute`.
    Attribute,
    /// GLSL ES 1.00: `varying`.
    Varying,
    /// GLSL ES 1.00: a type of an extension that swb does not have
    /// (`sampler2DRect`, `samplerExternalOES`); Chromium names the
    /// extension when a declaration uses it.
    ExtensionType {
        word: &'static str,
        extension: &'static str,
    },
}

impl Keyword {
    pub(crate) fn text(self) -> &'static str {
        match self {
            Self::Const => "const",
            Self::Uniform => "uniform",
            Self::Layout => "layout",
            Self::Centroid => "centroid",
            Self::Flat => "flat",
            Self::Smooth => "smooth",
            Self::Break => "break",
            Self::Continue => "continue",
            Self::Do => "do",
            Self::For => "for",
            Self::While => "while",
            Self::Switch => "switch",
            Self::Case => "case",
            Self::Default => "default",
            Self::If => "if",
            Self::Else => "else",
            Self::In => "in",
            Self::Out => "out",
            Self::InOut => "inout",
            Self::Invariant => "invariant",
            Self::Discard => "discard",
            Self::Return => "return",
            Self::Precision(Precision::Low) => "lowp",
            Self::Precision(Precision::Medium) => "mediump",
            Self::Precision(Precision::High) => "highp",
            Self::PrecisionStmt => "precision",
            Self::Struct => "struct",
            Self::Type(t) => basic_type_name(t),
            Self::Attribute => "attribute",
            Self::Varying => "varying",
            Self::ExtensionType { word, .. } => word,
        }
    }
}

/// The keyword that names a basic type.
pub(crate) fn basic_type_name(t: BasicType) -> &'static str {
    use BasicType as T;
    match t {
        T::Void => "void",
        T::Bool => "bool",
        T::Int => "int",
        T::Uint => "uint",
        T::Float => "float",
        T::Vec2 => "vec2",
        T::Vec3 => "vec3",
        T::Vec4 => "vec4",
        T::BVec2 => "bvec2",
        T::BVec3 => "bvec3",
        T::BVec4 => "bvec4",
        T::IVec2 => "ivec2",
        T::IVec3 => "ivec3",
        T::IVec4 => "ivec4",
        T::UVec2 => "uvec2",
        T::UVec3 => "uvec3",
        T::UVec4 => "uvec4",
        T::Mat2 => "mat2",
        T::Mat3 => "mat3",
        T::Mat4 => "mat4",
        T::Mat2x3 => "mat2x3",
        T::Mat2x4 => "mat2x4",
        T::Mat3x2 => "mat3x2",
        T::Mat3x4 => "mat3x4",
        T::Mat4x2 => "mat4x2",
        T::Mat4x3 => "mat4x3",
        T::Sampler2D => "sampler2D",
        T::Sampler3D => "sampler3D",
        T::SamplerCube => "samplerCube",
        T::Sampler2DShadow => "sampler2DShadow",
        T::SamplerCubeShadow => "samplerCubeShadow",
        T::Sampler2DArray => "sampler2DArray",
        T::Sampler2DArrayShadow => "sampler2DArrayShadow",
        T::ISampler2D => "isampler2D",
        T::ISampler3D => "isampler3D",
        T::ISamplerCube => "isamplerCube",
        T::ISampler2DArray => "isampler2DArray",
        T::USampler2D => "usampler2D",
        T::USampler3D => "usampler3D",
        T::USamplerCube => "usamplerCube",
        T::USampler2DArray => "usampler2DArray",
    }
}

/// The keyword of `text` (§3.8), `true` and `false` excluded.
pub(crate) fn keyword(text: &str) -> Option<Keyword> {
    use BasicType as T;
    use Keyword as K;
    Some(match text {
        "const" => K::Const,
        "uniform" => K::Uniform,
        "layout" => K::Layout,
        "centroid" => K::Centroid,
        "flat" => K::Flat,
        "smooth" => K::Smooth,
        "break" => K::Break,
        "continue" => K::Continue,
        "do" => K::Do,
        "for" => K::For,
        "while" => K::While,
        "switch" => K::Switch,
        "case" => K::Case,
        "default" => K::Default,
        "if" => K::If,
        "else" => K::Else,
        "in" => K::In,
        "out" => K::Out,
        "inout" => K::InOut,
        "invariant" => K::Invariant,
        "discard" => K::Discard,
        "return" => K::Return,
        "lowp" => K::Precision(Precision::Low),
        "mediump" => K::Precision(Precision::Medium),
        "highp" => K::Precision(Precision::High),
        "precision" => K::PrecisionStmt,
        "struct" => K::Struct,
        "void" => K::Type(T::Void),
        "bool" => K::Type(T::Bool),
        "int" => K::Type(T::Int),
        "uint" => K::Type(T::Uint),
        "float" => K::Type(T::Float),
        "vec2" => K::Type(T::Vec2),
        "vec3" => K::Type(T::Vec3),
        "vec4" => K::Type(T::Vec4),
        "bvec2" => K::Type(T::BVec2),
        "bvec3" => K::Type(T::BVec3),
        "bvec4" => K::Type(T::BVec4),
        "ivec2" => K::Type(T::IVec2),
        "ivec3" => K::Type(T::IVec3),
        "ivec4" => K::Type(T::IVec4),
        "uvec2" => K::Type(T::UVec2),
        "uvec3" => K::Type(T::UVec3),
        "uvec4" => K::Type(T::UVec4),
        "mat2" | "mat2x2" => K::Type(T::Mat2),
        "mat3" | "mat3x3" => K::Type(T::Mat3),
        "mat4" | "mat4x4" => K::Type(T::Mat4),
        "mat2x3" => K::Type(T::Mat2x3),
        "mat2x4" => K::Type(T::Mat2x4),
        "mat3x2" => K::Type(T::Mat3x2),
        "mat3x4" => K::Type(T::Mat3x4),
        "mat4x2" => K::Type(T::Mat4x2),
        "mat4x3" => K::Type(T::Mat4x3),
        "sampler2D" => K::Type(T::Sampler2D),
        "sampler3D" => K::Type(T::Sampler3D),
        "samplerCube" => K::Type(T::SamplerCube),
        "sampler2DShadow" => K::Type(T::Sampler2DShadow),
        "samplerCubeShadow" => K::Type(T::SamplerCubeShadow),
        "sampler2DArray" => K::Type(T::Sampler2DArray),
        "sampler2DArrayShadow" => K::Type(T::Sampler2DArrayShadow),
        "isampler2D" => K::Type(T::ISampler2D),
        "isampler3D" => K::Type(T::ISampler3D),
        "isamplerCube" => K::Type(T::ISamplerCube),
        "isampler2DArray" => K::Type(T::ISampler2DArray),
        "usampler2D" => K::Type(T::USampler2D),
        "usampler3D" => K::Type(T::USampler3D),
        "usamplerCube" => K::Type(T::USamplerCube),
        "usampler2DArray" => K::Type(T::USampler2DArray),
        _ => return None,
    })
}

/// The words reserved for future use (§3.8): using one is an error.
fn is_reserved(text: &str) -> bool {
    matches!(
        text,
        "attribute"
            | "varying"
            | "coherent"
            | "volatile"
            | "restrict"
            | "readonly"
            | "writeonly"
            | "resource"
            | "atomic_uint"
            | "noperspective"
            | "patch"
            | "sample"
            | "subroutine"
            | "common"
            | "partition"
            | "active"
            | "asm"
            | "class"
            | "union"
            | "enum"
            | "typedef"
            | "template"
            | "this"
            | "goto"
            | "inline"
            | "noinline"
            | "public"
            | "static"
            | "extern"
            | "external"
            | "interface"
            | "long"
            | "short"
            | "double"
            | "half"
            | "fixed"
            | "unsigned"
            | "superp"
            | "input"
            | "output"
            | "hvec2"
            | "hvec3"
            | "hvec4"
            | "dvec2"
            | "dvec3"
            | "dvec4"
            | "fvec2"
            | "fvec3"
            | "fvec4"
            | "sampler3DRect"
            | "filter"
            | "image1D"
            | "image2D"
            | "image3D"
            | "imageCube"
            | "iimage1D"
            | "iimage2D"
            | "iimage3D"
            | "iimageCube"
            | "uimage1D"
            | "uimage2D"
            | "uimage3D"
            | "uimageCube"
            | "image1DArray"
            | "image2DArray"
            | "iimage1DArray"
            | "iimage2DArray"
            | "uimage1DArray"
            | "uimage2DArray"
            | "imageBuffer"
            | "iimageBuffer"
            | "uimageBuffer"
            | "sampler1D"
            | "sampler1DShadow"
            | "sampler1DArray"
            | "sampler1DArrayShadow"
            | "isampler1D"
            | "isampler1DArray"
            | "usampler1D"
            | "usampler1DArray"
            | "sampler2DRect"
            | "sampler2DRectShadow"
            | "isampler2DRect"
            | "usampler2DRect"
            | "samplerBuffer"
            | "isamplerBuffer"
            | "usamplerBuffer"
            | "sampler2DMS"
            | "isampler2DMS"
            | "usampler2DMS"
            | "sampler2DMSArray"
            | "isampler2DMSArray"
            | "usampler2DMSArray"
            | "sizeof"
            | "cast"
            | "namespace"
            | "using"
    )
}

/// What an identifier-like token is in GLSL ES 1.00 (§3.6 and §3.7 of
/// <https://registry.khronos.org/OpenGL/specs/es/2.0/GLSL_ES_Specification_1.00.pdf>;
/// Chromium, measured: probe cases `essl1-compile-*`): its keyword, or
/// `Err` for a reserved word. The words that only GLSL ES 3.00 has
/// (`uint`, `layout`, `case`, `sampler3D` is reserved) are identifiers.
fn essl1_keyword(text: &str) -> Result<Option<Keyword>, ()> {
    use Keyword as K;
    let k = match text {
        "attribute" => K::Attribute,
        "varying" => K::Varying,
        "sampler2DRect" => K::ExtensionType {
            word: "sampler2DRect",
            extension: "GL_ARB_texture_rectangle",
        },
        "samplerExternalOES" => K::ExtensionType {
            word: "samplerExternalOES",
            extension: "GL_OES_EGL_image_external",
        },
        "const" | "uniform" | "break" | "continue" | "do" | "for" | "while" | "if" | "else"
        | "in" | "out" | "inout" | "float" | "int" | "void" | "bool" | "lowp" | "mediump"
        | "highp" | "precision" | "invariant" | "discard" | "return" | "mat2" | "mat3" | "mat4"
        | "vec2" | "vec3" | "vec4" | "ivec2" | "ivec3" | "ivec4" | "bvec2" | "bvec3" | "bvec4"
        | "sampler2D" | "samplerCube" | "struct" => return Ok(keyword(text)),
        "asm"
        | "class"
        | "union"
        | "enum"
        | "typedef"
        | "template"
        | "this"
        | "packed"
        | "goto"
        | "switch"
        | "default"
        | "inline"
        | "noinline"
        | "volatile"
        | "public"
        | "static"
        | "extern"
        | "external"
        | "interface"
        | "flat"
        | "long"
        | "short"
        | "double"
        | "half"
        | "fixed"
        | "unsigned"
        | "superp"
        | "input"
        | "output"
        | "hvec2"
        | "hvec3"
        | "hvec4"
        | "dvec2"
        | "dvec3"
        | "dvec4"
        | "fvec2"
        | "fvec3"
        | "fvec4"
        | "sampler1D"
        | "sampler3D"
        | "sampler1DShadow"
        | "sampler2DShadow"
        | "sampler3DRect"
        | "sampler2DRectShadow"
        | "sizeof"
        | "cast"
        | "namespace"
        | "using" => return Err(()),
        _ => return Ok(None),
    };
    Ok(Some(k))
}

/// The value of a numeric constant.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Number {
    /// An int literal: its 32 bits.
    Int(u32),
    /// A uint literal.
    Uint(u32),
    /// A float literal; `overflow` when it was too large and became
    /// infinity.
    Float { value: f32, overflow: bool },
}

/// Why a numeric constant is wrong.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum NumberError {
    /// Not an integer or floating constant of §4.1.3 and §4.1.4.
    Invalid,
    /// An integer that needs more than 32 bits.
    Overflow,
}

impl NumberError {
    /// Chromium's message (measured).
    pub(crate) fn message(self) -> &'static str {
        match self {
            Self::Invalid => "invalid number",
            Self::Overflow => "Integer overflow",
        }
    }
}

/// Reads an integer constant (§4.1.3): decimal, octal or hexadecimal, with
/// an optional `u` or `U`.
pub(crate) fn parse_integer(text: &str) -> Result<Number, NumberError> {
    let (digits, unsigned) = match text.strip_suffix(['u', 'U']) {
        Some(rest) => (rest, true),
        None => (text, false),
    };
    let (digits, radix) = if let Some(hex) = digits
        .strip_prefix("0x")
        .or_else(|| digits.strip_prefix("0X"))
    {
        (hex, 16)
    } else if digits.len() > 1 && digits.starts_with('0') {
        (&digits[1..], 8)
    } else {
        (digits, 10)
    };
    if digits.is_empty() || !digits.chars().all(|c| c.is_digit(radix)) {
        return Err(NumberError::Invalid);
    }
    let mut value: u32 = 0;
    for c in digits.chars() {
        let d = c.to_digit(radix).ok_or(NumberError::Invalid)?;
        value = value
            .checked_mul(radix)
            .and_then(|v| v.checked_add(d))
            .ok_or(NumberError::Overflow)?;
    }
    Ok(if unsigned {
        Number::Uint(value)
    } else {
        Number::Int(value)
    })
}

/// Whether `text` has the form of a floating constant (§4.1.4), suffix
/// excluded.
fn is_float_form(text: &str) -> bool {
    let b = text.as_bytes();
    let digits = |mut i: usize| {
        while b.get(i).is_some_and(u8::is_ascii_digit) {
            i += 1;
        }
        i
    };
    let int_end = digits(0);
    let mut i = int_end;
    let mut fraction = false;
    if b.get(i) == Some(&b'.') {
        let frac_end = digits(i + 1);
        if int_end == 0 && frac_end == i + 1 {
            return false;
        }
        fraction = true;
        i = frac_end;
    } else if int_end == 0 {
        return false;
    }
    let mut exponent = false;
    if matches!(b.get(i), Some(b'e' | b'E')) {
        i += 1;
        if matches!(b.get(i), Some(b'+' | b'-')) {
            i += 1;
        }
        let end = digits(i);
        if end == i {
            return false;
        }
        exponent = true;
        i = end;
    }
    i == b.len() && (fraction || exponent)
}

/// Reads a numeric constant: an integer constant or a floating constant.
pub(crate) fn parse_number(text: &str) -> Result<Number, NumberError> {
    let body = text.strip_suffix(['f', 'F']).unwrap_or(text);
    if is_float_form(body) {
        let value: f32 = body.parse().map_err(|_| NumberError::Invalid)?;
        return Ok(Number::Float {
            value,
            overflow: value.is_infinite(),
        });
    }
    parse_integer(text)
}

/// A token of the parser.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Tok {
    Ident(NameId),
    Int(u32),
    Uint(u32),
    Float(f32),
    Bool(bool),
    Kw(Keyword),
    Punct(Punct),
    Eof,
    /// The preprocessor or the conversion failed here; the parser holds the
    /// diagnostic and reports it only if it reaches this token.
    Error,
}

/// A token with its place.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Token {
    pub(crate) tok: Tok,
    pub(crate) loc: Location,
    pub(crate) offset: usize,
    /// The spelling of identifiers and numbers.
    pub(crate) name: NameId,
}

impl Token {
    /// The spelling, as the log quotes it.
    pub(crate) fn text(&self, names: &Names) -> String {
        match self.tok {
            Tok::Ident(_) | Tok::Int(_) | Tok::Uint(_) | Tok::Float(_) => {
                names.text(self.name).to_owned()
            }
            Tok::Bool(b) => if b { "true" } else { "false" }.to_owned(),
            Tok::Kw(k) => k.text().to_owned(),
            Tok::Punct(p) => p.text().to_owned(),
            Tok::Eof | Tok::Error => String::new(),
        }
    }
}

/// A numeric constant of GLSL ES 1.00 (§4.1.2, §4.1.3; Chromium,
/// measured): no suffix; an integer that needs more than 32 bits is a
/// warning, and its value has all bits set.
fn essl1_number(text: &str) -> Result<(Number, bool), &'static str> {
    let float_form = is_float_form(text.strip_suffix(['f', 'F']).unwrap_or(text));
    if float_form && text.ends_with(['f', 'F']) {
        return Err("Floating-point suffix unsupported prior to GLSL ES 3.00");
    }
    if !float_form
        && !text.starts_with("0x")
        && !text.starts_with("0X")
        && text.ends_with(['u', 'U'])
    {
        return Err("Unsigned integers are unsupported prior to GLSL ES 3.00");
    }
    match parse_number(text) {
        Ok(n) => Ok((n, false)),
        Err(NumberError::Overflow) => Ok((Number::Int(u32::MAX), true)),
        Err(e) => Err(e.message()),
    }
}

/// Turns a preprocessing token into a token of the parser. A float that is
/// too large gives a warning (Chromium: `Float overflow`, measured).
pub(crate) fn convert(
    t: &PpToken,
    names: &Names,
    warnings: &mut Vec<Diagnostic>,
    version: Version,
) -> Result<Token, Diagnostic> {
    let token = |tok| Token {
        tok,
        loc: t.loc,
        offset: t.offset,
        name: t.name,
    };
    let text = || names.text(t.name);
    let error = |token: &str, message: &str| Diagnostic::error(t.loc, t.offset, token, message);
    Ok(match t.kind {
        PpKind::Ident => {
            let s = text();
            match s {
                "true" => token(Tok::Bool(true)),
                "false" => token(Tok::Bool(false)),
                _ if version == Version::Es100 => match essl1_keyword(s) {
                    Ok(Some(k)) => token(Tok::Kw(k)),
                    Ok(None) => token(Tok::Ident(t.name)),
                    Err(()) => return Err(error(s, "Illegal use of reserved word")),
                },
                _ => match keyword(s) {
                    Some(k) => token(Tok::Kw(k)),
                    None if is_reserved(s) => {
                        return Err(error(s, "Illegal use of reserved word"));
                    }
                    None => token(Tok::Ident(t.name)),
                },
            }
        }
        PpKind::Number if version == Version::Es100 => match essl1_number(text()) {
            Ok((Number::Int(v), overflow)) => {
                if overflow {
                    let w = Diagnostic::warning(t.loc, t.offset, text(), "Integer overflow");
                    warnings.push(w);
                }
                token(Tok::Int(v))
            }
            Ok((Number::Uint(v), _)) => token(Tok::Uint(v)),
            Ok((Number::Float { value, overflow }, _)) => {
                if overflow {
                    let w = Diagnostic::warning(t.loc, t.offset, text(), "Float overflow");
                    warnings.push(w);
                }
                token(Tok::Float(value))
            }
            Err(message) => return Err(error(text(), message)),
        },
        PpKind::Number => match parse_number(text()) {
            Ok(Number::Int(v)) => token(Tok::Int(v)),
            Ok(Number::Uint(v)) => token(Tok::Uint(v)),
            Ok(Number::Float { value, overflow }) => {
                if overflow {
                    warnings.push(Diagnostic::warning(
                        t.loc,
                        t.offset,
                        text(),
                        "Float overflow",
                    ));
                }
                token(Tok::Float(value))
            }
            Err(e) => return Err(error(text(), e.message())),
        },
        PpKind::Punct(p) => token(Tok::Punct(p)),
        PpKind::Eof => token(Tok::Eof),
        // A `#` that is not a directive: Chromium says "invalid character".
        PpKind::Hash => return Err(error("#", "invalid character")),
        PpKind::Other(c) if c.is_ascii_graphic() => {
            return Err(error(&c.to_string(), "invalid character"));
        }
        // Chromium shows a character outside ASCII as '?' (measured).
        PpKind::Other(_) => return Err(error("?", "syntax error")),
        PpKind::Newline => return Err(error("\n", "syntax error")),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn integer_constants() {
        assert_eq!(parse_integer("0"), Ok(Number::Int(0)));
        assert_eq!(parse_integer("42u"), Ok(Number::Uint(42)));
        assert_eq!(parse_integer("017"), Ok(Number::Int(15)));
        assert_eq!(parse_integer("0xffffffff"), Ok(Number::Int(u32::MAX)));
        assert_eq!(parse_integer("0XABcdEF00u"), Ok(Number::Uint(0xABCD_EF00)));
        assert_eq!(parse_integer("3000000000"), Ok(Number::Int(3_000_000_000)));
        assert_eq!(parse_integer("4294967295"), Ok(Number::Int(u32::MAX)));
        assert_eq!(parse_integer("5000000000"), Err(NumberError::Overflow));
        assert_eq!(parse_integer("0xffffffff0"), Err(NumberError::Overflow));
        assert_eq!(parse_integer("09"), Err(NumberError::Invalid));
        assert_eq!(parse_integer("0x"), Err(NumberError::Invalid));
        assert_eq!(parse_integer("1uu"), Err(NumberError::Invalid));
    }

    #[test]
    fn float_constants() {
        let f = |s| match parse_number(s) {
            Ok(Number::Float { value, .. }) => Some(value),
            _ => None,
        };
        assert_eq!(f("1."), Some(1.0));
        assert_eq!(f(".5"), Some(0.5));
        assert_eq!(f("1e3"), Some(1000.0));
        assert_eq!(f("1.5E-1f"), Some(0.15));
        assert_eq!(f("2.F"), Some(2.0));
        assert_eq!(f("1e99999999999"), Some(f32::INFINITY));
        assert_eq!(
            parse_number("1e50"),
            Ok(Number::Float {
                value: f32::INFINITY,
                overflow: true
            })
        );
        assert_eq!(f("1e-99999"), Some(0.0));
        for bad in ["1.0u", "1.0x", "1e", "1e+", "1.0ff", ".", "1.0.0", "0x1p3"] {
            assert_eq!(parse_number(bad), Err(NumberError::Invalid), "{bad}");
        }
    }

    #[test]
    fn keywords_and_reserved_words() {
        assert_eq!(keyword("mat3x3"), Some(Keyword::Type(BasicType::Mat3)));
        assert_eq!(
            keyword("sampler2DArrayShadow"),
            Some(Keyword::Type(BasicType::Sampler2DArrayShadow))
        );
        assert_eq!(keyword("buffer"), None);
        assert!(
            is_reserved("goto") && is_reserved("attribute") && is_reserved("usampler2DMSArray")
        );
        assert!(!is_reserved("shared") && !is_reserved("precise"));
        for t in [
            BasicType::Mat2x3,
            BasicType::USampler2DArray,
            BasicType::Void,
        ] {
            assert_eq!(keyword(basic_type_name(t)), Some(Keyword::Type(t)));
        }
    }
}
