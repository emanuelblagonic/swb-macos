# ADR 0035: Custom elements

- Status: accepted
- Date: 2026-11-08

## Context

M10 targets the front page of github.com/senko/swb with JavaScript on
(roadmap, M10; [github-diagnosis.md](../github-diagnosis.md)). Since feature 3
(ADR 0034) the page's 9 module scripts load their 95 modules and run; they
stop at the first use of `customElements`. Feature 4 adds autonomous custom
elements: the registry (`define`, `get`, `getName`, `whenDefined`,
`upgrade`), `HTMLElement` as a constructor base, synchronous construction,
upgrades, the reactions (`connectedCallback`, `disconnectedCallback`,
`adoptedCallback`, `attributeChangedCallback` with `observedAttributes`),
`[CEReactions]` and `:defined` (also with JavaScript off).

What exists:

- `HTMLElement` and the other element interfaces exist (ADR 0028, feature
  6c). `[HTMLConstructor]` makes the generator write a constructor that
  throws `Illegal constructor` (`crates/webidl/src/emit/iface.rs`). The
  wrapper of an element whose local name is a valid custom element name has
  the prototype `HTMLElement.prototype` (`html::class_of_html`), else
  `HTMLUnknownElement.prototype`. `is_valid_custom_element_name` uses the
  old `PCENChar` production.
- The IDL files have 308 `[CEReactions]` annotations (`html.idl` 261,
  `dom.idl` 43, `cssom.idl` 4); the generator ignores them
  (`crates/webidl/src/model.rs`).
- `:defined` matches every element (`ElementState::DEFINED` is always set in
  `crates/style/src/element.rs`).
- The engine: a native constructor sees `new.target` (`NativeCall`); host
  constructors take the prototype of `new.target` with
  `Runtime::prototype_from_new_target` (GetPrototypeFromConstructor with the
  realm of `new.target`); `super(...)` in a derived class constructs its
  parent with `new.target` and binds `this` to the result, whatever object
  the parent returns (`Insn::SuperCall`); `Reflect.construct` passes
  `new.target`; a derived constructor checks its result (`DerivedReturn`).
  `Runtime::construct`, `is_constructor` and the runtime's
  `[[SetPrototypeOf]]` exist but are `pub(crate)`.
- The DOM: every primitive change goes to the journal and to the document's
  mutation sink (`swb_dom::MutationSink`, ADR 0028 section 3), which the
  mutation observer registry of the agent implements
  (`crates/web/src/mutation_registry.rs`, Rust data only, shared by an
  `Rc`). The glue of every native checks `Runtime::host_signal` after the
  body (`bindings/glue.rs`, `run`).
- The parser: html5ever's tree builder writes into the document through
  `swb_dom::parser::sink::Sink` (`TreeSink`, handle = `NodeId`). The web layer
  drives it one step at a time (`EngineHost::parse_step`, which returns at
  each `script` end tag; `document_load.rs`), runs scripts between the steps,
  and `document.write` feeds written text through `resume_written`
  (`document_write.rs`). The fragment parser parses into a temporary arena
  and copies the nodes into the target arena (`parser/fragment.rs`).

Sources: the HTML Standard (§4.13 "Custom elements": core concepts, the
`CustomElementRegistry` interface, upgrades, reactions, `[CEReactions]`;
§3.2.3 "HTML element constructors"; §13.2.6.1 "create an element for a
token", "insert an element at the adjusted insertion location"; §8.4
"dynamic markup insertion", the throw-on-dynamic-markup-insertion counter),
the DOM Standard (§4.2.3 insert, remove; §4.9 create an element, handle
attribute changes; clone a single node; adopt), Web IDL (callback functions,
`[CEReactions]`). Text of 2026-11-08. Measurements in Chromium 148 (below).
The session that wrote this ADR read no browser or engine source code; it
read swb's own engine code (`crates/js`) for section 2.

### What GitHub needs

Measured in Chromium's replay of `fixtures/js/github-swb` with an init script
that wraps the registry's methods, `createElement`, `innerHTML`, `cloneNode`,
`importNode`, `adoptNode`, `attachInternals`, `attachShadow` and the
callbacks of each definition before `define` reads them (`swbtools replay
github-swb --init-script FILE --steps FILE --record EXPR` with one step
group `{"wait": 2000}`; three runs, equal apart from the times). The init
script and the records were working files of the session and are not kept.

| Item | Chromium replay |
|---|---|
| `define` calls | 75: 74 succeed; one is a second `toggle-switch`, `NotSupportedError`, caught by catalyst's define helper (it tests `instanceof DOMException` and the name `NotSupportedError`) |
| When | 70 while `readyState` is `interactive` (the module scripts after the parse, before `DOMContentLoaded`); 5 after `load` (lazy chunks: `select-panel-experimental`, the second `toggle-switch`, `cookie-consent-link`, `ghcc-consent`, `react-partial`) |
| Options and statics | no `extends`; no `formAssociated`; no `disabledFeatures`; `observedAttributes` on 24 definitions, 74 names (`relative-time` 21, `sudo-credential-options` 9) |
| Prototype callbacks (of the 74 definitions) | `connectedCallback` 73, `disconnectedCallback` 51, `attributeChangedCallback` 50, `adoptedCallback` 0, `connectedMoveCallback` 0, form callbacks 0; `live-region` has none |
| Other API calls during the load | `get` 26,051; `upgrade` 8 (catalyst's `connectedCallback` upgrades its own element: no-ops); `whenDefined` 0 (4 call sites in later code); `getName` 0; `attachInternals` 0 |
| The 8 tags on the page | `tool-tip` 1, `turbo-frame` 1, `react-app` 1: upgraded at their `define` (interactive); `react-partial` 4, `cookie-consent-link` 2, `ghcc-consent` 1: upgraded at their `define` after `load`; `relative-time` 23: created by `document.createElement` after the define (25 synchronous constructions, 23 inserted); `clipboard-copy` 2: in template contents, cloned with `content.cloneNode(true)` and inserted (upgrade at the insertion) |
| Callbacks during the load | `relative-time` connected 23, attributeChanged 69; `tool-tip` connected 1, attributeChanged 4 (its attributes at the upgrade); `ghcc-consent` 1 and 3; `react-partial` connected 4; `react-app` 1; `turbo-frame` 1; `cookie-consent-link` 2; `clipboard-copy` 2. No disconnected or adopted callback |
| `attachShadow` | `relative-time` 25 (one per construction), `tool-tip` 1 (feature 5) |
| `HTMLElement` | Turbo replaces `window.HTMLElement` with `function () { return Reflect.construct(BuiltIn, [], this.constructor) }` when `customElements` exists (the "native shim"); classes defined after it extend the shim |
| `:defined` in the CSS | 2 rules: `themed-picture:defined` and `query-builder:not(:defined) .QueryBuilder-Input`; neither element is on the page, so the JS-off rendering does not change |
| Lazy definitions | element-registry (catalyst's lazy define) inserts `X:not(:defined){animation: ...}` rules into an adopted style sheet only with a feature flag that the page has off; Chromium takes the fallback (a `MutationObserver` and `requestAnimationFrame` that call `customElements.get` and `querySelector` for each of about 200 lazy tags: the 26,051 `get` calls) |

Consequences for the plan: on the first load the parser creates no element
whose name is defined (the definitions come from module scripts, which run
after the parse). GitHub needs upgrades at `define`, synchronous
construction in `createElement`, the reactions of DOM operations (insert,
attribute changes) and `[CEReactions]`; it does not need synchronous
construction in the parser. The plan puts the parser last (sub-feature 4c).

Other targets: BBC calls `customElements.whenDefined('green-video')` and its
video player checks `customElements`, `HTMLElement.prototype.attachShadow`
and `ResizeObserver`; Wikipedia's Vue template compiler calls
`customElements.get`. No other fixture has `:defined` in its CSS.

### Measurements

New probe file `tools/probes/web-custom-elements.json` (38 cases, 116
queries; the logging header of `web-module-graph.json` with `onerror`'s error
object, and a helper `mk()` that defines a class which logs its constructor
and callbacks). Every case has a control query. Chromium 148, three runs,
byte-identical. In the logs, `ctor:x-a#1:A:P:C` is a constructor with `A`
attributes, a parent (`P`) and connected (`C`) at the time; `attr:E:N:OLD:NEW`
an `attributeChangedCallback`.

| Question | Case | Chromium |
|---|---|---|
| Members | `api-surface` | `CustomElementRegistry.prototype`: `constructor, define, get, getName, initialize, upgrade, whenDefined`; `new CustomElementRegistry()` works (scoped registries); `document.customElementRegistry`, `Element.prototype.customElementRegistry`, `attachInternals`, `ElementInternals`, `moveBefore`, `CustomStateSet` exist. `window.customElements`: getter, no setter, enumerable, configurable. Lengths: `define` 2, `get`, `getName`, `whenDefined`, `upgrade` 1 |
| `HTMLElement` as a function and with `new` | `api-html-element-constructor` | `new HTMLElement()`, `Reflect.construct(HTMLElement, [], function(){})`, `new (class extends HTMLElement {})()` without a definition: `TypeError: Failed to construct 'HTMLElement': Illegal constructor`; `HTMLElement()`: `... Please use the 'new' operator, this DOM object constructor cannot be called as a function.`; a defined `class extends HTMLDivElement` without `extends`: `Failed to construct 'HTMLDivElement': Illegal constructor: autonomous custom elements must extend HTMLElement`; `define('x-btn', HTMLButtonElement)` succeeds, then `createElement('x-btn')` reports `Failed to construct 'HTMLButtonElement': Illegal constructor` and returns an `HTMLUnknownElement` |
| `define` errors | `define-errors` | name: `SyntaxError: Failed to execute 'define' on 'CustomElementRegistry': "foo" is not a valid custom element name` (also `Foo-bar`, `-foo`, `font-face`, `a-B`, `1-a`, `x-a b`; `x-é`, `a-`, `x-a!` are valid); not callable: `TypeError: ...: parameter 2 is not of type 'Function'.`; callable, not a constructor (arrow function, `Math.max`): `...: constructor argument is not a constructor`; `NotSupportedError: ...: the name "x-e1" has already been used with this registry`; `...: this constructor has already been used with this registry`; `TypeError: ...: constructor prototype is not an object`; `...: "connectedCallback" is not a function`; `observedAttributes = 5`: `...: The provided value cannot be converted to a sequence.`; a getter that throws: its error, nothing defined; `define` inside a getter that `define` reads: `NotSupportedError: ...: an element definition is already being processed`; `extends: 'x-y'`: `..."x-y" is a valid custom element name`; `extends: 'bogus'`: `..."bogus" is an HTMLUnknownElement`; `extends: 'p'` works (customized built-ins); a bound class: defined (spec: `TypeError`), `createElement` then fails with `Illegal constructor`; one argument: `2 arguments required, but only 1 present.` |
| Order of reads in `define` | `define-read-order` | `prototype`, then on the prototype `connectedCallback, disconnectedCallback, connectedMoveCallback, adoptedCallback, attributeChangedCallback`, then `observedAttributes` (only with an `attributeChangedCallback`), `disabledFeatures`, `formAssociated`, and with `formAssociated` true the four form callbacks and Chromium's own `toolFillCallback` |
| `get`, `getName` | `get-and-getname` | `get` of an undefined name, `X-G`, `div`: `undefined`; `getName(C)`: the name; of another function: `null`; `getName(5)`: `parameter 1 is not of type 'Function'.` |
| `whenDefined` | `when-defined` | the same promise for an undefined name; after `define` a new promise per call; it resolves with the constructor during `define`, after the upgrades: `ctor attr conn after-define`, then the microtasks in order `mt-before wd1 mt-after wd3`; an invalid name rejects with `SyntaxError: Failed to execute 'whenDefined' on 'CustomElementRegistry': "bad" is not a valid custom element name` |
| Upgrades at `define` | `upgrade-at-define` | the elements of the document in tree order, each with its constructor, `attributeChangedCallback` for each observed attribute in attribute order, then `connectedCallback`, before `define` returns; a detached element and template contents are not upgraded; `customElements.upgrade(detached)` upgrades it (no connected callback); `upgrade` of an element in template contents does nothing; `importNode` of the template contents upgrades the copy at once |
| Attributes at an upgrade | `upgrade-attributes` | one callback per observed attribute, in attribute order, also a namespaced one with the observed local name (`attr:x-a#1:a:null:ns:urn:x`) |
| A constructor that fails at an upgrade | `upgrade-constructor-failures` | the error is reported (`onerror`), the element is not `:defined`, keeps the prototype that `super()` gave it, gets no callbacks and is never upgraded again (insertion, `upgrade()`); other elements go on. No `super()`: `ReferenceError: Must call super constructor in derived class before accessing 'this' or returning from derived constructor`; another object returned: `TypeError: custom element constructors must call super() first and must not return a different object`; `super()` twice: `TypeError: Failed to construct 'HTMLElement': This instance is already constructed` |
| Upgrade inside a constructor | `upgrade-reentrant` | the HTML example: `ctor:a ctor:b conn:b conn:a`, each constructor once |
| `upgrade(root)` | `upgrade-root` | tree order over two definitions; `upgrade(5)`: `parameter 1 is not of type 'Node'.` |
| `createElement` | `create-element-sync` | the constructor runs inside the call (no attributes, no parent); `createElement('X-A')` too; `createElementNS(HTML, 'x-a')` too; `createElementNS(HTML, 'X-A')`: `HTMLUnknownElement`, `:defined`; SVG namespace: no construction, `:defined`; `new C()`: local name `x-a`; in a `createHTMLDocument` document: no construction, not `:defined` |
| A constructor that fails in `createElement` | `create-element-failures` | `createElement` does not throw: it reports the error and returns a new `HTMLUnknownElement` that is not `:defined`. Messages: `NotSupportedError: Failed to execute 'createElement' on 'Document': The result must not have attributes` (`children`, `a parent`, `must have the same localName`); `TypeError: ...: The result must implement HTMLElement interface` (`return {}`); the constructor's own error. `new C()` with the same constructor returns the element with its attribute |
| Parser, definition before the markup | `parser-sync` | `ctor:x-a:0:0:0` (no attributes, not inserted), then one `attributeChangedCallback` per attribute, `connectedCallback`, and a microtask queued in `connectedCallback` runs before the next element's constructor |
| `document.write` | `parser-sync-document-write` | the constructor runs inside `write`; its microtask runs after the script |
| Dynamic markup in a parser-created constructor | `parser-sync-dynamic-markup` | `InvalidStateError: Failed to execute 'write' on 'Document': Custom Element constructor should not use write().` (also `open()`, `close()`); in a constructor of an upgrade, `write` works |
| A constructor that fails in the parser | `parser-sync-failures` | the parser inserts a new `HTMLUnknownElement` with the token's attributes and later children; the reports have the document URL and 0:0 and no "Failed to execute" prefix (`NotSupportedError: The result must not have attributes`, `... a parent`, `... the same localName`); an element that the constructor inserted elsewhere stays there; a constructor that makes another instance before `super()` gives a custom element (both constructors run) |
| Fragment parsing | `fragment-parsing` | `innerHTML`, `insertAdjacentHTML`, `outerHTML` upgrade the new elements inside the call, also when the context element is detached (no connected callback then); `outerHTML`: the new element's upgrade and connected callback come before the old element's `disconnectedCallback`; `template.innerHTML` and `DOMParser`: no upgrade; `adoptNode` of a `DOMParser` element and an insertion: upgrade at the insertion |
| `cloneNode`, `importNode` | `clone-and-import` | `cloneNode(true)` of a custom element upgrades the copies inside the call (detached); `template.content.cloneNode(true)`: no upgrade until the insertion; `importNode`: upgrade inside the call |
| Subtrees | `reactions-subtree` | connected and disconnected callbacks in tree order, root first; `replaceChildren()` and `textContent = ''` disconnect in tree order |
| Grouping in the element queue | `reactions-queue-order`, `reactions-append-several` | `body.append(y, x)` with `x` connected: `disc:x conn:x conn:y` (all reactions of an element run when the element is first reached); `replaceChildren(z, y)`: `disc:z conn:z disc:y conn:y disc:x` |
| Nested reactions | `reactions-nested`, `constructor-defines-another` | a callback's own mutations run their reactions inside the callback (`conn:x conn:y conn-end:x`); a constructor that defines another element upgrades that element's instances at once |
| Attribute operations | `reactions-attributes` | a callback for `setAttribute` also with the same value (`a:1:1`), none for an unobserved name or a missing attribute, `toggleAttribute` (`null` to `""`), the namespaced attributes, `id`, `className`, `classList`, `dataset`, `style` (`color: red;`), `Attr.value`, `setAttributeNode`, `setAttribute('A')` in an HTML document (`a`) |
| Adoption | `reactions-adopted` | `adoptNode` of a connected subtree: per element `disc` then `adopt(old, new)`; an insertion into another document: `disc adopt conn` per element; a document of `createHTMLDocument` counts as connected for the callbacks |
| A callback that throws | `reactions-callback-throws` | reported (`onerror`), the next callbacks run, the element stays `:defined` |
| Depth | `reactions-depth-limit`, `reactions-recursion-count`, `reactions-reinsert-loop` | at most 43 nested reaction invocations: the 44th nested `connectedCallback`, `attributeChangedCallback` or constructor does not run and is never run later, no error is reported, a `createElement` at that depth returns a failed `HTMLUnknownElement`; independent of the JavaScript stack (100 extra frames per level: still 43). A callback that re-inserts its element in a loop runs 43 times |
| 10,000 upgrades at one `define` | `upgrade-many` | all upgraded inside the call |
| `:defined` | `defined-pseudo-class`, `defined-js-off` | not defined: a valid custom element name in the HTML namespace before its upgrade, also with JavaScript off; defined: `div`, `foo`, `font-face`, `annotation-xml`, an SVG element named `x-a`; after `define` the style follows |
| Patterns of the engine | `shim-reflect-construct`, `derived-classes` | Turbo's shim works (upgrade, `createElement`, `new`, `instanceof` of the shim and the built-in); a subclass of a defined class: the callbacks and `observedAttributes` are inherited, `Reflect.construct(A, [], B)` makes a `B` element |
| GitHub's order | `define-in-module-before-dcl` | a module script that defines upgrades the parsed elements during its run, before `DOMContentLoaded` |

## Decision

### 1. Element state and `:defined`

Each element gets the custom element state of the DOM Standard (`undefined`,
`failed`, `uncustomized`, `precustomized`, `custom`) and its definition, in
`swb_dom::ElementData`: a `u8` state and a `u32` definition number (0 = none;
the number indexes the agent's definition table, section 3). Both fit in the
padding after `script_already_started`, so `ElementData` keeps its size.

- **Creation.** Every path that creates an element (the parser's sink, the
  fragment parser's copy, `create_node_in`, clones) gives it `undefined` if it
  is in the HTML namespace and its local name is a valid custom element name,
  else `uncustomized`. The check moves to `swb_dom` and follows the current
  definition (a valid element local name that starts with an ASCII lower
  alpha, contains `-` and no ASCII upper alpha, and is not one of the eight
  reserved names): Chromium accepts `x-a!` (measured), which the `PCENChar`
  production rejects. The test for `-` first keeps the parser's cost to one
  byte search per element name (names are atoms; the result can be cached
  per atom).
- **`:defined`** matches an element whose state is `uncustomized` or
  `custom` (HTML "defined"). `interaction_state` in `swb_style` sets
  `ElementState::DEFINED` from the state. With JavaScript off, every element
  with a custom element name stays `undefined`, as in Chromium (measured,
  `defined-js-off`).
- **Invalidation.** A change of whether a connected element is defined
  sets a flag of the document that the mutation sink does not see (no
  mutation record, no journal entry). The engine's drain invalidates the
  styles when it takes the flag (every selector may depend on it), so
  `x-a:not(:defined) .child` updates. A detached element needs no
  invalidation.

JS-off effect: `:defined` and `:not(:defined)` start to differ for custom
element names. No fixture uses them on an element that it has (GitHub's two
rules name elements that the page does not have), so no JS-off score
changes; the sub-feature checks it with `just snapshot`.

### 2. The engine

A class that extends `HTMLElement` needs nothing new from the interpreter.
Checked in swb's code and measured (`derived-classes`,
`shim-reflect-construct`, the constructor failure cases):

- `super()` in a derived constructor calls `[[Construct]]` of the parent
  with the frame's `new.target`. For a native parent (an interface object)
  the native gets `new.target` and its own function object as the callee
  (the "active function object" of HTML's steps). Whatever object it
  returns becomes `this` (`Insn::SuperCall`); a second `super()` constructs
  again and then throws the `ReferenceError` of a bound `this`, as ECMA-262
  says (HTML's "already constructed" check throws first; measured).
- The prototype: `Runtime::prototype_from_new_target` is
  GetPrototypeFromConstructor with the realm of `new.target`; HTML's
  [HTMLConstructor] steps 6 and 7 need exactly that.
- `Reflect.construct(HTMLElement, [], C)` (Turbo's shim) is a deferred
  `[[Construct]]` with an explicit `new.target`; a plain function as the
  parent (the shim) gets an ordinary `this` and returns another object,
  which the derived class then takes (return override, §10.2.2).
- A derived class of a derived class passes `new.target` down the chain.
  Static members (`observedAttributes`) are inherited through the
  constructor's prototype chain; `Get` finds them.
- A constructor that returns a non-object primitive: the engine's
  `Derived constructors may only return object or undefined` (V8's text).

What the host needs and does not have (all in `crates/js`, small):

1. `Runtime::construct(callee, args) -> VmResult<Value>` public (it exists as
   `pub(crate)`): the upgrade and "create an element" call `Construct(C)`.
2. `Runtime::is_constructor(value)` public: `define` step 1.
3. `Runtime::set_prototype_of(object, proto) -> VmResult<bool>` public: the
   ordinary `[[SetPrototypeOf]]` with the cycle check and the charge, for
   the wrapper of an element at an upgrade (HTML [HTMLConstructor] step
   "Perform ? element.[[SetPrototypeOf]](prototype)"). Wrappers are host
   objects of classes without hooks; an object without own properties moves
   to the root shape of the new prototype (no dictionary mode).
4. A second host flag (`Runtime::host_flags() -> u8` with bit 0 the existing
   "several documents" flag and bit 1 "custom element definitions exist"),
   one load in the fast path of `[CEReactions]` (section 6).

Rejected: a hook in the interpreter for `super()` into `HTMLElement`
(HTML's steps run in the native constructor; the engine needs no knowledge
of custom elements); an engine-side construction stack (it is host state,
keyed by definitions that the engine does not know).

### 3. The registry and the definitions

- **Definitions** belong to the agent (one runtime, ADR 0031 section 5): an
  element keeps its definition when it moves to another document of the
  runtime. `WebState` gets a table of definitions; the number in
  `ElementData` indexes it. A definition has the name, the local name, the
  constructor, the callbacks (`connected`, `disconnected`, `adopted`,
  `attributeChanged`, `connectedMove`; the form callbacks are read but not
  kept, section 9), the observed attributes, `formAssociated`, the disable
  flags, the construction stack (section 4) and the realm of its registry.
  The JavaScript values (constructor, callbacks) are in `WebState`, traced
  by `HostState::trace`; the Rust part (local name, observed attribute set,
  a bit mask of the callbacks that exist) is also in the agent's reaction
  state (section 5), which the document sinks share by `Rc`, so that the
  sink can decide without the runtime whether a change enqueues a reaction.
  Definitions are never removed: a registry lives as long as its window,
  and the budget of section 10 bounds them.
- **Registries** belong to a window: `DocState` gets the registry of its
  `Window`: the `CustomElementRegistry` object (made at the first read of
  `window.customElements`; `[SameObject]`), a map name → definition, a map
  constructor → definition (`Gc<Object>` hashes by slot and generation; the
  definition keeps the constructor alive), the flag "element definition is
  running", and the when-defined map name → promise (traced). Each document
  also gets the set of defined local names (`swb_dom::Document`, for the
  parser's sink and the creation paths, which have no runtime).
- **Which registry.** HTML's newest text gives each element a registry; for
  the global registry this is the node document's window's registry.
  swb looks up the registry of the element's node document: a document with
  a `Window` has one; `createHTMLDocument`, `DOMParser` and template contents
  documents have none (measured: no upgrade there). Scoped registries are
  out (section 9).
- **`define`** follows HTML's steps and Chromium's messages and order of
  reads (table above): `IsConstructor`, the name, the existing name and
  constructor, `extends` (section 9), the running flag, then `prototype`,
  the five callbacks (`connectedMoveCallback` included), `observedAttributes`
  (only with an `attributeChangedCallback`; `sequence<DOMString>` through the
  iterator, as the generated conversions do), `disabledFeatures`,
  `formAssociated` and, if it is true, the four form callbacks. A callback
  that is not `undefined` must be callable (`"connectedCallback" is not a
  function`). Then the definition is appended, the agent's flag is set (on
  the first definition), the local name joins the document's set, the
  upgrade candidates of the document are enqueued (section 4), and the
  when-defined promise resolves with the constructor. `define` has
  `[CEReactions]`, so the upgrades run before it returns (measured).
- **`get`, `getName`, `whenDefined`, `upgrade`** follow HTML. `whenDefined`
  rejects an invalid name with the measured `SyntaxError`; it returns the
  stored promise for an undefined name and a new resolved promise for a
  defined one. `upgrade(root)` tries to upgrade the inclusive descendants of
  `root` in tree order (shadow trees join with feature 5).
- **IDL.** `CustomElementRegistry` with `define`, `get`, `getName`,
  `whenDefined`, `upgrade`; `callback CustomElementConstructor = HTMLElement
  ()`; `dictionary ElementDefinitionOptions { DOMString extends; }`;
  `partial interface Window { readonly attribute CustomElementRegistry
  customElements; }`. No constructor, no `initialize`, no
  `customElementRegistry` attributes (section 9).

### 4. Constructors, "create an element" and upgrades

- **[HTMLConstructor]** (HTML §3.2.3) for every element interface: the
  generator writes a constructor that calls one hand-written function with
  the interface's class. It runs HTML's steps: `new.target` equal to the
  callee, or no definition with `new.target` as its constructor in the
  current realm's registry: `Illegal constructor`; an autonomous definition
  whose callee is not `HTMLElement`: `Illegal constructor: autonomous custom
  elements must extend HTMLElement` (measured). Then the prototype from
  `new.target`, and:
  - an empty construction stack: a new element of the current window's
    document with the definition's local name, state `custom`, the
    definition, and a wrapper with that prototype (`wrap_node_with_proto`);
  - otherwise the element at the top of the stack: an "already constructed"
    marker there throws `Failed to construct 'HTMLElement': This instance is
    already constructed`; else the wrapper gets the prototype (made with it
    if the element has no wrapper yet, else `set_prototype_of`), the entry
    becomes the marker, and the element is returned.
- **The construction stack** of a definition is host data: a `Vec` of
  `(DocKey, NodeId)` entries or the marker. Its depth is bounded by the
  nesting limit (section 5).
- **"Create an element"** (DOM §4.9) is one function in `crates/web`, used by
  `createElement`, `createElementNS`, the parser (section 8), clones and the
  fragment parser's copy:
  - definition found and the synchronous flag set (`createElement`,
    `createElementNS`, the parser outside fragments): `Construct(C)`, then
    the checks of the result (implements `HTMLElement`, no attributes, no
    children, no parent, the same node document, the same local name);
    a failure is reported (not thrown) and the result is a new
    `HTMLUnknownElement` in state `failed`. Messages as measured, with the
    prefix `Failed to execute 'createElement' on 'Document': ` in
    `createElement` and none in the parser. The report uses the definition's
    realm (`errors::report`; a value thrown by the constructor is reported as
    it is);
  - definition found, flag not set (clones, `importNode`, the fragment
    parser): a new element in state `undefined` and an upgrade reaction;
  - no definition: the state of section 1.
- **Upgrade** (HTML §4.13.5): the state check (`undefined` or
  `uncustomized`), the definition, state `failed`, an
  `attributeChangedCallback` reaction for each observed attribute in
  attribute order, a `connectedCallback` reaction if the element is
  connected, push the element on the construction stack, state
  `precustomized`, `Construct(C)`, `SameValue` with the element or the
  measured `TypeError`, pop the stack; on an error the definition goes, the
  element's reaction queue is emptied, and the caller reports the error (the
  state stays `failed` or `precustomized`, the prototype stays what `super()`
  set: measured); else state `custom`. The journal entry of section 1
  follows each state change of a connected element.
- **Upgrade candidates at `define`**: the elements of the window's document in
  tree order with the HTML namespace and the local name (shadow trees with
  feature 5). The walk costs the size of the document per `define`; GitHub
  has 74 definitions and 1,732 elements. A cheap filter avoids most walks:
  each arena keeps the set of custom element names that it ever created
  (`swb_dom::Document`, filled at element creation); a name outside the set
  needs no walk (70 of GitHub's 74 names). The walk charges the time
  countdown per node (as the mutation registry's work does).

### 5. Reactions

The agent has one reaction state (`crates/web/src/custom_elements/reactions.rs`),
shared by `Rc<RefCell<...>>` with the document sinks (as the mutation
registry is), Rust data only:

- **The element reaction queues**: a map from the element (`Place`: document
  key and `NodeId`, as the mutation registry names nodes) to a `VecDeque` of
  reactions. A reaction is `Upgrade(definition)` or `Callback(kind, args)`;
  the arguments are Rust values (the attribute's local name, namespace, old
  and new value; the old and new document keys). The callback functions are
  looked up in the definition when the reaction runs (definitions do not
  change, so this equals HTML's stored callback).
- **The reactions stack** as a flat `Vec<Place>` of queued elements and a
  `Vec<usize>` of marks: pushing an element queue records the length,
  popping takes the suffix. The current element queue is the suffix after
  the last mark. A nested scope always pops before its parent continues, so
  the suffix is exactly HTML's top queue. Push and pop with nothing queued
  cost a `Vec` push and a comparison.
- **The backup element queue** (`Vec<Place>` and the "processing" flag): an
  enqueue with an empty stack goes there and queues one microtask
  (`queueMicrotask`'s job kind) that invokes it. Mutations outside
  `[CEReactions]`: the engine's own changes (form state, user editing) and
  the parser's insertions between pauses (section 8 handles the parser's
  own).
- **Invoke** (HTML "invoke custom element reactions"): for each element of
  the queue, take its reactions one at a time until its queue is empty
  (reactions that an upgrade adds run in the same loop: `ctor attr conn`).
  An upgrade reaction runs section 4's upgrade and reports its error; a
  callback reaction calls the function with the element's wrapper as
  `this` and the arguments (`adoptedCallback` gets the two documents'
  objects) and reports an error (`errors::report`, the callback's realm).
  After each call `event_loop::after_listener` runs HTML "clean up after
  running script": a microtask checkpoint when no script is on the stack
  (measured: the parser's case runs the microtask of a `connectedCallback`
  before the next constructor). A termination stops the invocation and goes
  up.
- **Depth limit (Chromium's, measured)**: a counter of nested invocations
  (callbacks, upgrades, and the synchronous constructions of section 4).
  At 43, a further callback or upgrade reaction is dropped without a
  report, and a synchronous construction gives a failed
  `HTMLUnknownElement` without a report. This matches Chromium in the three
  measured shapes and bounds the Rust stack: each level is one re-entry of
  the interpreter (ADR 0026 section 9), so 43 levels stay far from the
  recursion budget.
- **Element queue entries for elements that move** to another arena (frames,
  ADR 0031 "transplant"): the transplant re-keys the element's reaction
  queue and its entries in the stack and backup queue, as it re-points
  wrappers.

### 6. `[CEReactions]` in the generated bindings

The generator honors `[CEReactions]` on operations, attribute setters, and
the setters and deleters of legacy platform objects (`DOMStringMap`). It
wraps only the call of the hand-written member, after the argument
conversions (Web IDL runs the conversions before the method steps, so a
`toString` that defines an element cannot see a half-pushed queue):

```rust
let r = b::ce::scope(rt, |rt| <H as ElementImpl>::set_attribute(&mut b::Cx::new(rt, call, CLASS), this, a0, a1));
```

`b::ce::scope` is `#[inline(always)]`: if bit 1 of `Runtime::host_flags` is
clear (no definition in the agent), it calls the body and returns; else a
cold function pushes a mark, calls the body, pops, invokes the queue if it
is not empty, and returns the body's result (an exception of the body is
returned after the reactions ran, as HTML says). Hand-written natives that
mutate the DOM outside the generated glue (`document.write` through the
parser, the `[SwbCustom]` members, the engine's paths into the bindings)
call the same function.

Why the fast path is safe: without a definition no element is custom and no
upgrade can be enqueued, and a body that runs no script cannot make a
definition. Some bodies run script and are entered with the flag clear: the
insertion of an inline `<script>` by `append`, `appendChild` or `innerHTML`
runs the script inside the call, and it can make the agent's first
definition. The reactions that the rest of that operation enqueues (4b) then
find an empty reactions stack and go to the backup queue. So the fast path
tests the flag again after the body: if it was clear at the entry and is set
after the body, a cold function invokes the backup element queue before the
scope returns. The queue was empty at the entry (nothing could be enqueued
without a definition), so its content comes from this body, which is what
HTML's element queue of the scope would hold. Other bodies that run script
(`define` itself, synchronous construction) are entered with the flag
already set, or set it themselves before they enqueue (`define` pushes its
own queue). A reaction enqueued with an empty stack and no scope still runs,
from the backup queue.

`createElement` and `createElementNS` have no scope: "create an element"
with the synchronous custom elements flag enqueues no reaction of its own
(the calls inside the constructor have their scopes), so the scope would
push and pop an empty queue on every call (the IDL comment; 4a
implementation notes).

Rejected: a push and pop in `glue::run` for every native (most natives do
not mutate the DOM; this costs every call); reading the definition count
from `WebState` (a type check of the host data per call, ADR 0031 feature
12a).

### 7. Which DOM operations enqueue reactions

The DOM's change functions already report each primitive change to the
document's sink (ADR 0028 section 3). The sink of a document becomes a small
dispatcher: the mutation observer registry and the reaction state, each
called when it is active. The reaction state acts only while the agent has
a definition, and reads the document after the change:

| Operation | Reaction | Where |
|---|---|---|
| Insertion (`appendChild`, `insertBefore`, `append`, `replaceChildren`, `textContent`, `innerHTML`'s insertion, the parser's insertions) | for each inclusive descendant of each added node in tree order, if it is connected: `connectedCallback` if `custom`, else try to upgrade (a definition in its node document's registry) | sink, `Change::Children` with added nodes |
| Removal | if the parent was connected: `disconnectedCallback` for each `custom` inclusive descendant of each removed node in tree order | sink, `Change::Children` with removed nodes (handled before the added ones of the same change: HTML removes first) |
| Attribute set, change, removal, replacement (`setAttribute*`, `removeAttribute*`, `toggleAttribute`, `Attr.value`, `setAttributeNode*`, `className`, `classList`, `dataset`, `style`, reflected IDL attributes, the parser's `add_attrs_if_missing`) | `attributeChangedCallback(localName, old, new, namespace)` for a `custom` element when the local name is observed; also for an unchanged value (measured) | sink, `Change::Attribute` (the new value is read from the document) |
| Adoption (`adoptNode`, an insertion from another document of the arena, a transplant to another arena) | `adoptedCallback(oldDocument, newDocument)` for each `custom` inclusive descendant, after the removal's callbacks | a new report `MutationSink::adopted(doc, node, old_document)` from `swb_dom::adopt` and the transplant |
| `createElement`, `createElementNS` | synchronous construction | "create an element", section 4 |
| `cloneNode`, `importNode` | an upgrade reaction for each copy whose name is defined in the copy's document | clone code in `crates/web` after `swb_dom::clone_node` returns the copies |
| `innerHTML`, `outerHTML`, `insertAdjacentHTML`, `DOMParser` | the fragment parser's copy into the target arena: an upgrade reaction per element with a defined name in tree order, before the insertion (measured order of `outerHTML`); none when the target document has no registry | `crates/web/src/dom/markup.rs` after `parse_fragment` |
| `define`, `upgrade()` | upgrade reactions | section 3 |
| The main parser, `document.write` | synchronous construction, then the insertion | section 8 |
| `moveBefore` | (swb has no `moveBefore`; `connectedMoveCallback` is read at `define` and never called) | |

Cost: the walk of an inserted subtree visits each node once and tests a
byte of the element; it runs only while the agent has definitions, and
only for subtrees that the arena's custom name set (section 4) says may
hold a custom element name. React builds a subtree detached and inserts it
once, so the walks are linear in the inserted nodes. The sink counts its
work for the time limit (as `Registry::take_overdue`).

### 8. The parser

**Today.** The web layer calls `EngineHost::parse_step`, which runs
html5ever until a `script` end tag (`ParseStep::Script`) or the end, then
processes the journal; scripts run between steps; `document.write` runs
`resume_written` on the written text inside the script's call. The tree
builder calls the sink's `create_element` and, in the same token, the
insertion (`append`, `append_before_sibling`, `append_based_on_parent_node`);
the sink cannot run script (it holds the document, and the runtime is
borrowed by the caller).

**Synchronous construction** (HTML "create an element for a token" with
"will execute script"):

1. The sink's `create_element`, for an HTML element whose local name is in
   the document's set of defined names (section 3) and a parser that is not
   the fragment parser, creates a placeholder element P with the name and no
   attributes, keeps the token's attributes and marks P pending; the
   following insertion call for P is recorded, not done.
2. A token sink that wraps the tree builder (the parser's
   `Tokenizer<Wrapper<TreeBuilder<...>>>`) forwards each token and, when the
   sink has a pending element, ends the token with
   `TokenSinkResult::Script(P)`, so the tokenizer returns to `resume` after
   that token. `resume` returns `ParseStep::CustomElement(P)` (and
   `resume_written` `WrittenStep::CustomElement(P)`). (The wrapper must keep
   the tokenizer's state as it is after the token; a test with a custom
   element before `<textarea>`, `<script>`, `<plaintext>` and in foreign
   content checks this, since swb does not read html5ever's source.)
3. The web layer runs HTML's steps: increment the document's
   throw-on-dynamic-markup-insertion counter; a microtask checkpoint if no
   script is on the stack (a parser task; not inside `document.write`);
   push an element queue; "create an element" with the synchronous flag
   (section 4), which gives a new element R or the failed fallback; append
   the token's attributes to R through the attribute funnel (so
   `attributeChangedCallback` reactions and mutation records follow);
   pop and invoke the queue; decrement the counter.
4. `HtmlParser::finish_custom_element(&mut doc, P, R)`: the sink maps P to R
   (an alias table; every sink method resolves its handles through it, with
   a fast path while the table is empty) and performs the recorded
   insertion with R, inside a pushed element queue whose reactions
   (`connectedCallback`) the web layer invokes; then the parse continues.

The alias keeps html5ever's handle (P stays in its stack of open elements)
while the element in the tree is R, so every measured case of
`parser-sync-failures` comes out as in Chromium: the failed fallback is a
new element, an element that the constructor inserted elsewhere stays
there, and a constructor that makes another instance before `super()`
works. P stays an empty detached element in the arena (one per synchronous
construction).

**Reactions of other parser changes.** A parser insertion can also enqueue
reactions for elements that are already custom (the adoption agency moving a
custom element). HTML pushes an element queue around each insertion. The
wrapper of step 2 also ends a token after which the agent's reaction state
has queued elements (one `Cell<bool>` read per token, set by the sink), and
the web layer invokes them at that pause, so they run before the next token
as in HTML. While no definition exists the cell is never set.

**The counter.** `DocState` gets the throw-on-dynamic-markup-insertion
counter; `document.write`, `writeln`, `open` and `close` throw
`InvalidStateError` with Chromium's text (`Failed to execute 'write' on
'Document': Custom Element constructor should not use write().`) while it is
above 0. A constructor of an upgrade or of `createElement` does not raise it
(measured: `write` works there).

**Fragment parsing** (`innerHTML` and the others) does not construct
synchronously: its parser has no runtime (a temporary arena), and HTML
creates the elements with an upgrade reaction. The copy into the target
arena enqueues the upgrades (section 7).

Rejected: running the constructor before the tree builder sees the token
(the wrapper would need the insertion mode to know whether the token
creates an HTML element: `<select>`, foreign content, ignored tokens); an
upgrade instead of a construction (the constructor would see the
attributes and the parent; measured: it sees neither); swapping the arena
slots of P and R (every side table keyed by `NodeId` would have to move).

### 9. Scope, departures and the API around it

- **Customized built-in elements** (`extends`, `is`): out of scope here;
  done later (M26 step 5, "Amendment: M26 step 5" below).
- **Scoped registries** (`new CustomElementRegistry()`, `initialize`,
  `customElementRegistry`, the `customElementRegistry` option of
  `createElement` and `attachShadow`): out of scope; the constructor is
  absent (`Illegal constructor`), so pages that test for them take their
  fallback. GitHub uses none.
- **`ElementInternals` and `attachInternals`, `formAssociated`,
  `disabledFeatures`, `CustomStateSet` (`:state()`)**: GitHub uses none of
  them (measured: 0 calls, no static). `define` reads `disabledFeatures` and
  `formAssociated` and the form callbacks in Chromium's order. Done later
  (M26 step 5, "Amendment: M26 step 5" below). The
  disable-shadow flag is checked at an upgrade with feature 5's
  `attachShadow`.
- **`connectedMoveCallback`**: read at `define`, never called (swb has no
  `moveBefore`).
- **A bound function as the constructor**: Chromium defines it (measured);
  swb follows HTML (`constructor prototype is not an object`). Both fail
  to construct it later.
- **Chromium's `toolFillCallback`** read: not done.
- **Wrappers**: no change for elements without definitions; an upgraded
  element whose wrapper had own properties goes to dictionary mode at
  `set_prototype_of` (rare: expandos before the upgrade).

### 10. Budgets

| Resource | Limit | Result |
|---|---|---|
| Nested reaction invocations and synchronous constructions | 43 (Chromium, measured) | the reaction is dropped, the construction gives a failed `HTMLUnknownElement`; no report (as Chromium) |
| Definitions per agent | 65,536 (Chromium: none) | `define` throws `NotSupportedError` (`swb: too many custom element definitions`), one warning |
| Observed attribute names, all definitions | 1,048,576 names or 16 MiB of name text | as above |
| Names of definitions, all definitions of an agent | 16 MiB of name text (the heap limit does not count these Rust copies) | `define` throws `NotSupportedError`, one warning |
| Pending when-defined promises per registry | 65,536 names or 16 MiB of name text | a new promise that is not stored (it never resolves), one warning |
| Queued reactions (element queue entries and reactions) | 4,194,304 entries or 128 MiB of argument text per agent (with the frames' runtimes, as the mutation records' budget) | later reactions are dropped, one warning |
| Construction stack | bounded by the nesting limit | |
| Work of `define`'s walk and the sink's walks | the task's time limit (5 s), charged per node | termination |
| Synchronous constructions in one parse step | the task's time limit | termination; the parse goes on without scripts after three (ADR 0028 section 7) |

Hostile cases (`tools/swbtools/hostile_cases/custom_elements.py`, all with
JavaScript on): `ce-connected-recursion` (each `connectedCallback` appends
a new instance: stops at depth 43), `ce-upgrade-100000` (100,000 elements
upgraded at one `define`), `ce-reinsert-loop` (a callback re-inserts its
element: 43 runs), `ce-observed-attributes-100000` (one definition with
100,000 observed names, then 100,000 attribute writes), `ce-define-chain`
(each constructor defines the next name, 10,000 names),
`ce-define-100000-names` (the definition budget), `ce-when-defined-1000000`,
`ce-attribute-flood` (one `innerHTML` of 10,000 custom elements with 100
observed attributes of 10 KB: the reaction byte budget),
`ce-disconnect-100000` (`textContent = ''` over 100,000 connected custom
elements), `ce-parser-100000` (100,000 defined elements in markup after
the definition: 100,000 pauses), `ce-write-in-constructor` (a constructor
that calls `document.write` and `open` in a loop: the counter),
`ce-long-names` (100 `define` and 100 `whenDefined` calls with names of
1 MiB: the byte budgets).

### 11. Performance

The cost when no page defines an element must stay near zero (Ars
Technica, BBC, Craigslist with JavaScript on; their scripts mutate the DOM
often). The added work per `[CEReactions]` call is one load and one branch;
per primitive DOM change none (the sink is installed only while an observer
or a definition exists); per created element the custom name test of
section 1.

Measured as in ADR 0031 feature 12a (`docs/performance.md`, "WindowProxy and
the split of the binding state"), base against each sub-feature, release
build:

- Bindings under callgrind (`swb --headless --js`, 20,000 iterations against
  an empty page, instructions per iteration): `e.setAttribute('a', i)`,
  `e.id = i`, `t.appendChild(n)` with `n.remove()`, `e.textContent = 'x'`,
  `e.innerHTML = '<b></b>'`, `document.createElement('div')`,
  `e.classList.add('c')`. Budget: +1 % without a definition. With one
  definition of a name that the page does not use: +5 % (the marks and the
  sink's walk), reported, not a gate.
- The pages: Ars Technica, BBC, Craigslist posting with `--bench 3` under
  callgrind, total instructions. Budget: +0.3 %.
- GitHub: the load time and the callback counts go to feature 8's budget
  (1.56 s).

### 12. Tests

- Probe cases: `tools/probes/web-custom-elements.json` runs in Rust against
  Chromium's values, as the module cases do (`probe_net`, a generated
  `crates/engine/tests/probe_net/custom_elements.rs`, one table of Chromium
  values; departures as rows with reasons). Most cases need no network, so
  they can also run in `crates/web/tests` with the test document.
- Unit tests: the name check (Chromium's valid and invalid names), the
  reaction stack with marks, the grouping of the element queue, the budget
  counters, the parser's alias table and recorded insertions
  (`crates/dom/src/parser/tests.rs`: the tree after each pause equals the
  tree without definitions), the tokenizer state after a pause.
- WPT-like tests written for swb (the WPT `custom-elements` directory is
  not in the repository; the cases above follow its topics): the reaction
  order of each row of section 7's table, upgrades at `define` and at
  insertion, constructor failures, `whenDefined` timing.
- Integration: a test with the local `github-swb` fixture (skipped when it
  is absent) that checks that 74 definitions succeed, the 10 upgrades
  happen, and the callback counts of the table "What GitHub needs" match
  (with JavaScript on; the shadow roots of `relative-time` and `tool-tip`
  come with feature 5, so the test counts calls, not shadow content).
- JS off: `just snapshot` before and after sub-feature 4a (no change
  expected: section 1).

### The plan of sub-features

Three sessions. Each ends with a review and a commit (M10 rules). GitHub's
elements are upgraded and their callbacks run after 4b; 4c completes the
scope (GitHub's first load does not need it). Order (orchestrator's
decision, Consequences): 4a, 4b, then features 5 to 8, then 4c.

**4a. Definitions, constructors and upgrades** (`implementer-hard`).
Scope: sections 1 to 6 and 10 without the mutation enqueue points: the
element state and `:defined` (JS on and off) with the state journal entry;
the engine API (section 2); the registry and definitions with all of
`define`'s checks, reads and messages, `get`, `getName`, `whenDefined`,
`upgrade(root)`; [HTMLConstructor] for all element interfaces and the
`HTMLElement` constructor with the construction stack; "create an element"
with the synchronous flag for `createElement` and `createElementNS`
(failure fallback, messages); the upgrade algorithm; the reaction state
(element queues with marks, backup queue and its microtask, invoke with
reports and the microtask checkpoint, the depth limit, the budgets);
`[CEReactions]` in the generator with the fast path; the upgrade
candidates at `define` with the arena's name set. The reactions that an
upgrade enqueues itself (attributes, connected) run in 4a.
Files: `crates/js/src/vm/call.rs`, `vm/convert.rs`, `vm/internal.rs`,
`host/mod.rs` (public API, flags); `crates/dom/src/tree.rs` (state,
definition, name set), `journal.rs` (`Change::State`), `mutation.rs`
(creation states); `crates/style/src/element.rs`; `crates/webidl/src/
model.rs`, `emit/iface.rs` (`[CEReactions]`, [HTMLConstructor]);
`crates/web/idl/html.idl` (the registry, `Window.customElements`); new
`crates/web/src/custom_elements/` (`mod.rs` registry and `define`,
`constructor.rs`, `create.rs`, `upgrade.rs`, `reactions.rs`, `names.rs`);
`state.rs` (tables, trace), `dom/document.rs` (createElement),
`html/classes.rs` (the name check moves to `swb_dom`); the generated
bindings (`just bindings`); `crates/engine/src/document/changes.rs` (the
state entry's invalidation).
Tests: the probe cases `api-*`, `define-*`, `get-and-getname`,
`when-defined`, `upgrade-*` (without the `importNode` row),
`create-element-*`, `constructor-defines-another`, `defined-*`,
`shim-reflect-construct`, `derived-classes`, `define-in-module-before-dcl`,
`reactions-depth-limit` (the constructor and attribute rows);
unit tests; hostile cases `ce-upgrade-100000`, `ce-define-chain`,
`ce-define-100000-names`, `ce-observed-attributes-100000`,
`ce-when-defined-1000000`; the binding rows of section 11.
Exit: the cases match Chromium (departures listed); GitHub's 74 definitions
succeed and its 3 upgrades at `interactive` and 7 after `load` happen (by
`--eval` counts); the targets keep their scores with JavaScript on and off
(BBC and Wikipedia now see `customElements`); JS-off snapshot unchanged;
`just check`.
Risk: high (new machinery in four crates; the generator change touches
every `[CEReactions]` member; the fast path must not cost the targets).

**4b. Reactions of DOM operations** (`implementer`).
Scope: section 7: the sink dispatcher and the reaction state's sink part
(insertion with try-upgrade, removal, attributes through every funnel,
adoption with the new sink report, also across arenas), the reactions of
clones, `importNode` and the fragment parser's copy, the grouping order,
the re-keying at a transplant, the sink's work count, the subtree filter;
the performance measurement of section 11.
Files: `crates/dom/src/journal.rs` (`MutationSink::adopted`), `mutation.rs`,
`algorithms.rs` (clone), `transplant.rs`; `crates/web/src/
mutation_registry.rs` (the dispatcher), `custom_elements/reactions.rs`,
`dom/markup.rs`, `dom/mod.rs` (clone), `dom/document.rs` (`importNode`,
`adoptNode`), `state/moved.rs`; `docs/performance.md`.
Tests: the probe cases `reactions-*`, `fragment-parsing`,
`clone-and-import`, the `importNode` row of `upgrade-at-define`; hostile
cases `ce-connected-recursion`, `ce-reinsert-loop`, `ce-attribute-flood`,
`ce-disconnect-100000`; the GitHub fixture test (callback counts).
Exit: the cases match Chromium; GitHub's callback counts equal the replay's
(connected 35, attributeChanged 76); the
budgets of section 11 hold; the targets keep their scores; `just check`.
Risk: medium (many entry points; the order of the element queue; adoption
across arenas).

**4c. Synchronous construction in the parser** (`implementer-hard`).
Scope: section 8: the placeholder, the recorded insertion, the token sink
wrapper and `ParseStep::CustomElement` / `WrittenStep::CustomElement`, the
alias table, the steps of "create an element for a token" in the web layer
(counter, microtask checkpoint, element queue, attributes), the pause for
reactions of other parser insertions, the throw-on-dynamic-markup-insertion
counter in `document.write`, `open` and `close`.
Files: `crates/dom/src/parser.rs`, `parser/sink.rs`, `parser/write.rs`,
new `parser/token_sink.rs`; `crates/web/src/document_load.rs`,
`document_write.rs`, `custom_elements/create.rs`; `crates/engine/src/
document/mod.rs` (`parse_step`, `parse_written_step`), `crates/web/src/
host.rs` (`EngineHost` methods for the finish step).
Tests: the probe cases `parser-sync*`; parser unit tests (trees with and
without pauses equal; tokenizer state after `<textarea>`, `<script>`,
`<plaintext>`, `<svg>`, tables with foster parenting, `<select>`); hostile
cases `ce-parser-100000`, `ce-write-in-constructor`; the JS-off and JS-on
targets (the parser's fast path: no definition, no pause).
Exit: the cases match Chromium; no target changes; the parse time of the
fixtures with JavaScript on within 1 % (the alias fast path and the
per-token cell read); `just check`.
Risk: medium-high (html5ever's tokenizer state after an early return;
recorded insertions in foster parenting and the adoption agency).

## Open questions

The orchestrator decided them on 2026-11-08 (see Consequences): 1, 2, 3, 4,
6 and 7 as recommended; 5 with a change of order.

1. **`define` with a valid `extends`.** Throw `NotSupportedError`
   ("Customized built-in elements are not supported", as Safari does) or
   accept the definition and never create such elements? Recommendation:
   throw. Pages that use customized built-ins feature-test with `define` in
   a `try` and load a polyfill; an accepted definition that never upgrades
   breaks them silently. GitHub uses none.
2. **Chromium's depth limit of 43.** Copy it (drops without a report) or
   report a `RangeError` at a swb limit? Recommendation: copy it; it is
   measured in three shapes, it is the bound that keeps hostile recursion
   cheap, and pages that hit it behave as in Chromium.
3. **Scoped registries.** Chromium 148 has them; GitHub does not use them.
   Recommendation: out of M10, backlog item; `CustomElementRegistry` has no
   constructor in swb.
4. **`ElementInternals` and form-associated custom elements.**
   Recommendation: backlog; read the flags at `define` in Chromium's order
   (section 9), no `attachInternals`.
5. **Three sessions or two.** 4b could join 4a (one large session) or 4c
   could wait until a target needs it. Recommendation: three sessions in
   this order; 4c stays in M10 because the scope names synchronous
   construction in the parser, and it is independent of features 5 to 9.
6. **A bound function as the constructor.** Recommendation: follow HTML
   (`TypeError`), a listed departure; Chromium's acceptance has no use
   (the element can never be constructed).
7. **Budgets of section 10** (65,536 definitions, 16 MiB of observed names,
   65,536 pending `whenDefined` names, 128 MiB of queued reactions).
   Recommendation: accept; Chromium has none, and the values are far above
   GitHub's (74 definitions, 74 observed names).

## Consequences

- `customElements`, `CustomElementRegistry` and a working `HTMLElement`
  constructor appear for every page with JavaScript on. Pages that tested
  for them take other paths: BBC's video player code and Wikipedia's Vue
  compiler (the targets' scores are the check).
- `:defined` stops matching elements with custom element names before their
  upgrade, also with JavaScript off (as in Chromium; no fixture changes).
- The generator honors `[CEReactions]` and [HTMLConstructor]; ADR 0028
  section 5's "`[CEReactions]` is ignored (no custom elements)" no longer
  holds.
- `ElementData` carries the custom element state and definition; the DOM
  gets a state journal entry and an adoption report to its sink.
- The parser can pause after any token (custom elements, reactions), not
  only at `script` end tags.
- The engine's public API grows by `construct`, `is_constructor`,
  `set_prototype_of` and a second host flag; the interpreter does not
  change.
- Departures from Chromium: customized built-ins, scoped registries,
  `ElementInternals`, form-associated custom elements, `moveBefore`, the
  bound-function case, the budgets of section 10.
- Backlog (customized built-in elements, `ElementInternals`, form-associated
  custom elements and `:state()` came with ADR 0173): scoped custom element
  registries;
  `moveBefore` and `connectedMoveCallback`.
- Orchestrator decisions on the open questions (2026-11-08):
  - A valid `extends` throws `NotSupportedError` ("Customized built-in
    elements are not supported").
  - The nesting limit of 43 copies Chromium's (re-measured by the
    orchestrator: 43 constructors, 43 attribute callbacks, 43 re-insertions,
    also with 100 extra stack frames per level, while plain recursion
    reaches 200).
  - Scoped registries, `ElementInternals` and form-associated custom
    elements go to the backlog.
  - A bound function as the constructor follows HTML (`TypeError`), a
    listed departure.
  - The budgets of section 10 are accepted.
  - Three sub-features, in the order 4a, 4b, then features 5 to 8, then 4c.
    GitHub's first load does not need synchronous construction in the
    parser, and 4c is independent of features 5 to 8, so the page's
    progress comes first. Until 4c, an element that the parser creates
    with a defined name is upgraded at its insertion from the backup
    element queue (section 5). Its constructor then sees the attributes
    and the parent, where Chromium's sees neither (measured,
    `parser-sync`); 4c removes this difference. 4c moves earlier if
    feature 8 needs it.

## 4a implementation notes

Facts of the implementation (M10 sub-feature 4a: definitions, constructors,
upgrades) that differ from the decision above or that 4b and 4c need. Code:
`crates/dom/src/custom.rs`, `crates/web/src/custom_elements/` (`mod.rs`,
`registry.rs`, `constructor.rs`, `create.rs`, `upgrade.rs`, `reactions.rs`),
`crates/web/src/bindings/ce.rs`, the generator (`crates/webidl/src/emit/iface.rs`,
`legacy.rs`). Values are Chromium 148's from
`tools/probes/web-custom-elements.json` (the runs of the ADR).

**Element state (section 1).** `ElementData` has `custom_state`
(`swb_dom::CustomElementState`, `repr(u8)`) and `definition` (`u32`); its size
stays 64 bytes. `ElementData::new` sets the initial state, so every creation
path has it; `clone_one` (DOM "clone a single node") resets a copy to its
initial state without a definition; the fragment parser's copy keeps the
state of the temporary arena's element, which is the initial one. The arena's
name set (`Document::created_custom_name`) is filled in `push_node` for each
element created `undefined`. `Document::set_custom_element_state` bumps the
generation and sets a flag (`take_defined_changed`) only when a connected
element's definedness changes (an upgrade passes `failed` and
`precustomized`, which are not defined); the journal and the mutation sink
never see it. The engine's drain (`process_changes`) invalidates the styles
when it takes the flag, so no selector analysis was needed. A first version
appended a `Change::State` entry to the journal; the new variant made every
recorded change dearer (+20 instructions for the `appendChild` and `remove`
row, measured), so the flag replaced it, and section 1's "Invalidation"
reads this way. The name checks (`is_valid_custom_element_name`,
`is_valid_element_local_name`) moved to `swb_dom`; the web crate's copies are
gone. The per-document set of *defined* names (section 3) is not in 4a:
`custom_elements::look_up` reads the registry through the runtime, which
every 4a caller has. 4b's sink and 4c's parser sink need the set.

**Engine API (section 2).** `Runtime::construct` and `is_constructor` are
public. The public `[[SetPrototypeOf]]` is `Runtime::set_prototype` (the
internal `set_prototype_of` with its `ProtoSet` result keeps its name). Two
additions: `construct_function` (Construct from the host with the result of
`call_function`: a `ScriptError` and the thrown value as `last_value`, which
`errors::report` needs) and `script_location` (the call site of the running
native: the position of an error that the host makes and reports without
throwing; it matches Chromium's `@:1:732` in `create-element-failures` and
`@DOC:1:1877` in `upgrade-constructor-failures`). The flags:
`Runtime::host_flags() -> u8` and `set_host_flag_bit(bit, on)`;
`host_flag()` and `set_host_flag` remain for bit 0. Bit 1
(`bindings::ce::DEFINITIONS_BIT`) is set at the agent's first definition and
never cleared.

**Registry and definitions (section 3).** The definitions are
`WebState::custom.definitions` (number = index + 1), the registry
`DocState::custom` (`Registry`); the reaction state is
`Rc<RefCell<Reactions>>` in `WebState::custom`, ready to be shared with the
sinks in 4b. `get` is `any` in the IDL (`(CustomElementConstructor or
undefined)`). A valid `extends` throws `NotSupportedError: ...: Customized
built-in elements are not supported` after Chromium's checks of an invalid
value. `define` pushes an element queue of its own around the upgrade
candidates and the when-defined resolution and invokes it before it returns:
the glue's `[CEReactions]` scope is skipped when the flag was clear at entry
(the agent's first definition). The walk of the upgrade candidates collects
the elements first and runs the time check once if it visited 4,096 nodes or
more (native work that the countdown does not see); `upgrade(root)` does the
same. `whenDefined` past its budget returns a new pending promise that is
not stored. The names have a byte budget as well (`MAX_NAME_BYTES`: 16 MiB
for the names of all definitions of the agent, 16 MiB for the keys of the
registry's pending when-defined promises). The engine's heap limit does not
count these Rust copies: 3,000 definitions with names of 1 MiB reached
3.2 GiB, and 6,000 `whenDefined` calls with such names 6.4 GiB (review
finding 1). Past the budget `define` throws the budget's `NotSupportedError`
and `whenDefined` returns a promise that is not stored (one warning each).

**Constructors and "create an element" (section 4).** The generator writes,
for every `[HTMLConstructor]`, the `new.target` check (Chromium's `Please use
the 'new' operator ...`) and a call of `Host::html_constructor(rt, call,
CLASS)` (default: `Illegal constructor`; `WebState` runs
`custom_elements::constructor::construct`). The failed fallback of a
synchronous construction gets its `HTMLUnknownElement` wrapper at once
(`state::wrap_node_as`): the interface does not follow from the state, since
an element whose upgrade failed keeps `HTMLElement` (measured). 4c's parser
fallback needs the same. A failed check of the constructor's result is
reported with the operation's prefix (`createElement`, `createElementNS`);
Chromium's `error` event message for a reported `DOMException` is `Uncaught `
without the text (measured), so `errors::report_host_error` gives that
message, and the console line has the full text. The case
`create-element-messages` measures the other two messages (Chromium 148,
three equal runs): a constructor that returns an element of
`document.implementation.createHTMLDocument()` gives `Failed to execute
'createElement' on 'Document': The result must be in the same document`, and
one that sets an attribute gives `Failed to execute 'createElementNS' on
'Document': The result must not have attributes`; both return an
`HTMLUnknownElement` and report with the position of the calling script.
swb matched them without a change.

**Reactions (section 5).** The nesting counter is entered before each
reaction that runs (callbacks and upgrades) and around each synchronous
construction; a reaction that finds the counter at 43 is dropped, a
construction gives the failed element. A termination in an invocation
empties the queues of the elements that were not reached. The backup queue's
microtask is a native host function (`reactions::run_backup`); a cleared job
queue (`event_loop::jobs_cleared`) drops the backup queue and resets its flag.
No 4a path enqueues with an empty stack (upgrades come from `define` and
`upgrade()`, inside a scope), so the backup queue first works in 4b.

**`[CEReactions]` (section 6).** The generator wraps the call of the member
in operations, attribute setters (also `[Reflect]` and `[ReflectSetter]`) and
the setters and deleters of legacy platform objects: `b::ce::scope(rt, |rt|
CALL)`. No `[SwbCustom]` member has `[CEReactions]` in the IDL; 4b wraps the
hand-written paths that mutate the DOM outside the glue (`document.write`,
the engine's changes). `createElement` and `createElementNS` have no
`[CEReactions]` in `dom.idl` (a comment says why): their scope would push and
pop an empty queue. The fast path of `scope` tests the flag after the body as
well (section 6, "Why the fast path is safe"); the unit test
`a_fast_path_scope_invokes_the_backup_queue_after_the_first_definition`
(`bindings/ce.rs`) makes the first definition in the body, enqueues a
reaction with the stack empty, and checks that the scope invoked the backup
queue before it returned. The test of the flag after the body costs about 12
instructions per call (the result of the body stays alive across the test
and the compiler moves it; an out-of-line function with the result as an
argument or a `&mut` was as dear). With definitions, `push_queue` and
`pop_and_invoke` do one lookup of the state each and no `Rc` clone (they
did two lookups and two clones per call).

**Tests.** The probe cases run in `crates/engine/tests/probe_net.rs`
(`custom_element_probe_cases_match_chromium`, the cases generated by
`swbtools ce-cases`): of the 115 `js` queries, 70 match, 6 are departures
(`api-surface` 0, 4, 5, 6: scoped registries, `ElementInternals`,
`CustomStateSet`, `moveBefore`; `define-errors` 10: customized built-ins;
`define-read-order` 1: `toolFillCallback`), and 39 are later (`CE_LATER` of that time; none since 4c): 31
of 4b (`upgrade-at-define`: the `importNode` row; `upgrade-reentrant`: the
constructor's insertion upgrades the other element; the `reactions-*` cases,
`fragment-parsing`, `clone-and-import`; `derived-classes` 0, the
`setAttribute` on a custom element; the connected and attribute rows of
`reactions-recursion-depth` and `reactions-depth-limit`) and 8 of 4c (the
`parser-sync*` cases). The plan put `upgrade-reentrant` and the attribute
row of `reactions-depth-limit` into 4a; both need the reactions of DOM
operations. `defined-js-off` (a `style` query) is the unit test
`defined_follows_the_custom_element_state` in `swb_style`. The case
`create-element-messages` (fix round) is one of the 70.

**Performance (section 11).** Bindings under callgrind (`swb --headless
--js`, a page whose script runs the row in a loop, instructions per
iteration as the difference of 40,000 and 20,000 iterations; base b85e8d4,
release builds):

| Binding | base | 4a | 4a / base | 4a with one definition | / base |
|---|---|---|---|---|---|
| `x = i` (the loop) | 651 | 656 | 1.007 | 650 | 0.998 |
| `e.setAttribute('a', i)` | 4,393 | 4,398 | 1.001 | 4,581 | 1.043 |
| `e.id = i` | 3,866 | 3,869 | 1.001 | 4,040 | 1.045 |
| `t.appendChild(n); n.remove()` | 4,356 | 4,392 | 1.008 | 4,698 | 1.078 |
| `e.textContent = 'x'` | 1,948 | 1,962 | 1.007 | 2,100 | 1.078 |
| `e.innerHTML = '<b></b>'` | 17,033 | 17,164 | 1.008 | 17,334 | 1.018 |
| `document.createElement('div')` | 4,287 | 4,230 | 0.987 | 4,515 | 1.053 |
| `e.classList.add('c')` | 8,417 | 8,418 | 1.000 | 8,547 | 1.015 |

(Numbers of the fix round; the first run of 4a had `createElement` at 1.013
and `appendChild` with `remove` at 1.008.) The rows move by about 0.5 %
between runs of one binary and between builds (the `x = i` row has no
binding in it and moved +5). Without a definition every row is within the
1 % budget. What it took, in instructions per call, for the rows that were
over or close:

- **The custom name test of `createElement`** (+57 at first). The atom of
  the name must be decoded to look for a `-` (about 35 instructions for a
  static atom such as `div`). `createElement` scans the name anyway to
  validate it, so `element_local_name_hyphen` returns the hyphen as a
  by-product of that scan (+4), and `ElementData::new_with_hyphen` skips the
  test and the decode when there is none. `push_node` tests the node kind
  once for the template and the custom name flags, and the rare insertion
  into the arena's name set is a cold function. `create_element` has the
  common case in the function and the definitions case out of line.
- **`createElement` and `createElementNS` have no scope** (-10): see
  `[CEReactions]` above. `createElement` also builds the lowercase name
  only when the given name has an upper case letter (the base allocated a
  new string for every call; measured -94), which is why the row
  is now under the base.
- **The scope's test after the body** (finding 2) costs about 12
  instructions per call with `[CEReactions]`; it is the main part of the
  +36 of `appendChild` with `remove`.
- **The journal** (+20 for `appendChild` with `remove`): the variant
  `Change::State` made `Journal::record` and `process_changes` dearer for
  every change; the flag of `take_defined_changed` replaced it (above).

With one definition the `[CEReactions]` scope pushes and pops an element
queue (a `RefCell` of the shared reaction state; two lookups of the state
per call, without `Rc` clones: the first version of this round did two
lookups and two clones, and the rows moved by less than the noise), and
`createElement` looks up the name in the registry: +1.5 to +8 %, reported,
not a gate.

**GitHub** (`fixtures/js/github-swb`, JavaScript on, the `debug!` lines of
`custom_elements`): 75 definitions succeed: Chromium's 74 and
`live-region-<uuid>` of a polyfill of `ariaNotify` that Chromium 148 does not
load (swb has no `ariaNotify`: backlog); the second `toggle-switch` fails
with `NotSupportedError` as in Chromium. The 10 elements present at their
`define` are upgraded inside the call (`tool-tip`, `turbo-frame`,
`react-app` while the document is interactive; 2 `cookie-consent-link`,
`ghcc-consent`, 4 `react-partial` after `load`), and 2 `clipboard-copy`
through `customElements.upgrade()`. The 23 `relative-time` elements that
`createElement` constructs fail: the constructor calls `attachShadow`
through a command polyfill that wraps `HTMLElement.prototype.attachShadow`,
which swb lacks until feature 5 (`TypeError: Cannot read properties of
undefined (reading 'call')`, 23 reports; one more from a callback). The
console before 4a had 7 errors about the missing `customElements`. The JS-on
scores went up (geometry 0.7909 to 0.8904, pixels 0.9749 to 0.9884; 148
missing and 26 extra boxes to none); the other targets keep their scores
with JavaScript on and off (Ars Technica's pixel score varies between 0.9891
and 0.9901 in both builds), BBC and Wikipedia define nothing and log
nothing new, and the JS-off snapshot is byte-identical.

**Fix round after the review of 4a.**

1. *Byte budget for names*: `MAX_NAME_BYTES` (section 10), hostile case
   `ce-long-names`. Without the budget the case holds 252 MiB at 100 names
   of 1 MiB and the log lacks the warnings.
2. *The flag flips inside a fast-path scope*: section 6 and the unit test
   named in "`[CEReactions]`" above.
3. *Per-call cost with definitions*: one lookup of the state in `push_queue`
   and in `pop_and_invoke`, no `Rc` clone. The one-definition rows moved by
   about 1 % (noise level); the cost with definitions is mostly the
   `RefCell`, the stack and the type check of the host data in each of
   the two lookups.
4. *`createElement` within 1 %*: see "Performance".
5. *Two messages*: case `create-element-messages` (Chromium 148, three equal
   runs); swb already matched.
6. *Filter before cloning*: `observed_attributes` in `upgrade.rs` copies the
   values of the observed attributes only (unit test).
7. *The `VecDeque` per element*: `Reactions.queues` keeps the first reaction
   of an element inline (`Pending::One`) and makes a `VecDeque` at the second.
   `ce-upgrade-100000` held 293 MiB in the review and 250 to 262 MiB now (the
   machine's own variation for the same page is about 15 MiB: the parse of
   100,000 elements without a `define` holds 166 MiB in base and in this
   tree, so the upgrades add about 36 MiB, 360 bytes per element, most of
   it the JavaScript wrappers).

Backlog: `Element.ariaNotify` (GitHub loads a polyfill that defines a custom
element without it); `customElements.upgrade(root)` with a node of another
document of the runtime (the conversion takes only nodes of the current
document; done in the fix round of 4b).

## 4b implementation notes

Facts of sub-feature 4b (the reactions of DOM operations) that differ from
section 7 or that 4c and later features need. Code: `crates/web/src/
custom_elements/sink.rs` (new), `reactions.rs`, `upgrade.rs`, `mod.rs`,
`registry.rs`; `crates/web/src/mutation_registry.rs` (`Sink`),
`mutation_observer.rs` (`install_sink`, `make_sink`, `after_request`),
`state/documents.rs` (`install_reaction_sink(s)`), `state/moved.rs`,
`dom/adopt.rs`, `dom/mod.rs` (`clone`), `dom/markup.rs` (`parse_in`);
`crates/dom/src/journal.rs` (`MutationSink::adopted`), `mutation.rs`
(`adopt_into`), `custom.rs` (`has_custom_names`).

**The dispatcher.** `mutation_registry::Sink` stays the one sink of a
document. It calls the mutation observer registry (which returns at once
while no node is observed) and then the agent's `Reactions` (which act only
while the agent has a definition and the arena has held an element with a
custom element name: `Document::has_custom_names`). `Document::push_node`
now notes the name of every element whose state is not `uncustomized` (4a
noted only `undefined`): an element made by a constructor or moved from
another arena has no earlier note. The sink is installed in two cases: the
first `observe()` of a node of the document (as before, `install_sink(rt,
true)`; `DocState::observing` records it, and the "no change when the text
is equal" shortcut of `textContent` keeps testing that flag and not the
presence of a sink), and the agent's first definition (`define` installs it
in the current document and in every lent document; a document that is lent
later gets it in `borrow_document`). Without observers and definitions no
sink exists and a DOM change costs what it cost in 4a. `Agent::close` empties
the reaction state (with `try_borrow_mut`, as `MutationState::close` does for
the registry); `Drop for Agent` and `Runtime::stop()` call it: the sinks
outlive the runtime and a stopped runtime, and must not queue what nobody
invokes.

**What the sink knows.** The sink has no runtime, so `Reactions` keeps a Rust
copy of what it needs: for each definition the bit mask of its callbacks and
its observed names (`DefInfo`; the `Definition` shares the set by `Rc`), and
for each window's document the map from local name to definition number
(`names`, filled by `define`). The reaction is decided there:
`on_children` (removed subtrees first, then added ones, only when the parent
is connected: `connectedCallback` for a `custom` element, an upgrade reaction
for an `undefined` HTML element whose node document is the window's document
and whose name is defined), `on_attribute` (`custom` element, callback
present, local name observed; the new value is read from the document, so an
unchanged value still enqueues), `on_adopted_from` (`adoptedCallback`).
`Reactions::sink_enqueue` is `enqueue`; when the reactions stack is empty
(no `[CEReactions]` scope: the parser, the engine's own changes) the element
goes to the backup queue and the sink sets `microtask_wanted` and the
runtime's signal cell, and `after_request` (the glue's check after every
native, and the microtask checkpoint) queues the backup queue's microtask.
The nodes that a walk visits count as work (`take_overdue`, 4,096 units) and
`after_request` checks the time limit.

**Adoption.** `MutationSink::adopted(doc, node, old_document)` has a default
body that does nothing. `swb_dom::Document::adopt_into` calls it after
`set_node_document` when the node document changed (a cold function; `remove`
came first, so the removal's disconnected callbacks are queued before the
adopted ones: measured `disc adopt conn`). A move between arenas
(`dom/adopt.rs::move_detached`) does not come through the sink of the new
arena: the web layer calls `custom_elements::adopted_from` with the old
document node `(DocKey, NodeId)` after `put_subtree`, and `adoptedCallback`
gets the document objects of both arenas (`Args::Adopted`). `move_node_state`
re-keys the queued reactions of the moved elements (`Reactions::rekey`: the
queues, the stack and the backup queue) and the construction stacks of the
definitions (`Definition::rekey_stack`): the disconnected callback that the
removal queued in the old arena runs for the element in the new one.
`Reactions` counts the elements with a queue per document (`queued_docs`), so
a transplant from a document with nothing queued returns at once; else the
scan of the queues, the stack and the backup queue counts as work.

**Copies.** `cloneNode`, `importNode` (both paths) and the fragment parser
call `upgrade::enqueue_copies(root)`: an upgrade reaction for each element of
the copy, in tree order, whose name the registry of its node document
defines. `innerHTML` of a `template` skips it (the nodes go to the template
contents, which have no registry: measured). The sink's insertion does the
same again for connected elements and the second upgrade reaction finds the
element `custom` and does nothing; this gives the measured `outerHTML`
order (the new element's upgrade and connected callback, then the old
element's disconnected callback).

**CSSOM.** `style.color = 'red'` went through the legacy named setter of
`CSSStyleDeclaration`, which had no `[CEReactions]` in `cssom.idl`: its
attribute reaction ran from the backup queue, one microtask late. The setter
has `[CEReactions]` now (measured: Chromium runs the callback inside the
call).

**Measured cases** (Chromium 148, three equal runs, each with a control
query): `reactions-dom-methods` (`remove`, `append`, `replaceWith`,
`insertAdjacentElement`, `before`, `after`, `replaceChild`, `removeChild`,
fragment insertion, `replaceChildren`, `innerHTML`, `insertAdjacentHTML`,
moves), `reactions-attribute-apis` (`removeAttributeNode`,
`setAttributeNode`, `setNamedItem`, `removeNamedItem`, `Attr.value`, reflected
attributes `title hidden lang dir tabIndex`, `style.cssText`, `setProperty`,
`removeProperty`, `cssFloat`, `style = ...`, `classList`, `dataset`,
`setAttributeNS`, `toggleAttribute`) and `reactions-frames` (adoption between
the arenas of a document and an iframe's: `disc adopt conn`, an element of the
iframe is upgraded when it enters the window's document, not before). All
three, the 4b rows of `CE_LATER` (none since 4c) and `fragment-parsing`, `clone-and-import`,
`reactions-*` match with no departure. The probe file has 53 cases and 134
queries (the fix round added 12 cases, section "The fix round"). Two things the cases could not use: swb has no `Range`
(`document.createRange`), and `Attr` is not a `Node` in swb (`nodeValue`,
`textContent` of an `Attr`: no effect); both are backlog items, outside 4b.

**The parser before 4c.** An element that the parser creates with a defined
name is inserted `undefined`; the sink queues its upgrade on the backup queue,
which runs at the next microtask checkpoint (after the parse step and before
the next script): the constructor sees the attributes and the parent
(known difference, `parser-sync*` stay in `CE_LATER`; none since 4c).

**GitHub** (`crates/automation/tests/github.rs`, JavaScript on, the debug
line `custom element callback NAME (ORIGIN): ELEMENT` of `reactions.rs`, where
the origin is `upgrade` or `sink`): 12
`connectedCallback` and 7 `attributeChangedCallback`, no disconnected and no
adopted callback. Chromium's replay has 35 and 76. The difference is the 23
`relative-time` elements (connected 23, attributeChanged 69): their
constructor calls `attachShadow` (feature 5), so in swb `createElement`
returns a failed `HTMLUnknownElement`, which gets no callbacks. The other
callbacks match element by element: `tool-tip` 1 and 4, `ghcc-consent` 1 and
3, `react-partial` 4, `react-app` 1, `turbo-frame` 1, `cookie-consent-link` 2,
`clipboard-copy` 2. All 19 callbacks (12 + 7) come from the upgrades (4a's
code); the page defines its elements after the parser made them and changes
none of their attributes, so the sink enqueues none (the test asserts the
split, 0 from the sink). The sink's reactions are what `relative-time` needs,
so the test confirms them with feature 5. The console is unchanged (24 warnings, 23 of
them the `relative-time` constructors). Scores with JavaScript on and off are
the base's (GitHub JS 0.8904 geometry, 0.9884 pixels; off 0.9221, 0.9939);
Ars Technica's pixel score was 0.9891 in this tree and 0.9901 in the base.

**Hostile cases** (all with JavaScript on, `ok`): `ce-connected-recursion`
(44 elements, the limit of 43 nested reactions), `ce-reinsert-loop` (43
runs), `ce-attribute-flood` (30,000 `setAttribute` calls with 10 KB values on
an element with 100 observed attributes, then an `innerHTML` of 100 elements
with 100 attributes of 1 KB: 40,000 callbacks, 1.9 s, 85 MiB),
`ce-disconnect-100000` (100,000 disconnected callbacks in tree order, 0.8 s,
108 MiB), `ce-transplant-100000` (100,000 upgrades whose constructors move
a new element of an iframe's document into the page's document: 100,000
transplants, 1.1 s, 299 MiB; with the scan of all queue keys at each transplant
it ran into the time limit, 5.9 s). The ADR's text for `ce-attribute-flood` (10,000 elements with 100
attributes of 10 KB in one `innerHTML`) cannot be built: the page would need
10 GB of markup, and no operation queues many attribute reactions in one
scope (each upgrade runs its attribute reactions before the next element), so
the byte budget of section 10 is reached only by the callbacks' own nested
writes, which the nesting limit bounds.

**Performance (section 11).** Bindings under callgrind as in 4a (`swb
--headless --js`, instructions per iteration as the difference of 40,000 and
20,000 iterations; release builds; base bd1b5c5, which is 4a):

| Binding | base | 4b | 4b / base | 4b with one definition | / base |
|---|---|---|---|---|---|
| `x = i` (the loop) | 651 | 646 | 0.992 | 650 | 0.998 |
| `e.setAttribute('a', i)` | 4,404 | 4,415 | 1.002 | 4,659 | 1.058 |
| `e.id = i` | 3,878 | 3,886 | 1.002 | 4,112 | 1.060 |
| `t.appendChild(n); n.remove()` | 4,401 | 4,394 | 0.998 | 4,832 | 1.098 |
| `e.textContent = 'x'` | 1,956 | 1,952 | 0.998 | 2,099 | 1.073 |
| `e.innerHTML = '<b></b>'` | 17,017 | 17,118 | 1.006 | 17,556 | 1.032 |
| `document.createElement('div')` | 4,232 | 4,220 | 0.997 | 4,507 | 1.065 |
| `e.classList.add('c')` | 8,419 | 8,421 | 1.000 | 8,633 | 1.025 |

Without a definition every row is within the 1 % budget (no sink exists: the
page has no observer and no definition; measured again after the fix round:
655 → 659, 4,410 → 4,402, 3,866 → 3,891, 4,385 → 4,398, 1,955 → 1,938,
17,021 → 17,112, 4,229 → 4,227, 8,410 → 8,421, at most +0.65 %). With one definition of a name that
the page does not use, the rows are 2.5 to 10 % over the base and 1 to 2 %
over 4a's one-definition rows (4a: 1.043 to 1.078): each change now calls the
dispatcher, which borrows the reaction state and returns because the arena
has no custom element name. Reported, not a gate.

The pages (`--bench 3`, JavaScript on, callgrind, total instructions, base →
4b): Ars Technica 7,911.7 M → 7,915.8 M (+0.05 %), BBC 5,036.9 M → 4,937.1 M,
Craigslist posting 2,913.5 M / 3,845.2 M / 2,901.5 M / 2,889.4 M (four runs of
the base) → 2,941.8 M / 2,951.1 M / 2,900.4 M / 2,889.5 M (four runs of 4b).
The totals of one binary move by 1 to 2 % between runs (BBC) and once by 30 %
(Craigslist, 3,845 M): a task that reaches the time limit under callgrind does
a different amount of work. The minimum of four runs is equal for Craigslist
(2,889.4 M and 2,889.5 M); the +0.3 % budget cannot be checked closer than the
noise with this measurement (backlog: a measurement without time limits).

**Not done.** The generator marker that would remove the post-body flag test
from `[CEReactions]` members that cannot run script: the test costs about 12
instructions per call, and a marker needs a proof per member that no
inserted `script`, event or `toString` can run; the measured rows are inside
the budget without it.

Backlog: `Range` (`document.createRange`); `Attr` as a `Node`; the parser's
reactions for elements that are already custom (the adoption agency) run
from the backup queue until 4c.

### The fix round of 4b

The review of 4b found nine things; their fixes and the measurements. Cases
in `tools/probes/web-custom-elements.json`, each measured three times in
Chromium 148 with equal results.

**The construction stack and the place of an upgraded element.** A
constructor can move its own element to another arena (`ctor() {
iframeDocument.adoptNode(this) }`), also away and back. The entries of a
construction stack (`StackEntry`) name an element by `(DocKey, NodeId)`, so
`move_node_state` re-keys them with the queues (`Definition::rekey_stack`),
and `AlreadyConstructed` keeps the place for the same purpose. After the
constructor, `upgrade` reads the final place from the popped entry, enters
that document for the steps that follow (`finish`: the check that `super()`
returned the element, state `custom` or the failure steps) and returns the
place to `invoke_element`, which goes on with the queue of the element there:
the reactions that the upgrade queued (the attributes, `connectedCallback`)
run before the next element's upgrade, as in Chromium (`stale-a` to
`stale-e`: the upgrade succeeds, the element is `:defined`, later
`attributeChangedCallback` calls fire; a constructor that throws after the
move gives the failure steps in the new arena).

**The cost of a transplant.** `Reactions::queued_docs` counts the elements
with a queue per document, kept by `enqueue`, `take`, `close` and `rekey`. A
transplant from a document with nothing queued is O(1) (100,000 transplants:
before, the 5 s limit; now 1.1 s with the page's other work); a transplant
from a document with queued reactions scans the queues, the stack and the
backup queue and counts the scan as work (`take_overdue`). Hostile case
`ce-transplant-100000`.

**Style writes that change nothing.** Chromium calls
`attributeChangedCallback('style', current, current)` for `style.color =
'notacolor'`, `style.color = ''`, `setProperty('color', '')`,
`removeProperty` of a property that is not set, `setProperty` with the value
it has, a property that the declaration does not know, `cssFloat = ''`, with
or without a `style` attribute (then `null, null`). It makes no
`MutationObserver` record and no attribute for these writes (`style-noop`,
`style-noop-absent`; the control is `setAttribute('style', '')`, which makes a
record and a callback, and the writes that change the value, which match).
Departure: swb calls nothing, because it calls the callback only for a write
to the attribute and the attribute is not written. Writing the attribute with
its value to get the callback would add a record that Chromium does not make.
Both cases are in `CE_DEPARTURES`.

**Definitions of a window that is gone.** A frame defines `x-a`, navigates
(or is removed), and a node of the old document is moved into the main
document: Chromium runs no callback, upgrade or `adoptedCallback` of the
frame's definition (`retired2`; a removed frame, `retired3`, matched). The
reaction of a definition whose window has no active document does nothing:
`Definition::window` is the key of the defining window, and `window_gone`
asks `task_document` (the document is retired and no document took its window
over). HTML rule: a callback runs script in the callback function's realm; the
settings object of that realm has scripting disabled when its responsible
document is not fully active, and then "check if we can run script" gives
"do not run"
(<https://html.spec.whatwg.org/multipage/webappapis.html#concept-environment-scripting-disabled>,
<https://html.spec.whatwg.org/multipage/webappapis.html#check-if-we-can-run-script>).
The check is in `call_callback_here` and `upgrade_reaction`; the sink still
queues the reactions.

**`Runtime::stop()`** closes the reactions (`Agent::close`) like the mutation
registry; test `stopping_the_scripts_closes_the_reactions`.

**`customElements.upgrade(node)` with a node of another document** returns
without an error and upgrades nothing (`up-other`; the control reads the node
afterwards: not defined, other document, not connected). The parameter is
`[SwbAnyDocument] Node` and the native tests `NodeRef::here`. This closes the
4a backlog item "`upgrade(root)` takes only nodes of the current document".

**Tests that were missing.** `walks_count_their_nodes_as_work` (the work count
of the walks), `a_transplant_rekeys_the_backup_queue`,
`a_transplant_from_a_document_with_nothing_queued_is_free` (the per-document
count), and the cases `tc-plain` and `tc-def`: `textContent` set to the text
that the only child already has keeps the text node when a definition exists
and no observer does (Chromium: `true,true` in both), which only the
`DocState::observing` flag gets right. Mutation checks: each test fails when
its fix is removed.

## 4c implementation notes

Facts of sub-feature 4c (synchronous construction in the parser) that
differ from section 8 or that later work needs. Code: `crates/dom/src/
parser/token_sink.rs` (new), `parser/sink.rs`, `parser.rs`, `parser/write.rs`,
`custom.rs` (the defined names, the pause request); `crates/web/src/
custom_elements/create.rs` (`parser_custom_element`, `create_for_token`,
`parser_reactions`), `document_load.rs`, `document_write.rs`, `host.rs`
(`EngineHost::finish_custom_element`), `mutation_registry.rs`,
`custom_elements/sink.rs`, `registry.rs`; `crates/engine/src/document/mod.rs`.

**The token sink.** `Wrapper` sits between html5ever's tokenizer and its
tree builder and forwards the three methods of `TokenSink`. After each token
it reads one `Rc<Cell<u8>>` (bit 0: a custom element waits; bit 1: the
mutation sink queued reactions). While it is 0 the tree builder's answer
passes unchanged. A pause turns a "continue" answer to a start or end tag
into `TokenSinkResult::Script(NodeId::DOCUMENT)` and keeps the bits for the
parser (`take_paused`), which tells a pause from a `script` end tag by them.
Only tags pause: only tags create or move elements, and the tokenizer's
handling of a `Script` answer to another token is not known (swb does not
read html5ever's source). A token whose answer is not "continue" (the start
tags that switch the tokenizer to raw text, script data or `plaintext`, the
`script` end tag) never creates a custom element; should a waiting element
meet one, its placeholder is inserted as an ordinary element. The pauses
stop before `Tokenizer::end`. The tests of `crates/dom/src/parser/tests/
custom.rs` compare the tree of 26 markup cases (a custom element before
`textarea`, `script`, `plaintext`, `style`, `title`, `xmp`, `iframe`,
`noscript`, `noembed`, in SVG, `foreignObject`, `annotation-xml`, tables with
foster parenting, `select`, the adoption agency, `template`, `head`,
`frameset`, forms, lists, CDATA, duplicate attributes) and of every test page
with all its custom element names defined, with and without construction,
with the tree without definitions: equal.

**Placeholder, recorded insertion, alias table** (section 8 steps 1 and 4):
as designed. The sink records the parent (after the tree depth limit) and the
sibling when the tree builder asks for the insertion, as HTML finds the
adjusted insertion location before it creates the element; at the finish a
sibling that is no longer a child of the parent gives an append. The
insertion uses `insert_before` (with its checks) inside `parser_moves`: a
callback of the token's attributes can have inserted the element elsewhere
(it moves) or made it an ancestor of the parent (the insertion is dropped,
no cycle). In template contents, whose document has no registry, the
placeholder becomes an ordinary element at its insertion and the parser does
not stop (Chromium: no constructor there, case `parser-sync-contexts`). The
parser never pauses for an element at a limit of the arena. Each
synchronous construction leaves one empty detached placeholder in the arena
and one entry in the alias table. `elem_name` does not resolve its handle: a
placeholder has the name of the element that takes its place (the checks of
a constructed element and the failed fallback keep the local name, and the
parser's HTML elements have no prefix), and the tree builder asks for names
at nearly every token (resolving there cost 1.8 % of the parse of
Wikipedia).

**The defined names.** `Document::add_defined_name`, filled by `define` in
the arena of the window's document; the parser's sink tests the HTML
namespace and the set (`None` until the first definition) for each element.
The fragment parser's temporary arena has no names, so fragments never
pause.

**The web layer.** A pause for a custom element runs in a task of its own
(`document_load.rs`, like an inline script), or inside `write` for written
text: the reactions that the token queued before (the backup queue), then
"create an element for a token" (`create_for_token`: the counter, the
microtask checkpoint, which does nothing while a script runs, an element
queue around "create an element" with the synchronous flag and the token's
attributes through `dom::attrs::set_attribute`), then an element queue
around `EngineHost::finish_custom_element`, popped and invoked. The listener
checkpoints are on while no script runs, so the microtasks of a callback run
after it (case `parser-sync`). With the scripts stopped, after a termination,
or without a runtime (`DocumentState::run_parser`, `HtmlParser::run_to_end`),
the placeholder is inserted with the token's attributes. The parser's
reports of a failed check use `errors::report_host_error_at` with the
document's URL and 0:0 and no "Failed to execute" prefix (measured).

**The pause for reactions.** HTML pushes an element queue only around the
insertion of a new element; the adoption agency's moves, `reparent_children`
and `remove_from_parent` go to the backup element queue. The mutation sink
notes an enqueue with an empty reactions stack (`Reactions::parser_wanted`)
and the dispatcher asks the document's parser to pause
(`Document::request_parser_pause`, a no-op without a running parser); at the
pause (`ParseStep::Reactions`) the web layer invokes the backup queue. Inside
`write` the glue's `[CEReactions]` scope holds the reactions, so written text
does not pause for them. Measured (case `parser-sync-adoption`, Chromium 148,
three equal runs): for `<b>1<p>2<x-a></x-a>3</b>` Chromium runs the
disconnected and connected callbacks of the first move (the `p` into `body`)
inside the `</b>` token, before the later moves, and those of the moves into
the new `b` from the backup queue after the next token. A pause between
tokens cannot split them: swb runs all four callbacks after the token (the
first pair sees the final parent `b`, the second pair runs before the next
token). Listed in `CE_DEPARTURES`.

**A handle whose element left the arena.** A script or a constructor can
adopt an element that is open in the parser into another document (a
frame's: `Document::take_subtree` leaves the id as an empty detached
comment). Chromium keeps parsing into the element in the other document.
The parser's arena is separate, so swb departs: every sink method treats a
handle that names a comment as gone (`is_gone`, tested only after the first
`take_subtree` of the arena, `Document::subtrees_taken`; no cost for the
parse of a page without one: callgrind, Wikipedia JS off, base against fix
parse 261,602,777 → 261,625,151 instructions, +0.009 %). `elem_name` gives
the name `div`; appends of nodes and text to it, `reparent_children` into it
and a form pointer to it do nothing; `get_template_contents` gives a fresh
detached fragment. A custom element whose insertion goes to such a handle is
dropped without its construction: no constructor runs for the elements that
the parser drops, and a placeholder that waits ends the wait
(`Sink::drop_insertion`). The rest of the page is parsed as before (tests:
`a_handle_whose_element_left_the_arena_drops_what_the_parser_adds`, engine
test `an_open_element_that_a_script_adopts_into_a_frame_loses_the_rest_of_its_parse`,
hostile case `ce-parser-adopted-open-element`).

**The nesting level of the parser.** A constructor that makes a new instance
of its own element, started by the parser, runs 44 times in Chromium and 43
when a script started it (measured, cases `parser-depth-limit`,
`parser-depth-limit-conn`, `parser-depth-limit-ctor`, three equal runs): the
parser's own invocation is not nested. `start_parser_level` raises the limit
of `Reactions` by one while `parser_custom_element` and `parser_reactions`
run.

**The report of a parser constructor's exception.** A thrown value that is
not an error object (a primitive, a `DOMException`) is reported at the
document's URL, line 0, column 0 (measured, cases `parser-sync-throw-primitive`
and `parser-sync-throw-domexception`; `Error` objects keep the place of their
stack). `createElement` keeps the place of the throw. (Backlog: the
`window.onerror` message of a thrown `DOMException` is `Uncaught
[NotFoundError: zz]` in Chromium, `Uncaught NotFoundError: zz` in swb, also
for `createElement`.)

**The counter.** `Registry::throw_on_dynamic_markup` (the registry belongs
to the window's document). `write`, `writeln`, `open` and `close` of the
window's document throw `InvalidStateError` first while it is above 0;
`writeln`'s text names `write()` (measured, case `parser-sync-writeln`).

**The backup-queue upgrade of parsed elements.** No code had to go: 4b's sink
upgrades an `undefined` element with a defined name at its insertion, and
since 4c the parser inserts no such element except in the fallbacks above
(a termination, stopped scripts, a limit), where the upgrade from the backup
queue remains the answer.

**Measured cases** (Chromium 148, three equal runs of the whole file; the
file has 63 cases and 145 queries): `parser-sync-adoption` (above),
`parser-sync-contexts` (template contents, SVG, `foreignObject`,
`annotation-xml`, foster parenting, `textarea`, the adoption agency around a
custom element with a `div`), `parser-sync-select` (a custom element in
`select` is constructed and kept), `parser-sync-writeln`,
`parser-sync-reentrant` (the microtasks of a constructor run before the next
constructor; a constructor that defines another name upgrades the earlier
element of that name inside the call, and the parser constructs the later
one; a constructor that removes its parent: the parser goes on in the removed
element). With the four cases of the ADR, all match except the one departure.

**Hostile cases** (JavaScript on, all `ok`): `ce-parser-100000` (100,000
parsed elements with a definition before the markup: 100,000 pauses,
constructions and connected callbacks, 1.3 s, 345 MiB; peak RSS of `swb
--headless --js --dump-boxes` for 100,000 elements without attributes: 302
MiB parsed after their definition, 305 MiB upgraded at a `define` after the
markup, 273 MiB without a definition, so the placeholders and the alias
table cost little), `ce-parser-nested-100000` (100,000 nested elements without end tags,
2.6 s, 257 MiB), `ce-write-in-constructor` (10,000 constructors that call
`write`, `writeln`, `open` and `close` 25 times each: 1,000,000
`InvalidStateError`s, nothing written, 1.8 s), `ce-parser-define-remove`
(each of 10,000 constructors defines the next name, removes its parent and
an earlier element, and inserts a new element elsewhere: 0.7 s),
`ce-parser-adopted-open-element` (a script adopts the open `div` into
a frame's document, 10,000 elements with children follow: 0.6 s, 82 MiB).

**Performance.** No definition: one read of the pause cell and one test of
the token kind per token, one test of the defined names (an `Option`) per
created element, one test of a `Cell` per handle of the other sink methods
(the alias table) and of the pause cell per insertion. Callgrind, release
builds, `swb --headless --replay fixtures/js/NAME --test-fonts --size
1280x800 --virtual-time [--js] --bench 3 URL`, base a794c1f against 4c
(the final code; total instructions, and the inclusive cost of
`HtmlParser::resume`, the parse):

| Fixture | Total base → 4c | Parse base → 4c |
|---|---|---|
| Wikipedia, JS off | 2,109.0 M → 2,112.1 M (+0.15 %) | 259.9 M → 261.6 M (+0.66 %) |
| Wikipedia, JS on | 2,018.9 M → 2,021.2 M (+0.11 %) | 286.6 M → 288.5 M (+0.67 %) |
| GitHub, JS off | 5,258.0 M → 5,261.9 M (+0.08 %) | 162.7 M → 164.2 M (+0.93 %) |
| GitHub, JS on | 9.27 to 10.95 G in runs of either binary | 173.7 M → 175.7 M (+0.96 to +1.19 %) |

The totals are within the budgets (+0.3 % JS off, +1 % JS on); GitHub's
total with JavaScript on varies by 15 % between runs of one binary (work that
depends on the time limits), so its row gives only the parse, which varies
by 0.2 % between runs. The parse costs 0.7 to 1.2 % more: the token sink's
read and the tests in the sink, and a different inlining of html5ever's
tokenizer and tree builder around the new token sink type. A first version
resolved the handle in `elem_name` (+2.6 % for the parse of Wikipedia); the
recorded insertion's test is inline, its body out of line.

## Amendment: M26 step 5 (2026-12-27): customized built-in elements and `ElementInternals`

The fork swb-macos (ADR 0173 there) had both; swb took its code and measured every
behaviour again in Chromium 148 (`tools/probes/dom-custom-built-ins.json`,
`crates/engine/tests/dom_custom_built_ins.rs`). This amendment replaces the bullets of section 9
that left them out.

**Customized built-in elements.** `define(name, ctor, { extends })` takes `extends` (null is no
value) with the checks of Chromium: a valid custom element name, or an element name whose
interface is `HTMLUnknownElement`, throws `NotSupportedError`. The definition has the local name
that it extends (`Definition::extends`); its `name` is the `is` value. "Look up a custom element
definition" finds a definition by the local name (autonomous) or by the `is` value together with
the local name.

- The `is` value is kept beside the node, in a table of the arena (`Document::is_value`;
  `swb-dom` `custom.rs`), not in the attribute: few elements have one. It comes from the `is`
  attribute of the parser's token, from the `is` option of `createElement()` and
  `createElementNS()` (a string in the place of the options means nothing), and it goes with
  clones, `importNode()`, fragments of `innerHTML`, adoption and moves between arenas. It does
  not change afterwards, also when the attribute does. A copy that is made with the clone steps
  has it. An HTML element with an `is` value starts `undefined` whatever its name, so
  `:defined` is false until a definition upgrades it.
- `outerHTML` and the serializer write the value as `is="…"` first among the attributes when
  the element has no `is` attribute (measured: Chromium puts it before the others).
- "Create an element" for a definition that extends makes the element with the interface of its
  local name, then upgrades it at once (synchronous flag) or, for the parser, as for autonomous
  elements (section 8: the defined names of the document are a map from the name to the
  extended local name, `Document::defines_element`). The constructor checks that its base class
  is the interface of the local name (`Illegal constructor: localName does not match the HTML
  element interface`).
- `customElements.upgrade()`, `whenDefined()`, `getName()` and `get()` work with the names of
  customized built-in elements; a definition that extends does not take part in forms
  (`formAssociated` is ignored for it), and `attachInternals()` throws for it (Chromium).

**`ElementInternals`.** `attachInternals()` is on `HTMLElement`; `ElementInternals` has
`form`, `labels`, `willValidate`, `validity`, `validationMessage`, `checkValidity()`,
`reportValidity()`, `setFormValue()`, `setValidity()`, `shadowRoot`, `states` and the ARIA
members as plain values (`null` until set; no element references: `ariaControlsElements` and
the like are left out, as in `aria.idl`). The IDL is `element-internals.idl`.

- What an element keeps is in the DOM arena (`swb_dom::ElementInternals`, `internals.rs`), in
  a table beside the nodes: the `attached` flag, the custom states, the validity flags
  (bit `i` is member `i` of `ValidityStateFlags`), the message and the ARIA values. The
  submission value is in the engine (`forms/custom.rs`) because forms read it. The objects
  (`ElementInternals`, `CustomStateSet`) only name their element and are `[SameObject]` slots
  that move with a node into another document (`state/moved.rs`).
- Limits (what a page can store): 4,096 states and 1 MiB of text per element and 64 MiB of text
  per arena; a change over a limit is dropped with a warning, and an element that comes from
  another arena loses its texts if the arena is full. Submission values: 64 MiB per document
  with a running total; at the limit the elements outside the document lose theirs, and if
  that is not enough `setFormValue()` ends the task like the other limits of scripts. The
  value of a script-held element that is not inserted yet counts as "outside the document":
  it can be dropped, and `setFormValue()` then reads back nothing. A `FormData` value over
  the limit ends the task before its bytes are copied (the sizes are summed first).
- A change of the children in a tree outside the document costs no walk of the subtree when
  it holds no form-associated element: the document keeps the set of its upgraded
  form-associated elements, and the sink walks up from them, in turn with a doubling budget
  against the walk of the subtree. A page can build a deep detached tree bottom-up.
- Form-associated custom elements (`static formAssociated`): the element data have a flag
  (`ElementData::is_form_associated`) that the constructor's upgrade sets. The form owner
  (`form` attribute, nearest `form` ancestor), listed and labelable element lists,
  `:disabled` and `:enabled` (the attribute `disabled` or a disabled fieldset ancestor),
  `:valid`/`:invalid`, `FormData`, the entry list of a submission (the value under the element's
  `name`; a `FormData` value adds its entries as they are), constraint validation (an invalid
  element blocks `requestSubmit()` and `checkValidity()` of its form, fires `invalid`) and
  `reset()` work as for the built-in controls. `readonly` and `datalist` bar an element from
  validation.
- The callbacks `formAssociatedCallback`, `formDisabledCallback` and `formResetCallback`
  (`formStateRestoreCallback` is read, never called: swb restores no form state). The mutation
  sink (`custom_elements/forms.rs`) keeps the form owner and the disabled state that each
  element last had and computes them again for the elements that a change can concern: the
  nodes that came or went, the elements whose `form` attribute names one of the ids that
  came or went (an index by the hash of the attribute value), and the controls below a
  fieldset whose `disabled` changed. The cost of a change does not grow with the number of
  custom elements (unit test `many_controls_are_linear`; hostile case
  `ce-internals-100000-form-controls-with-changes`). The order of the callbacks is measured in
  Chromium 148: the elements below a node that came or went get `formAssociatedCallback`
  after `disconnectedCallback` and `connectedCallback`; the elements that name a form that came
  or went through their `form` attribute get it before them; the form callback comes before
  the disabled callback.
- `:state(<ident>)` (`PseudoClass::CustomState`; `swb-css`): the element matches if its
  `states` has the string. A change of the states restyles like a change of `:defined`
  (a dependency on the `DEFINED` state); `CSS.supports('selector(:state(x))')` is true;
  the legacy `:--x` form is not accepted (Chromium 148).

**Departures from Chromium 148** (`DEPARTURES` of the test): `define()` with `extends` of
`fencedframe` or `geolocation` throws, because swb has no such interfaces; `formStateRestoreCallback`
is never called; `reportValidity()` shows no bubble; the values of the ARIA members are not read
by swb's own accessibility code (it has none).

Section 12's list of tests gains `dom_custom_built_ins.rs` (the probe file
`dom-custom-built-ins.json`: the fork's two pages and the cases `submit-log`, `form-callbacks`,
`state-selector`, `define-extends`, `is-values` and `moved-internals`), the unit tests of
`swb-dom` (`internals.rs`, `custom.rs`), `swb-css` (`:state()` parse and serialization),
`custom_elements/forms.rs`, `forms/custom.rs` (the entry list, the totals), and the hostile cases
of `hostile_cases/custom_internals.py`.
