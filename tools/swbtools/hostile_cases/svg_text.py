"""SVG text and stroke dashes in inline SVG (ADR 0050)."""

from swbtools.hostile_cases.core import Page, case, doc, nest

# --- SVG text (ADR 0050) -----------------------------------------------------


@case(
    "inline SVG: 100,000 <text> elements, past the limit of 50,000 shapes per document "
    "(ADR 0023, ADR 0050)",
    expect_log="shapes in the document",
)
def svg_text_many_elements() -> Page:
    texts = "".join(
        f"<text x={i % 900} y={20 + i % 700} font-size=9>a</text>" for i in range(100_000)
    )
    return Page(doc(f"<svg width=1000 height=800>{texts}</svg>"))


@case(
    "inline SVG: one <text> of 400,000 characters, past the limit of 50,000 characters of text "
    "per document (ADR 0050)",
    expect_log="characters of text in the document",
)
def svg_text_very_long() -> Page:
    words = "lorem ipsum dolor sit amet " * 15_000
    return Page(
        doc(f"<svg width=1000 height=800><text x=10 y=40 font-size=12>{words}</text></svg>")
    )


@case(
    "inline SVG: text with font sizes of 1e9, 1e30 and 16384 px, filled and stroked, in a "
    "transformed and clipped <svg> (ADR 0050)"
)
def svg_text_huge_font_sizes() -> Page:
    sizes = ["1e9", "1e30", "16384", "100000", "1e-30", "0", "3e38"]
    texts = "".join(
        f"<text x={i * 10} y=400 font-size={size} stroke=red stroke-width=3 "
        "stroke-dasharray='5 3' text-anchor=middle dominant-baseline=middle>Wg</text>"
        for i, size in enumerate(sizes)
    )
    svg = (
        "<svg width=1000 height=800 viewBox='0 0 100 100'>"
        f"<g transform='rotate(20 50 50)'>{texts}</g></svg>"
    )
    return Page(doc(svg))


@case(
    "inline SVG: <text> with position lists of 10,000 entries (the limit) and 12,000 characters, "
    "and 3,000 <tspan> elements with their own lists (ADR 0050)"
)
def svg_text_position_lists() -> Page:
    xs = " ".join(str(i % 900) for i in range(20_000))
    ys = " ".join(str(10 + i % 700) for i in range(10_000))
    text = (
        f"<text x='{xs}' y='{ys}' dx='1 2 3' dy='1 2 3' font-size=10>"
        + "abcdefghij" * 1_200
        + "</text>"
    )
    spans = (
        "<text x=5 y=50 font-size=10>"
        + "".join(f"<tspan x='1 2 3' dy='{i % 5}'>t{i}</tspan>" for i in range(3_000))
        + "</text>"
    )
    return Page(doc(f"<svg width=1000 height=800>{text}{spans}</svg>"))


@case(
    "inline SVG: <tspan> elements nested 400 deep, past the limit of 32 (ADR 0050)",
)
def svg_text_deep_tspans() -> Page:
    inner = nest("<tspan fill=red>", "</tspan>", 400, "deep")
    return Page(doc(f"<svg width=300 height=100><text x=10 y=50>before {inner} after</text></svg>"))


@case(
    "inline SVG: stroked text and lines of 1e6 px with dashes of 0.0001 px, past the limit of "
    "100,000 dashes per stroke (ADR 0023, ADR 0050)",
    expect_log="too many dashes",
)
def svg_text_tiny_dashes() -> Page:
    text = (
        "<text x=10 y=60 font-size=40 fill=none stroke=black stroke-width=2 "
        "stroke-dasharray='0.0001 0.0001'>Dashes " + "W" * 200 + "</text>"
    )
    lines = (
        "<line x1=0 y1=100 x2=1000000 y2=100 stroke=black stroke-width=3 "
        "stroke-dasharray='0.0001 0.0001' />"
        "<circle cx=500 cy=500 r=100000 fill=none stroke=black stroke-width=3 "
        "stroke-dasharray='0.0001 0.0001' />"
    )
    return Page(doc(f"<svg width=1000 height=800>{text}{lines}</svg>"))


@case(
    "inline SVG: 5 <text> elements of 10,000 wide glyphs at 200 px: the outlines run past the "
    "limit of 1,000,000 path segments of one layout (ADR 0050)",
    time_limit_s=10,
)
def svg_text_outline_budget() -> Page:
    texts = "".join(
        f"<text x=0 y={150 * (i + 1)} font-size=200 fill=blue>{'W@g%' * 2_500}</text>"
        for i in range(5)
    )
    return Page(doc(f"<svg width=1000 height=800>{texts}</svg>"))


# --- The rest of SVG text (ADR 0217) -------------------------------------------


@case(
    "inline SVG: 4,000 labels, each with an angle, a size and a stroke of its own: no mask of a "
    "glyph is used twice (ADR 0217)"
)
def svg_text_turned_labels() -> Page:
    texts = "".join(
        f"<text transform='translate({i * 37 % 900} {i * 53 % 700}) rotate({i * 0.0901:.4f})' "
        f"font-size={9 + i % 97 * 0.31:.2f} stroke=red stroke-width={0.1 + i * 0.0003:.4f}>"
        "Label</text>"
        for i in range(4_000)
    )
    return Page(doc(f"<svg width=1000 height=800>{texts}</svg>"))


@case("inline SVG: 50,000 characters on a path of 20,000 curves (ADR 0217)")
def svg_text_on_a_long_path() -> Page:
    curves = "".join(
        f"Q{i * 2} {i * 37 % 300} {i * 2 + 1} {i * 53 % 300}" for i in range(20_000)
    )
    words = "abcd " * 10_000
    return Page(
        doc(
            f"<svg width=1000 height=800><path id=p d='M0 50{curves}' fill=none />"
            f"<text font-size=8><textPath href='#p'>{words}</textPath></text></svg>"
        )
    )


@case(
    "inline SVG: 30 nested lines of decoration under 30,000 characters, and 1,000 texts with two "
    "blurred shadows (ADR 0217)"
)
def svg_text_lines_and_shadows() -> Page:
    line = "style='text-decoration:underline overline line-through'"
    lined = nest(f"<tspan {line}>a", "</tspan>", 30, "b " * 15_000)
    shadow = "style='text-shadow:1px 1px 9px red,2px 2px 30px blue'"
    texts = "".join(
        f"<text x={i % 900} y={i % 700} font-size=40 {shadow}>Shadow</text>" for i in range(1_000)
    )
    return Page(doc(f"<svg width=1000 height=800><text y=20>{lined}</text>{texts}</svg>"))


@case("inline SVG: 5,000 questions of a script about the characters of a long text (ADR 0217)")
def svg_text_many_questions() -> Page:
    script = (
        "let sum = 0;"
        "for (let i = 0; i < 5000; i++) sum += t.getStartPositionOfChar(i).x"
        " + t.getSubStringLength(i, 100) + t.getExtentOfChar(i).width + t.getBBox().width;"
        "document.title = sum;"
    )
    words = "lorem ipsum " * 3_000
    return Page(
        doc(
            f"<svg width=1000 height=800><text id=t y=20>{words}</text></svg>"
            f"<script>{script}</script>"
        )
    )


@case(
    "inline SVG: 40,000 copies of a text of 1,000,000 characters, of spaces that collapse, and of "
    "lists of 10,000 and of no entries (ADR 0217)",
    expect_log="characters of text in the document",
)
def svg_text_copies() -> Page:
    texts = {
        "a": f"<text id=a>{'lorem ' * 160_000}</text>",
        "b": f"<text id=b>a{' ' * 900_000}b</text>",
        "c": f"<text id=c x='{'1 ' * 10_000}' y='{'1 ' * 10_000}'>ab</text>",
        "d": f"<text id=d x='{',' * 900_000}' y='{'1' * 900_000}'>ab</text>",
    }
    drawings = []
    for name, text in texts.items():
        uses = f"<use href=#{name} />" * 13_000
        drawings.append(f"<svg width=900 height=200><defs>{text}</defs>{uses}</svg>")
    return Page(doc("".join(drawings)))


@case(
    "inline SVG: 45,000 texts in 60 elements with a line each (ADR 0217)",
    expect_log="characters of text in the document",
)
def svg_text_in_lined_groups() -> Page:
    texts = "<text y=20>a</text>" * 45_000
    lined = nest("<g text-decoration=underline>", "</g>", 60, texts)
    return Page(doc(f"<svg width=900 height=400>{lined}</svg>"))


@case("text: thousands of large glyphs that cover each other: their masks are not kept (ADR 0217)")
def svg_text_large_overlapping_glyphs() -> Page:
    places = " ".join(f"{i / 1000}" for i in range(4_000))
    svg = f'<svg width="400" height="300"><text y="240" x="{places}" font-size="250">'
    html = '<div style="font-size:400px;letter-spacing:-1.015em;white-space:nowrap">'
    return Page(doc(f"{svg}{'@' * 4_000}</text></svg>{html}{'@' * 1_000}</div>"))
