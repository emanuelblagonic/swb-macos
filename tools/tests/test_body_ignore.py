"""`request_body_ignore` of `fixture.json`: a request body hash that leaves out
the JSON members with a time stamp (YouTube's `adSignalsInfo`), for gzip and
plain bodies; the rule comes from `fixture.json` and from `write_meta`."""

import gzip
import json
import re
from pathlib import Path

import pytest

from swbtools import cli
from swbtools.manifest import MAX_DECOMPRESSED, BodyIgnore, Fixture, request_body_hash
from swbtools.pages import FixtureMeta, read_meta, write_meta

URL = "https://www.example.test/q/v1/next?x=1"


def body(dt: str, token: str = "a") -> bytes:
    data = {"context": {"adSignalsInfo": {"params": [{"key": "dt", "value": dt}]}}, "token": token}
    return json.dumps(data).encode()


def fixture_with_rule(tmp_path: Path) -> Fixture:
    write_meta(
        tmp_path,
        FixtureMeta(
            "https://a.test/",
            "2026-12-09T00:00:00Z",
            (1280, 800),
            "148",
            True,
            body_ignore=((r"example\.test/q/", ("adSignalsInfo",)),),
        ),
    )
    return Fixture(tmp_path)


def test_the_rule_round_trips_through_fixture_json(tmp_path):
    fixture_with_rule(tmp_path)
    assert read_meta(tmp_path).body_ignore == ((r"example\.test/q/", ("adSignalsInfo",)),)


@pytest.mark.parametrize("pack", [lambda b: b, gzip.compress])
def test_a_changed_time_stamp_finds_the_same_entry(tmp_path, pack):
    fixture = fixture_with_rule(tmp_path)
    fixture.record("POST", URL, 200, [], b"first", pack(body("100", "a")))
    fixture.record("POST", URL, 200, [], b"second", pack(body("100", "b")))
    found = fixture.lookup(URL, "POST", pack(body("999", "b")))
    assert found is not None
    assert fixture.read_body(found) == b"second"
    assert fixture.lookup(URL, "POST", pack(body("999", "c"))) is None


def test_other_urls_and_other_bodies_keep_the_plain_hash(tmp_path):
    fixture = fixture_with_rule(tmp_path)
    other = "https://other.test/q"
    assert fixture.body_hash(other, body("1")) == request_body_hash(body("1"))
    assert fixture.body_hash(URL, b"not json") == request_body_hash(b"not json")
    assert fixture.body_hash(URL, body("1")) == fixture.body_hash(URL, body("2"))


@pytest.mark.parametrize(
    "raw",
    [
        b"\x1f\x8b\x08\x00" + b"\xff" * 30,  # gzip magic, corrupt data
        gzip.compress(body("1"))[:-12],  # truncated gzip
        b"[" * 100_000 + b"]" * 100_000,  # deeper than the recursion limit
    ],
    # The gzip data holds the time, and all workers must give a test the same name.
    ids=["corrupt gzip", "truncated gzip", "too deep"],
)
def test_a_body_that_does_not_parse_keeps_the_plain_hash(tmp_path, raw):
    fixture = fixture_with_rule(tmp_path)
    assert fixture.body_hash(URL, raw) == request_body_hash(raw)


def test_a_rule_whose_keys_are_missing_hashes_the_canonical_body(tmp_path):
    fixture = fixture_with_rule(tmp_path)
    data = {"b": 1, "a": [2, {"c": 3}]}
    spaced = json.dumps(data, indent=2).encode()
    assert fixture.body_hash(URL, spaced) == fixture.body_hash(URL, json.dumps(data).encode())
    assert fixture.body_hash(URL, spaced) != request_body_hash(spaced)


VECTORS = Path(__file__).parents[2] / "crates/net/testdata/body_ignore_vectors.json"


def vector_body(case: dict) -> bytes:
    if "body" in case:
        body = case["body"].encode()
    elif "body_hex" in case:
        body = bytes.fromhex(case["body_hex"])
    elif "nest" in case:
        body = b"[" * case["nest"] + b"]" * case["nest"]
    else:
        body = b"[" + b"1" * case["digits"] + b"]"
    return gzip.compress(body) if case.get("gzip") else body


def test_the_shared_vectors_give_the_hashes_of_swbs_replay():
    """`crates/net/src/fixture/body_hash/tests.rs` reads the same file."""
    vectors = json.loads(VECTORS.read_text(encoding="utf-8"))
    rule = BodyIgnore(re.compile(vectors["rule"]["url"]), frozenset(vectors["rule"]["keys"]))
    assert len(vectors["cases"]) >= 25
    for case in vectors["cases"]:
        body = vector_body(case)
        normalized = rule.normalize(body) if rule.url.search(case["url"]) else None
        assert (normalized is not None) == case["canonical"], case["name"]
        hashed = request_body_hash(body if normalized is None else normalized)
        assert hashed == case["hash"], case["name"]


def test_a_gzip_body_over_the_bound_keeps_the_plain_hash(tmp_path):
    fixture = fixture_with_rule(tmp_path)

    def spaced(size: int) -> bytes:
        return gzip.compress(b" " * (size - 2) + b"[]")

    assert fixture.body_hash(URL, spaced(MAX_DECOMPRESSED)) == request_body_hash(b"[]")
    over = spaced(MAX_DECOMPRESSED + 1)
    assert fixture.body_hash(URL, over) == request_body_hash(over)
    bomb = gzip.compress(bytes(64 << 20))
    assert fixture.body_hash(URL, bomb) == request_body_hash(bomb)


def test_a_plain_body_over_the_bound_keeps_the_plain_hash(tmp_path):
    fixture = fixture_with_rule(tmp_path)

    def spaced(size: int) -> bytes:
        return b" " * (size - 2) + b"[]"

    assert fixture.body_hash(URL, spaced(MAX_DECOMPRESSED)) == request_body_hash(b"[]")
    over = spaced(MAX_DECOMPRESSED + 1)
    assert fixture.body_hash(URL, over) == request_body_hash(over)


def test_a_malformed_rule_is_an_error(tmp_path):
    (tmp_path / "fixture.json").write_text(json.dumps({"request_body_ignore": [{"url": 1}]}))
    with pytest.raises(ValueError, match="request_body_ignore"):
        Fixture(tmp_path)


def test_the_option_parses():
    assert cli.parse_body_ignore(r"youtubei/v1/=adSignalsInfo,x") == (
        r"youtubei/v1/",
        ("adSignalsInfo", "x"),
    )
    with pytest.raises(SystemExit):
        cli.parse_body_ignore("nokeys")
