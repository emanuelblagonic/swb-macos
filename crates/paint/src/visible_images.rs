//! Which images a display list draws near the viewport: the animated images that need frames
//! (ADR 0056 section 3).

use std::collections::HashSet;
use std::sync::Arc;

use swb_dom::NodeId;
use swb_layout::Rect;
use swb_layout::svg::DrawPaint;

use crate::border_image::BorderImageSource;
use crate::display_list::{DisplayItem, DisplayList, ImageRef};
use crate::mask::MaskLayerImage;

/// The images that `list` draws in `view` or within one viewport size of it (a margin, so that
/// an image that scrolls in already shows its current frame), in list order, each once.
///
/// An item inside a transform group counts always: its rectangle is in the coordinates of the
/// group, and the test is cheap and may only err toward drawing too much. A nested scroll
/// container is not considered: the list holds the coordinates of the document. The images in
/// the patterns and masks of inline SVG count always too.
pub fn images_near(list: &DisplayList, view: Rect) -> Vec<ImageRef> {
    let near = Rect::new(
        view.x - view.width,
        view.y - view.height,
        view.width * 3.0,
        view.height * 3.0,
    );
    let mut depth = 0usize;
    let mut found = Found::default();
    for item in &list.items {
        match item {
            DisplayItem::PushTransform { .. } => depth += 1,
            DisplayItem::PopTransform => depth = depth.saturating_sub(1),
            DisplayItem::Image {
                image, rect, clip, ..
            } => {
                let near_view =
                    rect.intersection(&near).is_some() && clip.intersection(&near).is_some();
                if depth > 0 || near_view {
                    found.add(image);
                }
            }
            DisplayItem::BorderImage { image: b, .. } => {
                if let BorderImageSource::Image(image) = &b.source
                    && (depth > 0 || b.area.intersection(&near).is_some())
                {
                    found.add(image);
                }
            }
            DisplayItem::FillPath {
                paint: DrawPaint::Pattern(pattern),
                ..
            }
            | DisplayItem::StrokePath {
                paint: DrawPaint::Pattern(pattern),
                ..
            } => found.add_all(&pattern.images),
            DisplayItem::PushMask { layers, .. } => {
                for layer in layers.iter() {
                    if let MaskLayerImage::Content { images, .. } = &layer.image {
                        found.add_all(images);
                    }
                }
            }
            _ => {}
        }
    }
    found.images
}

/// The images found so far, each once.
#[derive(Default)]
struct Found {
    images: Vec<ImageRef>,
    seen: HashSet<ImageRef>,
    /// The lists of elements that were read: many shapes can have one pattern.
    lists: HashSet<*const NodeId>,
}

impl Found {
    fn add(&mut self, image: &ImageRef) {
        if self.seen.insert(image.clone()) {
            self.images.push(image.clone());
        }
    }

    /// Adds the images of the elements `nodes`.
    fn add_all(&mut self, nodes: &Arc<[NodeId]>) {
        if self.lists.insert(nodes.as_ptr()) {
            for node in nodes.iter() {
                self.add(&ImageRef::Node(*node));
            }
        }
    }
}
