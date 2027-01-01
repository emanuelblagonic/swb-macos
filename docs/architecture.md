# Architecture

This document describes the current structure of swb. Update it when the
structure changes. Decisions and their reasons are in [adr/](adr/).

## Pipeline

```
URL ──► net ──► bytes ──► dom (html5ever) ──► Document
                                                │
          stylesheets (net) ──► css ──► style ◄─┘
                                          │  computed styles
                                          ▼
                              layout (uses text) ──► fragment tree
                                                        │
                                                        ▼
                                  paint ──► display list ──► pixels
```

`engine` drives this pipeline for one page. It also handles input (pointer,
keyboard, focus, text selection), scrolling, navigation and history.
`engine` has no windowing code, so it runs the same way in headless mode,
in the GUI and under the automation server.

Design records per stage: text in [ADR 0006](adr/0006-text-stack.md)
and web fonts in [ADR 0022](adr/0022-web-fonts.md),
style in [ADR 0007](adr/0007-style-system.md), interaction in
[ADR 0009](adr/0009-interaction.md), automation in
[ADR 0008](adr/0008-automation-protocol.md) and
[automation.md](automation.md).

## Crates

All crates are in `crates/`. The package name is `swb-<dir>`.

| Crate        | Responsibility                                                                 | Depends on                    |
|--------------|--------------------------------------------------------------------------------|-------------------------------|
| `idb`        | The databases of `IndexedDB` without JavaScript (ADR 0169): keys as ordered bytes (`key.rs`), stores and indexes with undo (`store.rs`, `schema.rs`), the connections, the queues of transactions and the limits behind one lock (`core.rs`), and the files with the one thread that reads and writes them (`disk.rs`). `Databases` is shared by all tabs and workers of a browser; each script runtime is a `Client` that gives requests and takes `Event`s. | none |
| `net`        | Fetch resources: `http`, `https`, `file`, `data`, `about`. Cookie jar (RFC 6265bis). Replay from fixtures (with `replay_patterns` and a permissive CORS server). `HeadSeen` (`head_seen.rs`): The `Referer` header and the referrer policies (`referrer.rs`: `ReferrerPolicy`, `ReferrerSource`, `SentReferrer`; the engine side `engine/src/referrer.rs`: the policy of elements, `<meta name=referrer>` and style sheets, the `Initiator` that signs requests) and the Fetch Metadata headers (`fetch_metadata.rs`), M25 step 1 (ADR 0064). `HeadSeen` (`head_seen.rs`, M24 step 6): the URL of a navigation's final response head, noted by the HTTP fetcher before the body, so that a zoom during a load follows Chromium's commit (ADR 0063 section 3). Methods, request/credentials/redirect modes, the CORS check, the preflight and its cache (`cors.rs`), and `fetch_request` (`cors_fetch.rs`; ADR 0028 section 12). `integrity.rs` is Subresource Integrity, which the `Loader` checks for each request (ADR 0176). `Loader` has three pools of workers (the page's loads, the script's API calls, and at most 16 media fetches); `ByteBudget` and `Reservation` (`budget.rs`) bound the memory of the API calls and of media; `Incoming` and `BodyWake` (`incoming.rs`, M22 step 6) are the buffer of a `fetch()` body that arrives in parts, with readers that have their own positions, and the wake-up of the runtime that reads it; `websocket/` (ADR 0165) is the connections of `WebSocket`: the handshake on a thread, one pump thread for all open sockets of the process, the queues and limits of both directions (`Loader::open_socket` gives a `Socket`); `MediaLease` (M15 step 3a) is a share of the media budget that grows without waiting and gives its bytes back when it drops (the track buffers of Media Source Extensions). The media byte source (`media/`; ADR 0047 section 5): `Loader::open_media` gives a `MediaResource` (blocking `read`, `seek` and `size`; `cancel` from any thread) and a `MediaHandle` (the read-ahead target, stats, `idle`, and `set_notify`, which wakes the page through `Loader::waker()`); a resource that answers 200 with `Accept-Ranges: bytes` but ignores `Range` seeks by reading its body again from byte 0, at most 256 MiB discarded per seek (M14 feature 6a); `Range` requests streamed through `Fetcher::fetch_stream` (the response head has the request time limit; a body from byte 0 has no total limit, a later range has 60 s and reopens), a cache of 64 KiB blocks bounded per resource and by the page's 512 MiB `ByteBudget` (a resource that holds less than 2 MiB may pass the page budget, so it always progresses; the cache is freed when its last owner drops). `network/lost.rs` (M16 step 3b1, ADR 0047): a `ureq` connector on the agents of `fetch_stream` (the media byte source) marks a TCP reset, or a TLS stream cut without `close_notify`, after the response started, so that a stream can tell a lost connection from the end of a body without a length; `fetch` (pages and the other loads) has its own agents without it and keeps ureq's results. `network/icy.rs` (M16 step 3b2): a connector on the same stream agents rewrites the Shoutcast status line `ICY 200 OK` to `HTTP/1.0 200 OK`. `range.rs` parses `Range` and `Content-Range` (RFC 9110). Replay answers `Range` requests and reads large bodies from the fixture file at an offset. `test_server.rs` (feature `test-server`): a local HTTP server for tests, with and without `Range`. `slow.rs` (M15 step 6b, ADR 0048): the slow replay rules of `--replay-slow` (`SlowRules`, `SlowFetcher`, the `match` patterns compiled by `js-regexp` with step and memory limits); `Loader::enqueue` claims a rule for each request in start order, the worker fetches at once and marks the `Completion` `late` (a delay, or never for `stall`), and `Loader::unread_requests` counts the requests whose completion the page has not read. The HTTP cache (ADR 0172): `cache/policy.rs` (the rules of RFC 9111), `cache/memory.rs`, `cache/disk.rs` (files in the profile, one thread that writes) and `network/cached.rs` (how a request uses it); only a `NetworkFetcher::with_cache` has one. `loader/share.rs`: requests that wait for the download of another one (preloads). `route.rs` (M16 step 3c): the replay routes of `swb --replay-route REGEX=URL` (`ReplayRoute`, `RouteFetcher`): the requests that match go to a local server (a live stream that a fixture cannot hold; only `http:` URLs of the loopback), with the page's URL on the answer; the same form as the Chromium tool's `--live-route`. `fixture/body_hash.rs` (M20 step 6a): the `request_body_ignore` rule of `fixture.json`: the replay hashes a request body without the JSON members of the rule (a time stamp), as `tools/swbtools/manifest.py` does (gzip decoded under a 16 MiB bound, Python's `json.loads` and `json.dumps(sort_keys=True)` re-implemented; shared test vectors in `testdata/body_ignore_vectors.json`). The media byte source on live streams (M16, ADR 0047): the partial block that a reader takes as it arrives, and the stream window (`media/`: `STREAM_WINDOW_SECONDS`, `MediaHandle::set_stream_rate`), `MediaStats::connection_lost` and `cache_start`, `MediaResource::ready_probe`, and `MediaHandle::reader` with `start_offset` (a reader that starts at the first byte that the cache holds). `websocket/` (M27 step 2, ADR 0072): `Loader::open_socket` gives a `Socket` (`send`, `close`, `next_event`; its events signal the `BodyWake` of the runtime); `Fetcher::socket_dialer` says whether the fetcher has a network (`None`: a replay or a test fetcher, every socket fails at once) and `SocketDialer` opens the connection (`dial.rs`: TCP, the HTTP proxy `CONNECT`, TLS with `socket_tls`, on a short-lived thread, at most 6 of a page at a time; `head.rs`: the text of the handshake and its checks; `SocketDialer::to_address` sends all connections of a test to one address); `pump.rs` is the one thread of the process that serves all open sockets with `poll()` and `tungstenite`, and gives each a bounded turn; `shared.rs` is what the page's end and the pump share (the events, the queue of messages, the byte budgets, the close). `Request::event_stream` (M27 step 3): the request of an `EventSource` has no CORS preflight for the headers that the browser sets. | `js-text`, `js-regexp` |
| `dom`        | Arena-based DOM tree. XML documents of scripts and their serialization (`xml.rs`), the XML parser of `DOMParser` (`xml/parse.rs` gives events with bounds, `xml/build.rs` makes the nodes and the `parsererror` report; ADR 0182), XPath 1.0 (`xpath/`) and the shadow roots of templates in markup (`shadow/declarative.rs`), all of ADR 0173. HTML parsing (html5ever tree builder into our tree; the resumable parser `HtmlParser` in `parser.rs` with the source positions of inline scripts in `parser/position.rs`, the tree sink in `parser/sink.rs`, the token sink that pauses after a token for custom elements in `parser/token_sink.rs` (ADR 0035 section 8), the insertion point of `document.write` in `parser/write.rs`, fragment parsing and the parse of a whole document into a new document of the arena (`DOMParser`) in `parser/fragment.rs`), the change functions (`mutation.rs`) and the other DOM algorithms of scripts (`algorithms.rs`: clone, node equality, document position, `normalize`, the reset of form owners), the change journal and the mutation sink (`journal.rs`), the custom element state of elements with `:defined`, the custom element name checks and the arena's set of the custom element names it created and of the names that its window defines, for the parser (`custom.rs`; ADR 0035 sections 1 and 8), the positions of `NodeIterator` objects with the pre-removing steps that every removal runs (`iterator.rs`), the boundary points of live ranges with the steps of insertions, removals, `replace_data`, `split_text` and `normalize`, the moves of ranges to another arena and the boundary point algorithms of `Range` (`ranges.rs`, ADR 0039 section 1), the contents operations of `Range` (clone, extract, delete, `insertNode`, the checks of `surroundContents`; iterative, a loop down each boundary point's path, with Chromium's order of changes and the live range steps once per run of children that leave: `ranges/contents.rs`, ADR 0039 "9b-3 implementation notes") and the pieces of a range that have client rectangles (`range_pieces`), the document's selection as the state of one of those entries with its generation and its "changed" flag (`ranges/selection.rs`, ADR 0039 section 3) and the caret positions that show a selection for `Selection.containsNode` (`ranges/visual.rs`; `subtree_search.rs` is the search for the positions in a removed subtree that both registries use, `work.rs` their work counter and list of dead ids), the id index (`id_index.rs`), the rule for the element that a click activates where interactive elements nest (`activation.rs`: `click_target`, used by the scripts' dispatch and by the engine's input without scripts, ADR 0028 "Nested activation"), character encoding detection, the HTML serialization of `outerHTML` and `innerHTML`, and of `getHTML()` with the shadow roots that its options name as `<template shadowrootmode>` (`serialize.rs`, iterative), the declarative shadow roots of `setHTMLUnsafe()` and `Document.parseHTMLUnsafe()` (`shadow/declarative.rs`, M26 step 6, ADR 0036 section 10: one iterative pass over the parsed tree, inner templates first, so that 100,000 nested templates cost linear time), the XML documents of the arena (`xml.rs`, M26 step 2, ADR 0069: the kind of each XML document and its XML declaration, the `CDATASection` nodes, which are text nodes in a set of the arena; `xml/parse.rs`, an XML 1.0 parser with namespaces, bounded and without recursion, that gives events and the first well-formedness error; `xml/build.rs`, which checks the limits of the arena and then builds a document, an error document with a `parsererror` element, a response document or the fragment of `innerHTML` in an XML document; `xml/serialize.rs`, the iterative XML serialization of `XMLSerializer`, `innerHTML` and `outerHTML` of XML documents), XPath 1.0 (`xpath/`, M26 step 3, ADR 0070: `parse.rs`, a lexer and a recursive descent parser with limits on the text, the nesting and the height of the tree, that asks the namespace resolver between two passes; `eval.rs`, the evaluator with the string, number and boolean conversions, the axes over the arena and attributes as `(element, index)` nodes, and a budget of work and held bytes for each evaluation; `version.rs`, the tree version of each document that makes an iterator result invalid after a change), the tree dump. Scripting is enabled only for nodes of the document of `NodeId::DOCUMENT` (`scripting_for`), and each other document of the arena has its own quirks mode. Shadow trees (ADR 0036 sections 1 to 3 and its "5a implementation notes"): a shadow root is a node `NodeData::ShadowRoot` without a parent; the host has a bit in `ElementData::flags` and the arena's `ShadowState` (`shadow.rs`, `None` until the first `attachShadow`) maps hosts to roots; `attach_shadow` with Chromium's checks, `is_connected` through hosts (`in_document_tree` is the old "root is a document", which the id index uses), the shadow-including walks and order, clones of clonable roots and transplants with their roots. Slots (`slots.rs`): eager named and manual assignment in the change functions (insertions into hosts, slots that enter or leave a shadow tree, `name` and `slot` attribute changes, `assign()`), the assigned nodes and slot of each node, the flattened lists, and the signal slots of `slotchange` with a cell that asks the script runtime for attention. The flat tree (`flat.rs`, ADR 0036 section 4 and its "5b implementation notes"): `flat_children` (a host's shadow children, a slot's assigned nodes or its fallback), `flat_parent`, `flat_ancestors` and `in_flat_tree`, computed from the shadow state without a cached tree (one branch more than the DOM walks in an arena without shadow state); style, counters, the box tree, hit testing, the state chains, `innerText` and the scroll chain walk it; `retarget` (DOM "retarget") for the event targets and `elementFromPoint`. The top layer and popovers (`top_layer.rs`: the state and the host trait; `top_layer/popover.rs`: the show, hide and toggle algorithms; ADR 0037 sections 1 and 2 and its "6a implementation notes"): the flag byte of `ElementData` has the bits `POPOVER_SHOWING`, `MODAL` and `TOP_LAYER` (style reads `:popover-open` and `:modal` from it); the arena's `TopLayerState` (`None` until the first show) keeps the top layer in order, the showing auto and hint lists with the index of each popover, the toggle tasks with their coalesced states and serials, the open dialogs list and the data of each dialog (`returnValue`, the previously focused element, the request-close state, its own toggle task). Dialogs (`top_layer/dialog.rs`, ADR 0037 "6d implementation notes"): `show`, `showModal`, `close`, request close, the setup and cleanup steps (the bit `DIALOG_OPEN`: in the open dialogs list, with a close watcher), the computed closed-by state, the dialog focusing steps and `dialog_form_target` (the form method `dialog`); removing `open` from a modal dialog keeps it modal and in the top layer (Chromium). Light dismiss (`top_layer/dismiss.rs`: the topmost clicked popover at `pointerdown` and `pointerup`, and the nearest clicked dialog for `closedby=any`) and the close watchers (`top_layer/watchers.rs`: groups, HTML's allowed number of groups, which each close request lowers, the history-action activation, request close with a dialog's `cancel`; ADR 0037 "6c" and "6d implementation notes") are in the same state; `activation.rs` has `with_invoker`, the one rule for invokers on the script and the engine path. Fullscreen (`top_layer/fullscreen.rs`, M15 step 5, ADR 0048 "Implementation notes (M15 step 5)"): the fullscreen stack of the document (with the elements that entered through the `webkit` call), its queue of `fullscreenchange` and `fullscreenerror` events, and the removal steps; the fullscreen element blocks the rest of the document like a modal dialog (`TopLayerState::blocking`). The algorithms (show, hide, toggle, hide stack until, topmost popover ancestor, the invoker activation, the attribute change steps, the dialog algorithms) take a `TopLayerHost` that fires `beforetoggle` and `cancel`, queues the `toggle` and `close` tasks, sets a dialog's `open` attribute and moves the focus; the removal steps of the change functions hide showing popovers without events (one test of the state per removal otherwise), and `Change::TopLayer` is the journal entry of a show or a hide (no mutation record). `internals.rs` holds the data of `ElementInternals` (custom states, the submission value, the validity texts, with their limits; M26 step 5a, ADR 0035 amendment). | — |
| `css`        | CSS syntax: tokenizer, rule and declaration parser, serializer, selector parser and matcher, media queries, `@supports` conditions, the `sizes` attribute. `parse_rule` (exactly one rule, for `insertRule`), `@keyframes` and its alias `@-webkit-keyframes` kept in the model (shared with the stylists through an `Arc`; `f64` offsets), `SelectorList::cssom_text`. Shadow trees (ADR 0036 "5c-1 implementation notes"): `::slotted()` and `::part()` are stored beside the components (`Selector::shadow`); `matches_in_tree` matches the rules of a tree whose host is featureless, `matches_slotted` and `matches_part` the rules that cross one boundary. `container.rs`: `@container` conditions (ADR 0038): the name and the query with the size features, the axes that the query reads, the evaluation against a container's content box, Chromium's serialization; `CssRule::Container`. `CssRule::Property` is an `@property` rule with its raw descriptors (the style crate checks them). CSS nesting (ADR 0074): `StyleRule::rules` holds the rules inside a style rule, `CssRule::NestedDeclarations` the declarations after them, `parse_nested_rule` the text of `insertRule` inside a style rule; `selector/nesting.rs`: `&` stays in the parsed list (`Component::Nesting`), `SelectorList::nested_in` resolves it against a `NestingParent` with a size cap. | — |
| `style`      | Property definitions, value parsing, cascade, inheritance, computed values, CSS counters and list item numbers, `@font-face` descriptors, `font-variation-settings` and `font-feature-settings`. `query.rs` is the selector queries of scripts (`Matcher`: `matches`, `closest`, the first or all matches below a node, with a bound on the work of one query). `cssom/` is the declaration block of `element.style`: `StyleDeclarations` (longhands only, values kept as Chromium serializes them, checked by swb's property parsers), the property table with Chromium's names, logical longhands and the IDL attribute names (`props.rs`), the serialization of values (`value.rs`, `longhand.rs`) and of shorthands (`shorthand.rs`), `CSS.supports` and `CSS.escape`. `cssom/resolved/` is `getComputedStyle`: the computed values serialized as Chromium resolves them, the values that layout resolves from a `UsedBox`, and the shorthands; `resolved/initial.rs` is the table of properties that swb does not support, which read their initial value (M25 step 4, ADR 0067), and `set_keywords.rs` keeps the value that a page sets to one keyword of 60 of them (`PropertyDeclaration::Keyword` through the cascade, `ComputedStyle::set_keywords`, inherited by the properties that inherit; M26 step 1, ADR 0067 amendment). The stylist (`stylist.rs`) files a rule under the first class of its subject compound, or under the rarest class of the subject once the first class holds 16 rules (`RuleMap::rarest_class`; M25 step 4, ADR 0067). `compute_element_styles_animated` is the cascade of one element and its ancestors, `compute_pseudo_element_style_animated` that of a pseudo-element also without a box (ADR 0028 section 9). `cssom/sheet.rs` is the CSSOM model of style sheets and rules (shared `Rc<RefCell>` sheets and rules with weak parent pointers, `insertRule` and `deleteRule` with the CSSOM checks, `cssText` in Chromium's form, the declaration block of `CSSStyleRule.style`, the parsed declaration block of each style rule kept for the cascade, and `StyleMemory`, the per-document limit of 128 MiB on the estimated parsed style data that scripts make, ADR 0028 section 16), and `Stylist::add_cssom_sheet` builds the rule index from it without a parse of the kept blocks. `container.rs` is container queries in the cascade (ADR 0038): the stack of the flat tree ancestors that are query containers, the lookup of a condition's container (memoized per container and condition), the evaluation with `ContainerSizes` (the content boxes of the last layout), the sizes of the container units (`cqw` ... at computed-value time: the cascade runs again with the containers' sizes only for an element that used a unit), and the `ContainerLog` of what a style pass read, which the engine checks against the next layout; `font_units.rs` is `ex` and `ch` from the font (ADR 0053): the `FontUnits` table (carried in `ContainerSizes`) holds the measures that the engine took of the fonts, the cascade sets the font of the element in a thread-local scope (`font-weight`, `-style` and `-stretch` are computed with `font-family` and `font-size`) and a conversion reads it, 0.5em for a font that is not measured, which goes to the pending list that the engine empties before each layout (`DocumentState::update_font_units`: measure with `swb_layout::font_unit_ratios`, full restyle if a measure differs from what the styles used; a change of the web font faces measures the used fonts again); rules inside `@container` carry a condition chain (`Rule::container`), the sharing key the nearest container. `layers.rs` is the cascade layer tree of the author origin (one tree for all sheets; the stylist records the declarations, and `Stylist::layer_ranks` turns them into one rank per layer with the `@media` evaluation; the cascade sorts by origin, layer rank, specificity and order, reverses the layers for `!important` and implements `revert-layer`; ADR 0007 "Cascade layers"). The sheets of each shadow tree go into a scoped `Stylist` (`Stylist::new_scoped`, its own layer tree) held by the document's; its rules are sorted into rule sets (the tree's own, `:host`, `::slotted()`, `::part()`), and the cascade (`Styler::match_scoped`, in `cascade/scoping.rs`) adds them with a cascade context per tree (ADR 0036 "5c-1 implementation notes"). `registered.rs` is `@property` (ADR 0038 "7b"): the syntax grammar, the validity of a rule and the computed value of a registered custom property (`custom.rs` calls it while it resolves the custom properties of an element; `Stylist::registry` gives the registry for the media environment; `CustomProperties` (in `custom.rs`) does not copy the initial values into the maps: a registered property that is missing from a map has its initial value; `font_cycle.rs` finds the registered properties in a dependency cycle with `font-size` and `line-height`), and `CSSPropertyRule` reads it through `Rule::property_info`; `values/color_mix.rs` is `color-mix()` and the wide colors (ADR 0046): `oklch()`, `oklab()`, `lab()`, `lch()` and `color()` parse to a `Wide` color with float coordinates, a space and `none` components; `values/font_variant.rs` is `font-variant-ligatures` and `-numeric` with their OpenType features; a mix of two colors is a `Wide` color with float coordinates in the mix space, a mix with `currentcolor` is a `Mix` that resolves with the `color` of the element; both live in a process-wide table behind `Color::Special(ColorId)` (shared by all documents, never shrinks, at most 2^20 entries; when it is full a `Wide` color becomes its 8-bit `Color::Rgba`), and `ComputedStyle::color_exact` keeps the float `color`; `ComputedStyle::has_layout_containment`, `has_paint_containment`, `has_size_containment` and `skips_contents` are the containment of `contain` and `content-visibility`. `animation/` is the model of CSS animations (ADR 0044, section 14): the `animation-*` longhands and the `animation` and `animation-range` shorthands in one optional shared record (`ComputedStyle::animations`, `AnimationStyle`), `<time>` values (math functions through the context-free domain of `parse/length.rs`), the easing functions (`easing.rs`), the timing model of Web Animations (`timing.rs`), the resolved `@keyframes` sets (`keyframes.rs`; the stylist shares the rules with the sheets and builds a set at the first lookup of a name, `Stylist::keyframes`) and the interpolation of computed values (`interpolate/`: lengths, numbers, keywords, colors, transform lists with the 2D decomposition and `TransformFunction::Interpolated` for a matrix pair with percentages, individual transforms, filters, shadows, registered custom properties by syntax). `animation/records/` holds the animations (ADR 0044 sections 14 to 16 and 20; see "CSS animations and transitions"), `animation/visibility.rs` the reach of each animation, which tells the frame loop where it can change pixels (`Reach::Rotation`: the rotation reach of M20 step 7c, ADR 0044 section 22), `invalidation.rs` the invalidation index and the planner, with the key types in `invalidation/keys.rs` (since M20 step 7b a compound with no ID, class or type has an attribute key, `Selector::subject_keys`, and `AttributeKeys` marks an element whose attributes changed, also after the removal of nodes; ADR 0042 amendment), `events.rs` their events, `time.rs` the time values, `visibility.rs` the viewport test, `properties.rs` and `properties/text.rs` the `animation-*` longhands, and `transition_properties.rs` the `transition-*` longhands (`list_support.rs` is what the two share). `paint.rs` (in `src/`, not in `animation/`) is the table of paint properties (ADR 0044 section 9). `smil/` is SMIL animation of inline SVG (ADR 0049; see "SMIL animation"): `clock.rs` and `timing.rs` (times and intervals), `values.rs` (the animation function and its values), `color.rs` (colors), `path.rs` (path data) and `document.rs` (`SmilDocument`). `properties/inert.rs`, properties that swb parses, cascades, computes and serializes but that have no effect on layout and paint (`will-change`, `touch-action`, `perspective`, `perspective-origin`; `scroll-margin-*` and `scroll-padding-*`, which only the scroll to an element reads, in `Document::reveal`), in one optional shared record (`ComputedStyle::inert`); `properties/rare.rs`, the properties that few elements set, in two optional shared records (`ComputedStyle::rare` for the properties that are not inherited and `rare_inherited` for the inherited ones; a record is shared while equal and dropped when all its values are initial; a property is one line of the fourth group of `longhands!` in `ids.rs` and a field, a grammar, a computed value and a text in `rare.rs`; M28 steps 5 and 6, ADR 0077): `border-image-source`, `-slice`, `-width`, `-outset` and `-repeat` (the grammar and the texts in `properties/border_image.rs`, the values in `values/border_image.rs`; `border` resets them, `-webkit-border-image` is a shorthand of its own that fills the middle), `caret-color`, `scrollbar-color`, `text-align-last`, `quotes`, `paint-order`, `background-blend-mode`, `scrollbar-gutter`, `break-*` with the `page-break-*` names, `orphans`, `widows`, `print-color-adjust`, `text-rendering`, `font-optical-sizing`, `forced-color-adjust`, `transform-style`, `backface-visibility` (M28 step 7); `values/matrix4.rs` is the 4 x 4 matrices of the 3D transform functions, their products and the decomposition that interpolates them (CSS Transforms 2, ADR 0077 section 11); `values/quotes.rs` is `quotes` and the marks of `quotes: auto` per language, and the counter pass (`counters.rs`) sets the level and the language of each quotation mark of `content` (`ContentItem::Quote`); `properties/clip_path.rs` (`clip-path`: `none`, `url()`, `inset()`, `circle()`, `ellipse()`, `polygon()`, `path()`, `rect()`, `xywh()` and a geometry box; a shape in absolute units is computed once and shared), `properties/path_data.rs` (the data of `path()` in the specified and computed forms), `values/shape.rs` and `cssom/clip_path.rs` (the specified form), `cssom/resolved/shape.rs` (the computed form); `properties/filter.rs` (`filter`: `url()`, `blur()`, `brightness()`, `contrast()`, `drop-shadow()`, `grayscale()`, `hue-rotate()`, `invert()`, `opacity()`, `saturate()`, `sepia()`; at most 64 functions), `values/filter.rs` (the computed `Filter`), `cssom/filter.rs` (the specified form); `backdrop-filter` (the same grammar and code as `filter`, `ComputedStyle::backdrop_filter`; not `-webkit-backdrop-filter`: Chromium 148 has no such property); `transform_list.rs`, the transform list of `DOMMatrix` strings (3D functions, `f64` values, absolute lengths only); the internal inherited flag `ComputedStyle::modal_inert` (not a CSS property: the style walk sets it at the root element while a modal dialog blocks the document and clears it at the dialog; `receives_pointer_events()` and `is_user_selectable()` read it; ADR 0037 section 7). `cssom/canvas_filter.rs` (M26 step 8a): `parse_canvas_filter`, the string of `ctx.filter` as a CSS `filter` list computed against the canvas element's style (`currentcolor`) and the context's font size (`em`). | `css`, `dom`                  |
 `properties/inert.rs`, properties that swb parses, cascades, computes and serializes but that have no effect on layout and paint (`will-change`, `touch-action`), and `perspective`, `perspective-origin`, `scroll-margin-*` and `scroll-padding-*`, in one optional shared record (`ComputedStyle::inert`); `properties/rare.rs` (ADR 0175), the properties that few elements set, in two optional shared records (`ComputedStyle::rare()` and `rare_inherited()`); `values/matrix4.rs`, the 4 x 4 matrices of 3D transforms; `properties/border_image.rs` with `values/border_image.rs`; `properties/clip_path.rs` (`clip-path`: `none`, `url()`, `inset()`, `circle()`, `ellipse()`, `polygon()`, `path()`, `rect()`, `xywh()` and a geometry box; a shape in absolute units is computed once and shared), `properties/path_data.rs` (the data of `path()` in the specified and computed forms), `values/shape.rs` and `cssom/clip_path.rs` (the specified form), `cssom/resolved/shape.rs` (the computed form); `properties/filter.rs` (`filter`: `url()`, `blur()`, `brightness()`, `contrast()`, `drop-shadow()`, `grayscale()`, `hue-rotate()`, `invert()`, `opacity()`, `saturate()`, `sepia()`; at most 64 functions), `values/filter.rs` (the computed `Filter`), `cssom/filter.rs` (the specified form); `backdrop-filter` (the same grammar and code as `filter`, `ComputedStyle::backdrop_filter`; not `-webkit-backdrop-filter`: Chromium 148 has no such property); `transform_list.rs`, the transform list of `DOMMatrix` strings (3D functions, `f64` values, absolute lengths only); the internal inherited flag `ComputedStyle::modal_inert` (not a CSS property: the style walk sets it at the root element while a modal dialog blocks the document and clears it at the dialog; `receives_pointer_events()` and `is_user_selectable()` read it; ADR 0037 section 7). | `css`, `dom`                  |
| `text`       | Font discovery (fontconfig; Core Text on macOS) and matching, web font faces (`@font-face`) and their decoding (WOFF, WOFF2), fallback, shaping, glyph outlines (`FontContext::glyph_outline`, for SVG text) and masks, the pictures of the emoji font of macOS (`color_bitmap.rs`), `FontContext::unit_ratios` (the `ex` and `ch` of the first available font, cached per font, ADR 0053). | —                             |
| `layout`     | Box tree construction, layout algorithms, fragment tree, size and inline-size containment (`contain` and `container-type`: the intrinsic inline sizes and the auto block size of an empty box or `contain-intrinsic-size`, an independent formatting context; ADR 0038 section 5), the geometry of inline SVG (ADR 0023) and its `<text>` (ADR 0050: `svg/text.rs` reads the characters, shapes them with the font context of the layout (`SvgContent::with_text_shaped`, once per box tree: a cache in the content) into glyph outlines and places the pieces for a viewport; a text is a shape that fills and strokes its outlines), the `iframe` as a replaced box (ADR 0031 section 4), the top layer (ADR 0037 section 8: `box_tree::build_boxes` builds the `::backdrop` box and the box of each element of the top layer after the root box, skipping those elements at their place; `positioned::lay_out_top_layer` places them in the initial containing block; `FragmentTree::top_layer` holds them and `FragmentTree::roots` gives the walkers the root and them). | `dom`, `style`, `text`        |
| `paint`      | Display list, rasterization, the layers of a window with their kept tiles (`scene.rs`, ADR 0187), image decoding (raster formats; AVIF with `re_rav1d`, ADR 0055; animated GIF, WebP and APNG, which play frame by frame, `image_animation.rs`, ADR 0056, see "Animated images"; SVG images with resvg, ADR 0011), the painted bounds of animated boxes and the bound of a rotation (`animation_bounds.rs`: the visibility test of the frame loop, ADR 0044 sections 8 and 22), inline SVG drawing commands, hit testing of SVG shapes (the boxes of the pieces of a text), the outlines of strokes wider than a pixel at the scale of the transform, at least 4 (`raster/path.rs`, ADR 0050), group bounds, image reduction, the cost model of path rasterization (`path_cost`), filters (`filter.rs`, `raster/filter_layer.rs`), backdrop filters (`raster/backdrop.rs`, ADR 0033), frames (`raster/frame.rs`, ADR 0031 section 4), the damage of a frame (`damage.rs`: the diff of two display lists in one pass, the merge into at most 8 rectangles, ADR 0044 section 18; `damage/scroll.rs`: the damage after a scroll of the viewport that moves the kept pixels, at most 48 disjoint rectangles, ADR 0075) and the region raster (`rasterize_region`, `raster/region.rs`: only the parts of the target, bit for bit as a full raster), the raster cache (`raster/cache.rs`: the coverage of clips and the layers of composited groups, kept between rasters, exact by key, with a memory limit; ADR 0044 section 19), composited groups (`raster/composited.rs`), transform groups drawn through a layer (`raster/transform_layer.rs`; a group with a perspective is drawn with an inverse mapping and bilinear samples, M28 step 7), the entry points and the strips (`raster/strips.rs`), the bands of a frame on several threads and what they share (`raster/bands.rs`, `raster/share.rs`, on only on macOS; ADR 0186), the product of a layer and its clip's coverage (`raster/coverage.rs`), what a region raster skips of the paths (`raster/cull.rs`, `CullCounts`, `cull_counts`; ADR 0044 section 18), the budgets of a strip and the layer types of the open groups (`raster/layers.rs`) and the free helpers (snapping, tile sizes, rounded-rectangle paths, the blend of a glyph mask; `raster/geometry.rs`). `border_image.rs` and `raster/border_image.rs` are `border-image` (M28 step 6, ADR 0077 section 10): `DisplayItem::BorderImage` holds the used values (the area with its outset, the size of the image, the slices, the widths of the four sides, the repeat modes), and the rasterizer draws the nine parts, counting the copies of a part in integers for the visible part only. With a scroll offset of whole device px the raster subtracts the offset after scaling, and linear gradients start their coordinates at bands of 256 device rows of the page (`SHADER_BAND`), so that a drawing at two such offsets gives the same pixels moved (ADR 0075). The display list is `display_list/` (`items.rs`: the items and the hit test; `builder.rs`: the paint order; an inert box (`ComputedStyle::modal_inert`) gets no hit region, so a hit under a modal dialog falls to the dialog's backdrop, and an inert `iframe` is not `interactive`); the rasterizer is `raster.rs` with `raster/border.rs`, `raster/masks.rs`, `raster/blend.rs` (blend groups) and `raster/composite.rs` (source-over by rows). A video frame is an `Image` item of the node like a poster; it snaps by rounding its origin and its size each (`ImageSource::rounds_size`, M14 feature 7a), and `border-radius` clips the video's content. `DecodedImage::vector_pixels` (M26 step 8b): an SVG image rendered at a size for a canvas (the cache of the page's renderings, at most 8 Mpx). `canvas_export.rs` (M26 step 8a): `CanvasFilter`, the steps of a CSS filter list at one pixel per canvas pixel for `ctx.filter`, and the JPEG and lossless WebP encoders of `toDataURL()` and `toBlob()`. | `dom`, `layout`, `style`, `text` |
| `canvas`     | Canvas 2D without JavaScript (ADR 0051): `Canvas`, the bitmap of a `<canvas>` element (premultiplied RGBA8 in a `tiny_skia::Pixmap` behind an `Arc`: a frame takes a snapshot, the next draw copies only while a frame holds it) and the drawing state of its 2D context with the save stack; `fillRect` (the coverage of an axis-aligned rectangle by Chromium's rule, the exact area under a rotation; the fast path of whole pixels), `clearRect`, paths (M18 step 3: `path.rs` keeps the current path as polylines in device space and cuts arcs and curves into lines by textbook rules (the sagitta of an arc, the flatness bound of a Bezier curve) with two constants fitted to the probe answers, `raster.rs` gives the coverage of a filled path from 16 sub-scanlines per row with the two fill rules and tests a point, `paths.rs` has the `Canvas` members: `fill`, `clip`, `isPointInPath`, the budget of their work), `clip` (`clip.rs`: a rectangle of whole pixels or a coverage mask, intersected at each call, kept by the save stack, multiplied into every draw and bounding the unbounded composite operations), gradients (`gradient.rs`: linear, radial and conic, the color of a pixel in non-premultiplied sRGB; `FillStyle` holds a color or a gradient), `drawImage` (`image.rs`: the rectangles, the pixels that a draw covers, nearest, bilinear, `medium` and `high` sampling, `globalAlpha`, the origin-clean flag, the row copy of an unscaled draw at a whole offset), the transform, the 26 composite operations and `clear` with Chromium's arithmetic (`composite.rs`), the premultiplication of `putImageData` and `getImageData` (`color.rs`), and the limits (`MAX_SIDE`, `MAX_PIXELS`, the document's budgets in `DocumentCanvasState`: the memory of the bitmaps and the pixels of work per task, `MAX_SAVE_DEPTH`), text (M18 step 4: `text.rs` has the text state (`font` as a `FontSpec`, `textAlign`, `textBaseline`, `direction`) and `fillText`, which shapes with `swb-text`'s `FontContext` and draws the glyph masks (a translation or an even scale) or the glyph outlines as a path (any other transform, a `maxWidth` compression, a huge size)) `strokeText`, the text styles and `measureText` (M26 step 7, ADR 0071: `text.rs` has `TextStyle` (spacing, kerning, stretch, caps, rendering, `lang`) and the baselines of the em box, `measure.rs` the `TextMetrics`), `Path2D` and `roundRect` (`path2d.rs`: commands in user space replayed under the context's transform), patterns (`pattern.rs`: a snapshot of an image with the repetition and a matrix, charged once per image to the document's budget) and `toDataURL` (`png.rs`: the PNG of the bitmap), and strokes (M19 step 2, ADR 0052: `stroke.rs` has the line styles and the pen space, `stroke/dash.rs` walks the path into pieces and dashes, skipping what is outside the bitmap and cutting the path's curves again (step 2b: `path.rs` keeps each curve next to its polygon), `stroke/outline.rs` makes the outline as convex polygons that `raster.rs` fills as one non-zero union, `hairline.rs` draws strokes of device width up to 1 as Chromium's one-pixel lines, `strokes.rs` has `stroke()` and `strokeRect()`; `path.rs` marks the inner points of curves for the stroker). The bindings (`web`, `canvas_2d.rs`) call it; the engine keeps the canvases of a document (`document/canvases.rs`) and gives their bitmaps to the images before each render, and lends the page's font context to a canvas call and to `document.fonts` (`document/fonts_api.rs`). Shadows and `filter` (M26 step 8a, ADR 0071 section 5, `layer.rs`): a draw call with either runs on a layer that holds the window of the shape's bounds, filters it through a `LayerFilter` (the engine gives the CSS filter code of `paint`), composites the Gaussian or box blur of its alpha in the shadow color and then the layer; `png.rs` also charges the JPEG and WebP encoders to the budgets (`encode_allowed`). A canvas can have a `FrameSource` (`frame.rs`, M23 step 5a4a): the frames of a WebGL context fill its bitmap in two steps, `request_frame` and `fill_frame`. | `text` (the font context), `tiny-skia` The rest of the API (effects, `Path2D`, patterns, text metrics) is in `layer`, `path2d`, `pattern` and `measure` (ADR 0167). |
| `engine`     | Page lifecycle (`page/`: navigation, history, loading, input, the script runtime of the document in `script.rs`) and the state of one document (`document/`: the DOM and its parser, the journal drain, subresources, style and layout pipeline, queries; `DocumentState` implements `web`'s `EngineHost`; `access.rs` is the CORS mode of a request and the key of the document's images (ADR 0176), `document/api_fetches.rs` is the requests of `fetch()` and `XMLHttpRequest` with the document's byte budget, `document/script_forms.rs` the value, checkedness and selectedness of controls for scripts, `document/script_validity.rs` constraint validation for scripts (custom validity, `pattern` budgets); `document/shadow_styles.rs` builds the scoped stylists of the sheets of shadow trees and of the roots' adopted sheets, one per distinct list of sheets (ADR 0036 "5c-1 implementation notes"); `document/adopted_sheets.rs` keeps the lists of `adoptedStyleSheets` of the document and its shadow roots that the bindings write and the stylist build reads (the document's after its own sheets, a root's after its tree's; each sheet once at its last place; ADR 0036 "5c-2 implementation notes"); `document/history_api.rs` and `page/history_api.rs` are the session history for scripts: the document's copy of the history and the changes that scripts made, which the page applies after the task, with `popstate` and `hashchange`); focus, selection, form controls, hit testing; `frames/` (the frame tree, its registry and budgets: ADR 0031), `page/frames.rs` with `page/frame_*.rs` (frames, their documents, input and navigation), `page/agents.rs` (a script runtime per origin), `document/lazy.rs` (lazy loading of images, ADR 0032), `document/pipeline.rs` with the container passes (ADR 0038 section 4: after a layout, the content boxes of the query containers go to `DocumentState::container_sizes`; if the styles' container log does not hold for them, style and layout run again, at most `MAX_CONTAINER_PASSES` = 4 extra times per layout flush; `getComputedStyle` of an element inside a container forces a layout), `document/top_layer.rs` (the host of the top-layer algorithms of `dom` for the steps that no script runs: no events, the `toggle` tasks done at once; ADR 0037), `page/forms.rs` (the form method `dialog` without scripts), `page/popovers.rs` (the page's hooks of light dismiss of popovers and of `closedby=any` dialogs, Escape and the user activations that `Frames::note_activation` spreads over the frame tree; ADR 0037 "6c implementation notes"), `focus.rs` under a modal dialog (an inert node is not focusable; the Tab order is the dialog's subtree, with the popovers inside it; a click on an open dialog's text, padding or backdrop focuses the dialog; ADR 0037 "6e implementation notes") and `referrer.rs`. Fullscreen (M15 step 5, ADR 0048 "Implementation notes (M15 step 5)"): `document/fullscreen.rs` checks and queues the calls of a document (`fullscreen_request`, `fullscreen_exit`, `fullscreen_enabled`); `page/fullscreen.rs` runs them at the rendering update across the frame tree (the failed calls first, then the stacks of the frame chain), leaves fullscreen when a fullscreen frame navigates (`frame_leaves_fullscreen`), and gives the GUI `Page::is_fullscreen` and `Page::exit_fullscreen_fully` (Escape). Pointer lock (M23 step 7a, ADR 0062): `document/pointer_lock.rs` checks and queues the calls of `requestPointerLock` and `exitPointerLock` and holds the lock state; `page/pointer_lock.rs` applies them at the rendering update, asks the host (`PointerLockHost`: `Grant` headless, `Ask` in the GUI, `Refuse`), ends the lock (removal, navigation, focus loss, `end_pointer_lock`) and takes the relative motion of a locked mouse (`Page::pointer_motion`). `frames::ActivationLog` is the page's one record of user activations, shared by the frame records and the documents, so that a consumption (HTML "consume user activation") reaches every window in the calling task. Pointer capture (M15 step 6a, ADR 0048 "Implementation notes (M15 step 6a)"): `document/pointer_capture.rs` keeps the pending target of the scripts' `setPointerCapture()` and the buttons held; `Page::process_pending_capture` (`page/events.rs`) makes it the capture target (`InputState::capture`) before each pointer event and after a press, and `Page::implicit_release` ends it when the last button goes up, on every release path; the pointer events of a captured pointer go to the capture target, also over a frame. Late completions (M15 step 6b, ADR 0048): `page/late.rs` holds the completions that a slow replay rule made late until the page's clock has passed their delay; their due time is part of `next_task_time`, and in virtual time the clock jumps to it when only late completions wait (`Page::late_wait`, which needs `Loader::unread_requests` at 0). The media element (M14 feature 6a, ADR 0047 section 10): `media/` holds the state of each `video` and `audio` element (resource selection in `select.rs`, the load algorithm in `load.rs`, the `MediaSource` and `SourceBuffer` records of Media Source Extensions in `source/` (`mod.rs`: the records, the limits and the events; `commands.rs`: the commands of scripts; `tasks.rs`: the append and removal tasks and the failure of the element; `element.rs`: attach, detach, the metadata, the packet feed and what the element reports; M15 step 3a, ADR 0048: attach and detach in the load algorithm, the appends and removals as tasks of the media queue, `Entry::Mse`, an append completes at the page time of its call; the element's metadata, `duration`, `buffered` and `seekable` from the source; M15 step 3b1: the feed starts at the element's metadata, `endOfStream()` and the reopening reach the pipeline, a failure of the element closes its pipeline, and in virtual time the page's network completions wait while a source's pipeline has pending work, in `page/completions.rs`; M15 step 3b2: the natural size and `resize` at the first frame of a new size, `mse_resize`), the steps from the pipeline's reports to states and events in `step.rs`, `Fetch` over `swb-media`'s pipeline with the feature `media` and a load that fails with code 4 without it; `backend/mod.rs`, `backend/real.rs`, `backend/stub.rs`). M16 (live streams): `Element::is_live`, `NetWatch` and `stalled` (`mod.rs`), `step_live_edge`, `step_net` and `send_suspend` (`step.rs`), `Fetch::observe_net`, `net_quiet` and `stream_start` (`backend/`), and the test hooks `Page::set_media_stall_limit` and `Page::set_media_cache_limit`; `document/media.rs` keeps them per document, and `page/media.rs` steps them in `Page::pump` and joins their due times and pending work to virtual time. The cues of text tracks (M15 step 4b, ADR 0048 "Implementation notes (M15 step 4b)"): `media/cues.rs` keeps, for each media element, what the bindings report (whether a track is enabled, the next cue boundary in microseconds of media time), makes the boundary one of the media due times (in real time at most every 16 ms per element), and queues `MediaTask::Cues` when the position passes it, when a seek ends, when playback starts and at a load; the cue records stay in the bindings. Playback (M14 feature 6b) is in `media/playback.rs`: `play()` and the autoplay policy, `pause()`, the seek, the end and `loop`, `volume` and `muted`, the late failure at `Pipeline::failed_at`. Sound (M14 feature 8): when the page has the audio output (`Page::set_audio_output`, the GUI only), `Fetch` puts an element that plays with an audio track into the mixer and takes the element's clock from the device; it leaves the mixer at pause, seek, underrun and the end of its audio, without a jump of the media time. Retained frames (M14 feature 10a, `media/retained.rs`): the frames that elements keep while their pipelines hold no place have a budget of 256 MiB per document; over it, elements without a box lose theirs first, then painted frames become reduced copies at their box size (`swb_paint::reduced_copy`, least recently painted first; at most 8 Mpx of source pixels per sync, the rest in later syncs through a due time 10 ms later, with frames dropped past a margin of 64 MiB), then frames go; a dropped frame comes back through the painted flag's quiet seek (which opens a suspended pipeline), a reduced one when its box grows past it. Default controls (M14 feature 9, ADR 0047 "Implementation notes (M14 feature 9)"): layout decides the parts and their places (`swb_layout::media`: also the volume slider's geometry, the hit test and the time labels); `media/controls/` keeps the state of each element's controls (`mod.rs`: the auto-hide clock, the fade, a drag; `key.rs`: a key and the `MediaControlsView` that paint draws; `pointer.rs`: the part under the pointer, the press and the drag) and runs the actions through the playback API (`actions.rs`); `document/media_controls.rs` finds the media boxes in one walk of the fragment tree and gives the views to `Images`. The page's mouse hooks (`page/input.rs`, `events.rs`, `frame_input.rs`, `page/media.rs`) pass presses, moves and releases to it; a press on a control gives the page no pointer event and moves the focus to the element. A change of a view builds the display list again without a layout; the controls' due times join `Page::media_next_due`, and `frame_outdated` compares the views' keys. Frames in paint (M14 feature 7a, ADR 0047 section 9): the document's `Images` hold, for each video, its natural size, whether it shows its poster and its current frame (the pipeline's pixmap, shared, not copied); a new frame bumps the node's content generation, and the display list stays. After each layout the page tells each pipeline whether its video has a box (`Pipeline::set_painted`); `Page::screenshot` in virtual time steps only the media until the frames are there (`settle_media`, bounded). `Media` keeps a queue of entries (tasks, and the markers of the selection's stable state); the page hands the tasks to `ScriptRuntime::media_events`, which runs the events and settles the `play()` promises in the same delivery. The pipelines take the process's 16 places (`PipelineSlots::global()`); `Page::isolate_media` gives a test page its own. Evaluations (`Page::evaluate`, `--eval`, the automation's `eval` and `page.evaluate`) give the document a user activation (`Page::set_evaluation_activation`); `Page::evaluate_internal` runs the automation's own scripts without one. Workers (M22 step 3.1, ADR 0057): `workers/host.rs` is `WorkerHost`, the `EngineHost` of a worker's runtime: an empty document, the URL of the script and the origin, and no network yet; only a test uses it so far. WebGL (the Cargo feature `webgl`, M23 step 5a4a): `webgl.rs` has `WebGlHost` (a `GpuHost` and the `HostBudget` of its pages; `Page::set_webgl_host`) and the page's channel, new for each top-level document and given to all its runtimes; the page's turn polls the channel between tasks; `Page::lose_webgl_contexts` is the tests' context loss. Forms of M26 step 5: `forms/custom.rs` (the form owners and submission values of form-associated custom elements) and `forms/numbers.rs` (`valueAsNumber`, `valueAsDate`, `stepUp()` and `stepDown()`, ADR 0013 amendment). `document/canvas_hooks.rs` (M26 steps 7 and 8a, ADR 0071): the canvas hooks that the document and the worker host share: SVG path data, the strings of `ctx.filter`, the JPEG and WebP encoders. | all of the above, `web`, `media`, `canvas`; `gpu-ipc` with `webgl` |
| `automation` | Remote-control protocol: WebSocket server, methods, headless runner, Rust client; `init_script.rs` (`InitScriptFetcher`, `insert_init_script`: a script at the start of the document's `head`, before its scripts; `swb --init-script` and the player tests use it). | `engine`, `net`, `dom`       |
| `js-text`    | JavaScript text: code units of both widths (`Str16`, `String16`), code points, the Unicode data (`unicode/`; generated tables from the UCD 17.0.0: the character classes of the lexer; case mapping with the full mappings and `Final_Sigma` (`case.rs`); normalization after UAX #15 with Hangul by the algorithm, a stable sort of the non-starters and a one-pass composition, in slices (`normalize.rs`); the four-level order of `localeCompare` on the canonical decomposition (`collate.rs`); the names and aliases of the Unicode properties of regular expressions (`property.rs`) and their code point sets, General_Category, Script, Script_Extensions, the binary properties and the emoji strings, as delta-encoded ranges that are decoded on use (`property_sets.rs`, data in `property_data.rs`), and the Canonicalize rule of regular expressions without `u`), numbers and their text forms (`number/`: `StringToNumber`, `parseFloat` and `parseInt` in one bounded pass, decimal digits to Rust's float parser, `parseInt` exact in all radixes; `Number::toString` in all radixes, in radixes other than 10 the shortest digits that read back, the closest of them (Burger and Dybvig's free format, `number/shortest.rs`); exact `toFixed`, `toExponential` and `toPrecision` on multi-precision integers; the en-US `toLocaleString`; the exact sum of `Math.sumPrecise` and `Math.f16round`; the binary16 bits of `getFloat16` and `setFloat16`, `number/binary16.rs`), the integers of `BigInt` (`bigint/`: sign and magnitude in 64-bit limbs, schoolbook multiplication, Knuth's Algorithm D and the single-limb division with a precomputed reciprocal, powers, shifts and the bitwise operators on the two's complement form, `asIntN` and `asUintN`, the exact conversions and comparisons with doubles, `StringToBigInt` and the literals, `toString` in all radixes; a size limit of 2^18 bits, fallible allocation and a cost per operation for the engine's time countdown), a keyed hasher for small integer keys, and the engine's shared recursion budget (`RecursionBudget`). ADR 0026. | — |
| `js-regexp`  | Regular expressions (ADR 0026 section 10). The parser (`parser/`) reads a pattern in the grammar of the `u` and `v` flags or in the web grammar of Annex B.1.2, with all early errors and V8's messages, and builds a tree (`ast.rs`) bottom-up with an explicit stack; the flags of modifiers and the case closure of `i` are resolved into the leaves (character sets of `charset.rs`). The compiler (`compile.rs`) emits a backtracking program of enum instructions (`program.rs`) with counter registers for counted quantifiers and backward instructions for lookbehinds. The matcher (`exec.rs`) is a loop with a backtrack stack and an undo log over both string widths; it stops after a given number of steps and continues on the next call (`Matcher`), within a memory limit that the caller passes; `Matcher::reset` reuses its vectors for the next match. `check_literal` checks literals for `js-syntax` without building the tree. The sets of `\p{...}` and `\P{...}` come from `js-text` and are cached per property in the parser. | `js-text` |
| `js-syntax`  | JavaScript front end: lexer (on demand, by goal symbol), name interner, parser with the early errors, the AST in an arena per script, and the scope analysis (registers, cells, globals by name, captures, a separate body scope for functions with parameter expressions). Cover grammars convert the tree (`parser/patterns.rs`): a literal before `=` becomes an assignment pattern, the expression before `=>` the arrow's parameters; the names, scopes and functions of a cover expression are logged per open scope, so an arrow moves each item once. A class has two scopes: the class scope holds the inner binding of the name (the heritage is evaluated in it), the class body scope holds the private names as bindings named `#x`, which are indices into one implicit binding `%private` (the class's private environment) and take no registers; the parser checks private names when the outermost class ends. The field initializers of a class belong to two synthetic functions (instance; static, with the static blocks as var scopes), so `this`, `super` and captures follow the function rules. `super` and `super(...)` resolve to implicit bindings of the nearest non-arrow function (home object, active function), like `this`. Async arrows come from the call cover `async(...)`; the context of each function says whether `await` is an identifier, an expression or reserved. `parse_module` parses the Module goal and returns the module records of ParseModule (`module.rs`): top-level declarations are registers or cells of the module function (exported ones are cells), imports are cells that the module function receives as captures. `parse_eval` parses eval code with the early errors of its call site; names of direct eval code that do not resolve inside it resolve against the caller. `parse_dynamic_function` parses the source of a `Function` constructor call (`(function anonymous(P\n) {\nbody\n})`, as V8 builds it) and checks with positions that the parameters end at their text's end and that the script is the one function (V8's messages); the function's name `anonymous` is not bound. `parse_event_handler` parses the source of an event handler in the same way, as direct eval code, so that its free names resolve outside (the engine looks them up in the handler's object environments). Annex B.3.2 block functions get their var binding in the analysis, after the parse. `with` bodies and the var scopes of sloppy functions with a direct `eval` are dynamic environments: an implicit `%env` binding holds the run-time record, and each reference in their reach records how many records to check before its static binding. A function with a direct `eval` gets one reference per name of the enclosing functions that its eval code can see (`ScopeTree::eval_outer_references`, resolved from the scope around the function), so it captures every binding that eval code can reach. `parse_lazy_function` (`parser/lazy.rs`, ADR 0054) parses one function again at its first call: the lexer reads the function's text with the offset of its script (`Lexer::new_at`), the parser starts in the context that the first parse recorded in the function's record (`OuterContext`), below a synthetic function that declares the function's captures in the order of its capture list, which the analysis seeds (`analysis::Seed`). The name table keeps the well-known names in one table per process. | `js-text`, `js-regexp` |
| `js`         | JavaScript engine: heap with a mark-and-sweep collector (`heap/`; `heap/gc.rs` also marks the ephemerons of `WeakMap`, runs the late phase that a host asks for (`HostState::trace_late`: the host holds objects back and learns which of them something else marks; M28 step 3b, ADR 0076) and sweeps the weak objects, `heap/weak_roots.rs` the kept set of `WeakRef` targets and the queue of finalization cleanup jobs), values, strings: flat text or ropes, atoms and property keys (`string.rs`; `string/rope.rs` the concatenation rules, the in-place flatten and rebalance, the leaf walk for comparisons and copies), objects with shapes (`object/`; `object/shape.rs` owns one hash index per key list, which all the shapes of a list share, not one index per shape: M20 step 3a, ADR 0026 and 0028 amendments; `object/cache.rs` the inline cache entries of the property sites, their checks and the walks that fill them, with the watch epoch of the prototypes and global objects; `object/table.rs` the table of `Map` and `Set`, `object/collection.rs` the heap operations on it (lookup, insert, remove, iterators, native loops); `object/element_access.rs` the element access of the natives: the rule of ordinary elements, the searches for the next stored index along the prototype chain, the dense array state that allows a shortcut, and the dense builder that makes arrays without the general property definition; `object/dense.rs` the dense vector with a start offset, so that `shift` moves nothing), the bytecode compiler (`compiler/`, `bytecode/`: `mod.rs` the instruction set and the code objects, `verify.rs` the listing and the verifier, `eval_info.rs` the scope descriptions of functions with a direct `eval`; `compiler/expr.rs` expressions, `compiler/assign.rs` assignment and update, `compiler/call.rs` calls, `new`, tagged templates and optional chains, `compiler/function.rs` the function compiler and its registers, scopes and emission, `compiler/statement.rs` statements; `source_text.rs` the source text that the functions of a script share, one byte per unit with a list for the few wide units, and the script name and line index (`Source`); `compiler/support.rs` rejects the constructs that it does not compile yet (`import()`, `import.meta`, top-level `await`) before any function compiles; `compiler/pattern.rs` destructuring, `compiler/params.rs` parameter lists that are not simple, `compiler/iterate.rs` `for`-`of`, `for await`, spread and the loops of `yield*` in generators and async generators, `compiler/class.rs` classes, private names, `super` and the default constructors; `compiler/dynamic.rs` the references in the reach of `with` bodies and of eval vars, and the `with` statement; `compiler/eval.rs` the scope descriptions of functions that call `eval` and the access of eval code to its caller's cells; `compiler/lazy.rs` the plan of a compile (which functions get code, which get stubs that compile at their first call, ADR 0054) and the compile of a stub, which `vm/lazy.rs` runs at the first call; `compiler/lazy_check.rs` compares the code of compiled stubs with the code of a compile at once (`swb-js bench-compile --check-lazy`); `compiler/positions.rs` and `debug_names.rs` give Chromium's source positions and the names of anonymous functions in stack traces), the interpreter with the miss paths of its inline caches (`vm/inline_cache.rs`) and the global cache (`vm/global.rs`), the native loops: natives that call script functions in a loop return their state, and its calls run as frames of the interpreter loop whose returns run the next step (`vm/native_loop.rs`; the array, typed-array and sort callbacks, `replace` with a function), realms, conversions, the internal methods and iterator operations for natives and for compiled code (`vm/`; `vm/internal.rs`, `vm/iter.rs`), the keys of `for`-`in` (`vm/for_in.rs`), Proxy objects: the slots (`object/proxy.rs`), the 13 internal methods with their invariant checks and the generic forms of the internal methods that dispatch to them, which the heap's walks hand over to when they meet a proxy (`vm/proxy.rs`), and `Proxy` with `Proxy.revocable` (`builtins/proxy.rs`), the dynamic environment records of `with` and of eval vars (`vm/env.rs`), `eval`: direct and indirect `PerformEval` and `EvalDeclarationInstantiation`, eval code run as a frame (`vm/eval.rs`), generator objects: the frame moved in and out at `yield`, the resume modes, the steps of `yield*` (`vm/generator.rs`), async functions on the same machinery: the result promise, `await` as an internal reaction that resumes the frame from a job, the end of the body that settles the promise (`vm/async_function.rs`), async generators: the generator object with its queue of requests, `AsyncGeneratorYield`, the await of a return request's value, the completion and the drain of the queue (`vm/async_generator.rs`), async iteration in compiled code: `GetIterator` with kind async, the steps and the awaited close of `for await`, the steps of an async `yield*`, and the Async-from-Sync Iterator (`vm/async_iteration.rs`), promises: the promise objects with their reaction pairs, whose handlers are functions or internal continuations, the resolving functions, `PerformPromiseThen`, the capabilities and `SpeciesConstructor` (`vm/promise.rs`), the job queue with the drain and the rejection tracker (`vm/jobs.rs`; built-in functions with internal slots carry the state of the resolving and element functions), the `Function`, `GeneratorFunction`, `AsyncFunction` and `AsyncGeneratorFunction` constructors (`CreateDynamicFunction`: the source text, its parse and compile charged like eval code, the function object with the prototype of `new.target`; `vm/create_function.rs`), mapped arguments objects, whose mapped elements hold the cells of their parameters, and the template of each realm that the arguments objects after the first are made from in one step (`object/arguments.rs`), the global declarations with the checks of Annex B.3.2.2 (`vm/global.rs`), the run-time parts of classes and `super` properties (`vm/class.rs`), private names: the private environment of each class evaluation, `PrivateGet`, `PrivateSet`, the brands of private methods and `#x in o` (`vm/private.rs`), with the private elements of objects as entries of their shapes under private symbols (`object/private.rs`), the run-time parts of literals: accessors, object spread and object rest, function names of computed keys and template objects (`vm/literal.rs`), rest parameters, spread calls and V8's destructuring messages (`vm/destructure.rs`), array patterns that step a plain array with the built-in iteration without an Array Iterator, with the cache of that check (`vm/array_pattern.rs`), the cache that proves that `ArraySpeciesCreate` of an array is `ArrayCreate` and that the array is spread by `concat` (`vm/plain_array.rs`), the well-known symbols and the symbol registry of the runtime (`vm/symbols.rs`), the `stack` of error objects in Chromium's format (`vm/stack.rs`, `vm/stack_text.rs`), the built-ins (`builtins/`, one module per object or group: `object.rs`, `object_proto.rs`, `object_iter.rs`, `descriptor.rs`, `integrity.rs`, `reflect.rs`, `function.rs`, `generator.rs` (`GeneratorFunction`, its prototype and `%GeneratorPrototype%`), `async_function.rs` (`AsyncFunction` and its prototype), `async_generator.rs` (`AsyncGeneratorFunction`, its prototype, `%AsyncGeneratorPrototype%`, `%AsyncIteratorPrototype%`, `%AsyncFromSyncIteratorPrototype%`), `promise.rs` (`Promise`, its statics and `Promise.prototype`) and `promise_combinators.rs` (`all`, `allSettled`, `any`, `race` and their element functions), `symbol.rs`, `boolean.rs`, `number.rs`, `math.rs`, `iterator.rs`, `global.rs` and others; the iterator helpers are `iterator.rs` (the `Iterator` constructor and the accessors of `Iterator.prototype`), `iterator_helper.rs` (`map`, `filter`, `take`, `drop`, `flatMap` as native state machines with the states of a generator, `%IteratorHelperPrototype%`; the variables of the closure are in `object/iterator_helper.rs`), `iterator_consume.rs` (`reduce`, `toArray`, `forEach`, `some`, `every`, `find`) and `iterator_from.rs` (`Iterator.from`, `Iterator.concat`, `GetIteratorFlattenable`, `%WrapForValidIteratorPrototype%`); `Array` is `array.rs` (the constructor, `from`, `of`, the key order of `Array.prototype`), `array_from_async.rs` (`Array.fromAsync` as a state machine whose awaits are internal reactions), `array_access.rs` (the element loops: `HasProperty`, `Get`, `Set` and `DeletePropertyOrThrow` on an index, the loops that visit only the stored indices, the moves of `shift`, `unshift`, `splice` and `copyWithin`), `array_iteration.rs` (the callback methods), `array_search.rs` (`at`, the searches, `join`), `array_mutate.rs` (the methods that change the receiver, with the shortcuts in the dense vector), `array_copy.rs` (`concat`, `slice`, `flat`, the copying methods) and `array_sort.rs` (`sort`, `toSorted`, a stable merge sort of an index permutation), and `array_species.rs`; `Map` and `Set` are `map.rs` (the constructor, `groupBy`, the methods, `getOrInsert` and `getOrInsertComputed`), `set.rs`, `set_methods.rs` (the ES2025 set methods with `GetSetRecord`) and `collection.rs` (what both share: the key preparation, the receiver checks, `forEach`, the constructors' loop, the iterator objects), over the ordered hash table of `object/table.rs` (entries in insertion order, an open-addressing index with a keyed hash, compaction that corrects the positions of iterators and native loops, the list of unfinished iterators); `WeakMap` and `WeakSet` are `weak.rs` and `WeakRef` and `FinalizationRegistry` are `weak_ref.rs`, with their data (the weak tables over the same hash table, the cells of a registry) in `object/weak.rs`; the strings are `string.rs` (statics, character access, `concat`, `repeat` and the padding as ropes, slices, trimming, the `Builder` that copies with the length and heap checks), `string_search.rs` (the searches: a scan for the first unit for short needles, Knuth, Morris and Pratt for long ones, charged by the unit), `string_replace.rs` (`replace`, `replaceAll`, `split` and `GetSubstitution`, which the `RegExp` methods call), `string_match.rs` (`match`, `matchAll` and `search`, which dispatch to the symbol methods), `string_iter.rs`, `string_annexb.rs`, `string_unicode.rs` (case mapping, `normalize` and `localeCompare` in slices that check the length and heap limits and charge the time) and `uri.rs`; `RegExp` is `regexp.rs` (the constructor with `RegExpCreate` and `RegExpInitialize`, the accessors of `RegExp.prototype`, `exec`, `test`, `toString`, `compile`, `RegExp.escape`, the evaluation of literals: the program is compiled at the first evaluation and kept in the literal's constant), `regexp_exec.rs` (`RegExpBuiltinExec`, `RegExpExec`, the result arrays, and the driver that runs the matcher of `js-regexp` in slices with the time check, a safepoint and the memory bound between them), `regexp_symbol.rs` (`@@match`, `@@matchAll` with the RegExp String Iterator, `@@search`, `@@split`), `regexp_replace.rs` (`@@replace`), `regexp_legacy.rs` (the static properties `RegExp.$1` and the others, as V8 has them) and `regexp_fast.rs` (the shapes that prove that the steps of the specification cannot be observed, for the shortcuts), with the data of the objects and of the realm in `object/regexp.rs`; `JSON` is `json.rs` (`parse` and `rawJSON`), `json_parse.rs` (the text parser: a loop over a vector of open containers, V8's `SyntaxError` messages, the parse records of the source text access), `json_revive.rs` (the reviver walk: a loop over a vector of levels) and `json_stringify.rs` (the serializer: a loop over a vector of levels, one flat output buffer, the cycle check, V8's message for a circular structure); `BigInt` is `bigint.rs` (the function, `asIntN`, `asUintN` and the prototype methods), with the operators on heap values, `ToNumeric`, `ToBigInt`, `ToBigInt64`, `ToBigUint64`, `StringToBigInt` and the comparisons with Numbers and strings, all charged by the cost of `js-text`, in `vm/bigint.rs`, and the literals, their key texts and the size check before the compile in `compiler/bigint.rs`; `ArrayBuffer` is `array_buffer.rs` (the constructor with `maxByteLength`, `slice`, `resize`, `transfer`, `transferToFixedLength`, `isView`, `@@species`, the element conversions that the views share, and `DetachArrayBuffer` for the host) and `DataView` is `data_view.rs` (the constructor, the accessors, `get` and `set` of the eleven element types), with the bytes outside the arenas in the heap accounting, the view records, the element types and their byte encodings, and the bounds checks of views on resizable buffers in `object/buffer.rs`; the typed arrays are `typed_array.rs` (`%TypedArray%` with `from`, `of` and `@@species`, and the 12 constructors), `typed_array_create.rs` (the forms of the constructors, `TypedArraySpeciesCreate`, `TypedArrayCreateFromConstructor`, `ValidateTypedArray`), `typed_array_proto.rs` (the accessors, `set`, `subarray`, `slice`, the iterators, and the key order of all methods), `typed_array_method.rs` (the receiver checks with V8's messages that the methods share), `typed_array_callback.rs` (`forEach`, `every`, `some`, the `find` family, `map`, `filter`, `reduce`, `reduceRight`), `typed_array_search.rs` (`at`, `includes`, `indexOf`, `lastIndexOf`, `join`, `toLocaleString`: the searches compare the bits of the elements in chunks), `typed_array_change.rs` (`fill`, `copyWithin`, `reverse`, `toReversed`, `with`) and `typed_array_sort.rs` (`sort`, `toSorted`: a counting sort and a chunked merge of keys without a comparator, a top-down merge sort of a permutation with one), `atomics.rs` (`Atomics` on integer typed arrays over `ArrayBuffer`s) and `typed_array_base64.rs` (`Uint8Array.fromBase64`, `fromHex`, `toBase64`, `toHex`, `setFromBase64`, `setFromHex`), with the slots, `CanonicalNumericIndexString` and the parts of the exotic internal methods that run no script code in `object/typed_array.rs` (`object/ops.rs` dispatches to it) and the bulk access to the bytes of the elements in `object/typed_window.rs` and the conversions of `TypedArraySetElement` and the `BigInt` elements in `vm/typed_array.rs`; `Date` is `date.rs` (the constructor, `Date.now`, `Date.parse`, `Date.UTC`, the receiver checks and the conversions between UTC and local time), `date_get.rs`, `date_set.rs` (the setters in the ES2025 order of the conversions) and `date_string.rs` (`toString` and the other text forms, `toJSON`, `@@toPrimitive`, `toLocale*String`: the en-US text without arguments, the text of `Intl.DateTimeFormat` with a locale or options), over `date/` (ADR 0027): `time_value.rs` (the calendar of §21.4.1 in integers, exact over the whole range, and `MakeDay`, `MakeTime`, `MakeDate`, `TimeClip`), `zone.rs` (`TimeZone` over the `jiff` library: the offset of a UTC time and the UTC time of a local time with the rules for skipped and repeated times, the zone of the system found at the first use, a POSIX rule or an IANA name, 400-year eras for the years beyond `jiff`'s range, the zone name of `toString` with Chromium's equivalent-year rule for the saving time), `format.rs` (the text forms), `parse.rs` (the date time string format and the printed forms), `iso_variants.rs` and `written.rs` (the other forms of `Date.parse`: ISO 8601 variants, RFC 5322, RFC 850, asctime, English and numeric dates), `zone_names.rs` (the long English zone names and the GMT format) over the generated `zone_names_data.rs` (CLDR 48, `swbtools js-time-zone-names`) and the host hooks for the clock and the zone (`Runtime::set_clock`, `Runtime::set_time_zone`; the shell options `--now` and `--time-zone`); `Intl` (ADR 0027 section 10, ADR 0166): `builtins/intl.rs` (the namespace, the locale lists, the option readers), `intl_datetime.rs`, `intl_number.rs`, `intl_relative.rs` and one file for each other constructor (the constructors and methods; the arguments of `toLocale*String`), over `intl/` (no heap, no interpreter): `locale.rs` (tags, negotiation), `pattern.rs` (date-time patterns and the matching of skeletons, UTS #35), `datetime.rs`, `number.rs` (exact decimal digits, rounding, grouping, the styles) and `relative.rs`, with the generated `data.rs` (CLDR 48, `swbtools js-intl-data`) for English and its types `tables.rs`; for the other languages `cldr.rs` reads the pack of locale data `cldr.pack` and `info.rs` makes the tables of a locale from it, `tags.rs`, `regions.rs`, `segment.rs`, `collator.rs` with `collator_long.rs`, `plural.rs` and `list.rs` use the ICU4X crates; an `ObjectKind::Intl` object holds the format and its bound `format` function; the generator of `Math.random` is `vm/random.rs`, the time charges of number conversions `vm/number.rs`) and the embedding API (`runtime.rs`; the host runs the jobs with `run_jobs`, which ends with `ClearKeptObjects`, takes the unhandled rejections, and runs the finalization cleanup jobs with `run_finalization_cleanup`; `call_function` and `construct_function` call and construct from the host with a `ScriptError` to report, and `script_location` is the call site of the running native; `host/` has the parts for the Web API bindings, ADR 0028 section 6: the registry of host classes with their parents and the brand check, and the host flags that a native reads in one load (`host/mod.rs`; bit 1 "custom element definitions exist", ADR 0035 section 6), the interface objects and prototypes per realm, the member definitions and the host-defined global object (`host/interface.rs`), the lazy creation of interfaces and of the global properties that hold them, with the internal `Value::Lazy` marker that the property reads resolve, which the global `Intl` uses too (`host/lazy.rs`), the hooks for the internal methods of host objects of classes with hooks, which the generic internal methods call as they call the traps of a proxy, with the messages of refusals (`host/hooks.rs`), immutable prototype objects marked by the host (`Runtime::set_immutable_prototype`, `vm/internal.rs`), event handler functions compiled with a scope chain of object environments (`host/handler.rs`), the ECMAScript operations that the Web IDL conversions use (`host/ops.rs`), the host state that the collector traces as a root, and the termination of a task by a native function; the slot of a host object, its class and its host data (a word or traced generic data), is `object/host.rs`, whose slot also has a bit for `[[IsHTMLDDA]]` (copied from the class; `document.all`, M20 step 6c, ADR 0028 notes: `typeof` gives `"undefined"` and the object is falsy and loosely equal to `null` and `undefined`; the heap keeps a sticky flag that sends the operators to the slow check once such an object exists); the `WindowProxy` exotic object is `object/window_proxy.rs` for its slots and `vm/window_proxy.rs` for its internal methods, which forward to the target or call the host's hooks; ADR 0031 section 5); modules (ADR 0034, `module/`): Source Text Module Records as generic heap data with the embedding API (`module/mod.rs`: `parse_module`, `module_requests`, `module_namespace`; the module function of the code kind `Module`, whose prologue puts the environment cells in place with `ModuleCell` and suspends until Evaluate), the graph load with the host hook `HostLoadImportedModule` and the table of pending loads, a root (`module/load.rs`), Link with ResolveExport (memoized), GetExportedNames and InitializeEnvironment and the link errors at the imported name (`module/link.rs`), Evaluate without top-level `await` (`module/evaluate.rs`) and the namespace exotic objects, whose internal methods are hooks that `Runtime::host_hooks` gives for `ObjectKind::ModuleNamespace` (`module/namespace.rs`); every graph algorithm is a loop with an explicit stack. The `swb-js` binary (`main.rs`, `shell.rs`) has a shell with `--module FILE` and its file loader (`shell/loader.rs`), the `test262` runner (`test262/`, module tests through the same loader), `bench-compile` (`bench_compile.rs`) and `--dump-ast`. | `js-text`, `js-syntax`, `js-regexp` |
| `wasm`       | WebAssembly without JavaScript (ADR 0170): `module.rs` (the decoder; a `Module` is immutable and goes between threads), `validate.rs` and `walk.rs` (one walk over a body validates it and, at the first call of the function, compiles it to the register code of `code.rs`), `ops.rs`, `simd.rs` and `numeric.rs` (the operators), `store.rs` (instances, memories, tables, globals, tags; marks for the collector of the host), `exec.rs` (the interpreter: `Store::run` returns an `Outcome` to its driver for a call of the host, the bytes of a memory or a look at the clock), `budget.rs` (the bytes of a page). No `unsafe`, no machine code. | — |
| `web`        | The Web API bindings (ADR 0028 sections 1, 4, 5). `bindings/` is the support code of the generated glue: the binding context `Cx`, the `Host` trait that the engine side implements (node wrappers, content attributes for `[Reflect]`, the glue state), the conversions of Web IDL §3.2 in both directions (`convert.rs`, `to_js.rs`), exceptions with Chromium's messages and their context prefix (`exception.rs`), `DOMException` (`dom_exception.rs`), the overload selection (`overload.rs`), `[Reflect]` (`reflect.rs`) and the shared steps of members, `[LegacyUnforgeable]` templates, `[Replaceable]`, `[PutForwards]` and callbacks (`glue.rs`). The internal methods of legacy platform objects (indexed and named properties, Web IDL §3.9) as host hooks, with Chromium's messages of refused writes (`legacy.rs`), and iterable declarations: the `%Array.prototype%` functions of value iterators, the default iterator objects and iterator prototypes of pair iterators (`iterable.rs`), and the `next` and `return` algorithms of `async_iterable` declarations (Web IDL §3.7.10: the chain of ongoing promises; `async_iterable.rs`). `generated/` is the glue that `swb-webidl` writes from `idl/` (checked in; one module per interface with the trait of its hand-written behaviour, `types.rs`, `mod.rs` with the class numbers, the registration and the creation: the `[Global]` interface of the realm and its ancestors with the runtime, the other interfaces at their first use through the hooks `create_interface` and `global_value`, ADR 0028 section 5, "Lazy interfaces notes"). One list of classes serves both kinds of global, `Window` and `DedicatedWorkerGlobalScope`: the traits of a realm (`bindings/exposure.rs`: `RealmTraits`) decide which names of the list `GLOBALS` its global object gets and which members the `define` functions add (ADR 0057 section 3). The runtime of a document (`runtime.rs`, with `runtime/documents.rs`, `runtime/rendering.rs`, `runtime/evaluate.rs`, `runtime/console.rs` (the console buffer of the page) and `runtime/shared.rs` (what the runtimes of a page share: `PageShared` for all threads, `AgentShared`, `WorkerShared`): `ScriptRuntime` creates a `js::Runtime` with the generated classes, `WindowProperties` and the `Window` global, runs classic scripts as tasks with the time limit and a microtask checkpoint, evaluates expressions into JSON with a serializer compiled before any page script, and keeps the console buffer), the trait `EngineHost` through which the engine lends its document state (`host.rs`), the binding state with the wrapper vector and the side table of `[SameObject]` objects (`state.rs`; `state/documents.rs`: the documents of a runtime; `state/moved.rs`: nodes that move to another document), the DOM interfaces (`dom/`; `Node` and the shared helpers in `mod.rs`, the tree changes and the `ParentNode` and `ChildNode` methods with Chromium's exceptions in `tree_ops.rs` (the members of the mixins come from the macros of `macros.rs`), `Element` in `element.rs`, the attribute algorithms, `Attr` and `NamedNodeMap` in `attrs.rs`, `classList` in `token_list.rs`, `dataset` in `string_map.rs`, `CharacterData`, `Text`, `Comment`, `DocumentType` and `ProcessingInstruction` in `character_data.rs`, `Document` with HTML's `title`, `body` and `head`, the node factories and `getElementById` in `document.rs`, the live `NodeList` and `HTMLCollection` with their caches keyed by the DOM generation in `lists.rs`), `Window` and the named properties object (`window.rs`). The event core (`events/`): `Event` with its state and flags, `CustomEvent`, `ErrorEvent`, `PromiseRejectionEvent`, `PageTransitionEvent` and `document.createEvent` (`mod.rs`), the listener lists by event type with an index by callback and capture (`listeners.rs`), `EventTarget` with the lists of nodes and of the window in the binding state and those of constructed targets in their generic data (`target.rs`), and the dispatch algorithm with `composedPath`, `window.event`, listener exceptions reported, and the entry for events that the engine fires (`dispatch.rs`; `ScriptRuntime::dispatch_event`). The event loop (`event_loop.rs`: the task queue by due time, the microtask checkpoint after tasks and after the listeners of the engine's events, the notification of rejected promises, finalization cleanups), the timers, `queueMicrotask` and `reportError` (`timers.rs`), HTML "report an exception" with `error` and `unhandledrejection` events at the window (`errors.rs`), the page clock with real and virtual time and the document's time origin (`clock.rs`), `performance` (`window.rs`), and in `runtime.rs` the task runner with the stop rules, the budget of long tasks and the evaluation of promises that settle later. Script elements (`scripts.rs`: their state, "prepare", "mark as ready", "execute", the steps after insertions, `HTMLScriptElement`, the JavaScript MIME types) and the parse and life of the document (`document_load.rs`: the parser driven through `EngineHost::parse_step` with its waits for scripts and style sheets, parser tasks, "the end" with the deferred scripts, `DOMContentLoaded`, `load` and `pageshow`, the unload), `readyState`, `currentScript`, `createElement` and `appendChild`. The selector queries (`dom/queries.rs`: `querySelector`, `querySelectorAll`, `matches`, `closest` with `swb_style::Matcher` and the parsed selectors cached by text; the states come from `EngineHost::element_states`), the live lists of `getElementsBy*`, the document collections (`forms`, `scripts`, ...), `document.all` (M20 step 6c: `HTMLAllCollection` over `ListKind::AllNamed`, an interface with `[SwbHtmlDda]`, which gives its objects the `[[IsHTMLDDA]]` slot and a custom call, `web/idl/html.idl`) and the static list of `querySelectorAll` in `dom/lists.rs`, `CDATASection` (M20 step 2: the interface exists for `instanceof`, `createCDATASection` throws in an HTML document, and the HTML parser makes text or comments of CDATA sections), markup and `insertAdjacent*` in `dom/markup.rs` (the serializer and the fragment parser are in `dom`), and `DOMImplementation`, `DOMParser` and `template.content` in `dom/implementation.rs`; the XML documents that scripts make (`createDocument`, `new Document()`), `createProcessingInstruction`, `createCDATASection`, the `xml*` members and `XMLSerializer` in `dom/xml.rs` (ADR 0069; `innerHTML` and the other markup setters parse XML in an XML document, `dom/markup.rs`; `responseXML` and a `Document` as the body of `send()` in `xhr.rs`); XPath in `xpath.rs` (ADR 0070: `document.evaluate()`, `XPathEvaluator`, `XPathExpression` and `XPathResult` over `swb_dom::xpath`; a result keeps node ids and `Attr` objects, the resolver runs between the two passes of the parser, an iterator compares the tree version of its document); `window[name]` with several elements gives a live collection. The HTML element interfaces (`html/`: the interface of an element by tag name, `classes.rs`; `HTMLElement` and the elements with members of their own, `element.rs`; the URL members of `a` and `area`, `hyperlink.rs`, with the `url` crate; `relList`, `sizes`, `sandbox` and their supported tokens, `token_lists.rs`; form owners, `owner.rs`; `input`, `form_controls.rs`; `form`, `select`, `option`, `label`, `fieldset`, `output`, `textarea` and the collections of a form and a select, `forms.rs`; tables, `tables.rs`), the element lists in `dom/element_lists.rs` (`table.rows`, `select.options`, `form.elements`, ...), and the reflected attributes, which come from `idl/html.idl`; the value, the checkedness and the selectedness of controls are the engine's form state, reached through `EngineHost`. The factory functions `Image` and `Option` (`html/factories.rs`; the generator writes `[LegacyFactoryFunction]` and `js` has `Runtime::define_constructor`), and the SVG element interfaces (`svg/mod.rs`: the interface of an SVG element by local name, `className` as `SVGAnimatedString`, `ownerSVGElement`, `viewportElement`; the members come from `idl/svg.idl`, `dataset` and `tabIndex` from the code of `HTMLElement`). The event interfaces (`events/ui.rs`: `UIEvent`, `FocusEvent`, `InputEvent`, `KeyboardEvent`, `CompositionEvent`, `TextEvent` and the state of the UI family; `events/mouse.rs`: `MouseEvent`, `WheelEvent`, `PointerEvent`, `DragEvent`; `events/misc.rs`: `SubmitEvent`, `MessageEvent` and the other events that `createEvent` names), the event handlers (`events/handlers.rs`: the maps of the `on*` IDL attributes and content attributes, the compile at first need, the processing algorithm; the generator writes their glue itself), focus (`html/focus.rs`) and activation (`html/activation.rs`: the activation behaviors in the dispatch, `click()`, `requestSubmit()`, `submit()`, `reset()`); the engine's focus, link and form state is reached through `EngineHost`. The events of the user's input (`events/user.rs`: `UserEvent` describes a mouse, pointer, wheel, keyboard or input event that the engine fires, and `dispatch_trusted` makes the object with Chromium's values; a `wheel` event is cancelable only if a listener on its path is not passive), the tasks that the engine's input needs (`ScriptRuntime::user_focus`, `window_focus`, `commit_change`, `simulated_click`, `implicit_submit`), the `summary` toggle and the `javascript:` URLs of links and form actions in the activation behaviors. `cssom.rs`, `element.style` (`CSSStyleDeclaration` over the `swb_style::cssom` block of the `style` attribute, one block per element kept with the attribute text it stands for; the property names as named properties, `[SwbPropertyNames]`) and the `CSS` namespace (written by hand); `getComputedStyle`, the same interface with a computed target that asks `EngineHost::resolved_value` at each read. `cssom_view.rs`, CSSOM View (geometry and scroll members of `Element`, `HTMLElement`, `Document` and `Window`, `Screen`, `ScreenOrientation`) and `DOMRect`, `DOMRectReadOnly`, `DOMRectList` (`idl/cssom-view.idl`, `idl/geometry.idl`), through the geometry methods of `EngineHost`; `offsetX` and `layerX` of the mouse events that scripts dispatch (`events/mouse.rs`). The scroll methods return a rejected promise for a failed conversion (`[SwbRejectsOnError]`), `innerText` and `outerText` (`html/inner_text.rs`; the engine computes the rendered text), `matchMedia` and `MediaQueryList` with its `change` events (`media_queries.rs`; the lists are event targets whose data holds the parsed `swb_css` list; `onchange` is a handler of an object target), `requestAnimationFrame` (`animation_frames.rs`), and `getBBox`, `getTotalLength`, `createSVGRect` with Chromium's `SVGRect` (`svg/geometry.rs`); `ScriptRuntime::evaluate_media_queries` and `run_animation_frame_callbacks` are the steps of the rendering update that the engine runs. `URL` and `URLSearchParams` over the `url` crate (`url_api.rs`; `idl/url.idl`), `Location` and `History` (`location.rs`: reads come from `EngineHost::url`, writes are requests that the page carries out after the task, `pushState` acts at once in the document's copy of the history), `PopStateEvent`, and structured clone (`structured.rs`: `Serialized`, a record that owns its data and outlives the heap, made and read by iterative walks with the object-reading API of `js` (`crates/js/src/host/inspect.rs`); `structuredClone`, `history.state` and the `state` of `popstate`). `navigator` (`navigator.rs`; `navigator.connection` with `NetworkInformation` and `deviceMemory` since M20 step 6a, with the values of Chromium on Linux, which the YouTube page puts into its requests), `performance` with the entry buffer, `mark`, `measure`, `timing`, `navigation` and the navigation entry (`performance/`: the buffer and User Timing in `mod.rs`, Navigation and Resource Timing in `navigation.rs`; the load milestones come from `document_load.rs`) and `PerformanceObserver` (`performance_observer.rs`; delivery is a task), `crypto` (`crypto.rs`; `getrandom` for the operating system's random source) and `crypto.subtle` (`subtle.rs`: the normalization of algorithms, the errors and the operations; `subtle/primitives.rs`: SHA, HMAC and AES-CTR, AES-CBC, AES-GCM over the RustCrypto crates; ADR 0059), the secure-context flag of a realm (`secure_context.rs`, `RealmTraits.secure`, ADR 0059 section 2), `ReadableStream`, `WritableStream` and `TransformStream` with their readers, writers and controllers, `tee`, `pipeTo` and `pipeThrough`, async iteration, the queuing strategies, `TextDecoderStream` and `TextEncoderStream`, `CompressionStream` and `DecompressionStream` (`compression.rs` over the codecs of `deflate.rs`: `flate2` with the frames of zlib and gzip made in swb; the decompressor makes one chunk of output at a time and waits for the back pressure of its transform stream), and the native source of a complete body, a Blob or a body from the network (`body_source.rs`) (`streams/`, ADR 0058: natives with the standard's names; the internal slots are data of the platform objects; a read is a `streams::default_reader::ReadRequest` (`Promise`, `Iterate`, `Tee`, `Pipe`, `Collect`); the underlying objects are the enums `Source`, `Sink` and `Transformer`, each a page's object or a native one; the queue of chunks and sizes of both controllers is `streams::queue::SizedQueue`; tee steps nest at most 32 deep, deeper ones wait for the outermost step; pipes go on in microtasks; an `AbortSignal` keeps the pipes that it can abort), `atob` and `btoa` (`base64.rs`), `TextEncoder` and `TextDecoder` over `encoding_rs` (`text_codec.rs`), `requestIdleCallback` (`idle_callbacks.rs`; the engine runs the periods through `ScriptRuntime::run_idle_callbacks`) and `document.hidden` (`dom/document.rs`). The generator got static readonly attributes, the buffer source types and frozen `FrozenArray` values; `js` got `Runtime::freeze`, `write_buffer_bytes` and `buffer_range`. `MutationObserver` and `MutationRecord` (`mutation_registry.rs`: the registered observers of the nodes, the transient ones of removed nodes and the queued records as Rust data, installed as the document's mutation sink at the first `observe()`; `mutation_observer.rs`: the JavaScript objects and the delivery as a microtask that the glue of the native calls and the microtask checkpoint queue when the registry asks), `IntersectionObserver` and its entries (`intersection_observer.rs`: the update of the rendering update, a delivery task), `ResizeObserver`, its entries and `ResizeObserverSize` (`resize_observer.rs`: the gather and broadcast loop and the loop error), through `EngineHost::observed_box` and `client_rects`; `ScriptRuntime::run_resize_observers` and `update_intersection_observers` are steps of the rendering update that the engine runs. `abort.rs` (`AbortController`, `AbortSignal`, the `signal` option of `addEventListener`, `AbortSignal.timeout` as a task) and `fetch/` (`Headers` with guards, `Request`, `Response`, the state of a body in `body.rs` (`Content`: shared bytes, a page's stream, a body from the network or used; the stream is made at the first read of `body`), the read of a whole body in `consume.rs` (a `ReadRequest::Collect` over a stream, or a wait for the end of a body from the network; the promise settles in a task, `Task::BodyRead`), the bodies that arrive in parts in `network.rs` (`NetBody`, a reader of a `swb_net::Incoming`; `Bodies`, the table of the runtime, with the readers and pulls that wait; `Task::BodyPart`; M22 step 6), `fetch()` through `EngineHost::start_api_fetch` and `ScriptRuntime::api_fetch_completed`). `xhr.rs` (`XMLHttpRequest`, `XMLHttpRequestUpload` and the progress events: the request goes through `fetch::start_request`, the engine's API path, and the whole sequence of events of a response runs in the task of its completion), `file_api/` (`Blob` as a list of shared byte slices, `File`, Blob URLs in `mod.rs`, their store in `urls.rs`: one per agent, behind a mutex; `FormData`, `FormDataEvent`, the multipart body and its parser in `form_data.rs`; `FileReader` in `reader.rs`), `image_events.rs` (the `load` and `error` events of images and style sheets that the engine hands over, and `img.decode()`), and `navigator.sendBeacon` (`navigator.rs`); the engine side is `document/element_events.rs` (the `img` elements it watches for events, also outside the document, and the queue that the page delivers in its pump) and `EngineHost::form_entries` and `image_info`. `media_element.rs` (M14 features 6a and 6b): the members of `HTMLMediaElement` and `HTMLVideoElement`, `MediaError` (one object until the error changes) and `TimeRanges`, through `EngineHost::media_state`, `media_command`, `media_play`, `media_task_begin` and `can_play_type`; the pending `play()` promises per element (`DocState::plays`, at most 65,536); `new Audio()` in `html/factories.rs`; the engine hands over the element's events and promise settlements through `ScriptRuntime::media_events`. Media Source Extensions (M15 step 3a, ADR 0048): `media_source.rs` binds `MediaSource`, `SourceBuffer` and `SourceBufferList` (IDL `media-source.idl`) through the `EngineHost` methods of `host.rs`; `URL.createObjectURL` stores a source's URL in the Blob URL store (`file_api`); `media_element.rs` has the cheap reads of `currentTime`, `paused` and `buffered` (`EngineHost::media_current_time`, `media_paused`, `media_buffered`: no whole media record); the `on*` attributes of these objects have the class `Object` in `events/handler_names.rs`. Text tracks (M15 step 4a, ADR 0048 section 9 and its "Implementation notes (M15 step 4a)"): `webvtt.rs` is the WebVTT file parser and cue text parser (plain Rust, no DOM; the limits of 4 MiB, 100,000 cues and 64 KiB per cue), `text_tracks.rs` binds `TextTrackList`, `TextTrack`, `TextTrackCueList`, `TextTrackCue`, `VTTCue`, `HTMLTrackElement.readyState` and `track`, and `addTextTrack`: the records of tracks and cues are `Rc` cells in the document's state (`TextTracks`) that the wrappers hold; `sync` makes a list match the `track` children when a script reads it and when the engine reports a changed `track` child (`MediaTask::SyncTracks` from `document/changes.rs`); a track's file is fetched through `fetch::start_request` with `Destination::Track` and the CORS mode of the media element's `crossorigin`; `TrackEvent` is in `events/misc.rs`. The cues on the media clock (M15 step 4b): `cue_timeline.rs` keeps the cues of one track with no DOM (the order of `cues`: start up, end down, creation; the active flags; sorted starts and ends; the next boundary; HTML "time marches on" with Chromium's measured order of events), and `text_tracks/clock.rs` (a child module of `text_tracks.rs`) runs it for each media element, fires `enter`, `exit` and `cuechange` (at the track and its `track` element), pauses for `pauseOnExit`, answers `activeCues`, and tells the engine the next boundary (`EngineHost::media_set_cues`; it reads the position through `media_cue_clock`). Fullscreen (M15 step 5): `fullscreen.rs` holds the promises of `requestFullscreen` and `exitFullscreen` (the engine settles them by number, `FullscreenSettle`) and fires the events that the engine queues (`FullscreenFire`); the IDL is `idl/fullscreen.idl`. Pointer lock (M23 step 7a): `pointer_lock.rs` holds the promises of `requestPointerLock` and fires the events that the engine queues; the IDL is `idl/pointerlock.idl`. Pointer capture (M15 step 6a): `pointer_capture.rs` maps `setPointerCapture`, `releasePointerCapture` and `hasPointerCapture` (IDL in `idl/pointer-events.idl`) to `EngineHost` and turns `PointerCaptureError` into Chromium's exceptions. Review fixes of 10b: memory outside the script heap that a task takes (the bytes of a response, request headers, the result of a `FileReader`) is charged at once (`Heap::generic_resized`), and a task ends with a safepoint when a collection is due (`ScriptRuntime::collect_between_tasks`), because the tasks of a response run no script. `dom_matrix.rs` (`DOMMatrixReadOnly`, `DOMMatrix` with the window alias `WebKitCSSMatrix`, `DOMPointReadOnly`, `DOMPoint`; the math in `matrix.rs`, the string form through `swb_style::parse_transform_list`); the generator got `[LegacyWindowAlias]` and `[SwbLateMembers]` (operations defined after `constructor`, Chromium's order). `dialogs.rs` (`alert`, `confirm`, `prompt` dismissed at once with a bounded `debug!` log; `print()` with `beforeprint` and `afterprint` and the print-when-loaded flag that `document_load.rs` runs after `load`) and `clipboard.rs` (`navigator.clipboard`: `readText` and `writeText` reject with `NotAllowedError`, the answer of Chromium without a permission). `domain.rs` (`document.domain`, `originAgentCluster`: the getter, the setter's checks without effect), `messaging.rs` (`window.postMessage` to the own window: the target origin check, the posted message task `Task::Message`, the bounded queue of serialized messages, the trusted `MessageEvent`), the empty `PluginArray` and `MimeTypeArray` of `navigator.rs`, `serialize_with_transfer` in `structured.rs`; the engine keeps the modality of `:focus-visible` (`DocumentState::keyboard_modality`, `EngineHost::keyboard_modality`), and `swb_style` adds text fields to the elements that match `:focus-visible` whenever they have the focus. `cssom_sheets.rs` (`document.styleSheets`, `sheet` of `style` and `link`, `StyleSheet`, `CSSStyleSheet` with the legacy `rules`, `addRule` and `removeRule`, its constructor, `replace` and `replaceSync`, `CSSRuleList`, `CSSRule` and its subclasses, `MediaList`; one wrapper per sheet and rule, kept in maps keyed by the address of the shared model, swept of entries that only their wrapper holds), and `CSSStyleRule.style` as a target of the `CSSStyleDeclaration` of `cssom.rs`. `adopted.rs` is `adoptedStyleSheets` of `Document` and `ShadowRoot`: a `Proxy` over an `Array` whose handler (a host object that names the scope) has native `set`, `defineProperty`, `deleteProperty` and `preventExtensions` traps, which check each value and keep the engine's list (`EngineHost::adopted_sheets`) equal to the array (ADR 0036 section 6). Module scripts (`scripts.rs`, `scripts/modules.rs`, `scripts/module_map.rs`, `scripts/module_hooks.rs`, `scripts/import_map.rs`, `scripts/preload.rs`; ADR 0034 sections 8 to 11 and its "3b-1" and "3b-2 implementation notes"): `type=module` elements go through "prepare" into the lists of `defer`, `async` and ordered scripts; the module map of the document (one entry per URL with its fragment: fetching, fetched text, a record, a parse error or a failure; fetch sharing for URLs that differ in the fragment; 65,536 entries) fetches through `EngineHost::fetch_module` and `ScriptRuntime::module_fetched` and keeps its records alive through `DocState::trace`; the module hooks of the engine (installed before the first compile) resolve specifiers with the document's import map (`import_map.rs`: inline `type=importmap` scripts, parsed with `serde_json` and merged as HTML says, prefix and scope lookups in hash maps, the resolved module set; registered when the element executes) against the referrer's URL (a module's URL; a classic script's base URL through the number that `eval_named_at` gets, `module_map::script_number`; the document's URL for handlers and code without a script), answer loads from the map, load the whole graph of an `import()` before they answer, and define `import.meta.url` and `resolve`; an element links its root when the graph is loaded (at once, or in `Task::ModuleReady` after the reaction of the load's promise), is ready, evaluates, and reports graph errors and rejections of top-level `await` at the window. `link rel=modulepreload` (`scripts/preload.rs`; the engine lists the parser's links through `EngineHost::take_parser_links`, scripts' links come through `after_insertion` and `attribute_changed`) fetches one module into the map with quiet options (`module_map::preload`) and fires `load` or `error` at the link in `Task::LinkEvent`. `message_port.rs` (with the plain data in `message_port/hub.rs`; `MessageChannel` and `MessagePort` in one document: the registry of ports with ids, entangled partners and queues, shared with the port objects (`PortState` in the data of their event target) so that a freed port object removes its entry; a sweep removes the travelling ports that nothing reaches; a pair holds each other strongly; one task `Task::PortMessage` for each port that has messages, queued after the last listener ran; the budget of waiting messages (window and ports) and the limit of live ports; ADR 0031 section 7; the registry is a hub of plain data (`message_port/hub.rs`) that the runtimes of a page share, each runtime has its table of port objects and its budget, and `messaging.rs` holds the `Mail` that the page hands from one runtime to another between tasks: `Page::hand_over_mail`, ADR 0031 "Done (feature 14a)"), ports as items of the serialization record in `structured.rs` (`Item::Port`, `Serialized::ports`, `deserialize_with_ports`) and `MessageEvent.ports` as one cached frozen array (`events/misc.rs`). `range.rs` (`AbstractRange`, `StaticRange`, `Range` and `Document.createRange`, M10 sub-feature 9b-1, ADR 0039: the object holds the id of its entry in the arena of its nodes (`swb_dom::ranges`), the table knows the document of each entry, a boundary point in another arena moves the entry there, a range whose root moves to another arena goes with it (`range::moved` from `state::move_node_state`), the offsets of character data are bytes in the arena and UTF-16 code units in the API, the work of the steps is charged by `after_request`; the contents operations and `createContextualFragment` in `range/contents.rs` (9b-3: the range's document is the current one for the call; Chromium's exceptions, the frames and the focus in removed contents, the steps of inserted scripts, the cloning steps and upgrade reactions of copies), `getClientRects` and `getBoundingClientRect` in `range/geometry.rs` through `EngineHost::range_rects`). `selection.rs` (`Selection`, `Window.getSelection` and `Document.getSelection`, M10 sub-feature 9b-2, ADR 0039 section 3: one object per document with a browsing context in `DocState::selection`, which keeps the `Range` object of the selection's entry; the methods change the arena's state (`deleteFromDocument` with the deletion of `range/contents.rs`), a change queues `selectionchange` at the document in the queue of `html/selection_events.rs`; `toString` and `containsNode` ask the engine, `EngineHost::selection_text` and `visual_range`). `tree_walker.rs` (`TreeWalker` and `Document.createTreeWalker`, M10 feature 9a: the object holds `whatToShow`, the filter, the active flag and the current node as a document key and a node id; the root is the host word, which a move of the root updates; the steps read the tree when they run, so no arena keeps an entry; `Element.ariaNotify` and `Document.ariaNotify` are no-ops that check their arguments). `node_iterator.rs` (`NodeIterator`, `NodeFilter` and `Document.createNodeIterator`: the objects hold an id, `whatToShow`, the filter and the active flag; the position of each iterator is plain data in the arena of its root (`swb_dom::iterator`), which the change functions update before a node leaves a tree; a table of ids and arenas, the list of ids that the collector freed (shared with the arenas, which drop those entries at their next removal), the move of the entries with a root that goes to another arena, the pointers that follow a node to another arena (an index of them), and the work counter that `after_request` charges to the time limit; ADR 0028 "Feature 15a"). `document_write.rs` is `document.write` and its budget of waiting text, and `page_budget.rs` the budgets that the runtimes of a page share (blob URLs, held blobs, waiting messages, mutation records; ADR 0031 section 11). Custom elements (`custom_elements/`, ADR 0035 and its "4a implementation notes"): the definitions of the agent in `WebState` and the registry of each window in `DocState` (`mod.rs`), `CustomElementRegistry` and `window.customElements` (`registry.rs`: `define` with Chromium's checks, reads and messages, `get`, `getName`, `whenDefined`, `upgrade`), the HTML element constructors with the construction stack (`constructor.rs`; the generator calls `Host::html_constructor` for `[HTMLConstructor]`), "create an element" with the synchronous flag for `createElement` and `createElementNS` (`create.rs`), the upgrade and the upgrade candidates of a definition (`upgrade.rs`), and the reactions (`reactions.rs`: the element queues, the reactions stack as one `Vec` with marks, the backup element queue and its microtask, the invocation with the nesting limit of 43 and the budget), and the reactions of DOM changes (`sink.rs`, ADR 0035 "4b implementation notes": `mutation_registry::Sink` is the document's mutation sink and a dispatcher to the mutation observer registry and to the agent's `Reactions`, each acting only while it is active; `Reactions` has a Rust copy of what it needs of the definitions and of each window's registry, so that the sink walks inserted, removed and adopted subtrees and enqueues connected, disconnected, attribute and adopted reactions without the runtime; `swb_dom::MutationSink::adopted` reports an adoption; clones, `importNode` and the fragment parser's copy enqueue upgrades from the web layer; a transplant to another arena re-keys the queued elements); `bindings/ce.rs` is the `[CEReactions]` scope that the generated glue puts around the call of a member (one test of bit 1 of `Runtime::host_flags` while the agent has no definition). Shadow DOM (ADR 0036, sub-feature 5a): `ShadowRoot` with its members, `innerHTML` (the host is the context of the fragment parse), `styleSheets` (the sheets of the root's `style` and `link` elements, which the engine collects with the root as their scope and does not apply until 5c) and `activeElement`; `Element.attachShadow` (the disable-shadow flag of a definition: `custom_elements::shadow_disabled`), `shadowRoot`, `slot`, `assignedSlot` (`dom/shadow.rs`); `HTMLSlotElement` (`html/slot.rs`); `slotchange` fires in the mutation observer microtask after the observers' callbacks (`mutation_observer.rs`, `deliver`); the custom element walks are shadow-including, and an upgrade fails for a definition with the disable-shadow flag and an element that has a root. `[SwbNullIsInvalid]` on a dictionary makes `null` a `TypeError` (Chromium's `attachShadow(null)`). Events and focus through shadow trees (ADR 0036 sub-feature 5d): the path of `dispatch` follows DOM "get the parent" (`swb_dom::Document::event_parent`: assigned slots, hosts), retargets the target and `relatedTarget` for each struct, and holds its nodes as `Target::Node(DocKey, NodeId)` so that a wrapper is made only for a node with a listener or one that a script reads, in the node's own document (`events/mod.rs`, `dispatch.rs`); an event that the engine fires, other than `click`, skips its path when no listener or handler of its type can exist (`events/listened.rs`: the types ever added in the runtime, and `swb_dom::Document::ever_had_on_attribute` for content attributes, `dom/src/handler_attrs.rs`); the activation target is searched on that path (`swb_dom::click_target` takes the nodes of the path); `document.activeElement` is retargeted, `focus()` of a host that delegates focus goes to its focus delegate (`EngineHost::focus_delegate`). Popovers (ADR 0037 sub-feature 6a): `html/popover.rs` has the host of `dom`'s algorithms for scripts (`beforetoggle` dispatched at once as a trusted `ToggleEvent`, `Task::Toggle` for the coalesced `toggle`), `showPopover`, `hidePopover`, `togglePopover` with Chromium's messages, `popoverTargetElement` (the element a script set, kept by node id in `DocState::popover_targets`), the invokers (`Kind::Invoker` and the popover branch of the activation behavior in `html/activation.rs`) and the attribute change steps of `popover` and `popovertarget` (`dom/attrs.rs`); dialogs (6d): `html/dialog.rs` has `HTMLDialogElement` (`show`, `showModal`, `close`, `requestClose`, `returnValue`, `closedBy`), `Task::DialogToggle` and `Task::DialogClose`, and the form method `dialog` that `submit` in `html/activation.rs` runs; `ToggleEvent` is in `events/misc.rs`; `navigator.userActivation` (`UserActivation`, 6c) reads the document's activation state through `EngineHost`. The gaps of openstreetmap.org (M12 feature 2): `Attr` inherits from `Node` without an arena node (`dom/attr_node.rs`: a `Node` member of an `Attr`, or with an `Attr` argument, answers `Exception::AttrNode` and `glue::run` calls `node_member`; `[SwbNotANode]` in the IDL), `image_data.rs` (`ImageData`, serializable: `Item::ImageData` in `structured.rs`), `workers.rs` (M22 step 3.3, ADR 0057: the `Worker` object; its constructor makes the pair of ports of the worker and gives the engine a `WorkerStart`, plain data; `OwnedWorkers` ends the workers with their document or runtime; a host that starts no workers gets an `error` event at the `Worker` (`NoWorker`); step 3.6: a worker's runtime makes nested workers the same way and owns them), `scripts/worker_module.rs` (M22 step 3.6: the root of a module worker is parsed and put into the module map, its graph loads like an `import()`, a task links and evaluates it and the worker's port starts when the evaluation returns; the descendants come through `EngineHost::fetch_module_script` and `ScriptRuntime::receive_module`), `worker_global.rs` (M22 step 3.1, ADR 0057: the global object of a dedicated worker for `ScriptRuntime::for_worker`, with `WorkerLocation` and `WorkerNavigator`; the runtime has one realm without a `WindowProxy` and uses the same `DocState`, where "the window" is the global object; messages and unhandled errors go through the worker's end of a pair of ports with its owner, `message_port/worker_ends.rs`, and `worker_closing` tells that the worker called `close()`), `import_scripts.rs` (M22 step 3.5: `importScripts()`, which asks the engine for each script, and the muted errors of scripts of other origins in workers), `html/canvas.rs` (`getContext`: the 2D context, `null` for the other ids; WebGL ids first fire `webglcontextcreationerror` on a canvas without a 2D context), and `canvas_2d.rs` (`CanvasRenderingContext2D` over `swb_canvas::Canvas`, ADR 0051: the context in the element's side table, the reset by `width` and `height` from the attribute change steps, the `fillStyle` setter without allocation for hex strings and with a cache of parsed strings). With the Cargo feature `webgl` (ADR 0060 section 9; M23 step 5a3a), `webgl/` is WebGL 2: `context.rs` (`Context`: the ids of a context's objects, counted up and never reused; the shadow of the state that the rules need; the error flags; the argument checks of WebGL 2 and OpenGL ES 3.0.6 of the state calls of step 5a and the buffers; `getParameter` from the shadow and the limits), `state.rs` (the other fixed-function state, the stencil rule of the draws, `clearBuffer*`), `vertex.rs` (the vertex attributes, their current values and the vertex array objects, each with its shadow; a deleted buffer lives on while a vertex array that is not bound uses it), `buffers.rs` (`bufferSubData`, `copyBufferSubData`, `getBufferSubData` through the read area, uploads over 64 MiB in parts), `programs.rs` (shaders and programs; `compileShader` and `linkProgram` run the shader checker `swb-glsl` in the browser, ADR 0061; a link that passes records the emitted text of both shaders and the uniform list; the status, logs, locations and reflection come from the checker; the "driver rejected the program" path of ADR 0060 section 3), `uniforms.rs` (the `uniform*` forms with their type rules, a shadow of the values per program for `getUniform` and the samplers' units), `textures.rs` (units, the images of each texture by cube face and level, immutable storage, `generateMipmap`, parameters, the pixel store, the bytes of each image), `formats.rs` (the format and type tables of WebGL 2 §3.7.6 and OpenGL ES 3.0.6 Tables 3.2 to 3.14, the transfer sizes, the conversions of image sources, the format rules of copies), `uploads.rs` (`texImage2D/3D`, `texSubImage2D/3D` from views and image sources, uploads over 64 MiB in parts, `copyTex*` cut to the read framebuffer, the compressed calls), `samplers.rs` (sampler objects, the sampler of each unit, `getShaderPrecisionFormat`), `texture_bindings.rs` (the texture and sampler members; the upload sources: views, 2D and WebGL canvases, `ImageData`, image elements), `sources.rs` (the 2D canvas and `ImageData` as upload sources, read only in the region of an upload), `framebuffers.rs` (texture, layer and renderbuffer attachments, completeness by OpenGL ES 3.0.6 §4.4.4 with WebGL's and Chromium's rules (dimensions, sample counts, one image at two color attachments), every attachment parameter, draw and read buffers), `renderbuffers.rs` (renderbuffers, their storage and bytes times samples, `getInternalformatParameter` from the driver's sample counts in `Ready`), `blits.rs` (`blitFramebuffer` with the rules of OpenGL ES 3.0.6 §4.3.3 and WebGL 2, the drawing buffer multisampled with `antialias`; `invalidate(Sub)Framebuffer` checks its arguments and records nothing), `queries.rs` (query objects whose results the GPU process reports with the `Completed` of their flush, applied between tasks; sync objects without a driver object: a sync is the task that made it, signaled when that task's flushes completed), `draws.rs` (the checks of the draws, with the index range of ADR 0060 section 7 against the element array buffer's copy and the fragment output types against the color buffers), `bindings.rs`, `object_bindings.rs`, `framebuffer_bindings.rs` (framebuffers, renderbuffers, `readPixels`), `list_bindings.rs` (the list arguments) and `members.rs` (the members of the generated trait; the members that are not done set `INVALID_OPERATION` with a warning once per context and member, ADR 0060 section 10), `page.rs` (`PageGl`, what a page's contexts share: the sink, the memory budgets of the page and of the `GpuHost`, the 16 contexts of a page and 32 of a host, the flush and the `webglcontextlost` tasks at the end of a task, the tasks whose flushes have not completed for the sync objects, and in virtual time the wait for the `Completed` of a task that made a sync or ended a query), `sink.rs` (`GpuSink`: a page's `swb_gpu_ipc::Channel`, or the tests' `Recorder`; `HostBudget`), `limits.rs` (swb's caps lowered by the driver's `Ready`), `drawing.rs` (the attributes and the size of the drawing buffer), `errors.rs`, `present.rs` (the canvas bitmap of a context from `EngineHost::new_canvas` at the drawing buffer's size, its frame source `Frames`, and the reads of a WebGL canvas for `drawImage` and `toDataURL`). A call that passes is recorded as a `swb_gpu_ipc::Command`; `ScriptRuntime::set_webgl_sink` gives a runtime its sink (none: `getContext('webgl2')` is `null`); `ScriptRuntime::poll_webgl` applies the GPU process's reports between tasks, and a canceled `webglcontextlost` queues the restore task. `wasm/` is the JavaScript API of WebAssembly (ADR 0170), written by hand: `agent.rs` (the `swb_wasm::Store` of a runtime, its marks in a collection of the JavaScript heap, the bytes of the memories in their `ArrayBuffer`), `calls.rs` (the driver of the interpreter and the calls in both directions), `values.rs`, `module.rs`, `instance.rs`, `objects.rs`, `streaming.rs`. M26 steps 5 and 6: `custom_elements/forms.rs` and `custom_elements/internals.rs` (form-associated custom elements, `ElementInternals`), `html/numbers.rs` and `html/command.rs` (the control members, `command` and `commandfor`), `caret.rs` (`CaretPosition`), `dom/unsafe_html.rs` (`setHTMLUnsafe`, `parseHTMLUnsafe`, `getHTML`) and `dom/document_members.rs` (`lastModified`, `dir`, the body colors). `canvas_blob.rs` (M26 step 8a): `toDataURL()` and `toBlob()` (PNG, JPEG, WebP; the callback task `Task::CanvasBlob`), and since step 8b `convertToBlob()` (the same task settles its promise: `BlobWait`). `canvas_source.rs` (M26 step 8b, ADR 0071 section 8): the image sources of `drawImage`, `createPattern` and `createImageBitmap` (canvas, `<img>` raster or SVG, `ImageBitmap`, `OffscreenCanvas`; `Resolved`, `VectorUse`) and the charges to the canvas budget with the collection of a full one. `canvas_bitmap.rs`: `ImageBitmap` and `createImageBitmap` (crop, resize, flip, Blob and ImageData sources). `canvas_offscreen.rs`: `OffscreenCanvas` (its state is `TargetData::offscreen`) and its 2D context, which is the context of `canvas_2d.rs` with an `offscreen` object in place of an element; in a window and in a dedicated worker, whose host has a canvas budget and the system fonts of its own (`WorkerHost`), and whose canvases share one cap with the other workers of the page (`SharedCanvasBytes`). `canvas_path2d.rs` (M26 step 7): `Path2D` (SVG path data, `addPath`) and the radii of `roundRect`. `web_socket.rs` (M27 step 2, ADR 0072): `WebSocket` and `CloseEvent` in windows and dedicated workers: the constructor checks the URL and the subprotocols, `Loader::open_socket` (through `EngineHost::open_socket`) starts the connection, and the wake-up of the loop (`poll_bodies`) queues one `Task::Socket` for each socket with an event; `live_table.rs` has the objects that are not closed by an id (the collector keeps one that a listener can hear or that has data to send; the table does not hold the object). `event_source.rs` (M27 step 3, ADR 0072 sections 8): `EventSource` in windows and dedicated workers: the stream is the body of a `fetch()` in parts (`fetch::start_request` with `Request::event_stream`, an `Incoming` that `fetch::network::open_alone` reads outside the table of bodies), the parser of HTML §9.2, reconnection and `Last-Event-ID`; a `Task::EventSource` gives the next event or the next connection; the same `LiveTable` keeps the objects. `broadcast_channel.rs` and `message_port/channels.rs` (ADR 0072 section 9): `BroadcastChannel`, an entry of the port hub without a partner, found by the storage key and the name; the message is one record that the queues of all receivers share. | `js`, `dom`, `css`, `style`, `net`, `canvas`, `wasm`; `gpu-ipc` with `webgl` |
| `webidl`      | A development tool, not a dependency of the browser: the parser of the WebIDL subset of ADR 0028 section 5 (`lexer.rs`, `parser.rs`, `ast.rs`; errors with file and line), the checked model of a set of files (`model.rs`: partials and mixins merged, typedefs resolved, extended attributes checked, classes ordered parents first; `legacy.rs`: the special operations of each interface with the inherited ones, and the checks of special operations and `iterable`; `exposure.rs`: in which realms an interface and a member exist, from `[Exposed]`, `[SecureContext]` and `[Global]`, also those of partial interfaces and mixins, ADR 0057 section 3) and the generator of the glue (`emit/`; `emit/async_iter.rs` the glue of `async_iterable<V>`; `emit/legacy.rs` the hooks of legacy platform objects and the natives of pair iterators; the extended attribute `[SwbHtmlDda]` of `model.rs` makes an interface's objects `[[IsHTMLDDA]]`, M20 step 6c). The extended attribute `[SwbFeature=name]` (on an interface, a partial interface, a mixin or a member; ADR 0060 section 9) puts `#[cfg(feature = "name")]` on the generated module, its `mod` line, its class registration, its global names, its dispatch and, for a member, its trait method, native and definition; the classes of gated interfaces are numbered after all others, so the checked-in output is the same for builds with and without the feature. Not everything is gated: the dictionaries, enumerations and unions of `webgl.idl` (`types.rs`) and the class number constants of the gated interfaces compile in a default build as dead code; no name of them reaches script. The binary (`just bindings`) writes the sets of `binding_sets`; a test checks that the checked-in output is fresh. | — |
| `macos`      | What the window needs from macOS and winit does not have (ADR 0162): the presentation of frames through `IOSurface`, the menus, the URLs of other applications, the clicks in the title bar and the input methods; and the compositor (`compositor.rs`, ADR 0187), which puts the picture of a window together with Metal. Empty on other systems. It has `unsafe` code. |
| `media`      | Media playback (ADR 0047), safe Rust: the byte sources (`ByteSource`, `FileSource`, `MemorySource`; `source.rs`), the metadata of a file and the color rule of a frame (`info.rs`: `MediaInfo`, the selected video and audio tracks, codecs, natural size, color tags, `conversion`), the errors by the element's codes (`error.rs`), and, with the feature `ffmpeg`, the parts of decoding (`decode.rs`: `Demux` with the track selection and the limits of ADR 0047 section 11, `VideoDecoder` with the conversion into a `tiny_skia::Pixmap`, `AudioDecoder` with 48 kHz stereo `f32` output and the drop of samples before a seek target; each `Send`) and `MediaFile`, which runs them in order on one thread with seeking to an exact frame (`file.rs`: the in-order reference decode that the tests compare the pipeline with; the pipeline does not use it; `seek.rs` has `seek_demux` and `SeekFilter`, which both use). The media pipeline (`pipeline/`, feature `ffmpeg`; ADR 0047 sections 6 and 7): `Pipeline`, which the media element owns and drives on the page thread (`update(now)` with the page clock's time returns `Report`s; `play`, `pause`, `seek`, `suspend`, `resume`, `next_due`, `has_pending_work`, `current_frame`; `mod.rs`, with the due times and the pending work in `due.rs` and the update step in `update.rs`), a demux thread and a video thread per open resource (`demux/`, `video.rs`) around one mutex-guarded state (`shared.rs`; runs and epochs, so that close, suspend and seeks never wait for a thread), `PipelineSlots` (at most 16 open pipelines per process, a FIFO of waiting ones, the count of detached threads; `slots.rs`), the no-progress watchdog (`watchdog.rs`), the pixmap pool (`pool.rs`), the audio backlog of the demux thread (`backlog.rs`), the watchdog's progress and waits in the byte source (`progress.rs`), the rate of the packets (`rate.rs`: `RateWindow`, `AverageRate`) and `SourceOpener` (`opener.rs`); AV1 packets go to `re_rav1d` (`av1.rs`; ADR 0207) and, on macOS, HEVC samples to VideoToolbox (`hevc.rs`: the parameter sets, the access points and the order of the pictures; ADR 0209); the demux thread is `demux/` (`open.rs`, `audio.rs`, `feed.rs`, `debug_log.rs`). M16 (live streams): `ByteSource::ready_probe` and `start_offset`, `Report::Duration`, `Pipeline::set_live_stream`, `input_rate`, `time_of_byte` and `input_starved`, the resume lead of an underrun that the network caused, and the rule of `slots.rs` that a pipeline whose server is silent gives its place up. Without FFmpeg: `MediaClock` and `ClockSource` (`clock.rs`), `SampleRing` (a lock-free ring of one producer and one consumer, `AtomicU32` cells, an atomic gain, and `RingBase`, the mapping from ring position to media time that the consumer reads without a lock; `ring.rs`), and `timeline()`, the start and the duration of the element's timeline per container (`origin.rs`). The audio output (`output/`, M14 feature 8; ADR 0047 section 8), in every build: `Mix`, the real-time callback that sums the sample rings of the playing elements (32 slots; it never blocks, allocates or frees), `Output`, the process-wide control (the device's states, the 2 s, 30 s and 100 ms timers, the fallback to the silent output), `Source`, an element's place in the mixer and its audio clock, and the device behind the `Backend` trait (PipeWire with the feature `pipewire`, `output::fake` for tests). Media Source Extensions (`mse/`, M15 step 3a, ADR 0048), plain Rust in every build: the ISO BMFF byte stream reader (`boxes.rs`, `init.rs`, `moof.rs`, `parser.rs`: partial boxes between appends, the initialization segment, the frame table, the NAL length check), `SourceBufferCore` (`buffer.rs`: coded frame processing in integer microseconds, removal, eviction, the quota, `buffered`), track buffers of GOPs (`track.rs`) with ranges (`ranges.rs`), the type strings (`mime.rs`) and the frame bytes charged on the page's media budget through `swb_net::MediaLease` (`lease.rs`). The pipeline has two inputs (`decode::Input`, both on the demux thread; M15 step 3b1, ADR 0048 section 6): a byte source that FFmpeg's demuxer reads, or the packet feed over the track buffers of a `MediaSource` (`feed.rs`: `FeedSource` with the active video and audio buffers, the GOP rule, the waits at the end of the data and before gaps; `Pipeline::open_feed`, `set_feed_ended`, `set_duration`). The feed's decoders come from the configuration bytes of the init segments (`VideoDecoder::from_config`, `AudioDecoder::from_config`); `mse/signal.rs` wakes a waiting feed after an append, a removal or an eviction; the track buffer lookups of the feed (`gop_at`, `gop_after`, `snapshot`) each have a stated cost bound. When no GOP follows the GOP that the feed played, the feed restarts in a GOP that starts before its end and reaches past it (an append replaced a GOP that a removal had cut; M15 step 3c). A feed that waits for the page is not pending work and the watchdog does not fail it. At a frame of another decoder configuration (M15 step 3b2) the feed gives `FeedRead::Config`: the video thread drains its decoder and takes a new one that the demux thread opened (`VideoItem::Decoder`, at most one pending), and the audio decoder drains and is replaced in the order of its backlog; the frames of a media source carry their natural size, and `Report::Resize` tells the element when a frame of another size becomes current. `version_lines` and `license_texts` for `swb --version` and `--licenses`. With the feature `net`: `NetSource` (`net_source.rs`), a `ByteSource` over the `MediaResource` of `net`. `can_play_type` (`can_play.rs`, M14 feature 6a): Chromium's answers to `canPlayType`, in every build; `Pipeline::has_enough_data` and `has_unread_reports` for the element's ready state and virtual time; `failed_at` (the place of a decode failure: the end of what the failing decoder gave, less 0.2 s; in virtual time the owner waits for data that far ahead) and `next_timeupdate` for the element's late failure (M14 feature 6b); a place whose run ended is in transit until the next pipeline has it (`PipelineSlots::in_transit`, `Pipeline::awaits_handover`), and the watchdog detaches a place that stays in transit for the no-progress limit. | `media-ffi`, `net` (feature `net`) |
| `media-ffi`  | The C boundary of media playback (ADR 0047 section 4): on macOS, `csrc/coreaudio.c` in place of `csrc/pipewire.c` (the same functions, ADR 0047 "Update (2026-12-22)") and `csrc/videotoolbox.c` with the safe `src/videotoolbox.rs`, the HEVC decoder of the system (ADR 0209); `csrc/ffmpeg.{h,c}`, a narrow C API over FFmpeg's public API (opaque handles, structs of integers, read, seek and log callbacks; no FFmpeg struct or enum value crosses it), compiled by `build.rs` with `cc` and warnings as errors, and the safe Rust types over it (`src/ffmpeg/`: `Demuxer` over an `Input` with `io_open` refused, `Packet` (also from a frame's bytes, `swb_packet_new`, M15 step 3b1), `Decoder` (also from the configuration bytes of an H.264 or AAC track, `swb_decoder_open_config`), `Frame`, `Scaler` to RGBA with the capped Cb-to-B coefficient (`swscale` writes into the caller's buffer only for widths that are a multiple of 64, else into a buffer of the scaler with slack, then the visible part is copied, because its SIMD code writes past the last row; a planar YUV frame with subsampled chroma converts from a copy padded to that width and an even height, so the chroma is upsampled by exactly 2; M14 feature 7a), `Resampler`, the version, configure and license strings, `av_max_alloc`). The build script checks the FFmpeg build of `just ffmpeg` against `tools/ffmpeg/` and links it statically. With the feature `pipewire` (M14 feature 8): `csrc/pipewire.{h,c}` (one `pw_thread_loop` and one `pw_stream`, a fill callback, the stream's state and timing) and the safe `AudioStream` (`src/pipewire.rs`); the build script finds `libpipewire-0.3` (at least 0.3.50) with `pkg-config` and links it dynamically. The feature `counting-allocator` (dev-dependencies only) has a global allocator that counts the calls of tracked threads, for the tests of real-time code. Without its features the crate is empty and the build script does nothing. Its own `[lints]` tables (a test ties them to the workspace's). | — |
| `gl-ffi`     | The boundary to the system's EGL and OpenGL ES 3.0 driver for the GPU process (ADR 0060 section 8; M23 step 5a1). Own `extern "C"` declarations loaded at run time (`loader.rs`: `libEGL.so.1` through `libloading`, the EGL functions with `dlsym`, the OpenGL ES functions with `eglGetProcAddress`; nothing links at build time; the macro that declares a table also lists its signatures for the declaration test, `declarations.rs`, against the Khronos registry extract `tests/data/khronos-commands.txt`). `Display` (`display.rs`: the surfaceless platform, then the devices; the first display that makes an OpenGL ES 3.0 context with robust buffer access and `LOSE_CONTEXT_ON_RESET` current without a surface; never terminated). `GlContext` and its safe methods (`context.rs`: the current context per thread, strings, the limit queries of a fixed table, errors, the reset status, fences, the fixed-function state; `vertex.rs`: buffers, attributes, vertex array objects and draws: the context's own vertex array object stands for the page's default one and 0 is never bound, and a shadow of what each vertex array object reads through (buffers by serial number) keeps any offset from being read as an address; `getBufferSubData` maps the buffer through `COPY_READ_BUFFER`; `images.rs`: textures, framebuffers, renderbuffers, blits, `glReadPixels`, with the pack and unpack parameters that the layer sets and checks (`pixels.rs`: the bytes of a transfer); `program.rs`: shaders, programs, uniform locations and values). Objects are typed handles with their context's id (`handles.rs`); data is a slice or a checked range of a `SharedMemory` (`data.rs`). `SharedMemory` (`shm.rs`: a memfd mapped after its seals and size were checked; bytes are copied in and out, no reference to shared memory). Its own `[lints]` tables (a test ties them to the workspace's). The feature `driver-tests` turns on `tests/driver.rs` (llvmpipe only). On macOS (ADR 0179; the files of `src/mac/`): the OpenGL framework and CGL in place of EGL (`mac/loader.rs`, `mac/display.rs`: contexts of the OpenGL 4.1 core profile without a drawable; the accelerated renderer, else Apple's software renderer; `SWB_WEBGL_RENDERER` names one), and what OpenGL ES 3.0 has and OpenGL 4.1 lacks: the bounds check of every draw, because there is no robust buffer access (`mac/bounds.rs`, `mac/draws.rs`: the sizes of the buffers, a copy of each element array with the largest index of each block of 4,096 indices, a count of the vertex array objects' references to each buffer), primitive restart with the index of the index type, the `LUMINANCE` and `ALPHA` formats as `R8` and `RG8` with a swizzle and with the layer's own copy from a framebuffer (`mac/formats.rs`), the limits that OpenGL 4.1 does not report (`mac/context.rs`), the version line of a shader (`mac/shaders.rs`), shared memory as POSIX shared memory objects, which the browser maps too (`mac/shm.rs`: `shared_memory_file`, `SharedMapping`), and the physical footprint of the process (`mac/memory.rs`). | — |
| `gpu-ipc`    | The protocol between the browser and the GPU process (ADR 0060 sections 2 and 3; M23 step 5a1; no `unsafe`). `message.rs`: the messages `ToGpu` and `ToBrowser` (`Hello` with `PROTOCOL_VERSION` and `BUILD_ID`, the hash of the GPU process's sources made by `build.rs`; `Ready` with the limits of `limits.rs`), each decoder checking every field. `command/`: the command records (the calls of a WebGL page after validation, with the browser's ids per context and data inline up to 64 KiB or in the transfer area; `mod.rs`, and `ext.rs` and `feedback.rs` for the records of ADR 0181), the browser's `Encoder` (`encode.rs`) and the GPU process's `Decoder` (`decode.rs`), which checks lengths, ranges, ids (against the caller's `Ids`) and enums (`enums.rs`: the OpenGL ES values that the protocol allows). `pixels.rs`: the bytes of a pixel transfer (OpenGL ES 3.0.6 §3.7.2), which the browser's validation uses; `swb-gl-ffi` keeps its own copy for its `unsafe` calls, and a test of `swb-gpu` (`tests/pixel_sizes.rs`) compares the two. `socket.rs`: messages with descriptors on a Unix stream socket (`sendmsg`/`recvmsg` with `SCM_RIGHTS` through `rustix`). `shared.rs`: the browser's sealed memfd files (`SharedFile`, `write_at`/`read_at`), the check of a received file, the sizes of the areas. `host/` (M23 step 5a2): the browser's side of the GPU process. `GpuHost` (`host/mod.rs`; a cheap clone that pages share) starts the process at the first need (`process.rs`: the binary is `SWB_GPU_BINARY` or the browser's own executable; the child's end of the control socket becomes its standard input, `swb --gpu-process --ipc-fd 0`; extra environment; the handshake `Hello` with the protocol version and the build id, then `Ready`; an error names the path and the cause), kills (`SIGKILL` to its own child) and reaps it at a passed deadline, a malformed message or its end, starts a new one at the next need, and counts the ends: after 5, or after a process that did not reach `Ready`, WebGL is off for the session; dropping the last clone kills and reaps it. `GpuHost::for_tests` starts the process of the tests on llvmpipe (Mesa's EGL vendor file, two llvmpipe threads, 30 s deadline) and panics on any other renderer. `Channel` (`channel.rs`, one per page): its socket, two command buffers, the transfer and read areas, the contexts and their frame images, the records (`Encoder`) and flushes (at most two waiting for `Completed`), presents and reads, the deadline of every reply (5 s; checked when the page waits or polls, `wire.rs`), the loss of every context at the process's end, and the page's blame count (3 blames: no WebGL until it navigates). The feature `gpu-test-commands` adds the test-only `ToGpu::TestCrash`. On macOS (ADR 0179 sections 4 and 7): the shared files are shared memory objects that the browser maps (`mac/shared.rs`), the browser keeps its copy of the GPU process's end of a channel socket until the first reply (`mac/channel.rs`), the receive buffer has room for the 254 descriptors of one message, and a lock covers the making of socket pairs and the start of the process. | `gl-ffi` (macOS only) |
| `gpu`        | The GPU process as a library (ADR 0060 sections 1 to 5; M23 step 5a2; no `unsafe`): `swb --gpu-process --ipc-fd 0` calls `swb_gpu::main`. `io.rs`: the control reader (`Open` brings each page's channel socket; the end of the control socket ends the process at once with `std::process::exit`, no context destroyed) and one reader per channel, into one bounded queue in arrival order. `server.rs`: the GL thread (the main thread): the handshake, the display and `Ready` (the driver's strings, limits and precisions), the shared files of each channel, each flush (a private copy of the records, decoded one at a time against the ids as they are, `ids.rs`, which a lost context keeps so that its later records still decode; `Errors`, `ProgramFailed`, `ContextLost`, then `Consumed`; a fence per context), `Completed` when the fences signaled and the reset status after it (a reset: every context lost, the process exits), presents and reads. `execute/`: one record on a live context (`mod.rs`; `objects.rs`: shaders, programs, uniforms, buffer data; `state.rs`: the fixed-function state and the draws; `textures.rs`; `framebuffers.rs`; `compressed.rs`, `pixel_buffers.rs`, `transform_feedback.rs` and `levels.rs`: the parts of ADR 0181 to 0183): the browser's ids to the driver's objects, the checks against the driver's own limits, `BufferData::Zeroed` filled in parts of 1 MiB, the driver's errors after each call (`OUT_OF_MEMORY` loses the context), draws and uniforms of a program that the driver rejected dropped. `drawing.rs`: the drawing buffer (framebuffer 0 of the page: color, depth and stencil renderbuffers, multisampled with `antialias`, a resolve target, an `RGBA8` present target), the present (resolve, flipped blit, `glReadPixels` into the frame image, the clear of `preserveDrawingBuffer: false`), resizes and reads, each saving and restoring the page's state that it touches. The feature `gpu-test-commands` adds the handler of `TestCrash` (taken only with `--gpu-test-commands`). On macOS a thread ends the process when its physical footprint is more than 5 GiB above its start (`mac.rs`, ADR 0179 section 8), in place of the limit of `setrlimit`; a draw that the layer refuses for its bounds gives the context `INVALID_OPERATION`. | `gl-ffi`, `gpu-ipc` |
| `glsl`       | The shader checker of WebGL (ADR 0061: GLSL ES 3.00; ADR 0180: GLSL ES 1.00, for WebGL 2 and WebGL 1 contexts), no dependencies and no logging (warnings are part of the result). `compile(stage, source, &Limits) -> Shader`: the compile status, the info log in Chromium's form (`diag.rs`: one line per diagnostic, a NUL at the end of a log that is not empty; the warnings before the first error in source order, then that error), the diagnostics, the tree, and the `Version` of the source (`Es100` without a `#version` line or with `#version 100`). GLSL ES 1.00 uses the same tree, checks, link and emitter; what differs is in `sema/essl1.rs` (the rules of the language, the restrictions of its Appendix A for WebGL 1 contexts, `gl_FragColor` and `gl_FragData`), `sema/builtins_essl1.rs` (its built-in functions, each with its name of GLSL ES 3.00) and `emit/essl1.rs` (the fragment colors as outputs, a color for every draw buffer, constants as numbers, late global initializers, sampler arrays with a variable index for the GLSL ES 3.00 dialect); `Limits` says whether the context is WebGL 1 and which shader extensions it enabled (`Extensions`); uniform blocks with their std140 layout and reflection are in `sema/blocks.rs`, `link/blocks.rs`, `link/std140.rs` and `emit/blocks.rs` (ADR 0180). `Limits` (`limits.rs`) holds the bounds against hostile shaders and the WebGL limits of ADR 0060 section 6. The front end (M23 step 4b): characters and lines (`chars.rs`: CR, LF, CR LF, and LF CR as two newlines as in Chromium; continuations), preprocessing tokens (`pp/lexer.rs`), the preprocessor (`pp/mod.rs`: the `#version` rule, all directives, object-like and function-like macros with a stack of expansions in progress, the token budget; `pp/expr.rs`: `#if` and `#line` expressions), tokens (`token.rs`: keywords, reserved words, numbers), and the parser (`parser/`: recursive descent for the grammar of GLSL ES 3.00 §9, `expr.rs` and `stmt.rs`), which pulls tokens from the preprocessor on demand and builds an arena tree (`tree.rs`, public: nodes in vectors with index links) with one nesting counter for all recursion. The semantic checks (M23 step 4c, `sema/`): the parser calls the hooks of `Sema` at each completed expression node, declarator, declaration, statement and function and when it enters loops, `switch` bodies and the branches of `if`, so the first error in source order stops the compile; nothing recurses over the tree. `sema/mod.rs` (state, scopes with their names and default precisions, the type text of the log), `expr.rs` (the type, precision and constant value of each expression from its operands; operators, l-values, swizzles, indices, constructors, calls with exact overload matching, texel offsets), `decl.rs` (qualifiers, interface types, precision, initializers, structs, parameters, signatures, `precision` and `invariant` statements), `stmt.rs` (conditions, `switch`, jumps, `return`), `count.rs` (after the parse: `main`, fragment output locations, undefined functions, recursion through the call graph with an explicit stack, static use from `main` without the branches and `?:` operands that a constant condition excludes and without names that only `length()` reads), `builtins.rs` (every overload of GLSL ES 3.00 §8, written from the specification's prototypes and expanded once; the built-in variables and constants of §7; the folding of the built-ins), `value.rs` (constant folding: 32-bit wrapping integers, single-precision floats, a work budget). The results are public (`types.rs`, `Shader::info`): the type, precision and target of each expression, the variables with storage, location and static use, the user functions with their precisions, the struct types; the tree's declarators, parameters and functions carry their indices in these lists. The link (M23 step 4d, `link/`): `link(&vertex, &fragment, &Bindings, &Limits) -> Program` checks, in order, that both shaders compiled, the varyings of one name (type, array size, struct, interpolation), the uniforms that both stages declare (type, array size, struct, precision), the vertex input locations (`layout`, then `bindAttribLocation`, then the lowest free locations in declaration order; aliasing), and the counting that Chromium does at link (`pack.rs`: the packing of GLSL ES 3.00 §11 for the fragment shader's used inputs and each stage's used uniforms; samplers per stage), each failure with Chromium's sentence in the log; then it emits both shaders and builds the reflection (`reflect.rs`: the active attributes, the active uniforms by leaf with their emitted names, the active fragment outputs; `uniform_location`, `attrib_location`, `frag_data_location`). The emitter (`emit/`, also `swb_glsl::emit` for one compiled shader): new GLSL ES 3.00 text from the tree and `Info`, with explicit precisions, renamed names (`_u`/`_h` for the interface, `_a`/`_o` for inputs and outputs with `layout(location)`, `_l`/`_f`/`_t` for the rest), struct definitions at global scope, zero values (helper functions for arrays and structs), clamped dynamic indices, a `return` at the end of functions, texel fetch helpers, `invariant` on the declarations; expressions with an explicit stack (`expr.rs`) and parentheses by precedence; the interface map of each shader. The emitted text has a dialect (`Limits::dialect`, `Dialect`; `emit/apple.rs`, ADR 0179 section 6): GLSL ES 3.00 (the default), or GLSL 4.10 for the OpenGL of macOS with what Apple's compiler needs (helper functions for four pack functions, the values of four constants, `invariant` on fragment inputs, no empty statement in a `switch`, a flag for a `continue` in a `switch`, the values of constant calls of built-in functions, and statements in place of an expression with an effect that Apple's compiler evaluates wrongly: `emit/effects.rs` finds them, `emit/lower.rs` writes them, ADR 0185). | — |
| `swb`        | The binary (its first argument `--gpu-process` runs the GPU process of a build with the Cargo feature `webgl`, `swb-gpu`, before any other start-up; a default build prints that it has no WebGL and exits with status 2): CLI, window, browser UI, clipboard, headless runner, benchmark, `--version` and `--licenses` (`about.rs`), `--init-script` (a script before the page's scripts, for the player log and the GUI marks; `init_script.rs`, M15 step 3c, in the window since step 7a). With the feature `webgl`, every page of the process gets the one `WebGlHost` of the browser (`webgl.rs`, made at the first page; the GPU process starts at the first `getContext('webgl2')`). Sets jemalloc as the global allocator, except for Windows with MSVC (also `swb-js`; ADR 0029). The feature `media` turns on FFmpeg and PipeWire (ADR 0047 section 3); the GUI gives its pages the audio output (`Page::set_audio_output`) unless `--no-audio-output`; headless mode and the automation server never do. The GUI follows `Page::is_fullscreen` (`App::sync_fullscreen`, M15 step 5): no toolbar, a borderless fullscreen window, the notice "Press Esc to exit full screen" for 4 s (`Toolbar::notice_list`, a layer of the composer), Escape as `Page::exit_fullscreen_fully` and never given to the page. Outside fullscreen, the window gives Escape to the page first (it closes a popover or a dialog, or a listener cancels it) and stops the load only when `Page::key_down` returns false (M15 step 7a). | `engine`, `automation`, `net`, `paint`, `media`; `dom`, `layout`, `style`, `text` for the toolbar and debugging dumps |

Rules:

- Lower crates must not depend on higher crates. `css` and `text` do not know
  about the DOM. `css` matches selectors through a trait that `style`
  implements for DOM elements.
- Only `swb` depends on windowing and clipboard libraries.
- Of swb's own crates, only `media-ffi`, `gl-ffi` and `macos` have `unsafe`
  code (ADR 0047 section 4, ADR 0060 section 8, ADR 0162), and only `media-ffi` has C
  code; the workspace forbids `unsafe` everywhere else. `media-ffi`
  compiles its C file and links FFmpeg (and, from M14 feature 8,
  PipeWire) only with its features on; a default build links neither
  library. `gl-ffi` links nothing at build time and opens `libEGL.so.1`
  only when the GPU process opens a display.
- The `js-*` crates and `js` depend on no other swb crate (ADR 0026); the
  bindings to the DOM are in `web`, whose glue `webidl` generates (ADR
  0028).
- Only `net` does network I/O to load pages. `automation` listens on a
  local socket for the remote-control protocol.
- Lengths and `calc()` exist twice, on purpose: `css` (`media.rs`)
  resolves media query and `sizes` lengths when it parses them, with the
  media environment; `style` (`values/length.rs`, `parse/length.rs`)
  keeps property lengths and `calc()` expressions until computed values.
  Each has its own unit list; keep them in step.
- HTML attribute microsyntaxes (integers, non-negative integers, floats)
  are in `dom` (`microsyntax.rs`), for all crates.

## Key data structures

- **DOM** (`dom`): nodes are stored in a `Vec` (the arena, type
  `Document`) and addressed by `NodeId` (a `u32`: the slot and its
  generation; `Option<NodeId>` takes four bytes). Nodes link to parent,
  siblings and children by `NodeId`, and to their node document. This makes
  the tree easy to traverse without reference counting. It also gives a
  stable handle for the automation API and for JavaScript. A detached tree
  that no script reaches and that the engine does not need is freed between
  two tasks; an id of a freed node never names another node (ADR 0196). The parser
  limits the tree depth to 512 (as Blink does), because later stages
  recurse over the tree. ADR 0028 section 3 adds what scripts need:
  - *More documents in one arena:* document and fragment nodes besides
    `NodeId::DOCUMENT` (`create_document`; template contents belong to an
    inert template contents owner document). Rendering uses only the tree
    of `NodeId::DOCUMENT`.
  - *Change functions* (`mutation.rs`): the only code that changes a tree,
    an attribute or text data after a node is created. They follow the
    DOM's "insert", "remove", "replace", "replace all", "adopt", "change
    an attribute" and "replace data", check its preconditions (`DomError`),
    and report each primitive change: the generation grows, the journal
    gets an entry, and the installed mutation sink is called.
  - *Journal* (`journal.rs`): the changes since the engine last drained it
    (`take_journal`), in the form of DOM mutation records (parent, added
    and removed nodes with their siblings; attribute name and old value;
    the text node). It is incomplete (the consumer treats everything as
    changed) after an overflow (1,048,576 entries) or while recording is
    off; `parse_html*` parses without recording (recording costs 2 to 3 %
    of the parse time), `HtmlParser` records.
  - *Mutation sink* (`MutationSink`): a trait object that the owner of the
    document installs (`set_mutation_sink`; the mutation observers of `web` install theirs at the first `observe()`). It
    gets each change at the moment it happens, with the document in its new
    state, also the parser's changes.
  - *Id index* (`id_index.rs`): `id` values of connected elements, built at
    the first lookup and then kept up to date by the change functions;
    `get_element_by_id` picks the first in tree order among the elements
    of one id.
  - *Resumable parser* (`HtmlParser`): drives html5ever's tokenizer over a
    `BufferQueue`; each `resume` parses until a `script` end tag or the end
    of the input. The caller keeps the document and lends it to each step.
    With the scripting flag, it also gives the line and column where the
    script's text starts (`script_position`), for error positions.
    `document.write` (ADR 0028 section 8, `parser/write.rs`): while a
    script that the parser started runs (`enter_script`), `write` puts text
    at the insertion point and `resume_written` parses just that text,
    without ending the input; the rest of the input waits in a frame per
    script (the script nesting level).
    Custom elements (ADR 0035 section 8, `parser/token_sink.rs`): after a
    token that creates an HTML element whose name the window's registry
    defines, the step ends with `ParseStep::CustomElement` (a placeholder
    with the token's attributes); the caller constructs the element and
    `finish_custom_element` puts it in the placeholder's place (an alias
    table of the sink) and does the recorded insertion. A step also ends
    with `ParseStep::Reactions` after a token whose changes queued custom
    element reactions in the backup element queue.
    `parse_html*` run it to the end. `parse_fragment` parses with a context
    element into a temporary arena and copies the nodes into a new
    fragment.
  - *Limits* (`Limits`, ADR 0028 section 16): at most 1,048,576 nodes and
    256 MiB of text, names and attributes per arena. The change functions
    return `DomError::NodeLimit` or `ByteLimit`; the parser drops the rest
    of its input with a warning.
- **Computed style** (`style`): one `Arc<ComputedStyle>` per element. Elements
  that share a style share the `Arc`. `StyleMap` also holds each list
  item's ordinal value; after the cascade, `counters.rs` replaces the
  counters in pseudo-element `content` with text (ADR 0007). The styles that
  count are in `counter_style.rs`: predefined ones and those of
  `@counter-style` rules, which the style map holds (ADR 0220).
- **Box tree** (`layout`): built from the DOM and computed styles. It contains
  anonymous boxes (for example, anonymous block wrappers around inline
  content).
- **Fragment tree** (`layout`): the output of layout. It contains positioned
  boxes, line boxes and glyph runs in CSS pixels. It is immutable. The engine
  rebuilds it when the input changes.
- **Display list** (`paint`): a flat list of drawing commands (rectangles,
  borders, glyph runs, images, linear and radial gradients, polylines, polygons,
  the filled and stroked paths of inline SVG and their hit areas, clips,
  opacity, mask, SVG clip path and transform groups with their bounds) in paint order. A box with a `clip-path` basic shape or geometry box
  (ADR 0028, feature 12b) starts a clip group (`paint/src/clip_path.rs`:
  the reference box and its radii; the shape is placed by
  `layout/src/shape.rs`, which SVG elements share); it forms a stacking
  context. A box with a `filter` that paints (ADR 0028, feature 12c)
  starts a filter group (`PushFilter`, inside the clip group, so that the
  clip, mask and opacity apply to the filtered result). A mask group
  carries its mask layers: images or gradients
  positioned like background layers
  (`paint/src/mask.rs`, ADR 0018). The layers of a background that say
  `background-clip: text` paint inside a mask group whose one layer is a
  `MaskLayerImage::Content`: the white glyphs, strokes and decoration
  lines of the box's text, which the builder collects before it paints
  the background (`display_list/builder/text_clip.rs`, ADR 0046); the
  image layers of a rounded box paint inside rounded clip groups, with
  the color: one group for the rows with the corners at the top and one
  at the bottom, the part between them without a group
  (`display_list/builder/layers.rs`; the layers themselves are in
`builder/background_layers.rs`; the lines of `text-decoration` of one line
of text, their shadows and their gaps are in `builder/decoration.rs`, with the
outlines from `text/src/ink.rs` and the joining of gaps from
`layout/src/decoration.rs`, which SVG text shares, ADR 0218; the planes of a 3D rendering context in
`builder/planes.rs`, ADR 0077 section 11). The builder collects items in chunks
  (`paint/src/rope.rs`), so moving the items of positioned boxes copies
  each item a bounded number of times, and computes the bounds of all
  groups in one pass at the end (`paint/src/group_bounds.rs`). Form
  controls with the native look are drawn by `paint/src/control.rs`. A box
  with a `box-shadow` paints its shadows from the same groups
  (`paint/src/box_shadow.rs`, ADR 0045: a blur is a filter group, the clip
  of the box is an SVG clip group), text with a `text-shadow` paints
  blurred copies in filter groups, `-webkit-text-stroke` is a
  `TextStroke` item, and a box with `corner-shape` fills a polyline
  outline (`paint/src/corner_shape.rs`). A gradient layer paints one
  `LinearGradient`, `RadialGradient` or `ConicGradient` item per layer, with the tile of
  `background-size`, `-position` and `-repeat` (`paint/src/background.rs`,
  `gradient_tiling`); the rasterizer repeats the tile. A linear gradient is
  a tiny-skia shader; a radial gradient computes the color of each device
  pixel itself (`paint/src/raster/radial.rs`: the ending shape of CSS Images
  3; `conic.rs`: the angle around the center; `ramp.rs`, shared by both: the
  stop fixup, hints, premultiplied interpolation; `shaded.rs`: one type for
  the drawing code; M19 step 3a, M25 step 4, ADR 0067). The
  rasterizer consumes it. The rasterizer can be replaced without changes
  to layout. The list also
  contains hit regions, so hit testing finds what is painted on top.
- **Text fragments** (`layout`): a glyph run on one line, with caret
  stops: the offset in the DOM text node and the x position of each glyph
  cluster boundary. White-space processing records a source map from the
  processed text to the node's data (`layout/src/source_map.rs`).
- **Selection** (`engine`): a range between two positions in text nodes
  (node and byte offset). It refers to the DOM, so it survives a new
  layout. The tree order of nodes for comparisons is derived data of the
  document state (built when a selection needs it, again after a DOM
  change).
- **Element states** (`engine` → `style`): hovered, active, focused and
  target elements. A change restyles only if a selector depends on that
  state; the layout stays if no style changed (ADR 0009). A change of
  hover, active, focus, focus-visible or focus-within restyles only the
  elements that it can affect (ADR 0041): `swb_css::Selector::for_each_dependency`
  analyses each selector, `style/src/invalidation.rs` indexes the
  dependencies in the `Stylist` and marks the elements, and
  `style/src/cascade/targeted.rs` (`restyle_targeted`) restyles them with a
  walk from the root that enters only the elements on the way to them; the
  document keeps the states of its styles (`style_states`). DOM changes
  take the same path (ADR 0042): the drain records them in a
  `swb_style::DomChanges` set and keeps the old map (`stale_styles`) until
  the next style computation, and `style/src/dom_changes.rs` marks what they
  can affect. Changes that the journal does not hold (another slot, a
  custom element that became defined) come as lists of nodes
  (`dom/src/noted.rs`), and a changed sheet of a shadow tree as the trees
  whose scoped stylist is another one (ADR 0197). A sheet of the document that comes, goes or changes
  keeps the rules of the others: the stylist has a part for each sheet (`style/src/stylist/parts.rs`),
  `engine/src/document/document_styles.rs` gives it the new list
  (`Stylist::update_sheets`, `style/src/stylist/update.rs`), and the restyle marks the elements that a rule which came or
  went matches. A rule in `@scope` has two selectors (ADR 0201): one without `:scope`, for the rule tables and what a change
  reaches, and its own, which `style/src/at_scope.rs` tests with each scoping root above the element. A query container whose new size or style changes what its readers got marks those (ADR 0198). A targeted restyle (states, DOM changes and animation ticks,
  ADR 0044 section 9 and 17) also reports whether every changed style
  differs from its old one in *paint properties* only
  (`style/src/paint.rs`, `Restyle::Done::paint`). The layout then stays:
  `layout/src/paint_restyle.rs` (`FragmentTree::apply_paint_changes`)
  replaces the styles in the fragments, derives the styles of anonymous
  boxes and control text again, and, where a transform changed, computes the
  scrollable overflow of the containers above it again; the display list is
  built again in full. In debug builds the check mode compares the result
  with a full layout and display list (`engine/src/document/paint_check.rs`).
  What layout bakes from styles in a way that the refresh cannot follow
  (placeholder text, collapsed borders with changed colors, SVG content
  whose structure depends on a style, a row group's background) makes it
  give up, and the layout runs as before.
- **Scroll offsets** (`engine`, ADR 0019): one per scroll container,
  keyed by `NodeId`, in whole CSS px, clamped after each layout. Layout
  stores each scroll container's scrollable overflow in
  `BoxFragment::scrollable_overflow` (`layout/src/scroll.rs`);
  `swb_layout::ScrollState` applies the offsets in tree walks, paint
  and hit testing. A scroll rebuilds only the display list.
- **Session history** (`engine`): one entry per committed document or
  fragment, with the scroll position to restore. A navigation is pending
  until its document arrives; starting a navigation cancels all running
  requests (`Loader::cancel_all`), and only a committed navigation adds a
  history entry. Entries record their document number, the initiator of
  the request and, for `POST` results, the body.
- **Form controls** (`engine/src/forms/`, ADR 0013): per-document `Forms`
  keyed by `NodeId` (value as `TextEdit`, checkedness, select options,
  form owner, dirty flags for what the user or a script changed: per
  control, per option of a select; `forms/script.rs` keeps the *seeds*
  that scripts wrote to controls without a state, `html/text_selection.rs` in
  `web` the selection API over `TextEdit`, `html/selection_events.rs` its
  `select` and `selectionchange` events and the document's
  `selectionchange`; the control that owns the document's selection is part
  of the selection's state in the arena). `forms/validity.rs` computes the
  constraint validation states and the English messages on demand (for
  style, for `html/validation.rs` in `web`, which fires the `invalid`
  events, and for submissions); `ValidityCx` keeps the custom messages and
  the compiled `pattern` regexes (`js-regexp`, so `engine` depends on it).
  Layout gets them through `LayoutInput::controls`; style gets `:checked`,
  `:placeholder-shown`, `:valid`, `:invalid`, `:user-valid` and
  `:user-invalid` (also of `form` and `fieldset`) through
  `ElementStates::controls`. The disabled state of all elements comes
  from one tree walk (`DisabledElements`, linear time). After a DOM change
  the document state rebuilds `Forms` for the new generation
  (`Forms::rebuild`): owners, disabled states, options and defaults are
  computed again, a dirty control keeps its state.
- **Natural sizes** (`layout`): `NaturalSize` has an optional width,
  height and aspect ratio (SVG images, videos without a loaded poster and
  audio can lack any of them). Replaced elements and backgrounds use the
  CSS default sizing rules; the default object size is 300×150. The
  natural size of an `<img>` is divided by the pixel density of its
  chosen `srcset` candidate. A layout notes what it read of each natural
  size (`FragmentTree::natural_uses`), so that an image that arrives and
  changes none of it keeps the layout (ADR 0189).
- **Layout again** (`layout/src/memory.rs`, `same.rs`; ADR 0190): each
  layout builds a new box tree. A box whose whole subtree is the same as in
  the last tree takes over its old number, and the results of the last
  layouts (shaped text, fragments, content sizes) are kept by number and by
  the sizes that they were made for, in the document's `LayoutMemory`. So a
  layout does the work of what changed and of what that moves. A new input
  of a layout must go into the comparison of the boxes, into the key of the
  kept results or into `Setting`; the check mode compares every such layout
  with one from nothing. Passes after the layout copy the fragments that
  they change, because the memory shares them.
- **SVG images** (`paint/src/svg/`, ADR 0011): usvg and resvg behind
  limits that are checked before conversion: source size, XML entities,
  XML nodes and depth, style sheets (`css.rs`), the size of the render
  tree with copies, reference depth and cycles (`expansion.rs`). An
  estimate of the rendering time and memory (`cost.rs`, with the cost of
  dense paths and of spans narrower than a pixel from `path_cost/`, see
  below) sets the resolution. SVG images load only
  `data:` URLs. They are rendered at the device pixel size of each tile
  and cached per document (`VectorCache` in the engine's `Images`,
  128 MiB). One frame renders new renderings up to a work budget; after
  that, images use the closest cached rendering or are not drawn until a
  later repaint. Counting the spans of a decoded SVG image draws on a
  budget per document (`CountBudget` in `Images`, 2 billion units, ADR
  0023 part 3); past it, images use the bound without counting. An image that
  usvg cannot draw as a browser does, above all one with text, is a document of its
  own: `svg/page.rs` (ADR 0217) parses, styles, lays out and draws it for each size,
  with a font context that the images of a page share (`Glyphs::with_image_fonts`).
- **AVIF images** (`paint/src/avif/`, ADR 0055): `decode` and
  `raster_size` in `image.rs` take an AVIF file by its `ftyp` brands
  (content, not the URL or the type). `container.rs` reads the HEIF boxes
  of a still image (`meta`: items, locations, references, properties) with
  every size and count checked and no recursion; `mod.rs` plans the primary
  item, its alpha image and a grid of tiles, and decodes each `av01` item
  with the crate `re_rav1d` (a Rust port of dav1d, BSD-2-Clause; one
  thread; `frame_size_limit` is the pixels of `ispe`; inside
  `catch_unwind`); `yuv.rs` converts the picture to RGB as Chromium does
  (matrix, range, the cap of the blue gain, chroma upsampling) and
  `transform.rs` applies `irot` and `imir`. The size limits of the other
  formats apply to `ispe` before any decode.
- **Rounded overflow clips and image reduction** (ADR 0024): a box with
  `overflow` clipping and `border-radius` clips to the rounded padding
  edge. The display list emits it as an SVG clip group (`PushSvgClip` with
  a rounded-rectangle `ClipPath`, `rect_fallback` set), which the
  rasterizer draws on a layer and multiplies by the coverage
  (`paint/src/raster/svg_clip.rs`). The layer and the coverage count
  against the layer budget and the path work budget. When they do not fit,
  the group draws its content clipped to the rectangle (square corners)
  instead of hiding it. A raster image drawn at a scale below 0.5 is drawn
  from an averaged mip level (`paint/src/reduce.rs`): 2x2 averaging per
  axis until the scale is at least 0.5, then bilinear. The levels are kept
  with the decoded image (at most its own size) and made lazily. One frame
  averages at most 64 Mpx of source pixels; past that, images use the
  nearest level that exists, and a later repaint continues.
- **Inline SVG** (ADR 0023): an `svg` element in HTML is a replaced box
  (`style::is_replaced_element`); its natural size comes from its
  `width`, `height` and `viewBox` attributes, which are also
  presentation attributes for `width` and `height`. Style computes the
  fill and stroke properties for all SVG elements and maps their
  presentation attributes as author-level hints
  (`style/src/svg_attributes.rs`). When the box tree is built,
  `layout/src/svg/` walks the descendants once into an `SvgContent`
  (groups and shapes with their computed styles; `path`, `polyline` and
  `polygon` data parsed into user units with `svgtypes`; `use` as groups
  around a copy, whose styles inherit from the `use` element:
  `style/src/cascade/use_instances.rs`; references to `clipPath` elements,
  `layout/src/svg/clip.rs`, and to gradients, patterns and masks,
  `references.rs`, ADR 0194, to markers, `marker.rs`, ADR 0213, and to `filter` elements,
  `filter.rs`, ADR 0215; `image` elements, `image.rs`, ADR 0216, whose pictures the engine
  loads as those of `img`; the characters of `text` elements, `text/`, ADR 0217, which
  drawing, hits and the methods of scripts read; the HTML in `foreignObject` elements, `html.rs`, ADR 0225, whose boxes belong to the box of the `<svg>`
  and have a matrix as their content, `BoxContent::SvgHtml`; the effects of boxes of HTML are in
  `FragmentTree::svg_effects`, `effects.rs`). The descendants get no
  boxes of their own: `FragmentTree::element_boxes_scrolled` adds the
  bounding boxes of `g`, shapes and `use` that `SvgContent::element_boxes`
  computes. `BoxContent::Svg` carries the content to paint, which asks it
  for its drawing commands for the content box size (percentages and the
  `viewBox` transform depend on it: clip regions, `FillPath` and
  `StrokePath` items with a matrix from user units and the hit areas of
  shapes, `paint/src/inline_svg.rs`). A clip path that is not a clip
  rectangle becomes a `PushSvgClip` group, which the rasterizer multiplies
  by the coverage of the clip shapes (`paint/src/raster/svg_clip.rs`).
  `DisplayList::hit_test` finds shapes by their geometry
  (`paint/src/hit_path.rs`, within a work budget per hit test), so an SVG
  `a` works as a link. The rasterizer draws paths with tiny-skia within a
  work budget per strip (`paint/src/raster/path.rs`; the cost of a path
  includes the rows that its edges cross and the pairs of edges whose
  boxes overlap, `paint/src/path_cost/edges.rs`, and for anti-aliased
  fills the spans narrower than a pixel, `paint/src/path_cost/spans.rs`,
  ADR 0023 part 3; the weights are in `paint/src/path_cost/mod.rs` and
  the estimate for SVG images uses the same model). Limits per
  document: 50,000 shapes and 50,000 groups, 1,000,000 path segments,
  groups 64 deep, 256 opacity layers and 256 clip layers, 20,000
  elements in the copies of `use` elements.
- **Web fonts** (ADR 0022): the stylist keeps the `@font-face` rules
  (`swb_style::FontFace`) with their `@media` chain. The engine gives the
  applicable faces to the `FontContext` (`set_web_fonts`), which owns the
  face set: families, composite fonts by `unicode-range`, the load state
  of each face and the requests that layout makes
  (`text/src/web.rs`). After layout the engine takes the requests and
  loads the sources (`engine/src/document/loads.rs`; each URL once,
  `engine/src/web_fonts.rs`); `text/src/decode.rs` decodes WOFF and
  WOFF2 (`wuff`) within size limits. Scripts add faces to the same set
  (M26 step 4, ADR 0051 section 13): `new FontFace()` makes a face in
  the font context (`text/src/web/script.rs`: not part of the matching
  until `document.fonts.add()` attaches it, after the faces of the rules),
  the engine keeps its budgets and its token (`document/script_fonts.rs`),
  and the bindings keep the objects and the events
  (`web/src/font_loading.rs`, `font_loading/face.rs`,
  `font_loading/event.rs`; the descriptors of a script go through
  `swb_style::FontFace::set_descriptor`, `style/src/font_face/script.rs`).
  A font that arrives invalidates the
  layout. A font is a face with synthesis flags and variation axis
  values (`FontId`); caches key on it. The axis values are the ones that
  matching sets, then the `@font-face` descriptor, then
  `font-variation-settings` (the text crate interns the list). A
  `local()` source asks the font source for a face by full name or
  PostScript name and loads at once. `size-adjust` and the metric
  overrides are properties of the loaded face: the text crate scales the
  size for shaping, metrics and glyph masks, so layout is unchanged.
  `font-feature-settings` go to the shaper (`ShapeOptions::features`).
- **Cookie jar** (`net`): one `CookieJar` per `NetworkFetcher` (so one per
  swb process), inside the HTTP client. It adds `Cookie` to every HTTP
  request and stores `Set-Cookie` on every redirect hop. Cookies are
  grouped by registrable domain (Public Suffix List, `net/src/site.rs`).
  Each `Request` carries its `initiator` (the origin of the document that
  started it); with `Destination::Document` (a top-level navigation) this
  gives the `SameSite` context. In memory only. Scripts use the non-HTTP
  API of the jar (`script_cookie_string`, `set_script_cookie`: no
  `HttpOnly` cookies are set, replaced, deleted or read);
  `document.cookie` (`web/src/cookie.rs`) reaches the jar through the
  document's loader (`EngineHost::cookie_string`). `ReplayFetcher` has an
  in-memory jar of its own that only scripts use: a replay sends no
  `Cookie` header and the fixtures have no `Set-Cookie` (ADR 0012, ADR 0028
  section 12).
- **Web Storage** (`web`, `engine`): `StorageStore` (`web/src/storage.rs`)
  holds the `localStorage` and `sessionStorage` areas by `StorageKey` (the
  origin and, for a frame under another site or a cross-site frame, the site
  of the top-level document; `engine/src/frames/mod.rs` computes the
  partition), in memory. The `Page` creates one and lends a handle to each
  document (`EngineHost::storage`), so the data outlives the documents of the
  page. swb has one `Page` per process, so `localStorage` lives for the
  process; with several pages its areas must move to a store that the
  pages share. A change fires a `storage` event as a task at the other
  documents of the key in the writer's runtime (`web/src/storage_events.rs`).
  Quota and bounds: ADR 0028 section 16, ADR 0031 section 11.

## Units

Layout uses `f32` CSS pixels. The page scale S (the desktop's scale times
the page zoom; `LayoutInput::scale`, `FragmentTree::scale`, and in style
`ComputeContext::scale`) enters style and layout only where Chromium
rounds in device px (ADR 0063 section 5): border and outline widths
(whole device px), text (shaped at the font size times S, widths in 1/64
device px), line metrics, the half-leading and the shift of `sub` and
`super` (whole device px), `width` and `height` px lengths, line
heights, flex line breaking and the layout units that scripts read (1/64
device px), form
control widths, and the scroll offsets and ranges of the document and of
elements (whole device px). At S = 1 these are the roundings of scale 1.
The display list stays in CSS px; paint multiplies by S only at
rasterization.

## Threads

- The page's engine runs on one thread; the threads below are the
  exceptions.
- **The GPU process** (ADR 0060; a build with the Cargo feature `webgl`,
  M23 step 5a2) is a second process of the same binary, `swb --gpu-process
  --ipc-fd 0`, one per `GpuHost` (one per browser). The browser starts it
  at the first need; its control socket is the child's standard input, and
  each page's `Channel` has a socket of its own and shared memory files
  (two command buffers, a transfer area, a read area, a frame image per
  context). In the GPU process, I/O threads read the sockets into one
  queue, and the main thread is the GL thread: it owns the display and
  every context and runs the messages of all channels in their order of
  arrival. The browser never waits for it except at a sync point (a new
  context, a read, a present that the render needs) and checks the 5 s
  deadline of every reply when it waits or polls; a late reply, a
  malformed message or the process's end kills it and loses every context.
  The GPU process exits when the browser's end of its control socket
  closes, also when the browser is killed.
- The raster divides the rows of large layers, copies and image draws among up to
  6 scoped threads (`paint/src/raster/parallel.rs`; M25 step 5, ADR 0068). They live for one
  call and give the bytes of one thread.
- `net` runs fetches on a pool of worker threads. Results return to the engine
  through a channel. The engine processes them when it is polled. A request can
  name work with its response (`Request::prepare`, `net/src/loader/prepare.rs`),
  which up to 4 more threads do before the result returns: a page in a window
  has its images decoded there (`engine/src/image_decode.rs`, ADR 0188). The
  workers share the cookie jar (a mutex). The requests of a script's
  `fetch()` calls run on a second pool of 8 workers (`Loader::start_api`), so
  that a server that never answers cannot hold the page's own loads. A
  cancelled request that is in a blocking read gets a new thread in its
  worker's place (at most 16 such threads). The memory that these requests
  and their responses hold outside the script heap counts against a byte
  budget per document (`ByteBudget`, `Reservation`; ADR 0028 section 16).
  `engine/src/request_queue.rs` (`RequestQueue`) has that budget and decides
  which requests run and which wait: one for each document
  (`document/api_fetches.rs`), and one for all workers of a page together.
  A synchronous `XMLHttpRequest` of a document (M25 step 2, ADR 0065) uses a
  `LoaderHandle` too and waits on the page thread (`api_fetch_and_wait`), outside the
  queue. `blob:` requests of a document (`document/blobs.rs`) carry the bytes of the
  blob (`Request::blob`) and no network fetcher sees them; `blob_images.rs` frees the
  decoded images of Blob URLs that nothing names.
  Resource Timing (M25 step 3b, ADR 0066): `net/src/timing.rs` notes what the network layer saw of
  each exchange and what a page may know of it (the TAO check, `Server-Timing`); every
  `Completion` has a `Timing`, and a streamed body notes its sizes and end time in its
  `Incoming`. The engine notes the start of each load of an element
  (`engine/src/document/resource_entries.rs`) and hands the finished ones to the script
  runtime (`ScriptRuntime::add_resource_entry`); the bindings note the calls of scripts
  (`fetch/mod.rs`, a body owes its entry until the page reads it to its end,
  `fetch/network.rs`). `web/src/performance/resource.rs` makes the entries, the buffer of 250
  and the event `resourcetimingbufferfull`.
  A `LoaderHandle` (`Loader::handle`, M22 step 3.2) is the way of another
  thread to that second pool, with the same fetcher and cookie jar: its
  completions go to its own sink, the page never sees its requests (ids
  from 2^61, no part in `unread_requests` and `cancel_all`), and it keeps no
  thread alive when the loader goes.
- Each dedicated worker has a thread of its own (`swb-worker-N`, 16 MiB
  stack; M22 step 3.3, ADR 0057) that makes and drops its `ScriptRuntime`.
  `engine/src/workers/`: `mod.rs` has the `WorkerPool` of a page (at most
  128 threads, a queue of 1,024, the heap share of 512 MiB, the counts of
  busy workers) and `PageWorkers`, the page's hold on it, whose drop ends
  everything; `control.rs` the `Control` of a worker (the stop flag, the
  mailbox with its condition variable, the `WorkerHandle` of the `Worker`
  object); `thread.rs` the start, the loop (mail, one due task, wait for
  mail or a timer) and the end; `script.rs` the worker's script and those of
  `importScripts()` from a `blob:`, `data:` or `http(s)` URL; `host.rs` the
  `EngineHost` of a worker. The stop flag is a
  `TerminationHandle` that stays set (`terminate_always`). In real time the page's
  thread never waits for a worker's, also not in a drop. `Page::is_idle` asks that no
  worker is busy, and `Page::run_until` waits while one can act.
- The requests of workers do not go through the page's thread (M22 step 3.5).
  `workers/network.rs`: a worker has a `Network` with a `LoaderHandle`, which
  its natives and its loop share; `WorkerRequests` is the queue of all workers
  of the page (4 of the 8 threads of the API pool, the workers in turn). The
  sink of the handle runs on a network thread: it starts the next request and
  puts the answer into the worker's mailbox (`Control::answer`). The loop
  makes a task of it (`ScriptRuntime::receive_answer`), in its place among the
  messages and the timers. `EngineHost::fetch_and_wait` (a synchronous
  `XMLHttpRequest`) and `EngineHost::import_script` (`web/src/import_scripts.rs`)
  block the worker's thread until their answer, the end of the worker or the
  timeout; the other mail waits. The end of a worker cancels its requests.
- Bodies that arrive in parts (M22 step 6, ADR 0058 section 5). A `fetch()` of a
  page or a worker in real time carries an `Incoming` (`net/src/incoming.rs`): its
  completion is the head, and the pool worker then writes the body into it in parts
  of up to 64 KiB. In collect mode it keeps its place in the pool until the body
  ends. Stream mode starts at the first read of `body`: a stream hook of the
  `Incoming` (run outside its lock) moves the job out of the pool at once, also
  while it sits in a blocking read (`JobState::Streaming`, at most 32 per loader;
  a cancelled one `CancelledStream`, at most 32), and the thread then waits when
  1 MiB is buffered. The body of an opaque response is not read. An
  `AbortSignal` holds its responses weakly (`fetch::BodyLink`). The worker signals the
  runtime's `BodyWake`: the page through a WAKE completion of its loader
  (`Loader::body_wake`), a worker through `Mail::Bodies`. The loop then calls
  `ScriptRuntime::poll_bodies`, which queues a `Task::BodyPart` for each body with
  news and a reader that waits, and counts arriving bodies as pending work. A part
  that does not fit in the document's budget asks the runtime for a collection and
  waits at most 2 s. The runtime never waits for a reading thread, and no code holds
  two of the locks (`Incoming`, `BodyWake`, the loader's states) at once. In virtual
  time the body arrives whole with the head and is shown 64 KiB per task.
- Connections that stay (ADR 0165). `EngineHost::open_socket` gives the runtime of a page
  or a worker a `swb_net::Socket`, whose events signal the same `BodyWake`.
  `ScriptRuntime::poll_bodies` then queues one task for each `WebSocket`
  (`web/src/web_socket.rs`) and each `EventSource` (`web/src/event_source.rs`, an
  `Incoming` that it reads itself) with an event; the task takes one event and queues the
  next. `web/src/live_table.rs` has these objects by id and tells the collector which ones to
  keep. A socket that connects counts as pending work, an open one does not. A
  `BroadcastChannel` is an entry of the port hub without a partner
  (`web/src/message_port/channels.rs`); a `BroadcastGroup` joins the hubs of the tabs.
- `IndexedDB` (ADR 0169). A front end gives its pages one `Databases` (`Page::set_databases`; a
  page without one makes its own, in memory), the page gives it to its workers. The first use
  makes a `swb_idb::Client` for the runtime. When events come, the client sends a mail with
  the id 0 through the port hub; `web/src/indexed_db/` then takes one event at a time and
  queues a `Task::IndexedDb` for it, which fires the DOM event. The microtask checkpoint ends
  the active state of new transactions (`clean_up`). A page that waits for the disk counts as
  having arriving bodies, so virtual time stands. `structured/stored.rs` turns a structured
  clone into the bytes of a record and finds the keys of indexes in them.
- Module workers and nested workers (M22 step 3.6). The thread fetches the root of a module worker as it fetches a
  classic script (`script.rs`, `Kind::OwnModule`: mode `same-origin`, the credentials of the constructor, a JavaScript
  type) and hands the text to `ScriptRuntime::start_module_worker`; the graph loads in the loop of the worker.
  `WorkerHost::fetch_module_script` starts a request of mode `cors` (`Network::start_module`) or, for a Blob or
  `data:` URL, answers from the store (`Network::add_local`); the loop turns each answer into a task
  (`Worker::deliver`, `ScriptRuntime::receive_module`). A worker's `start_worker` calls `WorkerPool::start` with a
  sibling of its own `LoaderHandle` (`Source::Worker`) and the depth one more than its own (at most 16). The runtime of
  the parent owns its children (`OwnedWorkers`): they end when it ends, in virtual time in their own turns.
- In virtual time the page and its workers run one at a time, in the order of
  the page time (M22 step 3.4, ADR 0057 section 10). `workers/turns.rs`
  (`Turns`) has one table of all workers of the page with the time of the next
  work of each, and their mailboxes, behind one lock. The page's thread gives
  the turns and waits for the end of each: before a task (`run_agent_task`),
  before a jump of the clock and before a wait for the network (`run_until`,
  `wait_until_loaded`). A turn ends at the next work of the others plus 1 ms: the
  time gate of the interpreter (`Runtime::set_time_gate`, every 10,000 steps)
  blocks the worker's thread in the middle of a task. The end of a worker's
  thread is a part of its turn. The answers of the network come to the workers
  when the page would wait: all together, in the order of the workers and of
  their requests, after the tasks that run had up to 20 ms of page time more. Each wait of the page has the deadline of its
  loop. A page without such workers pays one atomic read at each place, and in
  real time there is no gate.
- The secure-context flag (M22 step 4, ADR 0059 section 2) is fixed when a
  realm is made. The engine gives it for the runtime of a top document
  (`ScriptRuntime::new_in_context`, from `swb_net::is_potentially_trustworthy`
  of its URL) and of a frame (`ScriptRuntime::for_frame`). The frame registry
  keeps `Frame.trustworthy` for each frame and answers
  `FrameHost::secure_context` from the frame and its ancestors
  (`Frames::is_secure_context`). A worker gets its owner's flag in
  `WorkerSurroundings`.
- What the page's thread and the threads of its workers share
  (ADR 0057 section 5) is in
  `swb_web::PageShared` (`web/src/runtime/shared.rs`): the port hub and the
  console buffer, each behind a mutex, and atomic byte budgets that are
  taken in one step (`web/src/page_budget.rs`). `AgentShared` adds what
  only the runtimes on the page's thread share: the sequence counter of the
  tasks and the queue of the `Mail` between them. The Blob URL store
  (`web/src/file_api/urls.rs`) is one mutex per agent, and a `ClockSeed`
  makes a clock with the same page time on another thread. A worker's
  runtime gets them as a `WorkerShared`
  (`ScriptRuntime::for_worker_of_page`). A worker and its owner talk through
  a pair of ports whose objects are the `Worker` and the worker's global
  (`web/src/message_port/worker_ends.rs`); an uncaught exception is an entry
  of the same queue, so it keeps its place among the messages. Messages between threads: the
  record goes into the queue of the port in the hub, and a `PortMail`
  (plain data) goes to the mailbox of the port's home, or for a runtime of
  the page to the hub, which wakes the page's loop with `Loader::waker`;
  `Page::run_due_tasks` hands it over, and the receiver gives the sequence
  number. The rules for the locks, which the compiler does not check, are
  in the module comment of `web/src/message_port/hub.rs`: no lock is held
  while a script runs, a heap allocates, the time check runs or another
  lock is taken.
- Media fetches run on a third pool of at most 16 threads
  (`net/src/media/pool.rs`), one per open request. A media resource's
  reader (a demux thread from M14 feature 5 on) blocks in `read` until the
  fetch thread has filled the blocks it needs; `cancel` wakes it at once
  and frees the pool place and the budget. The fetch thread of a cancelled
  request ends when its blocking socket read returns (ADR 0047 section 5,
  implementation notes of feature 4).
- Each open media pipeline has a demux thread (`swb-media-demux`: packets,
  audio decoding into the sample ring) and a video thread
  (`swb-media-video`: decoding and conversion into pooled pixmaps); at most
  16 pipelines are open per process. The open pipelines share a frame
  budget of 2 GiB (M14 feature 10a, `pipeline/slots.rs`): a run reserves
  its frame queue and 3 pixmaps when its demux thread knows the frame
  size (a shorter queue when the budget is short, never below 2 frames),
  or waits with its place in a FIFO (no pending work, no no-progress
  limit); a decoded frame larger than the declared size grows the
  reservation at once or fails the run with code 3; the bytes go back
  with the place. The run's pixmap pool allocates no more bytes than its
  share. The owner (the page thread) gives
  the time to `Pipeline::update`; the threads call the owner's notify when
  the state changes. Paused, ended and suspended pipelines have no thread
  that wakes (ADR 0047 sections 6 and 7). One watchdog thread per process
  (`swb-media-watchdog`, started at first use; `pipeline/watchdog.rs`)
  fails a pipeline whose owner needs data and whose threads made no
  progress for 10 s, with code 3; that pipeline's threads are detached and
  end when they return (at most 16 detached threads per process). The
  watchdog sleeps without a timeout while no pipeline needs data (ADR 0047
  section 11). The frame queue and the packet queue notify the thread at
  their other end on every change, so no code path can take a frame or a
  packet without the wake-up; the watchdog also wakes threads that all
  wait for something that no longer holds.
- In the GUI with media, the audio output (ADR 0047 section 8, M14
  feature 8) has one PipeWire connection per process: PipeWire's
  `swb-audio` thread loop and its real-time data thread, which runs the
  mixer's callback (`swb_media::output::Mix`: no lock wait, no
  allocation, no free). The stream is inactive while no element plays
  (no callback runs) and closes 30 s after the last one stopped. While the
  mixer reads an element's sample ring, the demux thread refills the ring
  on a timed wait (about twice a second), so a busy page thread does not
  starve the sound. Headless mode, the automation server and the tests
  never connect.
- Pointer input on the default media controls (M14 feature 9):
  `Page::mouse_*` → the hover and press hooks → `DocumentState::controls_*`
  → `Media::ui_*` → the playback API (`play()`, `pause()`, `currentTime`,
  `volume`, `muted`) → the element's events. The controls' timers (the
  auto-hide, the fade, the loading arc) run on the page clock, so headless
  tests run them in virtual time.
- The GUI shell runs the window event loop on the main thread and calls the
  engine. Network completions wake the event loop. After each batch of
  window events it calls `Page::pump` (the page's event loop: network
  completions, about 8 ms of them in one turn, and the due tasks of the
  document's scripts) and waits with
  `ControlFlow::WaitUntil` until the next task is due, or for input; it
  never busy-waits. Pointer moves are coalesced (`gui/input_batch.rs`): the
  page sees the last move of a batch, before the next press, key, wheel or
  leave, an automation request, a resize, or at the end of the batch.
  Pointer lock (M23 step 7b, ADR 0062 section 8): `gui/lock.rs` grabs and
  hides the cursor when the page's request waits (`PointerLockHost::Ask`),
  answers the engine, and releases the grab when the page no longer wants
  it, on Escape and on loss of the focus; while the grab holds, the raw
  motions of a batch are summed and sent as `Page::pointer_motion`, and
  presses, releases and the wheel go to the page, not to the toolbar. The
  shell decides once per batch (`about_to_wait`, after the pump and the
  input) whether a frame is due: `Page::frame_outdated` (the inputs of the
  last `Page::render` against the current ones: display list serials,
  scroll offsets, viewport; no style or layout work; since M14 feature 7b
  also a converted frame that a playing video has due, `Pipeline::frame_due`)
  or a change of the toolbar, the status bubble or the window size. It then
  calls `request_redraw`; a task that changes nothing draws nothing. The
  painted flag of each video (`DocumentState::update_media_visibility`)
  follows the layout, the display list, the scroll offset and the viewport
  (in the GUI only a video within one viewport of the visible area converts
  frames), and the shell tells the page when the window is hidden
  (`Page::set_window_hidden`: a size of 0, `Occluded`, minimized). The frame
  (`gui/compose.rs`) keeps its pixmaps between frames: the page area, drawn
  only when the page is outdated, and then only its damage
  (`Page::render_update`, ADR 0044 section 18), and the toolbar, the status
  bubble and the fullscreen notice ("Press Esc to exit full screen", M15
  step 5), drawn only when they changed; one pass converts them into the
  softbuffer buffer, or only the rows that changed when the buffer holds the
  last frame (buffer age 1, ADR 0044 section 19). It calls
  `pre_present_notify` before `present`, so that on
  Wayland the compositor's frame callback paces the next one (ADR 0040).
  The window title and the mouse cursor are set only when they change.
  Under a page zoom (ADR 0063 section 6) the toolbar, the status bubble
  and the notice stay at the desktop scale D, and the page area is drawn
  by `Page::render` at the page scale S = D x Z; window positions map to
  the toolbar at `p / D` and to the page at `(x, y - rows) / S`
  (`gui/pointer.rs`). The zoom keys and Ctrl + wheel go to the page first
  (`Page::browser_key_down`, `Page::zoom_wheel`); the address field shows
  the zoom as a button that resets it (`gui/toolbar.rs`).
- On macOS each page of the window has a thread of its own (ADR 0191), so that a slow page
  stops neither the window nor the other tabs. `gui/host.rs` is the page's half: the
  `Page`, its event loop, its drawing. `gui/view.rs` is the window's half: the state that the
  page reported last, and a channel for orders, each with a number. What the page says (state,
  news, frames) goes through a `Mailbox` that wakes the window once. **The window never waits
  for a page**: it shows what an order will do (`Expected`) until the page reports that
  order's number, and an answer that it needs (the context menu, find, the caret for an
  input method) comes later as news. A page may wait for the window (dialogs, the clipboard).
  On other systems the same `Host` is on the window's thread and an order runs at once.
  `SWB_PAGE_THREADS=off` does that on macOS.
- On macOS the frame is a picture of kept textures (ADR 0187). `swb_paint::scene`
  divides the display list into layers (a composited animation, a fixed or sticky
  box, a video or a canvas (ADR 0212), what is between them) and keeps their pixels in tiles;
  `Page::render_layers` (`document/layers.rs`) draws only what is new in them, on the page's
  thread, and the result goes to the window as data (`gui/frame.rs`, `PageFrame`);
  `gui/compose/layers.rs` adds the toolbar, the status bubble and the notices; and
  `swb_macos::Compositor` draws the picture. A page that cannot be divided is one
  texture with damage. The window asks for a frame when the display can take one
  (`gui/screen.rs`), and the page has the rate of the display
  (`Page::set_frame_rate`).
- On macOS the window scrolls the viewport itself (ADR 0192), so that the wheel does not wait for a
  script. Each frame brings a `MovingPage` (`document/moving.rs`): the picture for other scroll
  offsets, and the boxes in which the page has to decide about the wheel first. `gui/scroll.rs`
  (`WindowScroll`) shows the offset of the last frame plus the movements that this frame does not
  have, and each order of the wheel tells the page how far the window has moved
  (`Page::wheel_moved`). An idle page draws tiles ahead of the scroll (`Page::draw_ahead`).
  `SWB_WINDOW_SCROLL=off` turns it off.
- On macOS the window has tabs and a menu bar (ADR 0163). `gui/tabs.rs` keeps
  the pages of the tabs behind the active one, whose event loops run at a
  lower rate; `gui/chrome.rs` draws the tab strip and the toolbar,
  `gui/find.rs` the find bar (the search is `document/find.rs` in the engine);
  `gui/command.rs` has the commands and their keys, `gui/mac.rs` the menus. The
  pages share the zoom of each host (`swb_engine::ZoomHosts`), which the profile
  keeps. A page asks for a new window through
  `Page::take_new_windows` (`page/new_window.rs`).
- The pages of the tabs know each other through a `WindowGroup`
  (`engine/src/windows.rs`, ADR 0171), which the front end owns. A page has a `Seat` in it; its
  drop closes the window for the others. The frame registry of a page answers for the numbers of
  other pages' windows (`swb_web::WINDOW_BIT`), so `window.opener` and the result of
  `window.open()` are cross-origin proxies (`web/src/window_proxy.rs`). Messages
  (`swb_web::WindowMessage`) and navigations wait in the hub until the turn of their page
  (`Page::take_window_mail`). The front end asks `Page::wants_close` and
  `Page::take_focus_request`.
- On macOS the window keeps a profile on the disk (ADR 0164): `gui/profile.rs` has
  the files, `gui/remember.rs` moves data between them and the window. The
  databases of `IndexedDB` are in its folder `indexeddb` (ADR 0169). A page
  hands over files through `Page::take_downloads` (`page/downloads.rs`);
  `Download::open` streams the body (`swb-net`: `download.rs`), and
  `gui/downloads.rs` writes it on a thread. `gui/overlay.rs` picks the one thing
  that shows over the page: `gui/suggest.rs`, the find bar or the downloads.
- On macOS the list of a select is a menu, and a file input opens a panel (ADR 0162).
  The engine asks and the front end answers: `Page::take_choice_request` and
  `Page::give_choice` (`page/choices.rs`), `Page::take_file_request` and
  `Page::give_files` (`page/files.rs`). `forms/files.rs` reads the files and holds
  them for the document. A front end that does not turn the requests on gets none.
- Number, date and color fields have parts on macOS (ADR 0195). `swb-style` gives the
  parts their styles (`element_kinds.rs`), `swb-layout` their boxes
  (`control/parts.rs`), `swb-paint` their look (`control_parts.rs`). `forms/dates.rs`
  holds what the user entered in a date, `page/fields.rs` has the keys and presses. The
  calendar and the color panel are in `crates/macos/src/picker.rs`; the page asks
  with `Page::take_picker_request` and gets `Page::give_picked` (`page/pickers.rs`).
- The automation server accepts connections on its own thread and runs one
  thread per connection. Each request goes to the page thread through a
  channel and wakes it (the GUI through its event loop proxy, which gives a
  request for the page to the page as an order, `Automation::receive` and
  `PageRequests`; the headless
  runner through its wake-up channel); the response comes back through a
  reply channel. `page.waitForLoad`, `page.waitForIdle` and `page.evaluate`
  of a promise stay pending on the page thread until their condition holds
  or their timeout expires. The headless server calls `Page::pump` in its
  loop and sleeps until the next task, a request or a network completion.
- The headless runner and the headless automation server run the page on a
  thread that swb creates with a 16 MiB stack (`swb/src/stack.rs`), and so do the
  pages of the window on macOS (ADR 0191). The GUI of other systems
  runs the page on the main thread and reads the stack limit of the process
  at start: below 8 MiB it keeps JavaScript off (ADR 0028 section 2). On
  macOS the executable sets the main thread's stack to 16 MiB
  (`swb/build.rs`), which counts only with `SWB_PAGE_THREADS=off`.

## Page and document state

`Page` (`engine/src/page/`) is one top-level browsing context: the
session history, the pending navigation, the loader (shared through an
`Rc`), the font context, the viewport, the state of the pointer and the
press, and the frame tree (`engine/src/frames/`, ADR 0031 section 2). The frame tree is an arena of `Frame` records by `FrameId`;
`FrameId::TOP` stands for the page's document, and each other frame is the
content of an `iframe` element and owns its own boxed `DocumentState`
(its own DOM arena, style, layout and requests). The page makes, navigates
and destroys frames after each drain of a document's journal
(`Page::update_frames`), lays out the frame documents after its own layout
in the viewports that the `iframe` content boxes give
(`Page::layout_frames`), and counts their loads in its load state (a frame
delays its parent's `load`; `Page::check_frame_loads` fires the
container's `load`). One loader serves all documents: each document has a
loader *client* number, its requests carry it, and the page hands each
completion to the document of its client (`Completion::client`,
`Loader::cancel_client`); the request of a frame document has the
destination `iframe` and the site for cookies of its parent
(`Request::site_for_cookies`). Frame documents paint (ADR 0031
section 4): before a rendering `Page::prepare_frames` lays out the frames
parents first and builds the display lists of those with a box, and the
rasterizer draws a frame's list when it meets `DisplayItem::Frame` in its
parent's list, through the lookup `ImageSource::frame`
(`engine/src/frames/paint.rs`), so the groups of the parent apply. Each frame
document has its own web fonts, exchanged in the font context around its
calls (`DocumentState::with_own_fonts`, ADR 0022). Frame documents take
input (ADR 0031 section 8): the input code of a document acts on
`Page::doc`, so input in a frame runs it with the frame's document in that
place (`Page::in_frame`: the document, the pointer and keyboard state, the
viewport and the font faces of the frame are exchanged with the page's, and the
exchange is undone after the call; the routing runs in the page's own context;
a frame with a realm takes the script paths, and a task in the exchange undoes
it for its length, `Page::outside_exchange`). A pointer point goes down the
frames by hit tests that share one budget (`Page::route_at`:
`DisplayList::hit_test_with` reports `Hit::Frame`, the engine maps the
point into the frame's viewport); the keyboard focus is a chain of frames
(`InputState::focus_frame`, `DocumentState::frame_focus`). A frame document
that has a script gets a realm when it commits, in the runtime of its origin,
and any frame document gets one at its first access from a script. During a script task
the page moves its frame tree into a registry that it shares with the runtime
(`engine/src/frames/registry.rs`, `swb_web::FrameHost`), so that natives make
and destroy frames and borrow documents; the page acts on the rest after the
task (`Page::run_task_in`). The frame documents of a page share
budgets (`engine/src/frames/budget.rs`, ADR 0031 section 11): the source
bytes and DOM nodes of the documents that are alive together, and, through
`swb_net::ByteBudget`, the response bodies that wait for the page, the
decoded images, the fonts and the external style sheets of frame documents,
and one cache of renderings of SVG images. The current document is a boxed
`DocumentState` (`engine/src/document/`, ADR 0028 section 2): the DOM and
its parser, the stylesheets and the stylist,
the styles, the fragments and the display list, the images and web fonts
with their requests, the form controls, the scroll offsets, the selection
and the element states. Style, layout, display list, raster and the
queries (geometry, scroll state, hit testing, rendered text, selector
queries) are methods of `DocumentState`; those that lay out take the font
context as an argument. The state is `'static` and borrows nothing from the
page, so a script runtime can hold the box for a task
(`Page::take_document_state`, `return_document_state`). The
load state of the page is derived: `LoadingResources` while the document
state has requests or a parse in steps.

Scripts (`page/script.rs`, ADR 0028 section 2): a document that commits
with JavaScript on gets a `swb_web::ScriptRuntime`, which the page drops
with the document. For each task the page lends the boxed state to the
runtime as a `Box<dyn EngineHost>` and takes it back (a downcast), which
drains the journal of the task. A runtime is an agent that can hold several
documents (ADR 0031 section 5), each with a realm, a `Window` behind a
`WindowProxy` and a `DocState` in the binding state
(`crates/web/src/state.rs`, `state/documents.rs`; `WebState` keeps what the
agent shares, and a native switches to the document of its `this`). The
frame documents of one origin are documents of one runtime
(`crates/web/src/frames.rs`). A task gets the top-level document; a switch to
another document borrows it from the frame registry, and the page takes it
back after the task, so that a task costs what it touches. A document that
leaves its frame retires: it stays in the runtime, readable, and starts
nothing. A node that goes into another document moves between arenas
(`crates/web/src/dom/adopt.rs`, `state/moved.rs`, `swb_dom::transplant`). Its
wrappers stay the
same objects with a new host word, and what holds the old id follows
`DocState::moved`. Mutation observers belong to the agent. An error goes to the
window of the function's realm (`errors::report_callback`), and the document of
the caller is `state::caller_key` or `entry_key` (ADR 0031, "Done (feature 12b2)").
A frame of another origin has a `WindowProxy` without a target, whose internal
methods are the hooks of `crates/web/src/window_proxy.rs`: the cross-origin
`Window` and `Location` of HTML, from the frame tree alone. A navigation through
such a `Location` waits in `AfterTask`, and the page starts it after the task.
Each origin has a script runtime of its own, an agent
(`crates/engine/src/page/agents.rs`). `Page::script` is the top-level document's; `Agents::others`
holds the others, made at the first need and dropped when no live frame has a document in
them. `Frame::script` holds an agent and a key together, `Page::frame_runtime` gives both,
and the registry answers for the agent of the running task: another runtime's document has
no key and no document there. A task never runs a script of another runtime inside a
native; what must happen there waits in `AfterTask`. The event loop takes the task with the
earliest due time, then the lowest sequence number, across runtimes (`AgentShared` has the
counter, and the console in its `PageShared`); the heap and long-task limits of a runtime leave room for the
page's caps. A failed runtime goes alone. ADR 0031 "Done (feature 13b)".

The runtime drives the parse of its document (ADR 0028 section 8;
`EngineHost::parse_step`, one step per `script` end tag or custom element pause), runs inline scripts and the constructors of parsed custom elements at their place, waits for
parser-blocking scripts and for the style sheets that block scripts, and
continues in parser tasks of its queue; then "the end": deferred scripts,
`DOMContentLoaded`, the scripts that run as soon as possible. The page
fetches the scripts of script elements and the modules of the runtime's
module map (`document/scripts.rs`: at most 64 in flight, the rest queued;
status and MIME checks; decoding; a module in the mode `cors`; a module
fetch of `import()` does not delay the `load` event) and hands
each result to the runtime (`Page::deliver_scripts`), tells it when style
sheets arrive, and fires `load` and `pageshow` when the runtime is ready
and nothing delays the load event: no request runs, also after a layout,
which finds background images and fonts (`Page::check_load_event`). A
document with a runtime is loaded when its `load` event fired
(`Page::is_fully_loaded`, `page.waitForLoad`); requests that scripts
start later do not count. Leaving a document fires `pagehide` and
`unload`. `Page::dispatch_event` fires a trusted DOM event at a node or the
window as a task (the engine's input events use it). The event loop
(ADR 0028 section 7): the runtime keeps a task queue (timers, parser tasks,
the notification of rejected promises, finalization cleanups) ordered by due
time in page time; `Page::pump` runs the due tasks for at most 16 ms and
returns when the next is due; `run_event_loop` (`--settle-ms`),
`wait_until_idle` (`page.waitForIdle`) and the wait of an evaluation for
its promise block and run the loop themselves; `wait_until_loaded` runs
due tasks while the page loads. The page owns a `PageClock` (real or
virtual time, an optional fixed start from `--now`); in virtual time only
the blocking loops move it, to the next task, when nothing runs and no
request is pending; the work of a script (`WORK_STEP_MS` in `web/src/clock.rs`,
ADR 0028 section 7) moves it too, so a loop that waits for the time ends. The
focus fixup rule runs as a task of its own after a layout that a script read
(`ScriptRuntime`, `EngineHost::focus_fixup_due`), and in the rendering update
(`page/rendering_update.rs`). In virtual time the completion of a request that an
input handler started (after the `load` event) waits for the next rendering
update, as it does in Chromium (`page/completions.rs`, ADR 0028 section 7
"Clocks"); the clock may jump to that frame while the completion waits. A
runtime that reached the heap limit is dropped after its task; the DOM
stays, and the parse goes on to the end without scripts. A page may run
scripts only if its configuration says that the thread that runs it has a
big enough stack (`PageConfig::scripts_allowed`); otherwise `set_javascript`
keeps JavaScript off.

Parsing: with JavaScript off, `parse_html*` parses to the end without a
journal, and the document state walks the new document once. With
JavaScript on, the page parses with `HtmlParser` in steps (one per
`script` end tag; the script runtime drives them, or, without a runtime,
the page runs them to the end) and the document state drains the journal
after each step. `document.write` runs the parser for the written text
inside the call (`DocumentState::parse_written_step`, which drains the
journal the same way).

The journal drain (`DocumentState::process_changes`, `document/changes.rs`)
runs after each parser step, after each DOM change through the change API
(`Page::change_dom`, `DocumentState::change_dom`, the return of a lent
state) and before each flush. It reconciles the elements that the changes
touched, in tree order: a `style` or `link` gets the sheet that its
attributes ask for (a moved one keeps its sheet; a removed one loses it),
an `img` or a `video` its image or poster, so loads start at insertion; a
`base` or `title` change rebuilds the base URL or the title. Any change
marks the styles dirty, if it is in the document (changes in
detached subtrees and template contents do not); a sheet change or a new
base URL marks the stylist dirty. "In the document" means connected (ADR
0036 sub-feature 5a): the walks are shadow-including, so the images, frames
and form controls of a connected shadow tree work, and the sheets of its
`style` and `link` elements are collected with the shadow root as their scope
(`SheetSlot::scope`; `ShadowRoot.styleSheets` lists them, the stylist and
`document.styleSheets` leave them out until 5c). The frame of an `iframe` in
a shadow tree is no document-tree child frame: `window.length`, `window[i]`
and named access skip it (`Frame::in_shadow_tree`, measured). A drain with an unchanged DOM generation
does nothing, and style and layout run only when a frame or a query needs
them (full restyle and full layout in M8). A query of a script that needs
one element's style while the styles are outdated
(`DocumentState::query_element_style`: the focusability check of
`focus()`) computes that element and its ancestors only
(`swb_style::compute_element_styles_animated`) and keeps them until the next
change. The style sheets of scripts (`document/cssom.rs`):
the parsed sheet of each `style` and `link` slot is a shared
`swb_style::cssom::sheet::StyleSheet` (`SheetRef`, made at its first use
by a stylist build or a script); the bindings read and change its rules,
the stylist is built from the same rules, and a script's change makes the
stylist dirty through `EngineHost::style_sheet_changed`. A slot that loses
its sheet (new text, removed owner, new `href`) clears the sheet's owner.
An `@import` rule owns its sheet (`swb_style::cssom::sheet::imports`);
`document/imports.rs` loads the texts, and the slot counts what is on its way, for
its events, for blocked scripts and, with a `link`, for when the sheet applies (ADR 0193).
`getComputedStyle` (`document/resolved.rs`) reads
the resolved value of a property through `EngineHost::resolved_value`:
a style value needs that style query, a value that layout resolves a
layout flush in the task. For that flush the page lends its font context
with the state (`take_document_state` moves it into
`DocumentState::lent_fonts`, `return_document_state` back), and the used
boxes of all elements are indexed in one walk of the fragment tree after
each layout. The geometry of scripts (`document/geometry.rs`:
`getBoundingClientRect`, `offset*`, `client*`, `scroll*`, the scrolls of
scripts, `elementFromPoint`) uses the same flush and two indexes: the
boxes of the layout (per layout serial) and the client rectangles as
painted (per layout serial and scroll state; with the text fragments of
each text node, built at the first `Range.getClientRects`, whose
rectangles join the fragments of a line). `document/script_view.rs` and the end of `geometry.rs` answer the view members of M26 step 6 from the same indexes: `checkVisibility()` (the styles of the element and its flat ancestors), the caret position at a point (`caretPositionFromPoint()` and `caretRangeFromPoint()`: the hit element, then a descent to the child with the nearest box and the nearest caret stop of a text, bounded in children and levels; a text control gives an offset in its value), the rectangle of a caret in a control, and the `x` and `y` of images (the painted box without transforms). The scrolls of the viewport
and of scroll containers are recorded in `DocumentState::scrolled`, in
their order, and the page's next frame fires `scroll` at each target.
The rendering update (`page/rendering_update.rs`) is HTML's for
scripts: `resize`, `scroll`, the media query changes and the animation
frame callbacks, then the resize observers and the
intersection observers, in that order; it is due after a scroll, a resize or a
change of the media environment, on a 60 Hz grid of page time while
animation frame callbacks wait, and, while an observer has a target, after a
change that it can see (`Page::observers_due` compares the DOM generation, the
count of style and layout runs, the scroll offsets and the viewport with what
the observers saw at the last frame). Style and layout stay lazy: the
observers' geometry queries flush them. `innerText`
is computed from the styles (`document/inner_text.rs`, a style flush),
`getBBox` and `getTotalLength` from the drawn SVG content.
`DocumentState::flushes` counts the style and layout runs of the
document and their time, and apart the runs that script queries forced
(`query_element_style`, `query_layout`); `--bench` and `page.info` show
them. An incomplete journal (the parse without scripts,
an overflow) reconciles every element in one walk.

Session history for scripts (`document/history_api.rs`,
`page/history_api.rs`): the history belongs to the page (`history.rs`: up
to 50 entries, each with its URL, scroll position, `history.state` as a
`swb_web::Serialized` record and its scroll restoration mode). A script
task has only the document, so the document keeps a copy that scripts read
(`HistoryInfo`: index, length, state) and a list of the changes that
scripts made (`StateChange`), and the page applies them when the task ends,
in order: `pushState()` and `replaceState()` change the document's URL and
the copy at once; a `location` change that differs from the document's URL
only in the fragment does the same, then the page scrolls and
`popstate` is fired inside the call, `hashchange` as a task; other `location`
navigations, `reload()` and `history.go()` wait for the end of the task
(`ScriptNavigation::Location`, `Reload`, `ScriptRequests::traversals`; a
traversal is a task of the page's `pump`, after the tasks that are due).

Idle periods (`page/idle.rs`): step 4 of the event loop. When
`pump` ran no task and no frame, and idle callbacks wait
(`ScriptRuntime::has_idle_callbacks`), the page starts an idle period that
ends at the next task, the next frame or after 50 ms
(`ScriptRuntime::run_idle_callbacks`); the next period cannot start before
the end of this one (`InputState::idle_next`), so a loop of
`requestIdleCallback` runs 20 times a second. `next_task_time` includes the
start of the next period, so virtual time jumps to it. `is_idle` counts
waiting idle callbacks as work until three periods in a row passed with no
task and no network completion between them (a loop). The engine tells the
runtime how the document was reached and what the response was
(`EngineHost::navigation_info`: `performance.navigation`, the navigation
entry) and the user agent string (`EngineHost::user_agent`).

Resource Timing (ADR 0178): the loader puts what a page may know about a
request on its completion (`swb_net::Timing`, `net/src/timing.rs`); the
engine notes who started each load (`document/resource_entries.rs`), the
bindings the calls of scripts, and `web/src/performance/resource.rs` makes
the entries.

Caches: the document keeps each sheet parsed (`SheetSlot::parsed`), and the
stylist the rules of the sheets that did not change (ADR 0198)
(the benchmark's `restart_pipeline` drops the parses too). Derived data
records the DOM generation it was built for (`document/derived.rs`,
`Derived<T>`): the base URL and the title (kept current by the drain; a
drain that did not touch them confirms them), the form controls (rebuilt
at the next flush or Page-level drain) and the tree order (rebuilt when
the selection needs it).

## CSS animations and transitions

ADR 0044, M13 features 3b and 5. Each `DocumentState` owns a
`DocumentAnimations` (`style/src/animation/records.rs`) in a `RefCell`:
the document timeline's time, the animation records by id and the index
from each owning element (and `::before`, `::after`, `::marker`) to its
records in composite order. CSS transitions are records too, with a
`TransitionState` (`records/transitions.rs`: property, start and end
values, reversing data, generation) and an index of their own per owner. The sync
of the records with the computed styles (`DocumentAnimations::sync`) and the
page-wide limit of records are in `records/sync.rs`. The data flow of a frame with animations:

1. *The rendering update* (`page/rendering_update.rs`). `Page::frame_time`
   includes `Page::animation_time`: the next time a record needs an update
   (`DocumentAnimations::next_time`, a minimum that the document caches
   until a record changes, so asking at every task costs O(1)), on the 60 Hz
   grid. Headless pages
   (nothing paints between steps) need only the event times (the end of a
   delay, an iteration, the active phase); the GUI (`set_paints_frames`)
   needs each frame of a continuous easing and each step of `steps()`. The
   update runs without scripts too: `run_frame` starts with
   `update_animations`, which sets each document's timeline to the frame
   time, resolves pending plays and pauses and marks the owners whose
   values can have changed, and queues the animation events of the phase
   and iteration changes (`events.rs`; a cancel by a style change or by
   `cancel()` queues its event at once). A page whose only work is running
   animations is idle (`frame_work_due` leaves them out).
   *Update animations and send events* (M13 feature 3c, ADR 0044 section
   16): after the media queries and before the animation frame callbacks,
   `send_animation_events` takes each document's queue, sorts it (scheduled
   event time, then composite order: owners in tree order, pseudo-elements
   after their element, position in `animation-name`) and runs
   `ScriptRuntime::update_animations_and_send_events`: one task that
   settles the `ready` and `finished` promises from the records' states
   in the order of creation (its end is the microtask checkpoint; it runs
   only when `DocumentAnimations::state_epoch` changed since the last
   settling), then one task that dispatches the `AnimationEvent`s. A queue
   that waits asks for the next update; a document without a runtime
   (also a frame document without a realm) drops its queue. Late in the
   update, a style step
   computes the styles of a document whose style changes can start
   animations (`update_animation_styles`: it has `@keyframes` rules and
   stale styles; a task with DOM changes asks for the update), so an
   animation that a script starts by a class or a style runs and sends its
   events without a read of the styles.
   *The visibility test* (section 8): after each display list, scroll or
   resize, `update_animation_visibility` finds the owners of running
   animations whose painted area can intersect the viewport
   (`swb_paint::animation_bounds`, by the `Reach` of the animation's
   properties; an owner without a box of its own, such as a child of an
   `<svg>`, counts with its nearest ancestor that has one) and tells the
   records (`set_visible`); the others need painted frames only at their
   event times.
   *Scroll timelines* (ADR 0210): the records of animations with `animation-timeline` have percentages for
   times (`records/scroll.rs`). `DocumentState::sample_scroll_timelines` (`document/scroll_timelines.rs`) finds
   the scroll container and the subject of each, measures them (`swb_layout::unscrolled_boxes`) and gives the
   records a sample: before the `scroll` events, and in a paint after its layout, at most twice. They need
   no frames of their own.
   *Elements that enter and leave* (ADR 0211): an element with rules of `@starting-style` has a second set of winners
   in the cascade, from which its first style starts. A closed dialog or popover stays in `TopLayerState::drawn`, which
   the layout reads, while its computed `overlay` is `auto`; `finish_top_layer_removals` ends this after a restyle.
2. *Catch-up.* Before a task, a layout flush, a render or a screenshot
   (`take_document_state`, `parts`, `update_layout`, `render_in_strips`),
   the page asks that a document whose last update is older than the last
   grid time at or before now advances to it (`request_catch_up`, O(1)). The
   advance runs (`DocumentAnimations::settle`) when something reads the
   styles or the animations (`update_style`, `query_element_style`,
   `paint_pending`, the animation queries of scripts), so a task that reads
   nothing costs no pass over the records.
3. *Style.* A document with marked owners has pending paint
   (`paint_pending`); the next style flush runs the targeted restyle of ADR
   0041 with the marked owners (`restyle_animated`), and a full restyle
   restyles everything (`compute_styles_animated`). In both, the cascade of
   an element computes the base style, brings the element's records up to
   date with its `animation-*` lists (create, keep by name, cancel), and
   computes the style again with the animated values (`cascade/animated.rs`).
   In a style change event (a restyle after state or DOM changes, a full
   restyle with a previous map; not a restyle for the animation ticks
   alone) that style is the after-change style of the element's
   transitions: `DocumentAnimations::sync_transitions` compares it with the
   before-change style (the element's style in the map the pass starts
   from, or a newer one that a script's read computed,
   `DocumentState::queried_styles`; `ChangeSource` and `TransitionInputs`)
   and starts, reverses and cancels transitions; a third compute applies
   the running transitions. After a pass, the records of owners without a
   style or a name go, and transitions without a matching
   `transition-property` item (`sweep_animations`). A read of the style of
   one element whose chain can start a transition runs the style pass of
   the document instead (it is a style change event). The style step of the
   rendering update also runs for documents that computed a style that can
   start a transition (`transitions_seen`); the transitions it starts get
   the frame's time as their start time (`start_pending_transitions`).
4. *Layout and paint* follow as for any style change (feature 4 adds the
   paint-only path).

Scripts reach the records through `EngineHost` (`animations`, `animation`,
`create_animation`, `animation_command`, `animation_states`,
`parse_keyframes`, `rested_animations`, `animation_timeline`,
`animation_keyframes`, `released_animations`); the web crate keeps one
wrapper per live record (`web/src/animations.rs`; a `CSSAnimation`, a
`CSSTransition` or an `Animation` of a script), with its current `ready`
and `finished` promises and a list of the wrappers whose promises wait.

The animations of scripts (ADR 0076, M28 step 3a): `Element.animate()`
makes a record of the same `DocumentAnimations` without an owning
element (`records/script.rs`); its `ScriptEffect` names the target, and
`records/playback.rs` has the procedures of Web Animations with the
playback rate. A record of a script that is idle, or finished without a
fill, rests in a table that the updates do not visit; the bindings let go
of its object, and the collection of the object drops the record. The
bindings read the keyframes argument (`web/src/animations/keyframes.rs`),
the engine parses the values (`animation/script_keyframes.rs`), and
`web/src/animations/effect.rs` keeps the state of the `KeyframeEffect`
and sends a copy to its animation after each change (the constructors,
`updateTiming()`, `setKeyframes()` and the setters; M28 step 3b). The
playback events `finish`, `cancel` and `remove` (`AnimationPlaybackEvent`)
go to `DispatchTarget::Animation`; `finish` and `cancel` of a script queue
theirs only if a listener exists at the call. The removal of replaced
animations is in `records/script.rs` (`remove_replaced`), `commitStyles()`
runs the cascade of the target with the effects up to the animation
(`begin_commit`, `engine/src/document/animations/script.rs`). Animations
with a fill or without an end whose target left the document are freed by a
search (`web/src/reach.rs`, which also finds the canvases of lost elements
when the budget of the document or of WebGL gets full): one collection with a late phase
(`HostState::trace_late`, `heap/gc.rs`) in which the held-back objects of a
detached tree mark the tree (ADR 0076 section 10).
`cascade/animated.rs` walks the effect stack of each animated property in
composite order (transitions, CSS animations, the animations of scripts
by creation) with `replace`, `add` and `accumulate`; the before-change and
after-change styles of transitions leave out the effects of scripts
(`cascade/transition_styles.rs`, `ComputedStyle::unscripted`). The events go out as
`AnimationEvent` or `TransitionEvent` (`EventInterface::Transition`). The
`transition-*` longhands are typed (`animation/transition_properties.rs`,
the record `ComputedStyle::transitions`).
`--animations off` (`Page::set_animations`, applied to the next document)
makes the stylist reset the `animation-*` and `transition-*` longhands of
every element (`Stylist::set_animations`).

## SMIL animation

ADR 0049, M17 steps 3a and 3b. `DocumentAnimations` holds a `SmilDocument`
(`style/src/smil/document.rs`): the timeline of each `svg` element (started
at the first frame after it is connected; paused, seeked and read by the time
control of `SVGSVGElement` through `EngineHost::svg_timeline`), the animation
elements as read (`animate`, `set`, `animateTransform`: target, timeline,
attribute, the intervals of `timing.rs` in whole microseconds, the animation
function of `values.rs`), and the animated values of each element. A value
(`Sampled` in `values.rs`) is a number with a unit, a length with a percentage
(`calc(Apx + B%)`), a color (`color.rs`, `AnimColor`), a list of numbers, path
data (`path.rs`), the components of a transform function, a matrix or a
string. The flow:

1. The journal drain (`document/changes.rs`) notes the inserted `svg` and
   animation elements, the changed animation elements, and removed SVG
   content (`SmilDocument::note`, `note_removed`); the DOM flags that it ever
   made an animation element (`Document::created_smil_elements`), and the page
   then asks for a frame after a task that changed the DOM.
2. A refresh (`DocumentState::refresh_smil`) runs at each rendering update
   (`update_animations`, the frame time) and before each style computation
   (the time of the document timeline). At a frame or a paint it reads the
   animation elements of the noted `svg` subtrees again and starts the waiting
   timelines; for a script's read it only drops the animations that left the
   document. It computes the value of each animated attribute (step 3a: the
   latest begin wins; replaced in step 3b by the animation sandwich, in which
   an `additive` or `accumulate` animation adds to the one below it; ADR 0049
   section 4), and marks the elements whose values changed in
   `DocumentAnimations` (the targeted restyle of ADR 0044 section 3); a changed
   geometry attribute drops the layout.
3. The cascade (`cascade.rs`, `style_element`) takes the element's values:
   animated properties are declarations above the normal author ones
   (`ExtraDeclarations::smil`), animated `transform` (and the size of an `svg`)
   replace the attribute's hint (`svg_attributes::apply_animated_hints`).
   Layout reads the animated geometry attributes (`LayoutInput::smil`,
   `svg::Builder::geometry`). `getComputedStyle` of an element inside inline SVG
   gives its `transform` as a `matrix()` and its geometry properties from the
   (animated) attributes (`DocumentState::svg_element_value`).
4. `Page::animation_time` adds `SmilDocument::next_time`: with painted frames,
   the next frame while an animation of a rendered `svg` runs, else its next
   begin or end; a paused or hidden `svg` asks for nothing. The dashes and
   paint opacities of SVG are paint properties, and texts and the animation
   elements are no hazards of SVG content, so a frame of the clock is a
   paint-only refresh and a damage raster.

## Animated images

ADR 0056, M20 step 4b. GIF, WebP and APNG files with two frames or more animate.
`paint/src/image_animation.rs` scans the container of a file for the frame delays,
the canvas and the loop count (`Animation::probe`, no pixels decoded) and decodes the
frames in order with the decoders of the `image` crate (`Animation::frame`, one frame
and the decoder's buffers in memory; a frame behind the decoder starts it again).
`Timing::at` maps an elapsed time to a frame. A file with an Exif orientation (JPEG or PNG, ADR 0067 section 3) is turned when it is decoded (`paint/src/image.rs`); `image_animation.rs` turns the frames of an APNG the same way, and `Animation::size()` is the turned size (M25 step 4, ADR 0067). In the engine, `Images::animated`
(`engine/src/image_animations.rs`) holds one `Animation` per image URL, started when
the image is decoded (`DocumentState::handle_completion`); `Images::by_url` holds a
`DecodedImage` of the current frame, so `<img>`, backgrounds and `drawImage` read the
frame of the time without a change. `DocumentState::refresh_image_animations`
(`document/image_animations.rs`) brings the animations that the display list draws in
view (`paint::images_near`, cached per list serial, scroll and viewport) to the page time
of the document timeline, at the style flush of a paint and at each rendering update
(`Page::update_animations`); a new frame raises `Images::media_generation` (the paint
stamp), so the frame is outdated and its damage is the item's bounds. With painted frames
`Page::animation_time` includes `image_animation_time`, the next frame change of an
animation in view; without, nothing wakes the page.

## Canvas 2D

ADR 0051. The path of a draw and of its frame:

1. `getContext('2d')` (`web/src/html/canvas.rs`, `canvas_2d.rs`) asks the
   lent document for a canvas (`EngineHost::new_canvas`): the engine makes a
   `swb_canvas::Canvas` with the element's size, keeps it by element
   (`document/canvases.rs`, with the document's memory budget) and returns
   the shared `Rc<RefCell<Canvas>>`, which the context object holds. The
   context sits in the element's side table (`Slot::Canvas2d`).
2. A script's call goes from the generated glue to the canvas: the
   arguments are converted, the canvas draws into its bitmap, and the
   document's flag `DocumentCanvasState::changed` is set. Setting `width` or `height`
   resets the canvas from the attribute change steps (`dom/attrs.rs`).
   `drawImage` resolves its source in the bindings: another canvas through
   its context object (a snapshot of its bitmap; its own, a copy), an `<img>`
   through `EngineHost::image_pixels` (the decoded raster, shared with the
   engine's image; `ImageDraw`): each loaded image records whether its
   response (after the redirects, with an opaque response tainting) is
   cross-origin against the document's origin, and that decides the
   origin-clean flag that `getImageData` reads. Text (`fillText`) shapes with
   the page's font context, which the engine lends for the call
   (`EngineHost::with_canvas_fonts`); text that needs a web face starts its
   load, and `document.fonts` (`web/src/font_loading.rs`,
   `document/fonts_api.rs`, and `document/script_fonts.rs` for the faces that scripts make,
   ADR 0173) reports the faces and their status. The canvases
   of a document share one `DocumentCanvasState` (the memory budget, the work
   budget of a task, the changed flag).
3. `Page::frame_outdated` is true while the flag is set; before each render
   `DocumentState::sync_canvas_images` takes a snapshot (`Arc`) of each
   connected canvas that changed into `Images::set_canvas`, which bumps the
   content generation of the node's image.
4. Layout gives a canvas (scripting on) the content `BoxContent::Image(node)`;
   paint draws it as the image of the node (`object-fit`, the content-box
   clip, `image-rendering` as `DisplayItem::Image::pixelated`), and the
   damage of the frame is the item's box (ADR 0044 section 18).

## WebGL in the engine

ADR 0060 sections 1, 4 and 5; M23 step 5a4a; the Cargo feature `webgl`.

1. The `swb` binary makes one `WebGlHost` (one `GpuHost`) per process and
   gives it to every page (`Page::set_webgl_host`). Each new top-level
   document gets a `Channel` of its own (`engine/src/webgl.rs`), which the
   runtimes of the page share as their `GpuSink`; a new document starts with
   no blame. Without a host a page has no WebGL.
2. `getContext('webgl2')` (and `getContext('webgl')`, see "WebGL 1"
   below) makes the context in the GPU process and asks the
   lent document for the canvas bitmap (`EngineHost::new_canvas`, at the
   drawing buffer's size), whose frame source is the context
   (`web/src/webgl/present.rs`). A clear or a draw into the drawing buffer,
   a resize and the creation mark the canvas as changed (the page's frame is
   outdated).
3. The present: at the end of a rendering update and at the start of a
   render, `DocumentState::request_canvas_frames` asks each connected canvas
   whose context drew for its frame (the channel flushes and sends
   `Present`; the GPU process copies the drawing buffer into the frame file
   and clears it with `preserveDrawingBuffer: false`). Then, before the
   display lists (they take the natural size of a canvas's image),
   `DocumentState::sync_canvas_images` fills the bitmaps (the wait for
   `Presented`, one read of the frame file, premultiplied) and takes their
   snapshots as for Canvas 2D. In the GUI the request comes at the end of
   the rendering update, so the GPU process works until the render. A
   canvas outside the document is not presented.
4. A read of a WebGL canvas (`drawImage` into a 2D canvas, `toDataURL`)
   reads its drawing buffer now (`Channel::read`).
5. Losses: the page's turn polls the page's channel once between tasks
   and gives the events to every runtime (`ScriptRuntime::webgl_events`;
   each applies those of its own contexts), and the end of each task checks the
   contexts and the flush. A lost context fires `webglcontextlost` in a
   task; a page that cancels it gets a new context in the next task and
   `webglcontextrestored`, unless the loss came from the context limit or
   the page may not have WebGL (3 blames, or WebGL off for the session).
   The GPU process's errors and rejected programs reach the context at its
   next call.

## WebGL on macOS

ADR 0179. The parts above are the same on macOS; these differ:

1. The GPU process draws with the system's OpenGL 4.1 core profile through
   CGL (`gl-ffi/src/mac/`), on the accelerated renderer, or on Apple's
   software renderer when there is no other one and in the tests. The
   layer `swb-gl-ffi` gives the GPU process the calls of OpenGL ES 3.0; the
   GPU process (`swb-gpu`) has code of its own for macOS only for the memory
   watch and for its end without a crash report (`gpu/src/mac.rs`).
2. Every draw is checked against the sizes of its buffers before the
   driver gets it (`mac/draws.rs`); a draw that would read outside a buffer
   is not done and gives `INVALID_OPERATION`, which the page sees at
   `getError`. The browser's side has no vertex range check of its own, as
   on Linux (`web/src/webgl/draws.rs`).
3. The shader checker emits GLSL 4.10: `checker_limits`
   (`web/src/webgl/programs.rs`) sets `Dialect::native()`.
4. Shared memory is POSIX shared memory (no memfd, no seals); the browser
   maps its files through `swb_gl_ffi::SharedMapping`.
5. The application (`tools/macos/bundle.sh`) is built with the feature
   `webgl`. The GPU process is the application's own binary
   (`swb.app/Contents/MacOS/swb --gpu-process`); it makes no window and has
   no icon in the Dock.

## Uniform buffers

ADR 0180 sections 1 to 4. A uniform block goes through four places:

1. The checker (`swb-glsl`) lays the block out (std140), matches the
   blocks of the two stages, and reflects them: `Program::blocks`, and
   `ActiveUniform::block` with the offset and the strides of each member.
   The emitted block is `_b` + the page's name.
2. The context (`web/src/webgl/uniform_buffers.rs`) keeps the indexed
   bindings of `UNIFORM_BUFFER` and each program's binding points, answers
   every block query from the checker's link, and refuses a draw whose
   block has no buffer with enough bytes at its binding point
   (`INVALID_OPERATION`, WebGL 2 §5.26).
3. The protocol (`gpu-ipc/src/command/`) has `BindUniformBuffer` and
   `UniformBlockBinding` (the block by its emitted name) and the buffer
   target `Uniform`.
4. The layer (`gl-ffi/src/uniform_blocks.rs`) checks the arguments and
   calls the driver. On Linux the driver's robust buffer access keeps a
   block's read inside its buffer. On macOS the layer checks the blocks
   of every draw itself and gives the driver only ranges inside a buffer
   (`gl-ffi/src/mac/uniform_blocks.rs`); there every buffer but an
   element array buffer has storage of a multiple of 16 bytes, zero after
   its size, because Apple's drivers read a block's size rounded up to 16.

## WebGL 1

ADR 0180 section 6. `getContext('webgl')` and `'experimental-webgl'` give
a `WebGLRenderingContext`. It is the same `Context` as a WebGL 2 context
with `Version::WebGl1`, on the same driver context; the GPU process does
not know the version. The parts, all in `web/src/webgl/`:

1. `webgl1_members.rs`: the members of the interface. Each calls the
   member of `WebGL2RenderingContext`; where WebGL 1 takes fewer values of
   an enumeration it asks `webgl1.rs` (`has`, `only`) first and passes a
   value that no version has, so that the shared code reports
   `INVALID_ENUM` at its own check.
2. `webgl1.rs`: the version, the enumeration filters, the bits of the
   enabled extensions, the limits of the checker (GLSL ES 1.00 only, the
   flags of the shader extensions).
3. `webgl1_textures.rs`: the formats of `texImage2D` and `texSubImage2D`,
   and the textures whose sides are no powers of two: for a draw that
   WebGL 1 samples as opaque black, the texture is off its unit (two
   records before the draw, two after it).
4. `webgl1_framebuffers.rs`: the three depth and stencil attachment
   points of WebGL 1 beside the two of the driver, the status, the
   attachment queries.
5. `webgl1_extensions.rs`: the table of the eleven extensions whose
   features WebGL 2 has, with a hook in `getExtension` and
   `getSupportedExtensions`; the extension objects.
6. `array_bounds.rs` (both versions, macOS only): a draw whose enabled
   arrays do not hold its last vertex is `INVALID_OPERATION` at the call.
   The GPU process checks every draw itself.

One record is new: `PrimitiveRestart { on }` (`gpu-ipc/src/command/`).
A WebGL 1 context sends it first, with `false`: the largest index of a
type is a vertex there. On macOS the index check of the layer counts that
index then (`gl-ffi/src/mac/bounds.rs`).

## WebGL: texture sources, extensions, pixel buffers, transform feedback

ADR 0181. What it adds to the parts above:

1. Texture sources (`web/src/webgl/texture_bindings.rs`, `load_source`):
   an `ImageBitmap` (its own orientation and alpha state; a bitmap of
   straight pixels keeps them next to its premultiplied pixmap,
   `web/src/canvas_bitmap.rs`), an `OffscreenCanvas`, and an
   `HTMLVideoElement`. The engine gives the frame that a video shows
   through `EngineHost::video_pixels` (`engine/src/media/frames.rs`,
   `Media::script_frame`): the first read marks the element as read by
   scripts, so that a video without a box converts its frames from then
   on. `drawImage` of Canvas 2D and `createImageBitmap` take the same
   frame. Whether a script may read the frame is a fact of the media
   byte source, not of one URL: each `Range` request has its own
   redirects, so `net/src/media/origin.rs` checks each response before
   its body is read (HTML "verify a media response") and keeps whether
   the page may read all of them (`MediaHandle::cors_same_origin`).
2. Extensions. `swb_gpu_ipc::Extension` is the closed list. The GPU
   process tests the driver when it starts (`gpu/src/extensions.rs`) and
   names the extensions that it serves in `Ready`. A context offers
   those and the browser's own, and keeps what the page enabled
   (`web/src/webgl/extensions.rs`): enums of an extension resolve through
   the context and are `INVALID_ENUM` while it is off. The extension
   objects are interfaces of `web/idl/webgl-extensions.idl`
   (`[LegacyNoInterfaceObject]`), made by
   `web/src/webgl/extension_bindings.rs`. Compressed textures have their
   own commands (`gpu-ipc/src/command/ext.rs`, numbers from 128), checks
   on the browser side (`web/src/webgl/compressed.rs`) and again in the
   GPU process, which keeps the format and size of each compressed level
   (`gpu/src/execute/compressed.rs`); the block sizes are in
   `gpu-ipc/src/compressed.rs` and, for the last check before the
   driver, in `gl-ffi/src/compressed.rs`.
3. Pixel buffer objects. The browser side keeps the two bindings and
   checks the range of each transfer against its record of the buffer
   (`web/src/webgl/pixel_buffers.rs`; `reads.rs` for a pack,
   `compressed.rs` for blocks). The transfers are commands with an
   offset in place of data (`gpu-ipc/src/command/ext.rs`, 131 to 135).
   `gl-ffi/src/pixel_buffers.rs` is where the driver is called: the
   driver has a buffer at `PIXEL_PACK_BUFFER` or `PIXEL_UNPACK_BUFFER`
   only inside a function of the layer, and each transfer is checked
   there against the size that the driver has for the buffer. On macOS
   a pack tells the bounds of draws that the buffer changed
   (`gl-ffi/src/mac/bounds.rs`).
4. Transform feedback. The browser side keeps the objects, their four
   binding points, the outputs that each program captures and the
   vertices that each capture wrote, and refuses a draw that does not
   fit into its buffers (`web/src/webgl/transform_feedback.rs`; the
   script side is `transform_feedback_bindings.rs`). The types of the
   outputs come from the shader checker, and the browser sends the
   names of the emitted shader before each link. The commands are
   `gpu-ipc/src/command/feedback.rs` (136 to 144);
   `gpu/src/execute/transform_feedback.rs` keeps only the handles.
   `gl-ffi/src/transform_feedback.rs` keeps the state of every capture
   again: the driver has buffers bound for transform feedback only
   between a begin and an end, as ranges that end inside their buffers,
   and each draw is checked against the room that is left. On macOS a
   draw that captured tells the bounds of draws that its buffers
   changed.
5. The storage of the drawing buffer. `web/src/webgl/drawing_storage.rs`
   has `drawingBufferStorage` and what follows from it: the size that
   does not come from the canvas, the color format (the facts of
   framebuffer 0 in `framebuffers.rs` come from it), the memory, and the
   new buffer at a new `drawingBufferColorSpace`. The command is
   `ExtCommand::DrawingFormat` (145); `gpu/src/drawing.rs` uses the
   format at the next resize.

## WebGL: one extension list, `OffscreenCanvas`, workers

ADR 0183. What it changes in the parts above:

1. Both versions of WebGL use the list `swb_gpu_ipc::Extension` and the
   table of `web/src/webgl/extensions.rs` (which extension a version
   offers, what an extension enables with it, Chrome's order of the
   names). `web/src/webgl/webgl1.rs` says which values of the
   enumerations an enabled extension adds to a WebGL 1 context;
   `webgl1_extensions.rs` has the eleven extensions whose features
   WebGL 2 has.
2. Floating-point textures of WebGL 1 (`webgl1_textures.rs`,
   `formats.rs`, `uploads.rs`): the shadow keeps the unsized format of
   the page, the driver stores `RGBA32F` or `RGBA16F`, and the browser
   side expands the pixels. Both back ends get the same records.
3. The GPU process clamps the level range of an immutable texture
   before the driver gets it (`gpu/src/execute/levels.rs`), because
   OpenGL 4.1 does not.
4. A WebGL context belongs to an `Owner` (`web/src/webgl/page.rs`): a
   canvas element or an `OffscreenCanvas`. The context of an
   `OffscreenCanvas` (`web/src/webgl/offscreen.rs`,
   `web/src/canvas_offscreen.rs`) has no canvas bitmap in the engine and
   no frames: nothing presents it. A read of the canvas (`drawImage`,
   `createImageBitmap`, `convertToBlob`, a texture upload) reads the
   drawing buffer through the sink as a read of a WebGL canvas element
   does; `transferToImageBitmap` reads it and asks the sink for new
   storage of the same size. The page finds the context of a loss event
   by a number in a table that does not keep the object alive
   (`PageGl::offscreen`), so a dropped canvas is collected and its
   context leaves the limits of ADR 0060 section 6.
5. Messages carry an `ImageBitmap` (the record shares the pixels) and an
   `OffscreenCanvas` without a context (`web/src/structured.rs`).
6. A canvas element that called `transferControlToOffscreen()` shows the
   frames of an `OffscreenCanvas` of its page or of a worker. The link
   is `swb_canvas::PlaceholderFrames`, a slot for the newest frame that
   both threads reach. The canvas side fills it at the end of a
   rendering update (`ScriptRuntime::push_canvas_frames`); the element
   side is a frame source of the element's canvas in
   `engine/src/document/canvases.rs`, which a flag of the document and a
   wake of the page's loop bring to the next render. Neither thread
   waits for the other. The frames that wait in the slots of a document
   count in `swb_canvas::FramesInTransit` (512 MiB for a document); a
   frame past it comes without pixels. The element's canvas has no
   bitmap of its own: it shows the pixels of the frame.
7. The loop of a worker (`engine/src/workers/thread.rs`) has rendering
   updates: the callbacks of `requestAnimationFrame`, then the frames of
   its canvases, at most 60 a second of page time, and only when one of
   the two is there. A task runs between two updates.
8. A worker that uses WebGL has its own channel to the GPU process, on
   its thread (`engine/src/webgl.rs`, `WorkerWebGl`; the pool of workers
   carries the page's host and account). The loop of the worker polls
   the channel before each task. The channels of a page and of its
   workers share the blame of the page (`swb_gpu_ipc::PageAccount`);
   `swb-gpu-ipc` limits the connected channels of the workers of a page
   and of a host. A WebGL canvas with a placeholder is presented at the
   rendering update of its worker, which waits for the frame on its own
   channel and puts the pixels into the link of item 6.

## The JavaScript setting

`Page` holds the setting (`set_javascript`, off by default; command line
`--js`, automation `page.setJavaScript`, GUI toggle). A new document copies
it when it is created: the parser gets it as the scripting flag
(`<noscript>` is raw text) and the `Document` keeps it (`Document::scripting`,
set at parse time, not changed afterwards). Later stages read the flag from
the document, not from a global, so two pages in one process can differ: the
media environment (`scripting`), the cascade (`noscript` is `display: none`),
the serializer, layout (video controls, `<canvas>` as a replaced element) and
the `canvas` size hint. The flag also decides whether a document gets a script
runtime (ADR 0028 section 15).

## Layout details

- The box tree (`layout/src/box_tree.rs`) is rebuilt for every layout.
  Inline content is a flat list of items (text, inline box start/end,
  atomic inlines, line breaks); white space is collapsed when the inline
  formatting context is finished, because spaces collapse across inline
  box boundaries. Generated text (`content`, list markers) is limited to
  1 MiB per box tree (`MAX_GENERATED_TEXT`, ADR 0007).
- `details` (HTML §15.5.5): style computation gives every `details` a
  `::details-content` pseudo-element style (`PseudoKind::DetailsContent`)
  and, without a `summary` child, a default summary style
  (`DetailsSummary`: a list item with the text "Details"). Box
  construction puts all children except the first `summary` into the
  `::details-content` box. While `details` is closed, its style has
  `contents_hidden` (Chromium's `content-visibility: hidden` on that box,
  which the property `content-visibility: hidden` shares, ADR 0038 "7b"):
  the box is a block formatting context and the containing block of
  absolutely positioned boxes, has the `contain-intrinsic-size` (0 by
  default) as its size, no baseline, and does not add to scrollable overflow.
  Layout and paint containment (`contain: layout`, `paint`, `content`,
  `strict`, `content-visibility: auto` and `hidden`) make every box an
  independent formatting context, a stacking context, the containing block
  of absolutely positioned and fixed boxes and a box without baseline; paint
  containment clips to the padding box (`ComputedStyle::clips_x`).
  Form controls with `field-sizing: content` (`control.rs`) are sized by the
  text they show. After layout, `hide_contents`
  moves its children to `BoxFragment::hidden`: paint, hit testing, the
  selection and scrolling see only `children`, while the box dump
  (`FragmentTree::element_boxes`) also walks `hidden`. The engine toggles
  the `open` attribute on a click on the summary or Enter/Space on it
  (`page/forms.rs`, through `Page::change_dom`, so the journal drain
  restyles), and skips elements in closed contents in
  the focus order (`Document::in_closed_details_content`).
- Flex layout (`flex.rs`) follows CSS Flexbox 1 §9: lines, flexible
  lengths, cross sizes, `align-content`, first and last baselines and automatic
  minimum sizes. Item layouts are cached in `LayoutContext::layouts`.
  `align.rs` resolves `auto` self-alignment, the edge and the baseline an item aligns
  to, for flex, grid and positioned layout. `definite.rs` says whether the
  layout of an item differs with a definite height, so that an item is laid
  out again only then (ADR 0200).
- `replaced.rs` sizes replaced elements (CSS 2.2 §10.3.2, §10.6.2, with
  the min/max rules of §10.4); `missing.rs` builds the boxes of images that
  did not load: an icon, the alternative text and a frame (ADR 0224; the styles that it makes are kept in `made_styles.rs`;
  `paint/src/missing_image.rs` draws the icon); `intrinsic.rs` computes min-content and
  max-content widths for shrink-to-fit boxes, flex base sizes, grid
  tracks and tables. `keywords.rs` says what `min-content`, `max-content`, `fit-content` and `stretch` stand for in the
  size properties of a box; all layout modes use it (ADR 0202). Margin collapsing (CSS 2.2 §8.3.1) uses the
  `CollapsedMargin` type in `collapsed_margin.rs` (derived from Servo,
  MPL-2.0, ADR 0021).
- `aspect.rs`: the `aspect-ratio` of blocks, flex containers and grid
  containers (CSS Sizing 4 §5; replaced elements stay in `replaced.rs`).
  An `auto` axis takes its size from the other axis through the ratio,
  which applies to the content box or, with `box-sizing: border-box`, to
  the border box. Min and max sizes transfer with the table of CSS 2.2
  §10.4. A box whose height came from the ratio grows to its content
  unless it is a scroll container or has an explicit `min-height`; the
  ratio-derived height is definite for percentage heights of children.
  Block, shrink-to-fit, flex, grid and absolutely positioned layout each
  call into it where they resolve a width or a height; `intrinsic.rs` uses
  the width from a definite height as the content size.
- Multi-column layout (`columns/`, ADR 0079): the content of a container is
  laid out once in one column without an end (the strip); then `slice.rs`
  cuts the finished fragments into columns, with `lines.rs`, `children.rs`
  and `pieces.rs` (its parts), `items.rs` (rows of flex and grid items and
  cells), `floats.rs`, `need.rs` (what stays together at a break),
  `nested.rs` (columns in columns) and `table.rs` (collapsed borders).
  `split.rs` splits the strip at the boxes that span the columns,
  `balance.rs` finds the height of the columns, `facts.rs` collects what the
  slicer must know about a box in advance, and `flow.rs` keeps what layout
  records for the cuts and about the pieces. `absolute.rs` places the
  absolutely positioned boxes after the cuts;
  `positioned::measure_in_columns` measures them before, for the
  balanced height. A box in several columns is
  several `BoxFragment`s with the same node, each a child of its parent's
  piece in that column; there is no box for a column. `BoxFragment::slice`
  gives the place of a piece in the whole box: code that reads one
  fragment of a node as its box must ask it. `BoxFragment::column_rules`
  are the lines between the columns; paint draws them after the background
  (`display_list/builder/columns.rs`, which also has the decorations of a
  piece). Scripts read the whole box from the slice
  (`engine/document/geometry.rs`). The cuts read what blocks record
  while `LayoutContext::columns` is set (line boxes, the rule for the
  height); no other formatting context knows about columns.
  `LayoutContext::column_budget` bounds the work of a layout pass.
- Inline layout shapes the text of an inline formatting context once
  (cached per layout pass), splits it into pieces at soft wrap
  opportunities, groups pieces into unbreakable groups, fills lines
  greedily, and then builds each line: vertical alignment, line box height,
  fragments. A line with boxes that have `vertical-align: top` or `bottom`
  is built twice: the first pass measures the rest of the line and each
  aligned subtree, the tallest such subtree grows the line box, and the
  second pass places those boxes with their baseline shifts. Font metrics
  and leading are rounded as Blink does, so line heights match Chromium. Text is shaped across inline element
  boundaries when the font does not change; shaping breaks at box edges
  as measured in Chromium. Break opportunities come from
  `text/src/linebreak.rs` (UAX #14 with tailorings measured in Chromium,
  tables generated from the measurements) and from
  `layout/src/inline/breaks.rs` at element boundaries (`white-space` at
  box ends, the parent's `white-space` at the edges of atomic inlines,
  isolating boxes). A group that does not fit on a line by
  itself is cut at grapheme boundaries when `overflow-wrap` or
  `word-break` allow it (`inline/overflow.rs`). Text item widths are
  rounded up to 1/64 px; small capitals are synthesized in
  `inline/caps.rs`. A preserved tab is a piece of its own, whose width
  depends on its place on the line (`inline/tabs.rs`), and a justified line is
  built a second time with the space that is left (`inline/justify.rs`, ADR
  0219). `inline/balance.rs` plans the breaks of `text-wrap: balance` and
  `pretty` before the first line, with the width that each line has beside
  floats (ADR 0221). `inline/hyphen.rs` has the hyphens at the ends of lines
  behind soft hyphens (ADR 0222), `inline/divided.rs` the words that a
  dictionary divides with `hyphens: auto` (ADR 0223): `swb-text` asks
  `swb-macos` for the places (`text/src/hyphenation.rs`; no other system has
  dictionaries). The line builder's steps (fit against floats,
  placement, closing a line) are in `inline/lines.rs`; the data of the
  passes are in `inline/mod.rs`. The ellipsis of `text-overflow` and of
  `-webkit-line-clamp` (the cut of the line and the `…` fragment) is
  `inline/ellipsis.rs`; the clamp's line count of a block formatting
  context is `line_clamp.rs` (state in the `Bfc`, ADR 0046, last
  sections). `display: -webkit-box` is a specified value only: the
  cascade computes `flow-root`, `flex` or `inline-*` and keeps the name in
  `ComputedStyle::legacy_box`.
- Depth limits: the HTML parser nests at most 512 elements deep (deeper
  elements are appended to the ancestor at the limit, as in Blink); box
  construction nests at most 256 boxes deep (deeper content keeps its
  text but not its boxes). Together they bound the recursion of all later
  stages.
- Lengths are clamped to ±33,554,431 px (the range of Blink's
  `LayoutUnit`), so hostile values cannot produce infinite geometry.
- Flex item, grid item and table cell layouts are cached per layout pass
  by box and constraints (`LayoutContext::layouts`), so nested flex
  containers, grids and tables do not cost exponential time. Fragment
  children are shared (`Arc`), so a cached subtree is stored once and
  copying a fragment is cheap.
- Grid containers (`layout/src/grid/`, ADR 0017): the explicit grid of
  each axis as segments of repeated track lists (`template.rs`),
  placement and auto-placement with per-row interval occupancy
  (`placement.rs`), tracks grouped into ranges and sets as in Chromium
  (`tracks.rs`), the track sizing algorithm on sets (`sizing.rs`), and
  the grid sizing algorithm, item contributions, alignment and baselines
  (`mod.rs`). Placements and intrinsic widths are cached per layout pass
  (`LayoutContext::grids`). Lines are clamped to ±10,000.
- The overflow of the root (or of the body, if the root's is `visible`)
  applies to the viewport (CSS Overflow 3 §3.3); the source element then
  has a used overflow of `visible`.
- List markers wait for the first line box of the list item, also inside
  nested blocks and independent formatting contexts.
- Tables (`layout/src/table/`, ADR 0010) follow Chromium's LayoutNG
  algorithm: box construction with the anonymous table fixup
  (`build.rs`), the grid (`grid.rs`), column constraints and the grid's
  intrinsic widths (`columns.rs`), width distribution (`distribute.rs`),
  row heights (`rows.rs`, `cells.rs`), placement and fragments
  (`layout.rs`, `fragments.rs`), collapsing borders (`collapsed.rs`).
  The `<table>` box contains its captions; row groups, rows, cells,
  columns and column groups have fragments. `BoxContent` tells paint how
  to paint table parts: the table's background and border fill the grid;
  cells paint the backgrounds of their columns, row groups and rows; the
  table paints collapsed borders after its cells.
- `text-align: -webkit-left/center/right` aligns block-level children
  without `auto` margins (`<center>`).
- Quirks mode: the line height quirks and the table cell quirks are in
  layout (`LayoutContext::quirks`, `line_height_quirks`).
- Media elements (`layout/src/media.rs`, ADR 0020): `<video>` and
  `<audio>` are replaced boxes; layout chooses the visible parts of
  their controls (Chromium's size thresholds) and shapes the time text;
  `BoxContent::Media` carries them to paint (`paint/src/media.rs`).
  Posters load like `<img>` sources; media resources are never fetched.
- Form controls are atomic boxes with generated content
  (`layout/src/control.rs`); their sizes follow Chromium. A `<button>`
  with `display: flex` or `display: grid` lays out its DOM content as an
  ordinary flex or grid container (`grid::layout_contents`); its flow
  content is centered vertically.
- `<br>` elements and inline boxes around block-level children get boxes
  for the box dump; the latter are `BoxContent::GeometryOnly`.
- Absolutely positioned boxes (`layout/src/positioned.rs`, ADR 0016)
  get a placeholder fragment at their static position (block, inline,
  flex and grid layout). After layout, one walk lays each box out in its
  containing block (the nearest positioned or transformed ancestor; a
  positioned inline box from its first to its last fragment) and
  replaces the placeholder, so fragments stay relative to their parents
  and in tree order. The walk then recomputes the scrollable overflow of
  scroll containers that contain placed boxes. Sticky offsets and
  transforms do not change layout: paint applies them (`Ancestry`,
  `GroupTransform`), and `FragmentTree::element_boxes_scrolled` gives
  the painted boxes. The matrix of a group is projective (`geom.rs`,
  `Matrix` with the w row; affine matrices keep their paths): `Ancestry`
  carries the parent's `perspective` and the space of a `preserve-3d`
  box, a child in that space is a plane whose group holds its whole
  transform, and paint sorts the planes of a 3D context by depth (M28
  step 7, ADR 0077 section 11).
- Multi-column layout (`layout/src/columns/`, ADR 0079): the content of a
  container is laid out once in one column without an end (the strip);
  then `slice.rs` cuts the finished fragments into columns. A box in
  several columns is several `BoxFragment`s with the same node, each a
  child of its parent's piece in that column; there is no box for a
  column. `BoxFragment::slice` gives a piece its place in the whole box:
  whoever reads one fragment of a node as its box (paint of borders and
  backgrounds, `offsetWidth`, computed sizes) must ask it.
  `BoxFragment::column_rules` are the lines between the columns. The
  cuts read what blocks record while `LayoutContext::columns` is set
  (line boxes, margins, fixed heights); no other formatting context knows
  about columns.
- Floats (`layout/src/floats.rs`, ADR 0015): each block formatting
  context has an exclusion space; `LayoutContext` keeps a stack of BFCs.
  Block layout knows the BFC position of its boxes; boxes whose top
  margin can still collapse wait in a chain of frames, and the floats in
  them wait for its position. Lines and BFC roots take layout
  opportunities produced one at a time; all float work of a layout pass
  shares a work budget.
- Paint order: each stacking context (root; positioned boxes with an
  integer z-index; fixed, sticky and transformed boxes; opacity < 1;
  masked and filtered boxes) paints its normal-flow content in three phases
  (backgrounds and borders of in-flow blocks, floats, inline content;
  CSS 2.2 Appendix E), then its positioned and transformed descendants
  in z-index order and, for equal values, tree order (a pre-order index
  of the fragment tree; negative z-index before the content). Floats,
  atomic inline-level boxes and flex and grid items paint as a unit.
  Relative and absolute boxes with `z-index: auto` paint in that order
  but form no stacking context. `z-index` also applies to flex and grid
  items (`z_index_applies`, `forms_stacking_context`, `paint_kind`). A
  context with a `mix-blend-mode` box is isolated and paints into a layer
  (`blend_contexts`). A
  positioned box repeats the clips between its stacking context and
  itself that belong to its containing block chain; a box fixed to the
  viewport replaces all clips (`PushViewportClip`) except `clip`
  rectangles. After the root stacking context, each box of the top layer
  (`FragmentTree::top_layer`: a `::backdrop`, then its element) paints as
  a stacking context of its own in the order of the top layer, whatever
  its `z-index`, outside the groups and clips of its DOM ancestors
  (`Builder::top_layer_box`; ADR 0037 section 8). Hit testing follows
  the paint order, so the top layer wins.
- The children of a `transform-style: preserve-3d` box are planes
  (`Plane` in `display_list/builder.rs`; ADR 0175 section 4): each paints
  into its own list, and the lists go out in the order of depth. The
  matrices of fragments are projective (`layout/src/geom.rs`,
  `Matrix::map_visible` cuts what is behind the eye); a plane with a
  perspective is drawn from a layer (`raster/transform_layer.rs`,
  `draw_projected`).
- `border-image` is one item: `paint/src/border_image.rs` has the parts,
  `raster/border_image.rs` draws them. Backgrounds with a
  `background-blend-mode` are isolated groups (`builder/layers.rs`).
- Transform groups (`PushTransform`/`PopTransform`) wrap a box's opacity
  and mask groups. Fixed and sticky boxes are translation groups that
  the rasterizer and hit testing resolve at the viewport scroll offset,
  so a viewport scroll does not rebuild the display list. Translation
  groups move their items exactly; other transforms draw into a bounded
  layer (anti-aliased edges, per-strip budgets, at most 8 deep).
- The content of scroll containers is translated by their offsets in
  the display list; `paint/src/scroll_indicator.rs` draws the GUI's
  overlay scroll indicators (not in headless screenshots);
  `paint/src/resize_handle.rs` draws the resize handle of text areas (in
  screenshots too).
- The display list contains the selection highlight (a rectangle behind
  the selected glyphs, then the glyphs again in the selection color) and
  outlines; `outline-style: auto` is Chromium's two-ring focus ring.
- Rasterization works in device pixels. Boxes (also rounded ones; only the
  corners are anti-aliased) and clips are snapped to whole pixels, and a single image is drawn into
  its pixel-snapped rectangle (tiled images are not snapped); an opacity or mask group draws
  into a layer that covers only its visible bounds, and a mask group's
  layer is multiplied by the mask when the group ends. A filter group
  draws without the enclosing clips into a layer that covers the visible
  part of its result and what the steps read around it
  (`paint/src/raster/filter_layer.rs`); `paint/src/filter.rs` applies the
  steps when the group ends (one color pass for consecutive color
  functions, a blur of three box blurs per axis, a drop shadow, and the primitives of a
  `filter` element, each with a picture of its own: `filter/graph.rs`, ADR 0215), and the
  clips apply to the composited result. The results of the steps are cached
  by a hash of the layer's pixels (`paint/src/raster/filter_cache.rs`, ADR
  0045 amendment): a box shadow that a page draws again in every frame is
  blurred once. A box with a `backdrop-filter`
  (ADR 0033) has a `BackdropFilter` item before its own
  painting: `paint/src/raster/backdrop.rs` copies what the backdrop root
  holds inside the border box, runs the same steps with the image mirrored
  at its edges, and draws the result over the box's area (with the rounded
  corners); the backdrop root is the nearest layer below the box's own
  groups, so the root layers are the opacity, mask, filter and clip path
  groups (and the blend groups), and the display list adds a layer for roots without one that
  have a `backdrop-filter` below them. Blend groups (`LayerKind::Blend`) draw into a layer that is
  composited with the blend mode; a group of one image has a fast path
  (`blend_image_group`), and `blend_through_clip_layers` blends
  through the clip layers above the root. Source-over by rows is in
  `raster/composite.rs`. A single image drawn 1:1 or with bilinear
  scaling, with source-over and opacity 1, into whole pixels takes a fast
  path with the general path's bytes (`raster/image_fast.rs`, M23 step
  8c; also instead of the surface's pixels for an opaque video frame):
  `composite::blend_over` or `composite::copy` for 1:1, `bilinear` (tiny-skia's
  arithmetic in `f32`, measured as a black box, with the samples and
  weights of each column and row computed once) for scaling. Large
  draws (192 Ki pixels or more: layers, copies, bilinear scaling) divide
  their rows among up to 6 scoped threads (`raster/parallel.rs`, M25
  step 5, ADR 0068): the same bytes. Tests
  compare both with the general path; draws on surfaces above 8192 px
  (tiny-skia draws those in parts) and rectangles that are not whole
  pixels take the general path. A frame (ADR 0031 section 4)
  has a `Frame` item: `paint/src/raster/frame.rs` gets the
  frame's display list from the `ImageSource` and draws it in place, clipped
  to the content box and moved to its snapped corner minus the frame's scroll
  offset, so the budgets of the strip and the groups around the item apply;
  fixed boxes in the frame start at that corner. Gradients are interpolated in
  premultiplied space: `raster.rs` cuts a pair of stops of different alpha
  and color into sections for tiny-skia, which interpolates without the
  alpha. The rasterizer
  works in strips: a window is one strip; a full-page screenshot is split
  into equal strips of at most the viewport height or 16 Mpx, drawn in
  place. Per strip, the layers of open groups share a memory budget
  (max(64 Mpx, 4 × strip pixels); beyond it, opacity groups draw directly
  and mask groups draw nothing), and mask groups share a work budget: a
  group starts only if all its work fits (layer pixels, a cost per row,
  gradient tiles). Filter groups share another work budget (a blur is six
  passes over the layer); a group that does not fit, or whose layer does
  not fit the memory budget, draws without its filter. SVG paths share a work budget per strip; a path
  that does not fit is not drawn. The SVG rendering budget is shared by
  all strips.
  Full-page screenshots keep the layout of the viewport and draw at
  scroll offset 0, as Chromium does. The root
  element's opacity, mask and filter also apply to the canvas
  background.

## Engine modules

- `page/mod.rs`: page state, navigation, history, links, accessors, the
  DOM change API (`change_dom`) and the lending of the document state.
- `page/loading.rs`: network completions, documents (HTML, text, image,
  error pages), the parse to the end or in steps.
- `page/pipeline.rs`: rendering and screenshots, the viewport and its
  limits.
- `editing/` and `page/editing.rs` (ADR 0073, M27 steps 4 to 6): editable content.
  `editing/` works on one document's DOM, styles and layout: `flow` (the
  paragraphs and the places of the caret), `lines` (the caret in the layout),
  `cx` and `edits` (the context of an edit, the only changes of the DOM, through
  the public functions of `swb_dom::Document`), `insert`, `delete`, `block`,
  `style` (also the formatting commands), `html` (the markup of `insertHTML`),
  `undo` (the history of hosts), `motion` (`Selection.modify` and the caret keys), `clean` (the
  allow-lists for pasted markup) and `commands` and `controls` (the entry
  points for hosts and text controls, and the answers of the queries). `page/editing.rs` maps the keys of Linux to
  edits and runs them as a task of the script runtime (`swb_web::editing::user`:
  `beforeinput`, `textInput`, `input`, the clipboard events and the steps of compositions) or
  directly; it also runs the clipboard shortcuts through `SystemClipboard` (in memory until the
  window gives the system's, `swb/src/gui/clipboard.rs`) and the compositions
  (`swb/src/gui/ime.rs` makes them from winit's `Ime` events). `swb_web::editing::data_transfer` has
  `DataTransfer` and `ClipboardEvent`. `swb_web::editing::commands`
  has `execCommand`, `queryCommand*` and `designMode`; `swb_dom::Document::
  editing_host` finds the host; the caret is `swb_paint::CaretRect` in the
  display list.
- `page/scroll.rs`: scrolling by the user (wheel, keys) and the scroll
  calls of the front ends, with the hover state after a scroll. With
  `Page::set_smooth_user_scroll(true)` (the window) the wheel and the keys
  start animations (`scroll_animation.rs`) instead of moving the content at
  once.
- `page/zoom.rs` (ADR 0063, M24 step 3): page zoom. The steps (25 to
  500 %), the map from host to zoom for the life of the page (a new
  document starts at its host's zoom, before its first layout, without
  `resize`), the document's view (`Page::set_viewport` is the window at
  zoom 1; the document gets the viewport times `1 / f32(Z)`, the product
  and not the quotient, and the scale times Z; frames take the top
  document's zoom), a zoom step (restyle, `resize` and `scroll` events,
  the document's scroll offset kept in whole device px), the zoom keys
  after the page's `keydown` (`Page::browser_key_down`) and Ctrl + wheel
  (`Page::zoom_wheel`: a `wheel` event with `ctrlKey`, then one step per
  notch). A zoom during a load (ADR 0063 section 3): after the response
  head of the new document has arrived (`swb_net::HeadSeen`,
  `head_url`), a zoom step goes to the new document's host;
  `Page::zoom()` is then the new host's zoom and `Page::shown_zoom()`
  the zoom of the document on screen, which the GUI uses for its input
  coordinates and the wheel.
- `page/script.rs`: the script runtime of the document: its creation at
  the commit and the start of the parse, the delivery of fetched scripts,
  the `load` event and the unload, the lending of the state for a task,
  `evaluate` and the console messages, and the requests that scripts made
  during the task (a navigation from `a.click()` or
  `form.submit()`, a scroll into view after `focus()`), which the page
  carries out when the task ends.
- `frames/` (ADR 0031): the frame tree of the page: an
  arena of `Frame` records addressed by `FrameId` (index and generation;
  a stale id finds nothing), the limits (1,000 frames, depth 32, 64
  navigations per frame in 10 s of page time) and the `sandbox` flags
  (`frames/sandbox.rs`). `frames/registry.rs`: the part of the tree that
  the page shares with the script runtime during a task (`FrameHost`);
  `frames/budget.rs`: the budget that the frame documents of a page share
  (source bytes and DOM nodes); `frames/paint.rs`:
  `FrameSource`, what the rasterizer sees of a document with frames.
- `page/frames.rs`: the life of frames: an `iframe` that the journal
  drain reports inserted gets a frame with an `about:blank` document,
  then its `srcdoc` or `src` navigates it; removal destroys it with its
  descendants and their requests. The viewports (the content boxes of the
  containers after the parent's layout) and what a rendering needs
  (`prepare_frames`: display lists and canvases). The `Initiator` of a
  navigation (the origin, the URL and the referrer policy of the document that
  starts it), the source of the `Referer` header and of `document.referrer` (`referrer.rs`: the value for a target), and
  the storage partition of a committed document
  (`Frames::storage_partition`).
- `page/frame_commit.rs`: the documents of frames: the arrival of a
  response, the admission by the budgets, the commit (`about:srcdoc`, the origin, the
  sandbox flags, the referrer, the realm) and the start of the parse.
  `page/frame_load.rs`: the completion of requests, the declarative
  refresh, the load state (a frame delays its parent's `load`) and the
  container's `load` event.
- `page/agents.rs`: one script runtime per origin (`Agents::others` holds
  the runtimes besides the top-level one), their budgets, and the hand-over
  of messages between runtimes after a task (ADR 0031 sections 5, 6 and 11).
- `page/rendering_update.rs`: HTML's rendering update for documents with
  scripts and its timing (`resize`, `scroll`, media query changes, the
  animation promises and events, animation frame callbacks, lazy images,
  the style step for animations, the observers).
- `document/frames.rs`: what a document tells the page about its frames:
  the `iframe` changes of the drain, the content boxes of the `iframe`
  boxes, the declarative refresh, the used color schemes, and the subresource
  requests with the document's loader client and site for cookies.
- `document/mod.rs`: `DocumentState`, its construction and the parse in
  steps, element states and the selection.
- `document/script_actions.rs`: what scripts ask for focus, links and
  forms: the focus (set at once; the restyle for `:focus`
  waits for the next flush), whether an element can be focused (the
  engine's rule and the styles of the last flush), the invalid controls of
  a form, the reset of its controls, and the stored navigation and scroll
  requests (`ScriptRequests`).
- `document/scripts.rs`: the fetches of the scripts of script elements
  and of the modules of the module map (the limit in flight, the checks of
  the response, decoding, the fetches that do not delay `load`) and the
  style sheets that block scripts.
- `document/changes.rs`: the journal drain: resource discovery,
  sheets of removed elements, invalidation, title and base URL.
- `document/derived.rs`: `Derived<T>` (data keyed by the DOM generation),
  the base URL and the title.
- `document/loads.rs`, `web_fonts.rs`: stylesheet, image and font
  requests and their completions; image source selection (also
  `sizes="auto"` after each layout); web fonts: the face set of the
  document, loading the faces that layout requested (`url()` through the
  loader, `local()` from the installed fonts), font files by URL.
- `document/lazy.rs` (ADR 0032): lazy loading of images.
  A lazy `img` in a document with scripting does not start its load when
  its source is selected; the document keeps the URL. The rendering update
  of the page (`page/rendering_update.rs`) runs the check after style and layout when the
  DOM, the layout, the scroll offsets or the viewport changed: it walks
  the painted fragments once and starts the loads of the deferred images
  within 3000 px (vertical) or 1500 px (horizontal) of the viewport. The
  same check selects the sources of `sizes="auto"` images after layout.
- `document/pipeline.rs`: style, layout, display list and raster with
  per-stage timings; restyles after state changes.
- `document/smil.rs` (ADR 0049): the SMIL refresh of the document, its
  next frame time and the time control of `SVGSVGElement` (see "SMIL
  animation").
- `scroll_animation.rs`: the running smooth scrolls and movements to snap
  positions, one step per rendering update; `snap.rs`: the choice of a snap
  position from the areas that `layout/src/snap.rs` finds;
  `document/scrolling.rs`: the scrolls of scripts, links and keys (ADR 0175).
- `document/frame_damage.rs`: the frame of the page with damage (ADR 0044
  section 18): the document keeps what its last frame drew (the display
  list and its media keys, the viewport indicators, the raster
  parameters); the next frame into the same pixels compares the lists
  (`swb_paint::list_damage`, `merge_damage`) and rasterizes only the damage
  (`swb_paint::rasterize_region`), or everything after a change of the
  viewport or scale, an incomplete raster, or damage over half of the
  viewport. After a scroll of the viewport by whole device px it moves the
  kept pixels (`swb_paint::Shift`) and rasterizes the damage of the scroll
  (`swb_paint::scroll_damage`, `merge_scroll_damage`; a full raster over
  three quarters of the viewport; ADR 0075); `FrameDamage::shift` tells the
  GUI's composer. The document's `Images` hold the raster
  cache (`swb_paint::RasterCache`, ADR 0044 section 19), cleared on a change
  of the viewport or scale; the page's frame documents share one. The
  display list marks the transform groups of the elements with running
  `transform` and `opacity` animations as composited
  (`DocumentAnimations::composited_owners`); a change of that set builds
  the list again.
- `document/queries.rs`: element boxes, scroll state and scrolls that
  scripts can ask for, scrolling to a fragment, hit testing, rendered
  text and the selection.
- `scrollers.rs`: scroll offsets per element, scroll ranges, scroll
  chains, alignment for scroll into view. An element that is hidden or does
  not scroll for a while keeps its offset until it leaves the document (ADR 0210).
- `scroll_animation.rs` and `document/scrolling.rs` (M28 step 8, ADR 0077):
  smooth scrolling. `DocumentState::scroll_container` scrolls a container
  at once or starts an animation (`behavior` of the call or
  `scroll-behavior`, the root element's value for the viewport);
  `ScrollAnimations` holds the running scrolls (`sqrt(d) / 60` s with
  `cubic-bezier(0.4, 0, 0, 1)` for scripts, links, the history and
  `focus()`; 150 ms for a key and about 195 ms for a wheel notch with
  `ease-in-out`) and the waiting `scrollend` events. The rendering update
  steps them before the `scroll` events (`page/rendering_update.rs`).
- `snap.rs`, `document/scrolling.rs` and `scrollers.rs` (M28 step 9, ADR 0077 section 13):
  scroll snapping. `swb_layout::snap_containers` (`layout/src/snap.rs`) finds the scroll
  containers with `scroll-snap-type` and their snap areas, only when the last layout has such
  a container (`Scrollers::update`); `snap::choose` picks the snap position (the nearest, in the
  direction of a delta or a wheel, with the reach of `proximity` and the stop of
  `scroll-snap-stop`); `DocumentState::snap_target` applies it to the scrolls of scripts, the
  keys and the wheel, `snap_after_layout` after each layout (the container keeps its element),
  and the end of a wheel animation goes on to the snap position (`Motion::Snap`).
- `page/input.rs`: mouse and key events, element states, cursor, focus
  navigation, selection by mouse and keyboard.
- `page/frame_input.rs`, `page/frame_focus.rs`, `page/frame_navigate.rs`
  (ADR 0031 section 8): input in frames. `frame_input.rs`:
  `Page::in_frame` (the exchange of the active document), the hit test
  through frames (`Route`), hover per document, the press that stays in a
  frame (`FramePress`), the wheel chain, and `with_frame` for the
  automation API. `frame_focus.rs`: the frame that holds the focus, the
  documents above it, Tab through the content of frames (`tab_from`) and
  the keys of the focused frame. `frame_navigate.rs`: the navigation that
  a link or form asks for in a document with frames (`target`, `_top`,
  `_parent`, names, the origin rules, fragments, `POST` into a frame).
- `page/events.rs`: the user's input as DOM events when the
  document has a script runtime. Each input is a task of the user
  interaction source that the embedder's call runs at once, ahead of the
  tasks of the event loop (ADR 0028 "Feature 6d2 notes"): the page
  hit-tests, fires the events (`pointerover`, `mousemove`, `pointerdown`,
  `click`, `wheel`, `keydown`, `beforeinput`, ...) through
  `Page::dispatch_event` with `swb_web::UserEvent`, and runs the default
  action only if no listener canceled the event. The activation behavior
  of a click (links, checkboxes, radio buttons, buttons, labels,
  summaries, `javascript:` URLs) runs in the dispatch of `click` in `web`,
  so the engine's own action does not run twice. The rendering update
  (`page/rendering_update.rs`) fires `scroll` once per update for the document
  and for each scroll container that scrolled. With JavaScript off none of it runs.
- `page/forms.rs`: editing, activation and submission of form controls;
  `forms/` (state, view for layout, select, value sanitization, the
  entry list and submission, encodings); `edit.rs` (`TextEdit`, the
  editing model, also used by the GUI address bar).
- `page/range.rs` and `forms/bars.rs` (macOS only): sliders
  (`<input type=range>`), `<progress>` and `<meter>`. `bars.rs` computes the
  numbers that layout and paint draw (`ControlKind::{Range, Progress, Meter}`),
  `range.rs` moves a slider with the mouse and the keys and fires `input` and
  `change`. The user-agent rules that only macOS has are in
  `style/src/ua-macos.css`.
- `focus.rs`: focusable elements and the sequential focus order (with shadow trees, the order of the focus navigation scopes of hosts and slots, ADR 0036 section 8).
- `editing/` (ADR 0168): the editor of `contenteditable` and `designMode`, without
  scripts: `flow.rs` the paragraphs with their visible text, `lines.rs` the lines and
  the caret in the layout, `motion.rs` the steps of the selection
  (`Selection.modify`), `cx.rs` the context of one edit, `edits.rs` the only
  calls of the DOM's change functions, with their inverses, `insert.rs`,
  `delete.rs`, `html.rs`, `style.rs` and `block.rs` the edits, `undo.rs` the
  history, `commands.rs` the entry points, `controls.rs` the same edits in
  text fields. `page/editing.rs` has the keys, the clipboard, compositions and
  the caret of a press. An edit of the user is a task of the runtime
  (`web/src/editing/user.rs`: `beforeinput`, `textInput`, the edit through
  `EngineHost::run_edit`, `input`); `web/src/editing/commands.rs` is
  `execCommand`, `data_transfer.rs` `DataTransfer` and `ClipboardEvent`.
  The caret is in the display list (`Highlights::caret`).
- `image_source.rs`: image source selection for `<img>` (`srcset`,
  `sizes`, `<picture>` and `<source>`, the source of the dimension
  attributes; under a page scale the `w` candidates are chosen with
  Chromium's `f32` arithmetic, ADR 0063 section 4); `resources.rs`
  keeps each image's URL and pixel density (and selects sources again
  after viewport or scale changes) and the author stylesheets of a
  document (`Sheets`).
- `selection.rs`: text positions, the position at a point, words and
  blocks, the highlight for paint, and the selected text (`innerText`
  rules). The selection itself is the DOM's (`swb_dom::SelectionState`,
  ADR 0039 section 3): the gestures write it, the highlight and the copy
  read its boundary points through keys over the shadow-including tree
  order (`TreeOrder::key`), and the display list is rebuilt when the DOM's
  selection generation changes the visible selection.
- `input.rs` (the input event types `Key`, `Modifiers`, `MouseButton`, and
  the attributes that keyboard events show for a key; `Key::Keypad` is a
  numpad key with the Num Lock state, `location` 3),
  `hit_test.rs`, `history.rs`, `boxes.rs`.

## Testing

See [testing.md](testing.md) and [ADR 0005](adr/0005-testing-strategy.md).
Python tools for fixtures and Chromium comparisons are in `tools/`.
