"""Fixture directories: `manifest.json` and `files/`.

The format specification is the module documentation of
`crates/net/src/fixture/mod.rs`. This module writes byte-identical files:
the same entry order, the same JSON formatting and the same body file names.
"""

import gzip
import hashlib
import io
import json
import os
import re
import zlib
from collections import Counter
from collections.abc import Iterable
from dataclasses import dataclass, replace
from pathlib import Path
from typing import Any, Self

from swbtools.mime import extract_essence

MANIFEST_FILE = "manifest.json"
META_FILE = "fixture.json"
REPLAY_PATTERNS_KEY = "replay_patterns"
BODY_IGNORE_KEY = "request_body_ignore"
FILES_DIR = "files"
MANIFEST_VERSION = 1
STORED_HEADERS = ("content-type", "location")

# Content type essence to body file extension. Same table as
# `crates/net/src/file_types.rs`. Order matters: for a MIME type with two
# extensions, the first one wins.
_EXTENSIONS: tuple[tuple[str, str], ...] = (
    ("html", "text/html"),
    ("htm", "text/html"),
    ("xhtml", "application/xhtml+xml"),
    ("css", "text/css"),
    ("js", "text/javascript"),
    ("mjs", "text/javascript"),
    ("json", "application/json"),
    ("txt", "text/plain"),
    ("png", "image/png"),
    ("jpg", "image/jpeg"),
    ("jpeg", "image/jpeg"),
    ("gif", "image/gif"),
    ("webp", "image/webp"),
    ("svg", "image/svg+xml"),
    ("ico", "image/x-icon"),
    ("bmp", "image/bmp"),
    ("avif", "image/avif"),
    ("woff", "font/woff"),
    ("woff2", "font/woff2"),
    ("ttf", "font/ttf"),
    ("otf", "font/otf"),
)
_ALIASES: dict[str, str] = {
    "application/javascript": "js",
    "application/x-javascript": "js",
    "image/vnd.microsoft.icon": "ico",
    "application/font-woff": "woff",
    "application/x-font-woff": "woff",
    "application/font-woff2": "woff2",
    "application/x-font-ttf": "ttf",
    "application/x-font-otf": "otf",
}


def extension_for_essence(essence: str | None) -> str:
    """Returns the body file extension for a content type essence."""
    if essence is None:
        return "bin"
    for extension, mime in _EXTENSIONS:
        if mime == essence:
            return extension
    return _ALIASES.get(essence, "bin")


@dataclass(frozen=True)
class Entry:
    """One manifest entry. The field order is the order in the file."""

    method: str
    url: str
    status: int
    headers: tuple[tuple[str, str], ...]
    body: str
    request_body: str = ""
    """The hash of the request body (`request_body_hash`), or "" (the entry
    matches any body)."""

    @property
    def key(self) -> tuple[str, str, str]:
        """The sort key and identity of the entry: (url, method, request body
        hash). An entry without a hash sorts first."""
        return (self.url, self.method, self.request_body)

    def to_json(self) -> dict[str, object]:
        """The entry as a JSON object, fields in file order."""
        data: dict[str, object] = {
            "method": self.method,
            "url": self.url,
            "status": self.status,
            "headers": [list(pair) for pair in self.headers],
            "body": self.body,
        }
        if self.request_body:
            data["request_body"] = self.request_body
        return data

    @staticmethod
    def from_json(data: dict[str, Any]) -> "Entry":
        """Reads an entry object of the manifest. Ignores unknown fields. A
        `request_body` that is not null or 16 lowercase hex digits is an
        error (as in the Rust reader)."""
        headers, status = data["headers"], data["status"]
        if not isinstance(headers, list) or not isinstance(status, int):
            raise ValueError(f"invalid entry {data!r}")
        request_body = data.get("request_body")
        if request_body is not None and not (
            isinstance(request_body, str) and REQUEST_BODY_HASH.fullmatch(request_body)
        ):
            raise ValueError(f"invalid request_body in entry {data!r}")
        return Entry(
            method=str(data["method"]),
            url=str(data["url"]),
            status=status,
            headers=tuple((str(name), str(value)) for name, value in headers),
            body=str(data["body"]),
            request_body=request_body or "",
        )


REQUEST_BODY_HASH = re.compile(r"[0-9a-f]{16}")
"""A valid `request_body` value."""


def request_body_hash(body: bytes) -> str:
    """The `request_body` value for a request body: the first 16 hex digits
    of its SHA-256 hash."""
    return hashlib.sha256(body).hexdigest()[:16]


@dataclass(frozen=True)
class BodyIgnore:
    """A rule of `fixture.json` (`request_body_ignore`) for requests whose
    body holds a value that changes with every visit (a time stamp): the
    request body hash of the requests whose URL matches `url` (`re.search`)
    is the hash of the body without the JSON members named in `keys`, at any
    depth. A gzip body is decompressed first. A body that is not JSON (after
    that) keeps its plain hash. swb's replay applies the same rule
    (`crates/net/src/fixture/body_hash.rs`); the vectors in
    `crates/net/testdata/body_ignore_vectors.json` test both."""

    url: re.Pattern[str]
    keys: frozenset[str]

    @classmethod
    def of(cls, url: str, keys: Iterable[str]) -> Self:
        """The rule for the URL pattern `url` and the member names `keys`."""
        return cls(re.compile(url), frozenset(keys))

    def normalize(self, body: bytes) -> bytes | None:
        """The canonical body without the ignored members, or None if the
        body is not JSON: also a corrupt or truncated gzip body, a body (plain
        or decompressed) of more than `MAX_DECOMPRESSED` bytes, text that is
        not UTF-8, containers nested more than `MAX_DEPTH` deep and an
        integer of more than 4300 digits."""
        try:
            if body[:2] == b"\x1f\x8b":
                with gzip.GzipFile(fileobj=io.BytesIO(body)) as unpacked:
                    body = unpacked.read(MAX_DECOMPRESSED + 1)
            if len(body) > MAX_DECOMPRESSED:
                return None
            data = json.loads(body.decode("utf-8-sig"))
            return json.dumps(_without(data, self.keys), sort_keys=True).encode("utf-8")
        except (OSError, EOFError, ValueError, zlib.error, RecursionError):
            return None


MAX_DECOMPRESSED = 16 << 20
"""The largest decompressed gzip body that a rule reads (a gzip bomb keeps
its plain hash). The same value as in swb's replay."""

MAX_DEPTH = 512
"""The deepest nesting of arrays and objects that a rule reads."""


def _without(data: Any, keys: frozenset[str], depth: int = 0) -> Any:
    if isinstance(data, (dict, list)) and depth >= MAX_DEPTH:
        raise ValueError("nested too deeply")
    if isinstance(data, dict):
        return {k: _without(v, keys, depth + 1) for k, v in data.items() if k not in keys}
    if isinstance(data, list):
        return [_without(v, keys, depth + 1) for v in data]
    return data


def body_ignore_of(data: object, source: Path) -> tuple[tuple[str, tuple[str, ...]], ...]:
    """The `request_body_ignore` rules of the parsed `fixture.json` from
    `source`: `[{"url": REGEX, "keys": [NAME, ...]}, ...]` as pairs (empty if
    the key is missing)."""
    rules = data.get(BODY_IGNORE_KEY, []) if isinstance(data, dict) else []
    if not isinstance(rules, list) or not all(
        isinstance(r, dict)
        and isinstance(r.get("url"), str)
        and isinstance(r.get("keys"), list)
        and all(isinstance(k, str) for k in r["keys"])
        for r in rules
    ):
        raise ValueError(f"{source}: {BODY_IGNORE_KEY} must be a list of {{url, keys}}")
    return tuple((r["url"], tuple(r["keys"])) for r in rules)


def _read_meta(fixture: Path) -> tuple[object, Path] | None:
    """The parsed `fixture.json` of the fixture and its path (None if the
    file is missing). A file that is not JSON is an error."""
    path = fixture / META_FILE
    try:
        return json.loads(path.read_text(encoding="utf-8")), path
    except FileNotFoundError:
        return None
    except json.JSONDecodeError as error:
        raise ValueError(f"{path}: {error}") from error


def read_body_ignore(fixture: Path) -> tuple[tuple[str, tuple[str, ...]], ...]:
    """Reads the `request_body_ignore` rules of `fixture.json` (empty if the
    file or the key is missing)."""
    meta = _read_meta(fixture)
    return () if meta is None else body_ignore_of(*meta)


def entry_url(url: str) -> str:
    """Returns the `url` value of an entry: the request URL without the
    fragment. The URL must already be serialized (browsers give serialized
    URLs)."""
    return url.split("#", 1)[0]


def stored_headers(headers: Iterable[tuple[str, str]]) -> tuple[tuple[str, str], ...]:
    """Selects the headers that writers store, in the order of
    `STORED_HEADERS`, with lowercase names."""
    pairs = [(name.lower(), value) for name, value in headers]
    return tuple(
        (stored, value) for stored in STORED_HEADERS for name, value in pairs if name == stored
    )


def body_file_name(body: bytes, content_types: Iterable[str]) -> str:
    """Returns the body file name: 16 hex digits of the SHA-256 hash and an
    extension from the `Content-Type` header values."""
    digest = hashlib.sha256(body).hexdigest()[:16]
    return f"{digest}.{extension_for_essence(extract_essence(content_types))}"


def format_manifest(entries: Iterable[Entry]) -> str:
    """Returns the manifest file content, with entries sorted by (url,
    method, request body hash). A group of one entry (the same URL and
    method) is written without its request body hash."""
    ordered = sorted(entries, key=lambda entry: entry.key)
    sizes = Counter((entry.url, entry.method) for entry in ordered)
    ordered = [
        replace(entry, request_body="") if sizes[(entry.url, entry.method)] == 1 else entry
        for entry in ordered
    ]
    manifest = {"version": MANIFEST_VERSION, "entries": [entry.to_json() for entry in ordered]}
    return json.dumps(manifest, indent=2, ensure_ascii=False) + "\n"


def parse_manifest(text: str) -> list[Entry]:
    """Parses a manifest file. Rejects unknown versions."""
    data = json.loads(text)
    if data.get("version") != MANIFEST_VERSION:
        raise ValueError(
            f"manifest version {data.get('version')!r} is not supported "
            f"(expected {MANIFEST_VERSION})"
        )
    return [Entry.from_json(entry) for entry in data["entries"]]


def read_manifest(fixture: Path) -> list[Entry]:
    """Reads `manifest.json` in the fixture directory."""
    return parse_manifest((fixture / MANIFEST_FILE).read_text(encoding="utf-8"))


def replay_patterns_of(data: object, source: Path) -> tuple[str, ...]:
    """The `replay_patterns` of the parsed `fixture.json` from `source`
    (empty if the key is missing). See `Fixture.lookup`."""
    patterns = data.get(REPLAY_PATTERNS_KEY, []) if isinstance(data, dict) else []
    if not isinstance(patterns, list) or not all(isinstance(p, str) for p in patterns):
        raise ValueError(f"{source}: {REPLAY_PATTERNS_KEY} must be a list of strings")
    return tuple(patterns)


def read_replay_patterns(fixture: Path) -> tuple[str, ...]:
    """Reads the `replay_patterns` of `fixture.json` (empty if the file or
    the key is missing). A file that is not JSON is an error."""
    meta = _read_meta(fixture)
    return () if meta is None else replay_patterns_of(*meta)


def natural_key(url: str) -> tuple[tuple[int, int, str], ...]:
    """A sort key that orders the digit runs of a URL by value: `/d/9/` is
    before `/d/12/`."""
    parts = re.split(r"(\d+)", url)
    return tuple((1, int(part), "") if part.isdigit() else (0, 0, part) for part in parts)


def pattern_regex(pattern: str) -> re.Pattern[str]:
    """Compiles a replay pattern: a URL in which `*` matches one path
    segment (one or more characters other than `/`, `?` and `#`). The rest
    is literal and the whole URL must match."""
    parts = (re.escape(part) for part in pattern.split("*"))
    return re.compile("[^/?#]+".join(parts))


def write_atomic(path: Path, data: bytes) -> None:
    """Writes a temporary file next to `path`, then renames it to `path`."""
    temporary = path.with_name(f".{path.name}.{os.getpid()}.tmp")
    try:
        temporary.write_bytes(data)
        temporary.replace(path)
    finally:
        temporary.unlink(missing_ok=True)


def body_path(fixture: Path, body: str) -> Path:
    """Resolves the `body` value of an entry. Rejects absolute paths and `..`."""
    parts = body.split("/")
    if not body or body.startswith("/") or any(part in ("", ".", "..") for part in parts):
        raise ValueError(f"invalid body path {body!r}")
    return fixture.joinpath(*parts)


class Fixture:
    """A fixture directory: the entries in memory, the bodies on disk.

    `record` adds or replaces an entry and writes the body file. `save`
    writes the manifest. The manifest is read on creation if it exists, so
    new entries merge into it, as with swb's `RecordingFetcher`.
    """

    def __init__(self, path: Path) -> None:
        self.path = path
        self.entries: dict[tuple[str, str, str], Entry] = {}
        self.replay_patterns = tuple(
            (pattern, pattern_regex(pattern)) for pattern in read_replay_patterns(path)
        )
        self.body_ignore = [BodyIgnore.of(url, keys) for url, keys in read_body_ignore(path)]
        if (path / MANIFEST_FILE).exists():
            for entry in read_manifest(path):
                self.entries.setdefault(entry.key, entry)

    def body_hash(self, url: str, body: bytes) -> str:
        """The `request_body` value of a request body: the plain hash, or,
        if a `request_body_ignore` rule matches the URL and the body is JSON,
        the hash of the body without the ignored members."""
        for rule in self.body_ignore:
            if rule.url.search(url):
                normalized = rule.normalize(body)
                if normalized is not None:
                    return request_body_hash(normalized)
        return request_body_hash(body)

    def get(self, url: str, method: str = "GET", request_body: bytes | None = None) -> Entry | None:
        """Returns the entry for a request (the fragment is ignored). An
        entry with a request body hash matches only a request with that
        body and comes first; an entry without one matches any body."""
        url, method = entry_url(url), method.upper()
        if request_body:
            hashed = self.entries.get((url, method, self.body_hash(url, request_body)))
            if hashed is not None:
                return hashed
        return self.entries.get((url, method, ""))

    def lookup(
        self, url: str, method: str = "GET", request_body: bytes | None = None
    ) -> Entry | None:
        """Returns the entry that replay serves for a request: the entry of
        the URL (`get`) or, if there is none, the entry of a recorded URL that
        matches the same replay pattern as the request URL (the pattern's
        `*` is one path segment; of several entries the one with the
        greatest URL, comparing the numbers in it as numbers, and of the
        entries of that URL the one with the request body hash). It is for
        pages that request a URL with a segment that changes with time. The
        rule is in `fixture.json`:
        `"replay_patterns": ["https://example.test/static/*/app.js"]`."""
        exact = self.get(url, method, request_body)
        if exact is not None or not self.replay_patterns:
            return exact
        wanted = entry_url(url)
        method = method.upper()
        wanted_hash = self.body_hash(wanted, request_body) if request_body else ""
        for _, regex in self.replay_patterns:
            if not regex.fullmatch(wanted):
                continue
            matching = [
                entry
                for entry in self.entries.values()
                if entry.method == method
                and regex.fullmatch(entry.url)
                and entry.request_body in ("", wanted_hash)
            ]
            if matching:
                return max(
                    matching, key=lambda entry: (natural_key(entry.url), entry.request_body != "")
                )
        return None

    def read_body(self, entry: Entry) -> bytes:
        """Returns the body of an entry."""
        return body_path(self.path, entry.body).read_bytes()

    def record(
        self,
        method: str,
        url: str,
        status: int,
        headers: Iterable[tuple[str, str]],
        body: bytes,
        request_body: bytes | None = None,
    ) -> Entry:
        """Stores a response. Writes the body file if it does not exist. A
        request with a body that is not empty (`request_body`) gets its hash
        in the entry; the entry replaces only the entry with the same URL,
        method and hash. `save` writes the hash only if the URL and method
        have several entries."""
        headers = list(headers)
        content_types = [value for name, value in headers if name.lower() == "content-type"]
        file_name = body_file_name(body, content_types)
        files = self.path / FILES_DIR
        files.mkdir(parents=True, exist_ok=True)
        file_path = files / file_name
        if not file_path.exists():
            write_atomic(file_path, body)
        entry = Entry(
            method=method.upper(),
            url=entry_url(url),
            status=status,
            headers=stored_headers(headers),
            body=f"{FILES_DIR}/{file_name}",
            request_body=self.body_hash(entry_url(url), request_body) if request_body else "",
        )
        self.entries[entry.key] = entry
        return entry

    def save(self) -> None:
        """Writes `manifest.json` atomically."""
        self.path.mkdir(parents=True, exist_ok=True)
        write_atomic(
            self.path / MANIFEST_FILE, format_manifest(self.entries.values()).encode("utf-8")
        )

    def unused_files(self) -> list[Path]:
        """Returns the files in `files/` that no entry refers to."""
        used = {body_path(self.path, entry.body) for entry in self.entries.values()}
        files = self.path / FILES_DIR
        if not files.is_dir():
            return []
        return sorted(path for path in files.iterdir() if path.is_file() and path not in used)
