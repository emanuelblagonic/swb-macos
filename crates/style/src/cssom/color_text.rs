//! The text of color functions in specified values (Chrome 159 and Chromium 148).

use swb_css::{ComponentValue, Function, Parser, split_on_commas, trim_whitespace};

use super::value::{Style, write_list, write_rgba, write_value};
use crate::parse::color::{parse_color, parse_item};
use crate::values::Color;
use crate::values::color_mix::{Item, Special, specified_text};

/// Writes a color value (a hash or a color function): as `rgb()` or
/// `rgba()` if swb parses it, else as written.
pub(super) fn write_color_value(value: &ComponentValue, out: &mut String) {
    if let ComponentValue::Function(f) = value
        && holds_colors(f)
    {
        out.push_str(&color_function_text(
            &f.name.to_ascii_lowercase(),
            &f.arguments,
        ));
        return;
    }
    let values = std::slice::from_ref(value);
    let mut p = Parser::new(values);
    match parse_color(&mut p) {
        Ok(Color::Rgba(c)) => write_rgba(c, out),
        Ok(Color::Special(id)) => {
            let text = match value {
                ComponentValue::Function(f) if f.name.eq_ignore_ascii_case("color-mix") => {
                    specified_text(&f.arguments, &color_tokens_text)
                }
                // `oklch()`, `color()` and the like: written as computed.
                ComponentValue::Function(_) => match id.get() {
                    Special::Wide(wide) => Some(wide.serialize()),
                    _ => None,
                },
                _ => None,
            };
            match text {
                Some(text) => out.push_str(&text),
                None => out.push_str(&swb_css::serialize_component_values(values)),
            }
        }
        _ => out.push_str(&swb_css::serialize_component_values(values)),
    }
}

/// True for the functions whose text keeps the colors in them: `light-dark()`, `contrast-color()` and
/// relative colors.
pub(super) fn holds_colors(f: &Function) -> bool {
    let relative = || {
        let first = f.arguments.iter().find(|v| !v.is_whitespace());
        first.is_some_and(|v| v.is_ident("from"))
    };
    match f.name.to_ascii_lowercase().as_str() {
        "light-dark" | "contrast-color" => true,
        "rgb" | "rgba" | "hsl" | "hsla" | "hwb" | "lab" | "lch" | "oklab" | "oklch" | "color"
        | "alpha" => relative(),
        _ => false,
    }
}

/// The text of a function that [`holds_colors`]; `name` is its name in lower case.
pub(super) fn color_function_text(name: &str, args: &[ComponentValue]) -> String {
    let mut out = match name {
        "rgba" => "rgb",
        "hsla" => "hsl",
        other => other,
    }
    .to_owned();
    out.push('(');
    let args = trim_whitespace(args);
    let color_at = args.iter().skip(1).position(|v| !v.is_whitespace());
    match (args.first(), color_at) {
        (Some(from), Some(at)) if from.is_ident("from") => {
            let (origin, rest) = args[1 + at..].split_at(1);
            out.push_str("from ");
            out.push_str(&color_tokens_text(origin));
            let mut rest = trim_whitespace(rest).to_vec();
            if let Some(ComponentValue::Ident(space)) = rest.first_mut()
                && name == "color"
                && space.eq_ignore_ascii_case("xyz")
            {
                *space = "xyz-d65".into();
            }
            out.push(' ');
            write_list(&rest, Style::PLAIN, &mut out);
        }
        _ => {
            for (i, color) in split_on_commas(args).enumerate() {
                if i > 0 {
                    out.push_str(", ");
                }
                out.push_str(&color_tokens_text(trim_whitespace(color)));
            }
        }
    }
    out.push(')');
    out
}

/// A color inside a color function: names in lower case, functions and hashes
/// as `write_color_value` writes them.
fn color_tokens_text(tokens: &[ComponentValue]) -> String {
    let mut out = String::new();
    match tokens {
        [ComponentValue::Ident(name)] => out.push_str(&name.to_ascii_lowercase()),
        [value @ (ComponentValue::Function(_) | ComponentValue::Hash { .. })] => {
            // `rgb()`, `hsl()` and `hwb()` are not clamped here as they are alone.
            // Functions of colors are not parsed: each level of a nested one would parse all below it.
            let nested = matches!(value, ComponentValue::Function(f) if holds_colors(f));
            let legacy = if nested {
                None
            } else {
                match parse_item(&mut Parser::new(tokens)) {
                    Ok(Item::Color(wide)) => wide.legacy(),
                    _ => None,
                }
            };
            match legacy {
                Some(rgba) => write_rgba(rgba, &mut out),
                None => write_color_value(value, &mut out),
            }
        }
        [other] => write_value(other, Style::PLAIN, &mut out),
        other => out.push_str(&swb_css::serialize_component_values(other)),
    }
    out
}
