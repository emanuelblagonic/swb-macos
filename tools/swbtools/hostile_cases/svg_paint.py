"""Paint servers and masks of inline SVG, and references of boxes to them (ADR 0194)."""

from swbtools.hostile_cases.core import Page, case, doc, nest


def inline_svg(defs: str, shapes: str, css: str = "") -> Page:
    """A page with the definitions `defs` and one inline `<svg>` with `shapes`."""
    hidden = f"<svg width=0 height=0 style=position:absolute><defs>{defs}</defs></svg>"
    return Page(doc(f"{hidden}<svg width=800 height=500>{shapes}</svg>", css))


@case("inline SVG: patterns and masks that refer to each other, 40 deep, two uses each (ADR 0194)")
def inline_svg_reference_chains() -> Page:
    unit = "patternUnits=userSpaceOnUse width=40 height=40"
    defs = f"<pattern id=p0 {unit}><rect width=20 height=20 /></pattern><mask id=k0></mask>"
    for i in range(1, 41):
        uses = f"<rect width=40 height=40 fill=url(#p{i - 1}) mask=url(#k{i - 1}) />" * 2
        defs += f"<pattern id=p{i} {unit}>{uses}</pattern>"
        defs += f"<mask id=k{i}><rect width=800 height=500 fill=url(#p{i}) />{uses}</mask>"
    shapes = "".join(
        f"<rect width=800 height=500 fill=url(#p{i}) mask=url(#k{i}) />" for i in range(41)
    )
    return inline_svg(defs, shapes)


@case("inline SVG: a gradient of 100,000 stops, a chain of 10,000 gradients, a cycle (ADR 0194)")
def inline_svg_gradients() -> Page:
    stops = "".join(f"<stop offset={i / 1e5} stop-color=#{i % 4096:03x} />" for i in range(100_000))
    chain = "".join(f"<linearGradient id=c{i} href=#c{i + 1} />" for i in range(10_000))
    cycle = "<linearGradient id=x href=#y /><linearGradient id=y href=#x />"
    defs = f"<linearGradient id=s>{stops}</linearGradient>{chain}{cycle}"
    ids = ["s", "c0", "x"] * 700
    return inline_svg(defs, "".join(f"<circle r=400 fill=url(#{i}) />" for i in ids))


@case(
    "inline SVG: tiles of 1e-6 and 1e9 px, turned and flat patterns, 300 shapes with a pattern of "
    "their own of 2,000 shapes (ADR 0194)"
)
def inline_svg_patterns() -> Page:
    unit = "patternUnits=userSpaceOnUse"
    content = "<circle r=1e6 /><path d='M0 0L9 9 1e9 0z' stroke=red />"
    defs = "".join(
        f"<pattern id=a{i} {unit} width={w} height={h} patternTransform='{t}'>{content}</pattern>"
        for i, (w, h, t) in enumerate(
            [
                (1e-6, 1e-6, ""),
                (1e9, 1e9, "rotate(9)"),
                (1e9, 1e-6, ""),
                (30, 30, "scale(1e-9)"),
                (30, 30, "scale(1e9)"),
                (30, 30, "scale(1 0)"),
                (3000, 3000, "skewX(89.99)"),
            ]
        )
    )
    shapes = "".join(f"<rect width=800 height=500 fill=url(#a{i}) />" for i in range(7)) * 20
    many = "<rect width=9 height=9 />" * 2000
    for i in range(300):
        defs += f"<pattern id=b{i} {unit} width=30 height=30>{many}</pattern>"
        shapes += f"<circle cx=300 cy=200 r=200 fill=url(#b{i}) />"
    return inline_svg(defs, shapes)


@case("inline SVG: 3,000 masked shapes, and 200 masked groups in each other (ADR 0194)")
def inline_svg_masks() -> Page:
    defs = "<mask id=m><circle cx=200 cy=200 r=200 fill=#888 /></mask>"
    flat = "<rect width=800 height=500 mask=url(#m) />" * 3000
    return inline_svg(defs, flat + nest("<g mask=url(#m)>", "</g>", 200, flat[:42]))


@case(
    "clip-path: url() and mask: url() on 20,000 boxes, on 300 nested boxes, and with a clip path "
    "of 20,000 shapes (ADR 0194)",
    time_limit_s=10,
)
def svg_effects_on_boxes() -> Page:
    defs = (
        "<clipPath id=c><circle r=20 /></clipPath><mask id=m><circle r=20 fill=#fff /></mask>"
        f"<clipPath id=d>{'<circle r=20 />' * 20_000}</clipPath>"
        "<mask id=n clip-path=url(#d) mask=url(#m)><rect width=9999 height=9999 fill=#fff /></mask>"
    )
    css = "div{width:30px;height:30px;background:red}.c{clip-path:url(#c)}.m{mask:url(#m)}"
    css += ".d{clip-path:url(#d)}.n{mask:url(#n),url(#n),url(#none),url(#n)}"
    boxes = "".join(f"<div class={i}></div>" * 5000 for i in "cmdn")
    outer = "<div class='c n' style='width:auto;height:auto;padding:1px'>"
    nested = nest(outer, "</div>", 300, "x")
    hidden = f"<svg width=0 height=0 style=position:absolute><defs>{defs}</defs></svg>"
    return Page(doc(hidden + nested + boxes, css))


@case(
    "clip-path: url() with 10,000 characters of text on 2,000 boxes and 2,000 SVG shapes, and "
    "masks on one element in 3,000 lines and 2,000 columns, with 5,000 shapes, with a long text "
    "and with a stroke of 100,000 lines that no transform scales (ADR 0194)",
    time_limit_s=10,
)
def svg_effects_copies() -> Page:
    text = "<text y=20 fill=#fff>" + "text " * 2000 + "</text>"
    lines = "M0 0" + "".join(f"L{i % 30} {i * 7 % 30}" for i in range(100_000))
    line = f"<path d='{lines}' stroke=#fff vector-effect=non-scaling-stroke />"
    defs = (
        f"<clipPath id=t>{text}</clipPath><mask id=u>{text}</mask><mask id=l>{line}</mask>"
        f"<mask id=m>{'<rect width=30 height=30 fill=#fff />' * 5000}</mask>"
    )
    css = "div{width:30px;height:30px;background:red}.t{clip-path:url(#t)}.u{mask:url(#u)}"
    css += ".l{mask:url(#l)}p{width:40px}span{mask:url(#m)}"
    css += "main{columns:2000;column-gap:0;column-fill:auto;width:800px;height:30px}"
    css += "main div{height:60000px;mask:url(#m)}"
    boxes = "".join(f"<div class={i}></div>" * 2000 for i in "tul")
    shapes = "<rect width=300 height=300 clip-path=url(#t) />" * 2000
    body = f"<svg width=300 height=300><defs>{defs}</defs>{shapes}</svg><main><div></div></main>"
    return Page(doc(f"{body}<p><span>{'word ' * 3000}</span></p>{boxes}", css))


@case(
    "inline SVG: 5,000 gradients and 5,000 patterns that take their stops and their content from "
    "one with 200,000 children that are neither (ADR 0194)"
)
def inline_svg_template_children() -> Page:
    defs = f"<linearGradient id=t>{'<a></a>' * 200_000}</linearGradient>"
    defs += f"<pattern id=u width=1 height=1>{'<desc></desc>' * 200_000}</pattern>"
    shapes = ""
    for i in range(5000):
        defs += f"<linearGradient id=g{i} href=#t /><pattern id=p{i} href=#u />"
        shapes += f"<rect width=9 height=9 fill=url(#g{i}) stroke=url(#p{i}) />"
    return inline_svg(defs, shapes)


@case(
    "inline SVG and clip-path: path(): circles, lines, curves and dashes with points up to 1e15 px "
    "from the picture, filled, stroked, with a gradient and as a clip: the rasterizer calculates "
    "in fixed point (raster/far.rs, ADR 0194)"
)
def inline_svg_far_points() -> Page:
    defs = (
        "<linearGradient id=g><stop stop-color=red /><stop offset=1 stop-color=blue />"
        "</linearGradient><clipPath id=c><circle r=1e6 /></clipPath>"
    )
    paints = ("fill=red", "fill=url(#g)", "fill=none stroke=red", "clip-path=url(#c)")
    shapes = ""
    for far in ("1e6", "1e9", "1e12", "1e15"):
        for d in (
            f"M0 0L{far} 9 9 {far}z",
            f"M-{far} 5L{far} 6",
            f"M0 0Q{far} -{far} 9 9C{far} 9 -{far} 9 5 5",
            f"M9 9A{far} {far} 0 1 1 10 9",
        ):
            shapes += "".join(f"<path d='{d}' {paint} />" for paint in paints)
            shapes += f"<path d='{d}' stroke=blue stroke-width=1e7 stroke-dasharray=9e6 />"
        shapes += f"<circle r={far} /><circle cx={far} r={far} stroke=red fill=none />"
    small = f"<svg width=300 height=200 viewBox='0 0 1e-6 1e-6'>{shapes}</svg>"
    path = "M0 0L1e10 9L9 1e10zM-1e12 0Q9 9 1e12 9z"
    box = f"<div style=\"width:300px;height:200px;background:red;clip-path:path('{path}')\"></div>"
    return Page(inline_svg(defs, shapes).html + small + box)
