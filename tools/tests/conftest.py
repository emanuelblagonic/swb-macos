"""Shared test fixtures."""

import asyncio
import socket
import struct
import time
from pathlib import Path

import numpy as np
import pytest
from playwright.async_api import async_playwright

from swbtools import leftovers


def write_wav(path: Path, samples: np.ndarray, rate: int = 48000, size: int | None = None) -> None:
    """A 32-bit float WAV file of `samples` (frames by channels, stereo: 8 bytes a frame).
    `size` overrides the size of the data chunk (a recording that did not finish)."""
    data = samples.astype("<f4").tobytes()
    fmt = struct.pack("<HHIIHH", 3, samples.shape[1], rate, rate * 8, 8, 32)
    header = b"WAVEfmt " + struct.pack("<I", 16) + fmt + b"data"
    header += struct.pack("<I", len(data) if size is None else size)
    path.write_bytes(b"RIFF" + struct.pack("<I", 4 + len(header) - 4 + len(data)) + header + data)


def read_response(
    port: int, request: bytes = b"GET /x HTTP/1.1\r\n\r\n", timeout: float = 10
) -> tuple[bytes, float]:
    """Connects to 127.0.0.1, sends the request, reads to the close (a response without a
    length). Returns the bytes and the time."""
    start = time.monotonic()
    with socket.create_connection(("127.0.0.1", port), timeout=timeout) as sock:
        sock.sendall(request)
        data = b""
        while chunk := sock.recv(65536):
            data += chunk
    return data, time.monotonic() - start


async def _launch_chromium() -> None:
    leftovers.guard()
    async with async_playwright() as playwright:
        browser = await playwright.chromium.launch()
        await browser.close()


def pytest_collection_modifyitems(items: list[pytest.Item]) -> None:
    """The tests that need `Xvfb` run a real window in real time: with `-n` they stay in one
    worker, one after another."""
    for item in items:
        reasons = [mark.kwargs.get("reason", "") for mark in item.iter_markers("skipif")]
        if any("Xvfb" in reason for reason in reasons):
            item.add_marker(pytest.mark.xdist_group("window"))


@pytest.fixture(scope="session")
def chromium() -> None:
    """Skips the test if Playwright's Chromium cannot start."""
    try:
        asyncio.run(_launch_chromium())
    except Exception as error:
        pytest.skip(f"Chromium is not available: {error}")
