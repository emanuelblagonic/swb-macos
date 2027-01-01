//! Tests of the steps of a `filter` element. The pixels of Chrome are in
//! `crates/engine/tests/svg_filters.rs`.

use std::sync::Arc;

use swb_style::{
    Convolution, ConvolveEdge, FilterColor, FilterFunction, FilterStep, Rgba, Turbulence,
};

use super::*;
use crate::filter::{backward_reach, device_ops, grow, list_reach};

const SIZE: usize = 60;

const SOURCE: FilterInput = FilterInput::Source;

fn step(primitive: FilterPrimitive) -> FilterStep {
    FilterStep {
        area: [5.0, 5.0, 50.0, 50.0],
        linear: true,
        primitive,
    }
}

fn graph(steps: Vec<FilterStep>) -> FilterGraph {
    FilterGraph {
        region: [5.0, 5.0, 50.0, 50.0],
        scale: [1.0, 1.0],
        origin: [0.0, 0.0],
        snapped: false,
        steps: Arc::from(steps),
    }
}

/// A layer of `width` by `height` px at (`x`, `y`) of a picture with colors and alphas
/// that change everywhere inside of a square.
fn layer(x: i32, y: i32, width: usize, height: usize) -> Vec<u8> {
    let mut data = Vec::with_capacity(width * height * 4);
    for row in y..y + height as i32 {
        for column in x..x + width as i32 {
            if (15..45).contains(&column) && (12..40).contains(&row) {
                let alpha = (column * 37 + row * 91) % 200 + 56;
                let part = |v: i32| (v % (alpha + 1)) as u8;
                data.extend([
                    part(column * 13),
                    part(row * 7),
                    part(column * row),
                    alpha as u8,
                ]);
            } else {
                data.extend([0; 4]);
            }
        }
    }
    data
}

fn flood(color: Rgba) -> FilterPrimitive {
    FilterPrimitive::Flood(FilterColor {
        color,
        opacity: 1.0,
    })
}

/// One of each primitive that reads other pixels, as a graph.
fn graphs() -> Vec<(&'static str, FilterGraph)> {
    let one = |primitive| graph(vec![step(primitive)]);
    let noise = Turbulence {
        frequency: [0.05, 0.1],
        octaves: 3,
        seed: 4.0,
        fractal: false,
        stitch: None,
    };
    let kernel = |edge| {
        FilterPrimitive::Convolve(
            SOURCE,
            Arc::new(Convolution {
                order: [3, 5],
                kernel: (0..15).map(|v| v as f32 / 50.0 - 0.1).collect(),
                divisor: 1.0,
                bias: 0.1,
                target: [1, 2],
                edge,
                preserve_alpha: false,
            }),
        )
    };
    let light = |light| {
        FilterPrimitive::Lighting(
            SOURCE,
            Box::new(Lighting {
                light,
                color: Rgba::rgb(255, 200, 100),
                surface: 4.0,
                constant: 1.0,
                specular: None,
            }),
        )
    };
    let small = FilterStep {
        area: [18.0, 15.0, 9.0, 7.0],
        ..step(FilterPrimitive::Offset(SOURCE, [0.0, 0.0]))
    };
    vec![
        ("blur", one(FilterPrimitive::Blur(SOURCE, [2.0, 0.0]))),
        ("offset", one(FilterPrimitive::Offset(SOURCE, [4.5, -3.0]))),
        (
            "morphology",
            one(FilterPrimitive::Morphology(SOURCE, true, [3.0, 1.0])),
        ),
        ("wrap", one(kernel(ConvolveEdge::Wrap))),
        ("duplicate", one(kernel(ConvolveEdge::Duplicate))),
        ("light", one(light(Light::Point([30.0, 30.0, 10.0])))),
        ("noise", one(FilterPrimitive::Turbulence(noise))),
        (
            "displacement",
            graph(vec![
                step(FilterPrimitive::Turbulence(noise)),
                step(FilterPrimitive::Displacement {
                    input: SOURCE,
                    map: FilterInput::Step(0),
                    scale: [12.0, 8.0],
                    channels: [0, 3],
                }),
            ]),
        ),
        (
            "tile",
            graph(vec![
                small,
                step(FilterPrimitive::Tile(
                    FilterInput::Step(0),
                    [18.0, 15.0, 9.0, 7.0],
                )),
            ]),
        ),
        (
            "shadow",
            graph(vec![
                step(FilterPrimitive::Blur(FilterInput::SourceAlpha, [2.0, 2.0])),
                step(FilterPrimitive::Offset(FilterInput::Step(0), [6.0, 6.0])),
                step(flood(Rgba::rgb(200, 0, 0))),
                step(FilterPrimitive::Composite(
                    FilterInput::Step(2),
                    FilterInput::Step(1),
                    CompositeStep::In,
                )),
                step(FilterPrimitive::Merge(Arc::from([
                    FilterInput::Step(3),
                    SOURCE,
                ]))),
            ]),
        ),
    ]
}

/// The result of a part is that part of the result: the layer of the part has what
/// [`Graph::needs`] says.
#[test]
fn a_part_of_the_result_needs_only_what_the_steps_say() {
    for (name, graph) in graphs() {
        let whole = Graph::new(&graph, 1.0, Point::default());
        let mut all = layer(0, 0, SIZE, SIZE);
        whole.apply(&mut all, SIZE, SIZE);
        assert!(all.iter().any(|v| *v > 0), "{name} draws");
        let shown = Rect::new(20.0, 22.0, 9.0, 11.0);
        let (source, drawn) = whole.needs(&shown);
        let area = [source, drawn]
            .into_iter()
            .flatten()
            .fold(shown, |a, b| a.union(&b));
        let [x, y, width, height] = [area.x, area.y, area.width, area.height].map(|v| v as i32);
        let (width, height) = (width as usize, height as usize);
        let mut part = layer(x, y, width, height);
        let mut moved = whole.clone();
        moved.moved_to(x, y);
        moved.apply(&mut part, width, height);
        for row in 22..33 {
            for column in 20..29 {
                let a = (row * SIZE + column) * 4;
                let b = ((row as i32 - y) as usize * width + (column as i32 - x) as usize) * 4;
                assert_eq!(all[a..a + 4], part[b..b + 4], "{name} at {column}, {row}");
            }
        }
    }
}

#[test]
fn the_margins_hold_what_a_part_needs() {
    for (name, graph) in graphs() {
        let graph = Graph::new(&graph, 2.0, Point::default());
        let shown = Rect::new(50.0, 40.0, 1.0, 1.0);
        let reach = graph.reach();
        let most = grow(shown, reach);
        let (source, drawn) = graph.needs(&shown);
        for part in [source, drawn].into_iter().flatten() {
            assert!(
                most.contains_rect(&part, 0.1),
                "{name}: {part:?} in {reach:?}"
            );
        }
    }
}

/// The passes of a blur need room beyond the region, or its edge gets lighter.
#[test]
fn a_layer_has_room_for_the_passes_of_a_blur() {
    let content = Rect::new(15.0, 12.0, 30.0, 28.0);
    let area = [content.x, content.y, content.width, content.height];
    let blur = FilterStep {
        area,
        ..step(FilterPrimitive::Blur(SOURCE, [5.0, 3.0]))
    };
    let graph = Graph::new(&graph(vec![blur]), 1.0, Point::default());
    let room = graph.room(Some(content)).expect("the blur has room");
    assert!(room.contains_rect(&content.outset(7.0), 0.1), "{room:?}");
    let drawn = |area: Rect| {
        let [x, y, width, height] = [area.x, area.y, area.width, area.height].map(|v| v as i32);
        let mut data = layer(x, y, width as usize, height as usize);
        let mut moved = graph.clone();
        moved.moved_to(x, y);
        moved.apply(&mut data, width as usize, height as usize);
        let at = ((26 - y) * width + 15 - x) as usize * 4;
        data.get(at..at + 120).map(<[u8]>::to_vec)
    };
    let needed = drawn(room);
    assert!(needed.is_some());
    assert_eq!(needed, drawn(content.outset(60.0)));
    // A blur far from its input has nothing to draw.
    assert_eq!(graph.room(None).map(|r| r.width), Some(content.width));
}

#[test]
fn a_graph_without_steps_draws_nothing() {
    let graph = Graph::new(&graph(Vec::new()), 1.0, Point::default());
    let mut data = layer(0, 0, SIZE, SIZE);
    graph.apply(&mut data, SIZE, SIZE);
    assert!(data.iter().all(|v| *v == 0));
    assert_eq!(graph.output().rect(), None);
}

#[test]
fn a_step_shows_only_in_its_area() {
    let mut steps = vec![step(flood(Rgba::rgb(255, 0, 0)))];
    steps[0].area = [10.0, 10.0, 45.0, 5.5];
    let graph = Graph::new(&graph(steps), 1.0, Point::default());
    let mut data = vec![0; SIZE * SIZE * 4];
    graph.apply(&mut data, SIZE, SIZE);
    let red = |x: usize, y: usize| data[(y * SIZE + x) * 4] == 255;
    // The edges go outwards to whole px.
    assert!(red(10, 10) && red(54, 15));
    assert!(!red(9, 10) && !red(55, 10) && !red(10, 16));
}

#[test]
fn the_pictures_go_away_after_their_last_use() {
    let chain = (0..100).map(|i| {
        let input = match i {
            0 => SOURCE,
            _ => FilterInput::Step(i - 1),
        };
        step(FilterPrimitive::Offset(input, [1.0, 0.0]))
    });
    let graph = Graph::new(&graph(chain.collect()), 1.0, Point::default());
    assert!(graph.pictures() <= 3, "{}", graph.pictures());
}

#[test]
fn the_reach_for_the_damage_holds_at_every_scale() {
    let blur = FilterPrimitive::Blur(SOURCE, [150.0, 2.0]);
    let kernel = FilterPrimitive::Convolve(
        SOURCE,
        Arc::new(Convolution {
            order: [64, 1],
            kernel: vec![1.0; 64],
            divisor: 64.0,
            bias: 0.0,
            target: [0, 0],
            edge: ConvolveEdge::None,
            preserve_alpha: false,
        }),
    );
    for primitive in [blur, kernel] {
        let graph = graph(vec![step(primitive)]);
        for scale in [0.5, 1.0, 2.0, 4.0] {
            let all = list_reach(&[FilterFunction::Graph(Arc::new(graph.clone()))], scale);
            // The layer can have another resolution than the picture.
            for drawn in [scale, scale / 2.0] {
                let reach = Graph::new(&graph, drawn, Point::default()).reach();
                let needed = reach.left.max(reach.right) as f32 * scale / drawn;
                assert!(all >= needed, "{all} < {needed} at {scale}, {drawn}");
            }
        }
    }
}

#[test]
fn huge_numbers_do_not_overflow() {
    let noise = |stitch| Turbulence {
        frequency: [1e30, f32::MAX],
        octaves: 10,
        seed: 1.0,
        fractal: true,
        stitch,
    };
    for stitch in [None, Some([1e30, 50.0])] {
        let steps = vec![step(FilterPrimitive::Turbulence(noise(stitch)))];
        let graph = Graph::new(&graph(steps), 2.0, Point::default());
        let mut data = layer(0, 0, SIZE, SIZE);
        graph.apply(&mut data, SIZE, SIZE);
    }
    // Each tile can read everything.
    let tiles = (0..256).map(|_| step(FilterPrimitive::Tile(SOURCE, [5.0, 5.0, 50.0, 50.0])));
    let tiles = FilterFunction::Graph(Arc::new(graph(tiles.collect())));
    let ops = device_ops(&vec![tiles; 20], Rgba::BLACK, 1.0, Point::default());
    let area = grow(Rect::new(0.0, 0.0, 10.0, 10.0), backward_reach(&ops));
    assert!(area.width > 1e6 && area.width.is_finite());
}

#[test]
fn a_merge_holds_two_pictures_at_a_time() {
    let merge = |inputs| {
        graph(vec![step(FilterPrimitive::Merge(
            vec![SOURCE; inputs].into(),
        ))])
    };
    let pictures = |graph| Graph::new(&graph, 1.0, Point::default()).pictures();
    assert_eq!(pictures(merge(2)), pictures(merge(50)));
}
