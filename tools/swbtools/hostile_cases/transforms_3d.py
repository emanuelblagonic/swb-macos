"""3D transforms, M28 step 7 (ADR 0077 section 10). The planes of a 3D rendering context are
sorted by depth and painted as layers; a plane with a perspective is drawn with an inverse
mapping. The cases give the numbers that break that: `preserve-3d` nested 1,000 deep, 10,000
planes in one context, matrices that are almost singular or that give NaN (`matrix3d()` with
huge and tiny numbers), `perspective: 1px` and `0.0001px` with planes that cross the eye, and a
3D animation on 1,000 elements. Each page ends with a console message that shows that the page
was laid out and painted (`--js` runs the script after the layout)."""

from swbtools.hostile_cases.core import JS, RUNNING, Page, case, doc

DONE = "<script>console.warn('3d page done')</script>"
"""The log line of a page that came to its end: `expect_log`."""


@case(
    "`transform-style: preserve-3d` nested 1,000 deep, each level turned and moved in z, under a "
    "perspective (M28 step 7, ADR 0077 section 10): the space of each level is the product of "
    "those above it, the planes of the one context paint in depth order, and nothing panics",
    time_limit_s=30,
    rss_limit_mib=2048,
    swb_args=JS,
    expect_log="3d page done",
)
def preserve_3d_nested_1000_deep() -> Page:
    opening = "<div class=d>" * 1000
    closing = "</div>" * 1000
    css = (
        "body{perspective:400px}.d{transform-style:preserve-3d;"
        "transform:rotateY(1deg) rotateX(0.5deg) translateZ(1px);padding:1px;"
        "background:rgba(0,0,255,.01)}"
    )
    return Page(doc(opening + "x" + closing + DONE, css))


@case(
    "10,000 planes in one 3D rendering context, each turned and moved in z, half of them with "
    "`backface-visibility: hidden` (M28 step 7, ADR 0077 section 10): one sort by depth, the "
    "turned-away planes are dropped, and the page paints in time",
    time_limit_s=40,
    rss_limit_mib=2048,
    swb_args=JS,
    expect_log="3d page done",
)
def planes_10000_in_one_context() -> Page:
    planes = "".join(
        f"<b style='left:{i % 100 * 8}px;top:{i // 100 * 6}px;"
        f"transform:rotateY({i * 7 % 360}deg) translateZ({i % 50}px)"
        f"{';backface-visibility:hidden' if i % 2 else ''}'></b>"
        for i in range(10_000)
    )
    css = (
        "#s{position:relative;width:800px;height:600px;transform-style:preserve-3d;"
        "transform:rotateX(20deg)}b{position:absolute;width:20px;height:20px;background:red}"
        "body{perspective:600px}"
    )
    return Page(doc(f"<div id=s>{planes}</div>" + DONE, css))


@case(
    "`matrix3d()` with entries of 1e38, 1e-38, 3e38 and their mixes, matrices that are almost "
    "singular, and `perspective()` and `rotate3d()` with extreme values, in a 3D context and "
    "alone (M28 step 7, ADR 0077 section 10): a matrix that is not finite paints nothing, a "
    "singular one takes no hits, and nothing panics",
    time_limit_s=20,
    rss_limit_mib=1024,
    swb_args=JS,
    expect_log="3d page done",
)
def matrix3d_huge_tiny_and_singular() -> Page:
    matrices = [
        ",".join(["1e38"] * 16),
        ",".join(["1e-38"] * 16),
        "1,0,0,0,0,1,0,0,0,0,1,-1e38,0,0,0,1",
        "1,0,0,0,0,1,0,0,0,0,1,1e-38,0,0,0,1e-38",
        "1e-20,0,0,0,0,1e-20,0,0,0,0,1,0,0,0,0,1",
        "3e38,3e38,0,0,-3e38,3e38,0,0,0,0,1,0,3e38,3e38,0,1",
        "1,1,0,0,1,1.0000001,0,0,0,0,1,0,0,0,0,1",
        "0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0",
        "1,0,0,0,0,1,0,0,0,0,1,-0.01,0,0,1e38,1",
    ]
    functions = [
        "perspective(1e-30px) rotateX(1e38deg)",
        "perspective(1e38px) translateZ(1e38px)",
        "rotate3d(1e38,1e-38,0,45deg)",
        "rotate3d(0,0,0,1e38deg)",
        "scale3d(1e38,1e-38,0)",
        "translate3d(1e38px,-1e38px,1e38px)",
    ]
    boxes = []
    for m in matrices:
        boxes.append(f"<p style='transform:matrix3d({m})'>x</p>")
        boxes.append(f"<div class=s><p style='transform:matrix3d({m})'>x</p></div>")
    for f in functions:
        boxes.append(f"<p style='transform:{f}'>x</p>")
        boxes.append(
            f"<div class=s><p style='transform:{f};backface-visibility:hidden'>x</p></div>"
        )
    hits = (
        "<script>for (let y = 0; y < 2000; y += 37) for (let x = 0; x < 1200; x += 41) "
        "document.elementFromPoint(x, y); for (const p of document.querySelectorAll('p')) "
        "p.getBoundingClientRect();</script>"
    )
    css = (
        "p{width:80px;height:20px;background:red;margin:2px}"
        ".s{transform-style:preserve-3d;perspective:200px}"
    )
    return Page(doc("".join(boxes) + hits + DONE, css))


@case(
    "`perspective: 1px` and `0.0001px` (used as 1 px) on parents of large planes that turn "
    "through the eye and move toward it, at the scale 2 (M28 step 7, ADR 0077 section 10): the "
    "parts behind the eye are cut, the layer scale stays bounded (16), and the page paints in "
    "time",
    time_limit_s=30,
    rss_limit_mib=2048,
    swb_args=(*JS, "--scale", "2"),
    expect_log="3d page done",
)
def perspective_1px_and_one_ten_thousandth() -> Page:
    boxes = []
    for distance in ("1px", "0.0001px", "0", "0.5px"):
        for transform in (
            "rotateY(89deg)",
            "rotateX(-89.9deg)",
            "translateZ(0.99px)",
            "translateZ(-1e6px)",
            "rotateY(60deg) translateZ(0.5px)",
            "perspective(0.0001px) rotateY(45deg)",
        ):
            boxes.append(
                f"<div class=p style='perspective:{distance}'>"
                f"<div class=c style='transform:{transform}'>3D</div></div>"
            )
    css = (
        ".p{width:1000px;height:300px;overflow:hidden;position:relative}"
        ".c{width:3000px;height:300px;background:linear-gradient(90deg,red,blue);font-size:80px}"
    )
    return Page(doc("".join(boxes) + DONE, css))


@case(
    "A 3D animation (`rotateY()`, `perspective()`, `translateZ()`) on 1,000 elements in a "
    "`preserve-3d` context, 3 s of virtual time (M28 step 7, ADR 0077 section 10): each frame "
    "decomposes and interpolates 4 x 4 matrices and sorts the planes again; the frames stay in "
    "time",
    time_limit_s=40,
    rss_limit_mib=2048,
    swb_args=RUNNING,
    expect_log="3d page done",
)
def animation_3d_on_1000_elements() -> Page:
    items = "".join(f"<i style='animation-delay:-{i % 97 * 31}ms'></i>" for i in range(1000))
    css = (
        "#s{transform-style:preserve-3d;perspective:500px;width:800px}"
        "i{display:inline-block;width:20px;height:20px;background:blue;margin:2px;"
        "animation:t 1s linear infinite alternate}"
        "@keyframes t{from{transform:perspective(300px) rotateY(0deg)}"
        "to{transform:rotateY(180deg) translateZ(40px) rotateX(30deg)}}"
    )
    return Page(doc(f"<div id=s>{items}</div>" + DONE, css))
