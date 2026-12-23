//! The swb web browser: command-line parsing and the choice of mode.
//!
//! - Window (default): the GUI in `gui`.
//! - `--headless`: render one page to a screenshot or a dump, or time the
//!   pipeline stages with `--bench` (`headless`, `bench`).
//! - `--remote-port`: serve the automation protocol, with or without a
//!   window.
//! - `--gpu-process` (hidden, first argument): the GPU process of a build
//!   with the Cargo feature `webgl` (ADR 0060 section 1).

mod about;
mod bench;
mod bundle;
mod gui;
mod headless;
mod init_script;
mod stack;
mod url_input;
mod webgl;

use std::io::Write as _;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, Result, bail};
use clap::{ArgMatches, CommandFactory, FromArgMatches, Parser};
use swb_engine::{ClockMode, Size, check_scale, check_viewport_size};
use swb_net::{
    CacheLimits, ExtendingFetcher, Fetcher, HttpCache, NetworkFetcher, RecordingFetcher,
    ReplayFetcher, RouteFetcher, SlowFetcher, SlowRules,
};
use swb_text::FontContext;

/// The global allocator (ADR 0029). Windows with MSVC keeps the system allocator.
#[cfg(not(target_env = "msvc"))]
#[global_allocator]
static ALLOCATOR: tikv_jemallocator::Jemalloc = tikv_jemallocator::Jemalloc;

/// A web browser written from scratch.
#[derive(Parser, Debug)]
#[command(version, about)]
struct Args {
    /// URL or file to open.
    url: Option<String>,

    /// Run without a window.
    #[arg(long)]
    headless: bool,

    /// Headless: save a PNG screenshot of the viewport to this file.
    #[arg(long, value_name = "FILE")]
    screenshot: Option<PathBuf>,

    /// Headless: capture the whole page height in the screenshot.
    #[arg(long)]
    full_page: bool,

    /// Headless: render the whole browser window (toolbar included) in the
    /// screenshot; `--size` is then the window size.
    #[arg(long)]
    with_chrome: bool,

    /// Headless: print the DOM tree.
    #[arg(long)]
    dump_dom: bool,

    /// Headless: print the layout (box fragments with positions).
    #[arg(long)]
    dump_layout: bool,

    /// Headless: write element boxes as JSON (for comparisons with Chromium).
    #[arg(long, value_name = "FILE")]
    dump_boxes: Option<PathBuf>,

    /// Headless: run each pipeline stage N times and print the times as
    /// JSON (see docs/performance.md).
    #[arg(long, value_name = "N")]
    bench: Option<usize>,

    /// Viewport size in CSS px, as `WIDTHxHEIGHT`.
    #[arg(long, default_value = "1280x800", value_parser = parse_size)]
    size: Size,

    /// Device pixel ratio for headless rendering (above 0, at most 8).
    #[arg(long, default_value = "1", value_parser = parse_scale)]
    scale: f32,

    /// Seconds to wait for the page to load in headless mode.
    #[arg(long, default_value_t = 30)]
    timeout: u64,

    /// Serve all requests from this fixture directory (no network).
    #[arg(long, value_name = "DIR", conflicts_with_all = ["record", "record_missing"])]
    replay: Option<PathBuf>,

    /// Slow replay (needs `--replay`; repeatable): the answers to the
    /// requests that match a rule are late, in page time (virtual time:
    /// the page's clock jumps, no real waiting). RULE is the text of the
    /// replay tool's `--slow`:
    /// `after=N,count=N,delay=MS,rate=BYTES,stall,match=REGEX`. Of the
    /// requests whose URL matches REGEX the first `after` are served at
    /// once, the next `count` (all the rest without it) are late by
    /// `delay` ms plus body size / `rate` seconds, or never with `stall`;
    /// the first matching rule applies. Only the requests that the page
    /// starts count, not media files (docs/testing.md, "Slow replay").
    #[arg(
        long = "replay-slow",
        value_name = "RULE",
        requires = "replay",
        allow_hyphen_values = true
    )]
    replay_slow: Vec<String>,

    /// Replay route (needs `--replay`; repeatable): the requests whose URL
    /// matches REGEX go to URL, a local server, instead of the fixture. For
    /// a live stream, which a fixture cannot hold: the replay tool's
    /// `--live-route` in Chromium (`swbtools live-serve` prints the URL).
    /// ROUTE is `REGEX=http://127.0.0.1:PORT/PATH`; only `http:` URLs of the
    /// loopback are accepted, so that a replay never reaches the network.
    /// The first route that matches decides (docs/testing.md, "The
    /// station page, the routes and the offline replay").
    #[arg(
        long = "replay-route",
        value_name = "ROUTE",
        requires = "replay",
        allow_hyphen_values = true
    )]
    replay_route: Vec<String>,

    /// Record all responses into this fixture directory.
    #[arg(long, value_name = "DIR", conflicts_with = "record_missing")]
    record: Option<PathBuf>,

    /// Serve requests from this fixture directory, and fetch and add the
    /// ones it does not have.
    #[arg(long, value_name = "DIR")]
    record_missing: Option<PathBuf>,

    /// Run the scripts of pages (JavaScript on). Off by default, but on in
    /// the application of macOS (`swb.app`); the setting applies to the documents that load after it is set. The
    /// GUI keeps it off if the stack limit of the process is below 8 MiB.
    #[arg(long, conflicts_with = "javascript")]
    js: bool,

    /// JavaScript on or off (`--js` is `--javascript on`).
    #[arg(long, value_name = "on|off", value_parser = parse_on_off)]
    javascript: Option<bool>,

    /// CSS animations and transitions on or off (default on). Off, the
    /// `animation-*` and `transition-*` properties of every element compute
    /// to their initial values, as in the references of the comparisons
    /// (docs/testing.md, "Animations in the references").
    #[arg(long, value_name = "on|off", value_parser = parse_on_off)]
    animations: Option<bool>,

    /// Headless: after the page loaded, evaluate EXPR in the page's global
    /// scope and print one JSON line, `{"value": V}` or `{"error": "..."}`
    /// (repeatable; needs `--js`; write `--eval=EXPR` for an EXPR that
    /// starts with `-`). See docs/testing.md, "The `--eval` contract".
    #[arg(
        long = "eval",
        value_name = "EXPR",
        allow_hyphen_values = true,
        requires = "headless"
    )]
    eval: Vec<String>,

    /// Headless: the frame that the `--eval` arguments after this one
    /// evaluate in: CSS selectors of `iframe` elements from the top-level
    /// document, joined by ` >> ` (`#a >> #b`). An empty PATH is the
    /// top-level document again. A path that finds no frame, and a frame
    /// without a script runtime (past a budget of the page, or its runtime
    /// reached the heap limit), give an error line.
    #[arg(
        long = "eval-frame",
        value_name = "PATH",
        allow_hyphen_values = true,
        requires = "headless"
    )]
    eval_frame: Vec<String>,

    /// Headless: after the page loaded, send these input steps (a JSON
    /// list; see `swb_automation::run_steps`) through the `input.*` methods
    /// of the automation API, before the evaluations and the outputs. For
    /// the probe tool (docs/testing.md).
    #[arg(long, value_name = "JSON", requires = "headless")]
    steps: Option<String>,

    /// Run this script file before every other script of the page (the
    /// document of the URL on the command line; the replay tool's
    /// `--init-script` in Chromium), in the window too. For the player log of
    /// `tools/player/player-log.js` and the marks of
    /// `tools/player/gui-marks.js` (docs/testing.md).
    #[arg(long, value_name = "FILE")]
    init_script: Option<PathBuf>,

    /// Use the bundled test fonts instead of the system fonts.
    #[arg(long)]
    test_fonts: bool,

    /// Start the page clock at this time, in milliseconds since the Unix
    /// epoch (`Date.now()` starts there and runs on), instead of the system
    /// time.
    #[arg(long, value_name = "MS", value_parser = parse_now)]
    now: Option<f64>,

    /// Headless: run the page clock in virtual time. Timers do not wait:
    /// when no task runs and no request is pending, the clock jumps to the
    /// next timer (docs/testing.md).
    #[arg(long, requires = "headless")]
    virtual_time: bool,

    /// Headless: after the page loaded, run its timers and other tasks for
    /// this many milliseconds of page time before the evaluations and the
    /// outputs.
    #[arg(long, value_name = "MS", default_value_t = 0, requires = "headless")]
    settle_ms: u64,

    /// Headless, in real time: after the load and the settle, run the
    /// window's frame loop for this many milliseconds with painted frames
    /// (the pump, the frame decision, the render of the damage, a scroll of
    /// the page every 100 ms), and print its counts as a warning. For the
    /// hostile media pages (docs/testing.md).
    #[arg(
        long,
        value_name = "MS",
        default_value_t = 0,
        requires = "headless",
        conflicts_with = "virtual_time"
    )]
    frame_loop_ms: u64,

    /// Start the automation server on this port of 127.0.0.1 (0 picks a
    /// free port; the port is printed). In headless mode, swb then runs
    /// until a client sends `browser.close`. See docs/automation.md.
    #[arg(
        long,
        value_name = "PORT",
        conflicts_with_all = ["screenshot", "dump_dom", "dump_layout", "dump_boxes", "bench", "with_chrome", "full_page", "eval"]
    )]
    remote_port: Option<u16>,

    /// Window: play no sound. Media elements use the silent output (their
    /// clocks, events and video work as with sound) and swb never connects
    /// to PipeWire (macOS: Core Audio). The window plays the sound of
    /// `<audio>` and `<video>` through it otherwise (builds with
    /// `--features media`); headless
    /// mode and the automation server (`--remote-port`) never play sound.
    #[arg(long)]
    no_audio_output: bool,

    /// Print swb's license, the third-party notices and the license texts
    /// of the components that this build contains, then exit.
    #[arg(long)]
    licenses: bool,
}

impl Args {
    /// Whether the window uses the profile (ADR 0164). Tests and tools start with
    /// nothing and leave nothing, unless they name a profile.
    fn keeps_profile(&self) -> bool {
        let plain = self.replay.is_none()
            && self.record.is_none()
            && self.record_missing.is_none()
            && self.now.is_none()
            && self.remote_port.is_none();
        plain || std::env::var_os("SWB_PROFILE").is_some()
    }

    /// Whether the window turns the audio output (PipeWire) on: only the
    /// window without `--no-audio-output`, and not while it serves the
    /// automation protocol (a script-driven browser stays silent and
    /// deterministic). Headless mode never gets here.
    fn audio_output(&self) -> bool {
        !self.headless && !self.no_audio_output && self.remote_port.is_none()
    }

    /// Whether JavaScript runs: what the command line says (`--js` or
    /// `--javascript`), else on in the application of macOS ([`bundle`])
    /// and off everywhere else.
    fn javascript(&self) -> bool {
        self.js || self.javascript.unwrap_or_else(bundle::runs_as_application)
    }

    /// `--init-script` without JavaScript: the script is inserted into the
    /// document but never runs.
    fn init_script_is_unused(&self) -> bool {
        self.init_script.is_some() && !self.javascript()
    }

    /// Warns about options that have no effect together.
    fn warn_about_unused_options(&self) {
        if self.init_script_is_unused() {
            log::warn!(
                "--init-script has no effect without --js: the script is inserted but never runs"
            );
        }
    }
}

fn parse_size(s: &str) -> Result<Size, String> {
    let (w, h) = s.split_once('x').ok_or("expected WIDTHxHEIGHT")?;
    let w: f32 = w.trim().parse().map_err(|_| "bad width")?;
    let h: f32 = h.trim().parse().map_err(|_| "bad height")?;
    let size = Size::new(w, h);
    check_viewport_size(size).map_err(|e| e.to_string())?;
    Ok(size)
}

fn parse_on_off(s: &str) -> Result<bool, String> {
    match s {
        "on" => Ok(true),
        "off" => Ok(false),
        _ => Err("expected `on` or `off`".to_owned()),
    }
}

fn parse_now(s: &str) -> Result<f64, String> {
    let ms: f64 = s
        .trim()
        .parse()
        .map_err(|_| "expected milliseconds since the epoch")?;
    // The range of ECMAScript time values (§21.4.1.22, TimeClip).
    if !ms.is_finite() || ms.abs() > 8.64e15 {
        return Err("the time is outside the range of Date".to_owned());
    }
    Ok(ms)
}

fn parse_scale(s: &str) -> Result<f32, String> {
    let scale: f32 = s.trim().parse().map_err(|_| "bad scale")?;
    check_scale(scale).map_err(|e| e.to_string())?;
    Ok(scale)
}

/// Prints the address of the automation server on standard output. Tools
/// read this line to find the port (docs/automation.md).
fn print_server_address(port: u16) -> Result<()> {
    println!("swb: automation server listening on ws://127.0.0.1:{port}/");
    std::io::stdout()
        .flush()
        .context("cannot write to standard output")
}

/// The `--eval` expressions in the order of the command line, each with the
/// frame path that the last `--eval-frame` before it set (`None`: the
/// top-level document).
fn eval_requests(matches: &ArgMatches, args: &Args) -> Vec<headless::EvalRequest> {
    let indices = |id: &str| {
        matches
            .indices_of(id)
            .map_or_else(Vec::new, Iterator::collect)
    };
    let mut items: Vec<(usize, bool, &String)> = indices("eval")
        .into_iter()
        .zip(&args.eval)
        .map(|(i, e)| (i, false, e))
        .chain(
            indices("eval_frame")
                .into_iter()
                .zip(&args.eval_frame)
                .map(|(i, p)| (i, true, p)),
        )
        .collect();
    items.sort_by_key(|(i, ..)| *i);
    let mut frame: Option<String> = None;
    let mut requests = Vec::new();
    for (_, is_frame, value) in items {
        if is_frame {
            frame = Some(value.clone()).filter(|p| !p.trim().is_empty());
        } else {
            requests.push(headless::EvalRequest {
                frame: frame.clone(),
                expression: value.clone(),
            });
        }
    }
    requests
}

/// `fetcher` with the slow replay rules of `--replay-slow` (the fetcher
/// itself without rules).
fn slow_replay(fetcher: Arc<dyn Fetcher>, rules: &[String]) -> Result<Arc<dyn Fetcher>> {
    if rules.is_empty() {
        return Ok(fetcher);
    }
    let rules = SlowRules::parse_all(rules).context("bad --replay-slow rule")?;
    Ok(Arc::new(SlowFetcher::new(fetcher, rules)))
}

/// `fetcher` with the routes of `--replay-route` (the fetcher itself
/// without routes).
fn route_replay(fetcher: Arc<dyn Fetcher>, routes: &[String]) -> Result<Arc<dyn Fetcher>> {
    if routes.is_empty() {
        return Ok(fetcher);
    }
    let routes = RouteFetcher::parse_all(routes).context("bad --replay-route")?;
    Ok(Arc::new(
        RouteFetcher::new(fetcher, routes).context("bad --replay-route")?,
    ))
}

/// `swb --gpu-process --ipc-fd 0`: the GPU process (`swb-gpu`). Only the
/// browser builds this command line; it is not in `--help`.
#[cfg(feature = "webgl")]
fn gpu_process() -> ! {
    let args: Vec<std::ffi::OsString> = std::env::args_os().skip(1).collect();
    std::process::exit(swb_gpu::main(&args))
}

/// A build without the Cargo feature `webgl` has no GPU process.
#[cfg(not(feature = "webgl"))]
fn gpu_process() -> ! {
    eprintln!("swb: this build has no WebGL (no GPU process)");
    std::process::exit(2)
}

/// The start of the process: if the first argument is `--gpu-process`,
/// runs the GPU process and exits before any other start-up (ADR 0060
/// section 1); else sets up the browser's logging.
fn start_up() {
    if std::env::args_os()
        .nth(1)
        .is_some_and(|a| a == "--gpu-process")
    {
        gpu_process();
    }
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("warn")).init();
}

/// The fetcher that the arguments ask for: the network or fixtures.
fn make_fetcher(args: &Args) -> Result<Arc<dyn Fetcher>> {
    Ok(match (&args.replay, &args.record, &args.record_missing) {
        (Some(dir), _, _) => Arc::new(
            ReplayFetcher::load(dir)
                .with_context(|| format!("cannot load fixture {}", dir.display()))?,
        ),
        (None, Some(dir), _) => Arc::new(
            RecordingFetcher::new(NetworkFetcher::new(), dir)
                .with_context(|| format!("cannot record into {}", dir.display()))?,
        ),
        (None, None, Some(dir)) => Arc::new(
            ExtendingFetcher::new(NetworkFetcher::new(), dir)
                .with_context(|| format!("cannot extend fixture {}", dir.display()))?,
        ),
        // The browser on macOS has an HTTP cache (ADR 0172). Everything else
        // measures and tests requests, which a cache would hide.
        (None, None, None) if gui::BROWSER_UI && !args.headless => Arc::new(
            NetworkFetcher::new().with_cache(Arc::new(HttpCache::new(CacheLimits::default()))),
        ),
        (None, None, None) => Arc::new(NetworkFetcher::new()),
    })
}

fn main() -> Result<()> {
    start_up();
    let matches = Args::command()
        .long_version(about::long_version())
        .get_matches();
    let args = Args::from_arg_matches(&matches).unwrap_or_else(|e| e.exit());
    if args.licenses {
        print!("{}", about::licenses());
        return Ok(());
    }
    let evals = eval_requests(&matches, &args);

    let fetcher = make_fetcher(&args)?;
    let make_fonts: fn() -> FontContext = if args.test_fonts {
        FontContext::for_tests
    } else {
        FontContext::system
    };
    let url = args
        .url
        .as_deref()
        .map(url_input::parse_command_line_url)
        .transpose()
        .map_err(anyhow::Error::msg)?;
    let fetcher = route_replay(fetcher, &args.replay_route)?;
    let fetcher = init_script::wrap(fetcher, args.init_script.as_deref(), url.as_ref())?;
    let fetcher = slow_replay(fetcher, &args.replay_slow)?;

    let javascript = args.javascript();
    args.warn_about_unused_options();
    let animations = args.animations.unwrap_or(true);
    let mode = if args.virtual_time {
        ClockMode::Virtual
    } else {
        ClockMode::Real
    };
    let clock = (mode, args.now);

    if args.headless
        && let Some(port) = args.remote_port
    {
        return stack::on_page_thread(|| {
            headless::serve(
                fetcher,
                make_fonts(),
                args.size,
                args.scale,
                port,
                url,
                (javascript, animations),
                clock,
            )
        })?;
    }
    if args.headless {
        let Some(url) = url else {
            bail!("headless mode needs a URL (or --remote-port)");
        };
        let options = headless::HeadlessOptions {
            fetcher,
            url,
            viewport: args.size,
            scale: args.scale,
            timeout: Duration::from_secs(args.timeout),
            screenshot: args.screenshot.as_deref(),
            full_page: args.full_page,
            with_chrome: args.with_chrome,
            dump_dom: args.dump_dom,
            dump_layout: args.dump_layout,
            dump_boxes: args.dump_boxes.as_deref(),
            bench: args.bench,
            javascript,
            animations,
            eval: &evals,
            steps: args.steps.as_deref(),
            clock,
            settle: Duration::from_millis(args.settle_ms),
            frame_loop: Duration::from_millis(args.frame_loop_ms),
        };
        return stack::on_page_thread(|| headless::run(make_fonts(), &options))?;
    }
    gui::run(
        fetcher,
        Box::new(make_fonts),
        url,
        args.remote_port,
        (javascript, animations),
        args.now,
        (args.audio_output(), args.keeps_profile()),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn requests(arguments: &[&str]) -> Vec<(Option<String>, String)> {
        let matches = Args::command().get_matches_from(arguments);
        let args = Args::from_arg_matches(&matches).expect("the arguments are valid");
        eval_requests(&matches, &args)
            .into_iter()
            .map(|r| (r.frame, r.expression))
            .collect()
    }

    #[test]
    fn eval_frame_sets_the_frame_of_the_evals_after_it() {
        let got = requests(&[
            "swb",
            "--headless",
            "--js",
            "--eval=a",
            "--eval-frame=#f >> #g",
            "--eval=b",
            "--eval=-c",
            "--eval-frame=",
            "--eval=d",
            "--eval-frame=#h",
            "--eval=e",
            "about:blank",
        ]);
        let frame = |p: &str| Some(p.to_owned());
        assert_eq!(
            got,
            vec![
                (None, "a".to_owned()),
                (frame("#f >> #g"), "b".to_owned()),
                (frame("#f >> #g"), "-c".to_owned()),
                (None, "d".to_owned()),
                (frame("#h"), "e".to_owned()),
            ]
        );
    }

    fn parse(arguments: &[&str]) -> Args {
        let matches = Args::command().get_matches_from(arguments);
        Args::from_arg_matches(&matches).expect("the arguments are valid")
    }

    /// The audio output (PipeWire) is for the window alone: headless mode,
    /// the automation server and `--no-audio-output` never turn it on (M14
    /// feature 8).
    #[test]
    fn only_a_plain_window_plays_sound() {
        assert!(parse(&["swb", "about:blank"]).audio_output());
        assert!(parse(&["swb"]).audio_output());
        assert!(!parse(&["swb", "--no-audio-output", "about:blank"]).audio_output());
        assert!(!parse(&["swb", "--headless", "about:blank"]).audio_output());
        assert!(!parse(&["swb", "--headless", "--remote-port", "0"]).audio_output());
        // The window with the automation server is silent too.
        assert!(!parse(&["swb", "--remote-port", "0", "about:blank"]).audio_output());
        assert!(!parse(&["swb", "--headless", "--bench", "3", "about:blank"]).audio_output());
    }

    #[test]
    fn the_help_names_the_audio_option() {
        let help = Args::command().render_long_help().to_string();
        assert!(help.contains("--no-audio-output"), "{help}");
    }

    #[test]
    fn replay_slow_takes_rules_with_commas_and_needs_a_replay() {
        let args = parse(&[
            "swb",
            "--replay",
            "fixtures/x",
            "--replay-slow",
            "count=2,delay=6000,match=/1\\.m4s",
            "--replay-slow=stall,match=/a,b",
            "about:blank",
        ]);
        assert_eq!(args.replay_slow.len(), 2);
        assert!(slow_replay(Arc::new(NetworkFetcher::new()), &args.replay_slow).is_ok());
        assert!(slow_replay(Arc::new(NetworkFetcher::new()), &["delay=5".to_owned()]).is_err());
        assert!(
            Args::command()
                .try_get_matches_from(["swb", "--replay-slow", "delay=1,match=a", "about:blank"])
                .is_err()
        );
    }

    #[test]
    fn replay_route_takes_a_local_url_and_needs_a_replay() {
        let args = parse(&[
            "swb",
            "--replay",
            "fixtures/x",
            "--replay-route",
            r"strm\d+\.1\.fm/=http://127.0.0.1:5000/live",
            "about:blank",
        ]);
        assert_eq!(args.replay_route.len(), 1);
        assert!(route_replay(Arc::new(NetworkFetcher::new()), &args.replay_route).is_ok());
        let remote = ["a=http://example.test/live".to_owned()];
        assert!(route_replay(Arc::new(NetworkFetcher::new()), &remote).is_err());
        assert!(
            Args::command()
                .try_get_matches_from(["swb", "--replay-route", "a=http://127.0.0.1/", "x"])
                .is_err()
        );
    }

    /// `--init-script` also works in the window (M15 step 7a: the marks of
    /// `tools/player/gui-marks.js`).
    #[test]
    fn the_init_script_does_not_need_headless() {
        let args = parse(&["swb", "--init-script", "marks.js", "about:blank"]);
        assert_eq!(
            args.init_script.as_deref(),
            Some(std::path::Path::new("marks.js"))
        );
        assert!(!args.headless);
    }

    /// `--init-script` without `--js` is inserted but never runs: the
    /// start warns.
    #[test]
    fn an_init_script_without_javascript_is_unused() {
        let without = parse(&["swb", "--init-script", "marks.js", "about:blank"]);
        assert!(without.init_script_is_unused());
        let with = parse(&["swb", "--init-script", "marks.js", "--js", "about:blank"]);
        assert!(!with.init_script_is_unused());
        let setting = parse(&[
            "swb",
            "--init-script",
            "marks.js",
            "--javascript",
            "on",
            "about:blank",
        ]);
        assert!(!setting.init_script_is_unused());
        assert!(!parse(&["swb", "about:blank"]).init_script_is_unused());
    }

    #[test]
    fn evals_without_a_frame_have_none() {
        let got = requests(&[
            "swb",
            "--headless",
            "--js",
            "--eval=1",
            "--eval=2",
            "about:blank",
        ]);
        assert_eq!(got.len(), 2);
        assert!(got.iter().all(|(frame, _)| frame.is_none()));
    }
}
