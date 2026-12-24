//! The ids of a context as the decoder checks them ([`Ids`]): the objects
//! that exist, the program in use and the number of its uniform elements.
//! The GPU process applies each record here before it decodes the next,
//! for a live context and for a lost one alike, so that the records of a
//! lost context still decode (and are dropped) until the browser learns of
//! the loss.

use std::collections::{HashMap, HashSet};

use swb_gpu_ipc::{Command, ExtCommand, FeedbackCommand, IdKind, Ids};

/// The ids of one context.
#[derive(Debug, Default)]
pub(crate) struct ContextIds {
    buffers: HashSet<u32>,
    textures: HashSet<u32>,
    framebuffers: HashSet<u32>,
    shaders: HashSet<u32>,
    vertex_arrays: HashSet<u32>,
    samplers: HashSet<u32>,
    renderbuffers: HashSet<u32>,
    queries: HashSet<u32>,
    feedbacks: HashSet<u32>,
    /// Each program with the uniform elements of its last link.
    programs: HashMap<u32, u32>,
    /// The uniform elements of the program in use (it keeps them after a
    /// delete while it is in use, OpenGL ES 3.0.6 §2.12.1).
    current_uniforms: u32,
    current_program: Option<u32>,
}

impl ContextIds {
    /// Applies a decoded record; `uniforms` is the element count of a
    /// `LinkProgram`'s list (0 if the list did not decode).
    pub(crate) fn apply(&mut self, command: &Command<'_>, uniforms: u32) {
        match *command {
            Command::CreateBuffer { buffer } => {
                self.buffers.insert(buffer);
            }
            Command::DeleteBuffer { buffer } => {
                self.buffers.remove(&buffer);
            }
            Command::CreateTexture { texture } => {
                self.textures.insert(texture);
            }
            Command::DeleteTexture { texture } => {
                self.textures.remove(&texture);
            }
            Command::CreateFramebuffer { framebuffer } => {
                self.framebuffers.insert(framebuffer);
            }
            Command::DeleteFramebuffer { framebuffer } => {
                self.framebuffers.remove(&framebuffer);
            }
            Command::CreateShader { shader, .. } => {
                self.shaders.insert(shader);
            }
            Command::DeleteShader { shader } => {
                self.shaders.remove(&shader);
            }
            Command::CreateVertexArray { vertex_array } => {
                self.vertex_arrays.insert(vertex_array);
            }
            Command::DeleteVertexArray { vertex_array } => {
                self.vertex_arrays.remove(&vertex_array);
            }
            Command::CreateSampler { sampler } => {
                self.samplers.insert(sampler);
            }
            Command::DeleteSampler { sampler } => {
                self.samplers.remove(&sampler);
            }
            Command::CreateRenderbuffer { renderbuffer } => {
                self.renderbuffers.insert(renderbuffer);
            }
            Command::DeleteRenderbuffer { renderbuffer } => {
                self.renderbuffers.remove(&renderbuffer);
            }
            Command::CreateQuery { query } => {
                self.queries.insert(query);
            }
            Command::DeleteQuery { query } => {
                self.queries.remove(&query);
            }
            Command::Ext(ExtCommand::Feedback(FeedbackCommand::Create { feedback })) => {
                self.feedbacks.insert(feedback);
            }
            Command::Ext(ExtCommand::Feedback(FeedbackCommand::Delete { feedback })) => {
                self.feedbacks.remove(&feedback);
            }
            Command::CreateProgram { program } => {
                self.programs.insert(program, 0);
            }
            Command::DeleteProgram { program } => {
                self.programs.remove(&program);
            }
            Command::LinkProgram { program, .. } => {
                self.programs.insert(program, uniforms);
                if self.current_program == Some(program) {
                    self.current_uniforms = uniforms;
                }
            }
            Command::UseProgram { program } => {
                self.current_program = program;
                self.current_uniforms = program
                    .and_then(|p| self.programs.get(&p).copied())
                    .unwrap_or(0);
            }
            _ => {}
        }
    }

    fn contains(&self, kind: IdKind, id: u32) -> bool {
        match kind {
            IdKind::Context => false,
            IdKind::Buffer => self.buffers.contains(&id),
            IdKind::Texture => self.textures.contains(&id),
            IdKind::Framebuffer => self.framebuffers.contains(&id),
            IdKind::Shader => self.shaders.contains(&id),
            IdKind::Program => self.programs.contains_key(&id),
            IdKind::Uniform => id < self.current_uniforms,
            IdKind::VertexArray => self.vertex_arrays.contains(&id),
            IdKind::Sampler => self.samplers.contains(&id),
            IdKind::Renderbuffer => self.renderbuffers.contains(&id),
            IdKind::Query => self.queries.contains(&id),
            IdKind::TransformFeedback => self.feedbacks.contains(&id),
        }
    }
}

/// The decoder's view of a channel: its contexts and the one that the
/// records are for now.
pub(crate) struct ChannelIds<'a, C> {
    /// The contexts of the channel.
    pub(crate) contexts: &'a HashMap<u32, C>,
    /// The ids of the current context, if there is one.
    pub(crate) current: Option<&'a ContextIds>,
}

impl<C> Ids for ChannelIds<'_, C> {
    fn contains(&self, kind: IdKind, id: u32) -> bool {
        match kind {
            IdKind::Context => self.contexts.contains_key(&id),
            _ => self.current.is_some_and(|ids| ids.contains(kind, id)),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::{ChannelIds, ContextIds};
    use swb_gpu_ipc::{Command, Data, IdKind, Ids, ShaderKind};

    #[test]
    fn ids_follow_the_records() {
        let mut ids = ContextIds::default();
        ids.apply(&Command::CreateBuffer { buffer: 3 }, 0);
        ids.apply(
            &Command::CreateShader {
                shader: 1,
                kind: ShaderKind::Vertex,
            },
            0,
        );
        ids.apply(&Command::CreateProgram { program: 7 }, 0);
        let feedback = |command| Command::Ext(swb_gpu_ipc::ExtCommand::Feedback(command));
        ids.apply(
            &feedback(swb_gpu_ipc::FeedbackCommand::Create { feedback: 9 }),
            0,
        );
        assert!(ids.contains(IdKind::TransformFeedback, 9));
        assert!(!ids.contains(IdKind::TransformFeedback, 3));
        ids.apply(
            &feedback(swb_gpu_ipc::FeedbackCommand::Delete { feedback: 9 }),
            0,
        );
        assert!(!ids.contains(IdKind::TransformFeedback, 9));
        assert!(ids.contains(IdKind::Buffer, 3));
        assert!(!ids.contains(IdKind::Buffer, 4));
        assert!(!ids.contains(IdKind::Texture, 3));
        assert!(ids.contains(IdKind::Shader, 1));
        // Uniforms: the elements of the linked program in use.
        let link = Command::LinkProgram {
            program: 7,
            uniforms: Data::Inline(&[]),
        };
        ids.apply(&link, 5);
        assert!(!ids.contains(IdKind::Uniform, 0), "no program in use");
        ids.apply(&Command::UseProgram { program: Some(7) }, 0);
        assert!(ids.contains(IdKind::Uniform, 4));
        assert!(!ids.contains(IdKind::Uniform, 5));
        // A relink of the program in use changes its elements.
        ids.apply(&link, 2);
        assert!(!ids.contains(IdKind::Uniform, 2));
        // A deleted program in use keeps its uniforms.
        ids.apply(&Command::DeleteProgram { program: 7 }, 0);
        assert!(!ids.contains(IdKind::Program, 7));
        assert!(ids.contains(IdKind::Uniform, 1));
        ids.apply(&Command::UseProgram { program: None }, 0);
        assert!(!ids.contains(IdKind::Uniform, 0));
        ids.apply(&Command::DeleteBuffer { buffer: 3 }, 0);
        assert!(!ids.contains(IdKind::Buffer, 3));
    }

    #[test]
    fn the_channel_view() {
        let mut contexts: HashMap<u32, u8> = HashMap::new();
        contexts.insert(1, 0);
        let mut ids = ContextIds::default();
        ids.apply(&Command::CreateTexture { texture: 9 }, 0);
        let view = ChannelIds {
            contexts: &contexts,
            current: Some(&ids),
        };
        assert!(view.contains(IdKind::Context, 1));
        assert!(!view.contains(IdKind::Context, 2));
        assert!(view.contains(IdKind::Texture, 9));
        let none = ChannelIds {
            contexts: &contexts,
            current: None,
        };
        assert!(!none.contains(IdKind::Texture, 9), "no context in use");
    }
}
