//! The glue of asynchronously iterable declarations (Web IDL §3.7.10,
//! <https://webidl.spec.whatwg.org/#es-asynchronous-iterable>): the trait
//! methods of the three algorithms that the interface defines (the
//! initialization steps, "get the next iteration result" and the return
//! algorithm), the natives of `values` and of the iterator prototype, and
//! the statements of `define`. Only value declarations are generated; the
//! support code is `bindings::async_iterable`.

use std::fmt::Write as _;

use crate::Error;
use crate::ast::{AsyncIterable, Member, Place, TypeKind};
use crate::model::Iface;

use super::Gen;
use super::names::{constant, literal};

/// The asynchronously iterable declaration of the interface itself.
pub(crate) fn async_iterable(iface: &Iface) -> Option<&AsyncIterable> {
    iface.members.iter().find_map(|m| match m {
        Member::AsyncIterable(it) => Some(it),
        _ => None,
    })
}

/// The constant of the asynchronous iterator class of an interface.
pub(crate) fn async_iterator_constant(name: &str) -> String {
    format!("{}_ASYNC_ITERATOR", constant(name))
}

impl Gen<'_> {
    /// The trait methods of the asynchronously iterable declaration.
    pub(crate) fn async_iterable_trait_items(
        &self,
        iface: &Iface,
        trait_items: &mut String,
        claim: &mut impl FnMut(&str, &Place) -> Result<(), Error>,
    ) -> Result<(), Error> {
        let Some(it) = async_iterable(iface) else {
            return Ok(());
        };
        for name in [
            "async_iterator_init",
            "async_iterator_next",
            "async_iterator_return",
        ] {
            claim(name, &it.place)?;
        }
        let params: Vec<String> = it
            .args
            .iter()
            .map(|a| {
                format!(
                    ", {}: {}",
                    super::names::ident(&a.name),
                    self.async_arg_type(a)
                )
            })
            .collect();
        let _ = writeln!(
            trait_items,
            "    /// The asynchronous iterator initialization steps of `async_iterable<{}>` (Web\n    /// IDL §3.7.10): `iterator` is the new default asynchronous iterator object of\n    /// `this`, made by `values` or `@@asyncIterator` with the converted arguments.\n    fn async_iterator_init(cx: &mut b::Cx<'_>, this: b::Platform, iterator: swb_js::Gc<swb_js::Object>{}) -> b::Result<()>;\n",
            self.idl_text(&it.value),
            params.concat()
        );
        trait_items.push_str("    /// \"Get the next iteration result\": a promise that the host settles with the\n    /// next value, with `b::async_iterable::end_of_iteration`, or with a rejection.\n    fn async_iterator_next(cx: &mut b::Cx<'_>, this: b::Platform, iterator: swb_js::Gc<swb_js::Object>) -> b::Result<swb_js::Gc<swb_js::Object>>;\n\n");
        trait_items.push_str("    /// The asynchronous iterator return algorithm, given the argument of `return`:\n    /// a promise.\n    fn async_iterator_return(cx: &mut b::Cx<'_>, this: b::Platform, iterator: swb_js::Gc<swb_js::Object>, value: swb_js::Value) -> b::Result<swb_js::Gc<swb_js::Object>>;\n\n");
        Ok(())
    }

    /// The Rust type of an argument of `values`.
    fn async_arg_type(&self, arg: &crate::ast::Argument) -> String {
        let ty = self.rust_type(&arg.ty, "super::types::", false);
        if arg.default.is_none() && !matches!(self.model.resolve(&arg.ty).kind, TypeKind::Any) {
            format!("Option<{ty}>")
        } else {
            ty
        }
    }

    /// The natives: `values` (also `@@asyncIterator`), the host's steps as
    /// plain functions, and `next` and `return` of the iterator prototype.
    pub(crate) fn async_iterable_glue(
        &self,
        iface: &Iface,
        glue: &mut String,
    ) -> Result<(), Error> {
        let Some(it) = async_iterable(iface) else {
            return Ok(());
        };
        let name = &iface.name;
        let lit = literal(name);
        let class = constant(name);
        let iterator_class = async_iterator_constant(name);
        // "Convert arguments for an asynchronous iterator method": a missing
        // or undefined argument takes its default.
        let mut conversions = String::new();
        let mut args = Vec::new();
        for (i, arg) in it.args.iter().enumerate() {
            let convert = self.js_to_rust(&arg.ty, "v", "super::types::", "call.realm()", 0);
            let convert = format!("{convert}.map_err(|e| e.argument({i}))?");
            let is_any = matches!(self.model.resolve(&arg.ty).kind, TypeKind::Any);
            let (missing, present) = match &arg.default {
                Some(default) => (
                    self.default_value(
                        &arg.ty,
                        default,
                        "super::types::",
                        "call.realm()",
                        &it.place,
                    )?,
                    convert,
                ),
                None if is_any => ("swb_js::Value::Undefined".to_owned(), convert),
                None => ("None".to_owned(), format!("Some({convert})")),
            };
            let _ = writeln!(
                conversions,
                "        let v = rt.arg(call, {i});\n        let a{i} = if v.is_undefined() {{ {missing} }} else {{ {present} }};"
            );
            args.push(format!(", a{i}"));
        }
        let _ = writeln!(
            glue,
            "fn op_values<H: {name}Impl>(rt: &mut swb_js::Runtime, call: &swb_js::NativeCall) -> swb_js::VmResult<swb_js::NativeReturn> {{\n    b::glue::run(rt, call, b::Context::Operation({lit}, \"values\"), super::DOM_EXCEPTION, |rt| {{\n        let this = b::glue::this_platform(rt, call, super::{class})?;\n{conversions}        let steps = b::async_iterable::Steps {{ next: async_next::<H>, ret: async_return::<H> }};\n        let iterator = b::async_iterable::new_iterator::<H>(rt, call.realm(), super::{iterator_class}, this.object, steps)?;\n        <H as {name}Impl>::async_iterator_init(&mut b::Cx::new(rt, call, super::{class}), this, iterator{})?;\n        Ok(swb_js::Value::Object(iterator))\n    }})\n}}\n",
            args.concat()
        );
        let _ = writeln!(
            glue,
            "fn async_next<H: {name}Impl>(rt: &mut swb_js::Runtime, realm: u32, this: b::Platform, iterator: swb_js::Gc<swb_js::Object>) -> b::Result<swb_js::Gc<swb_js::Object>> {{\n    <H as {name}Impl>::async_iterator_next(&mut b::Cx::without_call(rt, realm, super::{class}), this, iterator)\n}}\n"
        );
        let _ = writeln!(
            glue,
            "fn async_return<H: {name}Impl>(rt: &mut swb_js::Runtime, realm: u32, this: b::Platform, iterator: swb_js::Gc<swb_js::Object>, value: swb_js::Value) -> b::Result<swb_js::Gc<swb_js::Object>> {{\n    <H as {name}Impl>::async_iterator_return(&mut b::Cx::without_call(rt, realm, super::{class}), this, iterator, value)\n}}\n"
        );
        let _ = writeln!(
            glue,
            "fn async_iterator_next<H: {name}Impl>(rt: &mut swb_js::Runtime, call: &swb_js::NativeCall) -> swb_js::VmResult<swb_js::NativeReturn> {{\n    b::async_iterable::next::<H>(rt, call, super::{iterator_class})\n}}\n"
        );
        let _ = writeln!(
            glue,
            "fn async_iterator_return<H: {name}Impl>(rt: &mut swb_js::Runtime, call: &swb_js::NativeCall) -> swb_js::VmResult<swb_js::NativeReturn> {{\n    b::async_iterable::return_steps::<H>(rt, call, super::{iterator_class})\n}}\n"
        );
        Ok(())
    }
}

/// The statements of `define` after the operations: the iterator
/// prototype, `values` and `@@asyncIterator` (the same function).
pub(crate) fn async_iterable_definitions(iface: &Iface) -> String {
    if async_iterable(iface).is_none() {
        return String::new();
    }
    format!(
        "    b::async_iterable::iterator_prototype::<H>(rt, realm, super::{}, async_iterator_next::<H>, async_iterator_return::<H>)?;\n    let values = rt.define_method(realm, interface.prototype, \"values\", 0, op_values::<H>, swb_js::Attributes::MEMBER)?;\n    b::async_iterable::define_async_iterator(rt, interface.prototype, values)?;\n",
        async_iterator_constant(&iface.name)
    )
}
