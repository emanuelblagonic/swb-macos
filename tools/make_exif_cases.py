"""Makes the test images with an Exif orientation and the probe cases that measure Chromium's
treatment of them (M25 step 4; docs/testing.md, "Exif orientation (M25 step 4)").

    uv run --project tools python tools/make_exif_cases.py

writes the files to `crates/paint/tests/data/exif/` and the probe file
`tools/probes/exif-orientation.json`. For Chromium's answers, run the probe file with
`swbtools probe --json --compact` and store the result in
`crates/engine/tests/data/exif-orientation.json` (three equal runs).

The base picture is 64 x 32 px: red, with a green square of 16 px at the top left and a blue bar
(16 x 8 px) at the top, from x = 24. The eight orientations put the marks in eight different
places, and the quarter turns give 32 x 64 px. The Exif segments are written by hand (a TIFF
structure with one entry or more), so that the files show what each decoder reads: the byte
order, the type of the value, the place of the entry, a segment that is not the first APP1, and
data that is cut.

Exif: <https://www.cipa.jp/std/documents/e/DC-008-2012_E.pdf> (the TIFF structure, the tag
0x0112); JPEG APP1; PNG `eXIf`: <https://www.w3.org/TR/png-3/#eXIf-chunk>.
"""

import io
import json
import struct
import zlib
from pathlib import Path

from PIL import Image

ROOT = Path(__file__).resolve().parent.parent
DATA = ROOT / "crates/paint/tests/data/exif"
PROBES = ROOT / "tools/probes"
CELLS = 8
"""The probe samples the center of each cell of 8 x 8 px of the first 64 x 64 px of an image."""


def base_picture() -> Image.Image:
    """The 64 x 32 picture of the module text."""
    image = Image.new("RGB", (64, 32), (255, 0, 0))
    for x in range(16):
        for y in range(16):
            image.putpixel((x, y), (0, 255, 0))
    for x in range(24, 40):
        for y in range(8):
            image.putpixel((x, y), (0, 0, 255))
    return image


def tiff(
    orientation: int,
    order: str = "MM",
    kind: str = "short",
    before: bool = False,
    cut: int | None = None,
) -> bytes:
    """A TIFF structure with the orientation in the first directory.

    `order` is "MM" (big endian) or "II"; `kind` is the type of the value, "short" or "long";
    `before` adds the entry Make (0x010f) before it; `cut` keeps only that many bytes."""
    e = ">" if order == "MM" else "<"
    entries = []
    if before:
        entries.append(struct.pack(e + "HHI", 0x010F, 2, 2) + b"A\0\0\0")
    if kind == "short":
        value = struct.pack(e + "H", orientation) + b"\0\0"
        entries.append(struct.pack(e + "HHI", 0x0112, 3, 1) + value)
    else:
        entries.append(struct.pack(e + "HHII", 0x0112, 4, 1, orientation))
    out = order.encode() + struct.pack(e + "HI", 42, 8)
    out += struct.pack(e + "H", len(entries)) + b"".join(entries) + struct.pack(e + "I", 0)
    return out if cut is None else out[:cut]


def segment(marker: int, payload: bytes) -> bytes:
    return b"\xff" + bytes([marker]) + struct.pack(">H", len(payload) + 2) + payload


def jpeg(segments: list[bytes]) -> bytes:
    """The base picture as a JPEG (4:4:4, so the squares have sharp edges) with the APP1
    segments after the start of image marker."""
    out = io.BytesIO()
    base_picture().save(out, "JPEG", quality=95, subsampling=0)
    data = out.getvalue()
    return data[:2] + b"".join(segments) + data[2:]


def exif_segment(tiff_data: bytes) -> bytes:
    return segment(0xE1, b"Exif\0\0" + tiff_data)


def chunk(kind: bytes, payload: bytes) -> bytes:
    crc = zlib.crc32(kind + payload)
    return struct.pack(">I", len(payload)) + kind + payload + struct.pack(">I", crc)


def png_with_exif(png: bytes, tiff_data: bytes) -> bytes:
    """`png` with an `eXIf` chunk after the header chunk."""
    end = 8 + 12 + 13
    return png[:end] + chunk(b"eXIf", tiff_data) + png[end:]


def png_bytes() -> bytes:
    out = io.BytesIO()
    base_picture().save(out, "PNG")
    return out.getvalue()


def two_frames() -> tuple[Image.Image, Image.Image]:
    """The base picture, and a copy with a yellow bar of 16 x 8 px at x 40, y 24."""
    first = base_picture()
    second = first.copy()
    for x in range(40, 56):
        for y in range(24, 32):
            second.putpixel((x, y), (255, 255, 0))
    return first, second


def apng_bytes() -> bytes:
    """Two frames (`two_frames`) with the delays of 60 s."""
    first, second = two_frames()
    out = io.BytesIO()
    first.save(out, "PNG", save_all=True, append_images=[second], duration=[60000, 60000], loop=0)
    return out.getvalue()


def webp_bytes(animated: bool, exif: bytes) -> bytes:
    out = io.BytesIO()
    first, second = two_frames()
    if animated:
        first.save(
            out,
            "WEBP",
            save_all=True,
            append_images=[second],
            duration=[60000, 60000],
            loop=0,
            lossless=True,
            exif=b"Exif\0\0" + exif,
        )
    else:
        first.save(out, "WEBP", lossless=True, exif=b"Exif\0\0" + exif)
    return out.getvalue()


def files() -> dict[str, bytes]:
    out: dict[str, bytes] = {}
    plain_png = png_bytes()
    for o in range(1, 9):
        out[f"jpeg-o{o}.jpg"] = jpeg([exif_segment(tiff(o))])
        out[f"png-o{o}.png"] = png_with_exif(plain_png, tiff(o))
    out["jpeg-none.jpg"] = jpeg([])
    out["jpeg-o0.jpg"] = jpeg([exif_segment(tiff(0))])
    out["jpeg-o9.jpg"] = jpeg([exif_segment(tiff(9))])
    out["jpeg-le-o6.jpg"] = jpeg([exif_segment(tiff(6, order="II"))])
    out["jpeg-long-o6.jpg"] = jpeg([exif_segment(tiff(6, kind="long"))])
    out["jpeg-after-o6.jpg"] = jpeg([exif_segment(tiff(6, before=True))])
    xmp = segment(0xE1, b"http://ns.adobe.com/xap/1.0/\0<x:xmpmeta/>")
    out["jpeg-second-o6.jpg"] = jpeg([xmp, exif_segment(tiff(6))])
    out["jpeg-cut-o6.jpg"] = jpeg([exif_segment(tiff(6, cut=20))])
    out["jpeg-two-o6-o3.jpg"] = jpeg([exif_segment(tiff(6)), exif_segment(tiff(3))])
    out["webp-o6.webp"] = webp_bytes(False, tiff(6))
    out["awebp-o6.webp"] = webp_bytes(True, tiff(6))
    out["apng-o6.png"] = png_with_exif(apng_bytes(), tiff(6))
    out["apng-none.png"] = apng_bytes()
    return out


def points() -> list[list[int]]:
    """The centers of the cells of the first 64 x 64 px."""
    return [[4 + 8 * i, 4 + 8 * j] for j in range(CELLS) for i in range(CELLS)]


def image_case(name: str, names: list[str], style: str = "") -> dict:
    """A case with one `<img>` for each file; each has the id `i<N>`."""
    page = "<!DOCTYPE html><style>body{margin:0;background:#fff}img{display:block;margin:0 0 8px 0}"
    page += style + "</style>"
    measure: list[dict] = []
    for n, file in enumerate(names):
        page += f'<img id=i{n} src="{file}">'
        measure.append({"pixels": f"#i{n}", "points": points()})
    measure.append(
        {
            "js": "[...document.images].map(i => `${i.naturalWidth}x${i.naturalHeight} "
            "${i.width}x${i.height}`).join()"
        }
    )
    return {
        "name": name,
        "html": page,
        "files": {f: f"crates/paint/tests/data/exif/{f}" for f in names},
        "measure": measure,
    }


def css_case() -> dict:
    """Backgrounds, `object-fit` and `image-orientation`."""
    file = "jpeg-o6.jpg"
    boxes = [
        ("background:url(F) no-repeat", ""),
        ("background:url(F) no-repeat;background-size:contain", ""),
        ("background:url(F) no-repeat;background-size:100% 100%", ""),
        ("background:url(F) no-repeat;image-orientation:none", ""),
        ("background:url(F) no-repeat;image-orientation:from-image", ""),
        ("background:url(F) 0 0 / auto 100% no-repeat", ""),
    ]
    page = "<!DOCTYPE html><style>body{margin:0;background:#fff}div,img{margin:0 0 8px 0}"
    page += "div{width:64px;height:64px}</style>"
    measure: list[dict] = []
    n = 0
    for style, _ in boxes:
        page += f'<div id=d{n} style="{style.replace("F", file)}"></div>'
        measure.append({"pixels": f"#d{n}", "points": points()})
        n += 1
    imgs = [
        "object-fit:cover;width:64px;height:64px",
        "object-fit:contain;width:64px;height:64px",
        "image-orientation:none;width:32px;height:64px",
        "width:64px;height:32px",
        "width:32px",
        "height:32px",
    ]
    for style in imgs:
        page += f'<img id=d{n} src="{file}" style="{style}">'
        measure.append({"pixels": f"#d{n}", "points": points()})
        n += 1
    measure.append({"style": "img", "props": ["image-orientation", "width", "height"]})
    return {
        "name": "exif-css",
        "html": page,
        "files": {file: f"crates/paint/tests/data/exif/{file}"},
        "measure": measure,
    }


def script_case() -> dict:
    """`drawImage()` and the sizes that scripts read."""
    file = "jpeg-o6.jpg"
    page = (
        "<!DOCTYPE html><style>body{margin:0;background:#fff}canvas{display:block;"
        "margin:0 0 8px 0}</style>"
        "<canvas id=c0 width=64 height=64></canvas><canvas id=c1 width=64 height=64></canvas>"
        "<canvas id=c2 width=64 height=64></canvas><canvas id=c3 width=64 height=64></canvas>"
        f'<img id=src src="{file}">'
        "<script>"
        "const im = document.getElementById('src');"
        "const g = n => document.getElementById('c' + n).getContext('2d');"
        "window.sizes = [];"
        "function go() {"
        "  g(0).drawImage(im, 0, 0);"
        "  g(1).drawImage(im, 0, 0, 32, 64, 0, 0, 64, 64);"
        "  g(2).drawImage(im, 0, 0, 32, 32, 0, 0, 64, 64);"
        "  window.sizes.push(im.naturalWidth + 'x' + im.naturalHeight, "
        "im.width + 'x' + im.height);"
        "  g(3).drawImage(im, 8, 8);"
        "  window.done = true;"
        "}"
        "if (im.complete) go(); else im.onload = go;"
        "</script>"
    )
    measure: list[dict] = []
    for n in range(4):
        measure.append({"pixels": f"#c{n}", "points": points()})
    measure.append(
        {
            "js": "new Promise(r => { const t = () => window.done ? "
            "r(window.sizes.join()) : setTimeout(t, 20); t(); })"
        }
    )
    return {
        "name": "exif-script",
        "javascript": True,
        "html": page,
        "files": {file: f"crates/paint/tests/data/exif/{file}"},
        "measure": measure,
    }


def probe() -> dict:
    jpegs = [f"jpeg-o{o}.jpg" for o in range(1, 9)]
    pngs = [f"png-o{o}.png" for o in range(1, 9)]
    other = ["webp-o6.webp", "awebp-o6.webp", "apng-o6.png", "apng-none.png"]
    edges = [
        "jpeg-none.jpg",
        "jpeg-o0.jpg",
        "jpeg-o9.jpg",
        "jpeg-le-o6.jpg",
        "jpeg-long-o6.jpg",
        "jpeg-after-o6.jpg",
        "jpeg-second-o6.jpg",
        "jpeg-cut-o6.jpg",
    ]
    return {
        "viewport": [800, 600],
        "cases": [
            image_case("exif-jpeg", jpegs),
            image_case("exif-png", pngs),
            image_case("exif-other-formats", other),
            image_case("exif-jpeg-edges", edges),
            image_case("exif-jpeg-two-segments", ["jpeg-two-o6-o3.jpg"]),
            css_case(),
            script_case(),
        ],
    }


def main() -> None:
    DATA.mkdir(parents=True, exist_ok=True)
    for name, data in files().items():
        (DATA / name).write_bytes(data)
    PROBES.joinpath("exif-orientation.json").write_text(
        json.dumps(probe(), indent=1) + "\n", encoding="utf-8"
    )


if __name__ == "__main__":
    main()
