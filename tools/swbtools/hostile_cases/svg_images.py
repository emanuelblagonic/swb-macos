"""Hostile pages for the `image` elements of SVG (ADR 0216)."""

from urllib.parse import quote

from swbtools.hostile_cases.core import Page, case, doc

SVG = "xmlns='http://www.w3.org/2000/svg'"


def _picture(content: str, size: str = "width='40' height='20'") -> str:
    """The URL of an SVG image."""
    return "data:image/svg+xml," + quote(f"<svg {SVG} {size}>{content}</svg>")


RED = _picture("<rect width='40' height='20' fill='red'/>")


def _drawing(content: str, size: int = 2000) -> str:
    return f"<svg width={size} height={size}>{content}</svg>"


@case("inline SVG: 20,000 image elements with one picture (ADR 0216)")
def inline_svg_image_many() -> Page:
    images = "".join(
        f"<image href='{RED}' x={i % 100 * 20} y={i // 100 * 10} width=19 />" for i in range(20_000)
    )
    return Page(doc(_drawing(images)))


@case("inline SVG: 2,000 image elements of 300 shapes, each in a size of its own (ADR 0216)")
def inline_svg_image_many_sizes() -> Page:
    url = _picture("<circle cx='9' cy='9' r='8' fill='red'/>" * 300)
    images = "".join(
        f"<use href='#i' x={i % 50 * 20} y={i // 50 * 10} transform='scale({1 + i / 9999})'/>"
        for i in range(2_000)
    )
    return Page(doc(_drawing(f"<image id=i href='{url}' width=19 height=10 />{images}")))


@case("inline SVG: an image in 1,000,000 copies of a use (ADR 0216)")
def inline_svg_image_copies() -> Page:
    groups = f"<g id=g0><image href='{RED}' width=20 height=10 /></g>"
    for i in range(1, 7):
        uses = "".join(f"<use href='#g{i - 1}' x={j * 3} y={i * 2} />" for j in range(10))
        groups += f"<g id=g{i}>{uses}</g>"
    return Page(doc(_drawing(f"<defs>{groups}</defs><use href='#g6'/>", 800)))


@case("inline SVG: 12 patterns in patterns with an image in the first (ADR 0216)")
def inline_svg_image_patterns() -> Page:
    unit = "patternUnits=userSpaceOnUse"
    patterns = f"<pattern id=p0 width=5 height=5 {unit}><image href='{RED}'/></pattern>"
    for i in range(1, 12):
        rects = f"<rect width=9 height=9 fill='url(#p{i - 1})'/>" * 8
        patterns += f"<pattern id=p{i} width={5 + i} height={5 + i} {unit}>{rects}</pattern>"
    rects = "".join(
        f"<rect x={i % 40 * 20} y={i // 40 * 20} width=20 height=20 fill='url(#p{i % 12})'/>"
        for i in range(1_000)
    )
    return Page(doc(_drawing(f"<defs>{patterns}</defs>{rects}", 800)))


@case("inline SVG: a pattern of 10,000 images that 10,000 shapes of a pattern have (ADR 0216)")
def inline_svg_image_lists() -> Page:
    unit = "patternUnits=userSpaceOnUse"
    images = "".join(
        f"<image href='{RED}' x={i % 100} y={i // 100} width=1 />" for i in range(10_000)
    )
    rects = "".join(
        f"<rect x={i % 100 * 2} y={i // 100 * 2} width=2 height=2 fill='url(#a)'/>"
        for i in range(10_000)
    )
    defs = f"<pattern id=a width=100 height=100 {unit}>{images}</pattern>"
    defs += f"<pattern id=b width=200 height=200 {unit}>{rects}</pattern>"
    shape = "<rect width=800 height=800 fill='url(#b)'/>"
    return Page(doc(_drawing(f"<defs>{defs}</defs>{shape}", 800)))


@case("inline SVG: images with huge, tiny and infinite numbers (ADR 0216)")
def inline_svg_image_numbers() -> Page:
    values = ["1e38", "-1e38", "1e-40", "0", "1e999", "NaN", "2147483648", "-0.0001"]
    huge = _picture("<rect width='9' height='9'/>", "width='1e30' height='1e-30'")
    images = []
    for i, a in enumerate(values):
        for j, b in enumerate(values):
            fit = ["none", "xMinYMax slice", "xMidYMid meet"][(i + j) % 3]
            images.append(
                f"<image href='{[RED, huge][j % 2]}' x='{a}' y='{b}' width='{b}' height='{a}'"
                f" preserveAspectRatio='{fit}' transform='rotate({i}) scale({j + 1})'/>"
            )
            images.append(f"<image href='{RED}' width='{a}' transform='scale({b} 1)'/>")
    return Page(doc(_drawing("".join(images), 800)))


@case("inline SVG: 3,000 images whose load handler sets another source (ADR 0216)")
def inline_svg_image_changes() -> Page:
    script = """
const s = document.querySelector('svg');
const url = (w, c) => 'data:image/svg+xml,' + encodeURIComponent(
  `<svg xmlns="http://www.w3.org/2000/svg" width="${w}" height="9">` +
  `<rect width="99" height="9" fill="${c}"/></svg>`);
let n = 0;
for (let i = 0; i < 3000; i++) {
  const e = document.createElementNS('http://www.w3.org/2000/svg', 'image');
  e.setAttribute('href', url(i % 50 + 1, 'red'));
  e.onload = () => { if (++n < 9000) e.setAttribute('href', url(n % 70 + 1, 'blue')); };
  s.append(e);
}"""
    return Page(doc(f"{_drawing('', 800)}<script>{script}</script>"))
