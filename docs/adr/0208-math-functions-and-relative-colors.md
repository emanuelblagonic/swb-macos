# ADR 0208: math functions, and colors made of other colors

- Status: accepted
- Date: 2026-12-31
- Continues: ADR 0046 and ADR 0038 section 7b (wide colors, `color-mix()`), ADR 0206 (angles from `calc()`)

## Context

swb had `calc()`, `min()`, `max()` and `clamp()`. A comparison of 376 values, properties and selectors with Chrome 159 showed what style sheets
of today use beyond them: `round()`, `mod()`, `sin()` and the other functions of CSS Values 4, divisions of a length by a length, and colors that are made of
a color (`rgb(from var(--brand) r g b / 20%)`). A declaration with one of them was invalid, so a page lost the color or the size.

## Decision: math functions

1. **All functions of CSS Values 4 sections 10.3 to 10.8**: `round()` with its four strategies, `mod()`, `rem()`, `sin()`, `cos()`, `tan()`, `asin()`, `acos()`,
   `atan()`, `atan2()`, `pow()`, `sqrt()`, `hypot()`, `log()`, `exp()`, `abs()`, `sign()` and `progress()`. One definition (`values/math.rs`) serves the values that are known at
   parse time, those that wait for the element or the layout, and the text.
2. **Types.** The parser (`parse/math.rs`) counts the power of each unit, so `calc(100px / 1px)` is a number and `calc(10px * 2px / 1px)` a length. The
   result must be a type of CSS.
3. **Arithmetic** is that of IEEE 754: a division by 0 is infinite. At the end of the outermost function `NaN` is 0 and an infinite value the largest one of its property.
   A calculated number, integer or percentage outside of the range of its property is the nearest value in it (`flex-grow: calc(-5)` is 0); a written one is invalid.
   `round()`, `mod()` and `rem()` take the remainder of the decimal numbers that the page wrote, as Chrome does: `round(down, 0.3, 0.1)` is 0.2.
4. **Numbers and angles that depend on the element** (`opacity: calc(1em / 32px)`). swb evaluates numbers when it parses. A declaration that is invalid only for that
   reason waits for the element as one with `var()` does, and is parsed again when the lengths are known. In `font` the numbers of the line height use the font size that
   the same declaration sets; `font-weight` uses that of the parent, as in Chrome.
5. **The text** (`cssom/math_text.rs`) is simplified as Chrome does it: a term for each unit in Chrome's order, products flat with the constant first, canonical units,
   and a parenthesis where Chrome has one.

## Decision: colors

6. **Relative colors**: `rgb()`, `hsl()`, `hwb()`, `lab()`, `lch()`, `oklab()`, `oklch()` and `color()` with `from <color>`, and `alpha(from <color> / <alpha>)`. The channels are numbers in the
   space of the function. Results of `rgb()`, `hsl()` and `hwb()` are a `color(srgb …)`, which can be outside of sRGB; only lightness, chroma and alpha are clamped.
7. **An origin that is known** gives the color at parse time, an entry like any wide color. **One with `currentcolor`** is kept as a function
   (`values/relative.rs`) in the color table and computed for each element, as a mix is; such colors, mixes and `contrast-color()` can hold each other.
8. **Origins and the colors of a mix are not rounded**: `rgb(10.4 20.5 30.6)` is `rgb(10, 21, 31)` as a value of a property, but gives its exact channels to a function
   that takes it.
9. **Missing components** follow CSS Color 4 section 12.2 everywhere (functions, mixes, gradients): `none` stays `none` in a space that has the same component (red and x, chroma and
   saturation, …), and the hue of a gray is missing after a conversion. For `lch` and `oklch` a chroma up to 0.02 is a gray in Chrome 159 (measured in both). `rgb(none 0 0)`, `hsl()` and `hwb()`
   keep `none`, and are not legacy colors then.
10. **`contrast-color()`** gives white if the contrast of WCAG 2 is higher with white than with black, else black. The specification leaves the algorithm open.
11. **`display-p3-linear`** is a color space of `color()` and of mixes.
12. **Limits.** The color table of ADR 0046 counted mixes. It counts units now: one for each function that waits, and one for each 16 bytes of the arguments of a relative
    color. One color has at most 256, all together 65,536; a color beyond them is invalid. So a page cannot make the cascade evaluate a long text for each element. A product has at
    most 256 operators, because each makes the expression one level deeper. The text of a long sum or product takes linear time (`tools/swbtools/hostile_cases/math_and_colors.py`).

## Measured

Chrome 159, headless. The specified and the computed value of each case:

| Data (`crates/engine/tests/data/`) | Cases | Agree |
|---|---|---|
| `math-functions.txt`: all functions in seven properties | 190 | 189 |
| `math-types.txt`: units multiplied and divided | 123 | 119 |
| `math-order.txt`: the order and the parentheses of the text | 82 | 79 |
| `math-computed.txt`: computed values with percentages | 69 | 67 |
| `math-ranges.txt`: values out of range, the font size in `font`, decimal steps | 70 | 67 |
| `relative-colors.txt`: relative colors, `none`, mixes | 486 | 466 |
| `relative-colors-cascade.txt`: inheritance, custom properties, other properties, scripts, animations | 56 | 50 |

The numbers of the colors agree within 0.001 of their size: Chrome converts through matrices with fewer digits.

## Departures

- Percentages in a number (`order: calc(10% / 1px)`): Chrome takes 1% as 1px there, swb gives 0.
- swb keeps the value of a duration, not its terms (`calc(3s)`, Chrome `calc(1s * (3s / 1s))`).
- Chrome 159 writes both percentages of a `color-mix()` unless both are 50%. Chromium 148, whose answers most tests have, writes the second only if the first does not give it;
  swb does that.
- Chrome finds a chroma of 0.011 in `gray`, and so a hue in some grays from other spaces, where swb finds none, or another one.
- `calc(r)` of a channel that is `none` is 0 in swb, `none` in Chrome.
- A color function that a script sets through `element.style` is stored as its text, so the exact channels of rule 8 are those of the text there.
- During an animation `getComputedStyle` shows 8-bit colors (ADR 0044).
- `currentcolor` inside a function in `fillStyle` is the color of the canvas; Chrome takes black.
- Media queries know `calc()` only.
- The computed value of `font-style: oblique` has no angle, and that of `aspect-ratio` is the quotient.
