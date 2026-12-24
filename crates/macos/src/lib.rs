//! What the window of swb needs from macOS and what winit does not have
//! (ADR 0162). It contains `unsafe` code.
//!
//! - [`Surface`]: shows frames in a window without a copy on the CPU.
//! - [`Application`]: the menu bar, context menus, and the URLs that other
//!   applications open.
//! - [`take_title_bar`]: a window that draws its own title bar gets the clicks
//!   there.
//! - [`discard_composition`], [`allow_only_layouts`]: the input methods of a
//!   window.

#![cfg(target_os = "macos")]

mod application;
mod input_method;
mod surface;
mod title_bar;

pub use application::{Answer, Application, Item, Line, Menu, Question, Standard};
pub use input_method::{allow_only_layouts, discard_composition};
pub use surface::{Frame, Surface, SurfaceError};
pub use title_bar::take_title_bar;
