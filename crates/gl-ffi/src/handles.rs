//! Typed handles of driver objects. Only the methods of
//! [`GlContext`](crate::GlContext) make them; they hold the driver's name
//! and the id of their context privately, so a caller can neither invent a
//! name nor use one in another context (the layer checks the id), and a
//! delete takes the handle by value, so it cannot be used after.

use std::ffi::c_void;
use std::ptr::NonNull;

use crate::Error;

/// Declares a handle type of a driver object with a `u32` name.
macro_rules! object_handle {
    ($(#[$doc:meta])* $name:ident) => {
        $(#[$doc])*
        #[derive(Debug, PartialEq, Eq)]
        pub struct $name {
            name: u32,
            context: u64,
        }

        impl $name {
            pub(crate) fn new(name: u32, context: u64) -> $name {
                $name { name, context }
            }

            /// The driver's name, if the handle belongs to `context`.
            pub(crate) fn name_in(&self, context: u64) -> Result<u32, Error> {
                if self.context == context {
                    Ok(self.name)
                } else {
                    Err(Error::Refused("an object of another context"))
                }
            }

            /// The driver's name for a delete, which uses up the handle.
            pub(crate) fn into_name_in(self, context: u64) -> Result<u32, Error> {
                self.name_in(context)
            }
        }
    };
}

object_handle!(
    /// A buffer object (`glGenBuffers`).
    Buffer
);
object_handle!(
    /// A texture object (`glGenTextures`).
    Texture
);
object_handle!(
    /// A framebuffer object (`glGenFramebuffers`).
    Framebuffer
);
object_handle!(
    /// A renderbuffer object (`glGenRenderbuffers`).
    Renderbuffer
);
object_handle!(
    /// A shader object (`glCreateShader`).
    Shader
);
object_handle!(
    /// A program object (`glCreateProgram`).
    Program
);
object_handle!(
    /// A sampler object (`glGenSamplers`).
    Sampler
);
object_handle!(
    /// A query object (`glGenQueries`).
    Query
);
object_handle!(
    /// A transform feedback object (`glGenTransformFeedbacks`; the
    /// context's own one has no handle).
    TransformFeedback
);
object_handle!(
    /// A vertex array object of the page (`glGenVertexArrays`; the
    /// context's own one has no handle).
    VertexArray
);

/// The location of an active uniform of a program
/// (`glGetUniformLocation`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UniformLocation {
    location: i32,
    context: u64,
}

impl UniformLocation {
    pub(crate) fn new(location: i32, context: u64) -> UniformLocation {
        UniformLocation { location, context }
    }

    /// The driver's location, if it belongs to `context`.
    pub(crate) fn location_in(&self, context: u64) -> Result<i32, Error> {
        if self.context == context {
            Ok(self.location)
        } else {
            Err(Error::Refused("a uniform location of another context"))
        }
    }
}

/// A fence (`glFenceSync`). Holds the driver's sync pointer, so it is
/// neither `Send` nor `Sync`.
#[derive(Debug, PartialEq, Eq)]
pub struct Fence {
    sync: NonNull<c_void>,
    context: u64,
}

impl Fence {
    pub(crate) fn new(sync: NonNull<c_void>, context: u64) -> Fence {
        Fence { sync, context }
    }

    /// The driver's sync object, if the fence belongs to `context`.
    pub(crate) fn sync_in(&self, context: u64) -> Result<*mut c_void, Error> {
        if self.context == context {
            Ok(self.sync.as_ptr())
        } else {
            Err(Error::Refused("a fence of another context"))
        }
    }

    /// The driver's sync object for a delete, which uses up the handle.
    pub(crate) fn into_sync_in(self, context: u64) -> Result<*mut c_void, Error> {
        self.sync_in(context)
    }
}

#[cfg(test)]
mod tests {
    use super::Buffer;

    #[test]
    fn a_handle_works_only_in_its_context() {
        let buffer = Buffer::new(7, 3);
        assert_eq!(buffer.name_in(3).ok(), Some(7));
        assert!(buffer.name_in(4).is_err());
    }
}
