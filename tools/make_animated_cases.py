"""Makes the animated test images and the probe cases that measure Chromium's animation of them
(ADR 0056; docs/testing.md, "Animated images (M20 step 4b)").

    uv run --project tools python tools/make_animated_cases.py

writes the files to `crates/paint/tests/data/animated/` and the probe files
`tools/probes/animated-*.json`. For Chromium's answers, run the probe files with `swbtools
probe --json --compact` and store the results (see the notes of the script's `answers`).
"""

import json
import sys
from pathlib import Path
from typing import Any

from swbtools import animated_files as af
from swbtools.animated_files import ApngFrame, GifFrame, WebpFrame

ROOT = Path(__file__).resolve().parent.parent
DATA = ROOT / "crates/paint/tests/data/animated"
PROBES = ROOT / "tools/probes"

R, G, B, Y, W, K = (255, 0, 0), (0, 255, 0), (0, 0, 255), (255, 255, 0), (255, 255, 255), (0, 0, 0)
PALETTE = [K, R, G, B, Y, W]
"""The global color table of the GIFs: index 0 black, 1 red, 2 green, 3 blue, 4 yellow, 5
white."""
RI, GI, BI, YI, WI = 1, 2, 3, 4, 5


def rgba(color: tuple[int, int, int], alpha: int = 255) -> af.RGBA:
    return (*color, alpha)


def rect(width: int, height: int, index: int) -> bytes:
    return af.solid(width, height, index)


def frame(
    x: int, y: int, w: int, h: int, index: int, delay: int = 20, disposal: int = 0, **kw: Any
) -> GifFrame:
    """A frame of one color."""
    return GifFrame(x, y, w, h, rect(w, h, index), delay, disposal, **kw)


def full(index: int, delay: int = 20, disposal: int = 0, **kw: Any) -> GifFrame:
    """A frame of one color that covers the 4 x 2 screen."""
    return frame(0, 0, 4, 2, index, delay, disposal, **kw)


def cycle(delay: int, n: int = 3, **kw: Any) -> list[GifFrame]:
    """`n` full frames in the colors red, green, blue, yellow, ..."""
    return [full(1 + i % 4, delay, **kw) for i in range(n)]


def gif4x2(frames: list[GifFrame], loop: int | None = 0, **kw: Any) -> bytes:
    return af.gif(4, 2, frames, PALETTE, loop=loop, **kw)


# ---------------------------------------------------------------------------------------
# The files


def gif_files() -> dict[str, bytes]:
    files: dict[str, bytes] = {}
    # Timing: three frames of 300, 200 and 100 ms, for ever.
    files["gif-timing.gif"] = gif4x2([full(RI, 30), full(GI, 20), full(BI, 10)])
    # The delay field: what 0, 1, 2 ... 10 hundredths of a second become.
    for d in (0, 1, 2, 3, 5, 6, 10, 11, 20):
        files[f"gif-delay-{d}.gif"] = gif4x2(cycle(d, 4))
    # A frame without a graphic control extension.
    files["gif-no-gce.gif"] = gif4x2(
        [full(RI, graphic_control=False), full(GI, graphic_control=False)]
    )
    # Loop counts (two frames of 200 ms).
    files["gif-loop-none.gif"] = gif4x2(cycle(20, 2), loop=None)
    for n in (0, 1, 2, 3):
        files[f"gif-loop-{n}.gif"] = gif4x2(cycle(20, 2), loop=n)
    files["gif-loop-65535.gif"] = gif4x2(cycle(20, 2), loop=65535)
    # One frame: a still image, also with a loop count.
    files["gif-single.gif"] = gif4x2([full(RI, 20)])
    # Disposal: f0 red, f1 green on the left half (disposal D), f2 blue on the right half.
    for d in range(8):
        files[f"gif-disposal-{d}.gif"] = gif4x2(
            [full(RI, 20, 1), frame(0, 0, 2, 2, GI, 20, d), frame(2, 0, 2, 2, BI, 20, 1)]
        )
    # Disposal of the first frame: background (2) and previous (3) with a frame that covers
    # only a part of the screen.
    for d in (0, 1, 2, 3):
        files[f"gif-first-disposal-{d}.gif"] = gif4x2(
            [frame(0, 0, 2, 2, RI, 20, d), frame(2, 0, 2, 2, GI, 20, 1)]
        )
    # The part of the screen that no frame covers (and the background color index).
    files["gif-uncovered.gif"] = gif4x2([frame(0, 0, 2, 2, RI, 20)], background=BI)
    files["gif-uncovered-bg-transparent.gif"] = gif4x2(
        [frame(0, 0, 2, 2, RI, 20, transparent=0)], background=0
    )
    # Transparency: f0 full red; f1 full with transparent left half over green right half.
    half = bytes([0, 0, GI, GI] * 2)
    files["gif-transparent-keep.gif"] = gif4x2(
        [full(RI, 20, 1), GifFrame(0, 0, 4, 2, half, 20, 1, transparent=0)]
    )
    files["gif-transparent-background.gif"] = gif4x2(
        [full(RI, 20, 2), GifFrame(0, 0, 4, 2, half, 20, 1, transparent=0)]
    )
    files["gif-transparent-previous.gif"] = gif4x2(
        [full(RI, 20, 1), GifFrame(0, 0, 4, 2, half, 20, 3, transparent=0), full(BI, 20, 1)]
    )
    files["gif-transparent-first.gif"] = gif4x2(
        [GifFrame(0, 0, 4, 2, half, 20, 0, transparent=0), full(YI, 20, 0)]
    )
    # A transparent index that no pixel uses, and a transparent index on a palette color.
    files["gif-transparent-unused.gif"] = gif4x2([full(RI, 20, 1, transparent=5), full(GI, 20, 1)])
    # A local color table.
    files["gif-local-table.gif"] = af.gif(
        4,
        2,
        [
            GifFrame(0, 0, 4, 2, bytes([0, 1] * 4), 20, 1, palette=[R, G]),
            GifFrame(0, 0, 4, 2, bytes([1, 0] * 4), 20, 1, palette=[B, Y]),
        ],
        None,
    )
    # Frames that are partly or wholly outside the logical screen.
    files["gif-outside-partly.gif"] = gif4x2([full(RI, 20, 1), frame(3, 1, 3, 3, GI, 20, 1)])
    files["gif-outside-wholly.gif"] = gif4x2([full(RI, 20, 1), frame(10, 10, 2, 2, GI, 20, 1)])
    files["gif-outside-first.gif"] = gif4x2([frame(3, 0, 3, 2, GI, 20, 1), full(RI, 20, 1)])
    # Frames that are larger than the logical screen.
    files["gif-larger-frame.gif"] = gif4x2([frame(0, 0, 6, 4, GI, 20, 1), full(RI, 20, 1)])
    files["gif-larger-later.gif"] = gif4x2([full(RI, 20, 1), frame(0, 0, 6, 4, GI, 20, 1)])
    # An interlaced frame (the rows are 0, 4, 2, 6, 1, 3, 5, 7 in the data).
    ramp = bytes(1 + y % 4 for y in range(8) for _ in range(4))
    files["gif-interlaced.gif"] = af.gif(
        4,
        8,
        [GifFrame(0, 0, 4, 8, ramp, 20, 1, interlaced=True), GifFrame(0, 0, 4, 8, ramp, 20)],
        PALETTE,
    )
    # A logical screen of 0 x 0 with frames.
    files["gif-screen-zero.gif"] = af.gif(0, 0, [full(RI, 20)], PALETTE)
    # Truncated files: after the second frame, inside the third, inside the first, before any.
    base = gif4x2([full(RI, 20), full(GI, 20), full(BI, 20)])
    marks = [i for i in range(len(base)) if base[i : i + 1] == b"\x2c"]
    files["gif-truncated-after-2.gif"] = base[: marks[2] - 8]
    files["gif-truncated-inside-3.gif"] = base[: marks[2] + 14]
    files["gif-truncated-no-trailer.gif"] = base[:-1]
    files["gif-truncated-inside-1.gif"] = base[: marks[0] + 14]
    files["gif-truncated-header.gif"] = base[:20]
    return files


def apng_files() -> dict[str, bytes]:
    files: dict[str, bytes] = {}

    def solid(w: int, h: int, color: tuple[int, int, int], alpha: int = 255) -> list[af.RGBA]:
        return [rgba(color, alpha)] * (w * h)

    def ap(
        x: int,
        y: int,
        w: int,
        h: int,
        color: tuple[int, int, int],
        delay: tuple[int, int] = (1, 5),
        dispose: int = 0,
        blend: int = 0,
        alpha: int = 255,
    ) -> ApngFrame:
        return ApngFrame(x, y, w, h, solid(w, h, color, alpha), delay, dispose, blend)

    files["apng-timing.png"] = af.apng(
        4, 2, [ap(0, 0, 4, 2, R, (3, 10)), ap(0, 0, 4, 2, G, (2, 10)), ap(0, 0, 4, 2, B, (1, 10))]
    )
    for num, den in ((0, 10), (1, 1000), (5, 1000), (10, 1000), (20, 1000), (1, 100), (0, 0)):
        files[f"apng-delay-{num}-{den}.png"] = af.apng(
            4, 2, [ap(0, 0, 4, 2, c, (num, den)) for c in (R, G, B, Y)]
        )
    for plays in (0, 1, 2, 3):
        files[f"apng-plays-{plays}.png"] = af.apng(
            4, 2, [ap(0, 0, 4, 2, R), ap(0, 0, 4, 2, G)], plays=plays
        )
    # Default image that is not part of the animation.
    files["apng-default-image.png"] = af.apng(
        4, 2, [ap(0, 0, 4, 2, G), ap(0, 0, 4, 2, B)], default_image=solid(4, 2, R)
    )
    for d in range(3):
        files[f"apng-dispose-{d}.png"] = af.apng(
            4,
            2,
            [
                ap(0, 0, 4, 2, R, dispose=1 if d else 0),
                ap(0, 0, 2, 2, G, dispose=d),
                ap(2, 0, 2, 2, B, dispose=1),
            ],
        )
    for b in (0, 1):
        files[f"apng-blend-{b}.png"] = af.apng(
            4,
            2,
            [
                ap(0, 0, 4, 2, R),
                ApngFrame(0, 0, 4, 2, solid(4, 2, G, 128), (1, 5), 0, b),
            ],
        )
    return files


def webp_files() -> dict[str, bytes]:
    files: dict[str, bytes] = {}

    def solid(w: int, h: int, color: tuple[int, int, int], alpha: int = 255) -> list[af.RGBA]:
        return [rgba(color, alpha)] * (w * h)

    def wf(
        x: int,
        y: int,
        w: int,
        h: int,
        color: tuple[int, int, int],
        duration: int = 200,
        dispose: int = 0,
        blend: bool = True,
        alpha: int = 255,
    ) -> WebpFrame:
        return WebpFrame(x, y, w, h, solid(w, h, color, alpha), duration, dispose, blend)

    files["webp-timing.webp"] = af.webp(
        4, 2, [wf(0, 0, 4, 2, R, 300), wf(0, 0, 4, 2, G, 200), wf(0, 0, 4, 2, B, 100)]
    )
    for d in (0, 1, 5, 10, 11, 16, 20, 30):
        files[f"webp-delay-{d}.webp"] = af.webp(4, 2, [wf(0, 0, 4, 2, c, d) for c in (R, G, B, Y)])
    for n in (0, 1, 2, 3):
        files[f"webp-loop-{n}.webp"] = af.webp(
            4, 2, [wf(0, 0, 4, 2, R), wf(0, 0, 4, 2, G)], loops=n
        )
    files["webp-loop-65535.webp"] = af.webp(
        4, 2, [wf(0, 0, 4, 2, R), wf(0, 0, 4, 2, G)], loops=65535
    )
    # Dispose and blend: f0 red; f1 green 2 x 2 left (dispose D); f2 blue right half (dispose
    # background).
    for d in (0, 1):
        files[f"webp-dispose-{d}.webp"] = af.webp(
            4,
            2,
            [wf(0, 0, 4, 2, R), wf(0, 0, 2, 2, G, dispose=d), wf(2, 0, 2, 2, B, dispose=1)],
        )
    for blend in (True, False):
        files[f"webp-blend-{int(blend)}.webp"] = af.webp(
            4, 2, [wf(0, 0, 4, 2, R), wf(0, 0, 4, 2, G, blend=blend, alpha=128)]
        )
    files["webp-first-partial.webp"] = af.webp(
        4, 2, [wf(0, 0, 2, 2, R, dispose=0), wf(2, 0, 2, 2, G, dispose=1)]
    )
    files["webp-background-color.webp"] = af.webp(
        4, 2, [wf(0, 0, 2, 2, R)], background=(0, 0, 255, 255)
    )
    files["webp-single.webp"] = af.webp(4, 2, [wf(0, 0, 4, 2, R)])
    # A file that sets the animation flag with no animation, and the animation with one frame.
    files["webp-not-animated-flag.webp"] = af.webp(4, 2, [wf(0, 0, 4, 2, R)], animated=False)
    data = af.webp(4, 2, [wf(0, 0, 4, 2, R), wf(0, 0, 4, 2, G), wf(0, 0, 4, 2, B)])
    files["webp-truncated-1.webp"] = data[:-20]
    files["webp-truncated-2.webp"] = data[: len(data) // 2 + 6]
    files["webp-truncated-3.webp"] = data[:30]
    # A frame of the lossy format.
    files["webp-lossy.webp"] = af.webp(
        16,
        16,
        [
            WebpFrame(0, 0, 16, 16, solid(16, 16, R), 200, lossy=True),
            WebpFrame(0, 0, 16, 16, solid(16, 16, G), 200, lossy=True),
        ],
    )
    return files


def all_files() -> dict[str, bytes]:
    return {**gif_files(), **apng_files(), **webp_files()}


def write_files() -> None:
    DATA.mkdir(parents=True, exist_ok=True)
    for name, data in all_files().items():
        (DATA / name).write_bytes(data)


# ---------------------------------------------------------------------------------------
# The probe cases


def write_probe(name: str, cases: list[dict], viewport: tuple[int, int] = (400, 300)) -> None:
    path = PROBES / f"{name}.json"
    path.write_text(json.dumps({"viewport": list(viewport), "cases": cases}, indent=1) + "\n")


def watch_case(
    name: str,
    files: str | list[str],
    page: str | None = None,
    ms: int = 2500,
    size: tuple[int, int] = (4, 2),
    script: str | None = None,
    extra: list[dict] | None = None,
) -> dict:
    """A case that watches the colors of the pixels of `#a` for `ms` ms (the `watch` query).
    Without `page`, `#a` is the file as an `<img>` of its natural size at the top left of a
    gray page. `size` is the area of the watched pixels. A `script` runs on the page; `extra`
    queries run after the watch."""
    names = [files] if isinstance(files, str) else files
    width, height = size
    points = [[x, y] for y in range(height) for x in range(width)]
    body = page or f"<img id=a src='{names[0]}' style='display:block'>"
    if script:
        body += f"<script>{script}</script>"
    case = {
        "name": name,
        "html": f"<!DOCTYPE html><body style='margin:0;background:#808080'>{body}",
        "files": {n: f"crates/paint/tests/data/animated/{n}" for n in names},
        # A resource makes the case load from the local server, so that the images are of the
        # page's origin.
        "resources": {"x.txt": {"text": "x"}},
        "measure": [{"watch": "#a", "points": points, "ms": ms}, *(extra or [])],
    }
    if script:
        case["javascript"] = True
    return case


def box(file: str, size: int = 8) -> str:
    """`#a`: a window of `size` x `size` px with the image at its top left."""
    return (
        f"<div id=a style='position:relative;width:{size}px;height:{size}px'>"
        f"<img src='{file}' style='position:absolute;left:0;top:0'></div>"
    )


def timing_cases() -> list[dict]:
    names = [n for n in all_files() if "-delay-" in n or "-timing" in n or "no-gce" in n]
    return [watch_case(n.rsplit(".", 1)[0], n, ms=2500) for n in names]


def loop_cases() -> list[dict]:
    """Loop counts: two frames of 200 ms, watched for 4 s."""
    names = [
        n for n in all_files() if "-loop-" in n or "-plays-" in n or n.startswith("gif-single")
    ]
    info = "[document.querySelector('img').complete, document.querySelector('img').naturalWidth]"
    return [watch_case(n.rsplit(".", 1)[0], n, ms=4000, extra=[{"js": info}]) for n in names]


FRAME_FILES = [
    n
    for n in all_files()
    if n.split(".")[0].split("-")[1]
    in (
        "disposal",
        "dispose",
        "first",
        "uncovered",
        "transparent",
        "local",
        "outside",
        "larger",
        "interlaced",
        "screen",
        "blend",
        "default",
        "background",
        "lossy",
        "not",
        "truncated",
        "single",
    )
]
"""The files whose frames the `frames` cases show."""


def frame_cases() -> list[dict]:
    """The frames of each file: disposal, transparency, rectangles, truncation. Each frame is
    200 ms; the window is 8 x 8 (the interlaced file is 4 x 8)."""
    info = (
        "(()=>{const i=document.querySelector('img');"
        "return [i.complete,i.naturalWidth,i.naturalHeight]})()"
    )
    return [
        watch_case(n.rsplit(".", 1)[0], n, box(n), ms=1500, size=(8, 8), extra=[{"js": info}])
        for n in FRAME_FILES
    ]


TIMING = "gif-timing.gif"
"""Red for 300 ms, green for 200 ms, blue for 100 ms, for ever: the behavior cases use it."""


def behavior_cases() -> list[dict]:
    """When an image starts, whether images of one URL run in step, what restarts it, what
    stops it. The frames are 300, 200 and 100 ms; the page's script acts at the given times
    (from the load; the watch starts a few ms later). `#a` is a window of 12 x 2 px with the
    images next to each other (4 px each)."""
    f = TIMING
    row = "<div id=a style='display:flex;width:12px;height:2px;overflow:hidden'>"
    one = f"<img id=i1 src='{f}' style='display:block'>"
    add = "const a=document.getElementById('a');const i1=document.getElementById('i1');"

    def case(
        name: str, page: str, script: str, ms: int = 3000, extra: list[dict] | None = None
    ) -> dict:
        return watch_case(name, f, row + page + "</div>", ms, (12, 2), add + script, extra)

    def later(ms: int, code: str) -> str:
        return f"setTimeout(()=>{{{code}}},{ms});"

    new = "const n=new Image();n.style.display='block';n.src='" + f + "';"
    return [
        case("one-image", one, ""),
        case("same-url-inserted-at-450", one, later(450, new + "a.appendChild(n);")),
        case("same-url-inserted-at-850", one, later(850, new + "a.appendChild(n);")),
        case(
            "same-url-detached-attached-at-450",
            one,
            new + later(450, "a.appendChild(n);"),
        ),
        case("same-url-two-from-start", one + one.replace("i1", "i2"), ""),
        case("clone-at-450", one, later(450, "a.appendChild(i1.cloneNode());")),
        case("set-same-src-at-650", one, later(650, f"i1.src='{f}';")),
        case("set-same-attribute-at-650", one, later(650, f"i1.setAttribute('src','{f}');")),
        case("reinsert-at-650", one, later(650, "a.removeChild(i1);a.appendChild(i1);")),
        case(
            "remove-650-reinsert-1250",
            one,
            later(650, "a.removeChild(i1);") + later(1250, "a.appendChild(i1);"),
        ),
        case(
            "remove-650-new-same-url-1250",
            one,
            later(650, "a.removeChild(i1);") + later(1250, new + "a.appendChild(n);"),
        ),
        case(
            "display-none-650-block-1250",
            one,
            later(650, "i1.style.display='none';") + later(1250, "i1.style.display='block';"),
        ),
        case(
            "visibility-hidden-650-visible-1250",
            one,
            later(650, "i1.style.visibility='hidden';")
            + later(1250, "i1.style.visibility='visible';"),
        ),
        case(
            "opacity-0-650-1-1250",
            one,
            later(650, "i1.style.opacity='0';") + later(1250, "i1.style.opacity='1';"),
        ),
        case(
            "scrolled-out-650-back-1250",
            "<div id=s style='width:4px;height:2px;overflow:hidden'>"
            f"<div style='height:100px'><img id=i1 src='{f}' style='display:block'></div>"
            "<div style='height:2000px'></div></div>",
            "const s=document.getElementById('s');"
            + later(650, "s.scrollTop=1000;")
            + later(1250, "s.scrollTop=0;"),
        ),
        case(
            "background-image",
            f"<div style='width:4px;height:2px;background:url({f})'></div>",
            "",
        ),
        case(
            "background-and-img-same-url",
            f"<div style='width:4px;height:2px;background:url({f})'></div>" + one,
            "",
        ),
        case(
            "background-inserted-at-450",
            one,
            later(
                450,
                f"const d=document.createElement('div');d.style.cssText='width:4px;height:2px;"
                f"background:url({f})';a.appendChild(d);",
            ),
        ),
        case(
            "canvas-draw-at-350-550-1000",
            one + "<canvas id=c width=8 height=2 style='display:block'></canvas>",
            "const c=document.getElementById('c').getContext('2d');"
            + later(350, "c.drawImage(i1,0,0);")
            + later(550, "c.translate(4,0);c.drawImage(i1,0,0);")
            + later(1000, "c.drawImage(i1,0,0);"),
        ),
        case("set-same-src-at-1000", one, later(1000, f"i1.src='{f}';")),
        case(
            "set-same-src-two-images-at-1000",
            one + one.replace("i1", "i2"),
            later(1000, f"i1.src='{f}';"),
        ),
        case(
            "set-other-src-and-back-at-1000",
            one,
            later(1000, "i1.src='gif-single.gif';") + later(1400, f"i1.src='{f}';"),
        ),
        case(
            "display-none-from-start-block-at-1000",
            f"<img id=i1 src='{f}' style='display:none'>",
            later(1000, "i1.style.display='block';"),
        ),
        case(
            "below-fold-first-visible-at-1000",
            "<div id=s style='width:4px;height:2px;overflow:hidden'>"
            f"<div style='height:1000px'></div><img id=i1 src='{f}' style='display:block'></div>",
            "const s=document.getElementById('s');" + later(1000, "s.scrollTop=1000;"),
        ),
        case(
            "svg-image",
            "<svg width=4 height=2 style='display:block'>"
            f"<image href='{f}' width=4 height=2/></svg>",
            "",
        ),
        case(
            "object-fit-scaled",
            f"<img id=i1 src='{f}' style='display:block;width:8px;height:2px;object-fit:fill'>",
            "",
        ),
    ]


YOUTUBE_PREVIEW = Path("fixtures/js/youtube-watch/files/af859e5ff2241154.webp")
"""The animated WebP of the YouTube page's hover preview (`i.ytimg.com/an_webp/.../
mqdefault_6s.webp`, 320 x 180, 18 lossy frames of 125 ms with alpha and blending), in the
fixture of the main checkout, as a path from the repository root (the probe tool resolves the
`files` of a case against it). It is not committed: the probe case and the Rust test read it
from the fixture (`SWB_YOUTUBE_FIXTURE` overrides the path)."""


def youtube_case(path: Path) -> dict:
    """The preview shown as an `<img>`; 25 points of its frames are watched for 4.5 s."""
    points = [[x, y] for y in (10, 50, 90, 130, 170) for x in (10, 80, 160, 240, 310)]
    return {
        "name": "youtube-preview",
        "html": "<!DOCTYPE html><body style='margin:0;background:#808080'>"
        "<img id=a src='preview.webp' style='display:block'>",
        "files": {"preview.webp": path.as_posix()},
        "resources": {"x.txt": {"text": "x"}},
        "measure": [
            {"watch": "#a", "points": points, "ms": 4500},
            {"js": "[document.getElementById('a').naturalWidth]"},
        ],
    }


def answers(sources: list[Path], target: Path) -> None:
    """Writes Chromium's answers for the Rust tests (`crates/paint/tests/animated.rs`) from the
    results of the probe files (`swbtools probe --json --compact`): for each file the colors
    that the watched window showed (the distinct states, as hex RGB) and the series of
    (time in ms, state) of the first changes. The `behavior` cases are not stored."""
    files: dict[str, dict] = {}
    for source in sources:
        for case in json.loads(source.read_text())["cases"]:
            if "files" not in case and "name" not in case:
                continue
            watch, *rest = case["results"]
            if "error" in watch:
                continue
            value = watch["value"]
            states: list[str] = []
            series: list[list[int]] = []
            for t, colors in value["changes"]:
                hexes = "".join(f"{r:02x}{g:02x}{b:02x}" for r, g, b in colors)
                if hexes not in states:
                    states.append(hexes)
                series.append([t, states.index(hexes)])
            entry = {"states": states, "series": series[:20]}
            for row in rest:
                if isinstance(row.get("value"), list):
                    entry["info"] = row["value"]
            files[case["name"]] = entry
    target.write_text(json.dumps({"window": "4x2 or 8x8", "cases": files}, separators=(",", ":")))


def main() -> None:
    write_files()
    which = sys.argv[1] if len(sys.argv) > 1 else ""
    if which == "answers":
        answers([Path(p) for p in sys.argv[2:-1]], Path(sys.argv[-1]))
        return
    if which == "timing":
        write_probe("animated-timing", timing_cases())
    elif which == "loops":
        write_probe("animated-loops", loop_cases())
    elif which == "frames":
        write_probe("animated-frames", frame_cases())
    elif which == "behavior":
        write_probe("animated-behavior", behavior_cases())
    elif which == "youtube":
        write_probe("animated-youtube", [youtube_case(YOUTUBE_PREVIEW)])
    elif which:
        sys.exit(f"unknown group {which}")


if __name__ == "__main__":
    main()
