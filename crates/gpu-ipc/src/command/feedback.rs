//! The transform feedback commands (ADR 0181 section 4; WebGL 2 §3.7.15,
//! OpenGL ES 3.0.6 §2.15): the objects, the indexed buffer bindings of
//! the bound object, begin, end, pause and resume, and the outputs that
//! the next link of a program captures. They are one variant of
//! [`ExtCommand`](super::ext::ExtCommand) with the operation numbers 136
//! to 144.
//!
//! The decoder checks the ids, the enums, the index of a binding point
//! and the shape of a range. The GPU process and `swb-gl-ffi` check
//! everything that depends on state: whether an object is active, what a
//! draw would write and whether the buffers have the room.

use super::decode::{read_enum, read_id, read_new_id, read_optional_id};
use super::{IdKind, Ids};
use crate::Error;
use crate::enums::FeedbackMode;
use crate::wire::{Reader, Writer};

pub(super) const FIRST_OP: u32 = 136;
pub(super) const LAST_OP: u32 = 144;

const CREATE: u32 = 136;
const DELETE: u32 = 137;
const BIND: u32 = 138;
const BIND_BUFFER: u32 = 139;
const BEGIN: u32 = 140;
const END: u32 = 141;
const PAUSE: u32 = 142;
const RESUME: u32 = 143;
const VARYINGS: u32 = 144;

/// The indexed binding points of a transform feedback object
/// (`MAX_TRANSFORM_FEEDBACK_SEPARATE_ATTRIBS`).
pub const MAX_FEEDBACK_BUFFERS: u32 = 4;
/// The most outputs that a program captures: one for each component of
/// `MAX_TRANSFORM_FEEDBACK_INTERLEAVED_COMPONENTS`.
pub(crate) const MAX_FEEDBACK_VARYINGS: u32 = 64;
/// The longest name of a captured output, as the driver knows it.
pub const MAX_FEEDBACK_NAME: usize = 256;
/// The largest offset or size of a range (`GLintptr` of a page).
const MAX_RANGE: u64 = 1 << 53;

/// A transform feedback command.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FeedbackCommand<'a> {
    /// `createTransformFeedback`.
    Create { feedback: u32 },
    /// `deleteTransformFeedback`.
    Delete { feedback: u32 },
    /// `bindTransformFeedback`; `None` is the context's own object.
    Bind { feedback: Option<u32> },
    /// `bindBufferBase` and `bindBufferRange` with
    /// `TRANSFORM_FEEDBACK_BUFFER`: the binding point `index` of the bound
    /// object. `range` is the offset and the size, both multiples of 4
    /// and the size above 0; `None` is the whole buffer.
    BindBuffer {
        index: u32,
        buffer: Option<u32>,
        range: Option<[u64; 2]>,
    },
    /// `beginTransformFeedback`.
    Begin { mode: FeedbackMode },
    /// `endTransformFeedback`.
    End,
    /// `pauseTransformFeedback`.
    Pause,
    /// `resumeTransformFeedback`.
    Resume,
    /// The outputs of the vertex shader that the next link of `program`
    /// captures ([`encode_varying_names`]), each to its own binding point
    /// (`separate`) or all to the first.
    Varyings {
        program: u32,
        separate: bool,
        names: &'a [u8],
    },
}

impl FeedbackCommand<'_> {
    pub(super) fn op(&self) -> u32 {
        match self {
            FeedbackCommand::Create { .. } => CREATE,
            FeedbackCommand::Delete { .. } => DELETE,
            FeedbackCommand::Bind { .. } => BIND,
            FeedbackCommand::BindBuffer { .. } => BIND_BUFFER,
            FeedbackCommand::Begin { .. } => BEGIN,
            FeedbackCommand::End => END,
            FeedbackCommand::Pause => PAUSE,
            FeedbackCommand::Resume => RESUME,
            FeedbackCommand::Varyings { .. } => VARYINGS,
        }
    }

    pub(super) fn encode(&self, w: &mut Writer) {
        match *self {
            FeedbackCommand::Create { feedback } | FeedbackCommand::Delete { feedback } => {
                w.u32(feedback);
            }
            FeedbackCommand::Bind { feedback } => w.u32(feedback.unwrap_or(0)),
            FeedbackCommand::BindBuffer {
                index,
                buffer,
                range,
            } => {
                w.u32(index);
                w.u32(buffer.unwrap_or(0));
                w.bool(range.is_some());
                let [offset, size] = range.unwrap_or([0, 0]);
                w.u64(offset);
                w.u64(size);
            }
            FeedbackCommand::Begin { mode } => w.u32(mode.gl()),
            FeedbackCommand::End | FeedbackCommand::Pause | FeedbackCommand::Resume => {}
            FeedbackCommand::Varyings {
                program,
                separate,
                names,
            } => {
                w.u32(program);
                w.bool(separate);
                w.bytes(names);
            }
        }
    }
}

/// The offset and the size of a range: multiples of 4, the size above 0
/// (OpenGL ES 3.0.6 §2.15.2 and §2.10.1.1).
fn read_range(r: &mut Reader<'_>) -> Result<Option<[u64; 2]>, Error> {
    let (given, offset, size) = (r.bool()?, r.u64()?, r.u64()?);
    if !given {
        return Ok(None);
    }
    for (what, value) in [
        ("feedback range offset", offset),
        ("feedback range size", size),
    ] {
        if value > MAX_RANGE || value % 4 != 0 {
            return Err(Error::OutOfRange { what, value });
        }
    }
    if size == 0 {
        return Err(Error::OutOfRange {
            what: "feedback range size",
            value: 0,
        });
    }
    Ok(Some([offset, size]))
}

/// Decodes the payload of a record of an operation from [`FIRST_OP`] to
/// [`LAST_OP`].
pub(super) fn decode<'a>(
    op: u32,
    r: &mut Reader<'a>,
    ids: &dyn Ids,
) -> Result<FeedbackCommand<'a>, Error> {
    let kind = IdKind::TransformFeedback;
    Ok(match op {
        CREATE => FeedbackCommand::Create {
            feedback: read_new_id(r, ids, kind)?,
        },
        DELETE => FeedbackCommand::Delete {
            feedback: read_id(r, ids, kind)?,
        },
        BIND => FeedbackCommand::Bind {
            feedback: read_optional_id(r, ids, kind)?,
        },
        BIND_BUFFER => FeedbackCommand::BindBuffer {
            index: r.u32_max("feedback buffer index", MAX_FEEDBACK_BUFFERS - 1)?,
            buffer: read_optional_id(r, ids, IdKind::Buffer)?,
            range: read_range(r)?,
        },
        BEGIN => FeedbackCommand::Begin {
            mode: read_enum(r, "feedback mode", FeedbackMode::from_gl)?,
        },
        END => FeedbackCommand::End,
        PAUSE => FeedbackCommand::Pause,
        RESUME => FeedbackCommand::Resume,
        VARYINGS => {
            let program = read_id(r, ids, IdKind::Program)?;
            let separate = r.bool()?;
            let names = r.bytes("feedback varyings", MAX_VARYING_LIST)?;
            let count = decode_varying_names(names)?.len();
            if separate && count > MAX_FEEDBACK_BUFFERS as usize {
                return Err(Error::OutOfRange {
                    what: "separate feedback varyings",
                    value: count as u64,
                });
            }
            FeedbackCommand::Varyings {
                program,
                separate,
                names,
            }
        }
        _ => {
            return Err(Error::BadEnum {
                what: "operation",
                value: op,
            });
        }
    })
}

/// The longest list of [`encode_varying_names`].
const MAX_VARYING_LIST: usize = 4 + MAX_FEEDBACK_VARYINGS as usize * (4 + MAX_FEEDBACK_NAME);

/// The bytes of a list of names for [`FeedbackCommand::Varyings`].
pub fn encode_varying_names(names: &[&str]) -> Vec<u8> {
    let mut w = Writer::default();
    w.u32(names.len() as u32);
    for name in names {
        w.str(name);
    }
    w.bytes
}

/// Reads a list of names with checks: the count, each name's length, and
/// that a name is a GLSL identifier (ASCII letters, digits and `_`), so
/// that the driver gets no array element, member or special name
/// (`gl_NextBuffer`, `gl_SkipComponents1` of desktop OpenGL change where
/// the values go).
pub fn decode_varying_names(bytes: &[u8]) -> Result<Vec<&str>, Error> {
    let mut r = Reader::new(bytes);
    let count = r.u32_max("feedback varying count", MAX_FEEDBACK_VARYINGS)?;
    let mut names = Vec::new();
    for _ in 0..count {
        let name = r.str("feedback varying name", MAX_FEEDBACK_NAME)?;
        let identifier = !name.is_empty()
            && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
            && !name.as_bytes()[0].is_ascii_digit();
        let special = name.starts_with("gl_") && !matches!(name, "gl_Position" | "gl_PointSize");
        if !identifier || special || names.contains(&name) {
            return Err(Error::BadText("feedback varying name"));
        }
        names.push(name);
    }
    r.finish()?;
    Ok(names)
}

#[cfg(test)]
mod tests {
    use super::{FeedbackCommand, decode_varying_names, encode_varying_names};
    use crate::command::{Command, Decoder, Encoder, ExtCommand, IdKind, Ids};
    use crate::enums::FeedbackMode;

    /// The buffer 3, the program 5 and the transform feedback object 7.
    struct Some357;

    impl Ids for Some357 {
        fn contains(&self, kind: IdKind, id: u32) -> bool {
            matches!(
                (kind, id),
                (IdKind::Buffer, 3) | (IdKind::Program, 5) | (IdKind::TransformFeedback, 7)
            )
        }
    }

    fn round_trip(command: FeedbackCommand<'_>) -> Result<(), crate::Error> {
        let command = Command::Ext(ExtCommand::Feedback(command));
        let mut encoder = Encoder::new(4096);
        encoder.push(&command)?;
        let mut decoder = Decoder::new(encoder.bytes(), 64);
        let decoded = decoder.next(&Some357).expect("one record")?;
        assert_eq!(decoded, command);
        assert!(decoder.next(&Some357).is_none());
        Ok(())
    }

    #[test]
    fn the_records_round_trip_and_are_checked() {
        let names = encode_varying_names(&["a", "gl_Position"]);
        let five = encode_varying_names(&["a", "b", "c", "d", "e"]);
        let none = encode_varying_names(&[]);
        let member = encode_varying_names(&["a.b"]);
        let bind = |index, buffer, range| FeedbackCommand::BindBuffer {
            index,
            buffer,
            range,
        };
        let varyings = |program, separate, names| FeedbackCommand::Varyings {
            program,
            separate,
            names,
        };
        for command in [
            FeedbackCommand::Create { feedback: 8 },
            FeedbackCommand::Delete { feedback: 7 },
            FeedbackCommand::Bind { feedback: Some(7) },
            FeedbackCommand::Bind { feedback: None },
            bind(3, Some(3), None),
            bind(0, None, None),
            bind(1, Some(3), Some([8, 16])),
            bind(1, Some(3), Some([0, 1 << 53])),
            FeedbackCommand::Begin {
                mode: FeedbackMode::Triangles,
            },
            FeedbackCommand::End,
            FeedbackCommand::Pause,
            FeedbackCommand::Resume,
            varyings(5, true, &names),
            varyings(5, false, &five),
            varyings(5, false, &none),
        ] {
            round_trip(command).expect("a valid record");
        }
        for command in [
            FeedbackCommand::Create { feedback: 7 },
            FeedbackCommand::Create { feedback: 0 },
            FeedbackCommand::Delete { feedback: 8 },
            FeedbackCommand::Bind { feedback: Some(8) },
            bind(4, Some(3), None),
            bind(0, Some(4), None),
            bind(0, Some(3), Some([2, 16])),
            bind(0, Some(3), Some([0, 6])),
            bind(0, Some(3), Some([0, 0])),
            bind(0, Some(3), Some([0, (1 << 53) + 4])),
            varyings(6, false, &names),
            varyings(5, true, &five),
            varyings(5, false, &member),
            varyings(5, false, &[1, 2, 3]),
        ] {
            assert!(round_trip(command).is_err(), "{command:?}");
        }
    }

    #[test]
    fn a_draw_captures_whole_primitives() {
        assert_eq!(FeedbackMode::Points.captured(5, 1), 5);
        assert_eq!(FeedbackMode::Lines.captured(5, 1), 4);
        assert_eq!(FeedbackMode::Triangles.captured(7, 2), 12);
        assert_eq!(FeedbackMode::Triangles.captured(2, 9), 0);
        assert_eq!(FeedbackMode::Points.captured(9, 0), 0);
        assert_eq!(
            FeedbackMode::Points.captured(u32::MAX, u32::MAX),
            u64::from(u32::MAX) * u64::from(u32::MAX)
        );
    }

    #[test]
    fn varying_names_are_identifiers() {
        let list = encode_varying_names(&["swb_v", "gl_Position", "a1"]);
        assert_eq!(
            decode_varying_names(&list).expect("names"),
            ["swb_v", "gl_Position", "a1"]
        );
        for bad in [
            &["a[0]"][..],
            &["s.a"],
            &[""],
            &["1a"],
            &["gl_NextBuffer"],
            &["gl_SkipComponents1"],
            &["gl_FragCoord"],
            &["a", "a"],
            &["caf\u{e9}"],
            &["a b"],
        ] {
            let list = encode_varying_names(bad);
            assert!(decode_varying_names(&list).is_err(), "{bad:?}");
        }
        let long = "a".repeat(257);
        assert!(decode_varying_names(&encode_varying_names(&[&long])).is_err());
        let many: Vec<String> = (0..65).map(|i| format!("v{i}")).collect();
        let many: Vec<&str> = many.iter().map(String::as_str).collect();
        assert!(decode_varying_names(&encode_varying_names(&many)).is_err());
        assert!(decode_varying_names(&encode_varying_names(&many[..64])).is_ok());
    }
}
