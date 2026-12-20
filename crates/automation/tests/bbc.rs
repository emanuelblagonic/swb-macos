//! M9 feature 8 for the BBC home page with JavaScript on: the local fixture
//! `fixtures/js/bbc` (git-ignored; set `SWB_JS_FIXTURES` to the directory
//! `fixtures/js` of another checkout), in one load with all steps in order,
//! with the page clock fixed at the `captured` time of the fixture, as the
//! tools fix it, plus a second, short load for the cookie banner's settings
//! link. The test skips when the fixture is missing.
//!
//! The steps are in `data/bbc-steps.json`, 26 groups for the items 2 to 8 of
//! the target (`docs/milestone-records.md`, M9, "What works means"):
//! 2. the cookie banner: "Yes, I agree" closes it and sets the cookies
//!    `ckns_explicit=2` and `ckns_policy=111` (they were `0` and `000`);
//!    "No, take me to settings" follows its link: the second load
//!    (`data/bbc-settings-steps.json`) clicks it and the test checks the URL
//!    that swb requests;
//! 3. the menu button opens the navigation panel (the search field is
//!    enabled, the body does not scroll, the page scrolls to the search
//!    field); a click on "News" expands the section with its 23 links;
//!    `Escape` closes the panel and focuses the button, the button opens it
//!    again and closes it;
//! 4. the carousels: the arrow Next slides the row to its end (`scrollLeft`
//!    1088 of a row of 2336 px in a scroller of 1248 px) and turns itself
//!    off while Previous turns on; Previous slides it back; the same for the
//!    second carousel (a row of 2244 px);
//! 5. "Save" opens the popover "Sign in to save for later" with Sign In and
//!    Register; `Escape` closes it;
//! 6. Register and Sign In navigate to `session.bbc.com`: the click on
//!    Register is recorded by a listener of the page that stops the
//!    navigation (the test follows one navigation per load), the click on
//!    Sign In is the last step, and the test checks the URL that swb
//!    requests;
//! 7. the language dropdown opens its list (a box of 1232 px by 550 px) and
//!    a second click closes it;
//! 8. the lazy images: eight wheel steps down the page (the groups `wheel 1`
//!    to `wheel 8`, 2000 px, 300 px, 1700 px and five of 2000 px; the page
//!    ends at 12,533 px); after each group the record has the number of
//!    images (122 at the load, 71 at the end), the grey placeholders that
//!    the page replaces when a card's image has loaded (51 at the load, 0
//!    from `wheel 6` on), the loaded photos (20 to 71) and the requested
//!    image URLs (`res`).
//!
//! After the load and after each group the test reads one JSON record of
//! the page (`data/bbc.js`: the focused element, the cookies, the banner,
//! the rectangles of the header's menu button, Register and Sign In, the
//! navigation panel, the first cards, the carousels, the popover, the
//! language list and the image counts) and compares it with Chromium's
//! record of the same steps. Rectangles compare within 3 px
//! ([`TOLERANCE`]), everything else exactly. The record has nothing that
//! depends on the ads, the analytics or the Optimizely experiments, and no
//! time (`ckns_policy_exp`).
//!
//! The consent frame (feature 1 of the list): Chromium's replay shows the
//! Sourcepoint dialog in a cross-origin frame of 1280x800 over the page, and
//! so does swb since M9 feature 15a (`document.createNodeIterator`, which the
//! `DOMPurify` of the rendering app calls): the frame's document has 15,587
//! bytes of markup, 14,194 in the body, 10 children and a height of 800 px, as
//! in Chromium; the first screenshot differs from Chromium's in 0.5 % of its
//! pixels (the glyph edges). Four messages `sp.*` cross: `sp.readyForPreload`,
//! `sp.loadMessage`, `sp.showMessage` and, after the click, `sp.hideMessage`. The
//! first group, `consent`, clicks "I agree" in the frame (the frame sends
//! `sp.hideMessage` and the page removes it); swb runs it, and the record at the
//! load has the focus in the frame as Chromium's has (the key `active` is
//! compared at the load too). Neither browser calls `document.open`, `write` or
//! `close` on a document of the page.
//!
//! The side menu's links (two more loads, `bbc_menu_sport_link_navigates` and
//! `bbc_menu_sub_link_navigates`): each item of the menu is `A[href] >
//! BUTTON > SPAN`, a button without a type and without a form owner inside a
//! link. A click on the item "Sport" (point 60, 256) must follow the link, as
//! in Chromium (requests `https://www.bbc.com/sport`); "Technology" has no
//! link, a click expands its four sub-links, and a click on "Artificial
//! Intelligence" (60, 428) requests
//! `https://www.bbc.com/technology/artificial-intelligence`. The steps are
//! `data/bbc-menu-sport-steps.json` and `data/bbc-menu-technology-steps.json`
//! (the consent click, the menu button, the clicks on the items), the record
//! is `data/bbc-menu-record.txt` (the rectangles of the drawer and some of its
//! items, the sub-links, and what the hit test finds at the three points) and
//! Chromium's values are `data/bbc-menu-*-chromium.json` (the last record is
//! `{"navigated": true}`). The rule for nested interactive elements is in
//! `swb_dom::click_target`; `nested_activation.rs` tests it on small pages.
//!
//! Scroll anchoring (CSS Scroll Anchoring) is not implemented in swb. In
//! Chromium the first wheel step scrolls 16 px less than the wheel: the
//! content above the cards moves up by 16 px while the page scrolls, and
//! Chromium keeps its anchor node where it is. That moves the lazy images
//! by one at the limit of the distance. The group `anchoring off` sets
//! `overflow-anchor: none` on the root in both browsers (Chromium then
//! scrolls by the wheel's distance, as swb does; measured), so that both
//! run the same page state. `tools/probes/web-bbc-gaps.json` has the
//! Chromium values of scroll anchoring for the day swb implements it.
//!
//! Chromium's replay logs two errors, both after the click in the consent
//! frame (the consent choice requests are not in the fixture): `console.error:
//! ERROR in messagingWithoutDetection: RequestError: Server request error: 0`
//! from `wrapperMessagingWithoutDetection.js`, and the exception `Failed to
//! fetch`. swb logs the same two, in the same order, and no other console
//! message ([`CONSENT_CLICK_ERRORS`]).
//!
//! Where the Chromium values come from: Chromium 148.0.7778.96 (headless
//! shell, Playwright) replayed the same fixture with the same page clock,
//! ran the steps and evaluated the setup script and `window.__s()` after the
//! load and after each group (`swbtools replay bbc --steps
//! crates/automation/tests/data/bbc-steps.json --setup
//! crates/automation/tests/data/bbc.js --record ... --pixels
//! crates/automation/tests/data/bbc-pixel-points.json --pixels-out
//! crates/automation/tests/data/bbc-pixels.json --out
//! crates/automation/tests/data/bbc-chromium.json`, a 300 ms pause after each
//! step; three equal runs; the record expression is in docs/testing.md). The
//! expression adds the key `res`, the sorted `ichef` image URLs of the
//! resource timing entries; the test adds the same list from its recording
//! fetcher.

// Test helpers outside `#[test]` functions unwrap too.
#![allow(clippy::unwrap_used)]

mod common;

use std::collections::BTreeSet;
use std::sync::Arc;
use std::time::Duration;

use common::{
    PIXEL_TOLERANCE, Recording, console_errors, fixture, load_at_capture_with, on_page_thread,
    step_groups, value,
};
use serde_json::{Value, json};
use swb_automation::run_steps;
use swb_engine::Page;
use swb_net::ReplayFetcher;

/// The keys of the record whose values hold rectangles (compared with
/// [`TOLERANCE`]).
const RECTANGLES: &[&str] = &[
    "banner",
    "cards",
    "headerRects",
    "language",
    "news",
    "newsButton",
    "panel",
    "popover",
    "search",
];

/// The largest difference in px between two rectangle values.
const TOLERANCE: i64 = 3;

/// The URL that the link "No, take me to settings" of the cookie banner
/// navigates to.
const COOKIE_SETTINGS: &str =
    "https://www.bbc.com/usingthebbc/cookies/how-can-i-change-my-bbc-cookie-settings/";

/// The URL that the button Sign In navigates to (`ptrt` is the page).
const SIGN_IN: &str =
    "https://session.bbc.com/session?userOrigin=BBCS_BBC&ptrt=https%3A%2F%2Fwww.bbc.com%2F";

/// The Register link that the listener of the group `register` saw.
const REGISTER: &str = "https://session.bbc.com/session?action=register&userOrigin=BBCS_BBC&ptrt=https%3A%2F%2Fwww.bbc.com%2F";

/// The record of the page (`window.__s()`) with the key `res`: the sorted
/// image URLs of the `ichef` hosts that the page requested so far.
fn record(page: &mut Page, fetcher: &Recording) -> Value {
    let text = value(page, "window.__s()");
    let mut record: Value = serde_json::from_str(text.as_str().unwrap()).unwrap();
    let requested: BTreeSet<String> = fetcher
        .urls()
        .into_iter()
        .filter(|url| url.starts_with("https://ichef."))
        .collect();
    record["res"] = json!(requested);
    record
}

/// The start of the two console errors that the click in the consent frame leaves, in
/// the order in which both browsers log them: the wrapper's report of the failed consent
/// request and the rejection of the app's own request (neither request is in the
/// fixture). The page gives each of them once.
const CONSENT_CLICK_ERRORS: &[&str] = &[
    "ERROR in messagingWithoutDetection:",
    "Uncaught (in promise) TypeError: Failed to fetch",
];

/// The console errors without one of each of [`CONSENT_CLICK_ERRORS`]. The texts are
/// general, so a second error with the same start stays and fails the test.
fn other_console_errors(page: &Page) -> Vec<String> {
    let mut errors = console_errors(page);
    for known in CONSENT_CLICK_ERRORS {
        if let Some(found) = errors.iter().position(|error| error.starts_with(known)) {
            errors.remove(found);
        }
    }
    errors
}

#[test]
fn bbc_works_with_javascript_on() {
    let Some(dir) = fixture("bbc") else {
        eprintln!("skipped: fixtures/js/bbc is missing");
        return;
    };
    on_page_thread(move || {
        let expected: Vec<Value> =
            serde_json::from_str(include_str!("data/bbc-chromium.json")).unwrap();
        let fetcher = Arc::new(Recording::new(ReplayFetcher::load(&dir).unwrap()));
        let mut page = load_at_capture_with(&dir, Duration::from_millis(1500), fetcher.clone());
        assert!(page.has_script_runtime());
        assert_eq!(other_console_errors(&page), Vec::<String>::new());
        assert_eq!(value(&mut page, "document.readyState"), "complete");
        assert_eq!(value(&mut page, include_str!("data/bbc.js")), 1);

        let (pixel_groups, points) =
            common::pixel_points(include_str!("data/bbc-pixel-points.json"));
        let pixels: Value = serde_json::from_str(include_str!("data/bbc-pixels.json")).unwrap();
        let mut sampled = 0;
        let mut sample = |name: &str, page: &mut Page, problems: &mut Vec<String>| {
            if let Some(at) = pixel_groups.iter().position(|g| g == name) {
                problems.extend(common::pixel_differences(
                    name,
                    page,
                    &points[at],
                    &pixels[name],
                    PIXEL_TOLERANCE,
                ));
                sampled += 1;
            }
        };

        // The load: the page with the consent dialog, as Chromium's record at the load.
        let at_load = record(&mut page, &fetcher);
        let mut problems =
            common::differences("load", &at_load, &expected[0], RECTANGLES, TOLERANCE);
        sample("load", &mut page, &mut problems);
        let groups = step_groups(include_str!("data/bbc-steps.json"));
        assert_eq!(groups.len() + 1, expected.len());
        for (index, (name, steps)) in groups.iter().enumerate() {
            let expected = &expected[index + 1];
            run_steps(&mut page, steps).unwrap();
            if name == "consent" {
                // The click in the consent frame left the two errors of Chromium's replay,
                // in its order, and no other.
                let errors = console_errors(&page);
                assert_eq!(errors.len(), CONSENT_CLICK_ERRORS.len(), "{errors:?}");
                for (error, start) in errors.iter().zip(CONSENT_CLICK_ERRORS) {
                    assert!(error.starts_with(start), "{error}");
                }
            }
            if name == "sign in" {
                // The page navigates away: Chromium's record is the one of
                // the error page.
                assert_eq!(expected["navigated"], true);
                assert_eq!(page.url().unwrap().as_str(), SIGN_IN);
                continue;
            }
            let got = record(&mut page, &fetcher);
            if name == "register" {
                assert_eq!(got["clicked"], REGISTER);
            }
            problems.extend(common::differences(
                name, &got, expected, RECTANGLES, TOLERANCE,
            ));
            sample(name, &mut page, &mut problems);
        }
        assert_eq!(
            sampled,
            pixel_groups.len(),
            "a group of the pixel check is missing"
        );
        assert!(problems.is_empty(), "{}", problems.join("\n"));
        // No script error after the steps either (the console lists each message once, so
        // these are the new ones).
        assert_eq!(other_console_errors(&page), Vec::<String>::new());
    });
}

/// "No, take me to settings" of the cookie banner follows its link (a second
/// load: the page navigates away). The test checks the URL that swb requests.
#[test]
fn bbc_cookie_banner_settings_link_navigates() {
    let Some(dir) = fixture("bbc") else {
        eprintln!("skipped: fixtures/js/bbc is missing");
        return;
    };
    on_page_thread(move || {
        let expected: Vec<Value> =
            serde_json::from_str(include_str!("data/bbc-settings-chromium.json")).unwrap();
        let fetcher = Arc::new(Recording::new(ReplayFetcher::load(&dir).unwrap()));
        let mut page = load_at_capture_with(&dir, Duration::from_millis(1500), fetcher.clone());
        assert_eq!(other_console_errors(&page), Vec::<String>::new());
        let groups = step_groups(include_str!("data/bbc-settings-steps.json"));
        assert_eq!(groups.len() + 1, expected.len());
        for (_, steps) in &groups {
            run_steps(&mut page, steps).unwrap();
        }
        assert_eq!(expected.last().unwrap()["navigated"], true);
        assert_eq!(page.url().unwrap().as_str(), COOKIE_SETTINGS);
        assert!(fetcher.urls().iter().any(|url| url == COOKIE_SETTINGS));
    });
}

/// The record of the page for the consent tests (`data/bbc-consent-record.txt`:
/// `window.__s()` with the key `frames`, the frames that have an `id`, with their
/// size and the path of their URL).
fn consent_record(page: &mut Page) -> Value {
    let text = value(page, include_str!("data/bbc-consent-record.txt"));
    serde_json::from_str(text.as_str().unwrap()).unwrap()
}

/// A load, the click on a button of the consent dialog (`steps`, with the wait for
/// the dialog's answer) and Chromium's records (`chromium`) of the same steps: the
/// page and the differences of swb's record at the load and after the group.
fn consent_click(
    dir: &std::path::Path,
    steps: &str,
    chromium: &str,
    skip: &[&str],
) -> (Page, Vec<String>) {
    let expected: Vec<Value> = serde_json::from_str(chromium).unwrap();
    let fetcher = Arc::new(Recording::new(ReplayFetcher::load(dir).unwrap()));
    let mut page = load_at_capture_with(dir, Duration::from_millis(1500), fetcher);
    assert!(page.has_script_runtime());
    assert_eq!(console_errors(&page), Vec::<String>::new());
    assert_eq!(value(&mut page, include_str!("data/bbc.js")), 1);
    let mut problems = common::differences(
        "load",
        &consent_record(&mut page),
        &expected[0],
        RECTANGLES,
        TOLERANCE,
    );
    let groups = step_groups(steps);
    assert_eq!(groups.len() + 1, expected.len());
    for (index, (name, steps)) in groups.iter().enumerate() {
        run_steps(&mut page, steps).unwrap();
        let got = consent_record(&mut page);
        problems.extend(common::differences(
            name,
            &common::without(&got, skip),
            &common::without(&expected[index + 1], skip),
            RECTANGLES,
            TOLERANCE,
        ));
    }
    (page, problems)
}

/// "I do not agree" in the consent frame (a load of its own): the page removes the
/// frame, the focus goes to the body, and the console gets the two errors of "I agree"
/// (the consent choice requests are not in the fixture).
#[test]
fn bbc_consent_reject_closes_the_dialog() {
    let Some(dir) = fixture("bbc") else {
        eprintln!("skipped: fixtures/js/bbc is missing");
        return;
    };
    on_page_thread(move || {
        let (page, problems) = consent_click(
            &dir,
            include_str!("data/bbc-consent-reject-steps.json"),
            include_str!("data/bbc-consent-reject-chromium.json"),
            &[],
        );
        assert!(problems.is_empty(), "{}", problems.join("\n"));
        let errors = console_errors(&page);
        assert_eq!(errors.len(), CONSENT_CLICK_ERRORS.len(), "{errors:?}");
        for (error, start) in errors.iter().zip(CONSENT_CLICK_ERRORS) {
            assert!(error.starts_with(start), "{error}");
        }
    });
}

/// "Manage options" in the consent frame (a load of its own): the dialog's frame
/// becomes 0 by 0, the page adds the frame of the privacy manager (also 0 by 0) and
/// sets `overflow: hidden` on the body, and the console stays empty. The settings
/// view is the document of that second frame, which the fixture does not have, so
/// neither browser shows it in the replay: the test checks that the dialog closes and
/// that the privacy manager's frame starts, as Chromium's record does.
#[test]
fn bbc_consent_manage_options_starts_the_privacy_manager() {
    let Some(dir) = fixture("bbc") else {
        eprintln!("skipped: fixtures/js/bbc is missing");
        return;
    };
    on_page_thread(move || {
        let (page, problems) = consent_click(
            &dir,
            include_str!("data/bbc-consent-manage-steps.json"),
            include_str!("data/bbc-consent-manage-chromium.json"),
            // The page hides the dialog's container with `display: none` while the
            // frame has the focus: Chromium moves the focus to the body (the focus
            // fixup rule), swb keeps it here (the main test's "banner agree" passes
            // without a skip since M19 step 4a).
            &["active"],
        );
        assert!(problems.is_empty(), "{}", problems.join("\n"));
        assert_eq!(console_errors(&page), Vec::<String>::new());
    });
}

/// The keys of the menu record whose values hold rectangles.
const MENU_RECTANGLES: &[&str] = &["ai", "drawer", "sport", "technology"];

/// The URL that a click on "Sport" in the side menu navigates to.
const MENU_SPORT: &str = "https://www.bbc.com/sport";

/// The URL that a click on "Artificial Intelligence" in the menu navigates to.
const MENU_ARTIFICIAL_INTELLIGENCE: &str = "https://www.bbc.com/technology/artificial-intelligence";

/// A load and the steps of a menu test (`steps`, with Chromium's records
/// `chromium` of the same steps and `data/bbc-menu-record.txt`): the last group
/// navigates away. Returns the page, the recording fetcher and the differences
/// of swb's record at the load and after each group but the last.
fn menu_clicks(
    dir: &std::path::Path,
    steps: &str,
    chromium: &str,
) -> (Page, Arc<Recording>, Vec<String>) {
    let expected: Vec<Value> = serde_json::from_str(chromium).unwrap();
    let fetcher = Arc::new(Recording::new(ReplayFetcher::load(dir).unwrap()));
    let mut page = load_at_capture_with(dir, Duration::from_millis(1500), fetcher.clone());
    assert!(page.has_script_runtime());
    assert_eq!(other_console_errors(&page), Vec::<String>::new());
    let record = |page: &mut Page| -> Value {
        let text = value(page, include_str!("data/bbc-menu-record.txt"));
        serde_json::from_str(text.as_str().unwrap()).unwrap()
    };
    let mut problems = common::differences(
        "load",
        &record(&mut page),
        &expected[0],
        MENU_RECTANGLES,
        TOLERANCE,
    );
    let groups = step_groups(steps);
    assert_eq!(groups.len() + 1, expected.len());
    for (index, (name, steps)) in groups.iter().enumerate() {
        run_steps(&mut page, steps).unwrap();
        let expected = &expected[index + 1];
        if expected["navigated"] == true {
            assert_eq!(index + 1, groups.len(), "only the last group navigates");
            continue;
        }
        problems.extend(common::differences(
            name,
            &record(&mut page),
            expected,
            MENU_RECTANGLES,
            TOLERANCE,
        ));
    }
    (page, fetcher, problems)
}

/// A click on the item "Sport" of the side menu (`A > BUTTON > SPAN`, the button
/// has no form owner) follows the link: the page navigates to `/sport`, as in
/// Chromium.
#[test]
fn bbc_menu_sport_link_navigates() {
    let Some(dir) = fixture("bbc") else {
        eprintln!("skipped: fixtures/js/bbc is missing");
        return;
    };
    on_page_thread(move || {
        let (page, fetcher, problems) = menu_clicks(
            &dir,
            include_str!("data/bbc-menu-sport-steps.json"),
            include_str!("data/bbc-menu-sport-chromium.json"),
        );
        assert!(problems.is_empty(), "{}", problems.join("\n"));
        assert_eq!(page.url().unwrap().as_str(), MENU_SPORT);
        assert!(fetcher.urls().iter().any(|url| url == MENU_SPORT));
    });
}

/// A click on "Technology" (a button without a link) expands its sub-links; a click
/// on the sub-link "Artificial Intelligence" (the same structure as the items)
/// follows its link.
#[test]
fn bbc_menu_sub_link_navigates() {
    let Some(dir) = fixture("bbc") else {
        eprintln!("skipped: fixtures/js/bbc is missing");
        return;
    };
    on_page_thread(move || {
        let (page, fetcher, problems) = menu_clicks(
            &dir,
            include_str!("data/bbc-menu-technology-steps.json"),
            include_str!("data/bbc-menu-technology-chromium.json"),
        );
        assert!(problems.is_empty(), "{}", problems.join("\n"));
        assert_eq!(page.url().unwrap().as_str(), MENU_ARTIFICIAL_INTELLIGENCE);
        assert!(
            fetcher
                .urls()
                .iter()
                .any(|url| url == MENU_ARTIFICIAL_INTELLIGENCE)
        );
    });
}
