//! The name table: every identifier and number spelling of a compile,
//! interned once. The tree refers to names by [`NameId`].

use std::collections::HashMap;

/// The index of an interned name.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct NameId(pub(crate) u32);

/// Interned spellings.
#[derive(Clone, Debug, Default)]
pub struct Names {
    list: Vec<Box<str>>,
    map: HashMap<Box<str>, NameId>,
}

impl Names {
    /// The id of `text`, added if new.
    pub(crate) fn intern(&mut self, text: &str) -> NameId {
        if let Some(&id) = self.map.get(text) {
            return id;
        }
        let id = NameId(self.list.len() as u32);
        self.list.push(text.into());
        self.map.insert(text.into(), id);
        id
    }

    /// The spelling of `id`.
    pub fn text(&self, id: NameId) -> &str {
        self.list.get(id.0 as usize).map_or("", |s| s)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn interning_is_stable() {
        let mut names = Names::default();
        let a = names.intern("a");
        let b = names.intern("b");
        assert_ne!(a, b);
        assert_eq!(names.intern("a"), a);
        assert_eq!(names.text(b), "b");
    }
}
