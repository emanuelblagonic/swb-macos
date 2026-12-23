//! The data of one locale in the form that the formats use: the symbols and
//! the affixes of numbers, and the names and the patterns of dates. It comes
//! from the generated tables for `en`, `en-US` and `en-GB` (`data.rs`), and
//! from the pack (`cldr.rs`) for the other locales. It is made once per
//! locale and stays in memory.

use std::collections::HashMap;
use std::sync::Mutex;

use super::cldr::{self, Section};
use super::data::EN_US;
use super::plural;
use super::tables::{CalendarData, LocaleData};

/// The data of a language: the English tables, or the pack.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Language {
    /// The locale of the pack; also English has one there.
    pub(crate) cldr: &'static cldr::Locale,
    /// The generated tables for `en`, `en-US` and `en-GB`.
    pub(crate) english: Option<&'static LocaleData>,
}

/// The text before and after the digits; `¤` stands for the currency, `-`
/// for the sign and `%` for the percent sign.
pub(crate) type Affixes = (&'static str, &'static str);

/// The symbols and patterns of numbers.
#[derive(Clone, Debug)]
pub(crate) struct NumberInfo {
    pub(crate) decimal: &'static str,
    pub(crate) group: &'static str,
    pub(crate) percent: &'static str,
    pub(crate) plus: &'static str,
    pub(crate) minus: &'static str,
    pub(crate) infinity: &'static str,
    pub(crate) nan: &'static str,
    /// The text between the digits and the exponent (`E`).
    pub(crate) exponent: &'static str,
    /// The text between two numbers of a range, and the sign of a range
    /// whose ends show the same text.
    pub(crate) range: &'static str,
    /// See `range`.
    pub(crate) approximately: &'static str,
    /// The affixes of a compact currency: positive.
    pub(crate) compact_currency: Affixes,
    /// The decimal and the group separator of currencies.
    pub(crate) currency_symbols: [&'static str; 2],
    /// The text between a number and the name of a currency, for each
    /// plural category.
    pub(crate) before_name: [&'static str; 6],
    /// The affixes of a percentage.
    pub(crate) percent_affixes: Affixes,
    /// The affixes of a currency: standard, accounting; positive, negative.
    pub(crate) currency_affixes: [[Affixes; 2]; 2],
    /// The digits of the groups after the first one (the first has 3): of
    /// numbers, currencies, accounting, percentages.
    pub(crate) secondary: [usize; 4],
    /// The least digits before the first separator (`minimumGroupingDigits`).
    pub(crate) min_grouping: usize,
    /// The digits of the numbering system, none for the ASCII digits.
    pub(crate) digits: Option<[char; 10]>,
}

/// The digits of a numbering system, `None` for one that has none (or that
/// does not exist).
pub(crate) fn system_digits(system: &str) -> Option<[char; 10]> {
    let mut digits = cldr::shared(Section::Numbers, system)?.chars();
    let mut out = ['0'; 10];
    for digit in &mut out {
        *digit = digits.next()?;
    }
    Some(out)
}

type NumberKey = (&'static str, bool, String);

static NUMBERS: Mutex<Option<HashMap<NumberKey, &'static NumberInfo>>> = Mutex::new(None);

/// The numbers of a language in a numbering system. The number of entries
/// is bounded by the locales and the numbering systems of the pack.
pub(crate) fn numbers(language: Language, system: &str) -> &'static NumberInfo {
    let key = (
        language.cldr.tag,
        language.english.is_some(),
        system.to_owned(),
    );
    let mut cache = NUMBERS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    cache
        .get_or_insert_default()
        .entry(key)
        .or_insert_with(|| Box::leak(Box::new(make_numbers(language, system))))
}

fn affixes(value: Option<&'static str>, default: Affixes) -> Affixes {
    value
        .and_then(|value| value.split_once(cldr::FIELD))
        .unwrap_or(default)
}

fn make_numbers(language: Language, system: &str) -> NumberInfo {
    let digits = system_digits(system).filter(|_| system != "latn");
    let get = |name: &str| {
        let get = |key: &str| language.cldr.get(Section::Numbers, key);
        let own = digits.and_then(|_| get(&format!("{system}.{name}")));
        own.or_else(|| get(name))
    };
    let symbol = |name: &str, default: &'static str| get(name).unwrap_or(default);
    let decimal = symbol("dec", ".");
    let group = symbol("grp", ",");
    let currency = |name: &str| {
        affixes(
            get(name),
            if name.ends_with('+') {
                ("¤", "")
            } else {
                ("-¤", "")
            },
        )
    };
    let groups = get("groups").unwrap_or("3333").as_bytes();
    let secondary = std::array::from_fn(|at| match groups.get(at) {
        Some(b'2') => 2,
        _ => 3,
    });
    let mut info = NumberInfo {
        decimal,
        group,
        percent: symbol("pct", "%"),
        plus: symbol("plus", "+"),
        minus: symbol("minus", "-"),
        infinity: get("inf").unwrap_or("∞"),
        nan: get("nan").unwrap_or("NaN"),
        exponent: get("exp").unwrap_or("E"),
        range: get("range").unwrap_or("–"),
        approximately: get("approx").unwrap_or("~"),
        compact_currency: affixes(get("ccy"), ("¤", "")),
        currency_symbols: [symbol("cur.dec", decimal), symbol("cur.grp", group)],
        before_name: plural::CATEGORIES.map(|name| {
            let text = get(&format!("name.{name}")).unwrap_or("{0} ");
            text.trim_start_matches("{0}")
        }),
        percent_affixes: affixes(get("percent"), ("", "%")),
        currency_affixes: [
            [currency("cur+"), currency("cur-")],
            [currency("acc+"), currency("acc-")],
        ],
        secondary,
        min_grouping: get("min").and_then(|min| min.parse().ok()).unwrap_or(1),
        digits,
    };
    if let Some(data) = language.english
        && digits.is_none()
    {
        let [decimal, group, percent, plus, minus, infinity, nan] = data.numbers.symbols;
        info = NumberInfo {
            decimal,
            group,
            currency_symbols: [decimal, group],
            percent,
            plus,
            minus,
            infinity,
            nan,
            ..info
        };
    }
    info
}

/// The names of a calendar field in one width.
type Row<const N: usize> = [&'static str; N];

/// The names of the months, the weekdays, the eras and the parts of the
/// day.
#[derive(Debug)]
pub(crate) struct DateNames {
    /// The months in a date (`M`) and alone (`L`): abbreviated, wide,
    /// narrow.
    pub(crate) months: [[Row<12>; 3]; 2],
    /// The weekdays in a date (`E`) and alone (`c`).
    pub(crate) weekdays: [[Row<7>; 3]; 2],
    /// The eras: abbreviated, wide, narrow.
    pub(crate) eras: [Row<2>; 3],
    /// The halves of the day (`a`).
    pub(crate) halves: Row<2>,
    /// The parts of the day (`B`: abbreviated, wide, narrow): the half
    /// hour at which a part starts, and its name.
    pub(crate) parts: [Vec<(usize, &'static str)>; 3],
}

/// The index of the width of a field with `width` letters in [`DateNames`].
pub(crate) fn width_row(width: u8) -> usize {
    match width {
        0..=3 => 0,
        4 => 1,
        _ => 2,
    }
}

/// The dates of a language.
#[derive(Debug)]
pub(crate) struct DateInfo {
    /// The patterns.
    pub(crate) calendar: &'static CalendarData,
    /// The names.
    pub(crate) names: DateNames,
}

type DateKey = (&'static str, bool);

static DATES: Mutex<Option<HashMap<DateKey, &'static DateInfo>>> = Mutex::new(None);

/// The dates of a language. The number of entries is bounded by the
/// locales of the pack.
pub(crate) fn dates(language: Language) -> &'static DateInfo {
    let key = (language.cldr.tag, language.english.is_some());
    let mut cache = DATES
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    cache
        .get_or_insert_default()
        .entry(key)
        .or_insert_with(|| Box::leak(Box::new(make_dates(language))))
}

const STYLES: [&str; 4] = ["full", "long", "medium", "short"];

fn make_dates(language: Language) -> DateInfo {
    let locale = language.cldr;
    let parts = ["B1", "B0", "B2"].map(|key| {
        let runs = locale.get(Section::Dates, key).unwrap_or("");
        runs.split(cldr::FIELD)
            .filter_map(|run| run.split_once('='))
            .filter_map(|(start, name)| Some((start.parse().ok()?, name)))
            .collect()
    });
    if let Some(data) = language.english {
        // The skeletons with a part of the day come from the pack.
        let parts_of_day = locale.with_prefix(Section::Dates, "sk.");
        let mut available = data.calendar.available.to_vec();
        available.extend(parts_of_day.iter().filter(|line| line.0.contains('B')));
        let cal: &CalendarData = Box::leak(Box::new(CalendarData {
            available: Box::leak(available.into_boxed_slice()),
            ..data.calendar.clone()
        }));
        // The tables have the widths wide, abbreviated, narrow.
        let months = [cal.months[1], cal.months[0], cal.months[2]];
        let weekdays = [cal.weekdays[1], cal.weekdays[0], cal.weekdays[2]];
        return DateInfo {
            calendar: cal,
            names: DateNames {
                months: [months, months],
                weekdays: [weekdays, weekdays],
                eras: [cal.eras[1], cal.eras[0], cal.eras[2]],
                halves: cal.day_periods,
                parts,
            },
        };
    }
    let months = ["M", "L"].map(|l| ["3", "4", "5"].map(|w| row(locale, &format!("{l}{w}"))));
    let weekdays = ["E", "c"].map(|l| ["3", "4", "5"].map(|w| row(locale, &format!("{l}{w}"))));
    let names = DateNames {
        months,
        weekdays,
        eras: ["G1", "G0", "G2"].map(|key| row(locale, key)),
        halves: row(locale, "a"),
        parts,
    };
    DateInfo {
        calendar: Box::leak(Box::new(make_calendar(locale, &names))),
        names,
    }
}

/// The fields of a line of names.
fn row<const N: usize>(locale: &cldr::Locale, key: &str) -> Row<N> {
    locale.fields(Section::Dates, key).unwrap_or([""; N])
}

/// The letters of the fields in `appendItems` and the names of the fields
/// in the pack.
const FIELD_NAMES: [(&str, &str); 10] = [
    ("E", "weekday"),
    ("G", "era"),
    ("M", "month"),
    ("a", "dayperiod"),
    ("d", "day"),
    ("h", "hour"),
    ("m", "minute"),
    ("s", "second"),
    ("y", "year"),
    ("z", "zone"),
];

fn make_calendar(locale: &'static cldr::Locale, names: &DateNames) -> CalendarData {
    let get = |key: &str| locale.get(Section::Dates, key).unwrap_or("");
    let styles = |kind: &str| STYLES.map(|style| get(&format!("{kind}-{style}")));
    let date_formats = styles("date");
    let time_formats = styles("time");
    let mut available = locale.with_prefix(Section::Dates, "sk.");
    // The skeletons of the patterns of the styles, if the list lacks them.
    for pattern in date_formats.iter().chain(&time_formats) {
        let mut fields = super::pattern::Skeleton::of_pattern(&super::pattern::parse(pattern));
        fields.0.retain(|field| field.1 != 'z' || field.2 < 4);
        let key: String = fields
            .0
            .iter()
            .flat_map(|(_, letter, width)| std::iter::repeat_n(*letter, usize::from(*width)))
            .collect();
        if let Err(at) = available.binary_search_by(|line| line.0.cmp(key.as_str()))
            && !available.iter().any(|line| {
                super::pattern::Skeleton::parse(line.0) == super::pattern::Skeleton::parse(&key)
            })
        {
            available.insert(at, (Box::leak(key.into_boxed_str()), pattern));
        }
    }
    let field_names = FIELD_NAMES.map(|(letter, name)| (letter, get(&format!("field.l.{name}"))));
    let glue = STYLES.map(|style| [get(&format!("glue-{style}")), get(&format!("at-{style}"))]);
    CalendarData {
        months: [names.months[0][1], names.months[0][0], names.months[0][2]],
        weekdays: [
            names.weekdays[0][1],
            names.weekdays[0][0],
            names.weekdays[0][2],
        ],
        day_periods: names.halves,
        eras: [names.eras[1], names.eras[0], names.eras[2]],
        date_formats,
        time_formats,
        glue,
        available: Box::leak(available.into_boxed_slice()),
        // Nearly all locales have the items of English (the root).
        append: EN_US.calendar.append,
        field_names: Box::leak(Box::new(field_names)),
        zone_short: &[],
    }
}
