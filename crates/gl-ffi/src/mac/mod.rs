//! The parts of the layer that only macOS has (ADR 0179). The modules that
//! replace or extend a shared module are children of that module
//! (`mac/loader.rs` of `loader`, `mac/context.rs` of `context`,
//! `mac/draws.rs` of `vertex`, `mac/formats.rs`, `mac/levels.rs`,
//! `mac/blits.rs` and `mac/deletes.rs` of `images`,
//! `mac/shaders.rs` of `program`, `mac/shm.rs` of `shm`,
//! `mac/uniform_blocks.rs` of `uniform_blocks`, `mac/display.rs` is
//! `display`); the rest is here.

pub(crate) mod blit_math;
pub(crate) mod bounds;
pub(crate) mod consts;
pub(crate) mod memory;
