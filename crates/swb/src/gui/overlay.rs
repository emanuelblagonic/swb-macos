//! What the browser shows over the page, one thing at a time: the suggestions under
//! the address field, the find bar, or the list of the downloads.

use swb_layout::Rect;
use swb_paint::DisplayList;
use swb_text::FontContext;

use super::App;
use super::chrome::Look;
use super::downloads::{self, DownloadHit, DownloadList};
use super::find::{self, FindBar, FindHit};
use super::suggest::{self, Suggestions};
use super::toolbar::Toolbar;

#[derive(Clone, Debug, PartialEq)]
pub(super) enum Overlay {
    Suggestions(Suggestions),
    Find(FindBar),
    Downloads(DownloadList),
}

/// A part of the overlay.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum OverlayHit {
    /// The suggestion with this index.
    Suggestion(usize),
    Find(FindHit),
    Download(DownloadHit),
}

impl Toolbar {
    /// What shows over the page.
    pub(super) fn overlay(&self) -> Option<Overlay> {
        if self.focused
            && let Some(list) = self.suggestions.as_ref().filter(|list| list.is_open())
        {
            return Some(Overlay::Suggestions(list.clone()));
        }
        if let Some(find) = self.find.as_ref().filter(|find| find.shows()) {
            return Some(Overlay::Find(find.clone()));
        }
        self.downloads.clone().map(Overlay::Downloads)
    }
}

impl Overlay {
    /// The display list for a window `width` CSS px wide, and the rectangle that it
    /// covers.
    pub(super) fn display_list(
        &self,
        fonts: &mut FontContext,
        look: &Look,
        width: f32,
    ) -> (DisplayList, Rect) {
        match self {
            Overlay::Suggestions(list) => list.display_list(fonts, look, width),
            Overlay::Find(find) => find.display_list(fonts, look, width),
            Overlay::Downloads(list) => list.display_list(fonts, look, width),
        }
    }

    fn hit(&self, x: f32, y: f32, width: f32) -> Option<OverlayHit> {
        match self {
            Overlay::Suggestions(list) => {
                suggest::hit(list, x, y, width).map(OverlayHit::Suggestion)
            }
            Overlay::Find(_) => find::hit(x, y, width).map(OverlayHit::Find),
            Overlay::Downloads(list) => downloads::hit(list, x, y, width).map(OverlayHit::Download),
        }
    }
}

impl App {
    /// The part of the overlay at (x, y), in CSS px of the window.
    pub(super) fn overlay_hit(&self, x: f32, y: f32) -> Option<OverlayHit> {
        self.toolbar.overlay()?.hit(x, y, self.window_size().width)
    }

    /// A press of the left button in the overlay.
    pub(super) fn press_overlay(&mut self, hit: OverlayHit) {
        match hit {
            OverlayHit::Suggestion(index) => self.follow_suggestion(index),
            OverlayHit::Find(hit) => self.press_find(hit),
            OverlayHit::Download(hit) => self.press_download(hit),
        }
    }
}
