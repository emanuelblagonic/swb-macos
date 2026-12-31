//! The frames for the rasterizer (ADR 0031 section 4): [`FrameSource`] gives
//! the paint crate the resources of a document, with the display lists of
//! its frames, without engine types in that crate.

use std::collections::HashMap;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::sync::Arc;

use swb_dom::NodeId;
use swb_layout::Point;
use swb_paint::{DecodedImage, DisplayList, FrameContent, ImageRef, ImageSource, VectorCache};
use swb_style::Rgba;

use super::{Frame, FrameId, Frames};
use crate::resources::{Images, Pictures};

/// What the rasterizer reads of the document of one frame.
struct Content<'a> {
    list: &'a DisplayList,
    ends: &'a [usize],
    scroll: Point,
    canvas: Option<Rgba>,
    images: Pictures<'a>,
    generation: u64,
}

/// What the rasterizer reads of the frames of a page. It is taken before the
/// raster, because the threads of the raster cannot share the documents.
struct Contents<'a> {
    /// The frame of each container (see [`Frames`]).
    containers: &'a HashMap<(FrameId, NodeId), FrameId>,
    /// The frames that have something to draw.
    frames: HashMap<FrameId, Content<'a>>,
}

/// The images of the document of frame `frame`, and its frames.
pub(crate) struct FrameSource<'a> {
    images: Pictures<'a>,
    contents: Arc<Contents<'a>>,
    frame: FrameId,
}

impl<'a> FrameSource<'a> {
    /// The source of the top-level document, which has `images`.
    pub(crate) fn new(images: &'a Images, frames: &'a Frames) -> Self {
        FrameSource {
            images: images.pictures(),
            contents: Arc::new(contents(frames)),
            frame: FrameId::TOP,
        }
    }
}

impl ImageSource for FrameSource<'_> {
    fn image(&self, image: &ImageRef) -> Option<&DecodedImage> {
        self.images.image(image)
    }

    fn vector_cache(&self) -> Option<&VectorCache> {
        self.images.vector_cache()
    }

    fn raster_cache(&self) -> Option<&swb_paint::RasterCache> {
        self.images.raster_cache()
    }

    fn frame(&self, node: NodeId) -> Option<FrameContent<'_>> {
        let child = *self.contents.containers.get(&(self.frame, node))?;
        let content = self.contents.frames.get(&child)?;
        Some(FrameContent {
            list: content.list,
            ends: content.ends,
            scroll: content.scroll,
            canvas: content.canvas,
            source: Box::new(FrameSource {
                images: content.images,
                contents: Arc::clone(&self.contents),
                frame: child,
            }),
            generation: content.generation,
        })
    }

    fn generation(&self, image: &ImageRef) -> u64 {
        self.images.generation(image)
    }

    fn is_live(&self, image: &ImageRef) -> bool {
        self.images.is_live(image)
    }

    fn rounds_size(&self, image: &ImageRef) -> bool {
        self.images.rounds_size(image)
    }
}

fn contents(frames: &Frames) -> Contents<'_> {
    let mut generations: HashMap<FrameId, u64> = HashMap::new();
    let mut contents = HashMap::new();
    // The frames inside a frame come before it.
    for id in frames.descendants_post_order(FrameId::TOP) {
        let Some(frame) = frames.get(id) else {
            continue;
        };
        let generation = generation(id, frame, &generations);
        generations.insert(id, generation);
        let Some(doc) = frame.doc.as_deref() else {
            continue;
        };
        if let Some(list) = doc.display_list.as_deref() {
            contents.insert(
                id,
                Content {
                    list,
                    ends: &doc.list_ends,
                    scroll: doc.scroll,
                    canvas: frame.canvas,
                    images: doc.images.pictures(),
                    generation,
                },
            );
        }
    }
    Contents {
        containers: &frames.containers,
        frames: contents,
    }
}

/// A number that changes when what the frame `id` or a frame inside it draws
/// changes: the paint stamps of their documents, their viewports and canvases
/// (ADR 0044 section 18). `inside` has the numbers of the frames in it.
fn generation(id: FrameId, frame: &Frame, inside: &HashMap<FrameId, u64>) -> u64 {
    let mut hasher = DefaultHasher::new();
    for child in &frame.children {
        inside.get(child).hash(&mut hasher);
    }
    id.hash(&mut hasher);
    frame.has_box.hash(&mut hasher);
    frame.viewport.width.to_bits().hash(&mut hasher);
    frame.viewport.height.to_bits().hash(&mut hasher);
    frame.canvas.hash(&mut hasher);
    frame
        .doc
        .as_deref()
        .map(crate::document::DocumentState::paint_generation)
        .hash(&mut hasher);
    hasher.finish()
}
