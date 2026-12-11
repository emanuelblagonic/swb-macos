//! Tests of the request body hash with `request_body_ignore`.

use std::fs;
use std::io::Write as _;

use flate2::Compression;
use flate2::write::GzEncoder;
use serde_json::Value;

use super::*;
use crate::fetch::Fetcher;
use crate::fixture::{FILES_DIR, ReplayFetcher};
use crate::request::{Destination, Method, Request};
use crate::test_util::TempDir;

const URL: &str = "https://www.example.test/q/v1/next?x=1";

fn gzip(data: &[u8]) -> Vec<u8> {
    let mut encoder = GzEncoder::new(Vec::new(), Compression::fast());
    encoder.write_all(data).expect("a vector takes the bytes");
    encoder.finish().expect("a vector takes the bytes")
}

fn rules() -> Vec<BodyIgnore> {
    let keys = ["adSignalsInfo".to_owned(), "ts".to_owned()];
    vec![BodyIgnore::new(r"example\.test/q/", &keys).expect("the pattern compiles")]
}

/// The shared vectors: the Python tool reads the same file
/// (`tools/tests/test_body_ignore.py`).
#[test]
fn the_vectors_of_the_capture_tool_give_the_same_hashes() {
    let file: Value =
        serde_json::from_str(include_str!("../../../testdata/body_ignore_vectors.json"))
            .expect("the vectors are JSON");
    let rule = &file["rule"];
    let keys: Vec<String> = rule["keys"]
        .as_array()
        .expect("keys is a list")
        .iter()
        .map(|k| k.as_str().expect("a key is a string").to_owned())
        .collect();
    let rules = vec![
        BodyIgnore::new(rule["url"].as_str().expect("url is a string"), &keys)
            .expect("the pattern compiles"),
    ];
    let cases = file["cases"].as_array().expect("cases is a list");
    assert!(cases.len() >= 25);
    for case in cases {
        let name = case["name"].as_str().expect("a name");
        let mut body = if let Some(text) = case["body"].as_str() {
            text.as_bytes().to_vec()
        } else if let Some(hex) = case["body_hex"].as_str() {
            (0..hex.len())
                .step_by(2)
                .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).expect("hex digits"))
                .collect()
        } else if let Some(depth) = case["nest"].as_u64() {
            let depth = depth as usize;
            [vec![b'['; depth], vec![b']'; depth]].concat()
        } else {
            let digits = case["digits"].as_u64().expect("a body field") as usize;
            [b"[".to_vec(), vec![b'1'; digits], b"]".to_vec()].concat()
        };
        if case["gzip"].as_bool() == Some(true) {
            body = gzip(&body);
        }
        let url = case["url"].as_str().expect("a url");
        let expected = case["hash"].as_str().expect("a hash");
        assert_eq!(body_hash(&rules, url, &body), expected, "{name}");
        if case["canonical"].as_bool() == Some(false) {
            assert_eq!(request_body_hash(&body), expected, "{name}: plain hash");
        }
    }
}

#[test]
fn a_changed_time_stamp_keeps_the_hash_and_a_changed_token_does_not() {
    let rules = rules();
    let body = |ts: &str, token: &str| {
        format!(r#"{{"context": {{"adSignalsInfo": {{"dt": "{ts}"}}}}, "token": "{token}"}}"#)
    };
    for pack in [|b: &[u8]| b.to_vec(), gzip] {
        let first = body_hash(&rules, URL, &pack(body("100", "a").as_bytes()));
        let again = body_hash(&rules, URL, &pack(body("999", "a").as_bytes()));
        let other = body_hash(&rules, URL, &pack(body("100", "b").as_bytes()));
        assert_eq!(first, again);
        assert_ne!(first, other);
    }
}

#[test]
fn a_url_that_matches_no_rule_has_the_plain_hash() {
    let body = br#"{"ts": 1}"#;
    assert_eq!(
        body_hash(&rules(), "https://other.test/q", body),
        request_body_hash(body)
    );
    assert_eq!(body_hash(&[], URL, body), request_body_hash(body));
}

#[test]
fn a_gzip_body_over_the_bound_has_the_plain_hash() {
    let rules = rules();
    let json_of = |len: u64| {
        let mut text = vec![b' '; (len - 2) as usize];
        text.extend_from_slice(b"[]");
        text
    };
    let at_bound = gzip(&json_of(MAX_DECOMPRESSED));
    assert_eq!(body_hash(&rules, URL, &at_bound), request_body_hash(b"[]"));
    let over = gzip(&json_of(MAX_DECOMPRESSED + 1));
    assert_eq!(body_hash(&rules, URL, &over), request_body_hash(&over));
    // A bomb that is far over the bound stops at the bound.
    let bomb = gzip(&vec![0; 64 << 20]);
    assert_eq!(body_hash(&rules, URL, &bomb), request_body_hash(&bomb));
}

#[test]
fn a_plain_body_over_the_bound_has_the_plain_hash() {
    let rules = rules();
    let json_of = |len: u64| {
        let mut text = vec![b' '; (len - 2) as usize];
        text.extend_from_slice(b"[]");
        text
    };
    assert_eq!(
        body_hash(&rules, URL, &json_of(MAX_DECOMPRESSED)),
        request_body_hash(b"[]")
    );
    let over = json_of(MAX_DECOMPRESSED + 1);
    assert_eq!(body_hash(&rules, URL, &over), request_body_hash(&over));
}

#[test]
fn damaged_gzip_and_truncated_gzip_have_the_plain_hash() {
    let rules = rules();
    let mut damaged = vec![0x1f, 0x8b, 0x08, 0x00];
    damaged.extend([0xff; 30]);
    assert_eq!(
        body_hash(&rules, URL, &damaged),
        request_body_hash(&damaged)
    );
    let packed = gzip(br#"{"a": 1}"#);
    let truncated = &packed[..packed.len() - 6];
    assert_eq!(
        body_hash(&rules, URL, truncated),
        request_body_hash(truncated)
    );
    // Valid gzip around text that is not JSON.
    let text = gzip(b"not json");
    assert_eq!(body_hash(&rules, URL, &text), request_body_hash(&text));
}

#[test]
fn hostile_bodies_have_the_plain_hash_and_do_not_panic() {
    let rules = rules();
    let deep = [vec![b'['; 100_000], vec![b']'; 100_000]].concat();
    let unterminated = b"[\"abc".to_vec();
    let lone_escape = br#"["\u12"]"#.to_vec();
    let many_objects = [b"[".to_vec(), b"{},".repeat(1000), b"{}]".to_vec()].concat();
    for body in [deep, unterminated, lone_escape, vec![0xff; 8], Vec::new()] {
        assert_eq!(body_hash(&rules, URL, &body), request_body_hash(&body));
    }
    // A long valid body is read.
    assert_ne!(
        body_hash(&rules, URL, &many_objects),
        request_body_hash(&many_objects)
    );
}

#[test]
fn floats_are_written_as_python_writes_them() {
    for (number, text) in [
        (1.0, "1.0"),
        (0.1, "0.1"),
        (100.0, "100.0"),
        (1e15, "1000000000000000.0"),
        (1e16, "1e+16"),
        (1.5e-7, "1.5e-07"),
        (0.0001, "0.0001"),
        (0.00001, "1e-05"),
        (-0.0, "-0.0"),
        (5e-324, "5e-324"),
        (1.797_693_134_862_315_7e308, "1.7976931348623157e+308"),
        (12345.678, "12345.678"),
        // Exact decimal ties: Python rounds half to even.
        (849_888_528_764_458.2, "849888528764458.2"),
        (80_832_017_220_235.62, "80832017220235.62"),
        // Powers of two whose nearest text of the shortest length reads
        // back as another number.
        (2f64.powi(-24), "5.960464477539063e-08"),
        (
            f64::from_bits(0x0e80_0000_0000_0000),
            "7.678447687145631e-239",
        ),
        (
            f64::from_bits(0x4580_0000_0000_0000),
            "6.189700196426902e+26",
        ),
        (f64::NAN, "NaN"),
        (f64::INFINITY, "Infinity"),
        (f64::NEG_INFINITY, "-Infinity"),
    ] {
        assert_eq!(python_float(number), text);
    }
}

fn fixture_with_rule(dir: &TempDir, rule: &str) {
    fs::create_dir_all(dir.path().join(FILES_DIR)).expect("the directory can be created");
    fs::write(dir.path().join("fixture.json"), rule).expect("the file can be written");
}

fn post(body: &[u8]) -> Request {
    let mut request = Request::get(URL.parse().expect("a URL"), Destination::Other);
    request.method = Method::Post;
    request.body = Some(body.to_vec());
    request
}

#[test]
fn the_replay_finds_the_entry_of_a_body_with_another_time_stamp() {
    let dir = TempDir::new();
    fixture_with_rule(
        &dir,
        r#"{"request_body_ignore": [{"url": "example\\.test/q/", "keys": ["adSignalsInfo"]}]}"#,
    );
    let rules = rules();
    let body = |ts: &str, token: &str| {
        gzip(format!(r#"{{"adSignalsInfo": "{ts}", "token": "{token}"}}"#).as_bytes())
    };
    let mut entries = Vec::new();
    for (token, answer) in [("a", "first"), ("b", "second")] {
        fs::write(
            dir.path().join(FILES_DIR).join(format!("{token}.txt")),
            answer,
        )
        .expect("the file can be written");
        let hash = body_hash(&rules, URL, &body("1", token));
        entries.push(format!(
            r#"{{"method": "POST", "url": "{URL}", "status": 200, "headers": [["content-type", "text/plain"]], "body": "files/{token}.txt", "request_body": "{hash}"}}"#
        ));
    }
    fs::write(
        dir.path().join("manifest.json"),
        format!(r#"{{"version": 1, "entries": [{}]}}"#, entries.join(",")),
    )
    .expect("the file can be written");
    let replay = ReplayFetcher::load(dir.path()).expect("the fixture loads");
    let served = |ts: &str, token: &str| replay.fetch(&post(&body(ts, token)));
    assert_eq!(served("77", "a").expect("an entry").body, b"first");
    assert_eq!(served("88", "b").expect("an entry").body, b"second");
    // A body that matches no entry is an error, as before.
    assert!(served("77", "c").is_err());
    assert!(replay.fetch(&post(b"not json")).is_err());
}

#[test]
fn a_malformed_rule_is_an_error() {
    for rule in [
        r#"{"request_body_ignore": 1}"#,
        r#"{"request_body_ignore": [{"url": 1, "keys": []}]}"#,
        r#"{"request_body_ignore": [{"url": "a", "keys": [1]}]}"#,
        r#"{"request_body_ignore": [{"url": "(", "keys": []}]}"#,
    ] {
        let dir = TempDir::new();
        fixture_with_rule(&dir, rule);
        fs::write(
            dir.path().join("manifest.json"),
            r#"{"version": 1, "entries": []}"#,
        )
        .expect("the file can be written");
        assert!(ReplayFetcher::load(dir.path()).is_err(), "{rule}");
    }
}
