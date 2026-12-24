//! The transform feedback commands (ADR 0181 section 4): the objects of a
//! context and the calls of `swb-gl-ffi` for them.
//!
//! The browser checks every rule of WebGL before it sends a command, so a
//! command that the safe layer refuses comes from a process that does not
//! follow the protocol, and ends the context: a begin while the object
//! captures, a draw that would write more than a buffer holds, a change
//! of a binding during a capture. The safe layer keeps the state of each
//! capture and the room of its buffers (`swb_gl_ffi`, module
//! `transform_feedback`); this module keeps only the handles.

use swb_gl_ffi::GlContext;
use swb_gpu_ipc::{FeedbackCommand, decode_varying_names};

use super::{Lost, Objects, optional, refuse};

/// The most transform feedback objects of a context. A page that makes
/// more loses its context (the browser's object budget is smaller).
const MAX_OBJECTS: usize = 1 << 16;

/// Runs a transform feedback command.
pub(super) fn execute(
    gl: &GlContext,
    objects: &mut Objects,
    command: &FeedbackCommand<'_>,
) -> Result<(), Lost> {
    match *command {
        FeedbackCommand::Create { feedback } => {
            if objects.feedbacks.len() >= MAX_OBJECTS {
                return Err(refuse("too many transform feedback objects"));
            }
            let handle = gl.create_transform_feedback()?;
            objects.feedbacks.insert(feedback, handle);
        }
        FeedbackCommand::Delete { feedback } => {
            if let Some(handle) = objects.feedbacks.remove(&feedback) {
                gl.delete_transform_feedback(handle)?;
            }
        }
        FeedbackCommand::Bind { feedback } => {
            gl.bind_transform_feedback(optional(&objects.feedbacks, feedback)?)?;
        }
        FeedbackCommand::BindBuffer {
            index,
            buffer,
            range,
        } => {
            let handle = optional(&objects.buffers, buffer)?;
            gl.bind_feedback_buffer(index, handle, range)?;
        }
        FeedbackCommand::Begin { mode } => gl.begin_transform_feedback(mode.gl())?,
        FeedbackCommand::End => gl.end_transform_feedback()?,
        FeedbackCommand::Pause => gl.pause_transform_feedback()?,
        FeedbackCommand::Resume => gl.resume_transform_feedback()?,
        FeedbackCommand::Varyings {
            program,
            separate,
            names,
        } => {
            let names =
                decode_varying_names(names).map_err(|_| refuse("the names of the outputs"))?;
            let object = objects
                .programs
                .get(&program)
                .ok_or_else(|| refuse("program"))?;
            gl.transform_feedback_varyings(&object.program, &names, separate)?;
        }
    }
    Ok(())
}
