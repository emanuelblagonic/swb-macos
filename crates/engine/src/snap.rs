//! The choice of a snap position (CSS Scroll Snap 1 §6,
//! <https://drafts.csswg.org/css-scroll-snap-1/#choosing>; ADR 0175). The
//! specification leaves the choice to the browser; this is what Chrome 159
//! does (measured on a 300 px container with 200 px items 10 px apart):
//!
//! - each snap area gives one position on an axis, clamped to the scroll
//!   range; an area larger than the snapport also gives every position in
//!   which it covers the snapport. The nearest position wins, the first of
//!   two at the same distance;
//! - `proximity` snaps only if that position is at most a third of the
//!   scrollport away;
//! - a scroll by a delta takes the nearest position in the direction of the
//!   delta (`scrollBy(30)` goes to 210), and does not pass an area with
//!   `scroll-snap-stop: always`;
//! - the end of a wheel gesture takes the nearest position, whatever the
//!   direction of the wheel was, and passes areas with `scroll-snap-stop:
//!   always` (measured with wheel events and with gestures that have phases:
//!   48 px go back to 0, 120 px go on to 210);
//! - an area counts only if it is visible on the other axis. A container
//!   that snaps on both axes looks for each axis alone; if the two areas
//!   are not visible together, the nearer one stays and the other axis is
//!   searched again.

use swb_dom::NodeId;
use swb_layout::{Point, Size, SnapArea, SnapContainer};
use swb_style::SnapAlign;

/// Where a scroll came from, for the choice of its snap position.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum SnapFrom {
    /// The scroll went to a position (`scrollTo`, the end of a wheel
    /// gesture, a new layout).
    Position,
    /// The scroll moves by a delta from this offset (`scrollBy`, the arrow
    /// and page keys).
    Offset(Point),
}

/// A snap position and the elements of the areas that gave it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Snapped {
    /// The scroll offset.
    pub(crate) offset: Point,
    /// The element on the horizontal and on the vertical axis.
    pub(crate) nodes: [Option<NodeId>; 2],
}

/// The part of the scrollport that a container snaps in, and its range.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Port {
    /// The size of the scrollport.
    pub(crate) size: Size,
    /// The page scale: offsets are whole device pixels.
    pub(crate) scale: f32,
    /// The largest scroll offset.
    pub(crate) max: Point,
}

/// One axis of the search.
#[derive(Clone, Copy)]
struct Axis {
    vertical: bool,
    /// The snapport from the start of the scrollport.
    start: f32,
    end: f32,
    max: f32,
    /// Offsets are whole device pixels at this page scale.
    scale: f32,
    /// The largest distance of a snap (`proximity`).
    reach: f32,
}

/// The range of positions of an area on an axis (its snap position, or the
/// positions in which it covers the snapport).
struct Positions {
    from: f32,
    to: f32,
}

impl Axis {
    fn new(c: &SnapContainer, port: Port, vertical: bool) -> Axis {
        let (length, max, before, after) = if vertical {
            (port.size.height, port.max.y, c.padding[0], c.padding[2])
        } else {
            (port.size.width, port.max.x, c.padding[3], c.padding[1])
        };
        Axis {
            vertical,
            start: before,
            end: (length - after).max(before),
            max,
            scale: port.scale,
            reach: if c.mandatory {
                f32::INFINITY
            } else {
                length / 3.0
            },
        }
    }

    fn positions(&self, area: &SnapArea) -> Option<Positions> {
        let (align, begin, length) = if self.vertical {
            (area.y, area.rect.y, area.rect.height)
        } else {
            (area.x, area.rect.x, area.rect.width)
        };
        let end = begin + length;
        let at = match align {
            SnapAlign::None => return None,
            SnapAlign::Start => begin - self.start,
            SnapAlign::End => end - self.end,
            SnapAlign::Center => f32::midpoint(begin, end) - f32::midpoint(self.start, self.end),
        };
        // The positions in which the area covers the snapport.
        let covers = (begin - self.start, end - self.end);
        let (from, to) = if covers.0 < covers.1 {
            (at.min(covers.0), at.max(covers.1))
        } else {
            (at, at)
        };
        let clamp = |v: f32| {
            ((v * self.scale).round() / self.scale)
                .min(self.max)
                .max(0.0)
        };
        Some(Positions {
            from: clamp(from),
            to: clamp(to),
        })
    }

    fn value(&self, p: Point) -> f32 {
        if self.vertical { p.y } else { p.x }
    }

    /// True if `area` is in the scrollport at `offset` on this axis.
    fn shows(&self, area: &SnapArea, offset: f32, size: Size) -> bool {
        let (begin, length, port) = if self.vertical {
            (area.rect.y, area.rect.height, size.height)
        } else {
            (area.rect.x, area.rect.width, size.width)
        };
        begin < offset + port && begin + length > offset
    }

    /// The snap position for the wanted position `want`, with the index of
    /// its area. `other` is the other axis with the offset there.
    fn search(
        &self,
        areas: &[SnapArea],
        want: f32,
        from: Option<f32>,
        other: (&Axis, f32, Size),
    ) -> Option<(f32, usize)> {
        let direction = from.map_or(0.0, |from| want - from);
        let mut best: Option<(f32, f32, usize)> = None;
        let mut barrier: Option<(f32, usize)> = None;
        for (i, area) in areas.iter().enumerate() {
            let Some(p) = self.positions(area) else {
                continue;
            };
            if !other.0.shows(area, other.1, other.2) {
                continue;
            }
            let at = want.max(p.from).min(p.to);
            if let (Some(from), true) = (from, direction != 0.0) {
                // Only positions in the direction of the scroll.
                if (at - from) * direction <= 0.0 {
                    continue;
                }
                // An area to stop at between the start and the target.
                if area.stop && (want - p.from) * direction > 0.0 {
                    let first = barrier.is_none_or(|(b, _)| (b - p.from) * direction > 0.0);
                    if (p.from - from) * direction > 0.0 && first {
                        barrier = Some((p.from, i));
                    }
                }
            }
            let distance = (at - want).abs();
            let better = best.is_none_or(|(d, b, _)| distance < d || (distance == d && at < b));
            if distance <= self.reach && better {
                best = Some((distance, at, i));
            }
        }
        barrier.or(best.map(|(_, at, i)| (at, i)))
    }
}

/// The snap position of `container` for a scroll to `want` (whole px, in
/// the scroll range); `None` if it does not snap there.
pub(crate) fn choose(
    container: &SnapContainer,
    port: Port,
    want: Point,
    from: SnapFrom,
) -> Option<Snapped> {
    let x_axis = Axis::new(container, port, false);
    let y_axis = Axis::new(container, port, true);
    let from = match from {
        SnapFrom::Position => None,
        SnapFrom::Offset(p) => Some(p),
    };
    let search = |axis: &Axis, other: &Axis, other_at: f32| {
        let from = from.map(|p| axis.value(p));
        let want = axis.value(want);
        let find = |from| axis.search(&container.areas, want, from, (other, other_at, port.size));
        // Nothing in the direction of the scroll: the nearest at all.
        find(from).or_else(|| from.and_then(|_| find(None)))
    };
    let mut x = container
        .x
        .then(|| search(&x_axis, &y_axis, want.y))
        .flatten();
    let mut y = container
        .y
        .then(|| search(&y_axis, &x_axis, want.x))
        .flatten();
    if container.x && container.y {
        let together = match (x, y) {
            (Some((at_x, i)), Some((at_y, j))) => {
                let sees = |axis: &Axis, i: usize, at: f32| {
                    container
                        .areas
                        .get(i)
                        .is_some_and(|a| axis.shows(a, at, port.size))
                };
                sees(&y_axis, i, at_y) && sees(&x_axis, j, at_x)
            }
            _ => false,
        };
        if !together {
            let distance = |found: Option<(f32, usize)>, want: f32| {
                found.map_or(f32::INFINITY, |(at, _)| (at - want).abs())
            };
            if x.is_some() && distance(x, want.x) <= distance(y, want.y) {
                y = x.and_then(|(at, _)| search(&y_axis, &x_axis, at));
            } else if y.is_some() {
                x = y.and_then(|(at, _)| search(&x_axis, &y_axis, at));
            }
        }
    }
    if x.is_none() && y.is_none() {
        return None;
    }
    let node = |found: Option<(f32, usize)>| {
        found
            .and_then(|(_, i)| container.areas.get(i))
            .map(|a| a.node)
    };
    Some(Snapped {
        offset: Point::new(x.map_or(want.x, |v| v.0), y.map_or(want.y, |v| v.0)),
        nodes: [node(x), node(y)],
    })
}

/// The position after a new layout: the areas that the container was
/// snapped to (`nodes`) are found again where they are now (CSS Scroll Snap
/// 1 §6.3); an axis without one snaps from the offset `at`.
pub(crate) fn again(
    container: &SnapContainer,
    port: Port,
    at: Point,
    nodes: [Option<NodeId>; 2],
) -> Option<Snapped> {
    let mut want = at;
    for (node, vertical) in nodes.into_iter().zip([false, true]) {
        let axis = Axis::new(container, port, vertical);
        let area = node.and_then(|n| container.areas.iter().find(|a| a.node == n));
        if let Some(p) = area.and_then(|a| axis.positions(a)) {
            let value = if vertical { &mut want.y } else { &mut want.x };
            *value = value.max(p.from).min(p.to);
        }
    }
    choose(container, port, want, SnapFrom::Position)
}

#[cfg(test)]
mod tests {
    use super::*;
    use swb_layout::Rect;

    fn area(i: usize, rect: Rect, align: SnapAlign) -> SnapArea {
        SnapArea {
            node: NodeId::from_index(i).expect("a node"),
            rect,
            x: align,
            y: SnapAlign::None,
            stop: false,
        }
    }

    /// Ten items of `width` px, 10 px apart, in a scrollport of `port` px.
    fn row(width: f32, port: f32, align: SnapAlign, mandatory: bool) -> (SnapContainer, Port) {
        let areas = (0..10)
            .map(|i| {
                let x = i as f32 * (width + 10.0);
                area(i, Rect::new(x, 0.0, width, 100.0), align)
            })
            .collect();
        let container = SnapContainer {
            node: None,
            x: true,
            y: false,
            mandatory,
            padding: [0.0; 4],
            areas,
        };
        let port = Port {
            size: Size::new(port, 100.0),
            scale: 1.0,
            max: Point::new(1800.0, 0.0),
        };
        (container, port)
    }

    /// Checks `(wanted, offset)` rows of scrolls to a position.
    fn check(name: &str, (c, port): &(SnapContainer, Port), rows: &[(f32, f32)]) {
        for &(want, result) in rows {
            let at = Point::new(want.min(port.max.x), 0.0);
            let to = choose(c, *port, at, SnapFrom::Position).map_or(at, |s| s.offset);
            assert_eq!(to.x, result, "{name}: {want}");
        }
    }

    fn by((c, port): &(SnapContainer, Port), from: f32, delta: f32) -> f32 {
        let want = Point::new(from + delta, 0.0);
        choose(c, *port, want, SnapFrom::Offset(Point::new(from, 0.0)))
            .map_or(want, |s| s.offset)
            .x
    }

    /// Chrome 159, `scrollTo` in a 300 px container.
    #[test]
    fn mandatory_positions() {
        check(
            "start",
            &row(200.0, 300.0, SnapAlign::Start, true),
            &[
                (50.0, 0.0),
                (104.0, 0.0),
                (105.0, 0.0),
                (106.0, 210.0),
                (310.0, 210.0),
                (315.0, 210.0),
                (316.0, 420.0),
                (1700.0, 1680.0),
                (1790.0, 1800.0),
            ],
        );
        check(
            "center",
            &row(200.0, 300.0, SnapAlign::Center, true),
            &[
                (50.0, 0.0),
                (104.0, 160.0),
                (210.0, 160.0),
                (310.0, 370.0),
                (1700.0, 1630.0),
                (5000.0, 1800.0),
            ],
        );
        check(
            "end",
            &row(200.0, 300.0, SnapAlign::End, true),
            &[
                (50.0, 0.0),
                (104.0, 110.0),
                (310.0, 320.0),
                (1700.0, 1790.0),
                (5000.0, 1790.0),
            ],
        );
        // Items that cover the scrollport.
        check(
            "large",
            &row(900.0, 300.0, SnapAlign::Start, true),
            &[
                (300.0, 300.0),
                (600.0, 600.0),
                (601.0, 600.0),
                (700.0, 600.0),
                (800.0, 910.0),
                (911.0, 911.0),
            ],
        );
    }

    #[test]
    fn proximity_reaches_a_third_of_the_scrollport() {
        check(
            "300",
            &row(200.0, 300.0, SnapAlign::Start, false),
            &[(100.0, 0.0), (101.0, 101.0), (110.0, 210.0)],
        );
        check(
            "large",
            &row(900.0, 600.0, SnapAlign::Start, false),
            &[
                (300.0, 300.0),
                (301.0, 300.0),
                (500.0, 300.0),
                (501.0, 501.0),
                (709.0, 709.0),
                (710.0, 910.0),
            ],
        );
    }

    #[test]
    fn padding_and_margin_move_the_position() {
        let (mut c, port) = row(200.0, 300.0, SnapAlign::Start, true);
        c.padding[3] = 20.0;
        for a in &mut c.areas {
            a.rect.x -= 5.0;
            a.rect.width += 5.0;
        }
        check(
            "padding",
            &(c, port),
            &[(104.0, 185.0), (310.0, 395.0), (1700.0, 1655.0)],
        );
    }

    #[test]
    fn a_scroll_by_a_delta_goes_in_its_direction() {
        let mut items = row(200.0, 300.0, SnapAlign::Start, true);
        assert_eq!(by(&items, 0.0, 30.0), 210.0);
        assert_eq!(by(&items, 0.0, 700.0), 630.0);
        assert_eq!(by(&items, 420.0, -40.0), 210.0);
        for a in &mut items.0.areas {
            a.stop = true;
        }
        assert_eq!(by(&items, 0.0, 700.0), 210.0);
        assert_eq!(by(&items, 630.0, -500.0), 420.0);
    }

    /// Three boxes of 100 px at (100, 0), (500, 900) and (900, 0) in a
    /// container of 300 x 200 px with `both mandatory`, then `x`.
    #[test]
    fn an_area_must_be_visible_on_the_other_axis() {
        let areas = [(100.0, 0.0), (500.0, 900.0), (900.0, 0.0)]
            .iter()
            .enumerate()
            .map(|(i, &(x, y))| {
                let mut a = area(i, Rect::new(x, y, 100.0, 100.0), SnapAlign::Start);
                a.y = SnapAlign::Start;
                a
            })
            .collect();
        let mut c = SnapContainer {
            node: None,
            x: true,
            y: true,
            mandatory: true,
            padding: [0.0; 4],
            areas,
        };
        let port = Port {
            size: Size::new(300.0, 200.0),
            scale: 1.0,
            max: Point::new(1700.0, 1800.0),
        };
        let to = |c: &SnapContainer, x: f32, y: f32| {
            let want = Point::new(x, y);
            let p = choose(c, port, want, SnapFrom::Position).map_or(want, |s| s.offset);
            (p.x, p.y)
        };
        for (x, y, result) in [
            (0.0, 0.0, (100.0, 0.0)),
            (500.0, 0.0, (100.0, 0.0)),
            (460.0, 300.0, (500.0, 900.0)),
            (500.0, 850.0, (500.0, 900.0)),
            (0.0, 900.0, (500.0, 900.0)),
            (0.0, 300.0, (100.0, 0.0)),
            (800.0, 0.0, (900.0, 0.0)),
            (800.0, 900.0, (500.0, 900.0)),
            (300.0, 500.0, (500.0, 900.0)),
        ] {
            assert_eq!(to(&c, x, y), result, "both: {x}, {y}");
        }
        c.y = false;
        assert_eq!(to(&c, 460.0, 300.0), (460.0, 300.0));
        assert_eq!(to(&c, 0.0, 900.0), (500.0, 900.0));
    }

    #[test]
    fn a_new_layout_keeps_the_element() {
        let (mut c, port) = row(200.0, 300.0, SnapAlign::Start, true);
        for a in &mut c.areas[1..] {
            a.rect.x += 100.0;
        }
        let nodes = [NodeId::from_index(2), None];
        let at = again(&c, port, Point::new(420.0, 0.0), nodes).expect("a position");
        assert_eq!(at.offset.x, 520.0);
        assert_eq!(at.nodes[0], NodeId::from_index(2));
    }
}
