"""Rule lookup by the rarest class, Exif orientation and conic gradients (M25 step 4): a style
sheet of 20,000 rules that name one class and another on elements that all have the first, files
with damaged or hostile Exif data, and conic and radial gradients of 10,000 color stops on large
boxes and masks. The cases keep the prefix `m25-`; they are in a file of their own because the
exit tests pin the cases of the older files."""

import io
import struct
import zlib

from PIL import Image

from swbtools.hostile_cases.core import Page, case, doc, real_run


@case(
    "A style sheet of 20,000 rules `.dir.xN` and 4,000 elements that all have the class `dir`: "
    "each rule is filed under the rarer class `xN`, so an element tries one rule, not 20,000 "
    "(M25 step 4)",
    swb_args=real_run(500),
    time_limit_s=20,
    expect_log="m25 rules 3999px",
)
def m25_rules_one_class_20000() -> Page:
    css = "".join(f".dir.x{i}{{left:{i}px}}" for i in range(20000))
    css += ".dir{position:relative}"
    body = "".join(f"<i class='dir x{i}'></i>" for i in range(4000))
    script = "console.warn('m25 rules ' + getComputedStyle(document.body.children[3999]).left)"
    return Page(doc(body + f"<script>{script}</script>", css))


def base_jpeg() -> bytes:
    out = io.BytesIO()
    Image.new("RGB", (64, 32), (255, 0, 0)).save(out, "JPEG", subsampling=0)
    return out.getvalue()


def app1(payload: bytes) -> bytes:
    """A JPEG APP1 segment; the length field holds at most 65,535 bytes."""
    return b"\xff\xe1" + struct.pack(">H", min(len(payload) + 2, 0xFFFF)) + payload[:65533]


def with_segments(segments: list[bytes]) -> bytes:
    data = base_jpeg()
    return data[:2] + b"".join(segments) + data[2:]


def hostile_exif() -> dict[str, bytes]:
    """Files whose Exif data a decoder must not trust: an IFD with 65,535 entries that the
    segment does not hold, offsets past the end and back to the start, a next-IFD pointer to
    itself, a value count of 2^32 - 1, a segment of 64 KiB of one byte, 500 Exif segments, and
    the byte orders in each case."""
    out: dict[str, bytes] = {}
    for order, e in (("MM", ">"), ("II", "<")):
        head = order.encode() + struct.pack(e + "HI", 42, 8)
        entry = struct.pack(e + "HHII", 0x0112, 3, 1, 6 << 16 if order == "MM" else 6)
        out[f"count-{order}.jpg"] = with_segments(
            [app1(b"Exif\0\0" + head + struct.pack(e + "H", 0xFFFF) + entry)]
        )
        out[f"offset-{order}.jpg"] = with_segments(
            [app1(b"Exif\0\0" + order.encode() + struct.pack(e + "HI", 42, 0xFFFFFFF0))]
        )
        out[f"self-{order}.jpg"] = with_segments(
            [app1(b"Exif\0\0" + order.encode() + struct.pack(e + "HI", 42, 0))]
        )
        loop = head + struct.pack(e + "H", 1) + entry + struct.pack(e + "I", 8)
        out[f"loop-{order}.jpg"] = with_segments([app1(b"Exif\0\0" + loop)])
        big = struct.pack(e + "HHII", 0x0112, 3, 0xFFFFFFFF, 8)
        out[f"valuecount-{order}.jpg"] = with_segments(
            [app1(b"Exif\0\0" + head + struct.pack(e + "H", 1) + big + b"\0" * 4)]
        )
        out[f"entries-{order}.jpg"] = with_segments(
            [
                app1(
                    b"Exif\0\0"
                    + head
                    + struct.pack(e + "H", 5000)
                    + entry * 5000
                    + struct.pack(e + "I", 0)
                )
            ]
        )
    out["filler.jpg"] = with_segments([app1(b"Exif\0\0" + b"\xff" * 65000)])
    out["many.jpg"] = with_segments(
        [app1(b"Exif\0\0MM\0*\0\0\0\x08" + b"\0" * 500) for _ in range(500)]
    )
    out["empty.jpg"] = with_segments([app1(b"Exif\0\0")])
    out["header-only.jpg"] = with_segments([app1(b"Exif\0\0MM")])
    # The same data in a PNG file: an `eXIf` chunk of 1 MiB of zeros, and one with an IFD that
    # points to itself.
    png = io.BytesIO()
    Image.new("RGB", (64, 32), (255, 0, 0)).save(png, "PNG")
    data = png.getvalue()
    end = 8 + 12 + 13

    def chunk(payload: bytes) -> bytes:
        crc = zlib.crc32(b"eXIf" + payload)
        return struct.pack(">I", len(payload)) + b"eXIf" + payload + struct.pack(">I", crc)

    out["zeros.png"] = data[:end] + chunk(b"\0" * (1 << 20)) + data[end:]
    out["loop.png"] = (
        data[:end] + chunk(b"MM\0*\0\0\0\x08\0\x01" + b"\0" * 8 + b"\0\0\0\x08") + data[end:]
    )
    return out


@case(
    "Images with damaged and hostile Exif data (an IFD of 65,535 entries over the end of its "
    "segment, offsets past the end and back to the start, a value count of 2^32 - 1, 500 Exif "
    "segments, an `eXIf` chunk of 1 MiB): each decodes or fails, the page loads (M25 step 4)",
    swb_args=real_run(1500),
    time_limit_s=20,
    expect_log="m25 images 18 18",
)
def m25_exif_hostile_images() -> Page:
    files = hostile_exif()
    names = sorted(files)
    imgs = "".join(f"<img src='{name}' width=32 height=16>" for name in names)
    script = (
        "let n = 0; for (const i of document.images) { "
        "if (i.complete) n++; else i.addEventListener('load', () => n++); } "
        "setTimeout(() => console.warn('m25 images ' + document.images.length + ' ' + n), 1000);"
    )
    return Page(doc(imgs + f"<script>{script}</script>"), files)


def stops(count: int) -> str:
    return ",".join(f"hsl({i * 7 % 360},80%,50%) {i / count * 100:.3f}%" for i in range(count))


@case(
    "Conic, repeating conic and radial gradients of 10,000 color stops on boxes of 3000 x 3000 "
    "px, as backgrounds and as masks, with a position and a start angle (M25 step 4): the "
    "paint finishes in time",
    time_limit_s=40,
    rss_limit_mib=2048,
)
def m25_conic_gradients_10000_stops() -> Page:
    many = stops(10000)
    boxes = [
        f"background:conic-gradient(from 10deg at 30% 60%,{many})",
        f"background:repeating-conic-gradient({many})",
        f"background:radial-gradient(circle at 20% 80%,{many})",
        f"background:#06c;mask-image:conic-gradient({many})",
        f"background:#06c;mask-image:radial-gradient({many});mask-size:700px 700px",
        f"background:conic-gradient({many}) 0 0/301.7px 299.3px",
    ]
    html = "".join(
        f"<div style='position:absolute;left:0;top:0;width:3000px;height:3000px;"
        f"border-radius:200px;{style}'></div>"
        for style in boxes
    )
    return Page(doc(html))
