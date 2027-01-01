"""Markers, nested viewports, `switch` and geometry from CSS in inline SVG (ADR 0213)."""

from swbtools.hostile_cases.core import Page, case, doc, nest
from swbtools.hostile_cases.svg_paint import inline_svg

ARROW = "viewBox='0 0 10 10' refX=5 refY=5 markerWidth=6 markerHeight=6 orient=auto"
JS = ("--js", "--settle-ms", "2000")


@case(
    "inline SVG: a path of 300,000 vertices with a marker of 50 shapes, and 2,000 polylines of 100 "
    "vertices with one (ADR 0213)"
)
def inline_svg_marker_vertices() -> Page:
    defs = f"<marker id=a {ARROW}>{'<path d=M0,0L9,5L0,9z />' * 50}</marker>"
    defs += f"<marker id=b {ARROW}><circle cx=5 cy=5 r=4 /></marker>"
    long = "M0 0" + "".join(f"L{i % 800} {i * 7 % 500}" for i in range(300_000))
    points = " ".join(f"{i * 8},{i * 31 % 500}" for i in range(100))
    shapes = f"<path d='{long}' fill=none marker-mid=url(#a) />"
    shapes += f"<polyline points='{points}' fill=none marker=url(#b) />" * 2000
    return inline_svg(defs, shapes, "polyline{marker:url(#b)}")


@case("inline SVG: markers in markers, 40 deep, three vertices each, and two cycles (ADR 0213)")
def inline_svg_marker_chains() -> Page:
    line = "<path d='M1 1L5 5L9 1' stroke=red fill=none style='marker:url(#{0})' />"
    defs = f"<marker id=m0 {ARROW} overflow=visible><rect width=9 height=9 /></marker>"
    for i in range(1, 41):
        uses = line.format(f"m{i - 1}") * 2
        defs += f"<marker id=m{i} {ARROW} overflow=visible>{uses}</marker>"
    defs += f"<marker id=x {ARROW}>{line.format('y')}</marker>"
    defs += f"<marker id=y {ARROW}>{line.format('x')}{line.format('y')}</marker>"
    ids = [*(f"m{i}" for i in range(41)), "x", "y"]
    return inline_svg(defs, "".join(line.format(i) for i in ids) * 10)


@case(
    "inline SVG: `context-fill` with a gradient, a pattern and an opacity in 3,000 markers and in "
    "nested `use` elements, and clipped markers in a turned group (ADR 0213)"
)
def inline_svg_context_paints() -> Page:
    paints = "fill=context-fill stroke=context-stroke"
    defs = f"<marker id=a {ARROW}><path d='M0 0L10 5L0 10z' {paints} opacity=.5 /></marker>"
    defs += "<linearGradient id=g><stop stop-color=red /><stop offset=1 /></linearGradient>"
    defs += "<pattern id=p width=.1 height=.1><rect width=9 height=9 fill=blue /></pattern>"
    defs += f"<g id=u0><rect width=9 height=9 {paints} /></g>"
    for i in range(1, 30):
        defs += f"<g id=u{i}><use href=#u{i - 1} fill=url(#g) stroke=context-fill /></g>"
    path = "<path d='M9 9L700 40L90 400L600 9' style='marker:url(#a)' "
    line = path + "fill=url(#{0}) stroke=url(#{1}) />"
    shapes = (line.format("g", "p") + line.format("p", "g")) * 400
    uses = "<use href=#u29 fill=url(#p) stroke=url(#g) />" * 300
    return inline_svg(defs, f"<g transform=rotate(3)>{shapes}</g>{uses}")


@case(
    "inline SVG: 300 `<svg>` elements in each other with percentages and turned views, `switch` "
    "300 deep and with 50,000 children, 20,000 flat viewports (ADR 0213)",
)
def inline_svg_viewports() -> Page:
    rect = "<rect width=50% height=50% />"
    open_svg = f"<svg x=1% y=1% width=99% height=99% transform=rotate(.1)>{rect}"
    deep = nest(open_svg, "</svg>", 300, rect)
    switches = nest("<switch><g systemLanguage=xx />", "</switch>", 300, rect)
    wide = "<switch>" + "<g systemLanguage='xx,yy' />" * 50_000 + rect + "</switch>"
    flat = f"<svg width=9 height=9 viewBox='0 0 1 1'>{rect}</svg>" * 20_000
    return inline_svg("", deep + switches + wide + flat)


@case(
    "inline SVG: 10,000 circles whose `cx` a script sets in each of 20 frames, `r` in a "
    "transition, and lengths of 1e9 and NaN in every geometry property (ADR 0213)",
    expect_log="svg geometry ok",
    swb_args=JS,
)
def inline_svg_geometry_changes() -> Page:
    circles = "".join(
        f"<circle cx={i % 100 * 8} cy={i // 100 * 5} r=2 />" for i in range(10_000)
    )
    far = "x:1e9px;y:-1e9px;width:calc(1px/0);height:calc(0/0*1px);rx:1e38px;transform-box:fill-box"
    path = "d:path(\"M0 0L1e38 1e38 1e-38 0 A1e30 1 0 1 1 9 9z\");transform:rotate(9deg) scale(1e9)"
    shapes = f"{circles}<rect style='{far}' /><path style='{path}' stroke=red />"
    script = (
        "<script>const c=[...document.querySelectorAll('circle')];let n=0;"
        "const f=()=>{c.forEach((e,i)=>e.setAttribute('cx',i%100*8+n));"
        "if(n==2)c.forEach(e=>e.style.r='4px');"
        "if(++n<20)requestAnimationFrame(f);else console.warn('svg geometry ok')};f()</script>"
    )
    page = f"<svg width=800 height=500>{shapes}</svg>{script}"
    return Page(doc(page, "circle{transition:r .2s}"))
