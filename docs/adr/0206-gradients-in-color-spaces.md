# ADR 0206: gradients in color spaces, and lines toward a corner

- Status: accepted
- Date: 2026-12-31
- Continues: ADR 0046 (wide colors, the tiles of linear gradients), ADR 0067 (conic gradients)

## Context

The header of airbnb.com had no background: its style is `linear-gradient(in srgb, …)`, and swb dropped every gradient that names a
color space. Style sheets made with current tools name one in all their gradients (`in oklab`). Gradients with stops in `oklch()` or `color()` had
the colors of a mix in sRGB, where Chrome mixes in Oklab. Gradients toward a corner (`to top right`) had a fixed angle of 45°,
which is right only for a square. `getComputedStyle` gave `to right` for `90deg` and kept `currentcolor`.

## Decision

1. **The direction stays as it is written** (`GradientDirection` in `crates/style/src/values/gradient.rs`): an angle or a side or corner, and whether
   the gradient has the `-webkit-` syntax. `LinearGradient::angle_in` gives the angle for a box. Toward a corner it is the angle at which the two
   corners beside it get the color of the middle; the line of `-webkit-linear-gradient(left top, …)` goes from corner to corner.
2. **`in <color space> [<method> hue]`** is read before or after the rest of the header for all three kinds. A gradient without it mixes in sRGB if
   all its stops are legacy colors, else in Oklab. The computed value holds the space only if it is not that default, as Chrome writes it. With the `-webkit-`
   syntax it is read and ignored.
3. **The mix** (`Interpolation`, `ColorPair`) uses the conversions and the missing components of `color-mix()` (`color_mix.rs`, ADR 0208 section 9). The result stays
   unclamped until it is sRGB.
4. **Painting.** A stop list (`raster/ramp.rs`) in another space is cut into up to 256 straight pieces in premultiplied sRGB for each pair of
   stops, exact at their ends: the error is below half a level, also next to black in linear light. A list has at most 8,192 pieces; one with more stops than
   that mixes in sRGB. Radial and conic gradients use the list as before. A linear gradient in another space computes its own pixels
   (`raster/linear.rs`), as they do. Linear gradients of legacy colors in sRGB keep the shader of tiny-skia and their pixels.
5. **The text** of a specified gradient has its own module (`cssom/gradient_text.rs`): the color space last, the horizontal side first,
   nothing for `to bottom`, `180deg`, `ellipse`, `farthest-corner`, `at center` and `from 0deg`, and a stop with two positions as two stops. The computed text
   keeps the direction, the prefix and the angle, and has the element's color for `currentcolor`. `in srgb` stays in the specified text if the
   text would mix in Oklab without it (departures).
6. **Many stops.** A linear gradient with more than 64 stops goes through the same code in sRGB: tiny-skia looks for the place of each pixel from the first stop on.
   100,000 stops in a box of 1,200 x 700 px took 16 s and take 0.3 s now, with the start of the browser.
7. **Angles from `calc()`, `min()`, `max()` and `clamp()`** are valid wherever an angle is (`parse_angle`), not only in conic gradients: `rotate()`, `skew()`,
   `hue-rotate()`, `font-style`, hues of colors, `linear-gradient()`. The largest angle is 2.86708e15 degrees, a multiple of 360; `NaN` is 0.
8. **The text of math functions** has the units of CSS Values 4 section 10.10.1: `calc(1in + 1px)` is `calc(97px)`, `calc(1turn / 8 + 10deg)` is `calc(55deg)`, `calc(500ms)`
   is `calc(0.5s)`. `min()`, `max()` and `clamp()` are computed if no argument depends on the element, and `infinity * 1px` and `NaN * 1px` are written so. `clamp()` takes
   `none` for an end, `calc()` takes `NaN` in lengths and numbers, and `opacity` takes a percentage from a math function. ADR 0208 has the rest of the math functions.

## Measured

Chrome 159, headless, scale 1.

- `tests/data/gradient-text.txt`: 146 gradients with their specified and computed text.
- `tests/data/gradient-spaces.txt`: 106 gradients (directions, 14 spaces, hue methods, hints, tiles, wide colors) at 24 points each.
  101 agree at each point within 3 levels (Chrome dithers); the others are the grays below.
- `tests/data/computed-angles.txt`: 35 values with computed angles; `tests/data/math-text.txt`: 70 values with math functions.

## Departures

- White, black and grays in `lch` and `oklch`: CSS Color 4 section 12.2 says that their hue is missing, so the mix has the hue of
  the other color; swb does that. In Chrome a gradient from white to blue passes through a hue between that of blue and about 202°. It does not do so
  in `hsl`, and `color-mix()` does not do so either.
- Chrome drops `in srgb` from the specified text if no stop is written with a color function of CSS Color 4, though a `color-mix()` in it computes to
  such a color. swb parses the text again for a style attribute and would then mix in Oklab, so it keeps `in srgb` there.
- `-webkit-radial-gradient()` and `-webkit-gradient()` parse, but paint nothing (backlog).
