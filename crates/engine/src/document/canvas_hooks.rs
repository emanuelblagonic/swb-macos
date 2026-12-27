//! What the 2D canvas of the scripts asks of the engine besides its bitmaps:
//! SVG path data for `Path2D` (ADR 0071). Later steps add the `filter`
//! strings and the image codecs.

use swb_canvas::{MAX_PATH_COMMANDS, PathCommand};
use swb_layout::svg::{PathSegment, path_segments};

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
