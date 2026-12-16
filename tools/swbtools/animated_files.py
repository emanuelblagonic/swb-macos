"""Writes animated GIF, APNG and WebP files for the tests of swb's animated images (ADR 0056).

The writers give full control of what an encoder hides: the frame rectangles, the disposal
and blend methods, the delays, the loop counts, and files that are cut or damaged. They
write small images with exact colors, so that the frame that a decoder shows is visible in a
few pixels. See docs/testing.md, "Animated images (M20 step 4b)".

GIF89a: <https://www.w3.org/Graphics/GIF/spec-gif89a.txt>. APNG:
<https://wiki.mozilla.org/APNG_Specification>. WebP container:
<https://developers.google.com/speed/webp/docs/riff_container>.
"""

import io
import struct
import zlib
from dataclasses import dataclass

from PIL import Image

RGBA = tuple[int, int, int, int]


# ---------------------------------------------------------------------------------------
# GIF


@dataclass
class GifFrame:
    """A frame of a GIF: its rectangle on the logical screen, its palette indexes (row by
    row), its delay in hundredths of a second, its disposal method (0 to 7) and its
    transparent index."""

    x: int
    y: int
    width: int
    height: int
    indexes: bytes
    delay: int = 10
    disposal: int = 0
    transparent: int | None = None
    palette: list[tuple[int, int, int]] | None = None
    """A local color table (a global one is used without it)."""
    graphic_control: bool = True
    """Write the graphic control extension (a frame without one has delay 0)."""
    interlaced: bool = False


def _lzw(indexes: bytes, min_code_size: int) -> bytes:
    """The GIF variant of LZW (variable code width up to 12 bits, clear and end codes)."""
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

    table: dict[bytes, int] = {bytes([i]): i for i in range(clear)}
    width = min_code_size + 1
    next_code = end + 1
    put(clear, width)
    current = b""
    for value in indexes:
        candidate = current + bytes([value])
        if candidate in table:
            current = candidate
            continue
        put(table[current], width)
        table[candidate] = next_code
        next_code += 1
        if next_code > (1 << width) and width < 12:
            width += 1
        if next_code >= 4096:
            put(clear, width)
            table = {bytes([i]): i for i in range(clear)}
            width = min_code_size + 1
            next_code = end + 1
        current = bytes([value])
    if current:
        put(table[current], width)
    put(end, width)
    if nbits:
        out.append(bits & 0xFF)
    return bytes(out)


def _sub_blocks(data: bytes) -> bytes:
    out = bytearray()
    for i in range(0, len(data), 255):
        chunk = data[i : i + 255]
        out.append(len(chunk))
        out += chunk
    out.append(0)
    return bytes(out)


def _table(colors: list[tuple[int, int, int]]) -> tuple[bytes, int]:
    """A color table padded to a power of two, and its size field."""
    size_field = 0
    while (2 << size_field) < max(len(colors), 2):
        size_field += 1
    padded = list(colors) + [(0, 0, 0)] * ((2 << size_field) - len(colors))
    return b"".join(bytes(c) for c in padded), size_field


def _interlace(indexes: bytes, width: int, height: int) -> bytes:
    rows = [indexes[y * width : (y + 1) * width] for y in range(height)]
    order = [*range(0, height, 8), *range(4, height, 8), *range(2, height, 4), *range(1, height, 2)]
    return b"".join(rows[y] for y in order)


def gif(
    width: int,
    height: int,
    frames: list[GifFrame],
    palette: list[tuple[int, int, int]] | None,
    loop: int | None = 0,
    background: int = 0,
    version: bytes = b"GIF89a",
) -> bytes:
    """A GIF file. `loop` is the count of the NETSCAPE2.0 extension (0: for ever; `None`: no
    extension). `palette` is the global color table (`None`: none)."""
    out = bytearray(version)
    flags = 0x70
    table = b""
    if palette is not None:
        table, size_field = _table(palette)
        flags |= 0x80 | size_field
    out += struct.pack("<HHBBB", width, height, flags, background, 0)
    out += table
    if loop is not None:
        out += b"\x21\xff\x0bNETSCAPE2.0\x03\x01" + struct.pack("<H", loop) + b"\x00"
    for f in frames:
        if f.graphic_control:
            packed = f.disposal << 2 | (1 if f.transparent is not None else 0)
            out += b"\x21\xf9\x04" + struct.pack("<BHB", packed, f.delay, f.transparent or 0)
            out += b"\x00"
        colors = f.palette or palette or [(0, 0, 0), (255, 255, 255)]
        local, local_field = _table(colors)
        iflags = (0x80 | local_field) if f.palette else 0
        if f.interlaced:
            iflags |= 0x40
        out += b"\x2c" + struct.pack("<HHHHB", f.x, f.y, f.width, f.height, iflags)
        if f.palette:
            out += local
        data = f.indexes
        if f.interlaced:
            data = _interlace(data, f.width, f.height)
        min_code = max(2, (len(colors) - 1).bit_length())
        out += bytes([min_code]) + _sub_blocks(_lzw(data, min_code))
    out += b"\x3b"
    return bytes(out)


def solid(width: int, height: int, index: int) -> bytes:
    """Palette indexes of one color."""
    return bytes([index]) * (width * height)


# ---------------------------------------------------------------------------------------
# PNG and APNG


def png_chunk(kind: bytes, data: bytes) -> bytes:
    """A PNG chunk: length, type, data and CRC."""
    crc = zlib.crc32(kind + data)
    return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", crc)


def _scanlines(width: int, height: int, pixels: list[RGBA]) -> bytes:
    raw = bytearray()
    for y in range(height):
        raw.append(0)
        for x in range(width):
            raw += bytes(pixels[y * width + x])
    return zlib.compress(bytes(raw))


@dataclass
class ApngFrame:
    """A frame of an APNG: its rectangle, its pixels (RGBA, row by row), its delay as a
    fraction, and the methods `dispose` (0 none, 1 background, 2 previous) and `blend` (0
    source, 1 over)."""

    x: int
    y: int
    width: int
    height: int
    pixels: list[RGBA]
    delay: tuple[int, int] = (1, 10)
    dispose: int = 0
    blend: int = 0


def apng(
    width: int,
    height: int,
    frames: list[ApngFrame],
    plays: int = 0,
    default_image: list[RGBA] | None = None,
) -> bytes:
    """An APNG file (8-bit RGBA). Without `default_image` the first frame is the default
    image (it must then cover the canvas); with one, the default image is not part of the
    animation."""
    out = bytearray(b"\x89PNG\r\n\x1a\n")
    out += png_chunk(b"IHDR", struct.pack(">IIBBBBB", width, height, 8, 6, 0, 0, 0))
    out += png_chunk(b"acTL", struct.pack(">II", len(frames), plays))
    seq = 0
    first = default_image is None
    if default_image is not None:
        out += png_chunk(b"IDAT", _scanlines(width, height, default_image))
    for i, f in enumerate(frames):
        out += png_chunk(
            b"fcTL",
            struct.pack(
                ">IIIIIHHBB",
                seq,
                f.width,
                f.height,
                f.x,
                f.y,
                f.delay[0],
                f.delay[1],
                f.dispose,
                f.blend,
            ),
        )
        seq += 1
        data = _scanlines(f.width, f.height, f.pixels)
        if i == 0 and first:
            out += png_chunk(b"IDAT", data)
        else:
            out += png_chunk(b"fdAT", struct.pack(">I", seq) + data)
            seq += 1
    out += png_chunk(b"IEND", b"")
    return bytes(out)


def png(width: int, height: int, pixels: list[RGBA]) -> bytes:
    """A still PNG."""
    out = bytearray(b"\x89PNG\r\n\x1a\n")
    out += png_chunk(b"IHDR", struct.pack(">IIBBBBB", width, height, 8, 6, 0, 0, 0))
    out += png_chunk(b"IDAT", _scanlines(width, height, pixels))
    out += png_chunk(b"IEND", b"")
    return bytes(out)


# ---------------------------------------------------------------------------------------
# WebP


@dataclass
class WebpFrame:
    """A frame of an animated WebP: the rectangle (even offsets), the pixels (RGBA, row by
    row), the duration in ms, and the methods (`dispose` 1: background, `blend` False: do
    not blend)."""

    x: int
    y: int
    width: int
    height: int
    pixels: list[RGBA]
    duration: int = 100
    dispose: int = 0
    blend: bool = True
    lossy: bool = False


def _riff_chunk(kind: bytes, data: bytes) -> bytes:
    pad = b"\x00" if len(data) % 2 else b""
    return kind + struct.pack("<I", len(data)) + data + pad


def _webp_payload(f: WebpFrame) -> bytes:
    """The `VP8L` (or `VP8 ` and `ALPH`) chunks of a frame, as libwebp encodes them."""
    image = Image.new("RGBA", (f.width, f.height))
    image.putdata(f.pixels)
    buffer = io.BytesIO()
    image.save(buffer, "WEBP", lossless=not f.lossy, quality=90 if f.lossy else 100, method=0)
    data = buffer.getvalue()
    pos = 12
    chunks = bytearray()
    while pos + 8 <= len(data):
        kind = data[pos : pos + 4]
        size = struct.unpack("<I", data[pos + 4 : pos + 8])[0]
        body = data[pos + 8 : pos + 8 + size]
        if kind in (b"VP8L", b"VP8 ", b"ALPH"):
            chunks += _riff_chunk(kind, body)
        pos += 8 + size + (size & 1)
    return bytes(chunks)


def webp(
    width: int,
    height: int,
    frames: list[WebpFrame],
    loops: int = 0,
    background: RGBA = (0, 0, 0, 0),
    animated: bool = True,
) -> bytes:
    """An animated WebP file (`VP8X`, `ANIM`, one `ANMF` per frame)."""
    flags = 0x10 | 0x02 if animated else 0x10
    vp8x = struct.pack("<B3x", flags) + (width - 1).to_bytes(3, "little")
    vp8x += (height - 1).to_bytes(3, "little")
    body = bytearray(b"WEBP")
    body += _riff_chunk(b"VP8X", vp8x)
    r, g, b, a = background
    body += _riff_chunk(b"ANIM", bytes([b, g, r, a]) + struct.pack("<H", loops))
    for f in frames:
        header = (f.x // 2).to_bytes(3, "little") + (f.y // 2).to_bytes(3, "little")
        header += (f.width - 1).to_bytes(3, "little") + (f.height - 1).to_bytes(3, "little")
        header += f.duration.to_bytes(3, "little")
        header += bytes([(0 if f.blend else 2) | (1 if f.dispose else 0)])
        body += _riff_chunk(b"ANMF", header + _webp_payload(f))
    return b"RIFF" + struct.pack("<I", len(body)) + bytes(body)
