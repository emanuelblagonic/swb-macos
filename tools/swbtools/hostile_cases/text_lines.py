"""Lines of `text-decoration` (ADR 0218), justified text and tab stops (ADR 0219)."""

from swbtools.hostile_cases.core import Page, case, doc

# --- Lines of text-decoration (ADR 0218) -------------------------------------


@case(
    "text-decoration: one line of 300,000 letters with tails and a dotted, a wavy and a solid "
    "line with gaps around each of them (ADR 0218)"
)
def decoration_gaps_of_a_long_line() -> Page:
    text = "gjpqy," * 50_000
    lines = "".join(
        f"<p style='white-space:nowrap;text-decoration:underline {style} red'>{text}</p>"
        for style in ("solid", "dotted", "wavy", "double")
    )
    return Page(doc(lines))


@case(
    "text-decoration: 400 nested elements that each ask for a wavy line of another color, on "
    "40 lines of text (ADR 0218)"
)
def decoration_nested_waves() -> Page:
    spans = "".join(
        f"<span style='text-decoration:underline overline wavy rgb({i % 256} 0 {i % 199})'>"
        for i in range(400)
    )
    text = "going down " * 300 + "</span>" * 400
    return Page(doc(f"<div style='width:600px'>{spans}{text}</div>"))


@case(
    "text-decoration: 180,000 letters with tails inside of 500 nested underlined elements, all "
    "with the same line, and inside of 500 with lines of other places (ADR 0218)"
)
def decoration_gaps_of_nested_lines() -> Page:
    text = "gj " * 60_000
    moved = "".join(f"<u style='text-underline-offset:{i % 90}px'>" for i in range(500))
    return Page(
        doc(
            f"<div style='font-size:10px;width:600px'>{'<u>' * 500}{text}{'</u>' * 500}"
            f"{moved}{text[:9000]}{'</u>' * 500}</div>"
        )
    )


@case(
    "text-decoration: thickness, offset and font size of 1e30, 0 and 1e-30 px, with every style, "
    "20 shadows and a transform (ADR 0218)"
)
def decoration_extreme_lengths() -> Page:
    sizes = ("1e30px", "1e-30px", "0px", "-1e30px", "30000px", "1e9%", "from-font")
    styles = ("solid", "double", "dotted", "dashed", "wavy")
    shadow = ",".join(f"{i}px {i}px {i}px red" for i in range(20))
    lines = "".join(
        f"<p style='text-decoration:underline overline line-through {style};"
        f"text-decoration-thickness:{size};text-underline-offset:{offset};"
        f"text-shadow:{shadow}'>gap <b style='font-size:{size}'>j</b></p>"
        for style in styles
        for size in sizes
        for offset in sizes
    )
    return Page(doc(f"<div style='transform:rotate(3deg) scale(2)'>{lines}</div>"))


@case(
    "text-decoration: 60,000 short links with gaps and dotted lines on one page, all visible "
    "(ADR 0218)"
)
def decoration_many_links() -> Page:
    link = "<a href=#x style='text-decoration:underline dotted'>gj</a> "
    return Page(doc(f"<div style='font-size:3px;line-height:3px'>{link * 60_000}</div>"))


# --- Justified text and tab stops (ADR 0219) ---------------------------------


@case(
    "tabs: 100,000 letters with tabs on one line of a <pre>, in one text and in 30,000 elements "
    "(ADR 0219)"
)
def tabs_on_one_line() -> Page:
    spans = "<span>a\t</span>" * 30_000
    text = "a\t" * 100_000
    return Page(doc(f"<pre>{text}</pre><pre>{spans}</pre>"))


@case(
    "tabs: 100,000 tabs that are glued together with U+2060, in a narrow block that may break "
    "anywhere, and in one that may not (ADR 0219)"
)
def tabs_without_breaks() -> Page:
    glued = "\t\u2060" * 100_000
    return Page(
        doc(
            "<div style='white-space:pre-wrap;overflow-wrap:anywhere;width:300px'>"
            f"{glued}</div><div style='white-space:pre-wrap;width:300px'>{glued}</div>"
        )
    )


@case("tabs: `tab-size` of 1e30, 1e-30 px and 0 with 20,000 tabs each (ADR 0219)")
def tabs_extreme_sizes() -> Page:
    text = "a\t" * 20_000
    blocks = "".join(
        f"<pre style='tab-size:{size}'>{text}</pre>"
        for size in ("1e30", "1e30px", "1e-30px", "0", "1e-30")
    )
    return Page(doc(blocks))


@case(
    "text-align: justify: 60,000 words in narrow lines, on one line of 10,000,000 px, and with "
    "`text-justify: inter-character` (ADR 0219)"
)
def justified_long_text() -> Page:
    words = "word and " * 60_000
    return Page(
        doc(
            f"<div style='text-align:justify;width:300px'>{words}</div>"
            "<div style='text-align:justify;text-align-last:justify;width:9999999px'>"
            f"{words}</div>"
            "<div style='text-align:justify;text-justify:inter-character;width:300px'>"
            f"{words}</div>"
        )
    )


@case("text-wrap: balance: 10,000 paragraphs below one float (ADR 0219)")
def balanced_paragraphs_below_a_float() -> Page:
    paragraph = (
        "<p style='text-wrap:balance;width:300px;margin:0'>"
        "The quick brown fox jumps over the lazy dog and runs away</p>"
    )
    return Page(
        doc(f"<div style='float:left;width:9px;height:5px'></div>{paragraph * 10_000}")
    )


@case(
    "soft hyphens: 100,000 letters with a U+00AD behind each, in one text and in elements, in "
    "1 px, in 300 px, without a width, and with a `hyphenate-character` of 1 MB (ADR 0222)"
)
def soft_hyphens() -> Page:
    text = "a\u00ad" * 100_000
    spans = "<span>a\u00ad</span>" * 30_000
    long = "x" * 1_000_000
    return Page(
        doc(
            f"<div style='width:1px'>{text}</div><div style='width:300px'>{text}</div>"
            f"<div style='width:300px;font-size:0'>{text}</div><div style='width:300px'>{spans}"
            f"</div><div style='width:300px;hyphenate-character:\"{long}\"'>{text}</div>"
            f"<div style='width:300px;float:left;overflow-wrap:anywhere'>{text}</div>"
        )
    )


@case("soft hyphens: 2,000 balanced and pretty paragraphs of 100 parts of words (ADR 0222)")
def planned_soft_hyphens() -> Page:
    parts = "abc\u00ad" * 100
    return Page(
        doc(
            "".join(
                f"<p style='text-wrap:{wrap};width:{300 + i % 900}px;margin:0'>{parts}</p>"
                for i in range(1_000)
                for wrap in ("balance", "pretty")
            )
        )
    )


@case(
    "automatic hyphens: 50,000 different long words, one word of 1 MB, chains of words without "
    "a space, and a language for each word (ADR 0223)"
)
def automatic_hyphens() -> Page:
    letters = "considerationsinternationalizationadministration"
    words = " ".join(
        letters[i % 40 :] + letters[: i % 37] + chr(97 + i % 26) for i in range(50_000)
    )
    chain = "considerations/" * 20_000
    spans = "".join(
        f"<b lang='x{i}'>considerations</b><b lang=en>administration</b> " for i in range(10_000)
    )
    styles = "hyphens:auto;margin:0;"
    return Page(
        doc(
            f"<div lang=en><p style='{styles}width:60px'>{words}</p>"
            f"<p style='{styles}width:60px'>{'considerations' * 70_000}</p>"
            f"<p style='{styles}width:60px'>{chain}</p>"
            f"<p style='{styles}width:60px;overflow-wrap:anywhere'>{chain}</p>"
            f"<p style='{styles}width:1px;overflow-wrap:anywhere'>{words}</p>"
            f"<p style='{styles}width:min-content'>{chain}</p>"
            f"<p style='{styles}width:60px;float:left'>{spans}</p></div>"
        )
    )


@case(
    "automatic hyphens: 10,000 blocks with a word of 80 letters each, 300 words with a break "
    "behind each letter, 20,000 languages, and 300,000 spaces behind 100,000 words (ADR 0223)"
)
def divided_words_in_blocks() -> Page:
    def word(i: int, length: int) -> str:
        return "".join(chr(97 + (i * (k + 7) + k * k * 5) % 26) for k in range(length))

    blocks = "".join(f"<div style='width:60px'>{word(i, 80)}</div>" for i in range(10_000))
    cut = " ".join(word(i, 128) for i in range(300))
    spans = "".join(f"<b lang=en-x-{i}>consideration </b>" for i in range(20_000))
    return Page(
        doc(
            f"<div lang=en style='hyphens:auto'>{blocks}"
            f"<p style='width:200px;word-break:break-all'>{cut}</p>"
            f"<p style='width:60px'>{spans}</p>"
            f"<p style='white-space:pre-wrap;width:200px'>{'ab&nbsp;' * 100_000}"
            f"{' ' * 300_000}x</p></div>"
        )
    )


@case("automatic hyphens: 2,000 balanced and pretty paragraphs of 60 long words (ADR 0223)")
def planned_automatic_hyphens() -> Page:
    text = "considerations of internationalization " * 20
    return Page(
        doc(
            "".join(
                f"<p lang=en style='hyphens:auto;text-wrap:{wrap};width:{300 + i % 900}px;"
                f"margin:0'>{text}</p>"
                for i in range(1_000)
                for wrap in ("balance", "pretty")
            )
        )
    )
