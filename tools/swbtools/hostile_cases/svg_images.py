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


# --- Images with text, which swb lays out itself (ADR 0217) --------------------


@case(
    "SVG images: a text of 1,000,000 characters, past what a drawing may take: it is not drawn "
    "(ADR 0217)",
    expect_log="too much text",
)
def svg_image_very_long_text() -> Page:
    text = f"<text y='15'>{'lorem ipsum ' * 84_000}</text>"
    return Page(doc(f'<img src="{_picture(text)}">'))


@case("SVG images: one image with 20,000 characters of text at 200 sizes (ADR 0217)")
def svg_image_text_many_sizes() -> Page:
    text = f"<text y='15' font-size='9'>{'lorem ipsum ' * 1_700}</text>"
    url = _picture(text)
    return Page(doc("".join(f'<img width={50 + i} src="{url}">' for i in range(200))))


@case("SVG images: 1,000 badges with text, all different (ADR 0217)")
def svg_image_many_badges() -> Page:
    badge = "<rect width='40' height='20' rx='3' fill='#555'/><text x='5' y='14'>n{}</text>"
    images = (f'<img src="{_picture(badge.format(i))}">' for i in range(1_000))
    return Page(doc("".join(images)))


@case("SVG images: 300 @font-face rules with installed fonts, each used by a text (ADR 0217)")
def svg_image_many_faces() -> Page:
    rules = "".join(
        f"@font-face{{font-family:f{i};src:local('Liberation Sans'),local('Helvetica')}}"
        for i in range(300)
    )
    texts = "".join(f"<text y='{i}' font-family='f{i}'>abc</text>" for i in range(300))
    content = f"<style>{rules}</style>{texts}"
    return Page(doc(f'<img src="{_picture(content)}">'))


@case("SVG images: 4 levels of images with text, each with 6 of the next (ADR 0217)")
def svg_image_text_in_images() -> Page:
    text = "<text y='15'>n</text>"
    url = _picture(text)
    for _ in range(4):
        images = "".join(f"<image x='{i}' width='40' height='20' href='{url}'/>" for i in range(6))
        url = _picture(text + images)
    return Page(doc(f'<img src="{url}">'))


def _sizes(source: str, count: int = 40) -> Page:
    """One image at `count` sizes: each is a drawing of its own."""
    return Page(doc("".join(f'<img width={40 + i} src="{source}">' for i in range(count))))


@case("SVG images: 200 rules that look at 2,000 elements before each of them (ADR 0217)")
def svg_image_slow_selectors() -> Page:
    rules = "q ~ rect{stroke:none}" * 200
    rects = "<rect width='1' height='1'/>" * 2_000
    return _sizes(_picture(f"<style>{rules}</style><text y='15'>n</text>{rects}"))


@case("SVG images: a sheet that usvg does not read, with 2,000 slow rules (ADR 0217)")
def svg_image_slow_selectors_in_media() -> Page:
    rules = "q ~ rect{stroke:none}" * 2_000
    rects = "<rect width='1' height='1'/>" * 2_000
    style = f"<style type='text/CSS'>@media all{{{rules}}}</style>"
    return _sizes(_picture(f"{style}<text y='15'>n</text>{rects}"))


@case("SVG images: variables that double 14 times, for 500 elements (ADR 0217)")
def svg_image_doubling_variables() -> Page:
    values = "".join(f"--v{i}:var(--v{i - 1}) var(--v{i - 1});" for i in range(1, 15))
    style = f"<style>rect{{--v0:a;{values}fill:var(--v14)}}</style>"
    rects = "".join(f"<rect width='1' height='{i}'/>" for i in range(500))
    return _sizes(_picture(f"{style}<text y='15'>n</text>{rects}"))


@case("SVG images: 3,000 backgrounds and shadows on the root element (ADR 0217)")
def svg_image_root_layers() -> Page:
    layers = ",".join(f"linear-gradient({i}deg,red,blue)" for i in range(3_000))
    shadows = ",".join(f"0 0 {i % 90}px red" for i in range(3_000))
    images = []
    for style in (f"background:{layers}", f"box-shadow:{shadows}"):
        url = _picture("", f"width='400' height='400' style='{style}'")
        images += [f'<img width={400 + i} src="{url}">' for i in range(10)]
    return Page(doc("".join(images)))


@case("SVG images: paint that only swb knows of: blurs, blends and gradients in a sheet (ADR 0217)")
def svg_image_painting_sheets() -> Page:
    rects = "<rect width='900' height='900' fill='#00f'/>" * 300
    layers = ",".join(f"linear-gradient({i}deg,red,#0000)" for i in range(60))
    images = []
    for css in (
        "rect{filter:blur(50px)}",
        "rect{mix-blend-mode:multiply;opacity:.5}",
        "text{text-shadow:" + ",".join(f"{i}px 0 50px red" for i in range(60)) + "}",
        f"svg{{background:{layers}}}",
        "rect{width:100%;height:100%;fill:#0001}",
    ):
        style = f"<style>@media all{{{css}}}</style>"
        url = _picture(f"{style}{rects}<text y='90'>n</text>", "width='900' height='900'")
        images += [f'<img width={700 + i} src="{url}">' for i in range(4)]
    return Page(doc("".join(images)))


@case("SVG images: long text in variables, in selectors, in attributes and in values (ADR 0217)")
def svg_image_long_values() -> Page:
    doubled = "".join(f"--v{i}:var(--v{i - 1}) var(--v{i - 1});" for i in range(1, 14))
    sheets = (
        f'rect{{--v0:"{"x" * 200_000}";{doubled}}}',
        "rect" + "".join(f":not(.a{i})" for i in range(20_000)) + "{fill:red}",
        "rect[style*=zz]{fill:red}" * 2_000,
        f"rect{{stroke-dasharray:{'1,' * 50_000}1}}",
    )
    images = []
    for i, css in enumerate(sheets):
        style = "stroke:none;" * (2_000 if i == 2 else 1)
        rects = f"<rect width='1' height='1' style='{style}'/>" * (20 if i == 2 else 2_000)
        sheet = f"<style>@media all{{{css}}}</style>"
        url = _picture(f"{sheet}<text y='15'>n</text>{rects}")
        images += [f'<img width={40 + j} src="{url}">' for j in range(10)]
    return Page(doc("".join(images)))


@case("SVG images: slow sheets in `style` elements of HTML, and many font faces (ADR 0217)")
def svg_image_hidden_sheets() -> Page:
    html = "<style xmlns='http://www.w3.org/1999/xhtml' type='text/CSS'>"
    rects = "<rect width='1' height='1'/>" * 2_000
    slow = f"{html}{'q ~ rect{stroke:none}' * 2_000}</style>{rects}"
    faces = "".join(
        f"@Font-Face{{font-family:f{i};src:local(Helvetica)}}.f{i}{{font-family:f{i}}}"
        for i in range(300)
    )
    texts = "".join(f"<text class='f{i % 300}' y='15'>n{i}</text>" for i in range(1_000))
    images = []
    for content in (slow + "<text y='15'>n</text>", f"<style>{faces}</style>{texts}"):
        url = _picture(content)
        images += [f'<img width={40 + j} src="{url}">' for j in range(20)]
    return Page(doc("".join(images)))


@case("SVG images: thousands of glyphs that cover each other, with strokes and shadows (ADR 0217)")
def svg_image_overlapping_glyphs() -> Page:
    places = " ".join(f"{i / 1000}" for i in range(8_000))
    shadows = ",".join(f"{i}px 1px red" for i in range(64))
    images = []
    for size, style in (
        (250, ""),
        (200, "stroke:red;stroke-width:60"),
        (200, f"text-shadow:{shadows}"),
        (12, f"text-shadow:{shadows}"),
        (160, "stroke:red;stroke-width:40;paint-order:stroke;opacity:.5"),
    ):
        text = f"<text y='240' x='{places}' font-size='{size}' style='{style}'>{'@' * 8_000}</text>"
        url = _picture(text, "width='300' height='300'")
        images += [f'<img width={300 + i} src="{url}">' for i in range(4)]
    return Page(doc("".join(images)))


@case("SVG images: a long function name that doubles, and attribute selectors of 1 MB (ADR 0217)")
def svg_image_long_names() -> Page:
    doubled = "".join(f"--v{i}:var(--v{i - 1}) var(--v{i - 1});" for i in range(1, 14))
    rects = "<rect width='1' height='1'/>" * 2_000
    names = f"rect{{--v0:{'x' * 200_000}(1);{doubled}}}"
    long = "a" * 1_000_000
    part = f"rect[class*='{'a' * 500_000}b' i]{{fill:red}}"
    images = []
    for css, more in ((names, ""), (part, f"<rect class='{long}'/>")):
        sheet = f"<style>@media all{{{css}}}</style>"
        url = _picture(f"{sheet}<text y='15'>n</text>{rects}{more}")
        images += [f'<img width={40 + j} src="{url}">' for j in range(10)]
    return Page(doc("".join(images)))
