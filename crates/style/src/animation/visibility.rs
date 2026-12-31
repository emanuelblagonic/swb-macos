//! The visibility test of the frame loop (ADR 0044 section 8; M13 feature
//! 3c): which painted area an animation can change, by the properties of
//! its keyframes ([`Reach`]). The engine finds the bounds of that area
//! after each display list and tells [`DocumentAnimations`] which owners
//! are visible ([`DocumentAnimations::set_visible`]); an animation of an
//! owner that is not visible needs no painted frames, only its event
//! times.
//!
//! The rule never misses a frame of an element that becomes visible during
//! an animation:
//!
//! - an animation of properties that paint inside the box and change no
//!   geometry (opacity, colors, the position and size of backgrounds,
//!   `visibility`) can change only the pixels of its element's subtree
//!   ([`Reach::Subtree`]): the painted bounds of the boxes of the subtree,
//!   with transforms, shadows, outlines and filter outsets;
//! - an animation of `transform` that takes only rotations turns the
//!   subtree about the element's `transform-origin` and moves nothing else
//!   ([`Reach::Rotation`]): the subtree stays in the disc around the origin
//!   that holds it at any time, so the disc is the bound (ADR 0044
//!   amendment of M20 step 7c);
//! - an animation of properties that move or grow the painted area without
//!   a change of layout (the transforms, filters, shadows, `clip-path`,
//!   outlines) can paint anywhere inside the nearest ancestor that clips
//!   it ([`Reach::Clip`]; without one it counts as visible);
//! - an animation of any other property (sizes, margins, offsets, fonts,
//!   custom properties, which can feed any of them) can move other boxes,
//!   so it counts as visible ([`Reach::Everywhere`]).
//!
//! [`DocumentAnimations`]: super::DocumentAnimations
//! [`DocumentAnimations::set_visible`]: super::DocumentAnimations::set_visible

use super::keyframes::{KeyframeSet, PropertyKeyframes};
use crate::ComputedStyle;
use crate::properties::PropertyDeclaration;
use crate::properties::ids::LonghandValue;
use crate::properties::transform::SpecifiedTransformFunction;
use crate::values::TransformFunction;

/// The painted area that an animation can change.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Reach {
    /// The painted bounds of the owning element's subtree.
    #[default]
    Subtree,
    /// A rotation of the owning element about its `transform-origin` and
    /// nothing else that moves pixels: its subtree stays in the disc
    /// around the origin that holds it now (the nearest clipping ancestor
    /// bounds it too, if there is one).
    Rotation,
    /// The area of the nearest ancestor that clips the owning element.
    Clip,
    /// Anywhere: the animation counts as visible.
    Everywhere,
}

/// Properties that paint inside the boxes and change no geometry.
const SUBTREE: &[&str] = &[
    "opacity",
    "color",
    "background-color",
    "border-top-color",
    "border-right-color",
    "border-bottom-color",
    "border-left-color",
    "text-decoration-color",
    "fill",
    "stroke",
    "-webkit-text-stroke-color",
    "-webkit-text-fill-color",
    "visibility",
    "background-position-x",
    "background-position-y",
    "background-size",
];

/// Properties that move or grow the painted area without a layout change.
const CLIP: &[&str] = &[
    "transform",
    "translate",
    "rotate",
    "scale",
    "transform-origin",
    "filter",
    "backdrop-filter",
    "box-shadow",
    "text-shadow",
    "clip-path",
    "outline-color",
    "outline-width",
    "outline-offset",
];

/// The reach of a property (by its name).
pub(crate) fn reach_of_property(name: &str) -> Reach {
    if SUBTREE.contains(&name) {
        Reach::Subtree
    } else if CLIP.contains(&name) {
        Reach::Clip
    } else {
        Reach::Everywhere
    }
}

/// The properties whose animation makes paint composite the owner's group
/// (ADR 0044 section 19).
const COMPOSITED: &[&str] = &["transform", "translate", "rotate", "scale", "opacity"];

/// True if paint composites the owner's group while the property `name`
/// animates or transitions (ADR 0044 section 19).
pub(crate) fn is_composited_property(name: &str) -> bool {
    COMPOSITED.contains(&name)
}

/// True if a transition or an animation of the property `name` changes a
/// value that children inherit: an inherited longhand (by itself or as
/// part of a shorthand) or a custom property (they inherit unless
/// registered otherwise). The children of its owner can start their own
/// transitions at its frames (ADR 0044 section 20).
pub(crate) fn is_inherited_property(name: &str) -> bool {
    name.starts_with("--")
        || crate::properties::longhands_of(name)
            .iter()
            .any(|id| id.is_inherited())
}

/// True if the keyframes `set` animate a property that children inherit
/// ([`is_inherited_property`]).
pub(crate) fn is_inherited(set: &KeyframeSet) -> bool {
    set.lists().any(|p| is_inherited_property(&p.name))
}

/// True if the keyframes `set` animate a property of [`COMPOSITED`].
pub(crate) fn is_composited(set: &KeyframeSet) -> bool {
    set.lists().any(|p| COMPOSITED.contains(&p.name.as_ref()))
}

/// True if `list` has only `rotate()` functions (none: the identity, a
/// rotation by 0).
fn is_rotation_list(list: &[SpecifiedTransformFunction]) -> bool {
    list.iter()
        .all(|f| matches!(f, SpecifiedTransformFunction::Rotate(a) if a.is_finite()))
}

/// True if every value that the animation of `transform` in `keyframes`
/// can take is a rotation about the origin of the element: every keyframe
/// is a literal list of `rotate()` functions (no `var()`, no CSS-wide
/// keyword), and an implicit 0% or 100% keyframe, which takes the
/// underlying value, finds `base_rotation` (the element's `transform` is a
/// rotation and the individual `translate`, `rotate` and `scale` are
/// `none`: [`base_is_rotation`]). Two such lists interpolate list by list
/// or, when they differ in length, as matrices of rotations: the result is
/// a rotation either way (CSS Transforms 1 §9 and 2 §5.2, with the easing
/// out of the 0 to 1 range too).
fn is_rotation_only(keyframes: &PropertyKeyframes, base_rotation: bool) -> bool {
    let literal = keyframes.keyframes.iter().all(|k| {
        matches!(
            &k.declaration,
            PropertyDeclaration::Value(LonghandValue::Transform(list)) if is_rotation_list(list)
        )
    });
    let first = keyframes.keyframes.first().is_none_or(|k| k.offset <= 0.0);
    let last = keyframes.keyframes.last().is_none_or(|k| k.offset >= 1.0);
    literal && ((first && last) || base_rotation)
}

/// True if the style `base` (the underlying values of the animations) has
/// a `transform` that is a rotation about the origin (or `none`) and no
/// `translate`, `rotate` or `scale`: the transform of the element is
/// `Rot(angle)` about its `transform-origin`, so that an animation of
/// `transform` that takes only rotations keeps it one.
pub(crate) fn base_is_rotation(base: &ComputedStyle) -> bool {
    base.translate.is_none()
        && base.rotate.is_none()
        && base.scale.is_none()
        && base
            .transform
            .iter()
            .all(|f| matches!(f, TransformFunction::Rotate(a) if a.is_finite()))
}

/// The reach of an animation with the keyframes `set` over the style
/// `base`: the widest of its properties; `transform` alone, with rotations
/// only, is [`Reach::Rotation`].
pub(crate) fn reach_of(set: &KeyframeSet, base: &ComputedStyle) -> Reach {
    let base_rotation = base_is_rotation(base);
    let plain = set
        .properties
        .iter()
        .map(|p| match reach_of_property(&p.name) {
            Reach::Clip if &*p.name == "transform" && is_rotation_only(p, base_rotation) => {
                Reach::Rotation
            }
            reach => reach,
        });
    let ranged = set.ranged.iter().map(|r| reach_of_property(&r.list.name));
    plain.chain(ranged).max().unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_reach_of_properties() {
        assert_eq!(reach_of_property("opacity"), Reach::Subtree);
        assert_eq!(reach_of_property("background-position-x"), Reach::Subtree);
        assert_eq!(reach_of_property("transform"), Reach::Clip);
        assert_eq!(reach_of_property("translate"), Reach::Clip);
        assert_eq!(reach_of_property("filter"), Reach::Clip);
        assert_eq!(reach_of_property("width"), Reach::Everywhere);
        assert_eq!(reach_of_property("left"), Reach::Everywhere);
        assert_eq!(reach_of_property("--x"), Reach::Everywhere);
        assert_eq!(reach_of_property("display"), Reach::Everywhere);
        assert_eq!(
            reach_of(&KeyframeSet::default(), &ComputedStyle::initial()),
            Reach::Subtree
        );
    }

    fn set(css: &str) -> std::sync::Arc<KeyframeSet> {
        let mut stylist = crate::Stylist::new(swb_dom::QuirksMode::NoQuirks);
        let url = url::Url::parse("https://example.com/").expect("valid URL");
        stylist.add_author_sheet(&swb_css::parse_stylesheet(css), &url);
        stylist
            .keyframes_in("k", &swb_css::MediaEnvironment::default())
            .expect("a keyframes rule")
    }

    fn reach(css: &str, base: &ComputedStyle) -> Reach {
        reach_of(&set(css), base)
    }

    #[test]
    fn rotations_only_have_the_rotation_reach() {
        let none = ComputedStyle::initial();
        // `to` alone: the implicit 0% takes the base, which is `none`.
        assert_eq!(
            reach("@keyframes k{to{transform:rotate(1turn)}}", &none),
            Reach::Rotation
        );
        assert_eq!(
            reach(
                "@keyframes k{0%{transform:rotate(-5deg)}50%{transform:rotate(5deg) rotate(2deg)}to{transform:none}}",
                &none
            ),
            Reach::Rotation
        );
        // With opacity next to it: the widest is the rotation.
        assert_eq!(
            reach(
                "@keyframes k{from{opacity:0;transform:rotate(0)}to{opacity:1;transform:rotate(9deg)}}",
                &none
            ),
            Reach::Rotation
        );
    }

    #[test]
    fn what_is_not_a_rotation_keeps_the_clip_reach() {
        let none = ComputedStyle::initial();
        for css in [
            "@keyframes k{to{transform:translateX(5px)}}",
            "@keyframes k{to{transform:rotate(9deg) scale(2)}}",
            "@keyframes k{to{transform:skewX(9deg)}}",
            "@keyframes k{to{transform:matrix(0,1,-1,0,0,0)}}",
            "@keyframes k{to{transform:var(--r)}}",
            "@keyframes k{to{transform:inherit}}",
            "@keyframes k{to{rotate:9deg}}",
            "@keyframes k{to{translate:9px}}",
            "@keyframes k{to{scale:2}}",
            "@keyframes k{to{transform-origin:0 0}}",
            "@keyframes k{to{transform:rotate(9deg);filter:blur(2px)}}",
            "@keyframes k{to{transform:rotate(9deg);box-shadow:0 0 9px red}}",
        ] {
            assert_eq!(reach(css, &none), Reach::Clip, "{css}");
        }
        assert_eq!(
            reach("@keyframes k{to{transform:rotate(9deg);width:9px}}", &none),
            Reach::Everywhere
        );
    }

    #[test]
    fn an_implicit_keyframe_needs_a_rotation_underneath() {
        let mut moved = (*ComputedStyle::initial()).clone();
        let implicit = "@keyframes k{to{transform:rotate(9deg)}}";
        let explicit = "@keyframes k{from{transform:rotate(1deg)}to{transform:rotate(9deg)}}";
        assert_eq!(reach(implicit, &moved), Reach::Rotation);
        moved.transform = std::sync::Arc::from(vec![TransformFunction::Rotate(30.0)]);
        assert_eq!(reach(implicit, &moved), Reach::Rotation);
        // A base with another transform function, or with an individual
        // transform property, interpolates to something that is no rotation.
        moved.transform = std::sync::Arc::from(vec![TransformFunction::Scale(2.0, 2.0)]);
        assert_eq!(reach(implicit, &moved), Reach::Clip);
        // Explicit 0% and 100% do not look at the base.
        assert_eq!(reach(explicit, &moved), Reach::Rotation);
        assert_eq!(
            reach("@keyframes k{from{transform:rotate(1deg)}}", &moved),
            Reach::Clip
        );
        let mut moved = (*ComputedStyle::initial()).clone();
        moved.scale = Some(crate::values::Scale {
            x: 2.0,
            y: 2.0,
            z: 1.0,
        });
        assert_eq!(reach(implicit, &moved), Reach::Clip);
    }
}
