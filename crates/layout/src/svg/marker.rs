//! Markers of inline SVG: `marker-start`, `marker-mid` and `marker-end` of a `path`, `line`,
//! `polyline` or `polygon` (SVG 2 §13.7,
//! <https://svgwg.org/svg2-draft/painting.html#Markers>; ADR 0213).
//!
//! A `marker` element is read once per document, as a paint server is (`references.rs`). Each
//! vertex of a path draws its content again, so a shape takes the content as often as it has
//! vertices from the limit of the copies.
//!
//! What Chrome 159 does (measured):
//!
//! - A segment of the length 0 has the direction 0, not that of its neighbours.
//! - The start and the end of a closed subpath have the direction between the last and the first
//!   segment, also where another segment follows the close command.
//! - A vertex where the path turns back takes the direction a quarter turn to the left of the
//!   segment before it.
//! - The start and the end of each subpath but the first and the last are vertices for
//!   `marker-mid`, each with the direction of its one segment.
//! - The marker of a path with one vertex (a lone move) is that of `marker-end`.
//! - `refX` and `refY` do not know the keywords of SVG 2: they are 0. An invalid `markerWidth`
//!   or `markerHeight` is the default, 3.
//! - The `transform` of a `marker` does nothing, its `opacity` acts.

use std::sync::Arc;

use swb_dom::NodeId;
use swb_style::{ComputedStyle, LengthPercentage, Overflow};

use super::draw::Viewport;
use super::home::Home;
use super::path::{PathSegment, SvgPath};
use super::references::{Templates, svg_element};
use super::viewport::{
    PreserveAspectRatio, preserve_aspect_ratio, view_box, view_box_disables_rendering,
    view_box_transform,
};
use super::{Builder, Geometry, Group, GroupKind, MAX_CLIP_LAYERS, Node, SvgContent, is_negative};
use crate::geom::{Matrix, Point, Rect, Size, clamp_length};

/// A `marker` element.
#[derive(Debug)]
pub(super) struct MarkerDef {
    width: LengthPercentage,
    height: LengthPercentage,
    /// The point of the content that is on the vertex.
    reference: (LengthPercentage, LengthPercentage),
    /// True for `markerUnits="strokeWidth"`: the size is in widths of the stroke.
    stroke_units: bool,
    orient: Orient,
    view_box: Option<Rect>,
    preserve_aspect_ratio: PreserveAspectRatio,
    /// True if the content is clipped to the size of the marker.
    clip: bool,
    /// The `<svg>` that it is in, for the percentages.
    pub(super) home: Home,
    pub(super) content: Arc<SvgContent>,
    pub(super) depth: usize,
}

/// The attribute `orient`.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Orient {
    /// `auto`: the direction of the path.
    Auto,
    /// `auto-start-reverse`: the same, but against it for `marker-start`.
    AutoStartReverse,
    /// An angle in degrees.
    Angle(f32),
}

/// Which of the three properties draws the marker of a vertex.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Place {
    Start,
    Mid,
    End,
}

/// What the build of the content found out about the markers of a shape.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct MarkerUse {
    /// True if the shape draws markers, and the limits allow them.
    pub(super) draws: bool,
    /// True if the limits allow the clips of its markers.
    pub(super) clips: bool,
}

/// A vertex of a path.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Vertex {
    pub(super) point: Point,
    /// The direction of the path there, in degrees.
    pub(super) angle: f32,
    pub(super) place: Place,
}

/// A marker on a vertex.
pub(super) struct PlacedMarker {
    /// From the space of the content to that of the path.
    pub(super) matrix: Matrix,
    /// The clip: a rectangle and the matrix from its space to that of the path.
    pub(super) clip: Option<(Matrix, Rect)>,
}

impl MarkerDef {
    /// True if `other` draws the same if its content does.
    pub(super) fn same_attributes(&self, other: &MarkerDef) -> bool {
        let MarkerDef {
            width,
            height,
            reference,
            stroke_units,
            orient,
            view_box,
            preserve_aspect_ratio,
            clip,
            home,
            content: _,
            depth,
        } = self;
        *width == other.width
            && *height == other.height
            && *reference == other.reference
            && *stroke_units == other.stroke_units
            && *orient == other.orient
            && *view_box == other.view_box
            && *preserve_aspect_ratio == other.preserve_aspect_ratio
            && *clip == other.clip
            && *home == other.home
            && *depth == other.depth
    }

    /// The marker on `vertex` of a shape with a stroke of `stroke_width`; `None` if it draws
    /// nothing. `viewport` is that of the `<svg>` around the `marker`.
    pub(super) fn place(
        &self,
        vertex: &Vertex,
        stroke_width: f32,
        viewport: Viewport,
    ) -> Option<PlacedMarker> {
        let across = |l: &LengthPercentage| clamp_length(l.resolve(viewport.width));
        let down = |l: &LengthPercentage| clamp_length(l.resolve(viewport.height));
        let size = Size::new(across(&self.width), down(&self.height));
        let scale = if self.stroke_units { stroke_width } else { 1.0 };
        let drawable = size.width > 0.0 && size.height > 0.0 && scale > 0.0;
        if !(drawable && scale.is_finite()) {
            return None;
        }
        let angle = match self.orient {
            Orient::Angle(angle) => angle,
            Orient::AutoStartReverse if vertex.place == Place::Start => vertex.angle + 180.0,
            Orient::Auto | Orient::AutoStartReverse => vertex.angle,
        };
        let (sin, cos) = (angle % 360.0).to_radians().sin_cos();
        let view = match self.view_box {
            Some(view_box) => view_box_transform(view_box, self.preserve_aspect_ratio, size),
            None => Matrix::IDENTITY,
        };
        let reference = view.apply(Point::new(
            across(&self.reference.0),
            down(&self.reference.1),
        ));
        let area = Matrix::translate(vertex.point.x, vertex.point.y)
            .multiply(&Matrix::new(cos, sin, -sin, cos, 0.0, 0.0))
            .multiply(&Matrix::new(scale, 0.0, 0.0, scale, 0.0, 0.0))
            .multiply(&Matrix::translate(-reference.x, -reference.y));
        let matrix = area.multiply(&view);
        let rect = Rect::new(0.0, 0.0, size.width, size.height);
        matrix.is_finite().then(|| PlacedMarker {
            matrix,
            clip: self.clip.then_some((area, rect)),
        })
    }
}

/// The part of a path that is one vertex, with the directions of the segments before and after
/// it, in degrees.
#[derive(Clone, Copy)]
struct Corner {
    point: Point,
    before: Option<f32>,
    after: Option<f32>,
}

/// The vertices of `path`, in their order.
pub(super) fn vertices(path: &SvgPath) -> Vec<Vertex> {
    let mut corners: Vec<Corner> = Vec::new();
    // The point where the subpath starts and its corner, and the current point.
    let (mut start, mut first, mut current) = (Point::default(), 0, Point::default());
    // The direction at the start of the segment that goes on: an arc is many curves.
    let mut arc: Option<f32> = None;
    let mut closed = false;
    for (index, segment) in path.segments().iter().enumerate() {
        let (from, to, end) = match *segment {
            PathSegment::MoveTo(p) => {
                (start, current) = (p, p);
                // The move after a close command that is not in the data.
                if !path.is_implied(index) {
                    first = corners.len();
                    closed = false;
                    corners.push(Corner {
                        point: p,
                        before: None,
                        after: None,
                    });
                }
                continue;
            }
            PathSegment::Close => {
                let angle = direction(&[current, start]);
                (angle, angle, start)
            }
            PathSegment::LineTo(p) => {
                let angle = direction(&[current, p]);
                (angle, angle, p)
            }
            PathSegment::QuadTo(c, p) => {
                (direction(&[current, c, p]), arrival(&[p, c, current]), p)
            }
            PathSegment::CubicTo(c1, c2, p) => (
                direction(&[current, c1, c2, p]),
                arrival(&[p, c2, c1, current]),
                p,
            ),
        };
        let from = arc.unwrap_or(from);
        current = end;
        if path.is_implied(index) {
            arc = Some(from);
            continue;
        }
        arc = None;
        if !closed && let Some(last) = corners.last_mut() {
            last.after = Some(from);
        }
        let mut corner = Corner {
            point: end,
            before: Some(to),
            after: None,
        };
        if *segment == PathSegment::Close {
            closed = true;
            if let Some(start) = corners.get_mut(first) {
                start.before = Some(to);
                corner.after = start.after;
            }
        } else {
            closed = false;
        }
        corners.push(corner);
    }
    // A move alone at the start or the end points to the next or from the last vertex.
    if let [first, next, ..] = &mut corners[..] {
        first.after = first.after.or(Some(direction(&[first.point, next.point])));
    }
    if let [.., before, last] = &mut corners[..] {
        last.before = last.before.or(Some(direction(&[before.point, last.point])));
    }
    let last = corners.len().saturating_sub(1);
    let vertex = |(index, corner): (usize, &Corner)| Vertex {
        point: corner.point,
        angle: match (corner.before, corner.after) {
            (Some(before), Some(after)) => between(before, after),
            (before, after) => before.or(after).unwrap_or(0.0),
        },
        place: match index {
            _ if index == last => Place::End,
            0 => Place::Start,
            _ => Place::Mid,
        },
    };
    corners.iter().enumerate().map(vertex).collect()
}

/// The direction from the first point to the next one that is another point, in degrees; 0 if
/// all are the same.
fn direction(points: &[Point]) -> f32 {
    let Some((first, rest)) = points.split_first() else {
        return 0.0;
    };
    let next = rest.iter().find(|p| *p != first);
    next.map_or(0.0, |p| (p.y - first.y).atan2(p.x - first.x).to_degrees())
}

/// The direction in which a curve arrives at the first of `points`, before which come the
/// others, the nearest first; 0 if all are the same.
fn arrival(points: &[Point]) -> f32 {
    let Some((first, rest)) = points.split_first() else {
        return 0.0;
    };
    let before = rest.iter().find(|p| *p != first);
    before.map_or(0.0, |p| (first.y - p.y).atan2(first.x - p.x).to_degrees())
}

/// The direction in the middle between two. For opposite ones, that a quarter turn to the left
/// of `before`.
fn between(before: f32, after: f32) -> f32 {
    let turn = (after - before + 180.0).rem_euclid(360.0) - 180.0;
    before + turn / 2.0
}

impl Builder<'_> {
    /// Reads the `marker` elements that `style` of a shape with `geometry` refers to, and takes
    /// what they draw from the budget. Past the limits, the shape is drawn without them.
    pub(super) fn marker_references(
        &mut self,
        style: &ComputedStyle,
        geometry: &Geometry,
    ) -> MarkerUse {
        let markers = style.rare_inherited().markers();
        if markers.iter().all(Option::is_none) {
            return MarkerUse::default();
        }
        let corners = match geometry {
            Geometry::Path(path) => path.vertex_count(),
            Geometry::Line { .. } => 2,
            Geometry::Point(Some(_)) => 1,
            _ => return MarkerUse::default(),
        };
        let mut found = false;
        let mut clips = 0_usize;
        for (index, marker) in markers.into_iter().enumerate() {
            let Some(url) = marker else {
                continue;
            };
            if !self.references.markers.contains_key(url) {
                let node = self.budget.referenced(self.doc, url);
                let marker = node.and_then(|node| self.marker(node));
                self.references.markers.insert(url.clone(), marker);
            }
            let Some(Some(def)) = self.references.markers.get(url).cloned() else {
                continue;
            };
            let count = match index {
                0 => usize::from(corners > 1),
                1 => corners.saturating_sub(2),
                _ => usize::from(corners > 0),
            };
            if count == 0 {
                continue;
            }
            if !self.take_contents(&def.content, count) {
                return MarkerUse::default();
            }
            found = true;
            // The clip of a marker that is not turned needs no layer. The direction of the path
            // is not known here.
            if def.clip && (self.rotated || def.orient != Orient::Angle(0.0)) {
                clips = clips.saturating_add(count);
            }
        }
        MarkerUse {
            draws: found,
            clips: clips <= MAX_CLIP_LAYERS && self.budget.take_clip_layers(clips),
        }
    }

    /// The marker `node`, read once per document.
    fn marker(&mut self, node: NodeId) -> Option<Arc<MarkerDef>> {
        self.definition(node, |budget| &mut budget.markers, Self::read_marker)
    }

    /// Reads the `marker` element `node`; `None` if it is not one or never draws.
    fn read_marker(&mut self, node: NodeId) -> Option<MarkerDef> {
        let (doc, styles) = (self.doc, self.styles);
        let e = svg_element(doc, node, &["marker"])?;
        let style = styles.get(node)?;
        if view_box_disables_rendering(e) {
            return None;
        }
        let from = Templates::of(node, e, self.smil, style.font_size);
        let (width, height) = (
            from.length_or("markerWidth", 3.0),
            from.length_or("markerHeight", 3.0),
        );
        if is_negative(&width) || is_negative(&height) {
            return None;
        }
        let orient = match from.attr("", "orient").map(str::trim) {
            Some("auto") => Orient::Auto,
            Some("auto-start-reverse") => Orient::AutoStartReverse,
            text => Orient::Angle(text.map_or(0.0, parse_angle)),
        };
        let content = self.nested_with(|inner| inner.marker_content(node, style));
        if content.nodes.is_empty() {
            return None;
        }
        let home = self.home(node);
        let (view_box, preserve_aspect_ratio) = (view_box(e), preserve_aspect_ratio(e));
        let clip = !matches!(style.overflow_x, Overflow::Visible | Overflow::Auto)
            && !fits(
                &content,
                (&width, &height),
                (view_box, preserve_aspect_ratio),
                &home,
            );
        Some(MarkerDef {
            width,
            height,
            reference: (from.length_or("refX", 0.0), from.length_or("refY", 0.0)),
            stroke_units: from.attr("", "markerUnits") != Some("userSpaceOnUse"),
            orient,
            view_box,
            preserve_aspect_ratio,
            clip,
            home,
            depth: content.references.depth() + 1,
            content,
        })
    }

    /// The content of the `marker` element `node` with `style`: a group for its opacity, clip
    /// path and masks.
    fn marker_content(&mut self, node: NodeId, style: &Arc<ComputedStyle>) {
        if !self.budget.take_group() {
            return;
        }
        let clip = self.clip_for(style);
        self.effect_references(style);
        let start = self.nodes.len();
        self.nodes.push(Node::BeginGroup(Box::new(Group {
            style: Some(Arc::clone(style)),
            layer: false,
            node: None,
            clip,
            kind: GroupKind::Marker,
        })));
        self.children(node, 1);
        let empty = self.nodes.len() == start + 1;
        self.end_group(start, style, false, empty);
    }
}

/// True if everything that `content` draws is inside of a marker of this size: the clip, which
/// takes a layer for a marker that is turned, does nothing then. Most arrows are of this kind.
fn fits(
    content: &SvgContent,
    (width, height): (&LengthPercentage, &LengthPercentage),
    (view_box, ratio): (Option<Rect>, PreserveAspectRatio),
    home: &Home,
) -> bool {
    let (LengthPercentage::Px(width), LengthPercentage::Px(height)) = (width, height) else {
        return false;
    };
    let size = Size::new(*width, *height);
    if !(size.width > 0.0 && size.height > 0.0) {
        return true;
    }
    let view = match view_box {
        Some(view_box) => view_box_transform(view_box, ratio, size),
        None => Matrix::IDENTITY,
    };
    let area = Rect::new(0.0, 0.0, size.width, size.height);
    let fits = |viewport| content.draws_inside(view, viewport, area);
    // Each point depends on the percentages in a straight line: what is inside for the smallest
    // and the largest viewport is inside for all.
    match home.known() {
        Some(viewport) => fits(viewport),
        None => fits(Viewport::default()) && fits(Viewport::of(MAX_VIEWPORT, MAX_VIEWPORT)),
    }
}

/// The size that no viewport has.
const MAX_VIEWPORT: f32 = 1e5;

/// An angle of the attribute `orient` in degrees; 0 for an invalid one.
fn parse_angle(text: &str) -> f32 {
    let units = [
        ("deg", 1.0),
        ("grad", 0.9),
        ("rad", 180.0 / std::f32::consts::PI),
        ("turn", 360.0),
    ];
    let unit = units.iter().find(|(unit, _)| text.ends_with(unit));
    let (number, factor) = match unit {
        Some((unit, factor)) => (text.strip_suffix(unit).unwrap_or(text), *factor),
        None => (text, 1.0),
    };
    let angle = number.parse::<f32>().unwrap_or(0.0) * factor;
    if angle.is_finite() { angle } else { 0.0 }
}

#[cfg(test)]
mod tests {
    use super::super::path::{PathBuilder, parse_path_data};
    use super::*;

    /// The directions at the vertices of the path data `d`.
    fn angles(d: &str) -> Vec<f32> {
        let mut budget = 1000;
        let mut builder = PathBuilder::new(&mut budget);
        parse_path_data(d, &mut builder);
        let path = builder.finish().expect("a path");
        vertices(&path).iter().map(|v| v.angle.round()).collect()
    }

    #[test]
    fn a_vertex_has_the_direction_between_its_segments() {
        assert_eq!(angles("M0 0H10V10"), [0.0, 45.0, 90.0]);
        // Where the path turns back: a quarter turn to the left.
        assert_eq!(angles("M0 0H10H0"), [0.0, -90.0, 180.0]);
        // A segment of the length 0 has the direction 0.
        assert_eq!(angles("M0 0V10V10V20"), [90.0, 45.0, 45.0, 90.0]);
        // A curve takes the first control point that is not its end point.
        assert_eq!(angles("M0 0C0 0 0 5 9 5"), [90.0, 0.0]);
    }

    #[test]
    fn a_closed_subpath_has_one_direction_at_both_ends() {
        assert_eq!(angles("M0 0H10V10H0Z"), [-45.0, 45.0, 135.0, 225.0, -45.0]);
        assert_eq!(
            angles("M0 0H10V10H0ZH-9"),
            [-45.0, 45.0, 135.0, 225.0, -45.0, 180.0]
        );
    }

    #[test]
    fn an_arc_is_one_segment_and_a_move_one_vertex() {
        assert_eq!(angles("M0 0A5 5 0 1 1 10 0").len(), 2);
        assert_eq!(angles("M0 0H9M9 9"), [0.0, 0.0, 90.0]);
    }
}
