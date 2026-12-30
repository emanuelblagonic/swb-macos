# Third-party notices

swb's own source code is licensed under the MIT License (see
[LICENSE](LICENSE)). Some parts of swb's source code are derived from other
projects, and swb binaries contain third-party material. These keep their
own licenses. The MIT License of swb does not apply to them, and does not
limit the rights that their own licenses give you.

This file lists:

- material that is compiled into swb binaries and is not under a
  permissive software license: material under a copyleft license (the
  Public Suffix List and one file derived from Servo, both MPL-2.0; in
  builds with the `media` feature, FFmpeg, LGPL-2.1-or-later)
  and material under CC BY 4.0 (from the WHATWG HTML Standard);
- the system library that builds with the `media` feature link, and the
  headers of which they compile (PipeWire, MIT);
- parts of swb's source code that are derived from the source code of
  other projects: from Chromium and Skia (BSD-3-Clause; copies of swb's
  source code and binaries must include their license texts below) and
  from Servo (MPL-2.0);
- the WebIDL files of `crates/web/idl/`, copied from WHATWG standards
  (BSD-3-Clause), W3C specifications (W3C Software and Document
  License) and the Khronos WebGL specifications (a MIT-style license), from
  which the binding glue in `crates/web/src/generated/` is generated;
- third-party content in the test fixtures (not in binaries).

It does not reproduce the notices of the permissive dependencies (MIT,
Apache-2.0, BSD and others; `cargo deny list` shows them). A binary
distribution must include those notices too, for example generated with
`cargo about`.

## Public Suffix List (MPL-2.0)

swb binaries contain the Public Suffix List, maintained by the Public
Suffix List project (https://publicsuffix.org/). The list is licensed under
the Mozilla Public License 2.0:

> This Source Code Form is subject to the terms of the Mozilla Public
> License, v. 2.0. If a copy of the MPL was not distributed with this
> file, You can obtain one at https://mozilla.org/MPL/2.0/.

- How it gets into the binary: the `psl` crate (https://crates.io/crates/psl)
  contains a table (`src/list.rs`) generated from the list. The crate's
  metadata says "MIT/Apache-2.0"; that applies to its hand-written code.
  The generated table is the list in another form, and swb treats it as
  MPL-2.0.
- The swb source repository does not contain the list. Cargo downloads the
  `psl` crate at build time; its version is in `Cargo.lock` of the swb
  source revision that the binary was built from.
- Source code form: the list is at
  https://github.com/publicsuffix/list (file `public_suffix_list.dat`,
  with its full history), and the current version at
  https://publicsuffix.org/list/public_suffix_list.dat. A binary contains
  the version that its `psl` crate was generated from. The crate also
  contains `data/rules.txt`, a copy of the rules without the comments of
  the list (so without the license header and without the section
  markers).
- swb does not modify the list. Your rights to the list come from
  MPL-2.0 (MPL-2.0 §3.2(b), §3.3).
- swb uses the list to find registrable domains for cookies
  (`crates/net/src/site.rs`).
- Why swb makes this exception: [ADR 0014](docs/adr/0014-public-suffix-list-license-exception.md).

## FFmpeg (LGPL-2.1-or-later), in builds with the `media` feature

swb binaries built with the Cargo feature `media` (`just build-media`,
`cargo build --features swb/media`) contain FFmpeg (https://ffmpeg.org/),
copyright the FFmpeg developers: the libraries libavformat, libavcodec,
libavutil, libswscale and libswresample, linked statically. Binaries built
without the feature (the default) contain no FFmpeg code; `swb --version`
says which kind a binary is.

- License: the GNU Lesser General Public License, version 2.1 or later
  (LGPL-2.1-or-later). The text is in
  [licenses/LGPL-2.1.txt](licenses/LGPL-2.1.txt) (FFmpeg's
  `COPYING.LGPLv2.1`), and `swb --licenses` prints it. Some files of FFmpeg
  have MIT, X11 or BSD-style licenses; in combination the LGPL applies
  (FFmpeg's `LICENSE.md`). swb's build has none of FFmpeg's GPL or
  non-free parts: `configure` reports "License: LGPL version 2.1 or later",
  and a test checks the license strings of the five libraries.
- Version and source: FFmpeg 9.0.2, the release tarball
  `ffmpeg-9.0.2.tar.xz` from https://ffmpeg.org/releases/ (SHA-256
  `8c3850283eb25fa026482078a04051e0be17347b09ef81a0849bec15a96e002e`,
  signed by the FFmpeg release signing key `FCF9 86EA 15E6 E293 A564 4F10
  B432 2F04 D676 58D8`). swb applies no patches. The pins are in
  `tools/ffmpeg/`.
- Configure options (`tools/ffmpeg/configure.txt`; `swb --version` prints
  them): `--enable-static --disable-shared --enable-pic
  --disable-autodetect --disable-iconv --disable-programs --disable-doc
  --disable-network --disable-avdevice --disable-avfilter --disable-debug
  --disable-everything --enable-demuxer=mov,matroska,ogg,mp3,flac,wav,aac
  --enable-decoder=h264,vp8,vp9,aac,mp3float,opus,vorbis,flac
  --enable-decoder=pcm_u8,pcm_s16le,pcm_s24le,pcm_s32le,pcm_f32le
  --enable-parser=h264,vp8,vp9,aac,mpegaudio,opus,vorbis,flac`.
- The swb source repository contains no FFmpeg code: `just ffmpeg`
  (`tools/ffmpeg/build.sh`) downloads the tarball, checks it and builds
  it. swb's own files, also the C boundary `crates/media-ffi/csrc/`, are
  under swb's MIT License.
- Whoever distributes a binary built with `media` must (LGPL-2.1 sections
  6 and 6a; [ADR 0047](docs/adr/0047-media-playback.md) section 2):
  1. give a prominent notice that the binary contains FFmpeg under the
     LGPL-2.1-or-later, with the license text (this file and
     `licenses/LGPL-2.1.txt`);
  2. give FFmpeg's complete source as used, next to the binary: the exact
     tarball above, the configure options and the patches (none);
  3. allow relinking with a modified FFmpeg: give swb's complete source at
     the same commit with its build instructions (`just ffmpeg`, or
     `SWB_FFMPEG_DIR` for another FFmpeg build, then
     `cargo build --release --features swb/media`);
  4. not restrict reverse engineering for debugging such modifications.
- swb publishes no binaries. Patents (H.264, AAC) are not a copyright
  matter and not covered here.
- Why swb makes this exception to its dependency policy:
  [ADR 0047](docs/adr/0047-media-playback.md) and
  [ADR 0003](docs/adr/0003-dependency-policy.md) ("Update: media builds").

## PipeWire (MIT), in builds with the `media` feature

Builds with the `media` feature link the system's PipeWire client library
(`libpipewire-0.3`, version 0.3.50 or later, https://pipewire.org/, MIT)
dynamically for audio output (ADR 0047 section 8). `swb` contains no
PipeWire code of its own: `crates/media-ffi/csrc/pipewire.c` is swb's code
and includes PipeWire's public headers (`pipewire/pipewire.h`,
`spa/param/audio/format-utils.h`, and the SPA headers that they include;
MIT), whose inline functions and macros are compiled into it. The library
itself is not part of swb's binary: the system provides it, and a build
needs `libpipewire-0.3-dev` (or the equivalent). The notice of the headers:

    Copyright © 2018 Wim Taymans (the PipeWire and SPA headers), and the
    other authors named in PipeWire's source and in its `COPYING` file.
    SPDX-License-Identifier: MIT

    Permission is hereby granted, free of charge, to any person obtaining a
    copy of this software and associated documentation files (the
    "Software"), to deal in the Software without restriction, including
    without limitation the rights to use, copy, modify, merge, publish,
    distribute, sublicense, and/or sell copies of the Software, and to
    permit persons to whom the Software is furnished to do so, subject to
    the following conditions:

    The above copyright notice and this permission notice (including the
    next three paragraphs) shall be included in all copies or substantial
    portions of the Software.

    THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS
    OR IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF
    MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT.
    IN NO EVENT SHALL THE AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY
    CLAIM, DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION OF CONTRACT,
    TORT OR OTHERWISE, ARISING FROM, OUT OF OR IN CONNECTION WITH THE
    SOFTWARE OR THE USE OR OTHER DEALINGS IN THE SOFTWARE.

## WHATWG HTML Standard (CC BY 4.0)

swb binaries contain three stylesheets that are based on the CSS rules in
section 15 "Rendering" of the HTML Living Standard
(https://html.spec.whatwg.org/multipage/rendering.html), with changes (the
headers of the files list them):

- `crates/style/src/ua.css` (the user-agent stylesheet)
- `crates/style/src/ua-quirks.css` (quirks mode rules)
- `crates/style/src/hints.css` (presentational hints)

Copyright WHATWG (Apple, Google, Mozilla, Microsoft). Licensed under the
Creative Commons Attribution 4.0 International License:
https://creativecommons.org/licenses/by/4.0/. The changes are swb's.

## WHATWG DOM, HTML and Web IDL Standards: IDL (BSD-3-Clause)

`crates/web/idl/dom.idl`, `crates/web/idl/html.idl`,
`crates/web/idl/url.idl`, `crates/web/idl/encoding.idl`,
`crates/web/idl/fetch.idl`, `crates/web/idl/xhr.idl`,
`crates/web/idl/streams.idl` (the Streams Standard,
https://streams.spec.whatwg.org/: `ReadableStream`, `WritableStream`,
`TransformStream`, their default readers, writers and controllers, the
pipe options, the queuing strategies and `GenericTransformStream`,
copied on 18 December 2026),
`crates/web/idl/compression.idl` (the Compression Standard,
https://compression.spec.whatwg.org/, 23 December 2026),
`crates/web/idl/editing.idl` (the HTML Living Standard: `designMode`,
`DataTransfer` and, from the draft that the standard names, the
`execCommand` methods; 23 December 2026),
`crates/web/idl/html-obsolete.idl` (the HTML Living Standard, section
"Obsolete features", taken from the swb-macos fork, 23 December 2026, with
the members of `HTMLFrameElement` and `HTMLMarqueeElement` added),
`crates/web/idl/element-internals.idl` (the HTML Living Standard, sections
"Custom elements: `ElementInternals`" and its subsections, taken from the
swb-macos fork, 23 December 2026, with the ARIA members declared without
`Reflect`),
`crates/web/idl/fullscreen.idl` (the Fullscreen API Standard,
https://fullscreen.spec.whatwg.org/, copied on 2 December 2026),
`crates/web/idl/canvas.idl` (the HTML Living Standard: `ImageData`,
copied on 18 November 2026, `CanvasRenderingContext2D` with its
mixins and settings, copied on 7 December 2026, and
`OffscreenCanvas` with its context, `Path2D`, `CanvasPattern`,
`TextMetrics`, `ImageBitmap`, `createImageBitmap` and `toBlob`, copied on
23 December 2026),
`crates/web/idl/element-internals.idl` (the HTML Living Standard, section
"The `ElementInternals` interface", copied on 23 December 2026),
`crates/web/idl/xpath.idl` (the DOM Living Standard, section "XPath",
copied on 23 December 2026),
`crates/web/idl/workers.idl` (the HTML Living Standard, section "Web
workers": `Worker`, copied on 18 November 2026, and the worker global
scopes, `WorkerNavigator` and `WorkerLocation`, copied on 16 December
2026) and `crates/web/idl/webidl.idl` contain IDL blocks copied from the DOM Living
Standard (https://dom.spec.whatwg.org/; `AbortController` and
`AbortSignal` copied on 30 October 2026) and the Web IDL Living Standard
(https://webidl.spec.whatwg.org/), both last updated 19 October 2026, the
URL Living Standard (https://url.spec.whatwg.org/, the `URL` and
`URLSearchParams` interfaces, copied on 29 October 2026), the Encoding
Standard (https://encoding.spec.whatwg.org/, `TextDecoder` and
`TextEncoder`, copied on 29 October 2026, and `TextDecoderStream` and
`TextEncoderStream`, copied on 18 December 2026), the Fetch Living Standard
(https://fetch.spec.whatwg.org/, `Headers`, `Request`, `Response` and
`fetch()`, copied on 30 October 2026), the XMLHttpRequest Living
Standard (https://xhr.spec.whatwg.org/, `XMLHttpRequest`,
`XMLHttpRequestUpload`, `FormData` and `ProgressEvent`, copied on 30
October 2026) and
the HTML Living Standard (https://html.spec.whatwg.org/), copied on 23
and 24 October 2026 (`Location`, `History`, `PopStateEvent` and
`structuredClone`, and `Navigator` with its mixins, `atob` and `btoa`, on 29
October 2026; `FormDataEvent` and `HTMLImageElement.decode()` on 30
October 2026; `WebSocket` and `CloseEvent` of the WebSockets Standard
(https://websockets.spec.whatwg.org/), `BroadcastChannel` and `EventSource`, which the
swb-macos fork wrote down on 23 December 2026 without a comparison with the current text,
compared with Chromium 148 on 28 December 2026), cut by swb to the members that it implements (the
headers of the files say what was cut; `html.idl` adds one typedef of
swb's own). The standards are licensed under CC BY 4.0, and "to the extent portions of it are
incorporated into source code, such portions in the source code are
licensed under the BSD 3-Clause License instead" (WHATWG IPR Policy 7.1.1,
https://whatwg.org/ipr-policy). The generated glue in
`crates/web/src/generated/` is derived from these files.

> Copyright © WHATWG (Apple, Google, Mozilla, Microsoft).
>
> Redistribution and use in source and binary forms, with or without
> modification, are permitted provided that the following conditions are
> met:
>
> 1. Redistributions of source code must retain the above copyright
>    notice, this list of conditions and the following disclaimer.
> 2. Redistributions in binary form must reproduce the above copyright
>    notice, this list of conditions and the following disclaimer in the
>    documentation and/or other materials provided with the distribution.
> 3. Neither the name of the copyright holder nor the names of its
>    contributors may be used to endorse or promote products derived from
>    this software without specific prior written permission.
>
> THIS SOFTWARE IS PROVIDED BY THE COPYRIGHT HOLDERS AND CONTRIBUTORS "AS
> IS" AND ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED
> TO, THE IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A
> PARTICULAR PURPOSE ARE DISCLAIMED. IN NO EVENT SHALL THE COPYRIGHT
> HOLDER OR CONTRIBUTORS BE LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL,
> SPECIAL, EXEMPLARY, OR CONSEQUENTIAL DAMAGES (INCLUDING, BUT NOT LIMITED
> TO, PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES; LOSS OF USE, DATA, OR
> PROFITS; OR BUSINESS INTERRUPTION) HOWEVER CAUSED AND ON ANY THEORY OF
> LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY, OR TORT (INCLUDING
> NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE OF THIS
> SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.

## W3C UI Events: IDL (W3C Software and Document License)

`crates/web/idl/ui-events.idl` contains IDL blocks from UI Events (W3C
Working Draft 21 February 2026, https://www.w3.org/TR/uievents/, copied
on 2026-10-25): `UIEvent`, `FocusEvent`, `KeyboardEvent`, `InputEvent`,
`CompositionEvent`, the legacy `TextEvent` and their init dictionaries.
swb cut the file to the interfaces that a browser without touch input
has, changed the types of some members to Chromium's (the header of the
file lists the changes) and moved `MouseEvent` and `WheelEvent` to
`pointer-events.idl`. The license text is in the section of W3C High
Resolution Time below.

> This software or document includes material copied from or derived
> from UI Events, https://www.w3.org/TR/uievents/. Copyright © 2026
> World Wide Web Consortium.
> https://www.w3.org/copyright/software-license-2023/

## W3C Pointer Events, CSSOM View and Pointer Lock: IDL (W3C Software and Document License)

`crates/web/idl/pointer-events.idl` contains IDL blocks, copied on
2026-10-25, from Pointer Events Level 4 (W3C Working Draft 8 October
2026, https://www.w3.org/TR/pointerevents/: `PointerEvent`,
`MouseEvent`, `WheelEvent`, their init dictionaries), CSSOM View Module
(W3C Working Draft 16 September 2025,
https://www.w3.org/TR/cssom-view-1/: the partial `MouseEvent`) and
Pointer Lock 2.0 (W3C Working Draft 25 February 2026,
https://www.w3.org/TR/pointerlock-2/: `movementX`, `movementY`).
`crates/web/idl/pointerlock.idl` has the IDL of the same document that
M23 step 7a added (copied on 2026-12-22: `PointerLockOptions`,
`requestPointerLock()`, `exitPointerLock()`, `pointerLockElement`). swb
merged the `MouseEvent` blocks into one interface in Chromium's member
order and cut and changed members (the header of the file lists the
changes). The license text is in the section of W3C High Resolution
Time below.

> This software or document includes material copied from or derived
> from Pointer Events, https://www.w3.org/TR/pointerevents/; CSSOM View
> Module, https://www.w3.org/TR/cssom-view-1/; and Pointer Lock 2.0,
> https://www.w3.org/TR/pointerlock-2/. Copyright © 2025 and 2026 World
> Wide Web Consortium.
> https://www.w3.org/copyright/software-license-2023/

## W3C Media Source Extensions: IDL (W3C Software and Document License)

`crates/web/idl/media-source.idl` contains IDL blocks from Media Source
Extensions™ (W3C Editor's Draft, https://w3c.github.io/media-source/,
copied on 2026-11-30): `MediaSource`, `SourceBuffer`, `SourceBufferList`
and the enumerations `ReadyState`, `EndOfStreamError` and `AppendMode`.
swb cut members and changed `Exposed` (the header of the file lists the
changes). The license text is in the section of W3C High Resolution Time
below.

> This software or document includes material copied from or derived
> from Media Source Extensions™, https://w3c.github.io/media-source/.
> Copyright © 2026 World Wide Web Consortium.
> https://www.w3.org/copyright/software-license-2023/

## W3C CSSOM View, Screen Orientation and Geometry Interfaces: IDL (W3C Software and Document License)

`crates/web/idl/cssom-view.idl` contains IDL blocks, copied on
2026-10-28, from CSSOM View Module (W3C Editor's Draft,
https://drafts.csswg.org/cssom-view/: the partial `Window`, `Document`,
`Element` and `HTMLElement`, `Screen`, the scroll dictionaries and enums;
on 2026-10-29 `MediaQueryList`, `MediaQueryListEvent` and its init
dictionary)
and Screen Orientation (W3C Working Draft,
https://www.w3.org/TR/screen-orientation/: `ScreenOrientation`, the
partial `Screen`). `crates/web/idl/geometry.idl` contains IDL blocks,
copied on 2026-10-28 and 2026-10-30, from Geometry Interfaces Module
Level 1 (W3C Editor's Draft, https://drafts.fxtf.org/geometry/:
`DOMRectReadOnly`, `DOMRect`, `DOMRectInit`, `DOMRectList`, and on
2026-10-30 `DOMPointReadOnly`, `DOMPoint`, `DOMPointInit`,
`DOMMatrixReadOnly`, `DOMMatrix`, `DOMMatrix2DInit`, `DOMMatrixInit`).
swb cut and changed members
(the headers of the files list the changes). The license text is in the
section of W3C High Resolution Time below.

> This software or document includes material copied from or derived
> from CSSOM View Module, https://drafts.csswg.org/cssom-view/; Screen
> Orientation, https://www.w3.org/TR/screen-orientation/; and Geometry
> Interfaces Module Level 1, https://drafts.fxtf.org/geometry/.
> Copyright © 2026 World Wide Web Consortium.
> https://www.w3.org/copyright/software-license-2023/

## W3C CSS Transitions and Device Orientation: IDL (W3C Software and Document License)

`crates/web/idl/transition-device-events.idl` contains IDL blocks,
copied on 2026-10-25, from CSS Transitions Level 1 (W3C Working Draft 8
January 2026, https://www.w3.org/TR/css-transitions-1/:
`TransitionEvent`) and Device Orientation and Motion (W3C Candidate
Recommendation Draft 12 February 2025,
https://www.w3.org/TR/orientation-event/: `DeviceMotionEvent`,
`DeviceOrientationEvent`). swb cut the file to the event interfaces
that `document.createEvent()` makes (the header of the file lists the
changes). The license text is in the section of W3C High Resolution
Time below.

> This software or document includes material copied from or derived
> from CSS Transitions Level 1, https://www.w3.org/TR/css-transitions-1/,
> and Device Orientation and Motion,
> https://www.w3.org/TR/orientation-event/. Copyright © 2025 and 2026
> World Wide Web Consortium.
> https://www.w3.org/copyright/software-license-2023/

## W3C Web Animations 1 and CSS Animations 2: IDL (W3C Software and Document License)

`crates/web/idl/web-animations.idl` contains IDL blocks, copied on
2026-11-21, from Web Animations Level 1 (W3C Editor's Draft,
https://drafts.csswg.org/web-animations-1/: `Animation`,
`AnimationEffect`, `KeyframeEffect`, `Animatable`, the `getAnimations()`
extension of `Document`, and the timing dictionaries) and CSS Animations
Level 2 (W3C Editor's Draft, https://drafts.csswg.org/css-animations-2/:
`CSSAnimation`). `Element.animate()`, the enums and dictionaries of the
timing and the options, and `playbackRate` were copied on 2026-12-23 (by the
swb-macos fork; M28 step 3a), and the constructors, `reverse()`,
`updatePlaybackRate()`, `persist()`, `commitStyles()`, the event handlers,
`AnimationPlaybackEvent`, `updateTiming()` with `OptionalEffectTiming`,
`setKeyframes()` and the setters of `Animation` and `KeyframeEffect` on the
same day (M28 step 3b), with `overallProgress` and the `duration` of
`AnimationTimeline` from Web Animations Level 2
(https://drafts.csswg.org/web-animations-2/). swb cut the file to the
members that it implements and changed some types (the header of the file
lists the changes). The license text is in the section of W3C High Resolution Time
below.

> This software or document includes material copied from or derived
> from Web Animations Level 1, https://drafts.csswg.org/web-animations-1/,
> and CSS Animations Level 2, https://drafts.csswg.org/css-animations-2/.
> Copyright © 2026 World Wide Web Consortium.
> https://www.w3.org/copyright/software-license-2023/

## W3C SVG 2: IDL (W3C Software and Document License)

`crates/web/idl/svg.idl` contains IDL blocks from Scalable Vector Graphics
(SVG) 2 (W3C Candidate Recommendation Snapshot,
https://www.w3.org/TR/SVG2/, Appendix A "IDL Definitions",
https://www.w3.org/TR/SVG2/idl.html, copied on 2026-10-24); swb cut them to
the element interfaces that scripts use and added `SVGClipPathElement` and
`SVGMaskElement` without members (CSS Masking Module Level 1 defines them).
The `SVGRect` interface in the same file describes the members that
Chromium exposes (four `float` attributes, measured); it is not from
the SVG 2 text. The time control of `SVGSVGElement` (`pauseAnimations`,
`unpauseAnimations`, `animationsPaused`, `getCurrentTime`,
`setCurrentTime`; M17 step 3a) follows SVG 1.1 (Second Edition) §5.11,
written in the conventions of the SVG 2 IDL; `SVGAnimationElement` and its
four subinterfaces have the names of SVG Animations Level 2, without
members.
The owner allowed this license for IDL data files (ADR 0003, 2026-10-22).
The license text is in the section of W3C High Resolution Time below.

> This software or document includes material copied from or derived
> from Scalable Vector Graphics (SVG) 2, https://www.w3.org/TR/SVG2/.
> Copyright © 2026 World Wide Web Consortium.
> https://www.w3.org/copyright/software-license-2023/

## W3C CSS Object Model: IDL (W3C Software and Document License)

`crates/web/idl/cssom.idl` contains the `CSSStyleDeclaration` interface,
the `ElementCSSInlineStyle` mixin and the typedef `CSSOMString` from CSS
Object Model (CSSOM) (W3C Editor's Draft, https://drafts.csswg.org/cssom/,
copied on 2026-10-28), and the style sheet and rule interfaces of CSSOM
§6.1 to §6.4 (`MediaList`, `StyleSheet`, `CSSStyleSheet`,
`StyleSheetList`, `LinkStyle`, `CSSRuleList`, `CSSRule`, `CSSStyleRule`,
`CSSImportRule`, `CSSGroupingRule`), copied on 2026-11-04 with rule
interfaces from CSS Conditional Rules Module Level 3 (W3C Editor's Draft,
https://drafts.csswg.org/css-conditional-3/: `CSSConditionRule`,
`CSSMediaRule`, `CSSSupportsRule`), CSS Fonts Module Level 4 (W3C
Editor's Draft, https://drafts.csswg.org/css-fonts-4/: `CSSFontFaceRule`)
and CSS Animations Level 1 (W3C Editor's Draft,
https://drafts.csswg.org/css-animations-1/: `CSSKeyframesRule`), and CSS
Cascading and Inheritance Level 5 (https://www.w3.org/TR/css-cascade-5/:
`CSSLayerBlockRule`, `CSSLayerStatementRule`, copied on 2026-11-07). swb cut
the file to these, changed some members and added two special operations
of its own (the header of the file lists the changes and says why). The
license text is in the section of W3C High Resolution Time below.

> This software or document includes material copied from or derived
> from CSS Object Model (CSSOM), https://drafts.csswg.org/cssom/; CSS
> Conditional Rules Module Level 3,
> https://drafts.csswg.org/css-conditional-3/; CSS Fonts Module Level 4,
> https://drafts.csswg.org/css-fonts-4/; CSS Animations Level 1,
> https://drafts.csswg.org/css-animations-1/; and CSS Cascading and
> Inheritance Level 5, https://www.w3.org/TR/css-cascade-5/.
> Copyright © 2026 World Wide Web Consortium.
> https://www.w3.org/copyright/software-license-2023/

## W3C DOM Parsing and Serialization: IDL (W3C Software and Document License)

`crates/web/idl/dom-parsing.idl` contains the `DOMParser` interface with
its type enumeration and the `XMLSerializer` interface from DOM Parsing and Serialization (W3C Editor's
Draft, https://w3c.github.io/DOM-Parsing/, copied on 2026-10-24); swb
cut the file to this interface and renamed the enumeration. The license
text is in the next section.

> This software or document includes material copied from or derived
> from DOM Parsing and Serialization, https://w3c.github.io/DOM-Parsing/.
> Copyright © World Wide Web Consortium.
> https://www.w3.org/copyright/software-license-2023/

## W3C Intersection Observer and Resize Observer: IDL (W3C Software and Document License)

`crates/web/idl/intersection-observer.idl` contains IDL blocks from
Intersection Observer (W3C Editor's Draft,
https://w3c.github.io/IntersectionObserver/) and
`crates/web/idl/resize-observer.idl` IDL blocks from Resize Observer Module
Level 1 (W3C Working Draft, https://www.w3.org/TR/resize-observer-1/;
CSS Working Group Editor's Draft, https://drafts.csswg.org/resize-observer/),
both copied on 2026-10-29 (feature 9a of M8). swb cut them to what Chromium
148 has (the headers of the files list the changes). The license text is in
the section of W3C High Resolution Time below.

> This software or document includes material copied from or derived
> from Intersection Observer, https://w3c.github.io/IntersectionObserver/,
> and Resize Observer Module Level 1,
> https://drafts.csswg.org/resize-observer/. Copyright © 2026 World Wide
> Web Consortium. https://www.w3.org/copyright/software-license-2023/

## W3C Accessible Rich Internet Applications (WAI-ARIA): IDL (W3C Software and Document License)

`crates/web/idl/aria.idl` contains the interface mixin `ARIAMixin` of
WAI-ARIA 1.3 (Editor's Draft, https://w3c.github.io/aria/, 2026-12-23)
without the members that reflect element references; swb took the file
from the swb-macos fork (4e721b24). The license text is in the section of
W3C High Resolution Time below.

> This software or document includes material copied from or derived
> from Accessible Rich Internet Applications (WAI-ARIA) 1.3,
> https://w3c.github.io/aria/. Copyright © 2026 World Wide Web
> Consortium. https://www.w3.org/copyright/software-license-2023/

## W3C File API and Beacon: IDL (W3C Software and Document License)

`crates/web/idl/file-api.idl` contains IDL blocks from File API (W3C
Working Draft, https://www.w3.org/TR/FileAPI/; Editor's Draft,
https://w3c.github.io/FileAPI/: `Blob`, `File`, `FileReader`,
`URL.createObjectURL` and `revokeObjectURL`), and
`crates/web/idl/navigator-extensions.idl` the `sendBeacon` method of Beacon
(W3C Editor's Draft, https://w3c.github.io/beacon/), both copied on
2026-10-30 (feature 10b of M8). swb cut and changed them (the headers of
the files list the changes). The license text is in the section of W3C
High Resolution Time below.

> This software or document includes material copied from or derived
> from File API, https://w3c.github.io/FileAPI/, and Beacon,
> https://w3c.github.io/beacon/. Copyright © 2026 World Wide Web
> Consortium. https://www.w3.org/copyright/software-license-2023/

`crates/web/idl/clipboard.idl` contains the `Clipboard` interface and the
`clipboard` attribute of Navigator from Clipboard API and events
(https://w3c.github.io/clipboard-apis/), copied on 2026-10-30 (feature 11c2
of M8) and cut to `readText()` and `writeText()`, and `ClipboardEvent`,
copied on 2026-12-23 (ADR 0168). Copyright © 2026 World Wide
Web Consortium. https://www.w3.org/copyright/software-license-2023/ (the
license text is in the section of W3C High Resolution Time below).

## W3C Indexed Database API 3.0: IDL (W3C Software and Document License)

`crates/web/idl/indexed-db.idl` contains the IDL of Indexed Database API 3.0
(https://www.w3.org/TR/IndexedDB-3/), copied on 2026-12-23 and changed (the
header of the file lists the changes). The license text is in the section
of W3C High Resolution Time below. The file also has `DOMStringList` of the
HTML Standard and `StorageManager` and `StorageEstimate` of the Storage
Standard (https://storage.spec.whatwg.org/), under the license in the
section of the WHATWG standards above.

> This software or document includes material copied from or derived
> from Indexed Database API 3.0, https://www.w3.org/TR/IndexedDB-3/.
> Copyright © 2026 World Wide Web Consortium.
> https://www.w3.org/copyright/software-license-2023/

## W3C Performance, Scheduling, Visibility, Crypto, WebDriver and DNT specifications: IDL (W3C Software and Document License)

Eight files in `crates/web/idl/` (feature 8a2 of M8) contain IDL blocks, copied
on 29 October 2026 and cut by swb to the members that it implements (the
headers of the files say what was cut and changed):
`performance-timeline.idl` (Performance Timeline,
https://w3c.github.io/performance-timeline/), `user-timing.idl` (User Timing,
https://w3c.github.io/user-timing/), `navigation-timing.idl` (Navigation
Timing Level 2, https://w3c.github.io/navigation-timing/),
`resource-timing.idl` (Resource Timing,
https://w3c.github.io/resource-timing/, and the interface `PerformanceServerTiming`
of Server Timing, https://w3c.github.io/server-timing/), `requestidlecallback.idl`
(Cooperative Scheduling of Background Tasks,
https://w3c.github.io/requestidlecallback/), `page-visibility.idl` (Page
Visibility Level 2, https://w3c.github.io/page-visibility/), `webcrypto.idl`
(Web Cryptography Level 2, https://w3c.github.io/webcrypto/) and
`navigator-extensions.idl` (the `maxTouchPoints` attribute of Pointer Events,
https://www.w3.org/TR/pointerevents/; the `webdriver` attribute of WebDriver,
https://w3c.github.io/webdriver/; the `doNotTrack` attribute of Tracking
Preference Expression, https://www.w3.org/TR/tracking-dnt/). On 18 December
2026 (M22 step 4) `webcrypto.idl` got the `SubtleCrypto` and `CryptoKey`
interfaces of the same specification, with `any` for the types of the
arguments. The license text is in the next section.

> This software or document includes material copied from or derived
> from Performance Timeline, User Timing, Navigation Timing Level 2, Resource
> Timing, Cooperative Scheduling of Background Tasks, Page Visibility Level 2,
> Web Cryptography Level 2, Pointer Events, WebDriver and Tracking Preference
> Expression (DNT), all at https://www.w3.org/ and https://w3c.github.io/.
> Copyright © 2026 World Wide Web Consortium.
> https://www.w3.org/copyright/software-license-2023/

## W3C High Resolution Time: IDL (W3C Software and Document License)

`crates/web/idl/hr-time.idl` contains the typedef `DOMHighResTimeStamp`
and the `Performance` interface (`now`, `timeOrigin`, `toJSON`) from High
Resolution Time (W3C Editor's Draft of 1 September 2026,
https://w3c.github.io/hr-time/); swb cut the file to these. The
owner allowed this license for IDL data files (ADR 0003, 2026-10-22).

> This software or document includes material copied from or derived
> from High Resolution Time, https://w3c.github.io/hr-time/. Copyright ©
> 2026 World Wide Web Consortium.
> https://www.w3.org/copyright/software-license-2023/

The license (https://www.w3.org/copyright/software-license-2023/,
retrieved 2026-10-23):

> By obtaining and/or copying this work, you (the licensee) agree that
> you have read, understood, and will comply with the following terms and
> conditions.
>
> Permission to copy, modify, and distribute this work, with or without
> modification, for any purpose and without fee or royalty is hereby
> granted, provided that you include the following on ALL copies of the
> work or portions thereof, including modifications:
>
> - The full text of this NOTICE in a location viewable to users of the
>   redistributed or derivative work.
> - Any pre-existing intellectual property disclaimers, notices, or terms
>   and conditions. If none exist, the W3C software and document short
>   notice should be included.
> - Notice of any changes or modifications, through a copyright statement
>   on the new code or document such as "This software or document
>   includes material copied from or derived from [title and URI of the
>   W3C document]. Copyright © [$year-of-document] World Wide Web
>   Consortium. https://www.w3.org/copyright/software-license-2023/"
>
> Disclaimers
>
> THIS WORK IS PROVIDED "AS IS," AND COPYRIGHT HOLDERS MAKE NO
> REPRESENTATIONS OR WARRANTIES, EXPRESS OR IMPLIED, INCLUDING BUT NOT
> LIMITED TO, WARRANTIES OF MERCHANTABILITY OR FITNESS FOR ANY PARTICULAR
> PURPOSE OR THAT THE USE OF THE SOFTWARE OR DOCUMENT WILL NOT INFRINGE ANY
> THIRD PARTY PATENTS, COPYRIGHTS, TRADEMARKS OR OTHER RIGHTS.
>
> COPYRIGHT HOLDERS WILL NOT BE LIABLE FOR ANY DIRECT, INDIRECT, SPECIAL
> OR CONSEQUENTIAL DAMAGES ARISING OUT OF ANY USE OF THE SOFTWARE OR
> DOCUMENT.
>
> The name and trademarks of copyright holders may NOT be used in
> advertising or publicity pertaining to the work without specific,
> written prior permission. Title to copyright in this work will at all
> times remain with copyright holders.

## Chromium (BSD-3-Clause)

Parts of the following items of swb's source code are derived from the
source code of Chromium (https://chromium.googlesource.com/chromium/src),
Copyright The Chromium Authors, licensed under the BSD-3-Clause license
below. Each item has a comment that names its Chromium source. The project
owner decided on 2026-10-07 to keep this code with this attribution; a
clean-room rewrite may follow.

- Table layout: `crates/layout/src/table/columns.rs`, `distribute.rs`,
  `rows.rs`, `cells.rs`, and parts of `layout.rs`. From
  `third_party/blink/renderer/core/layout/table/`:
  `table_layout_utils.cc`, `table_layout_algorithm_types.cc`,
  `table_layout_algorithm_types.h`, `table_layout_algorithm.cc`.
- Grid track sizing: `crates/layout/src/grid/sizing.rs`, and
  `auto_repetitions` in `crates/layout/src/grid/mod.rs`. From
  `third_party/blink/renderer/core/layout/grid/`:
  `grid_track_sizing_algorithm.cc`, `grid_track_sizing_algorithm.h`,
  `grid_layout_utils.cc`.
- Sticky offsets: `StickyConstraints` (its offsets and offset ranges) and
  `sticky_offset` in `crates/layout/src/positioned.rs`. From
  `third_party/blink/renderer/core/page/scrolling/sticky_position_scrolling_constraints.cc`.
- Boxes that establish a block formatting context next to floats:
  `try_opportunity` in `crates/layout/src/block.rs`. From
  `third_party/blink/renderer/core/layout/block_layout_algorithm.cc`
  (`HandleNewFormattingContext`).
- Content sizes of block children with floats: `blocks_content_sizes` in
  `crates/layout/src/intrinsic.rs`. From
  `third_party/blink/renderer/core/layout/block_layout_algorithm.cc`
  (`ComputeMinMaxSizes`).
- The check mark of checked checkboxes in `crates/paint/src/control.rs`.
  From `ui/native_theme/native_theme_base.cc` (`PaintCheckbox`).

Chromium's license
(https://chromium.googlesource.com/chromium/src/+/main/LICENSE):

```text
Copyright 2015 The Chromium Authors

Redistribution and use in source and binary forms, with or without
modification, are permitted provided that the following conditions are
met:

   * Redistributions of source code must retain the above copyright
notice, this list of conditions and the following disclaimer.
   * Redistributions in binary form must reproduce the above
copyright notice, this list of conditions and the following disclaimer
in the documentation and/or other materials provided with the
distribution.
   * Neither the name of Google LLC nor the names of its
contributors may be used to endorse or promote products derived from
this software without specific prior written permission.

THIS SOFTWARE IS PROVIDED BY THE COPYRIGHT HOLDERS AND CONTRIBUTORS
"AS IS" AND ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT
LIMITED TO, THE IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR
A PARTICULAR PURPOSE ARE DISCLAIMED. IN NO EVENT SHALL THE COPYRIGHT
OWNER OR CONTRIBUTORS BE LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL,
SPECIAL, EXEMPLARY, OR CONSEQUENTIAL DAMAGES (INCLUDING, BUT NOT
LIMITED TO, PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES; LOSS OF USE,
DATA, OR PROFITS; OR BUSINESS INTERRUPTION) HOWEVER CAUSED AND ON ANY
THEORY OF LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY, OR TORT
(INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE
OF THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.
```

## Skia (BSD-3-Clause)

The following data in swb's source code is derived from the source code
of Skia (https://skia.org/), Copyright Google Inc., licensed under the
BSD-3-Clause license below. Each item has a comment that names its Skia
source.

- The classes of metric-compatible font families (`METRIC_COMPATIBLE` in
  `crates/text/src/source/fontconfig.rs`). From
  `SkFontConfigInterface_direct.cpp` (`GetFontEquivClass`).
- The stroke widths of synthetic bold (`fake_bold_scale` in
  `crates/text/src/raster.rs`). From `SkTextFormatParams.h`.

Skia's license (https://skia.googlesource.com/skia/+/main/LICENSE):

```text
Copyright (c) 2011 Google Inc. All rights reserved.

Redistribution and use in source and binary forms, with or without
modification, are permitted provided that the following conditions are
met:

  * Redistributions of source code must retain the above copyright
    notice, this list of conditions and the following disclaimer.

  * Redistributions in binary form must reproduce the above copyright
    notice, this list of conditions and the following disclaimer in
    the documentation and/or other materials provided with the
    distribution.

  * Neither the name of the copyright holder nor the names of its
    contributors may be used to endorse or promote products derived
    from this software without specific prior written permission.

THIS SOFTWARE IS PROVIDED BY THE COPYRIGHT HOLDERS AND CONTRIBUTORS
"AS IS" AND ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT
LIMITED TO, THE IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR
A PARTICULAR PURPOSE ARE DISCLAIMED. IN NO EVENT SHALL THE COPYRIGHT
OWNER OR CONTRIBUTORS BE LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL,
SPECIAL, EXEMPLARY, OR CONSEQUENTIAL DAMAGES (INCLUDING, BUT NOT
LIMITED TO, PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES; LOSS OF USE,
DATA, OR PROFITS; OR BUSINESS INTERRUPTION) HOWEVER CAUSED AND ON ANY
THEORY OF LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY, OR TORT
(INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE
OF THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.
```

## Servo (MPL-2.0)

One file of swb's source code is derived from Servo
(https://github.com/servo/servo, The Servo Project Developers), which is
licensed under the Mozilla Public License 2.0:

- `crates/layout/src/collapsed_margin.rs`: the type `CollapsedMargin`
  with its methods `new`, `adjoin` and `solve`, and the type
  `BlockMargins`. They are derived from `CollapsedMargin` and
  `CollapsedBlockMargins` in Servo's
  `components/layout/fragment_tree/fragment.rs`.

This file is under the MPL-2.0, not under swb's MIT License. The MPL-2.0
applies per file; the code is kept in its own file so that it covers
only this file. The rest of swb is not derived from Servo and stays under
swb's MIT License. The file carries the notice of the MPL-2.0:

> This Source Code Form is subject to the terms of the Mozilla Public
> License, v. 2.0. If a copy of the MPL was not distributed with this
> file, You can obtain one at https://mozilla.org/MPL/2.0/.

- Source code form: the file is in the swb source repository
  (https://github.com/senko/swb). A binary contains it in compiled form;
  its source code form is `crates/layout/src/collapsed_margin.rs` of the
  swb source revision that the binary was built from. Your rights to
  this file come from the MPL-2.0.
- The project owner decided on 2026-10-07 to keep this code for now,
  with this notice; a rewrite may follow.

## Khronos WebGL 1.0 and 2.0: IDL (Khronos MIT-style license)

`crates/web/idl/webgl.idl` is copied from the IDL of the WebGL 1.0 and WebGL 2.0 specifications
(https://registry.khronos.org/webgl/specs/latest/1.0/webgl.idl and
https://registry.khronos.org/webgl/specs/latest/2.0/webgl2.idl, copied on 2026-12-22; M23 step 5a3a),
with swb's changes listed at the top of the file. The binding glue of the WebGL interfaces in
`crates/web/src/generated/` is generated from it (compiled only in builds with the `webgl` feature).
Since ADR 0180 the file also has `WebGLRenderingContext` of the WebGL 1.0 file and the interfaces of eleven
WebGL 1 extensions, whose text follows the IDL of their specifications in the Khronos WebGL extension registry
(https://registry.khronos.org/webgl/extensions/, read on 2026-12-24). The sources of that registry are in the
repository https://github.com/KhronosGroup/WebGL (`extensions/`), whose license is the MIT license ("Copyright
2021-2026 The Khronos Group Inc."; the text is in `crates/glsl/tests/data/KHRONOS-WEBGL-LICENSE.txt`).
The notice of the Khronos files, which the IDL file keeps:

```
Copyright (c) 2026 The Khronos Group Inc.

Permission is hereby granted, free of charge, to any person obtaining a
copy of this software and/or associated documentation files (the
"Materials"), to deal in the Materials without restriction, including
without limitation the rights to use, copy, modify, merge, publish,
distribute, sublicense, and/or sell copies of the Materials, and to
permit persons to whom the Materials are furnished to do so, subject to
the following conditions:

The above copyright notice and this permission notice shall be included
in all copies or substantial portions of the Materials.

THE MATERIALS ARE PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND,
EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF
MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT.
IN NO EVENT SHALL THE AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY
CLAIM, DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION OF CONTRACT,
TORT OR OTHERWISE, ARISING FROM, OUT OF OR IN CONNECTION WITH THE
MATERIALS OR THE USE OR OTHER DEALINGS IN THE MATERIALS.
```

## Khronos WebGL conformance suite shaders (MIT)

`crates/glsl/tests/data/khronos-glsl3.json` holds the shaders of the pages in `sdk/tests/conformance2/glsl3` of
the Khronos WebGL conformance suite (https://github.com/KhronosGroup/WebGL, commit
39443210f7f81db4773eb104facadfb85d05dfa4; Copyright The Khronos Group Inc.), with the verdicts that
headless Chromium gave them. They are test data for the tests of the shader checker (`swb-glsl`), not
part of swb binaries. The license is the MIT license; its text is in
`crates/glsl/tests/data/KHRONOS-WEBGL-LICENSE.txt`. The tool `swbtools webgl-cts record` makes the file.

## Khronos API registry extract (Apache-2.0)

`crates/gl-ffi/tests/data/khronos-commands.txt` holds the return and parameter types of the EGL and OpenGL ES
functions that `swb-gl-ffi` declares, extracted from `egl.xml` of the EGL API Registry
(https://github.com/KhronosGroup/EGL-Registry, commit aa39a34729e6d20b0b982e279c351976a5c91075) and `gl.xml` of the
OpenGL API Registry (https://github.com/KhronosGroup/OpenGL-Registry, commit 6af574a14089ccfee87efe230ebcdd8742859813).
Copyright 2013-2026 The Khronos Group Inc. SPDX-License-Identifier: Apache-2.0
(https://www.apache.org/licenses/LICENSE-2.0). It is test data of the declaration test, not part of swb binaries; the
file keeps the notice at its top. The tool `swbtools khronos-registry` makes it.

## Test fixtures

`fixtures/pages/` holds copies of the target pages and their resources
(HTML, CSS, SVG, fonts, images), for offline tests only. The content
belongs to the owners of those sites. swb binaries do not contain it.

Before a fixture is committed, `swbtools substitute`
(docs/testing.md) replaces every raster image with a generated
placeholder and every font without a free license with DejaVu Sans, so
the repository does not publish photos or commercial fonts.

The OpenStreetMap page (`fixtures/pages/osm-zagreb`, JavaScript off) keeps
the markup, style sheets and texts of www.openstreetmap.org. Its style
sheets contain Bootstrap and Bootstrap Icons (MIT, notice in the first lines
of the file), Leaflet (BSD-2-Clause) and MapLibre GL (BSD-3-Clause). The
OpenStreetMap logo (`osm_logo.svg`) is by Ken Vermette and licensed under
CC BY-SA 2.0 (https://creativecommons.org/licenses/by-sa/2.0/); the
OpenStreetMap name and logo are marks of the OpenStreetMap Foundation. The
fixture has no map data: that is ODbL data of the OpenStreetMap contributors
and it is not in the repository.

The Video.js page (`fixtures/pages/videojs`, JavaScript off) keeps the markup,
style sheets and texts of videojs.org. Its main style sheet contains Tailwind
CSS (MIT, notice in its first line). The thumbnail of the player is replaced
with a placeholder image; the fixture has no video.

The YouTube watch page (`fixtures/pages/youtube-watch`, JavaScript off) keeps
the markup, style sheets and texts of www.youtube.com and of the Google
sign-in pages that the page loads. The font Roboto is kept (a free font);
Google Sans is replaced by DejaVu Sans and the raster images by
placeholders. The YouTube and Google names and logos are marks of Google.
The fixture has no video.

The racing game "Super On-and-Off Road" (`fixtures/pages/super-on-and-off-road`,
JavaScript off, and `fixtures/js/super-on-and-off-road`, JavaScript on, with
its 17 scripts and the answers of its server) is the work of its author,
https://github.com/elkarrde (source: https://iso3200.net/super-on-and-off-road/,
captured on 2026-12-07). The author gave the owner of swb permission to
include it in this repository with attribution. The permission covers this
repository only: the MIT License of swb does not apply to the game's files,
and they are not in swb binaries. The files `ATTRIBUTION.md` in both
directories say the same. The font "Press Start 2P" (Copyright 2012 The Press
Start 2P Project Authors, design by Cody "CodeMan38" Boisclair) is an
unchanged copy of the WOFF2 file that the site serves, under the SIL Open Font
License 1.1; the license text is in
`fixtures/js/super-on-and-off-road/OFL.txt`. In the table of high scores that
the fixture holds (`api/records.php`) the players' nicknames are replaced by
placeholders.

Fonts in the fixtures:

- `super-on-and-off-road`: Press Start 2P, see above.
- `videojs`: IBM Plex Mono (Copyright 2017 IBM Corp.) and Instrument Sans
  (Copyright 2022 The Instrument Sans Project Authors), unchanged copies of the
  WOFF2 files that the site serves, under the SIL Open Font License 1.1, text
  in `fixtures/LICENSE-OFL-1.1.txt`. The site's two commercial display fonts
  are replaced with DejaVu Sans (as for `bbc`, same license).
- `ars-technica`: Source Sans 3 (© 2010–2021 Adobe, with Reserved Font
  Name ‘Source’), Faustina (Copyright 2019 The Faustina Project
  Authors), Exo 2 (Copyright 2013 The Exo 2 Project Authors), unchanged
  copies of the WOFF2 subsets that the site serves under these names.
  License: SIL Open Font License 1.1, text in
  `fixtures/LICENSE-OFL-1.1.txt`.
- `senko-rts` (the strategy game; the page is the owner's own, ground
  rules 2026-12-04, so the page and its script are committed in both
  fixtures): Alegreya Sans (400, 500, 700 and 800: Copyright 2013 The
  Alegreya Sans Project Authors, https://github.com/huertatipografica/Alegreya-Sans)
  and IM Fell English SC (© 2007 Igino Marini, www.iginomarini.com, with
  Reserved Font Name IM FELL English SC), unchanged copies of the latin
  WOFF2 subsets that Google Fonts serves for the page. License: SIL Open
  Font License 1.1, text in `fixtures/LICENSE-OFL-1.1.txt`. The JS-off
  fixture (`fixtures/pages/senko-rts`) has the weights 400, 700 and 800
  that the title screen uses; the JS-on fixture (`fixtures/js/senko-rts`)
  also has 500, which the capture steps load on request (the page asks
  for 400, 700 and 800 only).
- `sunvale` (the voxel game; the page is the owner's own, so the page and
  its script are committed in both fixtures,
  `fixtures/pages/sunvale` and `fixtures/js/sunvale`): the page embeds
  one font, "Vale" (1.5 KB, WOFF2 in a `data:` URL). The font data names no
  copyright holder and no license; it is kept as part of the owner's
  page.
- `bbc`: the site's fonts are replaced with DejaVu Sans and DejaVu Sans
  Bold, converted to WOFF2 (a format change; the glyph data and the
  `name` table with the copyright and license are not changed). License:
  the Bitstream Vera license with the DejaVu changes in the public
  domain, text in `fixtures/fonts/LICENSE-DejaVu.txt`.
- `osm-zagreb`: the Bootstrap Icons font is replaced with DejaVu Sans
  2.37, converted to WOFF2 in the same way as for `bbc`. License: the
  Bitstream Vera license with the DejaVu changes in the public domain,
  text in `fixtures/fonts/LICENSE-DejaVu.txt`.
- `fixtures/fonts/`: the bundled test fonts, see `fixtures/fonts/README.md`.
- `crates/text/tests/webfonts/`: a subset of DejaVu Sans as TrueType,
  WOFF and WOFF2 (glyphs removed, the `name` table kept), see the
  `README.md` there. License: the Bitstream Vera license with the DejaVu
  changes in the public domain, text in `fixtures/fonts/LICENSE-DejaVu.txt`.
  The directory also holds `swb-variable.ttf`, a variable test font that
  was written for swb (boxes as glyphs, no third-party outlines; CC0 1.0),
  with the script that makes it.
- `tools/probes/zoom-scale.json` (the `z4-webfont-*` cases): subsets to
  the glyphs `X` and `g` of Roboto (the latin face of the YouTube
  fixture; Apache License 2.0) and of Liberation Sans (SIL OFL 1.1, as in
  `fixtures/fonts/`), as `@font-face` data URLs.

## Unicode Character Database and Unicode CLDR (Unicode License v3)

The tables of the JavaScript engine (`crates/js-text/src/unicode/`) and of
line breaking (`crates/text/src/linebreak/tables.rs`) are generated from
files of the Unicode Character Database 17.0.0
(https://www.unicode.org/Public/17.0.0/ucd/, and, for the emoji sequences
of the sets of `\p{...}`, https://www.unicode.org/Public/17.0.0/emoji/), and
`crates/js-text/tests/data/normalization_sample.txt` is a sample of its
`NormalizationTest.txt`. The English time zone names of `Date`
(`crates/js/src/date/zone_names_data.rs`) are generated from three files of
the Unicode Common Locale Data Repository (CLDR) 48
(https://unicode.org/Public/cldr/48/cldr-common-48.zip: `common/main/en.xml`,
`common/supplemental/metaZones.xml`, `common/bcp47/timezone.xml`). The
patterns and names of `Intl` (`crates/js/src/intl/data.rs`) are generated
from `common/main/en.xml`, `en_001.xml`, `en_GB.xml` and `root.xml` and
`common/supplemental/supplementalData.xml` (the digits of currencies) of
the same archive. The locale data of `Intl` for the other languages
(`crates/js/src/intl/cldr.pack`) is generated from the JSON form of CLDR 49
in the crate `rhoella-cldr` 0.2.43 (https://crates.io/crates/rhoella-cldr;
the crate's own code is BSD-2-Clause and is not used; the data is that of
Unicode) and from measurements of the results in Chromium, whose data is CLDR
48. The ICU4X crates (`icu_collator`, `icu_list`, `icu_locale`,
`icu_plurals`, `icu_segmenter`, their data crates and `fixed_decimal`;
https://github.com/unicode-org/icu4x), which are compiled into swb, have the
same license. The headers of the CLDR files say "Copyright © 1991-2025 Unicode, Inc. For
terms of use, see http://www.unicode.org/copyright.html" and (the files of
`common/main/`) "SPDX-License-Identifier: Unicode-3.0", the same license as
the UCD. The
header of each file of the UCD says:

> © 2025 Unicode®, Inc.
> Unicode and the Unicode Logo are registered trademarks of Unicode, Inc.
> in the U.S. and other countries.
> For terms of use and license, see https://www.unicode.org/terms_of_use.html

The Terms of Use put the data files under the Unicode License v3. Its
text, as published at https://www.unicode.org/license.txt (retrieved
2026-10-16):

> UNICODE LICENSE V3
>
> COPYRIGHT AND PERMISSION NOTICE
>
> Copyright © 1991-2026 Unicode, Inc.
>
> NOTICE TO USER: Carefully read the following legal agreement. BY
> DOWNLOADING, INSTALLING, COPYING OR OTHERWISE USING DATA FILES, AND/OR
> SOFTWARE, YOU UNEQUIVOCALLY ACCEPT, AND AGREE TO BE BOUND BY, ALL OF THE
> TERMS AND CONDITIONS OF THIS AGREEMENT. IF YOU DO NOT AGREE, DO NOT
> DOWNLOAD, INSTALL, COPY, DISTRIBUTE OR USE THE DATA FILES OR SOFTWARE.
>
> Permission is hereby granted, free of charge, to any person obtaining a
> copy of data files and any associated documentation (the "Data Files") or
> software and any associated documentation (the "Software") to deal in the
> Data Files or Software without restriction, including without limitation
> the rights to use, copy, modify, merge, publish, distribute, and/or sell
> copies of the Data Files or Software, and to permit persons to whom the
> Data Files or Software are furnished to do so, provided that either (a)
> this copyright and permission notice appear with all copies of the Data
> Files or Software, or (b) this copyright and permission notice appear in
> associated Documentation.
>
> THE DATA FILES AND SOFTWARE ARE PROVIDED "AS IS", WITHOUT WARRANTY OF ANY
> KIND, EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF
> MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT OF
> THIRD PARTY RIGHTS.
>
> IN NO EVENT SHALL THE COPYRIGHT HOLDER OR HOLDERS INCLUDED IN THIS NOTICE
> BE LIABLE FOR ANY CLAIM, OR ANY SPECIAL INDIRECT OR CONSEQUENTIAL DAMAGES,
> OR ANY DAMAGES WHATSOEVER RESULTING FROM LOSS OF USE, DATA OR PROFITS,
> WHETHER IN AN ACTION OF CONTRACT, NEGLIGENCE OR OTHER TORTIOUS ACTION,
> ARISING OUT OF OR IN CONNECTION WITH THE USE OR PERFORMANCE OF THE DATA
> FILES OR SOFTWARE.
>
> Except as contained in this notice, the name of a copyright holder shall
> not be used in advertising or otherwise to promote the sale, use or other
> dealings in these Data Files or Software without prior written
> authorization of the copyright holder.
