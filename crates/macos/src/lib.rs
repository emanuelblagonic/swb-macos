//! What the window of swb needs from macOS and what winit does not have
//! (ADR 0162). It contains `unsafe` code.
//!
//! - [`Surface`]: shows frames in a window without a copy on the CPU.
//! - [`Compositor`]: puts textures together to frames on the graphics card and
//!   shows them in a window (ADR 0187).
//! - [`Application`]: the menu bar, context menus, and the URLs that other
//!   applications open.
//! - [`Picker`]: the panels for dates, times and colors (ADR 0195).
//! - [`Hyphenator`]: where a word may be divided (ADR 0223).
//! - [`take_title_bar`]: a window that draws its own title bar gets the clicks
//!   there.
//! - [`discard_composition`], [`allow_only_layouts`]: the input methods of a
//!   window.
//! - [`with_pool`], [`set_thread_shown`]: the threads that run the pages.

#![cfg(target_os = "macos")]

mod application;
mod compositor;
mod hyphenation;
mod input_method;
mod picker;
mod surface;
mod threads;
mod title_bar;

pub use application::{Answer, Application, Item, Line, Menu, Question, Standard};
pub use compositor::{
    Backdrop, Clip, ColorStep, Compositor, CompositorError, FilterStep, MAX_ROUNDED, Picture,
    PixelArea, Quad, RoundedBox, Step, TargetArea, TextureId,
};
pub use hyphenation::Hyphenator;
pub use input_method::{allow_only_layouts, discard_composition};
pub use picker::{DatePanel, Panel, Pick, Picker, date_patterns};
pub use surface::{Frame, Surface, SurfaceError};
pub use threads::{set_thread_shown, with_pool};
pub use title_bar::take_title_bar;
