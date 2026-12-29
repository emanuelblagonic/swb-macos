//! The rows of the Chromium probe cases that several engine tests check
//! (`cascade_layers.rs`, `container_queries.rs`, `css_small_features.rs`,
//! `shadow_rendering.rs`, `top_layer.rs`, `backdrop_filter.rs`,
//! `inline_alignment.rs`, `clip_path.rs`, `svg_text_dash.rs`, `smil.rs`,
//! `css_conic_gradient.rs`, `img_radius_clip.rs`, `exif_orientation.rs`,
//! `static_position_align.rs`): `ink`
//! areas and `ink` rows, `pixels` rows, `boxes` rows (border boxes, within a
//! tolerance), `style` rows (computed values), and the loading of a probe
//! file with Chromium's answers. The newer tests (`border_image.rs`,
//! `transforms_3d.rs`, `css_second_set_small.rs`) share `check_js` (the `js`
//! rows against a list of departures), `rects_row`, `pixels_row_scaled` (a
//! `pixels` row at a device scale) and `departure_check`. Each test keeps its
//! tolerances and its lists of departures; the older tests keep their own
//! copies of the `js` rows.

// Test helpers unwrap too.
#![allow(clippy::unwrap_used)]

use std::collections::HashMap;
use std::sync::Arc;

use serde_json::Value;
use swb_engine::{Page, Pixmap, Size};
use swb_net::{Fetcher, NetError, NetworkFetcher, Request, Response};

use super::{CASE_PAGE, answer, html_response, repo_root};

/// Serves the case page at [`CASE_PAGE`] and the case's files next to it
/// (`file:///NAME`; the type of the files is `text/html` unless
/// [`CaseSite::typed`] says another); other URLs get a 404. `data:` URLs are
/// fetched if the site was made [`CaseSite::with_data_urls`].
pub(crate) struct CaseSite {
    html: String,
    files: HashMap<String, Vec<u8>>,
    file_type: Option<&'static str>,
    data_urls: bool,
}

impl CaseSite {
    /// A site for `html` and `files` (name to body).
    pub(crate) fn new(html: impl Into<String>, files: HashMap<String, Vec<u8>>) -> CaseSite {
        CaseSite {
            html: html.into(),
            files,
            file_type: None,
            data_urls: false,
        }
    }

    /// A site for the `html` and the `files` of a probe case.
    pub(crate) fn of_case(case: &Value) -> CaseSite {
        CaseSite::new(case["html"].as_str().unwrap(), case_files(case))
    }

    /// The same site with `mime` as the type of its files.
    pub(crate) fn typed(mut self, mime: &'static str) -> CaseSite {
        self.file_type = Some(mime);
        self
    }

    /// The same site that also serves `data:` URLs and the `blob:` URLs that
    /// the page made (the document gives such a request its content).
    pub(crate) fn with_data_urls(mut self) -> CaseSite {
        self.data_urls = true;
        self
    }
}

impl Fetcher for CaseSite {
    fn fetch(&self, request: &Request) -> Result<Response, NetError> {
        if self.data_urls && matches!(request.url.scheme(), "data" | "blob") {
            return NetworkFetcher::new().fetch(request);
        }
        let url = request.url.as_str();
        if url == CASE_PAGE {
            return Ok(html_response(request, 200, self.html.as_bytes().to_vec()));
        }
        let name = url.strip_prefix("file:///").unwrap_or(url);
        Ok(match self.files.get(name) {
            Some(body) => {
                let mut response = html_response(request, 200, body.clone());
                if let Some(mime) = self.file_type {
                    response.headers = [("content-type", mime)].into_iter().collect();
                }
                response
            }
            None => html_response(request, 404, b"not found".to_vec()),
        })
    }
}

/// The files of a probe case (`files`: name to a path from the repository
/// root), read.
pub(crate) fn case_files(case: &Value) -> HashMap<String, Vec<u8>> {
    case["files"]
        .as_object()
        .map(|files| {
            files
                .iter()
                .map(|(name, path)| {
                    let path = repo_root().join(path.as_str().unwrap());
                    (name.clone(), std::fs::read(path).unwrap())
                })
                .collect()
        })
        .unwrap_or_default()
}

/// A number of a JSON value.
pub(crate) fn number(v: &Value) -> f64 {
    v.as_f64().unwrap()
}

/// The viewport of the answers of a case.
pub(crate) fn viewport_of(results: &Value) -> Size {
    let viewport = results["viewport"].as_array().unwrap();
    Size::new(number(&viewport[0]) as f32, number(&viewport[1]) as f32)
}

/// The failure of a `boxes` row, if swb's box differs from Chromium's by
/// more than `tolerance`: the border box of the element with the index in
/// document order, or no box (`rect` is null).
pub(crate) fn box_row(
    case: &str,
    row: usize,
    page: &mut Page,
    result: &Value,
    tolerance: f64,
) -> Option<String> {
    let index = result["index"].as_u64().unwrap();
    let expression = format!(
        "(() => {{ const e = document.querySelectorAll('*')[{index}]; const r = e.getBoundingClientRect(); return [e.localName, e.getClientRects().length, r.x + scrollX, r.y + scrollY, r.width, r.height]; }})()"
    );
    let got = answer(page, &expression);
    let tag_ok = got.get(0) == Some(&result["tag"]);
    let has_box = got.get(1).and_then(Value::as_u64).unwrap_or(0) > 0;
    let ok = tag_ok
        && match result["rect"].as_array() {
            None => !has_box,
            Some(want) => {
                has_box
                    && got
                        .as_array()
                        .unwrap()
                        .iter()
                        .skip(2)
                        .zip(want)
                        .all(|(a, b)| {
                            (a.as_f64().unwrap_or(f64::NAN) - number(b)).abs() <= tolerance
                        })
            }
        };
    (!ok).then(|| {
        format!(
            "{case} #{row} {}: swb {got}, Chromium {} {}",
            result["label"], result["tag"], result["rect"]
        )
    })
}

/// The failure of a `boxes` row of a probe whose boxes all exist: the border
/// box of the element with the index in document order, each number within
/// `tolerance`.
pub(crate) fn existing_box_row(
    case: &str,
    row: usize,
    page: &mut Page,
    result: &Value,
    tolerance: f64,
) -> Vec<String> {
    let index = result["index"].as_u64().unwrap();
    let expression = format!(
        "(() => {{ const e = document.querySelectorAll('*')[{index}]; const r = e.getBoundingClientRect(); return [e.localName, r.x + scrollX, r.y + scrollY, r.width, r.height]; }})()"
    );
    let got = answer(page, &expression);
    let want: Vec<f64> = result["rect"]
        .as_array()
        .unwrap()
        .iter()
        .map(number)
        .collect();
    let ok = got.as_array().is_some_and(|g| {
        g.first() == Some(&result["tag"])
            && g.iter()
                .skip(1)
                .zip(&want)
                .all(|(a, b)| (a.as_f64().unwrap_or(f64::NAN) - b).abs() <= tolerance)
    });
    if ok {
        return Vec::new();
    }
    vec![format!(
        "{case} #{row} {}: swb {got}, Chromium {} {want:?}",
        result["label"], result["tag"]
    )]
}

/// The failures of a `style` row: the computed value of each property of
/// the `n`th match of the selector in the label `SELECTOR[N]`.
pub(crate) fn style_row(case: &str, row: usize, page: &mut Page, result: &Value) -> Vec<String> {
    let label = result["label"].as_str().unwrap();
    let (selector, number) = label.rsplit_once('[').unwrap();
    let number: usize = number.trim_end_matches(']').parse().unwrap();
    let mut failures = Vec::new();
    for (property, want) in result["style"].as_object().unwrap() {
        let expression = format!(
            "getComputedStyle(document.querySelectorAll({selector:?})[{}]).getPropertyValue({property:?})",
            number - 1
        );
        let got = answer(page, &expression);
        if &got != want {
            failures.push(format!(
                "{case} #{row} {label} {property}: swb {got}, Chromium {want}"
            ));
        }
    }
    failures
}

/// The failure of a `style` row with one query for all properties: the label
/// is `SELECTOR[N]` or `(SELECTOR LIST)[N]`.
pub(crate) fn style_row_at_once(
    case: &str,
    row: usize,
    page: &mut Page,
    result: &Value,
) -> Option<String> {
    let label = result["label"].as_str().unwrap();
    let (selector, index) = label.rsplit_once('[').unwrap();
    let index: usize = index.trim_end_matches(']').parse().unwrap();
    let selector = selector
        .strip_prefix('(')
        .and_then(|s| s.strip_suffix(')'))
        .unwrap_or(selector);
    let want = result["style"].as_object().unwrap();
    let props: Vec<&String> = want.keys().collect();
    let expression = format!(
        "(() => {{ const s = getComputedStyle(document.querySelectorAll({selector:?})[{}]); return {props:?}.map(p => s.getPropertyValue(p)); }})()",
        index - 1
    );
    let got = answer(page, &expression);
    let want_values: Vec<Value> = want.values().cloned().collect();
    (got != Value::Array(want_values.clone())).then(|| {
        format!("{case} #{row} {label}: swb {got}, Chromium {want_values:?} for {props:?}")
    })
}

/// The cases of the probe file `probe` (relative to the repository) that
/// the Chromium answers `answers` (the text of a `probe --json` output)
/// name, each with its answer.
pub(crate) fn load_cases(
    probe: &str,
    answers: &'static str,
) -> Vec<(&'static Value, &'static Value)> {
    let probe: &'static Value = Box::leak(Box::new(
        serde_json::from_str(&std::fs::read_to_string(repo_root().join(probe)).unwrap()).unwrap(),
    ));
    let expected: &'static Value = Box::leak(Box::new(serde_json::from_str(answers).unwrap()));
    let cases = probe["cases"].as_array().unwrap();
    expected["cases"]
        .as_array()
        .unwrap()
        .iter()
        .map(|answer| {
            let case = cases
                .iter()
                .find(|c| c["name"] == answer["name"])
                .unwrap_or_else(|| panic!("no case {}", answer["name"]));
            (case, answer)
        })
        .collect()
}

/// The ink of `area` (x, y, width, height) of a screenshot, as the probe
/// tool measures it: the sum of the darkness of the pixels (by luminance, 1
/// for black), and the bounding box of the pixels that are not white,
/// relative to the area.
#[allow(clippy::many_single_char_names, clippy::cast_possible_truncation)]
pub(crate) fn ink_in(pixmap: &Pixmap, area: [f64; 4]) -> (f64, Option<[i32; 4]>) {
    let [x, y, w, h] = area;
    let (x0, y0) = (x.round() as i32, y.round() as i32);
    let (x1, y1) = ((x + w).round() as i32, (y + h).round() as i32);
    let mut ink = 0.0;
    let mut bbox: Option<[i32; 4]> = None;
    for py in y0..y1 {
        for px in x0..x1 {
            let (Ok(ux), Ok(uy)) = (u32::try_from(px), u32::try_from(py)) else {
                continue;
            };
            let Some(p) = pixmap.pixel(ux, uy) else {
                continue;
            };
            let p = p.demultiply();
            let luma = (f64::from(p.red()) * 299.0
                + f64::from(p.green()) * 587.0
                + f64::from(p.blue()) * 114.0)
                / 1000.0;
            let darkness = 255.0 - luma.round();
            if darkness > 0.0 {
                ink += darkness / 255.0;
                let (rx, ry) = (px - x0, py - y0);
                bbox = Some(match bbox {
                    None => [rx, ry, rx, ry],
                    Some([a, b, c, d]) => [a.min(rx), b.min(ry), c.max(rx), d.max(ry)],
                });
            }
        }
    }
    (ink, bbox.map(|[a, b, c, d]| [a, b, c - a + 1, d - b + 1]))
}

pub(crate) fn area_of(result: &Value) -> [f64; 4] {
    let a = result["area"].as_array().unwrap();
    [number(&a[0]), number(&a[1]), number(&a[2]), number(&a[3])]
}

/// The failure of an `ink` row: swb's ink within `tolerance` (relative to
/// Chromium's, but at least `floor`, in pixels of full ink), and each edge of
/// the box of the ink within 1 px.
pub(crate) fn ink_row(
    case: &str,
    row: usize,
    pixmap: &Pixmap,
    result: &Value,
    tolerance: f64,
    floor: f64,
) -> Option<String> {
    let want = number(&result["ink"]);
    let (ink, bbox) = ink_in(pixmap, area_of(result));
    let mut ok = (ink - want).abs() <= (tolerance * want).max(floor);
    let want_box: Option<Vec<i64>> = result["bbox"]
        .as_array()
        .map(|b| b.iter().map(|v| v.as_i64().unwrap()).collect());
    match (&bbox, &want_box) {
        (None, None) => {}
        (Some(got), Some(want)) => {
            let edges = |r: &[i64]| [r[0], r[1], r[0] + r[2], r[1] + r[3]];
            let got: Vec<i64> = got.iter().map(|v| i64::from(*v)).collect();
            ok &= edges(&got)
                .iter()
                .zip(edges(want))
                .all(|(a, b)| (a - b).abs() <= 1);
        }
        _ => ok = false,
    }
    (!ok).then(|| {
        format!(
            "{case} #{row} ink: swb {ink:.2} {bbox:?}, Chromium {want:.2} {:?}",
            result["bbox"]
        )
    })
}

/// The failure of a `pixels` row: the color of each point of the area of a
/// screenshot against Chromium's. `limit` gives the largest difference of a
/// channel at a point (the point `[x, y]` relative to the area, Chromium's
/// color), or `None` for a point that is not compared. A point outside the
/// screenshot is white.
#[allow(clippy::cast_possible_truncation)]
pub(crate) fn pixels_row(
    case: &str,
    row: usize,
    pixmap: &Pixmap,
    result: &Value,
    limit: impl Fn([i64; 2], &[i32]) -> Option<i32>,
) -> Option<String> {
    pixels_row_count(case, row, pixmap, result, limit).map(|(_, text)| text)
}

/// [`pixels_row`] with the number of points that differ, for a test that lets a few
/// points differ.
#[allow(clippy::cast_possible_truncation)]
pub(crate) fn pixels_row_count(
    case: &str,
    row: usize,
    pixmap: &Pixmap,
    result: &Value,
    limit: impl Fn([i64; 2], &[i32]) -> Option<i32>,
) -> Option<(usize, String)> {
    let area = area_of(result);
    let (left, top) = (area[0].round() as i64, area[1].round() as i64);
    let points = result["points"].as_array().unwrap();
    let want = result["pixels"].as_array().unwrap();
    let mut bad = Vec::new();
    for (point, want) in points.iter().zip(want) {
        let (px, py) = (point[0].as_i64().unwrap(), point[1].as_i64().unwrap());
        let want: Vec<i32> = want
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_i64().unwrap() as i32)
            .collect();
        let Some(limit) = limit([px, py], &want) else {
            continue;
        };
        let (x, y) = (left + px, top + py);
        let got = match (u32::try_from(x), u32::try_from(y)) {
            (Ok(x), Ok(y)) => super::rgb(pixmap, x, y),
            _ => (255, 255, 255),
        };
        let got = [i32::from(got.0), i32::from(got.1), i32::from(got.2)];
        if got.iter().zip(&want).any(|(a, b)| (a - b).abs() > limit) {
            bad.push(format!("{point} swb {got:?} Chromium {want:?}"));
        }
    }
    (!bad.is_empty()).then(|| {
        let shown: Vec<String> = bad.iter().take(6).cloned().collect();
        let text = format!(
            "{case} #{row} pixels: {} of {} points differ: {}",
            bad.len(),
            points.len(),
            shown.join("; ")
        );
        (bad.len(), text)
    })
}

/// The screenshot of a case page at device scale 2, loaded and settled, for the tests of
/// `pixels` rows.
pub(crate) fn case_screenshot(source: super::OnePage, answers: &Value) -> Pixmap {
    let mut page: Page = super::new_page(Arc::new(source), 2, viewport_of(answers));
    page.navigate(swb_engine::Url::parse(CASE_PAGE).unwrap());
    assert!(page.wait_until_loaded(std::time::Duration::from_secs(20)));
    super::settle(&mut page);
    page.screenshot(true).unwrap()
}

/// A listed difference of a `js` row: case, key, Chromium's value and swb's value as texts, and
/// the reason.
pub(crate) type JsDeparture = (
    &'static str,
    &'static str,
    &'static str,
    &'static str,
    &'static str,
);

/// A listed difference of a `boxes`, `rects` or `pixels` row: case, row, the number of points
/// that differ, and the reason.
pub(crate) type RowDeparture = (&'static str, usize, usize, &'static str);

/// True if the values are equal, numbers within `tolerance`. With `texts`, also the numbers in
/// texts (the matrices of `getComputedStyle` and the rectangles of the geometry cases): equal
/// within `tolerance`, or within a relative 1e-4 for large ones.
pub(crate) fn close(a: &Value, b: &Value, tolerance: f64, texts: bool) -> bool {
    match (a, b) {
        (Value::Number(x), Value::Number(y)) => {
            (x.as_f64().unwrap_or(f64::NAN) - y.as_f64().unwrap_or(f64::NAN)).abs() <= tolerance
        }
        (Value::Array(x), Value::Array(y)) => {
            x.len() == y.len() && x.iter().zip(y).all(|(a, b)| close(a, b, tolerance, texts))
        }
        (Value::String(x), Value::String(y)) if texts => close_texts(x, y, tolerance),
        _ => a == b,
    }
}

/// True if the texts are equal with numbers that differ by less than `tolerance` (or by a
/// relative 1e-4 for large ones).
fn close_texts(a: &str, b: &str, tolerance: f64) -> bool {
    let split = |s: &str| -> Vec<String> {
        s.split([' ', ',', '(', ')', '/'])
            .map(str::to_owned)
            .collect()
    };
    let (a, b) = (split(a), split(b));
    a.len() == b.len()
        && a.iter()
            .zip(&b)
            .all(|(x, y)| match (x.parse::<f64>(), y.parse::<f64>()) {
                (Ok(x), Ok(y)) => (x - y).abs() < tolerance || (x - y).abs() <= 1e-4 * x.abs(),
                _ => x == y,
            })
}

/// The failures of a `js` row: the whole value, or each key of an object. `close` decides if
/// two values are equal; `departures` lists the differences that stay.
pub(crate) fn check_js(
    case: &str,
    row: usize,
    page: &mut Page,
    result: &Value,
    departures: &[JsDeparture],
    close: impl Fn(&Value, &Value) -> bool,
) -> Vec<String> {
    let query = result["label"].as_str().unwrap();
    let want = &result["value"];
    let got = answer(page, query);
    let pairs: Vec<(String, &Value, Value)> = match want {
        Value::Object(map) => map
            .iter()
            .map(|(k, w)| (k.clone(), w, got.get(k).cloned().unwrap_or(Value::Null)))
            .collect(),
        _ => vec![(row.to_string(), want, got.clone())],
    };
    let mut failures = Vec::new();
    for (key, want, got) in pairs {
        let listed = departures.iter().find(|d| d.0 == case && d.1 == key);
        let differs = !close(want, &got);
        let texts = (want.to_string(), got.to_string());
        match (differs, listed) {
            (true, None) => failures.push(format!("{case} [{key}]: swb {got}, Chromium {want}")),
            (true, Some(d)) if d.2 != texts.0 || d.3 != texts.1 => {
                failures.push(format!(
                    "{case} [{key}]: the departure says Chromium {} and swb {}, but they are {want} and {got}",
                    d.2, d.3
                ));
            }
            (false, Some(_)) => failures.push(format!(
                "{case} [{key}] matches Chromium now: remove it from DEPARTURES"
            )),
            _ => {}
        }
    }
    failures
}

/// The failure of a `rects` row: the client rectangle `k` of the `n`th match of the selector,
/// each number within `tolerance`.
pub(crate) fn rects_row(
    case: &str,
    row: usize,
    page: &mut Page,
    result: &Value,
    tolerance: f64,
) -> Option<String> {
    let label = result["label"].as_str().unwrap();
    let (selector, rest) = label.rsplit_once('[').unwrap();
    let (n, k) = rest.split_once("]#").unwrap();
    let (n, k): (usize, usize) = (n.parse().unwrap(), k.parse().unwrap());
    let expression = format!(
        "(() => {{ const r = document.querySelectorAll({selector:?})[{}].getClientRects()[{}]; return r ? [r.x + scrollX, r.y + scrollY, r.width, r.height] : null; }})()",
        n - 1,
        k - 1
    );
    let got = answer(page, &expression);
    let want: Vec<f64> = result["rect"]
        .as_array()
        .unwrap()
        .iter()
        .map(number)
        .collect();
    let ok = got.as_array().is_some_and(|g| {
        g.iter()
            .zip(&want)
            .all(|(a, b)| (a.as_f64().unwrap_or(f64::NAN) - b).abs() <= tolerance)
    });
    (!ok).then(|| format!("{case} #{row} {label}: swb {got:?}, Chromium {want:?}"))
}

/// The color of the device pixel under the point (`x`, `y`) of CSS px of an area that starts at
/// (`left`, `top`) CSS px, at `scale` (as the probe tool takes it).
#[allow(clippy::cast_possible_truncation)]
pub(crate) fn pixel_at(shot: &Pixmap, area: [f64; 2], point: [i64; 2], scale: f64) -> [i32; 3] {
    let device = |origin: f64, p: i64| {
        let start = (origin * scale).round() as i64;
        if scale == 1.0 {
            start + p
        } else {
            start + ((p as f64 + 0.5) * scale).floor() as i64
        }
    };
    let (x, y) = (device(area[0], point[0]), device(area[1], point[1]));
    let c = match (u32::try_from(x), u32::try_from(y)) {
        (Ok(x), Ok(y)) => super::rgb(shot, x, y),
        _ => (255, 255, 255),
    };
    [i32::from(c.0), i32::from(c.1), i32::from(c.2)]
}

/// The number of points of a `pixels` row that differ at `scale`, with a description of the
/// first ones. `limit_of` gives the largest difference of a channel for a point (Chromium's
/// color), or `None` for a point that is not compared.
#[allow(clippy::cast_possible_truncation)]
pub(crate) fn pixels_row_scaled(
    case: &str,
    row: usize,
    shot: &Pixmap,
    result: &Value,
    scale: f64,
    limit_of: impl Fn(&[i32]) -> Option<i32>,
) -> (usize, String) {
    let area = area_of(result);
    let points = result["points"].as_array().unwrap();
    let want = result["pixels"].as_array().unwrap();
    let mut bad = Vec::new();
    let mut compared = 0;
    for (point, want) in points.iter().zip(want) {
        let want: Vec<i32> = want
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_i64().unwrap() as i32)
            .collect();
        let Some(limit) = limit_of(&want) else {
            continue;
        };
        compared += 1;
        let p = [point[0].as_i64().unwrap(), point[1].as_i64().unwrap()];
        let got = pixel_at(shot, [area[0], area[1]], p, scale);
        if got.iter().zip(&want).any(|(a, b)| (a - b).abs() > limit) {
            bad.push(format!("{point} swb {got:?} Chromium {want:?}"));
        }
    }
    assert!(compared > 0, "{case} #{row}: no point is compared");
    let shown: Vec<String> = bad.iter().take(6).cloned().collect();
    let text = format!(
        "{case} #{row} pixels: {} of {compared} points differ: {}",
        bad.len(),
        shown.join("; ")
    );
    (bad.len(), text)
}

/// Checks the number of points of a row that differ against `departures`.
pub(crate) fn departure_check(
    case: &str,
    row: usize,
    differing: usize,
    text: impl FnOnce() -> String,
    departures: &[RowDeparture],
) -> Option<String> {
    let listed = departures
        .iter()
        .find(|&&(c, r, _, _)| c == case && r == row);
    match (differing, listed) {
        (0, None) => None,
        (0, Some(_)) => Some(format!(
            "{case} #{row} matches Chromium now: remove it from OTHER_DEPARTURES"
        )),
        (n, Some(&(_, _, count, _))) if n == count => None,
        (n, Some(&(_, _, count, _))) => Some(format!(
            "{case} #{row}: {n} points differ, the departure says {count}; {}",
            text()
        )),
        (_, None) => Some(text()),
    }
}
