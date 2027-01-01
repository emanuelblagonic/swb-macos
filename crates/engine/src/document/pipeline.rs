//! The rendering pipeline of a document: style, layout, display list and
//! raster, with per-stage timings, and their invalidation (ADR 0028
//! section 9). Each stage runs when something needs it (a frame, a query)
//! and its input changed; a flush after no change does nothing. A query of
//! a script that needs the style of one element while the styles are
//! outdated computes that element and its ancestors only
//! ([`DocumentState::query_element_style`]). The runs are counted in
//! [`DocumentState::flushes`], those that script queries force apart.
//!
//! After a change of the element states or of the DOM the styles are not
//! dropped but restyled in part (`run_targeted`: ADR 0041 for states, ADR
//! 0042 for DOM changes): after DOM changes the old map waits as
//! `stale_styles` and the layout as `kept_layout` (`invalidate_styles_for_dom`,
//! `set_layout_aside`, `restore_layout`), and the next style computation
//! restyles only what the recorded changes affect, or falls back to a full
//! restyle.

use std::sync::Arc;
use std::time::Instant;

use swb_css::MediaEnvironment;
use swb_layout::{BoxContent, FragmentRef, LayoutInput, LayoutMemory, Point};
use swb_net::Url;
use swb_paint::{DisplayList, NoHighlights, Pixmap, RasterParams, Scrolling};
use swb_text::FontContext;

use super::changes::SheetChanges;
use super::{DocumentState, ScrollTarget};
use crate::forms::{ControlType, InputType, LayoutControls, display_offset};
use crate::frames::Frames;
use crate::frames::paint::FrameSource;
use crate::page::RestylePaths;
use crate::selection::Highlight;

/// The most layout passes of one [`DocumentState::update_layout`]: web
/// fonts that are already loaded make layout run again.
const MAX_LAYOUT_PASSES: usize = 4;

/// The most extra style and layout runs of one
/// [`DocumentState::update_layout`] for container queries (ADR 0038
/// section 4): N nested containers whose queries size the next container
/// need N + 1 layouts; at the bound the last styles and their layout stay,
/// and the next update goes on from the sizes of that layout. The font loop
/// ([`MAX_LAYOUT_PASSES`]) runs inside each of these runs, so one update
/// does at most (1 + `MAX_CONTAINER_PASSES`) * `MAX_LAYOUT_PASSES` = 20
/// layouts and 1 + `MAX_CONTAINER_PASSES` = 5 style runs. The bounds stay
/// apart: the font loop repeats only when a loaded font file was reused
/// by another face, a container pass only when a query result changes; a
/// shared bound would let one of them starve the other, and the worst case
/// needs a page that makes both loop.
pub(crate) const MAX_CONTAINER_PASSES: u32 = 4;

/// The most style runs of one [`DocumentState::update_font_units`]: the
/// measures depend on the font properties only, so the styles of the first
/// run use the measures that the run needs; the second run is for a font
/// that the new styles select.
const MAX_FONT_UNIT_PASSES: usize = 2;

/// The content boxes of the query containers of `fragments` whose box size
/// containment applies to (ADR 0038): one walk of the fragment tree.
fn container_sizes(
    fragments: &swb_layout::FragmentTree,
    styles: &swb_style::StyleMap,
) -> swb_style::ContainerSizes {
    let mut sizes = swb_style::ContainerSizes::new();
    fragments.walk(|fragment, _| {
        if let FragmentRef::Box(b) = fragment
            && let Some(node) = b.node
            && b.pseudo.is_none()
            && let Some(style) = styles.get(node)
            && style.is_query_container()
            && style.size_containment_applies()
        {
            let content = b.content_rect();
            sizes.insert(node, content.width, content.height);
        }
    });
    sizes
}

/// The change that a targeted restyle follows, which decides its counters,
/// its log text and the follow-up of the layout.
#[derive(Clone, Copy, PartialEq, Eq)]
enum RestylePath {
    /// A change of the element states (ADR 0041).
    State,
    /// DOM changes, and the state changes since the styles (ADR 0042).
    Dom,
    /// The sizes that a layout gave the query containers (ADR 0198).
    Containers,
}

impl RestylePath {
    /// The cause as the debug log words it.
    fn cause(self) -> &'static str {
        match self {
            RestylePath::State => "a state change",
            RestylePath::Dom => "DOM changes",
            RestylePath::Containers => "a container pass",
        }
    }
}

/// What a targeted restyle leaves of the layout (ADR 0044 section 9).
enum LayoutAfter {
    /// No style changed: the layout stays as it is.
    Keep,
    /// A style changed in a way that can change the layout: it goes.
    Drop,
    /// Only paint properties changed: the layout stays, the fragments get
    /// the new styles and the display list is built again.
    Paint(swb_style::PaintChanges),
}

/// What [`DocumentState::render_in_strips`] draws.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Rendering {
    /// The viewport at the document's scroll offset, with the scroll
    /// indicators of the viewport.
    Viewport,
    /// The page from its top-left corner, without the viewport's scroll
    /// indicators (full-page screenshots).
    Page,
}

impl DocumentState {
    /// Drops the stylist, the styles and everything after them (the
    /// stylist is dirty). The parsed sheets stay. When only sheets changed, see
    /// [`DocumentState::invalidate_document_sheets`].
    pub(crate) fn invalidate_style(&mut self) {
        self.stylist = None;
        self.web_fonts.env = None;
        self.invalidate_styles();
    }

    /// The rules of the sheets of shadow trees are dirty (their elements'
    /// sheets and their adopted ones), and those of the document's own sheets
    /// are not (ADR 0197): the document's stylist stays, and the next style
    /// computation replaces the scoped stylists that changed and restyles what
    /// they reach.
    pub(crate) fn invalidate_shadow_sheets(&mut self) {
        if self.stylist.is_none() {
            self.invalidate_style();
            return;
        }
        self.scopes_dirty = true;
        self.invalidate_styles_for_dom();
    }

    /// The sheet of the element `owner` changed: the rules of its tree are
    /// dirty.
    pub(super) fn invalidate_sheet_of(&mut self, owner: swb_dom::NodeId) {
        let scope = self.sheets.of(owner).map(|slot| slot.scope);
        if scope.is_some_and(|scope| scope != swb_dom::NodeId::DOCUMENT) {
            self.invalidate_shadow_sheets();
        } else {
            self.invalidate_document_sheets();
        }
    }

    /// Drops the styles and everything after them (the styles are dirty);
    /// the next computation is a full restyle (with the old map's
    /// custom-property maps reused). The old map stays as the stale map and
    /// `styles_full` forbids the targeted restyle; for the targeted case see
    /// [`DocumentState::invalidate_styles_for_dom`].
    pub(crate) fn invalidate_styles(&mut self) {
        self.stash_styles();
        self.styles_full = true;
        self.clear_element_styles();
        self.invalidate_layout();
    }

    /// Makes the styles dirty after the DOM changes recorded in
    /// `dom_changes` (ADR 0042 section 3): the old map is kept for the
    /// targeted restyle, and the layout stays while every change is an
    /// attribute that only the style system reads (section 6).
    pub(crate) fn invalidate_styles_for_dom(&mut self) {
        self.stash_styles();
        self.clear_element_styles();
        if self.styles_full || !self.dom_changes.layout_free() {
            self.invalidate_layout();
        } else {
            self.set_layout_aside();
        }
    }

    /// Invalidates what the DOM changes of one drain affect: the rules of the
    /// sheets that changed (`sheets`), and the styles for a targeted restyle if
    /// a change is in the document.
    pub(super) fn invalidate_for_batch(&mut self, sheets: SheetChanges, in_document: bool) {
        if sheets.base_url {
            self.invalidate_style();
            return;
        }
        if sheets.document {
            self.invalidate_document_sheets();
        }
        if sheets.shadow {
            self.invalidate_shadow_sheets();
        }
        if sheets.document || sheets.shadow {
            return;
        }
        if in_document {
            self.invalidate_styles_for_dom();
        } else if self.styles.is_some() {
            // Changes outside the document only, with current styles: nothing
            // for a restyle to know.
            self.dom_changes.clear();
        }
    }

    /// Moves the styles aside as the stale map (the first one of a series
    /// of drains is the one that the recorded changes start from).
    fn stash_styles(&mut self) {
        if let Some(styles) = self.styles.take()
            && self.stale_styles.is_none()
        {
            self.stale_styles = Some(styles);
        }
    }

    /// Moves the layout and the display list aside while a restyle is
    /// pending (ADR 0042 section 6): readers see no layout and flush, and
    /// the restyle puts them back if no style changed
    /// ([`DocumentState::restore_layout`]). Only the first layout of a
    /// series of drains is kept.
    fn set_layout_aside(&mut self) {
        if self.kept_layout.is_some() || self.fragments.is_none() {
            return;
        }
        self.kept_layout = Some(Box::new(super::KeptLayout {
            fragments: self.fragments.take(),
            display_list: self.display_list.take(),
            used_boxes: self.used_boxes.take(),
            geometry: self.geometry.take(),
            client_rects: self.client_rects.take(),
            svg_geometry: self.svg_geometry.take(),
        }));
    }

    /// Puts back the layout that [`DocumentState::set_layout_aside`] kept.
    fn restore_layout(&mut self) {
        if let Some(kept) = self.kept_layout.take()
            && self.fragments.is_none()
        {
            let kept = *kept;
            self.fragments = kept.fragments;
            self.display_list = kept.display_list;
            self.used_boxes = kept.used_boxes;
            self.geometry = kept.geometry;
            self.client_rects = kept.client_rects;
            self.svg_geometry = kept.svg_geometry;
        }
    }

    /// An image arrived or failed: drops the display list. The next layout flush
    /// decides about the layout ([`DocumentState::check_arrived_images`]), once
    /// for all images that arrived until then.
    pub(super) fn image_arrived(&mut self) {
        self.images_arrived = true;
        self.display_list = None;
        if let Some(kept) = &mut self.kept_layout {
            kept.display_list = None;
        }
    }

    /// Drops the layout if images arrived since it was made and it read
    /// something of a natural size that is different now (ADR 0189).
    fn check_arrived_images(&mut self) {
        if !std::mem::take(&mut self.images_arrived) {
            return;
        }
        let Some(fragments) = &self.fragments else {
            return;
        };
        let stays = fragments.natural_uses.hold(&self.images);
        log::debug!("images arrived; the layout stays: {stays}");
        if stays {
            // The check mode compares it with a new one.
            self.paint_refreshed = true;
        } else {
            self.invalidate_layout();
        }
    }

    /// Drops the layout and the display list.
    pub(crate) fn invalidate_layout(&mut self) {
        self.kept_layout = None;
        self.fragments = None;
        self.paint_refreshed = false;
        self.display_list = None;
        self.used_boxes = None;
        self.geometry = None;
        self.client_rects = None;
        self.svg_geometry = None;
    }

    /// Drops the styles of single elements and pseudo-elements that
    /// queries computed.
    pub(crate) fn clear_element_styles(&mut self) {
        self.element_styles.clear();
        self.pseudo_styles.clear();
    }

    /// Recomputes the styles after a change of the element states, from
    /// the states of the last styles to the current ones: only the elements
    /// that the change can affect (ADR 0041), or the whole document when
    /// the targeted restyle cannot handle the change. The layout stays if no
    /// style changed.
    pub(crate) fn restyle(&mut self) {
        self.sync();
        let Some(mut old) = self.styles.take() else {
            return;
        };
        if let Some(layout) = self.run_targeted(&mut old, RestylePath::State) {
            self.styles = Some(old);
            self.after_targeted(layout, RestylePath::State);
            return;
        }
        self.compute_styles_from(Some(&old));
        if !self
            .styles
            .as_ref()
            .is_some_and(|new| new.same_styles(&old))
        {
            self.invalidate_layout();
        }
    }

    /// The counts of the restyle paths of `path`.
    fn restyle_counts(&mut self, path: RestylePath) -> &mut RestylePaths {
        match path {
            RestylePath::State => &mut self.flushes.state_restyles,
            RestylePath::Dom => &mut self.flushes.dom_restyles,
            RestylePath::Containers => &mut self.flushes.container_restyles,
        }
    }

    /// The targeted restyle of `path` on `map`, the styles for
    /// [`DocumentState::style_states`] (before the recorded DOM changes for
    /// [`RestylePath::Dom`], ADR 0042; ADR 0041 for [`RestylePath::State`]).
    /// `Some(layout)` if it brought `map` up to date for the current
    /// states and DOM (`layout` says what stays of the layout: it goes if a
    /// style changed in a way that can change the layout or, after DOM
    /// changes, a change can), `None` if the whole document must be
    /// restyled (then `map` is unchanged).
    fn run_targeted(
        &mut self,
        map: &mut swb_style::StyleMap,
        path: RestylePath,
    ) -> Option<LayoutAfter> {
        if path == RestylePath::Dom {
            self.refresh_forms();
            if self.stylist.is_some() {
                let env = self.media_environment();
                self.ensure_stylist(&env);
            }
        }
        if !self.stylist_is_current() || self.images.sources_outdated {
            self.restyle_counts(path)
                .fallback(swb_style::FullReason::OtherStates);
            if path == RestylePath::Dom {
                log::debug!("style: full restyle after DOM changes (stylist)");
            }
            return None;
        }
        let env = self.media_environment();
        let stylist = self.stylist.as_ref()?;
        let started = Instant::now();
        let inputs = swb_style::RestyleInputs {
            doc: &self.dom,
            stylist,
            env: &env,
            base_url: self.base_url.value(),
            sizes: &self.container_sizes,
        };
        // The owners of animations whose values can have changed (ADR 0044
        // section 3) are restyled with the change. A fallback to a full
        // restyle restyles them anyway.
        let mut marked = self.animations.borrow_mut().take_marked();
        marked.extend(std::mem::take(&mut self.owed_marks));
        let none = swb_style::DomChanges::default();
        let dom = match path {
            RestylePath::State | RestylePath::Containers => &none,
            RestylePath::Dom => &self.dom_changes,
        };
        // A restyle for the animation ticks alone is a style change event
        // only for the elements whose parent's style changed in it (ADR 0044
        // sections 3 and 20): the animated elements themselves start no
        // transition.
        let event = path != RestylePath::State
            || !self.style_states.changes(&self.states).is_empty()
            || !self.queried_styles.is_empty();
        let transitions = Some(swb_style::TransitionInputs {
            queried: Some(&self.queried_styles),
            inherited_only: !event,
        });
        let outcome = swb_style::restyle_animated(
            &inputs,
            &self.style_states,
            &self.states,
            dom,
            &marked,
            Some(&self.animations),
            transitions,
            map,
        );
        let (changed, restyled, image_urls, paint) = match outcome {
            swb_style::Restyle::Full(reason) => {
                log::debug!("style: full restyle after {} ({reason:?})", path.cause());
                self.restyle_counts(path).fallback(reason);
                return None;
            }
            swb_style::Restyle::Done {
                changed,
                restyled,
                image_urls,
                paint,
            } => (changed, restyled, image_urls, paint),
        };
        self.timings.style = started.elapsed();
        self.flushes.style(self.timings.style, self.in_query);
        let counts = self.restyle_counts(path);
        if restyled == 0 {
            counts.nothing = counts.nothing.saturating_add(1);
        } else {
            counts.targeted = counts.targeted.saturating_add(1);
        }
        counts.restyled_elements = counts.restyled_elements.saturating_add(restyled as u64);
        log::debug!("style: {:?}", self.timings.style);
        log::debug!(
            "targeted restyle after {}: {restyled} elements restyled",
            path.cause()
        );
        let layout_free = self.dom_changes.layout_free();
        self.style_states = self.states.clone();
        self.styles_stale = false;
        self.clear_element_styles();
        self.end_change_event();
        if path == RestylePath::Dom {
            self.dom_changes.clear();
        }
        #[cfg(debug_assertions)]
        self.check_targeted_restyle(map);
        for url in image_urls {
            if let Ok(url) = Url::parse(&url) {
                self.start_css_image(url);
            }
        }
        Some(if path == RestylePath::Dom && !layout_free {
            LayoutAfter::Drop
        } else if !changed {
            LayoutAfter::Keep
        } else if let Some(paint) = paint {
            LayoutAfter::Paint(paint)
        } else {
            LayoutAfter::Drop
        })
    }

    /// After a targeted restyle of `path` that left its map in `styles`:
    /// the canvas text color may have changed (a full restyle follows),
    /// else the layout goes if `layout` says so, is refreshed for paint
    /// properties, and after DOM changes is put back otherwise.
    fn after_targeted(&mut self, layout: LayoutAfter, path: RestylePath) {
        self.styles_serial += 1;
        self.finish_top_layer_removals();
        if self.frame && self.update_canvas_text() {
            self.compute_styles();
            self.invalidate_layout();
            return;
        }
        match layout {
            LayoutAfter::Drop => self.invalidate_layout(),
            LayoutAfter::Keep => {
                if path == RestylePath::Dom {
                    self.restore_layout();
                }
            }
            LayoutAfter::Paint(changes) => self.refresh_for_paint(&changes, path),
        }
    }

    /// A style change event ended: the styles that scripts read before it do not count any more.
    fn end_change_event(&mut self) {
        self.queried_styles.clear();
        self.animations.get_mut().end_change_event();
    }

    /// The elements that left the top layer are drawn there only while a transition keeps their
    /// `overlay` (ADR 0211).
    fn finish_top_layer_removals(&mut self) {
        let styles = self.styles.as_ref();
        self.dom.finish_top_layer_removals(|node| {
            styles.and_then(|s| s.get(node)).is_some_and(|style| {
                style.overlay == swb_style::Overlay::Auto
                    && style.display != swb_style::Display::None
            })
        });
    }

    /// The paint-only path (ADR 0044 section 9): the styles of the layout's
    /// fragments are replaced by the new styles, the display list goes (it
    /// is built again in full), and the caches of geometry go if a
    /// transform changed. The layout goes if the refresh cannot keep it.
    fn refresh_for_paint(&mut self, changes: &swb_style::PaintChanges, path: RestylePath) {
        if path == RestylePath::Dom {
            self.restore_layout();
        }
        let (Some(styles), Some(fragments)) = (&self.styles, &mut self.fragments) else {
            // No layout: the next one uses the new styles.
            return;
        };
        let started = Instant::now();
        match fragments.apply_paint_changes(changes, &self.dom, styles) {
            Ok(moved) => {
                log::debug!(
                    "paint-only refresh of {} styles: {:?}",
                    changes.styles.len(),
                    started.elapsed()
                );
                self.flushes.paint(started.elapsed());
                self.display_list = None;
                self.paint_refreshed = true;
                if moved {
                    self.geometry_moved();
                }
            }
            Err(reason) => {
                log::debug!("paint-only refresh not possible ({reason}): layout again");
                self.flushes.paint_fallbacks = self.flushes.paint_fallbacks.saturating_add(1);
                self.invalidate_layout();
            }
        }
    }

    /// A transform changed in the layout: the caches of the geometry that
    /// scripts read, of hit testing and of observers are outdated (they
    /// are keyed by the layout serial), and so are the ranges of the
    /// scroll containers.
    fn geometry_moved(&mut self) {
        self.layout_serial += 1;
        self.client_rects = None;
        if let Some(fragments) = &self.fragments {
            self.scrollers.update(&self.dom, fragments, self.view.scale);
        }
    }

    /// The engine's check mode (debug builds, tests only): after a targeted
    /// restyle, a full restyle must give the same result (ADR 0041 section
    /// 6). If sheets changed since the stylist was built, or shadow trees have
    /// sheets, the full restyle has a new stylist (ADR 0197, ADR 0198).
    #[cfg(debug_assertions)]
    fn check_targeted_restyle(&mut self, map: &swb_style::StyleMap) {
        if !super::restyle_check::enabled() {
            return;
        }
        let env = self.media_environment();
        let mut new = None;
        if (self.shadow_scopes.any() || self.flushes.sheet_updates > 0)
            && let Some(kept) = self.stylist.take()
        {
            let scopes = std::mem::take(&mut self.shadow_scopes);
            let sheets = std::mem::take(&mut self.styled_sheets);
            let flushes = self.flushes;
            self.ensure_stylist(&env);
            new = self.stylist.replace(kept);
            self.shadow_scopes = scopes;
            self.styled_sheets = sheets;
            self.flushes = flushes;
        }
        let Some(kept) = &self.stylist else {
            return;
        };
        if let Some(new) = &mut new {
            new.set_dark_canvas_text(kept.dark_canvas_text());
        }
        let full = swb_style::compute_styles_animated(
            &self.dom,
            new.as_ref().unwrap_or(kept),
            &env,
            &self.states,
            self.base_url.value(),
            &self.container_sizes,
            None,
            &self.animations,
            None,
        );
        if let Some(difference) = map.first_difference(&full) {
            panic!(
                "the targeted restyle of {} differs from a full restyle: {difference}",
                self.url.as_str()
            );
        }
        super::restyle_check::count();
    }

    /// The media environment of the document: the viewport, the scale,
    /// the color scheme and the scripting flag.
    pub(crate) fn media_environment(&self) -> MediaEnvironment {
        MediaEnvironment {
            viewport_width: self.view.viewport.width,
            viewport_height: self.view.viewport.height,
            device_pixel_ratio: self.view.scale,
            prefers_color_scheme: self.view.color_scheme,
            scripting: self.dom.scripting(),
            fullscreen: self.display_fullscreen,
            ..MediaEnvironment::default()
        }
    }

    /// Brings the styles up to date (a style flush): processes the DOM
    /// changes first. Rendering waits for stylesheets: until they are
    /// loaded, there are no styles.
    pub fn update_style(&mut self) {
        self.settle_animations();
        self.sync();
        // The SMIL values at the current time (ADR 0049): the changed
        // elements are marked for the restyle below. A flush for a
        // script's query is no frame.
        self.refresh_smil(!self.in_query);
        // The animated images in view at the current time (ADR 0056); a script's query
        // draws nothing. With painted frames the rendering update did it, within its work
        // limit.
        if !self.in_query && !self.paints_frames() {
            self.refresh_image_animations();
        }
        if !self.stylesheets_settled() {
            // A layout kept for a targeted restyle (ADR 0042 section 6) must
            // not outlive styles that cannot be computed now.
            if self.styles.is_none() {
                self.kept_layout = None;
            }
            return;
        }
        if self.styles.is_none() {
            self.compute_styles();
        } else if self.styles_stale || self.animations.borrow().has_marked() {
            // A script changed the focus since the styles (ADR 0041
            // section 5), or animated values can have changed (ADR 0044
            // section 3): a targeted restyle.
            self.restyle();
        }
    }

    /// True if the focused element is no longer a focusable area that the
    /// current layout shows (HTML "focus fixup rule",
    /// <https://html.spec.whatwg.org/multipage/interaction.html#focus-fixup-rule>):
    /// it is not rendered (`display: none` on it or an ancestor,
    /// `visibility: hidden`, `content-visibility: hidden` above it, the
    /// content of a closed `details`), it is inert, or it cannot be focused
    /// (swb's rules; a shown dialog takes the focus without being a focusable
    /// area: `focus::click_target`). False without a layout.
    pub(crate) fn focus_lost_in_layout(&self) -> bool {
        let Some(node) = self.states.focus else {
            return false;
        };
        let (Some(tree), Some(styles)) = (&self.fragments, &self.styles) else {
            return false;
        };
        let can_hold_focus =
            crate::focus::is_focusable(&self.dom, node) || self.dom.is_shown_dialog(node);
        !can_hold_focus || !super::queries::is_rendered_in(&self.dom, tree, styles, node)
    }

    /// The end of a script task (`EngineHost::focus_fixup_due`): true if a
    /// layout that the task read is current and the focused element is lost
    /// in it ([`DocumentState::focus_lost_in_layout`]). The flag of the
    /// layout read is cleared either way.
    pub(crate) fn script_focus_fixup_due(&mut self) -> bool {
        if !std::mem::take(&mut self.script_layout) || self.states.focus.is_none() {
            return false;
        }
        self.process_changes();
        self.focus_lost_in_layout()
    }

    /// A layout flush for a query of a script: the runs count as forced.
    pub fn query_layout(&mut self, fonts: &mut FontContext) {
        let outer = std::mem::replace(&mut self.in_query, true);
        self.update_layout(fonts);
        self.in_query = outer;
    }

    /// The computed style of the element `node` for a query of a script,
    /// with its ancestors' styles computed too (ADR 0028 section 9, "the
    /// style of one element on demand"): from the styles of the document
    /// if they are current and `node` has one, else from the cascade of
    /// `node` and its ancestors, which is kept until the next change
    /// ([`DocumentState::element_styles`]). The DOM changes are processed
    /// first. `None` if the element is not in the document or the style
    /// sheets have not arrived (rendering waits for them).
    pub(crate) fn query_element_style(
        &mut self,
        node: swb_dom::NodeId,
    ) -> Option<Arc<swb_style::ComputedStyle>> {
        self.process_changes();
        self.settle_animations();
        self.refresh_smil(false);
        // Animated values that can have changed: the targeted restyle of
        // their owners (a seek by a script, the timeline).
        if self.animations.borrow().has_marked() {
            if self.styles.is_some() {
                let outer = std::mem::replace(&mut self.in_query, true);
                self.update_style();
                self.in_query = outer;
            } else {
                // No current styles: the next pass has the new values (it
                // restyles the marked elements if it starts from the stale
                // map), and the styles of single elements are old.
                let marked = self.animations.get_mut().take_marked();
                if self.stale_styles.is_some() {
                    self.owed_marks.extend(marked);
                }
                self.clear_element_styles();
            }
        }
        if !self.styles_stale
            && let Some(style) = self.styles.as_ref().and_then(|s| s.get(node))
        {
            return Some(Arc::clone(style));
        }
        if let Some(style) = self.element_styles.get(&node) {
            return Some(Arc::clone(style));
        }
        if !self.stylesheets_settled() {
            return None;
        }
        // Many queries without a change between them (a script that reads
        // the style of every element): one full restyle costs less than
        // the cascade of each element with its ancestors.
        if self.element_styles.len() > (self.dom.len() / 16).max(256) {
            let outer = std::mem::replace(&mut self.in_query, true);
            self.update_style();
            self.in_query = outer;
            if let Some(style) = self.styles.as_ref().and_then(|s| s.get(node)) {
                return Some(Arc::clone(style));
            }
        }
        if self.images.sources_outdated {
            self.select_image_sources();
        }
        let env = self.media_environment();
        self.ensure_stylist(&env);
        // The states of the form controls only if a selector depends on
        // them: their rebuild after a DOM change walks the document.
        if self
            .stylist
            .as_ref()
            .is_some_and(|s| s.state_dependencies().intersects(swb_style::CONTROL_STATES))
        {
            self.refresh_forms();
        }
        let stylist = self.stylist.as_ref()?;
        let containers = stylist.has_container_dependence();
        let started = Instant::now();
        let chain = swb_style::compute_element_styles_animated(
            &self.dom,
            stylist,
            &env,
            &self.states,
            self.base_url.value(),
            node,
            &self.container_sizes,
            Some(&self.animations),
        );
        self.flushes.element_style(started.elapsed());
        // An element of the chain that can start a transition, or that has
        // one: the read is a style change event (ADR 0044 section 3), which
        // the style pass of the document runs.
        if self.chain_transitions(&chain) {
            let outer = std::mem::replace(&mut self.in_query, true);
            self.update_style();
            self.in_query = outer;
            if !self.styles_stale
                && let Some(style) = self.styles.as_ref().and_then(|s| s.get(node))
            {
                return Some(Arc::clone(style));
            }
        }
        self.note_queried(&chain);
        // An element inside a query container: its style can depend on the
        // container's size in the current layout (measured: a script's
        // change of a container's width shows in `getComputedStyle` at
        // once). A forced layout flush, then the full styles (ADR 0038
        // section 6). Elements outside containers and pages without
        // container rules and units keep the cheap path.
        let inside_container = containers
            && chain
                .iter()
                .rev()
                .skip(1)
                .any(|(_, s)| s.is_query_container());
        if inside_container && let Some(style) = self.style_after_layout(node) {
            return Some(style);
        }
        let style = chain.last().map(|(_, s)| Arc::clone(s));
        self.element_styles.extend(chain);
        style
    }

    /// True if an element of `chain` can start a transition (its style
    /// has one with a duration) or has running ones.
    fn chain_transitions(
        &self,
        chain: &[(swb_dom::NodeId, Arc<swb_style::ComputedStyle>)],
    ) -> bool {
        let animations = self.animations.borrow();
        chain.iter().any(|(node, style)| {
            swb_style::animation::transition_properties::TransitionStyle::may_transition(style)
                || !animations
                    .transition_ids_of(swb_style::animation::AnimationOwner {
                        node: *node,
                        pseudo: None,
                    })
                    .is_empty()
        })
    }

    /// Keeps the styles of `chain` (from the document element down) as the
    /// before-change styles of the next style change event, up to the first
    /// `display: none` element (an element below one has no before-change
    /// style).
    fn note_queried(&mut self, chain: &[(swb_dom::NodeId, Arc<swb_style::ComputedStyle>)]) {
        for (node, style) in chain {
            if style.display == swb_style::Display::None {
                break;
            }
            self.queried_styles.insert(*node, Arc::clone(style));
        }
    }

    /// The style of `node` after a forced layout flush: from the full
    /// styles, or for an element without one (below `display: none`) from
    /// its chain with the container sizes of the new layout. `None` if the
    /// flush cannot run (no fonts lent: not in a script task).
    fn style_after_layout(
        &mut self,
        node: swb_dom::NodeId,
    ) -> Option<Arc<swb_style::ComputedStyle>> {
        if !self.script_layout_flush() {
            return None;
        }
        if !self.styles_stale
            && let Some(style) = self.styles.as_ref().and_then(|s| s.get(node))
        {
            return Some(Arc::clone(style));
        }
        let env = self.media_environment();
        let stylist = self.stylist.as_ref()?;
        let started = Instant::now();
        let chain = swb_style::compute_element_styles_animated(
            &self.dom,
            stylist,
            &env,
            &self.states,
            self.base_url.value(),
            node,
            &self.container_sizes,
            Some(&self.animations),
        );
        self.flushes.element_style(started.elapsed());
        let style = chain.last().map(|(_, s)| Arc::clone(s));
        self.element_styles.extend(chain);
        style
    }

    /// Brings styles and layout up to date (a layout flush). Rendering
    /// waits for stylesheets: until they are loaded, there is no layout.
    /// After each layout until the document is loaded, scrolls to the
    /// fragment or to the restored position.
    ///
    /// Layout can request web fonts. A font whose file is already loaded
    /// (another face of the same file) is used at once and invalidates the
    /// layout; layout then runs again, up to [`MAX_LAYOUT_PASSES`] times.
    pub fn update_layout(&mut self, fonts: &mut FontContext) {
        self.update_style();
        if self.styles.is_none() {
            return;
        }
        self.check_arrived_images();
        self.update_web_font_faces(fonts);
        // Not redundant with the call in each layout pass: when the layout
        // is valid, `lay_out_with_fonts` does nothing, and a face that
        // changed still has to invalidate it through the measures here.
        self.update_font_units(fonts);
        let laid_out = self.lay_out_with_fonts(fonts);
        // Container queries (ADR 0038 section 4): a layout that gives the
        // query containers sizes that change a query result or a unit
        // makes the styles of the elements that read those containers and the
        // layout run again, at most `MAX_CONTAINER_PASSES` times; a page whose
        // styles read no container never loops.
        let mut passes = 0;
        while laid_out && self.fragments.is_some() && self.containers_changed() {
            if passes == MAX_CONTAINER_PASSES {
                log::warn!(
                    "container queries: {MAX_CONTAINER_PASSES} extra passes did not settle; \
                     the last styles stay"
                );
                self.flushes.container_pass_limits =
                    self.flushes.container_pass_limits.saturating_add(1);
                break;
            }
            passes += 1;
            self.flushes.container_passes = self.flushes.container_passes.saturating_add(1);
            if !self.restyle_container_readers() {
                break;
            }
            self.invalidate_layout();
            self.update_web_font_faces(fonts);
            if !self.lay_out_with_fonts(fonts) {
                break;
            }
        }
        self.animations.get_mut().end_first_styles();
        if laid_out && self.fragments.is_some() {
            // The scroll target is applied after every layout until the
            // document is loaded, because images that arrive later move it.
            // Scrolling by the user cancels it.
            match self.pending_scroll.clone() {
                Some(ScrollTarget::Fragment(fragment)) => {
                    self.reveal_fragment(&fragment, swb_web::ScrollMotion::Instant);
                }
                Some(ScrollTarget::Position(position)) => self.scroll = position,
                None => {}
            }
            self.clamp_scroll();
            if !self.is_loading() {
                self.pending_scroll = None;
            }
            self.snap_after_layout();
        } else if self.fragments.is_some() && !self.is_loading() {
            // The load ended with something that kept the layout, which has the
            // scroll already.
            self.pending_scroll = None;
        }
    }

    /// The style run of a container pass: the elements whose styles read a
    /// query container whose size changes them, or the whole document if the
    /// targeted restyle cannot handle it. Returns true if a style changed.
    fn restyle_container_readers(&mut self) -> bool {
        self.animations.get_mut().set_container_pass(true);
        let changed = self.restyle_containers();
        self.animations.get_mut().set_container_pass(false);
        changed
    }

    /// See [`Self::restyle_container_readers`].
    fn restyle_containers(&mut self) -> bool {
        let Some(mut map) = self.styles.take() else {
            return false;
        };
        if let Some(layout) = self.run_targeted(&mut map, RestylePath::Containers) {
            self.styles = Some(map);
            if self.frame && self.update_canvas_text() {
                self.compute_styles();
                return true;
            }
            return !matches!(layout, LayoutAfter::Keep);
        }
        self.compute_styles_from(Some(&map));
        self.styles
            .as_ref()
            .is_some_and(|new| !new.same_styles(&map))
    }

    /// Lays out the document, up to [`MAX_LAYOUT_PASSES`] times while web
    /// fonts that are already loaded invalidate the layout. Returns true if
    /// it laid out.
    ///
    /// After the last pass, `fragments` can be `None` again: a font that
    /// loaded at once invalidated the layout. This is correct: every caller
    /// (paint, scroll, hit testing) calls `update_layout` before it uses the
    /// fragments, so the next call lays out again. The pass limit only
    /// bounds the work of one call.
    fn lay_out_with_fonts(&mut self, fonts: &mut FontContext) -> bool {
        let mut laid_out = false;
        for _ in 0..MAX_LAYOUT_PASSES {
            if self.fragments.is_some() {
                break;
            }
            self.update_font_units(fonts);
            if !self.run_layout(fonts) {
                break;
            }
            laid_out = true;
            self.start_font_loads(fonts);
        }
        laid_out
    }

    /// Measures the fonts for `ex` and `ch` that the styles used and that
    /// are not measured (or whose faces changed), and computes the styles
    /// again, in full, if a measure differs from what they used (ADR 0053).
    /// The layout goes then. Free when no style used the units.
    pub(super) fn update_font_units(&mut self, fonts: &mut FontContext) {
        for _ in 0..MAX_FONT_UNIT_PASSES {
            // Without styles the pending fonts stay for the next pass.
            if self.styles.is_none() {
                return;
            }
            let units = self.container_sizes.font_units().clone();
            let pending = units.take_pending();
            if pending.is_empty() {
                return;
            }
            let mut changed = false;
            for key in pending {
                let ratios = swb_layout::font_unit_ratios(fonts, &key);
                changed |= units.set(key, ratios);
            }
            if !changed {
                return;
            }
            let Some(old) = self.styles.take() else {
                return;
            };
            // Not a style change event: the measure replaces a value that
            // stood in for the font's (0.5 em, or the face before it
            // loaded), so no transition starts from it.
            self.compute_styles_with(Some(&old), false);
            self.invalidate_layout();
        }
    }

    /// The faces of web fonts changed: the fonts that styles measured for
    /// `ex` and `ch` are measured again with the next layout, and the
    /// layout goes (ADR 0053).
    pub(super) fn font_faces_changed(&mut self) {
        self.container_sizes.font_units().invalidate();
        self.invalidate_layout();
    }

    /// Reads the content boxes of the query containers from the layout
    /// into [`DocumentState::container_sizes`] and returns true if they
    /// change what the styles read (a query result or a container unit).
    /// Free when the styles read no container.
    fn containers_changed(&mut self) -> bool {
        let (Some(styles), Some(fragments)) = (&self.styles, &self.fragments) else {
            return false;
        };
        if styles.container_log().is_empty() {
            return false;
        }
        let sizes = container_sizes(fragments, styles)
            .with_font_units(self.container_sizes.font_units().clone());
        let changed = !styles.container_log().holds(&sizes);
        self.container_sizes = sizes;
        changed
    }

    /// The layout of the document with the styles `styles`, at the current
    /// viewport, images, form values and focus. `memory` is what the layout
    /// before kept.
    pub(super) fn layout_with(
        &self,
        styles: &swb_style::StyleMap,
        fonts: &mut FontContext,
        memory: &mut LayoutMemory,
    ) -> swb_layout::FragmentTree {
        let controls = LayoutControls {
            doc: &self.dom,
            forms: self.forms.value(),
            focus: self.states.focus,
        };
        // The animated geometry attributes of SMIL animations (ADR 0049).
        let animations = self.animations.try_borrow().ok();
        let input = LayoutInput {
            document: &self.dom,
            styles,
            viewport: self.view.viewport,
            scale: self.view.scale,
            replaced: &self.images,
            controls: &controls,
            smil: animations.as_ref().map(|a| a.smil()),
        };
        swb_layout::layout_again(&input, fonts, memory)
    }

    /// Lays out the document, if it has styles. Returns false if not.
    fn run_layout(&mut self, fonts: &mut FontContext) -> bool {
        let Some(styles) = &self.styles else {
            return false;
        };
        let started = Instant::now();
        let mut memory = std::mem::take(&mut self.layout_memory);
        #[cfg(debug_assertions)]
        let first = memory.is_empty();
        let fragments = self.layout_with(styles, fonts, &mut memory);
        self.timings.layout = started.elapsed();
        #[cfg(debug_assertions)]
        if !first && !memory.is_empty() {
            self.check_layout_again(styles, &fragments, fonts);
        }
        self.layout_memory = memory;
        self.flushes.layout(self.timings.layout, self.in_query);
        log::debug!("layout: {:?}", self.timings.layout);
        self.scrollers
            .update(&self.dom, &fragments, self.view.scale);
        self.fragments = Some(fragments);
        self.layout_serial += 1;
        self.update_media_visibility();
        self.keep_control_scroll();
        self.select_auto_sized_images();
        true
    }

    /// Stores the scroll offsets of the text in form controls that layout
    /// used, so that the next layout starts from them.
    fn keep_control_scroll(&mut self) {
        let Some(tree) = &self.fragments else {
            return;
        };
        let forms = self.forms.value_mut();
        tree.walk(|fragment, _| {
            if let FragmentRef::Box(b) = fragment
                && let (Some(node), BoxContent::Control(c)) = (b.node, &b.content)
                && let Some(state) = forms.get_mut(node)
            {
                state.scroll = c.scroll;
            }
        });
        // The layout showed the caret that the user moved.
        forms.reveal_focus = false;
    }

    /// Brings the display list up to date.
    pub(crate) fn update_display_list(&mut self, fonts: &mut FontContext) {
        self.update_layout_for_paint(fonts);

        // A change of the selection (also a script's) shows when the page
        // selection that the list shows changed.
        let generation = self.dom.selection_generation();
        if self.display_list.is_some() && generation != self.display_selection.0 {
            if self.visible_selection() == self.display_selection.1 {
                self.display_selection.0 = generation;
            } else {
                self.display_list = None;
            }
        }
        let caret = self.caret_point();
        if caret != self.display_caret {
            self.display_list = None;
        }
        // The groups of the animations of `transform` and `opacity` that
        // start or stop running are composited or no longer (ADR 0044
        // section 19).
        let composited = self.animations.borrow().composited_owners();
        if composited != self.list_composited {
            self.display_list = None;
            self.list_composited = composited;
        }
        // The default controls of media elements: a change of what they show
        // builds the list again, not the layout (M14 feature 9).
        if self.fragments.is_some() {
            self.update_media_controls(fonts);
        }
        if self.display_list.is_some() || self.fragments.is_none() {
            // A scroll or a resize keeps the list.
            self.update_animation_visibility();
            self.update_media_visibility();
            return;
        }
        let page = self.visible_selection();
        self.display_selection = (generation, page);
        self.display_caret = caret;
        let control = self.control_selection();
        if page.is_some() {
            // Built before the borrows below.
            self.tree_order();
        }
        let started = Instant::now();
        let Some(list) = self
            .fragments
            .as_ref()
            .map(|fragments| self.display_list_of(fragments, fonts, page, control))
        else {
            return;
        };
        self.timings.display_list = started.elapsed();
        self.flushes.display_list_runs = self.flushes.display_list_runs.saturating_add(1);
        log::debug!("display list: {:?}", self.timings.display_list);
        if self.frame {
            self.list_ends = swb_paint::transform_ends(&list.items);
        }
        self.list_serial = super::paint_stamp::next_list_serial();
        self.display_list = Some(Arc::new(list));
        #[cfg(debug_assertions)]
        self.check_paint_refresh(fonts, page, control);
        self.update_animation_visibility();
        self.update_media_visibility();
    }

    /// The display list of `fragments` with the document's selection
    /// highlight (`page`, the range of the page selection, and `control`,
    /// that of the focused control), the scroll offsets and the images. The
    /// tree order must be built when there is a page selection.
    pub(crate) fn display_list_of(
        &self,
        fragments: &swb_layout::FragmentTree,
        fonts: &FontContext,
        page: Option<swb_dom::LiveRange>,
        control: Option<(swb_dom::NodeId, u32, u32)>,
    ) -> DisplayList {
        let order = self.tree_order.value();
        let page = page.map(|r| order.keys(&self.dom, r.start, r.end));
        let scrolling = Scrolling {
            offsets: self.scrollers.offsets(),
            indicators: self.view.indicators,
            scale: self.view.scale,
            composited: Some(&self.list_composited),
            fonts: Some(fonts),
        };
        let caret = self
            .display_caret
            .and_then(|point| self.caret_mark(fragments, point))
            .map(|mark| swb_paint::CaretRect {
                node: mark.node,
                from: mark.from,
                rect: mark.local,
            });
        let composed = self.control_composition();
        let spin = self.shown_arrow;
        let marks = caret.is_some() || composed.is_some() || spin.is_some();
        if page.is_some() || control.is_some() || marks {
            let highlight = Highlight {
                page,
                control,
                composed,
                caret,
                spin,
                order,
                doc: &self.dom,
            };
            swb_paint::build_display_list(fragments, &self.images, &highlight, &scrolling)
        } else {
            swb_paint::build_display_list(fragments, &self.images, &NoHighlights, &scrolling)
        }
    }

    /// The pointer is on an arrow of a number field, or on none. True if that changes the
    /// picture.
    pub(crate) fn show_arrow(
        &mut self,
        arrow: Option<(swb_dom::NodeId, swb_paint::SpinState)>,
    ) -> bool {
        let changed = self.shown_arrow != arrow;
        if changed {
            self.shown_arrow = arrow;
            self.display_list = None;
        }
        changed
    }

    /// The selection in the focused text control, as offsets in its shown
    /// text (for the highlight).
    pub(crate) fn control_selection(&self) -> Option<(swb_dom::NodeId, u32, u32)> {
        let node = self.states.focus?;
        let state = self.forms.value().get(node).filter(|s| s.ty.has_caret())?;
        if state.edit.shown_composition().is_some() {
            // The composed text shows in the place of the selection.
            return None;
        }
        shown_range(node, state, state.edit.text(), state.edit.selection())
    }

    /// The text that an input method composes in the focused text control, as
    /// offsets in its shown text (for the underline).
    fn control_composition(&self) -> Option<(swb_dom::NodeId, u32, u32)> {
        let node = self.states.focus?;
        let state = self.forms.value().get(node).filter(|s| s.ty.has_caret())?;
        let shown = state.edit.shown_composition()?;
        shown_range(node, state, &shown.text, shown.composed)
    }

    /// The caret of the focused text control in viewport coordinates, or its
    /// box while a range is selected. The layout must be current.
    pub(crate) fn control_caret(&self) -> Option<swb_layout::Rect> {
        let node = self.states.focus?;
        self.forms.value().get(node).filter(|s| s.ty.has_caret())?;
        let offsets = self.scroll_offsets();
        let rect = crate::selection::control_caret(self.fragments.as_ref()?, offsets, node)?;
        Some(rect.translate(Point::new(-self.scroll.x, -self.scroll.y)))
    }

    /// True if the stylist has the rules of the current sheets.
    pub(super) fn stylist_is_current(&mut self) -> bool {
        self.stylist.is_some()
            && !self.sheets_dirty
            && !self.scopes_dirty
            && !self.adopted.out_of_date(&self.dom)
    }

    /// Brings the stylist up to date if it is dirty, from the parsed sheets (a
    /// sheet is parsed once, at its first use). The rules and the scoped
    /// stylists of the sheets that did not change stay, and `dom_changes` gets
    /// the rules that did and the hosts whose sheets are other ones.
    pub(super) fn ensure_stylist(&mut self, env: &MediaEnvironment) {
        if self.stylist_is_current() {
            return;
        }
        let started = Instant::now();
        let mut kept = self.stylist.take();
        if self.sheets_dirty
            && let Some(stylist) = &mut kept
        {
            if self.update_document_stylist(stylist, env) {
                self.sheets_dirty = false;
                self.flushes.sheet_updates = self.flushes.sheet_updates.saturating_add(1);
            } else {
                log::debug!("style: the sheets of the document changed: a new stylist");
                kept = None;
                self.web_fonts.env = None;
                self.dom_changes.record_new_stylist();
            }
        }
        if let Some(mut stylist) = kept {
            let changed = self.assign_shadow_scopes(&mut stylist, env);
            self.stylist = Some(stylist);
            self.scopes_dirty = false;
            log::debug!(
                "style: the stylist is up to date ({} shadow trees changed): {:?}",
                changed.len(),
                started.elapsed()
            );
            for root in changed {
                if let Some(host) = self.dom.shadow_host(root) {
                    self.dom_changes.record_shadow_sheets(host);
                }
            }
            self.flushes.stylist(started.elapsed());
            return;
        }
        let mut stylist = self.build_document_stylist(env);
        self.sheets_dirty = false;
        self.shadow_scopes = super::shadow_styles::ShadowScopes::default();
        self.assign_shadow_scopes(&mut stylist, env);
        self.scopes_dirty = false;
        self.stylist = Some(stylist);
        self.timings.stylesheets = started.elapsed();
        self.flushes.stylist(self.timings.stylesheets);
    }

    /// Computes the styles, after the stylist if it is dirty: from the stale
    /// map and the DOM changes since it if it can (ADR 0042), else in full.
    fn compute_styles(&mut self) {
        let Some(mut map) = self.stale_styles.take() else {
            self.compute_styles_from(None);
            return;
        };
        if self.styles_full {
            self.compute_styles_from(Some(&map));
            return;
        }
        match self.run_targeted(&mut map, RestylePath::Dom) {
            Some(layout) => {
                self.styles = Some(map);
                self.after_targeted(layout, RestylePath::Dom);
            }
            None => self.compute_styles_from(Some(&map)),
        }
    }

    /// [`Self::compute_styles`] for a restyle: equal custom-property maps
    /// of `previous` are reused (ADR 0007). With `previous` (or styles that
    /// scripts read), the pass is a style change event that starts
    /// transitions (CSS Transitions 1 §3).
    fn compute_styles_from(&mut self, previous: Option<&swb_style::StyleMap>) {
        self.compute_styles_with(previous, true);
    }

    /// [`Self::compute_styles_from`]; without `change_event` the pass
    /// starts no transition and keeps the styles that scripts read for the
    /// next style change event. Running transitions keep their values.
    fn compute_styles_with(&mut self, previous: Option<&swb_style::StyleMap>, change_event: bool) {
        self.stale_styles = None;
        self.kept_layout = None;
        self.styles_full = false;
        self.refresh_forms();
        if self.images.sources_outdated {
            self.select_image_sources();
        }
        let env = self.media_environment();
        self.ensure_stylist(&env);
        // A full computation is current for every change so far.
        self.dom_changes.clear();
        let Some(stylist) = &self.stylist else {
            return;
        };
        let started = Instant::now();
        // A full restyle restyles every owner of an animation.
        self.animations.borrow_mut().take_marked();
        self.owed_marks.clear();
        let mut styles = swb_style::compute_styles_animated(
            &self.dom,
            stylist,
            &env,
            &self.states,
            self.base_url.value(),
            &self.container_sizes,
            previous,
            &self.animations,
            (change_event
                && (previous.is_some()
                    || !self.queried_styles.is_empty()
                    || stylist.has_starting_rules()
                    || stylist.has_container_dependence()))
            .then_some(swb_style::TransitionInputs {
                queried: Some(&self.queried_styles),
                inherited_only: false,
            }),
        );
        if let Some(previous) = previous {
            styles.keep_equal(previous);
        }
        if change_event {
            self.end_change_event();
        }
        self.timings.style = started.elapsed();
        self.flushes.style(self.timings.style, self.in_query);
        log::debug!("style: {:?}", self.timings.style);
        let image_urls = styles.image_urls();
        self.styles = Some(styles);
        self.styles_serial += 1;
        self.finish_top_layer_removals();
        self.style_states = self.states.clone();
        self.styles_stale = false;
        self.clear_element_styles();
        for url in image_urls {
            if let Ok(url) = Url::parse(&url) {
                self.start_css_image(url);
            }
        }
        if self.frame && self.update_canvas_text() {
            self.compute_styles();
        }
    }

    /// Discards the parsed stylesheets, the stylist, the styles, the
    /// layout and the display list, so that the next render runs all
    /// stages again. For benchmarks.
    pub fn restart_pipeline(&mut self) {
        for slot in self.sheets.iter_mut() {
            slot.parse_again();
        }
        self.layout_memory = LayoutMemory::default();
        self.invalidate_style();
    }

    /// Renders `what` into `target` in strips of `strip_rows` device rows,
    /// each with the rasterizer's budgets of a viewport
    /// ([`swb_paint::rasterize_in_strips`]). Fixed and sticky boxes are
    /// where they are at the document's scroll offset.
    pub(crate) fn render_in_strips(
        &mut self,
        target: &mut Pixmap,
        strip_rows: u32,
        what: Rendering,
        fonts: &mut FontContext,
        frames: &Frames,
    ) {
        swb_paint::fill(target, swb_style::Rgba::WHITE);
        self.update_display_list(fonts);
        // The document point at the top-left corner of the target.
        let origin = match what {
            Rendering::Viewport => self.scroll,
            Rendering::Page => Point::default(),
        };
        if let Some(list) = &self.display_list {
            let params = RasterParams {
                scroll: origin,
                viewport_scroll: self.scroll,
                scale: self.view.scale,
            };
            let started = Instant::now();
            let source = FrameSource::new(&self.images, frames);
            swb_paint::rasterize_in_strips(list, target, params, strip_rows, fonts, &source);
            self.timings.raster = started.elapsed();
        }
        // The viewport indicators belong on a rendering of the viewport.
        if what == Rendering::Viewport {
            self.draw_indicators(target, None, fonts);
        }
    }
}

/// The part `range` of `text` in text control `node`, as offsets in what the
/// control shows; `None` if it is empty.
fn shown_range(
    node: swb_dom::NodeId,
    state: &crate::forms::ControlState,
    text: &str,
    range: std::ops::Range<usize>,
) -> Option<(swb_dom::NodeId, u32, u32)> {
    if range.is_empty() {
        return None;
    }
    let password = state.ty == ControlType::Input(InputType::Password);
    let shown = |at| u32::try_from(display_offset(text, at, password)).unwrap_or(u32::MAX);
    Some((node, shown(range.start), shown(range.end)))
}
