//! Which images a display list draws near the viewport: the animated images that need frames
//! (ADR 0056 section 3).

use std::collections::HashSet;

use swb_layout::Rect;

use crate::border_image::BorderImageSource;
use crate::display_list::{DisplayItem, DisplayList, ImageRef};

/// The images that `list` draws in `view` or within one viewport size of it (a margin, so that
/// an image that scrolls in already shows its current frame), in list order, each once.
///
/// An item inside a transform group counts always: its rectangle is in the coordinates of the
/// group, and the test is cheap and may only err toward drawing too much. A nested scroll
/// container is not considered: the list holds the coordinates of the document.
pub fn images_near(list: &DisplayList, view: Rect) -> Vec<ImageRef> {
    let near = Rect::new(
        view.x - view.width,
        view.y - view.height,
        view.width * 3.0,
        view.height * 3.0,
    );
    let mut depth = 0usize;
    let mut seen: HashSet<&ImageRef> = HashSet::new();
    let mut found: Vec<ImageRef> = Vec::new();
    for item in &list.items {
        match item {
            DisplayItem::PushTransform { .. } => depth += 1,
            DisplayItem::PopTransform => depth = depth.saturating_sub(1),
            DisplayItem::Image {
                image, rect, clip, ..
            } => {
                let near_view =
                    rect.intersection(&near).is_some() && clip.intersection(&near).is_some();
                if (depth > 0 || near_view) && seen.insert(image) {
                    found.push(image.clone());
                }
            }
            DisplayItem::BorderImage { image: b, .. } => {
                if let BorderImageSource::Image(image) = &b.source
                    && (depth > 0 || b.area.intersection(&near).is_some())
                    && seen.insert(image)
                {
                    found.push(image.clone());
                }
            }
            _ => {}
        }
    }
    found
}
