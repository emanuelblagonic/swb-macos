//! Sampler objects (WebGL 2 §5.14.14, OpenGL ES 3.0.6 §3.8.2): the objects
//! with their parameters, the sampler of each texture unit, and the
//! sampling parameters that a draw uses (a bound sampler's in the place of
//! the texture's: filters and comparison; the levels stay the texture's).
//! The rules and their order are Chromium's (probe case `sampler-calls`).
//!
//! <https://registry.khronos.org/webgl/specs/latest/2.0/#5.14.14>

use std::collections::HashMap;

use swb_gpu_ipc::{Command, ErrorCode, TextureParameter};

use super::context::{Context, ObjectKind, ObjectRef, Param};
use super::limits::MAX_COMBINED_TEXTURE_IMAGE_UNITS;
use super::textures::{ParameterValue, Params, params_value};

/// The most samplers of a context (ADR 0060 section 6).
pub(crate) const MAX_SAMPLERS: usize = 65_536;

/// The samplers of a context and the sampler of each texture unit.
#[derive(Debug)]
pub(crate) struct Samplers {
    pub(super) objects: HashMap<u32, Params>,
    pub(super) units: Vec<Option<u32>>,
}

impl Samplers {
    /// No samplers and `units` units.
    pub(crate) fn new(units: u32) -> Samplers {
        Samplers {
            objects: HashMap::new(),
            units: vec![None; units as usize],
        }
    }
}

/// The parameters that a sampler takes: those of a texture without the
/// levels (OpenGL ES 3.0.6 Table 6.11).
fn sampler_parameter(parameter: Option<TextureParameter>) -> Option<TextureParameter> {
    parameter.filter(|p| !matches!(p, TextureParameter::BaseLevel | TextureParameter::MaxLevel))
}

impl Context {
    /// A sampler argument of this context that is not deleted, else
    /// `INVALID_OPERATION`.
    fn sampler_arg(&mut self, sampler: ObjectRef) -> Option<u32> {
        let id = self.own(sampler)?;
        if !self.shadow.samplers.objects.contains_key(&id) {
            self.error(ErrorCode::InvalidOperation);
            return None;
        }
        Some(id)
    }

    /// `createSampler`.
    pub(crate) fn create_sampler(&mut self) -> Option<u32> {
        if !self.live() {
            return None;
        }
        let live = self.shadow.samplers.objects.len();
        let id = self.new_id(ObjectKind::Sampler, live, MAX_SAMPLERS)?;
        self.shadow.samplers.objects.insert(id, Params::default());
        self.record(&Command::CreateSampler { sampler: id });
        Some(id)
    }

    /// `deleteSampler`: unbinds it from every unit (OpenGL ES 3.0.6
    /// §3.8.2); a deleted sampler is no error.
    pub(crate) fn delete_sampler(&mut self, sampler: Option<ObjectRef>) {
        if !self.live() {
            return;
        }
        let Some(sampler) = sampler else { return };
        let Some(id) = self.own(sampler) else { return };
        if self.shadow.samplers.objects.remove(&id).is_none() {
            return;
        }
        for unit in &mut self.shadow.samplers.units {
            if *unit == Some(id) {
                *unit = None;
            }
        }
        self.record(&Command::DeleteSampler { sampler: id });
    }

    /// `isSampler`: a sampler of this context that is not deleted.
    pub(crate) fn is_sampler(&mut self, sampler: Option<ObjectRef>) -> bool {
        if !self.live() {
            return false;
        }
        sampler.is_some_and(|s| {
            s.context == self.shared.key && self.shadow.samplers.objects.contains_key(&s.id)
        })
    }

    /// `bindSampler`: a unit past `MAX_COMBINED_TEXTURE_IMAGE_UNITS` is
    /// `INVALID_VALUE`, a sampler of another context or a deleted one
    /// `INVALID_OPERATION`.
    pub(crate) fn bind_sampler(&mut self, unit: u32, sampler: Option<ObjectRef>) {
        if !self.live() {
            return;
        }
        if unit >= self.limits.count(MAX_COMBINED_TEXTURE_IMAGE_UNITS) {
            self.error(ErrorCode::InvalidValue);
            return;
        }
        let id = match sampler {
            None => None,
            Some(sampler) => match self.sampler_arg(sampler) {
                Some(id) => Some(id),
                None => return,
            },
        };
        if let Some(slot) = self.shadow.samplers.units.get_mut(unit as usize) {
            *slot = id;
        }
        self.record(&Command::BindSampler { unit, sampler: id });
    }

    /// `samplerParameteri` and `samplerParameterf`: the sampler
    /// (`INVALID_OPERATION`), the name and the value (`INVALID_ENUM`; a
    /// float for an enum is rounded first).
    pub(crate) fn sampler_parameter(
        &mut self,
        sampler: ObjectRef,
        pname: u32,
        value: f64,
        float: bool,
    ) {
        if !self.live() {
            return;
        }
        let Some(id) = self.sampler_arg(sampler) else {
            return;
        };
        let Some(parameter) = sampler_parameter(self.texture_parameter_name(pname)) else {
            self.error(ErrorCode::InvalidEnum);
            return;
        };
        let Some(&params) = self.shadow.samplers.objects.get(&id) else {
            return;
        };
        let Some((params, value)) = self.parameter_value(params, parameter, value, float) else {
            return;
        };
        self.shadow.samplers.objects.insert(id, params);
        self.record(&match value {
            ParameterValue::Int(value) => Command::SamplerParameter {
                sampler: id,
                parameter,
                value,
            },
            ParameterValue::Float(value) => Command::SamplerParameterFloat {
                sampler: id,
                parameter,
                value,
            },
        });
    }

    /// `getSamplerParameter`: `null` with `INVALID_OPERATION` for another
    /// context's or a deleted sampler, with `INVALID_ENUM` for a bad name.
    pub(crate) fn sampler_parameter_value(&mut self, sampler: ObjectRef, pname: u32) -> Param {
        if !self.live() {
            return Param::Null;
        }
        let Some(id) = self.sampler_arg(sampler) else {
            return Param::Null;
        };
        let Some(parameter) = sampler_parameter(self.texture_parameter_name(pname)) else {
            self.error(ErrorCode::InvalidEnum);
            return Param::Null;
        };
        self.shadow
            .samplers
            .objects
            .get(&id)
            .map_or(Param::Null, |params| params_value(params, parameter))
    }

    /// `getShaderPrecisionFormat`: `None` with `INVALID_ENUM` for a bad
    /// shader or precision type (WebGL 1 §5.14.9); `None` without an error
    /// on a lost context.
    pub(crate) fn shader_precision_format(
        &mut self,
        shader: u32,
        precision: u32,
    ) -> Option<super::PrecisionFormat> {
        if !self.live() {
            return None;
        }
        let Some((range, bits)) = self.limits.precision(shader, precision) else {
            self.error(ErrorCode::InvalidEnum);
            return None;
        };
        Some(super::PrecisionFormat {
            range,
            precision: bits,
        })
    }

    /// `SAMPLER_BINDING`: the sampler of the active unit.
    pub(super) fn sampler_binding(&self) -> Param {
        self.shadow
            .samplers
            .units
            .get(self.shadow.textures.active as usize)
            .copied()
            .flatten()
            .map_or(Param::Null, |id| Param::Object(ObjectKind::Sampler, id))
    }

    /// The sampling parameters of `unit` for a texture with `texture`'s
    /// parameters: the bound sampler's, else the texture's.
    pub(super) fn sampling(&self, unit: u32, texture: &Params) -> Params {
        self.shadow
            .samplers
            .units
            .get(unit as usize)
            .copied()
            .flatten()
            .and_then(|id| self.shadow.samplers.objects.get(&id))
            .copied()
            .unwrap_or(*texture)
    }
}
