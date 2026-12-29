//! The `FontFace` interface (CSS Font Loading Module Level 3 §2,
//! <https://drafts.csswg.org/css-font-loading/#fontface-interface>; ADR 0051 section 13).
//!
//! A face comes from an `@font-face` rule (the engine has its descriptors)
//! or from a script: the object then keeps the descriptors as it reads them
//! back, and the engine gets their meaning at each change. A constructor
//! argument that does not parse gives a face with the status `error` and a
//! rejected promise that counts as handled (measured in Chromium 148).
//!
//! Departure: the setters of a face of a rule check the value and change
//! what the object reads back, but not the matching of text (Chromium
//! changes the face, not the rule; swb keeps the rule's descriptors).

use std::sync::Arc;

use swb_js::{Gc, Object, Runtime, Tracer, Value, VmResult};
use swb_style::{FontFace, family_name_text};

use super::{network_error, wait_for};
use crate::bindings::{self as b, Cx, Exception, Platform};
use crate::generated as g;
use crate::generated::types::{DomStringOrObject, FontFaceDescriptors, FontFaceLoadStatus};
use crate::host::{FontFaceError, FontFaceInfo, FontFaceStatus};
use crate::state::{DocKey, WebState, engine_mut, state};

/// The most characters of a value that an error message repeats.
const MAX_MESSAGE_VALUE: usize = 1000;

/// A descriptor of a face besides the family, in the order of
/// [`DESCRIPTORS`].
#[derive(Clone, Copy, Debug)]
enum Descriptor {
    Style,
    Weight,
    Stretch,
    UnicodeRange,
    Variant,
    FeatureSettings,
    VariationSettings,
    Display,
    AscentOverride,
    DescentOverride,
    LineGapOverride,
    SizeAdjust,
}

/// The CSS names of the descriptors.
const DESCRIPTORS: [&str; 12] = [
    "font-style",
    "font-weight",
    "font-stretch",
    "unicode-range",
    "font-variant",
    "font-feature-settings",
    "font-variation-settings",
    "font-display",
    "ascent-override",
    "descent-override",
    "line-gap-override",
    "size-adjust",
];

/// The initial values of the descriptors, as the attributes read them.
const INITIAL: [&str; 12] = [
    "normal",
    "normal",
    "normal",
    "U+0-10FFFF",
    "normal",
    "normal",
    "normal",
    "auto",
    "normal",
    "normal",
    "normal",
    "100%",
];

/// What a `FontFace` object stands for.
enum Origin {
    /// The face of an `@font-face` rule, by its number, with the texts that a
    /// script set (the descriptors in order, then the family).
    Rule(u32, Box<[Option<String>; 13]>),
    Script(Box<ScriptFace>),
}

/// A face that a script made.
struct ScriptFace {
    /// Its number in the engine; `None` for a face whose arguments were not
    /// valid.
    id: Option<u32>,
    /// Keeps the engine's face ([`crate::host::ScriptFontFace::token`]).
    _token: Option<Arc<()>>,
    face: FontFace,
    /// `family` as it reads back.
    family: String,
    /// The descriptors as they read back.
    texts: [String; 12],
    /// The bytes of the buffer that the engine keeps decoded.
    bytes: usize,
}

/// The data of a `FontFace` object.
pub(super) struct FaceData {
    origin: Origin,
    /// The document whose engine has the face.
    key: DocKey,
    /// The `loaded` promise (the standard's `[[FontStatusPromise]]`), made
    /// when a script asks for it.
    loaded: Option<Gc<Object>>,
}

impl swb_js::GenericData for FaceData {
    fn trace(&self, tracer: &mut Tracer<'_>) {
        if let Some(promise) = self.loaded {
            tracer.object(promise);
        }
    }

    fn heap_size(&self) -> usize {
        let script = match &self.origin {
            Origin::Rule(..) => 0,
            Origin::Script(face) => {
                let texts: usize = face.texts.iter().map(String::capacity).sum();
                size_of::<ScriptFace>() + face.family.capacity() + texts + face.bytes
            }
        };
        size_of::<FaceData>() + script
    }
}

impl FaceData {
    pub(super) fn of_rule(id: u32, key: DocKey) -> FaceData {
        FaceData {
            origin: Origin::Rule(id, Box::default()),
            key,
            loaded: None,
        }
    }

    /// The number of the face in the engine.
    pub(super) fn id(&self) -> Option<u32> {
        match &self.origin {
            Origin::Rule(id, _) => Some(*id),
            Origin::Script(face) => face.id,
        }
    }

    /// True for a face that a script made.
    pub(super) fn of_script(&self) -> bool {
        matches!(self.origin, Origin::Script(_))
    }

    pub(super) fn key(&self) -> DocKey {
        self.key
    }

    pub(super) fn promise(&self) -> Option<Gc<Object>> {
        self.loaded
    }
}

/// The data of the face `this`.
pub(super) fn data(rt: &Runtime, this: Platform) -> b::Result<&FaceData> {
    b::glue::generic_data::<FaceData>(rt, this)
}

fn data_mut(rt: &mut Runtime, this: Platform) -> b::Result<&mut FaceData> {
    b::glue::generic_data_mut::<FaceData>(rt, this)
}

/// The state of the face `id`; a face that is gone or was never valid has
/// failed.
pub(super) fn status_of(rt: &mut Runtime, id: Option<u32>) -> VmResult<FontFaceStatus> {
    let Some(id) = id else {
        return Ok(FontFaceStatus::Error);
    };
    let statuses = engine_mut(rt)?.font_face_statuses(&[id]);
    let status = statuses.first().copied().flatten();
    Ok(status.unwrap_or(FontFaceStatus::Error))
}

/// The start of `value`, for an error message.
fn short(value: &str) -> &str {
    match value.char_indices().nth(MAX_MESSAGE_VALUE) {
        Some((end, _)) => value.get(..end).unwrap_or(value),
        None => value,
    }
}

/// The message for a descriptor value that does not parse (measured).
fn invalid_value(value: &str) -> String {
    format!("Failed to set '{}' as a property value.", short(value))
}

/// The status promise of the face `this`: made at the first use, and
/// settled at once if the load has ended.
fn status_promise(cx: &mut Cx<'_>, this: Platform) -> b::Result<Gc<Object>> {
    if let Some(promise) = data(cx.rt, this)?.loaded {
        return Ok(promise);
    }
    let realm = cx.realm();
    let promise = cx.rt.new_pending_promise(realm)?;
    data_mut(cx.rt, this)?.loaded = Some(promise);
    let id = data(cx.rt, this)?.id();
    match status_of(cx.rt, id)? {
        FontFaceStatus::Loaded => cx.rt.resolve_pending_promise(promise, this.object.into())?,
        FontFaceStatus::Error => {
            let error = network_error(cx.rt)?;
            cx.rt.reject_pending_promise(promise, error)?;
        }
        FontFaceStatus::Unloaded | FontFaceStatus::Loading => wait_for(cx.rt, this)?,
    }
    Ok(promise)
}

/// The facts of a face of a rule, `None` for a rule that is gone.
fn info(cx: &mut Cx<'_>, id: u32) -> b::Result<Option<FontFaceInfo>> {
    Ok(engine_mut(cx.rt)?.font_face_info(id))
}

fn get(cx: &mut Cx<'_>, this: Platform, descriptor: Descriptor) -> b::Result<String> {
    let index = descriptor as usize;
    let initial = INITIAL.get(index).copied().unwrap_or_default().to_owned();
    let id = match &data(cx.rt, this)?.origin {
        Origin::Script(face) => return Ok(face.texts.get(index).cloned().unwrap_or(initial)),
        Origin::Rule(id, set) => {
            if let Some(Some(text)) = set.get(index) {
                return Ok(text.clone());
            }
            *id
        }
    };
    let Some(info) = info(cx, id)? else {
        return Ok(initial);
    };
    let [ascent, descent, line_gap] = info.overrides;
    Ok(match descriptor {
        Descriptor::Style => info.style,
        Descriptor::Weight => info.weight,
        Descriptor::Stretch => info.stretch,
        Descriptor::UnicodeRange => info.unicode_range,
        Descriptor::Variant => initial,
        Descriptor::FeatureSettings => info.feature_settings,
        Descriptor::VariationSettings => info.variation_settings,
        Descriptor::Display => info.display.to_owned(),
        Descriptor::AscentOverride => ascent,
        Descriptor::DescentOverride => descent,
        Descriptor::LineGapOverride => line_gap,
        Descriptor::SizeAdjust => info.size_adjust,
    })
}

fn set(cx: &mut Cx<'_>, this: Platform, descriptor: Descriptor, value: &str) -> b::Result<()> {
    let index = descriptor as usize;
    let name = DESCRIPTORS.get(index).copied().unwrap_or_default();
    let invalid = || Exception::dom("SyntaxError", invalid_value(value));
    let data = data_mut(cx.rt, this)?;
    let Origin::Script(script) = &mut data.origin else {
        let text = FontFace::of_script("")
            .set_descriptor(name, value)
            .ok_or_else(invalid)?;
        if let Origin::Rule(_, set) = &mut data.origin
            && let Some(slot) = set.get_mut(index)
        {
            *slot = Some(text);
        }
        return Ok(());
    };
    let text = script
        .face
        .set_descriptor(name, value)
        .ok_or_else(invalid)?;
    if let Some(slot) = script.texts.get_mut(index) {
        *slot = text;
    }
    update(cx, this)
}

/// Gives the engine the descriptors of a face of a script.
fn update(cx: &mut Cx<'_>, this: Platform) -> b::Result<()> {
    if let Origin::Script(script) = &data(cx.rt, this)?.origin
        && let Some(id) = script.id
    {
        let face = script.face.clone();
        engine_mut(cx.rt)?.update_script_font_face(id, &face);
    }
    Ok(())
}

/// The descriptors of the constructor in the order of [`DESCRIPTORS`].
fn descriptor_values(d: FontFaceDescriptors) -> [String; 12] {
    [
        d.style,
        d.weight,
        d.stretch,
        d.unicode_range,
        d.variant,
        d.feature_settings,
        d.variation_settings,
        d.display,
        d.ascent_override,
        d.descent_override,
        d.line_gap_override,
        d.size_adjust,
    ]
}

/// The bytes of the buffer `source`; `None` if there are more than a font
/// file can have (checked before the copy).
fn buffer_bytes(rt: &mut Runtime, source: Gc<Object>) -> b::Result<Option<Vec<u8>>> {
    let (buffer, offset, length) = crate::text_codec::byte_range(rt, source)?;
    if length > swb_text::MAX_FONT_FILE_SIZE {
        return Ok(None);
    }
    Ok(Some(rt.buffer_range(buffer, offset, length)?))
}

impl g::font_face::FontFaceImpl for WebState {
    /// <https://drafts.csswg.org/css-font-loading/#font-face-constructor>
    fn constructor(
        cx: &mut Cx<'_>,
        family: String,
        source: DomStringOrObject,
        descriptors: FontFaceDescriptors,
    ) -> b::Result<Gc<Object>> {
        let mut face = FontFace::of_script(&family);
        let mut texts = INITIAL.map(str::to_owned);
        let mut error = None;
        for ((name, value), text) in DESCRIPTORS
            .iter()
            .zip(descriptor_values(descriptors))
            .zip(&mut texts)
        {
            match face.set_descriptor(name, &value) {
                Some(parsed) => *text = parsed,
                None => error = error.or(Some(invalid_value(&value))),
            }
        }
        let mut family = family;
        let mut bytes = Vec::new();
        let mut of_buffer = false;
        match source {
            DomStringOrObject::DomString(source) => {
                let base = url::Url::parse(&engine_mut(cx.rt)?.base_url()).ok();
                if !face.set_sources(&source, base) {
                    error = error.or(Some(format!(
                        "The source provided ('{}') could not be parsed as a value list.",
                        short(&source)
                    )));
                }
                family = family_name_text(&family);
            }
            DomStringOrObject::Object(source) => {
                of_buffer = true;
                if error.is_none() {
                    match buffer_bytes(cx.rt, source)? {
                        Some(copy) => bytes = copy,
                        None => error = Some("Invalid font data in ArrayBuffer.".to_owned()),
                    }
                }
            }
        }
        let mut made = None;
        if error.is_none() {
            let data = of_buffer.then_some(bytes.as_slice());
            match engine_mut(cx.rt)?.script_font_face(&face, data) {
                Ok(face) => made = Some(face),
                Err(FontFaceError::InvalidData) => {
                    error = Some("Invalid font data in ArrayBuffer.".to_owned());
                }
                Err(FontFaceError::TooMany) => {
                    error = Some("The document has too many fonts.".to_owned());
                }
            }
        }
        let loaded = match error {
            None => None,
            Some(message) => {
                let class = g::DOM_EXCEPTION;
                let error = b::dom_exception::create(cx.rt, 0, class, "SyntaxError", &message)?;
                let realm = cx.realm();
                let promise = cx.rt.new_pending_promise(realm)?;
                cx.rt.reject_pending_promise(promise, error.into())?;
                cx.rt.mark_promise_handled(promise);
                Some(promise)
            }
        };
        let script = ScriptFace {
            id: made.as_ref().map(|made| made.id),
            _token: made.map(|made| made.token),
            face,
            family,
            texts,
            bytes: bytes.len(),
        };
        let data = FaceData {
            origin: Origin::Script(Box::new(script)),
            key: state(cx.rt)?.doc.key,
            loaded,
        };
        let data = cx.rt.alloc_host_data(data)?;
        Ok(cx.new_instance::<WebState>(data)?)
    }

    fn family(cx: &mut Cx<'_>, this: Platform) -> b::Result<String> {
        let id = match &data(cx.rt, this)?.origin {
            Origin::Script(face) => return Ok(face.family.clone()),
            Origin::Rule(id, set) => match set.get(DESCRIPTORS.len()) {
                Some(Some(family)) => return Ok(family.clone()),
                _ => *id,
            },
        };
        Ok(info(cx, id)?.map(|f| f.family).unwrap_or_default())
    }

    /// Any text is a family name (measured).
    fn set_family(cx: &mut Cx<'_>, this: Platform, value: String) -> b::Result<()> {
        match &mut data_mut(cx.rt, this)?.origin {
            Origin::Script(script) => {
                script.face.family = Arc::from(value.as_str());
                script.family = value;
            }
            Origin::Rule(_, set) => {
                if let Some(slot) = set.get_mut(DESCRIPTORS.len()) {
                    *slot = Some(value);
                }
            }
        }
        update(cx, this)
    }

    fn style(cx: &mut Cx<'_>, this: Platform) -> b::Result<String> {
        get(cx, this, Descriptor::Style)
    }

    fn set_style(cx: &mut Cx<'_>, this: Platform, value: String) -> b::Result<()> {
        set(cx, this, Descriptor::Style, &value)
    }

    fn weight(cx: &mut Cx<'_>, this: Platform) -> b::Result<String> {
        get(cx, this, Descriptor::Weight)
    }

    fn set_weight(cx: &mut Cx<'_>, this: Platform, value: String) -> b::Result<()> {
        set(cx, this, Descriptor::Weight, &value)
    }

    fn width(cx: &mut Cx<'_>, this: Platform) -> b::Result<String> {
        get(cx, this, Descriptor::Stretch)
    }

    fn set_width(cx: &mut Cx<'_>, this: Platform, value: String) -> b::Result<()> {
        set(cx, this, Descriptor::Stretch, &value)
    }

    fn stretch(cx: &mut Cx<'_>, this: Platform) -> b::Result<String> {
        get(cx, this, Descriptor::Stretch)
    }

    fn set_stretch(cx: &mut Cx<'_>, this: Platform, value: String) -> b::Result<()> {
        set(cx, this, Descriptor::Stretch, &value)
    }

    fn unicode_range(cx: &mut Cx<'_>, this: Platform) -> b::Result<String> {
        get(cx, this, Descriptor::UnicodeRange)
    }

    fn set_unicode_range(cx: &mut Cx<'_>, this: Platform, value: String) -> b::Result<()> {
        set(cx, this, Descriptor::UnicodeRange, &value)
    }

    fn variant(cx: &mut Cx<'_>, this: Platform) -> b::Result<String> {
        get(cx, this, Descriptor::Variant)
    }

    fn set_variant(cx: &mut Cx<'_>, this: Platform, value: String) -> b::Result<()> {
        set(cx, this, Descriptor::Variant, &value)
    }

    fn feature_settings(cx: &mut Cx<'_>, this: Platform) -> b::Result<String> {
        get(cx, this, Descriptor::FeatureSettings)
    }

    fn set_feature_settings(cx: &mut Cx<'_>, this: Platform, value: String) -> b::Result<()> {
        set(cx, this, Descriptor::FeatureSettings, &value)
    }

    fn variation_settings(cx: &mut Cx<'_>, this: Platform) -> b::Result<String> {
        get(cx, this, Descriptor::VariationSettings)
    }

    fn set_variation_settings(cx: &mut Cx<'_>, this: Platform, value: String) -> b::Result<()> {
        set(cx, this, Descriptor::VariationSettings, &value)
    }

    fn display(cx: &mut Cx<'_>, this: Platform) -> b::Result<String> {
        get(cx, this, Descriptor::Display)
    }

    fn set_display(cx: &mut Cx<'_>, this: Platform, value: String) -> b::Result<()> {
        set(cx, this, Descriptor::Display, &value)
    }

    fn ascent_override(cx: &mut Cx<'_>, this: Platform) -> b::Result<String> {
        get(cx, this, Descriptor::AscentOverride)
    }

    fn set_ascent_override(cx: &mut Cx<'_>, this: Platform, value: String) -> b::Result<()> {
        set(cx, this, Descriptor::AscentOverride, &value)
    }

    fn descent_override(cx: &mut Cx<'_>, this: Platform) -> b::Result<String> {
        get(cx, this, Descriptor::DescentOverride)
    }

    fn set_descent_override(cx: &mut Cx<'_>, this: Platform, value: String) -> b::Result<()> {
        set(cx, this, Descriptor::DescentOverride, &value)
    }

    fn line_gap_override(cx: &mut Cx<'_>, this: Platform) -> b::Result<String> {
        get(cx, this, Descriptor::LineGapOverride)
    }

    fn set_line_gap_override(cx: &mut Cx<'_>, this: Platform, value: String) -> b::Result<()> {
        set(cx, this, Descriptor::LineGapOverride, &value)
    }

    fn size_adjust(cx: &mut Cx<'_>, this: Platform) -> b::Result<String> {
        get(cx, this, Descriptor::SizeAdjust)
    }

    fn set_size_adjust(cx: &mut Cx<'_>, this: Platform, value: String) -> b::Result<()> {
        set(cx, this, Descriptor::SizeAdjust, &value)
    }

    fn status(cx: &mut Cx<'_>, this: Platform) -> b::Result<FontFaceLoadStatus> {
        let id = data(cx.rt, this)?.id();
        Ok(match status_of(cx.rt, id)? {
            FontFaceStatus::Unloaded => FontFaceLoadStatus::Unloaded,
            FontFaceStatus::Loading => FontFaceLoadStatus::Loading,
            FontFaceStatus::Loaded => FontFaceLoadStatus::Loaded,
            FontFaceStatus::Error => FontFaceLoadStatus::Error,
        })
    }

    fn loaded(cx: &mut Cx<'_>, this: Platform) -> b::Result<Gc<Object>> {
        status_promise(cx, this)
    }

    /// <https://drafts.csswg.org/css-font-loading/#font-face-load>: the
    /// result is the promise of `loaded` (measured).
    fn load(cx: &mut Cx<'_>, this: Platform) -> b::Result<Gc<Object>> {
        let promise = status_promise(cx, this)?;
        let id = data(cx.rt, this)?.id();
        if let Some(id) = id
            && status_of(cx.rt, Some(id))? == FontFaceStatus::Unloaded
        {
            engine_mut(cx.rt)?.font_faces_load(&[id]);
            // The page settles the promise in a task after the event
            // `loading`, also for a `local()` font that loads at once.
            wait_for(cx.rt, this)?;
        }
        Ok(promise)
    }
}

/// The object of a new `FontFace` for the rule's face `id`.
pub(super) fn rule_object(rt: &mut Runtime, realm: u32, id: u32) -> VmResult<Gc<Object>> {
    let key = state(rt)?.doc.key;
    let data = rt.alloc_host_data(FaceData::of_rule(id, key))?;
    rt.new_host_object(realm, g::FONT_FACE, data)
}

/// The face object `object` with its host data.
pub(super) fn platform(rt: &Runtime, object: Gc<Object>) -> Option<Platform> {
    let (_, data) = rt.host_object(Value::Object(object))?;
    Some(Platform { object, data })
}
