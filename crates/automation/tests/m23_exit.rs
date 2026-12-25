//! M23 step 9b, the exit test: each of the 9 works items of M23 (`docs/milestone-records.md`, "M23 plan":
//! WebGL2 and the voxel game "Sunvale"; target 16, `https://senko.net/vibecode-bench/2026/voxel-gpt-6.3-astra.html`)
//! against its tests, one module per item, with the verdict of the item. A module starts with the
//! map: the tests, the probe files and cases with the answer files, the tool runs (with the step
//! that ran them and the numbers), the hostile cases, the departures with their backlog lines, and
//! what no test checks. The pattern is `m22_exit.rs`.
//!
//! This file reads the repository's files only: it needs no Chromium, no network, no local
//! fixture and no GPU, so it runs in every build, also the default build without the feature
//! `webgl`. The tests that it names and that need the feature (`swb-web` and `swb-engine` with
//! `webgl`, the GPU process tests, the GUI tools) count as tests: the guards check that the named
//! function is a `#[test]` in its file (the source), not that it runs in this build.
//!
//! The tool runs are those of the steps that the maps name: step 8b (the NVIDIA GPU: items 1 and
//! 2), step 8c (the GUI frame rate, item 2) and step 9a (the other targets and the hostile set at
//! a7e2ced6: items 7 and 8). This step ran only the checks of item 8 (`just check`, `just
//! check-webgl`, `just check-media`) and no timing run and no run on the GPU.
//!
//! The macOS port keeps the maps, the verdicts and their numbers as the original has them at its
//! commit; the counts that the guards check are the port's own, which does more of WebGL (ADR 0180
//! to 0185): the score of item 4, the departures of the checker, its cases of
//! `webgl-design.json` (`mac!`) and the names of WebGL in workers.
//!
//! # Verdicts
//!
//! | Item | Verdict |
//! |------|---------|
//! | 1. The world on the NVIDIA GPU | met: the run of step 8b (RTX 3060, driver 620.70.06, release `webgl` build of aeb34522, Chromium 148 `--webgl gpu-egl`): the WebGL canvas equals Chromium's in every grid value of all ten views, the hashes of the WebGL canvas are equal, the game states are equal; the HUD canvas differs at 1 of 880 grid points; the owner's own look is item 9 |
//! | 2. The game plays | met with departures: the 11 cases of `voxel-game.json` and the 7 of `voxel-lock.json` equal Chromium on llvmpipe (click to start, the lock, mouse look, Escape and the pause menu, W A S D and Space, mine, place, wheel and digits, inventory, controls, pause, save and load); the GUI on a private Xvfb: `gui-voxel` 16 checks and `gui-pointer-lock` 28 checks pass; the budgets: start 2.55 s (budget 4 s), GUI 49.7 frames per second at 1280 x 720 (budget 30; 20.9 at scale 2); departures: 5 of the 31 pointer-lock cases (frames, `pointerrawupdate`, the time of the exit event), unaccelerated motion, `Confined` grab on X11; no test: a reload as a navigation, the sign and the feel of mouse look, Wayland (all item 9) |
//! | 3. llvmpipe, headless | met: `voxel_game.rs` compares the 11 + 7 cases on a real GPU process on llvmpipe with Chromium on llvmpipe (the ten views and the title frames: grid mean at most 0.5 and 1 % over 16, water views 3 and 7 %; measured bit for bit equal); `webgl.rs` of the engine compares 14 probe cases with 8 listed departures |
//! | 4. The shader checker and the Khronos score | met with departures: 762 of 769 compile statuses, 297 of 297 first error lines, 26 of 26 GLSL ES 1.00 rejections, 430 of 434 link statuses and the reflection (the ratchet `khronos-glsl3-scores.json`, a guard); the probe's shaders and programs equal Chromium's except 8 listed departures of ADR 0061 (GLSL ES 1.00, uniform blocks, `invariant` after a use, nesting 256); the page's shaders compile and link; 1,487 of 1,487 emitted shaders compile in Chromium and in the driver |
//! | 5. Robustness | met: 10 WebGL hostile cases (`webgl.py`, in `just check-webgl`), the GPU process tests (bad files and messages, context and channel limits, a channel that does not read, crash, hang and restart), the host's deadlines and blames, the memory limits, context loss and restore, the hostile inputs of the codec and the checker; not run on the GPU: the endless shader and the draw of 2^31-1 vertices |
//! | 6. The feature | met: default builds have no WebGL (`swb --gpu-process` exits with status 2, no WebGL names, `webgl` is not a default feature); the owner keeps the feature off by default (2026-12-24, item 9) |
//! | 7. The other targets | met: JavaScript off, all fixtures equal in the builds of 2c206756, of a7e2ced6 and of its `webgl` build and at or above `fixtures/scores.json`; JavaScript on, no fixture lower than at 2c206756, except the noise listed in the map; `js-osm-zagreb` sometimes gives an empty map under load, in the build of 2c206756 too (step 9c: 1 of 50 runs against 5 of 50, p = 0.20), so it is older than M23 and not WebGL code (backlog, "Flaky tests") |
//! | 8. The hostile set and the checks | met: the whole set at a7e2ced6 (step 9a): 859 cases, 814 ok, the 1 known failure (`nest-div-100000`), 43 skipped (media and WebGL; `just hostile-webgl` runs the 10 WebGL cases in `just check-webgl`), and `canvas-stroke-curve-spans` inactive at the 5 s limit in the full run and ok in 3 of 3 runs alone (it takes 4.5 to 4.8 s; load-sensitive); `just check` and `just check-webgl` of this commit pass, `just check-media` with one load-sensitive failure that passed alone (`an_abort_controller_cancels_a_late_fetch`; the roadmap's flaky list) |
//! | 9. The owner's try | met: the owner played the game in the GUI on the Wayland desktop (the release `webgl` build of a7e2ced6) and accepted target 16 (2026-12-24); the frame log: median 31 frames per second at 1280 x 860 after the first 35 s, 10 to 18 in the first 30 s (backlog, "Performance"); the feature stays off by default |
//!
//! # The tests of this file
//!
//! - [`guards::every_test_of_the_map_exists`]: each test that a map names is a `#[test]` that
//!   runs (the ignored ones as `#[ignore]` tests, each with its reason), each named file exists,
//!   and each hostile case is defined in its Python file.
//! - [`guards::every_probe_case_has_its_answer_and_a_test`]: every case of the 8 probe files that
//!   M23 added (`git diff --name-status 2c206756 a7e2ced6 -- tools/probes`) has the count of its
//!   map, Chromium's answer where a test reads it, and a test that names it or runs its whole file,
//!   or a reason (`backlog:` or `tool:`); the ten shots of the case `views`; the four steps of
//!   `voxel-cpu-steps.json`.
//! - [`guards::the_departure_tables_have_the_sizes_of_the_maps`]: the tables of departures of
//!   `webgl.rs` (engine), `pointer_lock.rs`, `voxel_game.rs` and `chromium.rs` (checker) have the
//!   sizes that the maps give, and the answers of `webgl.rs` (swb-web) the 39 compared cases.
//! - [`guards::the_hostile_cases_are_exactly_the_named_ones`]: the 10 cases of `webgl.py` and the
//!   4 of `pointer_lock.py` are exactly the named ones.
//! - [`guards::the_khronos_score_is_at_least_the_numbers_of_item_4`]: the committed score of the
//!   checker on the Khronos GLSL ES 3.00 tests has at least item 4's numbers.
//! - [`guards::the_scores_of_the_fixtures_are_at_least_the_ones_of_a7e2ced6`]: the rows of
//!   `fixtures/scores.json` that item 7 names.
//! - [`guards::webgl_is_not_a_default_feature`]: `crates/swb/Cargo.toml` has the feature `webgl`
//!   and no default feature turns it on; the justfile has the checks of the feature.

// Test helpers outside `#[test]` functions unwrap too.
#![allow(clippy::unwrap_used)]
// The module docs name `WebGL2RenderingContext`, `SwiftShader` and others as the text of the maps.
#![allow(clippy::doc_markdown)]

mod common;

/// A test (or a hostile case) that a map names: the file and the function.
type Named = (&'static str, &'static str);

/// Where Chromium's answer of a probe case is.
#[derive(Clone, Copy)]
enum Answer {
    /// `{"cases": [{"name": ..., "results": [rows]}]}` in this file.
    Cases(&'static str),
    /// An object with the case names as keys and a list of values in this file.
    Keyed(&'static str),
    /// `{"answers": {NAME: value}}` in `crates/web/tests/webgl/chromium-swiftshader.json`
    /// (`SwiftShader`).
    Swift,
    /// `crates/glsl/tests/data/chromium-webgl-design.json`: the list or object `key`, the entries
    /// with this `case` (none for the lists that are one case).
    Glsl(&'static str, Option<&'static str>),
    /// No committed answer that a test reads; the reason.
    Tool(&'static str),
}

/// The way a probe case is covered.
#[derive(Clone, Copy)]
enum Via {
    /// These tests.
    Tests(&'static [Named]),
    /// No test; the reason, which starts with `backlog:` or `tool:`.
    Gap(&'static str),
}

/// One case of a probe file with its answer and its cover.
struct Case {
    name: &'static str,
    answer: Answer,
    via: Via,
}

/// What runs the cases of a probe file.
enum Cover {
    /// These test files run the whole probe file with this answer for each case (the cases of
    /// `unanswered` have none, each with its reason).
    Whole {
        tests: &'static [&'static str],
        answer: Answer,
        unanswered: &'static [(&'static str, &'static str)],
    },
    /// Each case has its answer and its tests, or the reason that it has none.
    Each(&'static [Case]),
}

/// A probe file that an item owns: the number of its distinct cases and what runs them.
struct Probe {
    file: &'static str,
    count: usize,
    cover: Cover,
}

const fn case(name: &'static str, answer: Answer, via: Via) -> Case {
    Case { name, answer, via }
}

// The answer files.
const SWIFT: &str = "crates/web/tests/webgl/chromium-swiftshader.json";
const LLVMPIPE: &str = "crates/engine/tests/data/webgl-llvmpipe.json";
const VOXEL_ANSWERS: &str = "crates/engine/tests/data/voxel-game-llvmpipe.json";
const VOXEL_SWIFTSHADER: &str = "crates/engine/tests/data/voxel-game.json";
const LOCK_ANSWERS: &str = "crates/engine/tests/data/voxel-lock-llvmpipe.json";
/// The macOS port's cases of `webgl-design.json`: Chrome's answers on macOS.
const MAC: &str = "crates/engine/tests/data/webgl-chrome-mac.json";
const GLSL_DATA: &str = "crates/glsl/tests/data/chromium-webgl-design.json";

// The test files that many cases name.
const WEB: &str = "crates/web/tests/webgl.rs";
const WEB_UNIT: &str = "crates/web/src/webgl/tests.rs";
const ENGINE: &str = "crates/engine/tests/webgl.rs";
const ENGINE_MAC: &str = "crates/engine/tests/webgl_chrome_mac.rs";
const VOXEL: &str = "crates/automation/tests/voxel_game.rs";
const LOCK: &str = "crates/automation/tests/pointer_lock.rs";
const GLSL_CHROMIUM: &str = "crates/glsl/tests/chromium.rs";

// ----- Item 1: the world on the NVIDIA GPU -----

mod item1_world {
    //! Works item 1: the voxel page in the GUI with JavaScript on, on the NVIDIA GPU, renders the
    //! world as in Chromium (textured terrain, water, trees, sky with sun and stars, shadows, fog,
    //! day and night) under the page's HUD; frames at fixed camera positions match Chromium's
    //! within a tolerance. Verdict: **met** (the owner's own look is item 9).
    //!
    //! The tool run (step 8b, 2026-12-23): the release `webgl` build of aeb34522, on the RTX 3060
    //! (driver 620.70.06; the GPU process maps the NVIDIA EGL library and no `llvmpipe` or `swrast`
    //! library), against Chromium 148 with `--webgl gpu-egl` (the same driver through ANGLE):
    //! `probe --compact --webgl gpu-egl --with-swb --case views`. The ten views (`spawn-noon`,
    //! `water`, `trees`, `far`, `sun`, `sunset`, `night-stars`, `under-water`, `shadows`,
    //! `block-close`): the grid of the WebGL canvas (RGB at the middle of each square of 32 px) is
    //! equal in every value, the hashes of the WebGL canvas are equal, the game states are equal
    //! in all fields; the HUD canvas (Canvas 2D) differs at 1 of 880 grid points in nine views
    //! (mean 0.061), and its hash differs in all ten. The probe tool's own comparison marked the
    //! views `outside` (exit status 1); the report did not look into which value it judged, so
    //! the verdict rests on the grid values and states of the report, not on the tool. The
    //! tolerance is that of step 1 (testing.md, "Renderers and times of the voxel game": eight
    //! views mean at most 0.5 and 1 % over 16, the two water views 3 and 7 %); the run is far
    //! inside it. Step 5a had also drawn the world on the GPU by hand (2026-12-22), and step 2's
    //! experiment had found the canvas bit for bit Chromium's on both drivers.
    //!
    //! The tests ([`TESTS`]) are the llvmpipe form of the same views, which item 3 maps:
    //! `voxel_game.rs` runs the case `views` in the default test run of the WebGL build. No test
    //! runs on the GPU: the automated tests use llvmpipe only (ground rules: no code for a
    //! specific GPU).
    //!
    //! Departures: none for the world; the HUD canvas at one grid point (the rasterization of a
    //! drawing that Chromium and swb round differently; step 5a4b found it on llvmpipe too).
    //!
    //! What no test checks: the GPU (a tool run of step 8b, by hand), the page in the GUI window on
    //! the GPU with the eyes (item 9), the frames after step 8c's raster paths on the GPU (step 8c
    //! measured speed there, not the views; `just snapshot` and the differential tests show equal
    //! bytes of the canvas paths).

    use super::Named;

    pub(super) const TESTS: &[Named] = &[
        (
            "crates/automation/tests/voxel_game.rs",
            "the_voxel_game_matches_chromium_on_llvmpipe",
        ),
        (
            "crates/paint/src/raster/tests/image_fast.rs",
            "the_voxel_frame_equals_the_general_path",
        ),
    ];

    pub(super) const FILES: &[&str] = &[
        "fixtures/pages/sunvale/manifest.json",
        "fixtures/js/sunvale/manifest.json",
        "tools/probes/voxel-game.json",
        "crates/engine/tests/data/voxel-game.json",
        "docs/adr/0060-webgl2-architecture.md",
    ];

    /// The shots of the case `views` (the ten views).
    pub(super) const VIEWS: usize = 10;
}

// ----- Item 2: the game plays -----

mod item2_play {
    //! Works item 2: the game plays as in Chromium: a click starts it; pointer lock captures and
    //! hides the mouse, mouse look has no edge, and Esc frees the mouse and shows the pause menu;
    //! move (W, A, S, D, Space), mine, place, the hotbar (wheel, digits), inventory, controls,
    //! pause; a reload keeps the saved world; the budgets: the start at most 4 s, at least 30
    //! frames per second at 1280 x 720. Verdict: **met with departures**; the parts that no test
    //! checks are item 9's.
    //!
    //! Each part and what shows it:
    //!
    //! - A click starts the game: `voxel-game.json` `start-pause-resume` (the click, the veil and
    //!   the title, the first frames, `Escape`, the guide's button), and in the GUI `gui-voxel`
    //!   ("a click starts the game and locks the canvas", "the GUI grabbed the cursor").
    //! - Pointer lock captures the mouse: `voxel-lock.json` `click-locks` (the page's own request
    //!   on a click, with the browsers' lock), the 31 cases of `pointer-lock.json` (the API) and
    //!   `pointer_lock.rs` (the host that asks, the refusal, the activation rule); the GUI
    //!   hides the cursor and grabs it (`gui-pointer-lock`, 28 checks on a canvas page;
    //!   `gui-voxel`, 16 checks on the page). Mouse look: `voxel-lock.json` `lockmove-look` (three
    //!   `lockmove` motions turn the camera as in Chromium) and `gui-voxel` ("motion turns the
    //!   camera"). "No edge" is the grab: the cursor is held (X11 `Confined`, Wayland `Locked`),
    //!   so the motion has no edge; Xvfb shows only that the grab is requested and released.
    //! - Escape and the pause menu: `voxel-lock.json` `exit-pointer-lock`, `resume-click`,
    //!   `escape-locked` (headless: a key of the page), `lock-in-menu`, `menu-key-unlocks`;
    //!   `voxel-game.json` `start-pause-resume` and `pause-menu-boxes`; in the GUI "Escape releases
    //!   the grab and shows the pause menu without an Escape key for the page", "Resume locks
    //!   again" and "the loss of the focus pauses the game".
    //! - W A S D and Space: `voxel-game.json` `keys-move-look-menus` (`w`, `d`, `Space`, the arrow
    //!   keys that look, Shift as the sprint key: the key events of a modifier key alone, ADR
    //!   0062, `modifier-keys.json` 37 cases); in the GUI "W moves the player".
    //! - Mine and place: `mine-place` (a left button press and release on the aimed block, the
    //!   digit `4`, a drop with `q`; the calls and the state equal Chromium's).
    //! - The hotbar by wheel and digits, inventory, controls: `keys-move-look-menus` (the digits
    //!   `3` and `9`, three wheel steps, `h` for the controls, `e` for the inventory and its
    //!   reserve and recipe buttons); the wheel goes to the page while locked (`gui-pointer-lock`,
    //!   "the wheel goes to the page"; `pointer_lock.rs`).
    //! - Pause: the pause menu and the loss of the focus. (The case `adaptive-resolution`, the
    //!   resolution drop under a slow frame, belongs to the budgets.)
    //! - A reload keeps the saved world: `save-load` (a block mined, the Save and Load buttons,
    //!   the stored JSON `sunvale.world.1` and its keys, the world after the load equals
    //!   Chromium's). No test navigates and reads the stored world at the new page's start.
    //!
    //! The probe files: `voxel-game.json` (11 cases) and `voxel-lock.json` (7), with Chromium 148
    //! on llvmpipe (three identical runs of each, `voxel-game-llvmpipe.json` and
    //! `voxel-lock-llvmpipe.json`), run by `voxel_game.rs` against a GPU process on llvmpipe
    //! with the keys and the mouse through swb's input path; `pointer-lock.json` (31 cases, 30
    //! answers: `exit-then-request-same-task` changes between Chromium's runs) and
    //! `modifier-keys.json` (37), run by `pointer_lock.rs` against Chromium's answers
    //! (`tests/data/`); `voxel-frames.json` (6 timing cases) and `webgl-renderer.json` (1) are
    //! tools; `voxel-cpu-steps.json` is the steps of `animation-cpu sunvale`. The map of the cases
    //! is `probes::ALL`.
    //!
    //! Tool runs and numbers. Step 8b (release `webgl` build of aeb34522, RTX 3060, a quiet
    //! machine, medians of 3): the start (`probe --webgl gpu-egl --with-swb`) ends the first world
    //! frame at 2.55 s (the script until 0.80 s, the world's build 1.75 s; Chromium 0.38 s;
    //! budget 4 s); play in 30 s headless: idle 1,549 frames, walking 1,778 (Chromium 1,766 to
    //! 1,797); in the GUI (`gui-latency sunvale --js --trace voxel-play`, 1280 x 720 page area)
    //! 36.1 frames per second (budget 30). Step 8c (the raster paths for canvas images, release
    //! `webgl` build, the same commands): 49.7 frames per second at 1280 x 720, render median 7.1
    //! ms (14.2 before); at scale 2 (3.7 megapixels) 20.9 frames per second (11.0), render 19.4 ms.
    //! Step 6 made the page's Canvas 2D hand 8.6 to 10.4 ms a frame (34 to 39 before; Chromium
    //! 0.05 ms). Step 7b and 8a ran `gui-pointer-lock` and `gui-voxel` on a private Xvfb (the
    //! second on llvmpipe).
    //!
    //! Hostile: the four `pointer_lock_*` cases ([`HOSTILE`]): a request loop, many requests, the
    //! removal of the locked element, 5,000 motions with the exit.
    //!
    //! Departures: `DEPARTURES` of `pointer_lock.rs` (5: the time of the exit event, three cases
    //! of frames (swb locks for the top-level document only, ADR 0062), `pointerrawupdate`; ADR
    //! 0062 sections 3 and 8); the HUD canvas at one of 880 grid points; swb's motion is
    //! unaccelerated, Chromium's is accelerated (ADR 0062 section 8); X11 gets the `Confined`
    //! grab (backlog of step 7b); headless Chromium and swb grant a lock without an activation and
    //! keep it on Escape (ADR 0062 section 5).
    //!
    //! What no test checks (item 9): the sign of mouse look (Xvfb's XTEST pointer is absolute; the
    //! backlog item of step 8a), the feel of the motion and the Wayland path (`Locked`, the
    //! relative pointer); a reload as a navigation; the GUI window in play on a GPU against
    //! Chromium's window (`gui-voxel` compares the window with the GUI's frame in the pause menu
    //! only); the hotbar, mining and placing with real GUI input (the cases drive swb's input path
    //! headless); sound (not in M23).

    use super::Named;

    pub(super) const TESTS: &[Named] = &[
        (
            "crates/automation/tests/voxel_game.rs",
            "the_voxel_game_matches_chromium_on_llvmpipe",
        ),
        (
            "crates/automation/tests/voxel_game.rs",
            "the_voxel_game_with_the_pointer_lock_matches_chromium_on_llvmpipe",
        ),
        (
            "crates/automation/tests/pointer_lock.rs",
            "the_pointer_lock_cases_match_chromium",
        ),
        (
            "crates/automation/tests/pointer_lock.rs",
            "the_modifier_key_cases_match_chromium",
        ),
        (
            "crates/automation/tests/pointer_lock.rs",
            "a_host_that_asks_grants_and_sees_the_lock_end",
        ),
        (
            "crates/automation/tests/pointer_lock.rs",
            "a_refused_request_rejects_and_fires_the_error_event",
        ),
        (
            "crates/automation/tests/pointer_lock.rs",
            "the_user_ends_the_lock_and_the_next_request_needs_an_activation",
        ),
        (
            "crates/automation/tests/pointer_lock.rs",
            "a_host_that_asks_needs_the_focus_and_an_activation",
        ),
        (
            "crates/automation/tests/pointer_lock.rs",
            "the_loss_of_the_window_focus_ends_the_lock",
        ),
        (
            "crates/automation/tests/pointer_lock.rs",
            "clicks_and_the_wheel_go_to_the_locked_element",
        ),
        (
            "crates/automation/tests/pointer_lock.rs",
            "the_removal_of_the_locked_element_ends_the_lock",
        ),
        (
            "crates/automation/tests/pointer_lock.rs",
            "a_navigation_ends_the_lock",
        ),
        (
            "crates/automation/tests/pointer_lock.rs",
            "held_modifiers_reach_the_later_events",
        ),
        (
            "crates/automation/tests/pointer_lock.rs",
            "a_modifier_key_has_events_and_no_default_action",
        ),
        (
            "crates/automation/tests/pointer_lock.rs",
            "the_answer_of_the_host_and_the_exits_survive_a_full_queue",
        ),
        (
            "crates/canvas/src/image/tests.rs",
            "the_hand_of_the_voxel_game_equals_the_general_path",
        ),
        (
            "crates/paint/src/raster/tests/image_fast.rs",
            "the_voxel_frame_equals_the_general_path",
        ),
    ];

    /// The reproduction of the game's frame for profiles (step 8c): ignored, run by hand under
    /// callgrind.
    pub(super) const IGNORED: &[(Named, &str)] = &[(
        (
            "crates/engine/tests/canvas_2d.rs",
            "voxel_frame_reproduction",
        ),
        "a reproduction for profiles: counted with callgrind, 132 M instructions a frame at scale 1 before step 8c, 26 M after",
    )];

    pub(super) const FILES: &[&str] = &[
        "tools/swbtools/gui_voxel.py",
        "tools/swbtools/gui_pointer_lock.py",
        // Their scenario tests skip unless `SWB_WEBGL_BINARY` names a binary, which no recipe
        // sets: the GUI runs of steps 7b and 8a were runs by hand.
        "tools/tests/test_gui_voxel.py",
        "tools/tests/test_gui_pointer_lock.py",
        "tools/probes/voxel-init.js",
        "tools/probes/voxel-measure.js",
        "tools/probes/voxel-stub.js",
        "docs/adr/0062-pointer-lock-and-modifier-keys.md",
    ];

    pub(super) use super::hostile::POINTER_LOCK as HOSTILE;
}

// ----- Item 3: llvmpipe, headless -----

mod item3_llvmpipe {
    //! Works item 3: without a GPU (Mesa's llvmpipe) the page renders the same world, slower; the
    //! automated tests run there, headless, and compare frames with Chromium's. Verdict: **met**.
    //!
    //! The tests ([`TESTS`]): `voxel_game.rs` runs the page's HTML with the init script
    //! `voxel-init.js` (virtual frames, seeded `Math.random`, `preserveDrawingBuffer` and the call
    //! counter), in virtual time, with a GPU process of its own on llvmpipe, and compares: the game
    //! state and the WebGL calls (per method and draw, the bytes) of the 67 snapshots exactly
    //! (`DEPARTURES` is empty), the grid of the WebGL canvas `world` and of the HUD canvas `fx` of
    //! the ten views and the title frames within the tolerance of step 1 (mean at most 0.5 and 1 %
    //! over 16; water views 3 and 7 %), the boxes of the pause menu within 1 px, the page's
    //! screenshot at points within 8 values. The same bytes of Chromium's canvas were measured
    //! equal in three runs of step 1b and in step 5a4b. `webgl.rs` of the engine runs the probe
    //! cases with a real GPU process and Chromium's answers on llvmpipe: the sizes of the drawing
    //! buffer, the present and the reads, `readPixels`, a screenshot, texture uploads and
    //! copies, image sources, renderbuffers and blits, queries and syncs (14 cases, 8 listed
    //! departures). `gpu_process*.rs` draw state, textures and framebuffers on llvmpipe and check
    //! pixels. The map of the cases is `probes::ALL`.
    //!
    //! Tool runs: step 2's experiment (the WebGL canvas bit for bit Chromium's on llvmpipe in all
    //! ten views); step 5a4b (all 11 cases equal); step 8a (the 7 lock cases equal, the 11 cases
    //! with the stub did not change). The test `the_voxel_game_matches_chromium_on_llvmpipe` ran
    //! in `just test-webgl` at each step from 5a4b.
    //!
    //! Departures: `DEPARTURES` of `engine/tests/webgl.rs` (8): the drawing buffer of 5000 x 5000
    //! (swb 4939 x 4939 by the memory rule of ADR 0060 section 4) and the resized one,
    //! `readBuffer(NONE)` of the drawing buffer, two query result codes (sync timing of a timer
    //! task), three canvas conversions of texture uploads (ADR 0060 sections 14 to 20 list them).
    //!
    //! What no test checks: the speed on llvmpipe (the tests run in virtual time; llvmpipe's
    //! frames take longer than the GPU's and no budget is set for it), Chromium on its default
    //! SwiftShader (the exit tests use llvmpipe on both sides, which is the same driver; the
    //! answers on SwiftShader of the validation cases are item 5's and item 4's).

    use super::Named;

    pub(super) const TESTS: &[Named] = &[
        (
            "crates/automation/tests/voxel_game.rs",
            "the_voxel_game_matches_chromium_on_llvmpipe",
        ),
        (
            "crates/automation/tests/voxel_game.rs",
            "the_voxel_game_with_the_pointer_lock_matches_chromium_on_llvmpipe",
        ),
        (
            "crates/engine/tests/webgl.rs",
            "the_sizes_of_the_drawing_buffer",
        ),
        (
            "crates/engine/tests/webgl.rs",
            "the_present_and_the_reads_of_a_canvas",
        ),
        (
            "crates/engine/tests/webgl.rs",
            "read_pixels_reads_the_drawing_buffer_and_framebuffers",
        ),
        (
            "crates/engine/tests/webgl.rs",
            "a_small_read_into_a_large_view_writes_only_its_pixel",
        ),
        (
            "crates/engine/tests/webgl.rs",
            "a_screenshot_shows_the_drawn_canvases",
        ),
        (
            "crates/engine/tests/webgl.rs",
            "texture_uploads_and_copies_read_back_through_draws",
        ),
        (
            "crates/engine/tests/webgl.rs",
            "image_sources_upload_their_pixels",
        ),
        (
            "crates/engine/tests/webgl.rs",
            "renderbuffers_blits_and_layers_read_back",
        ),
        (
            "crates/engine/tests/webgl.rs",
            "query_results_and_syncs_come_in_a_later_task",
        ),
        (
            "crates/web/tests/webgl_voxel.rs",
            "the_voxel_page_loads_and_draws_a_frame",
        ),
        (
            "crates/web/tests/webgl_gpu.rs",
            "a_page_draws_through_the_gpu_process",
        ),
        (
            "crates/swb/tests/gpu_process.rs",
            "the_frame_image_is_the_drawn_pixels_top_row_first",
        ),
        (
            "crates/swb/tests/gpu_process_state.rs",
            "blending_and_culling",
        ),
        (
            "crates/swb/tests/gpu_process_framebuffers.rs",
            "a_multisample_renderbuffer_is_resolved_with_a_blit",
        ),
    ];

    pub(super) const FILES: &[&str] = &[
        "tools/probes/voxel-init.js",
        "crates/engine/tests/data/voxel-game-llvmpipe.json",
        "crates/engine/tests/data/voxel-lock-llvmpipe.json",
        "crates/engine/tests/data/webgl-llvmpipe.json",
        "crates/automation/tests/common/game_probe.rs",
    ];
}

// ----- Item 4: the shader checker and the Khronos score -----

mod item4_checker {
    //! Works item 4: every shader goes through swb's own GLSL ES 3.00 checker before the driver
    //! sees it; the checker accepts the page's shaders, rejects invalid shaders with a compile
    //! status and log as Chromium's, and has a score on the shader tests of the Khronos WebGL
    //! conformance suite (the score must not drop, as test262). Verdict: **met with departures**.
    //!
    //! The score (step 4, `crates/glsl/tests/data/khronos-glsl3-scores.json`, `just glsl-scores
    //! [--update] [--list]`; the test `recorded_compiles_and_links` fails when a count drops).
    //! The data (`khronos-glsl3.json`) are Chromium's verdicts on the 60 pages of
    //! `conformance2/glsl3` (commit 39443210, MIT license, notice in
    //! `KHRONOS-WEBGL-LICENSE.txt`): 795 compiles (769 GLSL ES 3.00, 26 GLSL ES 1.00) and 447 links
    //! (434 GLSL ES 3.00), recorded on SwiftShader and on llvmpipe (`just webgl-cts-record`).
    //! The numbers: 762 of 769 compile statuses equal Chromium's (the 7 others use uniform
    //! blocks, rejected on purpose); 297 of 297 compiles that both reject fail at the same line
    //! (in 292 the first message is Chromium's text); 26 of 26 GLSL ES 1.00 compiles rejected;
    //! 430 of 434 link statuses equal (the 4 others need uniform blocks); of the 427 links that
    //! both make, the attribute and uniform locations are equal in all, the reflection equal in
    //! all but 7 (Chromium drops statements without effect before it decides static use). With
    //! uniform blocks and GLSL ES 1.00 (this port, ADR 0180): 769 of 769, 26 of 26 statuses of
    //! GLSL ES 1.00, 434 of 434 links, 431 that both make. The
    //! guard [`super::guards::the_khronos_score_is_at_least_the_numbers_of_item_4`] reads the
    //! file.
    //!
    //! The probe cases of the checker (`webgl-design.json`, answers in
    //! `crates/glsl/tests/data/chromium-webgl-design.json`, both renderers, kept once where they
    //! agree): `compile` (35 shaders), `front-end` (84), `semantics` (105), `version-position`
    //! (20), `macro-underscores` (7), `link` (16 programs) and `link-rules` (75 programs, with the
    //! reflection); step 4b measured 161 of 180 compiles equal to the first error and step 4c
    //! 229 of 237 (the probe's shaders), step 4d 92 programs with the status, log and reflection
    //! equal. `chromium.rs` runs them (`verdicts_equal_chromium`, `links_equal_chromium`, the
    //! listed departures must still hold). The page's own shaders: `sunvale.rs` (the two
    //! programs compile and link).
    //!
    //! The emitted text: every emitted shader of the recorded and probe programs compiles in
    //! Chromium (1,487 of 1,487) and every emitted program links (467 of 467), on llvmpipe and
    //! SwiftShader (step 4d); the driver in swb's GPU process compiles and links every shader
    //! that the checker emits (1,020 cases, 1,487 shaders, 0 failures: step 5a2,
    //! `the_driver_compiles_and_links_every_shader_that_the_checker_accepts`). A driver that
    //! rejects an emitted shader makes the program "not linked" with a `warn!` (ADR 0061 section
    //! 7).
    //!
    //! Hostile shaders (`hostile.rs`, 2 MiB stack): deep parentheses and blocks, macro bombs (the
    //! review found nested calls of function-like macros outside the token budget, now counted),
    //! deep macros and conditionals, long sources and tokens, many declarations, deep structs,
    //! garbage and every prefix of a shader, call chains of 4,096 and recursion cycles, arrays of
    //! 2^31-1 elements, large constant folding, many names, many uniforms at link, long names,
    //! deep expressions in the emitter: a verdict without a panic. The review of step 4c
    //! generated 23,280 valid shaders (every operator and type pair, all swizzles, constructors,
    //! built-in signatures, the texture functions over 15 sampler types): no false rejection.
    //! The case `webgl_many_programs` ([`super::item5_robustness::HOSTILE`]) runs shaders through the browser.
    //!
    //! Departures (`DEPARTURES` of `chromium.rs`, 3 entries; ADR 0061 sections 2, 9 and 10; the
    //! original has 8, because it has no GLSL ES 1.00 and no uniform blocks, which this port does,
    //! ADR 0180): `invariant` after a use is an error (1; Mesa
    //! rejects it behind llvmpipe, SwiftShader accepts it), and one nesting limit of 256 for
    //! parentheses and blocks (2; Chromium accepts 300). The compile log has Chromium's form
    //! but only the first error. The texel offset limits are SwiftShader's (-8 to 7; llvmpipe
    //! accepts -32 to 31: the cases 791 and 792 of the data).
    //!
    //! What no test checks: the later errors of a log, and the score on a different conformance commit.

    use super::Named;

    pub(super) const TESTS: &[Named] = &[
        ("crates/glsl/tests/chromium.rs", "verdicts_equal_chromium"),
        ("crates/glsl/tests/chromium.rs", "every_listed_case_exists"),
        ("crates/glsl/tests/chromium.rs", "links_equal_chromium"),
        (
            "crates/glsl/tests/khronos.rs",
            "recorded_compiles_and_links",
        ),
        ("crates/glsl/tests/khronos.rs", "emitted_text_checks_again"),
        (
            "crates/glsl/tests/sunvale.rs",
            "the_voxel_page_shaders_compile",
        ),
        (
            "crates/glsl/tests/sunvale.rs",
            "the_voxel_page_programs_link",
        ),
        (
            "crates/glsl/tests/hostile.rs",
            "deep_parentheses_and_blocks",
        ),
        ("crates/glsl/tests/hostile.rs", "macro_bomb"),
        (
            "crates/glsl/tests/hostile.rs",
            "nested_macro_arguments_are_counted",
        ),
        ("crates/glsl/tests/hostile.rs", "garbage_gives_a_verdict"),
        (
            "crates/glsl/tests/hostile.rs",
            "every_prefix_gives_a_verdict",
        ),
        (
            "crates/glsl/tests/hostile.rs",
            "call_chains_and_recursion_cycles",
        ),
        ("crates/glsl/tests/hostile.rs", "huge_arrays"),
        (
            "crates/glsl/tests/hostile.rs",
            "constant_folding_work_is_bounded",
        ),
        (
            "crates/glsl/tests/hostile.rs",
            "many_uniforms_and_attributes_at_link",
        ),
        (
            "crates/glsl/tests/hostile.rs",
            "deep_expressions_in_the_emitter",
        ),
        (
            "crates/swb/tests/gpu_process_shaders.rs",
            "the_driver_compiles_and_links_every_shader_that_the_checker_accepts",
        ),
        (
            "crates/web/tests/webgl.rs",
            "links_and_reflection_through_scripts",
        ),
        ("crates/web/tests/webgl.rs", "program_calls_through_scripts"),
    ];

    /// The test that writes the probe file of the emitted shaders for Chromium (step 4d).
    pub(super) const IGNORED: &[(Named, &str)] = &[(
        ("crates/glsl/tests/khronos.rs", "emitted_text_probe"),
        "writes a probe file for Chromium (`swbtools probe --webgl`), by hand",
    )];

    pub(super) const FILES: &[&str] = &[
        "crates/glsl/tests/data/khronos-glsl3.json",
        "crates/glsl/tests/data/khronos-glsl3-scores.json",
        "crates/glsl/tests/data/chromium-webgl-design.json",
        "crates/glsl/tests/data/KHRONOS-WEBGL-LICENSE.txt",
        "tools/swbtools/webgl_cts.py",
        "tools/swbtools/webgl_cts_wrapper.js",
        "docs/adr/0061-glsl-shader-checker.md",
    ];

    /// The numbers of the score that item 4 names, with their totals: the committed file must
    /// have at least each count (key, least).
    pub(super) const SCORE: &[(&str, u64)] = &[
        ("compile_status", 769),
        ("first_error_line", 297),
        ("es100_status", 26),
        ("link_status", 434),
        ("links_es100_status", 13),
        ("attribute_locations", 431),
        ("uniform_locations", 431),
        ("frag_data_locations", 431),
        ("reflection_attributes", 431),
        ("reflection_uniforms", 424),
    ];

    /// The totals of the score (the number of the compiles and links that the data hold).
    pub(super) const TOTALS: &[(&str, u64)] =
        &[("compiles", 769), ("links", 434), ("both_link", 431)];
}

// ----- Item 5: robustness -----

mod item5_robustness {
    //! Works item 5: hostile pages (huge buffers and textures, many contexts, very large draws,
    //! endless shaders) do not crash or hang swb; memory and draw time have limits; a lost or
    //! hung context gives the page `webglcontextlost`; the browser keeps running. Verdict:
    //! **met**.
    //!
    //! The limits (ADR 0060 sections 3, 6 and 13): 1 GiB per page and 2 GiB per browser (the
    //! textures, buffers, renderbuffers and the drawing buffers, the images times the samples), 16
    //! contexts per page and 32 per host, caps on objects and on the retained shader text (64
    //! MiB), sizes of 16384, a draw index range check against the browser's copy of every element
    //! array buffer, robust buffer access required, a 5 s deadline on a flush after which the
    //! GPU process is killed, `webglcontextlost` and a restart, 3 blames per page and 5 process
    //! ends per session turn WebGL off, and the GPU process's data limit (`RLIMIT_DATA`: its size
    //! after the start plus 3 GiB; step 5a4b, found by the hostile cases).
    //!
    //! The tests ([`TESTS`]): the browser's limits (`webgl/tests.rs`: `memory_limits_give_out_of_
    //! memory`, `the_host_limit_covers_all_pages`, `the_seventeenth_context_loses_the_oldest`,
    //! `a_full_host`, the buffer cap, a failing sink loses the context); the host's deadlines and
    //! blames (`gpu-ipc` `host/tests.rs`: a late reply ends the process and blames the page, the
    //! page with the oldest request takes the blame, three blames, five ends, a send to a process
    //! that does not read, a malformed reply, another build); the GPU process (`gpu_process.rs`: a
    //! bad record loses its context only, a crash and a new process, an endless shader ended by
    //! the deadline, the process ends with its browser, wrong binaries; `gpu_process_hostile.rs`:
    //! bad files and messages end their channel only, the context limit, a second open of an id,
    //! the channel limit, a channel that does not read); the codec's hostile inputs (`codec_hostile.rs`:
    //! `hostile_records_give_their_errors`, `hostile_messages_give_their_errors`, 90 hostile
    //! inputs each with its error) and framing (`framing.rs`); the engine (`webgl.rs`: a context
    //! lost and restored after `preventDefault`, an endless shader loses the context and the
    //! page goes on); `swb-web` (the lost context stays lost without a restore, reports come
    //! between tasks); `swb-gl-ffi` (`driver.rs`, feature `driver-tests`, not in `just check`: no
    //! read or write past the computed size, a draw refused without a buffer).
    //!
    //! The hostile cases ([`HOSTILE`], `tools/swbtools/hostile_cases/webgl.py`, 10, in `just
    //! hostile-webgl` and so in `just check-webgl`): buffers and textures past the memory limit,
    //! texture uploads, framebuffers and queries, 1,000 contexts, a draw of 2^31 vertices, an
    //! endless shader, loss and restore in a loop, many programs and resizes in a loop. They
    //! found four faults in step 5a4b (the driver's memory had no bound, a passed deadline was
    //! noticed only at the page's next task, each resize reached the GPU process, the
    //! context-limit warning was logged per context), fixed there. The reviews of steps 5a2 to
    //! 5a3a found blame going to the page that noticed a hang first, sends without a deadline, a
    //! lost context that kept its copies of element array buffers while the budget counted them
    //! as free; all fixed with tests.
    //!
    //! Tool runs: step 5a4b (the 8 hostile cases on llvmpipe: no panic, no hang, memory within the
    //! limits, the page goes on), step 5b2 and 5b3 (one case each), and on the NVIDIA GPU
    //! (2026-12-22, owner's agreement): the memory cases pass with the GPU process far under its
    //! limit. Not run on the GPU: the endless shader and the draw of 2^31-1 vertices (they can
    //! freeze the desktop); the case results on llvmpipe are the evidence for them. Step 9a's
    //! hostile run skips the 10 cases (they need the WebGL build).
    //!
    //! Departures: Chromium draws with an index of 2^31-1, swb refuses above 2^30-1 (WebGL 2);
    //! the limits are the lower of Chromium's two software renderers' (ADR 0060 section 6).
    //!
    //! What no test checks: the endless shader and the very large draw on the GPU, a driver that
    //! hangs in a way that the deadline cannot see, the machine's own out-of-memory, a GPU
    //! process that the system refuses to start (the host test uses a fake process).

    use super::Named;

    pub(super) const TESTS: &[Named] = &[
        (
            "crates/web/src/webgl/tests.rs",
            "memory_limits_give_out_of_memory",
        ),
        (
            "crates/web/src/webgl/tests.rs",
            "the_host_limit_covers_all_pages",
        ),
        (
            "crates/web/src/webgl/tests.rs",
            "the_seventeenth_context_loses_the_oldest",
        ),
        ("crates/web/src/webgl/tests.rs", "a_full_host"),
        ("crates/web/src/webgl/tests.rs", "the_buffer_cap"),
        (
            "crates/web/src/webgl/tests.rs",
            "a_failing_sink_loses_the_context",
        ),
        (
            "crates/web/src/webgl/tests.rs",
            "lost_contexts_keep_no_element_copies",
        ),
        (
            "crates/web/tests/webgl.rs",
            "a_lost_context_comes_back_after_prevent_default",
        ),
        (
            "crates/web/tests/webgl.rs",
            "a_lost_context_stays_lost_without_a_restore",
        ),
        ("crates/web/tests/webgl.rs", "reports_come_between_tasks"),
        (
            "crates/gpu-ipc/src/host/tests.rs",
            "a_late_reply_ends_the_process_and_blames_the_page",
        ),
        (
            "crates/gpu-ipc/src/host/tests.rs",
            "the_page_with_the_oldest_request_is_blamed_not_the_one_that_notices",
        ),
        (
            "crates/gpu-ipc/src/host/tests.rs",
            "three_blames_end_webgl_for_the_page_until_it_navigates",
        ),
        (
            "crates/gpu-ipc/src/host/tests.rs",
            "five_ends_turn_webgl_off_for_the_session",
        ),
        (
            "crates/gpu-ipc/src/host/tests.rs",
            "a_send_to_a_process_that_does_not_read_ends_at_the_deadline",
        ),
        (
            "crates/gpu-ipc/src/host/tests.rs",
            "a_malformed_reply_ends_the_process",
        ),
        (
            "crates/gpu-ipc/src/host/tests.rs",
            "a_process_that_is_not_ready_turns_webgl_off",
        ),
        (
            "crates/gpu-ipc/tests/codec_hostile.rs",
            "hostile_records_give_their_errors",
        ),
        (
            "crates/gpu-ipc/tests/codec_hostile.rs",
            "hostile_messages_give_their_errors",
        ),
        (
            "crates/gpu-ipc/tests/framing.rs",
            "hostile_frames_give_their_errors",
        ),
        (
            "crates/gpu-ipc/tests/framing.rs",
            "received_files_without_seals_or_of_another_size_are_refused",
        ),
        (
            "crates/swb/tests/gpu_process.rs",
            "a_bad_record_loses_its_context_only",
        ),
        (
            "crates/swb/tests/gpu_process.rs",
            "a_crash_loses_the_contexts_and_a_new_process_starts",
        ),
        (
            "crates/swb/tests/gpu_process.rs",
            "an_endless_shader_is_ended_by_the_deadline",
        ),
        (
            "crates/swb/tests/gpu_process.rs",
            "the_gpu_process_ends_with_its_browser",
        ),
        (
            "crates/swb/tests/gpu_process.rs",
            "wrong_binaries_give_errors_that_name_the_path_and_the_cause",
        ),
        (
            "crates/swb/tests/gpu_process_hostile.rs",
            "bad_files_and_bad_messages_end_their_channel_only",
        ),
        (
            "crates/swb/tests/gpu_process_hostile.rs",
            "the_context_limit_ends_the_context_only",
        ),
        (
            "crates/swb/tests/gpu_process_hostile.rs",
            "a_second_open_of_an_id_does_not_end_the_first_channel",
        ),
        (
            "crates/swb/tests/gpu_process_hostile.rs",
            "the_channel_limit_ends_the_new_channel_only",
        ),
        (
            "crates/swb/tests/gpu_process_hostile.rs",
            "a_channel_that_does_not_read_ends_alone",
        ),
        (
            "crates/engine/tests/webgl.rs",
            "a_lost_context_is_restored_after_prevent_default",
        ),
        (
            "crates/engine/tests/webgl.rs",
            "a_shader_that_does_not_end_loses_the_context_and_the_page_goes_on",
        ),
        (
            "crates/gl-ffi/tests/driver.rs",
            "uploads_read_exactly_the_computed_bytes",
        ),
        (
            "crates/gl-ffi/tests/driver.rs",
            "a_draw_is_refused_when_the_driver_has_no_buffer",
        ),
    ];

    pub(super) const FILES: &[&str] = &[
        "crates/gpu-ipc/src/limits.rs",
        "crates/web/src/webgl/limits.rs",
        "docs/adr/0060-webgl2-architecture.md",
    ];

    pub(super) use super::hostile::WEBGL as HOSTILE;
}

// ----- Item 6: the feature -----

mod item6_feature {
    //! Works item 6: WebGL is a Cargo feature, as `media` is; default builds have no WebGL and
    //! behave as today; the owner decides at the end of M23 whether the feature is on by default.
    //! Verdict: **met**; the owner keeps the feature off by default (2026-12-24, item 9).
    //!
    //! What shows it. The feature `webgl` of `swb` is `["dep:swb-gpu", "swb-engine/webgl"]` and no
    //! default feature turns it on ([`super::guards::webgl_is_not_a_default_feature`]); `swb-web`
    //! and `swb-engine` have their own `webgl` features; the interface definitions gate on the
    //! extended attribute `[SwbFeature=webgl]`, which puts `#[cfg]` on the generated code (the
    //! tests of `swb-webidl`), so a default build has no WebGL names (`no_webgl_names` runs in the
    //! default build; in the WebGL build of this port workers have them too, ADR 0183:
    //! `a_worker_has_the_webgl_names`); `swb --gpu-process` in a default build exits with status 2 and a message
    //! (`a_default_build_has_no_gpu_process`); the GPU process refuses other command lines. A
    //! default build links no GL library and loads none (the C libraries are loaded at run time,
    //! only by the GPU process). `just check` builds and tests the default build; `just
    //! check-webgl` builds the WebGL build, runs its clippy, cargo-deny, tests on llvmpipe and the
    //! WebGL hostile cases; `just check-media` and `just check-webgl` are separate by commit as ADR
    //! 0060 section 9 and CLAUDE.md say. The targets' scores in a default build did not change
    //! (item 7).
    //!
    //! Departures: none. The owner keeps the feature off by default, as `media`: a build with
    //! `webgl` needs EGL and an OpenGL ES 3.0 driver at run time (a build without a driver gets no
    //! context: `getContext` returns `null`). `just build-full` and `just run-full` build with
    //! every feature of `swb`, `webgl` included.
    //!
    //! What no test checks: a default build on a machine without a driver is not different from
    //! one with; the build of the release package with the feature (not made).

    use super::Named;

    pub(super) const TESTS: &[Named] = &[
        ("crates/web/tests/webgl_off.rs", "no_webgl_names"),
        ("crates/web/tests/webgl.rs", "a_worker_has_the_webgl_names"),
        (
            "crates/swb/tests/gpu_process_flag.rs",
            "a_default_build_has_no_gpu_process",
        ),
        (
            "crates/swb/tests/gpu_process_flag.rs",
            "the_gpu_process_refuses_other_command_lines",
        ),
    ];

    pub(super) const FILES: &[&str] = &[
        "crates/swb/Cargo.toml",
        "crates/web/idl/webgl.idl",
        "crates/web/idl/pointerlock.idl",
        "justfile",
    ];
}

// ----- Item 7: the other targets -----

mod item7_targets {
    //! Works item 7: the other targets keep their scores with JavaScript on and off, in builds
    //! with and without WebGL; OpenStreetMap (target 8) draws its MapLibre thumbnails and vector
    //! maps with WebGL; they are measured, not required. Verdict: **met** (the empty map of
    //! `js-osm-zagreb` under load is older than M23: step 9c).
    //!
    //! The runs of step 9a (release builds in the persistent review worktree; `compare --all` for
    //! JavaScript off and `swbtools compare --js --all` for JavaScript on; the second build is the
    //! default build of a7e2ced6, the third its `webgl` build on llvmpipe; the first is the build of
    //! 2c206756, the M23 plan commit, from step 8a). Step 8a ran 240a8f48 in the same way.
    //!
    //! - JavaScript off (`compare --all`, 14 fixtures; 13 in the first build, which has no
    //!   `sunvale`): the three builds equal in every value; every value equal to or higher than
    //!   `fixtures/scores.json` (the guard
    //!   [`super::guards::the_scores_of_the_fixtures_are_at_least_the_ones_of_a7e2ced6`] reads the
    //!   file; no `--update-scores`).
    //! - JavaScript on (`compare --js --all`; cells geometry / pixels): `js-ars-technica`
    //!   0.9956 / 0.9980, `js-bbc` 1.0000 / 0.9978, `js-craigslist-posting` 1.0000 / 0.9994,
    //!   `js-craigslist-search` 0.0000 / 0.8754 (four scripts that its fixture lacks),
    //!   `js-github-swb` 1.0000 / 0.9988, `js-hacker-news` 1.0000 / 0.9986,
    //!   `js-onefm-chilloutlounge` 0.9978 / 0.9993, `js-senko-clock` 1.0000 / 0.9996,
    //!   `js-senko-net` 1.0000 / 0.9990, `js-super-on-and-off-road` 1.0000 / 0.9852 to 0.9855,
    //!   `js-videojs` 0.9300 / 0.8847 (no media in these builds), `js-videojs-player` 0.9300 /
    //!   0.9322, `js-wikipedia-web-browser` 0.9991 / 0.9979: the same in the three builds. The
    //!   differences between runs and builds are noise: `js-senko-rts` has random maps (pixels
    //!   0.7459 to 0.7600 and 0.9972 to 0.9986 in every build, `targets.md`), `js-ars-technica`
    //!   varies in its pixels between 0.9980 and 0.9990 (the A/B `uid`), `js-super-on-and-off-road`
    //!   0.9852 to 0.9864. `compare --js` reports `git-kernel-org-challenge` and `sunvale` as
    //!   having no reference with JavaScript on and exits with 1 for that reason.
    //! - `js-osm-zagreb` gave an empty map (geometry 0.8082, pixels 0.4974, 23 of 25 tiles
    //!   missing) in 1 run of the default build of a7e2ced6 (step 9a) and in 1 of the `webgl`
    //!   build of 240a8f48 (step 8a, beside a full `just check`); otherwise 1.0000 / 0.9982. Step
    //!   9c ran the default builds of 2c206756 and a7e2ced6 in turns (`compare --js osm-zagreb`):
    //!   without added load 5 of 5 each passed; under 16 busy processes 2c206756 failed 1 of 50
    //!   runs and a7e2ced6 5 of 50 (two-sided Fisher exact p = 0.20). So the failure is older than
    //!   M23, needs load, and is not WebGL code (the default build has none; the page asks for no
    //!   WebGL 2 context); the sample does not show that M23 changed its rate. In a failing run the
    //!   map container has its full box, the style sheets and scripts came before the first tile,
    //!   and the page requests only the first of the 24 tiles. The same symptom appeared in the
    //!   test `osm_zagreb` under load in step 5a3b. Backlog: roadmap, "Flaky tests", the item of
    //!   `compare --js osm-zagreb`.
    //! - The WebGL of the other targets: no other target creates a WebGL 2 context. OpenStreetMap's
    //!   MapLibre asks for `webgl`, `experimental-webgl`, `webkit-3d` and `moz-webgl`, all `null`
    //!   (WebGL 1 is not in M23), so its layer thumbnails stay empty as before and the map draws
    //!   through the path of before; Ars Technica asks for `experimental-webgl`. The Transport Map
    //!   shows no tiles in Chromium either. A debug-log run of the JavaScript-on fixtures in the
    //!   `webgl` build started no GPU process and logged no GPU error.
    //!
    //! The interaction tests of the targets run in `just check` (they are in [`FILES`]):
    //! `ars_technica.rs`, `bbc.rs`, `craigslist_posting.rs`, `github_swb.rs`, `hacker_news.rs`,
    //! `osm_gaps.rs`, `osm_zagreb.rs`, `race_game.rs`, `rts_game.rs`, `videojs.rs`,
    //! `videojs_player.rs`, `wikipedia_web_browser.rs`, `youtube_watch.rs` (these two need local
    //! fixtures and skip without them) and `onefm.rs`; the ratchet of the JavaScript-off rows is
    //! `fixture_scores.rs` in `swb-engine`.
    //!
    //! What no test checks: the live pages (not run in M23), the comparison of the layer
    //! thumbnails of OpenStreetMap against Chromium's WebGL output, `compare --js` of the
    //! fixtures without a Chromium reference (`git-kernel-org-challenge`, `sunvale`: the game's
    //! own cases are item 3), and the cause of the empty map.

    use super::Named;

    pub(super) const TESTS: &[Named] = &[(
        "crates/engine/tests/fixture_scores.rs",
        "fixture_geometry_scores_do_not_regress",
    )];

    pub(super) const FILES: &[&str] = &[
        "crates/automation/tests/ars_technica.rs",
        "crates/automation/tests/bbc.rs",
        "crates/automation/tests/craigslist_posting.rs",
        "crates/automation/tests/github_swb.rs",
        "crates/automation/tests/hacker_news.rs",
        "crates/automation/tests/osm_gaps.rs",
        "crates/automation/tests/osm_zagreb.rs",
        "crates/automation/tests/race_game.rs",
        "crates/automation/tests/rts_game.rs",
        "crates/automation/tests/videojs.rs",
        "crates/automation/tests/videojs_player.rs",
        "crates/automation/tests/wikipedia_web_browser.rs",
        "crates/automation/tests/youtube_watch.rs",
        "crates/automation/tests/onefm.rs",
        "fixtures/scores.json",
    ];

    /// The rows of `fixtures/scores.json` at a7e2ced6: the fixture, geometry, pixels. A row must
    /// not fall below them. They are the rows of the end of M22 and the row of `sunvale` (M23
    /// step 1).
    pub(super) const SCORES: &[(&str, f64, f64)] = &[
        ("ars-technica", 1.0000, 0.9991),
        ("bbc", 1.0000, 0.9987),
        ("craigslist-posting", 1.0000, 0.9994),
        ("github-swb", 1.0000, 0.9992),
        ("hacker-news", 1.0000, 0.9988),
        ("osm-zagreb", 1.0000, 0.9993),
        ("senko-clock", 1.0000, 0.9998),
        ("senko-net", 1.0000, 0.9989),
        ("senko-rts", 1.0000, 0.9996),
        ("sunvale", 1.0000, 0.9996),
        ("super-on-and-off-road", 1.0000, 1.0000),
        ("videojs", 1.0000, 0.9999),
        ("wikipedia-web-browser", 0.9977, 0.9948),
        ("youtube-watch", 1.0000, 0.9950),
    ];
}

// ----- Item 8: the hostile set and the checks -----

mod item8_hostile {
    //! Works item 8: the hostile set and the checks pass (`just check`, `just check-media`, and
    //! the checks of the WebGL build). Verdict: **met**.
    //!
    //! The run of the whole set (step 9a, `just hostile`, the default release build of a7e2ced6,
    //! output `out/m23-s9a/hostile.log`): 859 cases, 814 ok, the 1 known failure
    //! (`nest-div-100000`), 43 skipped (the media cases, which `just hostile-media` runs, and the
    //! WebGL cases, which `just hostile-webgl` runs) and 1 inactive:
    //! `canvas-stroke-curve-spans` did not print its `canvas done` line within the 5 s script
    //! limit (561 MiB), and 3 of 3 runs alone were ok (4.6 s, 825 to 827 MiB). The case takes 4.5
    //! to 4.8 s alone since M19 and failed the same way under load in M22 step 3.4: it is
    //! load-sensitive, not a regression (the orchestrator adds it to the roadmap's flaky list).
    //! The rerun rule counts it as a pass.
    //!
    //! The map: M23 has 14 hostile cases in two files of `tools/swbtools/hostile_cases/`:
    //! `webgl.py` (10; the 8 of step 5a4b, `webgl_texture_uploads` of step 5b2 and
    //! `webgl_framebuffers_and_queries` of step 5b3): item 5; `pointer_lock.py` (4, step 7a): item
    //! 2. [`super::guards::the_hostile_cases_are_exactly_the_named_ones`] checks that each file has
    //! exactly the cases that the maps name, so a new case needs an entry. The WebGL cases run
    //! with the WebGL build and the GPU process on llvmpipe (`webgl=True`, `env`: the case
    //! option of step 5a4b), a default build skips them. The hostile cases of the shader checker
    //! are Rust tests (item 4).
    //!
    //! The checks of the commit of this exit test: `just check` and `just check-webgl` pass;
    //! `just check-media` passes except `slow_replay.rs`
    //! `an_abort_controller_cancels_a_late_fetch`, a load-sensitive test of the roadmap's flaky
    //! list that passed alone (CLAUDE.md, "Checks"). The commit message of 65d5e0a3 records them;
    //! this file reads files and cannot check them.
    //!
    //! What no test checks: the result of the run (a timing run of the release binary), and
    //! the WebGL cases in the default hostile run (skipped there).

    use super::Named;

    /// Every M23 hostile case that the maps name, by file: the prefix of the case names and the
    /// case count of the file.
    pub(super) const FILES: &[(&str, &str, usize)] = &[
        ("tools/swbtools/hostile_cases/webgl.py", "webgl_", 10),
        (
            "tools/swbtools/hostile_cases/pointer_lock.py",
            "pointer_lock_",
            4,
        ),
    ];

    pub(super) const TESTS: &[Named] = &[];
}

// ----- Item 9: the owner's try -----

mod item9_owner {
    //! Works item 9: the owner's try in the GUI. Verdict: **met**: the owner played the voxel
    //! page in the GUI of the release `webgl` build of a7e2ced6 on the Wayland desktop and found
    //! that it works; the owner accepted target 16 on 2026-12-24 and keeps the feature `webgl`
    //! off by default (item 6). The GUI's frame log of the try (`RUST_LOG=swb::gui=debug`):
    //! after the first 35 s a median of 31 frames per second at 1280 x 860 (21 to 41 apart from
    //! two seconds), render median 8.6 ms; in the first 30 s 10 to 18, with the page's own work
    //! at about 80 % of the time (backlog, "Performance"). The parts of items 1 and 2 that no
    //! test checks are in their maps; the try covers them as far as the owner played.
}

/// The probe cases of M23 with their answers and covers (items 2, 3, 4 and 5).
mod probes {
    use super::{
        Answer::{Cases, Glsl, Keyed, Swift, Tool},
        Case, Cover, ENGINE, ENGINE_MAC, GLSL_CHROMIUM, LLVMPIPE, LOCK, LOCK_ANSWERS, MAC, Probe,
        VOXEL, VOXEL_ANSWERS, Via, WEB, WEB_UNIT, case,
    };

    const GPU: &str = "crates/swb/tests/gpu_process.rs";

    /// Item 2: the voxel page's cases, `voxel_game.rs` runs both files.
    const VOXEL_GAME: Probe = Probe {
        file: "tools/probes/voxel-game.json",
        count: 11,
        cover: Cover::Whole {
            tests: &[VOXEL],
            answer: Cases(VOXEL_ANSWERS),
            unanswered: &[],
        },
    };

    const VOXEL_LOCK: Probe = Probe {
        file: "tools/probes/voxel-lock.json",
        count: 7,
        cover: Cover::Whole {
            tests: &[VOXEL],
            answer: Cases(LOCK_ANSWERS),
            unanswered: &[],
        },
    };

    const POINTER_LOCK: Probe = Probe {
        file: "tools/probes/pointer-lock.json",
        count: 31,
        cover: Cover::Whole {
            tests: &[LOCK],
            answer: Keyed("crates/automation/tests/data/pointer-lock.json"),
            unanswered: &[(
                "exit-then-request-same-task",
                "Chromium's answer changes from run to run (the event of the first lock sometimes comes after the exit); the case runs in the probe tool with `--with-swb`",
            )],
        },
    };

    const MODIFIER_KEYS: Probe = Probe {
        file: "tools/probes/modifier-keys.json",
        count: 37,
        cover: Cover::Whole {
            tests: &[LOCK],
            answer: Keyed("crates/automation/tests/data/modifier-keys.json"),
            unanswered: &[],
        },
    };

    const TIMING: &str = "tool: a timing case in real time (`probe --webgl gpu-egl --with-swb`, step 8b; the numbers are in item 2's map); no test runs it";

    /// The timing cases of step 1 and 8b.
    const VOXEL_FRAMES: Probe = Probe {
        file: "tools/probes/voxel-frames.json",
        count: 6,
        cover: Cover::Each(&[
            case(
                "start",
                Tool("none: measured, not compared"),
                Via::Gap(TIMING),
            ),
            case(
                "play-idle-30s",
                Tool("none: measured, not compared"),
                Via::Gap(TIMING),
            ),
            case(
                "play-walk-30s",
                Tool("none: measured, not compared"),
                Via::Gap(TIMING),
            ),
            case(
                "start-stub",
                Tool("none: measured, not compared"),
                Via::Gap(TIMING),
            ),
            case(
                "play-idle-30s-stub",
                Tool("none: measured, not compared"),
                Via::Gap(TIMING),
            ),
            case(
                "play-walk-30s-stub",
                Tool("none: measured, not compared"),
                Via::Gap(TIMING),
            ),
        ]),
    };

    const RENDERER: Probe = Probe {
        file: "tools/probes/webgl-renderer.json",
        count: 1,
        cover: Cover::Each(&[case(
            "renderer",
            Tool(
                "the renderer string, version and limits of each `--webgl` renderer (testing.md); read by hand",
            ),
            Via::Gap(
                "tool: it reads the renderer, the version and the limits of Chromium for the table in testing.md; swb has no renderer string to compare (VENDOR `WebKit`, RENDERER `WebKit WebGL`, ADR 0060 section 3)",
            ),
        )]),
    };

    // The cases of `webgl-design.json`, in the order of the file.
    const SYNC: Via = Via::Tests(&[
        (ENGINE, "query_results_and_syncs_come_in_a_later_task"),
        (WEB, "query_sync_output_and_uniform_calls_through_scripts"),
    ]);
    const LOSS: Via = Via::Tests(&[
        (ENGINE, "a_lost_context_is_restored_after_prevent_default"),
        (WEB, "a_lost_context_comes_back_after_prevent_default"),
        (WEB, "a_lost_context_stays_lost_without_a_restore"),
    ]);
    const COMPILE: Via = Via::Tests(&[(GLSL_CHROMIUM, "verdicts_equal_chromium")]);
    const LINKS: Via = Via::Tests(&[(GLSL_CHROMIUM, "links_equal_chromium")]);

    /// One case of `webgl-design.json` that a test of `swb-web` compares with SwiftShader's
    /// answer.
    macro_rules! swift {
        ($name:literal, $test:literal $(,)?) => {
            case($name, Swift, Via::Tests(&[(WEB, $test)]))
        };
    }

    /// One case of `webgl-design.json` that the engine's test compares with llvmpipe's answer.
    macro_rules! llvmpipe {
        ($name:literal, $test:literal $(,)?) => {
            case($name, Cases(LLVMPIPE), Via::Tests(&[(ENGINE, $test)]))
        };
    }

    /// One case of `webgl-design.json` that the macOS port added (ADR 0180 to 0183).
    macro_rules! mac {
        ($name:literal, $test:literal $(,)?) => {
            case($name, Cases(MAC), Via::Tests(&[(ENGINE_MAC, $test)]))
        };
    }

    const fn shaders(name: &'static str) -> Case {
        case(name, Glsl("compile", Some(name)), COMPILE)
    }

    const DESIGN: Probe = Probe {
        file: "tools/probes/webgl-design.json",
        count: 84,
        cover: Cover::Each(&[
            case(
                "limits",
                Tool(
                    "Chromium's limits on both software renderers; swb takes the lower of the two (ADR 0060 section 6); the table is in the ADR and in `limits.rs`",
                ),
                Via::Tests(&[(WEB_UNIT, "get_parameter_answers")]),
            ),
            case(
                "contexts",
                Swift,
                Via::Tests(&[(WEB, "contexts_and_their_attributes")]),
            ),
            llvmpipe!("drawing-buffer-0x0", "the_sizes_of_the_drawing_buffer"),
            llvmpipe!("drawing-buffer-8193x100", "the_sizes_of_the_drawing_buffer"),
            llvmpipe!("drawing-buffer-20000x20", "the_sizes_of_the_drawing_buffer"),
            llvmpipe!("drawing-buffer-70000x10", "the_sizes_of_the_drawing_buffer"),
            llvmpipe!(
                "drawing-buffer-5000x5000",
                "the_sizes_of_the_drawing_buffer"
            ),
            case(
                "drawing-buffer-8192x8192",
                Tool(
                    "Chromium refuses WebGL for the rest of its page after this size: no answer to compare",
                ),
                Via::Gap(
                    "tool: the case makes Chromium refuse WebGL for the rest of the page, so it is a case of its own that only records that fact (testing.md); the rule of the sizes is tested with the other five",
                ),
            ),
            case(
                "context-count",
                Tool("the count 16 is `PAGE_CONTEXTS` (ADR 0060 section 6)"),
                Via::Tests(&[(WEB_UNIT, "the_seventeenth_context_loses_the_oldest")]),
            ),
            case("context-loss", Cases(LLVMPIPE), LOSS),
            swift!("errors", "errors_through_scripts"),
            case("compile", Glsl("compile", Some("compile")), COMPILE),
            case("link", Glsl("link", None), LINKS),
            case(
                "reflection",
                Glsl("reflection", None),
                Via::Tests(&[
                    (WEB, "links_and_reflection_through_scripts"),
                    (GLSL_CHROMIUM, "links_equal_chromium"),
                ]),
            ),
            case(
                "sync-and-queries",
                Tool(
                    "Chromium's order of fence and query results (one task later; ADR 0060 section 3): the facts are in the tests' expected values",
                ),
                SYNC,
            ),
            case(
                "preserve-drawing-buffer",
                Tool(
                    "the facts of ADR 0060 section 4 (the buffer is cleared after the present without the attribute); `present-reads` has the answers",
                ),
                Via::Tests(&[
                    (ENGINE, "the_present_and_the_reads_of_a_canvas"),
                    (
                        GPU,
                        "preserve_drawing_buffer_false_clears_after_the_present",
                    ),
                ]),
            ),
            swift!("buffers-and-ranges", "draw_calls_through_scripts"),
            shaders("version-position"),
            shaders("macro-underscores"),
            case(
                "detached-canvas",
                Tool(
                    "a canvas outside the document is never cleared by `preserveDrawingBuffer: false` (ADR 0060 section 4); `present-reads` has the answers",
                ),
                Via::Tests(&[(ENGINE, "the_present_and_the_reads_of_a_canvas")]),
            ),
            shaders("front-end"),
            shaders("semantics"),
            case("link-rules", Glsl("link_rules", None), LINKS),
            swift!("prototype", "the_interfaces_are_chromiums"),
            swift!("state-calls", "state_calls_through_scripts"),
            swift!("buffer-calls", "buffer_calls_through_scripts"),
            swift!("parameters", "parameters_through_scripts"),
            case(
                "not-done-calls",
                Tool(
                    "what Chromium does for the members that the original does not do; this port does them",
                ),
                Via::Gap(
                    "tool: every member is done here (ADR 0180, 0181), so no test needs the case; the cases of `webgl-chrome-mac.json` and `tests_uniform_buffers.rs` test the members",
                ),
            ),
            swift!("program-calls", "program_calls_through_scripts"),
            swift!("uniform-calls", "uniform_calls_through_scripts"),
            swift!("texture-calls", "texture_calls_through_scripts"),
            swift!("framebuffer-calls", "framebuffer_calls_through_scripts"),
            swift!("draw-calls", "draw_calls_through_scripts"),
            case(
                "canvas-upload",
                Swift,
                Via::Gap(
                    "tool: the answer records the texel values of a 2D canvas upload (straight by default, premultiplied and flipped by the unpack parameters); no swb test reads it (testing.md): `image-sources` (step 5b2) tests the conversions of image sources, with 3 listed departures",
                ),
            ),
            llvmpipe!("present-reads", "the_present_and_the_reads_of_a_canvas"),
            llvmpipe!("present-resize", "the_present_and_the_reads_of_a_canvas"),
            llvmpipe!(
                "present-screenshot",
                "a_screenshot_shows_the_drawn_canvases"
            ),
            llvmpipe!(
                "read-pixels",
                "read_pixels_reads_the_drawing_buffer_and_framebuffers"
            ),
            swift!("state-calls-5b", "fixed_function_state_through_scripts"),
            swift!(
                "stencil-consistency",
                "fixed_function_state_through_scripts"
            ),
            swift!("clear-buffer-calls", "clear_buffer_through_scripts"),
            swift!("buffer-sub-calls", "buffer_ranges_through_scripts"),
            swift!(
                "vertex-attrib-calls",
                "vertex_attributes_and_arrays_through_scripts"
            ),
            swift!(
                "instanced-calls",
                "vertex_attributes_and_arrays_through_scripts"
            ),
            swift!(
                "attrib-types",
                "vertex_attributes_and_arrays_through_scripts"
            ),
            swift!(
                "vertex-array-calls",
                "vertex_attributes_and_arrays_through_scripts"
            ),
            swift!("tex-image-calls", "tex_image_calls_through_scripts"),
            swift!("tex-image-3d-calls", "tex_image_calls_through_scripts"),
            swift!("copy-tex-calls", "copy_tex_calls_through_scripts"),
            swift!(
                "compressed-calls",
                "compressed_and_sampler_calls_through_scripts"
            ),
            swift!(
                "sampler-calls",
                "compressed_and_sampler_calls_through_scripts"
            ),
            swift!(
                "sampler-draws",
                "compressed_and_sampler_calls_through_scripts"
            ),
            llvmpipe!("image-sources", "image_sources_upload_their_pixels"),
            llvmpipe!(
                "texture-pixels",
                "texture_uploads_and_copies_read_back_through_draws"
            ),
            swift!(
                "renderbuffer-calls",
                "renderbuffer_and_layer_calls_through_scripts"
            ),
            swift!(
                "framebuffer-renderbuffer-calls",
                "renderbuffer_and_layer_calls_through_scripts",
            ),
            swift!(
                "framebuffer-texture-params",
                "renderbuffer_and_layer_calls_through_scripts",
            ),
            swift!(
                "framebuffer-layer-calls",
                "renderbuffer_and_layer_calls_through_scripts",
            ),
            swift!(
                "blit-calls",
                "blit_invalidate_and_format_calls_through_scripts"
            ),
            swift!(
                "invalidate-calls",
                "blit_invalidate_and_format_calls_through_scripts"
            ),
            swift!(
                "internalformat-calls",
                "blit_invalidate_and_format_calls_through_scripts",
            ),
            swift!(
                "query-calls",
                "query_sync_output_and_uniform_calls_through_scripts",
            ),
            swift!(
                "sync-calls",
                "query_sync_output_and_uniform_calls_through_scripts",
            ),
            swift!(
                "output-types",
                "query_sync_output_and_uniform_calls_through_scripts",
            ),
            swift!(
                "uniform-indices",
                "query_sync_output_and_uniform_calls_through_scripts",
            ),
            llvmpipe!("blit-pixels", "renderbuffers_blits_and_layers_read_back"),
            llvmpipe!(
                "query-sync-results",
                "query_results_and_syncs_come_in_a_later_task"
            ),
            mac!(
                "bitmap-sources",
                "bitmaps_and_offscreen_canvases_upload_their_pixels"
            ),
            mac!("video-sources", "a_video_uploads_the_frame_that_it_shows"),
            mac!(
                "source-check-order",
                "a_source_without_pixels_is_the_first_error"
            ),
            mac!("extension-list", "the_extensions_and_their_objects"),
            mac!("ext-float", "the_float_extensions_change_the_formats"),
            mac!("ext-misc", "the_extensions_of_the_browser"),
            mac!(
                "ext-compressed",
                "compressed_textures_follow_the_rules_of_their_family"
            ),
            mac!(
                "ext-compressed-2",
                "compressed_textures_follow_the_rules_of_their_family"
            ),
            mac!("pbo", "transfers_through_pixel_buffers"),
            mac!("pbo-2", "transfers_through_pixel_buffers"),
            mac!("read-formats", "transfers_through_pixel_buffers"),
            mac!("tf", "transform_feedback_follows_the_rules_of_a_capture"),
            mac!("tf-2", "transform_feedback_follows_the_rules_of_a_capture"),
            mac!("tf-3", "transform_feedback_follows_the_rules_of_a_capture"),
            mac!(
                "tf-uniform-buffers",
                "transform_feedback_meets_the_uniform_buffers"
            ),
            mac!(
                "webgl1-newer",
                "a_webgl1_context_has_the_sources_and_no_newer_buffer_targets"
            ),
            mac!(
                "storage",
                "the_drawing_buffer_takes_storage_and_a_color_space"
            ),
        ]),
    };

    /// All the probe files of M23 that hold cases, with the item that owns each: 2 (the game and
    /// the lock), 3, 4 and 5 (`webgl-design.json`: its cases are split by their names, the items'
    /// maps say which).
    pub(super) const ALL: &[(&str, &Probe)] = &[
        ("item 2", &VOXEL_GAME),
        ("item 2", &VOXEL_LOCK),
        ("item 2", &POINTER_LOCK),
        ("item 2", &MODIFIER_KEYS),
        ("item 2", &VOXEL_FRAMES),
        ("items 3, 4 and 5", &DESIGN),
        ("item 2", &RENDERER),
    ];

    /// The probe files that M23 added, as `git diff --name-status 2c206756 a7e2ced6 --
    /// tools/probes` lists the `.json` files; `voxel-cpu-steps.json` is a list of steps, not of
    /// cases.
    pub(super) const FILES: &[&str] = &[
        "tools/probes/modifier-keys.json",
        "tools/probes/pointer-lock.json",
        "tools/probes/voxel-cpu-steps.json",
        "tools/probes/voxel-frames.json",
        "tools/probes/voxel-game.json",
        "tools/probes/voxel-lock.json",
        "tools/probes/webgl-design.json",
        "tools/probes/webgl-renderer.json",
    ];

    /// The steps of `voxel-cpu-steps.json` (start the game, keep the player alive).
    pub(super) const CPU_STEPS: usize = 4;
}

/// The hostile cases that the maps name, by item: the function names of the Python files.
mod hostile {
    use super::Named;

    const WEBGL_PY: &str = "tools/swbtools/hostile_cases/webgl.py";
    const POINTER_PY: &str = "tools/swbtools/hostile_cases/pointer_lock.py";

    pub(super) const WEBGL: &[Named] = &[
        (WEBGL_PY, "webgl_buffers_past_the_memory_limit"),
        (WEBGL_PY, "webgl_textures_past_the_memory_limit"),
        (WEBGL_PY, "webgl_texture_uploads"),
        (WEBGL_PY, "webgl_framebuffers_and_queries"),
        (WEBGL_PY, "webgl_1000_contexts"),
        (WEBGL_PY, "webgl_draw_of_2_31_vertices"),
        (WEBGL_PY, "webgl_endless_shader"),
        (WEBGL_PY, "webgl_lost_and_restored_in_a_loop"),
        (WEBGL_PY, "webgl_many_programs"),
        (WEBGL_PY, "webgl_resizes_in_a_loop"),
    ];

    pub(super) const POINTER_LOCK: &[Named] = &[
        (POINTER_PY, "pointer_lock_loop"),
        (POINTER_PY, "pointer_lock_many"),
        (POINTER_PY, "pointer_lock_remove"),
        (POINTER_PY, "pointer_lock_motion"),
    ];
}

mod guards {
    //! The guards of the file (the module docs of the file).

    use std::collections::{BTreeMap, BTreeSet};

    use serde_json::Value;

    use super::{
        Answer, Case, Cover, Named, Probe, Via, item1_world as i1, item2_play as i2,
        item3_llvmpipe as i3, item4_checker as i4, item5_robustness as i5, item6_feature as i6,
        item7_targets as i7, item8_hostile as i8, probes,
    };
    use crate::common::exit_guards::{
        check_hostile_files, probe_cases, read, table_entries, test_problem,
    };
    use crate::common::repo_root;

    /// The tests and files of every map.
    fn all() -> Vec<(&'static str, &'static [Named], &'static [&'static str])> {
        vec![
            ("item 1", i1::TESTS, i1::FILES),
            ("item 2", i2::TESTS, i2::FILES),
            ("item 3", i3::TESTS, i3::FILES),
            ("item 4", i4::TESTS, i4::FILES),
            ("item 5", i5::TESTS, i5::FILES),
            ("item 6", i6::TESTS, i6::FILES),
            ("item 7", i7::TESTS, i7::FILES),
            ("item 8", i8::TESTS, &[]),
        ]
    }

    /// The hostile cases that the maps name.
    fn hostile() -> Vec<(&'static str, &'static [Named])> {
        vec![("item 2", i2::HOSTILE), ("item 5", i5::HOSTILE)]
    }

    /// Each test that a map names is defined in its file as a test that runs (the ignored tests
    /// as tests with `#[ignore]`, each with its reason), each file exists, and each hostile case
    /// is defined in its Python file.
    #[test]
    fn every_test_of_the_map_exists() {
        let mut problems = Vec::new();
        for (item, tests, files) in all() {
            for (file, name) in tests {
                test_problem(item, file, name, false, &mut problems);
            }
            for file in files {
                if !repo_root().join(file).is_file() {
                    problems.push(format!("{item}: the file {file} is missing"));
                }
            }
        }
        for (item, ignored) in [("item 2", i2::IGNORED), ("item 4", i4::IGNORED)] {
            for ((file, name), reason) in ignored {
                assert_ne!(*reason, "");
                test_problem(item, file, name, true, &mut problems);
            }
        }
        for (item, cases) in hostile() {
            assert!(!cases.is_empty(), "{item} names no hostile case");
            for (file, name) in cases {
                test_problem(item, file, name, false, &mut problems);
            }
        }
        assert!(problems.is_empty(), "{}", problems.join("\n"));
    }

    /// The parsed JSON files that the guards read, by path.
    #[derive(Default)]
    struct Files(BTreeMap<&'static str, Value>);

    impl Files {
        fn get(&mut self, file: &'static str) -> &Value {
            self.0.entry(file).or_insert_with(|| {
                // The probe tool writes `NaN` and `Infinity` for values that JSON lacks.
                let text = read(file)
                    .replace("-Infinity", "null")
                    .replace("Infinity", "null")
                    .replace("NaN", "null");
                serde_json::from_str(&text).expect("answers are JSON")
            })
        }
    }

    /// The entries of the list or object `key` of the shader data with this `case` (every entry
    /// of the list for `None`).
    fn glsl_entries(files: &mut Files, key: &str, case: Option<&str>) -> usize {
        let data = files.get(super::GLSL_DATA);
        match &data[key] {
            Value::Array(list) => list
                .iter()
                .filter(|e| case.is_none_or(|c| e["case"] == c))
                .count(),
            Value::Object(object) => object.len(),
            _ => 0,
        }
    }

    /// Whether the case `name` has Chromium's answer of the kind `answer`, as a problem text if
    /// it has not.
    fn answer_problem(files: &mut Files, name: &str, answer: Answer) -> Option<String> {
        match answer {
            Answer::Cases(file) => {
                let parsed = files.get(file);
                let found = parsed["cases"]
                    .as_array()
                    .expect("answers have cases")
                    .iter()
                    .find(|a| a["name"] == name);
                match found {
                    None => Some(format!("{name} has no answer in {file}")),
                    Some(a) if a["results"].as_array().is_none_or(Vec::is_empty) => {
                        Some(format!("{name}: the answer in {file} has no rows"))
                    }
                    Some(_) => None,
                }
            }
            Answer::Keyed(file) => match files.get(file)[name].as_array() {
                Some(values) if !values.is_empty() => None,
                _ => Some(format!("{name} has no values in {file}")),
            },
            Answer::Swift => match &files.get(super::SWIFT)["answers"][name] {
                Value::Null => Some(format!("{name} has no answer on SwiftShader")),
                _ => None,
            },
            Answer::Glsl(key, case) => (glsl_entries(files, key, case) == 0)
                .then(|| format!("{name}: no entry of {key} {case:?} in the shader data")),
            Answer::Tool(reason) => {
                assert_ne!(reason, "", "{name}");
                None
            }
        }
    }

    /// The answer files that name answers by the case: the cases of `Answer::Swift` and
    /// `Answer::Cases` are read by the tests that name them, so the quoted name must appear in
    /// one of their files.
    fn read_by_tests(case: &Case) -> bool {
        matches!(case.answer, Answer::Swift | Answer::Cases(_))
    }

    /// Each case has a covering test that exists, or a reason that says `backlog:` or `tool:`.
    fn cover_problems(
        label: &str,
        names: &[String],
        each: &[Case],
        problems: &mut Vec<String>,
        files: &mut Files,
    ) {
        for name in names {
            let Some(case) = each.iter().find(|c| c.name == name) else {
                problems.push(format!("{label}: {name} has no test and no reason"));
                continue;
            };
            if let Some(problem) = answer_problem(files, name, case.answer) {
                problems.push(format!("{label}: {problem}"));
            }
            match case.via {
                Via::Gap(reason) => {
                    if !(reason.starts_with("backlog:") || reason.starts_with("tool:")) {
                        problems.push(format!("{label}: {name}: the reason has no kind: {reason}"));
                    }
                }
                Via::Tests(tests) => {
                    assert!(!tests.is_empty(), "{name}");
                    for (file, test) in tests {
                        test_problem(label, file, test, false, problems);
                    }
                    if read_by_tests(case)
                        && !tests
                            .iter()
                            .any(|(file, _)| read(file).contains(&format!("\"{name}\"")))
                    {
                        problems.push(format!("{label}: no test file of {name} names the case"));
                    }
                }
            }
        }
        for case in each {
            if !names.iter().any(|n| n == case.name) {
                problems.push(format!(
                    "{label}: the cover lists {}, which is no case",
                    case.name
                ));
            }
        }
    }

    /// Checks one probe: the count, the answers and the cover.
    fn check_probe(label: &str, probe: &Probe, problems: &mut Vec<String>, files: &mut Files) {
        let mut names = probe_cases(probe.file);
        names.sort_unstable();
        names.dedup();
        let label = format!("{label} {}", probe.file);
        if names.len() != probe.count {
            problems.push(format!(
                "{label} has {} cases, the exit test expects {}: update it",
                names.len(),
                probe.count
            ));
        }
        match &probe.cover {
            Cover::Whole {
                tests,
                answer,
                unanswered,
            } => {
                for name in &names {
                    match unanswered.iter().find(|(n, _)| n == name) {
                        Some((_, reason)) => assert_ne!(*reason, "", "{name}"),
                        None => {
                            if let Some(problem) = answer_problem(files, name, *answer) {
                                problems.push(format!("{label}: {problem}"));
                            }
                        }
                    }
                }
                for (name, _) in *unanswered {
                    if !names.iter().any(|n| n == name) {
                        problems.push(format!("{label}: {name} is no case"));
                    }
                }
                for test in *tests {
                    let source = read(test);
                    // The source names the path of the file (`include_str!`, or the docs of
                    // the test that read it).
                    let short = probe.file.trim_start_matches("tools/probes/");
                    if !source.contains(probe.file) && !source.contains(short) {
                        problems.push(format!("{label}: {test} does not name the file"));
                    }
                }
            }
            Cover::Each(each) => cover_problems(&label, &names, each, problems, files),
        }
    }

    /// Every case of the M23 probe files has the count of its map, Chromium's answer where a
    /// test reads it, and a test (or a reason), and the probe files of the maps are the M23 ones.
    #[test]
    fn every_probe_case_has_its_answer_and_a_test() {
        let mut problems = Vec::new();
        let mut files = Files::default();
        let mut mapped: BTreeSet<&str> = BTreeSet::new();
        for (item, probe) in probes::ALL {
            mapped.insert(probe.file);
            check_probe(item, probe, &mut problems, &mut files);
        }
        // `voxel-cpu-steps.json` is a list of steps for `animation-cpu`, not of cases.
        mapped.insert("tools/probes/voxel-cpu-steps.json");
        let steps: Value = serde_json::from_str(&read("tools/probes/voxel-cpu-steps.json"))
            .expect("the steps are JSON");
        assert_eq!(
            steps.as_array().map(Vec::len),
            Some(probes::CPU_STEPS),
            "voxel-cpu-steps.json changed: update item 2"
        );
        let expected: BTreeSet<&str> = probes::FILES.iter().copied().collect();
        for file in expected.difference(&mapped) {
            problems.push(format!("{file} belongs to no item"));
        }
        for file in mapped.difference(&expected) {
            problems.push(format!("{file} is no M23 probe file"));
        }
        // The Chromium answers of step 1 (SwiftShader) hold the same cases of the voxel page.
        let mut names = probe_cases("tools/probes/voxel-game.json");
        names.sort_unstable();
        for name in &names {
            if let Some(problem) =
                answer_problem(&mut files, name, Answer::Cases(super::VOXEL_SWIFTSHADER))
            {
                problems.push(format!("item 3: {problem}"));
            }
        }
        // The ten views of item 1: the shots of the case `views`.
        let probe: Value =
            serde_json::from_str(&read("tools/probes/voxel-game.json")).expect("probe is JSON");
        let views = probe["cases"]
            .as_array()
            .and_then(|cases| cases.iter().find(|c| c["name"] == "views"))
            .and_then(|c| c["steps"].as_array())
            .map_or(0, |steps| {
                steps.iter().filter(|s| s.get("shot").is_some()).count()
            });
        assert_eq!(
            views,
            i1::VIEWS,
            "the case `views` has other shots: update item 1"
        );
        assert!(problems.is_empty(), "{}", problems.join("\n"));
    }

    /// The tables of departures have the sizes that the maps give: a new departure needs an
    /// entry in the map (the reason and its backlog line).
    #[test]
    fn the_departure_tables_have_the_sizes_of_the_maps() {
        assert_eq!(
            table_entries("crates/engine/tests/webgl.rs", "DEPARTURES"),
            8,
            "item 3: DEPARTURES of the engine's webgl.rs"
        );
        assert_eq!(
            table_entries("crates/automation/tests/pointer_lock.rs", "DEPARTURES"),
            5,
            "item 2: DEPARTURES of pointer_lock.rs"
        );
        assert_eq!(
            table_entries("crates/automation/tests/voxel_game.rs", "DEPARTURES"),
            0,
            "item 3: DEPARTURES of voxel_game.rs"
        );
        assert_eq!(
            table_entries("crates/glsl/tests/chromium.rs", "DEPARTURES"),
            3,
            "item 4: DEPARTURES of chromium.rs"
        );
        // The comparisons of `swb-web`: one `check_case` call per case (and its definition),
        // with the departures as arguments (the reasons are in the calls).
        let calls = read("crates/web/tests/webgl.rs")
            .matches("check_case(")
            .count();
        assert_eq!(
            calls - 1,
            39,
            "item 5: the cases that webgl.rs of swb-web compares"
        );
        let answers = read("crates/web/tests/webgl/chromium-swiftshader.json");
        let parsed: Value = serde_json::from_str(&answers).unwrap();
        assert_eq!(
            parsed["answers"].as_object().map(serde_json::Map::len),
            Some(40),
            "the answers on SwiftShader: 39 compared and `canvas-upload`"
        );
    }

    /// The cases of each Python file of M23 are exactly the named ones, and the files have the
    /// counts of the maps (no helper has a decorator, every case has one).
    #[test]
    fn the_hostile_cases_are_exactly_the_named_ones() {
        let named: Vec<&Named> = hostile().into_iter().flat_map(|(_, c)| c.iter()).collect();
        let total = check_hostile_files(i8::FILES, &named);
        assert_eq!(total, 14);
    }

    /// The committed score of the checker on the Khronos tests (`khronos-glsl3-scores.json`) has
    /// at least the counts of item 4 and the totals of the recorded data. The test
    /// `recorded_compiles_and_links` of `swb-glsl` fails when a count falls; this guard stops a
    /// lower file in a commit.
    #[test]
    fn the_khronos_score_is_at_least_the_numbers_of_item_4() {
        let scores: Value =
            serde_json::from_str(&read("crates/glsl/tests/data/khronos-glsl3-scores.json"))
                .unwrap();
        let mut problems = Vec::new();
        for (key, least) in i4::SCORE {
            match scores[*key].as_u64() {
                Some(v) if v >= *least => {}
                other => problems.push(format!("{key}: {other:?}, at least {least}")),
            }
        }
        for (key, total) in i4::TOTALS {
            if scores[*key].as_u64() != Some(*total) {
                problems.push(format!(
                    "{key} is not {total}: the data changed, update item 4"
                ));
            }
        }
        assert!(problems.is_empty(), "{}", problems.join("\n"));
    }

    /// The rows of `fixtures/scores.json` that item 7 names are at least the ones of a7e2ced6.
    #[test]
    fn the_scores_of_the_fixtures_are_at_least_the_ones_of_a7e2ced6() {
        let scores: Value = serde_json::from_str(&read("fixtures/scores.json")).unwrap();
        let mut problems = Vec::new();
        for (name, geometry, pixels) in i7::SCORES {
            let row = &scores[*name];
            for (key, least) in [("geometry", geometry), ("pixels", pixels)] {
                match row[key].as_f64() {
                    Some(v) if v >= *least => {}
                    other => problems.push(format!("{name} {key}: {other:?}, at least {least}")),
                }
            }
        }
        assert!(problems.is_empty(), "{}", problems.join("\n"));
    }

    /// The feature `webgl` exists in `crates/swb/Cargo.toml`, and nothing turns it on in a
    /// default build: in every `Cargo.toml` of the workspace, a line that names `webgl` is a
    /// comment, the definition of a feature `webgl` (one line), `required-features = ["webgl"]`
    /// or the name of a test target (`name = "webgl_workers"`). So no `default` key (also one over several
    /// lines), no other feature and no dependency's `features` list can name it. The justfile has
    /// the checks of the feature (item 6).
    #[test]
    fn webgl_is_not_a_default_feature() {
        let cargo = read("crates/swb/Cargo.toml");
        assert!(
            cargo.lines().any(|l| l.starts_with("webgl = [")),
            "the feature webgl of crates/swb is gone"
        );
        let mut manifests = vec![repo_root().join("Cargo.toml")];
        for entry in std::fs::read_dir(repo_root().join("crates")).unwrap() {
            let manifest = entry.unwrap().path().join("Cargo.toml");
            if manifest.is_file() {
                manifests.push(manifest);
            }
        }
        assert!(manifests.len() > 10, "the crates: {manifests:?}");
        let mut problems = Vec::new();
        for manifest in &manifests {
            let text = std::fs::read_to_string(manifest).unwrap();
            for line in text.lines().map(str::trim) {
                let allowed = line.starts_with('#')
                    || (line.starts_with("webgl = [") && line.ends_with(']'))
                    || line == r#"required-features = ["webgl"]"#
                    || line
                        .strip_prefix("name = \"")
                        .and_then(|rest| rest.strip_suffix('"'))
                        .is_some_and(|name| {
                            name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
                        });
                if line.contains("webgl") && !allowed {
                    problems.push(format!("{}: {line}", manifest.display()));
                }
            }
        }
        assert!(
            problems.is_empty(),
            "lines that could turn on webgl:\n{}",
            problems.join("\n")
        );
        let just = read("justfile");
        for recipe in [
            "check-webgl:",
            "lint-webgl:",
            "test-webgl:",
            "hostile-webgl",
        ] {
            assert!(just.contains(recipe), "the justfile has no {recipe}");
        }
    }
}
