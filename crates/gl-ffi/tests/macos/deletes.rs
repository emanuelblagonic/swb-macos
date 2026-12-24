//! Driver tests of images that are deleted while a framebuffer has them,
//! and of clears of sRGB images, on macOS (ADR 0181 section 6,
//! `mac/deletes.rs`): the framebuffer keeps the image and draws into it,
//! and the cleared color is encoded. Apple's accelerated renderer does
//! both wrongly without the layer's draw into its own framebuffer: run
//! these tests on it too (`SWB_DRIVER_TESTS_ON_GPU=1`).

use swb_gl_ffi::{
    Bytes, BytesMut, Framebuffer, GL_COLOR_ATTACHMENT0, GL_COLOR_BUFFER_BIT, GL_DRAW_FRAMEBUFFER,
    GL_FRAMEBUFFER, GL_FRAMEBUFFER_COMPLETE, GL_NEAREST, GL_NO_ERROR, GL_READ_FRAMEBUFFER, GL_RGBA,
    GL_RGBA8, GL_SCISSOR_TEST, GL_TEXTURE_2D, GL_TEXTURE_2D_ARRAY, GL_TRIANGLES, GL_UNSIGNED_BYTE,
    GlContext, PixelLayout, Renderbuffer, Texture,
};

use super::{context, program};

const GL_RGBA4: u32 = 0x8056;
const GL_RASTERIZER_DISCARD: u32 = 0x8C89;
const GL_SRGB8_ALPHA8: u32 = 0x8C43;
const GL_TEXTURE_BASE_LEVEL: u32 = 0x813C;
const SIDE: u32 = 4;
const RED: [u8; 4] = [255, 0, 0, 255];
const GREEN: [u8; 4] = [0, 255, 0, 255];
const BLUE: [u8; 4] = [0, 0, 255, 255];

/// An image that a framebuffer can have.
enum Image {
    Renderbuffer(Renderbuffer),
    Texture(Texture),
}

/// The kinds of images of the tests.
#[derive(Clone, Copy, Debug)]
enum Kind {
    Renderbuffer(u32),
    Texture,
    Layer,
}

/// A new image of `kind` at `COLOR_ATTACHMENT0` of a new framebuffer, which
/// stays bound. The image stays bound to its own binding too.
fn attached(gl: &mut GlContext, kind: Kind) -> (Framebuffer, Image) {
    let framebuffer = gl.create_framebuffer().expect("framebuffer");
    gl.bind_framebuffer(GL_FRAMEBUFFER, Some(&framebuffer))
        .expect("bind");
    let (point, side) = (GL_COLOR_ATTACHMENT0, SIDE as i32);
    let image = match kind {
        Kind::Renderbuffer(format) => {
            let renderbuffer = gl.create_renderbuffer().expect("renderbuffer");
            gl.bind_renderbuffer(Some(&renderbuffer)).expect("bind");
            gl.renderbuffer_storage(0, format, side, side)
                .expect("storage");
            gl.framebuffer_renderbuffer(GL_FRAMEBUFFER, point, Some(&renderbuffer))
                .expect("attach");
            Image::Renderbuffer(renderbuffer)
        }
        Kind::Texture => {
            let texture = gl.create_texture().expect("texture");
            gl.bind_texture(GL_TEXTURE_2D, Some(&texture))
                .expect("bind");
            let (format, kind, tight) = (GL_RGBA, GL_UNSIGNED_BYTE, PixelLayout::TIGHT);
            let none = None::<Bytes<'_>>;
            gl.tex_image_2d(
                GL_TEXTURE_2D,
                0,
                GL_RGBA8,
                [SIDE; 2],
                format,
                kind,
                &tight,
                none,
            )
            .expect("image");
            gl.framebuffer_texture_2d(GL_FRAMEBUFFER, point, GL_TEXTURE_2D, Some(&texture), 0)
                .expect("attach");
            Image::Texture(texture)
        }
        Kind::Layer => {
            let texture = gl.create_texture().expect("texture");
            gl.bind_texture(GL_TEXTURE_2D_ARRAY, Some(&texture))
                .expect("bind");
            gl.tex_storage_3d(GL_TEXTURE_2D_ARRAY, 1, GL_RGBA8, [side, side, 2])
                .expect("storage");
            gl.framebuffer_texture_layer(GL_FRAMEBUFFER, point, Some(&texture), 0, 1)
                .expect("attach");
            Image::Texture(texture)
        }
    };
    assert_eq!(
        gl.check_framebuffer_status(GL_FRAMEBUFFER).expect("status"),
        GL_FRAMEBUFFER_COMPLETE
    );
    (framebuffer, image)
}

/// `glDeleteTextures` or `glDeleteRenderbuffers`.
fn delete(gl: &mut GlContext, image: Image) {
    match image {
        Image::Renderbuffer(renderbuffer) => gl.delete_renderbuffer(renderbuffer),
        Image::Texture(texture) => gl.delete_texture(texture),
    }
    .expect("delete");
}

/// Clears the bound draw framebuffer with `color`.
fn clear(gl: &mut GlContext, color: [u8; 4]) {
    gl.clear_color(color.map(|value| f32::from(value) / 255.0))
        .expect("color");
    gl.clear(GL_COLOR_BUFFER_BIT).expect("clear");
}

/// The RGBA bytes of all pixels of `framebuffer`.
fn read(gl: &mut GlContext, framebuffer: &Framebuffer) -> Vec<u8> {
    gl.bind_framebuffer(GL_READ_FRAMEBUFFER, Some(framebuffer))
        .expect("bind");
    let mut pixels = vec![0u8; (SIDE * SIDE * 4) as usize];
    let (format, kind, tight) = (GL_RGBA, GL_UNSIGNED_BYTE, PixelLayout::TIGHT);
    let out = BytesMut::Slice(&mut pixels);
    gl.read_pixels(0, 0, SIDE, SIDE, format, kind, &tight, out)
        .expect("read");
    pixels
}

/// All pixels of one color.
fn all(color: [u8; 4]) -> Vec<u8> {
    color.repeat((SIDE * SIDE) as usize)
}

/// The case of the conformance test `object-deletion-behaviour`: the
/// last draw before the delete went into the framebuffer of the image,
/// and so does the next one.
#[test]
fn a_framebuffer_draws_into_its_deleted_image() {
    let kinds = [
        Kind::Renderbuffer(GL_RGBA8),
        Kind::Renderbuffer(GL_RGBA4),
        Kind::Texture,
        Kind::Layer,
    ];
    for kind in kinds {
        let mut gl = context();
        let (other, _other_image) = attached(&mut gl, Kind::Texture);
        clear(&mut gl, RED);
        let (framebuffer, image) = attached(&mut gl, kind);
        clear(&mut gl, GREEN);
        gl.bind_framebuffer(GL_FRAMEBUFFER, Some(&other))
            .expect("bind");
        delete(&mut gl, image);
        assert_eq!(read(&mut gl, &other), all(RED), "{kind:?}");
        gl.bind_framebuffer(GL_FRAMEBUFFER, Some(&framebuffer))
            .expect("bind");
        let status = gl.check_framebuffer_status(GL_FRAMEBUFFER);
        assert_eq!(status.expect("status"), GL_FRAMEBUFFER_COMPLETE);
        assert_eq!(read(&mut gl, &framebuffer), all(GREEN), "{kind:?}");
        // The draws after the delete, also after a draw elsewhere.
        clear(&mut gl, BLUE);
        assert_eq!(read(&mut gl, &framebuffer), all(BLUE), "{kind:?}");
        clear(&mut gl, RED);
        assert_eq!(read(&mut gl, &framebuffer), all(RED), "{kind:?}");
        gl.bind_framebuffer(GL_FRAMEBUFFER, Some(&other))
            .expect("bind");
        clear(&mut gl, BLUE);
        gl.bind_framebuffer(GL_FRAMEBUFFER, Some(&framebuffer))
            .expect("bind");
        assert_eq!(read(&mut gl, &framebuffer), all(RED), "{kind:?}");
        clear(&mut gl, GREEN);
        assert_eq!(read(&mut gl, &framebuffer), all(GREEN), "{kind:?}");
        assert_eq!(read(&mut gl, &other), all(BLUE), "{kind:?}");
        assert_eq!(gl.get_error().expect("error"), GL_NO_ERROR);
    }
}

/// Two images in a row, and an image that two framebuffers have.
#[test]
fn several_deleted_images_stay_with_their_framebuffers() {
    let mut gl = context();
    let (first, first_image) = attached(&mut gl, Kind::Texture);
    clear(&mut gl, RED);
    let (second, second_image) = attached(&mut gl, Kind::Renderbuffer(GL_RGBA8));
    clear(&mut gl, GREEN);
    let Image::Renderbuffer(shared) = &second_image else {
        unreachable!("a renderbuffer");
    };
    let third = gl.create_framebuffer().expect("framebuffer");
    gl.bind_framebuffer(GL_FRAMEBUFFER, Some(&third))
        .expect("bind");
    gl.framebuffer_renderbuffer(GL_FRAMEBUFFER, GL_COLOR_ATTACHMENT0, Some(shared))
        .expect("attach");
    let (other, _other_image) = attached(&mut gl, Kind::Texture);
    gl.bind_framebuffer(GL_FRAMEBUFFER, Some(&second))
        .expect("bind");
    clear(&mut gl, GREEN);
    gl.bind_framebuffer(GL_FRAMEBUFFER, Some(&other))
        .expect("bind");
    delete(&mut gl, first_image);
    delete(&mut gl, second_image);
    gl.bind_framebuffer(GL_FRAMEBUFFER, Some(&second))
        .expect("bind");
    clear(&mut gl, BLUE);
    assert_eq!(read(&mut gl, &second), all(BLUE));
    // The other framebuffer of the same image shows the same pixels.
    assert_eq!(read(&mut gl, &third), all(BLUE));
    gl.bind_framebuffer(GL_FRAMEBUFFER, Some(&third))
        .expect("bind");
    clear(&mut gl, RED);
    assert_eq!(read(&mut gl, &second), all(RED));
    gl.bind_framebuffer(GL_FRAMEBUFFER, Some(&first))
        .expect("bind");
    assert_eq!(read(&mut gl, &first), all(RED));
    clear(&mut gl, GREEN);
    assert_eq!(read(&mut gl, &first), all(GREEN));
    assert_eq!(gl.get_error().expect("error"), GL_NO_ERROR);
}

/// The layer's own draw after a delete works with every state of the
/// page, and leaves that state: the scissor test and its box, the color
/// mask, the rasterizer discard, the bound framebuffers and the bound
/// renderbuffer.
#[test]
fn a_delete_keeps_the_state_of_the_page() {
    let mut gl = context();
    let (other, other_image) = attached(&mut gl, Kind::Renderbuffer(GL_RGBA8));
    clear(&mut gl, RED);
    let (framebuffer, image) = attached(&mut gl, Kind::Texture);
    clear(&mut gl, GREEN);
    gl.bind_framebuffer(GL_FRAMEBUFFER, Some(&other))
        .expect("bind");
    let Image::Renderbuffer(bound) = &other_image else {
        unreachable!("a renderbuffer");
    };
    gl.bind_renderbuffer(Some(bound)).expect("bind");
    gl.enable(GL_SCISSOR_TEST).expect("enable");
    gl.scissor(1, 1, 2, 2).expect("scissor");
    gl.color_mask([true, false, true, true]).expect("mask");
    gl.enable(GL_RASTERIZER_DISCARD).expect("enable");
    // The first delete of the context makes the layer's framebuffer.
    delete(&mut gl, image);
    assert_eq!(gl.get_error().expect("error"), GL_NO_ERROR);
    // The discard is on: a clear still writes, a draw would not. The
    // clear goes to the bound framebuffer, inside the box, without green.
    gl.disable(GL_RASTERIZER_DISCARD).expect("disable");
    clear(&mut gl, [255, 255, 255, 255]);
    let pixels = read(&mut gl, &other);
    for y in 0..SIDE {
        for x in 0..SIDE {
            let at = ((y * SIDE + x) * 4) as usize;
            let inside = (1..3).contains(&x) && (1..3).contains(&y);
            let want = if inside { [255, 0, 255, 255] } else { RED };
            assert_eq!(pixels[at..at + 4], want, "pixel {x}, {y}");
        }
    }
    // The bound renderbuffer is the page's: new storage changes the image
    // of its framebuffer.
    gl.renderbuffer_storage(0, GL_RGBA8, 2, 2).expect("storage");
    gl.disable(GL_SCISSOR_TEST).expect("disable");
    gl.color_mask([true; 4]).expect("mask");
    clear(&mut gl, BLUE);
    gl.bind_framebuffer(GL_READ_FRAMEBUFFER, Some(&other))
        .expect("bind");
    let mut small = vec![0u8; 16];
    let (format, kind, tight) = (GL_RGBA, GL_UNSIGNED_BYTE, PixelLayout::TIGHT);
    gl.read_pixels(
        0,
        0,
        2,
        2,
        format,
        kind,
        &tight,
        BytesMut::Slice(&mut small),
    )
    .expect("read");
    assert_eq!(small, BLUE.repeat(4));
    // The framebuffer of the deleted image draws as before.
    gl.bind_framebuffer(GL_FRAMEBUFFER, Some(&framebuffer))
        .expect("bind");
    assert_eq!(read(&mut gl, &framebuffer), all(GREEN));
    clear(&mut gl, RED);
    assert_eq!(read(&mut gl, &framebuffer), all(RED));
    assert_eq!(gl.get_error().expect("error"), GL_NO_ERROR);
}

/// What happens between the clear of an sRGB image and the read.
#[derive(Clone, Copy, Debug)]
enum Between {
    Nothing,
    DeleteTexture,
    DeleteRenderbuffer,
    DeleteFramebuffer,
    LinearClear,
    LinearClearOfANewFramebuffer,
    LinearClearBuffer,
    LinearClearInRectangle,
    SrgbThenLinearClear,
    MixedClear,
    LinearDraw,
    LinearBlit,
    LinearImageAtTheSameFramebuffer,
    LinearImageThroughTheReadBinding,
    CopyIntoLinearTexture,
    MipmapsFromLevel1,
}

/// The values of the clears: an sRGB image stores 124, 188 and 231, a
/// linear one 51, 128 and 204.
const VALUES: [f32; 4] = [0.2, 0.5, 0.8, 1.0];
const ENCODED: [u8; 4] = [124, 188, 231, 255];
const GL_COLOR: u32 = 0x1800;

/// The framebuffers of [`clears_of_srgb_images_are_encoded`].
struct Scene {
    /// A framebuffer with an sRGB image, which was cleared last and is
    /// bound.
    srgb: (Framebuffer, Image),
    /// Another one.
    other: (Framebuffer, Image),
    /// Two framebuffers with linear images.
    linear: (Framebuffer, Image),
    unused: (Framebuffer, Image),
}

fn bind(gl: &mut GlContext, framebuffer: &Framebuffer) {
    gl.bind_framebuffer(GL_FRAMEBUFFER, Some(framebuffer))
        .expect("bind");
}

fn texture_of(image: &Image) -> &Texture {
    let Image::Texture(texture) = image else {
        unreachable!("a texture");
    };
    texture
}

/// Attaches `image` to `COLOR_ATTACHMENT0 + index` of the bound framebuffer.
fn attach(gl: &mut GlContext, index: u32, image: &Image) {
    let (target, point) = (GL_FRAMEBUFFER, GL_COLOR_ATTACHMENT0 + index);
    match image {
        Image::Texture(t) => gl.framebuffer_texture_2d(target, point, GL_TEXTURE_2D, Some(t), 0),
        Image::Renderbuffer(r) => gl.framebuffer_renderbuffer(target, point, Some(r)),
    }
    .expect("attach");
}

/// A draw of `GREEN` into all pixels of the bound framebuffer.
fn draw_green(gl: &mut GlContext) {
    let vertex = "#version 300 es
        void main() {
            vec2 p = vec2(gl_VertexID == 1 ? 3.0 : -1.0, gl_VertexID == 2 ? 3.0 : -1.0);
            gl_Position = vec4(p, 0.0, 1.0);
        }
        ";
    let fragment = "#version 300 es
        precision highp float;
        out vec4 color;
        void main() { color = vec4(0.0, 1.0, 0.0, 1.0); }
        ";
    let program = program(gl, vertex, fragment);
    gl.use_program(Some(&program)).expect("program");
    gl.viewport(0, 0, SIDE as i32, SIDE as i32)
        .expect("viewport");
    gl.draw_arrays(GL_TRIANGLES, 0, 3).expect("draw");
}

/// Does `between`; the sRGB framebuffer comes back.
fn happen(gl: &mut GlContext, scene: Scene, between: Between) -> Framebuffer {
    let (srgb, other, linear) = (&scene.srgb, &scene.other, &scene.linear);
    match between {
        Between::Nothing => {}
        Between::DeleteTexture | Between::DeleteRenderbuffer => delete(gl, scene.unused.1),
        Between::DeleteFramebuffer => gl.delete_framebuffer(scene.unused.0).expect("delete"),
        Between::LinearClear => {
            bind(gl, &linear.0);
            clear(gl, GREEN);
        }
        Between::LinearClearOfANewFramebuffer => {
            let empty = gl.create_framebuffer().expect("framebuffer");
            bind(gl, &empty);
            attach(gl, 0, &linear.1);
            clear(gl, GREEN);
        }
        Between::LinearClearBuffer => {
            bind(gl, &linear.0);
            gl.clear_buffer_float(GL_COLOR, 0, &[0.0, 1.0, 0.0, 1.0])
                .expect("clear");
        }
        Between::LinearClearInRectangle => {
            bind(gl, &linear.0);
            gl.enable(GL_SCISSOR_TEST).expect("enable");
            gl.scissor(0, 0, 1, 1).expect("scissor");
            clear(gl, GREEN);
        }
        Between::SrgbThenLinearClear => {
            bind(gl, &other.0);
            clear(gl, GREEN);
            bind(gl, &linear.0);
            clear(gl, GREEN);
        }
        Between::LinearDraw => {
            bind(gl, &linear.0);
            draw_green(gl);
            assert_eq!(read(gl, &linear.0), all(GREEN));
        }
        Between::LinearBlit => {
            gl.bind_framebuffer(GL_READ_FRAMEBUFFER, Some(&scene.unused.0))
                .expect("bind");
            gl.bind_framebuffer(GL_DRAW_FRAMEBUFFER, Some(&linear.0))
                .expect("bind");
            let rect = [0, 0, SIDE as i32, SIDE as i32];
            gl.blit(rect, rect, GL_COLOR_BUFFER_BIT, GL_NEAREST)
                .expect("blit");
        }
        Between::LinearImageAtTheSameFramebuffer => {
            attach(gl, 0, &linear.1);
            clear(gl, GREEN);
            attach(gl, 0, &srgb.1);
        }
        Between::LinearImageThroughTheReadBinding => {
            let point = GL_COLOR_ATTACHMENT0;
            let image = Some(texture_of(&linear.1));
            gl.framebuffer_texture_2d(GL_READ_FRAMEBUFFER, point, GL_TEXTURE_2D, image, 0)
                .expect("attach");
            clear(gl, GREEN);
            attach(gl, 0, &srgb.1);
        }
        Between::CopyIntoLinearTexture => {
            // The draw framebuffer stays the cleared one: the clear comes
            // again after the change of the read framebuffer.
            gl.bind_texture(GL_TEXTURE_2D, Some(texture_of(&linear.1)))
                .expect("bind");
            gl.bind_framebuffer(GL_READ_FRAMEBUFFER, Some(&scene.unused.0))
                .expect("bind");
            gl.clear_color(VALUES).expect("color");
            gl.clear(GL_COLOR_BUFFER_BIT).expect("clear");
            gl.copy_tex_sub_image_2d(GL_TEXTURE_2D, 0, [0; 2], [0; 2], [SIDE; 2])
                .expect("copy");
        }
        Between::MipmapsFromLevel1 => {
            let texture = gl.create_texture().expect("texture");
            gl.bind_texture(GL_TEXTURE_2D, Some(&texture))
                .expect("bind");
            gl.tex_storage_2d(GL_TEXTURE_2D, 3, GL_RGBA8, SIDE as i32, SIDE as i32)
                .expect("storage");
            gl.tex_parameteri(GL_TEXTURE_2D, GL_TEXTURE_BASE_LEVEL, 1)
                .expect("base level");
            gl.generate_mipmap(GL_TEXTURE_2D).expect("mipmaps");
        }
        Between::MixedClear => {
            bind(gl, &other.0);
            attach(gl, 1, &linear.1);
            gl.draw_buffers(&[GL_COLOR_ATTACHMENT0, GL_COLOR_ATTACHMENT0 + 1])
                .expect("draw buffers");
            gl.clear_color(VALUES).expect("color");
            gl.clear(GL_COLOR_BUFFER_BIT).expect("clear");
            bind(gl, &linear.0);
            assert_eq!(read(gl, &linear.0)[..4], [51, 128, 204, 255]);
            clear(gl, GREEN);
            assert_eq!(read(gl, &other.0)[..4], ENCODED);
        }
    }
    scene.srgb.0
}

/// A color that a clear stores in an sRGB image is encoded, whatever comes
/// after the clear (`mac/deletes.rs`).
#[test]
fn clears_of_srgb_images_are_encoded() {
    let all_between = [
        Between::Nothing,
        Between::DeleteTexture,
        Between::DeleteRenderbuffer,
        Between::DeleteFramebuffer,
        Between::LinearClear,
        Between::LinearClearOfANewFramebuffer,
        Between::LinearClearBuffer,
        Between::LinearClearInRectangle,
        Between::SrgbThenLinearClear,
        Between::MixedClear,
        Between::LinearDraw,
        Between::LinearBlit,
        Between::LinearImageAtTheSameFramebuffer,
        Between::LinearImageThroughTheReadBinding,
        Between::CopyIntoLinearTexture,
        Between::MipmapsFromLevel1,
    ];
    let mut wrong = Vec::new();
    for by_buffer in [false, true] {
        for between in all_between {
            let mut gl = context();
            let unused = match between {
                Between::DeleteRenderbuffer => Kind::Renderbuffer(GL_RGBA8),
                _ => Kind::Texture,
            };
            let unused = attached(&mut gl, unused);
            let linear = attached(&mut gl, Kind::Texture);
            clear(&mut gl, RED);
            let other = attached(&mut gl, Kind::Renderbuffer(GL_SRGB8_ALPHA8));
            let srgb = attached(&mut gl, Kind::Renderbuffer(GL_SRGB8_ALPHA8));
            if by_buffer {
                gl.clear_buffer_float(GL_COLOR, 0, &VALUES).expect("clear");
            } else {
                gl.clear_color(VALUES).expect("color");
                gl.clear(GL_COLOR_BUFFER_BIT).expect("clear");
            }
            let scene = Scene {
                srgb,
                other,
                linear,
                unused,
            };
            let srgb = happen(&mut gl, scene, between);
            assert_eq!(gl.get_error().expect("error"), GL_NO_ERROR);
            let got = read(&mut gl, &srgb);
            let near = |(a, b): (&u8, &u8)| a.abs_diff(*b) <= 1;
            if !got.iter().zip(&all(ENCODED)).all(near) {
                wrong.push(format!("{between:?} {by_buffer}: {:?}", &got[..4]));
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}
