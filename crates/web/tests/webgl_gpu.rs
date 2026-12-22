//! WebGL 2 through a real GPU process on llvmpipe (M23 step 5a3b, ADR 0060
//! section 11): a page's calls of this step (a program through the checker
//! with float, unsigned and matrix uniforms, a shader detached after the
//! link, a float texture parameter, a texture array from a 2D
//! canvas with `UNPACK_FLIP_Y_WEBGL`, a depth texture and a framebuffer, an
//! indexed draw) recorded by the context, run by `swb --gpu-process`, and
//! the presented pixels compared with the expected colors.
//!
//! The GPU process is the `swb` binary next to the test binary's directory
//! (`target/<profile>/swb`), which `just test-webgl` builds with the feature
//! `webgl` first. Run with `just check-webgl` (it needs EGL and llvmpipe).

#![cfg(feature = "webgl")]
#![allow(clippy::unwrap_used, reason = "the setup of test runtimes")]

mod common;

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use swb_gpu_ipc::{
    Channel, Command, ContextAttributes, Data, Event, GpuHost, HostError, Ready, TEST_DEADLINE,
};
use swb_web::{ClockMode, GpuSink, HostBudget};

use common::{TestDocument, answer, load_with};

const RED: [u8; 4] = [255, 0, 0, 255];
const BLUE: [u8; 4] = [0, 0, 255, 255];

/// The page's channel, with the ids of the contexts that it made.
struct Spy {
    channel: Channel,
    contexts: Vec<u32>,
}

impl GpuSink for Spy {
    fn ready(&mut self) -> Result<Option<Arc<Ready>>, HostError> {
        self.channel.ready().map(Some)
    }

    fn create_context(
        &mut self,
        attributes: ContextAttributes,
        width: u32,
        height: u32,
    ) -> Result<u32, HostError> {
        let id = self.channel.create_context(attributes, width, height)?;
        self.contexts.push(id);
        Ok(id)
    }

    fn resize(&mut self, context: u32, width: u32, height: u32) -> Result<(), HostError> {
        self.channel.resize(context, width, height)
    }

    fn destroy_context(&mut self, context: u32) -> Result<(), HostError> {
        self.channel.destroy_context(context)
    }

    fn record(&mut self, context: u32, command: &Command<'_>) -> Result<(), HostError> {
        self.channel.record(context, command)
    }

    fn transfer(&mut self, bytes: &[u8]) -> Result<Data<'static>, HostError> {
        self.channel.transfer(bytes)
    }

    fn flush(&mut self) -> Result<(), HostError> {
        self.channel.flush().map(drop)
    }

    fn is_lost(&self, context: u32) -> bool {
        self.channel.is_lost(context)
    }
}

/// The page's script: a shadow-like pass into a depth texture, then a quad
/// that samples a texture array from a 2D canvas (red above, blue below;
/// flipped at the upload), turned by a matrix (given transposed), with a
/// tint and an unsigned factor.
const SCRIPT: &str = r"(() => {
  const canvas = document.getElementById('c');
  const gl = canvas.getContext('webgl2', {antialias: false, preserveDrawingBuffer: true});
  const shader = (type, src) => { const s = gl.createShader(type); gl.shaderSource(s, src); gl.compileShader(s); return s; };
  const p = gl.createProgram();
  const vs = shader(gl.VERTEX_SHADER, `#version 300 es
    layout(location = 0) in vec2 position;
    uniform mat2 turn;
    out vec2 uv;
    void main() { uv = position * 0.5 + 0.5; gl_Position = vec4(turn * position, 0.5, 1.0); }`);
  gl.attachShader(p, vs);
  gl.attachShader(p, shader(gl.FRAGMENT_SHADER, `#version 300 es
    precision highp float;
    uniform highp sampler2DArray atlas;
    uniform vec4 tint;
    uniform uint factor;
    in vec2 uv;
    out vec4 color;
    void main() { color = texture(atlas, vec3(uv, 0.0)) * tint * float(factor); }`));
  gl.linkProgram(p);
  // A linked program keeps working without its shaders.
  gl.detachShader(p, vs);
  gl.deleteShader(vs);
  const out = [gl.getProgramParameter(p, gl.LINK_STATUS), gl.getProgramInfoLog(p)];
  gl.useProgram(p);
  // A quarter turn, row after row: (0 -1; 1 0).
  gl.uniformMatrix2fv(gl.getUniformLocation(p, 'turn'), true, [0, -1, 1, 0]);
  gl.uniform4fv(gl.getUniformLocation(p, 'tint'), [1, 1, 1, 1]);
  gl.uniform1ui(gl.getUniformLocation(p, 'factor'), 1);
  const image = document.createElement('canvas');
  image.width = 2; image.height = 2;
  const g = image.getContext('2d');
  g.fillStyle = 'rgb(255, 0, 0)'; g.fillRect(0, 0, 2, 1);
  g.fillStyle = 'rgb(0, 0, 255)'; g.fillRect(0, 1, 2, 1);
  const atlas = gl.createTexture();
  gl.bindTexture(gl.TEXTURE_2D_ARRAY, atlas);
  gl.texStorage3D(gl.TEXTURE_2D_ARRAY, 1, gl.RGBA8, 2, 2, 1);
  gl.pixelStorei(gl.UNPACK_FLIP_Y_WEBGL, true);
  gl.texSubImage3D(gl.TEXTURE_2D_ARRAY, 0, 0, 0, 0, 2, 2, 1, gl.RGBA, gl.UNSIGNED_BYTE, image);
  gl.texParameteri(gl.TEXTURE_2D_ARRAY, gl.TEXTURE_MIN_FILTER, gl.NEAREST);
  gl.texParameteri(gl.TEXTURE_2D_ARRAY, gl.TEXTURE_MAG_FILTER, gl.NEAREST);
  gl.texParameterf(gl.TEXTURE_2D_ARRAY, gl.TEXTURE_MAX_LOD, 0.5);
  const vertices = gl.createBuffer();
  gl.bindBuffer(gl.ARRAY_BUFFER, vertices);
  gl.bufferData(gl.ARRAY_BUFFER, new Float32Array([-1, -1, 1, -1, 1, 1, -1, 1]), gl.STATIC_DRAW);
  gl.enableVertexAttribArray(0);
  gl.vertexAttribPointer(0, 2, gl.FLOAT, false, 8, 0);
  const indices = gl.createBuffer();
  gl.bindBuffer(gl.ELEMENT_ARRAY_BUFFER, indices);
  gl.bufferData(gl.ELEMENT_ARRAY_BUFFER, new Uint16Array([0, 1, 2, 0, 2, 3]), gl.STATIC_DRAW);
  const depth = gl.createTexture();
  gl.activeTexture(gl.TEXTURE1);
  gl.bindTexture(gl.TEXTURE_2D, depth);
  gl.texStorage2D(gl.TEXTURE_2D, 1, gl.DEPTH_COMPONENT24, 4, 4);
  gl.activeTexture(gl.TEXTURE0);
  const shadow = gl.createFramebuffer();
  gl.bindFramebuffer(gl.FRAMEBUFFER, shadow);
  gl.framebufferTexture2D(gl.FRAMEBUFFER, gl.DEPTH_ATTACHMENT, gl.TEXTURE_2D, depth, 0);
  gl.drawBuffers([gl.NONE]); gl.readBuffer(gl.NONE);
  out.push(gl.checkFramebufferStatus(gl.FRAMEBUFFER));
  gl.enable(gl.DEPTH_TEST);
  gl.viewport(0, 0, 4, 4);
  gl.clear(gl.DEPTH_BUFFER_BIT);
  gl.drawElements(gl.TRIANGLES, 6, gl.UNSIGNED_SHORT, 0);
  gl.bindFramebuffer(gl.FRAMEBUFFER, null);
  gl.disable(gl.DEPTH_TEST);
  gl.clear(gl.COLOR_BUFFER_BIT);
  gl.drawElements(gl.TRIANGLES, 6, gl.UNSIGNED_SHORT, 0);
  out.push(gl.getError());
  return out;
})()";

#[test]
fn a_page_draws_through_the_gpu_process() {
    let host = GpuHost::for_tests(None, TEST_DEADLINE);
    let spy = Rc::new(RefCell::new(Spy {
        channel: Channel::new(&host),
        contexts: Vec::new(),
    }));
    let mut doc = TestDocument::parsing("<!DOCTYPE html><canvas id=c width=4 height=4></canvas>");
    doc.canvases = Some(swb_canvas::DocumentCanvasState::default());
    let mut rt = load_with(doc, false, ClockMode::Virtual);
    let sink: Rc<RefCell<dyn GpuSink>> = spy.clone();
    rt.set_webgl_sink(sink, Arc::new(HostBudget::default()));
    assert_eq!(
        answer(&mut rt, SCRIPT),
        serde_json::json!([true, "", 0x8CD5, 0])
    );
    let mut spy = spy.borrow_mut();
    let context = *spy.contexts.first().unwrap();
    let sequence = spy.channel.present(context).unwrap();
    spy.channel.wait_presented(context, sequence).unwrap();
    let mut frame = vec![0u8; 4 * 4 * 4];
    spy.channel.read_frame(context, &mut frame).unwrap();
    let events = spy.channel.take_events();
    assert!(
        !events.iter().any(|e| matches!(
            e,
            Event::ProgramFailed { .. } | Event::Errors { .. } | Event::ContextLost { .. }
        )),
        "{events:?}"
    );
    let pixel = |x: usize, y: usize| -> [u8; 4] {
        let i = (y * 4 + x) * 4;
        frame[i..i + 4].try_into().unwrap()
    };
    // The frame is top row first. The flipped upload puts the canvas's red
    // row at the texture's last row (the top of a quad shown as is); the
    // quarter turn (x' = -y, y' = x) shows the quad's top at the left. A
    // matrix taken without its transposition would show red at the right,
    // an upload without the flip blue at the left.
    for y in 0..4 {
        assert_eq!(pixel(0, y), RED, "left, y {y}: {frame:?}");
        assert_eq!(pixel(1, y), RED);
        assert_eq!(pixel(2, y), BLUE);
        assert_eq!(pixel(3, y), BLUE, "right, y {y}");
    }
}
