//! Hostile cases for `Intl` (ADR 0166): very long texts in `Segmenter`,
//! `Collator`, `DisplayNames`, `ListFormat` and `DurationFormat`, in loops
//! against the deadline; long and strange locale tags; options whose
//! getters throw, change the options or collect garbage; numbers at the
//! ends of the range. A case ends with a result, an error or a termination;
//! none may panic, run far past the deadline or leave the runtime unusable.

mod common;

use std::time::Duration;

use common::{
    assert_clean, check_cases, eval_within, on_big_stack, run_in, runtime, runtime_with_heap_limit,
};
use swb_js::{ScriptError, Termination};

const DEADLINE: Duration = Duration::from_millis(300);

/// The deadline of the cases that must complete (a guard against a hang).
const LONG: Duration = Duration::from_secs(60);

/// The slack after the deadline (scheduling noise and the debug build).
const SLACK: Duration = Duration::from_millis(1500);

/// A script that never ends, or not soon, ends at the deadline, and the
/// runtime works afterwards.
fn assert_ends_at_the_deadline(source: &'static str) {
    on_big_stack(move || {
        let mut rt = runtime(false);
        let (result, elapsed) = eval_within(&mut rt, source, DEADLINE);
        assert!(
            matches!(result, Err(ScriptError::Terminated(Termination::TimeLimit))),
            "{source}: {result:?}"
        );
        assert!(elapsed < DEADLINE + SLACK, "{source}: took {elapsed:?}");
        assert_clean(&rt);
        let source = "new Intl.PluralRules('hr').select(3)";
        assert_eq!(run_in(&mut rt, source), "=> few");
    });
}

#[test]
fn long_texts_end_at_the_deadline() {
    for source in [
        // One segment for the whole text, and very many of them.
        "var s = new Intl.Segmenter('en', {granularity: 'word'}); while (true) [...s.segment('x'.repeat(5000000))]",
        "var s = new Intl.Segmenter('en'); while (true) [...s.segment('e' + '\\u0301'.repeat(5000000))]",
        "var s = new Intl.Segmenter('en'); while (true) [...s.segment('ab '.repeat(1000000))]",
        "var s = new Intl.Segmenter('en', {granularity: 'sentence'}); while (true) [...s.segment('ab. '.repeat(1000000))]",
        // The scripts with a model or a dictionary.
        "var s = new Intl.Segmenter('th', {granularity: 'word'}); while (true) [...s.segment('ภาษาไทย'.repeat(500000))]",
        "var s = new Intl.Segmenter('ja', {granularity: 'word'}); while (true) [...s.segment('東京都に住む'.repeat(500000))]",
        // A look at any place starts at a boundary near it, not at the
        // start of the text.
        "var t = 'x'.repeat(5000000), s = new Intl.Segmenter('en', {granularity: 'word'}).segment(t); while (true) s.containing(4999999)",
        "var s = new Intl.Segmenter('th', {granularity: 'word'}).segment('ก'.repeat(3000000)); while (true) s.containing(2999999)",
        "var a = 'x'.repeat(10000000), b = a + 'y', c = new Intl.Collator('hr').compare; while (true) c(a, b)",
        "var a = '1'.repeat(10000000), b = a + '2', c = new Intl.Collator('hr', {numeric: true}).compare; while (true) c(a, b)",
        "var a = 'e' + '\\u0301\\u0323'.repeat(3000000), b = a + 'y'; while (true) a.localeCompare(b, 'vi')",
        // Without a place where the comparison can start, and without an
        // equal start.
        "var a = 'a\\u0301'.repeat(500000), b = a + 'x', c = new Intl.Collator('en').compare; while (true) c(a, b)",
        "var a = '0'.repeat(3000000), b = a + '1', o = {numeric: true}; while (true) a.localeCompare(b, 'en', o)",
        "var m = '\\u0301'.repeat(3000000), a = 'a\\u0300' + m, b = 'a\\u0301' + m, c = new Intl.Collator('en').compare; while (true) c(a, b)",
        "var a = '\\u00ad'.repeat(3000000), c = new Intl.Collator('en').compare; while (true) c('a', a)",
        "var p = new Intl.PluralRules('en', {maximumSignificantDigits: 3}); while (true) p.selectRange('1e-999999999', '2e-999999999')",
        "var v = Array.from({length: 100000}, (_, i) => 'v' + (1000000 + i)).join('-'); while (true) try { new Intl.Locale('en', {variants: v}) } catch {}",
        "while (true) new Intl.Collator('hr', {sensitivity: 'base'}).compare('a', 'á')",
        "while (true) 'a'.localeCompare('b', 'zh-Hant', {numeric: true})",
        "var l = new Intl.ListFormat('hr'); while (true) l.format(Array(1000000).fill('x'))",
        "new Intl.ListFormat('hr').format({[Symbol.iterator]() { return {next() { return {value: 'x', done: false} }} }})",
        "var d = new Intl.DisplayNames('hr', {type: 'language'}), t = 'x'.repeat(5000000); while (true) try { d.of(t) } catch {}",
        "var d = new Intl.DurationFormat('hr'), t = 'P' + '1'.repeat(5000000) + 'D'; while (true) try { d.format(t) } catch {}",
        "var f = new Intl.NumberFormat('hr', {notation: 'compact'}), n = 10n ** 20000n; while (true) try { f.formatRange(n, n + 1n) } catch {}",
        "var t = 'en-' + 'abcde-'.repeat(1000000) + 'x'; while (true) try { new Intl.Locale(t) } catch {}",
        "while (true) for (var k of ['calendar', 'currency', 'timeZone', 'unit']) Intl.supportedValuesOf(k)",
    ] {
        assert_ends_at_the_deadline(source);
    }
}

/// Work that is bounded: each case ends by itself, in a time that has no
/// relation to the numbers in it.
#[test]
fn bounded_work() {
    on_big_stack(|| {
        let mut rt = runtime(false);
        for (source, expected) in [
            // The crate alone takes 16 s for one of these comparisons.
            (
                "var a = 'a\\u0301'.repeat(200000), b = a + 'x', c = new Intl.Collator('en').compare; [c(a, b), c(b, a), c(a, a + ''), a.localeCompare(b, 'hr')].join()",
                "=> -1,1,0,-1",
            ),
            (
                "var a = '0'.repeat(200000), c = new Intl.Collator('en', {numeric: true}).compare; [c(a + '1', a + '2'), c(a + '10', a + '9'), c(a, '0')].join()",
                "=> -1,1,0",
            ),
            (
                "var m = '\\u0301'.repeat(200000), c = new Intl.Collator('en').compare; [c('a\\u0300' + m, 'a\\u0301' + m), c('a' + m + 'b', 'a' + m + 'c')].join()",
                "=> 1,-1",
            ),
            (
                "var p = new Intl.PluralRules('en', {maximumSignificantDigits: 3}); [p.selectRange('1e-999999999', '2'), new Intl.PluralRules('fr', {minimumSignificantDigits: 3}).selectRange('1e-999999999', '1e-9')].join()",
                "=> other,one",
            ),
            // Chromium has the same limit, 182 characters.
            (
                "var v = n => { try { return new Intl.Locale('en', {variants: Array.from({length: n}, (_, i) => 'v' + (1000000 + i)).join('-')}).toString().length } catch (e) { return e.name } }; [v(1), v(19), v(20), v(30), v(100000)].join()",
                "=> 11,173,182,RangeError,RangeError",
            ),
            // The parser of the keywords is quadratic too.
            (
                "var c = n => { try { return new Intl.Locale('en', {calendar: 'abc-'.repeat(n) + 'abc'}).toString().length } catch (e) { return e.name } }; [c(900), c(1000000)].join()",
                "=> 3611,RangeError",
            ),
            // From the end to the start, and always near the end.
            (
                "var s = 'x'.repeat(100000), g = new Intl.Segmenter().segment(s), n = 0; for (var i = s.length - 1; i >= 0; i--) n += g.containing(i).segment.length; n",
                "=> 100000",
            ),
        ] {
            let start = std::time::Instant::now();
            assert_eq!(run_in(&mut rt, source), expected, "{source}");
            let elapsed = start.elapsed();
            assert!(elapsed < Duration::from_secs(10), "{source}: {elapsed:?}");
        }
        assert_clean(&rt);
    });
}

/// What the objects keep counts to the limit of the heap.
#[test]
fn kept_objects_reach_the_heap_limit() {
    on_big_stack(|| {
        for source in [
            "var k = [], c = 'abc-'.repeat(900) + 'abc'; while (true) k.push(new Intl.Locale('en', {calendar: c}))",
            "var k = [], s = 'ab'.repeat(5000), g = new Intl.Segmenter(); while (true) { var i = g.segment(s)[Symbol.iterator](); i.next(); k.push(i) }",
            "var k = [], s = 'ab'.repeat(5000), g = new Intl.Segmenter(); while (true) { var i = g.segment(s); i.containing(9); k.push(i) }",
        ] {
            let mut rt = runtime_with_heap_limit(64, false);
            let (result, _) = eval_within(&mut rt, source, LONG);
            assert!(
                matches!(result, Err(ScriptError::Terminated(Termination::HeapLimit))),
                "{source}: {result:?}"
            );
            assert_clean(&rt);
        }
    });
}

/// The cases end by themselves, soon.
#[test]
fn strange_tags() {
    on_big_stack(|| {
        let mut rt = runtime(false);
        let tags = [
            "'en-' + Array.from({length: 100000}, (_, i) => 'v' + String(10000 + i).slice(-5)).join('-')",
            "'en-u-' + Array.from({length: 50000}, (_, i) => 'x' + i % 10 + '-abc').join('-')",
            "'en-x' + '-a'.repeat(500000)",
            "'en-t-' + 'de-'.repeat(100000) + 'k0-abc'",
            "'x'.repeat(10000000)",
            "'-'.repeat(1000000)",
            "'\\ud800'",
            "'en\\0'",
            "'ｅｎ'",
            "'en-u-nu-' + 'latn-'.repeat(10000) + 'arab'",
            "'en-u-ca-gregory-hc-h23-kn-co-phonebk-nu-arab-tz-utc-va-posix-rg-hrzzzz-sd-hr01'",
            "'art-lojban'",
            "'i-klingon'",
            "'und'",
            "'mul-Zzzz-ZZ'",
        ];
        for tag in tags {
            for name in [
                "Collator",
                "DateTimeFormat",
                "DurationFormat",
                "ListFormat",
                "Locale",
                "NumberFormat",
                "PluralRules",
                "RelativeTimeFormat",
                "Segmenter",
            ] {
                let source = format!(
                    "try {{ var o = new Intl.{name}({tag}); (o.resolvedOptions ? o.resolvedOptions().locale : o.maximize() + '' + o.getWeekInfo()).length }} catch (e) {{ e.name }}"
                );
                let (result, elapsed) = eval_within(&mut rt, &source, LONG);
                assert!(result.is_ok(), "{source}: {result:?}");
                assert!(elapsed < LONG / 4, "{source}: {elapsed:?}");
            }
        }
        assert_clean(&rt);
    });
}

#[test]
fn getters_of_the_options() {
    check_cases(&[
        // Each getter is read once, in the stress mode with a collection
        // between; a getter that throws ends the call.
        (
            "for (var n of ['Collator', 'DateTimeFormat', 'DisplayNames', 'DurationFormat', 'ListFormat', 'NumberFormat', 'PluralRules', 'RelativeTimeFormat', 'Segmenter']) {
                var seen = [], last;
                var o = new Proxy({}, {get(t, k) { gc(); seen.push(k); return k == 'type' && n == 'DisplayNames' ? 'region' : undefined }});
                new Intl[n]('hr', o);
                var count = 0;
                for (var i = 0; i < seen.length; i++) {
                    var p = new Proxy({}, {get(t, k) { if (k == seen[i]) throw k; return k == 'type' && n == 'DisplayNames' ? 'region' : undefined }});
                    try { new Intl[n]('hr', p) } catch (e) { count += e === seen[i] }
                }
                print(n, count == seen.length, new Set(seen).size == seen.length);
            }",
            "Collator true true\nDateTimeFormat true true\nDisplayNames true true\nDurationFormat true true\nListFormat true true\nNumberFormat true true\nPluralRules true true\nRelativeTimeFormat true true\nSegmenter true true",
        ),
        // A getter that changes what is read after it.
        (
            "var o = {get localeMatcher() { o.type = 'ordinal'; gc() }, type: 'cardinal'}; print(new Intl.PluralRules('en', o).select(2))",
            "two",
        ),
        (
            "var o = {get style() { delete o.type; gc(); return 'long' }, type: 'unit'}; print(new Intl.ListFormat('en', o).format(['a', 'b']))",
            "a, b",
        ),
        // Text conversions that change the objects in use.
        (
            "var l = ['hr', {toString() { l.length = 0; gc(); return 'de' }}, 'ja']; print(Intl.getCanonicalLocales(l))",
            "hr,de",
        ),
        (
            "var d = {get days() { d.hours = 5; gc(); return 1 }, hours: 1}; print(new Intl.DurationFormat('en').format(d))",
            "1 day, 5 hr",
        ),
        (
            "try { new Intl.DurationFormat('en').format({days: 1, get hours() { throw 7 }}) } catch (e) { print(e) }",
            "7",
        ),
        (
            "var i = {[Symbol.iterator]() { return {next() { gc(); return {done: false, value: 5} }, return() { print('closed'); return {} }} }}; try { new Intl.ListFormat('en').format(i) } catch (e) { print(e.name) }",
            "closed\nTypeError",
        ),
        // The iterator of the segments stays alive without the others.
        (
            "var i = new Intl.Segmenter('en').segment('ab' + 'c')[Symbol.iterator](); gc(); var r = ''; for (var s of i) { gc(); r += s.segment + s.index + s.input } print(r)",
            "a0abcb1abcc2abc",
        ),
    ]);
}

#[test]
fn numbers_at_the_ends_of_the_range() {
    on_big_stack(|| {
        let mut rt = runtime(false);
        let source = "
            var values = [NaN, Infinity, -Infinity, 0, -0, 5e-324, -5e-324, 1.7976931348623157e308, 1e21, 10n ** 400n, -(10n ** 400n), '1e400', '-1e-400', '9'.repeat(1000)];
            var options = [{}, {notation: 'compact'}, {notation: 'compact', compactDisplay: 'long', minimumFractionDigits: 20}, {notation: 'scientific'}, {notation: 'engineering', maximumSignificantDigits: 21},
              {style: 'percent'}, {style: 'currency', currency: 'XXX', currencyDisplay: 'name'}, {style: 'currency', currency: 'EUR', currencySign: 'accounting', signDisplay: 'always'},
              {style: 'unit', unit: 'acre-per-year', unitDisplay: 'long'}, {maximumFractionDigits: 100, minimumFractionDigits: 100}, {minimumIntegerDigits: 21, useGrouping: 'min2'},
              {roundingIncrement: 5000, maximumFractionDigits: 20, minimumFractionDigits: 20}];
            var n = 0;
            for (var l of ['en', 'hr', 'ar-EG', 'hi', 'ja']) for (var o of options) {
              var f = new Intl.NumberFormat(l, o), p = new Intl.PluralRules(l, {maximumFractionDigits: 20});
              for (var a of values) { n += f.format(a).length > 0; f.formatToParts(a);
                if (typeof a == 'number') { p.select(a); new Intl.RelativeTimeFormat(l).format; if (isFinite(a)) new Intl.RelativeTimeFormat(l).format(a, 'day') }
                for (var b of values) try { n += f.formatRange(a, b).length > 0; f.formatRangeToParts(a, b) } catch (e) { if (e.name != 'RangeError') throw e } }
            }
            var d = new Intl.DateTimeFormat('hr', {dateStyle: 'full', timeStyle: 'full', timeZone: 'UTC'});
            for (var a of [-864e13, 0, 864e13]) for (var b of [-864e13, 0, 864e13]) n += d.formatRange(a, b).length > 0;
            n > 1000";
        let (result, _) = eval_within(&mut rt, source, LONG);
        assert_eq!(result, Ok(swb_js::Value::Bool(true)));
        assert_clean(&rt);
    });
}
