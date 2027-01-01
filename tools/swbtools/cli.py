"""Command line: `uv run swbtools <command>`. See docs/testing.md."""

import argparse
import json
import logging
import os
import sys
from pathlib import Path
from typing import Any

from swbtools import paths, pw_private, swb, webgl
from swbtools.animation_survey import animation_cpu, animation_survey
from swbtools.capture import DEFAULT_MAX_RESPONSES, capture, capture_missing, directory_size
from swbtools.cli_live import Commands, add_live_commands, add_plan_arguments, plan_from_args
from swbtools.compare import Options, compare_fixture, update_scores
from swbtools.cssom_cases import write_cssom_cases
from swbtools.gui_latency import Options as GuiOptions
from swbtools.gui_latency import fixture_directory, gui_latency
from swbtools.gui_pointer_lock import run as gui_pointer_lock
from swbtools.gui_voxel import RENDERERS as GUI_VOXEL_RENDERERS
from swbtools.gui_voxel import run as gui_voxel
from swbtools.gui_zoom import run as gui_zoom
from swbtools.gui_zoom_robust import run as gui_zoom_robust
from swbtools.hostile import JOBS as HOSTILE_JOBS
from swbtools.hostile import hostile
from swbtools.js_intl_data import write_data as write_js_intl_data
from swbtools.js_survey import js_survey
from swbtools.js_time_zone_names import write_data as write_js_time_zone_names
from swbtools.js_unicode_tables import write_tables as write_js_unicode_tables
from swbtools.jsbench import jsbench
from swbtools.jsdiff import jsdiff
from swbtools.khronos_registry import write_khronos_registry
from swbtools.layout_refs import layout_refs
from swbtools.lazy_cases import write_lazy_cases
from swbtools.linebreak_tables import write_tables
from swbtools.linebreaks import linebreaks
from swbtools.live_gui import LiveSetup, live_runner
from swbtools.manifest import FILES_DIR, read_manifest
from swbtools.measure import MEASUREMENTS, SLOW_MEASUREMENTS, measure
from swbtools.media_cpu import media_cpu
from swbtools.media_fixture import media_fixture
from swbtools.media_gui import SUITES as MEDIA_GUI_SUITES
from swbtools.media_gui import Options as MediaGuiOptions
from swbtools.media_gui import find_binary as media_gui_binary
from swbtools.media_gui import media_gui
from swbtools.media_gui_hero import run_hero as media_gui_hero
from swbtools.module_cases import SUBCOMMANDS as PROBE_NET_CASES
from swbtools.module_cases import write_cases
from swbtools.pages import list_fixtures, list_js_fixtures, read_meta
from swbtools.perf import perf
from swbtools.pixels import DEFAULT_THRESHOLD
from swbtools.probe import DEFAULT_TOLERANCE as PROBE_TOLERANCE
from swbtools.probe import probe
from swbtools.probe_cases import ProbeError, parse_steps, query_problem
from swbtools.reference import reference, reference_js
from swbtools.replay import DEFAULT_PAUSE_MS, replay_command
from swbtools.scoring import DEFAULT_TOLERANCE, Scores
from swbtools.substitute import substitute
from swbtools.traces import TraceError, load_trace
from swbtools.web_cases import write_web_cases
from swbtools.webgl_cts import record as webgl_cts_record
from swbtools.webgl_design import write as webgl_design_write
from swbtools.wpt import SCOPES, wpt
from swbtools.xinput import XError

log = logging.getLogger("swbtools")

fonts_help = "use the system fonts instead of fixtures/fonts"


def _names(args: argparse.Namespace) -> list[str] | None:
    """The fixture names from `NAME...` and `--all`; None if neither is given.
    With `--js`, `--all` means the fixtures of `fixtures/js/`."""
    if args.all:
        return list_js_fixtures() if getattr(args, "js", False) else list_fixtures()
    return args.names or None


def parse_body_ignore(text: str) -> tuple[str, tuple[str, ...]]:
    """`URLREGEX=KEY,KEY` of `--body-ignore` as (regex, keys)."""
    url, _, keys = text.rpartition("=")
    if not url or not keys:
        raise SystemExit(f"--body-ignore: expected URLREGEX=KEY,KEY, got {text!r}")
    return url, tuple(keys.split(","))


def cmd_capture(args: argparse.Namespace) -> int:
    return capture(
        args.url,
        args.name,
        args.with_swb,
        args.swb,
        args.force,
        args.system_fonts,
        args.js,
        args.steps,
        args.max_responses,
        args.pause_ms,
        args.hls_all,
        args.no_writes,
        args.allow_write,
        [parse_body_ignore(rule) for rule in args.body_ignore],
    )


def cmd_capture_missing(args: argparse.Namespace) -> int:
    return capture_missing(args.name, args.swb, args.system_fonts)


def scale_argument(text: str) -> float:
    """The value of `--scale`: a number above 0 and at most swb's `MAX_SCALE`."""
    try:
        scale = float(text)
    except ValueError:
        raise argparse.ArgumentTypeError(f"not a number: {text!r}") from None
    if not swb.valid_scale(scale):
        raise argparse.ArgumentTypeError(f"must be above 0 and at most {swb.MAX_SCALE:g}")
    return scale


def _add_scale(p: argparse.ArgumentParser, what: str) -> None:
    p.add_argument(
        "--scale",
        type=scale_argument,
        default=1.0,
        metavar="Z",
        help=f"{what} at device scale factor Z (a page zoom of Z): the window is the "
        "fixture's viewport in device px, the CSS viewport that divided by Z, the screenshots "
        "are in device px; the references are kept per scale (out/reference-xZ, "
        "out/js-reference-xZ); default 1",
    )
    p.add_argument(
        "--width-only",
        action="store_true",
        help=f"with --scale Z: {what} at scale 1 with the CSS viewport round(W / Z) x "
        "round(H / Z) (the baseline of the scale; paths end with -wZ instead of -xZ)",
    )


def cmd_reference(args: argparse.Namespace) -> int:
    names = _names(args)
    if names is None:
        log.error("give fixture names or --all")
        return 2
    if args.width_only and args.scale == 1:
        log.error("--width-only needs --scale other than 1")
        return 2
    if args.js:
        return reference_js(names, args.system_fonts, args.scale, args.width_only)
    return reference(names, args.system_fonts, args.scale, args.width_only)


def cmd_compare(args: argparse.Namespace) -> int:
    names = _names(args)
    if names is None:
        log.error("give fixture names or --all")
        return 2
    options = Options(
        full_page=args.full_page,
        clicks=tuple(args.click),
        javascript=args.js,
        scale=args.scale,
        width_only=args.width_only,
    )
    if args.width_only and args.scale == 1:
        log.error("--width-only needs --scale other than 1")
        return 2
    if args.js and (options.full_page or options.clicks):
        log.error("--js does not work with --full-page or --click")
        return 2
    if args.scale != 1 and (options.clicks or options.full_page or args.update_scores):
        # A full-page capture under a real device scale is cut to whole CSS px.
        log.error("--scale does not work with --click, --full-page or --update-scores")
        return 2
    if args.update_scores and (options.full_page or options.clicks):
        log.error("--update-scores works only with the plain comparison")
        return 2
    binary = None
    if not args.no_run:
        binary = swb.find_swb(args.swb)
        if binary is None:
            log.error("swb binary not found; build it (`just build`) or pass --swb PATH")
            return 1
    results: dict[str, Scores] = {}
    failed = False
    for name in names:
        scores = compare_fixture(name, binary, args.tolerance, args.threshold, options)
        if scores is None:
            failed = True
        else:
            results[name] = scores
    if args.update_scores and results:
        update_scores(paths.js_scores_file() if args.js else paths.scores_file(), results)
    return 1 if failed else 0


def cmd_perf(args: argparse.Namespace) -> int:
    names = _names(args) or (list_js_fixtures() if args.js else list_fixtures())
    return perf(names, args.swb, args.runs, args.js)


def cmd_gui_latency(args: argparse.Namespace) -> int:
    try:
        trace = load_trace(args.trace)
        directory = None
        if args.url is None:
            if args.name is None:
                raise ValueError("give a fixture name or --url")
            directory = fixture_directory(args.name, args.js, args.fixtures)
        elif args.name is not None:
            raise ValueError("give a fixture name or --url, not both")
        width, height = (int(v) for v in args.window.split("x"))
    except (TraceError, ValueError) as error:
        log.error("%s", error)
        return 2
    options = GuiOptions(
        trace=trace,
        fixture=directory,
        url=args.url,
        javascript=args.js,
        window=(width, height),
        settle_s=args.settle,
        idle_s=args.idle,
        swb_path=args.swb,
        label=args.url or f"{directory.parent.name}/{args.name}",  # type: ignore[union-attr]
        log_file=args.log,
        urls=args.urls,
        query=args.query,
        rust_log_extra=args.rust_log_extra,
    )
    return gui_latency(options, args.json)


def cmd_gui_pointer_lock(args: argparse.Namespace) -> int:
    try:
        return gui_pointer_lock(args.swb, args.json)
    except (XError, FileNotFoundError) as error:
        log.error("%s", error)
        return 2


def cmd_gui_zoom(args: argparse.Namespace) -> int:
    try:
        if args.robust:
            return gui_zoom_robust(args.swb, args.json, args.case)
        if args.case:
            log.error("--case is for --robust")
            return 2
        return gui_zoom(args.swb, args.json)
    except (XError, FileNotFoundError) as error:
        log.error("%s", error)
        return 2


def cmd_gui_voxel(args: argparse.Namespace) -> int:
    try:
        return gui_voxel(args.swb, args.renderer, args.json)
    except (XError, FileNotFoundError) as error:
        log.error("%s", error)
        return 2


def cmd_jsdiff(args: argparse.Namespace) -> int:
    return jsdiff(args.files, args.swb_js)


def cmd_jsbench(args: argparse.Namespace) -> int:
    return jsbench(args.directory, args.runs)


def cmd_wpt(args: argparse.Namespace) -> int:
    scopes = SCOPES if args.scope is None else (args.scope,)
    return wpt(args.sets, args.dir, args.chromium, scopes, args.update, args.diff, args.swb)


def cmd_webgl_cts(args: argparse.Namespace) -> int:
    return webgl_cts_record(args.out, args.dir)


def cmd_webgl_design_data(args: argparse.Namespace) -> int:
    return webgl_design_write(args.answers, args.out, args.probe)


def cmd_hostile(args: argparse.Namespace) -> int:
    return hostile(
        args.names,
        args.swb,
        args.list,
        args.keep,
        args.media,
        args.webgl_build,
        args.zoom,
        args.jobs,
    )


def cmd_layout_refs(args: argparse.Namespace) -> int:
    return layout_refs(args.names, args.system_fonts)


def cmd_measure(args: argparse.Namespace) -> int:
    unknown = [name for name in args.names if name not in MEASUREMENTS]
    if unknown:
        log.error(
            "unknown measurement: %s (known: %s)", ", ".join(unknown), ", ".join(MEASUREMENTS)
        )
        return 2
    return measure(args.names)


def cmd_probe(args: argparse.Namespace) -> int:
    binary = None
    if args.with_swb:
        binary = swb.find_swb(args.swb)
        if binary is None:
            log.error("swb binary not found; build it (`just build`) or pass --swb PATH")
            return 1
    return probe(
        args.files,
        args.case,
        binary,
        args.tolerance,
        args.json,
        args.chromium_arg,
        args.shots_dir,
        args.compact,
    )


def cmd_linebreaks(args: argparse.Namespace) -> int:
    return linebreaks(args.out)


def cmd_linebreak_tables(args: argparse.Namespace) -> int:
    return write_tables()


def cmd_lazy_cases(args: argparse.Namespace) -> int:
    return write_lazy_cases(args.chromium)


def cmd_web_cases(args: argparse.Namespace) -> int:
    return write_web_cases(args.probe, args.chromium, args.rust)


def cmd_cssom_cases(args: argparse.Namespace) -> int:
    return write_cssom_cases(args.chromium)


def cmd_probe_net_cases(args: argparse.Namespace) -> int:
    return write_cases(args.probe_file, args.cases_file, args.chromium)


def cmd_js_unicode_tables(args: argparse.Namespace) -> int:
    return write_js_unicode_tables()


def cmd_js_time_zone_names(args: argparse.Namespace) -> int:
    return write_js_time_zone_names()


def cmd_khronos_registry(args: argparse.Namespace) -> int:
    return write_khronos_registry()


def cmd_js_intl_data(args: argparse.Namespace) -> int:
    return write_js_intl_data()


def cmd_substitute(args: argparse.Namespace) -> int:
    return substitute(args.names, args.check)


def cmd_js_survey(args: argparse.Namespace) -> int:
    names = list_js_fixtures() if args.all else args.names
    if not names:
        log.error("give fixture names or --all")
        return 2
    return js_survey(names, args.runs, args.system_fonts)


def cmd_animation_survey(args: argparse.Namespace) -> int:
    return animation_survey(args.names, args.js, Path(args.out))


def cmd_animation_cpu(args: argparse.Namespace) -> int:
    steps: tuple[dict[str, Any], ...] = ()
    if args.steps is not None:
        try:
            steps = parse_steps(json.loads(args.steps.read_text(encoding="utf-8")), str(args.steps))
        except (OSError, ValueError, ProbeError) as error:
            log.error("--steps: %s", error)
            return 2
    return animation_cpu(
        args.targets,
        args.js,
        args.scroll,
        args.seconds,
        Path(args.out),
        args.query,
        steps,
        args.chromium_arg,
    )


def cmd_media_cpu(args: argparse.Namespace) -> int:
    width, _, height = args.window.partition("x")
    if not (width.isdigit() and height.isdigit()):
        log.error("--window: expected WIDTHxHEIGHT, got %r", args.window)
        return 2
    return media_cpu(args.files, (int(width), int(height)), args.seconds, Path(args.out))


def cmd_pw_private(args: argparse.Namespace) -> int:
    directory = Path(args.dir) if args.dir else pw_private.default_dir()
    try:
        match args.action:
            case "start":
                print(json.dumps(pw_private.start(directory), indent=2))
            case "stop":
                stopped = pw_private.stop(directory)
                print("stopped" if stopped else "no private daemon runs")
            case "status":
                print(json.dumps(pw_private.status(directory), indent=2))
            case "env":
                print("\n".join(pw_private.env_lines(pw_private.check_dir(directory))))
            case "watch":
                made = pw_private.watch(directory, args.seconds)
                print(f"{made} links made")
            case "record":
                if not args.out:
                    log.error("record needs --out FILE")
                    return 2
                return pw_private.record(directory, Path(args.out), args.seconds)
    except pw_private.IsolationError as e:
        log.error("isolation: %s", e)
        return 3
    return 0


def cmd_media_gui(args: argparse.Namespace) -> int:
    binary = media_gui_binary(args.swb)
    if binary is None:
        log.error("swb binary not found; build it (`just build-media`) or pass --swb PATH")
        return 1
    cases = list(args.cases)
    if args.suite:
        cases += MEDIA_GUI_SUITES[args.suite]
    if not cases:
        log.error("give cases (FILE:STATE:LAYOUT[:SECONDS]) or --suite")
        return 2
    options = MediaGuiOptions(
        binary=binary,
        runs=args.runs,
        audio=args.audio,
        seconds=args.seconds,
        daemon_dir=Path(args.dir) if args.dir else None,
        log_dir=args.log_dir,
        record_dir=args.record_dir,
        quantum=args.quantum,
        rust_log_extra=args.rust_log_extra,
        marks_script=args.marks_script,
        poll=args.poll,
        hero_runner=media_gui_hero,
    )
    if any(case.startswith("live:") for case in cases):
        click = None
        if args.live_click:
            x, _, y = args.live_click.partition(",")
            click = (int(x), int(y))
        setup = LiveSetup(
            recording=Path(args.live_dir) if args.live_dir else None,
            burst_s=args.burst_s,
            plan=plan_from_args(args),
            url=args.live_url,
            page=args.live_page,
            click=click,
            lean=args.lean,
            bare=args.bare,
        )
        options.live_runner = live_runner(setup)
    return media_gui(cases, options, args.check, args.json)


def cmd_media_fixture(args: argparse.Namespace) -> int:
    return media_fixture(Path(args.fixture), args.url, Path(args.file), args.content_type)


def cmd_replay(args: argparse.Namespace) -> int:
    return replay_command(
        args.name,
        args.setup,
        args.steps,
        args.record,
        args.out,
        args.pause_ms,
        args.system_fonts,
        args.screenshots,
        args.pixels,
        args.pixels_out,
        args.init_script,
        args.console_out,
        args.missing_out,
        args.chromium_arg,
        args.animations == "on",
        args.slow,
        args.init_eval,
        args.live_route,
    )


def cmd_list(args: argparse.Namespace) -> int:
    for name in list_fixtures():
        directory = paths.fixture_dir(name)
        entries = len(read_manifest(directory))
        size = directory_size(directory / FILES_DIR) / 1e6
        try:
            url = read_meta(directory).url
        except FileNotFoundError:
            url = "(no fixture.json)"
        print(f"{name:24} {entries:5} entries {size:8.2f} MB  {url}")
    return 0


def build_parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(prog="swbtools", description=__doc__)
    parser.add_argument(
        "-v", "--verbose", action="count", default=0, help="more log output (-vv for debug)"
    )
    parser.add_argument(
        "--no-shared-worker",
        action="store_true",
        help="Chromium runs without window.SharedWorker, as swb does (js-survey, reference --js, "
        "compare --js); the references go to out/js-reference-legacy",
    )
    parser.add_argument(
        "--webgl",
        choices=sorted(webgl.RENDERERS),
        metavar="NAME",
        help="Chromium's WebGL renderer: "
        + ", ".join(webgl.RENDERERS)
        + " (default: Chromium's own, swiftshader); the result lists the renderer string that "
        "the page saw. Accepted before and after the command",
    )
    parser.add_argument(
        "--no-intl",
        action="store_true",
        help="Chromium runs without window.Intl, as swb does (js-survey, reference --js, "
        "compare --js); together with --no-shared-worker the page loads its polyfills",
    )
    parser.add_argument(
        "--js-route",
        action="append",
        default=[],
        metavar="REGEX=URL",
        help="reference --js and compare --js: the requests whose URL matches REGEX go to the "
        "local URL (`live-serve` prints it) in Chromium and in swb (`--replay-route`), for a page "
        "with a live stream; Chromium is offline; the output goes to out/js-reference-routed "
        "(repeatable)",
    )
    subparsers = parser.add_subparsers(dest="command", required=True)
    _add_commands(subparsers)
    for subparser in subparsers.choices.values():
        subparser.add_argument(
            "--webgl",
            choices=sorted(webgl.RENDERERS),
            metavar="NAME",
            default=argparse.SUPPRESS,
            help="Chromium's WebGL renderer, as the global option (swiftshader, gpu-vulkan, "
            "gpu-egl, llvmpipe)",
        )
    return parser


def _add_commands(commands: Commands) -> None:
    """Adds the subcommands in the order of `swbtools --help`."""
    _add_capture(commands)
    _add_capture_missing(commands)
    _add_reference(commands)
    _add_compare(commands)
    _add_hostile(commands)
    _add_jsdiff(commands)
    _add_jsbench(commands)
    _add_wpt(commands)
    _add_webgl_cts(commands)
    _add_webgl_design_data(commands)
    _add_layout_refs(commands)
    _add_perf(commands)
    _add_gui_latency(commands)
    _add_gui_pointer_lock(commands)
    _add_gui_zoom(commands)
    _add_gui_voxel(commands)
    _add_measure(commands)
    _add_probe(commands)
    _add_lazy_cases(commands)
    _add_web_cases(commands)
    _add_cssom_cases(commands)
    _add_probe_net_cases(commands)
    _add_linebreaks(commands)
    _add_linebreak_tables(commands)
    _add_js_unicode_tables(commands)
    _add_js_time_zone_names(commands)
    _add_khronos_registry(commands)
    _add_js_intl_data(commands)
    _add_substitute(commands)
    _add_js_survey(commands)
    _add_animation_survey(commands)
    _add_animation_cpu(commands)
    _add_media_cpu(commands)
    _add_pw_private(commands)
    _add_media_gui(commands)
    _add_media_fixture(commands)
    add_live_commands(commands)
    _add_replay(commands)
    _add_list(commands)


def _add_capture(commands: Commands) -> None:
    p = commands.add_parser("capture", help="download a page into fixtures/pages/NAME")
    p.add_argument("url")
    p.add_argument("name")
    group = p.add_mutually_exclusive_group()
    group.add_argument(
        "--with-swb",
        dest="with_swb",
        action="store_true",
        default=None,
        help="also record swb's requests (default: if the swb binary exists)",
    )
    group.add_argument("--no-swb", dest="with_swb", action="store_false")
    p.add_argument("--swb", type=Path, help="path of the swb binary")
    p.add_argument("--force", action="store_true", help="replace an existing fixture")
    p.add_argument("--system-fonts", action="store_true", help=fonts_help)
    p.add_argument(
        "--js",
        action="store_true",
        help="run the page's scripts and write fixtures/js/NAME (local only, not committed); "
        "swb recording is off unless --with-swb",
    )
    p.add_argument(
        "--steps",
        type=Path,
        metavar="FILE",
        help="with --js: after the load, run the step groups of FILE (the format of "
        "`replay --steps`) in the live page and record every response of the steps too "
        "(a pause and a capped network-idle wait after each group)",
    )
    p.add_argument(
        "--max-responses",
        type=int,
        metavar="N",
        help="stop fetching after N responses from the network: new requests fail and a "
        f"warning is logged (default with --steps: {DEFAULT_MAX_RESPONSES}; none without)",
    )
    p.add_argument(
        "--pause-ms",
        type=int,
        default=DEFAULT_PAUSE_MS,
        help=f"with --steps: pause after each step (default {DEFAULT_PAUSE_MS})",
    )
    p.add_argument(
        "--hls-all",
        action="store_true",
        help="with --js: after the load and the steps, also fetch every URI that the "
        "recorded HLS playlists list (renditions, audio, segments, init segments, keys), "
        "in the same browser context and visit: the URIs of a CDN are signed per visit",
    )
    p.add_argument(
        "--no-writes",
        action="store_true",
        help="fail every request that is not GET, HEAD or OPTIONS (a POST of scores or "
        "records never reaches the live server) and log it; such requests are not recorded",
    )
    p.add_argument(
        "--allow-write",
        action="append",
        default=[],
        metavar="REGEX",
        help="with --no-writes: a request whose 'METHOD URL' matches REGEX (re.search) still "
        "goes to the server and is recorded (repeatable): the reads of a page that asks its "
        "query service with POST",
    )
    p.add_argument(
        "--body-ignore",
        action="append",
        default=[],
        metavar="URLREGEX=KEY,KEY",
        help="for requests whose URL matches URLREGEX (re.search), the request body hash "
        "leaves out the JSON members named KEY (any depth; a gzip body is decompressed): "
        "a body with a time stamp that changes in every visit (fixture.json "
        "request_body_ignore; the Python replays only)",
    )
    p.set_defaults(func=cmd_capture)


def _add_capture_missing(commands: Commands) -> None:
    p = commands.add_parser(
        "capture-missing", help="add the responses that fixtures/pages/NAME does not have"
    )
    p.add_argument("name")
    p.add_argument("--swb", type=Path, help="path of the swb binary")
    p.add_argument("--system-fonts", action="store_true", help=fonts_help)
    p.set_defaults(func=cmd_capture_missing)


def _add_reference(commands: Commands) -> None:
    p = commands.add_parser("reference", help="write Chromium's boxes and screenshot")
    p.add_argument("names", nargs="*", metavar="NAME")
    p.add_argument("--all", action="store_true", help="all fixtures in fixtures/pages")
    p.add_argument("--system-fonts", action="store_true", help=fonts_help)
    p.add_argument(
        "--js",
        action="store_true",
        help="JavaScript on: the fixtures of fixtures/js (local only); the output goes to "
        "out/js-reference/NAME/ and --all means all of them",
    )
    _add_scale(p, "the reference")
    p.set_defaults(func=cmd_reference)


def _add_compare(commands: Commands) -> None:
    p = commands.add_parser("compare", help="run swb on fixtures and compare with Chromium")
    p.add_argument("names", nargs="*", metavar="NAME")
    p.add_argument("--all", action="store_true", help="all fixtures in fixtures/pages")
    p.add_argument("--swb", type=Path, help="path of the swb binary")
    p.add_argument(
        "--no-run", action="store_true", help="do not run swb; use the output in out/compare/NAME"
    )
    p.add_argument(
        "--tolerance",
        type=float,
        default=DEFAULT_TOLERANCE,
        help=f"maximum difference in px (default {DEFAULT_TOLERANCE:g})",
    )
    p.add_argument(
        "--threshold",
        type=int,
        default=DEFAULT_THRESHOLD,
        help=f"maximum channel difference for equal pixels (default {DEFAULT_THRESHOLD})",
    )
    p.add_argument(
        "--update-scores",
        action="store_true",
        help="write the scores to fixtures/scores.json (with --js: out/js-scores.json)",
    )
    p.add_argument(
        "--js",
        action="store_true",
        help="compare the fixtures of fixtures/js with Chromium's JavaScript-on output in "
        "out/js-reference (`reference --js`); swb gets --js if it has the option; the output "
        "is in out/compare/js-NAME",
    )
    p.add_argument(
        "--full-page",
        action="store_true",
        help="also compare the full-page screenshots (live Chromium capture) and list the "
        "differing regions",
    )
    p.add_argument(
        "--click",
        action="append",
        default=[],
        metavar="SELECTOR",
        help="click the first element that matches SELECTOR in both browsers before the "
        "comparison (repeatable; applied in order). Chromium's boxes and screenshots are then a "
        "live capture, and the output files get a state suffix",
    )
    _add_scale(p, "compare")
    p.set_defaults(func=cmd_compare)


def _add_hostile(commands: Commands) -> None:
    p = commands.add_parser(
        "hostile", help="run swb on the hostile-page set and check time and memory limits"
    )
    p.add_argument("names", nargs="*", metavar="NAME", help="cases to run (default: all)")
    p.add_argument("--swb", type=Path, help="path of the swb binary")
    p.add_argument("--list", action="store_true", help="list the cases and their limits")
    p.add_argument("--keep", action="store_true", help="keep out/hostile/NAME of passing cases")
    p.add_argument(
        "--media",
        action="store_true",
        help="run (or list) only the cases that need a build with the feature `media` "
        "(`just hostile-media`)",
    )
    p.add_argument(
        "--webgl-build",
        action="store_true",
        help="run (or list) only the cases that need a build with the feature `webgl` "
        "(`just hostile-webgl`; the GPU process runs on llvmpipe). Not --webgl, which "
        "names Chromium's renderer",
    )
    p.add_argument(
        "--zoom",
        type=float,
        default=1.0,
        metavar="Z",
        help="run each case in a 1280 x 800 px window at page zoom Z (0.25 to 5; "
        "`--size` is the CSS viewport, `--scale Z`); results in out/hostile-zoom-Z. "
        "A case with its own --size or --scale is skipped",
    )
    p.add_argument(
        "--jobs",
        type=int,
        default=HOSTILE_JOBS,
        metavar="N",
        help=f"run N cases at a time (default {HOSTILE_JOBS}); a case past a limit runs again "
        "alone. Use 1 to compare times",
    )
    p.set_defaults(func=cmd_hostile)


def _add_jsdiff(commands: Commands) -> None:
    p = commands.add_parser(
        "jsdiff",
        help="run JavaScript files in swb-js and Node.js and diff stdout and the uncaught error",
    )
    p.add_argument("files", nargs="+", type=Path, metavar="FILE")
    p.add_argument("--swb-js", type=Path, help="path of swb-js (default: $SWB_JS, target/release)")
    p.set_defaults(func=cmd_jsdiff)


def _add_wpt(commands: Commands) -> None:
    p = commands.add_parser(
        "wpt",
        help="run the subset of the web platform tests (tools/wpt/) in swb or Chromium and "
        "compare with tools/wpt/scores.json",
    )
    p.add_argument(
        "sets",
        nargs="*",
        metavar="SET",
        help="a set of tools/wpt/subset.json or a file pattern such as 'streams/piping/*.any.js' "
        "(default: all sets)",
    )
    p.add_argument("--dir", type=Path, help="the checkout (default: out/wpt)")
    p.add_argument("--scope", choices=SCOPES, help="only pages or only workers (default: both)")
    p.add_argument(
        "--chromium", action="store_true", help="run Chromium and keep its results for --diff"
    )
    p.add_argument("--diff", action="store_true", help="list what passes only in Chromium")
    p.add_argument("--update", action="store_true", help="write tools/wpt/scores.json")
    p.add_argument("--swb", type=Path, help="path of the swb binary")
    p.set_defaults(func=cmd_wpt)


def _add_webgl_cts(commands: Commands) -> None:
    p = commands.add_parser(
        "webgl-cts",
        help="record the shader compiles and links of the Khronos WebGL conformance pages "
        "of conformance2/glsl3 in Chromium (swiftshader and llvmpipe); see docs/testing.md",
    )
    p.add_argument("action", choices=["record"])
    p.add_argument(
        "--dir", type=Path, help="the checkout (default: $WEBGL_CTS_DIR, out/webgl-cts/WebGL)"
    )
    p.add_argument(
        "--out",
        type=Path,
        help="the data file (default: crates/glsl/tests/data/khronos-glsl3.json)",
    )
    p.set_defaults(func=cmd_webgl_cts)


def _add_webgl_design_data(commands: Commands) -> None:
    p = commands.add_parser(
        "webgl-design-data",
        help="write crates/glsl/tests/data/chromium-webgl-design.json from the answer files of "
        "tools/probes/webgl-design.json (pairs: swiftshader, llvmpipe); see docs/testing.md",
    )
    p.add_argument("answers", nargs="+", type=Path, help="SWIFTSHADER.json LLVMPIPE.json [...]")
    p.add_argument(
        "--probe", type=Path, help="the probe file (default: tools/probes/webgl-design.json)"
    )
    p.add_argument(
        "--out",
        type=Path,
        help="the data file (default: crates/glsl/tests/data/chromium-webgl-design.json)",
    )
    p.set_defaults(func=cmd_webgl_design_data)


def _add_jsbench(commands: Commands) -> None:
    p = commands.add_parser(
        "jsbench",
        help="benchmark the JavaScript engine against node --jitless (docs/performance.md)",
    )
    p.add_argument(
        "directory", nargs="?", type=Path, help="a directory of scripts to lex, parse and compile"
    )
    p.add_argument("--runs", type=int, default=5, help="runs of the lexer measurement (default 5)")
    p.set_defaults(func=cmd_jsbench)


def _add_layout_refs(commands: Commands) -> None:
    p = commands.add_parser("layout-refs", help="write tests/layout/*.boxes.json with Chromium")
    p.add_argument("names", nargs="*", metavar="NAME")
    p.add_argument("--system-fonts", action="store_true", help=fonts_help)
    p.set_defaults(func=cmd_layout_refs)


def _add_perf(commands: Commands) -> None:
    p = commands.add_parser("perf", help="time swb's pipeline stages for fixtures")
    p.add_argument("names", nargs="*", metavar="NAME")
    p.add_argument("--all", action="store_true", help="all fixtures (the default)")
    p.add_argument("--runs", type=int, default=20, help="runs per stage (default: 20)")
    p.add_argument(
        "--js",
        action="store_true",
        help="the fixtures of fixtures/js/, with JavaScript on and the fixture's clock",
    )
    p.add_argument("--swb", type=Path, help="path of the swb binary")
    p.set_defaults(func=cmd_perf)


def query_argument(value: str) -> str:
    """The `--query` of a fixture's URL: empty, or a query that starts with `?` and has no `#`."""
    problem = query_problem(value)
    if problem:
        raise argparse.ArgumentTypeError(f"{problem}: {value!r}")
    return value


def _add_gui_latency(commands: Commands) -> None:
    p = commands.add_parser(
        "gui-latency",
        help="play an input trace into the GUI on a private Xvfb and report the input latency",
    )
    p.add_argument("name", nargs="?", metavar="NAME", help="a fixture (see --fixtures)")
    p.add_argument("--url", help="a live URL instead of a fixture")
    p.add_argument(
        "--fixtures",
        choices=["pages", "js"],
        help="where NAME is (default: fixtures/js with --js, else fixtures/pages)",
    )
    p.add_argument("--js", action="store_true", help="JavaScript on (with the fixture's clock)")
    p.add_argument(
        "--trace",
        default="pointer-sweep",
        help="a trace file or the name of one in tools/traces/ (default: pointer-sweep)",
    )
    p.add_argument(
        "--window", default="1280x900", help="window size, WIDTHxHEIGHT (default 1280x900)"
    )
    p.add_argument("--settle", type=float, default=1.0, help="seconds after the load (default 1)")
    p.add_argument("--idle", type=float, default=3.0, help="idle seconds measured after the trace")
    p.add_argument("--swb", type=Path, help="path of the swb binary")
    p.add_argument("--json", action="store_true", help="print the report as JSON")
    p.add_argument(
        "--query",
        type=query_argument,
        default="",
        help="added to the fixture's URL, for example '?demo' (the fixture's manifest must "
        "have an entry for that URL)",
    )
    p.add_argument(
        "--log",
        type=Path,
        metavar="FILE",
        help="write the GUI's stderr (the frame log and the pipeline log) to FILE",
    )
    p.add_argument(
        "--urls",
        action="store_true",
        help="also read the page URL before the trace, 0.4 s after each release and after "
        "the trace (the reads can change the timing: use a separate run)",
    )
    p.add_argument(
        "--rust-log-extra",
        default="",
        metavar="DIRECTIVES",
        help="log directives added to the GUI's RUST_LOG, for example task-time=debug "
        "(the log costs time: do not report the latencies of such a run)",
    )
    p.set_defaults(func=cmd_gui_latency)


def _add_gui_pointer_lock(commands: Commands) -> None:
    p = commands.add_parser(
        "gui-pointer-lock",
        help="test the pointer lock in the GUI on a private Xvfb (click, motion, Escape, focus)",
    )
    p.add_argument("--swb", type=Path, help="path of the swb binary")
    p.add_argument("--json", action="store_true", help="print the result as JSON")
    p.set_defaults(func=cmd_gui_pointer_lock)


def _add_gui_zoom(commands: Commands) -> None:
    p = commands.add_parser(
        "gui-zoom",
        help="test page zoom in the GUI on a private Xvfb "
        "(keys, wheel, percent button, per host, input coordinates)",
    )
    p.add_argument("--swb", type=Path, help="path of the swb binary")
    p.add_argument("--json", action="store_true", help="print the result as JSON")
    p.add_argument(
        "--robust",
        action="store_true",
        help="run the second set instead (M24 step 6a): fast presses, the extremes on a script "
        "page, a zoom while the page loads, fullscreen, pointer lock, and with the features "
        "of the build a WebGL canvas and a video",
    )
    p.add_argument(
        "--case",
        action="append",
        metavar="NAME",
        help="with --robust: run only this case (repeatable)",
    )
    p.set_defaults(func=cmd_gui_zoom)


def _add_gui_voxel(commands: Commands) -> None:
    p = commands.add_parser(
        "gui-voxel",
        help="test the voxel game with WebGL in the GUI on a private Xvfb "
        "(needs a `webgl` build of swb)",
    )
    p.add_argument(
        "--swb",
        type=Path,
        help="path of the swb binary (a webgl build; default target/release/swb)",
    )
    p.add_argument(
        "--renderer",
        choices=GUI_VOXEL_RENDERERS,
        default="llvmpipe",
        help="llvmpipe (default): the GPU process runs on Mesa's software renderer, as in "
        "`just test-webgl`; default: the environment is left as it is, so the GPU process "
        "takes the machine's GPU",
    )
    p.add_argument("--json", action="store_true", help="print the result as JSON")
    p.set_defaults(func=cmd_gui_voxel)


def _add_measure(commands: Commands) -> None:
    p = commands.add_parser(
        "measure", help="measure the Chromium behaviour that swb's data comes from"
    )
    p.add_argument(
        "names",
        nargs="*",
        metavar="NAME",
        help=(
            f"{', '.join(MEASUREMENTS)} "
            f"(default: all but {', '.join(SLOW_MEASUREMENTS)}, which takes minutes)"
        ),
    )
    p.set_defaults(func=cmd_measure)


def _add_probe(commands: Commands) -> None:
    p = commands.add_parser(
        "probe",
        help="ask Chromium (and swb) about the cases of JSON files (see docs/testing.md)",
        description=(
            "Renders each case in Chromium and prints boxes, line fragments (rects), "
            "computed styles or JS values. With --with-swb, boxes are also compared with swb "
            "(rects, style and js are Chromium only); exit status 1 if a box differs by "
            "more than the tolerance."
        ),
    )
    p.add_argument("files", nargs="+", type=Path, metavar="FILE", help="case files (JSON)")
    p.add_argument(
        "--case", action="append", default=[], metavar="NAME", help="run only this case (repeat)"
    )
    p.add_argument(
        "--with-swb", action="store_true", help="also render in swb and compare the boxes"
    )
    p.add_argument("--swb", type=Path, help="path of the swb binary (default: $SWB, target/)")
    p.add_argument(
        "--tolerance",
        type=float,
        default=PROBE_TOLERANCE,
        help=f"maximum box difference in px (default {PROBE_TOLERANCE:g})",
    )
    p.add_argument("--json", action="store_true", help="print JSON instead of text")
    p.add_argument(
        "--compact",
        action="store_true",
        help="with --json: one line without spaces (smaller data files)",
    )
    p.add_argument(
        "--chromium-arg",
        action="append",
        default=[],
        metavar="ARG",
        help="add a flag to Chromium's launch (repeatable; write --chromium-arg=--flag), "
        "for example --chromium-arg=--autoplay-policy=document-user-activation-required",
    )
    p.add_argument(
        "--shots-dir",
        type=Path,
        metavar="DIR",
        help='where the {"shot": NAME} steps write CASE-NAME.png (default out/probe-shots/)',
    )
    p.set_defaults(func=cmd_probe)


def _add_lazy_cases(commands: Commands) -> None:
    p = commands.add_parser(
        "lazy-cases",
        help="write crates/automation/tests/lazy_loading/cases.rs from web-lazy-loading.json",
    )
    p.add_argument(
        "chromium",
        type=Path,
        help="the output of `probe --json tools/probes/web-lazy-loading.json`",
    )
    p.set_defaults(func=cmd_lazy_cases)


def _add_web_cases(commands: Commands) -> None:
    p = commands.add_parser(
        "web-cases",
        help="write the Rust cases of a probe file for crates/web/tests",
    )
    p.add_argument("probe", type=Path, help="the probe file, relative to the repository root")
    p.add_argument("chromium", type=Path, help="the output of `probe --json PROBE`")
    p.add_argument(
        "rust", type=Path, help="the Rust file to write, relative to the repository root"
    )
    p.set_defaults(func=cmd_web_cases)


def _add_cssom_cases(commands: Commands) -> None:
    p = commands.add_parser(
        "cssom-cases",
        help="write crates/engine/tests/cssom_sheets/cases.rs from web-cssom-sheets.json",
    )
    p.add_argument(
        "chromium",
        type=Path,
        help="the output of `probe --json tools/probes/web-cssom-sheets.json`",
    )
    p.set_defaults(func=cmd_cssom_cases)


def _add_probe_net_cases(commands: Commands) -> None:
    for name, (probe_file, cases_file) in PROBE_NET_CASES.items():
        p = commands.add_parser(
            name,
            help=f"write {cases_file.as_posix()} from {probe_file.name}",
        )
        p.add_argument(
            "chromium",
            type=Path,
            help=f"the output of `probe --json {probe_file.as_posix()}`",
        )
        p.set_defaults(func=cmd_probe_net_cases, probe_file=probe_file, cases_file=cases_file)


def _add_linebreaks(commands: Commands) -> None:
    p = commands.add_parser(
        "linebreaks", help="measure Chromium's line break opportunities (text crate test data)"
    )
    p.add_argument(
        "--out", type=Path, help="output directory (default: crates/text/tests/linebreak)"
    )
    p.set_defaults(func=cmd_linebreaks)


def _add_linebreak_tables(commands: Commands) -> None:
    p = commands.add_parser(
        "linebreak-tables", help="write crates/text/src/linebreak/tables.rs (UCD, measurements)"
    )
    p.set_defaults(func=cmd_linebreak_tables)


def _add_js_unicode_tables(commands: Commands) -> None:
    p = commands.add_parser(
        "js-unicode-tables", help="write crates/js-text/src/unicode/tables.rs (UCD)"
    )
    p.set_defaults(func=cmd_js_unicode_tables)


def _add_khronos_registry(commands: Commands) -> None:
    p = commands.add_parser(
        "khronos-registry",
        help="write crates/gl-ffi/tests/data/khronos-commands.txt (Khronos API registry)",
    )
    p.set_defaults(func=cmd_khronos_registry)


def _add_js_time_zone_names(commands: Commands) -> None:
    p = commands.add_parser(
        "js-time-zone-names",
        help="write crates/js/src/date/zone_names_data.rs (CLDR time zone names)",
    )
    p.set_defaults(func=cmd_js_time_zone_names)


def _add_js_intl_data(commands: Commands) -> None:
    p = commands.add_parser(
        "js-intl-data",
        help="write crates/js/src/intl/data.rs (CLDR locale data of Intl: en-US, en-GB)",
    )
    p.set_defaults(func=cmd_js_intl_data)


def _add_substitute(commands: Commands) -> None:
    p = commands.add_parser(
        "substitute",
        help="replace images and non-free fonts of fixtures/pages/NAME (public repository)",
    )
    p.add_argument("names", nargs="+", metavar="NAME")
    p.add_argument(
        "--check", action="store_true", help="only report content that may not be published"
    )
    p.set_defaults(func=cmd_substitute)


def _add_js_survey(commands: Commands) -> None:
    p = commands.add_parser(
        "js-survey",
        help="measure what the scripts of fixtures/js/NAME do in Chromium (docs/js-survey.md)",
    )
    p.add_argument("names", nargs="*", metavar="NAME")
    p.add_argument("--all", action="store_true", help="all fixtures in fixtures/js")
    p.add_argument("--runs", type=int, default=3, help="runs of the timing measurement (default 3)")
    p.add_argument("--system-fonts", action="store_true", help=fonts_help)
    p.set_defaults(func=cmd_js_survey)


def _add_animation_survey(commands: Commands) -> None:
    p = commands.add_parser(
        "animation-survey",
        help="count the CSS animations and transitions that run in the first view in Chromium",
        description=(
            "Loads fixtures (fixtures/pages, or fixtures/js with --js) as `reference` does but "
            "without turning animations off, lists document.getAnimations() after the settle "
            "time and counts the elements that declare animations and transitions. All fixtures "
            "if no NAME. Writes out/animations/NAME.json."
        ),
    )
    p.add_argument("names", nargs="*", metavar="NAME")
    p.add_argument("--js", action="store_true", help="JavaScript on: the fixtures of fixtures/js")
    p.add_argument(
        "--out", default="out/animations", help="output directory (default out/animations)"
    )
    p.set_defaults(func=cmd_animation_survey)


def _add_animation_cpu(commands: Commands) -> None:
    p = commands.add_parser(
        "animation-cpu",
        help="measure the CPU use of Chromium while only endless animations run",
        description=(
            "Loads each target (the synthetic pages spinner, marquee and idle, or a fixture "
            "of fixtures/js with --js, else of fixtures/pages; scripts run in all cases), "
            "scrolls to --scroll, waits 2 s "
            "and measures the CPU time of the Chromium processes over --seconds (CDP "
            "SystemInfo.getProcessInfo), as a share of one core. Writes out/animations/cpu.json."
        ),
    )
    p.add_argument("targets", nargs="+", metavar="TARGET")
    p.add_argument("--js", action="store_true", help="fixtures of fixtures/js")
    p.add_argument("--scroll", type=int, default=0, help="scroll position in px (default 0)")
    p.add_argument("--seconds", type=float, default=10.0, help="measured time (default 10)")
    p.add_argument("--out", default="out/animations", help="output directory")
    p.add_argument(
        "--query",
        type=query_argument,
        default="",
        help="added to a fixture's URL, for example '?demo' (the racing game)",
    )
    p.add_argument(
        "--steps",
        type=Path,
        metavar="FILE",
        help='a JSON list of probe steps (docs/testing.md, "Probe Chromium behaviour") to run '
        "after the load, before the scroll and the 2 s wait: a game that must be started "
        "(M19 step 1b)",
    )
    p.add_argument(
        "--chromium-arg",
        action="append",
        default=[],
        metavar="ARG",
        help="add a flag to Chromium's launch (repeatable; write --chromium-arg=--flag), "
        "for example --chromium-arg=--js-flags=--jitless",
    )
    p.set_defaults(func=cmd_animation_cpu)


def _add_media_cpu(commands: Commands) -> None:
    p = commands.add_parser(
        "media-cpu",
        help="measure the CPU use and the memory of Chromium while it plays a media file",
        description=(
            "Plays each file muted in a <video> that fills the window and measures, over "
            "--seconds each, the playing, paused and ended phases: CPU time of the Chromium "
            "processes by type (share of one core), resident memory, media time against wall "
            "time and the frames decoded and dropped (docs/media-diagnosis.md section 6)."
        ),
    )
    p.add_argument("files", nargs="+", type=Path, metavar="FILE")
    p.add_argument("--window", default="1280x720", help="window size (default 1280x720)")
    p.add_argument("--seconds", type=float, default=10.0, help="time per phase (default 10)")
    p.add_argument("--out", default="out/media/cpu.json", help="output file")
    p.set_defaults(func=cmd_media_cpu)


def _add_pw_private(commands: Commands) -> None:
    p = commands.add_parser(
        "pw-private",
        help="start and stop a private PipeWire daemon (a null sink, no device) for audio runs",
        description=(
            "A PipeWire daemon of its own for swb's audio measurements (docs/testing.md, "
            "'Audio output'): its own runtime directory (tmp/pw-private/), a configuration file "
            "of its own, no session manager and no device, one null sink. `start` proves the "
            "isolation first (pw-cli info 0 fails without the daemon; pw-dump shows no "
            "alsa/bluez5/v4l2 property and one Audio/Sink) and prints the proof. `env` prints "
            "the two variables for swb. `watch` links swb's stream to the sink (and the monitor "
            "to the recorder); `record` writes the monitor to a WAV file. Never use the owner's "
            "daemon."
        ),
    )
    p.add_argument("action", choices=["start", "stop", "status", "env", "watch", "record"])
    p.add_argument("--dir", help="the private runtime directory (default tmp/pw-private)")
    p.add_argument(
        "--seconds",
        type=float,
        default=0.0,
        help="watch: how long (0: until SIGTERM); record: how long",
    )
    p.add_argument("--out", help="record: the WAV file (32-bit float, stereo, 48 kHz)")
    p.set_defaults(func=cmd_pw_private)


def _add_media_gui(commands: Commands) -> None:
    p = commands.add_parser(
        "media-gui",
        help="measure media playback in swb's GUI on a private Xvfb (CPU, memory, frames, sync)",
        description=(
            "Runs the release media binary (`just build-media`) on its own Xvfb, one case at a "
            "time, in a memory-capped scope, and reports per case the CPU, the peak and settled "
            "RSS, the frames shown and dropped, the wake-ups, the start, seek and sync times "
            "(docs/testing.md, 'Media in the GUI'). A case is FILE:STATE:LAYOUT[:SECONDS]: "
            "FILE one of idle, 1080p, wiki, 4k, m4a, small, hero; STATE one of idle, playing, "
            "paused, ended, out, display-none, hidden, unmapped, seek, seek-playing, moving, "
            "still, controls-moving, controls-still, controls-paused, sync (the hero has "
            "session, quality, sync, stall: the videojs.org player; `live:playing:full:SECONDS` is "
            "a live audio stream with --audio pw-private, docs/testing.md 'Live streams'); "
            "LAYOUT full or box. Without "
            "--audio the run is silent (--no-audio-output, empty runtime directories); with "
            "--audio pw-private it uses the private daemon of `pw-private` after its isolation "
            "proof. --check compares the worst of the runs with the budgets of the tool and "
            "exits 1 on a failure."
        ),
    )
    p.add_argument("cases", nargs="*", metavar="CASE")
    p.add_argument(
        "--suite", choices=sorted(MEDIA_GUI_SUITES), help="add the cases of a standard set"
    )
    p.add_argument("--runs", type=int, default=1, help="runs of each case (default 1)")
    p.add_argument(
        "--audio",
        choices=["none", "pw-private"],
        default="none",
        help="none: silent; pw-private: sound on the private daemon's null sink",
    )
    p.add_argument("--seconds", type=float, help="measured seconds of every case without its own")
    p.add_argument(
        "--check", action="store_true", help="compare with the budgets; exit 1 on a failure"
    )
    p.add_argument("--json", type=Path, metavar="FILE", help="write the results as JSON")
    p.add_argument("--swb", type=Path, help="path of the swb binary (a release build with media)")
    p.add_argument("--log-dir", type=Path, help="write the frame log of each run to a file here")
    p.add_argument(
        "--poll",
        choices=["page", "tool"],
        default="page",
        help="the hero's control rectangles: polled by the page's timer (250 ms) or by the tool "
        "while it waits for a control (silent runs only)",
    )
    p.add_argument(
        "--marks-script",
        type=Path,
        help="the hero's init script instead of tools/player/gui-marks.js (a diagnosis variant)",
    )
    p.add_argument(
        "--rust-log-extra",
        metavar="DIRECTIVES",
        help="log directives that follow the tool's own RUST_LOG (a diagnosis: "
        "`task-time=trace,swb_engine::document::pipeline=debug`; it costs time, "
        "so the budgets do not apply)",
    )
    p.add_argument(
        "--record-dir",
        type=Path,
        help="with --audio pw-private, the hero's sound cases record the output here (WAV) "
        "and check it for gaps",
    )
    p.add_argument("--dir", help="the private daemon's runtime directory (default tmp/pw-private)")
    p.add_argument(
        "--live-dir",
        help="the live cases (live:playing:full:SECONDS, with --audio pw-private): serve this "
        "recording of `live-record` as a live stream (the plan options below apply)",
    )
    p.add_argument(
        "--quantum",
        type=int,
        default=pw_private.QUANTUM,
        help="with --audio pw-private: the daemon's cycle in frames (default 512; a Bluetooth "
        "sink has 1024 to 8192)",
    )
    p.add_argument(
        "--lean",
        action="store_true",
        help="the live cases: the tool's page keeps no history (the last sample and the "
        "events except progress, suspend and timeupdate) and writes one sample per minute "
        "to the console, so that a long run measures the browser, not the page",
    )
    p.add_argument(
        "--bare",
        action="store_true",
        help="the live cases: the tool's page has no listener and no sampler (no media "
        "analysis; the memory of the browser with the least page activity)",
    )
    p.add_argument("--live-url", help="the live cases: play this stream URL (network)")
    p.add_argument(
        "--live-page",
        help="the live cases: run this page with JavaScript (network) and click at --live-click",
    )
    p.add_argument(
        "--live-click",
        metavar="X,Y",
        help="with --live-page: the viewport point of the play button",
    )
    add_plan_arguments(p)
    p.set_defaults(func=cmd_media_gui)


def _add_media_fixture(commands: Commands) -> None:
    p = commands.add_parser(
        "media-fixture",
        help="record a media file as one whole response in a fixture directory",
        description=(
            "Adds FILE as the response (status 200, the whole body) to GET URL in the fixture "
            "directory FIXTURE, creating it if needed. `capture` cannot record media: the "
            "page's Range requests get partial responses. swb's replay answers Range requests "
            "from the whole body (206, 416) and reads a body file over 8 MiB at an offset "
            "(docs/media-diagnosis.md section 5)."
        ),
    )
    p.add_argument("fixture", metavar="FIXTURE")
    p.add_argument("url", metavar="URL")
    p.add_argument("file", metavar="FILE")
    p.add_argument(
        "--content-type", default="video/mp4", help="the stored content type (default video/mp4)"
    )
    p.set_defaults(func=cmd_media_fixture)


def _add_replay(commands: Commands) -> None:
    p = commands.add_parser(
        "replay",
        help="replay fixtures/js/NAME in Chromium, run step groups, record the page after each",
        description=(
            "Loads the fixture as `reference --js` does, evaluates the setup script, then "
            "evaluates the record expression after the load and after each step group, and "
            "writes the records as a JSON list (docs/testing.md, 'Automation tests'). The "
            "global options --no-shared-worker and --no-intl apply."
        ),
    )
    p.add_argument("name", metavar="NAME", help="a fixture of fixtures/js")
    p.add_argument(
        "--steps",
        type=Path,
        required=True,
        help="JSON file: a list of step groups (a list of steps, or {name, steps}); the steps "
        "are those of `swb --steps` and of the probe tool",
    )
    p.add_argument(
        "--record",
        required=True,
        metavar="EXPR",
        help="expression that returns the record (a string is parsed as JSON)",
    )
    p.add_argument(
        "--setup", type=Path, help="script to evaluate after the load, before the first record"
    )
    p.add_argument("--out", type=Path, help="write the records here (default: stdout)")
    p.add_argument(
        "--pause-ms",
        type=int,
        default=DEFAULT_PAUSE_MS,
        help=f"pause after each step (default {DEFAULT_PAUSE_MS})",
    )
    p.add_argument(
        "--screenshots",
        type=Path,
        metavar="DIR",
        help="save a screenshot of the viewport after the load and after each group here",
    )
    p.add_argument(
        "--pixels",
        type=Path,
        metavar="FILE",
        help='JSON {"groups": [names or "load"], "points": {name: [x, y]}}: read the colors at '
        "the points after these groups (needs --pixels-out)",
    )
    p.add_argument(
        "--pixels-out",
        type=Path,
        metavar="FILE",
        help="write {group: {point: [r, g, b]}} here (needs --pixels)",
    )
    p.add_argument(
        "--init-script",
        type=Path,
        metavar="FILE",
        help="script that runs in every frame before the page's scripts (add_init_script)",
    )
    p.add_argument(
        "--init-eval",
        action="append",
        default=[],
        metavar="JS",
        help="script text that runs before --init-script (repeatable): an option for it",
    )
    p.add_argument(
        "--slow",
        action="append",
        default=[],
        metavar="RULE",
        help="late answers: 'after=N,count=N,delay=MS,rate=BYTES,stall,match=REGEX' (repeatable; "
        "of the requests that match REGEX the first N are served at once, the next COUNT get "
        "their answer delay ms plus size/rate seconds late, or never with stall)",
    )
    p.add_argument(
        "--live-route",
        action="append",
        default=[],
        metavar="REGEX=URL",
        help="requests whose URL matches REGEX go to URL instead (repeatable; for a live "
        "stream: the URL of `live-serve`, printed when it starts; the fixture has no stream)",
    )
    p.add_argument(
        "--console-out",
        type=Path,
        metavar="FILE",
        help="write the console of all frames here, one line per message: type, url:line, text",
    )
    p.add_argument(
        "--missing-out",
        type=Path,
        metavar="FILE",
        help="write the URLs that the fixture lacks per record here: "
        '[{"label": "load" or the group name, "missing": [url, ...]}, ...]',
    )
    p.add_argument(
        "--chromium-arg",
        action="append",
        default=[],
        metavar="ARG",
        help="add a flag to Chromium's launch (repeatable; write --chromium-arg=--flag for a "
        "flag that starts with --)",
    )
    p.add_argument(
        "--animations",
        choices=["on", "off"],
        default="off",
        help="off (default): inject the kill sheet (animation: none; transition: none) after the "
        "load and take screenshots with animations disabled; on: leave the page's animations and "
        "transitions running and take screenshots with animations allowed",
    )
    p.add_argument("--system-fonts", action="store_true", help=fonts_help)
    p.set_defaults(func=cmd_replay)


def _add_list(commands: Commands) -> None:
    p = commands.add_parser("list", help="list the page fixtures and their sizes")
    p.set_defaults(func=cmd_list)


def main(argv: list[str] | None = None) -> None:
    paths.use_repo_tmp()
    args = build_parser().parse_args(argv)
    if args.no_shared_worker:
        os.environ[paths.NO_SHARED_WORKER_ENV] = "1"
    if args.no_intl:
        os.environ[paths.NO_INTL_ENV] = "1"
    if args.webgl:
        os.environ[webgl.WEBGL_ENV] = args.webgl
    if args.js_route:
        os.environ[paths.JS_ROUTES_ENV] = "\n".join(args.js_route)
    level = [logging.WARNING, logging.INFO, logging.DEBUG][min(args.verbose, 2)]
    logging.basicConfig(level=level, format="%(levelname)s %(name)s: %(message)s")
    sys.exit(args.func(args))
