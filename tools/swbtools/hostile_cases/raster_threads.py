"""The raster on threads, an image drawn pixel for pixel, and a paused video that becomes
visible (M25 step 5; ADR 0044 sections on the raster, ADR 0047 section 6). The cases keep the
prefix `m25-`; they are in a file of their own because the exit tests pin the cases of the older
files."""

from swbtools.hostile_cases.core import (
    Page,
    case,
    doc,
    fixture,
    real_run,
    stripes_png,
)

BENCH = ("--bench", "1")
"""One run of each stage of `--bench`, with the raster of the first viewport."""

RASTER = '"raster"'
"""The bench output has the stage `raster`."""


@case(
    "60 boxes of 1,280 x 700 px with `opacity: .5`, a rounded clip and a gradient, over each "
    "other (M25 step 5): each is a layer of about 900,000 pixels that composites on up to 6 "
    "threads, one after the other; the raster ends within the limits of the layer cache",
    swb_args=(*BENCH, "--scale", "2"),
    time_limit_s=40,
    rss_limit_mib=2048,
    expect_log=RASTER,
)
def m25_many_large_layers_on_threads() -> Page:
    css = (
        "b{display:block;width:1280px;height:700px;opacity:.5;border-radius:40px;"
        "overflow:hidden;position:absolute;left:0;top:0;"
        "background:linear-gradient(45deg,#c33,#36c)}"
        "i{display:block;width:900px;height:300px;margin:100px;background:#fc3;opacity:.7}"
    )
    return Page(doc("<b><i></i></b>" * 60, css))


@case(
    "An image of 8,000 x 6,000 px drawn pixel for pixel, one scaled to the window, and one "
    "tiled (M25 step 5): the copy of the first goes by rows on threads, the bytes of the "
    "general path; the decoded image and the layers stay within the memory limits",
    swb_args=BENCH,
    time_limit_s=40,
    rss_limit_mib=2048,
    expect_log=RASTER,
)
def m25_huge_image_pixel_for_pixel() -> Page:
    body = (
        "<img src=a.png style='display:block'>"
        "<img src=a.png style='display:block;width:1280px;height:800px'>"
        "<div style='height:800px;background:url(a.png) 0 0 / 3000px 2000px'></div>"
    )
    return Page(doc(body), {"a.png": stripes_png(8000, 6000)})


@case(
    "A paused video that is shown and hidden 500 times in a loop (M25 step 5, ADR 0047 "
    "section 6): `set_painted` keeps the wish for a frame that is not there yet; no seek or "
    "frame piles up, and the video shows its first frame at the end (a media build plays it; "
    "the default build fails each load)",
    swb_args=real_run(4000),
    time_limit_s=30,
    rss_limit_mib=1536,
    expect_log="m25 painted loop",
    media=True,
)
def m25_paused_video_shown_and_hidden_in_a_loop() -> Page:
    body = (
        "<video id=v src=a.mp4 muted preload=auto width=320 height=240></video>"
        "<script>let n=0;const v=document.getElementById('v');"
        "function flip(){v.style.display=n%2?'':'none';"
        "if(++n<500)setTimeout(flip,0);else{v.style.display='';"
        "setTimeout(()=>console.warn('m25 painted loop '+n),300);}}"
        "setTimeout(flip,100);</script>"
    )
    return Page(doc(body), {"a.mp4": fixture("mp4-h264-high-aac.mp4")})
