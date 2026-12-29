//! What the 2D canvas of the scripts asks of the engine besides its bitmaps:
//! SVG path data for `Path2D`, the `filter` strings and the JPEG and WebP
//! encoders (ADR 0071). The functions that need no document are also the
//! workers'.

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

/// `ctx.filter = value` with the style of the canvas element and the font size
/// of the context: `None` for a string that is no filter list.
pub(crate) fn filter_state(
    value: &str,
    style: &ComputedStyle,
    font_size: f32,
) -> Option<FilterState> {
    let list = swb_style::parse_canvas_filter(value, style, font_size)?;
    let filter = swb_paint::CanvasFilter::new(&list, style.color)
        .map(|f| Rc::new(Filter(f)) as Rc<dyn LayerFilter>);
    Some(FilterState {
        text: value.into(),
        filter,
    })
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

/// The pixels of an image file for `createImageBitmap()` of a `Blob`: a raster image (SVG is
/// no source: Chromium does not decode it there), with the orientation of its Exif data.
/// `None` if it does not decode, or has more pixels than a bitmap can have.
pub(crate) fn decode_image(data: &[u8]) -> Option<Arc<Pixmap>> {
    if let Some((width, height)) = swb_paint::raster_size(data)
        && !swb_canvas::bitmap_size_allowed(width, height)
    {
        return None;
    }
    swb_paint::decode(data).ok()?.shared_raster()
}

impl crate::document::DocumentState {
    /// The filter of `ctx.filter` for the canvas element `element`.
    pub(crate) fn canvas_filter(
        &mut self,
        value: &str,
        element: Option<NodeId>,
        font_size: f32,
    ) -> Option<FilterState> {
        let style = element
            .and_then(|node| swb_web::EngineHost::computed_style(self, node, None))
            .unwrap_or_else(ComputedStyle::initial);
        filter_state(value, &style, font_size)
    }
}

/// The commands of SVG path data for `Path2D`: the segments before the
/// first error.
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_blob_that_is_no_raster_image_does_not_decode() {
        assert!(decode_image(b"").is_none());
        assert!(decode_image(b"nope").is_none());
        // SVG is no source of a bitmap: Chromium does not decode it there.
        let svg = b"<svg xmlns='http://www.w3.org/2000/svg' width='4' height='4'/>";
        assert!(decode_image(svg).is_none());
    }

    #[test]
    fn path_data_keeps_the_segments_before_the_first_error() {
        let commands = svg_path("M0 0 H10 V10 X H0 Z");
        assert_eq!(
            commands,
            [
                PathCommand::MoveTo(0.0, 0.0),
                PathCommand::LineTo(10.0, 0.0),
                PathCommand::LineTo(10.0, 10.0),
            ]
        );
        assert_eq!(svg_path("X M0 0 H10").len(), 0);
        assert_eq!(svg_path("").len(), 0);
        // A lone move is kept (Path2D, unlike an SVG element).
        assert_eq!(svg_path("M5 5"), [PathCommand::MoveTo(5.0, 5.0)]);
    }

    #[test]
    fn relative_and_implicit_commands_and_curves_are_converted() {
        let commands = svg_path("m1 1 2 0 q1 1 2 0 c1 1 2 1 3 0 z");
        assert_eq!(commands.first(), Some(&PathCommand::MoveTo(1.0, 1.0)));
        assert_eq!(commands.get(1), Some(&PathCommand::LineTo(3.0, 1.0)));
        assert!(matches!(commands.get(2), Some(PathCommand::Quad(..))));
        assert!(matches!(commands.get(3), Some(PathCommand::Cubic(..))));
        assert_eq!(commands.last(), Some(&PathCommand::Close));
    }

    #[test]
    fn the_commands_stop_at_the_limit() {
        let data = format!("M0 0{}", " L1 1".repeat(MAX_PATH_COMMANDS + 10));
        assert_eq!(svg_path(&data).len(), MAX_PATH_COMMANDS);
    }
}
