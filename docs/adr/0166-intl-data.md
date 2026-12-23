# ADR 0166: `Intl` for all languages: ICU4X and a pack of CLDR data

- Status: accepted (2026-12-23)
- Applies to: `crates/js/src/intl/`, `crates/js/src/builtins/intl*.rs`,
  `crates/js/data/`
- Extends: ADR 0027 section 10

## Context

`Intl` had `DateTimeFormat`, `NumberFormat` and `RelativeTimeFormat` for
English (ADR 0027 section 10). x.com, open.spotify.com, notion.com and
duckduckgo.com also need `Segmenter`, `Locale`, `Collator` and `ListFormat`,
and `toLocaleString('hr-HR')` gave English text. Rules and tables for some 80
languages cannot be written by hand: they are data of Unicode (CLDR, UCA).

## Decision

**1. ICU4X at run time for the algorithms.** The crates `icu_segmenter`,
`icu_collator`, `icu_plurals`, `icu_list` and `icu_locale`, and
`fixed_decimal`, with their compiled data, do word and sentence boundaries,
collation, plural rules, lists and the aliases and likely subtags of tags.
The license is Unicode-3.0, which `deny.toml` allows. `url` already brings
some ICU4X crates, so there is one version of each.

ICU4X is a Unicode library, not a browser or a JavaScript engine, so ADR
0025 does not exclude it. The crates that wrap ECMA-402 for other engines
were not opened.

**2. The line 2.3 is pinned (`~2.3`).** It has CLDR 48, as Chromium 159 does.
ICU4X 2.4 has CLDR 49 and gives other results. Upgrade the crates together,
and with the Chromium of the measurements.

**3. A pack of CLDR data for the formats.** ICU4X formats dates by its own
"semantic skeletons", which cannot express every combination of options of
ECMA-402, and its number formats have no names of units or compact currencies.
So the formats keep the code of ADR 0027, and `crates/js/src/intl/cldr.pack`
(1.2 MB) has the patterns, names and symbols of 77 locales (`cldr.rs`
describes the format). A section of a locale is decompressed at its first use.

`crates/js/data/gen-intl-pack.py` makes the pack from two sources:

- the JSON form of CLDR in the crate `rhoella-cldr` 0.2.43 (downloaded for the
  generator only, no dependency of swb). It has CLDR 49;
- `crates/js/data/measure-intl.js`, a black-box measurement in Chromium 159
  (ADR 0021): symbols, names of months, days, currencies, units, languages
  and regions, and samples of the patterns. Where they differ from the
  package, the measured value counts. So the results are those of CLDR 48.

To make the pack again: `python3 -I gen-intl-pack.py codes CLDR_DIR` prints
the variables that `measure-intl.js` needs besides `LOCALES`; run the three
together in a page of Chromium and save `out`; then run `python3 -I
gen-intl-pack.py CLDR_DIR MEASURED_JSON cldr.pack`.

**4. English keeps its tables.** `en`, `en-US` and `en-GB` use `data.rs` as
before; the pack only adds what these tables lack (compact patterns, parts of
the day, ranges).

**5. Models for Thai, Lao, Khmer and Burmese words,** and the dictionary for
Chinese and Japanese. The dictionaries for all scripts would add 1.4 MB
and agree with Chromium in no more of the measured texts.

**6. macOS only for the existing functions.** The constant
`intl::locale::EXTENDED` gives `DateTimeFormat`, `NumberFormat`,
`RelativeTimeFormat`, `DurationFormat` and the `toLocaleString` methods their
locales beyond English on macOS (`docs/macos-port.md`). The new constructors
have all locales on all systems, and so do the new options in English. The
constant also decides whether `localeCompare` and the `toLocaleString` of
arrays and typed arrays use `locales` and `options`, and two corrections of
the English formats (`USDNaN` without a space, `MB/s` for a compound unit).

**7. Which locales a constructor has** is a table too (`available.txt`,
`regions.txt`, `values.txt`): `supportedLocalesOf`, `supportedValuesOf` and
the members of `Intl.Locale` as measured.

**8. Limits.** The text of a `Segmenter` is segmented in windows of 4,096
code units (longer ones for a longer segment), of which at most 4,096
segments are kept. Words found by the models and the dictionary are charged by
their real cost.

`icu_collator` needs time in proportion to the square of the length after an
equal start without a place where it can begin (letters with marks, digits with
`numeric`) and for a long run of marks (16 s for 200,000 units; Chromium 1 ms).
So the comparison of texts of more than 256 units is bounded
(`collator_long.rs`): the equal start is skipped up to a boundary near the first
difference, the first 512 units decide if their letters differ, and the rest
is linear and charged before it is done. A test compares the result with the
crate's for random texts in 13 languages. The order differs from Chromium in
three cases:

- of more than 256 marks on one character the first 256 are compared;
- without a space, comma or semicolon in the 128 units before the first
  difference, the comparison starts at a letter at least 32 units before it.
  A text that consists only of one contraction after the other in another way
  than one repeated letter could give another order (no case is known);
- after 1,048,576 units without a different letter, the longer text is greater.

A number with more than 1,048,576 digits is a `RangeError` in
`selectRange`, as in `formatRange`.

A tag whose language, script, region and variants have more than 182 characters
is not valid, as in Chromium; the options of `Intl.Locale` have the same limit.
A list of more than 1,000 subtags in a tag or an option of `Intl.Locale` is not
valid either (Chromium takes it, but needs 40 s for 100,000 attributes).

## Consequences

The stripped release binary of the shell `swb-js` grows from 5.0 MB to
10.7 MB: about 1.2 MB is the pack, the rest the data and code of ICU4X (the
models for word breaks and the collation tables are the largest parts).
The object `Intl` is created at its first read, with the marker of the lazy
interfaces (ADR 0028, `host/lazy.rs`): its constructors would add more than
20 KB to the heap of each new page, which has a goal of about 500 KB. Nothing is read at the start: an empty script takes 5.2 ms instead of 4.9 ms,
the first number and date in Croatian 1.6 ms more. The sections of all locales
together have 4.2 MB when decompressed; a page uses some of one or two locales.

Speed (100,000 short strings, Apple silicon): `localeCompare` without arguments
stays at 46 ms (it does not use ICU4X); a sort with it stays at 0.81 s, and
with `Intl.Collator` it takes 0.27 s to 0.31 s. Formatting numbers and dates in
English takes 15 % to 20 % longer than before (0.8 µs each), and `new
Intl.NumberFormat` 1.4 µs instead of 0.7 µs.

Not as in Chromium 159:

- only the Gregorian calendar (`fa`, `th` and `ar-SA` have other defaults
  there); `resolvedOptions().calendar` is `gregory`;
- `ak`, `am`, `kok`, `ml`, `pa`, `sd`, `te` and `uz` are not in the package and
  resolve to `en-US` in the formats;
- Chromium has no names for `bs`, `az` and `kk` and gives month names such as
  `M01`; swb has those of CLDR;
- some patterns of ranges of dates, the short names of a month in `es-US`, and
  a few relative times are those of CLDR 49;
- the English generic names of time zones are the offset (ADR 0027);
- a numeric unit of `DurationFormat` after units with names follows the
  specification (`1 hr, 5`); Chromium writes `1 hr:5`;
- some old names of time zones in a tag (`-u-tz-est`) are not replaced.

The default locale stays `en-US`: the language of the system is not read.

## Alternatives

- ICU4X for all formats: see 3; it would also mean a second set of rules
  beside the measured ones for English.
- Data of the operating system (`NSLocale`, ICU of macOS): needs `unsafe`,
  differs with the system's version and from Linux.
