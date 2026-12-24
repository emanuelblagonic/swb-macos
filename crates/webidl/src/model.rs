//! The checked model of a set of IDL files: partial interfaces and
//! dictionaries merged, mixins included, typedefs resolved, names and
//! extended attributes checked, and the interfaces in the order of their
//! class numbers (parents first).

use std::collections::{HashMap, HashSet};

use crate::Error;
use crate::ast::{
    Argument, CallbackFunction, Definition, Dictionary, DictionaryMember, Enum, ExtAttrs, ExtValue,
    Interface, Member, Place, Type, TypeKind,
};
use crate::exposure::{self, Condition, Exposure, GlobalKind};

/// The extended attribute of legacy factory functions (`new Image()`).
pub(crate) const FACTORY: &str = "LegacyFactoryFunction";

/// The extended attributes that the generator knows, per construct, with
/// the ones it ignores on purpose: `[SameObject]` and `[NewObject]` (the hand-written code keeps or makes
/// the object), `[Serializable]` and `[Transferable]` (`structured.rs`
/// clones the built-in types by hand; platform objects are not
/// serialized).
const INTERFACE_ATTRS: &[&str] = &[
    "Exposed",
    "Global",
    "LegacyOverrideBuiltIns",
    "LegacyUnenumerableNamedProperties",
    "SwbEnumerableNamedProperties",
    "SwbPropertyNames",
    "Serializable",
    "Transferable",
    "SecureContext",
    "LegacyWindowAlias",
    "LegacyNoInterfaceObject",
    "SwbLateMembers",
    "SwbNotANode",
    "SwbHtmlDda",
    "LegacyNoInterfaceObject",
    "SwbFeature",
];
/// The extended attributes of every kind of member.
const MEMBER_ATTRS: &[&str] = &["Exposed", "SecureContext", "SwbFeature"];
const ATTRIBUTE_ATTRS: &[&str] = &[
    "CEReactions",
    "SameObject",
    "NewObject",
    "LegacyUnforgeable",
    "Replaceable",
    "PutForwards",
    "Reflect",
    "ReflectSetter",
    "ReflectURL",
    "ReflectNonNegative",
    "ReflectPositive",
    "ReflectPositiveWithFallback",
    "ReflectRange",
    "ReflectDefault",
    "SwbKeywords",
    "SwbMissing",
    "SwbInvalid",
    "SwbCustom",
    "SwbCrossOrigin",
    "SwbCrossOriginSetter",
    "Exposed",
    "SecureContext",
    "SwbFeature",
];
const OPERATION_ATTRS: &[&str] = &[
    "HTMLConstructor",
    "CEReactions",
    "NewObject",
    "LegacyUnforgeable",
    "SwbCustom",
    "SwbCrossOrigin",
    "SwbRejectsOnError",
    "Exposed",
    "SecureContext",
    "SwbFeature",
];
/// `[SwbNullIsInvalid]`: `null` is no value of the dictionary (Chromium's
/// `TypeError` for `attachShadow(null)`, measured; Web IDL converts it to an
/// empty dictionary).
const DICTIONARY_ATTRS: &[&str] = &["SwbNullIsInvalid"];
const TYPE_ATTRS: &[&str] = &[
    "Clamp",
    "EnforceRange",
    "LegacyNullToEmptyString",
    "AllowShared",
    "SwbBuffer",
    "SwbAnyDocument",
];

/// What a name stands for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    Interface,
    Dictionary,
    Enum,
    Callback,
    CallbackInterface,
}

/// An interface (or callback interface) with its partials and mixins
/// merged.
#[derive(Clone, Debug)]
pub(crate) struct Iface {
    pub(crate) name: String,
    pub(crate) parent: Option<String>,
    pub(crate) ext_attrs: ExtAttrs,
    pub(crate) members: Vec<Member>,
    pub(crate) place: Place,
    /// Where the interface is exposed.
    pub(crate) exposure: Exposure,
    /// The global of a `[Global]` interface.
    pub(crate) global: Option<GlobalKind>,
    /// True for the interface object of a callback interface that has
    /// constants (Web IDL §3.7: such an interface has an interface object
    /// with the constants and no prototype): `members` holds the constants
    /// only.
    pub(crate) callback: bool,
}

impl Iface {
    /// The Cargo feature of `[SwbFeature=name]`: the interface exists only
    /// in a build of `swb-web` with that feature.
    pub(crate) fn feature(&self) -> Option<&str> {
        feature_of(&self.ext_attrs)
    }

    /// The Cargo feature of a member that the interface itself does not
    /// have: the member needs its own `#[cfg]`.
    pub(crate) fn member_feature<'a>(&self, attrs: &'a ExtAttrs) -> Option<&'a str> {
        feature_of(attrs).filter(|_| self.feature().is_none())
    }

    /// When a member with the extended attributes `attrs` exists in a realm
    /// that has the interface.
    pub(crate) fn condition(&self, attrs: &ExtAttrs) -> Condition {
        exposure::of_member(self.exposure, attrs)
            .expect("the model has checked the exposure of every member")
    }
}

/// The checked model.
pub(crate) struct Model {
    /// The interfaces in class order.
    pub(crate) interfaces: Vec<Iface>,
    pub(crate) callback_interfaces: Vec<Iface>,
    pub(crate) dictionaries: Vec<Dictionary>,
    pub(crate) enums: Vec<Enum>,
    pub(crate) callbacks: Vec<CallbackFunction>,
    typedefs: HashMap<String, Type>,
    kinds: HashMap<String, Kind>,
}

/// The interface object of a callback interface that has constants (Web IDL §3.7):
/// an interface with the constants only; `None` for one without.
fn constants_interface(callback: &Iface) -> Option<Iface> {
    let constants: Vec<Member> = callback
        .members
        .iter()
        .filter(|m| matches!(m, Member::Const(_)))
        .cloned()
        .collect();
    (!constants.is_empty()).then(|| Iface {
        members: constants,
        callback: true,
        ..callback.clone()
    })
}

fn error<T>(place: &Place, message: impl Into<String>) -> Result<T, Error> {
    Err(Error {
        file: place.file.clone(),
        line: place.line,
        message: message.into(),
    })
}

impl Model {
    /// Builds and checks the model of the definitions of all files.
    pub(crate) fn new(definitions: Vec<Definition>) -> Result<Model, Error> {
        let mut interfaces: Vec<Iface> = Vec::new();
        let mut mixins: Vec<Iface> = Vec::new();
        let mut callback_interfaces = Vec::new();
        let mut dictionaries: Vec<Dictionary> = Vec::new();
        let mut enums = Vec::new();
        let mut callbacks = Vec::new();
        let mut typedefs = HashMap::new();
        let mut typedef_places = Vec::new();
        let mut includes = Vec::new();
        let mut partials = Vec::new();
        let mut partial_dicts = Vec::new();
        let mut kinds: HashMap<String, Kind> = HashMap::new();
        let mut declare = |name: &str, kind: Kind, place: &Place| -> Result<(), Error> {
            if kinds.insert(name.to_owned(), kind).is_some() {
                return error(place, format!("'{name}' is defined twice"));
            }
            Ok(())
        };
        for definition in definitions {
            match definition {
                Definition::Interface(i) if i.partial => partials.push(i),
                Definition::Interface(i) => {
                    let iface = Iface {
                        name: i.name.clone(),
                        parent: i.inherits.clone(),
                        ext_attrs: i.ext_attrs.clone(),
                        members: i.members.clone(),
                        place: i.place.clone(),
                        exposure: exposure::of_interface(&i.ext_attrs)?,
                        global: exposure::of_global(&i.ext_attrs)?,
                        callback: false,
                    };
                    if i.mixin {
                        if mixins.iter().any(|m| m.name == i.name) {
                            return error(&i.place, format!("'{}' is defined twice", i.name));
                        }
                        mixins.push(Iface {
                            members: exposure::inherit(&i)?,
                            ..iface
                        });
                    } else if i.callback {
                        declare(&i.name, Kind::CallbackInterface, &i.place)?;
                        interfaces.extend(constants_interface(&iface));
                        callback_interfaces.push(iface);
                    } else {
                        declare(&i.name, Kind::Interface, &i.place)?;
                        interfaces.push(iface);
                    }
                }
                Definition::Dictionary(d) if d.partial => partial_dicts.push(d),
                Definition::Dictionary(d) => {
                    declare(&d.name, Kind::Dictionary, &d.place)?;
                    dictionaries.push(d);
                }
                Definition::Enum(e) => {
                    declare(&e.name, Kind::Enum, &e.place)?;
                    enums.push(e);
                }
                Definition::Callback(c) => {
                    declare(&c.name, Kind::Callback, &c.place)?;
                    callbacks.push(c);
                }
                Definition::Typedef(t) => {
                    if typedefs.insert(t.name.clone(), t.ty.clone()).is_some() {
                        return error(&t.place, format!("'{}' is defined twice", t.name));
                    }
                    typedef_places.push((t.name, t.place));
                }
                Definition::Includes(i) => includes.push(i),
            }
        }
        merge(&mut interfaces, &mut mixins, partials, includes)?;
        for partial in partial_dicts {
            let Some(target) = dictionaries.iter_mut().find(|d| d.name == partial.name) else {
                return error(
                    &partial.place,
                    format!(
                        "partial dictionary of an unknown dictionary '{}'",
                        partial.name
                    ),
                );
            };
            target.members.extend(partial.members);
        }
        check_cycles(&dictionaries, &typedefs, &typedef_places)?;
        let interfaces = features_last(class_order(interfaces)?);
        let model = Model {
            interfaces,
            callback_interfaces,
            dictionaries,
            enums,
            callbacks,
            typedefs,
            kinds,
        };
        model.check()?;
        Ok(model)
    }
}

/// Fails for a dictionary that inherits from itself and for a typedef
/// that refers to itself, directly or through other typedefs: the
/// generator would follow them without end.
fn check_cycles(
    dictionaries: &[Dictionary],
    typedefs: &HashMap<String, Type>,
    typedef_places: &[(String, Place)],
) -> Result<(), Error> {
    for dict in dictionaries {
        let mut parent = dict.inherits.as_deref();
        // A chain without a cycle has at most one link per dictionary;
        // a cycle that does not pass through `dict` is found from its
        // own members.
        for _ in 0..dictionaries.len() {
            let Some(name) = parent else { break };
            if name == dict.name {
                return error(
                    &dict.place,
                    format!("the inheritance of '{}' has a cycle", dict.name),
                );
            }
            parent = dictionaries
                .iter()
                .find(|d| d.name == name)
                .and_then(|d| d.inherits.as_deref());
        }
    }
    for (name, place) in typedef_places {
        let mut seen = HashSet::new();
        let mut pending: Vec<&Type> = typedefs.get(name).into_iter().collect();
        while let Some(ty) = pending.pop() {
            match &ty.kind {
                TypeKind::Named(other) => {
                    if other == name {
                        return error(place, format!("the typedef '{name}' refers to itself"));
                    }
                    if let Some(inner) = typedefs.get(other)
                        && seen.insert(other.as_str())
                    {
                        pending.push(inner);
                    }
                }
                TypeKind::Sequence(inner)
                | TypeKind::FrozenArray(inner)
                | TypeKind::Promise(inner) => {
                    pending.push(inner);
                }
                TypeKind::Record(key, value) => pending.extend([&**key, &**value]),
                TypeKind::Union(members) => pending.extend(members),
                _ => {}
            }
        }
    }
    Ok(())
}

/// Merges the partial interfaces into their interfaces (or mixins), then
/// the members of the mixins into the interfaces that include them.
fn merge(
    interfaces: &mut [Iface],
    mixins: &mut [Iface],
    partials: Vec<Interface>,
    includes: Vec<crate::ast::Includes>,
) -> Result<(), Error> {
    {
        for partial in partials {
            let target = if partial.mixin {
                mixins.iter_mut().find(|m| m.name == partial.name)
            } else {
                interfaces.iter_mut().find(|i| i.name == partial.name)
            };
            let Some(target) = target else {
                return error(
                    &partial.place,
                    format!(
                        "partial interface of an unknown interface '{}'",
                        partial.name
                    ),
                );
            };
            target.members.extend(exposure::inherit(&partial)?);
        }
        for include in includes {
            let Some(mixin) = mixins.iter().find(|m| m.name == include.mixin) else {
                return error(&include.place, format!("unknown mixin '{}'", include.mixin));
            };
            let members = mixin.members.clone();
            let Some(target) = interfaces.iter_mut().find(|i| i.name == include.target) else {
                return error(
                    &include.place,
                    format!("unknown interface '{}'", include.target),
                );
            };
            target.members.extend(members);
        }
    }
    Ok(())
}

impl Model {
    /// What `name` stands for.
    pub(crate) fn kind(&self, name: &str) -> Option<Kind> {
        self.kinds.get(name).copied()
    }

    /// The interface named `name`.
    pub(crate) fn iface(&self, name: &str) -> Option<&Iface> {
        self.interfaces.iter().find(|i| i.name == name)
    }

    /// The `[Global]` interface of a kind of global.
    pub(crate) fn global(&self, kind: GlobalKind) -> Option<&Iface> {
        self.interfaces.iter().find(|i| i.global == Some(kind))
    }

    /// Whether the interface is a `[Global]` one or an ancestor of one: its
    /// members act on the global object.
    pub(crate) fn is_global_scope(&self, iface: &Iface) -> bool {
        GlobalKind::ALL
            .iter()
            .filter_map(|&kind| self.global(kind))
            .any(|global| self.chain(global).iter().any(|i| i.name == iface.name))
    }

    /// The dictionary named `name`.
    pub(crate) fn dict(&self, name: &str) -> Option<&Dictionary> {
        self.dictionaries.iter().find(|d| d.name == name)
    }

    /// The enumeration named `name`.
    pub(crate) fn enumeration(&self, name: &str) -> Option<&Enum> {
        self.enums.iter().find(|e| e.name == name)
    }

    /// Whether the interface `name` is `Node` or inherits from it (its
    /// wrappers carry a node). An interface with `[SwbNotANode]` (`Attr`)
    /// inherits from `Node` in the prototype chain, but its wrappers carry
    /// no node, and neither do those of the interfaces that inherit from it.
    pub(crate) fn is_node(&self, name: &str) -> bool {
        let mut current = Some(name.to_owned());
        while let Some(name) = current {
            if self
                .iface(&name)
                .is_some_and(|i| i.ext_attrs.has("SwbNotANode"))
            {
                return false;
            }
            if name == "Node" {
                return true;
            }
            current = self.iface(&name).and_then(|i| i.parent.clone());
        }
        false
    }

    /// The members of a dictionary in conversion order: the inherited
    /// dictionaries first, each in lexicographic order of the member
    /// names, with the dictionary that declares each member.
    pub(crate) fn dict_members(&self, name: &str) -> Vec<(String, DictionaryMember)> {
        let mut chain = Vec::new();
        let mut current = self.dict(name);
        while let Some(dict) = current {
            chain.push(dict);
            current = dict.inherits.as_deref().and_then(|p| self.dict(p));
        }
        let mut members = Vec::new();
        for dict in chain.into_iter().rev() {
            let mut own = dict.members.clone();
            own.sort_by(|a, b| a.name.cmp(&b.name));
            members.extend(own.into_iter().map(|m| (dict.name.clone(), m)));
        }
        members
    }

    /// A type with its typedefs replaced (recursively), the nullability
    /// and the extended attributes of the typedef's use kept.
    pub(crate) fn resolve(&self, ty: &Type) -> Type {
        let mut resolved = match &ty.kind {
            TypeKind::Named(name) if self.typedefs.contains_key(name) => {
                let mut inner = self.resolve(&self.typedefs[name]);
                inner.nullable |= ty.nullable;
                inner.ext_attrs.0.extend(ty.ext_attrs.0.iter().cloned());
                return inner;
            }
            _ => ty.clone(),
        };
        resolved.kind = match &ty.kind {
            TypeKind::Sequence(inner) => TypeKind::Sequence(Box::new(self.resolve(inner))),
            TypeKind::FrozenArray(inner) => TypeKind::FrozenArray(Box::new(self.resolve(inner))),
            TypeKind::Promise(inner) => TypeKind::Promise(Box::new(self.resolve(inner))),
            TypeKind::Record(k, v) => {
                TypeKind::Record(Box::new(self.resolve(k)), Box::new(self.resolve(v)))
            }
            TypeKind::Union(members) => {
                TypeKind::Union(members.iter().map(|m| self.resolve(m)).collect())
            }
            other => other.clone(),
        };
        resolved
    }

    // --- Checks ---

    fn check(&self) -> Result<(), Error> {
        for iface in self.interfaces.iter().chain(&self.callback_interfaces) {
            check_attrs(&iface.ext_attrs, INTERFACE_ATTRS, &iface.place, "interface")?;
            for factory in iface.ext_attrs.0.iter().filter(|a| a.name == FACTORY) {
                self.check_args(factory.args.as_deref().unwrap_or_default(), &factory.place)?;
            }
            for member in &iface.members {
                self.check_member(iface, member)?;
            }
        }
        for iface in &self.interfaces {
            self.check_legacy(iface, false)?;
        }
        for (i, iface) in self.interfaces.iter().enumerate() {
            let same = |other: &&Iface| other.global == iface.global;
            if iface.global.is_some()
                && let Some(other) = self.interfaces[..i].iter().find(same)
            {
                return error(
                    &iface.place,
                    format!(
                        "'{}' and '{}' are [Global] interfaces of the same global",
                        other.name, iface.name
                    ),
                );
            }
        }
        for iface in &self.callback_interfaces {
            self.check_legacy(iface, true)?;
        }
        for dict in &self.dictionaries {
            if let Some(parent) = &dict.inherits
                && self.kind(parent) != Some(Kind::Dictionary)
            {
                return error(
                    &dict.place,
                    format!(
                        "'{}' inherits from an unknown dictionary '{parent}'",
                        dict.name
                    ),
                );
            }
            check_attrs(&dict.ext_attrs, DICTIONARY_ATTRS, &dict.place, "dictionary")?;
            for member in &dict.members {
                check_attrs(&member.ext_attrs, &[], &member.place, "dictionary member")?;
                self.check_type(&member.ty, &member.place)?;
            }
        }
        for callback in &self.callbacks {
            check_attrs(&callback.ext_attrs, &[], &callback.place, "callback")?;
            self.check_type(&callback.ret, &callback.place)?;
            self.check_args(&callback.args, &callback.place)?;
        }
        for iface in &self.interfaces {
            self.check_features(iface)?;
        }
        for iface in &self.callback_interfaces {
            if let Some(attr) = iface.ext_attrs.get("SwbFeature") {
                return error(
                    &attr.place,
                    "[SwbFeature] is not generated for a callback interface",
                );
            }
        }
        Ok(())
    }

    /// The rules of `[SwbFeature]` (ADR 0060 section 9): the generated code
    /// of a gated interface or member carries `#[cfg(feature = "name")]`, so
    /// nothing else may depend on it. A gated interface is no global, has no
    /// iterator classes (its class numbers come after all others) and no
    /// interface without the feature inherits from it; a gated member is an
    /// attribute, a constant or a regular operation, with the same feature on
    /// all its overloads.
    fn check_features(&self, iface: &Iface) -> Result<(), Error> {
        check_feature(&iface.ext_attrs)?;
        if let Some(feature) = iface.feature() {
            if iface.global.is_some() {
                return error(
                    &iface.place,
                    "[SwbFeature] is not generated for a [Global] interface",
                );
            }
            if iface
                .members
                .iter()
                .any(|m| matches!(m, Member::Iterable(_) | Member::AsyncIterable(_)))
            {
                return error(
                    &iface.place,
                    "[SwbFeature] is not generated for an interface with an iterable declaration",
                );
            }
            let parent = iface.parent.as_deref().and_then(|p| self.iface(p));
            if let Some(parent_feature) = parent.and_then(Iface::feature)
                && parent_feature != feature
            {
                return error(
                    &iface.place,
                    "an interface and its parent have different [SwbFeature]s",
                );
            }
        } else if let Some(parent) = iface.parent.as_deref().and_then(|p| self.iface(p))
            && parent.feature().is_some()
        {
            return error(
                &iface.place,
                format!(
                    "'{}' has no [SwbFeature] and inherits from an interface that has one",
                    iface.name
                ),
            );
        }
        let mut operations: HashMap<(&str, bool), Option<&str>> = HashMap::new();
        for member in &iface.members {
            let (attrs, place, allowed) = match member {
                Member::Const(c) => (&c.ext_attrs, &c.place, true),
                Member::Attribute(a) => {
                    (&a.ext_attrs, &a.place, !a.ext_attrs.has("SwbCrossOrigin"))
                }
                Member::Operation(op) => (
                    &op.ext_attrs,
                    &op.place,
                    op.special.is_none()
                        && op.name.is_some()
                        && !op.ext_attrs.has("SwbCrossOrigin"),
                ),
                Member::Constructor(op) => (&op.ext_attrs, &op.place, false),
                Member::Stringifier(attrs, place) => (attrs, place, false),
                Member::Iterable(_) | Member::AsyncIterable(_) => continue,
            };
            check_feature(attrs)?;
            let Some(feature) = feature_of(attrs) else {
                if let Member::Operation(op) = member
                    && let Some(name) = op.name.as_deref()
                    && operations
                        .insert((name, op.is_static), None)
                        .is_some_and(|f| f.is_some())
                {
                    return error(
                        place,
                        "the overloads of an operation have different [SwbFeature]s",
                    );
                }
                continue;
            };
            if iface.feature().is_some_and(|own| own != feature) {
                return error(
                    place,
                    "a member and its interface have different [SwbFeature]s",
                );
            }
            if !allowed {
                return error(
                    place,
                    "[SwbFeature] on a member is generated only for attributes, constants and regular operations without [SwbCrossOrigin]",
                );
            }
            if let Member::Operation(op) = member
                && let Some(name) = op.name.as_deref()
                && operations
                    .insert((name, op.is_static), Some(feature))
                    .is_some_and(|f| f != Some(feature))
            {
                return error(
                    place,
                    "the overloads of an operation have different [SwbFeature]s",
                );
            }
        }
        Ok(())
    }

    fn check_member(&self, iface: &Iface, member: &Member) -> Result<(), Error> {
        match member {
            Member::Const(c) => {
                check_attrs(&c.ext_attrs, MEMBER_ATTRS, &c.place, "constant")?;
                exposure::of_member(iface.exposure, &c.ext_attrs)?;
                self.check_type(&c.ty, &c.place)
            }
            Member::Attribute(a) => {
                check_attrs(&a.ext_attrs, ATTRIBUTE_ATTRS, &a.place, "attribute")?;
                exposure::of_member(iface.exposure, &a.ext_attrs)?;
                if a.is_static && !a.readonly {
                    return error(&a.place, "only readonly static attributes are generated");
                }
                self.check_type(&a.ty, &a.place)
            }
            Member::Operation(op) | Member::Constructor(op) => {
                check_attrs(&op.ext_attrs, OPERATION_ATTRS, &op.place, "operation")?;
                exposure::of_member(iface.exposure, &op.ext_attrs)?;
                if matches!(member, Member::Constructor(_)) || op.special.is_some() {
                    exposure::check_unconditional(iface.exposure, op)?;
                }
                if iface.ext_attrs.has("Global") && op.is_static {
                    return error(
                        &op.place,
                        "static operations of a [Global] interface are not generated",
                    );
                }
                self.check_type(&op.ret, &op.place)?;
                self.check_args(&op.args, &op.place)
            }
            Member::Stringifier(attrs, place) => {
                check_attrs(attrs, MEMBER_ATTRS, place, "stringifier")?;
                exposure::of_member(iface.exposure, attrs).map(drop)
            }
            // `legacy.rs` checks iterable declarations.
            Member::Iterable(_) => Ok(()),
            Member::AsyncIterable(it) => {
                if it.key.is_some() {
                    return error(
                        &it.place,
                        "pair asynchronously iterable declarations are not generated",
                    );
                }
                if it.args.iter().any(|a| !a.optional || a.variadic) {
                    return error(
                        &it.place,
                        "the arguments of an asynchronously iterable declaration must be optional",
                    );
                }
                if iface.members.iter().any(|m| match m {
                    Member::Operation(op) => op.name.as_deref() == Some("values"),
                    Member::Iterable(_) => true,
                    _ => false,
                }) || self.declares_indexed_getter(iface)
                {
                    return error(
                        &it.place,
                        "an asynchronously iterable interface cannot have a member named 'values', an iterable declaration or an indexed property getter",
                    );
                }
                self.check_type(&it.value, &it.place)?;
                self.check_args(&it.args, &it.place)
            }
        }
    }

    fn check_args(&self, args: &[Argument], place: &Place) -> Result<(), Error> {
        let mut optional = false;
        for (i, arg) in args.iter().enumerate() {
            check_attrs(&arg.ext_attrs, TYPE_ATTRS, place, "argument")?;
            self.check_type(&arg.ty, place)?;
            if arg.variadic && i + 1 != args.len() {
                return error(
                    place,
                    format!("the variadic argument '{}' is not the last", arg.name),
                );
            }
            if optional && !arg.optional && !arg.variadic {
                return error(
                    place,
                    format!("the argument '{}' follows an optional argument", arg.name),
                );
            }
            optional |= arg.optional;
        }
        Ok(())
    }

    pub(crate) fn check_type(&self, ty: &Type, place: &Place) -> Result<(), Error> {
        check_attrs(&ty.ext_attrs, TYPE_ATTRS, place, "type")?;
        match &ty.kind {
            TypeKind::Named(name) => {
                if !self.kinds.contains_key(name) && !self.typedefs.contains_key(name) {
                    return error(place, format!("unknown type '{name}'"));
                }
                Ok(())
            }
            TypeKind::BigInt | TypeKind::Symbol => error(
                place,
                "the types bigint and symbol are not in the WebIDL subset of swb",
            ),
            TypeKind::Sequence(inner) | TypeKind::FrozenArray(inner) | TypeKind::Promise(inner) => {
                self.check_type(inner, place)
            }
            TypeKind::Record(key, value) => {
                if !matches!(
                    key.kind,
                    TypeKind::DomString | TypeKind::UsvString | TypeKind::ByteString
                ) {
                    return error(place, "the key type of a record must be a string type");
                }
                self.check_type(value, place)
            }
            TypeKind::Union(members) => {
                for member in members {
                    self.check_type(member, place)?;
                }
                Ok(())
            }
            _ => Ok(()),
        }
    }
}

/// The Cargo feature of `[SwbFeature=name]` in `attrs`.
pub(crate) fn feature_of(attrs: &ExtAttrs) -> Option<&str> {
    match &attrs.get("SwbFeature")?.value {
        ExtValue::Ident(name) => Some(name),
        _ => None,
    }
}

/// The `#[cfg]` line of a feature, indented by `indent`, or nothing.
pub(crate) fn cfg_line(feature: Option<&str>, indent: &str) -> String {
    feature.map_or_else(String::new, |f| {
        format!("{indent}#[cfg(feature = \"{f}\")]\n")
    })
}

/// Fails for a `[SwbFeature]` that has no feature name.
fn check_feature(attrs: &ExtAttrs) -> Result<(), Error> {
    let Some(attr) = attrs.get("SwbFeature") else {
        return Ok(());
    };
    let named = matches!(&attr.value, ExtValue::Ident(name)
        if !name.is_empty() && name.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-'));
    if named {
        Ok(())
    } else {
        error(
            &attr.place,
            "[SwbFeature] needs the name of a Cargo feature: [SwbFeature=name]",
        )
    }
}

/// Fails for an extended attribute that is not in `allowed`.
fn check_attrs(attrs: &ExtAttrs, allowed: &[&str], place: &Place, what: &str) -> Result<(), Error> {
    for attr in &attrs.0 {
        if attr.name == FACTORY && what == "interface" {
            // Web IDL §3.3.3: `[LegacyFactoryFunction=Name(arguments)]`.
            if !matches!(attr.value, ExtValue::Ident(_)) || attr.args.is_none() {
                return error(
                    &attr.place,
                    "[LegacyFactoryFunction] needs a name and arguments: [LegacyFactoryFunction=Name(args)]",
                );
            }
            continue;
        }
        if !allowed.contains(&attr.name.as_str()) {
            return error(
                &attr.place,
                format!(
                    "the extended attribute [{}] is not supported on a {what}",
                    attr.name
                ),
            );
        }
    }
    let _ = place;
    Ok(())
}

/// Moves the interfaces with `[SwbFeature]` after all others (in their
/// order): their class numbers then follow every other class, so that a
/// build without the feature registers the same numbers for the rest.
fn features_last(interfaces: Vec<Iface>) -> Vec<Iface> {
    let (plain, gated): (Vec<Iface>, Vec<Iface>) =
        interfaces.into_iter().partition(|i| i.feature().is_none());
    plain.into_iter().chain(gated).collect()
}

/// Orders the interfaces so that each parent comes before its children,
/// otherwise in definition order.
fn class_order(interfaces: Vec<Iface>) -> Result<Vec<Iface>, Error> {
    let mut ordered: Vec<Iface> = Vec::with_capacity(interfaces.len());
    let mut pending = interfaces;
    while !pending.is_empty() {
        let before = pending.len();
        let mut rest = Vec::new();
        for iface in pending {
            let ready = match &iface.parent {
                None => true,
                Some(parent) => ordered.iter().any(|i| &i.name == parent),
            };
            if ready {
                ordered.push(iface);
            } else {
                rest.push(iface);
            }
        }
        if rest.len() == before {
            let iface = &rest[0];
            let parent = iface.parent.clone().unwrap_or_default();
            let known = rest.iter().any(|i| i.name == parent);
            let message = if known {
                format!("the inheritance of '{}' has a cycle", iface.name)
            } else {
                format!(
                    "'{}' inherits from an unknown interface '{parent}'",
                    iface.name
                )
            };
            return error(&iface.place, message);
        }
        pending = rest;
    }
    Ok(ordered)
}
