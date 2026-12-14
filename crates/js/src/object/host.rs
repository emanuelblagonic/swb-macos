//! The slot of a host object (ADR 0026 section 12, ADR 0028 sections 4
//! and 6): the class of the object, its realm and its host data, a word or
//! a handle of generic data, in 12 bytes, so that [`ObjectKind`] stays at
//! 16 bytes.
//!
//! A host object of a class without hooks is [`ObjectKind::Host`]: its
//! internal methods are the ordinary ones, and the inline caches treat it
//! as an ordinary object (wrappers of DOM nodes, the global object). A
//! host object of a class with hooks is [`ObjectKind::HostExotic`]: the
//! runtime dispatches its internal methods to the hooks (`host/hooks.rs`),
//! the heap's walks return `Generic` at it, as at a proxy, and the caches
//! never store it.
//!
//! The realm is Web IDL's "relevant realm" of the object: a host finds the
//! document of a platform object with it (ADR 0031 section 5).

use crate::error::{Error, Result};
use crate::heap::{Gc, Generic, Heap};
use crate::object::{Object, ObjectKind};

/// The bit of [`HostSlot::tag`] that marks the data as generic data.
const GENERIC_BIT: u32 = 1 << 31;

/// The lowest bits of [`HostSlot::tag`]: the class number (the registry has
/// at most 2^19 classes, `host/mod.rs`; the browser has about 600).
const CLASS_BITS: u32 = 19;

/// The mask of the class number in [`HostSlot::tag`].
const CLASS_MASK: u32 = (1 << CLASS_BITS) - 1;

/// The bit of [`HostSlot::tag`] above the class that marks the object as
/// having the `[[IsHTMLDDA]]` internal slot (ECMA-262 Annex B.3.6, ADR 0028
/// "`document.all` notes"): the class's `html_dda` flag, copied at creation.
const DDA_BIT: u32 = 1 << CLASS_BITS;

/// The position of the realm in [`HostSlot::tag`]: above the class and
/// [`DDA_BIT`].
const REALM_SHIFT: u32 = CLASS_BITS + 1;

/// The mask of the realm in [`HostSlot::tag`], after the shift by
/// [`REALM_SHIFT`].
const REALM_MASK: u32 = (1 << 11) - 1;

/// The most realms with host objects in a runtime (the bits of
/// [`HostSlot::tag`] between [`DDA_BIT`] and [`GENERIC_BIT`]). The browser's
/// budget is 256 realms (ADR 0031 section 11).
pub(crate) const MAX_HOST_REALMS: u32 = 1 << 11;

/// The host data of a host object.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HostData {
    /// A plain number that the host chooses (a `NodeId`); nothing to
    /// trace.
    Word(u64),
    /// Generic data that the collector traces with the object
    /// ([`crate::GenericData`]) and drops with it.
    Generic(Gc<Generic>),
}

/// The class, the realm and the host data of a host object (the payload of
/// [`ObjectKind::Host`] and [`ObjectKind::HostExotic`]; the runtime's
/// `host_object` reads it).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HostSlot {
    /// The class number, the realm above it, [`DDA_BIT`] and
    /// [`GENERIC_BIT`] for generic data.
    tag: u32,
    /// The word, or the index and the generation of the generic data.
    data: [u32; 2],
}

impl HostSlot {
    /// The slot of an object of class `class` (below 2^19) in `realm`
    /// (below 2^11) with `data`.
    pub(crate) fn new(class: u32, realm: u32, data: HostData) -> Result<HostSlot> {
        if class > CLASS_MASK {
            return Err(Error::invariant("a host class number of 2^19 or more"));
        }
        if realm >= MAX_HOST_REALMS {
            return Err(Error::invariant("a host object in a realm of 2^11 or more"));
        }
        let tag = class | (realm << REALM_SHIFT);
        Ok(match data {
            HostData::Word(word) => HostSlot {
                tag,
                data: [word as u32, (word >> 32) as u32],
            },
            HostData::Generic(generic) => HostSlot {
                tag: tag | GENERIC_BIT,
                data: [generic.index(), generic.generation()],
            },
        })
    }

    /// The slot with the word `word`, if its data is a word.
    pub(crate) fn with_word(self, word: u64) -> Option<HostSlot> {
        (self.tag & GENERIC_BIT == 0).then_some(HostSlot {
            tag: self.tag,
            data: [word as u32, (word >> 32) as u32],
        })
    }

    /// The class number.
    #[inline]
    pub(crate) fn class(self) -> u32 {
        self.tag & CLASS_MASK
    }

    /// The realm of the object.
    #[inline]
    pub(crate) fn realm(self) -> u32 {
        (self.tag >> REALM_SHIFT) & REALM_MASK
    }

    /// The slot with `[[IsHTMLDDA]]`.
    pub(crate) fn with_html_dda(self) -> HostSlot {
        HostSlot {
            tag: self.tag | DDA_BIT,
            data: self.data,
        }
    }

    /// Whether the object has the `[[IsHTMLDDA]]` internal slot.
    #[inline]
    pub(crate) fn is_html_dda(self) -> bool {
        self.tag & DDA_BIT != 0
    }

    /// The host data.
    pub(crate) fn data(self) -> HostData {
        let [low, high] = self.data;
        if self.tag & GENERIC_BIT == 0 {
            HostData::Word(u64::from(low) | (u64::from(high) << 32))
        } else {
            HostData::Generic(Gc::new(low, high))
        }
    }

    /// The generic data, if the data is generic (for the collector).
    pub(crate) fn generic(self) -> Option<Gc<Generic>> {
        match self.data() {
            HostData::Generic(generic) => Some(generic),
            HostData::Word(_) => None,
        }
    }
}

impl Heap {
    /// A new host object with the class number `class` and generic data,
    /// whose internal methods are the ordinary ones. (For tests of the
    /// heap; the runtime makes host objects of registered classes with
    /// `Runtime::new_host_object`.)
    pub fn new_host_object(
        &mut self,
        proto: Option<Gc<Object>>,
        class: u32,
        data: Gc<Generic>,
    ) -> Result<Gc<Object>> {
        let slot = HostSlot::new(class, 0, HostData::Generic(data))?;
        self.new_host_object_with_slot(proto, slot, false)
    }

    /// A new host object with `slot`; `exotic` for a class with hooks.
    pub(crate) fn new_host_object_with_slot(
        &mut self,
        proto: Option<Gc<Object>>,
        slot: HostSlot,
        exotic: bool,
    ) -> Result<Gc<Object>> {
        if let Some(generic) = slot.generic() {
            self.generic_check(generic)?;
        }
        let kind = if exotic {
            ObjectKind::HostExotic(slot)
        } else {
            ObjectKind::Host(slot)
        };
        self.html_dda |= slot.is_html_dda();
        self.new_object_with_kind(proto, kind)
    }

    /// Whether `object` has `[[IsHTMLDDA]]` (Annex B.3.6). One test of the
    /// heap's flag first: a heap without such an object never looks at the
    /// kind.
    #[inline]
    pub(crate) fn is_html_dda(&self, object: Gc<Object>) -> bool {
        self.html_dda
            && matches!(
                self.object(object).map(|o| &o.kind),
                Ok(ObjectKind::Host(slot) | ObjectKind::HostExotic(slot)) if slot.is_html_dda()
            )
    }

    /// Replaces the word of a host object whose data is a word.
    pub(crate) fn set_host_word(&mut self, object: Gc<Object>, word: u64) -> Result<()> {
        match &mut self.object_mut(object)?.kind {
            ObjectKind::Host(slot) | ObjectKind::HostExotic(slot) => {
                if let Some(new) = slot.with_word(word) {
                    *slot = new;
                }
                Ok(())
            }
            _ => Err(Error::invariant(
                "a word of an object that is no host object",
            )),
        }
    }

    /// The host slot of an object, if it is a host object or a `WindowProxy`
    /// with a target, which stands for its target here (the brand checks of
    /// Web IDL unwrap it, ADR 0031 section 5).
    #[allow(
        clippy::inline_always,
        reason = "a brand check of each native: measured, ADR 0031 section 5"
    )]
    #[inline(always)]
    pub(crate) fn host_slot(&self, object: Gc<Object>) -> Result<Option<HostSlot>> {
        Ok(match self.object(object)?.kind {
            ObjectKind::Host(slot) | ObjectKind::HostExotic(slot) => Some(slot),
            ObjectKind::WindowProxy(proxy) => match proxy.target() {
                Some(target) => match self.object(target)?.kind {
                    ObjectKind::Host(slot) | ObjectKind::HostExotic(slot) => Some(slot),
                    _ => None,
                },
                None => None,
            },
            _ => None,
        })
    }

    /// Whether the internal methods of `object` need the runtime because
    /// they can run script code: a proxy, a `WindowProxy`, or a host object
    /// whose class has hooks. Such an object takes the generic paths of the
    /// runtime.
    #[inline]
    pub(crate) fn needs_runtime(&self, object: Gc<Object>) -> Result<bool> {
        Ok(matches!(
            self.object(object)?.kind,
            ObjectKind::Proxy(_)
                | ObjectKind::WindowProxy(_)
                | ObjectKind::HostExotic(_)
                | ObjectKind::ModuleNamespace(_)
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_slot_keeps_its_class_and_data() {
        let word = HostSlot::new(7, 3, HostData::Word(u64::MAX - 5)).unwrap();
        assert_eq!(word.class(), 7);
        assert_eq!(word.realm(), 3);
        assert_eq!(word.data(), HostData::Word(u64::MAX - 5));
        assert_eq!(word.generic(), None);
        let handle = Gc::new(12, 34);
        let generic = HostSlot::new(9, 2047, HostData::Generic(handle)).unwrap();
        assert_eq!(generic.class(), 9);
        assert_eq!(generic.realm(), 2047);
        assert_eq!(generic.data(), HostData::Generic(handle));
        assert_eq!(generic.generic(), Some(handle));
        assert!(!generic.is_html_dda());
        let dda = generic.with_html_dda();
        assert!(dda.is_html_dda());
        assert_eq!((dda.class(), dda.realm()), (9, 2047));
        assert_eq!(dda.data(), HostData::Generic(handle));
        assert!(HostSlot::new(CLASS_MASK + 1, 0, HostData::Word(0)).is_err());
        assert!(HostSlot::new(0, MAX_HOST_REALMS, HostData::Word(0)).is_err());
        assert_eq!(size_of::<HostSlot>(), 12);
        assert_eq!(size_of::<ObjectKind>(), 16);
    }
}
