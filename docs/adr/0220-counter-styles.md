# ADR 0220: Counter styles and the triangle of `details`

- Status: accepted
- Date: 2027-01-01
- Amends: ADR 0007

## Context

Lists showed wrong markers. `list-style-type: "- "` showed nothing, `armenian`, `japanese-informal` and 50 other styles counted in decimal numbers, `@counter-style` was dropped, and a script that inserted such a rule got an
exception. The triangle of `<details>` was a small character of a font, while Chrome draws a larger shape.

## Decision

1. **`list-style-type` is a name and no keyword.** `ListStyleType` (`crates/style/src/counter_style.rs`) keeps the name of any style, a string, or a `symbols()` function. What a name means is known only when the sheets are:
   the styles of a document are made with its style map (`CounterStyles`), and `StyleMap::list_marker_text` gives the text of a marker.
2. **One engine for rules, `symbols()` and the predefined styles.** The systems of CSS Counter Styles 3 (`cyclic`, `fixed`, `numeric`, `alphabetic`, `symbolic`, `additive`, `extends`) write into one buffer. The predefined styles
   are tables (`counter_style/predefined.rs`), with code of their own only for the Chinese, Japanese and Korean numbers and the Ethiopic ones.
3. **A change of a rule computes all styles anew.** No index says which elements use a style: a name can be in `counter()` of a pseudo-element, in a marker, or in another rule.
4. **The triangles are shapes**, as `disc`, `circle` and `square` already are, and as those only on macOS (`FontContext::mac_rules`). On other systems they stay characters.

## Measured in Chrome 159

10,268 texts of 62 predefined styles, 70 rules with the texts of up to 20 values each, and 157 answers of scripts. The tests hold them.

- The names of predefined styles do not depend on case, those of authors do. Authors can define every predefined name again but `decimal`, `disc`, `circle`, `square`, `disclosure-open` and `disclosure-closed`.
- A rule that lacks the symbols for its system stays in the CSSOM, and hides neither an earlier rule nor a predefined style of the same name.
- Rules that extend each other in a circle all extend `decimal`.
- A style writes at most 120 symbols for one value; a longer text and a longer `pad` go to the `fallback`.
- `binary`, `octal`, `lower-hexadecimal`, `asterisks` and `footnotes` from older drafts are unknown, so they are decimal.
- Chinese numbers read one zero for a gap between digits, and also before the next group if a group ends in three zeros: 10001000 is 一千万零一千, and 1001000 is 一百万一千.
- `counter(c, decimal)` is written `counter(c)`, and `counters()` with an empty string is written as `counter()`. A string is no style of `counter()`.
- The box of a triangle is 0.66 em wide and high and stands on the baseline. An inside triangle takes 0.66 em and 0.4 em more, each rounded down to 1/64 px.
- A style that extends `disc` or `square` writes the character of the font, and no shape.

## Limits

Chrome has none of these. They keep a page from making gigabytes of text with one long symbol and many list items:

- The symbols, the sign and the `pad` of one text have at most 4 KiB each (`MAX_TEXT`). Else the `fallback` counts. The prefix and the suffix of a marker are not part of it.
- At most 32 styles are tried for one value (`MAX_STEPS`).
- All generated text together keeps its limit of 1 MiB (ADR 0007). A prefix is cut there.

## Consequences

- The code is shared. On Linux, lists with these styles change too. The triangle stays a character there.
- The `circle` of a list is a stroked path now and no border, so its edge is not moved to whole pixels any more.
- A style that extends `disclosure-open` or `disclosure-closed` writes a character. Chrome draws the triangle.
- `@counter-style` rules in the sheets of shadow trees act for no list, neither inside nor outside of the tree. `speak-as` is kept and does nothing.
