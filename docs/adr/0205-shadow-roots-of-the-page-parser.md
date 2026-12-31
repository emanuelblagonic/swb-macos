# ADR 0205: shadow roots that the page's parser makes

- Status: accepted
- Date: 2026-12-31
- Amends: ADR 0036 section 10, ADR 0173 section 4

## Context

A server can send a web component with its shadow tree already in the HTML:
`<template shadowrootmode="open">` inside the host. The parser turns the template into the shadow root of its parent. Pages of large sites do
this, so that their components show before the scripts have run, or without them. swb made such roots only for `setHTMLUnsafe()` and
`Document.parseHTMLUnsafe()`. In a page the template stayed a template: the component showed nothing, or its plain contents without their
layout, until a script built it again.

## Decision

1. **The root is made at the start tag of the template**, as the standard says and as Chrome does (measured in Chrome 159). What follows goes into the root at
   once: scripts in it run in their place, custom elements in it are constructed, style sheets in it load.
2. **html5ever has the hook** (`TreeSink::attach_declarative_shadow`). It puts the template on its stack without inserting it and asks the sink for the root. The
   sink gives the root as the contents of the template (`Sink::roots`). If the parent cannot have a root, has one already, or disables roots in its definition, the
   template is inserted as an ordinary one.
3. **Only parsers of pages make roots**: documents from the network, `srcdoc` frames, `document.write()` in both, with JavaScript on or off. `innerHTML`, `DOMParser`,
   `XMLHttpRequest` and documents of `createHTMLDocument()` do not.
4. **Nesting has a limit** of 1,024 levels, counted through the hosts. Each root starts a tree of its own, so the limit for the depth of a tree does not stop them. Chrome has no such
   limit and does not finish a page with 2,000 levels within a minute.
5. **The scripts learn of the roots after each step of the parser** (`dom::shadow::after_parse_step`): `slotchange` events that the parser causes need the signal of the runtime, which
   `attachShadow()` installs for roots of scripts. The steps that `document.write()` runs do the same.
6. **`document.currentScript` is null for a script in a shadow tree**, as the standard says. Before, no script could run there.

## Departures

- `shadowrootmode=OPEN`: html5ever compares the value with case, so the template stays. Chrome makes a root.
- `shadowrootslotassignment`, `shadowrootcustomelementregistry` and `shadowrootreferencetarget`, which Chrome 159 knows, mean nothing (backlog).
- `document.open()` and `write()` in the document of a frame or of `createHTMLDocument()` do nothing in swb (ADR 0028 section 8), so there are no roots either.

## Verification

`crates/engine/tests/declarative_roots.rs` compares 70 answers of a page with those of Chrome 159: 38 hosts, the order of constructors and scripts, mutation records, frames,
clones, `getHTML()` and `attachShadow()` on a declarative root. The boxes of the two probe pages with JavaScript on and off equal those of Chromium.
