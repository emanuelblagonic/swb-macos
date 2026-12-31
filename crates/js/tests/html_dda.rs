//! Objects with `[[IsHTMLDDA]]` (ECMA-262 Annex B.3.6, ADR 0028
//! "`document.all` notes"): `typeof`, `ToBoolean` and `==` see them as
//! `undefined`, and they have a `[[Call]]`. The host here has two classes
//! with the slot: `Plain` (ordinary internal methods) and `Exotic` (a
//! `[[GetOwnProperty]]` hook that supports the index 0, as `document.all`
//! does). The operators run in a function that runs hot with plain objects
//! first (so that the interpreter's fast paths have seen only those), then
//! gets an object with the slot.

#![allow(clippy::unwrap_used, reason = "the setup of test runtimes")]

mod common;

use swb_js::{
    ClassId, ClassSpec, Gc, HostData, HostHooks, NativeCall, NativeReturn, Object, Property,
    PropertyKey, Runtime, Value, VmResult,
};

use common::{on_big_stack, run_in, runtime};

const PLAIN: ClassId = ClassId::from_index(0);
const EXOTIC: ClassId = ClassId::from_index(1);

/// `[[Call]]`: `null` for no argument or `""`, 70 for the argument 7,
/// `undefined` otherwise.
fn dda_call(rt: &mut Runtime, call: &NativeCall) -> VmResult<NativeReturn> {
    let value = match call.argc() {
        0 => Value::Null,
        _ => match rt.arg(call, 0) {
            Value::String(_) if rt.to_rust_string(rt.arg(call, 0))?.is_empty() => Value::Null,
            Value::Int(7) => Value::Int(70),
            _ => Value::Undefined,
        },
    };
    Ok(NativeReturn::Value(value))
}

/// Index 0 of an `Exotic` object is the number 7.
#[allow(clippy::unnecessary_wraps)] // The signature of hooks.
fn exotic_own(_: &mut Runtime, _: Gc<Object>, key: PropertyKey) -> VmResult<Option<Property>> {
    Ok((key == PropertyKey::Index(0)).then_some(Property::Data {
        value: Value::Int(7),
        writable: false,
        enumerable: true,
        configurable: true,
    }))
}

/// `makeDda(kind)`: a new object of `Plain` (`kind` 0) or `Exotic`.
fn make_dda(rt: &mut Runtime, call: &NativeCall) -> VmResult<NativeReturn> {
    let class = if rt.arg(call, 0) == Value::Int(1) {
        EXOTIC
    } else {
        PLAIN
    };
    let plain = rt.new_plain_object(call.realm())?;
    let proto = rt.prototype_of(plain)?;
    let object = rt.new_host_object_with_proto(call.realm(), proto, class, HostData::Word(1))?;
    Ok(NativeReturn::Value(object.into()))
}

fn setup(stress: bool) -> Runtime {
    let mut rt = runtime(stress);
    let plain = rt
        .define_class(ClassSpec::new("Plain").html_dda(dda_call))
        .unwrap();
    assert_eq!(plain, PLAIN);
    let hooks = HostHooks {
        get_own_property: Some(exotic_own),
        ..HostHooks::default()
    };
    let exotic = rt
        .define_class(ClassSpec::new("Exotic").html_dda(dda_call).hooks(hooks))
        .unwrap();
    assert_eq!(exotic, EXOTIC);
    rt.define_global_function("makeDda", 1, make_dda).unwrap();
    rt
}

/// The text of `body(x)` for a plain object after `hot` calls with plain
/// objects, then for an object of class `kind` (0: `Plain`, 1: `Exotic`),
/// joined by `|`.
fn run(hot: u32, stress: bool, kind: u32, body: &str) -> String {
    let script = format!(
        "function f(x) {{ {body} }}\n\
         for (var i = 0; i < {hot}; i++) f({{}});\n\
         f(makeDda({kind}))"
    );
    on_big_stack(move || run_in(&mut setup(stress), &script))
}

/// A body that returns a text for the object `x`.
const OPERATORS: &str = "
    var t = [];
    t.push(typeof x);
    t.push(!x);
    t.push(!!x);
    t.push(x ? 'T' : 'F');
    t.push(x && 'and');
    t.push(typeof (x || 'or'));
    t.push(x == null);
    t.push(x == undefined);
    t.push(x != null);
    t.push(x === undefined);
    t.push(x === null);
    t.push(typeof (x ?? 'nullish'));
    t.push(typeof x?.y);
    t.push(Boolean(x));
    t.push([x, 0, 1].filter(Boolean).length);
    t.push(typeof typeof x);
    var w = 0; while (x) { w++; break; } t.push(w);
    var u = 0; for (var k = 0; x; k++) { u++; break; } t.push(u);
    var d = 0; do { d++; } while (x && d < 1); t.push(d);
    if (x == null) t.push('if ==');
    if (x != null) t.push('if !=');
    if (x === null || x === void 0) t.push('if ===');
    if (!(void 0 == x)) t.push('if !(==)');
    x == null && t.push('and ==');
    switch (typeof x) { case 'undefined': t.push('sw-undefined'); break; default: t.push('sw-other'); }
    return t.join();
";

/// The results for the object with the slot: `typeof` is `undefined`,
/// `ToBoolean` false (`x && 'and'` is `x`, which `join` shows as
/// `[object Function]`: the object has a `[[Call]]`), `== null` true; `===`
/// and `??` do not see the slot (the object is not nullish, its `typeof`
/// is `undefined`).
const OPERATORS_DDA: &str = "undefined,true,false,F,[object Function],string,true,true,false,false,false,undefined,undefined,false,1,string,0,0,1,if ==,and ==,sw-undefined";

/// The results for a plain object.
const OPERATORS_PLAIN: &str = "object,false,true,T,and,object,false,false,true,false,false,object,undefined,true,2,string,1,1,1,if !=,if !(==),sw-other";

#[test]
fn the_operators_see_undefined() {
    for (hot, stress) in [(0, false), (3000, false), (1000, true)] {
        for kind in [0, 1] {
            let result = run(hot, stress, kind, OPERATORS);
            assert_eq!(
                result,
                format!("=> {OPERATORS_DDA}"),
                "hot {hot}, stress {stress}, kind {kind}"
            );
        }
    }
}

#[test]
fn a_plain_object_is_unchanged_after_the_slot_exists() {
    let result = on_big_stack(|| {
        let script = format!(
            "function f(x) {{ {OPERATORS} }}\n\
             for (var i = 0; i < 3000; i++) f({{}});\n\
             var d = makeDda(0);\n\
             for (var i = 0; i < 3000; i++) f(d);\n\
             f({{}})"
        );
        run_in(&mut setup(false), &script)
    });
    assert_eq!(result, format!("=> {OPERATORS_PLAIN}"));
}

#[test]
fn the_call_works_and_typeof_still_says_undefined() {
    let result = on_big_stack(|| {
        run_in(
            &mut setup(false),
            "var d = makeDda(0), e = makeDda(1); var t = [];
             t.push(d(), d(''), d('x'), d(7), e(''), typeof d);
             t.push(Reflect.apply(d, null, ['']));
             t.push(Function.prototype.call.call(d, null, ''));
             t.push(Function.prototype.apply.call(d, null, [7]));
             t.push(Function.prototype.bind.call(d, null)(''));
             t.push(Reflect.apply(Function.prototype.call, d, [null, '']));
             t.push(typeof new Proxy(d, {}), new Proxy(d, {})(''));
             t.push(Object.prototype.toString.call(d));
             try { new d(); } catch (error) { t.push(error.constructor.name); }
             try { Reflect.construct(d, []); } catch (error) { t.push(error.constructor.name); }
             t.join('|')",
        )
    });
    assert_eq!(
        result,
        "=> |||70||undefined|||70|||function||[object Function]|TypeError|TypeError"
    );
}

#[test]
fn the_builtins_find_the_object_callable() {
    let result = on_big_stack(|| {
        run_in(
            &mut setup(false),
            "var d = makeDda(0);
             [1, 2].forEach(d);
             var mapped = [1, 'a', ''].map(d);
             JSON.stringify({ a: d, b: [d] }) + '|' + mapped.join() + '|' + typeof Object(d)",
        )
    });
    // `Object(d)` is `d`: `typeof` says `undefined`.
    assert_eq!(result, "=> {\"b\":[null]}|,,|undefined");
}

#[test]
fn an_exotic_object_has_the_slot_too() {
    let result = on_big_stack(|| {
        run_in(
            &mut setup(false),
            "function f(x) { return [typeof x, !x, x == null, x === undefined, x[0], 0 in x, x ? 1 : 2].join(); }
             for (var i = 0; i < 2000; i++) f({});
             var e = makeDda(1);
             f(e) + '|' + f({})",
        )
    });
    assert_eq!(
        result,
        "=> undefined,true,true,false,7,true,2|object,false,false,false,,false,1"
    );
}

#[test]
fn a_dynamic_scope_sees_the_slot() {
    let result = on_big_stack(|| {
        run_in(
            &mut setup(false),
            "var d = makeDda(0); var out = [];
             with ({ x: d }) { out.push(typeof x, x ? 1 : 2, x == null); }
             out.push(typeof d, eval('typeof d'), eval('d ? 1 : 2'));
             out.join()",
        )
    });
    assert_eq!(result, "=> undefined,2,true,undefined,undefined,2");
}
