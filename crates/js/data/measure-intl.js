// Prints what `gen-intl-pack.py` needs from Chromium, as JSON (black-box
// measurement, ADR 0021 and 0066). Run it in the page of a Chromium of the
// CLDR release of the ICU4X crates, with the variable LOCALES set to the
// list of the locales, ZONES to pairs of a metazone and a zone in it, and
// CODES to the codes that can have a name (`gen-intl-pack.py codes
// CLDR_DIR` prints the last two); the JSON is in the variable `out` after
// it.
//
// The CLDR package that the generator reads is of another CLDR release than
// Chromium, so this measures what differs between releases. The package also
// has no stand-alone and no narrow names, no short day periods, no pattern
// for a date with a time of day, and no text for NaN. The samples of the
// skeletons show where the patterns of its CLDR release differ from those
// of Chromium.
const range = n => Array.from({ length: n }, (_, i) => i);
const number_parts = (tag, o, x) =>
  new Intl.NumberFormat(tag, o).formatToParts(x).map(p => [p.type, p.value]);
// The first of some numbers in each plural category.
const by_category = (locale, numbers) => {
  const rules = new Intl.PluralRules(locale);
  const found = new Map();
  for (const x of numbers) if (!found.has(rules.select(x))) found.set(rules.select(x), x);
  return [...found];
};
// The text around the digits: the digits are replaced by `mark`.
const DIGITS = new Set(['integer', 'group', 'decimal', 'fraction']);
const around = (parts, mark) => {
  let done = false;
  return parts.map(p => {
    if (!DIGITS.has(p.type)) return p.value;
    if (done) return '';
    done = true;
    return mark;
  }).join('');
};
// The digits of the groups: the length of the second one.
const secondary = parts => {
  const groups = parts.filter(p => p.type === 'integer');
  return [...groups[groups.length - 2].value].length;
};
// The symbols and the affixes of the numbers in one numbering system.
const measure_numbers = tag => {
  const type = (x, name, o) => new Intl.NumberFormat(tag, o).formatToParts(x)
    .filter(p => p.type === name).map(p => p.value).join('');
  const first = (x, name, o) => (new Intl.NumberFormat(tag, o).formatToParts(x)
    .find(p => p.type === name) || { value: '' }).value;
  // With a symbol there is no space that depends on the currency.
  const symbol = currency => type(1, 'currency', { style: 'currency', currency, currencyDisplay: 'narrowSymbol' });
  const currency = {
    style: 'currency', currencyDisplay: 'narrowSymbol',
    currency: ['USD', 'EUR', 'GBP', 'INR', 'ILS'].find(code => /^\p{Sc}$/u.test(symbol(code))),
  };
  // A sign with the marks of the text direction around it.
  const sign = (x, o) => around(new Intl.NumberFormat(tag, o).formatToParts(x), '');
  const many = o => secondary(new Intl.NumberFormat(tag, o).formatToParts(123456789));
  const number = new Intl.NumberFormat(tag);
  return {
    nan: number.format(NaN),
    infinity: number.format(Infinity),
    range: number.formatRangeToParts(1, 2).filter(p => p.source === 'shared').map(p => p.value).join(''),
    approximately: number.formatRangeToParts(5, 5).filter(p => p.type !== 'integer').map(p => p.value).join(''),
    exponent: type(5e6, 'exponentSeparator', { notation: 'scientific' }),
    symbols: [type(1.5, 'decimal'), first(1234567, 'group'), type(1, 'percentSign', { style: 'percent' }),
      sign(1, { signDisplay: 'always' }), sign(-1, {})],
    // The currency patterns: positive and negative, standard and accounting.
    currency: ['standard', 'accounting'].map(currencySign => [1, -1].map(x =>
      number_parts(tag, { ...currency, currencySign }, x))),
    compact_currency: number_parts(tag, { ...currency, notation: 'compact' }, 1.2e6),
    currency_symbols: [type(1.5, 'decimal', currency), first(1234567, 'group', currency)],
    percent: number_parts(tag, { style: 'percent' }, 1),
    secondary: [many({}), many(currency), many({ ...currency, currencySign: 'accounting' }),
      many({ style: 'percent' })],
  };
};
// The compact patterns: for each power of ten and plural category.
const measure_compact = (locale, tag) => Object.fromEntries(['short', 'long'].map(compactDisplay => {
  const format = new Intl.NumberFormat(tag, { notation: 'compact', compactDisplay });
  const table = {};
  const rules = new Intl.PluralRules(locale);
  const text = (parts, kind) => parts.filter(p => p.type === kind).map(p => p.value).join('');
  for (let power = 3; power < 15; power++) {
    for (const x of [1.2, 1.5, 2, 3, 5, 12, 11, 15, 20, 21, 22, 100, 110, 101, 102, 103, 120, 200, 1]) {
      const parts = format.formatToParts(Math.round(x * 10 ** (power - String(Math.floor(x)).length + 1)));
      const integer = text(parts, 'integer');
      // The category is that of the digits that are shown; the number 1
      // can have a pattern of its own (`mille`).
      const category = x === 1 ? '1' : rules.select(Number(integer + '.' + (text(parts, 'fraction') || '0')));
      table[power + '.' + category] ??= around(parts, '0'.repeat(integer.length));
    }
  }
  return [compactDisplay, table];
}));
const COMPOUNDS = ['kilometer-per-hour', 'mile-per-hour', 'meter-per-second', 'mile-per-gallon',
  'liter-per-kilometer'];
const measure_units = (locale, tag) => {
  const numbers = by_category(locale, [1, 2, 3, 5, 11, 0, 20, 100, 1000000, 1.5]);
  const out = {};
  for (const unit of [...Intl.supportedValuesOf('unit'), ...COMPOUNDS]) {
    for (const [width, unitDisplay] of [['l', 'long'], ['s', 'short'], ['n', 'narrow']]) {
      const format = new Intl.NumberFormat(tag, { style: 'unit', unit, unitDisplay });
      for (const [category, x] of numbers) {
        out[`${unit}.${width}.${category}`] = around(format.formatToParts(x), '{0}');
      }
    }
  }
  return out;
};
const measure_currencies = (locale, tag) => {
  const symbols = {}, names = {};
  const display = new Intl.DisplayNames(locale, { type: 'currency' });
  const numbers = by_category(locale, [1, 2, 3, 5, 11, 0, 20, 100, 1000000, 1.5]);
  for (const currency of Intl.supportedValuesOf('currency')) {
    symbols[currency] = ['symbol', 'narrowSymbol'].map(currencyDisplay =>
      new Intl.NumberFormat(tag, { style: 'currency', currency, currencyDisplay })
        .formatToParts(1).find(p => p.type === 'currency').value);
    const long = new Intl.NumberFormat(tag, {
      style: 'currency', currency, currencyDisplay: 'name', minimumFractionDigits: 0,
    });
    names[currency] = { name: display.of(currency), ...Object.fromEntries(numbers.map(([category, x]) =>
      [category, long.formatToParts(x).find(p => p.type === 'currency').value])) };
  }
  // The text between the number and the name of a currency.
  const name = new Intl.NumberFormat(tag, {
    style: 'currency', currency: 'EUR', currencyDisplay: 'name', minimumFractionDigits: 0,
  });
  const between = numbers.map(([category, x]) =>
    [category, name.formatToParts(x).filter(p => p.type === 'literal').map(p => p.value).join('')]);
  return { symbols, names, between: Object.fromEntries(between) };
};
// The names of the time zones: for a zone of each metazone the generic name
// and the names in winter and in summer.
const JANUARY = Date.UTC(2026, 0, 15, 12), JULY = Date.UTC(2026, 6, 15, 12);
const zone_name = (tag, timeZone, timeZoneName, t) => new Intl.DateTimeFormat(tag, { timeZone, timeZoneName })
  .formatToParts(t).find(p => p.type === 'timeZoneName').value;
const offset_of = (timeZone, t) => {
  const [, sign, hours, minutes] = /([+-])(\d+):(\d+)/.exec(zone_name('en', timeZone, 'longOffset', t));
  return (sign + 1) * (hours * 60 + +minutes);
};
const STANDARD = new Map(ZONES.map(([, zone]) =>
  [zone, offset_of(zone, JANUARY) <= offset_of(zone, JULY) ? [JANUARY, JULY] : [JULY, JANUARY]]));
const measure_zones = tag => ({
  names: Object.fromEntries(ZONES.map(([metazone, zone]) => [metazone, ['long', 'short'].map(width =>
    [zone_name(tag, zone, width + 'Generic', JULY),
      ...STANDARD.get(zone).map(t => zone_name(tag, zone, width, t))])])),
  utc: ['long', 'short'].map(width => zone_name(tag, 'UTC', width, JULY)),
  offsets: ['Asia/Kolkata', 'America/New_York', 'UTC'].map(zone => zone_name(tag, zone, 'longOffset', JANUARY)),
  region: zone_name(tag, 'America/New_York', 'shortGeneric', JANUARY),
});
// An interval pattern: the parts of a range with the given difference.
const START = [2026, 2, 5, 8, 7, 3];
const ENDS = {
  G: [-100, 2, 5, 8, 7, 3], y: [2027, 2, 5, 8, 7, 3], M: [2026, 3, 5, 8, 7, 3], d: [2026, 2, 6, 8, 7, 3],
  a: [2026, 2, 5, 21, 7, 3], h: [2026, 2, 5, 9, 7, 3], H: [2026, 2, 5, 9, 7, 3], m: [2026, 2, 5, 8, 8, 3],
};
const measure = locale => {
  const tag = locale + '-u-nu-latn-ca-gregory';
  const make = o => new Intl.DateTimeFormat(tag, { timeZone: 'UTC', ...o });
  const part = (o, t, type) =>
    make(o).formatToParts(t).filter(p => p.type === type).map(p => p.value).join('');
  const months = o => range(12).map(m => part(o, Date.UTC(2026, m, 5), 'month'));
  const days = o => range(7).map(d => part(o, Date.UTC(2026, 2, 1 + d), 'weekday'));
  const noon = Date.UTC(2026, 2, 5, 9, 7, 3);
  // The numbering systems: the Latin digits, and the own ones.
  const own = new Intl.NumberFormat(locale).resolvedOptions().numberingSystem;
  const systems = new Set(['latn', own, ...(locale === 'ar' ? ['arab'] : [])]);
  const result = {
    months: [
      months({ month: 'long' }), months({ month: 'short' }), months({ month: 'narrow' }),
      months({ month: 'long', day: 'numeric' }), months({ month: 'short', day: 'numeric' }),
      months({ month: 'narrow', day: 'numeric' }),
      months({ month: 'long', year: 'numeric' }), months({ month: 'short', year: 'numeric' }),
    ],
    weekdays: [
      days({ weekday: 'long' }), days({ weekday: 'short' }), days({ weekday: 'narrow' }),
      days({ weekday: 'long', day: 'numeric', month: 'long' }),
      days({ weekday: 'short', day: 'numeric', month: 'long' }),
      days({ weekday: 'narrow', day: 'numeric', month: 'long' }),
    ],
    halves: [9, 15].map(h => part({ hour: 'numeric', hour12: true },
      Date.UTC(2026, 2, 5, h), 'dayPeriod')),
    eras: ['long', 'short', 'narrow'].map(era => [Date.UTC(-100, 2, 5), noon]
      .map(t => part({ era, year: 'numeric' }, t, 'era'))),
    // The day period at each half hour of the day.
    periods: ['long', 'short', 'narrow'].map(dayPeriod => range(48).map(i =>
      part({ dayPeriod, hour: 'numeric', hour12: true }, Date.UTC(2026, 2, 5, i >> 1, i % 2 * 30), 'dayPeriod'))),
    // A date with a time: the date and the time replaced by {1} and {0}.
    glue: ['full', 'long', 'medium', 'short'].map(dateStyle => {
      const both = make({ dateStyle, timeStyle: 'short' }).format(noon);
      const date = make({ dateStyle }).format(noon);
      const time = make({ timeStyle: 'short' }).format(noon);
      return both.replace(date, '{1}').replace(time, '{0}');
    }),
    numbers: Object.fromEntries([...systems].map(system =>
      [system, measure_numbers(`${locale}-u-nu-${system}`)])),
    compact: measure_compact(locale, tag),
    units: measure_units(locale, tag),
    currencies: measure_currencies(locale, tag),
    zones: measure_zones(tag),
    // The relative times: the phrases and, for one number
    // of each plural category, the text with the number replaced.
    relative: Object.fromEntries(['long', 'short', 'narrow'].map(style => {
      const numbers = by_category(locale, [1, 2, 3, 5, 11, 0, 20, 100, 1000000, 1.5]);
      const always = new Intl.RelativeTimeFormat(tag, { style });
      const auto = new Intl.RelativeTimeFormat(tag, { style, numeric: 'auto' });
      const text = (x, unit) => always.formatToParts(x, unit).map(p =>
        p.type === 'integer' ? '{0}' : p.unit ? '' : p.value).join('');
      return [style, Object.fromEntries(
        ['year', 'quarter', 'month', 'week', 'day', 'hour', 'minute', 'second'].map(unit => [unit, {
          phrases: [-2, -1, 0, 1, 2].map(x => auto.format(x, unit)).map((phrase, i) =>
            phrase === always.format(i - 2, unit) || (i === 2 && phrase === always.format(0, unit)) ? '' : phrase),
          future: Object.fromEntries([...numbers].map(([k, x]) => [k, text(x, unit)])),
          past: Object.fromEntries([...numbers].map(([k, x]) => [k, text(-x, unit)])),
        }]))];
    })),
    fields: ['long', 'short', 'narrow'].map(style => {
      const names = new Intl.DisplayNames(locale, { type: 'dateTimeField', style });
      return ['era', 'year', 'quarter', 'month', 'weekOfYear', 'weekday', 'day', 'dayPeriod',
        'hour', 'minute', 'second', 'timeZoneName'].map(f => names.of(f));
    }),
    // The names that Chromium has, without those that it makes of others.
    names: Object.fromEntries(Object.entries(CODES).map(([type, codes]) => {
      const names = (style, own) => {
        const table = new Intl.DisplayNames(locale, { type, style, fallback: 'none' });
        const plain = new Intl.DisplayNames(locale, { type, style, fallback: 'none', languageDisplay: 'standard' });
        const named = codes.filter(code => table.of(code) !== undefined);
        return Object.fromEntries(named.filter(code => type !== 'language' || !code.includes('-') ||
          code in own || table.of(code) !== plain.of(code)).map(code => [code, table.of(code)]));
      };
      const long = names('long', {});
      return [type, { long, short: names('short', long) }];
    })),
    // The name of a language with a script and a region.
    locale_name: (() => {
      const name = (type, code) => new Intl.DisplayNames(locale, { type }).of(code);
      const text = new Intl.DisplayNames(locale, { type: 'language', languageDisplay: 'standard' }).of('sr-Latn-RS');
      return text.replace(name('language', 'sr'), '{0}').replace(name('region', 'RS'), '{2}')
        .replace(name('script', 'Latn'), '{1}');
    })(),
    // The two whole texts of an interval and the text between them.
    fallback: (() => {
      const format = make({ timeStyle: 'medium' });
      const later = noon + 36e5;
      return format.formatRange(noon, later).replace(format.format(noon), '{0}').replace(format.format(later), '{1}');
    })(),
    samples: {},
    early: {},
    intervals: {},
  };
  const w = { y: 'year', M: 'month', E: 'weekday', d: 'day', G: 'era', h: 'hour', H: 'hour', m: 'minute', s: 'second', v: 'timeZoneName' };
  const options = skeleton => {
    const o = {};
    for (const [run] of skeleton.matchAll(/(.)\1*/g)) {
      const letter = run[0];
      o[w[letter]] = letter === 'E' || letter === 'G' ? run.length < 4 ? 'short' : 'long'
        : ['numeric', '2-digit', 'short', 'long'][run.length - 1];
      if (letter === 'h') o.hour12 = true;
      if (letter === 'H') o.hourCycle = 'h23';
      if (letter === 'v') o.timeZoneName = 'shortGeneric';
    }
    return o;
  };
  const night = Date.UTC(2026, 2, 5, 2, 7, 3);
  for (const skeleton of SKELETONS) {
    const format = make(options(skeleton));
    result.samples[skeleton] = format.formatToParts(noon).map(p => [p.type, p.value]);
    // A pattern with the part of the day shows another text at night.
    if (skeleton.includes('h')) {
      result.early[skeleton] = format.formatToParts(night).filter(p => p.type === 'dayPeriod').map(p => p.value).join('');
    }
  }
  for (const [skeleton, letters] of Object.entries(INTERVALS)) {
    const format = make(options(skeleton));
    for (const letter of letters) {
      const start = Date.UTC(...START) + (letter === 'a' ? 36e5 : 0);
      result.intervals[skeleton + '.' + letter] = format.formatRangeToParts(start, Date.UTC(...ENDS[letter]))
        .map(p => [p.type, p.value]);
    }
  }
  for (const style of ['full', 'long', 'medium', 'short']) {
    result.samples['date-' + style] = make({ dateStyle: style }).formatToParts(noon).map(p => [p.type, p.value]);
    result.samples['time-' + style] = make({ timeStyle: style }).formatToParts(noon).map(p => [p.type, p.value]);
  }
  return result;
};
const SKELETONS = ['y', 'yM', 'yMd', 'yMEd', 'yMMM', 'yMMMd', 'yMMMEd', 'yMMMM', 'yMMMMd', 'yMMMMEd',
  'M', 'Md', 'MEd', 'MMM', 'MMMd', 'MMMEd', 'MMMM', 'MMMMd', 'MMMMEd', 'd', 'E', 'Ed', 'Gy', 'GyM',
  'GyMd', 'GyMMM', 'GyMMMd', 'GyMMMEd', 'GyMMMM', 'GyMMMMd', 'yMMMMEEEEd', 'yMMMEEEEd',
  'h', 'H', 'hv', 'Hv', 'hmv', 'Hmv', 'hmsv', 'Hmsv', 'Ehm', 'EHm', 'hm', 'Hm', 'hms', 'Hms', 'ms', 'yMMdd', 'MMdd'];
const INTERVALS = {
  y: 'y', M: 'M', d: 'd', yM: 'yM', yMd: 'yMd', yMEd: 'yMd', yMMM: 'yM', yMMMd: 'yMd', yMMMEd: 'yMd',
  yMMMM: 'yM', yMMMMd: 'yMd', yMMMMEd: 'yMd', Md: 'Md', MEd: 'Md', MMM: 'M', MMMd: 'Md', MMMEd: 'Md',
  MMMM: 'M', MMMMd: 'Md', MMMMEd: 'Md', h: 'ah', hm: 'ahm', H: 'H', Hm: 'Hm', hmv: 'ahm', Hmv: 'Hm',
};
out = JSON.stringify(Object.fromEntries(LOCALES.map(l => [l, measure(l)])));
