"""`border-image`, M28 step 6 (ADR 0077 section 10). A border image has nine parts with copies
that the rasterizer counts in integers, only those in the visible part. The cases give the
numbers that break a count: slices of 0 and of 1e9, widths of 1e9 and 0.0001 px, a 1 px image
that `repeat` and `round` copy 30,000 times along a side, 10,000 elements with gradients as
the source and an outset of 1e6 px. Each page ends with a console message that shows that
the page was laid out and painted (`--js` runs the script after the layout)."""

import base64
import struct
import zlib

from swbtools.hostile_cases.core import JS, Page, case, doc


def _png(width: int, height: int) -> str:
    """A data URL of a PNG of `width` x `height` px with a pattern."""

    def chunk(kind: bytes, data: bytes) -> bytes:
        body = kind + data
        return struct.pack(">I", len(data)) + body + struct.pack(">I", zlib.crc32(body))

    rows = b"".join(
        b"\x00" + bytes(c for x in range(width) for c in (x * 40 % 256, y * 60 % 256, 90, 255))
        for y in range(height)
    )
    png = (
        b"\x89PNG\r\n\x1a\n"
        + chunk(b"IHDR", struct.pack(">IIBBBBB", width, height, 8, 6, 0, 0, 0))
        + chunk(b"IDAT", zlib.compress(rows))
        + chunk(b"IEND", b"")
    )
    return "data:image/png;base64," + base64.b64encode(png).decode()


DONE = "<script>console.warn('border image page done')</script>"
"""The log line of a page that came to its end: `expect_log`."""


@case(
    "Border images with slices of 0, 1e9, 1e-30 and 100000%, with each repeat mode, on boxes of "
    "a 3x3 picture and of gradients (M28 step 6, ADR 0077 section 10): the parts of no size draw "
    "nothing, a slice beyond the picture is the picture, and nothing panics",
    time_limit_s=20,
    rss_limit_mib=1024,
    swb_args=JS,
    expect_log="border image page done",
)
def border_image_slices_of_zero_and_one_billion() -> Page:
    picture = f"url({_png(3, 3)})"
    boxes = []
    for slice_ in ("0", "1e9", "1e-30", "100000%", "0 fill", "1e9 fill", "0 1e9", "0% 1e9%"):
        for repeat in ("stretch", "repeat", "round", "space"):
            for source in (picture, "linear-gradient(red, blue)", "radial-gradient(red, blue)"):
                boxes.append(f"<p style='border-image:{source} {slice_} / 9px {repeat}'>x</p>")
    css = "p{border:9px solid;height:40px;margin:4px}"
    return Page(doc("".join(boxes) + DONE, css))


@case(
    "Border images with a width of 1e9 px, 0.0001 px, 1e9 (times the border) and 'auto' on a "
    "slice of 0, in the page and at the edge of the float range (M28 step 6, ADR 0077 "
    "section 10): the widths of opposite parts shrink together until they fit",
    time_limit_s=20,
    rss_limit_mib=1024,
    swb_args=JS,
    expect_log="border image page done",
)
def border_image_widths_of_one_billion_and_one_ten_thousandth() -> Page:
    picture = f"url({_png(5, 5)})"
    boxes = []
    for width in ("1e9px", "0.0001px", "1e9", "0.0001", "auto", "1e38px 1px", "0 1e9px", "50%"):
        for repeat in ("stretch round", "space repeat", "round"):
            boxes.append(
                f"<p style='border-image:{picture} 1 fill / {width} {repeat}'>x</p>"
                f"<p style='border-image:conic-gradient(red, blue) 0 / {width} {repeat}'>x</p>"
            )
    css = "p{border:9px solid;height:40px;margin:4px}"
    return Page(doc("".join(boxes) + DONE, css))


@case(
    "A 1 px image as a border image of a box 30,000 px tall and 30,000 px wide with `repeat`, "
    "`round` and `space`, scrolled to three places (M28 step 6, ADR 0077 section 10): only "
    "the copies in the viewport are drawn, and a part with too many copies in it is "
    "stretched",
    time_limit_s=30,
    rss_limit_mib=2048,
    swb_args=JS,
    expect_log="border image page done",
)
def border_image_one_pixel_copies_on_a_30000_px_box() -> Page:
    picture = f"url({_png(1, 1)})"
    boxes = "".join(
        f"<div style='width:30000px;height:30000px;border:4px solid;"
        f"border-image:{picture} 0 fill / 1px {repeat}'></div>"
        for repeat in ("repeat", "round", "space", "repeat round")
    )
    script = (
        "<script>for (const y of [0, 15000, 119000]) { scrollTo(0, y); "
        "document.body.getBoundingClientRect(); } console.warn('border image page done')</script>"
    )
    return Page(doc(boxes + script))


@case(
    "10,000 elements with a gradient as the border image (linear, radial and conic), each "
    "with its own box (M28 step 6, ADR 0077 section 10): the layout and the paint of the "
    "viewport stay linear in the number of boxes that show",
    time_limit_s=30,
    rss_limit_mib=2048,
    swb_args=JS,
    expect_log="border image page done",
)
def border_image_10000_elements_with_gradients() -> Page:
    kinds = (
        "linear-gradient({a}deg, #f80, #08f 60%, #0f0)",
        "radial-gradient(circle at {b}% 40%, #fff, #306)",
        "conic-gradient(from {a}deg, #d22, #2d2, #22d, #d22)",
    )
    boxes = "".join(
        "<i style='border-image:"
        + kinds[i % 3].format(a=i * 7 % 360, b=i * 13 % 100)
        + f" {1 + i % 9} fill / {2 + i % 5}px {('stretch', 'round', 'repeat', 'space')[i % 4]}'>"
        "</i>"
        for i in range(10_000)
    )
    css = "i{display:inline-block;width:23.3px;height:17.9px;border:5px solid #b60;margin:2px}"
    return Page(doc(boxes + DONE, css))


@case(
    "A border image with an outset of 1e6 px, 1e38 px and 1e6 times the border on boxes of "
    "30 px, also inside a scroll container and with `overflow: hidden` (M28 step 6, ADR 0077 "
    "section 10): the area is large, the visible part is small, and the page's scrollable "
    "overflow does not grow",
    time_limit_s=20,
    rss_limit_mib=1024,
    swb_args=JS,
    expect_log="border image page done",
)
def border_image_outset_of_one_million() -> Page:
    picture = f"url({_png(4, 4)})"
    boxes = []
    for outset in ("1e6px", "1e38px", "1e6", "1e6px 0 1e6px 0", "1px 1e6px"):
        for repeat in ("stretch", "repeat", "round", "space"):
            boxes.append(
                f"<div class=c><p style='border-image:{picture} 1 fill / 5px / {outset} {repeat}'>"
                "x</p></div>"
                f"<div class='c h'><p style='border-image:linear-gradient(red, blue) 1 / 5px / "
                f"{outset} {repeat}'>x</p></div>"
            )
    css = (
        "p{border:5px solid;width:30px;height:30px;margin:60px;overflow:visible}"
        ".c{overflow:auto;height:150px;width:150px;display:inline-block}.h{overflow:hidden}"
    )
    return Page(doc("".join(boxes) + DONE, css))
