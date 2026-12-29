"""The scroll shift, M28 step 2 (ADR 0075): after a scroll of the viewport by whole device
px, a frame moves the pixels of the last one and rasterizes only what differs from a full
raster: the exposed strip, what does not move with the page, the corners and curves whose
`f32` coordinates cross a power of two, and the band of linear gradients that the top of
the viewport cuts. The cases run `--bench 1`, whose scroll stage turns the wheel with a
render into the kept pixmap after each step: 20,000 rounded boxes with borders (thousands
of corner rectangles, merged into at most 48 disjoint parts), and linear gradients and
inline SVG paths that cross the bands of 256 device rows in which gradients start their
coordinates."""

from swbtools.hostile_cases.core import Page, case, doc

BENCH = ("--bench", "1", "--scale", "2")
"""One run of each stage of `--bench` at scale 2: the scroll stage renders up to 40 wheel
steps with the shift, `scroll_full` the same steps in full."""

SCROLLED = '"scroll_full"'
"""The bench output has the stage of full rasters after the scroll stage."""


@case(
    "20,000 rounded boxes with borders on a tall page, scrolled by the wheel at scale 2 "
    "(M28 step 2, ADR 0075): the corners whose curves cross a power of two are damage, "
    "thousands of rectangles merged into at most 48 parts or a full raster",
    time_limit_s=30,
    rss_limit_mib=2048,
    swb_args=BENCH,
    expect_log=SCROLLED,
)
def scroll_shift_20000_rounded_boxes() -> Page:
    css = (
        "b{display:inline-block;width:11.3px;height:9.7px;margin:1.1px;border:1.3px solid #36c;"
        "border-radius:4.2px;background:#eef}"
    )
    return Page(doc("<b></b>" * 20_000, css))


@case(
    "3,000 linear gradients and 3,000 inline SVG paths on a tall page, scrolled by the "
    "wheel at scale 2 (M28 step 2, ADR 0075): each gradient is drawn in the bands of 256 "
    "device rows that it crosses, and the band at the top of the viewport is damage",
    time_limit_s=30,
    rss_limit_mib=2048,
    swb_args=BENCH,
    expect_log=SCROLLED,
)
def scroll_shift_gradients_and_paths_across_bands() -> Page:
    css = (
        "i{display:block;height:23.3px;margin:0.7px 0}svg{display:block;width:300px;height:31.7px}"
    )
    parts = []
    for i in range(3_000):
        angle = (i * 37) % 360
        parts.append(f"<i style='background:linear-gradient({angle}deg,#f80,#08f 40%,#0f0)'></i>")
        parts.append(
            "<svg viewBox='0 0 30 3'><path d='M1 2.9C9 -1 21 4 29 0.3' stroke=teal "
            "stroke-width=0.7 fill=orange /></svg>"
        )
    return Page(doc("".join(parts), css))
