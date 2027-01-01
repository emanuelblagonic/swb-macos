//! [`FontContext`]: the font database, font selection and all caches.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use harfrust::{ShapePlan, ShaperInstance};
use skrifa::instance::NormalizedCoord;
use skrifa::{MetadataProvider, Tag};

use crate::color_bitmap::{ColorBitmaps, ColorGlyph, PictureCache};
use crate::error::TextError;
use crate::face::{self, FaceDesc, FamilyDesc, LoadedFace};
use crate::glyphs::{Caches, Glyphs, MaskStyle};
use crate::hyphenation::Dictionaries;
use crate::ink::{InkCache, columns_in_band};
use crate::mask_cache::{MASK_CACHE_BUDGET, MaskCache};
use crate::matching::{self, Candidate, Desired};
use crate::metrics::{self, FontMetrics};
use crate::query::{FamilyName, FontQuery, FontStyle, GenericFamily, GenericFamilyMap};
use crate::raster::{self, GlyphMask, OutlineSegment};
use crate::smoothing::Smoothing;
use crate::source::directory::DirectorySource;
use crate::source::{DesignClass, EmptySource, FallbackBase, FontSource};
use crate::system_ui::{self, SizeAdaptation};
use crate::web::WebFonts;
use crate::{FontId, GlyphId};

/// Language for system fallback when the query has none. Chromium uses the
/// browser locale; `en-US` is the common default.
const DEFAULT_LANGUAGE: &str = "en-us";

/// The synthetic styles applied to a font.
#[derive(Copy, Clone, PartialEq, Eq, Hash, Debug, Default)]
pub struct Synthesis {
    /// The outline is emboldened when rasterized, because the family has no
    /// face that is bold enough. Advances do not change.
    pub bold: bool,
    /// The outline is slanted (horizontal shear of 0.25, about 14 degrees)
    /// when rasterized, because the family has no italic or oblique face.
    pub oblique: bool,
}

/// A description of a font, for debugging and tests.
#[derive(Clone, Debug, PartialEq)]
pub struct FontInfo<'a> {
    /// The family under which the font was found.
    pub family: &'a str,
    /// The font file.
    pub path: &'a Path,
    /// The face index in the file.
    pub index: u32,
    /// The weight of the face, or the `wght` variation value for variable
    /// fonts. The value from font matching: `font-variation-settings` does
    /// not change it, as it does not change synthetic bold (ADR 0022).
    pub weight: f32,
    /// True if the face itself is italic or oblique.
    pub italic: bool,
    /// The synthetic styles.
    pub synthesis: Synthesis,
}

/// The state of a known face.
pub(crate) enum FaceState {
    Unloaded,
    Loaded(Arc<LoadedFace>),
    Failed,
}

/// A face that the context knows: from a font source, or a loaded web
/// font face.
pub(crate) struct Face {
    pub(crate) desc: FaceDesc,
    pub(crate) state: FaceState,
}

struct Family {
    faces: Vec<usize>,
    /// A face of the family changes with the font size, so the selection
    /// depends on it. Known when the face is loaded.
    sized: bool,
}

/// The variation axis values of a font, as `f32` bits (user units), for
/// the axes that the font has and that font matching sets.
#[derive(Copy, Clone, PartialEq, Eq, Hash, Debug, Default)]
pub(crate) struct Variations {
    pub(crate) wght: Option<u32>,
    pub(crate) wdth: Option<u32>,
    pub(crate) slnt: Option<u32>,
    pub(crate) ital: Option<u32>,
    /// The optical size, for a font that has it (`system_ui`).
    pub(crate) opsz: Option<u32>,
    /// The `font-variation-settings` of the query, applied after the
    /// axes above: an id from [`FontContext::intern_variation_set`], 0 for
    /// none.
    pub(crate) custom: u32,
}

impl Variations {
    /// The axis settings as (tag, value) pairs.
    fn settings(&self) -> Vec<(Tag, f32)> {
        [
            (b"wght", self.wght),
            (b"wdth", self.wdth),
            (b"slnt", self.slnt),
            (b"ital", self.ital),
            (b"opsz", self.opsz),
        ]
        .into_iter()
        .filter_map(|(tag, value)| value.map(|v| (Tag::new(tag), f32::from_bits(v))))
        .collect()
    }
}

/// The most distinct `font-variation-settings` lists that a context
/// remembers (one per distinct list in the document's computed styles).
/// Later lists are ignored, so a hostile page cannot grow the table
/// without bound.
const MAX_VARIATION_SETS: usize = 4096;

/// Sets the axis `tag` in `settings`: replaces an earlier value, or adds
/// the setting.
fn merge_setting(settings: &mut Vec<(Tag, f32)>, tag: [u8; 4], value: f32) {
    let tag = Tag::new(&tag);
    match settings.iter_mut().find(|(t, _)| *t == tag) {
        Some(setting) => setting.1 = value,
        None => settings.push((tag, value)),
    }
}

/// What a [`FontId`] stands for. `face` is `None` for the placeholder font
/// that is used when no fonts exist at all. Caches that key on the
/// [`FontId`] (shape plans, glyph masks) so key on the variation values.
#[derive(Copy, Clone, PartialEq, Eq, Hash, Debug)]
struct InstanceKey {
    face: Option<usize>,
    synthesis: Synthesis,
    variations: Variations,
}

/// A concrete font: a face with synthesis flags and variations.
pub(crate) struct Instance {
    key: InstanceKey,
    pub(crate) face: Option<Arc<LoadedFace>>,
    /// Normalized variation coordinates (empty for the default instance).
    pub(crate) coords: Vec<NormalizedCoord>,
    pub(crate) variation: Option<ShaperInstance>,
    /// Shape plans for this font, reused across `shape` calls.
    pub(crate) plans: Vec<ShapePlan>,
}

impl Instance {
    pub(crate) fn synthesis(&self) -> Synthesis {
        self.key.synthesis
    }

    /// True if the glyphs are pictures.
    pub(crate) fn has_pictures(&self) -> bool {
        self.face
            .as_ref()
            .is_some_and(|face| face.bitmaps.is_some())
    }

    /// The number of the face in the context; `None` for the placeholder.
    pub(crate) fn face_number(&self) -> Option<usize> {
        self.key.face
    }

    /// The `size-adjust` ratio of the font (1 unless it is a web font
    /// face with that descriptor).
    pub(crate) fn size_adjust(&self) -> f32 {
        self.face.as_ref().map_or(1.0, |face| face.size_adjust)
    }
}

#[derive(Copy, Clone, PartialEq, Eq, Hash)]
struct SelectionKey {
    family: usize,
    weight: u32,
    style: FontStyle,
    stretch: u32,
    custom: u32,
    /// The optical size of the query, if the family changes with it.
    optical_size: Option<u32>,
}

/// The face for each language and character; `None` if no font has it.
type FallbackByLanguage = HashMap<String, HashMap<char, Option<usize>>>;

/// The font database and all font caches: family resolution, selected
/// fonts, fallback results, shape plans and glyph masks.
///
/// Use one context per thread; it is `Send` but not `Sync`.
pub struct FontContext {
    pub(crate) source: Box<dyn FontSource>,
    pub(crate) faces: Vec<Face>,
    face_ids: HashMap<(PathBuf, u32), usize>,
    families: Vec<Family>,
    /// Lowercase family name (as the source returned it) to family index.
    family_ids: HashMap<String, usize>,
    /// Lowercase requested name to family index (`None`: does not exist).
    named: HashMap<String, Option<usize>>,
    generic: HashMap<GenericFamily, Option<usize>>,
    default_family: Option<usize>,
    default_family_resolved: bool,
    selections: HashMap<SelectionKey, FontId>,
    pub(crate) instances: Vec<Instance>,
    instance_ids: HashMap<InstanceKey, FontId>,
    /// The interned `font-variation-settings` lists; the id of the list at
    /// index `i` is `i + 1`.
    variation_sets: Vec<Vec<([u8; 4], f32)>>,
    variation_set_ids: HashMap<Vec<([u8; 4], u32)>, u32>,
    /// The fonts that have a fallback order of their own; `fallback` uses the
    /// index.
    fallback_bases: Vec<FallbackBase>,
    fallback_base_ids: HashMap<FontId, Option<usize>>,
    /// System fallback result per base font, language and character.
    fallback: HashMap<Option<usize>, FallbackByLanguage>,
    masks: MaskCache,
    /// Faces for which "color glyphs are not supported" was logged.
    color_warned: HashSet<usize>,
    pictures: PictureCache,
    /// See [`FontContext::mac_rules`].
    mac_rules: bool,
    /// The web font faces of the document.
    pub(crate) web: WebFonts,
    /// The `ex` and `ch` measures of the fonts that
    /// [`FontContext::unit_ratios`] measured (a font id never changes).
    pub(crate) unit_ratios: HashMap<FontId, crate::UnitRatios>,
    /// See [`Glyphs::with_image_fonts`].
    image_fonts: Mutex<Option<ImageFonts>>,
    /// See [`FontContext::ink_in_band`].
    ink: Mutex<InkCache>,
    /// See [`FontContext::hyphenation`].
    pub(crate) dictionaries: Dictionaries,
}

/// The fonts of the SVG images that a context draws.
pub(crate) enum ImageFonts {
    /// No image needed them yet: where they come from, and
    /// [`FontContext::mac_rules`].
    Later(crate::source::LaterSource, bool),
    /// Their context.
    Ready(Box<FontContext>),
}

impl ImageFonts {
    /// The context, made at the first call.
    fn context(slot: &mut Option<ImageFonts>) -> &mut FontContext {
        let context = match slot.take() {
            Some(ImageFonts::Ready(context)) => context,
            Some(ImageFonts::Later(source, mac_rules)) => Box::new(FontContext {
                mac_rules,
                ..FontContext::with_source(source())
            }),
            None => Box::new(FontContext::empty()),
        };
        match slot.insert(ImageFonts::Ready(context)) {
            ImageFonts::Ready(context) => context,
            ImageFonts::Later(..) => unreachable!("the slot holds a context since the last line"),
        }
    }
}

/// Runs `f` with the context in `slot` (see [`Glyphs::with_image_fonts`]).
pub(crate) fn with_image_fonts<R>(
    slot: &Mutex<Option<ImageFonts>>,
    f: impl FnOnce(&mut FontContext) -> R,
) -> R {
    let mut slot = slot.lock().unwrap_or_else(PoisonError::into_inner);
    f(ImageFonts::context(&mut slot))
}

impl FontContext {
    fn with_source(source: Box<dyn FontSource>) -> Self {
        FontContext {
            source,
            faces: Vec::new(),
            face_ids: HashMap::new(),
            families: Vec::new(),
            family_ids: HashMap::new(),
            named: HashMap::new(),
            generic: HashMap::new(),
            default_family: None,
            default_family_resolved: false,
            selections: HashMap::new(),
            instances: Vec::new(),
            instance_ids: HashMap::new(),
            variation_sets: Vec::new(),
            variation_set_ids: HashMap::new(),
            fallback_bases: Vec::new(),
            fallback_base_ids: HashMap::new(),
            fallback: HashMap::new(),
            masks: MaskCache::new(MASK_CACHE_BUDGET),
            color_warned: HashSet::new(),
            pictures: PictureCache::default(),
            mac_rules: false,
            web: WebFonts::default(),
            unit_ratios: HashMap::new(),
            image_fonts: Mutex::new(None),
            ink: Mutex::default(),
            dictionaries: Dictionaries::default(),
        }
    }

    /// A context without fonts: text gets a placeholder font without
    /// glyphs. It allocates nothing; the page keeps one while it lends its
    /// own context to a script task.
    pub fn empty() -> Self {
        Self::with_source(Box::new(EmptySource))
    }

    /// The system fonts, with Chromium's rules for family names and
    /// fallback. On Linux and other Unix systems this uses fontconfig, on
    /// macOS Core Text. If fontconfig is not available, the context has no
    /// fonts: text gets a placeholder font without glyphs.
    pub fn system() -> Self {
        FontContext {
            mac_rules: cfg!(target_os = "macos"),
            ..Self::with_source(system_source())
        }
    }

    /// True if layout follows the rules of Chrome on macOS that depend on
    /// the platform (form control sizes, list symbols, font smoothing): on macOS with the
    /// system fonts. With the fonts of a directory, layout is the same on all
    /// systems.
    pub fn mac_rules(&self) -> bool {
        self.mac_rules
    }

    /// Only the fonts in `dir` (`.ttf`, `.otf`, `.ttc`, `.otc`; not
    /// recursive), with an explicit family map. Does not use fontconfig, so
    /// the result does not depend on the machine.
    pub fn from_directory(dir: &Path, generics: GenericFamilyMap) -> Result<Self, TextError> {
        let source = DirectorySource::new(dir, generics)?;
        Ok(Self::with_source(Box::new(source)))
    }

    /// The bundled test fonts in `fixtures/fonts` with
    /// [`GenericFamilyMap::bundled`]. For tests in any crate of the
    /// workspace and for `swb --test-fonts`. The directory is found through
    /// the source path at build time; panics if it has no usable fonts.
    pub fn for_tests() -> Self {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/fonts");
        Self::from_directory(&dir, GenericFamilyMap::bundled())
            .expect("the bundled test fonts exist in fixtures/fonts")
    }

    /// Selects the font for `query`: the first family in the list that
    /// exists, then the best face of that family by the CSS font matching
    /// algorithm (<https://www.w3.org/TR/css-fonts-4/#font-matching-algorithm>).
    /// If no family exists, uses the default family. Never fails: without
    /// any fonts it returns a placeholder font that has no glyphs.
    ///
    /// A family of web fonts (`@font-face`, see
    /// [`FontContext::set_web_fonts`]) gives the face of its composite font
    /// that covers U+0020 (CSS Fonts 4 §5.2, "first available font"), if it
    /// is loaded.
    pub fn select(&mut self, query: &FontQuery<'_>) -> FontId {
        for &family in query.families {
            let font = match (family, self.web_family(family)) {
                (FamilyName::Named(name), Some(faces)) => self.web_primary(name, &faces, query),
                _ => self.family_font(family, query),
            };
            if let Some(font) = font {
                return font;
            }
        }
        self.default_font(query)
    }

    /// Font metrics in pixels for a font size of `size` pixels.
    pub fn metrics(&self, font: FontId, size: f32) -> FontMetrics {
        match self
            .instance(font)
            .and_then(|i| i.face.as_ref().map(|f| (i, f)))
        {
            Some((instance, face)) => {
                let size = sanitize_size(size * face.size_adjust);
                let size = face.metrics_size(size);
                let mut metrics = metrics::compute(face, &instance.coords, size);
                face.metric_overrides.apply(&mut metrics, size);
                metrics
            }
            None => FontMetrics::placeholder(sanitize_size(size)),
        }
    }

    /// The tracking that [`FontContext::shape`] adds to every advance of
    /// `font` at `size` pixels, in pixels: 0 except for the system font of
    /// macOS.
    pub fn tracking(&self, font: FontId, size: f32) -> f32 {
        self.instance(font)
            .and_then(|i| i.face.as_ref()?.adaptation.as_ref())
            .map_or(0.0, |a| a.tracking(size) * size)
    }

    /// True if `font` is a face of a web font (`@font-face`), false for a
    /// font of a font source and for the placeholder font.
    pub fn is_web_font(&self, font: FontId) -> bool {
        self.instance(font)
            .and_then(|i| i.face.as_ref())
            .is_some_and(|face| face.web)
    }

    /// The synthetic styles of a font.
    pub fn synthesis(&self, font: FontId) -> Synthesis {
        self.instance(font)
            .map(Instance::synthesis)
            .unwrap_or_default()
    }

    /// A description of a font. `None` for the placeholder font.
    pub fn font_info(&self, font: FontId) -> Option<FontInfo<'_>> {
        let instance = self.instance(font)?;
        let face = &self.faces[instance.key.face?];
        let weight = instance
            .key
            .variations
            .wght
            .map_or_else(|| face.desc.weight.map_or(400.0, |w| w.0), f32::from_bits);
        Some(FontInfo {
            family: &face.desc.family,
            path: &face.desc.path,
            index: face.desc.index,
            weight,
            italic: face.desc.style.is_slanted(),
            synthesis: instance.key.synthesis,
        })
    }

    /// True if the `GSUB` table of `font` has the OpenType feature `tag`
    /// (for any script).
    pub fn has_feature(&self, font: FontId, tag: [u8; 4]) -> bool {
        use skrifa::raw::TableProvider;
        let Some(font) = self
            .instance(font)
            .and_then(|i| i.face.as_ref())
            .and_then(|face| face.font())
        else {
            return false;
        };
        font.gsub()
            .ok()
            .and_then(|gsub| gsub.feature_list().ok())
            .is_some_and(|list| {
                list.feature_records()
                    .iter()
                    .any(|r| r.feature_tag() == Tag::new(&tag))
            })
    }

    /// True if `font` has a glyph for `c`.
    pub(crate) fn has_glyph(&self, font: FontId, c: char) -> bool {
        self.instance(font)
            .and_then(|i| i.face.as_ref())
            .is_some_and(|face| face.covers(c))
    }

    /// The anti-aliased coverage mask of a glyph at `size` device pixels,
    /// shifted right by `subpixel` quarter pixels (0 to 3; larger values
    /// count as 3). Returns `None` for glyphs without an outline (spaces),
    /// color glyphs (not supported yet), glyphs wider or taller than 4096
    /// pixels and invalid arguments.
    ///
    /// Masks of up to 65,536 pixels (256 × 256) are cached, with at most
    /// 64 MiB of mask data and 32K masks in total. Larger masks are
    /// rasterized on every call.
    pub fn glyph_mask(
        &mut self,
        font: FontId,
        glyph: GlyphId,
        size: f32,
        subpixel: u8,
    ) -> Option<Arc<GlyphMask>> {
        self.smoothed_glyph_mask(font, glyph, size, subpixel, Smoothing::NONE)
    }

    /// [`FontContext::glyph_mask`] with the font smoothing of macOS.
    pub fn smoothed_glyph_mask(
        &mut self,
        font: FontId,
        glyph: GlyphId,
        size: f32,
        subpixel: u8,
        smoothing: Smoothing,
    ) -> Option<Arc<GlyphMask>> {
        let style = MaskStyle {
            font,
            size,
            stroke: None,
            smoothing,
            turn: None,
        };
        self.glyphs().mask(&style, glyph, subpixel)
    }

    /// The masks and pictures of the glyphs of the fonts, for several
    /// threads at once.
    pub fn glyphs(&mut self) -> Glyphs<'_> {
        let (source, mac_rules) = (&self.source, self.mac_rules);
        self.image_fonts
            .get_mut()
            .unwrap_or_else(PoisonError::into_inner)
            .get_or_insert_with(|| ImageFonts::Later(source.again(), mac_rules));
        Glyphs::new(
            (&self.instances, &self.faces),
            &self.image_fonts,
            self.mac_rules,
            Caches {
                masks: &mut self.masks,
                pictures: &mut self.pictures,
                color_warned: &mut self.color_warned,
            },
        )
    }

    /// True if the glyphs of `font` are pictures
    /// ([`FontContext::color_glyph`]), which have no masks and no outlines.
    pub fn has_pictures(&self, font: FontId) -> bool {
        self.instance(font).is_some_and(Instance::has_pictures)
    }

    /// The picture of a glyph at a font size of `size` device pixels, for the
    /// emoji font of macOS. `None` for other fonts and for glyphs without a
    /// picture (a space).
    pub fn color_glyph(&mut self, font: FontId, glyph: GlyphId, size: f32) -> Option<ColorGlyph> {
        self.glyphs().color_glyph(font, glyph, size)
    }

    /// The unhinted outline of a glyph at `size` px, in the pen's space
    /// (y down, the origin on the baseline at the pen position), for text
    /// that is drawn as a path (SVG text). A synthetic oblique is applied;
    /// a synthetic bold is not. `None` for glyphs without an outline.
    pub fn glyph_outline(
        &self,
        font: FontId,
        glyph: GlyphId,
        size: f32,
    ) -> Option<Vec<OutlineSegment>> {
        let instance = self.instance(font)?;
        let face = instance.face.as_ref()?;
        let size = sanitize_size(size * instance.size_adjust());
        raster::outline(face, &instance.coords, glyph, size, instance.synthesis())
    }

    /// The columns, from the pen position, between which a glyph at `size` px has ink in a
    /// `band` of rows: from its top to its bottom, below the baseline. `None` without ink.
    pub fn ink_in_band(
        &self,
        font: FontId,
        glyph: GlyphId,
        size: f32,
        band: (f32, f32),
    ) -> Option<(f32, f32)> {
        let mut ink = self.ink.lock().unwrap_or_else(PoisonError::into_inner);
        ink.get((font, glyph, size), band, || {
            // A synthetic bold adds a stroke around the outline.
            let is_bold = self.instance(font)?.synthesis().bold;
            let around = if is_bold {
                size * raster::fake_bold_scale(size) / 2.0
            } else {
                0.0
            };
            let outline = self.glyph_outline(font, glyph, size)?;
            let (left, right) = columns_in_band(&outline, (band.0 - around, band.1 + around))?;
            Some((left - around, right + around))
        })
    }

    pub(crate) fn instance(&self, font: FontId) -> Option<&Instance> {
        self.instances.get(font.0 as usize)
    }

    /// The font of the system family `family` for `query`, if the family
    /// exists.
    pub(crate) fn family_font(
        &mut self,
        family: FamilyName<'_>,
        query: &FontQuery<'_>,
    ) -> Option<FontId> {
        let family = self.resolve_family(family)?;
        self.select_in_family(family, query)
    }

    /// The font of the default family for `query`, or the placeholder.
    pub(crate) fn default_font(&mut self, query: &FontQuery<'_>) -> FontId {
        if !self.default_family_resolved {
            self.default_family = self.source.default_family().map(|f| self.add_family(f));
            self.default_family_resolved = true;
        }
        if let Some(family) = self.default_family
            && let Some(font) = self.select_in_family(family, query)
        {
            return font;
        }
        self.placeholder_font()
    }

    /// The placeholder font: no glyphs, made-up metrics.
    pub(crate) fn placeholder_font(&mut self) -> FontId {
        self.intern(InstanceKey {
            face: None,
            synthesis: Synthesis::default(),
            variations: Variations::default(),
        })
    }

    /// The font for face `face` with `synthesis` and `variations`.
    pub(crate) fn intern_face(
        &mut self,
        face: usize,
        synthesis: Synthesis,
        variations: Variations,
    ) -> FontId {
        self.intern(InstanceKey {
            face: Some(face),
            synthesis,
            variations,
        })
    }

    /// Adds a face that no font source knows (a web font face) and returns
    /// its index.
    pub(crate) fn push_face(&mut self, face: Face) -> usize {
        self.faces.push(face);
        self.faces.len() - 1
    }

    /// Drops the data of a face that is no longer used (a web font face
    /// of a previous document). Its fonts become placeholder fonts, so
    /// that their [`FontId`]s stay valid.
    pub(crate) fn unload_face(&mut self, face: usize) {
        if let Some(entry) = self.faces.get_mut(face) {
            entry.state = FaceState::Failed;
            entry.desc.data = None;
        }
        for instance in &mut self.instances {
            if instance.key.face == Some(face) {
                instance.face = None;
                instance.coords.clear();
                instance.variation = None;
                instance.plans.clear();
            }
        }
    }

    /// A font for `c` from system fallback, with Chromium's synthesis rules
    /// for fallback fonts. `language` comes from [`fallback_language`], `base`
    /// from [`FontContext::fallback_base`].
    pub(crate) fn fallback_font(
        &mut self,
        c: char,
        (language, base): (&str, Option<usize>),
        query: &FontQuery<'_>,
    ) -> Option<FontId> {
        let cached = self
            .fallback
            .get(&base)
            .and_then(|m| m.get(language))
            .and_then(|m| m.get(&c));
        let face = if let Some(face) = cached {
            *face
        } else {
            let face = self.find_fallback_face(c, language, base);
            self.fallback
                .entry(base)
                .or_default()
                .entry(language.to_owned())
                .or_default()
                .insert(c, face);
            face
        }?;
        let desc = &self.faces[face].desc;
        let face_style = desc.style;
        let static_weight = desc.weight.map_or(400.0, |w| w.0);
        let system_bold = desc.system_bold;
        let (weight, wght) = self.instance_weight(face, query.clamped_weight(), static_weight);
        let synthesis = Synthesis {
            bold: matching::synthesize_bold_fallback(
                query.clamped_weight(),
                weight,
                system_bold.map(|bold| bold || wght.is_some()),
            ),
            oblique: matching::synthesize_oblique(query.style, face_style),
        };
        let custom = self.intern_variation_set(query.variations);
        let opsz = self.optical_size(face, query);
        Some(self.intern(InstanceKey {
            face: Some(face),
            synthesis,
            variations: Variations {
                wght,
                opsz,
                custom,
                ..Variations::default()
            },
        }))
    }

    /// The id of the fallback order of a text with the first font `primary`.
    /// `None` without the rules of macOS: the order is then the same for all
    /// text.
    pub(crate) fn fallback_base(
        &mut self,
        primary: FontId,
        query: &FontQuery<'_>,
    ) -> Option<usize> {
        if !self.mac_rules {
            return None;
        }
        if let Some(&known) = self.fallback_base_ids.get(&primary) {
            return known;
        }
        let id = self.new_fallback_base(primary, query).map(|base| {
            let known = self.fallback_bases.iter().position(|b| *b == base);
            known.unwrap_or_else(|| {
                self.fallback_bases.push(base);
                self.fallback_bases.len() - 1
            })
        });
        self.fallback_base_ids.insert(primary, id);
        id
    }

    fn new_fallback_base(&self, primary: FontId, query: &FontQuery<'_>) -> Option<FallbackBase> {
        let instance = self.instance(primary)?;
        let id = instance.key.face?;
        let face = instance.face.as_ref()?;
        let desc = &self.faces.get(id)?.desc;
        let key = (desc.path.clone(), desc.index);
        let bold = face.wght.is_some() && query.clamped_weight() >= 600.0;
        if self.face_ids.get(&key) == Some(&id) {
            return Some(FallbackBase::Installed {
                path: key.0,
                index: key.1,
                bold,
            });
        }
        Some(FallbackBase::Web {
            class: DesignClass::of(&face.font()?),
            bold: bold || face.wght.is_none() && face.weight >= 600.0,
        })
    }

    /// Asks the source for fallback faces for `c`, in its order, until one
    /// loads and has a glyph for `c`. The source and the loaded face can
    /// disagree about coverage, and a face file can fail to parse; then the
    /// search continues with the next candidate.
    fn find_fallback_face(
        &mut self,
        c: char,
        language: &str,
        base: Option<usize>,
    ) -> Option<usize> {
        let base = base.and_then(|id| self.fallback_bases.get(id).cloned());
        let mut from = 0;
        while let Some((position, desc)) =
            self.source
                .fallback_face_for(c, language, base.as_ref(), from)
        {
            let face = self.add_face(desc);
            if self.load(face).is_some_and(|f| f.covers(c)) {
                return Some(face);
            }
            // `max` guarantees progress even if a source ignores `from`.
            from = position.max(from) + 1;
        }
        None
    }

    fn resolve_family(&mut self, family: FamilyName<'_>) -> Option<usize> {
        // The style crate keeps this name on macOS, where it is no family. The
        // fonts of a directory give the same layout as on the other systems.
        let family = match family {
            FamilyName::Named(name)
                if cfg!(target_os = "macos")
                    && !self.mac_rules
                    && name.eq_ignore_ascii_case("-apple-system") =>
            {
                FamilyName::Generic(GenericFamily::SystemUi)
            }
            _ => family,
        };
        match family {
            FamilyName::Named(name) => {
                let name = name.trim();
                let key = name.to_ascii_lowercase();
                if let Some(result) = self.named.get(&key) {
                    return *result;
                }
                let result = self.source.named_family(name).map(|f| self.add_family(f));
                self.named.insert(key, result);
                result
            }
            FamilyName::Generic(generic) => {
                if let Some(result) = self.generic.get(&generic) {
                    return *result;
                }
                let result = self
                    .source
                    .generic_family(generic)
                    .map(|f| self.add_family(f));
                self.generic.insert(generic, result);
                result
            }
        }
    }

    fn add_family(&mut self, desc: FamilyDesc) -> usize {
        let key = desc.name.to_ascii_lowercase();
        if let Some(&family) = self.family_ids.get(&key) {
            return family;
        }
        let faces = desc.faces.into_iter().map(|f| self.add_face(f)).collect();
        self.families.push(Family {
            faces,
            sized: false,
        });
        let family = self.families.len() - 1;
        self.family_ids.insert(key, family);
        family
    }

    fn add_face(&mut self, desc: FaceDesc) -> usize {
        let key = (desc.path.clone(), desc.index);
        if let Some(&face) = self.face_ids.get(&key) {
            return face;
        }
        self.faces.push(Face {
            desc,
            state: FaceState::Unloaded,
        });
        let face = self.faces.len() - 1;
        self.face_ids.insert(key, face);
        face
    }

    /// Parses a face on first use. Returns `None` if it cannot be loaded.
    fn load(&mut self, face: usize) -> Option<Arc<LoadedFace>> {
        let entry = &mut self.faces[face];
        match &entry.state {
            FaceState::Loaded(loaded) => return Some(loaded.clone()),
            FaceState::Failed => return None,
            FaceState::Unloaded => {}
        }
        let desc = &entry.desc;
        // Only the system's emoji font: its rules of sizes are not those of
        // other fonts with bitmaps, which can also have outlines.
        let emoji_font = desc
            .path
            .file_name()
            .is_some_and(|name| name == "Apple Color Emoji.ttc");
        let bitmaps = if cfg!(target_os = "macos") && desc.data.is_none() && emoji_font {
            ColorBitmaps::open(&desc.path, desc.index)
        } else {
            None
        };
        let result = match (bitmaps, &desc.data) {
            (Some((data, bitmaps)), _) => {
                LoadedFace::new(&desc.path, &data, 0).map(|mut loaded| {
                    loaded.bitmaps = Some(bitmaps);
                    loaded
                })
            }
            (None, Some(data)) => LoadedFace::new(&desc.path, data, desc.index),
            (None, None) => face::read_font_file(&desc.path)
                .and_then(|data| LoadedFace::new(&desc.path, &data, desc.index)),
        };
        // The parsed face keeps its own reference to the data.
        entry.desc.data = None;
        match result {
            Ok(mut loaded) => {
                loaded.adaptation = loaded
                    .font()
                    .and_then(|font| SizeAdaptation::of_installed_font(&font));
                let loaded = Arc::new(loaded);
                entry.state = FaceState::Loaded(loaded.clone());
                Some(loaded)
            }
            Err(e) => {
                log::warn!("{e}");
                entry.state = FaceState::Failed;
                None
            }
        }
    }

    /// The weight range of a face for matching. Loads the face if the source
    /// did not know the weight. `None` if the face cannot be used.
    fn weight_range(&mut self, face: usize) -> Option<(f32, f32)> {
        if let FaceState::Loaded(loaded) = &self.faces[face].state
            && let Some(axis) = loaded.wght
        {
            return Some((axis.min, axis.max));
        }
        if matches!(self.faces[face].state, FaceState::Failed) {
            return None;
        }
        if let Some(range) = self.faces[face].desc.weight {
            return Some(range);
        }
        let loaded = self.load(face)?;
        Some(
            loaded
                .wght
                .map_or((loaded.weight, loaded.weight), |a| (a.min, a.max)),
        )
    }

    /// Selects a face of `family` by CSS matching and returns its font.
    fn select_in_family(&mut self, family: usize, query: &FontQuery<'_>) -> Option<FontId> {
        let desired = Desired {
            weight: query.clamped_weight(),
            stretch: query.clamped_stretch(),
            style: query.style,
        };
        let custom = self.intern_variation_set(query.variations);
        let optical_size = query
            .size
            .and_then(system_ui::optical_size)
            .map(f32::to_bits);
        let mut key = SelectionKey {
            family,
            weight: desired.weight.to_bits(),
            style: desired.style,
            stretch: query.stretch.to_bits(),
            custom,
            optical_size: optical_size.filter(|_| self.families[family].sized),
        };
        if let Some(font) = self.selections.get(&key) {
            return Some(*font);
        }
        // Faces that fail to load drop out and matching runs again.
        loop {
            let faces = self.families[family].faces.clone();
            let mut usable = Vec::with_capacity(faces.len());
            let mut candidates = Vec::with_capacity(faces.len());
            for face in faces {
                if let Some(weight) = self.weight_range(face) {
                    let desc = &self.faces[face].desc;
                    usable.push(face);
                    candidates.push(Candidate {
                        weight,
                        stretch: (desc.stretch, desc.stretch),
                        style: desc.style,
                    });
                }
            }
            let face = usable[matching::best_match(&candidates, desired)?];
            let Some(loaded) = self.load(face) else {
                continue;
            };
            if loaded.adaptation.is_some() {
                self.families[family].sized = true;
                key.optical_size = optical_size;
            }
            let static_weight = self.faces[face].desc.weight.map_or(loaded.weight, |w| w.0);
            let (weight, wght) = self.instance_weight(face, desired.weight, static_weight);
            let synthesis = Synthesis {
                bold: matching::synthesize_bold(
                    desired.weight,
                    weight,
                    // A font with a weight axis is not emboldened, however far the axis goes.
                    (self.faces[face].desc.system_bold).map(|bold| bold || wght.is_some()),
                ),
                oblique: matching::synthesize_oblique(desired.style, self.faces[face].desc.style),
            };
            let opsz = self.optical_size(face, query);
            // The system font has a width axis; `font-stretch` is its value
            // (measured in Chrome 159: also below 50 %).
            let wdth = loaded
                .adaptation
                .as_ref()
                .and(loaded.wdth)
                .filter(|_| query.stretch.is_finite() && query.stretch != 100.0)
                .map(|axis| query.stretch.clamp(axis.min, axis.max).to_bits());
            let font = self.intern(InstanceKey {
                face: Some(face),
                synthesis,
                variations: Variations {
                    wght,
                    wdth,
                    opsz,
                    custom,
                    ..Variations::default()
                },
            });
            self.selections.insert(key, font);
            return Some(font);
        }
    }

    /// The `opsz` variation value of a loaded face for the size of `query`,
    /// if the face changes with the size.
    pub(crate) fn optical_size(&self, face: usize, query: &FontQuery<'_>) -> Option<u32> {
        let FaceState::Loaded(loaded) = &self.faces[face].state else {
            return None;
        };
        let size = query.size.and_then(system_ui::optical_size)?;
        let opsz = loaded.adaptation.as_ref()?.opsz(size)?;
        Some(opsz.to_bits())
    }

    /// The effective weight of a face for a desired weight, and the `wght`
    /// variation value if the face is variable.
    fn instance_weight(&self, face: usize, desired: f32, static_weight: f32) -> (f32, Option<u32>) {
        match &self.faces[face].state {
            FaceState::Loaded(loaded) => match loaded.wght {
                Some(axis) => {
                    let weight = desired.clamp(axis.min, axis.max);
                    (weight, Some(weight.to_bits()))
                }
                None => (static_weight, None),
            },
            _ => (static_weight, None),
        }
    }

    /// The id of a `font-variation-settings` list, 0 for the empty list.
    /// Non-finite values are dropped. Beyond [`MAX_VARIATION_SETS`] lists,
    /// the list is ignored.
    pub(crate) fn intern_variation_set(&mut self, settings: &[([u8; 4], f32)]) -> u32 {
        let key: Vec<([u8; 4], u32)> = settings
            .iter()
            .filter(|(_, value)| value.is_finite())
            .map(|&(tag, value)| (tag, value.to_bits()))
            .collect();
        if key.is_empty() {
            return 0;
        }
        if let Some(&id) = self.variation_set_ids.get(&key) {
            return id;
        }
        if self.variation_sets.len() >= MAX_VARIATION_SETS {
            log::warn!("more than {MAX_VARIATION_SETS} font-variation-settings lists; ignoring");
            return 0;
        }
        self.variation_sets.push(
            key.iter()
                .map(|&(tag, bits)| (tag, f32::from_bits(bits)))
                .collect(),
        );
        let id = u32::try_from(self.variation_sets.len()).unwrap_or(u32::MAX);
        self.variation_set_ids.insert(key, id);
        id
    }

    /// The axis settings of a font, in the order of CSS Fonts 4 §7: the
    /// axes that font matching sets, the `@font-face` descriptor, then the
    /// `font-variation-settings` property. A later value for a tag wins.
    fn variation_settings(&self, key: &InstanceKey, face: Option<&LoadedFace>) -> Vec<(Tag, f32)> {
        let mut settings = key.variations.settings();
        if let Some(face) = face {
            for &(tag, value) in face.variation_settings.iter() {
                merge_setting(&mut settings, tag, value);
            }
        }
        let custom = (key.variations.custom as usize)
            .checked_sub(1)
            .and_then(|i| self.variation_sets.get(i));
        for &(tag, value) in custom.into_iter().flatten() {
            merge_setting(&mut settings, tag, value);
        }
        settings
    }

    /// Returns the font for `key`, creating it on first use.
    fn intern(&mut self, key: InstanceKey) -> FontId {
        if let Some(&font) = self.instance_ids.get(&key) {
            return font;
        }
        let face = key.face.and_then(|f| match &self.faces[f].state {
            FaceState::Loaded(loaded) => Some(loaded.clone()),
            _ => None,
        });
        let mut instance = Instance {
            key,
            face,
            coords: Vec::new(),
            variation: None,
            plans: Vec::new(),
        };
        let settings = self.variation_settings(&key, instance.face.as_deref());
        if let Some(face) = &instance.face
            && !settings.is_empty()
            && let Some(font) = face.font()
        {
            let location = font.axes().location(settings);
            instance.coords = location.coords().to_vec();
            instance.variation = Some(ShaperInstance::from_coords(
                &font,
                instance.coords.iter().copied(),
            ));
        }
        let font = FontId(self.instances.len() as u32);
        self.instances.push(instance);
        self.instance_ids.insert(key, font);
        font
    }
}

#[cfg(target_os = "macos")]
fn system_source() -> Box<dyn FontSource> {
    Box::new(crate::source::coretext::CoreTextSource::default())
}

#[cfg(not(target_os = "macos"))]
fn system_source() -> Box<dyn FontSource> {
    #[cfg(all(unix, not(any(target_vendor = "apple", target_os = "android"))))]
    {
        if let Some(source) = crate::source::fontconfig::FontconfigSource::new() {
            return Box::new(source);
        }
        log::warn!("fontconfig is not available; no system fonts");
    }
    Box::new(EmptySource)
}

/// Font sizes must be finite and positive; others become 0. Sizes above
/// 16384 px become 16384 px.
pub(crate) fn sanitize_size(size: f32) -> f32 {
    if size.is_finite() && size > 0.0 {
        size.min(16384.0)
    } else {
        0.0
    }
}

/// The language for system fallback: the query's language in lowercase with
/// `-` as separator, as fontconfig expects, or the default.
pub(crate) fn fallback_language(query: &FontQuery<'_>) -> String {
    query.language.map_or_else(
        || DEFAULT_LANGUAGE.to_owned(),
        |language| language.trim().replace('_', "-").to_ascii_lowercase(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn context_is_send() {
        fn assert_send<T: Send>() {}
        assert_send::<FontContext>();
    }

    #[test]
    fn language_normalization() {
        let mut query = FontQuery::new(&[]);
        assert_eq!(fallback_language(&query), "en-us");
        query.language = Some("en_US");
        assert_eq!(fallback_language(&query), "en-us");
        query.language = Some(" sr-Latn ");
        assert_eq!(fallback_language(&query), "sr-latn");
    }

    #[test]
    fn empty_context_returns_placeholder() {
        let mut ctx = FontContext::with_source(Box::new(EmptySource));
        let families = [FamilyName::Generic(GenericFamily::SansSerif)];
        let font = ctx.select(&FontQuery::new(&families));
        assert!(ctx.font_info(font).is_none());
        let metrics = ctx.metrics(font, 10.0);
        assert!(metrics.ascent > 0.0);
        assert!(ctx.glyph_mask(font, GlyphId(1), 10.0, 0).is_none());
    }
}
