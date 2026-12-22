# The macOS port

The port of swb to macOS on Apple silicon (`aarch64-apple-darwin`), on the
branch `macos`. Measured on macOS 26.4 with Rust 1.99.

## State

| Part | State |
|------|-------|
| Release build without `media` and `webgl` | works, no code change was needed |
| Window | opens, loads and shows pages |
| System fonts | work (Core Text, ADR 0006 "Update (2026-12-22)") |
| JavaScript, headless | works |
| JavaScript in the window | off: the stack limit of macOS is 8,176 KiB, swb needs 8,192 |

## Build and run

```sh
cargo build --release -p swb --target aarch64-apple-darwin
target/aarch64-apple-darwin/release/swb https://senko.net/
```

Homebrew is not needed. Do not run `just check` on macOS: the GPU crates use
Linux APIs. Test the crates that you change one by one, for example
`cargo test -p swb-text`.

## Decisions

- **Font binding**: the crate `core-text` 20.1, not `objc2-core-text`
  (needs `unsafe`) and not a newer `core-text` (second copies of
  `core-graphics` and `core-foundation`). Upgrade it together with winit.
- **Font rules**: those of Chrome on macOS, measured with text widths, not
  the Linux families. Pages look as their authors on a Mac see them.
- **Descriptions from the font files**: Core Text finds the files; the
  shared code of `swb-text` reads weights, styles and names from them.
- **No page text to Core Text**: a font name of a page could make macOS open
  a font download dialog and block the browser. Only installed names go to
  Core Text; the names of the fonts that macOS does not list (Times,
  Courier, rare scripts) come from the system's font files (ADR 0006).
- **PingFang**: left out, because its outlines are in the undocumented
  `hvgl` table. Hiragino Sans GB and Heiti TC take its place.
- **`fontconfig_bundled` tests**: not compiled on macOS, because system mode
  does not use fontconfig there.

## Open problems

Found on the way and not fixed:

- **Line height of Times, Helvetica and Courier.** Chrome on macOS makes the
  ascent of these three families larger by 15 % of ascent plus descent
  (measured at 100 px: Helvetica 92 + 23, the file says 77 + 23). swb uses
  the values of the file, so `line-height: normal` is 1.0 and not 1.15.
  Times and Helvetica are the default fonts, so many pages have tighter
  lines than in Chrome.
- **System font.** San Francisco has an optical size axis (`opsz`) and a
  tracking table (`trak`). swb applies neither: `system-ui` text is
  narrower than in Chrome (12 % at 12 px, 5 % at 20 px, 2 % at 40 px).
- **Skia** (the font). Its weight axis goes from 0.48 to 3.2, not from 100
  to 900. swb clamps 400 to 3.2, so its text is always black.
- **Color glyphs.** swb does not draw them on any platform. On macOS,
  characters that only Apple Color Emoji has are invisible.
- **Memory.** A face is read whole on first use. Apple Color Emoji has about
  200 MB; a page with one emoji reads it.
- **Fallback in serif text** uses the sans-serif order (ADR 0006).
- **Fallback before Times.** When the page's font exists but lacks a
  character and the list names no other font, Chrome takes the character
  from Times, swb from the fallback order.
- **`-apple-system`** is the system font in swb (the style crate maps it to
  `system-ui`, on all platforms), but Times in the measured Chrome.
- **❤ (U+2764)** without a variation selector: Chrome takes a wider glyph
  (91 px instead of 60 px at 100 px).
- **Cost of the first fallback.** The first character that the fallback
  order does not have, and the first `local()`, read all installed fonts'
  tables (0.5 s). A character that no font has is looked for in all faces,
  about 0.5 ms for each different character.
- **Leak in `core-text` 20.1.** Each lookup of a family leaves about 3 KB.
  The family cache of the font context limits it to one lookup per name.
