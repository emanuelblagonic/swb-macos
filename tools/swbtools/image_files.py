"""Byte builders for the image files of the tests: PNG chunks and JPEG segments.

Shared by `make_animated_cases.py` (through `animated_files`), `make_exif_cases.py` and the
hostile cases of the Exif data. PNG: <https://www.w3.org/TR/png-3/#5Chunk-layout>; JPEG
segments: ITU-T T.81 annex B.
"""

import struct
import zlib

PNG_HEADER_END = 8 + 12 + 13
"""The offset after the signature and the `IHDR` chunk of a PNG file."""


def png_chunk(kind: bytes, data: bytes) -> bytes:
    """A PNG chunk: length, type, data and CRC."""
    crc = zlib.crc32(kind + data)
    return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", crc)


def jpeg_segment(marker: int, payload: bytes) -> bytes:
    """A JPEG segment with a marker (the byte after `0xFF`) and its length field."""
    return b"\xff" + bytes([marker]) + struct.pack(">H", len(payload) + 2) + payload


def jpeg_with_segments(data: bytes, segments: list[bytes]) -> bytes:
    """The JPEG file `data` with `segments` after the start of image marker."""
    return data[:2] + b"".join(segments) + data[2:]
