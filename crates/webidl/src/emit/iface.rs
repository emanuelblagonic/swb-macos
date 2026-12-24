//! The module of an interface: the trait of its hand-written behaviour,
//! the native functions of its members (Web IDL §3.7: the brand check,
//! the argument conversions and overload resolution, the call, the result
//! conversion), and the function that defines the interface object, the
//! prototype and the members in a realm.
//!
//! Property order (measured in Chromium, `tools/probes/web-bindings.json`):
//! the attributes in IDL order, the constants, the operations sorted by
//! name, then `constructor`. The interface object has `length`, `name`,
//! `prototype`, then the constants.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use crate::Error;
use crate::ast::{Argument, Attribute, ExtValue, Member, Operation, Place, TypeKind};
use crate::exposure::Condition;
use crate::model::{Iface, Kind, cfg_line};

use super::Gen;
use super::names::{constant, ident, literal, snake};
use super::reflect::{Reflect, content_attribute, reflect_kind, unsigned_limit};

/// An operation (or constructor) with its overloads.
struct OpGroup<'a> {
    name: String,
    overloads: Vec<&'a Operation>,
    is_static: bool,
    /// The name of a legacy factory function (`Image`); such a group has
    /// one overload and the empty `name`, like a constructor.
    factory: Option<String>,
}

/// One entry of an effective overload set for an argument count: the
/// overload and how many of its arguments the count covers.
struct Entry<'a> {
    index: usize,
    op: &'a Operation,
}

impl Gen<'_> {
    /// The text of an interface's module.
    pub(crate) fn iface_file(&self, iface: &Iface) -> Result<String, Error> {
        let mut out = String::new();
        out.push_str(&self.header(&format!("the interface `{}`", iface.name)));
        out.push_str("#![allow(clippy::too_many_arguments, clippy::too_many_lines, clippy::type_complexity, clippy::extra_unused_type_parameters, clippy::unreadable_literal, clippy::single_match_else, clippy::fn_params_excessive_bools, unused_variables)]\n\n");
        let _ = writeln!(out, "use {} as b;\n", self.support);
        let groups = op_groups(iface);
        let mut trait_items = String::new();
        let mut glue = String::new();
        let mut names: BTreeMap<String, Place> = BTreeMap::new();
        let mut claim = |name: &str, place: &Place| -> Result<(), Error> {
            if names.insert(name.to_owned(), place.clone()).is_some() {
                return Err(Error {
                    file: place.file.clone(),
                    line: place.line,
                    message: format!(
                        "two members of '{}' map to the Rust name '{name}'",
                        iface.name
                    ),
                });
            }
            Ok(())
        };
        for member in &iface.members {
            if let Member::Attribute(attr) = member {
                if iface.condition(&attr.ext_attrs) == Condition::Never {
                    continue;
                }
                let start = (trait_items.len(), glue.len());
                self.attribute(iface, attr, &mut trait_items, &mut glue, &mut claim)?;
                let feature = iface.member_feature(&attr.ext_attrs);
                gate_items(&mut trait_items, start.0, feature);
                gate_items(&mut glue, start.1, feature);
            }
        }
        for group in &groups {
            let start = (trait_items.len(), glue.len());
            self.operation(iface, group, &mut trait_items, &mut glue, &mut claim)?;
            let feature = group_feature(iface, group);
            gate_items(&mut trait_items, start.0, feature);
            gate_items(&mut glue, start.1, feature);
        }
        let factory_ops = factory_operations(iface);
        let factories: Vec<OpGroup<'_>> = factory_ops
            .iter()
            .map(|(name, op)| OpGroup {
                name: String::new(),
                overloads: vec![op],
                is_static: false,
                factory: Some(name.clone()),
            })
            .collect();
        for group in &factories {
            self.operation(iface, group, &mut trait_items, &mut glue, &mut claim)?;
        }
        if let Some(place) = iface.members.iter().find_map(|m| match m {
            Member::Stringifier(attrs, place) if iface.condition(attrs) != Condition::Never => {
                Some(place)
            }
            _ => None,
        }) {
            claim("stringify", place)?;
            let _ = writeln!(
                trait_items,
                "    /// `stringifier;`: the `toString` of the interface.\n    fn stringify(cx: &mut b::Cx<'_>, this: {}) -> b::Result<String>;\n",
                self.this_type(iface)
            );
            self.stringifier_glue(iface, "stringify", &mut glue);
        }
        self.legacy_trait_items(iface, &mut trait_items, &mut claim)?;
        self.async_iterable_trait_items(iface, &mut trait_items, &mut claim)?;
        self.legacy_glue(iface, &mut glue);
        self.pair_iterator_glue(iface, &mut glue);
        self.async_iterable_glue(iface, &mut glue)?;
        let trait_name = format!("{}Impl", iface.name);
        let _ = writeln!(out, "/// The hand-written behaviour of `{}`.", iface.name);
        if iface.name.contains('_') {
            // The names of WebGL's extension interfaces (`EXT_frag_depth`).
            out.push_str("#[allow(non_camel_case_types)]\n");
        }
        let _ = writeln!(out, "pub trait {trait_name}: b::Host {{");
        out.push_str(&trait_items);
        out.push_str("}\n\n");
        if trait_items.is_empty() {
            // Nothing to write by hand: the implementation is ready.
            let _ = writeln!(out, "impl<T: b::Host> {trait_name} for T {{}}\n");
        }
        out.push_str(&glue);
        self.define_fn(iface, &groups, &factories, &mut out)?;
        cross_origin_natives(iface, &groups, &mut out);
        Ok(out)
    }

    /// The Rust type of `this`.
    pub(super) fn this_type(&self, iface: &Iface) -> &'static str {
        if self.model.is_node(&iface.name) {
            "b::NodeId"
        } else {
            "b::Platform"
        }
    }

    /// The statement that checks `this` (Web IDL §3.7.6 step "if thisValue
    /// does not implement the interface, throw").
    fn this_check(&self, iface: &Iface) -> String {
        let check = if self.model.is_node(&iface.name) {
            "this_node"
        } else {
            "this_platform"
        };
        format!(
            "let this = b::glue::{check}(rt, call, super::{})?;",
            constant(&iface.name)
        )
    }

    /// [`Gen::this_check`], or for a member that a cross-origin object has
    /// (`cross_origin`: `[SwbCrossOrigin]`, ADR 0031 section 5) the check
    /// that accepts such an object as `this` too.
    fn this_check_for(&self, iface: &Iface, cross_origin: bool) -> String {
        if cross_origin {
            format!(
                "let this = b::glue::this_platform_cross_origin(rt, call, super::{})?;",
                constant(&iface.name)
            )
        } else {
            self.this_check(iface)
        }
    }

    // --- Attributes ---

    fn attribute(
        &self,
        iface: &Iface,
        attr: &Attribute,
        trait_items: &mut String,
        glue: &mut String,
        claim: &mut impl FnMut(&str, &Place) -> Result<(), Error>,
    ) -> Result<(), Error> {
        if is_event_handler(attr) {
            self.event_handler_glue(iface, attr, glue);
            return Ok(());
        }
        let reflect = reflect_kind(attr);
        if (reflect.is_some() || attr.ext_attrs.has("ReflectSetter"))
            && !self.model.is_node(&iface.name)
        {
            return Err(err(
                &attr.place,
                "[Reflect] needs an interface that inherits from Node",
            ));
        }
        self.attribute_getter(iface, attr, reflect, trait_items, glue, claim)?;
        if attr.readonly && !attr.ext_attrs.has("Replaceable") && !attr.ext_attrs.has("PutForwards")
        {
            return Ok(());
        }
        self.attribute_setter(iface, attr, reflect, trait_items, glue, claim)
    }

    /// The trait method and the native function of the getter of `attr`.
    fn attribute_getter(
        &self,
        iface: &Iface,
        attr: &Attribute,
        reflect: Option<Reflect>,
        trait_items: &mut String,
        glue: &mut String,
        claim: &mut impl FnMut(&str, &Place) -> Result<(), Error>,
    ) -> Result<(), Error> {
        let getter = snake(&attr.name);
        let fn_name = ident(&attr.name);
        let this_ty = self.this_type(iface);
        let out_ty = self.rust_type(&attr.ty, "super::types::", true);
        let custom = attr.ext_attrs.has("SwbCustom");
        let context = format!(
            "b::Context::Getter({}, {})",
            literal(&iface.name),
            literal(&attr.name)
        );
        if custom {
            claim(&fn_name, &attr.place)?;
            let _ = writeln!(
                trait_items,
                "    /// The getter of `{}`, written by hand (`[SwbCustom]`).\n    fn {fn_name}(rt: &mut swb_js::Runtime, call: &swb_js::NativeCall) -> swb_js::VmResult<swb_js::NativeReturn>;\n",
                attr.name
            );
        } else if reflect.is_none() && attr.is_static {
            // A static attribute (feature 8a2) has no `this`: the getter
            // is a function of the context alone.
            claim(&fn_name, &attr.place)?;
            let _ = writeln!(
                trait_items,
                "    /// `static readonly attribute {} {}`.\n    fn {fn_name}(cx: &mut b::Cx<'_>) -> b::Result<{out_ty}>;\n",
                self.idl_text(&attr.ty),
                attr.name
            );
            let value = self.rust_to_js(&attr.ty, "result", "call.realm()", true, 0);
            let _ = writeln!(
                glue,
                "fn get_{getter}<H: {}Impl>(rt: &mut swb_js::Runtime, call: &swb_js::NativeCall) -> swb_js::VmResult<swb_js::NativeReturn> {{\n    b::glue::run(rt, call, {context}, super::DOM_EXCEPTION, |rt| {{\n        let result = <H as {}Impl>::{fn_name}({})?;\n        Ok({value}?)\n    }})\n}}\n",
                iface.name,
                iface.name,
                cx(iface)
            );
        } else if reflect.is_none() {
            claim(&fn_name, &attr.place)?;
            let _ = writeln!(
                trait_items,
                "    /// `{}attribute {} {}`.\n    fn {fn_name}(cx: &mut b::Cx<'_>, this: {this_ty}) -> b::Result<{out_ty}>;\n",
                if attr.readonly { "readonly " } else { "" },
                self.idl_text(&attr.ty),
                attr.name
            );
            let value = self.rust_to_js(&attr.ty, "result", "call.realm()", true, 0);
            let check = self.this_check_for(iface, attr.ext_attrs.has("SwbCrossOrigin"));
            // A getter of a promise type turns its exceptions into a rejected
            // promise (Web IDL §3.7.6, the attribute getter steps).
            let run = if matches!(self.model.resolve(&attr.ty).kind, TypeKind::Promise(_)) {
                "run_promise"
            } else {
                "run"
            };
            let _ = writeln!(
                glue,
                "fn get_{getter}<H: {}Impl>(rt: &mut swb_js::Runtime, call: &swb_js::NativeCall) -> swb_js::VmResult<swb_js::NativeReturn> {{\n    b::glue::{run}(rt, call, {context}, super::DOM_EXCEPTION, |rt| {{\n        {check}\n        let result = <H as {}Impl>::{fn_name}({}, this)?;\n        Ok({value}?)\n    }})\n}}\n",
                iface.name,
                iface.name,
                cx(iface)
            );
        } else if let Some(kind) = &reflect {
            let get = self.reflect_get(attr, *kind)?.replace("CX", &cx(iface));
            let value = self.rust_to_js(&attr.ty, "result", "call.realm()", true, 0);
            let _ = writeln!(
                glue,
                "fn get_{getter}<H: {}Impl>(rt: &mut swb_js::Runtime, call: &swb_js::NativeCall) -> swb_js::VmResult<swb_js::NativeReturn> {{\n    b::glue::run(rt, call, {context}, super::DOM_EXCEPTION, |rt| {{\n        {}\n        let result = {get}?;\n        Ok({value}?)\n    }})\n}}\n",
                iface.name,
                self.this_check(iface)
            );
        }
        Ok(())
    }

    /// The native function of the setter of `attr` (also `[Replaceable]` and
    /// `[PutForwards]`), and the trait method unless the setter reflects or is
    /// written by hand.
    fn attribute_setter(
        &self,
        iface: &Iface,
        attr: &Attribute,
        reflect: Option<Reflect>,
        trait_items: &mut String,
        glue: &mut String,
        claim: &mut impl FnMut(&str, &Place) -> Result<(), Error>,
    ) -> Result<(), Error> {
        let getter = snake(&attr.name);
        let this_ty = self.this_type(iface);
        let in_ty = self.rust_type(&attr.ty, "super::types::", false);
        let custom = attr.ext_attrs.has("SwbCustom");
        let context = format!(
            "b::Context::Setter({}, {})",
            literal(&iface.name),
            literal(&attr.name)
        );
        let set_fn = format!("set_{getter}");
        let check = self.this_check_for(iface, attr.ext_attrs.has("SwbCrossOriginSetter"));
        let head = format!(
            "fn {set_fn}<H: {}Impl>(rt: &mut swb_js::Runtime, call: &swb_js::NativeCall) -> swb_js::VmResult<swb_js::NativeReturn> {{\n    b::glue::run(rt, call, {context}, super::DOM_EXCEPTION, |rt| {{\n        {check}\n",
            iface.name,
        );
        if attr.ext_attrs.has("Replaceable") {
            let _ = writeln!(
                glue,
                "{head}        let _ = this;\n        let this = rt.this_or_global(call)?;\n        b::glue::replace(rt, call, this, {})\n    }})\n}}\n",
                literal(&attr.name)
            );
            return Ok(());
        }
        if let Some(forward) = attr.ext_attrs.get("PutForwards") {
            let ExtValue::Ident(target) = &forward.value else {
                return Err(err(&attr.place, "[PutForwards] needs an attribute name"));
            };
            let _ = writeln!(
                glue,
                "{head}        let _ = this;\n        let this = rt.this_or_global(call)?;\n        b::glue::put_forwards(rt, call, this, {}, {})\n    }})\n}}\n",
                literal(&attr.name),
                literal(target)
            );
            return Ok(());
        }
        if custom {
            claim(&set_fn, &attr.place)?;
            let _ = writeln!(
                trait_items,
                "    /// The setter of `{}`, written by hand (`[SwbCustom]`).\n    fn {set_fn}(rt: &mut swb_js::Runtime, call: &swb_js::NativeCall) -> swb_js::VmResult<swb_js::NativeReturn>;\n",
                attr.name
            );
            return Ok(());
        }
        let convert = self.js_to_rust(&attr.ty, "v", "super::types::", "call.realm()", 0);
        let call_impl = if let Some(kind) = &reflect {
            self.reflect_set(attr, *kind)?
        } else if attr.ext_attrs.has("ReflectSetter") {
            let name = content_attribute(attr);
            match self.model.resolve(&attr.ty).kind {
                TypeKind::DomString | TypeKind::UsvString => format!(
                    "b::reflect::set_string::<H>({}, this, {}, &value)",
                    cx(iface),
                    literal(&name)
                ),
                TypeKind::Integer(crate::ast::IntegerType::Long) => format!(
                    "b::reflect::set_long::<H>({}, this, {}, false, value)",
                    cx(iface),
                    literal(&name)
                ),
                TypeKind::Integer(crate::ast::IntegerType::UnsignedLong) => format!(
                    "b::reflect::set_unsigned_long::<H>({}, this, {}, {}, None, value)",
                    cx(iface),
                    literal(&name),
                    unsigned_limit(attr, Reflect::Plain)?
                ),
                _ => {
                    return Err(err(
                        &attr.place,
                        "[ReflectSetter] needs a string, long or unsigned long attribute",
                    ));
                }
            }
        } else {
            claim(&set_fn, &attr.place)?;
            let _ = writeln!(
                trait_items,
                "    /// The setter of `attribute {} {}`.\n    fn {set_fn}(cx: &mut b::Cx<'_>, this: {this_ty}, value: {in_ty}) -> b::Result<()>;\n",
                self.idl_text(&attr.ty),
                attr.name
            );
            format!(
                "<H as {}Impl>::{set_fn}({}, this, value)",
                iface.name,
                cx(iface)
            )
        };
        let call_impl = call_impl.replace(
            "b::Cx::new(rt, call, CLASS)",
            &format!("b::Cx::new(rt, call, super::{})", constant(&iface.name)),
        );
        let call_impl = ce_reactions(&attr.ext_attrs, call_impl);
        // Web IDL §3.7.6 (attribute setters): a string that is not a value of
        // an enumeration type is ignored, without an exception.
        let is_enum = matches!(
            &self.model.resolve(&attr.ty).kind,
            TypeKind::Named(name) if self.model.kind(name) == Some(Kind::Enum)
        );
        let value = if is_enum {
            format!(
                "match {convert} {{\n            Ok(value) => value,\n            Err(b::Exception::Type(_) | b::Exception::NotOfType(_)) => return Ok(swb_js::Value::Undefined),\n            Err(error) => return Err(error.nested()),\n        }}"
            )
        } else {
            format!("{convert}.map_err(b::Exception::nested)?")
        };
        let _ = writeln!(
            glue,
            "{head}        let v = rt.arg(call, 0);\n        let value = {value};\n        {call_impl}?;\n        Ok(swb_js::Value::Undefined)\n    }})\n}}\n"
        );
        Ok(())
    }

    /// The getter and the setter of an event handler IDL attribute (HTML
    /// §8.1.8.1, <https://html.spec.whatwg.org/multipage/webappapis.html#event-handler-idl-attributes>):
    /// the host decides what the attribute holds (`Host::event_handler`
    /// and `Host::set_event_handler`), so that the interface has no trait
    /// method for it. The target is the node, or the global object for the
    /// interfaces of a global (`Window`, `WorkerGlobalScope`).
    fn event_handler_glue(&self, iface: &Iface, attr: &Attribute, glue: &mut String) {
        let getter = snake(&attr.name);
        let target = if self.model.is_node(&iface.name) {
            "b::HandlerTarget::Node(this)"
        } else if self.model.is_global_scope(iface) {
            "b::HandlerTarget::Window"
        } else {
            "b::HandlerTarget::Object(this.object)"
        };
        for (set, context, body) in [
            (
                false,
                format!(
                    "b::Context::Getter({}, {})",
                    literal(&iface.name),
                    literal(&attr.name)
                ),
                format!(
                    "Ok(<H as b::Host>::event_handler(rt, {target}, {})?)",
                    literal(&attr.name)
                ),
            ),
            (
                true,
                format!(
                    "b::Context::Setter({}, {})",
                    literal(&iface.name),
                    literal(&attr.name)
                ),
                format!(
                    "let v = rt.arg(call, 0);\n        <H as b::Host>::set_event_handler(rt, {target}, {}, v)?;\n        Ok(swb_js::Value::Undefined)",
                    literal(&attr.name)
                ),
            ),
        ] {
            let _ = writeln!(
                glue,
                "fn {}_{getter}<H: {}Impl>(rt: &mut swb_js::Runtime, call: &swb_js::NativeCall) -> swb_js::VmResult<swb_js::NativeReturn> {{\n    b::glue::run(rt, call, {context}, super::DOM_EXCEPTION, |rt| {{\n        {}\n        {body}\n    }})\n}}\n",
                if set { "set" } else { "get" },
                iface.name,
                self.this_check(iface),
            );
        }
    }

    // --- Operations ---

    fn operation(
        &self,
        iface: &Iface,
        group: &OpGroup<'_>,
        trait_items: &mut String,
        glue: &mut String,
        claim: &mut impl FnMut(&str, &Place) -> Result<(), Error>,
    ) -> Result<(), Error> {
        let constructor = group.name.is_empty();
        let base = if let Some(factory) = &group.factory {
            format!("legacy_factory_{}", snake(factory))
        } else if constructor {
            "constructor".to_owned()
        } else if static_clashes(iface, group) {
            format!("static_{}", ident(&group.name))
        } else {
            ident(&group.name)
        };
        let overloaded = group.overloads.len() > 1;
        if constructor
            && group
                .overloads
                .iter()
                .any(|op| op.ext_attrs.has("HTMLConstructor"))
        {
            // HTML §3.2.3 "HTML element constructors": the host runs the
            // steps with the interface's class (ADR 0035 section 4).
            let _ = writeln!(
                glue,
                "pub(super) fn construct<H: {0}Impl>(rt: &mut swb_js::Runtime, call: &swb_js::NativeCall) -> swb_js::VmResult<swb_js::NativeReturn> {{\n    b::glue::run(rt, call, b::Context::Constructor({1}), super::DOM_EXCEPTION, |rt| {{\n        if call.new_target().is_undefined() {{\n            return Err(b::Exception::type_error(\"Please use the 'new' operator, this DOM object constructor cannot be called as a function.\"));\n        }}\n        <H as b::Host>::html_constructor(rt, call, super::{2})\n    }})\n}}\n",
                iface.name,
                literal(&iface.name),
                constant(&iface.name)
            );
            return Ok(());
        }
        let custom = group
            .overloads
            .iter()
            .any(|op| op.ext_attrs.has("SwbCustom"));
        let first = group
            .overloads
            .first()
            .map(|op| &op.place)
            .cloned()
            .unwrap_or_default();
        if custom {
            if overloaded || constructor {
                return Err(err(
                    &first,
                    "[SwbCustom] is for operations without overloads",
                ));
            }
            claim(&base, &first)?;
            let _ = writeln!(
                trait_items,
                "    /// `{}`, written by hand (`[SwbCustom]`).\n    fn {base}(rt: &mut swb_js::Runtime, call: &swb_js::NativeCall) -> swb_js::VmResult<swb_js::NativeReturn>;\n",
                group.name
            );
            return Ok(());
        }
        let this_ty = self.this_type(iface);
        let mut methods = Vec::new();
        for (i, op) in group.overloads.iter().enumerate() {
            let method = if overloaded {
                format!("{base}_{}", i + 1)
            } else {
                base.clone()
            };
            claim(&method, &op.place)?;
            let mut params = vec!["cx: &mut b::Cx<'_>".to_owned()];
            if !constructor && !group.is_static {
                params.push(format!("this: {this_ty}"));
            }
            for arg in &op.args {
                params.push(format!("{}: {}", arg_ident(&arg.name), self.arg_type(arg)));
            }
            let ret = if constructor {
                super::types::GC_OBJECT.to_owned()
            } else {
                self.rust_type(&op.ret, "super::types::", true)
            };
            let signature = op
                .args
                .iter()
                .map(|a| {
                    format!(
                        "{}{}{} {}",
                        if a.optional { "optional " } else { "" },
                        self.idl_text(&a.ty),
                        if a.variadic { "..." } else { "" },
                        a.name
                    )
                })
                .collect::<Vec<_>>()
                .join(", ");
            let _ = writeln!(
                trait_items,
                "    /// `{}({signature})`.\n    fn {method}({}) -> b::Result<{ret}>;\n",
                if let Some(factory) = &group.factory {
                    format!("new {factory}")
                } else if constructor {
                    "constructor".to_owned()
                } else {
                    format!("{} {}", self.idl_text(&op.ret), group.name)
                },
                params.join(", ")
            );
            methods.push(method);
        }
        self.operation_glue(iface, group, &methods, glue)
    }

    /// The Rust type of an argument as the trait method takes it.
    fn arg_type(&self, arg: &Argument) -> String {
        let ty = self.rust_type(&arg.ty, "super::types::", false);
        if arg.variadic {
            format!("Vec<{ty}>")
        } else if arg.optional
            && arg.default.is_none()
            && !matches!(self.model.resolve(&arg.ty).kind, TypeKind::Any)
        {
            format!("Option<{ty}>")
        } else {
            ty
        }
    }

    fn operation_glue(
        &self,
        iface: &Iface,
        group: &OpGroup<'_>,
        methods: &[String],
        glue: &mut String,
    ) -> Result<(), Error> {
        let constructor = group.name.is_empty();
        let fn_name = if let Some(factory) = &group.factory {
            format!("construct_{}", snake(factory))
        } else if constructor {
            "construct".to_owned()
        } else {
            op_fn(iface, group)
        };
        let context = if let Some(factory) = &group.factory {
            format!("b::Context::Constructor({})", literal(factory))
        } else if constructor {
            format!("b::Context::Constructor({})", literal(&iface.name))
        } else {
            format!(
                "b::Context::Operation({}, {})",
                literal(&iface.name),
                literal(&group.name)
            )
        };
        // An operation that returns a promise turns its exceptions into a
        // rejected promise (Web IDL §3.7.6). `[SwbRejectsOnError]` does the
        // same for an operation that returns another type (Chromium's
        // scroll methods: `undefined`, or a rejected promise when an
        // argument does not convert).
        let promise = !constructor
            && group.overloads.iter().any(|op| {
                matches!(self.model.resolve(&op.ret).kind, TypeKind::Promise(_))
                    || op.ext_attrs.has("SwbRejectsOnError")
            });
        let run = if promise { "run_promise" } else { "run" };
        let vis = if constructor { "pub(super) " } else { "" };
        let _ = writeln!(
            glue,
            "{vis}fn {fn_name}<H: {}Impl>(rt: &mut swb_js::Runtime, call: &swb_js::NativeCall) -> swb_js::VmResult<swb_js::NativeReturn> {{\n    b::glue::{run}(rt, call, {context}, super::DOM_EXCEPTION, |rt| {{",
            iface.name
        );
        if !constructor && !group.is_static {
            let cross_origin = group
                .overloads
                .iter()
                .any(|op| op.ext_attrs.has("SwbCrossOrigin"));
            let check = self.this_check_for(iface, cross_origin);
            let _ = writeln!(glue, "        {check}");
        }
        if group.factory.is_some() {
            // Web IDL §3.7.2: a factory function needs `new` (Chromium's
            // message).
            glue.push_str("        if call.new_target().is_undefined() {\n            return Err(b::Exception::type_error(\"Please use the 'new' operator, this DOM object constructor cannot be called as a function.\"));\n        }\n");
        }
        let min_required = group
            .overloads
            .iter()
            .map(|op| required_count(op))
            .min()
            .unwrap_or(0);
        if group.overloads.len() == 1 {
            if min_required > 0 {
                let _ = writeln!(
                    glue,
                    "        b::glue::require_arguments(call, {min_required})?;"
                );
            }
            let body = self.overload_call(iface, group, 0, &methods[0], constructor)?;
            glue.push_str(&body);
        } else {
            let max_args = group
                .overloads
                .iter()
                .map(|op| op.args.len())
                .max()
                .unwrap_or(0);
            if min_required > 0 {
                let _ = writeln!(
                    glue,
                    "        b::glue::require_arguments(call, {min_required})?;"
                );
            }
            // Overloads that all take one number of arguments (`bufferData`
            // of WebGL 1) need no choice by the count: a block, no `match`
            // with one arm.
            let one_count = min_required == max_args;
            if one_count {
                glue.push_str("        {\n");
            } else {
                let _ = writeln!(glue, "        match call.argc().min({max_args}) {{");
            }
            // A run of counts without an overload, merged into one arm (a
            // range for more than one count).
            let mut failing: Vec<String> = Vec::new();
            let flush = |failing: &mut Vec<String>, glue: &mut String| {
                let pattern = match failing.as_slice() {
                    [] => return,
                    [one] => one.clone(),
                    [first, .., last] => format!("{first}..={last}"),
                };
                let _ = writeln!(
                    glue,
                    "            {pattern} => Err(b::Exception::type_error(\"Overload resolution failed.\")),"
                );
                failing.clear();
            };
            for count in min_required..=max_args {
                let entries: Vec<Entry<'_>> = group
                    .overloads
                    .iter()
                    .enumerate()
                    .filter(|(_, op)| accepts(op, count))
                    .map(|(index, op)| Entry { index, op })
                    .collect();
                let arm = if count == max_args {
                    "_".to_owned()
                } else {
                    count.to_string()
                };
                let head = if one_count {
                    String::new()
                } else {
                    format!("{arm} => ")
                };
                if entries.is_empty() {
                    failing.push(arm);
                    continue;
                }
                flush(&mut failing, glue);
                match entries.as_slice() {
                    [entry] => {
                        let body = self.overload_call(
                            iface,
                            group,
                            entry.index,
                            &methods[entry.index],
                            constructor,
                        )?;
                        let _ = writeln!(glue, "            {head}{{\n{body}            }}");
                    }
                    entries => {
                        let d = distinguishing_index(self, entries, count).ok_or_else(|| {
                            err(&entries[0].op.place, format!("the overloads of '{}' with {count} arguments cannot be told apart", group.name))
                        })?;
                        let candidates: Vec<String> = entries
                            .iter()
                            .map(|e| {
                                let arg = &e.op.args[d.min(e.op.args.len() - 1)];
                                self.candidate(&arg.ty, arg.optional)
                            })
                            .collect();
                        let _ = writeln!(
                            glue,
                            "            {head}{{\n                let v = rt.arg(call, {d});\n                let which = b::overload::select(rt, v, &[{}])?;\n                match which {{",
                            candidates.join(", ")
                        );
                        for (i, entry) in entries.iter().enumerate() {
                            let body = self.overload_call(
                                iface,
                                group,
                                entry.index,
                                &methods[entry.index],
                                constructor,
                            )?;
                            let pattern = if i + 1 == entries.len() {
                                "_".to_owned()
                            } else {
                                i.to_string()
                            };
                            let _ = writeln!(
                                glue,
                                "                    {pattern} => {{\n{body}                    }}"
                            );
                        }
                        glue.push_str("                }\n            }\n");
                    }
                }
            }
            flush(&mut failing, glue);
            glue.push_str("        }\n");
        }
        glue.push_str("    })\n}\n\n");
        Ok(())
    }

    /// The conversion of the arguments of one overload and the call of its
    /// trait method; the last expression is the converted result.
    fn overload_call(
        &self,
        iface: &Iface,
        group: &OpGroup<'_>,
        index: usize,
        method: &str,
        constructor: bool,
    ) -> Result<String, Error> {
        let op = group.overloads[index];
        let mut body = String::new();
        let mut args = Vec::new();
        if !constructor && !group.is_static {
            args.push("this".to_owned());
        }
        for (i, arg) in op.args.iter().enumerate() {
            let name = format!("a{i}");
            let convert = self.js_to_rust(&arg.ty, "v", "super::types::", "call.realm()", 0);
            let convert = format!("{convert}.map_err(|e| e.argument({i}))?");
            if arg.variadic {
                let item_convert =
                    self.js_to_rust(&arg.ty, "v", "super::types::", "call.realm()", 0);
                let _ = writeln!(
                    body,
                    "        let mut {name} = Vec::new();\n        for i in {i}..call.argc() {{\n            let v = rt.arg(call, i);\n            {name}.push({item_convert}.map_err(|e| e.argument(i))?);\n        }}"
                );
            } else if arg.optional {
                let missing = match &arg.default {
                    Some(default) => self.default_value(
                        &arg.ty,
                        default,
                        "super::types::",
                        "call.realm()",
                        &op.place,
                    )?,
                    None if matches!(self.model.resolve(&arg.ty).kind, TypeKind::Any) => {
                        "swb_js::Value::Undefined".to_owned()
                    }
                    None => "None".to_owned(),
                };
                let present = if arg.default.is_none()
                    && !matches!(self.model.resolve(&arg.ty).kind, TypeKind::Any)
                {
                    format!("Some({convert})")
                } else {
                    convert
                };
                let _ = writeln!(
                    body,
                    "        let v = rt.arg(call, {i});\n        let {name} = if v.is_undefined() {{ {missing} }} else {{ {present} }};"
                );
            } else {
                let _ = writeln!(
                    body,
                    "        let v = rt.arg(call, {i});\n        let {name} = {convert};"
                );
            }
            args.push(name);
        }
        let call = format!(
            "<H as {}Impl>::{method}({}, {})",
            iface.name,
            cx(iface),
            args.join(", ")
        )
        .replace(", )", ")");
        let call = ce_reactions(&op.ext_attrs, call);
        if constructor {
            let _ = writeln!(
                body,
                "        let result = {call}?;\n        Ok(swb_js::Value::Object(result))"
            );
        } else if matches!(self.model.resolve(&op.ret).kind, TypeKind::Undefined) {
            let _ = writeln!(
                body,
                "        {call}?;\n        Ok(swb_js::Value::Undefined)"
            );
        } else {
            let value = self.rust_to_js(&op.ret, "result", "call.realm()", true, 0);
            let _ = writeln!(body, "        let result = {call}?;\n        Ok({value}?)");
        }
        Ok(body)
    }

    fn stringifier_glue(&self, iface: &Iface, method: &str, glue: &mut String) {
        let _ = writeln!(
            glue,
            "fn op_to_string<H: {0}Impl>(rt: &mut swb_js::Runtime, call: &swb_js::NativeCall) -> swb_js::VmResult<swb_js::NativeReturn> {{\n    b::glue::run(rt, call, b::Context::Operation({1}, \"toString\"), super::DOM_EXCEPTION, |rt| {{\n        {2}\n        let result = <H as {0}Impl>::{method}({3}, this)?;\n        Ok(b::to_js::string(rt, &result)?)\n    }})\n}}\n",
            iface.name,
            literal(&iface.name),
            self.this_check(iface),
            cx(iface)
        );
    }

    // --- The definition in a realm ---

    fn define_fn(
        &self,
        iface: &Iface,
        groups: &[OpGroup<'_>],
        factories: &[OpGroup<'_>],
        out: &mut String,
    ) -> Result<(), Error> {
        let class = format!("super::{}", constant(&iface.name));
        let global = iface.global.is_some();
        let parent = iface.parent.as_deref().map_or_else(
            || "None".to_owned(),
            |p| format!("Some(super::{})", constant(p)),
        );
        let _ = writeln!(
            out,
            "/// Creates the interface object and the prototype of `{}` in `realm`\n/// with their members (the parent's interface must exist).",
            iface.name
        );
        let _ = writeln!(
            out,
            "pub fn define<H: {}Impl>(rt: &mut swb_js::Runtime, realm: u32) -> swb_js::VmResult<swb_js::Interface> {{",
            iface.name
        );
        let file = out;
        let mut body = String::new();
        let out = &mut body;
        let _ = writeln!(
            out,
            "    let interface = rt.begin_interface(realm, {class})?;"
        );
        if iface.name == "DOMException" {
            out.push_str("    b::glue::inherit_error_prototype::<H>(rt, realm, interface)?;\n");
        }
        let target = if global {
            "rt.global(realm)?"
        } else {
            "interface.prototype"
        };
        let _ = writeln!(out, "    let target = {target};");
        out.push_str("    let _ = target;\n");
        // Unforgeable members go on a template (or on the global object).
        let unforgeable_attrs = iface.members.iter().any(|m| {
            matches!(m, Member::Attribute(a) if a.ext_attrs.has("LegacyUnforgeable") && iface.condition(&a.ext_attrs) != Condition::Never)
        });
        let unforgeable_ops = groups.iter().any(|g| {
            g.overloads
                .iter()
                .any(|op| op.ext_attrs.has("LegacyUnforgeable"))
        });
        let template =
            !global && (unforgeable_attrs || unforgeable_ops || self.inherits_unforgeable(iface));
        if template {
            // An interface without unforgeable members of its own only
            // copies its parent's template.
            let name = if unforgeable_attrs || unforgeable_ops {
                "template"
            } else {
                "_template"
            };
            let _ = writeln!(
                out,
                "    let {name} = b::glue::new_unforgeable_template::<H>(rt, realm, {class}, {parent})?;"
            );
        }
        let (first, last) = self.iteration_definitions(iface);
        out.push_str(&first);
        let mut late = String::new();
        let mut needs_traits = false;
        define_attributes(iface, global, (out, &mut late), &mut needs_traits);
        define_constants(iface, out, &mut needs_traits)?;
        define_operations(iface, groups, global, (out, &mut late), &mut needs_traits)?;
        out.push_str(&last);
        out.push_str(&super::async_iter::async_iterable_definitions(iface));
        out.push_str("    rt.end_interface(interface)?;\n");
        out.push_str(&late);
        if iface.exposure.somewhere() {
            define_factories(factories, out);
        }
        out.push_str("    Ok(interface)\n}\n");
        if needs_traits {
            file.push_str("    let traits = b::glue::realm_traits::<H>(rt, realm)?;\n");
        }
        file.push_str(&body);
        Ok(())
    }

    /// Whether an ancestor of the interface has `[LegacyUnforgeable]`
    /// members.
    fn inherits_unforgeable(&self, iface: &Iface) -> bool {
        let mut current = iface.parent.as_deref().and_then(|p| self.model.iface(p));
        while let Some(parent) = current {
            if parent.members.iter().any(|m| match m {
                Member::Attribute(a) => a.ext_attrs.has("LegacyUnforgeable"),
                Member::Operation(op) => op.ext_attrs.has("LegacyUnforgeable"),
                _ => false,
            }) {
                return true;
            }
            current = parent.parent.as_deref().and_then(|p| self.model.iface(p));
        }
        false
    }
}

/// The function `cross_origin_native` of an interface with members that a
/// cross-origin object has: the natives by the names of their functions, with
/// their `length`. The hooks of the cross-origin objects make functions of the
/// caller's realm from them (ADR 0031 section 5).
fn cross_origin_natives(iface: &Iface, groups: &[OpGroup<'_>], out: &mut String) {
    let mut arms = String::new();
    for member in &iface.members {
        let Member::Attribute(attr) = member else {
            continue;
        };
        let getter = snake(&attr.name);
        if attr.ext_attrs.has("SwbCrossOrigin") {
            let _ = writeln!(
                arms,
                "        {} => Some((0, get_{getter}::<H> as swb_js::NativeFn)),",
                literal(&format!("get {}", attr.name))
            );
        }
        if attr.ext_attrs.has("SwbCrossOriginSetter") {
            let _ = writeln!(
                arms,
                "        {} => Some((1, set_{getter}::<H> as swb_js::NativeFn)),",
                literal(&format!("set {}", attr.name))
            );
        }
    }
    for group in groups.iter().filter(|g| !g.name.is_empty()) {
        if group
            .overloads
            .iter()
            .any(|op| op.ext_attrs.has("SwbCrossOrigin"))
        {
            let length = group
                .overloads
                .iter()
                .map(|op| required_count(op))
                .min()
                .unwrap_or(0);
            let _ = writeln!(
                arms,
                "        {} => Some(({length}, {}::<H> as swb_js::NativeFn)),",
                literal(&group.name),
                op_fn(iface, group)
            );
        }
    }
    if arms.is_empty() {
        return;
    }
    let _ = writeln!(
        out,
        "\n/// The native of a member that a cross-origin object has, by the name of\n/// its function, with its `length`.\npub fn cross_origin_native<H: {}Impl>(name: &str) -> Option<(u32, swb_js::NativeFn)> {{\n    match name {{\n{arms}        _ => None,\n    }}\n}}",
        iface.name
    );
}

/// The object and the attributes of a member's property: the prototype
/// (or the global object of a `[Global]` interface) for regular members;
/// the template (or the global object) for `[LegacyUnforgeable]` ones.
/// True for an attribute of the type `EventHandler`,
/// `OnErrorEventHandler` or `OnBeforeUnloadEventHandler` (the typedefs of
/// HTML §8.1.8.1).
fn is_event_handler(attr: &Attribute) -> bool {
    matches!(&attr.ty.kind, TypeKind::Named(name)
        if matches!(name.as_str(), "EventHandler" | "OnErrorEventHandler" | "OnBeforeUnloadEventHandler"))
}

fn member_place(unforgeable: bool, global: bool) -> (&'static str, &'static str) {
    const UNFORGEABLE: &str =
        "swb_js::Attributes { writable: false, enumerable: true, configurable: false }";
    match (unforgeable, global) {
        (true, false) => ("template", UNFORGEABLE),
        (true, true) => ("target", UNFORGEABLE),
        (false, _) => ("target", "swb_js::Attributes::MEMBER"),
    }
}

/// The line `line` of `define`, under the condition of its member. A condition makes the
/// function need the `traits` of the realm: `needs_traits` is set.
fn guarded(condition: Condition, line: &str, needs_traits: &mut bool) -> String {
    match condition {
        Condition::Always => format!("{line}\n"),
        Condition::In(exposure) => {
            *needs_traits = true;
            format!(
                "    if traits.allows({}) {{\n    {line}\n    }}\n",
                exposure.rust()
            )
        }
        Condition::Never => String::new(),
    }
}

/// The statements `text` of `define` under the `#[cfg]` of `feature`.
fn gated(feature: Option<&str>, text: String) -> String {
    match feature {
        Some(_) if !text.is_empty() => format!("{}{text}", cfg_line(feature, "    ")),
        _ => text,
    }
}

/// Puts the `#[cfg]` of `feature` on each function of `text` after
/// `start`: the trait methods (indented) and the native functions that a
/// gated member added.
fn gate_items(text: &mut String, start: usize, feature: Option<&str>) {
    if feature.is_none() {
        return;
    }
    let added = text.split_off(start);
    for line in added.split_inclusive('\n') {
        let code = line.trim_start();
        if code.starts_with("fn ")
            || code.starts_with("pub(super) fn ")
            || code.starts_with("pub fn ")
        {
            let indent = &line[..line.len() - code.len()];
            text.push_str(&cfg_line(feature, indent));
        }
        text.push_str(line);
    }
}

/// The feature of an operation's overloads that the interface does not
/// have (the model checked that they have the same).
fn group_feature<'a>(iface: &Iface, group: &OpGroup<'a>) -> Option<&'a str> {
    group
        .overloads
        .first()
        .and_then(|op| iface.member_feature(&op.ext_attrs))
}

/// The accessor definitions of the attributes, in IDL order; those that
/// `[SwbLateMembers]` names go to `late_out`.
fn define_attributes(
    iface: &Iface,
    global: bool,
    (out, late_out): (&mut String, &mut String),
    needs_traits: &mut bool,
) {
    let late = ident_list(iface, "SwbLateMembers");
    for member in &iface.members {
        let Member::Attribute(attr) = member else {
            continue;
        };
        let condition = iface.condition(&attr.ext_attrs);
        if condition == Condition::Never {
            continue;
        }
        let getter = snake(&attr.name);
        let custom = attr.ext_attrs.has("SwbCustom");
        let get = if custom {
            format!("<H as {}Impl>::{}", iface.name, ident(&attr.name))
        } else {
            format!("get_{getter}::<H>")
        };
        let has_setter = !attr.readonly
            || attr.ext_attrs.has("Replaceable")
            || attr.ext_attrs.has("PutForwards");
        let set = if !has_setter {
            "None".to_owned()
        } else if custom {
            format!(
                "Some(<H as {}Impl>::set_{getter} as swb_js::NativeFn)",
                iface.name
            )
        } else {
            format!("Some(set_{getter}::<H> as swb_js::NativeFn)")
        };
        let (object, attributes) = if attr.is_static {
            ("interface.object", "swb_js::Attributes::MEMBER")
        } else {
            member_place(attr.ext_attrs.has("LegacyUnforgeable"), global)
        };
        let line = format!(
            "    rt.define_accessor(realm, {object}, {}, (Some({get} as swb_js::NativeFn), {set}), {attributes})?;",
            literal(&attr.name)
        );
        let feature = iface.member_feature(&attr.ext_attrs);
        let line = gated(feature, guarded(condition, &line, needs_traits));
        if late.contains(&attr.name) {
            late_out.push_str(&line);
        } else {
            out.push_str(&line);
        }
    }
}

/// The constants on the interface object and the prototype.
fn define_constants(iface: &Iface, out: &mut String, needs_traits: &mut bool) -> Result<(), Error> {
    for member in &iface.members {
        let Member::Const(c) = member else { continue };
        let value = match &c.value {
            crate::ast::ConstValue::Bool(b) => format!("swb_js::Value::Bool({b})"),
            crate::ast::ConstValue::Integer(i) if i32::try_from(*i).is_ok() => {
                format!("swb_js::Value::Int({i})")
            }
            crate::ast::ConstValue::Integer(i) => format!("swb_js::Value::number({i}_f64)"),
            crate::ast::ConstValue::Float(f) => match f.as_str() {
                "Infinity" => "swb_js::Value::number(f64::INFINITY)".to_owned(),
                "-Infinity" => "swb_js::Value::number(f64::NEG_INFINITY)".to_owned(),
                "NaN" => "swb_js::Value::number(f64::NAN)".to_owned(),
                text => format!("swb_js::Value::number({text}_f64)"),
            },
            _ => return Err(err(&c.place, "a constant needs a boolean or a number")),
        };
        let condition = iface.condition(&c.ext_attrs);
        let feature = iface.member_feature(&c.ext_attrs);
        let line = format!(
            "    rt.define_value(interface.object, {0}, {value}, swb_js::Attributes::CONSTANT)?;",
            literal(&c.name)
        );
        out.push_str(&gated(feature, guarded(condition, &line, needs_traits)));
        if !iface.callback {
            let line = format!(
                "    rt.define_value(interface.prototype, {0}, {value}, swb_js::Attributes::CONSTANT)?;",
                literal(&c.name)
            );
            out.push_str(&gated(feature, guarded(condition, &line, needs_traits)));
        }
    }
    Ok(())
}

/// The method definitions, sorted by name (Chromium's order), then the
/// `toString` of a stringifier (Chromium puts it after the sorted
/// operations: `DOMTokenList` has `toggle` before `toString`).
fn define_operations(
    iface: &Iface,
    groups: &[OpGroup<'_>],
    global: bool,
    (out, late_out): (&mut String, &mut String),
    needs_traits: &mut bool,
) -> Result<(), Error> {
    let mut definitions: Vec<(String, String)> = Vec::new();
    for group in groups.iter().filter(|g| !g.name.is_empty()) {
        let custom = group
            .overloads
            .iter()
            .any(|op| op.ext_attrs.has("SwbCustom"));
        let func = if custom {
            format!("<H as {}Impl>::{}", iface.name, ident(&group.name))
        } else {
            format!("{}::<H>", op_fn(iface, group))
        };
        let length = group
            .overloads
            .iter()
            .map(|op| required_count(op))
            .min()
            .unwrap_or(0);
        let unforgeable = group
            .overloads
            .iter()
            .any(|op| op.ext_attrs.has("LegacyUnforgeable"));
        let (object, attributes) = if group.is_static {
            ("interface.object", "swb_js::Attributes::MEMBER")
        } else {
            member_place(unforgeable, global)
        };
        let line = format!(
            "    rt.define_method(realm, {object}, {}, {length}, {func}, {attributes})?;",
            literal(&group.name)
        );
        definitions.push((
            group.name.clone(),
            gated(
                group_feature(iface, group),
                guarded(group_condition(iface, group)?, &line, needs_traits),
            ),
        ));
    }
    let stringifier_attr = iface.members.iter().find_map(|m| match m {
        Member::Attribute(a) if a.stringifier => Some(a),
        _ => None,
    });
    let stringifier = iface.members.iter().find_map(|m| match m {
        Member::Attribute(a) if a.stringifier => Some(&a.ext_attrs),
        Member::Stringifier(attrs, _) => Some(attrs),
        _ => None,
    });
    let stringifier = stringifier
        .map(|attrs| iface.condition(attrs))
        .filter(|&condition| condition != Condition::Never);
    definitions.sort_by(|a, b| a.0.cmp(&b.0));
    if let Some(condition) = stringifier {
        let func = stringifier_attr.map_or_else(
            || "op_to_string::<H>".to_owned(),
            |attr| format!("get_{}::<H>", snake(&attr.name)),
        );
        // A [LegacyUnforgeable] stringifier attribute makes `toString` an
        // own property of each object (`Location`).
        let unforgeable = stringifier_attr.is_some_and(|a| a.ext_attrs.has("LegacyUnforgeable"));
        let (object, attributes) = member_place(unforgeable, global);
        let line = format!(
            "    rt.define_method(realm, {object}, \"toString\", 0, {func}, {attributes})?;"
        );
        definitions.push((
            "toString".to_owned(),
            guarded(condition, &line, needs_traits),
        ));
    }
    // `[SwbLateMembers=(a, b)]`: attributes, operations (and `toString` of
    // a stringifier) that are defined after `constructor`, the attributes
    // first. Chromium installs the members that have their own `[Exposed]`
    // (`setMatrixValue` and the stringifier of `DOMMatrixReadOnly`) and
    // those of some mixins (`closed` and `cancel` of
    // `ReadableStreamGenericReader`) after the constructor property.
    let late = ident_list(iface, "SwbLateMembers");
    let is_attribute = |name: &str| {
        iface
            .members
            .iter()
            .any(|m| matches!(m, Member::Attribute(a) if a.name == name))
    };
    if let Some(unknown) = late.iter().find(|name| {
        !definitions.iter().any(|(defined, _)| defined == *name) && !is_attribute(name)
    }) {
        return Err(err(
            &iface.place,
            format!(
                "[SwbLateMembers] names `{unknown}`, which is not an operation or an attribute"
            ),
        ));
    }
    for (name, line) in definitions {
        if late.contains(&name) {
            late_out.push_str(&line);
        } else {
            out.push_str(&line);
        }
    }
    Ok(())
}

/// The names of `[LegacyWindowAlias=Name]` or `[LegacyWindowAlias=(A, B)]`:
/// other properties of the global object with the interface object as their
/// value (Web IDL §3.3.4, §3.7.1).
pub(super) fn window_aliases(iface: &Iface) -> Vec<String> {
    ident_list(iface, "LegacyWindowAlias")
}

/// The identifiers of the extended attribute `name` of the interface
/// (`[Name=A]` or `[Name=(A, B)]`).
fn ident_list(iface: &Iface, name: &str) -> Vec<String> {
    match iface.ext_attrs.get(name).map(|a| &a.value) {
        Some(ExtValue::Ident(name)) => vec![name.clone()],
        Some(ExtValue::List(items)) => items
            .iter()
            .filter_map(|i| match i {
                ExtValue::Ident(name) => Some(name.clone()),
                _ => None,
            })
            .collect(),
        _ => Vec::new(),
    }
}

/// The legacy factory functions of an interface (`[LegacyFactoryFunction=
/// Image(optional unsigned long width)]`) as operations without a name:
/// the factory's name and its arguments.
pub(super) fn factory_operations(iface: &Iface) -> Vec<(String, Operation)> {
    iface
        .ext_attrs
        .0
        .iter()
        .filter(|a| a.name == crate::model::FACTORY)
        .filter_map(|attr| {
            let ExtValue::Ident(name) = &attr.value else {
                return None;
            };
            let op = Operation {
                name: None,
                ret: crate::ast::Type {
                    kind: TypeKind::Undefined,
                    nullable: false,
                    ext_attrs: crate::ast::ExtAttrs::default(),
                },
                args: attr.args.clone().unwrap_or_default(),
                special: None,
                is_static: false,
                ext_attrs: crate::ast::ExtAttrs::default(),
                place: attr.place.clone(),
            };
            Some((name.clone(), op))
        })
        .collect()
}

/// The functions of the legacy factory functions: each is a constructor
/// whose `prototype` is the interface prototype object (Web IDL §3.7.2),
/// kept in the glue state; `create_interfaces` makes it a property of the
/// global object (a lazy one, or at once for an interface that is created
/// with the runtime).
fn define_factories(factories: &[OpGroup<'_>], out: &mut String) {
    for group in factories {
        let Some(name) = &group.factory else {
            continue;
        };
        let length = group
            .overloads
            .iter()
            .map(|op| required_count(op))
            .min()
            .unwrap_or(0);
        let _ = writeln!(
            out,
            "    let factory = rt.define_constructor(realm, interface.prototype, {}, {length}, construct_{}::<H>)?;\n    b::glue::keep_factory::<H>(rt, realm, {}, factory)?;",
            literal(name),
            snake(name),
            literal(name)
        );
    }
}

/// The groups of operations (by name; the constructors as the group with
/// the empty name), in order of their first declaration.
fn op_groups(iface: &Iface) -> Vec<OpGroup<'_>> {
    let mut groups: Vec<OpGroup<'_>> = Vec::new();
    for member in &iface.members {
        let (name, op) = match member {
            Member::Operation(op) if iface.condition(&op.ext_attrs) != Condition::Never => {
                match &op.name {
                    Some(name) => (name.clone(), op),
                    None => continue,
                }
            }
            Member::Constructor(op) => (String::new(), op),
            _ => continue,
        };
        match groups
            .iter_mut()
            .find(|g| g.name == name && g.is_static == op.is_static)
        {
            Some(group) => group.overloads.push(op),
            None => groups.push(OpGroup {
                name,
                overloads: vec![op],
                is_static: op.is_static,
                factory: None,
            }),
        }
    }
    groups
}

/// True for a static operation that has the name of an instance operation
/// of the interface (`Response.json()` and `Body.json()`): its Rust names
/// get the prefix `static_`.
fn static_clashes(iface: &Iface, group: &OpGroup<'_>) -> bool {
    group.is_static
        && !group.name.is_empty()
        && iface.members.iter().any(|m| {
            matches!(m, Member::Operation(op)
                if !op.is_static && op.name.as_deref() == Some(group.name.as_str()))
        })
}

/// The name of the glue function of an operation.
fn op_fn(iface: &Iface, group: &OpGroup<'_>) -> String {
    if static_clashes(iface, group) {
        format!("op_static_{}", snake(&group.name))
    } else {
        format!("op_{}", snake(&group.name))
    }
}

/// The condition of an operation. Its overloads are one function object, so
/// they need the same one.
fn group_condition(iface: &Iface, group: &OpGroup<'_>) -> Result<Condition, Error> {
    let mut conditions = group
        .overloads
        .iter()
        .map(|op| (iface.condition(&op.ext_attrs), op));
    let Some((first, _)) = conditions.next() else {
        return Ok(Condition::Never);
    };
    match conditions.find(|&(condition, _)| condition != first) {
        Some((_, op)) => Err(err(
            &op.place,
            format!(
                "the overloads of '{}' have different [Exposed] or [SecureContext]",
                group.name
            ),
        )),
        None => Ok(first),
    }
}

/// The number of arguments before the first optional or variadic one.
fn required_count(op: &Operation) -> usize {
    op.args
        .iter()
        .take_while(|a| !a.optional && !a.variadic)
        .count()
}

/// Whether an overload is in the effective overload set for `count`
/// arguments.
fn accepts(op: &Operation, count: usize) -> bool {
    let required = required_count(op);
    let variadic = op.args.last().is_some_and(|a| a.variadic);
    count >= required && (count <= op.args.len() || variadic)
}

/// The distinguishing argument index of entries with `count` arguments:
/// the first index where their types differ.
fn distinguishing_index(generator: &Gen<'_>, entries: &[Entry<'_>], count: usize) -> Option<usize> {
    let type_at = |op: &Operation, i: usize| -> Option<String> {
        let arg = op
            .args
            .get(i)
            .or_else(|| op.args.last().filter(|a| a.variadic))?;
        Some(generator.idl_name(&generator.model.resolve(&arg.ty)))
    };
    (0..count.max(1)).find(|&i| {
        let first = entries.first().and_then(|e| type_at(e.op, i));
        entries.iter().any(|e| type_at(e.op, i) != first)
    })
}

/// The name of an argument in a trait method.
fn arg_ident(name: &str) -> String {
    let name = ident(name);
    if matches!(name.as_str(), "cx" | "this" | "rt" | "call") {
        format!("{name}_")
    } else {
        name
    }
}

/// The context argument of a member's trait call.
/// The call of a hand-written member in the `[CEReactions]` scope (HTML
/// §4.13.7.4, ADR 0035 section 6) if the member has the attribute: after the
/// argument conversions, around the call only.
pub(super) fn ce_reactions(attrs: &crate::ast::ExtAttrs, call: String) -> String {
    if attrs.has("CEReactions") {
        format!("b::ce::scope(rt, |rt| {call})")
    } else {
        call
    }
}

fn cx(iface: &Iface) -> String {
    format!(
        "&mut b::Cx::new(rt, call, super::{})",
        constant(&iface.name)
    )
}

pub(super) fn err(place: &Place, message: impl Into<String>) -> Error {
    Error {
        file: place.file.clone(),
        line: place.line,
        message: message.into(),
    }
}
