//! `formatRange` of `Intl.DateTimeFormat` (ECMA-402 §11.5.9,
//! <https://tc39.es/ecma402/#sec-partitiondatetimerangepattern>; UTS #35
//! part 4, "intervalFormats"): the pattern of an interval from the greatest
//! field that differs. What the specifications leave open follows what
//! Chromium 159 prints.

use super::cldr::Section;
use super::datetime::{DateTimeFormat, Part, PartKind};
use super::pattern::{self, Kind, Pattern, Skeleton, Token};
use crate::date::time_value::Fields;

/// The text that joins two dates if the pack has none.
const FALLBACK: &str = "{0} – {1}";

/// The greatest field in which two times differ, with the letter of the
/// interval patterns (`a`: the halves of the day).
fn difference(a: &Fields, b: &Fields) -> Option<(Kind, char)> {
    let differ = [
        ((a.year > 0) != (b.year > 0), Kind::Era, 'G'),
        (a.year != b.year, Kind::Year, 'y'),
        (a.month != b.month, Kind::Month, 'M'),
        (a.day != b.day, Kind::Day, 'd'),
        ((a.hour >= 12) != (b.hour >= 12), Kind::Hour, 'a'),
        (a.hour != b.hour, Kind::Hour, 'h'),
        (a.minute != b.minute, Kind::Minute, 'm'),
        (a.second != b.second, Kind::Second, 's'),
        (a.ms != b.ms, Kind::Fraction, 'S'),
    ];
    let first = differ.into_iter().find(|entry| entry.0)?;
    Some((first.1, first.2))
}

/// The skeleton of an interval: numbers have the width 1, and the zone
/// shows its short form.
fn normalized(pattern: &Pattern) -> Skeleton {
    let mut skeleton = Skeleton::of_pattern(pattern);
    for (kind, letter, width) in &mut skeleton.0 {
        let number = match kind {
            Kind::Month => *width <= 2,
            Kind::Era | Kind::Weekday | Kind::DayPart => *width <= 3,
            _ => true,
        };
        if number {
            *width = 1;
        }
        *letter = match *letter {
            'K' => 'h',
            'k' => 'H',
            other => other,
        };
    }
    skeleton
}

impl DateTimeFormat {
    /// The pattern of an interval; `None` if the format shows the two
    /// times alike.
    fn interval_pattern(&self, a: &Fields, b: &Fields) -> Option<Pattern> {
        let (kind, letter) = difference(a, b)?;
        let mut skeleton = normalized(&self.pattern);
        let finest = skeleton
            .0
            .iter()
            .map(|field| match field.0 {
                // A weekday changes with the day.
                Kind::Weekday => Kind::Day,
                Kind::DayPart => Kind::Hour,
                other => other,
            })
            .filter(|kind| *kind != Kind::Zone)
            .max()?;
        if kind > finest {
            return None;
        }
        let is_date = |kind: Kind| kind <= Kind::Day;
        let has_time = skeleton.0.iter().any(|field| !is_date(field.0));
        if !is_date(kind) {
            return Some(
                self.time_interval(&skeleton, letter)
                    .unwrap_or_else(|| self.join_whole(&self.pattern)),
            );
        }
        // A day or a time alone says too little if the month or the year
        // differ: they are added.
        let has_day = skeleton.get(Kind::Day).is_some();
        let has_date = skeleton.0.iter().any(|field| is_date(field.0));
        let mut extended = false;
        for (missing, letter) in [(Kind::Day, 'd'), (Kind::Month, 'M'), (Kind::Year, 'y')] {
            if skeleton.get(missing).is_none() && (!has_date || has_day && kind <= missing) {
                skeleton.push(letter, 1);
                extended = true;
            }
        }
        let cal = self.locale.dates().calendar;
        if has_time {
            let whole = if extended {
                pattern::best_pattern(cal, &skeleton)
            } else {
                self.pattern.clone()
            };
            return Some(self.join_whole(&whole));
        }
        Some(self.interval(&skeleton, letter).unwrap_or_else(|| {
            if extended {
                self.join_whole(&pattern::best_pattern(cal, &skeleton))
            } else {
                self.join_whole(&self.pattern)
            }
        }))
    }

    /// The two whole texts with the text between them.
    fn join_whole(&self, whole: &Pattern) -> Pattern {
        let pack = self.locale.language.cldr;
        let template = pack.get(Section::Intervals, "fallback").unwrap_or(FALLBACK);
        pattern::combine(template, whole, whole, "")
    }

    /// The pattern of an interval within a day: the date once, then the two
    /// times.
    fn time_interval(&self, skeleton: &Skeleton, letter: char) -> Option<Pattern> {
        let date = Skeleton::of_pattern(&self.pattern).filter(|kind| kind <= Kind::Day);
        let time = skeleton.filter(|kind| kind > Kind::Day);
        let hour = time.get(Kind::Hour).map(|field| field.0);
        let letter = match (letter, hour) {
            ('a', _) if time.get(Kind::DayPart).is_some() => 'B',
            ('a' | 'h', Some('H')) => 'H',
            (letter, _) => letter,
        };
        let interval = self.interval(&time, letter)?;
        if date.0.is_empty() {
            return Some(interval);
        }
        let cal = self.locale.dates().calendar;
        let date_pattern = pattern::best_pattern(cal, &date);
        Some(pattern::join_plain(cal, &date_pattern, &interval))
    }

    /// The interval pattern of the pack whose skeleton has the fields of
    /// the request, for a greatest difference.
    fn interval(&self, request: &Skeleton, letter: char) -> Option<Pattern> {
        let pack = self.locale.language.cldr;
        let mut best: Option<(u32, Skeleton, &str)> = None;
        for (key, text) in pack.with_prefix(Section::Intervals, "") {
            let Some((entry, difference)) = key.split_once('.') else {
                continue;
            };
            if !difference.starts_with(letter) {
                continue;
            }
            let entry = Skeleton::parse(entry);
            if let Some(distance) = pattern::name_distance(request, &entry)
                && best.as_ref().is_none_or(|best| distance < best.0)
            {
                best = Some((distance, entry, text));
            }
        }
        let (_, entry, text) = best?;
        let mut found = pattern::parse(text);
        for token in &mut found {
            let Token::Field(letter, width) = token else {
                continue;
            };
            let Some(kind) = Kind::of(*letter) else {
                continue;
            };
            let (Some(wanted), Some(have)) = (request.get(kind), entry.get(kind)) else {
                continue;
            };
            if kind == Kind::Zone {
                *letter = wanted.0;
            } else if have.1 == *width && wanted.1 > *width {
                *width = wanted.1;
            }
            if kind == Kind::Hour
                && let Some(cycle) = self.hour_cycle
            {
                *letter = cycle.letter();
            }
        }
        Some(found)
    }

    /// The parts of the interval between two times, each with its source.
    /// The fields that the pattern has twice, and the text between them,
    /// belong to the start and to the end; the rest is shared.
    pub(crate) fn format_range(&self, start: i64, end: i64) -> Vec<(Part, &'static str)> {
        let (a, b) = (self.local_fields(start), self.local_fields(end));
        let Some(pattern) = self.interval_pattern(&a, &b) else {
            let parts = self.format_to_parts(start);
            return parts.into_iter().map(|part| (part, "shared")).collect();
        };
        let kind_at = |at: usize| match pattern.get(at) {
            Some(Token::Field(letter, _)) => Kind::of(*letter),
            _ => None,
        };
        let mut first = None;
        let mut second = None;
        for at in 0..pattern.len() {
            let Some(kind) = kind_at(at) else {
                continue;
            };
            let extend = |range: &mut Option<(usize, usize)>| {
                *range = Some((range.map_or(at, |range| range.0), at));
            };
            if (0..at).any(|other| kind_at(other) == Some(kind)) {
                extend(&mut second);
            } else if (at + 1..pattern.len()).any(|other| kind_at(other) == Some(kind)) {
                extend(&mut first);
            }
        }
        let within = |range: Option<(usize, usize)>, at: usize| {
            range.is_some_and(|(from, to)| (from..=to).contains(&at))
        };
        let mut out: Vec<(Part, &'static str)> = Vec::new();
        for (at, token) in pattern.iter().enumerate() {
            let (source, fields, time) = if within(first, at) {
                ("startRange", &a, start)
            } else if within(second, at) {
                ("endRange", &b, end)
            } else {
                ("shared", &b, end)
            };
            let part = match token {
                Token::Literal(text) => Some((PartKind::Literal, text.clone())),
                Token::Field(letter, width) => self.field(*letter, *width, fields, time),
            };
            if let Some((kind, text)) = part {
                out.push((Part { kind, text }, source));
            }
        }
        out
    }
}
