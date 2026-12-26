"""Input and window control on an X display through `ctypes`, for
`swbtools gui-latency`.

Uses `libX11.so.6` (window size) and `libXtst.so.6` (the XTEST extension:
fake pointer and button events). No Python package is needed (python-xlib
is LGPL, ADR 0003). The display must be a private X server (`Xvfb`): there
is no window manager, so a window resizes with `XMoveResizeWindow`.
"""

import contextlib
import ctypes
import ctypes.util
import re
import time
from types import TracebackType
from typing import Self


class XError(RuntimeError):
    """The X libraries or the display are not usable."""


KEY_ALIASES = {
    "ctrl": "Control_L",
    "control": "Control_L",
    "shift": "Shift_L",
    "alt": "Alt_L",
    "meta": "Super_L",
    "super": "Super_L",
}
"""The short names of the modifier keys in a key combination (`parse_keys`)."""

_KEY_NAME = re.compile(r"[A-Za-z0-9_]+")

NUM_LOCK_MASK = 1 << 4
"""The `Mod2Mask` bit of the pointer query's modifier state: the usual place of Num Lock."""


def parse_keys(text: str) -> list[str]:
    """The X key symbol names of a key combination: names joined by `+`, in the order in
    which the keys are pressed (`ctrl+shift+equal`). `ctrl`, `shift`, `alt` and `meta`
    stand for `Control_L`, `Shift_L`, `Alt_L` and `Super_L`. A name is checked against the
    display only when the key is pressed (`XDisplay.key_event`). Raises `ValueError` for an
    empty combination or a malformed name (a literal `+` is the key `plus`)."""
    names = text.split("+")
    if not text.strip() or any(_KEY_NAME.fullmatch(name) is None for name in names):
        raise ValueError(f"bad key combination {text!r}: key names joined by +")
    return [KEY_ALIASES.get(name.lower(), name) for name in names]


def _load(names: tuple[str, ...]) -> ctypes.CDLL:
    for name in names:
        with contextlib.suppress(OSError):
            return ctypes.CDLL(name)
    found = ctypes.util.find_library(names[0].removeprefix("lib").split(".")[0])
    if found:
        return ctypes.CDLL(found)
    raise XError(f"cannot load {names[0]}")


_ERROR_HANDLER = ctypes.CFUNCTYPE(ctypes.c_int, ctypes.c_void_p, ctypes.c_void_p)


_ERRORS = [0]
"""The number of X errors so far (the handler counts them)."""


def _count_error(_display: int | None, _event: int | None) -> int:
    """The error handler: counts the error. (The default handler ends the
    process.) The callers that can cause an error check the count after a
    sync."""
    _ERRORS[0] += 1
    return 0


_HANDLER = _ERROR_HANDLER(_count_error)
"""A reference to the handler for the lifetime of the module."""

_Z_PIXMAP = 2
"""The `ZPixmap` format of `XGetImage`."""

_ALL_PLANES = (1 << (8 * ctypes.sizeof(ctypes.c_ulong))) - 1
"""Xlib's `AllPlanes` (every bit of an `unsigned long`): the plane mask of `XGetImage`."""

_LSB_FIRST = 0
"""Xlib's `LSBFirst` byte order: a 32-bit pixel is blue, green, red, unused in memory."""


class _XImage(ctypes.Structure):
    """The head of Xlib's `XImage` (up to the fields that `image` reads)."""

    _fields_ = (
        ("width", ctypes.c_int),
        ("height", ctypes.c_int),
        ("xoffset", ctypes.c_int),
        ("format", ctypes.c_int),
        ("data", ctypes.c_void_p),
        ("byte_order", ctypes.c_int),
        ("bitmap_unit", ctypes.c_int),
        ("bitmap_bit_order", ctypes.c_int),
        ("bitmap_pad", ctypes.c_int),
        ("depth", ctypes.c_int),
        ("bytes_per_line", ctypes.c_int),
        ("bits_per_pixel", ctypes.c_int),
    )


class XDisplay:
    """A connection to an X display."""

    def __init__(self, display: str) -> None:
        self._x11 = _load(("libX11.so.6", "libX11.so"))
        self._xtst = _load(("libXtst.so.6", "libXtst.so"))
        x11, xtst = self._x11, self._xtst
        x11.XOpenDisplay.restype = ctypes.c_void_p
        x11.XOpenDisplay.argtypes = [ctypes.c_char_p]
        x11.XCloseDisplay.argtypes = [ctypes.c_void_p]
        x11.XDefaultRootWindow.restype = ctypes.c_ulong
        x11.XDefaultRootWindow.argtypes = [ctypes.c_void_p]
        x11.XSetErrorHandler.argtypes = [_ERROR_HANDLER]
        x11.XFlush.argtypes = [ctypes.c_void_p]
        x11.XSync.argtypes = [ctypes.c_void_p, ctypes.c_int]
        x11.XFree.argtypes = [ctypes.c_void_p]
        x11.XQueryTree.argtypes = [
            ctypes.c_void_p,
            ctypes.c_ulong,
            ctypes.POINTER(ctypes.c_ulong),
            ctypes.POINTER(ctypes.c_ulong),
            ctypes.POINTER(ctypes.POINTER(ctypes.c_ulong)),
            ctypes.POINTER(ctypes.c_uint),
        ]
        x11.XGetGeometry.argtypes = [
            ctypes.c_void_p,
            ctypes.c_ulong,
            ctypes.POINTER(ctypes.c_ulong),
            ctypes.POINTER(ctypes.c_int),
            ctypes.POINTER(ctypes.c_int),
            ctypes.POINTER(ctypes.c_uint),
            ctypes.POINTER(ctypes.c_uint),
            ctypes.POINTER(ctypes.c_uint),
            ctypes.POINTER(ctypes.c_uint),
        ]
        x11.XMoveResizeWindow.argtypes = [
            ctypes.c_void_p,
            ctypes.c_ulong,
            ctypes.c_int,
            ctypes.c_int,
            ctypes.c_uint,
            ctypes.c_uint,
        ]
        xtst.XTestFakeMotionEvent.argtypes = [
            ctypes.c_void_p,
            ctypes.c_int,
            ctypes.c_int,
            ctypes.c_int,
            ctypes.c_ulong,
        ]
        xtst.XTestFakeButtonEvent.argtypes = [
            ctypes.c_void_p,
            ctypes.c_uint,
            ctypes.c_int,
            ctypes.c_ulong,
        ]
        xtst.XTestQueryExtension.argtypes = [
            ctypes.c_void_p,
            *[ctypes.POINTER(ctypes.c_int)] * 4,
        ]
        x11.XSetErrorHandler(_HANDLER)
        handle = x11.XOpenDisplay(display.encode())
        if not handle:
            raise XError(f"cannot open the X display {display}")
        self._display: int | None = handle
        self.root = x11.XDefaultRootWindow(handle)
        numbers = [ctypes.c_int() for _ in range(4)]
        if not xtst.XTestQueryExtension(handle, *(ctypes.byref(n) for n in numbers)):
            self.close()
            raise XError(f"the X display {display} has no XTEST extension")

    def close(self) -> None:
        """Closes the connection."""
        if self._display is not None:
            self._x11.XCloseDisplay(self._display)
            self._display = None

    def __enter__(self) -> Self:
        return self

    def __exit__(
        self,
        exc_type: type[BaseException] | None,
        exc: BaseException | None,
        traceback: TracebackType | None,
    ) -> None:
        self.close()

    def _handle(self) -> int:
        if self._display is None:
            raise XError("the display is closed")
        return self._display

    def children(self) -> list[int]:
        """The windows that are children of the root window."""
        root, parent = ctypes.c_ulong(), ctypes.c_ulong()
        children = ctypes.POINTER(ctypes.c_ulong)()
        count = ctypes.c_uint()
        status = self._x11.XQueryTree(
            self._handle(),
            self.root,
            ctypes.byref(root),
            ctypes.byref(parent),
            ctypes.byref(children),
            ctypes.byref(count),
        )
        if not status:
            return []
        try:
            return [children[i] for i in range(count.value)]
        finally:
            if children:
                self._x11.XFree(children)

    def geometry(self, window: int) -> tuple[int, int, int, int] | None:
        """The position and size `(x, y, width, height)` of a window, or None
        if it does not exist."""
        root = ctypes.c_ulong()
        x, y = ctypes.c_int(), ctypes.c_int()
        width, height, border, depth = (ctypes.c_uint() for _ in range(4))
        status = self._x11.XGetGeometry(
            self._handle(),
            window,
            ctypes.byref(root),
            ctypes.byref(x),
            ctypes.byref(y),
            ctypes.byref(width),
            ctypes.byref(height),
            ctypes.byref(border),
            ctypes.byref(depth),
        )
        if not status:
            return None
        return (x.value, y.value, width.value, height.value)

    def find_window(self, min_width: int = 100) -> int | None:
        """A child of the root window that is at least `min_width` wide (the
        browser's window; the helper windows of the toolkit are small), or
        None."""
        for window in self.children():
            geometry = self.geometry(window)
            if geometry is not None and geometry[2] >= min_width:
                return window
        return None

    def wait_for_window(self, timeout_s: float) -> int:
        """Waits for the browser's window. Raises XError on timeout."""
        deadline = time.monotonic() + timeout_s
        while time.monotonic() < deadline:
            window = self.find_window()
            if window is not None:
                return window
            time.sleep(0.05)
        raise XError("the browser's window did not appear")

    def move_resize(self, window: int, x: int, y: int, width: int, height: int) -> None:
        """Places a window; there is no window manager to ask. Raises XError
        if the server reports an error (for example a window that is gone)."""
        errors = _ERRORS[0]
        self._x11.XMoveResizeWindow(self._handle(), window, x, y, width, height)
        self.sync()
        if _ERRORS[0] != errors:
            raise XError("the X server refused to move and resize the window")

    def motion(self, x: int, y: int) -> None:
        """Moves the pointer to (x, y) in root window coordinates. Sent at
        once (flushed). Raises XError if XTEST refuses the event."""
        if not self._xtst.XTestFakeMotionEvent(self._handle(), -1, x, y, 0):
            raise XError("XTEST refused a pointer motion")
        self._x11.XFlush(self._handle())

    def button(self, button: int, press: bool) -> None:
        """Presses or releases a pointer button (1 to 3; 4 is a wheel notch
        up, 5 down). Sent at once (flushed). Raises XError if XTEST refuses
        the event."""
        if not self._xtst.XTestFakeButtonEvent(self._handle(), button, 1 if press else 0, 0):
            raise XError("XTEST refused a button event")
        self._x11.XFlush(self._handle())

    def focus(self, window: int) -> None:
        """Gives a window the keyboard focus, as a window manager does (Xvfb
        has none: without it no key reaches the page)."""
        self._x11.XSetInputFocus.argtypes = [
            ctypes.c_void_p,
            ctypes.c_ulong,
            ctypes.c_int,
            ctypes.c_ulong,
        ]
        errors = _ERRORS[0]
        self._x11.XSetInputFocus(self._handle(), window, 2, 0)  # RevertToParent, CurrentTime
        self.sync()
        if _ERRORS[0] != errors:
            raise XError("the X server refused to focus the window")

    def key(self, name: str) -> None:
        """Presses and releases the key with the X key symbol `name` (`Escape`,
        `space`, `k`). The window that has the keyboard focus gets it: Xvfb has
        no window manager, so call `focus` first (without a focus no key reaches
        the page). Raises XError for an unknown name or when XTEST refuses the
        event. The release is sent even when the press fails partway, so a key
        never stays down."""
        code = self._keycode(name)
        try:
            self._send_key(code, True)
        finally:
            self._send_key(code, False)

    def key_event(self, name: str, press: bool) -> None:
        """Presses or releases the key with the X key symbol `name`: one X
        event, sent at once (flushed). A key that stays down is repeated by
        the X server. Same focus rule and errors as `key`."""
        self._send_key(self._keycode(name), press)

    def _keycode(self, name: str) -> int:
        """The key code of the X key symbol `name`; raises XError if the
        display has no such key."""
        x11 = self._x11
        x11.XStringToKeysym.restype = ctypes.c_ulong
        x11.XStringToKeysym.argtypes = [ctypes.c_char_p]
        x11.XKeysymToKeycode.restype = ctypes.c_ubyte
        x11.XKeysymToKeycode.argtypes = [ctypes.c_void_p, ctypes.c_ulong]
        symbol = x11.XStringToKeysym(name.encode())
        code = x11.XKeysymToKeycode(self._handle(), symbol) if symbol else 0
        if not code:
            raise XError(f"no key {name!r} on the X display")
        return int(code)

    def modifier_state(self) -> int:
        """The modifier and button state of the keyboard and pointer (the `mask` of
        `XQueryPointer`): the lock and modifier bits, for example `NUM_LOCK_MASK`."""
        x11 = self._x11
        x11.XQueryPointer.argtypes = [
            ctypes.c_void_p,
            ctypes.c_ulong,
            ctypes.POINTER(ctypes.c_ulong),
            ctypes.POINTER(ctypes.c_ulong),
            ctypes.POINTER(ctypes.c_int),
            ctypes.POINTER(ctypes.c_int),
            ctypes.POINTER(ctypes.c_int),
            ctypes.POINTER(ctypes.c_int),
            ctypes.POINTER(ctypes.c_uint),
        ]
        root, child = ctypes.c_ulong(), ctypes.c_ulong()
        ints = [ctypes.c_int() for _ in range(4)]
        mask = ctypes.c_uint()
        x11.XQueryPointer(
            self._handle(),
            self.root,
            ctypes.byref(root),
            ctypes.byref(child),
            *(ctypes.byref(i) for i in ints),
            ctypes.byref(mask),
        )
        return int(mask.value)

    def num_lock(self) -> bool:
        """True if Num Lock is on."""
        return bool(self.modifier_state() & NUM_LOCK_MASK)

    def set_num_lock(self, on: bool) -> None:
        """Turns Num Lock on or off: a press and release of the `Num_Lock` key when the
        state differs (the server toggles the lock). Raises XError if the state does not
        change (a keymap without a Num Lock key)."""
        if self.num_lock() == on:
            return
        self.key("Num_Lock")
        self.sync()
        if self.num_lock() != on:
            raise XError(f"Num Lock did not turn {'on' if on else 'off'}")

    def _send_key(self, code: int, press: bool) -> None:
        """Sends one press or release of the key `code` and flushes."""
        xtst = self._xtst
        xtst.XTestFakeKeyEvent.argtypes = [
            ctypes.c_void_p,
            ctypes.c_uint,
            ctypes.c_int,
            ctypes.c_ulong,
        ]
        if not xtst.XTestFakeKeyEvent(self._handle(), code, 1 if press else 0, 0):
            raise XError("XTEST refused a key event")
        self._x11.XFlush(self._handle())

    def cover(self, width: int, height: int) -> int:
        """Maps an opaque window of that size at the top left of the screen,
        above all others, and returns it. Xvfb has no window manager, so this
        is how a window gets `VisibilityNotify` `FullyObscured` (winit reports
        it as `Occluded`)."""
        x11 = self._x11
        x11.XCreateSimpleWindow.restype = ctypes.c_ulong
        x11.XCreateSimpleWindow.argtypes = [
            ctypes.c_void_p,
            ctypes.c_ulong,
            ctypes.c_int,
            ctypes.c_int,
            ctypes.c_uint,
            ctypes.c_uint,
            ctypes.c_uint,
            ctypes.c_ulong,
            ctypes.c_ulong,
        ]
        x11.XMapRaised.argtypes = [ctypes.c_void_p, ctypes.c_ulong]
        window = x11.XCreateSimpleWindow(
            self._handle(), self.root, 0, 0, width, height, 0, 0, 0x202020
        )
        x11.XMapRaised(self._handle(), window)
        self.sync()
        return int(window)

    def unmap(self, window: int) -> None:
        """Unmaps a window (it stays, not visible)."""
        self._x11.XUnmapWindow.argtypes = [ctypes.c_void_p, ctypes.c_ulong]
        self._x11.XUnmapWindow(self._handle(), window)
        self.sync()

    def image(self, window: int, x: int, y: int, width: int, height: int) -> bytes:
        """The pixels of a rectangle of a window as `height` rows of `width`
        pixels, 4 bytes each (blue, green, red, unused: a 24-bit screen of
        32 bits a pixel). Raises XError if the server refuses or the screen
        has another pixel format."""
        x11 = self._x11
        x11.XGetImage.restype = ctypes.POINTER(_XImage)
        x11.XGetImage.argtypes = [
            ctypes.c_void_p,
            ctypes.c_ulong,
            ctypes.c_int,
            ctypes.c_int,
            ctypes.c_uint,
            ctypes.c_uint,
            ctypes.c_ulong,
            ctypes.c_int,
        ]
        x11.XDestroyImage.argtypes = [ctypes.POINTER(_XImage)]
        errors = _ERRORS[0]
        found = x11.XGetImage(self._handle(), window, x, y, width, height, _ALL_PLANES, _Z_PIXMAP)
        self.sync()
        if not found or _ERRORS[0] != errors:
            raise XError("the X server refused to give the window's pixels")
        try:
            picture = found.contents
            if (
                picture.bits_per_pixel != 32
                or picture.bytes_per_line != width * 4
                or picture.byte_order != _LSB_FIRST
            ):
                raise XError(
                    f"unexpected pixel format: {picture.bits_per_pixel} bits, "
                    f"{picture.bytes_per_line} bytes a row, byte order {picture.byte_order}"
                )
            return ctypes.string_at(picture.data, width * height * 4)
        finally:
            x11.XDestroyImage(found)

    def sync(self) -> None:
        """Waits until the server handled all requests."""
        self._x11.XSync(self._handle(), 0)
