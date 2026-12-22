//! What the window of swb needs from macOS and what winit does not have
//! (ADR 0062). It contains `unsafe` code.
//!
//! - [`Surface`]: shows frames in a window without a copy on the CPU.

#![cfg(target_os = "macos")]

mod surface;

pub use surface::{Frame, Surface, SurfaceError};
