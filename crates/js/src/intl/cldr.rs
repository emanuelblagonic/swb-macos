//! The locale data of `Intl` for all languages: the pack `cldr.pack`
//! (ADR 0166), which `crates/js/data/gen-intl-pack.py` makes from Unicode
//! CLDR and from what `crates/js/data/measure-intl.js` measures.
//!
//! The pack starts with a table of contents. A locale has eight sections;
//! each is compressed text with lines `key TAB value` that differ from the
//! parent locale. A section is decompressed at its first use and stays in
//! memory (all sections of all locales together have about 4 MB). A value
//! with several fields separates them with U+001F.
//!
//! The keys:
//!
//! - numbers: the symbols `dec`, `grp`, `pct`, `plus`, `minus`, `nan`,
//!   `inf`, `exp`, `range`, `approx`, `cur.dec`, `cur.grp` (of currencies);
//!   the affixes `percent`, `cur+`, `cur-`, `acc+`, `acc-` and `ccy`
//!   (compact), each before and after the digits; `groups` (the second
//!   group size of numbers, currencies, accounting and percent), all of
//!   them also with a numbering system (`arab.dec`); `min` (the least
//!   digits of the first group); `name.one` (a number and the name of a
//!   currency); the compact patterns (`s.3.one`: short, 10^3; `s.3.1`: the
//!   number 1); in `und` the digits of the numbering systems;
//! - currencies: per code the symbol, the narrow symbol, the name, and the
//!   name for the six plural categories;
//! - units: `kilometer.s.few`, `kilometer.s.per`, `per.s`;
//! - dates: the names (`M4`, `L3`, `E5`: letter and width of UTS #35, `a`,
//!   `G0`, `B0`), the patterns of the styles (`date-full`, `glue-full`,
//!   `at-full`), the parts of the day `B`, the skeletons (`sk.yMMMd`) and the names of the fields;
//! - intervals: `fallback` and `yMMMd.d` (skeleton, greatest difference);
//! - relative: `day.l.auto`, `day.l.+.few`;
//! - zones: `Europe_Central.l` (generic, standard, daylight), a zone (its
//!   city), `gmt`, `hours`, `region`; in `und` the metazone of each zone;
//! - names: `l.hr`, `s.Latn`, `t.HR`, `c.gregory`, `p.locale`; in `und` the data
//!   locale of a tag when it is not a prefix of the tag.

use std::collections::HashMap;
use std::io::Read;
use std::sync::{LazyLock, OnceLock};

use flate2::read::DeflateDecoder;

static PACK: &[u8] = include_bytes!("cldr.pack");

/// The separator of the fields of a value.
pub(crate) const FIELD: char = '\u{1f}';

/// The number of sections of a locale.
const SECTIONS: usize = 8;

/// A section, in the order of the pack.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Section {
    /// Numbers.
    Numbers,
    /// Currencies.
    Currencies,
    /// Units.
    Units,
    /// Dates.
    Dates,
    /// Date intervals.
    Intervals,
    /// Relative times.
    Relative,
    /// Time zones.
    Zones,
    /// The names of languages, scripts, regions and calendars.
    Names,
}

/// The lines of a section, sorted by key.
type Table = Vec<(&'static str, &'static str)>;

/// The data of one locale.
#[derive(Debug)]
pub(crate) struct Locale {
    /// The tag.
    pub(crate) tag: &'static str,
    /// The locale that has the keys which this one lacks.
    parent: Option<&'static str>,
    /// The offset and the length of the sections.
    places: [(usize, usize); SECTIONS],
    tables: [OnceLock<Table>; SECTIONS],
}

/// The table of contents and the start of the sections.
struct Contents {
    locales: HashMap<&'static str, Locale>,
    start: usize,
}

static CONTENTS: LazyLock<Contents> = LazyLock::new(|| {
    let end = PACK
        .windows(2)
        .position(|pair| pair == b"\n\n")
        .unwrap_or(PACK.len());
    let text = std::str::from_utf8(PACK.get(..end).unwrap_or_default()).unwrap_or_default();
    let locales = text.lines().filter_map(contents_line);
    Contents {
        locales: locales.map(|locale| (locale.tag, locale)).collect(),
        start: end + 2,
    }
});

/// A line of the table of contents: the tag, the parent (`-` for none) and
/// the offset and the length of each section.
fn contents_line(line: &'static str) -> Option<Locale> {
    let mut fields = line.split(' ');
    let tag = fields.next()?;
    let parent = fields.next().filter(|parent| *parent != "-");
    let mut places = [(0, 0); SECTIONS];
    for place in &mut places {
        *place = (fields.next()?.parse().ok()?, fields.next()?.parse().ok()?);
    }
    Some(Locale {
        tag,
        parent,
        places,
        tables: Default::default(),
    })
}

impl Locale {
    fn table(&self, section: Section) -> &Table {
        self.tables[section as usize].get_or_init(|| {
            let (offset, length) = self.places[section as usize];
            let from = CONTENTS.start + offset;
            let data = PACK.get(from..from + length).unwrap_or_default();
            let mut text = String::new();
            if DeflateDecoder::new(data).read_to_string(&mut text).is_err() {
                return Table::new();
            }
            let text: &'static str = Box::leak(text.into_boxed_str());
            text.lines().filter_map(|l| l.split_once('\t')).collect()
        })
    }

    /// The value of a key, in this locale or in a parent.
    pub(crate) fn get(&self, section: Section, key: &str) -> Option<&'static str> {
        let table = self.table(section);
        if let Ok(at) = table.binary_search_by(|line| line.0.cmp(key)) {
            // An empty value deletes the key of the parent.
            return Some(table[at].1).filter(|value| !value.is_empty());
        }
        CONTENTS.locales.get(self.parent?)?.get(section, key)
    }

    /// The fields of the value of a key.
    pub(crate) fn fields<const N: usize>(
        &self,
        section: Section,
        key: &str,
    ) -> Option<[&'static str; N]> {
        let mut fields = self.get(section, key)?.split(FIELD);
        Some(std::array::from_fn(|_| fields.next().unwrap_or("")))
    }

    /// The values of the keys that start with `prefix`, sorted by key; the
    /// keys are without the prefix.
    pub(crate) fn with_prefix(&self, section: Section, prefix: &str) -> Table {
        let mut out = match self.parent.and_then(|tag| CONTENTS.locales.get(tag)) {
            Some(parent) => parent.with_prefix(section, prefix),
            None => Table::new(),
        };
        for (key, value) in self.table(section) {
            let Some(key) = key.strip_prefix(prefix) else {
                continue;
            };
            match out.binary_search_by(|line| line.0.cmp(key)) {
                Ok(at) => out[at].1 = value,
                Err(at) => out.insert(at, (key, value)),
            }
        }
        out.retain(|line| !line.1.is_empty());
        out
    }
}

/// The locale with a tag of the table of contents.
fn locale(tag: &str) -> Option<&'static Locale> {
    CONTENTS.locales.get(tag)
}

/// The value of a key of `und`, which has what does not depend on the
/// language.
pub(crate) fn shared(section: Section, key: &str) -> Option<&'static str> {
    locale("und")?.get(section, key)
}

/// The locale whose data a tag without extensions uses.
pub(crate) fn find(tag: &str) -> Option<&'static Locale> {
    let mut candidate = tag;
    loop {
        if let Some(target) = shared(Section::Names, candidate) {
            return locale(target);
        }
        if let Some(found) = locale(candidate).filter(|_| candidate != "und") {
            return Some(found);
        }
        candidate = &candidate[..candidate.rfind('-')?];
    }
}

/// The English locale.
pub(crate) fn english() -> &'static Locale {
    static EMPTY: LazyLock<Locale> = LazyLock::new(|| Locale {
        tag: "en",
        parent: None,
        places: [(0, 0); SECTIONS],
        tables: Default::default(),
    });
    locale("en").unwrap_or(&EMPTY)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_locale_of_a_tag() {
        let tag = |tag: &str| find(tag).map(|locale| locale.tag);
        assert_eq!(tag("hr-HR"), Some("hr"));
        assert_eq!(tag("en-DE"), Some("en-150"));
        assert_eq!(tag("zh-TW"), Some("zh-Hant"));
        assert_eq!(tag("zh-Hans-CN"), Some("zh"));
        assert_eq!(tag("sr-ME"), Some("sr-Latn"));
        assert_eq!(tag("es-PR"), Some("es-419"));
        assert_eq!(tag("no"), Some("nb"));
        assert_eq!(tag("bs-Cyrl"), None);
        assert_eq!(tag("te"), None);
        assert_eq!(tag("und"), None);
    }

    #[test]
    fn values_come_from_the_parents() {
        let austria = find("de-AT").unwrap();
        let [months] = austria.fields::<1>(Section::Dates, "M4").unwrap();
        assert_eq!(months, "Jänner");
        assert_eq!(austria.get(Section::Names, "t.HR"), Some("Kroatien"));
        assert_eq!(austria.get(Section::Names, "t.XX"), None);
        let skeletons = austria.with_prefix(Section::Dates, "sk.");
        assert!(skeletons.iter().any(|line| line.0 == "yMMMd"));
    }

    /// Every section of the pack is readable.
    #[test]
    fn all_sections() {
        use Section as S;
        let sections = [
            S::Numbers,
            S::Currencies,
            S::Units,
            S::Dates,
            S::Intervals,
            S::Relative,
            S::Zones,
            S::Names,
        ];
        assert_eq!(CONTENTS.locales.len(), 78);
        for locale in CONTENTS.locales.values() {
            for section in sections {
                let lines = locale.table(section).len();
                let own = locale.parent.is_none() && locale.tag != "und";
                assert!(lines > 0 || !own, "{} {section:?}", locale.tag);
            }
        }
    }
}
