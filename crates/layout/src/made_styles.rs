//! The styles that layout makes from those of elements, kept from one box tree to the next.
//!
//! The boxes of two layouts are the same only if they have the same style objects
//! (`same.rs`). So a box whose style layout makes takes the one of the box tree before, as long
//! as the style of its element stays the same object. Elements with the same style share it.

use std::collections::HashMap;
use std::hash::Hash;
use std::sync::Arc;

use swb_style::ComputedStyle;

use crate::missing::{Made, MadeFor};

/// The made styles of a box tree.
#[derive(Debug, Default)]
pub(crate) struct MadeStyles {
    /// Those of the boxes of missing images.
    pub(crate) missing: Kept<MadeFor, Made>,
    /// Those of the boxes of `foreignObject` elements.
    pub(crate) html: HtmlStyles,
}

impl MadeStyles {
    /// For the next box tree.
    pub(crate) fn next(self) -> Self {
        MadeStyles {
            missing: self.missing.next(),
            html: HtmlStyles(self.html.0.next()),
        }
    }
}

/// Values of a box tree and of the one before.
#[derive(Debug)]
pub(crate) struct Kept<K, V> {
    current: HashMap<K, V>,
    before: HashMap<K, V>,
}

impl<K, V> Default for Kept<K, V> {
    fn default() -> Self {
        Kept {
            current: HashMap::new(),
            before: HashMap::new(),
        }
    }
}

impl<K: Copy + Eq + Hash, V: Clone> Kept<K, V> {
    fn next(self) -> Self {
        Kept {
            before: self.current,
            current: HashMap::new(),
        }
    }

    /// The value for `key`, of this box tree, of the one before, or from `make`.
    pub(crate) fn get(&mut self, key: K, make: impl FnOnce() -> V) -> V {
        let before = &mut self.before;
        let value = self.current.entry(key);
        value
            .or_insert_with(|| before.remove(&key).unwrap_or_else(make))
            .clone()
    }
}

/// The styles of the boxes of `foreignObject` elements, by the address of the style of the
/// element, which is kept with it.
#[derive(Debug, Default)]
pub(crate) struct HtmlStyles(Kept<usize, [Arc<ComputedStyle>; 2]>);

impl HtmlStyles {
    /// The style of the box of an element with the style `style`.
    pub(crate) fn of(&mut self, style: &Arc<ComputedStyle>) -> Arc<ComputedStyle> {
        let make = || {
            [
                Arc::clone(style),
                Arc::new(crate::svg::html_box_style(style)),
            ]
        };
        let [_, made] = self.0.get(Arc::as_ptr(style).addr(), make);
        made
    }
}
