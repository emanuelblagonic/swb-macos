# ADR 0223: Words divided by dictionaries on macOS

- Status: accepted
- Date: 2027-01-01
- Amends: ADR 0222

## Context

With `hyphens: auto`, a browser divides words at the ends of lines without soft hyphens. That needs a dictionary of patterns for each language. Chrome brings its own on Linux and Windows and uses those of the system on macOS. swb
acted as with `manual` everywhere: the narrow columns of news pages had large gaps, and long German or Croatian words stuck out of them.

CSS Text 3 §5.4 leaves open which places a browser takes and when. The rules were measured in Chrome 159 on macOS 26 with about 1,900 answers: texts of one to twelve words in every width, words with punctuation, elements and
images around them, capitals, 30 languages, and the plans of `text-wrap`.

## Decision

1. **macOS uses the dictionaries of the system** (`CFStringGetHyphenationLocationBeforeIndex`, `crates/macos/src/hyphenation.rs`). They are on every Mac, know 21 languages, Croatian among them, and give the places of
   Chrome. Linux has no dictionaries in swb: pattern files have licenses of their own (ADR 0003), and no target page needs them. `FontContext::hyphenates` is false there, and `auto` acts as `manual`.
2. **The language is that of the nearest element with `lang`** (or `xml:lang`), as an inherited part of the style (`RareInherited::language`). A change of the attribute by a script restyles the elements inside. Elements
   with a language of their own do not share their style.
3. **The places are break opportunities with a hyphen**, like soft hyphens: the shaping cuts the text there, and the line builder has one group for each part (`inline/divided.rs`). A line may end at a place if its hyphen fits
   and, other than behind a soft hyphen:
   - the word itself does not fit, with one character of punctuation behind it. If only more text behind it does not fit, all of it moves to the next line;
   - it is not the last word of the paragraph. That one moves to the next line first and is divided only if it starts the line. This does not count if an element or an image starts in front of it;
   - there is no soft hyphen in the word that the line can reach.
4. **The rest of a word on the next line is a word of its own.** macOS gives `in-ternational`, but `ter-na-tion-al` for the rest. The groups come from the whole word, so such a line ends at a cut inside a group, with a hyphen.
5. **An English word with a capital at its start is not divided**: it can be a name. What is in front of the word up to the last ordinary break decides with it, so `(Considerations)` is divided.
6. **`overflow-wrap: anywhere` and `break-word`** use the places that fit. If none does, the text is cut anywhere, without a hyphen. The smallest content width counts the parts of a word with their hyphens, but not if two or more
   characters stand behind the word.
7. **The plans of `text-wrap` know the places**: they cost as much as soft hyphens (ADR 0222). In `balance` the last word may be divided on the line where it starts if the text then has as many lines as with greedy breaks.
8. **Of two plans that cost the same, the one with the later breaks wins**, also without hyphens.
9. **The smallest content width counts `text-indent`** for the first part of the text, as in Chrome. This came up in the measurements and acts on all systems.

## Limits of the work

macOS needs 20 µs for an ordinary word, 0.9 ms for one of 80 letters and 2 ms for one of 120. Words above 128 bytes are not divided. The places of up to 20,000 words for each of 32 languages stay in memory. One layout of a page looks up
new words for about 0.6 s: 20,000 different words of natural length, or 600 of 80 letters. The words behind that limit are not divided in this layout; the next one goes on.

## Results

`crates/engine/tests/automatic_hyphens.rs` holds 564 texts with the lines of Chrome 159, without a difference. The measurements before held more:

| Texts | As in Chrome | Different |
|---|---|---|
| Words, punctuation, elements, capitals, `overflow-wrap`, in every width | 1,324 | 27 |
| Random texts of 1 to 12 words | 254 | 6 |
| 31 languages and 6 fonts | 235 | 9 (all at ligatures) |
| Plans of `balance` (1,502 random paragraphs) | 1,492 | 10 |
| Plans of `pretty` (1,498 random paragraphs) | 1,465 | 33 |

Known differences:

- A place inside a ligature is no place ("of-fice" in Hoefler Text, which has a ligature for `ff`): Chrome shapes the parts again.
- In a chain of words with one dot or slash between them (`http://considerations.com/considerations`) Chrome sometimes takes only the last word.
- Beside an inline element that ends or starts inside the word, or that has padding, the smallest content width can be one or two characters too small.
- The language of the HTTP header `Content-Language` and of `<meta http-equiv>` does not count. `hyphenate-limit-chars` is not supported.

## Consequences

- `swb-text` depends on `swb-macos` on macOS.
- Another version of macOS can have other dictionaries. Then `crates/engine/tests/automatic_hyphens.rs` fails at single words, and Chrome shows the same difference.
- `RareInherited::language` is there for other uses of the language: the selection of fonts and `text-transform`.
