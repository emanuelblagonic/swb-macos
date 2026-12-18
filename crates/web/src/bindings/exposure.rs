//! Which interfaces and members a realm has (Web IDL `[Exposed]` and
//! `[SecureContext]`, <https://webidl.spec.whatwg.org/#Exposed>; ADR 0057
//! section 3): the traits of a realm, and the exposure that the generated
//! code gives to each name.

/// The kind of global object of a realm.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GlobalKind {
    /// A `Window`.
    Window,
    /// A `DedicatedWorkerGlobalScope`.
    DedicatedWorker,
}

/// What decides about the names that a realm has.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RealmTraits {
    /// Its global object.
    pub global: GlobalKind,
    /// Whether its settings object is a secure context
    /// (<https://w3c.github.io/webappsec-secure-contexts/#settings-object>; the
    /// value of `isSecureContext`, and what `[SecureContext]` names need).
    pub secure: bool,
}

impl RealmTraits {
    /// The traits of a window.
    pub const WINDOW: RealmTraits = RealmTraits {
        global: GlobalKind::Window,
        secure: true,
    };
    /// The traits of a dedicated worker.
    pub const DEDICATED_WORKER: RealmTraits = RealmTraits {
        global: GlobalKind::DedicatedWorker,
        secure: true,
    };

    /// The same traits with `secure` as the secure context flag.
    #[must_use]
    pub const fn with_secure(self, secure: bool) -> RealmTraits {
        RealmTraits { secure, ..self }
    }

    /// Whether the realm has what has the exposure `exposure`.
    #[inline]
    pub const fn allows(self, exposure: Exposure) -> bool {
        let global = match self.global {
            GlobalKind::Window => exposure.window,
            GlobalKind::DedicatedWorker => exposure.worker,
        };
        global && (self.secure || !exposure.secure)
    }
}

/// The realms in which an interface object or a member exists.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Exposure {
    window: bool,
    worker: bool,
    secure: bool,
}

impl Exposure {
    /// `[Exposed=Window]`.
    pub const WINDOW: Exposure = Exposure {
        window: true,
        worker: false,
        secure: false,
    };
    /// `[Exposed=DedicatedWorker]`.
    pub const WORKER: Exposure = Exposure {
        window: false,
        worker: true,
        secure: false,
    };
    /// `[Exposed=(Window,Worker)]`, `[Exposed=*]`.
    pub const EVERYWHERE: Exposure = Exposure {
        window: true,
        worker: true,
        secure: false,
    };

    /// The exposure with `[SecureContext]`.
    #[must_use]
    pub const fn in_secure_context(self) -> Exposure {
        Exposure {
            secure: true,
            ..self
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_realm_has_what_its_global_and_its_context_allow() {
        let (window, worker) = (RealmTraits::WINDOW, RealmTraits::DEDICATED_WORKER);
        for (exposure, expected) in [
            (Exposure::WINDOW, (true, false)),
            (Exposure::WORKER, (false, true)),
            (Exposure::EVERYWHERE, (true, true)),
        ] {
            assert_eq!((window.allows(exposure), worker.allows(exposure)), expected);
            let secure = exposure.in_secure_context();
            assert_eq!((window.allows(secure), worker.allows(secure)), expected);
            let insecure = RealmTraits {
                secure: false,
                ..window
            };
            assert!(!insecure.allows(secure));
            assert_eq!(insecure.allows(exposure), expected.0);
        }
    }
}
