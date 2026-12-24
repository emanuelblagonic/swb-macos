//! The font-relative units `ex` and `ch` (ADR 0053).
//!
//! <https://www.w3.org/TR/css-values-4/#font-relative-lengths>: `ex` is the
//! x-height and `ch` the advance of "0" in the element's first available
//! font. The style crate has no fonts, and the cascade runs where no font
//! context is at hand, so the measures come through a table that the engine
//! fills, like the sizes of query containers (ADR 0038):
//!
//! - [`FontUnits`] holds the measures ([`FontUnitRatios`], fractions of the
//!   font size) of the fonts that the engine measured, by [`FontUnitKey`]
//!   (the font properties that select a font).
//! - The cascade of an element sets the font of the element in a thread
//!   local scope ([`enter`], [`set_font`]) and a conversion of `ex` or `ch`
//!   to px reads the scope ([`current_ratios`]). A font that is not measured
//!   yet gives 0.5em, as the specification allows when a font has no
//!   measure, and goes to the table's list of pending fonts.
//! - After a style pass, the engine measures the pending fonts
//!   ([`FontUnits::take_pending`], [`FontUnits::set`]) and computes the
//!   styles again if a measure differs from what the styles used. When the
//!   faces of the document's web fonts change, [`FontUnits::invalidate`]
//!   makes the engine measure the fonts that styles used again.
//!
//! Elements that do not use the units pay for a comparison of the font
//! properties with those of the last element ([`set_font`]).

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use crate::ComputedStyle;
use crate::values::{FontFamily, FontStyle, GenericFamily};

/// The font properties that select the font whose `ex` and `ch` a length
/// uses: the family list, the weight, the style and the stretch.
#[derive(Clone, Debug)]
pub struct FontUnitKey {
    /// The `font-family` list.
    pub families: Arc<[FontFamily]>,
    /// The `font-weight` value.
    pub weight: f32,
    /// The `font-style` value.
    pub style: FontStyle,
    /// The `font-stretch` value, in percent.
    pub stretch: f32,
    /// True for a family list with the system font on macOS: its measures
    /// depend on the font size ([`FontUnitMeasure`]). The size is not part of
    /// the key, so that a document measures each font once.
    pub sized: bool,
}

/// True if the measures of the first font of a list depend on the font size.
fn has_sized_font(families: &[FontFamily]) -> bool {
    cfg!(target_os = "macos")
        && families.iter().any(|family| match family {
            FontFamily::Generic(generic) => *generic == GenericFamily::SystemUi,
            FontFamily::Named(name) => name.eq_ignore_ascii_case("BlinkMacSystemFont"),
        })
}

impl FontUnitKey {
    fn of(style: &ComputedStyle) -> Self {
        FontUnitKey {
            families: Arc::clone(&style.font_family),
            weight: style.font_weight,
            style: style.font_style,
            stretch: style.font_stretch,
            sized: has_sized_font(&style.font_family),
        }
    }

    /// True if `style` selects the same font as this key (cheap: the
    /// family lists are the same allocation for inherited values).
    fn is_font_of(&self, style: &ComputedStyle) -> bool {
        (Arc::ptr_eq(&self.families, &style.font_family) || self.families == style.font_family)
            && self.weight.to_bits() == style.font_weight.to_bits()
            && self.style == style.font_style
            && self.stretch.to_bits() == style.font_stretch.to_bits()
    }
}

impl PartialEq for FontUnitKey {
    fn eq(&self, other: &Self) -> bool {
        self.families == other.families
            && self.weight.to_bits() == other.weight.to_bits()
            && self.style == other.style
            && self.stretch.to_bits() == other.stretch.to_bits()
            && self.sized == other.sized
    }
}

impl Eq for FontUnitKey {}

impl std::hash::Hash for FontUnitKey {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.families.hash(state);
        self.weight.to_bits().hash(state);
        self.style.hash(state);
        self.stretch.to_bits().hash(state);
        self.sized.hash(state);
    }
}

/// `ex` and `ch` of a font as fractions of the font size.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FontUnitRatios {
    /// The x-height in em.
    pub ex: f32,
    /// The advance of "0" in em.
    pub ch: f32,
}

impl FontUnitRatios {
    /// What a font that is not measured (yet), or that has no measure,
    /// gives: 0.5em for both.
    pub const FALLBACK: FontUnitRatios = FontUnitRatios { ex: 0.5, ch: 0.5 };
}

/// The font sizes in px at which a font with a size ([`FontUnitKey::sized`]) is
/// measured. Between them the measures of the system font of macOS are linear,
/// below and above them constant (its axis `opsz`, measured on macOS 26 in five
/// styles with steps of half a px).
pub const FONT_UNIT_SIZES: [f32; 4] = [17.0, 19.0, 24.0, 28.0];

/// The measures of a font at each size of [`FONT_UNIT_SIZES`]. All are equal for
/// a font that does not change with the size.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FontUnitMeasure(pub [FontUnitRatios; FONT_UNIT_SIZES.len()]);

impl From<FontUnitRatios> for FontUnitMeasure {
    fn from(ratios: FontUnitRatios) -> Self {
        FontUnitMeasure([ratios; FONT_UNIT_SIZES.len()])
    }
}

impl FontUnitMeasure {
    /// The ratios at `size` px.
    fn at(&self, size: f32) -> FontUnitRatios {
        let mut below = (FONT_UNIT_SIZES[0], self.0[0]);
        for (at, ratios) in FONT_UNIT_SIZES.into_iter().zip(self.0) {
            if size < at && at > below.0 {
                let part = ((size - below.0) / (at - below.0)).max(0.0);
                let mix = |a: f32, b: f32| if a == b { a } else { a + (b - a) * part };
                return FontUnitRatios {
                    ex: mix(below.1.ex, ratios.ex),
                    ch: mix(below.1.ch, ratios.ch),
                };
            }
            below = (at, ratios);
        }
        below.1
    }
}

#[derive(Default)]
struct Inner {
    /// The measured fonts.
    measured: HashMap<FontUnitKey, FontUnitMeasure>,
    /// The fonts that styles used since the table was made.
    used: HashSet<FontUnitKey>,
    /// The used fonts that the engine has to measure.
    pending: Vec<FontUnitKey>,
    /// The faces of web fonts changed since the engine measured: every used
    /// font has to be measured again ([`FontUnits::invalidate`]).
    stale: bool,
}

/// The measures of the fonts for `ex` and `ch`, shared by the cascade and
/// the engine (see the module comment). Clones share the table.
#[derive(Clone, Default)]
pub struct FontUnits {
    inner: Arc<Mutex<Inner>>,
}

impl std::fmt::Debug for FontUnits {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let inner = self.lock();
        f.debug_struct("FontUnits")
            .field("measured", &inner.measured.len())
            .field("used", &inner.used.len())
            .field("pending", &inner.pending.len())
            .finish()
    }
}

/// Two handles are equal if they are the same table.
impl PartialEq for FontUnits {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.inner, &other.inner)
    }
}

impl FontUnits {
    /// An empty table: every font gives the fallback.
    pub fn new() -> Self {
        FontUnits::default()
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The measure of `key` at `size` px, for a conversion of a length. A font that is
    /// not measured yet gives the fallback and becomes pending.
    fn ratios(&self, key: &FontUnitKey, size: f32) -> FontUnitRatios {
        let mut inner = self.lock();
        let found = inner.measured.get(key).copied();
        if !inner.used.contains(key) {
            inner.used.insert(key.clone());
            if found.is_none() {
                inner.pending.push(key.clone());
            }
        }
        found.map_or(FontUnitRatios::FALLBACK, |measure| measure.at(size))
    }

    /// Takes the fonts that styles used and that the engine has to
    /// measure: the fonts that were not measured, and after
    /// [`FontUnits::invalidate`] all used fonts.
    pub fn take_pending(&self) -> Vec<FontUnitKey> {
        let mut inner = self.lock();
        let mut out = std::mem::take(&mut inner.pending);
        if std::mem::take(&mut inner.stale) {
            let seen: HashSet<FontUnitKey> = out.iter().cloned().collect();
            out.extend(inner.used.iter().filter(|k| !seen.contains(*k)).cloned());
        }
        out
    }

    /// Records the measure of a font. True if it differs from what styles
    /// used until now (the measure before, or the fallback): the styles are
    /// out of date.
    pub fn set(&self, key: FontUnitKey, measure: impl Into<FontUnitMeasure>) -> bool {
        let measure = measure.into();
        let mut inner = self.lock();
        let before = inner
            .measured
            .insert(key, measure)
            .unwrap_or(FontUnitRatios::FALLBACK.into());
        before != measure
    }

    /// The fonts that a face of a web font can change (a face loaded or
    /// failed, the faces changed): the engine measures the fonts that
    /// styles used again, with its next [`FontUnits::take_pending`]. Cheap,
    /// so that a page with thousands of faces can call it for each one.
    pub fn invalidate(&self) {
        let mut inner = self.lock();
        inner.stale = !inner.used.is_empty();
    }
}

/// The scope of a style pass: the table, and the font of the element that
/// the cascade computes.
struct Scope {
    units: FontUnits,
    font: Option<FontUnitKey>,
    /// The font size of that element in px.
    size: f32,
}

thread_local! {
    static SCOPE: RefCell<Option<Scope>> = const { RefCell::new(None) };
}

/// Restores the scope that was current before [`enter`].
pub(crate) struct ScopeGuard {
    previous: Option<Scope>,
}

impl Drop for ScopeGuard {
    fn drop(&mut self) {
        let previous = self.previous.take();
        SCOPE.with(|scope| *scope.borrow_mut() = previous);
    }
}

/// Makes `units` the table that conversions of `ex` and `ch` read, until
/// the guard drops.
pub(crate) fn enter(units: &FontUnits) -> ScopeGuard {
    let new = Scope {
        units: units.clone(),
        font: None,
        size: 0.0,
    };
    let previous = SCOPE.with(|scope| scope.borrow_mut().replace(new));
    ScopeGuard { previous }
}

/// Sets the font that conversions use to the font of `style`. Free when
/// `style` has the same font as the last call.
pub(crate) fn set_font(style: &ComputedStyle) {
    SCOPE.with(|scope| {
        if let Some(scope) = scope.borrow_mut().as_mut() {
            scope.size = style.font_size;
            if !scope.font.as_ref().is_some_and(|key| key.is_font_of(style)) {
                scope.font = Some(FontUnitKey::of(style));
            }
        }
    });
}

/// The measures of the current font; the fallback without a scope or font.
pub(crate) fn current_ratios() -> FontUnitRatios {
    SCOPE.with(|scope| {
        let scope = scope.borrow();
        match scope.as_ref() {
            Some(Scope {
                units,
                font: Some(key),
                size,
            }) => units.ratios(key, *size),
            _ => FontUnitRatios::FALLBACK,
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(name: &str) -> FontUnitKey {
        FontUnitKey {
            families: Arc::from([FontFamily::Named(name.into())]),
            weight: 400.0,
            style: FontStyle::Normal,
            stretch: 100.0,
            sized: false,
        }
    }

    #[test]
    fn an_unmeasured_font_gives_the_fallback_and_becomes_pending() {
        let units = FontUnits::new();
        assert_eq!(units.ratios(&key("A"), 16.0), FontUnitRatios::FALLBACK);
        assert_eq!(units.ratios(&key("A"), 16.0), FontUnitRatios::FALLBACK);
        assert_eq!(units.take_pending(), vec![key("A")]);
        assert_eq!(units.take_pending().len(), 0);
    }

    #[test]
    fn set_tells_whether_the_styles_are_out_of_date() {
        let units = FontUnits::new();
        units.ratios(&key("A"), 16.0);
        units.take_pending();
        let measured = FontUnitRatios { ex: 0.45, ch: 0.53 };
        assert!(units.set(key("A"), measured));
        assert_eq!(units.ratios(&key("A"), 16.0), measured);
        assert!(!units.set(key("A"), measured));
        // The same as the fallback: the styles are right.
        assert!(!units.set(key("B"), FontUnitRatios::FALLBACK));
    }

    #[test]
    fn measures_are_linear_between_the_sizes() {
        let ratios = |ch| FontUnitRatios { ex: 0.5, ch };
        let measure = FontUnitMeasure([ratios(0.8), ratios(0.7), ratios(0.6), ratios(0.6)]);
        for (size, ch) in [
            (f32::NAN, 0.6),
            (-5.0, 0.8),
            (0.0, 0.8),
            (17.0, 0.8),
            (18.0, 0.75),
            (19.0, 0.7),
            (21.5, 0.65),
            (24.0, 0.6),
            (1e30, 0.6),
        ] {
            assert!((measure.at(size).ch - ch).abs() < 1e-6, "{size}");
            assert_eq!(measure.at(size).ex, 0.5);
        }
    }

    #[test]
    fn invalidate_makes_the_used_fonts_pending_again() {
        let units = FontUnits::new();
        // No style used a font: nothing to measure again.
        units.invalidate();
        assert_eq!(units.take_pending().len(), 0);
        units.ratios(&key("A"), 16.0);
        units.take_pending();
        units.set(key("A"), FontUnitRatios { ex: 0.4, ch: 0.5 });
        units.invalidate();
        units.invalidate();
        assert_eq!(units.take_pending(), vec![key("A")]);
        assert_eq!(units.take_pending().len(), 0);
        // The old measure stays until the new one arrives.
        assert_eq!(units.ratios(&key("A"), 16.0).ex, 0.4);
    }

    #[test]
    fn keys_compare_all_font_properties() {
        let a = key("A");
        let mut b = key("A");
        assert_eq!(a, b);
        b.weight = 700.0;
        assert_ne!(a, b);
        let mut c = key("A");
        c.style = FontStyle::Italic;
        assert_ne!(a, c);
        let mut d = key("A");
        d.stretch = 75.0;
        assert_ne!(a, d);
    }

    #[test]
    fn the_scope_is_restored() {
        let outer = FontUnits::new();
        let inner = FontUnits::new();
        let style = ComputedStyle::initial();
        let _outer = enter(&outer);
        set_font(&style);
        {
            let _inner = enter(&inner);
            set_font(&style);
            current_ratios();
        }
        assert_eq!(inner.take_pending().len(), 1);
        assert_eq!(outer.take_pending().len(), 0);
        // The outer scope is current again, with its font.
        current_ratios();
        assert_eq!(outer.take_pending().len(), 1);
    }
}
