//! The keyframes that a script gives to `Element.animate()` or
//! `KeyframeEffect` (Web Animations 1 §6.6.3, "processing a keyframes
//! argument",
//! <https://drafts.csswg.org/web-animations-1/#processing-a-keyframes-argument>):
//! the bindings read the objects of the script and check the offsets and
//! the easings; [`parse_script_keyframes`] parses the property values and
//! makes the [`KeyframeSet`] that the cascade uses.
//!
//! The rules, measured in Chromium 148:
//!
//! - A value that does not parse, with `!important` too, is dropped (its
//!   keyframe stays).
//! - A keyframe with a shorthand and one of its longhands takes the longhand
//!   whatever their order in the object: of two shorthands the one with
//!   fewer longhands wins, and a physical property wins over the logical one.
//! - The keyframes stay as the script gave them: two with one offset are not
//!   merged, as those of an `@keyframes` rule are.

use std::collections::HashMap;
use std::sync::Arc;

use url::Url;

use super::easing::Easing;
use super::keyframes::{
    AnimatedProperty, Keyframe, KeyframeSet, PropertyKeyframes, is_not_animatable,
};
use super::properties::Composition;
use crate::cssom::resolved::canonical_name;
use crate::cssom::{StyleDeclarations, camel_case, property_of_attribute};
use crate::parse::ParserContext;
use crate::properties::{PropertyDeclaration, longhands_of, parse_declaration};

/// One keyframe of a script, with its offset computed.
#[derive(Clone, Debug)]
pub struct ScriptKeyframe {
    /// The computed offset, 0 to 1; not less than that of the keyframe
    /// before.
    pub offset: f64,
    /// The easing of the interval after the keyframe.
    pub easing: Easing,
    /// The composite operation (`None`: `auto`, that of the effect).
    pub composite: Option<Composition>,
    /// The properties by CSS name with their texts.
    pub values: Vec<(String, String)>,
}

/// The result of [`parse_script_keyframes`].
#[derive(Clone, Debug, Default)]
pub struct ParsedKeyframes {
    /// The keyframes per property.
    pub set: KeyframeSet,
    /// For each keyframe the properties whose values parsed, by CSS name,
    /// with the serialized values (`getKeyframes()`).
    pub values: Vec<Vec<(String, String)>>,
}

/// The CSS property that the member `name` of a keyframe object names, by
/// the "animation property name to IDL attribute name" of Web Animations 1
/// §6.6.3: a custom property, or the camel-cased name of a property that a
/// script can animate. `None` for a member that Chromium 148 ignores: a name
/// with a hyphen, an alias (`webkitTransform`), `all`, the `animation-*` and
/// `transition-*` properties, and the properties that decide the writing
/// mode.
/// <https://drafts.csswg.org/web-animations-1/#animation-property-name-to-idl-attribute-name>
pub fn property_of_member(name: &str) -> Option<String> {
    if name.starts_with("--") {
        return (name.len() > 2).then(|| name.to_owned());
    }
    let property = match name {
        "cssFloat" => "float".to_owned(),
        "cssOffset" => "offset".to_owned(),
        "float" | "offset" | "easing" | "composite" => return None,
        _ if name.contains('-') => return None,
        _ => property_of_attribute(name).filter(|p| member_of_property(p) == name)?,
    };
    (canonical_name(&property) == Some(property.as_str())
        && !is_not_animatable(&property)
        && !matches!(
            property.as_str(),
            "all" | "direction" | "writing-mode" | "text-orientation"
        ))
    .then_some(property)
}

/// The member of a keyframe object for the CSS property `property`
/// (`backgroundColor`, `cssFloat`; a custom property keeps its name).
pub fn member_of_property(property: &str) -> String {
    match property {
        "float" => "cssFloat".to_owned(),
        "offset" => "cssOffset".to_owned(),
        _ if property.starts_with("--") => property.to_owned(),
        _ => camel_case(property),
    }
}

/// Parses the values of `keyframes`; `base_url` resolves their `url()`s, and
/// `quirks` is true for a document in quirks mode.
pub fn parse_script_keyframes(
    keyframes: &[ScriptKeyframe],
    base_url: Option<&Arc<Url>>,
    quirks: bool,
) -> ParsedKeyframes {
    let cx = ParserContext::author(base_url.cloned(), quirks);
    let mut properties: Vec<PropertyKeyframes> = Vec::new();
    let mut index: HashMap<AnimatedProperty, usize> = HashMap::new();
    let mut values = Vec::with_capacity(keyframes.len());
    for keyframe in keyframes {
        let mut texts = Vec::with_capacity(keyframe.values.len());
        let mut winners: Vec<(AnimatedProperty, PropertyDeclaration, Arc<str>)> = Vec::new();
        let mut places: HashMap<AnimatedProperty, usize> = HashMap::new();
        for (name, value) in ordered(&keyframe.values) {
            let Some((parsed, text)) = parse_value(name, value, &cx) else {
                continue;
            };
            for declaration in parsed {
                let Some(property) = property_of(&declaration) else {
                    continue;
                };
                let text = Arc::from(text.as_str());
                let place = *places.entry(property.clone()).or_insert(winners.len());
                match winners.get_mut(place) {
                    Some(winner) => *winner = (property, declaration, text),
                    None => winners.push((property, declaration, text)),
                }
            }
            texts.push((name.clone(), text));
        }
        values.push(texts);
        for (property, declaration, text) in winners {
            let slot = *index.entry(property.clone()).or_insert_with(|| {
                properties.push(PropertyKeyframes::new(property, properties.len()));
                properties.len() - 1
            });
            if let Some(list) = properties.get_mut(slot) {
                list.keyframes.push(Keyframe {
                    offset: keyframe.offset,
                    easing: Some(keyframe.easing.clone()),
                    composite: keyframe.composite,
                    declaration,
                    text,
                });
            }
        }
    }
    properties.sort_by(|a, b| a.property.cmp(&b.property));
    ParsedKeyframes {
        set: KeyframeSet {
            properties,
            ranged: Vec::new(),
        },
        values,
    }
}

/// The values of a keyframe in the order in which they apply: the last one
/// of a longhand wins.
fn ordered(values: &[(String, String)]) -> Vec<&(String, String)> {
    let mut list: Vec<&(String, String)> = values.iter().collect();
    list.sort_by_cached_key(|(name, _)| {
        let logical = name.contains("inline") || name.contains("block");
        (
            std::cmp::Reverse(longhands_of(name).len()),
            !logical,
            name.clone(),
        )
    });
    list
}

/// The declarations of the property `name` with the text `value`, and the
/// serialized value; `None` if it is not valid.
fn parse_value(
    name: &str,
    value: &str,
    cx: &ParserContext,
) -> Option<(Vec<PropertyDeclaration>, String)> {
    let declaration = swb_css::Declaration {
        name: name.to_owned(),
        value: swb_css::parse_component_values(value),
        important: false,
    };
    let mut parsed = Vec::new();
    parse_declaration(name, &declaration.value, cx, &mut parsed);
    if parsed.is_empty() {
        return None;
    }
    let block = StyleDeclarations::from_declarations(std::slice::from_ref(&declaration), cx.quirks);
    Some((parsed, block.property_value(name)))
}

/// The property that `declaration` animates.
fn property_of(declaration: &PropertyDeclaration) -> Option<AnimatedProperty> {
    match declaration {
        PropertyDeclaration::Custom(name, _) => Some(AnimatedProperty::Custom(Arc::clone(name))),
        other => other
            .longhand()
            .filter(|id| !id.is_animation_or_transition())
            .map(AnimatedProperty::Longhand),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keyframe(offset: f64, values: &[(&str, &str)]) -> ScriptKeyframe {
        ScriptKeyframe {
            offset,
            easing: Easing::Linear,
            composite: None,
            values: values
                .iter()
                .map(|(n, v)| ((*n).to_owned(), (*v).to_owned()))
                .collect(),
        }
    }

    fn parse(keyframes: &[ScriptKeyframe]) -> ParsedKeyframes {
        parse_script_keyframes(keyframes, None, false)
    }

    fn text_of(name: &str, value: &str) -> Option<String> {
        parse(&[keyframe(0.0, &[(name, value)])])
            .values
            .first()
            .and_then(|v| v.first())
            .map(|(_, text)| text.clone())
    }

    #[test]
    fn the_texts_of_values() {
        // `getKeyframes()` of Chromium 148.
        for (name, value, want) in [
            ("margin", "2px 3px", Some("2px 3px")),
            ("border", "1px solid red", Some("1px solid red")),
            ("background", "red", Some("red")),
            ("color", "var(--a)", Some("var(--a)")),
            ("color", "RED", Some("red")),
            ("color", "#0F0", Some("rgb(0, 255, 0)")),
            ("opacity", "foo", None),
            ("opacity", "0 !important", None),
            ("opacity", "inherit", Some("inherit")),
            ("width", "10", None),
            (
                "transform",
                "translateX( 10px )  rotate(.5turn)",
                Some("translateX(10px) rotate(0.5turn)"),
            ),
            ("--Foo", "a", Some("a")),
        ] {
            assert_eq!(text_of(name, value).as_deref(), want, "{name}: {value}");
        }
    }

    #[test]
    fn a_longhand_wins_over_its_shorthand_in_any_order() {
        for values in [
            [("margin", "1px"), ("margin-left", "5px")],
            [("margin-left", "5px"), ("margin", "1px")],
        ] {
            let parsed = parse(&[keyframe(1.0, &values)]);
            let left = parsed
                .set
                .properties
                .iter()
                .find(|p| &*p.name == "margin-left")
                .expect("margin-left animates");
            let first = left.keyframes.first().expect("one keyframe");
            assert_eq!(&*first.text, "5px");
            assert_eq!(left.keyframes.len(), 1);
        }
    }

    #[test]
    fn equal_offsets_stay_apart() {
        let parsed = parse(&[
            keyframe(0.5, &[("opacity", ".3")]),
            keyframe(0.5, &[("opacity", ".7")]),
        ]);
        let list = parsed.set.properties.first().expect("opacity");
        assert_eq!(list.keyframes.len(), 2);
    }

    #[test]
    fn the_members_that_name_a_property() {
        for name in [
            "background-color",
            "float",
            "webkitTransform",
            "all",
            "animationName",
            "transitionDuration",
            "direction",
            "writingMode",
            "offset",
            "nothing",
            "--",
        ] {
            assert_eq!(property_of_member(name), None, "{name}");
        }
        for (name, property) in [
            ("opacity", "opacity"),
            ("backgroundColor", "background-color"),
            ("cssFloat", "float"),
            ("margin", "margin"),
            ("--My-x", "--My-x"),
        ] {
            assert_eq!(property_of_member(name).as_deref(), Some(property));
            assert_eq!(member_of_property(property), name);
        }
    }
}
