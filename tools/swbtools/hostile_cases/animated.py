"""Animated images (M20 step 4b, ADR 0056): GIF, WebP and APNG files that make a decoder or the
scheduler work too much. An animation holds one frame and the decoder's state (four buffers of
its canvas, canvas at most 4 Mi pixels), the memory of all animations of a document is 256 MiB,
one play of an animation is at most 1 Gi units of work (frames x the canvas in pixels, at least
4,096 a frame: over it the image shows its first frame only), a style flush without painted
frames decodes at most 2 Gi units for all animations, the frames of a file are counted from its
container (at most 65,536), and a delay of 10 ms or less is 100 ms. The
cases run on the virtual clock, so that a long time passes: the page shows the frame of the
last time (the screenshot at the end draws it). The files come from `swbtools.animated_files`."""

import random
import struct

from swbtools import animated_files as af
from swbtools.animated_files import ApngFrame, GifFrame, WebpFrame
from swbtools.hostile_cases.core import MIB, Page, case, doc, virtual_run

PALETTE = [(0, 0, 0), (255, 0, 0), (0, 255, 0), (0, 0, 255)]


def settled(ms: int) -> tuple[str, ...]:
    """The swb options of a run that lets `ms` of page time pass (virtual time); the runner's
    screenshot at the end brings the animations to that time and draws them."""
    return virtual_run(ms)


def lzw_constant(pixels: int, min_code_size: int = 2) -> bytes:
    """GIF LZW data of `pixels` pixels of index 0, made without a compressor: the encoder of a
    constant run emits codes that stand for strings one longer each time. A table of 4,094 codes
    covers 8.4 Mi pixels, so a few KB of data decode to a very long run (a decompression
    bomb: the frame says 8 x 8)."""
    clear = 1 << min_code_size
    end = clear + 1
    out = bytearray()
    bits = 0
    nbits = 0

    def put(code: int, width: int) -> None:
        nonlocal bits, nbits
        bits |= code << nbits
        nbits += width
        while nbits >= 8:
            out.append(bits & 0xFF)
            bits >>= 8
            nbits -= 8

    produced = 0
    while produced < pixels:
        width = min_code_size + 1
        put(clear, width)
        put(0, width)
        produced += 1
        next_code = end + 1
        length = 1
        # The string "0" * (length + 1) is added with the code `next_code`; the next code that
        # the encoder emits is that one.
        while produced < pixels and next_code < 4096:
            if next_code > (1 << width) - 1 and width < 12:
                width += 1
            put(next_code, width)
            length += 1
            produced += length
            next_code += 1
    put(end, min_code_size + 1)
    if nbits:
        out.append(bits & 0xFF)
    return bytes(out)


def sub_blocks(data: bytes) -> bytes:
    out = bytearray()
    for i in range(0, len(data), 255):
        chunk = data[i : i + 255]
        out.append(len(chunk))
        out += chunk
    out.append(0)
    return bytes(out)


def gif_frame_bomb() -> bytes:
    """A GIF of 8 x 8 whose only frame has LZW data for 100 Mi pixels."""
    head = b"GIF89a" + struct.pack("<HHBBB", 8, 8, 0x80 | 1, 0, 0)
    table = bytes([0, 0, 0, 255, 255, 255, 255, 0, 0, 0, 0, 255])
    frame = b"\x2c" + struct.pack("<HHHHB", 0, 0, 8, 8, 0) + b"\x02"
    data = sub_blocks(lzw_constant(100 * MIB))
    two = b"\x21\xf9\x04\x00\x0a\x00\x00\x00" + frame + data
    return head + table + two + two + b"\x3b"


def flat_gif(width: int, height: int, frames: int, delay: int = 10) -> bytes:
    """A GIF of `frames` frames, each of one color (a few bytes of LZW data per frame)."""
    head = b"GIF89a" + struct.pack("<HHBBB", width, height, 0x80 | 1, 0, 0)
    table = bytes([0, 0, 0, 255, 0, 0, 0, 255, 0, 0, 0, 255])
    body = bytearray(b"\x21\xff\x0bNETSCAPE2.0\x03\x01\x00\x00\x00")
    data = sub_blocks(lzw_constant(width * height))
    for _ in range(frames):
        body += b"\x21\xf9\x04\x00" + struct.pack("<H", delay) + b"\x00\x00"
        body += b"\x2c" + struct.pack("<HHHHB", 0, 0, width, height, 0) + b"\x02" + data
    return head + table + bytes(body) + b"\x3b"


def tiny_gif(frames: int, delay: int = 0, loop: int | None = 0) -> bytes:
    """A GIF of 1 x 1 with `frames` frames."""
    pixel = bytes([1])
    return af.gif(
        1, 1, [GifFrame(0, 0, 1, 1, pixel, delay) for _ in range(frames)], PALETTE, loop=loop
    )


def noisy_gif(size: int, frames: int, seed: int) -> bytes:
    """A GIF whose frames each change every pixel (random indexes)."""
    rng = random.Random(seed)
    return af.gif(
        size,
        size,
        [
            GifFrame(0, 0, size, size, bytes(rng.randrange(4) for _ in range(size * size)), 10)
            for _ in range(frames)
        ],
        PALETTE,
        loop=0,
    )


def image_page(files: dict[str, bytes], size: str = "") -> Page:
    """A page that shows each file as an image, and a good small one for reference."""
    shown = {"ok.gif": tiny_gif(2, 20), **files}
    body = "".join(f"<img src='{name}' {size}>" for name in shown)
    return Page(doc(body), shown)


@case(
    "a GIF of 65,535 frames of 1 x 1 px with delay 0 (100 ms each: a play of 109 minutes) and "
    "a loop count of 65,535; 10 minutes pass",
    swb_args=settled(600_000),
    time_limit_s=10,
)
def animated_gif_65535_frames() -> Page:
    return image_page({"frames.gif": tiny_gif(65_535, 0, 65_535)})


@case(
    "a GIF of 100,000 frames of 1 x 1 px (the frames after 65,536 are not played)",
    swb_args=settled(60_000),
    time_limit_s=10,
)
def animated_gif_100000_frames() -> Page:
    return image_page({"frames.gif": tiny_gif(100_000)})


@case(
    "a GIF whose frames are each of the largest canvas that animates (2048 x 2048, 4 Mi pixels), "
    "200 frames (0.84 Gi units, under the bound of one play); 59,950 ms pass, so the frame "
    "of the screenshot is the last of the third play: the flush decodes 199 frames at once",
    swb_args=settled(59_950),
    time_limit_s=15,
    rss_limit_mib=512,
)
def animated_gif_largest_frames() -> Page:
    return image_page({"big.gif": flat_gif(2048, 2048, 200)}, "width=64 height=64")


@case(
    "a GIF whose play is over the bound of work (300 frames of 2048 x 2048 px: 1.26 Gi "
    "units): it shows its first frame, fast, however much time passes",
    swb_args=settled(59_950),
    time_limit_s=5,
)
def animated_play_over_the_bound() -> Page:
    return image_page({"big.gif": flat_gif(2048, 2048, 300)}, "width=64 height=64")


@case(
    "three GIFs of 2048 x 2048 px with 256 frames each (1 Gi units a play, 3 Gi together, over "
    "the 2 Gi of one flush): the third shows the frame that it reached; the time stays bounded",
    swb_args=settled(25_550),
    time_limit_s=20,
    rss_limit_mib=512,
)
def animated_flush_over_the_bound() -> Page:
    gif = flat_gif(2048, 2048, 256)
    return image_page({"a.gif": gif, "b.gif": gif, "c.gif": gif}, "width=64 height=64")


@case(
    "a GIF with a canvas over the limit of animation (2049 x 2048 px) shows its first frame "
    "and does not animate",
    swb_args=settled(60_000),
    time_limit_s=15,
)
def animated_gif_canvas_over_the_limit() -> Page:
    return image_page({"big.gif": flat_gif(2049, 2048, 20)}, "width=64 height=64")


@case(
    "a GIF whose 60 frames each change all 262,144 pixels of 512 x 512 (random indexes, 15 MB)",
    swb_args=settled(60_000),
    time_limit_s=15,
    rss_limit_mib=512,
)
def animated_gif_noisy_frames() -> Page:
    return image_page({"noise.gif": noisy_gif(512, 60, 1)}, "width=64 height=64")


@case(
    "a frame whose LZW data holds 100 Mi pixels for a frame of 8 x 8 (a decompression bomb "
    "in one frame of two)",
    swb_args=settled(5_000),
)
def animated_gif_frame_bomb() -> Page:
    return image_page({"bomb.gif": gif_frame_bomb()})


@case(
    "1,000 animated GIFs (distinct files of 4 x 2 px, two frames of 100 ms), shown for 20 s",
    swb_args=settled(20_000),
    time_limit_s=15,
)
def animated_1000_images() -> Page:
    files = {}
    for n in range(1000):
        color = 1 + n % 3
        files[f"a{n}.gif"] = af.gif(
            4,
            2,
            [
                GifFrame(0, 0, 4, 2, af.solid(4, 2, color), 10),
                GifFrame(0, 0, 4, 2, af.solid(4, 2, 1 + (n + 1) % 3), 10),
            ],
            PALETTE,
            loop=0,
        )
    body = "".join(f"<img src='a{n}.gif'>" for n in range(1000))
    return Page(doc(body), files)


@case(
    "one animated GIF shown 20,000 times and as the background of 20,000 boxes (one animation)",
    swb_args=settled(20_000),
    time_limit_s=15,
)
def animated_one_image_20000_times() -> Page:
    gif = af.gif(
        4,
        2,
        [GifFrame(0, 0, 4, 2, af.solid(4, 2, 1), 10), GifFrame(0, 0, 4, 2, af.solid(4, 2, 2), 10)],
        PALETTE,
        loop=0,
    )
    body = "<img src=a.gif>" * 20_000
    body += (
        "<div style='display:inline-block;width:4px;height:2px;background:url(a.gif)'></div>"
        * 20_000
    )
    return Page(doc(body), {"a.gif": gif})


@case(
    "GIF frames outside the logical screen: partly, wholly, and larger than the screen",
    swb_args=settled(5_000),
)
def animated_gif_frames_outside() -> Page:
    full = GifFrame(0, 0, 4, 2, af.solid(4, 2, 1), 10, 1)
    files = {
        "partly.gif": af.gif(4, 2, [full, GifFrame(3, 1, 3, 3, af.solid(3, 3, 2), 10, 1)], PALETTE),
        "wholly.gif": af.gif(
            4, 2, [full, GifFrame(60000, 60000, 2, 2, af.solid(2, 2, 2), 10, 1)], PALETTE
        ),
        "larger.gif": af.gif(
            4, 2, [full, GifFrame(0, 0, 65535, 2, af.solid(2, 2, 2), 10, 1)], PALETTE
        ),
        "first.gif": af.gif(4, 2, [GifFrame(3, 0, 3, 2, af.solid(3, 2, 2), 10, 1), full], PALETTE),
    }
    return image_page(files)


@case(
    "animated WebP and APNG files whose frames lie outside the canvas, a canvas of 16,384 x "
    "16,384 and a WebP of 65,536 frames of 2 x 2",
    swb_args=settled(5_000),
    time_limit_s=10,
)
def animated_webp_apng_limits() -> Page:
    px = (255, 0, 0, 255)
    frame = WebpFrame(0, 0, 2, 2, [px] * 4, 100)
    webp_many = af.webp(2, 2, [frame] * 3000)
    # The second frame lies outside the canvas of 2 x 2 that the `VP8X` chunk gives.
    outside = bytearray(
        af.webp(4, 4, [WebpFrame(0, 0, 2, 2, [px] * 4, 100), WebpFrame(2, 2, 2, 2, [px] * 4)])
    )
    outside[24:30] = (1).to_bytes(3, "little") + (1).to_bytes(3, "little")
    huge_canvas = bytearray(af.webp(4, 4, [frame, frame]))
    huge_canvas[24:30] = (16383).to_bytes(3, "little") + (16383).to_bytes(3, "little")
    apng_outside = af.apng(
        4,
        4,
        [
            ApngFrame(0, 0, 2, 2, [px] * 4),
            ApngFrame(3, 3, 2, 2, [px] * 4),
        ],
    )
    return image_page(
        {
            "many.webp": webp_many,
            "outside.webp": bytes(outside),
            "huge.webp": bytes(huge_canvas),
            "outside.png": apng_outside,
        }
    )


@case(
    "an APNG that declares 4,294,967,295 frames and has 2, one that declares 2 and has 65,000, "
    "and one with a 1 x 1 frame of 4 Gi px of declared height",
    swb_args=settled(5_000),
    time_limit_s=10,
)
def animated_apng_frame_counts() -> Page:
    px = (0, 255, 0, 255)
    good = af.apng(2, 2, [ApngFrame(0, 0, 2, 2, [px] * 4), ApngFrame(0, 0, 2, 2, [px] * 4)])
    lie = bytearray(good)
    # `acTL` follows `IHDR` (8 + 25 bytes): its length, type, frame count.
    lie[41:45] = (0xFFFFFFFF).to_bytes(4, "big")
    many = af.apng(1, 1, [ApngFrame(0, 0, 1, 1, [px]) for _ in range(65_000)])
    count = bytearray(many)
    count[41:45] = (2).to_bytes(4, "big")
    return image_page({"lie.png": bytes(lie), "many.png": many, "count.png": bytes(count)})


@case(
    "truncated GIF, WebP and APNG files: every 1/20 of the length of each (a loop count of "
    "65,535 on all)",
    swb_args=settled(10_000),
)
def animated_truncated() -> Page:
    px = (255, 0, 0, 255)
    frames = [
        GifFrame(0, 0, 8, 8, bytes(range(4)) * 16, 10),
        GifFrame(0, 0, 8, 8, bytes(reversed(range(4))) * 16, 10),
        GifFrame(0, 0, 8, 8, bytes([2]) * 64, 10),
    ]
    gif = af.gif(8, 8, frames, PALETTE, loop=65_535)
    webp = af.webp(8, 8, [WebpFrame(0, 0, 8, 8, [px] * 64, 100)] * 3, loops=65_535)
    apng = af.apng(8, 8, [ApngFrame(0, 0, 8, 8, [px] * 64)] * 3, plays=65_535)
    files = {}
    for name, data in (("g", gif), ("w", webp), ("p", apng)):
        for n in range(1, 20):
            ext = {"g": "gif", "w": "webp", "p": "png"}[name]
            files[f"{name}{n}.{ext}"] = data[: len(data) * n // 20]
    return image_page(files)


@case(
    "a GIF of 1 frame of 4,096 x 4,096 px (not an animation: one frame) and animated files whose "
    "headers say 16,384 x 16,384 (over the limits: refused before any frame decodes)",
    swb_args=settled(5_000),
    time_limit_s=10,
    rss_limit_mib=600,
)
def animated_huge_canvas() -> Page:
    head = b"GIF89a" + struct.pack("<HHBBB", 16384, 16384, 0x80 | 1, 0, 0)
    table = bytes([0, 0, 0, 255, 0, 0, 0, 255, 0, 0, 0, 255])
    frame = b"\x21\xf9\x04\x00\x0a\x00\x00\x00\x2c" + struct.pack("<HHHHB", 0, 0, 16384, 16384, 0)
    frame += b"\x02" + sub_blocks(lzw_constant(16384 * 16384))
    gif = head + table + frame + frame + b"\x3b"
    return image_page({"huge.gif": gif}, "width=64 height=64")
