//! `TEXTURE_BASE_LEVEL` and `TEXTURE_MAX_LEVEL` of immutable textures in
//! the GPU process (ADR 0183 section 1).
//!
//! OpenGL ES 3.0.6 §3.8.13: a texture of `texStorage*` uses its base level
//! clamped to its levels, and its maximum level clamped to the range from
//! there to its last level. A driver of OpenGL ES 3.0 does that itself.
//! OpenGL 4.1 has no such rule, and Apple's driver ends the process in
//! `glGenerateMipmap` when the base level is past the levels of the
//! storage. So the driver gets the clamped values here, on both back ends:
//! the process follows the texture bindings, the levels of each storage
//! and the two values that the page set.
//!
//! <https://registry.khronos.org/OpenGL/specs/es/3.0/es_spec_3.0.pdf>

use std::collections::HashMap;

use swb_gpu_ipc::{TextureParameter, TextureTarget};

/// The default of `TEXTURE_MAX_LEVEL` (OpenGL ES 3.0.6 Table 6.10).
const MAX_LEVEL: i32 = 1000;

/// What the process knows of the levels of one texture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Texture {
    /// The levels of its `texStorage*`: the fewest of all calls. A page
    /// makes one storage. A page process that does not keep the rules can
    /// send more, and the driver takes the first that it accepts; the
    /// smallest is in the levels of whichever it took.
    immutable: Option<u32>,
    /// `TEXTURE_BASE_LEVEL` as the page set it.
    base: i32,
    /// `TEXTURE_MAX_LEVEL` as the page set it.
    max: i32,
}

impl Default for Texture {
    fn default() -> Texture {
        Texture {
            immutable: None,
            base: 0,
            max: MAX_LEVEL,
        }
    }
}

impl Texture {
    /// The two values that the driver gets.
    fn used(self) -> (i32, i32) {
        let Some(levels) = self.immutable else {
            return (self.base, self.max);
        };
        let last = i32::try_from(levels.saturating_sub(1)).unwrap_or(i32::MAX);
        let base = self.base.clamp(0, last);
        (base, self.max.clamp(base, last))
    }
}

/// The texture bindings and the levels of the textures of a context.
#[derive(Debug, Default)]
pub(super) struct Levels {
    /// The active texture unit.
    unit: u32,
    /// The texture of each unit and target that has one.
    bound: HashMap<(u32, TextureTarget), u32>,
    /// The textures with a storage or with a level that the page set.
    textures: HashMap<u32, Texture>,
}

/// The parameters that the driver gets after a command, with their values.
pub(super) type Updates = [Option<(TextureParameter, i32)>; 2];

impl Levels {
    /// `activeTexture`.
    pub(super) fn active(&mut self, unit: u32) {
        self.unit = unit;
    }

    /// `bindTexture`.
    pub(super) fn bind(&mut self, target: TextureTarget, texture: Option<u32>) {
        match texture {
            Some(texture) => self.bound.insert((self.unit, target), texture),
            None => self.bound.remove(&(self.unit, target)),
        };
    }

    /// `deleteTexture`.
    pub(super) fn delete(&mut self, texture: u32) {
        self.textures.remove(&texture);
        self.bound.retain(|_, bound| *bound != texture);
    }

    /// `texParameteri` of the texture of `target`: the parameters that the
    /// driver gets in place of `parameter`. A level of an immutable
    /// texture gives both level parameters, because the maximum level
    /// follows the base level; every other parameter goes as it is.
    pub(super) fn parameter(
        &mut self,
        target: TextureTarget,
        parameter: TextureParameter,
        value: i32,
    ) -> Updates {
        let as_it_is = [Some((parameter, value)), None];
        let Some(&texture) = self.bound.get(&(self.unit, target)) else {
            return as_it_is;
        };
        let state = self.textures.entry(texture).or_default();
        match parameter {
            TextureParameter::BaseLevel => state.base = value,
            TextureParameter::MaxLevel => state.max = value,
            _ => return as_it_is,
        }
        if state.immutable.is_none() {
            return as_it_is;
        }
        both(*state)
    }

    /// `texStorage*` of `levels` levels for the texture of `target`: the
    /// parameters that the driver gets after it, if the storage moves the
    /// base level that the page set before, or lifts the maximum level to
    /// it. (A maximum level past the levels is the state of every new
    /// texture.) A second storage changes something only if it has fewer
    /// levels ([`Texture::immutable`]).
    pub(super) fn stored(&mut self, target: TextureTarget, levels: u32) -> Updates {
        let Some(&texture) = self.bound.get(&(self.unit, target)) else {
            return [None, None];
        };
        let state = self.textures.entry(texture).or_default();
        if state.immutable.is_some_and(|before| before <= levels) {
            return [None, None];
        }
        state.immutable = Some(levels);
        let (base, _) = state.used();
        if base == state.base && state.max >= base {
            return [None, None];
        }
        both(*state)
    }
}

/// Both level parameters of `texture`, as the driver gets them.
fn both(texture: Texture) -> Updates {
    let (base, max) = texture.used();
    [
        Some((TextureParameter::BaseLevel, base)),
        Some((TextureParameter::MaxLevel, max)),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    const T2: TextureTarget = TextureTarget::Texture2d;
    const BASE: TextureParameter = TextureParameter::BaseLevel;
    const MAX: TextureParameter = TextureParameter::MaxLevel;

    fn bound(texture: u32) -> Levels {
        let mut levels = Levels::default();
        levels.bind(T2, Some(texture));
        levels
    }

    #[test]
    fn a_mutable_texture_keeps_the_values_of_the_page() {
        let mut levels = bound(1);
        assert_eq!(levels.parameter(T2, BASE, 7), [Some((BASE, 7)), None]);
        assert_eq!(levels.parameter(T2, MAX, 2), [Some((MAX, 2)), None]);
        let filter = TextureParameter::MinFilter;
        assert_eq!(
            levels.parameter(T2, filter, 0x2600),
            [Some((filter, 0x2600)), None]
        );
        // No texture: the driver reports the error.
        let mut none = Levels::default();
        assert_eq!(none.parameter(T2, BASE, 7), [Some((BASE, 7)), None]);
        assert_eq!(none.stored(T2, 2), [None, None]);
    }

    #[test]
    fn an_immutable_texture_clamps_both_levels() {
        let mut levels = bound(1);
        assert_eq!(levels.stored(T2, 3), [None, None]);
        // The base level stays in the levels; the maximum follows it.
        assert_eq!(
            levels.parameter(T2, BASE, 7),
            [Some((BASE, 2)), Some((MAX, 2))]
        );
        assert_eq!(
            levels.parameter(T2, MAX, 0),
            [Some((BASE, 2)), Some((MAX, 2))]
        );
        assert_eq!(
            levels.parameter(T2, BASE, 0),
            [Some((BASE, 0)), Some((MAX, 0))]
        );
        assert_eq!(
            levels.parameter(T2, MAX, 1000),
            [Some((BASE, 0)), Some((MAX, 2))]
        );
    }

    /// The driver refuses the first storage (15 levels of 1 by 1 pixel) and
    /// takes the second: its base level stays in the levels that it has.
    #[test]
    fn a_storage_that_the_driver_refused_does_not_count() {
        let mut levels = bound(1);
        assert_eq!(levels.stored(T2, 15), [None, None]);
        assert_eq!(
            levels.parameter(T2, BASE, 14),
            [Some((BASE, 14)), Some((MAX, 14))]
        );
        assert_eq!(levels.stored(T2, 1), [Some((BASE, 0)), Some((MAX, 0))]);
        assert_eq!(
            levels.parameter(T2, BASE, 14),
            [Some((BASE, 0)), Some((MAX, 0))]
        );
    }

    #[test]
    fn a_storage_clamps_what_the_page_set_before() {
        let mut levels = bound(1);
        levels.parameter(T2, BASE, 5);
        assert_eq!(levels.stored(T2, 2), [Some((BASE, 1)), Some((MAX, 1))]);
        // A second storage of more levels changes nothing.
        assert_eq!(levels.stored(T2, 9), [None, None]);
        assert_eq!(
            levels.parameter(T2, BASE, 5),
            [Some((BASE, 1)), Some((MAX, 1))]
        );
        // Values inside the levels need no update.
        let mut inside = bound(2);
        inside.parameter(T2, BASE, 1);
        inside.parameter(T2, MAX, 1);
        assert_eq!(inside.stored(T2, 3), [None, None]);
        // A maximum level below the base level does.
        let mut below = bound(3);
        below.parameter(T2, BASE, 1);
        below.parameter(T2, MAX, 0);
        assert_eq!(below.stored(T2, 3), [Some((BASE, 1)), Some((MAX, 1))]);
    }

    #[test]
    fn the_bindings_follow_the_units_and_the_deletes() {
        let mut levels = bound(1);
        levels.stored(T2, 1);
        levels.active(3);
        // Unit 3 has no texture.
        assert_eq!(levels.parameter(T2, BASE, 4), [Some((BASE, 4)), None]);
        levels.bind(T2, Some(1));
        assert_eq!(
            levels.parameter(T2, BASE, 4),
            [Some((BASE, 0)), Some((MAX, 0))]
        );
        levels.delete(1);
        assert_eq!(levels.parameter(T2, BASE, 4), [Some((BASE, 4)), None]);
        // The id can name a new texture, which is mutable.
        levels.bind(T2, Some(1));
        assert_eq!(levels.parameter(T2, BASE, 4), [Some((BASE, 4)), None]);
    }
}
