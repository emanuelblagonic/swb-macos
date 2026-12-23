//! What the 2D canvas of the scripts asks of the engine besides its bitmaps:
//! the `filter` strings, SVG path data, image decoding and encoding
//! (ADR 0167). The functions that need no document are also the workers'.

use std::rc::Rc;
use std::sync::Arc;

use swb_canvas::{FilterState, LayerFilter, MAX_PATH_COMMANDS, PathCommand, Pixmap};
use swb_dom::NodeId;
use swb_layout::svg::{PathSegment, path_segments};
use swb_style::ComputedStyle;

/// A CSS filter list as the filter of a canvas context.
#[derive(Debug)]
struct Filter(swb_paint::CanvasFilter);

impl LayerFilter for Filter {
    fn reach(&self) -> u32 {
        self.0.reach()
    }

    fn work(&self, pixels: u64) -> u64 {
        self.0.work(pixels)
    }

    fn apply(&self, data: &mut [u8], scratch: &mut [u8], width: usize, height: usize) {
        self.0.apply(data, scratch, width, height);
    }
}

/// `ctx.filter = value` with the style of the canvas element.
pub(crate) fn filter_state(value: &str, style: &ComputedStyle) -> Option<FilterState> {
    let list = swb_style::parse_canvas_filter(value, style)?;
    let filter = swb_paint::CanvasFilter::new(&list, style.color)
        .map(|f| Rc::new(Filter(f)) as Rc<dyn LayerFilter>);
    Some(FilterState {
        text: value.into(),
        filter,
    })
}

/// The commands of SVG path data for `Path2D`.
pub(crate) fn svg_path(data: &str) -> Vec<PathCommand> {
    path_segments(data, MAX_PATH_COMMANDS)
        .into_iter()
        .map(|segment| match segment {
            PathSegment::MoveTo(p) => PathCommand::MoveTo(f64::from(p.x), f64::from(p.y)),
            PathSegment::LineTo(p) => PathCommand::LineTo(f64::from(p.x), f64::from(p.y)),
            PathSegment::QuadTo(c, p) => PathCommand::Quad(
                f64::from(c.x),
                f64::from(c.y),
                f64::from(p.x),
                f64::from(p.y),
            ),
            PathSegment::CubicTo(a, b, p) => PathCommand::Cubic(
                f64::from(a.x),
                f64::from(a.y),
                f64::from(b.x),
                f64::from(b.y),
                f64::from(p.x),
                f64::from(p.y),
            ),
            PathSegment::Close => PathCommand::Close,
        })
        .collect()
}

/// The first frame of an encoded raster image.
pub(crate) fn decode_image(data: &[u8]) -> Option<Arc<Pixmap>> {
    swb_paint::decode(data).ok()?.shared_raster()
}

/// The pixels as a JPEG or WebP, `None` for another type.
pub(crate) fn encode_image(pixels: &Pixmap, mime: &str, quality: Option<f64>) -> Option<Vec<u8>> {
    let (width, height) = (pixels.width(), pixels.height());
    match mime {
        "image/jpeg" => swb_paint::encode_jpeg(pixels.data(), width, height, quality),
        "image/webp" => swb_paint::encode_webp(pixels.data(), width, height),
        _ => None,
    }
}

impl super::DocumentState {
    /// The filter of `ctx.filter` for the canvas element `element`.
    pub(crate) fn canvas_filter(
        &mut self,
        value: &str,
        element: Option<NodeId>,
    ) -> Option<FilterState> {
        let style = element
            .and_then(|node| swb_web::EngineHost::computed_style(self, node, None))
            .unwrap_or_else(ComputedStyle::initial);
        filter_state(value, &style)
    }
}
