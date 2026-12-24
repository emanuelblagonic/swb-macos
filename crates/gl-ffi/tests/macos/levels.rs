//! Driver tests of the mipmap levels on macOS (ADR 0181 section 6): a
//! texture with a base level above 0 is sampled after it gets an image
//! below that level, and `glGenerateMipmap` derives the levels from the
//! base level to the maximum level only, from the base level
//! (`mac/levels.rs`). Apple's accelerated renderer derives every level
//! from level 0 without the layer: run these tests on it too
//! (`SWB_DRIVER_TESTS_ON_GPU=1`).

use swb_gl_ffi::{
    Buffer, Bytes, Framebuffer, GL_COLOR_ATTACHMENT0, GL_COLOR_BUFFER_BIT, GL_FRAMEBUFFER,
    GL_FRAMEBUFFER_COMPLETE, GL_LUMINANCE, GL_NEAREST, GL_NO_ERROR, GL_RGB8, GL_RGBA, GL_RGBA8,
    GL_TEXTURE_2D, GL_TEXTURE_2D_ARRAY, GL_TEXTURE_3D, GL_TRIANGLES, GL_UNSIGNED_BYTE, GlContext,
    PixelLayout, Program, Renderbuffer, Texture,
};

use super::{VERTEX, context, positions, program, read_rgba, target};

const GL_TEXTURE_MAG_FILTER: u32 = 0x2800;
const GL_TEXTURE_MIN_FILTER: u32 = 0x2801;
const GL_TEXTURE_BASE_LEVEL: u32 = 0x813C;
const GL_TEXTURE_MAX_LEVEL: u32 = 0x813D;
const GL_LINEAR_MIPMAP_LINEAR: i32 = 0x2703;
const GL_NEAREST_MIPMAP_NEAREST: i32 = 0x2700;
const GL_TEXTURE_CUBE_MAP: u32 = 0x8513;
const GL_TEXTURE_CUBE_MAP_POSITIVE_X: u32 = 0x8515;

/// The sized formats whose mipmaps WebGL 2 generates: (name, format).
const FORMATS: [(&str, u32); 16] = [
    ("R8", 0x8229),
    ("RG8", 0x822B),
    ("RGB8", GL_RGB8),
    ("RGB565", 0x8D62),
    ("RGBA8", GL_RGBA8),
    ("SRGB8_ALPHA8", 0x8C43),
    ("RGB5_A1", 0x8057),
    ("RGBA4", 0x8056),
    ("RGB10_A2", 0x8059),
    ("R16F", 0x822D),
    ("RG16F", 0x822F),
    ("RGBA16F", 0x881A),
    ("R32F", 0x822E),
    ("RG32F", 0x8230),
    ("RGBA32F", 0x8814),
    ("R11F_G11F_B10F", 0x8C3A),
];

/// Samples the texture with coordinates that go from 0 to 1 over 2
/// pixels: the level of detail is the one whose image has 2 pixels a
/// side.
const SAMPLE: &str = "#version 300 es
precision mediump float;
uniform sampler2D u_texture;
out vec4 color;
void main() { color = texture(u_texture, gl_FragCoord.xy / 2.0); }
";

const RED: [u8; 4] = [255, 0, 0, 255];
const GREEN: [u8; 4] = [0, 255, 0, 255];
const BLUE: [u8; 4] = [0, 0, 255, 255];
const WHITE: [u8; 4] = [255, 255, 255, 255];
const YELLOW: [u8; 4] = [255, 255, 0, 255];
const BLACK: [u8; 4] = [0, 0, 0, 255];

/// A context with an 8 x 8 target, the sampling program, a triangle over
/// the target and a texture.
struct Scene {
    gl: GlContext,
    target: Framebuffer,
    texture: Texture,
    _objects: (Renderbuffer, Program, Buffer),
}

/// A scene whose texture is bound to `texture_target`.
fn scene(texture_target: u32) -> Scene {
    let mut gl = context();
    let (framebuffer, color) = target(&gl, 8, 0);
    let program = program(&gl, VERTEX, SAMPLE);
    gl.use_program(Some(&program)).expect("use");
    let buffer = positions(&mut gl, 8, &[-1.0, -1.0, 3.0, -1.0, -1.0, 3.0]);
    let texture = gl.create_texture().expect("texture");
    gl.bind_texture(texture_target, Some(&texture))
        .expect("bind");
    Scene {
        gl,
        target: framebuffer,
        texture,
        _objects: (color, program, buffer),
    }
}

/// The letter of a color of the tests; `x` for another color.
fn letter(pixel: &[u8]) -> char {
    let colors = [
        (RED, 'R'),
        (GREEN, 'G'),
        (BLUE, 'B'),
        (WHITE, 'W'),
        (YELLOW, 'Y'),
        (BLACK, 'k'),
    ];
    colors
        .iter()
        .find(|(color, _)| color == pixel)
        .map_or('x', |(_, letter)| *letter)
}

/// The colors of the letters of `text`.
fn colors(text: &str) -> Vec<[u8; 4]> {
    let color = |letter| match letter {
        'R' => RED,
        'G' => GREEN,
        'B' => BLUE,
        'W' => WHITE,
        'Y' => YELLOW,
        _ => BLACK,
    };
    text.chars().map(color).collect()
}

impl Scene {
    fn parameter(&self, target: u32, pname: u32, value: i32) {
        self.gl
            .tex_parameteri(target, pname, value)
            .expect("parameter");
    }

    /// The base level, the maximum level and the minification filter of
    /// the texture.
    fn range(&self, target: u32, base: i32, max: i32, filter: i32) {
        self.parameter(target, GL_TEXTURE_BASE_LEVEL, base);
        self.parameter(target, GL_TEXTURE_MAX_LEVEL, max);
        self.parameter(target, GL_TEXTURE_MIN_FILTER, filter);
    }

    /// An image of `size` x `size` pixels of `color` at `level` of the
    /// image target `target`; no pixels for `None`.
    fn image(&mut self, target: u32, level: i32, size: u32, color: Option<[u8; 4]>) {
        let pixels = color.map(|c| c.repeat((size * size) as usize));
        let (format, kind, tight) = (GL_RGBA, GL_UNSIGNED_BYTE, &PixelLayout::TIGHT);
        let pixels = pixels.as_deref().map(Bytes::Slice);
        self.gl
            .tex_image_2d(
                target,
                level,
                GL_RGBA8,
                [size, size],
                format,
                kind,
                tight,
                pixels,
            )
            .expect("image");
    }

    /// An image of `size` pixels a side at `level` of the 3D or array
    /// texture, with one color for each of its `colors.len()` layers.
    fn image_3d(&mut self, target: u32, level: i32, size: u32, colors: &[[u8; 4]]) {
        let pixels: Vec<u8> = colors
            .iter()
            .flat_map(|color| color.repeat((size * size) as usize))
            .collect();
        let (format, kind, tight) = (GL_RGBA, GL_UNSIGNED_BYTE, &PixelLayout::TIGHT);
        let size = [size, size, colors.len() as u32];
        let pixels = Some(Bytes::Slice(&pixels));
        self.gl
            .tex_image_3d(target, level, GL_RGBA8, size, format, kind, tight, pixels)
            .expect("image");
    }

    /// Draws the bound 2D texture and gives the pixel at the origin of the
    /// target: black for a texture that is not complete.
    fn drawn(&mut self) -> [u8; 4] {
        let gl = &mut self.gl;
        gl.clear_color([0.5, 0.5, 0.5, 0.5]).expect("clear color");
        gl.clear(GL_COLOR_BUFFER_BIT).expect("clear");
        gl.draw_arrays(GL_TRIANGLES, 0, 3).expect("draw");
        let pixels = read_rgba(gl, 1);
        [pixels[0], pixels[1], pixels[2], pixels[3]]
    }

    /// Runs `with` on a framebuffer that `attach` gave an image of the
    /// texture; `None` if the framebuffer is not complete. The target of
    /// the scene is bound again after it.
    fn with_image<T>(
        &mut self,
        attach: impl Fn(&GlContext, &Texture),
        with: impl Fn(&mut GlContext) -> T,
    ) -> Option<T> {
        let gl = &mut self.gl;
        let framebuffer = gl.create_framebuffer().expect("framebuffer");
        gl.bind_framebuffer(GL_FRAMEBUFFER, Some(&framebuffer))
            .expect("bind");
        attach(gl, &self.texture);
        let status = gl.check_framebuffer_status(GL_FRAMEBUFFER).expect("status");
        let out = (status == GL_FRAMEBUFFER_COMPLETE).then(|| with(gl));
        gl.bind_framebuffer(GL_FRAMEBUFFER, Some(&self.target))
            .expect("bind");
        gl.delete_framebuffer(framebuffer).expect("delete");
        out
    }

    /// The letter of the first pixel of the image that `attach` gives a
    /// framebuffer; `?` if the framebuffer is not complete.
    fn read(&mut self, attach: impl Fn(&GlContext, &Texture)) -> char {
        self.with_image(attach, |gl| letter(&read_rgba(gl, 1)))
            .unwrap_or('?')
    }

    /// The letters of the levels 0 to `last` of the image target `target`.
    fn levels(&mut self, target: u32, last: i32) -> String {
        (0..=last)
            .map(|level| self.read(|gl, texture| attach_2d(gl, target, texture, level)))
            .collect()
    }

    /// The letters of the layers 0 to `layers - 1` of `level` of the 3D or
    /// array texture.
    fn layers(&mut self, level: i32, layers: i32) -> String {
        (0..layers)
            .map(|layer| self.read(|gl, texture| attach_layer(gl, texture, level, layer)))
            .collect()
    }

    /// Clears the image that `attach` gives a framebuffer to `color`.
    fn fill(&mut self, attach: impl Fn(&GlContext, &Texture), color: [u8; 4]) {
        let filled = self.with_image(attach, |gl| {
            gl.clear_color(color.map(|v| f32::from(v) / 255.0))
                .expect("clear color");
            gl.clear(GL_COLOR_BUFFER_BIT).expect("clear");
        });
        assert!(filled.is_some(), "the framebuffer is complete");
    }

    fn generate(&mut self, target: u32) {
        self.gl.generate_mipmap(target).expect("mipmaps");
        assert_eq!(self.gl.get_error().expect("error"), GL_NO_ERROR);
    }
}

fn attach_2d(gl: &GlContext, target: u32, texture: &Texture, level: i32) {
    gl.framebuffer_texture_2d(
        GL_FRAMEBUFFER,
        GL_COLOR_ATTACHMENT0,
        target,
        Some(texture),
        level,
    )
    .expect("attach");
}

fn attach_layer(gl: &GlContext, texture: &Texture, level: i32, layer: i32) {
    gl.framebuffer_texture_layer(
        GL_FRAMEBUFFER,
        GL_COLOR_ATTACHMENT0,
        Some(texture),
        level,
        layer,
    )
    .expect("attach");
}

#[test]
fn a_texture_is_sampled_from_a_base_level_above_0() {
    let mut scene = scene(GL_TEXTURE_2D);
    scene.image(GL_TEXTURE_2D, 2, 2, Some(RED));
    scene.range(GL_TEXTURE_2D, 2, 1000, GL_NEAREST as i32);
    scene.parameter(GL_TEXTURE_2D, GL_TEXTURE_MAG_FILTER, GL_NEAREST as i32);
    assert_eq!(scene.drawn(), RED, "only the base level has an image");
    // Images below the base level, of sizes outside the chain.
    for (level, size) in [(0, 1), (1, 16), (0, 16)] {
        scene.image(GL_TEXTURE_2D, level, size, None);
        assert_eq!(scene.drawn(), RED, "with {size} pixels at level {level}");
    }
    assert_eq!(scene.gl.get_error().expect("error"), GL_NO_ERROR);
}

#[test]
fn mipmaps_are_generated_from_a_base_level_above_0() {
    let mut scene = scene(GL_TEXTURE_2D);
    for (level, size, color) in [(2, 8, RED), (3, 4, GREEN), (4, 2, BLUE)] {
        scene.image(GL_TEXTURE_2D, level, size, Some(color));
    }
    scene.range(GL_TEXTURE_2D, 2, 4, GL_LINEAR_MIPMAP_LINEAR);
    assert_eq!(scene.drawn(), BLUE, "the last level of the range");
    scene.generate(GL_TEXTURE_2D);
    // The target of the scene and the texture are bound as before.
    assert_eq!(scene.drawn(), RED, "the generated last level");
    assert_eq!(scene.levels(GL_TEXTURE_2D, 5), "??RRR?");
    // Without a maximum level the chain ends with the level of 1 pixel.
    scene.image(GL_TEXTURE_2D, 2, 8, Some(GREEN));
    scene.range(GL_TEXTURE_2D, 2, 1000, GL_NEAREST_MIPMAP_NEAREST);
    assert_eq!(scene.drawn(), BLACK, "no level 5: not complete");
    scene.generate(GL_TEXTURE_2D);
    assert_eq!(scene.drawn(), GREEN);
    assert_eq!(scene.levels(GL_TEXTURE_2D, 6), "??GGGG?");
}

#[test]
fn mipmap_generation_keeps_the_levels_outside_the_range() {
    for immutable in [false, true] {
        let mut scene = scene(GL_TEXTURE_2D);
        if immutable {
            scene
                .gl
                .tex_storage_2d(GL_TEXTURE_2D, 6, GL_RGBA8, 32, 32)
                .expect("storage");
        }
        for (level, color) in colors("WYRGBk").into_iter().enumerate() {
            let level = level as i32;
            if immutable {
                scene.fill(
                    |gl, texture| attach_2d(gl, GL_TEXTURE_2D, texture, level),
                    color,
                );
            } else {
                scene.image(GL_TEXTURE_2D, level, 32 >> level, Some(color));
            }
        }
        assert_eq!(scene.levels(GL_TEXTURE_2D, 5), "WYRGBk");
        let check = |scene: &mut Scene, base, max, levels: &str, drawn: [u8; 4]| {
            scene.range(GL_TEXTURE_2D, base, max, GL_NEAREST_MIPMAP_NEAREST);
            scene.generate(GL_TEXTURE_2D);
            let name = format!("levels {base} to {max}, storage: {immutable}");
            assert_eq!(scene.drawn(), drawn, "{name}");
            assert_eq!(scene.levels(GL_TEXTURE_2D, 5), levels, "{name}");
        };
        // The level of detail of the draw is 2 levels above the base
        // level, at most the maximum level.
        check(&mut scene, 2, 3, "WYRRBk", RED);
        check(&mut scene, 3, 3, "WYRRBk", RED);
        // A maximum level below the base level: not complete; a texture
        // with storage uses the base level for both (OpenGL ES 3.0.6
        // §3.8.13).
        check(
            &mut scene,
            4,
            2,
            "WYRRBk",
            if immutable { BLUE } else { BLACK },
        );
        if immutable {
            // A base level above the last level is that level.
            check(&mut scene, 9, 1000, "WYRRBk", BLACK);
            check(&mut scene, 1000, 0, "WYRRBk", BLACK);
        }
        check(&mut scene, 0, 1, "WWRRBk", WHITE);
        check(&mut scene, 1, 4, "WWWWWk", WHITE);
        scene.fill(
            |gl, texture| attach_2d(gl, GL_TEXTURE_2D, texture, 0),
            GREEN,
        );
        check(&mut scene, 0, 1000, "GGGGGG", GREEN);
    }
}

#[test]
fn mipmaps_of_images_whose_sides_are_no_powers_of_2() {
    for immutable in [false, true] {
        let mut scene = scene(GL_TEXTURE_2D);
        let (format, kind, tight) = (GL_RGBA, GL_UNSIGNED_BYTE, &PixelLayout::TIGHT);
        let gl = &mut scene.gl;
        if immutable {
            gl.tex_storage_2d(GL_TEXTURE_2D, 4, GL_RGBA8, 11, 6)
                .expect("storage");
        } else {
            gl.tex_image_2d(
                GL_TEXTURE_2D,
                0,
                GL_RGBA8,
                [11, 6],
                format,
                kind,
                tight,
                None,
            )
            .expect("image");
        }
        // Level 1 has 5 x 3 pixels, level 2 has 2 x 1, level 3 has 1 x 1.
        let red = RED.repeat(15);
        if immutable {
            gl.tex_sub_image_2d(
                GL_TEXTURE_2D,
                1,
                [0, 0],
                [5, 3],
                format,
                kind,
                tight,
                Bytes::Slice(&red),
            )
            .expect("pixels");
        } else {
            let pixels = Some(Bytes::Slice(&red));
            gl.tex_image_2d(
                GL_TEXTURE_2D,
                1,
                GL_RGBA8,
                [5, 3],
                format,
                kind,
                tight,
                pixels,
            )
            .expect("image");
        }
        scene.range(GL_TEXTURE_2D, 1, 1000, GL_NEAREST_MIPMAP_NEAREST);
        scene.generate(GL_TEXTURE_2D);
        assert_eq!(scene.drawn(), RED, "storage: {immutable}");
        assert_eq!(
            &scene.levels(GL_TEXTURE_2D, 3)[1..],
            "RRR",
            "storage: {immutable}"
        );
    }
}

#[test]
fn mipmaps_of_cube_maps_arrays_and_3d_textures_from_a_base_level() {
    // A cube map: each face has its own color at level 1.
    let mut cube = scene(GL_TEXTURE_CUBE_MAP);
    let faces = colors("RGBWYR");
    for (face, color) in (GL_TEXTURE_CUBE_MAP_POSITIVE_X..).zip(&faces) {
        cube.image(face, 0, 4, Some(BLACK));
        cube.image(face, 1, 2, Some(*color));
        cube.image(face, 2, 1, Some(BLACK));
    }
    cube.range(GL_TEXTURE_CUBE_MAP, 1, 1000, GL_NEAREST_MIPMAP_NEAREST);
    cube.generate(GL_TEXTURE_CUBE_MAP);
    for (face, color) in (GL_TEXTURE_CUBE_MAP_POSITIVE_X..).zip(&faces) {
        let levels = format!("k{0}{0}", letter(color));
        assert_eq!(cube.levels(face, 2), levels, "face {face:#x}");
    }

    // An array texture: each of the 3 layers has its own color.
    let mut array = scene(GL_TEXTURE_2D_ARRAY);
    array.image_3d(GL_TEXTURE_2D_ARRAY, 0, 4, &colors("kkk"));
    array.image_3d(GL_TEXTURE_2D_ARRAY, 1, 2, &colors("RGB"));
    array.range(GL_TEXTURE_2D_ARRAY, 1, 1000, GL_NEAREST_MIPMAP_NEAREST);
    array.generate(GL_TEXTURE_2D_ARRAY);
    for (level, layers) in ["kkk", "RGB", "RGB"].into_iter().enumerate() {
        assert_eq!(array.layers(level as i32, 3), layers, "level {level}");
    }

    // A 3D texture: two slices of a level give one slice of the next.
    let mut volume = scene(GL_TEXTURE_3D);
    volume.image_3d(GL_TEXTURE_3D, 0, 8, &colors("kkkkkkkk"));
    volume.image_3d(GL_TEXTURE_3D, 1, 4, &colors("RRGG"));
    volume.image_3d(GL_TEXTURE_3D, 2, 2, &colors("kk"));
    volume.range(GL_TEXTURE_3D, 1, 2, GL_NEAREST_MIPMAP_NEAREST);
    volume.generate(GL_TEXTURE_3D);
    for (level, slices) in ["kkkkkkkk", "RRGG", "RG"].into_iter().enumerate() {
        let count = slices.len() as i32;
        assert_eq!(volume.layers(level as i32, count), slices, "level {level}");
    }
}

#[test]
fn mipmaps_of_every_format_from_a_base_level() {
    for (name, format) in FORMATS {
        let mut scene = scene(GL_TEXTURE_2D);
        scene
            .gl
            .tex_storage_2d(GL_TEXTURE_2D, 3, format, 4, 4)
            .expect("storage");
        // Red has a value in each of the formats; level 0 keeps black.
        for (level, color) in [(0, BLACK), (1, RED), (2, BLACK)] {
            scene.fill(
                |gl, texture| attach_2d(gl, GL_TEXTURE_2D, texture, level),
                color,
            );
        }
        scene.range(GL_TEXTURE_2D, 1, 1000, GL_NEAREST_MIPMAP_NEAREST);
        scene.generate(GL_TEXTURE_2D);
        assert_eq!(scene.levels(GL_TEXTURE_2D, 2), "kRR", "{name}");
    }
    // A `LUMINANCE` texture: the layer stores it as `R8`.
    let mut scene = scene(GL_TEXTURE_2D);
    let (kind, tight) = (GL_UNSIGNED_BYTE, &PixelLayout::TIGHT);
    for (level, size, value) in [(0, 4, 0u8), (1, 2, 255), (2, 1, 0)] {
        let pixels = vec![value; size * size];
        let (size, pixels) = ([size as u32; 2], Some(Bytes::Slice(&pixels)));
        scene
            .gl
            .tex_image_2d(
                GL_TEXTURE_2D,
                level,
                GL_LUMINANCE,
                size,
                GL_LUMINANCE,
                kind,
                tight,
                pixels,
            )
            .expect("image");
    }
    scene.range(GL_TEXTURE_2D, 1, 1000, GL_NEAREST_MIPMAP_NEAREST);
    scene.generate(GL_TEXTURE_2D);
    assert_eq!(scene.drawn(), WHITE, "luminance in the three channels");
    assert_eq!(scene.levels(GL_TEXTURE_2D, 2), "kRR");
}
