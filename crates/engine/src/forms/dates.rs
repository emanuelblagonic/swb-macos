//! The parts of a date or time field: the day, the month, the year, the hour
//! and so on. The user changes one of them at a time, with digits or arrows,
//! and the field has a value when all of them are filled (ADR 0195).
//!
//! On macOS only ([`swb_style::FIELD_PARTS`]): elsewhere such a field shows its value
//! as text, as before the port. The keys do what they do in Chrome 159 there (measured).
//! Departure: digits choose a month by its number also where the field shows
//! its name; Chrome does not take them.

use std::sync::OnceLock;

use swb_dom::ElementData;
use swb_layout::{DateField, DatePiece};

use super::numbers::{from_date, time_text};
use super::validity::bounds;
use super::values::{MONTH_NAMES, civil_from_days, normalized_date};
use super::{ControlState, DateType, InputType, sanitize_value};
use crate::forms::ControlType;

/// The last year of a date (`values::MAX_DATE`).
const MAX_YEAR: u32 = 275_760;

/// The most characters between two parts of a date.
const MAX_SEPARATOR: usize = 8;

// ----- The format -----

/// How the user's system writes a date and a time of day.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DateFormat {
    date: Vec<Piece>,
    /// Hours from 1 to 12 and a marker, not from 0 to 23.
    half_days: bool,
}

/// A piece of a field.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Piece {
    Part(Part),
    Text(String),
}

impl Default for DateFormat {
    /// The format of the United States, as the default of Chromium.
    fn default() -> DateFormat {
        DateFormat {
            date: vec![
                Piece::Part(Part::Month),
                Piece::Text("/".to_owned()),
                Piece::Part(Part::Day),
                Piece::Text("/".to_owned()),
                Piece::Part(Part::Year),
            ],
            half_days: true,
        }
    }
}

impl DateFormat {
    /// The format of the patterns `date` and `time` of Unicode (`dd.MM.y.`, `HH:mm`;
    /// <https://www.unicode.org/reports/tr35/tr35-dates.html#Date_Format_Patterns>).
    /// `None` if the date has not one day, one month and one year.
    pub fn from_patterns(date: &str, time: &str) -> Option<DateFormat> {
        let mut pieces: Vec<Piece> = Vec::new();
        let mut last_letter = None;
        let mut quoted = false;
        for c in date.chars() {
            if c == '\'' {
                quoted = !quoted;
                continue;
            }
            if quoted || !c.is_ascii_alphabetic() {
                last_letter = None;
                match pieces.last_mut() {
                    Some(Piece::Text(text)) => text.push(c),
                    _ => pieces.push(Piece::Text(c.to_string())),
                }
                continue;
            }
            if last_letter.replace(c) == Some(c) {
                continue;
            }
            pieces.push(Piece::Part(match c {
                'd' => Part::Day,
                'M' | 'L' => Part::Month,
                'y' | 'u' => Part::Year,
                _ => continue,
            }));
        }
        let once = |part| {
            let same = |piece: &&Piece| **piece == Piece::Part(part);
            pieces.iter().filter(same).count() == 1
        };
        let short = pieces
            .iter()
            .all(|p| matches!(p, Piece::Part(_)) || p.len() <= MAX_SEPARATOR);
        (once(Part::Day) && once(Part::Month) && once(Part::Year) && short).then(|| DateFormat {
            date: pieces,
            half_days: time.contains(['h', 'K']),
        })
    }
}

impl Piece {
    fn len(&self) -> usize {
        match self {
            Piece::Part(_) => 0,
            Piece::Text(text) => text.chars().count(),
        }
    }
}

static SYSTEM: OnceLock<DateFormat> = OnceLock::new();

/// Says how the system of the user writes dates. The front end calls it once,
/// before the first page.
pub fn set_date_format(format: DateFormat) {
    if SYSTEM.set(format).is_err() {
        log::warn!("the format of dates was set twice");
    }
}

fn system_format() -> &'static DateFormat {
    SYSTEM.get_or_init(DateFormat::default)
}

// ----- The parts -----

/// A part that the user changes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Part {
    Day,
    Month,
    /// A month by its name.
    MonthName,
    Year,
    Week,
    /// From 0 to 23.
    Hour,
    /// From 1 to 12.
    HalfDayHour,
    Minute,
    Second,
    Millisecond,
    /// 0 is AM, 1 is PM.
    HalfDay,
}

const HALF_DAYS: [&str; 2] = ["AM", "PM"];

impl Part {
    /// The least and the greatest number.
    fn range(self) -> (u32, u32) {
        match self {
            Part::Day => (1, 31),
            Part::Month | Part::MonthName | Part::HalfDayHour => (1, 12),
            Part::Year => (1, MAX_YEAR),
            Part::Week => (1, 53),
            Part::Hour => (0, 23),
            Part::Minute | Part::Second => (0, 59),
            Part::Millisecond => (0, 999),
            Part::HalfDay => (0, 1),
        }
    }

    /// The most digits.
    fn digits(self) -> u32 {
        match self {
            Part::Year => 6,
            Part::Millisecond => 3,
            _ => 2,
        }
    }

    fn text(self, value: u32) -> String {
        match self {
            Part::MonthName => name(&MONTH_NAMES, value.saturating_sub(1)),
            Part::HalfDay => name(&HALF_DAYS, value),
            Part::Year => format!("{value:04}"),
            Part::Millisecond => format!("{value:03}"),
            _ => format!("{value:02}"),
        }
    }

    /// What an empty part shows.
    fn placeholder(self, kind: DateType) -> &'static str {
        match self {
            Part::Day => "dd",
            Part::Month => "mm",
            Part::Year if matches!(kind, DateType::Month | DateType::Week) => "----",
            Part::Year => "yyyy",
            Part::MonthName => "---------",
            Part::Millisecond => "---",
            _ => "--",
        }
    }

    /// The texts that a field has room for.
    fn widest(self, kind: DateType) -> Vec<String> {
        let mut texts = vec![self.placeholder(kind).to_owned()];
        match self {
            Part::MonthName => texts.extend(MONTH_NAMES.map(str::to_owned)),
            Part::HalfDay => texts.extend(HALF_DAYS.map(str::to_owned)),
            _ => texts.push("0".repeat(self.digits() as usize)),
        }
        texts
    }
}

fn name(names: &[&str], index: u32) -> String {
    let name = names.get(index as usize).copied();
    name.unwrap_or_default().to_owned()
}

// ----- The limits -----

/// What the attributes `min`, `max`, `step` and `value` say about the parts.
#[derive(Clone, Debug, Default)]
pub(crate) struct Limits {
    min: Option<Moment>,
    max: Option<Moment>,
    /// The step in milliseconds, for a time; `None` for `any`.
    step: Option<u64>,
    /// The time that the steps count from.
    base: Moment,
}

/// The numbers of a value; those that its type does not have are 0.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Moment {
    year: u32,
    /// The month, or the week.
    month: u32,
    day: u32,
    /// The time of day in milliseconds.
    time: u32,
}

impl Moment {
    /// The numbers of the valid value `value`.
    fn of(kind: DateType, value: &str) -> Option<Moment> {
        let value = normalized_date(kind, value)?;
        let (date, time) = match kind {
            DateType::Time => ("", value.as_str()),
            DateType::DateTimeLocal => value.split_once('T')?,
            _ => (value.as_str(), ""),
        };
        let mut moment = Moment::default();
        let mut numbers = date.split('-').filter(|s| !s.is_empty());
        let mut next = || -> Option<u32> {
            let number = numbers.next().unwrap_or("0");
            number.trim_start_matches('W').parse().ok()
        };
        (moment.year, moment.month, moment.day) = (next()?, next()?, next()?);
        if !time.is_empty() {
            let mut parts = time.splitn(3, ':');
            let hours: u32 = parts.next()?.parse().ok()?;
            let minutes: u32 = parts.next()?.parse().ok()?;
            let seconds: f64 = parts.next().unwrap_or("0").parse().ok()?;
            moment.time = (hours * 60 + minutes) * 60_000 + (seconds * 1000.0).round() as u32;
        }
        Some(moment)
    }

    fn part(self, part: Part) -> u32 {
        let hour = self.time / 3_600_000;
        match part {
            Part::Day => self.day,
            Part::Month | Part::MonthName | Part::Week => self.month,
            Part::Year => self.year,
            Part::Hour => hour,
            Part::HalfDayHour => (hour + 11) % 12 + 1,
            Part::HalfDay => hour / 12,
            Part::Minute => self.time / 60_000 % 60,
            Part::Second => self.time / 1000 % 60,
            Part::Millisecond => self.time % 1000,
        }
    }
}

impl Limits {
    pub(crate) fn of(e: &ElementData, kind: DateType) -> Limits {
        let moment = |name| Moment::of(kind, e.attr(name)?);
        let ty = InputType::Date(kind);
        let time = matches!(kind, DateType::Time | DateType::DateTimeLocal);
        let step = bounds(e, ty).step.filter(|_| time);
        Limits {
            min: moment("min"),
            max: moment("max"),
            step: step.map(|seconds| (seconds * 1000.0).round().max(1.0) as u64),
            base: moment("min")
                .or_else(|| moment("value"))
                .unwrap_or_default(),
        }
    }
}

// ----- The entry -----

/// What the user entered in a date or time field.
#[derive(Clone, Debug)]
pub(crate) struct DateEntry {
    kind: DateType,
    parts: Vec<(Part, Option<u32>)>,
    /// The part that the keys change.
    active: usize,
    /// The number of digits typed into the active part, and their number.
    typed: Option<(u32, u32)>,
    /// The value that the parts give; empty if a part is missing.
    value: String,
    format: DateFormat,
}

impl DateEntry {
    /// The entry of the field `e` of type `kind` with the state `state`: the one that the
    /// user is at, or a new one if a script or an attribute gave the field another value
    /// or other parts. The active part stays.
    pub(crate) fn of(e: &ElementData, kind: DateType, state: &ControlState) -> DateEntry {
        let limits = Limits::of(e, kind);
        let ty = ControlType::Input(InputType::Date(kind));
        let value = sanitize_value(e, ty, state.edit.text());
        let new = DateEntry::with_format(kind, &value, &limits, system_format().clone());
        match state.date.as_deref() {
            // An entry of a value with seconds keeps them.
            Some(old)
                if old.kind == kind
                    && old.value == value
                    && new.parts.iter().all(|(part, _)| old.has(*part)) =>
            {
                old.clone()
            }
            Some(old) => DateEntry {
                active: old.active.min(new.parts.len().saturating_sub(1)),
                ..new
            },
            None => new,
        }
    }

    fn has(&self, part: Part) -> bool {
        self.parts.iter().any(|(p, _)| *p == part)
    }

    fn with_format(kind: DateType, value: &str, limits: &Limits, format: DateFormat) -> DateEntry {
        let moment = Moment::of(kind, value);
        let time = moment.map_or(0, |m| m.time);
        // Seconds show if a value or a step can have them.
        let has = |unit: u32| {
            let part_of = |t: u32| !t.is_multiple_of(unit);
            limits
                .step
                .is_some_and(|s| !s.is_multiple_of(u64::from(unit)))
                || part_of(time)
                || limits.min.is_some_and(|m| part_of(m.time))
        };
        let mut parts = Vec::new();
        match kind {
            DateType::Month => parts.extend([Part::MonthName, Part::Year]),
            DateType::Week => parts.extend([Part::Week, Part::Year]),
            DateType::Date | DateType::DateTimeLocal => {
                parts.extend(format.date.iter().filter_map(|piece| match piece {
                    Piece::Part(part) => Some(*part),
                    Piece::Text(_) => None,
                }));
            }
            DateType::Time => {}
        }
        if matches!(kind, DateType::Time | DateType::DateTimeLocal) {
            parts.push(if format.half_days {
                Part::HalfDayHour
            } else {
                Part::Hour
            });
            parts.push(Part::Minute);
            if has(60_000) {
                parts.push(Part::Second);
            }
            if has(1000) {
                parts.push(Part::Millisecond);
            }
            if format.half_days {
                parts.push(Part::HalfDay);
            }
        }
        DateEntry {
            kind,
            parts: parts
                .into_iter()
                .map(|part| (part, moment.map(|m| m.part(part))))
                .collect(),
            active: 0,
            typed: None,
            value: moment.map(|_| value.to_owned()).unwrap_or_default(),
            format,
        }
    }

    /// The value of the parts: empty if one is missing or no such date exists.
    pub(crate) fn value(&self) -> &str {
        &self.value
    }

    /// True if the user filled a part, and the parts give no value.
    pub(crate) fn is_incomplete(&self) -> bool {
        self.value.is_empty() && self.parts.iter().any(|(_, value)| value.is_some())
    }

    /// True if the parts have the numbers of those of `other`.
    pub(crate) fn has_same_numbers(&self, other: &DateEntry) -> bool {
        self.parts == other.parts
    }

    /// Takes a time that the user picked, in ms since 1970 in UTC, without what is smaller
    /// than the last part.
    pub(crate) fn put(&mut self, time: f64, limits: &Limits) {
        let unit = if self.has(Part::Millisecond) {
            1.0
        } else if self.has(Part::Second) {
            1000.0
        } else {
            60_000.0
        };
        let value = from_date(InputType::Date(self.kind), (time / unit).floor() * unit);
        let new = DateEntry::with_format(self.kind, &value, limits, self.format.clone());
        *self = DateEntry {
            active: self.active.min(new.parts.len().saturating_sub(1)),
            ..new
        };
    }

    /// Makes the first part the active one, or the last.
    pub(crate) fn enter(&mut self, last: bool) {
        self.go(if last {
            self.parts.len().saturating_sub(1)
        } else {
            0
        });
    }

    /// Makes the part that the piece `index` of [`DateEntry::field`] shows the active one.
    /// False if that piece is the text between two parts.
    pub(crate) fn go_to_piece(&mut self, index: usize) -> bool {
        let pieces = self.pieces();
        let is_part = |piece: &Piece| matches!(piece, Piece::Part(_));
        if !pieces.get(index).is_some_and(is_part) {
            return false;
        }
        self.go(pieces.iter().take(index).filter(|&p| is_part(p)).count());
        true
    }

    fn go(&mut self, index: usize) {
        self.finish_part();
        self.active = index.min(self.parts.len().saturating_sub(1));
    }

    /// Makes the next part the active one, or the one before. False if there is
    /// none.
    pub(crate) fn step_part(&mut self, back: bool) -> bool {
        self.finish_part();
        let to = if back {
            self.active.checked_sub(1)
        } else {
            Some(self.active + 1).filter(|&to| to < self.parts.len())
        };
        if let Some(to) = to {
            self.active = to;
        }
        to.is_some()
    }

    /// The user leaves the active part: a typed 0 becomes the least number.
    pub(crate) fn finish_part(&mut self) {
        let typed = self.typed.take();
        if typed.is_some()
            && let Some((part, value @ None)) = self.parts.get_mut(self.active)
        {
            *value = Some(part.range().0);
            self.update();
        }
    }

    /// The field became fixed while the user typed: what was typed is over.
    pub(crate) fn forget_typed(&mut self) {
        self.typed = None;
    }

    /// Empties the active part, or `all` parts.
    pub(crate) fn clear(&mut self, all: bool) {
        self.typed = None;
        for (index, (_, value)) in self.parts.iter_mut().enumerate() {
            if all || index == self.active {
                *value = None;
            }
        }
        self.update();
    }

    /// The user typed the character `c`. False if the part does not take it.
    pub(crate) fn type_character(&mut self, c: char, limits: &Limits) -> bool {
        let Some(&(part, value)) = self.parts.get(self.active) else {
            return false;
        };
        if let Some(digit) = c.to_digit(10) {
            if part == Part::HalfDay {
                return false;
            }
            self.type_digit(part, digit, limits);
            return true;
        }
        if c.is_alphabetic() {
            let names: &[&str] = match part {
                Part::MonthName => &MONTH_NAMES,
                Part::HalfDay => &HALF_DAYS,
                _ => return false,
            };
            let least = part.range().0;
            let after = value.map_or(0, |v| (v - least + 1) as usize);
            let starts = |index: &usize| {
                let name = names.get(index % names.len()).copied().unwrap_or_default();
                name.starts_with(c.to_ascii_uppercase())
            };
            let Some(found) = (after..after + names.len()).find(starts) else {
                return false;
            };
            self.set(Some((found % names.len()) as u32 + least));
            return true;
        }
        // A separator ends the part.
        if self.typed.is_some() {
            self.step_part(false);
        }
        true
    }

    fn type_digit(&mut self, part: Part, digit: u32, limits: &Limits) {
        let (least, mut greatest) = part.range();
        if part == Part::Year
            && let Some(max) = limits.max
        {
            greatest = max.year.max(1);
        }
        let (count, number) = self.typed.unwrap_or_default();
        let (mut count, mut number) = (count + 1, number * 10 + digit);
        if number > greatest {
            (count, number) = (1, digit);
        }
        self.set((number >= least).then_some(number));
        self.typed = Some((count, number));
        if count >= part.digits() || number.saturating_mul(10) > greatest {
            self.finish_part();
            self.step_part(false);
        }
    }

    /// An arrow: the next number of the active part, or the one before (`down`),
    /// around from the last to the first. `this_year` is what an empty year starts
    /// with.
    pub(crate) fn step(&mut self, down: bool, limits: &Limits, this_year: u32) {
        self.typed = None;
        let Some(&(part, value)) = self.parts.get(self.active) else {
            return;
        };
        let (least, greatest) = Self::range(part, limits);
        if part == Part::Year {
            let next = match value {
                None => this_year,
                Some(year) if down => year.saturating_sub(1),
                Some(year) => year.saturating_add(1),
            };
            self.set(Some(next.clamp(least, greatest)));
            return;
        }
        let Some(step) = step_of(part, limits) else {
            return;
        };
        let base = limits.base.part(part) % step;
        // The least number that is on a step and not below `from`.
        let above = |from: u32| from + (base + step - from % step) % step;
        let first = above(least);
        if first > greatest {
            return;
        }
        let last = greatest - (greatest - first) % step;
        let next = match (value, down) {
            (None, false) => first,
            (Some(v), false) => Some(above(v + 1)).filter(|&n| n <= last).unwrap_or(first),
            (Some(v), true) if v > first => {
                let to = v.min(last + step) - 1;
                to - (to - first) % step
            }
            (_, true) => last,
        };
        self.set(Some(next));
    }

    /// The numbers that part `part` can have between `min` and `max`: those limits
    /// count where all greater parts have one number.
    fn range(part: Part, limits: &Limits) -> (u32, u32) {
        let (mut least, mut greatest) = part.range();
        let (min, max) = (limits.min, limits.max);
        let same = |of: fn(Moment) -> (u32, u32, u32)| matches!((min, max), (Some(min), Some(max)) if of(min) == of(max));
        let bounded = match part {
            Part::Year => true,
            Part::Month | Part::MonthName | Part::Week => same(|m| (m.year, 0, 0)),
            Part::Day => same(|m| (m.year, m.month, 0)),
            Part::Hour => same(|m| (m.year, m.month, m.day)),
            _ => false,
        };
        if bounded {
            least = min.map_or(least, |m| m.part(part).max(least));
            greatest = max.map_or(greatest, |m| m.part(part).min(greatest));
        }
        if least > greatest {
            return part.range();
        }
        (least, greatest)
    }

    fn set(&mut self, value: Option<u32>) {
        if let Some(part) = self.parts.get_mut(self.active) {
            part.1 = value;
        }
        self.update();
    }

    fn get(&self, part: Part) -> Option<u32> {
        self.parts.iter().find(|(p, _)| *p == part)?.1
    }

    /// Computes the value again.
    fn update(&mut self) {
        self.value = self
            .written()
            .and_then(|value| normalized_date(self.kind, &value))
            .unwrap_or_default();
    }

    /// The parts as a value string, which can be an impossible date.
    fn written(&self) -> Option<String> {
        let date = || {
            let (year, month) = (self.get(Part::Year)?, self.get(Part::Month)?);
            Some(format!("{year:04}-{month:02}-{:02}", self.get(Part::Day)?))
        };
        Some(match self.kind {
            DateType::Date => date()?,
            DateType::Month => {
                let month = self.get(Part::MonthName)?;
                format!("{:04}-{month:02}", self.get(Part::Year)?)
            }
            DateType::Week => {
                let week = self.get(Part::Week)?;
                format!("{:04}-W{week:02}", self.get(Part::Year)?)
            }
            DateType::Time => time_text(self.time()?, true),
            DateType::DateTimeLocal => format!("{}T{}", date()?, time_text(self.time()?, false)),
        })
    }

    /// The time of day in milliseconds. Empty seconds count as 0.
    fn time(&self) -> Option<f64> {
        let hour = match self.get(Part::HalfDayHour) {
            Some(hour) => hour % 12 + self.get(Part::HalfDay)? * 12,
            None => self.get(Part::Hour)?,
        };
        let minutes = hour * 60 + self.get(Part::Minute)?;
        let seconds = minutes * 60 + self.get(Part::Second).unwrap_or(0);
        Some(f64::from(
            seconds * 1000 + self.get(Part::Millisecond).unwrap_or(0),
        ))
    }

    // ----- For layout -----

    /// The field as layout sees it. `active`: the active part shows.
    pub(crate) fn field(&self, active: bool) -> DateField {
        let mut pieces: Vec<DatePiece> = Vec::new();
        let mut parts = self.parts.iter();
        for piece in self.pieces() {
            pieces.push(match piece {
                Piece::Text(text) => DatePiece {
                    text,
                    widest: Vec::new(),
                },
                Piece::Part(part) => {
                    let value = parts.next().and_then(|(_, value)| *value);
                    DatePiece {
                        text: value.map_or_else(
                            || part.placeholder(self.kind).to_owned(),
                            |value| part.text(value),
                        ),
                        widest: part.widest(self.kind),
                    }
                }
            });
        }
        DateField {
            pieces,
            active: active.then_some(self.active),
            clock: self.kind == DateType::Time,
        }
    }

    /// The parts with the texts around them.
    fn pieces(&self) -> Vec<Piece> {
        let text = |text: &str| Piece::Text(text.to_owned());
        let mut pieces = Vec::new();
        match self.kind {
            DateType::Month => {
                pieces.extend([
                    Piece::Part(Part::MonthName),
                    text(" "),
                    Piece::Part(Part::Year),
                ]);
            }
            DateType::Week => {
                pieces.extend([
                    text("Week "),
                    Piece::Part(Part::Week),
                    text(", "),
                    Piece::Part(Part::Year),
                ]);
            }
            DateType::Date => pieces.clone_from(&self.format.date),
            DateType::DateTimeLocal => {
                pieces.clone_from(&self.format.date);
                pieces.push(text(", "));
            }
            DateType::Time => {}
        }
        for &(part, _) in &self.parts {
            match part {
                Part::Hour | Part::HalfDayHour => {}
                Part::Minute | Part::Second => pieces.push(text(":")),
                Part::Millisecond => pieces.push(text(".")),
                Part::HalfDay => pieces.push(text(" ")),
                _ => continue,
            }
            pieces.push(Piece::Part(part));
        }
        pieces
    }
}

/// The step of an arrow in `part` of a time; `None` if the step of the control
/// leaves the part one number.
fn step_of(part: Part, limits: &Limits) -> Option<u32> {
    let (unit, count): (u64, u64) = match part {
        Part::Hour => (3_600_000, 24),
        Part::Minute => (60_000, 60),
        Part::Second => (1000, 60),
        Part::Millisecond => (1, 1000),
        _ => return Some(1),
    };
    let Some(step) = limits.step else {
        return Some(1);
    };
    if part != Part::Hour && step.is_multiple_of(unit * count) {
        return None;
    }
    let steps = step / unit;
    if step.is_multiple_of(unit) && count.is_multiple_of(steps) {
        return u32::try_from(steps).ok();
    }
    Some(1)
}

/// The year now (UTC), for an empty year.
pub(crate) fn this_year() -> u32 {
    let since = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    let days = since.map_or(0, |time| time.as_secs() / 86_400);
    let (year, _, _) = civil_from_days(i64::try_from(days).unwrap_or(0));
    u32::try_from(year).unwrap_or(1970)
}

#[cfg(test)]
mod tests {
    use swb_dom::{local_name, parse_html};

    use super::*;

    /// A field with the attributes `attrs`, and the keys that a test presses.
    struct Field {
        entry: DateEntry,
        limits: Limits,
    }

    fn croatian() -> DateFormat {
        DateFormat::from_patterns("dd.MM.y.", "HH:mm").expect("a date")
    }

    impl Field {
        fn new(kind: DateType, attrs: &str) -> Field {
            Field::with(kind, attrs, croatian())
        }

        fn with(kind: DateType, attrs: &str, format: DateFormat) -> Field {
            let doc = parse_html(&format!("<input {attrs}>"));
            let input = doc
                .descendants(swb_dom::NodeId::DOCUMENT)
                .find(|&n| doc.is_html_element(n, &local_name!("input")))
                .expect("an input");
            let e = doc.element(input).expect("an element");
            let limits = Limits::of(e, kind);
            let entry =
                DateEntry::with_format(kind, e.attr("value").unwrap_or(""), &limits, format);
            Field { entry, limits }
        }

        /// The values after each of `keys`: `^` and `v` are the arrows up and down,
        /// `<` and `>` those to the sides, `x` is Backspace. `!` is an incomplete
        /// entry.
        fn keys(&mut self, keys: &str) -> Vec<String> {
            keys.chars()
                .map(|key| {
                    match key {
                        '^' | 'v' => self.entry.step(key == 'v', &self.limits, 2026),
                        '<' | '>' => {
                            self.entry.step_part(key == '<');
                        }
                        'x' => self.entry.clear(false),
                        c => {
                            self.entry.type_character(c, &self.limits);
                        }
                    }
                    if self.entry.is_incomplete() {
                        "!".to_owned()
                    } else {
                        self.entry.value().to_owned()
                    }
                })
                .collect()
        }

        fn shown(&self) -> String {
            let field = self.entry.field(true);
            field.pieces.iter().map(|piece| &*piece.text).collect()
        }
    }

    /// The values that Chrome 159 has after these keys.
    #[test]
    fn keys_as_in_chrome() {
        use DateType::{Date, DateTimeLocal, Month, Time, Week};
        for (kind, attrs, keys, values) in [
            (
                Date,
                "",
                "30122026",
                "! ! ! ! 0002-12-30 0020-12-30 0202-12-30 2026-12-30",
            ),
            (
                Date,
                "value=2026-12-30",
                "^v>^^",
                "2026-12-31 2026-12-30 2026-12-30 2026-01-30 !",
            ),
            (Date, "", "^>^>^", "! ! ! ! 2026-01-01"),
            (Date, "", "v>v>v", "! ! ! ! 2026-12-31"),
            (
                Date,
                "value=2026-01-31",
                ">^^<^",
                "2026-01-31 ! 2026-03-31 2026-03-31 2026-03-01",
            ),
            (Date, "", "45919", "! ! 0009-05-04 0091-05-04 0919-05-04"),
            (Date, "", "0>1>5", " ! ! ! 0005-01-01"),
            (Date, "", "a.", " "),
            (Date, "value=2026-12-30", "x>3", "! ! !"),
            (Date, "value=2026-12-30", "1", "2026-12-01"),
            (
                Date,
                "value=2026-06-15 min=2026-06-10 max=2026-06-20",
                "^>^>^",
                "2026-06-16 2026-06-16 2026-06-16 2026-06-16 2026-06-16",
            ),
            (
                Date,
                "value=2026-06-15 step=7",
                "^^",
                "2026-06-16 2026-06-17",
            ),
            (Time, "", "1405", "! ! 14:00 14:05"),
            (
                Time,
                "value=14:05",
                "^>^vx7>",
                "15:05 15:05 15:06 15:05 ! 15:07 15:07",
            ),
            (Time, "value=23:59", "^>^", "00:59 00:59 00:00"),
            (Time, "step=1", "987", "! 09:08 09:08:07"),
            (
                Time,
                "value=14:05 step=900",
                "^>^^v",
                "15:05 15:05 15:20 15:35 15:20",
            ),
            (Time, "step=900", "^>^vv", "! ! 00:00 00:45 00:30"),
            (Time, "value=14:05 step=3600", "^>^", "15:05 15:05 15:05"),
            (
                Time,
                "value=14:05 min=13:00 max=15:30",
                "^^^",
                "15:05 13:05 14:05",
            ),
            (Time, "value=14:05:06", ">>^", "14:05:06 14:05:06 14:05:06"),
            (
                Time,
                "value=14:05:06.5",
                ">>>^1",
                "14:05:06.5 14:05:06.5 14:05:06.5 14:05:06.5 14:05:06.001",
            ),
            (Time, "value=14:05 step=any", ">>^", "14:05 14:05 14:06"),
            (
                Month,
                "value=2026-12",
                "^^j>v",
                "2026-01 2026-02 2026-06 2026-06 2025-06",
            ),
            (Month, "", "d>20", "! ! 0002-12 0020-12"),
            (Week, "", "532026", "! ! ! 0020-W53 ! 2026-W53"),
            (Week, "value=2026-W53", "^>^", "2026-W01 2026-W01 2027-W01"),
            (Week, "", "v>v", "! ! 2026-W53"),
            (
                DateTimeLocal,
                "value=2026-12-30T10:00",
                ">>>^>^",
                "2026-12-30T10:00 2026-12-30T10:00 2026-12-30T10:00 2026-12-30T11:00 \
                 2026-12-30T11:00 2026-12-30T11:01",
            ),
        ] {
            let got = Field::new(kind, attrs).keys(keys).join(" ");
            assert_eq!(got, values, "{kind:?} {attrs} {keys}");
        }
    }

    #[test]
    fn a_limit_of_four_digits_ends_the_year() {
        let mut field = Field::new(DateType::DateTimeLocal, "max=9999-12-31T23:59");
        let values = field.keys("301220261405");
        assert_eq!(values.last().map(String::as_str), Some("2026-12-30T14:05"));
        // Without it the year takes the digits of the hour, as in Chrome.
        let mut field = Field::new(DateType::DateTimeLocal, "");
        assert_eq!(field.keys("301220261405").pop().as_deref(), Some("!"));
    }

    #[test]
    fn what_the_field_shows() {
        let shown = |kind, attrs: &str, format| Field::with(kind, attrs, format).shown();
        let american = DateFormat::default;
        assert_eq!(shown(DateType::Date, "", croatian()), "dd.mm.yyyy.");
        assert_eq!(shown(DateType::Date, "", american()), "mm/dd/yyyy");
        let day = "value=2026-01-05";
        assert_eq!(shown(DateType::Date, day, american()), "01/05/2026");
        assert_eq!(shown(DateType::Month, "", american()), "--------- ----");
        assert_eq!(
            shown(DateType::Month, "value=2026-05", american()),
            "May 2026"
        );
        assert_eq!(shown(DateType::Week, "", american()), "Week --, ----");
        assert_eq!(shown(DateType::Time, "", croatian()), "--:--");
        assert_eq!(shown(DateType::Time, "step=.5", croatian()), "--:--:--.---");
        let night = "value=00:07";
        assert_eq!(shown(DateType::Time, night, american()), "12:07 AM");
        let evening = "value=2026-01-05T21:07";
        assert_eq!(
            shown(DateType::DateTimeLocal, evening, american()),
            "01/05/2026, 09:07 PM"
        );
        let mut field = Field::with(DateType::Time, "", DateFormat::default());
        assert_eq!(field.keys("1207a").pop().as_deref(), Some("00:07"));
        assert_eq!(field.keys("p").pop().as_deref(), Some("12:07"));
    }

    #[test]
    fn patterns_of_unicode() {
        let parts = |date: &str| DateFormat::from_patterns(date, "h:mm a");
        let shown = |date: &str| {
            let format = parts(date).expect("a date");
            Field::with(DateType::Date, "", format).shown()
        };
        assert_eq!(shown("d. M. yy"), "dd. mm. yyyy");
        assert_eq!(shown("y-MM-dd"), "yyyy-mm-dd");
        assert_eq!(shown("d 'de' M 'de' y"), "dd de mm de yyyy");
        assert_eq!(shown("GGGGG y/M/d"), " yyyy/mm/dd");
        assert!(parts("d M").is_none());
        assert!(parts("d/d/M/y").is_none());
        assert!(parts("d ---------- M y").is_none());
        assert!(parts("").is_none());
    }

    #[test]
    fn extreme_attributes() {
        for attrs in [
            "step=1e300",
            "step=0.0000001",
            "step=-1",
            "min=275760-09-13 max=0001-01-01 value=275760-09-13",
            "value=0001-01-01",
        ] {
            for kind in [DateType::Date, DateType::Time, DateType::DateTimeLocal] {
                let mut field = Field::new(kind, attrs);
                field.keys("^^^^vvvv>^^vv>^^vv>vv^^>vv>99999999999<<<<<99999999");
            }
        }
    }
}
