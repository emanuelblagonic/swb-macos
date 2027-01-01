//! System fonts on macOS through Core Text.
//!
//! Core Text answers the questions about the system: the font files of a
//! family, the system font, the fallback order for a language, the
//! installed fonts. The faces themselves are described from the tables of
//! their files, as in the other sources, so weights, styles and names mean
//! the same on every platform. Nothing here keeps a Core Text object.
//!
//! Names from a page never go to Core Text directly: for the name of a font
//! that macOS offers but has not installed, it asks the user to download the
//! font and blocks until the answer. So every name is looked up in the lists
//! of installed names first ([`CoreTextSource::installed_name`]).
//!
//! macOS also has fonts that work but are in none of its lists: Times and
//! Courier, Iowan Old Style, the Noto fonts of rare scripts. Their names come
//! from the files in [`SYSTEM_FONT_DIRS`].
//!
//! The rules follow Chrome 159 on macOS 26, measured as a black box (text
//! widths of a page in headless Chrome; ADR 0006, "Update (2026-12-22)"):
//!
//! - A named family: the installed family of that name, without regard to
//!   case, also under a localized name; else the single face with that
//!   PostScript name (`Helvetica-Bold`). Names that start with `.` (the
//!   system's hidden fonts) do not exist. `BlinkMacSystemFont` is the system
//!   font, `-apple-system` is not. (Through swb's style crate,
//!   `BlinkMacSystemFont` already arrives as `system-ui`.)
//! - Generic families: Times, Helvetica, Menlo, Apple Chancery, Papyrus,
//!   STIX Two Math and the system font. `emoji` has no family.
//! - No family of the list exists: Times.
//!
//! Character fallback is Core Text's cascade list for the content language,
//! then every installed face, regular faces first. The list is the one of the
//! first font of the text (serif, sans-serif, monospace and system fonts
//! have different ones, and bold fonts have bold ones). A web font has the one
//! of its class ([`DesignClass`]).
//! Private use characters have no fallback, except U+F8FF, Apple's logo.
//!
//! Faces without outlines that swb can draw are left out. `PingFang`, the
//! Chinese system font, is one of them: its outlines are in Apple's
//! undocumented `hvgl` table. In the cascade list, older Chinese fonts of
//! macOS take its place ([`SUBSTITUTES`]).

use std::collections::{BTreeMap, HashMap};
use std::fs::File;
use std::path::{Path, PathBuf};

use core_foundation::array::CFArray;
use core_foundation::string::CFString;
use core_text::font::{self, CTFont};
use core_text::font_collection;
use core_text::font_descriptor::{
    CTFontDescriptor, CTFontSymbolicTraits, SymbolicTraitAccessors, TraitAccessors,
    kCTFontBoldTrait, kCTFontItalicTrait,
};
use skrifa::raw::types::NameId;
use skrifa::{FontRef, MetadataProvider};

use crate::face::{self, FaceDesc, FamilyDesc, TableDirectory};
use crate::matching::FaceStyle;
use crate::query::GenericFamily;
use crate::source::{DesignClass, FallbackBase, FontSource};

/// The size of the Core Text fonts that this module creates. No result
/// depends on it.
const POINT_SIZE: f64 = 16.0;

/// The base font of the fallback order if the text's first font is not an
/// installed one.
const CASCADE_BASE: &str = "Helvetica";

/// The language of the fallback order if the content language is not a
/// plausible BCP 47 tag.
const DEFAULT_LANGUAGE: &str = "en-us";

/// Longer family names do not exist. The names come from pages; this keeps
/// absurd ones away from the system's font service.
const MAX_FAMILY_NAME: usize = 256;

/// The most faces of one file that are read. Apple's largest collections
/// have fewer than 100.
const MAX_FACES_PER_FILE: u32 = 1024;

/// The directories of the fonts that come with macOS.
const SYSTEM_FONT_DIRS: [&str; 2] = [
    "/System/Library/Fonts",
    "/System/Library/Fonts/Supplemental",
];

/// The files of the unlisted families that most pages need, so that these
/// do not wait until all files are read.
const COMMON_UNLISTED: [(&str, &str); 2] = [
    ("Times", "/System/Library/Fonts/Times.ttc"),
    ("Courier", "/System/Library/Fonts/Courier.ttc"),
];

/// The most cascade lists, one for each language and base font. A page can
/// name any number of languages; the ones after these get the default list.
const MAX_CASCADES: usize = 256;

/// The largest table that a face description reads.
const MAX_TABLE_LEN: u32 = 16 << 20;

/// The fonts that stand in for fonts of the cascade list that have no file or
/// no usable outlines, by the start of the PostScript name: the regular and
/// the bold one.
///
/// `PingFang` is not drawn, and the system font's list names its Chinese,
/// Japanese and Korean fonts by aliases without a file. Hiragino Sans GB has
/// the simplified forms of the Chinese characters, Heiti TC the traditional
/// ones; without them, the next font of the list would give the Japanese
/// forms.
/// `.TimesFB` is Times New Roman (measured in Chrome).
const SUBSTITUTES: [(&str, &str, &str); 15] = [
    (
        ".TimesFB-BoldItalic",
        "TimesNewRomanPS-BoldItalicMT",
        "TimesNewRomanPS-BoldItalicMT",
    ),
    (
        ".TimesFB-Italic",
        "TimesNewRomanPS-ItalicMT",
        "TimesNewRomanPS-ItalicMT",
    ),
    (TIMES_ALIAS, "TimesNewRomanPSMT", "TimesNewRomanPS-BoldMT"),
    ("PingFangSC", "HiraginoSansGB-W3", "HiraginoSansGB-W6"),
    ("PingFangTC", "STHeitiTC-Medium", "STHeitiTC-Medium"),
    ("PingFangHK", "STHeitiTC-Medium", "STHeitiTC-Medium"),
    ("PingFangMO", "STHeitiTC-Medium", "STHeitiTC-Medium"),
    (
        ".AppleSimplifiedChineseFont",
        "HiraginoSansGB-W3",
        "HiraginoSansGB-W6",
    ),
    (
        ".AppleTraditionalChineseFont",
        "STHeitiTC-Medium",
        "STHeitiTC-Medium",
    ),
    (
        ".AppleHongKongChineseFont",
        "STHeitiTC-Medium",
        "STHeitiTC-Medium",
    ),
    (
        ".AppleMacaoChineseFont",
        "STHeitiTC-Medium",
        "STHeitiTC-Medium",
    ),
    (".AppleJapaneseFont", "HiraginoSans-W3", "HiraginoSans-W6"),
    (
        ".AppleKoreanFont",
        "AppleSDGothicNeo-Regular",
        "AppleSDGothicNeo-Bold",
    ),
    (
        ".AppleUrduFont",
        "NotoNastaliqUrdu",
        "NotoNastaliqUrdu-Bold",
    ),
    (SYMBOLS_ALIAS, "AppleSymbols", "AppleSymbols"),
];

/// The alias of Apple Symbols near the start of the cascade lists.
const SYMBOLS_ALIAS: &str = ".AppleSymbolsFB";

/// The alias of Times New Roman at the start of the serif lists.
const TIMES_ALIAS: &str = ".TimesFB";

/// True if the font `name` of a cascade list counts for `c`. Two aliases have
/// fewer characters than their fonts (measured in Chrome): Apple Symbols only
/// the block Mathematical Operators (it follows once more at the end of the
/// list), and Times New Roman no Arabic ones.
fn alias_has(name: &str, c: char) -> bool {
    if name.starts_with(SYMBOLS_ALIAS) {
        return ('\u{2200}'..='\u{22FF}').contains(&c);
    }
    let arabic = matches!(
        c,
        '\u{0600}'..='\u{077F}' | '\u{FB50}'..='\u{FDFF}' | '\u{FE70}'..='\u{FEFF}'
    );
    !(arabic && name.starts_with(TIMES_ALIAS))
}

/// One entry of a cascade list.
#[derive(Clone)]
struct Candidate {
    face: FaceDesc,
    /// The name in the list, for [`alias_has`].
    name: String,
}

/// The tables with the outlines that swb draws.
const OUTLINE_TABLES: [[u8; 4]; 3] = [*b"glyf", *b"CFF ", *b"CFF2"];

/// The tables that describe a face ([`face::describe_font`], and the names
/// for `local()`).
const DESCRIPTION_TABLES: [[u8; 4]; 4] = [*b"OS/2", *b"fvar", *b"head", *b"name"];

/// One usable face of a font file.
#[derive(Clone)]
struct FileFace {
    desc: FaceDesc,
    /// The family names in the file.
    families: Vec<String>,
    /// The family names in the file that are not ASCII, in lowercase: the
    /// names in other languages.
    localized_families: Vec<String>,
    /// The PostScript name in the file.
    postscript_name: String,
    /// The names that `local()` matches ([`face::local_names`]).
    local_names: Vec<String>,
}

impl FileFace {
    /// True for the system's hidden fonts, whose names start with `.`. For a
    /// page they do not exist.
    fn is_hidden(&self) -> bool {
        self.desc.family.starts_with('.') || self.postscript_name.starts_with('.')
    }

    /// The description, with what Core Text says about the face: whether it is bold.
    fn desc_with(&self, traits: CTFontSymbolicTraits) -> FaceDesc {
        FaceDesc {
            system_bold: Some(traits.is_bold()),
            ..self.desc.clone()
        }
    }
}

/// The system fonts.
#[derive(Default)]
pub(crate) struct CoreTextSource {
    /// The usable faces of the font files that were needed so far.
    files: HashMap<PathBuf, Vec<FileFace>>,
    /// Core Text's fallback candidates per base font and language.
    cascades: HashMap<(Option<FallbackBase>, String), Vec<Candidate>>,
    /// The faces of the system's fonts that Core Text does not list. Read on
    /// first use.
    unlisted: Option<Vec<FileFace>>,
    /// Every installed face with its `local()` names, regular faces first.
    /// Read on first use.
    installed: Option<Vec<(Vec<String>, FaceDesc)>>,
    /// The names of the installed families, in lowercase, with their original
    /// spelling. Read on first use.
    family_names: Option<HashMap<String, String>>,
    /// The localized names of the installed families, in lowercase, with the
    /// name in `family_names`. Read on first use: it needs all font files.
    localized_names: Option<HashMap<String, String>>,
    /// The PostScript names of the installed fonts, in lowercase, with their
    /// original spelling. Read on first use.
    postscript_names: Option<HashMap<String, String>>,
    /// `cmap` tables of fallback candidates. `None` if unreadable.
    cmaps: HashMap<(PathBuf, u32), Option<Vec<u8>>>,
}

impl CoreTextSource {
    /// The usable faces of a font file.
    fn file(&mut self, path: &Path) -> &[FileFace] {
        if !self.files.contains_key(path) {
            self.files.insert(path.to_owned(), read_faces(path));
        }
        self.files.get(path).map_or(&[], Vec::as_slice)
    }

    /// The face of `path` with the PostScript name `name`. `None` for the
    /// named instances of a variable font, which have names of their own:
    /// the variable face covers them.
    fn face_by_postscript_name(&mut self, path: &Path, name: &str) -> Option<&FileFace> {
        self.file(path).iter().find(|f| f.postscript_name == name)
    }

    /// The names of the installed families that Core Text lists.
    fn family_names(&mut self) -> &HashMap<String, String> {
        self.family_names
            .get_or_insert_with(|| by_lowercase(&font_collection::get_family_names()))
    }

    /// The faces of the system's fonts that Core Text does not list, except
    /// the hidden ones.
    fn unlisted(&mut self) -> &[FileFace] {
        if self.unlisted.is_none() {
            let mut paths: Vec<PathBuf> = SYSTEM_FONT_DIRS
                .iter()
                .filter_map(|dir| std::fs::read_dir(dir).ok())
                .flatten()
                .filter_map(|entry| Some(entry.ok()?.path()))
                .filter(|path| is_font_file(path))
                .collect();
            paths.sort();
            let listed = self.family_names().clone();
            let mut faces = Vec::new();
            for path in paths {
                faces.extend(
                    self.file(&path)
                        .iter()
                        .filter(|f| {
                            !f.is_hidden() && !listed.contains_key(&f.desc.family.to_lowercase())
                        })
                        .cloned(),
                );
            }
            self.unlisted = Some(faces);
        }
        self.unlisted.as_deref().unwrap_or_default()
    }

    /// The faces of a family that macOS has but does not list. `name` can be
    /// in any case or a localized name.
    fn unlisted_family(&mut self, name: &str) -> Option<FamilyDesc> {
        let common = COMMON_UNLISTED
            .iter()
            .find(|(family, _)| family.eq_ignore_ascii_case(name));
        if let Some((common, path)) = common {
            let faces = self.file(Path::new(path)).iter();
            let faces = faces.map(|f| f.desc.clone()).collect();
            if let Some(family) = family((*common).to_owned(), faces) {
                return Some(family);
            }
        }
        let key = name.to_lowercase();
        let unlisted = self.unlisted();
        let found = unlisted.iter().find(|f| {
            f.desc.family.eq_ignore_ascii_case(name) || f.localized_families.contains(&key)
        })?;
        let family_name = found.desc.family.clone();
        let faces = unlisted
            .iter()
            .filter(|f| f.desc.family == family_name)
            .map(|f| f.desc.clone())
            .collect();
        family(family_name, faces)
    }

    /// The name under which Core Text lists the installed family `name`,
    /// which can be in any case or a localized name. `None` if no such
    /// family is installed; such a name must not go to Core Text.
    fn installed_name(&mut self, name: &str) -> Option<String> {
        if name.starts_with('.') {
            return None;
        }
        let names = self.family_names();
        if name.is_ascii() {
            return names.get(&name.to_ascii_lowercase()).cloned();
        }
        if self.localized_names.is_none() {
            // Reads all installed files into `self.files`.
            self.installed();
            let names = self.family_names.as_ref()?;
            // Sorted, so that a name of two families always means the same.
            let mut pairs: Vec<(String, String)> = Vec::new();
            for face in self.files.values().flatten() {
                if let Some(family) = names.get(&face.desc.family.to_lowercase()) {
                    let localized = face.localized_families.iter();
                    pairs.extend(localized.map(|n| (n.clone(), family.clone())));
                }
            }
            pairs.sort();
            pairs.dedup_by(|b, a| a.0 == b.0);
            self.localized_names = Some(pairs.into_iter().collect());
        }
        let key = name.to_lowercase();
        self.family_names
            .as_ref()
            .and_then(|names| names.get(&key))
            .or_else(|| self.localized_names.as_ref()?.get(&key))
            .cloned()
    }

    /// The faces of an installed family.
    fn installed_family(&mut self, name: &str) -> Option<FamilyDesc> {
        let family_name = self.installed_name(name)?;
        let descriptors = font_collection::create_for_family(&family_name)?.get_descriptors()?;
        // The PostScript names per file, with what Core Text calls them
        // (italic, bold).
        let mut members: Vec<(PathBuf, HashMap<String, CTFontSymbolicTraits>)> = Vec::new();
        for descriptor in &descriptors {
            let Some(path) = descriptor.font_path() else {
                continue;
            };
            let postscript_name = descriptor.font_name();
            let traits = descriptor.traits().symbolic_traits();
            match members.iter_mut().find(|(p, _)| *p == path) {
                Some((_, names)) => {
                    names.insert(postscript_name, traits);
                }
                None => members.push((path, HashMap::from([(postscript_name, traits)]))),
            }
        }
        // The order of the descriptors is not stable.
        members.sort_by(|a, b| a.0.cmp(&b.0));
        // With "the full name is that of the family".
        let mut faces = Vec::new();
        let full_name = face::normalize_local_name(&family_name);
        let is_named = |f: &FileFace| f.local_names.contains(&full_name);
        for (path, names) in members {
            let file = self.file(&path);
            let before = faces.len();
            faces.extend(file.iter().filter_map(|f| {
                let traits = *names.get(&f.postscript_name)?;
                let mut desc = f.desc_with(traits);
                // Some of Apple's files do not mark their italic faces
                // (Avenir Next Condensed); Core Text knows them.
                if traits.is_italic() && desc.style == FaceStyle::Normal {
                    desc.style = FaceStyle::Italic;
                }
                Some((is_named(f), desc))
            }));
            if faces.len() == before {
                // Core Text can give a variable font only names of
                // instances. Then the family name in the file decides.
                faces.extend(
                    file.iter()
                        .filter(|f| {
                            f.families
                                .iter()
                                .any(|n| n.eq_ignore_ascii_case(&family_name))
                        })
                        .map(|f| (is_named(f), f.desc.clone())),
                );
            }
        }
        // Of two faces that match equally, the first one wins: not the ornaments of
        // Hoefler Text, which are in a file of their own.
        faces.sort_by_key(|(named, _)| !named);
        family(
            family_name,
            faces.into_iter().map(|(_, face)| face).collect(),
        )
    }

    /// The single face with the PostScript name `name`, as a family.
    fn postscript_family(&mut self, name: &str) -> Option<FamilyDesc> {
        let (name, font) = self.installed_font(name)?;
        let desc = self.face_of_font(&name, &font)?;
        family(name, vec![desc])
    }

    /// The usable face of an installed font with the PostScript name `name`.
    fn face_of_font(&mut self, name: &str, font: &CTFont) -> Option<FaceDesc> {
        let face = self.face_by_postscript_name(&font_path(font)?, name)?;
        Some(face.desc_with(font.symbolic_traits()))
    }

    /// The installed font with the PostScript name `name` in any case, with
    /// the exact name. Never asks Core Text for a font that is not
    /// installed.
    fn installed_font(&mut self, name: &str) -> Option<(String, CTFont)> {
        let names = self
            .postscript_names
            .get_or_insert_with(|| by_lowercase(&font_collection::get_postscript_names()));
        let name = names.get(&name.to_lowercase())?.clone();
        let font = font::new_from_name(&name, POINT_SIZE).ok()?;
        Some((name, font))
    }

    /// The system font (San Francisco): its upright and its italic file.
    fn system_family(&mut self) -> Option<FamilyDesc> {
        let upright = font::new_ui_font_for_language(font::kCTFontSystemFontType, POINT_SIZE, None);
        let italic = upright.clone_with_symbolic_traits(kCTFontItalicTrait, kCTFontItalicTrait);
        let mut faces: Vec<FaceDesc> = Vec::new();
        for path in [Some(&upright), italic.as_ref()]
            .into_iter()
            .flatten()
            .filter_map(font_path)
        {
            if faces.iter().all(|f| f.path != path) {
                faces.extend(self.file(&path).iter().map(|f| f.desc.clone()));
            }
        }
        family(GenericFamily::SystemUi.css_name().to_owned(), faces)
    }

    /// Core Text's fallback candidates for a base font and a language, in its
    /// order.
    fn cascade(&mut self, base: Option<&FallbackBase>, language: &str) -> Vec<Candidate> {
        let base = base
            .and_then(|base| self.base_font(base))
            .or_else(|| Some(self.installed_font(CASCADE_BASE)?.1));
        let Some(base) = base else {
            return Vec::new();
        };
        let languages = CFArray::from_CFTypes(&[CFString::new(language)]);
        let mut candidates: Vec<Candidate> = Vec::new();
        for descriptor in &font::cascade_list_for_languages(&base, &languages) {
            let name = descriptor.font_name();
            if let Some(face) = self.face_of(&descriptor) {
                candidates.push(Candidate { face, name });
            }
        }
        candidates
    }

    /// The Core Text font of the first font of a text. Its name comes from an
    /// installed file, so Core Text has it.
    fn base_font(&mut self, base: &FallbackBase) -> Option<CTFont> {
        let (font, bold) = match base {
            FallbackBase::Installed { path, index, bold } => {
                let mut faces = self.file(path).iter();
                let face = faces.find(|f| f.desc.index == *index)?;
                let font = if face.is_hidden() {
                    // The system font: a page reaches no other hidden one.
                    font::new_ui_font_for_language(font::kCTFontSystemFontType, POINT_SIZE, None)
                } else {
                    font::new_from_name(&face.postscript_name, POINT_SIZE).ok()?
                };
                (font, *bold)
            }
            FallbackBase::Web { class, bold } => {
                // Not Helvetica: its own list does not name it.
                let name = match class {
                    DesignClass::Serif => "TimesNewRomanPSMT",
                    DesignClass::SansSerif => "ArialMT",
                    DesignClass::Monospace => "CourierNewPSMT",
                };
                (self.installed_font(name)?.1, *bold)
            }
        };
        if bold {
            font.clone_with_symbolic_traits(kCTFontBoldTrait, kCTFontBoldTrait)
                .or(Some(font))
        } else {
            Some(font)
        }
    }

    /// The usable face that a descriptor of the cascade list names, or its
    /// substitute.
    fn face_of(&mut self, descriptor: &CTFontDescriptor) -> Option<FaceDesc> {
        let name = descriptor.font_name();
        if let Some(path) = descriptor.font_path() {
            if let Some(face) = self.face_by_postscript_name(&path, &name) {
                return Some(face.desc_with(descriptor.traits().symbolic_traits()));
            }
            // An alias of a hidden font (`.AppleArabicFont-Regular` is
            // `.SFArabic-Regular`).
            if name.starts_with('.')
                && let Some(face) = self.file(&path).first()
            {
                return Some(face.desc_with(descriptor.traits().symbolic_traits()));
            }
        }
        let (_, regular, bold) = SUBSTITUTES
            .iter()
            .find(|(prefix, ..)| name.starts_with(prefix))?;
        let is_bold = name.ends_with("bold") || name.ends_with("Bold");
        let (name, font) = self.installed_font(if is_bold { bold } else { regular })?;
        self.face_of_font(&name, &font)
    }

    /// Every installed face with its `local()` names, except the hidden
    /// ones. Regular faces come first, because fallback takes the first face
    /// with the character; then those that Core Text lists; then the order is
    /// the one of the file paths.
    fn installed(&mut self) -> &[(Vec<String>, FaceDesc)] {
        if self.installed.is_none() {
            // The files in the order of their paths, with the faces that Core Text lists.
            let mut listed: BTreeMap<PathBuf, HashMap<String, CTFontSymbolicTraits>> =
                BTreeMap::new();
            let descriptors = font_collection::create_for_all_families().get_descriptors();
            for descriptor in descriptors.iter().flat_map(CFArray::iter) {
                if let Some(path) = descriptor.font_path() {
                    let traits = descriptor.traits().symbolic_traits();
                    (listed.entry(path).or_default()).insert(descriptor.font_name(), traits);
                }
            }
            let mut faces = Vec::new();
            for (path, names) in listed {
                let file = self.file(&path).iter().filter(|f| !f.is_hidden());
                faces.extend(file.map(|f| {
                    let desc = (names.get(&f.postscript_name))
                        .map_or_else(|| f.desc.clone(), |traits| f.desc_with(*traits));
                    (f.local_names.clone(), desc)
                }));
            }
            let unlisted = self.unlisted().iter();
            faces.extend(unlisted.map(|f| (f.local_names.clone(), f.desc.clone())));
            faces.sort_by_key(|(_, face)| !is_regular(face));
            self.installed = Some(faces);
        }
        self.installed.as_deref().unwrap_or_default()
    }

    /// True if the `cmap` table of a face has `c`.
    fn covers(&mut self, face: &FaceDesc, c: char) -> bool {
        self.cmaps
            .entry((face.path.clone(), face.index))
            .or_insert_with(|| face::read_cmap_table(&face.path, face.index))
            .as_deref()
            .is_some_and(|table| face::cmap_covers(table, c))
    }
}

/// The family that Chrome's default settings on macOS give a generic family
/// (measured, see the module comment).
fn chrome_default_family(generic: GenericFamily) -> Option<&'static str> {
    match generic {
        GenericFamily::Serif => Some("Times"),
        GenericFamily::SansSerif => Some("Helvetica"),
        GenericFamily::Monospace => Some("Menlo"),
        GenericFamily::Cursive => Some("Apple Chancery"),
        GenericFamily::Fantasy => Some("Papyrus"),
        GenericFamily::Math => Some("STIX Two Math"),
        GenericFamily::SystemUi | GenericFamily::Emoji => None,
    }
}

impl FontSource for CoreTextSource {
    fn named_family(&mut self, name: &str) -> Option<FamilyDesc> {
        if name.is_empty()
            || name.len() > MAX_FAMILY_NAME
            || name.starts_with('.')
            || name.contains('\0')
        {
            return None;
        }
        if name.eq_ignore_ascii_case("BlinkMacSystemFont") {
            return self.system_family();
        }
        self.installed_family(name)
            .or_else(|| self.unlisted_family(name))
            .or_else(|| self.postscript_family(name))
    }

    fn generic_family(&mut self, generic: GenericFamily) -> Option<FamilyDesc> {
        if generic == GenericFamily::SystemUi {
            return self.system_family();
        }
        let name = chrome_default_family(generic)?;
        self.installed_family(name)
            .or_else(|| self.unlisted_family(name))
    }

    fn default_family(&mut self) -> Option<FamilyDesc> {
        // As in the other sources: Blink's standard font is the serif font.
        self.generic_family(GenericFamily::Serif)
            .or_else(|| self.generic_family(GenericFamily::SansSerif))
            .or_else(|| self.system_family())
    }

    fn fallback_face(&mut self, c: char, language: &str, from: usize) -> Option<(usize, FaceDesc)> {
        self.fallback_face_for(c, language, None, from)
    }

    /// Candidate order: Core Text's cascade list for `base` and `language`,
    /// then the installed faces.
    fn fallback_face_for(
        &mut self,
        c: char,
        language: &str,
        base: Option<&FallbackBase>,
        from: usize,
    ) -> Option<(usize, FaceDesc)> {
        if !has_fallback(c) {
            return None;
        }
        let mut key = (base.cloned(), language.to_owned());
        if !self.cascades.contains_key(&key) {
            // One place stays free for the default list.
            if self.cascades.len() + 1 >= MAX_CASCADES {
                key = (None, DEFAULT_LANGUAGE.to_owned());
            } else if !is_language_tag(language) {
                DEFAULT_LANGUAGE.clone_into(&mut key.1);
            }
        }
        if !self.cascades.contains_key(&key) {
            let list = self.cascade(key.0.as_ref(), &key.1);
            self.cascades.insert(key.clone(), list);
        }
        let mut position = from;
        loop {
            let cascade = self.cascades.get(&key)?;
            let (face, usable) = match position.checked_sub(cascade.len()) {
                None => {
                    let candidate = cascade.get(position)?;
                    (candidate.face.clone(), alias_has(&candidate.name, c))
                }
                Some(index) => (self.installed().get(index)?.1.clone(), true),
            };
            if usable && self.covers(&face, c) {
                return Some((position, face));
            }
            position += 1;
        }
    }

    fn local_face(&mut self, name: &str) -> Option<FaceDesc> {
        let name = face::normalize_local_name(name);
        self.installed()
            .iter()
            .find(|(names, _)| names.contains(&name))
            .map(|(_, face)| face.clone())
    }

    fn again(&self) -> super::LaterSource {
        Box::new(|| Box::new(CoreTextSource::default()))
    }
}

/// False for the private use characters, except U+F8FF (Apple's logo): their
/// meaning depends on the font, so another font has the wrong glyph
/// (measured in Chrome, see the module comment).
fn has_fallback(c: char) -> bool {
    !matches!(c, '\u{e000}'..='\u{f8fe}' | '\u{f0000}'..='\u{10ffff}')
}

/// True if a language can go to Core Text: letters, digits and `-`, not
/// longer than a BCP 47 tag needs. The language comes from the page.
fn is_language_tag(language: &str) -> bool {
    (1..=35).contains(&language.len())
        && language
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-')
}

/// The names of a Core Text list by their lowercase form.
fn by_lowercase(names: &CFArray<CFString>) -> HashMap<String, String> {
    names
        .iter()
        .map(|name| name.to_string())
        .map(|name| (name.to_lowercase(), name))
        .collect()
}

/// A family with these faces, named `name`; `None` without faces.
fn family(name: String, mut faces: Vec<FaceDesc>) -> Option<FamilyDesc> {
    if faces.is_empty() {
        return None;
    }
    for face in &mut faces {
        face.family.clone_from(&name);
    }
    Some(FamilyDesc { name, faces })
}

/// The file of a Core Text font.
fn font_path(font: &CTFont) -> Option<PathBuf> {
    font.url()?.to_path()
}

/// True for the file name extensions of TrueType and OpenType fonts.
fn is_font_file(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| ["ttf", "otf", "ttc", "otc"].contains(&e.to_ascii_lowercase().as_str()))
}

/// True for an upright face of normal width whose weights contain 400.
fn is_regular(face: &FaceDesc) -> bool {
    face.style == FaceStyle::Normal
        && face.stretch == 100.0
        && face
            .weight
            .is_none_or(|(min, max)| min <= 400.0 && 400.0 <= max)
}

/// Describes the usable faces of a font file. Reads only the tables that it
/// needs: the font files of macOS have up to 200 MB.
fn read_faces(path: &Path) -> Vec<FileFace> {
    let Ok(mut file) = File::open(path) else {
        log::debug!("cannot open the font {}", path.display());
        return Vec::new();
    };
    let count = face_count(&mut file).unwrap_or(0).min(MAX_FACES_PER_FILE);
    (0..count)
        .filter_map(|index| read_face(path, &mut file, index))
        .collect()
}

/// The number of faces of a font file.
fn face_count(file: &mut File) -> Option<u32> {
    use std::io::Read;

    let mut header = [0u8; 12];
    file.read_exact(&mut header).ok()?;
    if &header[..4] == b"ttcf" {
        let [.., a, b, c, d] = header;
        Some(u32::from_be_bytes([a, b, c, d]))
    } else {
        Some(1)
    }
}

/// Describes one face; `None` if swb cannot draw it or cannot read it.
fn read_face(path: &Path, file: &mut File, index: u32) -> Option<FileFace> {
    let directory = TableDirectory::read(file, index)?;
    if !OUTLINE_TABLES
        .iter()
        .any(|&tag| directory.record(tag).is_some())
    {
        log::debug!(
            "skipping font {} face {index}: no supported outlines",
            path.display()
        );
        return None;
    }
    let data = description_font(&directory, file)?;
    let font = FontRef::new(&data).ok()?;
    let (families, mut desc) = face::describe_font(path, &font, index)?;
    // For the faces that Core Text does not list. It does not agree for about 40 faces of macOS 26,
    // such as Impact and Bangla MN Bold, whose files say 400 ([`FileFace::desc_with`]).
    desc.system_bold = Some(desc.weight.is_some_and(|w| w.0 >= 600.0));
    let postscript_name = font
        .localized_strings(NameId::POSTSCRIPT_NAME)
        .english_or_first()?
        .to_string();
    let localized_families = [NameId::TYPOGRAPHIC_FAMILY_NAME, NameId::FAMILY_NAME]
        .into_iter()
        .flat_map(|id| font.localized_strings(id))
        .map(|name| name.to_string())
        .filter(|name| !name.is_ascii())
        .map(|name| name.to_lowercase())
        .collect();
    Some(FileFace {
        desc,
        families,
        localized_families,
        postscript_name,
        local_names: face::local_names(&font),
    })
}

/// A font in memory with only the [`DESCRIPTION_TABLES`] of a face, so that
/// the code that describes whole fonts can describe this one.
fn description_font(directory: &TableDirectory, file: &mut File) -> Option<Vec<u8>> {
    let mut tables = Vec::new();
    for tag in DESCRIPTION_TABLES {
        let Some(record) = directory.record(tag) else {
            continue;
        };
        if record.len > MAX_TABLE_LEN {
            return None;
        }
        tables.push((tag, record.read(file)?));
    }
    let mut font = Vec::new();
    // `sfntVersion` of a TrueType font, also for a CFF font: there are no
    // outlines here.
    font.extend([0, 1, 0, 0]);
    font.extend(u16::try_from(tables.len()).ok()?.to_be_bytes());
    // `searchRange`, `entrySelector` and `rangeShift`: no parser needs them.
    font.extend([0u8; 6]);
    let mut offset = 12 + 16 * tables.len();
    for (tag, table) in &tables {
        font.extend(tag);
        // The checksum, not checked.
        font.extend([0u8; 4]);
        font.extend(u32::try_from(offset).ok()?.to_be_bytes());
        font.extend(u32::try_from(table.len()).ok()?.to_be_bytes());
        offset += table.len().next_multiple_of(4);
    }
    for (_, table) in &tables {
        font.extend(table);
        font.resize(font.len().next_multiple_of(4), 0);
    }
    Some(font)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn source() -> CoreTextSource {
        CoreTextSource::default()
    }

    fn name_of(family: Option<FamilyDesc>) -> Option<String> {
        family.map(|f| f.name)
    }

    /// The family of the first fallback candidate for `c`.
    fn fallback(source: &mut CoreTextSource, c: char, language: &str) -> Option<String> {
        source.fallback_face(c, language, 0).map(|(_, f)| f.family)
    }

    /// The family has a face of ornaments, which matches as well as the regular one.
    #[test]
    fn the_face_with_the_name_of_the_family_comes_first() {
        let mut source = source();
        let Some(family) = source.named_family("Hoefler Text") else {
            return;
        };
        let names: Vec<_> = (family.faces.iter())
            .map(|f| f.path.file_stem().unwrap().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names.first().map(String::as_str), Some("Hoefler Text"));
        assert!(names.len() > 1, "{names:?}");
    }

    #[test]
    fn named_families_ignore_case() {
        let mut source = source();
        let family = source.named_family("hElVeTiCa").unwrap();
        assert_eq!(family.name, "Helvetica");
        for (weight, style) in [
            (400.0, FaceStyle::Normal),
            (700.0, FaceStyle::Normal),
            (400.0, FaceStyle::Oblique),
        ] {
            assert!(
                family.faces.iter().any(|f| {
                    f.weight == Some((weight, weight)) && f.style.is_slanted() == style.is_slanted()
                }),
                "{weight} {style:?}: {:?}",
                family.faces
            );
        }
        assert!(family.faces.iter().all(|f| f.family == "Helvetica"));
    }

    /// The file of Impact says that its weight is 400.
    #[test]
    fn faces_that_the_system_calls_bold() {
        let mut source = source();
        for (name, weight, bold) in [
            ("Impact", 400.0, true),
            ("Monaco", 400.0, false),
            ("Helvetica", 400.0, false),
            ("Helvetica", 700.0, true),
        ] {
            let Some(family) = source.named_family(name) else {
                continue;
            };
            let face = family
                .faces
                .iter()
                .find(|f| f.weight == Some((weight, weight)))
                .unwrap();
            assert_eq!(face.system_bold, Some(bold), "{name} {weight}");
        }
        // The same by the name of the face, and in the list of all faces.
        let face = (source.named_family("BanglaMN-Bold")).and_then(|f| f.faces.first().cloned());
        if let Some(face) = face {
            assert_eq!(face.system_bold, Some(true));
            let all = source.installed();
            let same = all
                .iter()
                .find(|(_, f)| (&f.path, f.index) == (&face.path, face.index));
            assert_eq!(same.unwrap().1.system_bold, Some(true));
        }
    }

    #[test]
    fn italic_faces_that_their_file_does_not_mark() {
        let mut source = source();
        let Some(family) = source.named_family("Avenir Next Condensed") else {
            return;
        };
        let upright = |weight| {
            let faces = family.faces.iter();
            faces
                .filter(|f| f.weight == Some((weight, weight)) && f.style == FaceStyle::Normal)
                .count()
        };
        assert_eq!((upright(400.0), upright(700.0)), (1, 1));
    }

    #[test]
    fn names_that_do_not_exist() {
        let mut source = source();
        let long = "x".repeat(100_000);
        for name in [
            "",
            "No Such Font Family 7f3a",
            // As in Chrome: hidden fonts, full names.
            ".AppleSystemUIFont",
            ".SFNS-Regular",
            "-apple-system",
            "Helvetica Bold",
            // Core Text answers this one with one face of Times New Roman.
            "System Font",
            "Helvetica\0",
            "\u{202e}\u{fffd}\n",
            &long,
        ] {
            assert_eq!(name_of(source.named_family(name)), None, "{name:.40?}");
        }
    }

    #[test]
    fn only_installed_names_reach_core_text() {
        let mut source = source();
        // Fonts that macOS offers for download. If they are not installed,
        // asking Core Text for them opens a dialog, so this test asks only
        // the function that keeps them away.
        let installed: Vec<String> = font_collection::get_family_names()
            .iter()
            .map(|name| name.to_string())
            .collect();
        for name in ["STHeiti", "Yuanti SC", "LingWai TC", "华文黑体"] {
            if let Some(found) = source.installed_name(name) {
                assert!(installed.contains(&found), "{name}: {found}");
            }
        }
        assert_eq!(source.installed_name("System Font"), None);
        assert_eq!(source.installed_name("ни један фонт"), None);
        assert_eq!(
            source.installed_name("TIMES new roman").as_deref(),
            Some("Times New Roman")
        );
        assert_eq!(
            source.installed_name("ヒラギノ角ゴシック").as_deref(),
            Some("Hiragino Sans")
        );
    }

    #[test]
    fn families_that_core_text_does_not_list() {
        let mut source = source();
        for name in ["TIMES", "courier", "iowan old style"] {
            let family = source.named_family(name).unwrap();
            assert!(family.name.eq_ignore_ascii_case(name));
            assert!(family.faces.iter().any(is_regular), "{name}");
        }
        assert!(
            source
                .unlisted()
                .iter()
                .all(|f| !f.is_hidden() && f.desc.family != "System Font")
        );
        // Localized names; not every macOS has these fonts.
        if source.named_family("Hiragino Mincho Pro").is_some() {
            let family = source.named_family("ヒラギノ明朝 Pro");
            assert_eq!(name_of(family).as_deref(), Some("Hiragino Mincho Pro"));
        }
        // Javanese: only an unlisted font has it.
        let face = fallback(&mut source, 'ꦗ', "en-us");
        assert_eq!(face.as_deref(), Some("Noto Sans Javanese"));
    }

    #[test]
    fn hidden_fonts_are_neither_fallback_nor_local() {
        let mut source = source();
        assert!(
            source
                .installed()
                .iter()
                .all(|(_, face)| !face.family.starts_with('.'))
        );
        for name in [".GeezaProPUA", ".GeezaProInterface", ".AppleColorEmojiUI"] {
            assert!(source.local_face(name).is_none(), "{name}");
        }
    }

    #[test]
    fn private_use_characters_have_no_fallback() {
        let mut source = source();
        for c in [
            '\u{e000}',
            '\u{e006}',
            '\u{f8fe}',
            '\u{f0000}',
            '\u{100001}',
        ] {
            assert_eq!(fallback(&mut source, c, "en-us"), None, "{c:?}");
        }
        assert!(fallback(&mut source, '\u{f8ff}', "en-us").is_some());
    }

    #[test]
    fn languages_after_the_limit_use_the_default_list() {
        let mut source = source();
        let default = source.fallback_face('ไ', DEFAULT_LANGUAGE, 0).unwrap();
        for n in 0..2 * MAX_CASCADES {
            let face = source.fallback_face('ไ', &format!("x-{n}"), 0).unwrap();
            assert_eq!(face.0, default.0);
        }
        assert!(source.cascades.len() <= MAX_CASCADES);
    }

    /// The first fallback candidate for `c` after the font `family`.
    fn fallback_after(
        source: &mut CoreTextSource,
        family: &str,
        bold: bool,
        c: char,
    ) -> Option<(String, f32)> {
        let family = if family == "system-ui" {
            source.system_family()
        } else {
            source.named_family(family)
        };
        let face = family?.faces.into_iter().find(is_regular)?;
        let base = FallbackBase::Installed {
            path: face.path,
            index: face.index,
            bold,
        };
        let (_, found) = source.fallback_face_for(c, "en-us", Some(&base), 0)?;
        Some((found.family, found.weight?.0))
    }

    #[test]
    fn fallback_follows_the_first_font() {
        let mut source = source();
        for (family, c, expected) in [
            // Measured in Chrome 159 by the widths of the characters.
            ("Times", 'ƀ', "Times New Roman"),
            ("Georgia", 'ש', "Times New Roman"),
            // `.TimesFB` has no Arabic characters.
            ("Times", 'ب', "Geeza Pro"),
            ("Times", 'क', "ITF Devanagari"),
            ("Helvetica", 'क', "Kohinoor Devanagari"),
            ("Verdana", 'ƀ', "Helvetica"),
            ("Georgia", '한', "AppleMyungjo"),
            ("Arial", '한', "Apple SD Gothic Neo"),
            ("Menlo", 'ส', "Ayuthaya"),
            // `.AppleSymbolsFB` has the mathematical operators only.
            ("Helvetica", '∀', "Apple Symbols"),
            ("Helvetica", '⇒', "Hiragino Sans"),
            // The list of the system font names aliases without a file.
            ("system-ui", '한', "Apple SD Gothic Neo"),
            ("system-ui", '这', "Hiragino Sans GB"),
        ] {
            let found = fallback_after(&mut source, family, false, c);
            assert_eq!(
                found.map(|f| f.0).as_deref(),
                Some(expected),
                "{c} after {family}"
            );
        }
        let bold = fallback_after(&mut source, "Helvetica", true, '한');
        assert_eq!(bold, Some(("Apple SD Gothic Neo".to_owned(), 700.0)));
    }

    #[test]
    fn web_fonts_have_the_order_of_their_class() {
        let mut source = source();
        for (class, expected) in [
            (DesignClass::Serif, "ITF Devanagari"),
            (DesignClass::SansSerif, "Kohinoor Devanagari"),
            (DesignClass::Monospace, "Kohinoor Devanagari"),
        ] {
            let base = FallbackBase::Web { class, bold: false };
            let found = source.fallback_face_for('क', "en-us", Some(&base), 0);
            assert_eq!(found.unwrap().1.family, expected, "{class:?}");
        }
        let class = |file: &str| {
            let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/fonts");
            let data = std::fs::read(dir.join(file)).unwrap();
            DesignClass::of(&FontRef::new(&data).unwrap())
        };
        assert_eq!(class("LiberationSerif-Regular.ttf"), DesignClass::Serif);
        assert_eq!(class("LiberationSans-Regular.ttf"), DesignClass::SansSerif);
        assert_eq!(class("LiberationMono-Regular.ttf"), DesignClass::Monospace);
    }

    #[test]
    fn postscript_names_are_families() {
        let mut source = source();
        let family = source.named_family("helvetica-bold").unwrap();
        assert_eq!(family.name, "Helvetica-Bold");
        assert_eq!(family.faces.len(), 1);
        assert_eq!(family.faces[0].weight, Some((700.0, 700.0)));
    }

    #[test]
    fn generic_families_are_those_of_chrome() {
        let mut source = source();
        for (generic, name) in [
            (GenericFamily::Serif, Some("Times")),
            (GenericFamily::SansSerif, Some("Helvetica")),
            (GenericFamily::Monospace, Some("Menlo")),
            (GenericFamily::SystemUi, Some("system-ui")),
            (GenericFamily::Emoji, None),
        ] {
            let family = source.generic_family(generic);
            assert_eq!(name_of(family).as_deref(), name, "{generic:?}");
        }
        assert_eq!(name_of(source.default_family()).as_deref(), Some("Times"));
    }

    #[test]
    fn system_font_is_variable_with_an_italic() {
        let mut source = source();
        let family = source.named_family("BlinkMacSystemFont").unwrap();
        for slanted in [false, true] {
            assert!(
                family.faces.iter().any(|f| {
                    f.style.is_slanted() == slanted
                        && f.weight
                            .is_some_and(|(min, max)| min < 400.0 && max > 700.0)
                }),
                "{:?}",
                family.faces
            );
        }
    }

    #[test]
    fn fallback_follows_the_language() {
        let mut source = source();
        // A Han character: the Japanese font for Japanese text only.
        let japanese = fallback(&mut source, '直', "ja");
        assert_eq!(japanese.as_deref(), Some("Hiragino Sans"));
        for language in ["zh-hans", "zh-hant", "en-us"] {
            assert_ne!(fallback(&mut source, '直', language), japanese);
        }
        assert!(fallback(&mut source, '한', "en-us").is_some());
        assert!(fallback(&mut source, 'ไ', "en-us").is_some());
        // Languages from a page that are no language tags.
        for language in ["", "\0", "čeština", &"a".repeat(1000)] {
            assert!(fallback(&mut source, 'ไ', language).is_some());
        }
    }

    #[test]
    fn fallback_continues_and_ends() {
        let mut source = source();
        let mut from = 0;
        let mut faces = std::collections::HashSet::new();
        while let Some((position, face)) = source.fallback_face('ž', "hr", from) {
            assert!(position >= from);
            faces.insert((face.path, face.index));
            from = position + 1;
        }
        // The cascade list alone has fewer fonts with this letter.
        assert!(faces.len() > 20, "{}", faces.len());
        // A noncharacter: no font has it.
        assert!(source.fallback_face('\u{fdd0}', "hr", 0).is_none());
    }

    #[test]
    fn faces_without_supported_outlines_are_left_out() {
        let fixture = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../fixtures/fonts/LiberationSans-Regular.ttf");
        assert_eq!(read_faces(&fixture).len(), 1);
        // The same font with its outlines under Apple's tag.
        let mut data = std::fs::read(fixture).unwrap();
        let tables = usize::from(u16::from_be_bytes([data[4], data[5]]));
        let record = (0..tables)
            .map(|n| 12 + 16 * n)
            .find(|&at| &data[at..at + 4] == b"glyf")
            .unwrap();
        data[record..record + 4].copy_from_slice(b"hvgl");
        let path = std::env::temp_dir().join(format!("swb-hvgl-{}.ttf", std::process::id()));
        std::fs::write(&path, data).unwrap();
        let faces = read_faces(&path);
        std::fs::remove_file(&path).unwrap();
        assert!(faces.is_empty());
    }

    #[test]
    fn local_finds_full_and_postscript_names() {
        let mut source = source();
        let full = source.local_face("Helvetica Bold").unwrap();
        let postscript = source.local_face("helvetica-bold").unwrap();
        assert_eq!(
            (&full.path, full.index),
            (&postscript.path, postscript.index)
        );
        assert_eq!(full.weight, Some((700.0, 700.0)));
        assert!(source.local_face("No Such Font 7f3a").is_none());
        assert!(source.local_face("").is_none());
    }

    #[test]
    fn partial_reading_describes_faces_as_whole_files_do() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/fonts");
        let mut count = 0;
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.extension().is_none_or(|e| e != "ttf") {
                continue;
            }
            let data = face::read_font_file(&path).unwrap();
            let whole = face::describe_file(&path, &data);
            let partial = read_faces(&path);
            assert_eq!(whole.len(), partial.len());
            for ((families, desc), face) in whole.iter().zip(&partial) {
                assert_eq!(*families, face.families);
                assert_eq!(desc.style, face.desc.style);
                assert_eq!(desc.weight, face.desc.weight);
                assert_eq!(desc.stretch, face.desc.stretch);
                assert!(face.desc.data.is_none());
                count += 1;
            }
        }
        assert!(count > 0);
        assert!(read_faces(Path::new("/missing.ttf")).is_empty());
        assert!(read_faces(&Path::new(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml")).is_empty());
    }

    /// Every installed family gives faces, except those without supported
    /// outlines. Prints what is missing.
    #[test]
    #[ignore = "depends on the installed fonts; run by hand"]
    fn survey_of_installed_families() {
        let mut source = source();
        let mut missing = Vec::new();
        let names = font_collection::get_family_names();
        for name in &names {
            let name = name.to_string();
            match source.named_family(&name) {
                Some(family) => println!(
                    "{name}: {:?}",
                    family
                        .faces
                        .iter()
                        .map(|f| (
                            f.weight.map(|w| w.0),
                            f.weight.map(|w| w.1),
                            f.style,
                            f.stretch
                        ))
                        .collect::<Vec<_>>()
                ),
                None => missing.push(name),
            }
        }
        println!("missing of {}: {missing:?}", names.len());
    }
}
