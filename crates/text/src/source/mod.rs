//! Font sources: where fonts come from and how family names resolve.
//!
//! [`FontContext`](crate::FontContext) asks a source for families and
//! fallback faces, and does CSS matching within a family itself. There are
//! four sources:
//!
//! - [`directory::DirectorySource`]: the fonts of one directory with an
//!   explicit family map. Deterministic; used by tests.
//! - `fontconfig::FontconfigSource`: the system fonts through fontconfig, as
//!   Chromium does it on Linux.
//! - `coretext::CoreTextSource`: the system fonts of macOS through Core Text.
//! - [`EmptySource`]: no fonts, for platforms without a backend.

#[cfg(target_os = "macos")]
pub(crate) mod coretext;
pub(crate) mod directory;
#[cfg(all(unix, not(any(target_vendor = "apple", target_os = "android"))))]
pub(crate) mod fontconfig;

use std::path::PathBuf;

use skrifa::FontRef;
use skrifa::raw::TableProvider;

use crate::face::{FaceDesc, FamilyDesc};
use crate::query::GenericFamily;

/// The font that a fallback order belongs to: the first font of a text.
/// `bold` asks for the bold order.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) enum FallbackBase {
    /// A face of an installed file. `bold` is only for a variable font, which
    /// has one face for all weights.
    Installed {
        path: PathBuf,
        index: u32,
        bold: bool,
    },
    /// A web font: only its class counts.
    Web { class: DesignClass, bold: bool },
}

/// The classes of fonts with fallback orders of their own.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) enum DesignClass {
    Serif,
    SansSerif,
    Monospace,
}

impl DesignClass {
    /// The class of a font, as Chrome 159 on macOS sees it (measured with web
    /// fonts): `isFixedPitch` of the `post` table, then the family class of
    /// the `OS/2` table; the PANOSE numbers do not count.
    pub(crate) fn of(font: &FontRef<'_>) -> Self {
        if font.post().is_ok_and(|post| post.is_fixed_pitch() != 0) {
            return DesignClass::Monospace;
        }
        let class = font.os2().map_or(0, |os2| os2.s_family_class()) >> 8;
        // <https://learn.microsoft.com/en-us/typography/opentype/spec/ibmfc>
        if matches!(class, 1..=5 | 7) {
            DesignClass::Serif
        } else {
            DesignClass::SansSerif
        }
    }
}

/// A provider of font families and fallback faces.
pub(crate) trait FontSource: Send {
    /// Resolves a family name from a CSS `font-family` list. Returns `None`
    /// if the family does not exist, so that the next family in the list is
    /// tried.
    fn named_family(&mut self, name: &str) -> Option<FamilyDesc>;

    /// Resolves a generic family.
    fn generic_family(&mut self, generic: GenericFamily) -> Option<FamilyDesc>;

    /// The family to use when no family of a query exists.
    fn default_family(&mut self) -> Option<FamilyDesc>;

    /// A face with a glyph for `c`, for characters that the requested
    /// families do not cover. `language` is a lowercase BCP 47 tag.
    ///
    /// Each source has a fixed order of fallback candidates. This returns
    /// the first candidate at position `from` or later that has a glyph for
    /// `c`, with its position. If the caller cannot use the face, it calls
    /// again with `from` set to that position plus one.
    fn fallback_face(&mut self, c: char, language: &str, from: usize) -> Option<(usize, FaceDesc)>;

    /// [`FontSource::fallback_face`] for text whose first font is `base`. A
    /// source whose order depends on that font (Core Text) implements this;
    /// the others ignore `base`.
    fn fallback_face_for(
        &mut self,
        c: char,
        language: &str,
        _base: Option<&FallbackBase>,
        from: usize,
    ) -> Option<(usize, FaceDesc)> {
        self.fallback_face(c, language, from)
    }

    /// The installed face for a `local()` source: the first face whose
    /// full name or PostScript name equals `name` without regard to ASCII
    /// case and spaces (see
    /// [`FontContext::web_font_local`](crate::FontContext::web_font_local)).
    fn local_face(&mut self, name: &str) -> Option<FaceDesc>;

    /// Makes a new source of the same fonts.
    fn again(&self) -> LaterSource;
}

/// Makes a source when it is needed: some take long to start.
pub(crate) type LaterSource = Box<dyn FnOnce() -> Box<dyn FontSource> + Send>;

/// A source without fonts.
pub(crate) struct EmptySource;

impl FontSource for EmptySource {
    fn named_family(&mut self, _name: &str) -> Option<FamilyDesc> {
        None
    }

    fn generic_family(&mut self, _generic: GenericFamily) -> Option<FamilyDesc> {
        None
    }

    fn default_family(&mut self) -> Option<FamilyDesc> {
        None
    }

    fn fallback_face(
        &mut self,
        _c: char,
        _language: &str,
        _from: usize,
    ) -> Option<(usize, FaceDesc)> {
        None
    }

    fn local_face(&mut self, _name: &str) -> Option<FaceDesc> {
        None
    }

    fn again(&self) -> LaterSource {
        Box::new(|| Box::new(EmptySource))
    }
}
