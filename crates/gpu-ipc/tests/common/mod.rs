//! The helpers that the codec tests share: the id table, the record builders and a
//! `Ready` message.

#![allow(dead_code, reason = "each test file uses a part of the helpers")]

use std::collections::HashSet;

use swb_gpu_ipc::{
    Command, Error, Extension, ExtensionSet, FormatSamples, IdKind, Ids, Limit, LimitValues,
    Precision, Ready, RenderbufferFormat, ShaderKind,
};

/// The ids of a test: a set that the commands change as the GPU process
/// would (creates add, deletes remove).
#[derive(Default)]
pub(crate) struct Table(HashSet<(IdKind, u32)>);

impl Ids for Table {
    fn contains(&self, kind: IdKind, id: u32) -> bool {
        self.0.contains(&(kind, id))
    }
}

impl Table {
    pub(crate) fn with(entries: &[(IdKind, u32)]) -> Table {
        Table(entries.iter().copied().collect())
    }

    pub(crate) fn apply(&mut self, command: &Command<'_>) {
        let created = match command {
            Command::CreateBuffer { buffer } => Some((IdKind::Buffer, *buffer)),
            Command::CreateTexture { texture } => Some((IdKind::Texture, *texture)),
            Command::CreateFramebuffer { framebuffer } => Some((IdKind::Framebuffer, *framebuffer)),
            Command::CreateShader { shader, .. } => Some((IdKind::Shader, *shader)),
            Command::CreateProgram { program } => Some((IdKind::Program, *program)),
            Command::CreateVertexArray { vertex_array } => {
                Some((IdKind::VertexArray, *vertex_array))
            }
            Command::CreateSampler { sampler } => Some((IdKind::Sampler, *sampler)),
            Command::CreateRenderbuffer { renderbuffer } => {
                Some((IdKind::Renderbuffer, *renderbuffer))
            }
            Command::CreateQuery { query } => Some((IdKind::Query, *query)),
            _ => None,
        };
        if let Some(entry) = created {
            self.0.insert(entry);
        }
        let deleted = match command {
            Command::DeleteBuffer { buffer } => Some((IdKind::Buffer, *buffer)),
            Command::DeleteShader { shader } => Some((IdKind::Shader, *shader)),
            Command::DeleteVertexArray { vertex_array } => {
                Some((IdKind::VertexArray, *vertex_array))
            }
            Command::DeleteSampler { sampler } => Some((IdKind::Sampler, *sampler)),
            Command::DeleteRenderbuffer { renderbuffer } => {
                Some((IdKind::Renderbuffer, *renderbuffer))
            }
            Command::DeleteQuery { query } => Some((IdKind::Query, *query)),
            _ => None,
        };
        if let Some(entry) = deleted {
            self.0.remove(&entry);
        }
    }
}

/// The check of a hostile case's error.
pub(crate) type Matcher = fn(&Error) -> bool;

/// The ids that exist before `all_commands` runs.
pub(crate) fn initial_ids() -> Table {
    Table::with(&[
        (IdKind::Context, 1),
        (IdKind::Uniform, 0),
        (IdKind::Uniform, 1),
    ])
}

/// A record of `op` with `payload`, its header's length being `announced`.
pub(crate) fn record(op: u32, announced: u32, payload: &[u8]) -> Vec<u8> {
    let mut bytes = op.to_le_bytes().to_vec();
    bytes.extend_from_slice(&announced.to_le_bytes());
    bytes.extend_from_slice(payload);
    bytes
}

/// The payload of `words`, each a little-endian `u32`.
pub(crate) fn words(words: &[u32]) -> Vec<u8> {
    words.iter().flat_map(|w| w.to_le_bytes()).collect()
}

/// A well-formed record of `words`.
pub(crate) fn rec(op: u32, payload: &[u32]) -> Vec<u8> {
    let payload = words(payload);
    record(op, payload.len() as u32, &payload)
}

pub(crate) fn rec_bytes(op: u32, payload: &[u8]) -> Vec<u8> {
    record(op, payload.len() as u32, payload)
}

pub(crate) fn ready() -> Ready {
    Ready {
        vendor: "Mesa".to_owned(),
        renderer: "llvmpipe".to_owned(),
        version: "OpenGL ES 3.2".to_owned(),
        glsl: "OpenGL ES GLSL ES 3.20".to_owned(),
        robust_access: true,
        limits: vec![
            Limit {
                pname: 0x0D3A,
                values: LimitValues::Integer([16384, 16384]),
            },
            Limit {
                pname: 0x8D6B,
                values: LimitValues::Integer([i64::from(u32::MAX), 0]),
            },
            Limit {
                pname: 0x846E,
                values: LimitValues::Float([1.0, 255.0]),
            },
        ],
        precisions: vec![Precision {
            shader: ShaderKind::Fragment,
            precision: 0x8DF2,
            range: [127, 127],
            bits: 23,
        }],
        samples: vec![
            FormatSamples {
                format: RenderbufferFormat::Rgba8,
                counts: vec![8, 4, 2],
            },
            FormatSamples {
                format: RenderbufferFormat::Rgba32ui,
                counts: Vec::new(),
            },
        ],
        extensions: ExtensionSet::EMPTY
            .with(Extension::ColorBufferFloat)
            .with(Extension::CompressedTextureS3tc),
        max_anisotropy: 16.0,
    }
}
