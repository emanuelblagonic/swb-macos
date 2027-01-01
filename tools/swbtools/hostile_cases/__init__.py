"""The cases of the hostile-page set (docs/testing.md, "Hostile-page set").

A case is a generator of one page that goes just past a limit that an ADR
documents (or a generic hostile pattern). `swbtools hostile` runs them
(`hostile.py`). To add a case, write a function that returns a `Page` and
decorate it with `@case(...)`. The name of the function is the name of the
case (with `_` as `-`).

The description names the limit and the ADR. `expect_log` is a part of the
warning that swb logs when the limit acts, or several; the case fails with
`inactive` if one is missing, so that a changed limit does not go unnoticed. The
set runs at the log level `warn`: a page that shows that its script reached
its end uses `console.warn`.
Generated pages stay below `MAX_PAGE_BYTES`.

The package: `core.py` has the types, the registry and the helpers that several
modules use; the other modules hold the cases of one topic each (see `MODULES`).
"""

import importlib

from swbtools.hostile_cases.core import CASES, MAX_PAGE_BYTES, Case, Page, case

__all__ = ["CASES", "MAX_PAGE_BYTES", "Case", "Page", "case"]

# The modules register their cases when they are imported, so the order of this list is
# the order in which the cases run.
MODULES = (
    "generic",
    "fonts",
    "inline_svg",
    "svg_text",
    "text_lines",
    "counter_styles",
    "html_in_svg",
    "missing_images",
    "svg_content",
    "svg_filters",
    "svg_images",
    "svg_paint",
    "smil",
    "dom",
    "observers_fetch",
    "write_intl_lazy",
    "cssom",
    "modules",
    "frames_limits",
    "frames",
    "storage_iterator",
    "tree_walker",
    "removed_nodes",
    "range",
    "selection",
    "editing",
    "custom_elements",
    "shadow_dom",
    "top_layer",
    "container_queries",
    "small_features",
    "inline_alignment",
    "style_invalidation",
    "osm_gaps",
    "workers",
    "static_css",
    "animations",
    "transitions",
    "web_animations",
    "damage",
    "raster_cache",
    "media",
    "mse",
    "text_tracks",
    "fullscreen",
    "pointer_lock",
    "canvas",
    "canvas_paths",
    "canvas_effects",
    "canvas_bitmaps",
    "virtual_time",
    "avif",
    "animated",
    "line_clamp",
    "document_all",
    "crypto_subtle",
    "streams",
    "compression",
    "fetch_bodies",
    "outline_radius",
    "webgl",
    "webgl1",
    "offscreen",
    "blob_sync",
    "resource_timing",
    "rules_exif_conic",
    "raster_threads",
    "referrer",
    "set_keywords",
    "xml_documents",
    "xpath",
    "font_faces",
    "custom_internals",
    "control_members",
    "declarative_roots",
    "sockets",
    "event_streams",
    "editing",
    "editing_clipboard",
    "editing_commands",
    "css_nesting",
    "css_scope",
    "aspect_ratio",
    "css_small_properties",
    "scroll_shift",
    "border_image",
    "transforms_3d",
    "smooth_scrolling",
    "scroll_snap",
    "multi_column",
    "math_and_colors",
    "scroll_timelines",
    "enter_and_leave",
)
for _module in MODULES:
    importlib.import_module(f"{__name__}.{_module}")
