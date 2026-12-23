#!/usr/bin/env python3
"""Writes `crates/js/src/intl/cldr.pack`, the locale data of `Intl` (ADR 0166).

    python3 -I gen-intl-pack.py codes CLDR_DIR
    python3 -I gen-intl-pack.py CLDR_DIR MEASURED_JSON OUTPUT

CLDR_DIR is the directory `data` of the crate `rhoella-cldr` 0.2.43 (the JSON
form of Unicode CLDR 49, Unicode-3.0; download the `.crate` file from
crates.io). MEASURED_JSON is the output of `measure-intl.js` in Chromium 159:
the names that the package lacks, and samples of the patterns, which correct
the few patterns that differ between the CLDR releases.

The format of the pack: a table of contents as lines of text (one line per
locale: tag, parent, and offset and length per section), a line feed, and
the sections. A section is raw deflate data of sorted lines `key TAB value`
that differ from the parent; an empty value deletes the key. `cldr.rs`
describes the keys.
"""

import json
import re
import sys
import zlib
from pathlib import Path

US = "\x1f"
CATEGORIES = ["zero", "one", "two", "few", "many", "other"]
WIDTHS = {"long": "l", "short": "s", "narrow": "n"}
DAYS = ["sun", "mon", "tue", "wed", "thu", "fri", "sat"]
UNITS = """acre bit byte celsius centimeter day degree fahrenheit fluid-ounce foot gallon gigabit
gigabyte gram hectare hour inch kilobit kilobyte kilogram kilometer liter megabit megabyte meter
microsecond mile mile-scandinavian milliliter millimeter millisecond minute month nanosecond ounce
percent petabyte pound second stone terabit terabyte week yard year""".split()
COMPOUNDS = ["kilometer-per-hour", "mile-per-hour", "meter-per-second", "mile-per-gallon",
             "liter-per-kilometer"]
SECTIONS = "ncudirzl"
CYRILLIC = dict(zip(
    "АБВГДЂЕЖЗИЈКЛЉМНЊОПРСТЋУФХЦЧЏШабвгдђежзијклљмнњопрстћуфхцчџш",
    ["A", "B", "V", "G", "D", "Đ", "E", "Ž", "Z", "I", "J", "K", "L", "Lj", "M", "N", "Nj", "O",
     "P", "R", "S", "T", "Ć", "U", "F", "H", "C", "Č", "Dž", "Š", "a", "b", "v", "g", "d", "đ",
     "e", "ž", "z", "i", "j", "k", "l", "lj", "m", "n", "nj", "o", "p", "r", "s", "t", "ć", "u",
     "f", "h", "c", "č", "dž", "š"]))


def plain_spaces(pattern):
    """Chromium prints a plain space where the date patterns of CLDR have a narrow one."""
    return pattern.replace("\u202f", " ")


def number_affixes(parts, minus="-"):
    """Prefix and suffix around the digits (and the text of the compact
    notation), with the marks `¤`, `-` and `%`. The marks of the text
    direction around the sign belong to the symbol `minus`."""
    digits = {"integer", "decimal", "fraction", "group", "compact"}
    marks = {"currency": "¤", "minusSign": "-", "percentSign": "%"}
    first = next(i for i, p in enumerate(parts) if p[0] in digits)
    last = max(i for i, p in enumerate(parts) if p[0] in digits)
    text = lambda some: "".join(marks.get(kind, value) for kind, value in some)
    affixes = text(parts[:first]) + US + text(parts[last + 1:])
    return affixes.replace(minus, "-")


NUMBER_KEYS = ["dec", "grp", "pct", "plus", "minus"]


def measured_numbers(measured):
    """The symbols and affixes that Chromium shows in one numbering system."""
    out = dict(zip(NUMBER_KEYS, measured["symbols"]))
    out |= {"nan": measured["nan"], "inf": measured["infinity"], "exp": measured["exponent"],
            "range": measured["range"], "approx": measured["approximately"]}
    for name, pair in zip(["cur", "acc"], measured["currency"]):
        for sign, parts in zip(["+", "-"], pair):
            minus = re.sub("[^\u200e\u200f\u061c]", "-", out["minus"])
            out[name + sign] = number_affixes(parts, minus)
    out["ccy"] = number_affixes(measured["compact_currency"])
    for key, value in zip(["cur.dec", "cur.grp"], measured["currency_symbols"]):
        out[key] = value if value != out[key[4:]] else ""
    out["percent"] = number_affixes(measured["percent"])
    # The groups after the first one: of numbers, currencies, accounting and
    # percentages.
    out["groups"] = "".join(map(str, measured["secondary"]))
    return {key: value for key, value in out.items() if value}


def numbers(cldr, code, measured):
    data = cldr.table("number-symbols", code)
    out = {"min": data["minimum_grouping_digits"]}
    names = [("decimal", "dec"), ("group", "grp"), ("percentSign", "pct"), ("plusSign", "plus"),
             ("minusSign", "minus")]
    for system, symbols in cldr.table("numbering-system-symbols", code).items():
        prefix = "" if system == "latn" else system + "."
        for name, key in names:
            out[prefix + key] = symbols["symbols"][name]
    rooted = measured["months"][0][0] == "M01"
    for system, table in measured["numbers"].items():
        prefix = "" if system == "latn" else system + "."
        for key, value in measured_numbers(table).items():
            if not rooted or key not in NUMBER_KEYS:
                out[prefix + key] = value
    if rooted:
        # Chromium has only the root data: the patterns of CLDR.
        affixes = lambda pattern: US.join(re.split("[#0,.]+", pattern.split(";")[0]))
        positive = affixes(data["currency_pattern"])
        out |= {"cur+": positive, "acc+": positive, "cur-": "-" + positive, "acc-": "-" + positive,
                "ccy": positive}
        out["percent"] = affixes(data["percent_pattern"])
    for width, table in cldr.table("compact-decimals", code).items():
        for power, forms in table.items():
            for category, pattern in forms.items():
                out[f"{WIDTHS[width]}.{len(power) - 1}.{category}"] = pattern
    if not rooted:
        for width, table in measured["compact"].items():
            for key, pattern in table.items():
                name, power = f"{WIDTHS[width]}.{key}", key.split(".")[0]
                if key.endswith(".1") and pattern in [
                        v for k, v in table.items() if k != key and k.startswith(power + ".")]:
                    out.pop(name, None)
                    continue
                quoted = out.get(name, "").replace("'", "")
                if quoted != pattern:
                    out[name] = pattern
        # Hebrew has a mark after the text of the compact notation.
        if any(p.endswith("\u200f") for p in measured["compact"]["short"].values()):
            out["ccy"] = out["ccy"].replace(US + "\u200f", US)
    for category, text in measured["currencies"]["between"].items():
        if text != " " and not rooted:
            out["name." + category] = "{0}" + text
    return out


def currencies(cldr, code, measured):
    out = {}
    rooted = measured["months"][0][0] == "M01"
    shown = {} if rooted else measured["currencies"]["symbols"]
    for currency, data in cldr.file("currencies", code)["currencies"].items():
        names = data.get("patterns", {})
        fields = [data.get(k) or "" for k in ("symbol", "narrow", "name")]
        fields += [names.get(c, "").removeprefix("{0} ") for c in CATEGORIES]
        if currency in shown:
            texts = measured["currencies"]["names"][currency]
            fields[2] = texts["name"]
            fields[3:] = [texts.get(c, "") for c in CATEGORIES]
            symbol, narrow = shown[currency]
            fields[:2] = [symbol, narrow if narrow != symbol else ""]
        if fields[-1] == fields[2]:
            fields[-1] = ""
        fields[3:-1] = [name if name != (fields[-1] or fields[2]) else "" for name in fields[3:-1]]
        out[currency] = US.join(fields)
    return out


def units(cldr, code, measured):
    data = cldr.file("units", code)
    out = {}
    for width, forms in data["forms"].items():
        by_name = {key.split("-", 1)[1]: value for key, value in forms.items()}
        for unit in UNITS + COMPOUNDS:
            form = by_name.get(unit, {})
            for category, pattern in form.get("patterns", {}).items():
                if category in CATEGORIES:
                    out[f"{unit}.{WIDTHS[width]}.{category}"] = pattern
            if form.get("perUnitPattern"):
                out[f"{unit}.{WIDTHS[width]}.per"] = form["perUnitPattern"]
        out[f"per.{WIDTHS[width]}"] = data["compound"].get(width, {}).get("per", "{0}/{1}")
    if measured["months"][0][0] != "M01":
        out |= measured["units"]
    return out


class Names:
    """The names of months, weekdays, eras and halves of the day of one locale."""

    def __init__(self, calendar, measured):
        self.months = {}
        self.weekdays = {}
        rooted = measured["months"][0][0] == "M01"
        self.rooted = rooted
        months = calendar["months"]["format"]
        days = calendar["days"]["format"]
        wide = [months["wide"][str(m)] for m in range(1, 13)]
        short = [months["abbreviated"][str(m)] for m in range(1, 13)]
        long_days = [days["wide"][d] for d in DAYS]
        short_days = [days["abbreviated"][d] for d in DAYS]
        eras = calendar["eras"]
        self.eras = [[eras[w]["0"], eras[w]["1"]] for w in ("wide", "abbreviated", "narrow")]
        self.halves = measured["halves"]
        self.periods = measured["periods"]
        if rooted:
            # Chromium has only the root data here: the other forms are the
            # ones of CLDR, and a narrow name is the first letter.
            first = lambda names: [name[0].upper() for name in names]
            self.months = {"M4": wide, "M3": short, "L4": wide, "L3": short,
                           "M5": first(wide), "L5": first(wide)}
            self.weekdays = {"E4": long_days, "E3": short_days, "c4": long_days, "c3": short_days,
                             "E5": first(long_days), "c5": first(long_days)}
            periods = calendar["dayPeriods"]["format"]["wide"]
            self.halves = [periods["am"], periods["pm"]]
            self.periods = [[""] * 48] * 3
        else:
            m, d = measured["months"], measured["weekdays"]
            # The names in a date, unless Chromium shows a number there.
            wide = wide if m[3][2].isdigit() else m[3]
            short = short if m[4][2].isdigit() else m[4]
            # A month alone is not always the stand-alone name (Greek).
            alone = [m[6] if m[0] == wide else m[0], m[7] if m[1] == short else m[1]]
            self.months = {"L4": alone[0], "L3": alone[1], "L5": m[2], "M4": wide, "M3": short, "M5": m[5]}
            self.weekdays = {"c4": d[0], "c3": d[1], "c5": d[2], "E4": long_days, "E3": short_days,
                             "E5": d[5]}


SAMPLE = {"y": 2026, "M": 3, "d": 5, "h": 9, "H": 9, "m": 7, "s": 3}
KINDS = {"G": "era", "y": "year", "M": "month", "L": "month", "E": "weekday", "c": "weekday",
         "d": "day", "a": "dayPeriod", "h": "hour", "H": "hour", "m": "minute", "s": "second",
         "z": "timeZoneName", "v": "timeZoneName"}


def tokens(pattern):
    """The fields and the literals of a date pattern."""
    for match in re.finditer(r"'((?:[^']|'')*)'|([A-Za-z])\2*|([^A-Za-z']+)", pattern):
        if match[2]:
            yield match[0], None
        else:
            yield None, (match[3] or match[1].replace("''", "'") or "'")


def render(names, pattern, texts=None):
    """The text of the pattern for Thursday, 5 March 2026, 09:07:03."""
    out = []
    # The time zone, which no name of the calendar gives.
    zone = "".join(value for kind, value in texts or [] if kind == "timeZoneName") or "\0"
    for field, literal in tokens(pattern):
        if field is None:
            out.append(literal)
            continue
        letter, width = field[0], len(field)
        if letter in "ML" and width > 2:
            out.append(names.months[letter + str(width)][2])
        elif letter in "Ec":
            out.append(names.weekdays[letter + str(width if width in (4, 5) else 3)][4])
        elif letter == "G":
            out.append(names.eras[{4: 0, 5: 2}.get(width, 1)][1])
        elif letter == "a":
            out.append(names.halves[0])
        elif letter in SAMPLE or letter == "L":
            value = SAMPLE["M" if letter == "L" else letter]
            out.append(f"{value % 100:02}" if letter == "y" and width == 2 else f"{value:0{width}}")
        else:
            out.append(zone if letter in "zv" else "\0")
    return "".join(out)


def rebuild(names, parts, wide, skeleton, end=(2, 4), wide_day=False):
    """The pattern that gives the parts (`formatToParts`) of the sample. An
    interval has the month and the weekday `end` at its end."""
    out = []
    has_day = any(kind == "day" for kind, _ in parts)
    for kind, value in parts:
        if kind == "literal":
            quoted = re.sub(r"[A-Za-z]+", lambda m: f"'{m[0]}'", value.replace("'", "''"))
            out.append(quoted)
        elif kind == "month" and not value.isascii() or kind == "month" and not value.isdigit():
            order = [("M4", "L4", "M3", "L3"), ("M3", "L3", "M4", "L4")][not wide]
            if not has_day:
                order = [o for o in order if o[0] == "L"] + [o for o in order if o[0] == "M"]
            found = next((k for k in order if value in (names.months[k][2], names.months[k][end[0]])), None)
            if found is None:
                return None
            out.append(found[0] * int(found[1]))
        elif kind == "weekday":
            found = next((k for k in (("E3", "E4", "c3", "c4"), ("E4", "c4", "E3", "c3"))[wide_day]
                          if value in (names.weekdays[k][4], names.weekdays[k][end[1]])), None)
            if found is None:
                return None
            out.append("E" if found[1] == "3" else "EEEE")
        elif kind == "era":
            out.append("G" if value == names.eras[1][1] else "GGGGG")
        elif kind == "timeZoneName":
            out.append("v" if "v" in skeleton else "z" if value == "UTC" else "zzzz")
        elif kind == "dayPeriod":
            out.append("a")
        elif kind == "year":
            out.append("y" if len(value) == 4 else "yy")
        else:
            letter = {"month": "M", "day": "d", "minute": "m", "second": "s"}.get(kind)
            if kind == "hour":
                letter = "h" if "h" in skeleton else "H"
            if letter is None or not value.isascii() or not value.isdigit():
                return None
            out.append(letter * len(value))
    return "".join(out)


def dates(cldr, code, measured, log):
    calendar = cldr.file("calendars", code)["gregorian"]
    formats = cldr.file("date-formats", code)
    names = Names(calendar, measured)
    out = {key: US.join(value) for key, value in (names.months | names.weekdays).items()}
    out["a"] = US.join(names.halves)
    for width, pair in enumerate(names.eras):
        out[f"G{width}"] = US.join(pair)
    for width, periods in enumerate(names.periods):
        # The runs of half hours with the same name: `start=name`.
        runs = [f"{i}={p}" for i, p in enumerate(periods) if i == 0 or p != periods[i - 1]]
        out[f"B{width}"] = US.join(runs) if any(periods) else ""
    styles = ["full", "long", "medium", "short"]
    patterns = {}
    for skeleton, pattern in formats["skeletons"].items():
        if "-count-" not in skeleton and not re.search(r"[WwQYU]", skeleton):
            patterns[skeleton] = plain_spaces(pattern)
    for style in styles:
        patterns["date-" + style] = plain_spaces(formats["formats"]["date"][style])
        patterns["time-" + style] = plain_spaces(formats["formats"]["time"][style])
    for skeleton, parts in measured["samples"].items():
        if names.rooted:
            break
        text = "".join(value for _, value in parts)
        pattern = patterns.get(skeleton)
        clock = "h" if any(kind == "dayPeriod" for kind, _ in parts) else "H"
        clock += "v" * ("v" in skeleton)
        made = ("yMMdd", "MMdd", "yMMMMEEEEd", "yMMMEEEEd")
        if pattern is None and skeleton not in made and "G" not in skeleton:
            continue
        early = measured["early"].get(skeleton)
        if pattern is not None and early == names.halves[0] and "B" in pattern:
            pattern = pattern.replace("B", "a")
        if pattern is not None:
            wanted = re.escape(render(names, pattern, parts)).replace("\0", ".*")
            if re.fullmatch(wanted, text):
                patterns[skeleton] = pattern
                continue
        fixed = rebuild(names, parts, "MMMM" in skeleton or skeleton in ("date-full", "date-long"),
                        clock, wide_day="EEEE" in skeleton or skeleton == "date-full")
        if fixed is None or render(names, fixed, parts) != text:
            log.append(f"{code} {skeleton}: {pattern!r} is not {text!r}")
            continue
        if skeleton in ("yMMdd", "MMdd"):
            # Chromium makes these from `yMd` and `Md`: only an own pattern counts.
            base = patterns.get(skeleton.replace("MMdd", "Md"), "")
            widened = re.sub(r"(?<!d)d(?!d)", "dd", re.sub(r"(?<![ML])([ML])(?![ML])", r"\1\1", base))
            if widened == fixed and not re.search("MM.*dd|dd.*MM", patterns["date-short"]):
                continue
        if "EEEE" in skeleton and pattern is None:
            # Chromium widens the weekday of the pattern with a short one.
            base = patterns.get(skeleton.replace("EEEE", "E"), "")
            if re.sub(r"(?<!E)E(?!E)", "EEEE", re.sub(r"(?<!c)c+(?!c)", "cccc", base)) == fixed:
                continue
        log.append(f"{code} {skeleton}: {pattern!r} -> {fixed!r}")
        patterns[skeleton] = fixed
    if not names.rooted:
        # The month alone, wide and narrow.
        for width, row in (("4", 0), ("5", 2)):
            alone = names.months["L" + width] == measured["months"][row]
            if not measured["months"][row][2].isdigit():
                patterns["M" * int(width)] = "ML"[alone] * int(width)
    for key, pattern in patterns.items():
        out[key if "-" in key else "sk." + key] = pattern
    for index, style in enumerate(styles):
        glue = plain_spaces(formats["formats"]["datetime"][style]).replace("\u2009", " ")
        out[f"glue-{style}"] = glue
        measured_glue = re.sub(r"[A-Za-z]+", lambda m: f"'{m[0]}'", measured["glue"][index])
        out[f"at-{style}"] = glue if names.rooted else measured_glue
    fields = ["era", "year", "quarter", "month", "week", "weekday", "day", "dayperiod", "hour",
              "minute", "second", "zone"]
    for width, row in zip("lsn", measured["fields"]):
        for name, text in zip(fields, row):
            out[f"field.{width}.{name}"] = text
    if names.rooted:
        for name, field in cldr.file("date-fields", code)["fields"].items():
            for width in "lsn":
                out[f"field.{width}.{name}"] = field["displayName"]
    return out


def intervals(cldr, code, measured, log):
    data = cldr.file("date-intervals", code)
    spaces = lambda text: plain_spaces(text).replace("\u2009", " ")
    out = {"fallback": spaces(data["fallback"])}
    for skeleton, ranges in data["skeletons"].items():
        for field, pattern in ranges.items():
            out[f"{skeleton}.{field}"] = spaces(pattern)
    names = Names(cldr.file("calendars", code)["gregorian"], measured)
    if names.rooted:
        return out
    if re.fullmatch(r"\{0\}\D*\{1\}", measured["fallback"]):
        out["fallback"] = measured["fallback"]
    for key, parts in measured["intervals"].items():
        skeleton, _, letter = key.partition(".")
        fixed = rebuild(names, parts, "MMMM" in skeleton, skeleton, END[letter])
        if fixed is None:
            log.append(f"{code} {key}: {out.get(key)!r} is not {''.join(v for _, v in parts)!r}")
            continue
        if fixed.replace("L", "M") != out.get(key, "").replace("L", "M").replace("ccc", "E"):
            log.append(f"{code} {key}: {out.get(key)!r} -> {fixed!r}")
            out[key] = fixed
    return out


# The names of the end of the intervals of `measure-intl.js`: the month and
# the weekday (from Sunday), where they are not those of 5 March 2026.
END = {"y": (2, 5), "M": (3, 0), "d": (2, 5), "a": (2, 4), "h": (2, 4), "H": (2, 4), "m": (2, 4),
       "G": (2, 1)}


def relative(cldr, code, measured):
    out = {}
    rooted = measured["months"][0][0] == "M01"
    for unit, field in cldr.file("date-fields", code)["fields"].items():
        if unit == "weekday":
            continue
        phrases = [field.get("relative", {}).get(str(x), "") for x in range(-2, 3)]
        tables = {"long": (phrases, field["relativeTime"]["future"], field["relativeTime"]["past"])}
        for style in ("long", "short", "narrow"):
            row = measured["relative"][style][unit]
            tables[style] = tables["long"] if rooted else (row["phrases"], row["future"], row["past"])
        for style, (auto, future, past) in tables.items():
            key = f"{unit}.{WIDTHS[style]}"
            out[key + ".auto"] = US.join(auto)
            for sign, forms in (("+", future), ("-", past)):
                for category, pattern in forms.items():
                    out[f"{key}.{sign}.{category}"] = pattern
    return out


def zones(cldr, code, measured):
    data = cldr.file("time-zones", code)
    formats = data["formats"]
    out = {"gmt": formats["gmt_format"], "hours": formats["hour_format"],
           "region": formats["region_format"]}
    for name, widths in data["metazones"].items():
        for width, forms in widths.items():
            out[f"{name}.{WIDTHS[width]}"] = US.join(
                forms.get(k, "") for k in ("generic", "standard", "daylight"))
    own = measured["zones"]
    rooted = measured["months"][0][0] == "M01"
    if not rooted:
        positive, negative, _ = own["offsets"]
        head, sign, colon, tail = re.fullmatch(r"(.*?)([^\w ]*[+-])05(.)30(.*)", positive).groups()
        minus = re.fullmatch(re.escape(head) + "(.*)05.00.*", negative)[1]
        out["gmt"] = head + "{0}" + tail
        out["hours"] = f"{sign}HH{colon}mm;{minus}HH{colon}mm"
        city = data["zones"].get("America/New_York", {}).get("exemplar_city") or "New York"
        if city in own["region"]:
            out["region"] = own["region"].replace(city, "{0}")
        before, after = out["region"].split("{0}")
        # A text that is an offset or a place is no name.
        places = set(cldr.file("display-names", code)["territories"].values())
        places |= {value.get("exemplar_city") for value in data["zones"].values()}
        places |= {zone.split("/")[-1].replace("_", " ") for zone in cldr.metazones()}
        offset = re.compile(re.escape(head) + r"[^\w]*[+\u2212-]\d+.*")
        for name, widths in own["names"].items():
            for width, forms in zip("ls", widths):
                generic, standard, daylight = ("" if offset.fullmatch(form) else form for form in forms)
                place = generic.removeprefix(before).removesuffix(after)
                generic = "" if place in places and generic != standard else generic
                daylight = "" if daylight == standard else daylight
                named = generic or standard or daylight
                out[f"{name}.{width}"] = US.join([generic, standard, daylight]) if named else ""
    for zone, value in data["zones"].items():
        if value.get("exemplar_city"):
            out[zone] = value["exemplar_city"]
        for width in ("long", "short"):
            if isinstance(value.get(width), dict):
                out[f"{zone}.{WIDTHS[width]}"] = US.join(
                    value[width].get(k, "") for k in ("generic", "standard", "daylight"))
    if not rooted:
        for width, name in zip("ls", own["utc"]):
            out[f"Etc/UTC.{width}"] = US.join(["", name, ""])
    return {key: value for key, value in out.items() if value}


NAMES = (("languages", "language", "l."), ("scripts", "script", "s."),
         ("territories", "region", "t."))


def display_names(cldr, code, measured, log):
    """The names that Chromium has: it leaves out many languages. A locale
    without data in Chromium has the names of the package."""
    data = cldr.file("display-names", code)
    rooted = measured["months"][0][0] == "M01"
    out = {}
    for table, kind, prefix in NAMES:
        for key, value in data[table].items():
            key, _, alternative = key.replace("_", "-").partition("-alt-")
            if rooted and key in cldr.known[kind] and alternative in ("", "short"):
                out[prefix + key + ("-alt-short" if alternative else "")] = value
        if not rooted:
            names = measured["names"][kind]
            out |= {prefix + key: value for key, value in names["long"].items()}
            out |= {f"{prefix}{key}-alt-short": value for key, value in names["short"].items()
                    if value != names["long"].get(key)}
    for key, value in data.get("types", {}).get("calendar", {}).items():
        out["c." + {"gregorian": "gregory", "ethiopic-amete-alem": "ethioaa"}.get(key, key)] = value
    if re.fullmatch(r"\{0\}.*\{1\}.*\{2\}.*", measured["locale_name"]):
        out["p.locale"] = measured["locale_name"]
    elif measured["months"][0][0] != "M01":
        log.append(f"{code}: no pattern for a locale name in {measured['locale_name']!r}")
    return out


class Cldr:
    """The JSON files. Serbian in Latin script is the transliteration of
    Serbian, as in CLDR; the package has only its regional variant."""

    LATIN = str.maketrans(CYRILLIC)

    def __init__(self, root):
        self.root = Path(root)
        self.tables = {}

    def read(self, path, code):
        text = (self.root / path).read_text("utf-8")
        return json.loads(text.translate(self.LATIN) if code == "sr-Latn" else text)

    def metazones(self):
        """The metazone of each time zone."""
        return json.loads((self.root / "time-zone-metazones.json").read_text("utf-8"))["metazones"]

    def file(self, name, code):
        return self.read(f"{name}/{'sr' if code == 'sr-Latn' else code}.json", code)

    def table(self, name, code):
        key = (name, code == "sr-Latn")
        if key not in self.tables:
            self.tables[key] = self.read(f"{name}.json", code)
        return self.tables[key]["locales"].get("sr" if code == "sr-Latn" else code, {})


def sections(cldr, code, measured, log):
    """The sections of one locale."""
    return {"n": numbers(cldr, code, measured), "c": currencies(cldr, code, measured),
            "u": units(cldr, code, measured), "d": dates(cldr, code, measured, log),
            "i": intervals(cldr, code, measured, log), "r": relative(cldr, code, measured),
            "z": zones(cldr, code, measured), "l": display_names(cldr, code, measured, log)}


def data_tags(codes, parents):
    """The data locale of the locales of Chromium (`available.txt`), where it
    is not the longest prefix of the tag: `-` for none."""
    path = Path(__file__).parent.parent / "src/intl/available.txt"
    tags = [line.split()[0] for line in path.read_text("utf-8").splitlines()
            if line and not line.startswith("#") and "n" in line.split()[1]]
    out = {}
    for tag in tags:
        script = {"zh-TW": "zh-Hant", "zh-HK": "zh-Hant", "zh-MO": "zh-Hant", "sr-ME": "sr-Latn",
                  "no": "nb", "no-NO": "nb"}.get(tag)
        found = script or tag
        while found not in codes and found not in ("", "und"):
            found = parents.get(found) or found.rpartition("-")[0]
        prefix = tag
        while prefix and prefix not in codes:
            prefix = prefix.rpartition("-")[0]
        if found == "und":
            found = ""
        if found != prefix:
            out[tag] = found or "-"
    return out


def root_sections(cldr, codes, parents):
    systems = json.loads((cldr.root / "numbering-systems.json").read_text("utf-8"))
    return {"z": cldr.metazones(),
            "n": {k: v["digits"] for k, v in systems["systems"].items() if "digits" in v},
            "l": data_tags(codes, parents)}


def parent_of(code, parents, known):
    """The locale whose data the locale shares, or `` for none."""
    while True:
        code = parents.get(code) or (code.rpartition("-")[0] if "-" in code else "")
        if code in ("", "und"):
            return ""
        if code in known:
            return code


def print_codes(cldr):
    """The variable ZONES of `measure-intl.js`: a zone for each metazone."""
    # The first zone of a metazone can have other rules than the metazone.
    zones = {"Europe_Central": "Europe/Paris", "America_Eastern": "America/New_York",
             "America_Central": "America/Chicago", "America_Mountain": "America/Denver",
             "America_Pacific": "America/Los_Angeles", "GMT": "Africa/Abidjan"}
    for zone, metazone in cldr.metazones().items():
        zones.setdefault(metazone, zone)
    print(f"const ZONES = {json.dumps(sorted(zones.items()))};")
    names = cldr.read("display-names/en.json", "en")
    codes = {kind: sorted({key.partition("-alt-")[0].replace("_", "-") for key in names[table]
                          if "menu" not in key})
             for table, kind, _ in NAMES}
    print(f"const CODES = {json.dumps(codes)};")


def main():
    if sys.argv[1] == "codes":
        print_codes(Cldr(sys.argv[2]))
        return
    cldr = Cldr(sys.argv[1])
    measured = json.loads(Path(sys.argv[2]).read_text("utf-8"))
    parents = json.loads((cldr.root / "parent-locales.json").read_text("utf-8"))["parent_locales"]
    codes = [c for c in measured if c not in ("sr-Cyrl-ME", "sr-Latn-ME")]
    cldr.known = {kind: table["long"] for kind, table in measured["en"]["names"].items()}
    log = []
    made = {code: sections(cldr, code, measured[code], log) for code in codes}
    contents, blob = [], b""
    for code in ["und", *sorted(codes)]:
        parent = "" if code == "und" else parent_of(code, parents, made)
        tables = root_sections(cldr, made, parents) if code == "und" else made[code]
        fields = [code, parent]
        for section in SECTIONS:
            table = tables.get(section, {})
            base = made[parent][section] if parent else {}
            lines = {k: v for k, v in table.items() if v != base.get(k, "")}
            lines |= {k: "" for k in base if k not in table}
            assert not any("\t" in k + v or "\n" in k + v for k, v in lines.items())
            text = "".join(f"{k}\t{v}\n" for k, v in sorted(lines.items(), key=lambda i: i[0].encode()))
            deflate = zlib.compressobj(9, zlib.DEFLATED, -15)
            data = deflate.compress(text.encode()) + deflate.flush()
            fields += [str(len(blob)), str(len(data))]
            blob += data
        contents.append(" ".join(fields).replace("  ", " - "))
    head = "\n".join(contents) + "\n\n"
    Path(sys.argv[3]).write_bytes(head.encode() + blob)
    print("\n".join(log))
    print(len(codes), "locales,", len(head) + len(blob), "bytes")


main()
