//! The exposure of interfaces and members (Web IDL `[Exposed]`,
//! `[SecureContext]` and `[Global]`, <https://webidl.spec.whatwg.org/#Exposed>,
//! ADR 0057 section 3): in which realms an interface object, a member or a
//! constant exists.
//!
//! swb has two kinds of global, `Window` and `DedicatedWorkerGlobalScope`.
//! The other global names of the standards ([`GLOBAL_NAMES`]) are known and
//! stand for nothing here; a name that no standard has is an error.

use crate::Error;
use crate::ast::{ExtAttr, ExtAttrs, ExtValue, Interface, Member, Operation, Place};

/// The kinds of global that swb has.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum GlobalKind {
    Window,
    DedicatedWorker,
}

impl GlobalKind {
    pub(crate) const ALL: [GlobalKind; 2] = [GlobalKind::Window, GlobalKind::DedicatedWorker];

    /// The name of the variant of `bindings::GlobalKind`.
    pub(crate) fn variant(self) -> &'static str {
        match self {
            GlobalKind::Window => "Window",
            GlobalKind::DedicatedWorker => "DedicatedWorker",
        }
    }
}

/// The global names of the standards, with the kind of global of swb that
/// has the name (`Worker` is a name of every worker global).
const GLOBAL_NAMES: &[(&str, Option<GlobalKind>)] = &[
    ("Window", Some(GlobalKind::Window)),
    ("Worker", Some(GlobalKind::DedicatedWorker)),
    ("DedicatedWorker", Some(GlobalKind::DedicatedWorker)),
    ("SharedWorker", None),
    ("ServiceWorker", None),
    ("Worklet", None),
    ("AudioWorklet", None),
    ("PaintWorklet", None),
    ("LayoutWorklet", None),
    ("AnimationWorklet", None),
    ("ShadowRealm", None),
];

/// The realms in which something exists: the kinds of global, and with
/// `secure` only those that are a secure context.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Exposure {
    pub(crate) window: bool,
    pub(crate) worker: bool,
    pub(crate) secure: bool,
}

impl Exposure {
    const NOWHERE: Exposure = Exposure {
        window: false,
        worker: false,
        secure: false,
    };
    const WINDOW: Exposure = Exposure {
        window: true,
        worker: false,
        secure: false,
    };
    const EVERYWHERE: Exposure = Exposure {
        window: true,
        worker: true,
        secure: false,
    };

    /// Whether a kind of global of swb has it.
    pub(crate) fn somewhere(self) -> bool {
        self.window || self.worker
    }

    /// The exposure of the properties that only a `Window` gets
    /// (`[LegacyWindowAlias]`).
    pub(crate) fn window_only(self) -> Exposure {
        Exposure {
            worker: false,
            ..self
        }
    }

    /// The expression of the value in the generated code
    /// (`bindings::Exposure`).
    pub(crate) fn rust(self) -> String {
        let globals = match (self.window, self.worker) {
            (true, false) => "WINDOW",
            (false, true) => "WORKER",
            _ => "EVERYWHERE",
        };
        let secure = if self.secure {
            ".in_secure_context()"
        } else {
            ""
        };
        format!("b::Exposure::{globals}{secure}")
    }
}

/// The realms of an interface in which one of its members exists.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Condition {
    /// In each of them.
    Always,
    /// In those that the exposure names.
    In(Exposure),
    /// In none: nothing is generated.
    Never,
}

fn error<T>(place: &Place, message: impl Into<String>) -> Result<T, Error> {
    Err(Error {
        file: place.file.clone(),
        line: place.line,
        message: message.into(),
    })
}

/// The names of a global in the value of `attr` (`Window`, `(Window,
/// Worker)`), with their kinds.
fn global_names(attr: &ExtAttr) -> Result<Vec<Option<GlobalKind>>, Error> {
    let values = match &attr.value {
        ExtValue::List(values) => values.as_slice(),
        one => std::slice::from_ref(one),
    };
    values
        .iter()
        .map(|value| match value {
            ExtValue::Ident(name) => GLOBAL_NAMES
                .iter()
                .find(|(known, _)| known == name)
                .map(|&(_, kind)| kind)
                .map_or_else(
                    || {
                        error(
                            &attr.place,
                            format!("[{}] names the unknown global '{name}'", attr.name),
                        )
                    },
                    Ok,
                ),
            _ => error(
                &attr.place,
                format!(
                    "[{}] needs the name of a global or a list of names",
                    attr.name
                ),
            ),
        })
        .collect()
}

/// The exposure that the extended attributes of one construct give: `None`
/// for the part that they do not name.
fn own_exposure(attrs: &ExtAttrs) -> Result<(Option<Exposure>, bool), Error> {
    let globals = match attrs.get("Exposed") {
        None => None,
        Some(attr) if attr.value == ExtValue::Ident("*".to_owned()) => Some(Exposure::EVERYWHERE),
        Some(attr) => {
            let mut exposure = Exposure::NOWHERE;
            for kind in global_names(attr)?.into_iter().flatten() {
                match kind {
                    GlobalKind::Window => exposure.window = true,
                    GlobalKind::DedicatedWorker => exposure.worker = true,
                }
            }
            Some(exposure)
        }
    };
    let secure = match attrs.get("SecureContext") {
        None => false,
        Some(attr) if attr.value == ExtValue::None && attr.args.is_none() => true,
        Some(attr) => return error(&attr.place, "[SecureContext] takes no value"),
    };
    Ok((globals, secure))
}

/// The exposure of an interface. Web IDL wants `[Exposed]` on each one; one
/// without it is exposed in `Window`. An interface with
/// `[LegacyNoInterfaceObject]` (the WebGL extension objects; the attribute
/// is no longer in Web IDL, and the WebGL extension registry still uses
/// it) is exposed nowhere: no global has its interface object, and its
/// objects have its prototype with its members.
pub(crate) fn of_interface(attrs: &ExtAttrs) -> Result<Exposure, Error> {
    let (globals, secure) = own_exposure(attrs)?;
    if attrs.has("LegacyNoInterfaceObject") {
        return Ok(Exposure {
            secure,
            ..Exposure::NOWHERE
        });
    }
    Ok(Exposure {
        secure,
        ..globals.unwrap_or(Exposure::WINDOW)
    })
}

/// When a member with the extended attributes `attrs` exists in a realm in
/// which its interface has the exposure `interface`.
pub(crate) fn of_member(interface: Exposure, attrs: &ExtAttrs) -> Result<Condition, Error> {
    let (globals, secure) = own_exposure(attrs)?;
    let own = globals.unwrap_or(Exposure::EVERYWHERE);
    let window = interface.window && own.window;
    let worker = interface.worker && own.worker;
    // An interface that no global of swb has keeps its members: nothing
    // makes its interface object.
    if interface.somewhere() && !window && !worker {
        return Ok(Condition::Never);
    }
    let everywhere =
        !interface.somewhere() || (window == interface.window && worker == interface.worker);
    let needs_secure = secure && !interface.secure;
    Ok(if everywhere && !needs_secure {
        Condition::Always
    } else {
        Condition::In(Exposure {
            secure: needs_secure,
            ..if everywhere {
                Exposure::EVERYWHERE
            } else {
                own
            }
        })
    })
}

/// The kind of global of a `[Global]` interface, `None` for an interface
/// without the attribute.
pub(crate) fn of_global(attrs: &ExtAttrs) -> Result<Option<GlobalKind>, Error> {
    let Some(attr) = attrs.get("Global") else {
        return Ok(None);
    };
    match global_names(attr)?.into_iter().flatten().next() {
        Some(kind) => Ok(Some(kind)),
        None => error(&attr.place, "swb has no such global object"),
    }
}

/// Gives `[Exposed]`, `[SecureContext]` and `[SwbFeature]` of a partial
/// interface, a mixin or a partial mixin to its members (Web IDL "exposure set" of a member: its own
/// `[Exposed]` comes first, then the one of the construct that declares it).
pub(crate) fn inherit(from: &Interface) -> Result<Vec<Member>, Error> {
    for attr in &from.ext_attrs.0 {
        if !matches!(
            attr.name.as_str(),
            "Exposed" | "SecureContext" | "SwbFeature"
        ) {
            let what = if from.mixin {
                "mixin"
            } else {
                "partial interface"
            };
            return error(
                &attr.place,
                format!(
                    "the extended attribute [{}] is not supported on a {what}",
                    attr.name
                ),
            );
        }
    }
    let mut members = from.members.clone();
    for attr in &from.ext_attrs.0 {
        for member in &mut members {
            let attrs = match member {
                Member::Const(c) => &mut c.ext_attrs,
                Member::Attribute(a) => &mut a.ext_attrs,
                Member::Operation(op) | Member::Constructor(op) => &mut op.ext_attrs,
                Member::Stringifier(attrs, _) => attrs,
                Member::Iterable(_) | Member::AsyncIterable(_) => {
                    return error(
                        &attr.place,
                        format!(
                            "[{}] is not generated for an iterable declaration",
                            attr.name
                        ),
                    );
                }
            };
            if !attrs.has(&attr.name) {
                attrs.0.push(attr.clone());
            }
        }
    }
    Ok(members)
}

/// Fails if the constructor or special operation `op` has a condition: the
/// glue has none for them.
pub(crate) fn check_unconditional(interface: Exposure, op: &Operation) -> Result<(), Error> {
    if of_member(interface, &op.ext_attrs)? == Condition::Always {
        return Ok(());
    }
    error(
        &op.place,
        "[Exposed] and [SecureContext] are not generated for constructors and special operations",
    )
}
