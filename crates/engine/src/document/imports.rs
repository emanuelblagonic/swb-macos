//! The loads of the style sheets of `@import` rules (CSS Cascade 5 section 2.1,
//! <https://www.w3.org/TR/css-cascade-5/#import-processing>; ADR 0193).
//!
//! The rule owns its sheet (`swb_style::cssom::sheet::imports`); this module asks for
//! the texts. When a sheet of the document gets its rules, its new `@import` rules start
//! their requests, and an imported sheet that arrives starts those of its own rules.
//! Rules that wait for the same URL share one request. The slot of the `style` or `link`
//! element counts what is on its way (`resources::SlotImports`):
//!
//! - The sheet of a `link` applies, and is in `document.styleSheets`, when all its imports
//!   have ended; the rules of a `style` apply at once and those of its imports as they
//!   arrive (measured in Chromium).
//! - A sheet that the parser inserted blocks scripts and the first rendering until then.
//! - The element gets its `load` event then; `error` if an import of the sheet itself
//!   failed (not if one of an imported sheet did; measured).

use std::any::Any;
use std::cell::RefCell;
use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash as _, Hasher as _};
use std::rc::{Rc, Weak};
use std::sync::Arc;

use encoding_rs::Encoding;
use swb_dom::{NodeId, QuirksMode};
use swb_net::{
    ByteBudget, Destination, NetError, ReferrerSource, Request, Reservation, Response,
    ResponseKind, Url,
};
use swb_style::cssom::sheet::{
    self, ImportedCss, ImportedText, Rule, SheetRef, StyleSheet, estimate_style_bytes,
};

use super::DocumentState;
use super::loads::SheetText;
use crate::resources::{Pending, SheetSource};

/// The most bytes of the parsed imported sheets of a document
/// ([`estimate_style_bytes`]; a sheet of short rules takes about twice that with its place in
/// the stylist). A small page can import a large sheet many times, and sheets that import two
/// others each grow without end.
const MAX_IMPORTED_BYTES: usize = 96 << 20;

/// What an imported sheet counts for besides its rules.
const IMPORT_BYTES: usize = 2048;

/// The most sheets that import each other in a row (the stylist recurses along them). A
/// server can make a chain without end.
const MAX_IMPORT_DEPTH: usize = 32;

/// The most (estimated) bytes of the parsed sheets of shadow trees that have imports. Shadow
/// trees with the same sheets parse them once, but not these, as each rule has a sheet of its
/// own. What does not fit has no imports. The parsed sheets of shadow trees and of scripts
/// have 128 MiB together (`MAX_SCRIPT_STYLE_BYTES`), and without room there a sheet is empty.
const MAX_SHADOW_SHEET_BYTES: usize = 32 << 20;

/// From this many lookups on, an index of the sheets is worth it.
pub(super) const MANY_SHEETS: usize = 16;

/// The loads of a document's imported sheets.
#[derive(Debug)]
pub(crate) struct ImportLoads {
    /// The rules that wait for the sheet at a URL (without its fragment).
    waiting: HashMap<Url, Vec<Waiting>>,
    budget: Arc<ByteBudget>,
    /// For the parsed sheets of shadow trees, [`MAX_SHADOW_SHEET_BYTES`].
    shadow_sheets: Arc<ByteBudget>,
    /// Whether the texts (by hash) of the sheets of shadow trees have imports.
    texts: HashMap<u64, bool>,
}

/// An `@import` rule that waits for its sheet.
#[derive(Debug)]
struct Waiting {
    /// The `style` or `link` element, and its sheet.
    owner: NodeId,
    root: Weak<RefCell<StyleSheet>>,
    rule: Weak<RefCell<Rule>>,
    /// The URL with its fragment.
    url: Url,
    /// True if the rule is in the element's sheet itself.
    direct: bool,
    /// The encoding of the sheet with the rule, for a sheet that does not tell its own.
    encoding: &'static Encoding,
}

impl Default for ImportLoads {
    fn default() -> Self {
        ImportLoads {
            waiting: HashMap::new(),
            budget: ByteBudget::new(MAX_IMPORTED_BYTES),
            shadow_sheets: ByteBudget::new(MAX_SHADOW_SHEET_BYTES),
            texts: HashMap::new(),
        }
    }
}

impl ImportLoads {
    /// Forgets the rules that wait (their requests were cancelled).
    pub(super) fn cancel(&mut self) {
        self.waiting.clear();
    }
}

/// Takes `bytes` of `budget`; `None`, with a warning once, if it has less.
fn reserve(budget: &Arc<ByteBudget>, bytes: usize) -> Option<Arc<Reservation>> {
    let held = Reservation::new(budget, bytes);
    if held.is_none() && budget.warn_once() {
        log::warn!("the document imports too many style sheets; some are left out");
    }
    held
}

impl DocumentState {
    /// [`DocumentState::start_sheet_imports`] for all sheets.
    pub(super) fn start_all_imports(&mut self) {
        if self.sheets.len() > MANY_SHEETS {
            self.sheets.index_owners();
        }
        for index in 0..self.sheets.len() {
            self.start_sheet_imports(index);
        }
    }

    /// True if the imports of the sheet at `index` load. A sheet of a shadow tree is parsed
    /// for them, which has a limit.
    fn loads_imports(&mut self, index: usize) -> bool {
        let Some(slot) = self.sheets.cssom_slot(index) else {
            return false;
        };
        let Some(css) = slot.css().filter(|css| sheet::may_import(css)) else {
            return false;
        };
        if slot.scope == NodeId::DOCUMENT {
            return true;
        }
        let mut hasher = DefaultHasher::new();
        css.hash(&mut hasher);
        let texts = &mut self.imports.texts;
        let has = texts.entry(hasher.finish());
        if !*has.or_insert_with(|| sheet::has_imports(css)) {
            return false;
        }
        let held = reserve(&self.imports.shadow_sheets, estimate_style_bytes(css));
        let fits = held.is_some();
        slot.imports.own = held;
        fits
    }

    /// Starts the imports of the sheet of the slot at `index` if its text is new, and
    /// queues the `load` event if nothing is on its way.
    pub(super) fn start_sheet_imports(&mut self, index: usize) {
        let Some(slot) = self.sheets.cssom_slot(index) else {
            return;
        };
        let (owner, encoding) = (slot.owner, slot.encoding);
        if !slot.take_new_text() {
            return;
        }
        if self.loads_imports(index)
            && let Some(sheet) = self.cssom_sheet(index)
        {
            self.start_imports(owner, &sheet, encoding);
        }
        if let Some(slot) = self.sheets.cssom_slot(index) {
            let ended = slot.imports.take_end();
            self.imports_ended(owner, ended);
        }
    }

    /// A script inserted an `@import` rule into `sheet`: a sheet of the document, or one
    /// that it imports. Rendering and scripts do not wait for it.
    pub(super) fn import_inserted(&mut self, sheet: &SheetRef) {
        let Some(owner) = sheet::root_sheet(sheet).borrow().owner else {
            return;
        };
        let Some(slot) = self.sheets.of(owner) else {
            return;
        };
        let encoding = slot.encoding;
        slot.blocks_scripts &= slot.is_loading();
        self.start_imports(owner, sheet, encoding);
        if let Some(slot) = self.sheets.of(owner) {
            let ended = slot.imports.take_end();
            self.imports_ended(owner, ended);
        }
    }

    /// Queues the event of the element `owner` if its imports have `ended` (true: all
    /// loaded).
    fn imports_ended(&mut self, owner: NodeId, ended: Option<bool>) {
        if let Some(ok) = ended {
            self.sheet_event(owner, ok);
        }
    }

    /// Starts the requests of the new `@import` rules of `sheet`, a sheet in `encoding`:
    /// that of the element `owner` or one that it imports.
    fn start_imports(&mut self, owner: NodeId, sheet: &SheetRef, encoding: &'static Encoding) {
        // A script can have taken the rule of an outer sheet away.
        let root = sheet::root_sheet(sheet);
        let Some(slot) = self.sheets.of(owner).filter(|slot| slot.owns(&root)) else {
            return;
        };
        let root = Rc::downgrade(&root);
        let new = sheet::take_new_imports(sheet);
        // The rules of one sheet have the same sheets around them.
        let Some(chain) = new.first().map(|import| import.chain.clone()) else {
            return;
        };
        let direct = chain.is_empty();
        let base = chain.first().map_or(&slot.base_url, |(_, url)| &**url);
        let base = base.clone();
        // The document is the referrer of the imports of a `style` element.
        let mut around = match &slot.source {
            SheetSource::Inline => vec![self.url.clone()],
            SheetSource::Link(url) => vec![url.clone(), slot.base_url.clone()],
        };
        let in_document = direct && slot.source == SheetSource::Inline;
        let referrer = (!in_document).then(|| base.clone());
        let depth = chain.len();
        around.extend(
            chain
                .into_iter()
                .flat_map(|(url, to)| [url, Url::clone(&to)]),
        );
        for url in &mut around {
            url.set_fragment(None);
        }
        // Many rules, and the look for the slot of each would be linear.
        let (mut started, mut ended, mut failed) = (0, 0, false);
        for import in new {
            let Ok(url) = base.join(import.url.trim()) else {
                continue;
            };
            let mut target = url.clone();
            target.set_fragment(None);
            if around.contains(&target) {
                log::debug!("@import of {target} inside itself");
                continue;
            }
            if depth >= MAX_IMPORT_DEPTH {
                log::warn!("@import nested {MAX_IMPORT_DEPTH} deep; {target} is not loaded");
                continue;
            }
            if !self.may_load_resource(&target) {
                ended += 1;
                failed |= direct;
                sheet::set_imported(&import.rule, self.no_sheet(url));
                continue;
            }
            started += 1;
            let waiting = self.imports.waiting.entry(target.clone()).or_default();
            waiting.push(Waiting {
                owner,
                root: Weak::clone(&root),
                rule: Rc::downgrade(&import.rule),
                url,
                direct,
                encoding,
            });
            if waiting.len() == 1 {
                self.request_import(target, referrer.clone());
            }
        }
        if let Some(slot) = self.sheets.of(owner) {
            slot.imports.on_the_way += started;
            slot.imports.due |= started + ended > 0;
            slot.imports.failed |= failed;
        }
    }

    /// Starts the request of the imported sheet at `url` for a rule of the sheet at
    /// `referrer` (`None`: of a `style` element). The policy is that of the response with
    /// that sheet, else that of the document (measured).
    fn request_import(&mut self, url: Url, referrer: Option<Url>) {
        #[cfg(test)]
        self.load_log.push(format!("import {url}"));
        let mut request = Request::get(url.clone(), Destination::Style);
        if let Some(sheet) = referrer {
            request.referrer_policy = self.css_sources.policy_of(&sheet);
            request.referrer = ReferrerSource::Url(sheet);
        }
        self.share_request_download(&mut request);
        let id = self.start_recorded(request, "css", false);
        self.requests.pending.insert(id, Pending::Import { url });
    }

    /// The request of the imported sheet at `url` ended.
    pub(super) fn import_arrived(
        &mut self,
        url: &Url,
        result: Result<Response, NetError>,
        kind: ResponseKind,
    ) {
        let waiting = self.imports.waiting.remove(url).unwrap_or_default();
        if waiting.len() > MANY_SHEETS {
            self.sheets.index_owners();
        }
        let response = match result {
            Ok(response) if response.is_success() => Some(response),
            Ok(response) => {
                log::warn!("@import of {url} failed: HTTP {}", response.status);
                None
            }
            Err(e) => {
                log::warn!("@import of {url} failed: {e}");
                None
            }
        };
        // Sheets of different encodings can wait.
        let mut texts: HashMap<&'static Encoding, (ImportedCss, &'static Encoding)> =
            HashMap::new();
        for waiting in waiting {
            let Some(response) = &response else {
                let nothing = self.no_sheet(waiting.url.clone());
                self.import_ended(&waiting, nothing, None);
                continue;
            };
            let known = texts.get(waiting.encoding).cloned();
            let (css, encoding) = known.unwrap_or_else(|| {
                let SheetText { css, encoding } = self.sheet_text(response, kind, waiting.encoding);
                let text = (ImportedCss::new(css), encoding);
                texts.insert(waiting.encoding, text.clone());
                text
            });
            if let Some(imported) = self.imported_text(&waiting, css, response, kind) {
                self.import_ended(&waiting, imported, Some(encoding));
            } else {
                let nothing = self.no_sheet(waiting.url.clone());
                self.import_ended(&waiting, nothing, None);
            }
        }
    }

    /// The sheet of an import that did not load.
    fn no_sheet(&self, url: Url) -> ImportedText {
        ImportedText {
            css: ImportedCss::default(),
            origin_clean: super::cssom::origin_clean(&self.url, &url),
            base_url: url.clone(),
            url,
            quirks: false,
            counted: false,
            held: Vec::new(),
        }
    }

    /// The sheet `css` of `response` for a rule that waits; `None` if the document has too
    /// much of them, or if nobody waits any more.
    fn imported_text(
        &mut self,
        waiting: &Waiting,
        css: ImportedCss,
        response: &Response,
        kind: ResponseKind,
    ) -> Option<ImportedText> {
        let quirks = self.dom.quirks_mode == QuirksMode::Quirks;
        let origin_clean = super::cssom::is_readable(&self.url, &response.url, kind);
        let slot = self.sheets.of(waiting.owner)?;
        // Shadow trees with the same sheets parse them once (`document/shadow_styles.rs`),
        // but not those with imports; and what they parse counts in the style memory.
        let in_shadow_tree = slot.scope != NodeId::DOCUMENT;
        let parsed = !in_shadow_tree || css.may_import();
        let rules = css.style_bytes();
        let bytes = IMPORT_BYTES + if parsed { rules } else { 0 };
        let mut held: Vec<Arc<dyn Any>> = Vec::with_capacity(3);
        if in_shadow_tree && parsed {
            held.push(reserve(&self.imports.shadow_sheets, rules)?);
        }
        // The style sheets of all frames of a page together, by their text.
        if let Some(budget) = &self.style_budget {
            held.push(reserve(budget, css.text().len())?);
        }
        held.push(reserve(&self.imports.budget, bytes)?);
        Some(ImportedText {
            css,
            url: waiting.url.clone(),
            base_url: response.url.clone(),
            origin_clean,
            quirks,
            counted: in_shadow_tree || slot.script_made,
            held,
        })
    }

    /// Gives the rule of `waiting` its sheet, in `encoding` (`None`: the load failed), and
    /// starts the imports of that sheet.
    fn import_ended(
        &mut self,
        waiting: &Waiting,
        text: ImportedText,
        encoding: Option<&'static Encoding>,
    ) {
        let imports = text.css.may_import();
        let rule = waiting.rule.upgrade();
        if let Some(rule) = &rule {
            sheet::set_imported(rule, text);
        }
        let owner = waiting.owner;
        // The element can have another sheet now, or be gone.
        let Some(root) = waiting.root.upgrade() else {
            return;
        };
        let Some(slot) = self.sheets.of(owner).filter(|slot| slot.owns(&root)) else {
            return;
        };
        // False if a script took the rule away, or that of a sheet around it.
        let attached = rule
            .as_ref()
            .and_then(sheet::parent_sheet)
            .is_some_and(|sheet| Rc::ptr_eq(&sheet::root_sheet(&sheet), &root));
        slot.imports.failed |= attached && waiting.direct && encoding.is_none();
        if imports
            && attached
            && let (Some(rule), Some(encoding)) = (&rule, encoding)
            && let Some(sheet) = sheet::imported_sheet(rule)
        {
            self.start_imports(owner, &sheet, encoding);
        }
        if let Some(slot) = self.sheets.of(owner) {
            slot.imports.on_the_way = slot.imports.on_the_way.saturating_sub(1);
            // Without an event if a script removed the rule (measured).
            if !attached && slot.imports.on_the_way == 0 {
                slot.imports.due = false;
            }
            let ended = slot.imports.take_end();
            self.imports_ended(owner, ended);
        }
        self.invalidate_sheet_of(owner);
    }
}
