"""HTML in the `foreignObject` elements of inline SVG and of SVG images (ADR 0225)."""

from urllib.parse import quote

from swbtools.hostile_cases.core import Page, case, doc

_XHTML = 'xmlns="http://www.w3.org/1999/xhtml"'


def _svg(content: str, attributes: str = "") -> str:
    return f"<svg width=800 height=600 {attributes}>{content}</svg>"


def _image(content: str) -> str:
    svg = (
        '<svg xmlns="http://www.w3.org/2000/svg" width="300" height="200">'
        f'<foreignObject width="300" height="200">{content}</foreignObject></svg>'
    )
    return f'<img src="data:image/svg+xml,{quote(svg)}">'


def _tiles(count: int) -> str:
    return "".join(
        f"<foreignObject x={i % 13 * 60} y={i // 13 * 3} width=60 height=20><div>text {i}</div>"
        "</foreignObject>"
        for i in range(count)
    )


@case("HTML in SVG: 5,000 pieces in one drawing, and 3,000 drawings with one each (ADR 0225)")
def html_in_svg_many() -> Page:
    small = "<svg width=60 height=20><foreignObject width=60 height=20><p>t</foreignObject></svg>"
    return Page(doc(_svg(_tiles(5000)) + small * 3000))


@case(
    "HTML in SVG: 20,000 elements of SVG and HTML in each other, made by a script, 400 levels in "
    "the markup, and 60 of flex items with percentages (ADR 0225)"
)
def html_in_svg_deep() -> Page:
    script = (
        "const S='http://www.w3.org/2000/svg';let p=document.body;"
        "for(let i=0;i<20000;i++){const e=document.createElementNS(S,i%2?'foreignObject':'svg');"
        "p.append(e);p=e}document.title='made '+document.body.scrollHeight"
    )
    opening = "<div><svg width=800 height=600><g><foreignObject width=800 height=600><section>"
    closing = "</section></foreignObject></g></svg></div>"
    flex = (
        "<div style='display:flex'><svg style='flex:1' viewBox='0 0 100 100'>"
        "<foreignObject width=100% height=100%>"
    )
    levels = flex * 60 + "text" + "</foreignObject></svg></div>" * 60
    nested = f"<foreignObject width=800 height=600>{levels}</foreignObject>"
    return Page(
        doc(f"{opening * 400}text{closing * 400}{_svg(nested)}<script>{script}</script>")
    )


@case("HTML in SVG: extreme places, sizes, borders, viewBoxes and scales (ADR 0225)")
def html_in_svg_extreme_sizes() -> Page:
    style = "overflow:visible;border:1e9px solid red;padding:1e30px"
    inner = "<div style='width:100%;height:100%;background:red'>text</div>"
    pieces = "".join(
        f"<foreignObject x={x} y={y} width={w} height={h} style='{style}'>{inner}</foreignObject>"
        for x in ("1e38", "-1e38", "nan", "0")
        for y in ("1e38", "0")
        for w in ("1e38", "1e-38", "5")
        for h in ("1e38", "0")
    )
    tall = "<div style='height:1e6px;background:red;border-radius:50%'>text text text</div>"
    scaled = "".join(
        f"<svg width=100 height=100 viewBox='0 0 {v} {v}'><g transform='scale({s})'>"
        f"<foreignObject width=100% height=100%>{tall}</foreignObject></g></svg>"
        for v in ("1e-30", "1e30", "1", "0")
        for s in ("1e-20", "1e20", "0", "1e38", "-1")
    )
    return Page(doc(_svg(pieces) + scaled))


@case(
    "HTML in SVG: a script changes sizes and styles among 1,500 pieces, and moves one with 3,000 "
    "paragraphs, and asks for a size each time (ADR 0225)"
)
def html_in_svg_changes() -> Page:
    script = (
        "const s=document.getElementById('s'),f=document.getElementById('f'),c=[...s.children];"
        "let n=0;for(let i=0;i<400;i++){const e=c[i%c.length];e.setAttribute('width',30+i%50);"
        "e.style.color=i%2?'red':'';e.firstChild.style.width=i%40+'px';"
        "n+=e.firstChild.offsetWidth}"
        "for(let i=0;i<300;i++){f.setAttribute('transform','translate('+i+')');"
        "n+=f.getBoundingClientRect().x}document.title='done '+Math.round(n)"
    )
    text = "<p>some text in it</p>" * 3000
    moved = f"<foreignObject id=f width=600 height=500>{text}</foreignObject>"
    return Page(doc(f"{_svg(_tiles(1500), 'id=s')}{_svg(moved)}<script>{script}</script>"))


@case(
    "HTML in SVG images: 2,000 flex containers in each other, 400,000 characters, 300 wrapping "
    "flex containers, 4,000 large shadows, and 600 images (ADR 0225)"
)
def html_in_svg_images() -> Page:
    flex = f'<div {_XHTML} style="display:flex">' * 2000 + "t" + "</div>" * 2000
    text = f"<p {_XHTML}>{'some words ' * 40_000}</p>"
    wrap = f'<div {_XHTML} style="display:flex;flex-wrap:wrap"><i>a</i>' * 300 + "</div>" * 300
    shadow = "height:200px;margin-top:-200px;box-shadow:0 0 90px red"
    shadows = f'<div {_XHTML} style="{shadow}"></div>' * 4000
    small = "".join(_image(f"<p {_XHTML}>word {i}</p>") for i in range(600))
    return Page(doc("".join(_image(s) for s in (flex, text, wrap, shadows)) + small))
