//! References as slot values.
//!
//! A reference is a 64-bit word: a tag in the upper 4 bits, and null is 0.
//! So the collector can find the references in the value stack, whose slots
//! have no types: a number that looks like a reference only keeps a thing
//! alive longer.

use crate::code::NULL;

const TAG_SHIFT: u32 = 60;
const TAG_FUNCTION: u64 = 0x9;
const TAG_HOST: u64 = 0xA;
const TAG_EXTERN: u64 = 0xB;
const TAG_EXCEPTION: u64 = 0xC;

/// A reference that is not null.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Reference {
    /// The function `index` that the module of `instance` defines.
    Function {
        /// The number of the instance.
        instance: u32,
        /// The index of the function in the module.
        index: u32,
    },
    /// A function of the host.
    HostFunction(u32),
    /// A value of the host, by its number in the host's list.
    Extern(u32),
    /// An exception.
    Exception(u32),
}

impl Reference {
    /// The reference that a slot holds; `None` for null (and for a word that
    /// is no reference).
    pub fn from_slot(slot: u64) -> Option<Reference> {
        let low = slot as u32;
        let high = (slot >> 32) as u32 & 0x0FFF_FFFF;
        match slot >> TAG_SHIFT {
            TAG_FUNCTION => Some(Reference::Function {
                instance: high,
                index: low,
            }),
            TAG_HOST if high == 0 => Some(Reference::HostFunction(low)),
            TAG_EXTERN if high == 0 => Some(Reference::Extern(low)),
            TAG_EXCEPTION if high == 0 => Some(Reference::Exception(low)),
            _ => None,
        }
    }

    /// The word for a slot.
    pub fn slot(self) -> u64 {
        match self {
            Reference::Function { instance, index } => {
                TAG_FUNCTION << TAG_SHIFT
                    | u64::from(instance & 0x0FFF_FFFF) << 32
                    | u64::from(index)
            }
            Reference::HostFunction(index) => TAG_HOST << TAG_SHIFT | u64::from(index),
            Reference::Extern(index) => TAG_EXTERN << TAG_SHIFT | u64::from(index),
            Reference::Exception(index) => TAG_EXCEPTION << TAG_SHIFT | u64::from(index),
        }
    }

    /// The word for a slot, null for `None`.
    pub fn slot_or_null(reference: Option<Reference>) -> u64 {
        reference.map_or(NULL, Reference::slot)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_round_trip() {
        for reference in [
            Reference::Function {
                instance: 7,
                index: 9,
            },
            Reference::HostFunction(3),
            Reference::Extern(0),
            Reference::Exception(u32::MAX),
        ] {
            assert_eq!(Reference::from_slot(reference.slot()), Some(reference));
        }
        assert_eq!(Reference::from_slot(0), None);
        assert_eq!(Reference::from_slot(u64::MAX), None);
    }
}
