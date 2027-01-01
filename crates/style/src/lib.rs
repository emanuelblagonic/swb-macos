//! CSS properties, cascade, inheritance and computed values.
//!
//! The entry points are [`Stylist`] (the user-agent stylesheet, the
//! presentational hint rules and the author stylesheets of a document) and
//! [`compute_styles`], which runs the cascade for every element and
//! returns a [`StyleMap`] of [`ComputedStyle`]s.
//!
//! Module overview:
//!
//! - `parse`: value parsers (lengths and `calc()`, colors, images, grid
//!   track lists, lines and areas).
//! - `properties`: longhand and shorthand parsers, specified values,
//!   computing values.
//! - `custom`: custom properties and `var()` substitution.
//! - `stylist`: rule storage and lookup; `layers`: the cascade layer tree
//!   and the order of the layers.
//! - `bloom`: the ancestor Bloom filter that rejects rules early.
//! - `cascade`: the cascade, inheritance and computed-value fixups;
//!   `container`: container queries and units in the cascade (ADR 0038).
//! - `hints`: presentational hints from HTML attributes;
//!   `svg_attributes`: SVG presentation attributes; `smil`: SMIL
//!   animation of inline SVG (ADR 0049).
//! - `element`: the DOM element adapter for selector matching, element
//!   states, disabled form controls and `querySelectorAll`;
//!   `element_kinds`: the kinds of boxes of HTML elements that style and
//!   layout share (replaced elements, possible list items).
//! - `query`: the selector queries of scripts (`querySelector`, `matches`,
//!   `closest`).
//! - `values`, `computed`: computed value types.
//! - `font_face`: `@font-face` rules and their descriptors;
//!   `font_settings`: `font-variation-settings` and `font-feature-settings`.
//! - `counters`: CSS counters and list item ordinal values, resolved
//!   after the cascade; `counter_style`: the text of a counter value.
//! - `cssom`: the declaration blocks of `element.style` and `CSS.supports`.
//! - `style_map`: the result for a document; `content`: the text of
//!   generated content.
//!
//! See `docs/adr/0007-style-system.md` for the design.

pub mod animation;
mod at_scope;
mod bloom;
mod canvas_color;
mod cascade;
mod color_scheme;
mod computed;
mod container;
mod content;
mod counter_style;
mod counters;
pub mod cssom;
mod custom;
mod dom_changes;
mod element;
mod element_kinds;
mod font_cycle;
mod font_face;
mod font_settings;
mod font_units;
mod hints;
mod invalidation;
mod layers;
mod paint;
mod parse;
mod properties;
mod query;
mod registered;
mod set_keywords;
pub mod smil;
mod style_map;
mod stylist;
mod svg_attributes;
mod transform_list;
mod values;

pub use at_scope::ImplicitScope;
pub use canvas_color::{
    canvas_color_parts, canvas_color_text, parse_canvas_color, parse_hex_color,
};
pub use cascade::targeted::{
    FullReason, PaintChanges, Restyle, RestyleInputs, StylePair, restyle_animated, restyle_states,
    restyle_targeted,
};
pub use cascade::{
    TransitionInputs, compute_element_styles_animated, compute_pseudo_element_style_animated,
    compute_styles, compute_styles_animated, compute_styles_reusing,
    compute_styles_with_containers, compute_styles_within, sweep_animations,
};
pub use color_scheme::{parse_meta_color_scheme, used_color_scheme};
pub use computed::ComputedStyle;
pub use container::{ContainerLog, ContainerSizes};
pub use content::content_text;
pub use counter_style::{CounterStyleDescriptor, CounterStyleRule, ListStyleType, Symbols};
pub use cssom::{CanvasFont, parse_canvas_filter, parse_canvas_font};
pub use custom::CustomProperties;
pub use dom_changes::DomChanges;
pub use element::{
    CONTROL_STATES, DisabledElements, ElementStates, is_actually_disabled, query_selector_all,
};
pub use element_kinds::{FIELD_PARTS, is_replaced_element};
pub use font_face::{
    FontDisplay, FontFace, FontFaceSource, FontFaceStyle, family_name_text, font_display_name,
    unicode_range_text,
};
pub use font_settings::{FontFeatureSettings, FontTag, FontVariationSettings, MAX_SETTINGS};
pub use font_units::{FONT_UNIT_SIZES, FontUnitKey, FontUnitMeasure, FontUnitRatios, FontUnits};
pub use paint::{PaintDelta, copy_inherited_paint_properties, copy_paint_properties, paint_change};
pub use properties::compute::sane_scale;
pub use properties::decoration::{
    DecorationThickness, UnderlinePlace, UnderlinePosition, UnderlineSide,
};
pub use properties::inert::InertStyle;
pub use properties::rare::{RareInherited, RareStyle, SnapType};
pub use properties::svg::BaselineShift;
pub use properties::svg_geometry::{PathValue, SvgGeometry};
pub use properties::tab_size::TabSize;
pub use query::{Matcher, parse_selectors};
pub use registered::LastRegistry;
pub use set_keywords::SetKeywords;
pub use style_map::{InstanceId, PseudoKind, StyleMap};
pub use stylist::{RuleChanges, SCOPE_BYTES, SCOPE_RULE_BYTES, SheetPart, SheetsUpdate, Stylist};
pub use transform_list::{TransformListError, TransformOp, parse_transform_list};
pub use values::*;
