# ADR 0195: Number, date and color fields

Status: accepted (2026-12-30), section 9 added 2026-12-31

## Context

`<input>` of the types `number`, `date`, `time`, `datetime-local`, `month`,
`week` and `color` were text fields (ADR 0013). A number had no arrows, a date
showed `2026-12-30` and took any text, and a color showed `#rrggbb`. The user
could not see which parts a date needs, and an empty date looked like an
empty text field. Pages that sell tickets or book rooms depend on these fields.

The specification leaves the look and the keys to the browser. We measured
Chrome 159 on macOS: the sizes, the keys, the events and the styles that pages
can give to the parts (`::-webkit-inner-spin-button` and others).

## Decision

1. **On macOS only.** `swb_style::FIELD_PARTS` turns the parts on. On Linux the
   fields stay as they were: they have no panels there, and a color field
   without a panel cannot be changed.
2. **The parts are boxes of layout, not elements** (`swb_layout::control::parts`).
   A date has one box for each piece of its text, a part or the text between two
   parts, and an icon; a number has its two arrows; a color has its swatch. Each
   box with a pseudo-element of Chrome has its style: `::-webkit-inner-spin-button`,
   `::-webkit-calendar-picker-indicator`, `::-webkit-color-swatch-wrapper` and
   `::-webkit-color-swatch`. Their default rules are in `ua-macos.css`. Pages
   hide the arrows with the first one, and stretch the invisible icon over the
   whole field with the second one; both work. The style of the pieces
   (`::-webkit-datetime-edit-…`) and a pseudo-class after a part (`…:hover`) are not
   there.
3. **The width of a date does not depend on its value.** A part is as wide as
   the widest text that it can show, as in Chrome.
4. **The entry of the user is a model of its own** (`forms/dates.rs`), next to
   the value of the control. The value stays empty while a part is missing; the
   entry knows what is there. `DateEntry::of` gives the entry that counts: the one
   of the user, or a new one if a script or an attribute changed the value, the
   type or the limits. So nothing has to tell the entry about a change. An
   incomplete entry is `validity.badInput`.
5. **Keys, presses and events** (`page/fields.rs`, measured). Digits fill a part
   and go on to the next one when no further digit fits; the vertical arrows step
   a part around, the horizontal ones and Tab go between parts. A date fires
   `input` and `change` at each change of its value. A number fires `beforeinput`,
   `input` and `change` for a key; under a held arrow it steps after 500 ms and
   then every 50 ms, and `change` comes once, between `mouseup` and `click`.
   Departure: digits choose a month also where the field shows its name.
   Departure: the icon is no stop of Tab of its own; Space in a part opens the
   panel.
6. **The panels are those of macOS** (`crates/macos/src/picker.rs`): a calendar
   and a clock (`NSDatePicker`) in a popover at the field, and the color panel.
   The page asks and gets answers later (`page/pickers.rs`, like the lists of
   selects); it runs on while a panel is open and keeps its focus. A panel
   closes when its field goes away or gets `disabled` or `readonly`, or a date's when the
   page scrolls. Each request has a number, and the answers carry it: what comes late from
   one panel does not change the field of the next one. The times go between the page and
   the panel as UTC, because a date field has no time zone.
7. **The order of day, month and year** is that of the user's system
   (`swb_macos::date_patterns`), in windows. Pages that run without a window have the
   format of the United States, so that tests do not depend on the machine. A page can
   tell the format from the width of a field, as in Chrome.
8. **A panel needs a click or a key of the user** (HTML "show the picker, if
   applicable"), and uses it up: a page cannot open panels again and again.
9. **A file field** is a button and a text beside it, on macOS. Before, the whole field was one
   button. The button is a box of the pseudo-element `::file-selector-button`, which many pages
   give their own look; it can also float, be a block or be hidden. The field is as wide as 34
   digits, or as its content with `field-sizing: content`. The text is "No file chosen", the
   name of the file or the number of files. A name that does not fit is cut in the middle, so
   that its end stays visible. All of it was measured in Chrome 159.
   Departure: in a field with `dir=rtl` the button stays on the left, because swb has no lines
   from right to left.

## Consequences

- Pages with date, number and color fields can be used as in Chrome.
- `<input type=number>` and the date fields are higher and wider than before on
  macOS, as in Chrome.
- A selector with an unknown `::-webkit-…` pseudo-element is valid now, on all
  systems, and matches nothing. The selector list around it stays, as the
  specification says ([CSS Selectors 4](https://www.w3.org/TR/selectors-4/#compat)).
- Placeholders and month names are in English.
- `showPicker()` and a click by a script open the panels, after a click or a key of the
  user.
- A typed 0 becomes the least number of its part when the field loses the focus, unless a
  script made the field fixed in between.
- `showPicker()` on a field without a box shows nothing, but uses the click up. (Not
  measured in Chrome.)
