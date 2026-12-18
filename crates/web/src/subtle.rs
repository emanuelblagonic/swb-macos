//! `crypto.subtle` (Web Cryptography §14 and §18 to §27,
//! <https://w3c.github.io/webcrypto/#subtlecrypto-interface>; ADR 0059): `SubtleCrypto` and
//! `CryptoKey`, in secure contexts only.
//!
//! Working: `digest` (SHA-1, SHA-256, SHA-384, SHA-512); `importKey` with the format `raw`
//! (also `raw-secret`) for HMAC, AES-CTR, AES-CBC and AES-GCM; HMAC `sign` and `verify`;
//! AES-CTR, AES-CBC and AES-GCM `encrypt` and `decrypt`. `generateKey`, `exportKey`,
//! `deriveKey`, `deriveBits`, `wrapKey`, `unwrapKey`, the other import formats and the other
//! algorithms reject with `NotSupportedError` (departures; ADR 0059).
//!
//! What Chromium 148 does, measured (`tools/probes/web-crypto-subtle.json`), and swb follows:
//!
//! - **The promise is settled when the call returns.** The work runs at the call, and the
//!   reactions of the promise are queued then (microtasks), also for a 256 MiB buffer. The
//!   specification queues a task for the result (and the plan of M22 step 4 followed it);
//!   Chromium does not (ADR 0059, section 3).
//! - The buffers are copied at the call, so a later change does not reach the result, and a
//!   detached buffer is empty. The input is the only large copy; the output is made in place.
//! - Errors in two forms: `TypeError` and `NotSupportedError` of the algorithm
//!   normalization have Chromium's text `Failed to execute 'digest' on 'SubtleCrypto': ...`
//!   (the glue adds it); `DataError`, `OperationError`, `InvalidAccessError`, `SyntaxError`
//!   and `NotSupportedError` of the key formats come from the operation and have no prefix
//!   (`Fail::Reject`).
//! - The order of the checks: the arguments are converted (a `CryptoKey` by the glue, the
//!   buffers, for `importKey` the format, the key data and the usages), then the algorithm
//!   is normalized (name, then the members in the order of the dictionary), then the
//!   algorithm of the key is compared (`InvalidAccessError`), then the usages, then the
//!   values (lengths of IV, counter and tag).
//! - A dictionary member counts as present when `HasProperty` says so, also with the value
//!   `undefined`, which then fails the conversion (`additionalData: undefined` is "Not a
//!   `BufferSource`").
//! - `CryptoKey.algorithm` and `usages` give a new object at each read.
//! - A key of 192 bits is an `OperationError`. The usages of a key have the order of the
//!   standard (`encrypt`, `decrypt`, `sign`, `verify`, `deriveKey`, `deriveBits`,
//!   `wrapKey`, `unwrapKey`) without duplicates.
//!
//! Limits: the time of one call is the time of the algorithm over the input, with a check of
//! the time limit and of `terminate()` after each 4 MiB; the memory is the copy of the input
//! (`digest`, HMAC) or the input and the output (`encrypt`, `decrypt`; the output is made in
//! place and the buffer moves into the `ArrayBuffer`).

mod primitives;
#[cfg(test)]
mod vectors;

use std::borrow::Cow;

use swb_js::{Gc, GenericData, Object, Runtime, Slots, Tracer, Value, VmError, VmResult};

use crate::bindings::{self as b, Cx, Exception, Platform};
use crate::generated as g;
use crate::state::{WebState, no_data, window_object};
use primitives::{AesKey, Hash};

/// Why a call does not give a value.
enum Fail {
    /// The call throws (the glue turns it into a rejected promise and adds `Failed to execute
    /// 'digest' on 'SubtleCrypto': ` to the message of a `TypeError` or a `DOMException`).
    Throw(Exception),
    /// The promise is rejected with a `DOMException` that has this name and message as they
    /// are.
    Reject(&'static str, String),
}

impl From<Exception> for Fail {
    fn from(e: Exception) -> Fail {
        Fail::Throw(e)
    }
}

impl From<VmError> for Fail {
    fn from(e: VmError) -> Fail {
        Fail::Throw(Exception::Js(e))
    }
}

type Outcome<T> = Result<T, Fail>;

fn type_error<T>(message: impl Into<Cow<'static, str>>) -> Outcome<T> {
    Err(Fail::Throw(Exception::type_error(message)))
}

fn not_supported<T>(message: impl Into<Cow<'static, str>>) -> Outcome<T> {
    Err(Fail::Throw(Exception::dom("NotSupportedError", message)))
}

fn reject<T>(name: &'static str, message: impl Into<String>) -> Outcome<T> {
    Err(Fail::Reject(name, message.into()))
}

fn operation_error<T>(message: impl Into<String>) -> Outcome<T> {
    reject("OperationError", message)
}

/// Gives the promise of a call: resolved with the value, or rejected.
fn finish(cx: &mut Cx<'_>, outcome: Outcome<Value>) -> b::Result<Gc<Object>> {
    let realm = cx.realm();
    match outcome {
        Ok(value) => b::convert::promise(cx.rt, realm, value),
        Err(Fail::Throw(exception)) => Err(exception),
        Err(Fail::Reject(name, message)) => {
            let error = b::dom_exception::create(cx.rt, realm, g::DOM_EXCEPTION, name, &message)?;
            b::convert::rejected_promise(cx.rt, realm, error.into())
        }
    }
}

// ----- The keys -----

/// What a key is for (Web Crypto `KeyUsage`), in the order that `CryptoKey.usages` has.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Usage {
    Encrypt,
    Decrypt,
    Sign,
    Verify,
    DeriveKey,
    DeriveBits,
    WrapKey,
    UnwrapKey,
}

const USAGES: [(Usage, &str); 8] = [
    (Usage::Encrypt, "encrypt"),
    (Usage::Decrypt, "decrypt"),
    (Usage::Sign, "sign"),
    (Usage::Verify, "verify"),
    (Usage::DeriveKey, "deriveKey"),
    (Usage::DeriveBits, "deriveBits"),
    (Usage::WrapKey, "wrapKey"),
    (Usage::UnwrapKey, "unwrapKey"),
];

impl Usage {
    fn name(self) -> &'static str {
        USAGES
            .iter()
            .find(|(u, _)| *u == self)
            .map_or("", |(_, n)| n)
    }
}

/// The mode of an AES key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum AesMode {
    Ctr,
    Cbc,
    Gcm,
}

impl AesMode {
    fn name(self) -> &'static str {
        match self {
            AesMode::Ctr => "AES-CTR",
            AesMode::Cbc => "AES-CBC",
            AesMode::Gcm => "AES-GCM",
        }
    }
}

/// The algorithm of a key, with what `CryptoKey.algorithm` shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum KeyAlgorithm {
    /// An AES key of `bits` bits.
    Aes { mode: AesMode, bits: u32 },
    /// An HMAC key of `bits` bits (the key bytes are cut to them).
    Hmac { hash: Hash, bits: u32 },
}

/// The host data of a `CryptoKey`: the key is always a secret key.
struct KeyData {
    algorithm: KeyAlgorithm,
    bytes: Vec<u8>,
    extractable: bool,
    usages: Vec<Usage>,
}

impl GenericData for KeyData {
    fn trace(&self, _tracer: &mut Tracer<'_>) {}

    fn heap_size(&self) -> usize {
        self.bytes.len()
    }
}

/// What an operation needs of a key, copied out of the heap.
struct KeyCopy {
    algorithm: KeyAlgorithm,
    bytes: Vec<u8>,
    usages: Vec<Usage>,
}

fn key_copy(rt: &Runtime, key: Platform) -> b::Result<KeyCopy> {
    let data = b::glue::generic_data::<KeyData>(rt, key)?;
    Ok(KeyCopy {
        algorithm: data.algorithm,
        bytes: data.bytes.clone(),
        usages: data.usages.clone(),
    })
}

fn key_data(rt: &Runtime, this: Platform) -> b::Result<&KeyData> {
    b::glue::generic_data::<KeyData>(rt, this)
}

/// A new `CryptoKey` object.
fn new_key(cx: &mut Cx<'_>, data: KeyData) -> VmResult<Value> {
    let realm = cx.realm();
    let data = cx.rt.alloc_host_data(data)?;
    Ok(cx.rt.new_host_object(realm, g::CRYPTO_KEY, data)?.into())
}

impl g::crypto_key::CryptoKeyImpl for WebState {
    fn type_(_cx: &mut Cx<'_>, _this: Platform) -> b::Result<String> {
        Ok("secret".to_owned())
    }

    fn extractable(cx: &mut Cx<'_>, this: Platform) -> b::Result<bool> {
        Ok(key_data(cx.rt, this)?.extractable)
    }

    /// A new object at each read, as Chromium (measured).
    fn algorithm(cx: &mut Cx<'_>, this: Platform) -> b::Result<Gc<Object>> {
        let algorithm = key_data(cx.rt, this)?.algorithm;
        let realm = cx.realm();
        let object = cx.rt.new_plain_object(realm)?;
        let (name, hash, bits) = match algorithm {
            KeyAlgorithm::Aes { mode, bits } => (mode.name(), None, bits),
            KeyAlgorithm::Hmac { hash, bits } => ("HMAC", Some(hash), bits),
        };
        set(cx.rt, object, "name", Value::Undefined, Some(name))?;
        if let Some(hash) = hash {
            let inner = cx.rt.new_plain_object(realm)?;
            set(cx.rt, inner, "name", Value::Undefined, Some(hash.name()))?;
            set(cx.rt, object, "hash", inner.into(), None)?;
        }
        set(
            cx.rt,
            object,
            "length",
            Value::number(f64::from(bits)),
            None,
        )?;
        Ok(object)
    }

    /// A new array at each read.
    fn usages(cx: &mut Cx<'_>, this: Platform) -> b::Result<Gc<Object>> {
        let usages = key_data(cx.rt, this)?.usages.clone();
        let realm = cx.realm();
        let mut values = Vec::with_capacity(usages.len());
        for usage in usages {
            values.push(cx.rt.string_value(usage.name())?);
        }
        Ok(cx.rt.new_array_of(realm, &values)?)
    }
}

/// Sets the data property `name` of `object` to `text` if given, else to `value`.
fn set(
    rt: &mut Runtime,
    object: Gc<Object>,
    name: &str,
    value: Value,
    text: Option<&str>,
) -> VmResult<()> {
    let value = match text {
        Some(text) => rt.string_value(text)?,
        None => value,
    };
    let key = rt.key_from_str(name)?;
    rt.create_data_property(object, key, value)
}

// ----- The operations and the algorithms -----

/// An operation that takes an algorithm identifier.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Op {
    Encrypt,
    Decrypt,
    Sign,
    Verify,
    Digest,
    ImportKey,
}

impl Op {
    /// The name in "Unsupported operation: digest".
    fn name(self) -> &'static str {
        match self {
            Op::Encrypt => "encrypt",
            Op::Decrypt => "decrypt",
            Op::Sign => "sign",
            Op::Verify => "verify",
            Op::Digest => "digest",
            Op::ImportKey => "importKey",
        }
    }
}

/// The algorithm names that Chromium 148 knows, and which of the operations here it has for
/// each (measured: the other names are "Unrecognized name").
const REGISTERED: &[(&str, &[Op])] = &[
    ("AES-CBC", &[Op::Encrypt, Op::Decrypt, Op::ImportKey]),
    ("AES-CTR", &[Op::Encrypt, Op::Decrypt, Op::ImportKey]),
    ("AES-GCM", &[Op::Encrypt, Op::Decrypt, Op::ImportKey]),
    ("AES-KW", &[Op::ImportKey]),
    ("HMAC", &[Op::Sign, Op::Verify, Op::ImportKey]),
    ("RSASSA-PKCS1-v1_5", &[Op::Sign, Op::Verify, Op::ImportKey]),
    ("RSA-PSS", &[Op::Sign, Op::Verify, Op::ImportKey]),
    ("RSA-OAEP", &[Op::Encrypt, Op::Decrypt, Op::ImportKey]),
    ("ECDSA", &[Op::Sign, Op::Verify, Op::ImportKey]),
    ("ECDH", &[Op::ImportKey]),
    ("HKDF", &[Op::ImportKey]),
    ("PBKDF2", &[Op::ImportKey]),
    ("Ed25519", &[Op::Sign, Op::Verify, Op::ImportKey]),
    ("X25519", &[Op::ImportKey]),
    ("SHA-1", &[Op::Digest]),
    ("SHA-256", &[Op::Digest]),
    ("SHA-384", &[Op::Digest]),
    ("SHA-512", &[Op::Digest]),
];

/// A normalized algorithm identifier (Web Crypto "normalize an algorithm"): the registered
/// name and the dictionary that the script gave, if it gave an object.
struct Normalized {
    name: &'static str,
    dict: Option<Gc<Object>>,
}

/// Web Crypto §18.4.4 "normalize an algorithm", as far as the name goes: an object has a
/// string `name`, anything else is converted to a string. `context` starts the message of an
/// error inside a dictionary (`HmacImportParams: hash: `).
fn normalize(rt: &mut Runtime, value: Value, op: Op, context: &str) -> Outcome<Normalized> {
    let (name, dict) = match value {
        Value::Object(object) => {
            let name = b::convert::member(rt, Some(object), "name")?;
            // Measured: `{name: 5}` is the name "5"; only an absent name is an error.
            if matches!(name, Value::Undefined) {
                return type_error(format!("{context}Algorithm: name: Missing or not a string"));
            }
            (b::convert::dom_string(rt, name)?, Some(object))
        }
        other => (b::convert::dom_string(rt, other)?, None),
    };
    let Some((registered, ops)) = REGISTERED
        .iter()
        .find(|(known, _)| known.eq_ignore_ascii_case(&name))
    else {
        return not_supported(format!("{context}Algorithm: Unrecognized name"));
    };
    if !ops.contains(&op) {
        return not_supported(format!(
            "{context}{registered}: Unsupported operation: {}",
            op.name()
        ));
    }
    Ok(Normalized {
        name: registered,
        dict,
    })
}

/// `HasProperty(dict, name)`: the prototypes count.
fn has_member(rt: &mut Runtime, dict: Gc<Object>, name: &str) -> VmResult<bool> {
    let key = rt.key_from_str(name)?;
    let mut current = Some(dict);
    // A chain of prototypes that long is a loop that a proxy makes.
    for _ in 0..10_000 {
        let Some(object) = current else {
            return Ok(false);
        };
        if rt.own_property_of(object, key)?.is_some() {
            return Ok(true);
        }
        current = rt.prototype_of(object)?;
    }
    Ok(false)
}

/// The value of a dictionary member that is present (`HasProperty`), else `None`.
fn member(rt: &mut Runtime, dict: Option<Gc<Object>>, name: &str) -> Outcome<Option<Value>> {
    let Some(dict) = dict else {
        return Ok(None);
    };
    if !has_member(rt, dict, name)? {
        return Ok(None);
    }
    Ok(Some(b::convert::member(rt, Some(dict), name)?))
}

/// The bytes of a `BufferSource` (a copy; a detached buffer is empty), or `None` for another
/// value.
fn buffer_bytes(rt: &mut Runtime, value: Value) -> VmResult<Option<Vec<u8>>> {
    buffer_bytes_with_spare(rt, value, 0)
}

/// [`buffer_bytes`] with room for `spare` more bytes in the copy.
fn buffer_bytes_with_spare(
    rt: &mut Runtime,
    value: Value,
    spare: usize,
) -> VmResult<Option<Vec<u8>>> {
    let Value::Object(object) = value else {
        return Ok(None);
    };
    if !matches!(
        rt.slots_of(object)?,
        Slots::ArrayBuffer { .. } | Slots::View { .. }
    ) {
        return Ok(None);
    }
    let (buffer, offset, length) = crate::text_codec::byte_range(rt, object)
        .map_err(|_| VmError::type_error("a buffer without a range"))?;
    Ok(Some(
        rt.buffer_range_with_spare(buffer, offset, length, spare)?,
    ))
}

/// An argument of type `BufferSource`.
fn buffer_source(rt: &mut Runtime, value: Value) -> Outcome<Vec<u8>> {
    buffer_source_with_spare(rt, value, 0)
}

/// An argument of type `BufferSource`, copied with room for `spare` more bytes: the result of
/// an encryption is a block or a tag longer, and the copy becomes the result.
fn buffer_source_with_spare(rt: &mut Runtime, value: Value, spare: usize) -> Outcome<Vec<u8>> {
    match buffer_bytes_with_spare(rt, value, spare)? {
        Some(bytes) => Ok(bytes),
        None => type_error("The provided value is not of type '(ArrayBuffer or ArrayBufferView)'."),
    }
}

/// The length of a `BufferSource` in bytes, without a copy; `None` for another value.
fn buffer_length(rt: &mut Runtime, value: Value) -> VmResult<Option<usize>> {
    let Value::Object(object) = value else {
        return Ok(None);
    };
    if !matches!(
        rt.slots_of(object)?,
        Slots::ArrayBuffer { .. } | Slots::View { .. }
    ) {
        return Ok(None);
    }
    let (_, _, length) = crate::text_codec::byte_range(rt, object)
        .map_err(|_| VmError::type_error("a buffer without a range"))?;
    Ok(Some(length))
}

/// A required member of type `BufferSource` of the dictionary `dictionary`.
fn required_buffer(
    rt: &mut Runtime,
    dict: Option<Gc<Object>>,
    dictionary: &str,
    name: &str,
) -> Outcome<Vec<u8>> {
    let Some(value) = member(rt, dict, name)? else {
        return type_error(format!("{dictionary}: {name}: Missing required property"));
    };
    match buffer_bytes(rt, value)? {
        Some(bytes) => Ok(bytes),
        None => type_error(format!("{dictionary}: {name}: Not a BufferSource")),
    }
}

/// An optional member of type `BufferSource`.
fn optional_buffer(
    rt: &mut Runtime,
    dict: Option<Gc<Object>>,
    dictionary: &str,
    name: &str,
) -> Outcome<Option<Vec<u8>>> {
    let Some(value) = member(rt, dict, name)? else {
        return Ok(None);
    };
    match buffer_bytes(rt, value)? {
        Some(bytes) => Ok(Some(bytes)),
        None => type_error(format!("{dictionary}: {name}: Not a BufferSource")),
    }
}

/// A member of an integer type with `[EnforceRange]` (`max` is the largest value) that is
/// present, else `None`: `ToNumber`, then Chromium's messages.
fn enforced_integer(
    rt: &mut Runtime,
    dict: Option<Gc<Object>>,
    (dictionary, name): (&str, &str),
    max: f64,
) -> Outcome<Option<u32>> {
    let Some(value) = member(rt, dict, name)? else {
        return Ok(None);
    };
    let number = b::convert::number(rt, value)?;
    if number.is_nan() {
        return type_error(format!("{dictionary}: {name}: Is not a number"));
    }
    let integer = number.trunc();
    if !integer.is_finite() || integer < 0.0 || integer > max {
        return type_error(format!("{dictionary}: {name}: Outside of numeric range"));
    }
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "the value is an integer in 0..=max, and max fits a u32"
    )]
    Ok(Some(integer as u32))
}

/// The value of a result that is an `ArrayBuffer` of `bytes`.
fn array_buffer(cx: &mut Cx<'_>, bytes: Vec<u8>) -> VmResult<Value> {
    let realm = cx.realm();
    Ok(cx.rt.create_array_buffer(realm, bytes, None)?.into())
}

// ----- digest -----

fn do_digest(cx: &mut Cx<'_>, algorithm: Value, data: Value) -> Outcome<Value> {
    let bytes = buffer_source(cx.rt, data)?;
    let normalized = normalize(cx.rt, algorithm, Op::Digest, "")?;
    let hash = Hash::from_name(normalized.name)
        .ok_or_else(|| Fail::Throw(Exception::type_error("a digest without a hash")))?;
    let result = primitives::digest(hash, &bytes, || cx.rt.check_time())?;
    Ok(array_buffer(cx, result)?)
}

// ----- importKey -----

/// The key formats of `KeyFormat` that Chromium 148 accepts.
const FORMATS: [&str; 8] = [
    "raw",
    "raw-secret",
    "raw-public",
    "raw-private",
    "raw-seed",
    "spki",
    "pkcs8",
    "jwk",
];

/// `sequence<KeyUsage>` (Chromium's own messages).
fn key_usages(rt: &mut Runtime, value: Value) -> Outcome<Vec<Usage>> {
    if !matches!(value, Value::Object(_)) {
        return type_error("The provided value cannot be converted to a sequence.");
    }
    let names = b::convert::sequence(rt, value, b::convert::dom_string)?;
    let mut usages = Vec::new();
    for name in names {
        let Some((usage, _)) = USAGES.iter().find(|(_, n)| *n == name) else {
            return type_error("Invalid keyUsages argument");
        };
        usages.push(*usage);
    }
    usages.sort();
    usages.dedup();
    Ok(usages)
}

/// `HmacImportParams` of a normalized `HMAC`: the hash and the length in bits, if any.
fn hmac_import_params(rt: &mut Runtime, dict: Option<Gc<Object>>) -> Outcome<(Hash, Option<u32>)> {
    let hash = match member(rt, dict, "hash")? {
        None | Some(Value::Undefined) => {
            return type_error("HmacImportParams: hash: Missing or not an AlgorithmIdentifier");
        }
        Some(value) => normalize(rt, value, Op::Digest, "HmacImportParams: hash: ")?,
    };
    let length = enforced_integer(
        rt,
        dict,
        ("HmacImportParams", "length"),
        f64::from(u32::MAX),
    )?;
    let hash = Hash::from_name(hash.name)
        .ok_or_else(|| Fail::Throw(Exception::type_error("a digest without a hash")))?;
    Ok((hash, length))
}

const NO_USAGE: &str = "Cannot create a key using the specified key usages.";
const EMPTY_USAGES: &str = "Usages cannot be empty when creating a key.";

fn do_import_key(
    cx: &mut Cx<'_>,
    (format, key_data, algorithm): (Value, Value, Value),
    (extractable, key_usages_value): (Value, Value),
) -> Outcome<Value> {
    // The union of the key data is converted before the format is looked at (measured).
    if !matches!(key_data, Value::Object(_)) {
        return type_error(
            "The provided value is not of type '(ArrayBuffer or ArrayBufferView or JsonWebKey)'.",
        );
    }
    let format = b::convert::dom_string(cx.rt, format)?;
    if !FORMATS.contains(&format.as_str()) {
        return type_error(format!("Invalid keyFormat argument: {format}"));
    }
    let data = match buffer_bytes(cx.rt, key_data)? {
        Some(bytes) if format == "jwk" => {
            drop(bytes);
            return type_error("Key data must be an object for JWK import");
        }
        Some(bytes) => bytes,
        None if format != "jwk" => {
            return type_error("Key data must be a BufferSource for non-JWK formats");
        }
        None => Vec::new(),
    };
    let extractable = b::convert::boolean(cx.rt, extractable)?;
    let usages = key_usages(cx.rt, key_usages_value)?;
    let normalized = normalize(cx.rt, algorithm, Op::ImportKey, "")?;
    let hmac = normalized.name == "HMAC";
    let mode = match normalized.name {
        "AES-CTR" => Some(AesMode::Ctr),
        "AES-CBC" => Some(AesMode::Cbc),
        "AES-GCM" => Some(AesMode::Gcm),
        _ => None,
    };
    if !hmac && mode.is_none() {
        return not_supported(format!(
            "importKey of {} keys is not supported by swb.",
            normalized.name
        ));
    }
    let params = if hmac {
        Some(hmac_import_params(cx.rt, normalized.dict)?)
    } else {
        None
    };
    // The formats of other kinds of keys are not for these.
    if format == "jwk" {
        return not_supported_format("The format jwk is not supported by swb.");
    }
    if !matches!(format.as_str(), "raw" | "raw-secret") {
        return not_supported_format("Unsupported import key format for algorithm");
    }
    let key = match (params, mode) {
        (Some((hash, length)), _) => import_hmac(data, hash, length, &usages)?,
        (None, Some(mode)) => import_aes(data, mode, &usages)?,
        (None, None) => return type_error("an import of an unknown algorithm"),
    };
    let (algorithm, bytes) = key;
    Ok(new_key(
        cx,
        KeyData {
            algorithm,
            bytes,
            extractable,
            usages,
        },
    )?)
}

fn not_supported_format<T>(message: &str) -> Outcome<T> {
    reject("NotSupportedError", message)
}

/// The checks of an HMAC key import (Web Crypto §29.6, "import key", with Chromium's order).
fn import_hmac(
    mut data: Vec<u8>,
    hash: Hash,
    length: Option<u32>,
    usages: &[Usage],
) -> Outcome<(KeyAlgorithm, Vec<u8>)> {
    if usages
        .iter()
        .any(|u| !matches!(u, Usage::Sign | Usage::Verify))
    {
        return reject("SyntaxError", NO_USAGE);
    }
    if data.is_empty() {
        return reject("DataError", "HMAC key data must not be empty");
    }
    let data_bits = u64::try_from(data.len())
        .unwrap_or(u64::MAX)
        .saturating_mul(8);
    let bits = match length {
        None => data_bits,
        Some(length) => {
            let length = u64::from(length);
            if length > data_bits || data_bits - length >= 8 {
                return reject(
                    "DataError",
                    "The optional HMAC key length must be shorter than the key data, and by no more than 7 bits.",
                );
            }
            length
        }
    };
    if usages.is_empty() {
        return reject("SyntaxError", EMPTY_USAGES);
    }
    // The bits past `length` are zero (measured: the key [255, 255] of 9 bits is [255, 128]).
    data.truncate(usize::try_from(bits.div_ceil(8)).unwrap_or(usize::MAX));
    if bits % 8 != 0
        && let Some(last) = data.last_mut()
    {
        *last &= 0xFF << (8 - bits % 8);
    }
    let bits = u32::try_from(bits).unwrap_or(u32::MAX);
    Ok((KeyAlgorithm::Hmac { hash, bits }, data))
}

/// The checks of an AES key import.
fn import_aes(data: Vec<u8>, mode: AesMode, usages: &[Usage]) -> Outcome<(KeyAlgorithm, Vec<u8>)> {
    if usages.iter().any(|u| {
        !matches!(
            u,
            Usage::Encrypt | Usage::Decrypt | Usage::WrapKey | Usage::UnwrapKey
        )
    }) {
        return reject("SyntaxError", NO_USAGE);
    }
    match data.len() {
        16 | 32 => {}
        // Chromium (BoringSSL) has no 192-bit keys.
        24 => return operation_error("192-bit AES keys are not supported"),
        _ => return reject("DataError", "AES key data must be 128 or 256 bits"),
    }
    if usages.is_empty() {
        return reject("SyntaxError", EMPTY_USAGES);
    }
    let bits = u32::try_from(data.len() * 8).unwrap_or(u32::MAX);
    Ok((KeyAlgorithm::Aes { mode, bits }, data))
}

// ----- sign and verify -----

const KEY_MISMATCH: &str = "key.algorithm does not match that of operation";
const USAGE_MISMATCH: &str = "key.usages does not permit this operation";

/// The checks that sign, verify, encrypt and decrypt make of the key: its algorithm is the
/// operation's, and its usages permit the operation.
fn check_key(key: &KeyCopy, name: &str, usage: Usage) -> Outcome<()> {
    let matches = match key.algorithm {
        KeyAlgorithm::Aes { mode, .. } => mode.name() == name,
        KeyAlgorithm::Hmac { .. } => name == "HMAC",
    };
    if !matches {
        return reject("InvalidAccessError", KEY_MISMATCH);
    }
    if !key.usages.contains(&usage) {
        return reject("InvalidAccessError", USAGE_MISMATCH);
    }
    Ok(())
}

/// The HMAC of `data` with the key, for `sign` and `verify`.
fn mac(cx: &mut Cx<'_>, key: &KeyCopy, data: &[u8]) -> Outcome<Vec<u8>> {
    let KeyAlgorithm::Hmac { hash, .. } = key.algorithm else {
        return reject("InvalidAccessError", KEY_MISMATCH);
    };
    Ok(primitives::hmac(hash, &key.bytes, data, || {
        cx.rt.check_time()
    })?)
}

fn do_sign(cx: &mut Cx<'_>, algorithm: Value, key: Platform, data: Value) -> Outcome<Value> {
    let bytes = buffer_source(cx.rt, data)?;
    let normalized = normalize(cx.rt, algorithm, Op::Sign, "")?;
    let key = key_copy(cx.rt, key)?;
    check_key(&key, normalized.name, Usage::Sign)?;
    let signature = mac(cx, &key, &bytes)?;
    Ok(array_buffer(cx, signature)?)
}

fn do_verify(
    cx: &mut Cx<'_>,
    algorithm: Value,
    key: Platform,
    (signature, data): (Value, Value),
) -> Outcome<Value> {
    let signature = buffer_source(cx.rt, signature)?;
    let bytes = buffer_source(cx.rt, data)?;
    let normalized = normalize(cx.rt, algorithm, Op::Verify, "")?;
    let key = key_copy(cx.rt, key)?;
    check_key(&key, normalized.name, Usage::Verify)?;
    let expected = mac(cx, &key, &bytes)?;
    Ok(Value::Bool(primitives::equal(&expected, &signature)))
}

// ----- encrypt and decrypt -----

/// The parameters of an AES algorithm, parsed.
enum AesParams {
    Ctr {
        counter: Vec<u8>,
        length: u32,
    },
    Cbc {
        iv: Vec<u8>,
    },
    Gcm {
        iv: Vec<u8>,
        aad: Vec<u8>,
        tag_bits: u32,
    },
}

/// The dictionary of AES-CTR, AES-CBC or AES-GCM, in the order of Chromium's checks. `None`
/// for an algorithm that Chromium knows and swb does not have for `encrypt`.
fn aes_params(rt: &mut Runtime, normalized: &Normalized) -> Outcome<Option<AesParams>> {
    let dict = normalized.dict;
    Ok(Some(match normalized.name {
        "AES-CTR" => {
            let counter = required_buffer(rt, dict, "AesCtrParams", "counter")?;
            let Some(length) = enforced_integer(rt, dict, ("AesCtrParams", "length"), 255.0)?
            else {
                return type_error("AesCtrParams: length: Missing required property");
            };
            AesParams::Ctr { counter, length }
        }
        "AES-CBC" => AesParams::Cbc {
            iv: required_buffer(rt, dict, "AesCbcParams", "iv")?,
        },
        "AES-GCM" => {
            let iv = required_buffer(rt, dict, "AeadParams", "iv")?;
            let aad = optional_buffer(rt, dict, "AeadParams", "additionalData")?;
            let tag = enforced_integer(rt, dict, ("AeadParams", "tagLength"), 255.0)?;
            AesParams::Gcm {
                iv,
                aad: aad.unwrap_or_default(),
                tag_bits: tag.unwrap_or(128),
            }
        }
        _ => return Ok(None),
    }))
}

/// The bytes by which the result of an AES operation can be longer than its input: a block of
/// padding or a tag.
const RESULT_SPARE: usize = 32;

const TAG_LENGTHS: &str =
    "The tag length is invalid: Must be 32, 64, 96, 104, 112, 120, or 128 bits";

fn do_crypt(
    cx: &mut Cx<'_>,
    encrypting: bool,
    algorithm: Value,
    key: Platform,
    data: Value,
) -> Outcome<Value> {
    let (op, usage) = if encrypting {
        (Op::Encrypt, Usage::Encrypt)
    } else {
        (Op::Decrypt, Usage::Decrypt)
    };
    // The result is an `ArrayBuffer` of the heap, one block or one tag longer than the data. A
    // buffer so big that the result cannot fit is not copied: the call fails after the checks
    // that come first (Chromium has the same order of errors for an input that it can use).
    let too_big = match buffer_length(cx.rt, data)? {
        Some(length) => !cx.rt.array_buffer_fits(length.saturating_add(RESULT_SPARE)),
        None => false,
    };
    let bytes = if too_big {
        Vec::new()
    } else {
        buffer_source_with_spare(cx.rt, data, RESULT_SPARE)?
    };
    let normalized = normalize(cx.rt, algorithm, op, "")?;
    let params = aes_params(cx.rt, &normalized)?;
    let key = key_copy(cx.rt, key)?;
    check_key(&key, normalized.name, usage)?;
    let (Some(params), KeyAlgorithm::Aes { .. }) = (params, key.algorithm) else {
        return reject("InvalidAccessError", KEY_MISMATCH);
    };
    let Some(aes) = AesKey::new(&key.bytes) else {
        return operation_error("The key has an unexpected length");
    };
    if too_big {
        return Err(Fail::Throw(Exception::range_error(
            "Array buffer allocation failed",
        )));
    }
    let result = run_aes(cx, encrypting, &aes, params, bytes)?;
    Ok(array_buffer(cx, result)?)
}

/// The AES operation, after the checks of the key.
fn run_aes(
    cx: &mut Cx<'_>,
    encrypting: bool,
    aes: &AesKey,
    params: AesParams,
    data: Vec<u8>,
) -> Outcome<Vec<u8>> {
    let tick = || cx.rt.check_time();
    match params {
        AesParams::Ctr { counter, length } => {
            let Ok(counter) = <[u8; 16]>::try_from(counter.as_slice()) else {
                return operation_error(
                    "The \"counter\" has an unexpected length -- must be 16 bytes",
                );
            };
            if !(1..=128).contains(&length) {
                return operation_error("The \"length\" member must be >= 1 and <= 128");
            }
            match primitives::aes_ctr(aes, counter, length, data, tick)? {
                Some(result) => Ok(result),
                None => reject(
                    "DataError",
                    "The input is too large for the counter length.",
                ),
            }
        }
        AesParams::Cbc { iv } => {
            let Ok(iv) = <[u8; 16]>::try_from(iv.as_slice()) else {
                return operation_error("The \"iv\" has an unexpected length -- must be 16 bytes");
            };
            if encrypting {
                Ok(primitives::aes_cbc_encrypt(aes, &iv, data, tick)?)
            } else {
                match primitives::aes_cbc_decrypt(aes, &iv, data, tick)? {
                    Some(result) => Ok(result),
                    None => operation_error(""),
                }
            }
        }
        AesParams::Gcm { iv, aad, tag_bits } => {
            if !matches!(tag_bits, 32 | 64 | 96 | 104 | 112 | 120 | 128) {
                return operation_error(TAG_LENGTHS);
            }
            if iv.is_empty() {
                return operation_error("");
            }
            let tag_bits = tag_bits as usize;
            if encrypting {
                Ok(primitives::aes_gcm_encrypt(
                    aes, &iv, &aad, tag_bits, data, tick,
                )?)
            } else {
                if data.len() < tag_bits / 8 {
                    return operation_error("The provided data is too small");
                }
                match primitives::aes_gcm_decrypt(aes, &iv, &aad, tag_bits, data, tick)? {
                    Some(result) => Ok(result),
                    None => operation_error(""),
                }
            }
        }
    }
}

// ----- the interface -----

/// What swb does for the methods that it lacks.
fn unsupported(method: &str) -> Outcome<Value> {
    not_supported(format!("{method}() is not supported by swb."))
}

impl g::subtle_crypto::SubtleCryptoImpl for WebState {
    fn encrypt(
        cx: &mut Cx<'_>,
        _this: Platform,
        algorithm: Value,
        key: Platform,
        data: Value,
    ) -> b::Result<Gc<Object>> {
        let outcome = do_crypt(cx, true, algorithm, key, data);
        finish(cx, outcome)
    }

    fn decrypt(
        cx: &mut Cx<'_>,
        _this: Platform,
        algorithm: Value,
        key: Platform,
        data: Value,
    ) -> b::Result<Gc<Object>> {
        let outcome = do_crypt(cx, false, algorithm, key, data);
        finish(cx, outcome)
    }

    fn sign(
        cx: &mut Cx<'_>,
        _this: Platform,
        algorithm: Value,
        key: Platform,
        data: Value,
    ) -> b::Result<Gc<Object>> {
        let outcome = do_sign(cx, algorithm, key, data);
        finish(cx, outcome)
    }

    fn verify(
        cx: &mut Cx<'_>,
        _this: Platform,
        algorithm: Value,
        key: Platform,
        signature: Value,
        data: Value,
    ) -> b::Result<Gc<Object>> {
        let outcome = do_verify(cx, algorithm, key, (signature, data));
        finish(cx, outcome)
    }

    fn digest(
        cx: &mut Cx<'_>,
        _this: Platform,
        algorithm: Value,
        data: Value,
    ) -> b::Result<Gc<Object>> {
        let outcome = do_digest(cx, algorithm, data);
        finish(cx, outcome)
    }

    fn generate_key(
        cx: &mut Cx<'_>,
        _this: Platform,
        _algorithm: Value,
        _extractable: Value,
        _key_usages: Value,
    ) -> b::Result<Gc<Object>> {
        finish(cx, unsupported("generateKey"))
    }

    fn derive_key(
        cx: &mut Cx<'_>,
        _this: Platform,
        _algorithm: Value,
        _base_key: Platform,
        _derived_key_type: Value,
        _extractable: Value,
        _key_usages: Value,
    ) -> b::Result<Gc<Object>> {
        finish(cx, unsupported("deriveKey"))
    }

    fn derive_bits(
        cx: &mut Cx<'_>,
        _this: Platform,
        _algorithm: Value,
        _base_key: Platform,
        _length: Value,
    ) -> b::Result<Gc<Object>> {
        finish(cx, unsupported("deriveBits"))
    }

    fn import_key(
        cx: &mut Cx<'_>,
        _this: Platform,
        format: Value,
        key_data: Value,
        algorithm: Value,
        extractable: Value,
        key_usages: Value,
    ) -> b::Result<Gc<Object>> {
        let outcome = do_import_key(cx, (format, key_data, algorithm), (extractable, key_usages));
        finish(cx, outcome)
    }

    fn export_key(
        cx: &mut Cx<'_>,
        _this: Platform,
        _format: Value,
        _key: Platform,
    ) -> b::Result<Gc<Object>> {
        finish(cx, unsupported("exportKey"))
    }

    fn wrap_key(
        cx: &mut Cx<'_>,
        _this: Platform,
        _format: Value,
        _key: Platform,
        _wrapping_key: Platform,
        _wrap_algorithm: Value,
    ) -> b::Result<Gc<Object>> {
        finish(cx, unsupported("wrapKey"))
    }

    fn unwrap_key(
        cx: &mut Cx<'_>,
        _this: Platform,
        _format: Value,
        _wrapped_key: Value,
        _unwrapping_key: Platform,
        _unwrap_algorithm: Value,
        _unwrapped_key_algorithm: Value,
        _extractable: Value,
        _key_usages: Value,
    ) -> b::Result<Gc<Object>> {
        finish(cx, unsupported("unwrapKey"))
    }
}

/// The `subtle` attribute of `Crypto` ([`SameObject`]).
pub(crate) fn subtle_object(cx: &mut Cx<'_>) -> b::Result<Gc<Object>> {
    window_object(cx, |d| &mut d.subtle, g::SUBTLE_CRYPTO, no_data)
}
