//! The `filter` elements that `filter: url(#id)` and `backdrop-filter: url(#id)` refer
//! to (Filter Effects 1 §8 and §9,
//! <https://drafts.fxtf.org/filter-effects-1/#FilterElement>; ADR 0215).
//!
//! As a mask (`references.rs`), an element is read once for each document
//! ([`FilterDef`]) and placed when the drawing commands are made: the region and the
//! subregions depend on the bounding box of the element that has the filter. The result
//! is a [`FilterGraph`] in the user space of that element.
//!
//! What Chrome 159 does where the specification leaves room (measured):
//!
//! - Percentages refer to the viewport of the element that has the filter, not to that of
//!   the definition; for a box outside of inline SVG, to its border box. The bounding box
//!   of such a box is its visual overflow.
//! - A filter without a primitive, or with a region without an area, hides an SVG element
//!   if it is the only function. In a list of functions, and for other boxes, it has no
//!   effect. A reference without a `filter` element never has one.
//! - A missing `in` is the result before (the source for the first primitive); so is the
//!   name of no earlier result and `BackgroundImage`, `FillPaint` and the like. The latest
//!   earlier result of a name counts. Unknown elements are skipped.
//! - The default subregion is the union of the subregions of the inputs; the filter region
//!   if an input is a standard one, without inputs, and for `feTile`.
//! - The region cuts every result but that of `feTile`. The tile itself is the whole
//!   subregion of the input, also where the region cuts that.
//! - A `filter` in a subtree with `display: none` works, but its primitives have no style:
//!   `feFlood`, `feDropShadow` and the lights are skipped, and the color space is sRGB
//!   if the primitive has no attribute for it.
//!
//! Departure (backlog): a filter with an `feImage` has no effect.

use std::collections::HashMap;
use std::sync::Arc;

use swb_dom::{ElementData, NodeId, ns};
use swb_style::smil::SmilDocument;
use swb_style::{
    ColorInterpolationFilters, CompositeStep, ComputedStyle, Convolution, ConvolveEdge, Filter,
    FilterArea, FilterColor, FilterFunction, FilterGraph, FilterInput, FilterPrimitive, FilterStep,
    LengthPercentage, Light, Lighting, MixBlendMode, TransferFunction, TreeReference, Turbulence,
    hue_rotate_matrix, saturate_matrix,
};

use super::clip::SameClips;
use super::draw::Viewport;
use super::references::{Area, Definition, Target, Templates, svg_element};
use super::{Builder, animated_attr, parse_length};
use crate::geom::Rect;

/// The most primitives of one `filter` element, and the most nodes of one `feMerge`. A
/// filter with more has no effect.
const MAX_STEPS: usize = 256;

/// The most numbers of one list attribute (a table, a kernel).
const MAX_NUMBERS: usize = 4096;

/// A `filter` element.
#[derive(Debug)]
pub(crate) struct FilterDef {
    /// The filter region.
    area: Area,
    /// True for `primitiveUnits="objectBoundingBox"`.
    primitive_bbox: bool,
    steps: Vec<StepDef>,
}

/// A filter primitive. The distances are in the units of the primitives.
#[derive(Debug)]
struct StepDef {
    /// The style that gives its colors and its color space.
    style: Option<Arc<ComputedStyle>>,
    /// The `x`, `y`, `width` and `height` that it has.
    area: [Option<LengthPercentage>; 4],
    linear: bool,
    primitive: FilterPrimitive,
}

impl Definition for FilterDef {
    fn depth(&self) -> usize {
        1
    }
}

/// True if `style` refers to a `filter` element.
pub(super) fn refers(style: &ComputedStyle) -> bool {
    filter_ids(style).next().is_some()
}

/// The `filter` elements that `style` refers to.
pub(super) fn filter_ids(style: &ComputedStyle) -> impl Iterator<Item = &TreeReference> {
    let backdrop = style.backdrop_filter.references();
    style.filter.references().chain(backdrop)
}

impl FilterDef {
    /// What a use of the filter takes from the limits.
    pub(super) fn cost(&self) -> usize {
        self.steps.len() + 1
    }

    /// The styles that it holds.
    pub(super) fn styles(&self) -> impl Iterator<Item = &Arc<ComputedStyle>> {
        self.steps.iter().filter_map(|step| step.style.as_ref())
    }

    /// The filter for an element with the bounding box `bbox`; `None` without a step or
    /// without a region.
    fn place(&self, bbox: Option<Rect>, viewport: Viewport) -> Option<FilterGraph> {
        let target = Target {
            matrix: crate::geom::Matrix::IDENTITY,
            bbox,
            viewport,
        };
        if self.steps.is_empty() || !self.area.is_positive(viewport) {
            return None;
        }
        let region = self.area.resolve(&target).filter(has_area)?;
        let units = Units {
            bbox: self.primitive_bbox.then(|| bbox.unwrap_or_default()),
            viewport,
        };
        let mut areas: Vec<Rect> = Vec::with_capacity(self.steps.len());
        // The subregions as written, which the region does not cut.
        let mut wholes: Vec<Rect> = Vec::with_capacity(self.steps.len());
        let mut steps = Vec::with_capacity(self.steps.len());
        for step in &self.steps {
            let whole = units.area(step, default_area(&step.primitive, &areas, region));
            let tiles = matches!(step.primitive, FilterPrimitive::Tile(..));
            let area = if !has_area(&whole) {
                Rect::default()
            } else if tiles {
                whole
            } else {
                whole.intersection(&region).unwrap_or_default()
            };
            let mut primitive = units.primitive(&step.primitive);
            if let FilterPrimitive::Tile(FilterInput::Step(i), tile) = &mut primitive {
                *tile = parts(&wholes.get(*i).copied().unwrap_or(region));
            } else if let FilterPrimitive::Tile(_, tile) = &mut primitive {
                *tile = parts(&region);
            } else if let FilterPrimitive::Turbulence(turbulence) = &mut primitive
                && let Some(size) = &mut turbulence.stitch
            {
                *size = [area.width, area.height];
            }
            areas.push(area);
            wholes.push(whole);
            steps.push(FilterStep {
                area: parts(&area),
                linear: step.linear,
                primitive,
            });
        }
        Some(FilterGraph {
            region: parts(&region),
            scale: [1.0, 1.0],
            origin: [0.0, 0.0],
            snapped: false,
            steps: Arc::from(steps),
        })
    }
}

fn has_area(r: &Rect) -> bool {
    r.width > 0.0 && r.height > 0.0 && parts(r).iter().all(|v| v.is_finite())
}

fn parts(r: &Rect) -> FilterArea {
    [r.x, r.y, r.width, r.height]
}

/// The subregion of a primitive without attributes for it, after steps with `areas`.
fn default_area(primitive: &FilterPrimitive, areas: &[Rect], region: Rect) -> Rect {
    if matches!(primitive, FilterPrimitive::Tile(..)) {
        return region;
    }
    let mut union: Option<Rect> = None;
    for input in primitive.inputs() {
        let FilterInput::Step(i) = input else {
            return region;
        };
        // An area of the size 0 has no place.
        let area = areas.get(i).copied().filter(has_area);
        union = match (union, area) {
            (Some(a), Some(b)) => Some(a.union(&b)),
            (a, b) => a.or(b),
        };
    }
    if primitive.inputs().is_empty() {
        return region;
    }
    union.unwrap_or_default()
}

/// The units of the primitives of a filter.
struct Units {
    /// The bounding box for `primitiveUnits="objectBoundingBox"`.
    bbox: Option<Rect>,
    viewport: Viewport,
}

impl Units {
    /// The subregion of `step`, which is `default` where it has no attribute.
    fn area(&self, step: &StepDef, default: Rect) -> Rect {
        let [x, y, width, height] = &step.area;
        let used = |length: &Option<LengthPercentage>, default: f32, (from, unit, basis)| {
            let Some(length) = length else {
                return default;
            };
            match self.bbox {
                Some(_) => from + length.resolve(1.0) * unit,
                None => length.resolve(basis),
            }
        };
        let b = self.bbox.unwrap_or_default();
        let (across, down) = (self.viewport.width, self.viewport.height);
        Rect::new(
            used(x, default.x, (b.x, b.width, across)),
            used(y, default.y, (b.y, b.height, down)),
            used(width, default.width, (0.0, b.width, across)),
            used(height, default.height, (0.0, b.height, down)),
        )
    }

    /// `primitive` with its distances in user units.
    fn primitive(&self, primitive: &FilterPrimitive) -> FilterPrimitive {
        let Some(b) = self.bbox else {
            return primitive.clone();
        };
        let depth = f32::midpoint(b.width.powi(2), b.height.powi(2)).sqrt();
        let scaled = |v: [f32; 2]| [v[0] * b.width, v[1] * b.height];
        let point = |v: [f32; 3]| [b.x + v[0] * b.width, b.y + v[1] * b.height, v[2] * depth];
        match primitive {
            FilterPrimitive::Blur(input, sigma) => FilterPrimitive::Blur(*input, scaled(*sigma)),
            FilterPrimitive::Offset(input, by) => FilterPrimitive::Offset(*input, scaled(*by)),
            FilterPrimitive::Shadow {
                input,
                offset,
                sigma,
                color,
            } => FilterPrimitive::Shadow {
                input: *input,
                offset: scaled(*offset),
                sigma: scaled(*sigma),
                color: *color,
            },
            FilterPrimitive::Morphology(input, dilate, radius) => {
                FilterPrimitive::Morphology(*input, *dilate, scaled(*radius))
            }
            FilterPrimitive::Displacement {
                input,
                map,
                scale,
                channels,
            } => FilterPrimitive::Displacement {
                input: *input,
                map: *map,
                // On both axes a fraction of the width.
                scale: scale.map(|v| v * b.width),
                channels: *channels,
            },
            FilterPrimitive::Lighting(input, lighting) => {
                let light = match lighting.light {
                    Light::Distant(direction) => Light::Distant(direction),
                    Light::Point(at) => Light::Point(point(at)),
                    Light::Spot {
                        from,
                        at,
                        exponent,
                        cone,
                    } => Light::Spot {
                        from: point(from),
                        at: point(at),
                        exponent,
                        cone,
                    },
                };
                let lighting = Lighting {
                    light,
                    ..**lighting
                };
                FilterPrimitive::Lighting(*input, Box::new(lighting))
            }
            other => other.clone(),
        }
    }
}

/// The filters that were read, by reference.
pub(super) type Filters = std::collections::BTreeMap<TreeReference, Option<Arc<FilterDef>>>;

/// The functions of `filter` for an element with the bounding box `bbox`, with the graphs
/// of its references. `hides` is true for an element of inline SVG, which an empty filter
/// hides. `None` if nothing is left to do.
pub(super) fn functions(
    filter: &Filter,
    filters: &Filters,
    (bbox, viewport): (Option<Rect>, Viewport),
    hides: bool,
) -> Option<Arc<[FilterFunction]>> {
    let list = filter.list()?;
    if filter.references().next().is_none() {
        return Some(Arc::clone(list));
    }
    let mut out = Vec::with_capacity(list.len());
    for function in list.iter() {
        let FilterFunction::Url(reference) = function else {
            out.push(function.clone());
            continue;
        };
        let Some(Some(def)) = filters.get(reference) else {
            continue;
        };
        match def.place(bbox, viewport) {
            Some(graph) => out.push(FilterFunction::Graph(Arc::new(graph))),
            None if hides && list.len() == 1 => {
                out.push(FilterFunction::Graph(Arc::new(FilterGraph {
                    region: [0.0; 4],
                    scale: [1.0, 1.0],
                    origin: [0.0, 0.0],
                    snapped: false,
                    steps: Arc::from([]),
                })));
            }
            None => {}
        }
    }
    (!out.is_empty()).then(|| Arc::from(out))
}

/// The attributes of a primitive.
#[derive(Clone, Copy)]
struct Attributes<'a> {
    node: NodeId,
    element: &'a ElementData,
    smil: Option<&'a SmilDocument>,
}

impl<'a> Attributes<'a> {
    fn get(&self, name: &str) -> Option<&'a str> {
        animated_attr(self.smil, self.node, self.element, name)
    }

    /// The number `name`; `default` if it is missing or invalid.
    fn number(&self, name: &str, default: f32) -> f32 {
        self.get(name).and_then(number).unwrap_or(default)
    }

    /// The one or two numbers of `name`, for the two axes; `None` if it is missing or
    /// invalid.
    fn pair(&self, name: &str) -> Option<[f32; 2]> {
        match *numbers(self.get(name)?)? {
            [both] => Some([both; 2]),
            [x, y] => Some([x, y]),
            _ => None,
        }
    }
}

/// The number `text`.
fn number(text: &str) -> Option<f32> {
    let text = text.trim();
    let starts = text.trim_start_matches(['+', '-']);
    if !starts.starts_with(|c: char| c.is_ascii_digit() || c == '.') {
        return None;
    }
    text.parse().ok().filter(|v: &f32| v.is_finite())
}

/// The numbers of the list `text`, which spaces and commas separate.
fn numbers(text: &str) -> Option<Vec<f32>> {
    text.split(|c: char| c.is_ascii_whitespace() || c == ',')
        .filter(|part| !part.is_empty())
        .take(MAX_NUMBERS)
        .map(number)
        .collect()
}

/// The results of the primitives that were read.
#[derive(Default)]
struct Results<'a> {
    count: usize,
    /// The latest step of each name.
    names: HashMap<&'a str, usize>,
}

impl<'a> Results<'a> {
    /// The input that the attribute `name` of a primitive names.
    fn input(&self, attributes: &Attributes<'a>, name: &str) -> FilterInput {
        match attributes.get(name) {
            Some("SourceGraphic") => return FilterInput::Source,
            Some("SourceAlpha") => return FilterInput::SourceAlpha,
            Some(name) => {
                if let Some(&step) = self.names.get(name) {
                    return FilterInput::Step(step);
                }
            }
            None => {}
        }
        match self.count.checked_sub(1) {
            Some(before) => FilterInput::Step(before),
            None => FilterInput::Source,
        }
    }
}

impl Builder<'_> {
    /// Reads the `filter` elements that `style` refers to.
    pub(super) fn read_filters(&mut self, style: &ComputedStyle) {
        for id in filter_ids(style) {
            if self.references.filters.contains_key(id) {
                continue;
            }
            let node = self.budget.referenced(self.doc, id);
            let filter = node.and_then(|node| {
                self.definition(node, |budget| &mut budget.filters, Self::read_filter)
            });
            self.references.filters.insert(id.clone(), filter);
        }
    }

    /// Reads the `filter` elements that `style` of an SVG element refers to, and takes
    /// them from the budget. Past the limit, the `<svg>` is drawn without the filter.
    pub(super) fn filter_references(&mut self, style: &ComputedStyle) {
        self.read_filters(style);
        for id in style.filter.references() {
            if let Some(Some(def)) = self.references.filters.get(id).cloned()
                && !self.take_steps(def.cost())
            {
                self.references.filters.insert(id.clone(), None);
            }
        }
    }

    /// Reads the `filter` element `node`; `None` if it is not one, or has something that
    /// swb does not do.
    fn read_filter(&mut self, node: NodeId) -> Option<FilterDef> {
        let (doc, styles) = (self.doc, self.styles);
        let e = svg_element(doc, node, &["filter"])?;
        let font_size = styles.get(node).map_or(16.0, |s| s.font_size);
        let from = Templates::of(node, e, self.smil, font_size);
        let mut steps = Vec::new();
        let mut results = Results::default();
        for child in doc.children(node) {
            self.charge(1)?;
            let Some(e) = doc.element(child).filter(|e| e.name.ns == ns!(svg)) else {
                continue;
            };
            let attributes = Attributes {
                node: child,
                element: e,
                smil: self.smil,
            };
            let style = self.rendered_style(child);
            let primitive = match &**e.local_name() {
                "feImage" => {
                    log::warn!("a filter with an feImage is not supported");
                    return None;
                }
                "feMerge" => Some(self.merge(child, &results)?),
                "feComponentTransfer" => {
                    Some(self.transfer(child, results.input(&attributes, "in"))?)
                }
                "feDiffuseLighting" | "feSpecularLighting" => {
                    self.lighting(child, &attributes, &results, style.as_deref())
                }
                name => primitive(name, &attributes, &results, style.as_deref()),
            };
            let Some(primitive) = primitive else {
                continue;
            };
            if steps.len() >= MAX_STEPS {
                log::warn!("a filter with more than {MAX_STEPS} primitives is ignored");
                return None;
            }
            let length = |name: &str| parse_length(attributes.get(name)?, font_size);
            steps.push(StepDef {
                area: [length("x"), length("y"), length("width"), length("height")],
                linear: is_linear(&attributes, style.as_deref()),
                style,
                primitive,
            });
            if let Some(name) = attributes.get("result") {
                results.names.insert(name, results.count);
            }
            results.count += 1;
        }
        Some(FilterDef {
            area: from.filter_area(),
            primitive_bbox: from.attr("", "primitiveUnits") == Some("objectBoundingBox"),
            steps,
        })
    }

    /// The style of `node`, if it is not in a subtree with `display: none`.
    fn rendered_style(&self, node: NodeId) -> Option<Arc<ComputedStyle>> {
        let style = self.styles.get(node)?;
        (style.display != swb_style::Display::None).then(|| Arc::clone(style))
    }

    /// An `feMerge`; `None` past the limits.
    fn merge(&mut self, node: NodeId, results: &Results<'_>) -> Option<FilterPrimitive> {
        let doc = self.doc;
        let mut inputs = Vec::new();
        for child in doc.children(node) {
            self.charge(1)?;
            if let Some(element) = svg_element(doc, child, &["feMergeNode"]) {
                if inputs.len() >= MAX_STEPS {
                    return None;
                }
                let attributes = Attributes {
                    node: child,
                    element,
                    smil: self.smil,
                };
                inputs.push(results.input(&attributes, "in"));
            }
        }
        Some(FilterPrimitive::Merge(Arc::from(inputs)))
    }

    /// An `feComponentTransfer`; `None` past the limits.
    fn transfer(&mut self, node: NodeId, input: FilterInput) -> Option<FilterPrimitive> {
        let doc = self.doc;
        let mut functions: [TransferFunction; 4] = Default::default();
        for child in doc.children(node) {
            self.charge(1)?;
            let names = ["feFuncR", "feFuncG", "feFuncB", "feFuncA"];
            let Some(element) = svg_element(doc, child, &names) else {
                continue;
            };
            let channel = names.iter().position(|n| *n == &**element.local_name());
            if let Some(function) = channel.and_then(|c| functions.get_mut(c)) {
                *function = transfer_function(&Attributes {
                    node: child,
                    element,
                    smil: self.smil,
                });
            }
        }
        Some(FilterPrimitive::Transfer(input, Arc::new(functions)))
    }

    /// An `feDiffuseLighting` or an `feSpecularLighting`; `None` without a style. One
    /// without a light source has no result.
    fn lighting(
        &mut self,
        node: NodeId,
        attributes: &Attributes<'_>,
        results: &Results<'_>,
        style: Option<&ComputedStyle>,
    ) -> Option<FilterPrimitive> {
        let style = style?;
        let doc = self.doc;
        let names = ["feDistantLight", "fePointLight", "feSpotLight"];
        let source = doc
            .children(node)
            .take(MAX_STEPS)
            .find_map(|child| Some((child, svg_element(doc, child, &names)?)));
        let Some((node, element)) = source else {
            return Some(FilterPrimitive::Empty);
        };
        let light = light(&Attributes {
            node,
            element,
            smil: self.smil,
        });
        let is_specular = &**attributes.element.local_name() == "feSpecularLighting";
        let constant = if is_specular {
            "specularConstant"
        } else {
            "diffuseConstant"
        };
        let constant = attributes.number(constant, 1.0);
        if constant < 0.0 {
            return Some(FilterPrimitive::Empty);
        }
        let exponent = || attributes.number("specularExponent", 1.0).clamp(1.0, 128.0);
        let lighting = Lighting {
            light,
            color: style.rare().lighting_color.resolve(style.color),
            surface: attributes.number("surfaceScale", 1.0),
            constant,
            specular: is_specular.then(exponent),
        };
        let input = results.input(attributes, "in");
        Some(FilterPrimitive::Lighting(input, Box::new(lighting)))
    }
}

/// The color space of a primitive.
fn is_linear(attributes: &Attributes<'_>, style: Option<&ComputedStyle>) -> bool {
    match style {
        Some(style) => {
            let space = style.rare_inherited().color_interpolation_filters;
            space == ColorInterpolationFilters::LinearRgb
        }
        None => attributes
            .get("color-interpolation-filters")
            .is_some_and(|v| v.trim().eq_ignore_ascii_case("linearRGB")),
    }
}

/// The primitive `name` without children; `None` for an unknown one and for one that needs
/// a style and has none.
fn primitive(
    name: &str,
    attributes: &Attributes<'_>,
    results: &Results<'_>,
    style: Option<&ComputedStyle>,
) -> Option<FilterPrimitive> {
    let input = |name: &str| results.input(attributes, name);
    let flood = || {
        let style = style?;
        let rare = style.rare();
        Some(FilterColor {
            color: rare.flood_color.resolve(style.color),
            opacity: rare.flood_opacity,
        })
    };
    let sigma = |default: f32| {
        let sigma = attributes.pair("stdDeviation").unwrap_or([default; 2]);
        // A negative one is an error: no blur.
        if sigma.iter().any(|s| *s < 0.0) {
            [0.0; 2]
        } else {
            sigma
        }
    };
    let offset = |default: f32| {
        let number = |name| attributes.number(name, default);
        [number("dx"), number("dy")]
    };
    Some(match name {
        "feGaussianBlur" => FilterPrimitive::Blur(input("in"), sigma(0.0)),
        "feOffset" => FilterPrimitive::Offset(input("in"), offset(0.0)),
        "feDropShadow" => FilterPrimitive::Shadow {
            input: input("in"),
            offset: offset(2.0),
            sigma: sigma(2.0),
            color: flood()?,
        },
        "feFlood" => FilterPrimitive::Flood(flood()?),
        "feBlend" => FilterPrimitive::Blend(input("in"), input("in2"), blend_mode(attributes)),
        "feComposite" => FilterPrimitive::Composite(
            input("in"),
            input("in2"),
            match attributes.get("operator") {
                Some("in") => CompositeStep::In,
                Some("out") => CompositeStep::Out,
                Some("atop") => CompositeStep::Atop,
                Some("xor") => CompositeStep::Xor,
                Some("lighter") => CompositeStep::Lighter,
                Some("arithmetic") => CompositeStep::Arithmetic(
                    ["k1", "k2", "k3", "k4"].map(|name| attributes.number(name, 0.0)),
                ),
                _ => CompositeStep::Over,
            },
        ),
        "feColorMatrix" => FilterPrimitive::Matrix(input("in"), Box::new(color_matrix(attributes))),
        "feMorphology" => {
            let radius = attributes.pair("radius").unwrap_or([0.0; 2]);
            let dilate = attributes.get("operator") == Some("dilate");
            FilterPrimitive::Morphology(input("in"), dilate, radius)
        }
        "feDisplacementMap" => {
            let channel = |name| match attributes.get(name) {
                Some("R") => 0,
                Some("G") => 1,
                Some("B") => 2,
                _ => 3,
            };
            FilterPrimitive::Displacement {
                input: input("in"),
                map: input("in2"),
                scale: [attributes.number("scale", 0.0); 2],
                channels: [channel("xChannelSelector"), channel("yChannelSelector")],
            }
        }
        // The area comes with the place.
        "feTile" => FilterPrimitive::Tile(input("in"), [0.0; 4]),
        "feTurbulence" => turbulence(attributes),
        "feConvolveMatrix" => convolution(attributes).map_or(FilterPrimitive::Empty, |matrix| {
            FilterPrimitive::Convolve(input("in"), Arc::new(matrix))
        }),
        _ => return None,
    })
}

fn blend_mode(attributes: &Attributes<'_>) -> MixBlendMode {
    let mode = attributes.get("mode").and_then(MixBlendMode::from_ident);
    mode.filter(|mode| *mode != MixBlendMode::PlusLighter)
        .unwrap_or_default()
}

/// The matrix of an `feColorMatrix`: the identity for invalid values.
fn color_matrix(attributes: &Attributes<'_>) -> [f32; 20] {
    const IDENTITY: [f32; 20] = [
        1.0, 0.0, 0.0, 0.0, 0.0, //
        0.0, 1.0, 0.0, 0.0, 0.0, //
        0.0, 0.0, 1.0, 0.0, 0.0, //
        0.0, 0.0, 0.0, 1.0, 0.0,
    ];
    let values = attributes.get("values").map(numbers);
    let one = |default: f32| match &values {
        None => Some(default),
        Some(Some(values)) => match **values {
            [value] => Some(value),
            [] => Some(default),
            _ => None,
        },
        Some(None) => None,
    };
    // The rows for red, green and blue.
    let rows = |m: [f32; 9]| {
        [
            m[0], m[1], m[2], 0.0, 0.0, //
            m[3], m[4], m[5], 0.0, 0.0, //
            m[6], m[7], m[8], 0.0, 0.0, //
            0.0, 0.0, 0.0, 1.0, 0.0,
        ]
    };
    match attributes.get("type") {
        Some("saturate") => one(1.0).map_or(IDENTITY, |s| rows(saturate_matrix(s))),
        Some("hueRotate") => one(0.0).map_or(IDENTITY, |v| rows(hue_rotate_matrix(v))),
        Some("luminanceToAlpha") => {
            let mut m = [0.0; 20];
            m[15] = 0.2125;
            m[16] = 0.7154;
            m[17] = 0.0721;
            m
        }
        _ => match values {
            Some(Some(values)) => <[f32; 20]>::try_from(values).unwrap_or(IDENTITY),
            _ => IDENTITY,
        },
    }
}

/// The function of an `feFuncR`, `feFuncG`, `feFuncB` or `feFuncA`.
fn transfer_function(attributes: &Attributes<'_>) -> TransferFunction {
    let table = || {
        let values = attributes.get("tableValues").and_then(numbers);
        values.filter(|v| !v.is_empty()).map(Arc::<[f32]>::from)
    };
    let number = |name, default| attributes.number(name, default);
    match attributes.get("type") {
        Some("table") => table().map_or(TransferFunction::Identity, TransferFunction::Table),
        Some("discrete") => table().map_or(TransferFunction::Identity, TransferFunction::Discrete),
        Some("linear") => TransferFunction::Linear(number("slope", 1.0), number("intercept", 0.0)),
        Some("gamma") => TransferFunction::Gamma(
            number("amplitude", 1.0),
            number("exponent", 1.0),
            number("offset", 0.0),
        ),
        _ => TransferFunction::Identity,
    }
}

fn turbulence(attributes: &Attributes<'_>) -> FilterPrimitive {
    let frequency = attributes.pair("baseFrequency").unwrap_or([0.0; 2]);
    let octaves = attributes.number("numOctaves", 1.0);
    if frequency.iter().any(|f| *f < 0.0) || octaves < 1.0 {
        return FilterPrimitive::Empty;
    }
    FilterPrimitive::Turbulence(Turbulence {
        frequency,
        octaves: octaves as u32,
        seed: attributes.number("seed", 0.0),
        fractal: attributes.get("type") == Some("fractalNoise"),
        stitch: (attributes.get("stitchTiles") == Some("stitch")).then_some([0.0; 2]),
    })
}

/// The matrix of an `feConvolveMatrix`; `None` for an error.
fn convolution(attributes: &Attributes<'_>) -> Option<Convolution> {
    let order = match attributes.get("order") {
        None => [3.0; 2],
        Some(_) => attributes.pair("order")?,
    };
    let size = |v: f32| (v >= 1.0 && v.fract() == 0.0 && v <= 64.0).then_some(v as usize);
    let order = [size(order[0])?, size(order[1])?];
    let kernel = numbers(attributes.get("kernelMatrix")?)?;
    if kernel.len() != order[0] * order[1] {
        return None;
    }
    let target = |name, order: usize| match attributes.get(name).and_then(number) {
        None => Some(order / 2),
        Some(v) if v >= 0.0 && v.fract() == 0.0 && (v as usize) < order => Some(v as usize),
        Some(_) => None,
    };
    let sum: f32 = kernel.iter().sum();
    let divisor = match attributes.get("divisor").and_then(number) {
        Some(divisor) if divisor != 0.0 => divisor,
        _ if sum != 0.0 => sum,
        _ => 1.0,
    };
    Some(Convolution {
        target: [target("targetX", order[0])?, target("targetY", order[1])?],
        order,
        kernel,
        divisor,
        bias: attributes.number("bias", 0.0),
        edge: match attributes.get("edgeMode") {
            Some("wrap") => ConvolveEdge::Wrap,
            Some("none") => ConvolveEdge::None,
            _ => ConvolveEdge::Duplicate,
        },
        preserve_alpha: attributes.get("preserveAlpha") == Some("true"),
    })
}

/// The light of a light source element.
fn light(attributes: &Attributes<'_>) -> Light {
    let number = |name| attributes.number(name, 0.0);
    let place = || [number("x"), number("y"), number("z")];
    match &**attributes.element.local_name() {
        "feDistantLight" => {
            let (azimuth, elevation) = (number("azimuth"), number("elevation"));
            let (around, across) = (azimuth % 360.0).to_radians().sin_cos();
            let (up, flat) = (elevation % 360.0).to_radians().sin_cos();
            Light::Distant([across * flat, around * flat, up])
        }
        "fePointLight" => Light::Point(place()),
        _ => Light::Spot {
            from: place(),
            at: [
                number("pointsAtX"),
                number("pointsAtY"),
                number("pointsAtZ"),
            ],
            exponent: attributes.number("specularExponent", 1.0).clamp(1.0, 128.0),
            cone: {
                let cone = attributes.get("limitingConeAngle").and_then(self::number);
                let cone = cone.filter(|angle| *angle != 0.0 && angle.abs() <= 90.0);
                cone.map(|angle| angle.abs().to_radians().cos())
            },
        },
    }
}

impl SameClips {
    pub(super) fn same_filter(
        &mut self,
        new: Option<&Arc<FilterDef>>,
        old: Option<&Arc<FilterDef>>,
    ) -> bool {
        self.compared(new, old, |this, new, old| {
            let FilterDef {
                area,
                primitive_bbox,
                steps,
            } = new;
            *area == old.area
                && *primitive_bbox == old.primitive_bbox
                && steps.len() == old.steps.len()
                && steps.iter().zip(&old.steps).all(|(new, old)| {
                    new.area == old.area
                        && new.linear == old.linear
                        && new.primitive == old.primitive
                        && this.optional_style(new.style.as_ref(), old.style.as_ref())
                })
        })
    }
}
