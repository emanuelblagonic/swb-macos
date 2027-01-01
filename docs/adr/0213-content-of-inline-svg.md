# ADR 0213: Markers, nested viewports and geometry from CSS in inline SVG

- Status: accepted
- Date: 2027-01-01
- Amends: ADR 0023, ADR 0194

## Context

Inline SVG drew shapes, text, `use`, gradients, patterns and masks. What it left out showed on pages with diagrams and charts: the arrow heads of lines are
`marker` elements, libraries put a chart into an `<svg>` inside another `<svg>`, `switch` gives a text for each language, and style sheets set `r`, `cx` or `d`
and animate them. `transform-box: fill-box`, which turns an icon about its own middle, had no effect: the icon flew around the corner of the drawing.

## Decision

1. **The geometry is style.** `x`, `y`, `cx`, `cy`, `r`, `rx`, `ry` and `d` are properties, and the attributes with these names are hints for them, as `fill`
   is. So a rule wins over an attribute, and transitions and animations work without more code. The values are in a shared record of their own
   (`style/src/properties/svg_geometry.rs`): most elements of a page have none, and circles that differ only in their place share the rest of the style.
2. **`d` is not a hint.** Thousands of icons would each have a style with their path in it. The initial value says "read the attribute"
   (`PathValue::Attribute`), and layout keeps the parsed path as before. A keyword such as `initial` in a rule means `none`, as Chrome shows it.
3. **`width` and `height` of a nested `<svg>` and of a `symbol` come from the attributes only.** Chrome 159 ignores the properties there, and the computed value
   is `auto`. One kind of group (`InnerView`) serves a `symbol`, an `<svg>` that a `use` draws, and a nested `<svg>`.
4. **A marker is read once and drawn at each vertex** (`layout/src/svg/marker.rs`), as the paint servers of ADR 0194 are. The directions of the vertices come from
   the segments as written: the parser keeps segments of the length 0 and the close command, which the drawing leaves out.
   A marker whose content stays inside its viewport needs no clip; the check runs once per marker.
5. **`context-fill` and `context-stroke`** are paints of their own in the style. The drawing commands carry the paints of the shape or of the `use` with the
   matrix that they were made for, so a gradient lies in a marker as it lies on the line.
6. **`paint-order`** orders the fill, the stroke and the markers of shapes and of text.
7. **`transform-box`** gives the box for the origin and the percentages of a transform. The bounding box of a group is known only after its content,
   so the commands are made in two passes: the first resolves the boxes, the second places.
   On boxes of HTML, `content-box` and `fill-box` mean the content box.
8. **Conditions** (`layout/src/svg/conditions.rs`). `switch` draws its first child that passes, also one that then draws nothing. `systemLanguage` passes for
   the language of the user in any region; swb's is English. `requiredExtensions` passes for the namespaces of HTML and MathML.
9. **Conditions act everywhere**, not only in a `switch`: on groups, on the shapes of a clip, on `tspan` and `a`, and on the element that a `use` names. They do
   not act on resources (`clipPath`, `mask`, `marker`, gradients), and not on the children of a gradient.
10. **SMIL geometry goes through the cascade**, as the other presentation attributes do: an animated `r` is a declaration above the rules of the author and below
   `!important` (ADR 0049 section 5). An animated `d` only stands for the attribute, so any rule for `d` wins, as in Chrome 159.
11. **Limits.** Markers take their copies from the limit of ADR 0194: 100,000 groups and shapes for the document. A shape whose markers need more than what is left
   draws none. The clips of nested viewports in turned groups take layers, 256 for the document.

## Measured in Chrome 159

The tests in `crates/engine/tests/svg_content.rs` hold 263 lines of boxes, computed values and hit tests and 2,128 points of 152 drawings; the module documentation of
`marker.rs` lists the rules that the specification does not have. What surprises most:

- `refX="center"` and the other keywords of SVG 2 count as 0. An invalid `markerWidth` counts as the default, 3.
- A closed subpath has the direction between its last and its first segment at both ends, also where the path goes on behind the close command.
- An `ellipse` with one radius of 0 has a bounding box with the size of the other.
- `use` of an `<svg>` takes `width` and `height` of the `use`, but only from its attributes.

## Consequences

- The box of an `svg` element's content is what Chrome says in more cases (`getBBox()`, `getBoundingClientRect()`), so libraries that measure their labels place them right.
- A page that sets `cx` on 10,000 circles in each frame resolves 10,000 styles in each frame. That takes as long as before within the noise: 60 frames a second at 1000x800.
  The same holds now for SMIL: 10,000 animated radii cost 5 µs of style each in a frame, where the layout used to read them alone (a frame of 230 ms in place of 136 ms in the headless frame loop, which updates three times a frame).
- Departures: a `marker` with `display: none` draws nothing (Chrome: it draws); a path of moves only draws one marker, not two; `d: revert` leaves the attribute;
  a relative `url()` in a computed `marker-start` stays relative, as in `clip-path`. A point exactly on the edge of a shape can hit the other side.
- Still missing: `image` (until ADR 0216), `foreignObject` (until ADR 0225), `textPath` (until ADR 0217), `getCTM()` and the other methods that give matrices and points.
