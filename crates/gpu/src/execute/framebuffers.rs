//! The records of renderbuffers, layers, blits and queries (a group of
//! [`Live::execute`](super::Live)).

use swb_gl_ffi::{GL_LINEAR, GL_NEAREST};
use swb_gpu_ipc::{Command, FramebufferTarget};

use super::{Env, Live, Lost, QueryObject, color_index, describe, optional, page_bindings, refuse};

impl Live {
    /// The framebuffer bound to `target` by the page (`None`: the drawing
    /// buffer, which takes no attachments).
    fn bound_page_framebuffer(&self, target: FramebufferTarget) -> Result<u32, Lost> {
        let bound = if target == FramebufferTarget::ReadFramebuffer {
            self.state.read_framebuffer
        } else {
            self.state.draw_framebuffer
        };
        bound.ok_or_else(|| refuse("an attachment to framebuffer 0"))
    }

    /// The records of renderbuffers, layers, blits, queries.
    #[allow(clippy::too_many_lines, reason = "one arm per command")]
    pub(super) fn execute_framebuffers(
        &mut self,
        command: &Command<'_>,
        env: &mut Env<'_>,
    ) -> Result<(), Lost> {
        let limits = env.limits;
        match command {
            Command::CreateRenderbuffer { renderbuffer } => {
                let handle = self.gl.create_renderbuffer()?;
                // A name is a renderbuffer object from its first bind
                // (OpenGL ES 3.0.6 §4.4.2.1): a page may attach the
                // renderbuffer before it gives it storage.
                self.gl.bind_renderbuffer(Some(&handle))?;
                self.gl.bind_renderbuffer(None)?;
                self.objects.renderbuffers.insert(*renderbuffer, handle);
            }
            Command::DeleteRenderbuffer { renderbuffer } => {
                if let Some(handle) = self.objects.renderbuffers.remove(renderbuffer) {
                    self.gl.delete_renderbuffer(handle)?;
                }
            }
            Command::RenderbufferStorage {
                renderbuffer,
                samples,
                format,
                width,
                height,
            } => {
                if *width > limits.renderbuffer_size || *height > limits.renderbuffer_size {
                    return Err(refuse("a renderbuffer larger than the driver's limit"));
                }
                if i64::from(*samples) > limits.samples {
                    return Err(refuse("more samples than the driver's limit"));
                }
                if self.objects.scratch.is_none() {
                    self.objects.scratch = Some(self.gl.create_framebuffer()?);
                }
                let objects = &self.objects;
                let (Some(handle), Some(scratch)) = (
                    objects.renderbuffers.get(renderbuffer),
                    objects.scratch.as_ref(),
                ) else {
                    return Err(refuse("renderbuffer"));
                };
                self.gl.bind_renderbuffer(Some(handle))?;
                self.gl.renderbuffer_storage(
                    *samples as i32,
                    format.gl(),
                    *width as i32,
                    *height as i32,
                )?;
                self.gl.bind_renderbuffer(None)?;
                if *width > 0 && *height > 0 {
                    let page = page_bindings(objects, &self.state);
                    crate::drawing::clear_renderbuffer(
                        &self.gl,
                        scratch,
                        handle,
                        *format,
                        &self.state,
                        (page, self.drawing.framebuffer()),
                    )?;
                }
            }
            Command::FramebufferRenderbuffer {
                target,
                attachment,
                renderbuffer,
            } => {
                self.bound_page_framebuffer(*target)?;
                if color_index(*attachment).is_some_and(|i| i >= limits.color_attachments) {
                    return Err(refuse("a color attachment past the driver's limit"));
                }
                let handle = optional(&self.objects.renderbuffers, *renderbuffer)?;
                self.gl
                    .framebuffer_renderbuffer(target.gl(), attachment.gl(), handle)?;
            }
            Command::FramebufferTextureLayer {
                target,
                attachment,
                texture,
                level,
                layer,
            } => {
                self.bound_page_framebuffer(*target)?;
                if color_index(*attachment).is_some_and(|i| i >= limits.color_attachments) {
                    return Err(refuse("a color attachment past the driver's limit"));
                }
                if *layer >= limits.array_layers.max(limits.texture_3d_size) {
                    return Err(refuse("a layer past the driver's limit"));
                }
                let handle = optional(&self.objects.textures, *texture)?;
                self.gl.framebuffer_texture_layer(
                    target.gl(),
                    attachment.gl(),
                    handle,
                    *level as i32,
                    *layer as i32,
                )?;
            }
            Command::BlitFramebuffer {
                source,
                destination,
                mask,
                linear,
            } => {
                // The page's framebuffer 0 is the drawing buffer's, which is
                // bound in its place (the driver checks the multisample
                // rules of OpenGL ES 3.0.6 §4.3.3 again).
                let filter = if *linear { GL_LINEAR } else { GL_NEAREST };
                self.gl.blit(*source, *destination, *mask, filter)?;
            }
            Command::CreateQuery { query } => {
                let handle = self.gl.create_query()?;
                self.objects.queries.insert(
                    *query,
                    QueryObject {
                        query: handle,
                        last_end: None,
                        active: false,
                    },
                );
            }
            Command::DeleteQuery { query } => {
                if let Some(object) = self.objects.queries.remove(query) {
                    if object.active {
                        return Err(refuse("a delete of an active query"));
                    }
                    self.gl.delete_query(object.query)?;
                }
            }
            Command::BeginQuery { target, query } => {
                let objects = &mut self.objects;
                let slot = target.slot();
                let Some(object) = objects.queries.get_mut(query) else {
                    return Err(refuse("query"));
                };
                if objects.active_queries[slot].is_some() || object.active {
                    return Err(refuse("a begin of an active query or target"));
                }
                self.gl.begin_query(target.gl(), &object.query)?;
                object.active = true;
                objects.active_queries[slot] = Some((*query, *target));
            }
            Command::EndQuery { target, serial } => {
                let objects = &mut self.objects;
                let slot = target.slot();
                let Some((query, begun)) = objects.active_queries[slot] else {
                    return Err(refuse("an end without an active query"));
                };
                if begun != *target {
                    return Err(refuse("an end of another target"));
                }
                self.gl.end_query(target.gl())?;
                objects.active_queries[slot] = None;
                if let Some(object) = objects.queries.get_mut(&query) {
                    object.active = false;
                    object.last_end = Some(*serial);
                }
                env.ended_queries.push((query, *serial));
            }
            other => return Err(refuse(&format!("an unknown record {}", describe(other)))),
        }
        Ok(())
    }
}
