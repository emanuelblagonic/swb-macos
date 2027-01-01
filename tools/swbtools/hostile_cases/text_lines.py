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
