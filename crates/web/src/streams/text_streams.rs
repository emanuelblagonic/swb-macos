//! `TextDecoderStream` and `TextEncoderStream` (Encoding Standard §7.5 and
//! §7.6, <https://encoding.spec.whatwg.org/#interface-textdecoderstream>):
//! transform streams that decode bytes to strings and encode strings to
//! UTF-8, over the decoder of `TextDecoder` (`text_codec.rs`).
//!
//! Each object owns a `TransformStream` that "set up" made with the object
//! as its transformer ([`super::transform_stream::Transformer::Text`]). A
//! UTF-8 sequence that two chunks split is carried in the decoder; a BOM is
//! removed once at the start unless `ignoreBOM`; with `fatal` a bad
//! sequence errors both sides with a `TypeError`. A surrogate pair that two
//! chunks split is joined; a lone surrogate becomes U+FFFD.

use swb_js::{Gc, GenericData, Object, Runtime, Tracer, Value, VmError, VmResult};

use super::transform_stream as ts;
use super::{data_mut, realm_of};
use crate::bindings::{self as b, Cx, Exception, Platform};
use crate::generated as g;
use crate::generated::types::TextDecoderOptions;
use crate::state::WebState;
use crate::text_codec::{self, DecoderData, MAX_DECODE_BYTES};

/// Chromium's messages of a chunk that is not a buffer source, and of bad
/// input with `fatal`.
const NOT_A_BUFFER: &str = "The provided value is not of type '(ArrayBuffer or ArrayBufferView)'.";
const NOT_VALID: &str = "The encoded data was not valid.";

/// The data of a `TextDecoderStream`.
struct DecoderStreamData {
    /// The transform (set right after the object is made).
    transform: Option<Gc<Object>>,
    decoder: DecoderData,
}

impl GenericData for DecoderStreamData {
    fn trace(&self, tracer: &mut Tracer<'_>) {
        if let Some(transform) = self.transform {
            tracer.object(transform);
        }
    }

    fn heap_size(&self) -> usize {
        64
    }
}

/// The data of a `TextEncoderStream`.
struct EncoderStreamData {
    /// The transform (set right after the object is made).
    transform: Option<Gc<Object>>,
    /// The leading surrogate of the last chunk, if it ended with one.
    leading_surrogate: Option<u16>,
}

impl GenericData for EncoderStreamData {
    fn trace(&self, tracer: &mut Tracer<'_>) {
        if let Some(transform) = self.transform {
            tracer.object(transform);
        }
    }

    fn heap_size(&self) -> usize {
        16
    }
}

/// The transform of a text stream.
fn transform_of(rt: &mut Runtime, owner: Gc<Object>) -> VmResult<Gc<Object>> {
    let transform = if rt.implements(owner.into(), g::TEXT_DECODER_STREAM) {
        data_mut::<DecoderStreamData>(rt, owner)?.transform
    } else {
        data_mut::<EncoderStreamData>(rt, owner)?.transform
    };
    transform.ok_or(VmError::invariant("a text stream without its transform"))
}

/// Enqueues `chunk` in the transform of `owner` ("enqueue" of Streams
/// §9.3.1): a promise resolved with `undefined`, or rejected with the
/// exception of the enqueue.
fn enqueue(rt: &mut Runtime, owner: Gc<Object>, chunk: Option<Value>) -> VmResult<Gc<Object>> {
    let realm = realm_of(rt, owner);
    if let Some(chunk) = chunk {
        let transform = transform_of(rt, owner)?;
        if let Err(exception) = ts::enqueue_into(rt, transform, chunk) {
            let value = super::default_controller::exception_value(rt, exception)?;
            return super::rejected(rt, realm, value);
        }
    }
    super::resolved_undefined(rt, realm)
}

/// A promise of the realm of `owner` rejected with a new `TypeError`.
fn rejected_type_error(rt: &mut Runtime, owner: Gc<Object>, message: &str) -> VmResult<Gc<Object>> {
    let realm = realm_of(rt, owner);
    let error = super::type_error(rt, message)?;
    super::rejected(rt, realm, error)
}

/// The transform algorithm of a text stream: "decode and enqueue a chunk"
/// or "encode and enqueue a chunk". A promise.
pub(crate) fn transform(rt: &mut Runtime, owner: Gc<Object>, chunk: Value) -> VmResult<Gc<Object>> {
    if rt.implements(owner.into(), g::TEXT_DECODER_STREAM) {
        decode_and_enqueue(rt, owner, chunk)
    } else {
        encode_and_enqueue(rt, owner, chunk)
    }
}

/// The flush algorithm of a text stream: "flush and enqueue" or "encode and
/// flush". A promise.
pub(crate) fn flush(rt: &mut Runtime, owner: Gc<Object>) -> VmResult<Gc<Object>> {
    if rt.implements(owner.into(), g::TEXT_DECODER_STREAM) {
        let data = data_mut::<DecoderStreamData>(rt, owner)?;
        let output = text_codec::decode_bytes(&mut data.decoder, &[], true);
        data.decoder.reset();
        let Some(output) = output else {
            return rejected_type_error(rt, owner, NOT_VALID);
        };
        let chunk = string_chunk(rt, &output)?;
        return enqueue(rt, owner, chunk);
    }
    let data = data_mut::<EncoderStreamData>(rt, owner)?;
    let chunk = match data.leading_surrogate.take() {
        // U+FFFD in UTF-8.
        Some(_) => Some(bytes_chunk(rt, owner, vec![0xEF, 0xBF, 0xBD])?),
        None => None,
    };
    enqueue(rt, owner, chunk)
}

/// The output of the decoder as a chunk: `None` for the empty string.
fn string_chunk(rt: &mut Runtime, output: &str) -> VmResult<Option<Value>> {
    if output.is_empty() {
        return Ok(None);
    }
    Ok(Some(rt.string_value(output)?))
}

/// "Decode and enqueue a chunk".
fn decode_and_enqueue(rt: &mut Runtime, owner: Gc<Object>, chunk: Value) -> VmResult<Gc<Object>> {
    let range = match chunk {
        Value::Object(object) => match rt.slots_of(object)? {
            swb_js::Slots::ArrayBuffer { .. } | swb_js::Slots::View { .. } => {
                Some(text_codec::byte_range(rt, object).map_err(Exception::into_vm_error)?)
            }
            _ => None,
        },
        _ => None,
    };
    let Some((buffer, offset, length)) = range else {
        return rejected_type_error(rt, owner, NOT_A_BUFFER);
    };
    if length > MAX_DECODE_BYTES {
        let realm = realm_of(rt, owner);
        let message = format!(
            "The buffer of {length} bytes is too large to decode (the limit is {MAX_DECODE_BYTES})."
        );
        let error = rt.new_error(swb_js::ThrowKind::RangeError, &message)?;
        return super::rejected(rt, realm, error.into());
    }
    // "Push a copy of bufferSource to decoder's I/O queue".
    let bytes = rt.buffer_range(buffer, offset, length)?;
    let data = data_mut::<DecoderStreamData>(rt, owner)?;
    let output = text_codec::decode_bytes(&mut data.decoder, &bytes, false);
    let Some(output) = output else {
        data.decoder.reset();
        return rejected_type_error(rt, owner, NOT_VALID);
    };
    let chunk = string_chunk(rt, &output)?;
    enqueue(rt, owner, chunk)
}

/// "Encode and enqueue a chunk": the code units of the chunk as a
/// `DOMString`, with the leading surrogate that the last chunk left.
fn encode_and_enqueue(rt: &mut Runtime, owner: Gc<Object>, chunk: Value) -> VmResult<Gc<Object>> {
    let mut units = match rt.to_string_units(chunk) {
        Ok(units) => units,
        Err(VmError::Throw(value)) => {
            let realm = realm_of(rt, owner);
            return super::rejected(rt, realm, value);
        }
        Err(VmError::Raise { kind, message }) => {
            let realm = realm_of(rt, owner);
            let error = rt.new_error(kind, &message)?;
            return super::rejected(rt, realm, error.into());
        }
        Err(other) => return Err(other),
    };
    let data = data_mut::<EncoderStreamData>(rt, owner)?;
    let text = encode_units(&mut data.leading_surrogate, &mut units);
    let chunk = if text.is_empty() {
        None
    } else {
        Some(bytes_chunk(rt, owner, text.into_bytes())?)
    };
    enqueue(rt, owner, chunk)
}

/// "Convert code unit to scalar value" over `units` with the leading
/// surrogate that the last chunk left (Encoding §7.6): the text to encode;
/// a leading surrogate at the end waits for the next chunk, and an
/// unpaired surrogate becomes U+FFFD.
fn encode_units(leading: &mut Option<u16>, units: &mut Vec<u16>) -> String {
    if let Some(lead) = leading.take() {
        units.insert(0, lead);
    }
    if let Some(&last) = units.last()
        && (0xD800..=0xDBFF).contains(&last)
    {
        *leading = Some(last);
        units.pop();
    }
    char::decode_utf16(units.iter().copied())
        .map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER))
        .collect()
}

/// A `Uint8Array` of the realm of `owner` with `bytes`.
fn bytes_chunk(rt: &mut Runtime, owner: Gc<Object>, bytes: Vec<u8>) -> VmResult<Value> {
    let realm = realm_of(rt, owner);
    let length = bytes.len();
    let buffer = rt.create_array_buffer(realm, bytes, None)?;
    Ok(rt
        .create_view(realm, Some("Uint8"), buffer, 0, Some(length))?
        .into())
}

/// The decoder of `this`.
fn decoder(rt: &mut Runtime, this: Platform) -> b::Result<&mut DecoderData> {
    Ok(&mut b::glue::generic_data_mut::<DecoderStreamData>(rt, this)?.decoder)
}

/// The transform of `this`, a text stream.
fn transform_of_this(rt: &mut Runtime, this: Platform) -> b::Result<Gc<Object>> {
    Ok(transform_of(rt, this.object)?)
}

impl g::text_decoder_stream::TextDecoderStreamImpl for WebState {
    fn constructor(
        cx: &mut Cx<'_>,
        label: String,
        options: TextDecoderOptions,
    ) -> b::Result<Gc<Object>> {
        let encoding = text_codec::encoding_for_label(&label)?;
        let data = cx.rt.alloc_host_data(DecoderStreamData {
            transform: None,
            decoder: DecoderData::new(encoding, options.fatal, options.ignore_bom),
        })?;
        let object = cx.new_instance::<WebState>(data)?;
        let realm = cx.realm();
        let transform = ts::set_up_text(cx.rt, realm, object)?;
        data_mut::<DecoderStreamData>(cx.rt, object)?.transform = Some(transform);
        Ok(object)
    }

    fn encoding(cx: &mut Cx<'_>, this: Platform) -> b::Result<String> {
        Ok(decoder(cx.rt, this)?.encoding.name().to_ascii_lowercase())
    }

    fn fatal(cx: &mut Cx<'_>, this: Platform) -> b::Result<bool> {
        Ok(decoder(cx.rt, this)?.fatal)
    }

    fn ignore_bom(cx: &mut Cx<'_>, this: Platform) -> b::Result<bool> {
        Ok(decoder(cx.rt, this)?.ignore_bom)
    }

    fn readable(cx: &mut Cx<'_>, this: Platform) -> b::Result<Gc<Object>> {
        let transform = transform_of_this(cx.rt, this)?;
        Ok(ts::readable_of(cx.rt, transform)?)
    }

    fn writable(cx: &mut Cx<'_>, this: Platform) -> b::Result<Gc<Object>> {
        let transform = transform_of_this(cx.rt, this)?;
        Ok(ts::writable_of(cx.rt, transform)?)
    }
}

impl g::text_encoder_stream::TextEncoderStreamImpl for WebState {
    fn constructor(cx: &mut Cx<'_>) -> b::Result<Gc<Object>> {
        let data = cx.rt.alloc_host_data(EncoderStreamData {
            transform: None,
            leading_surrogate: None,
        })?;
        let object = cx.new_instance::<WebState>(data)?;
        let realm = cx.realm();
        let transform = ts::set_up_text(cx.rt, realm, object)?;
        data_mut::<EncoderStreamData>(cx.rt, object)?.transform = Some(transform);
        Ok(object)
    }

    fn encoding(_cx: &mut Cx<'_>, _this: Platform) -> b::Result<String> {
        Ok("utf-8".to_owned())
    }

    fn readable(cx: &mut Cx<'_>, this: Platform) -> b::Result<Gc<Object>> {
        let transform = transform_of_this(cx.rt, this)?;
        Ok(ts::readable_of(cx.rt, transform)?)
    }

    fn writable(cx: &mut Cx<'_>, this: Platform) -> b::Result<Gc<Object>> {
        let transform = transform_of_this(cx.rt, this)?;
        Ok(ts::writable_of(cx.rt, transform)?)
    }
}

#[cfg(test)]
mod tests {
    use super::encode_units;

    /// The texts of the chunks `chunks` (code units) in order, and the
    /// leading surrogate that waits at the end.
    fn encode(chunks: &[&[u16]]) -> (Vec<String>, Option<u16>) {
        let mut leading = None;
        let texts = chunks
            .iter()
            .map(|chunk| encode_units(&mut leading, &mut chunk.to_vec()))
            .collect();
        (texts, leading)
    }

    #[test]
    fn a_split_surrogate_pair_joins() {
        let (texts, leading) = encode(&[&[0x61, 0xD83D], &[0xDE00, 0x62]]);
        assert_eq!(texts, ["a", "\u{1F600}b"]);
        assert_eq!(leading, None);
    }

    #[test]
    fn unpaired_surrogates_become_replacement_characters() {
        let (texts, leading) = encode(&[&[0xDE00], &[0xD83D], &[0x63], &[0xD800]]);
        assert_eq!(texts, ["\u{FFFD}", "", "\u{FFFD}c", ""]);
        // The flush turns the last one into U+FFFD.
        assert_eq!(leading, Some(0xD800));
    }

    #[test]
    fn a_lone_leading_surrogate_waits_across_empty_chunks() {
        let (texts, leading) = encode(&[&[0xD83D], &[], &[0xDE00]]);
        assert_eq!(texts, ["", "", "\u{1F600}"]);
        assert_eq!(leading, None);
    }
}
