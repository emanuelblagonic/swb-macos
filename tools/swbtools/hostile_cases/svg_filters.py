"""Hostile pages for the `filter` elements of SVG (ADR 0215)."""

from swbtools.hostile_cases.core import Page, case, doc

NOISE = "<feTurbulence baseFrequency='.01' numOctaves='100000'/>"


def _drawing(filters: str, content: str, size: int = 600) -> str:
    """An `svg` element with definitions of filters and content."""
    return f"<svg width={size} height={size}><defs>{filters}</defs>{content}</svg>"


@case("inline SVG: 2,000 elements with a filter of 50 primitives each (ADR 0215)")
def inline_svg_filter_many_users() -> Page:
    steps = "<feGaussianBlur stdDeviation='3'/><feOffset dx='1'/>" * 25
    rects = "".join(
        f"<rect x={i % 50 * 12} y={i // 50 * 15} width=10 height=12 filter='url(#f)'/>"
        for i in range(2_000)
    )
    return Page(doc(_drawing(f"<filter id=f>{steps}</filter>", rects)))


@case(
    "inline SVG: a filter of 100,000 primitives (MAX_STEPS 256, ADR 0215)",
    expect_log="primitives is ignored",
)
def inline_svg_filter_long_chain() -> Page:
    steps = "<feOffset dx='.01'/>" * 100_000
    rect = "<rect width=300 height=300 filter='url(#f)'/>"
    return Page(doc(_drawing(f"<filter id=f>{steps}</filter>", rect)))


@case("inline SVG: turbulence with 100,000 octaves on the whole page, 20 times (ADR 0215)")
def inline_svg_filter_octaves() -> Page:
    css = "div{position:absolute;inset:0;filter:url(#f)}"
    box = "<div>noise</div>" * 20
    return Page(doc(_drawing(f"<filter id=f>{NOISE}</filter>", "", 1) + box, css))


@case("inline SVG: filters inside filters, 400 deep, each with its own region (ADR 0215)")
def inline_svg_filter_nested() -> Page:
    filters = "<filter id=f><feGaussianBlur stdDeviation='2'/><feTile/></filter>"
    groups = "<g filter='url(#f)' transform='rotate(1)'>" * 400
    content = f"{groups}<rect width=90 height=90 />{'</g>' * 400}"
    boxes = "<div style='filter:url(#f)'>" * 400 + "text" + "</div>" * 400
    return Page(doc(_drawing(filters, content) + boxes))


@case("inline SVG: a filter with huge, tiny and infinite numbers everywhere (ADR 0215)")
def inline_svg_filter_numbers() -> Page:
    values = ["1e38", "-1e38", "1e-40", "0", "1e999", "NaN", "2147483648", "-0.0001"]
    filters = []
    for i, v in enumerate(values):
        steps = (
            f"<feGaussianBlur stdDeviation='{v}'/><feOffset dx='{v}' dy='{v}'/>"
            f"<feMorphology operator=dilate radius='{v}'/>"
            f"<feDisplacementMap in=SourceGraphic in2=SourceGraphic scale='{v}'/>"
            f"<feTurbulence baseFrequency='{v}' seed='{v}' numOctaves='{v}' stitchTiles=stitch />"
            f"<feDiffuseLighting surfaceScale='{v}' diffuseConstant='{v}'>"
            f"<fePointLight x='{v}' y='{v}' z='{v}'/></feDiffuseLighting>"
            f"<feSpecularLighting specularExponent='{v}'><feSpotLight x='{v}' pointsAtX='{v}' "
            f"limitingConeAngle='{v}'/></feSpecularLighting>"
            f"<feColorMatrix values='{' '.join([v] * 20)}'/>"
            f"<feConvolveMatrix order='{v}' kernelMatrix='{v}' divisor='{v}' bias='{v}'/>"
            f"<feConvolveMatrix kernelMatrix='{' '.join([v] * 9)}'/>"
            f"<feComposite operator=arithmetic in2=SourceGraphic k1='{v}' k4='{v}'/>"
            f"<feComponentTransfer><feFuncR type=gamma exponent='{v}' amplitude='{v}'/>"
            f"<feFuncG type=table tableValues='{v} {v}'/></feComponentTransfer>"
            f"<feFlood x='{v}' y='{v}' width='{v}' height='{v}'/><feTile/><feMerge/>"
        )
        filters.append(f"<filter id=a{i}>{steps}</filter>")
        filters.append(f"<filter id=b{i} x='{v}' y='{v}' width='{v}' height='{v}'>{steps}</filter>")
    rects = "".join(
        f"<rect x={i * 70} width=60 height=60 filter='url(#{k}{i})'/>"
        for i in range(len(values))
        for k in "ab"
    )
    return Page(doc(_drawing("".join(filters), rects)))


@case("inline SVG: 300 nested boxes with a filter over 20,000 words (MAX_FRAGMENTS, ADR 0215)")
def inline_svg_filter_ink_walks() -> Page:
    css = "section{filter:url(#f)}"
    words = "<b>word</b> " * 20_000
    filters = "<filter id=f><feOffset dx='1'/></filter>"
    return Page(doc(_drawing(filters, "", 1) + "<section>" * 300 + words, css))


@case("inline SVG: a convolution with 4,096 weights and a dilation by 1,000 px (ADR 0215)")
def inline_svg_filter_kernels() -> Page:
    kernel = " ".join(["1"] * 4096)
    filters = f"<filter id=f><feConvolveMatrix order=64 kernelMatrix='{kernel}'/></filter>"
    filters += "<filter id=g><feMorphology operator=dilate radius=1000 /></filter>"
    rects = "<rect width=500 height=500 filter='url(#f)'/>" * 5
    rects += "<rect width=500 height=500 filter='url(#g)'/>" * 20
    return Page(doc(_drawing(filters, rects)))


@case("inline SVG: a filter with 50,000 merge nodes and a style for each (ADR 0215)")
def inline_svg_filter_merge_nodes() -> Page:
    nodes = "<feMergeNode in=SourceGraphic style='color:red'/>" * 50_000
    filters = f"<filter id=f><feMerge>{nodes}</feMerge></filter>"
    return Page(doc(_drawing(filters, "<rect width=99 height=99 filter='url(#f)'/>")))
