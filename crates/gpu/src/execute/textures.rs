//! The records of images, copies and samplers (a group of
//! [`Live::execute`](super::Live)).

use swb_gpu_ipc::{Command, ImageTarget};

use super::{
    DriverLimits, Env, Image, Live, Lost, bytes, fill_zeros, float_parameter, layout, optional,
    page_bindings, refuse,
};

impl Live {
    /// The records of images, copies and samplers.
    #[allow(clippy::too_many_lines, reason = "one arm per command")]
    pub(super) fn execute_textures(
        &mut self,
        command: &Command<'_>,
        env: &mut Env<'_>,
    ) -> Result<(), Lost> {
        let limits = env.limits;
        let gl = &mut self.gl;
        let objects = &mut self.objects;
        match command {
            Command::TexImage {
                target,
                level,
                internal,
                size,
                format,
                kind,
                store,
                pixels,
            } => {
                check_image_size(*target, *size, limits)?;
                objects.compressed.replaced(*target, *level, *size);
                let data = match pixels {
                    Some(data) => Some(bytes(data, env.transfer)?),
                    None => None,
                };
                let layout = layout(store);
                let (t, l) = (target.gl(), *level as i32);
                if target.is_3d() {
                    gl.tex_image_3d(
                        t,
                        l,
                        internal.gl(),
                        *size,
                        format.gl(),
                        kind.gl(),
                        &layout,
                        data,
                    )?;
                } else {
                    let flat = [size[0], size[1]];
                    gl.tex_image_2d(
                        t,
                        l,
                        internal.gl(),
                        flat,
                        format.gl(),
                        kind.gl(),
                        &layout,
                        data,
                    )?;
                }
                if pixels.is_none() {
                    let image = Image {
                        target: *target,
                        level: *level,
                        size: *size,
                    };
                    fill_zeros(gl, image, (*format, *kind), env.zeros)?;
                }
            }
            Command::TexSubImage2d {
                target,
                level,
                offset,
                size,
                format,
                kind,
                store,
                pixels,
            } => {
                let pixels = bytes(pixels, env.transfer)?;
                gl.tex_sub_image_2d(
                    target.gl(),
                    *level as i32,
                    offset.map(|v| v as i32),
                    *size,
                    format.gl(),
                    kind.gl(),
                    &layout(store),
                    pixels,
                )?;
            }
            Command::CopyTexSubImage {
                target,
                level,
                offset,
                x,
                y,
                width,
                height,
            } => {
                let from_drawing_buffer = self.state.read_framebuffer.is_none();
                if from_drawing_buffer {
                    self.drawing.prepare_read(gl, &self.state)?;
                }
                let source = [*x as i32, *y as i32];
                let copied = if target.is_3d() {
                    gl.copy_tex_sub_image_3d(
                        target.gl(),
                        *level as i32,
                        offset.map(|v| v as i32),
                        source,
                        [*width, *height],
                    )
                } else {
                    gl.copy_tex_sub_image_2d(
                        target.gl(),
                        *level as i32,
                        [offset[0] as i32, offset[1] as i32],
                        source,
                        [*width, *height],
                    )
                };
                if from_drawing_buffer {
                    let page = page_bindings(objects, &self.state);
                    self.drawing.rebind(gl, &self.state, Some(page))?;
                }
                copied?;
            }
            Command::CreateSampler { sampler } => {
                objects.samplers.insert(*sampler, gl.create_sampler()?);
            }
            Command::DeleteSampler { sampler } => {
                if let Some(handle) = objects.samplers.remove(sampler) {
                    gl.delete_sampler(handle)?;
                }
            }
            Command::BindSampler { unit, sampler } => {
                if *unit >= limits.texture_units {
                    return Err(refuse("a texture unit past the driver's limit"));
                }
                let handle = optional(&objects.samplers, *sampler)?;
                gl.bind_sampler(*unit, handle)?;
            }
            Command::SamplerParameter {
                sampler,
                parameter,
                value,
            } => {
                let handle = optional(&objects.samplers, Some(*sampler))?
                    .ok_or_else(|| refuse("sampler"))?;
                gl.sampler_parameteri(handle, parameter.gl(), *value)?;
            }
            Command::SamplerParameterFloat {
                sampler,
                parameter,
                value,
            } => {
                let handle = optional(&objects.samplers, Some(*sampler))?
                    .ok_or_else(|| refuse("sampler"))?;
                let value = float_parameter(*parameter, *value, limits);
                gl.sampler_parameterf(handle, parameter.gl(), value)?;
            }
            other => return self.execute_framebuffers(other, env),
        }
        Ok(())
    }
}

/// Refuses an image larger than the driver's limits (the decoder checked
/// the protocol's).
pub(super) fn check_image_size(
    target: ImageTarget,
    size: [u32; 3],
    limits: &DriverLimits,
) -> Result<(), Lost> {
    let [width, height, depth] = size;
    let fits = match target {
        ImageTarget::Texture2d => width <= limits.texture_size && height <= limits.texture_size,
        ImageTarget::Texture3d => size.iter().all(|&side| side <= limits.texture_3d_size),
        ImageTarget::Texture2dArray => {
            width <= limits.texture_size
                && height <= limits.texture_size
                && depth <= limits.array_layers
        }
        _ => width <= limits.cube_map_size && height <= limits.cube_map_size,
    };
    if fits {
        Ok(())
    } else {
        Err(refuse("a texture larger than the driver's limit"))
    }
}
