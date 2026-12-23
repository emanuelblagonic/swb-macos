//! The preferences of the regions that `Intl.Locale` reports (ECMA-402
//! §14.3, `getCalendars`, `getHourCycles`, `getTimeZones`, `getWeekInfo`,
//! …) and the lists of `Intl.supportedValuesOf` (§8.3.2).
//!
//! `regions.txt` and `values.txt` are tables of small facts that were
//! recorded from Chromium 159 with these functions (ADR 0166). A line of
//! `regions.txt` is `region|calendars|hour cycles|first day|weekend|time
//! zones`, or a value of one language that is not the value of its
//! region: `hc|tag|value`, `nu|tag|value` (numbering systems) and
//! `co|tag|value` (collations).

use std::collections::HashMap;
use std::sync::LazyLock;

use super::tags;

/// The preferences of a region.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Region {
    /// The calendars, the preferred one first (separated by spaces).
    pub(crate) calendars: &'static str,
    /// The hour cycle.
    pub(crate) hour_cycle: &'static str,
    /// The first day of the week (1 is Monday).
    pub(crate) first_day: u8,
    /// The digits of the days of the weekend.
    pub(crate) weekend: &'static str,
    /// The time zones (separated by spaces).
    pub(crate) zones: &'static str,
}

/// The preferences of the world, for a locale without a region.
const WORLD: Region = Region {
    calendars: "gregory",
    hour_cycle: "h23",
    first_day: 1,
    weekend: "67",
    zones: "",
};

/// The tables of `regions.txt`.
struct Tables {
    regions: HashMap<&'static str, Region>,
    /// The values of languages, by kind and tag.
    languages: HashMap<(&'static str, &'static str), &'static str>,
}

static TABLES: LazyLock<Tables> = LazyLock::new(|| {
    let mut tables = Tables {
        regions: HashMap::new(),
        languages: HashMap::new(),
    };
    for line in include_str!("regions.txt").lines() {
        let fields: Vec<&'static str> = line.split('|').collect();
        match fields[..] {
            [name, calendars, hour_cycle, first_day, weekend, zones] => {
                let region = Region {
                    calendars,
                    hour_cycle,
                    first_day: first_day.parse().unwrap_or(1),
                    weekend,
                    zones,
                };
                tables.regions.insert(name, region);
            }
            [kind, tag, value] => {
                tables.languages.insert((kind, tag), value);
            }
            _ => {}
        }
    }
    tables
});

/// The preferences of a region code.
pub(crate) fn region(code: Option<&str>) -> Region {
    code.and_then(|code| TABLES.regions.get(code))
        .copied()
        .unwrap_or(WORLD)
}

/// The value of a kind (`hc`, `nu`, `co`) for a tag without extensions or
/// the longest prefix of it that has one.
pub(crate) fn of_language(kind: &str, tag: &str) -> Option<&'static str> {
    let mut candidate = tag;
    loop {
        if let Some(value) = TABLES.languages.get(&(kind, candidate)) {
            return Some(value);
        }
        candidate = &candidate[..candidate.rfind('-')?];
    }
}

/// The hour cycle of a tag without extensions: that of the language, else
/// that of the (likely) region.
pub(crate) fn hour_cycle(tag: &str) -> &'static str {
    if let Some(cycle) = of_language("hc", tag) {
        return cycle;
    }
    let Ok(mut locale) = tags::parse(tag) else {
        return WORLD.hour_cycle;
    };
    tags::maximize(&mut locale.id);
    region(
        locale
            .id
            .region
            .as_ref()
            .map(icu_locale::subtags::Region::as_str),
    )
    .hour_cycle
}

/// The country that has a time zone and no other one.
pub(crate) fn country_of_zone(zone: &str) -> Option<&'static str> {
    let mut regions = TABLES.regions.iter();
    regions
        .find(|(_, region)| region.zones == zone)
        .map(|(code, _)| *code)
}

/// The values of a key of `Intl.supportedValuesOf`, sorted; `None` for
/// another key (`unit` is in `builtins/intl_number.rs`).
pub(crate) fn supported_values(key: &str) -> Option<impl Iterator<Item = &'static str>> {
    include_str!("values.txt")
        .lines()
        .filter_map(|line| line.split_once('|'))
        .find(|(name, _)| *name == key)
        .map(|(_, values)| values.split(' '))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn regions_and_languages() {
        assert_eq!(region(Some("US")).hour_cycle, "h12");
        assert_eq!(region(Some("HR")).zones, "Europe/Zagreb");
        assert_eq!(region(None).first_day, 1);
        assert_eq!(of_language("nu", "ar-EG"), Some("arab"));
        assert_eq!(of_language("nu", "ar-AE"), None);
        assert_eq!(of_language("co", "zh-Hant-TW"), of_language("co", "zh"));
    }

    #[test]
    fn values() {
        assert_eq!(supported_values("numberingSystem").unwrap().count(), 78);
        assert!(supported_values("x").is_none());
        for key in ["calendar", "collation", "currency", "timeZone"] {
            let values: Vec<_> = supported_values(key).unwrap().collect();
            assert!(values.is_sorted(), "{key}");
        }
    }
}
