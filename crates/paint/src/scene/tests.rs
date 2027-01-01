//! The layers put together against a raster of the whole list, for hand-made
//! and random lists.

use std::sync::Arc;
use std::time::Instant;

use swb_dom::NodeId;
use swb_layout::{GroupTransform, Matrix, Point, Rect, Size, StickyConstraints, rounded_path};
use swb_style::{FillRule, FilterFunction, MixBlendMode, Rgba};
use swb_text::FontContext;
use tiny_skia::Pixmap;

use super::build::{Undivided, live_items};
use super::software::Software;
use super::{MovedPicture, Picture, Scene, SceneCache, SceneInput, Scrolls, TextureId, Textures};
use crate::PixelRect;
use crate::damage::group_ends;
use crate::damage::random_bands::enrich;
use crate::damage::random_pairs::{NoImages, PAGE, Rng, finished, generate, mutate};
use crate::display_list::{DisplayItem, DisplayList, ImageRef, path_clip_item};
use crate::image::DecodedImage;
use crate::mask::{MaskLayer, MaskLayerImage};
use crate::raster::{ImageSource, RasterParams, rasterize};
use crate::svg::VectorCache;

fn params(scroll: Point, scale: f32) -> RasterParams {
    RasterParams {
        scroll,
        viewport_scroll: scroll,
        scale,
    }
}

/// The list drawn as one picture.
fn full(list: &DisplayList, p: RasterParams, size: (u32, u32), fonts: &mut FontContext) -> Pixmap {
    let mut pixmap = Pixmap::new(size.0, size.1).expect("the test target is not empty");
    crate::fill(&mut pixmap, Rgba::WHITE);
    rasterize(list, &mut pixmap, p, fonts, &NoImages);
    pixmap
}

/// The number of px that differ by more than `levels` in a channel, and the
/// largest difference.
fn difference(a: &Pixmap, b: &Pixmap, levels: i32) -> (usize, i32) {
    let mut count = 0;
    let mut most = 0;
    let pixels = |p: &Pixmap| p.data().as_chunks::<4>().0.to_vec();
    for (a, b) in pixels(a).iter().zip(&pixels(b)) {
        let d = a
            .iter()
            .zip(b)
            .map(|(a, b)| (i32::from(*a) - i32::from(*b)).abs());
        let d = d.max().unwrap_or(0);
        most = most.max(d);
        count += usize::from(d > levels);
    }
    (count, most)
}

/// The number of px of `a` that differ by more than `levels` from everything
/// between the darkest and the brightest of the 9 px around the same place in
/// `b`: an edge may be half a px away.
fn strange_pixels(a: &Pixmap, b: &Pixmap, levels: u8) -> usize {
    let (width, height) = (a.width() as usize, a.height() as usize);
    let at = |p: &Pixmap, x: usize, y: usize, c: usize| p.data()[(y * width + x) * 4 + c];
    let mut count = 0;
    for y in 0..height {
        for x in 0..width {
            let strange = (0..3).any(|c| {
                let around = (y.saturating_sub(1)..(y + 2).min(height))
                    .flat_map(|v| (x.saturating_sub(1)..(x + 2).min(width)).map(move |u| (u, v)));
                let (low, high) = around
                    .map(|(u, v)| at(b, u, v, c))
                    .fold((255, 0), |(l, h), v| (v.min(l), v.max(h)));
                let v = at(a, x, y, c);
                v < low.saturating_sub(levels) || v > high.saturating_add(levels)
            });
            count += usize::from(strange);
        }
    }
    count
}

struct Harness {
    cache: SceneCache,
    textures: Software,
    fonts: FontContext,
    /// The number of the list: the scene of a list is used again, as for a page
    /// that scrolls. A test that changes its list adds one.
    version: u64,
}

impl Harness {
    fn new() -> Harness {
        Harness {
            cache: SceneCache::new(1),
            textures: Software::default(),
            fonts: FontContext::for_tests(),
            version: 0,
        }
    }

    /// The picture of a frame from the layers; `None` if the list is not divided.
    fn draw(
        &mut self,
        list: &DisplayList,
        p: RasterParams,
        size: (u32, u32),
        scrolls: Scrolls,
    ) -> Option<Pixmap> {
        let picture = self.frame(list, p, size, scrolls)?;
        self.textures.draw(&picture)
    }

    /// The same as steps.
    fn frame(
        &mut self,
        list: &DisplayList,
        p: RasterParams,
        size: (u32, u32),
        scrolls: Scrolls,
    ) -> Option<Picture> {
        let input = self.input(list, p, size, scrolls);
        self.cache
            .frame(input, &mut self.fonts, &NoImages, &mut self.textures)
    }

    fn input<'a>(
        &self,
        list: &'a DisplayList,
        params: RasterParams,
        size: (u32, u32),
        scrolls: Scrolls,
    ) -> SceneInput<'a> {
        SceneInput {
            list,
            version: Some(self.version),
            params,
            size,
            scrolls,
            opaque: true,
        }
    }

    /// Draws one more row for the viewport at `offsets`.
    fn ahead(&mut self, input: &SceneInput<'_>, offsets: &[Point]) -> bool {
        let with = (&mut self.fonts, &NoImages as _);
        self.cache
            .draw_ahead(input, offsets, with, &mut self.textures)
    }

    /// The last frame, of `input`, with the viewport at `scroll`.
    fn moved(&self, input: &SceneInput<'_>, scroll: Point) -> Option<MovedPicture> {
        self.cache.moving(input)?.at(scroll)
    }
}

fn rect(x: f32, y: f32, w: f32, h: f32, color: Rgba) -> DisplayItem {
    DisplayItem::Rect {
        rect: Rect::new(x, y, w, h),
        radii: [(0.0, 0.0); 4],
        color,
    }
}

fn push(transform: GroupTransform, composited: bool) -> DisplayItem {
    DisplayItem::PushTransform {
        transform,
        bounds: Rect::default(),
        hit_bounds: Rect::default(),
        fixed_bounds: None,
        composited,
    }
}

const RED: Rgba = Rgba::new(200, 0, 0, 255);
const GREEN: Rgba = Rgba::new(0, 160, 0, 255);
const BLUE: Rgba = Rgba::new(0, 0, 220, 128);

const NOWHERE: Scrolls = Scrolls { x: false, y: false };
const DOWN: Scrolls = Scrolls { x: false, y: true };
const BOTH: Scrolls = Scrolls { x: true, y: true };

/// The number of layers of `items`, or why they are not divided.
fn divide(items: &[DisplayItem]) -> Result<usize, Undivided> {
    let list = finished(items);
    let scene = Scene::build(&list, 1.0, Point::default(), DOWN, &[]);
    scene.map(|scene| scene.layers.len())
}

fn layers(items: &[DisplayItem]) -> usize {
    divide(items).expect("the list is divided")
}

/// A blur of what is below a box, read through `layers` groups.
fn backdrop(rect: Rect, layers: u8) -> DisplayItem {
    DisplayItem::BackdropFilter {
        filter: Arc::from(vec![FilterFunction::Blur(3.0)]),
        current_color: Rgba::BLACK,
        rect,
        radii: Some([(6.0, 6.0); 4]),
        alpha: 1.0,
        layers,
    }
}

/// A sticky box; `scrollport` is that of a scroll container in the page.
fn sticky(scrollport: Option<Rect>) -> GroupTransform {
    GroupTransform::Sticky(Arc::new(StickyConstraints {
        rect: Rect::new(20.0, 20.0, 60.0, 20.0),
        limit: Rect::new(0.0, 0.0, 160.0, 60.0),
        insets: [Some(5.0), None, None, None],
        scrollport,
        viewport: Size::new(PAGE.0, PAGE.1),
        shift_box: None,
        shift_containing_block: None,
    }))
}

#[test]
fn a_fixed_bar_is_a_layer_and_what_it_can_cover_stays_below() {
    let items = [
        rect(0.0, 0.0, 160.0, 400.0, RED),
        push(GroupTransform::Fixed, false),
        rect(0.0, 0.0, 160.0, 20.0, GREEN),
        DisplayItem::PopTransform,
        // Later in the list and in the same columns: above the bar.
        rect(10.0, 300.0, 30.0, 20.0, BLUE),
    ];
    assert_eq!(layers(&items), 3);
    // Next to a narrow bar, it stays with the page.
    let mut narrow = items.to_vec();
    narrow[2] = rect(100.0, 0.0, 20.0, 20.0, GREEN);
    assert_eq!(layers(&narrow), 2);
}

#[test]
fn a_scroll_draws_only_what_comes_into_view() {
    let mut items = vec![
        push(GroupTransform::Fixed, false),
        rect(0.0, 0.0, 160.0, 20.0, GREEN),
        DisplayItem::PopTransform,
    ];
    for row in 0..200 {
        let color = Rgba::new((row % 7 * 30) as u8, (row % 5 * 50) as u8, 90, 255);
        items.insert(row, rect(3.0, row as f32 * 20.0, 100.0, 17.0, color));
    }
    let list = finished(&items);
    let size = (160, 600);
    let mut h = Harness::new();
    let mut drawn = Vec::new();
    for y in [0.0, 40.0, 41.0, 300.0, 0.0] {
        let p = params(Point::new(0.0, y), 1.0);
        let picture = h.draw(&list, p, size, DOWN).expect("the list is divided");
        drawn.push(h.cache.stats().drawn);
        let expected = full(&list, p, size, &mut h.fonts);
        assert_eq!(difference(&picture, &expected, 0), (0, 0), "scroll {y}");
    }
    assert!(drawn[0] > 0 && drawn[1] == 0 && drawn[2] == 0, "{drawn:?}");
    assert!(drawn[3] < drawn[0], "{drawn:?}");
    assert_eq!(drawn[4], 0, "{drawn:?}");
}

/// A page of 200 rows below a fixed bar, with a sticky box.
fn long_page() -> DisplayList {
    let mut items = Vec::new();
    for row in 0..200 {
        let color = Rgba::new((row % 7 * 30) as u8, (row % 5 * 50) as u8, 90, 255);
        items.push(rect(3.0, row as f32 * 20.0, 100.0, 17.0, color));
    }
    let constraints = StickyConstraints {
        rect: Rect::new(20.0, 720.0, 60.0, 20.0),
        limit: Rect::new(0.0, 600.0, 160.0, 900.0),
        insets: [Some(25.0), None, None, None],
        scrollport: None,
        viewport: Size::new(160.0, 600.0),
        shift_box: None,
        shift_containing_block: None,
    };
    for (transform, y) in [
        (GroupTransform::Sticky(Arc::new(constraints)), 720.0),
        (GroupTransform::Fixed, 0.0),
    ] {
        items.push(push(transform, false));
        items.push(rect(0.0, y, 160.0, 20.0, GREEN));
        items.push(DisplayItem::PopTransform);
    }
    finished(&items)
}

#[test]
fn a_frame_moves_without_the_page_as_far_as_its_tiles_go() {
    let list = long_page();
    let size = (160, 600);
    let at = |y: f32| Point::new(0.0, y);
    let mut h = Harness::new();
    let p = params(at(100.0), 1.0);
    let picture = h.frame(&list, p, size, DOWN).expect("the list is divided");
    let input = h.input(&list, p, size, DOWN);
    let same = h.moved(&input, at(100.0)).expect("it can move");
    assert_eq!((same.steps, same.gaps), (picture.steps, false));

    // The tiles of the window end at 768.
    assert!(!h.moved(&input, at(160.0)).expect("it can move").gaps);
    assert!(h.moved(&input, at(700.0)).expect("it can move").gaps);

    let near = [at(700.0), at(0.0)];
    let mut rows = 0;
    while h.ahead(&input, &near) {
        rows += 1;
    }
    // Three rows of the page, and the sticky box.
    assert_eq!(rows, 4);
    for y in [0.0, 100.0, 299.0, 700.0] {
        let moved = h.moved(&input, at(y)).expect("it can move");
        assert!(!moved.gaps, "scroll {y}");
        let steps = moved.steps;
        let picture = h.textures.draw(&Picture { size, steps });
        let expected = full(&list, params(at(y), 1.0), size, &mut h.fonts);
        let picture = picture.expect("a picture");
        assert_eq!(difference(&picture, &expected, 0), (0, 0), "scroll {y}");
    }
    let next = h.frame(&list, params(at(700.0), 1.0), size, DOWN);
    assert!(next.is_some());
    assert_eq!(h.cache.stats().drawn, 0, "the frame has nothing to draw");

    // Another list is another page.
    h.version += 1;
    let input = h.input(&list, p, size, DOWN);
    assert!(h.moved(&input, at(0.0)).is_none() && !h.ahead(&input, &near));
}

/// A video whose frame number the test changes: the frame `n` has the color `n`.
struct Player {
    frame: u64,
    image: DecodedImage,
}

impl Player {
    fn at(frame: u64) -> Player {
        let mut pixmap = Pixmap::new(4, 4).expect("a size");
        crate::fill(&mut pixmap, Rgba::new(frame as u8 * 40, 90, 200, 255));
        Player {
            frame,
            image: DecodedImage::from_pixmap(pixmap),
        }
    }
}

impl ImageSource for Player {
    fn image(&self, _image: &ImageRef) -> Option<&DecodedImage> {
        Some(&self.image)
    }

    fn vector_cache(&self) -> Option<&VectorCache> {
        None
    }

    fn generation(&self, _image: &ImageRef) -> u64 {
        self.frame
    }

    fn is_live(&self, _image: &ImageRef) -> bool {
        true
    }

    fn rounds_size(&self, _image: &ImageRef) -> bool {
        true
    }
}

/// The layers of `list` at each scroll offset of `scrolls`, with another frame of the video each
/// time. The pictures are those of one raster, but for px whose values are `levels` away.
fn play(list: &DisplayList, size: (u32, u32), scrolls: &[f32], levels: i32) -> usize {
    let mut h = Harness::new();
    for (frame, y) in (1..).zip(scrolls) {
        let (images, p) = (Player::at(frame), params(Point::new(0.0, *y), 1.0));
        let input = h.input(list, p, size, DOWN);
        let with = (&mut h.fonts, &images as &dyn ImageSource);
        let picture = h.cache.frame(input, with.0, with.1, &mut h.textures);
        let steps = picture.as_ref().map(|p| &p.steps);
        let moved = h.moved(&input, input.params.scroll);
        assert_eq!(moved.as_ref().map(|m| &m.steps), steps, "frame {frame}");
        let picture = picture.and_then(|picture| h.textures.draw(&picture));
        let picture = picture.expect("the list is divided");
        let mut expected = Pixmap::new(size.0, size.1).expect("a size");
        crate::fill(&mut expected, Rgba::WHITE);
        rasterize(list, &mut expected, p, &mut h.fonts, &images);
        let (count, most) = difference(&picture, &expected, levels);
        assert_eq!(count, 0, "frame {frame}: up to {most} levels");
    }
    h.cache.stats().layers
}

/// The image of the element `node`, without a clip.
fn picture_of(node: usize, rect: Rect) -> DisplayItem {
    DisplayItem::Image {
        image: ImageRef::Node(NodeId::from_index(node).expect("a small number")),
        rect,
        tile: rect,
        clip: rect,
        pixelated: false,
        snapped: true,
    }
}

#[test]
fn a_new_frame_of_a_video_draws_only_the_video() {
    let video = Rect::new(20.0, 30.0, 120.0, 100.0);
    let list = finished(&[
        rect(0.0, 0.0, 160.0, 300.0, RED),
        DisplayItem::PushClip(Rect::new(20.0, 30.0, 120.0, 90.0)),
        picture_of(3, video),
        DisplayItem::PopClip,
        // The controls above it, and a box beside it.
        rect(30.0, 100.0, 60.0, 10.0, BLUE),
        rect(0.0, 200.0, 60.0, 10.0, GREEN),
    ]);
    let (size, p) = ((160, 300), params(Point::default(), 1.0));
    let mut h = Harness::new();
    let mut drawn = Vec::new();
    let mut images = Player::at(0);
    for frame in [1, 2, 2, 3] {
        if frame != images.frame {
            images = Player::at(frame);
        }
        let input = h.input(&list, p, size, DOWN);
        let picture = h
            .cache
            .frame(input, &mut h.fonts, &images, &mut h.textures)
            .and_then(|picture| h.textures.draw(&picture))
            .expect("the list is divided");
        let mut expected = Pixmap::new(size.0, size.1).expect("a size");
        crate::fill(&mut expected, Rgba::WHITE);
        rasterize(&list, &mut expected, p, &mut h.fonts, &images);
        assert_eq!(difference(&picture, &expected, 0), (0, 0), "frame {frame}");
        assert_eq!(h.cache.stats().layers, 3);
        drawn.push(h.cache.stats().drawn);
    }
    // The clip shows 120 x 90 px of it; the damage has 1 px more around.
    assert!(drawn[1] >= 120 * 90 && drawn[1] <= 124 * 104, "{drawn:?}");
    assert_eq!((drawn[2], drawn[3]), (0, drawn[1]), "{drawn:?}");
}

#[test]
fn a_video_in_a_group_or_a_box_that_moves_is_a_layer_there() {
    let image = picture_of(3, Rect::new(10.0, 10.0, 130.0, 90.0));
    let page = rect(0.0, 0.0, 160.0, 900.0, RED);
    let top = rect(20.0, 60.0, 60.0, 10.0, BLUE);
    let (size, scrolls) = ((160, 200), [0.0, 7.0, 40.0, 0.0]);
    let around = |start: DisplayItem, end: DisplayItem| {
        finished(&[page.clone(), start, image.clone(), top.clone(), end])
    };
    let fade = DisplayItem::opacity_group(0.5, MixBlendMode::Normal);
    let list = around(fade, DisplayItem::PopOpacity);
    assert_eq!(play(&list, size, &scrolls, 1), 3);
    // The page, what stands in the box, the video, and what is above it.
    for transform in [GroupTransform::Fixed, sticky(None)] {
        let list = around(push(transform, false), DisplayItem::PopTransform);
        assert_eq!(play(&list, size, &scrolls, 0), 3);
    }
}

/// The edge of a rounded clip is drawn in each layer, so what is below a video shows through it
/// a little: as in Chrome 159, where a canvas over a box in such a clip lets up to 66 levels of the
/// color of the box through.
#[test]
fn a_video_in_a_rounded_clip_lets_little_through_at_the_corners() {
    let corner = Rect::new(10.0, 10.0, 130.0, 90.0);
    let path = rounded_path(corner, &[(30.0, 30.0); 4]).expect("a box");
    let rule = FillRule::NonZero;
    let clip = path_clip_item(path, rule, Matrix::IDENTITY, corner, false);
    let list = finished(&[
        rect(0.0, 0.0, 160.0, 200.0, RED),
        clip,
        rect(10.0, 10.0, 130.0, 90.0, GREEN),
        picture_of(3, corner),
        DisplayItem::PopSvgClip,
    ]);
    assert_eq!(play(&list, (160, 200), &[0.0, 5.0], 64), 2);
}

#[test]
fn a_stack_of_canvases_takes_one_layer_more() {
    let whole = Rect::new(0.0, 0.0, 160.0, 200.0);
    let mut items = vec![rect(0.0, 0.0, 160.0, 200.0, RED)];
    items.extend((0..8).map(|i| picture_of(i, whole)));
    items.push(rect(0.0, 0.0, 50.0, 50.0, BLUE));
    let list = finished(&items);
    // The page, the lowest canvas, and the others with what is above them.
    assert_eq!(play(&list, (160, 200), &[0.0, 0.0], 0), 3);
}

/// Textures of at most `room` px together.
struct Small {
    textures: Software,
    room: u32,
}

impl Textures for Small {
    fn create(&mut self, id: TextureId, width: u32, height: u32) -> bool {
        let fits = width * height <= self.room;
        self.room -= if fits { width * height } else { 0 };
        fits && self.textures.create(id, width, height)
    }

    fn write(&mut self, id: TextureId, at: PixelRect, pixels: &[u8], stride: usize) {
        self.textures.write(id, at, pixels, stride);
    }

    fn remove(&mut self, id: TextureId) {
        self.room += self.textures.pixels(id);
        self.textures.remove(id);
    }
}

#[test]
fn a_page_without_room_for_the_layer_of_a_video_keeps_the_others() {
    let list = finished(&[
        rect(0.0, 0.0, 160.0, 200.0, RED),
        picture_of(3, Rect::new(0.0, 0.0, 160.0, 200.0)),
    ]);
    let (size, p) = ((160, 200), params(Point::default(), 1.0));
    let mut h = Harness::new();
    let mut textures = Small {
        textures: Software::default(),
        room: 300_000,
    };
    for frame in 1..4 {
        let input = h.input(&list, p, size, DOWN);
        let images = Player::at(frame);
        let picture = h
            .cache
            .frame(input, &mut h.fonts, &images, &mut textures)
            .expect("the page alone has room");
        let picture = textures.textures.draw(&picture).expect("a size");
        let mut expected = Pixmap::new(size.0, size.1).expect("a size");
        rasterize(&list, &mut expected, p, &mut h.fonts, &images);
        assert_eq!(difference(&picture, &expected, 0), (0, 0));
        assert_eq!(h.cache.stats().layers, 1);
    }
}

#[test]
fn a_canvas_becomes_a_layer_when_it_gets_pixels() {
    let list = finished(&[
        rect(0.0, 0.0, 160.0, 200.0, RED),
        picture_of(3, Rect::new(0.0, 0.0, 160.0, 90.0)),
    ]);
    let (size, p) = ((160, 200), params(Point::default(), 1.0));
    let mut h = Harness::new();
    // The same list each time: without a context, with one, and without one again.
    for (live, layers) in [(false, 1), (true, 2), (false, 1)] {
        let input = h.input(&list, p, size, DOWN);
        let player = Player::at(1);
        let images: &dyn ImageSource = if live { &player } else { &NoImages };
        let picture = h
            .cache
            .frame(input, &mut h.fonts, images, &mut h.textures)
            .and_then(|picture| h.textures.draw(&picture))
            .expect("the list is divided");
        let mut expected = Pixmap::new(size.0, size.1).expect("a size");
        rasterize(&list, &mut expected, p, &mut h.fonts, images);
        assert_eq!(difference(&picture, &expected, 0), (0, 0));
        assert_eq!(h.cache.stats().layers, layers);
    }
}

#[test]
fn a_video_that_cannot_be_a_layer_stays_with_the_page() {
    let image = picture_of(3, Rect::new(0.0, 0.0, 120.0, 100.0));
    let below = rect(0.0, 0.0, 160.0, 100.0, RED);
    let build = |items: &[DisplayItem]| {
        let list = finished(items);
        let live = live_items(&list.items, &Player::at(1));
        let scene = Scene::build(&list, 1.0, Point::default(), DOWN, &live);
        (live.len(), scene.expect("the list is divided").layers.len())
    };
    assert_eq!(build(&[below.clone(), image.clone()]), (1, 2));
    // In a group that is drawn as one, and below something that blends with the page.
    let blend = |blend| DisplayItem::PushOpacity {
        opacity: 1.0,
        bounds: Rect::new(0.0, 0.0, 120.0, 100.0),
        blend,
        fixed_bounds: None,
        escapes_clips: false,
    };
    let multiply = blend(MixBlendMode::Multiply);
    let inside = [
        below.clone(),
        multiply.clone(),
        image.clone(),
        DisplayItem::PopOpacity,
    ];
    assert_eq!(build(&inside), (1, 1));
    let above = [
        below.clone(),
        image,
        multiply,
        below.clone(),
        DisplayItem::PopOpacity,
    ];
    assert_eq!(build(&above), (1, 1));
    // Something that blends beside it reads only the page.
    let mut beside = above.to_vec();
    beside[1] = picture_of(3, Rect::new(0.0, 110.0, 150.0, 90.0));
    assert_eq!(build(&beside), (1, 2));
    assert_eq!(play(&finished(&beside), (160, 220), &[0.0, 3.0], 0), 2);
    // A small one is drawn with the page, and only the first ones get a layer.
    let small = picture_of(3, Rect::new(0.0, 0.0, 90.0, 100.0));
    assert_eq!(build(&[below.clone(), small]), (0, 1));
    let mut many = vec![below];
    many.extend((0..40).map(|i| picture_of(i, Rect::new(0.0, i as f32 * 100.0, 160.0, 90.0))));
    assert_eq!(build(&many), (32, 33));
}

#[test]
fn an_old_tile_that_does_not_show_waits_until_it_is_quiet() {
    let size = (160, 600);
    let at = |y: f32| Point::new(0.0, y);
    let mut h = Harness::new();
    let mut list = long_page();
    let p = params(at(0.0), 1.0);
    assert!(h.frame(&list, p, size, DOWN).is_some());
    let input = h.input(&list, p, size, DOWN);
    while h.ahead(&input, &[at(1000.0)]) {}
    // Below the bar and the sticky box: in the layer of the page.
    list.items.insert(200, rect(0.0, 1100.0, 50.0, 50.0, BLUE));
    let list = finished(&list.items);
    h.version += 1;
    assert!(h.frame(&list, p, size, DOWN).is_some());
    let input = h.input(&list, p, size, DOWN);
    assert!(!h.ahead(&input, &[at(1000.0)]), "it changed just now");
    let due = h.cache.ahead_due().expect("it is drawn later");
    std::thread::sleep(due.saturating_duration_since(Instant::now()));
    assert!(h.ahead(&input, &[at(1000.0)]), "it is quiet");
    while h.ahead(&input, &[at(1000.0)]) {}
    assert_eq!(h.cache.ahead_due(), None);
    let steps = h.moved(&input, at(1000.0)).expect("it can move").steps;
    let picture = h.textures.draw(&Picture { size, steps });
    let expected = full(&list, params(at(1000.0), 1.0), size, &mut h.fonts);
    assert_eq!(
        difference(&picture.expect("a picture"), &expected, 0),
        (0, 0)
    );
}

#[test]
fn what_a_budget_leaves_out_is_not_drawn_ahead_for_ever() {
    // 2000 masks on each row of tiles, 81 Mpx of 64 Mpx for a raster.
    let mut items = vec![rect(0.0, 0.0, 160.0, 4000.0, RED)];
    let area = Rect::new(0.0, 1100.0, 160.0, 600.0);
    let mask = MaskLayer {
        image: MaskLayerImage::Opaque(area),
        luminance: false,
        composite: swb_style::CompositeOperator::default(),
        clip: None,
    };
    let layers: Arc<[MaskLayer]> = Arc::from(vec![mask]);
    for _ in 0..2000 {
        items.push(DisplayItem::PushMask {
            bounds: area,
            layers: Arc::clone(&layers),
        });
        items.push(rect(0.0, 1100.0, 160.0, 600.0, GREEN));
        items.push(DisplayItem::PopMask);
    }
    let list = finished(&items);
    let size = (160, 600);
    let mut h = Harness::new();
    let p = params(Point::default(), 1.0);
    assert!(h.frame(&list, p, size, DOWN).is_some());
    let input = h.input(&list, p, size, DOWN);
    let below = [Point::new(0.0, 1000.0)];
    let rows = (0..50).take_while(|_| h.ahead(&input, &below)).count();
    assert!(h.cache.stats().incomplete, "within the budget");
    assert!(rows < 20, "{rows}");
    assert_eq!(h.cache.ahead_due(), None);
}

#[test]
fn an_animated_box_moves_without_drawing() {
    let items = |x: f32, opacity: f32| {
        finished(&[
            rect(0.0, 0.0, 160.0, 120.0, RED),
            push(GroupTransform::Matrix(Matrix::translate(x, 10.0)), true),
            DisplayItem::opacity_group(opacity, MixBlendMode::Normal),
            rect(0.0, 0.0, 40.0, 40.0, GREEN),
            DisplayItem::PopOpacity,
            DisplayItem::PopTransform,
        ])
    };
    let size = (160, 120);
    let p = params(Point::default(), 1.0);
    let mut h = Harness::new();
    for (k, (x, opacity)) in [(5.0, 0.0), (6.0, 0.5), (30.0, 1.0)]
        .into_iter()
        .enumerate()
    {
        let list = items(x, opacity);
        h.version += 1;
        let picture = h
            .draw(&list, p, size, NOWHERE)
            .expect("the list is divided");
        assert_eq!(h.cache.stats().drawn > 0, k == 0);
        let expected = full(&list, p, size, &mut h.fonts);
        let (count, most) = difference(&picture, &expected, 1);
        assert_eq!(count, 0, "x {x}: {most}");
    }
}

#[test]
fn a_large_layer_has_little_more_pixels_than_it_shows() {
    let scales = |side: f32| {
        let of = |zoom: f32| {
            let zoom = Matrix::new(zoom, 0.0, 0.0, zoom, 0.0, 0.0);
            let list = finished(&[
                push(GroupTransform::Matrix(zoom), true),
                rect(0.0, 0.0, side, side, RED),
                DisplayItem::PopTransform,
            ]);
            let scene = Scene::build(&list, 2.0, Point::default(), DOWN, &[]);
            let scene = scene.expect("the list is divided");
            scene.layers.last().expect("the box has a layer").scale
        };
        [0.5, 1.000_01, 1.12, 1.4, 2.0, 3.0].map(of)
    };
    assert_eq!(scales(100.0), [2.0, 4.0, 4.0, 4.0, 4.0, 8.0]);
    let large = scales(1000.0);
    let steps = [2.0, 2.0, 2.378_4, 2.828_4, 4.0, 6.727_2];
    for (scale, step) in large.iter().zip(steps) {
        assert!((scale - step).abs() < 1e-3, "{large:?}");
    }
}

/// The right edge of the box is nearer: 2.04 times as large there.
#[test]
fn a_layer_with_a_perspective_is_sharp_where_it_is_near() {
    let near = Matrix {
        g: -0.003,
        ..Matrix::IDENTITY
    };
    let list = finished(&[
        push(GroupTransform::Matrix(near), true),
        rect(0.0, 0.0, 100.0, 100.0, RED),
        DisplayItem::PopTransform,
    ]);
    let scene = Scene::build(&list, 2.0, Point::default(), DOWN, &[]).expect("the list is divided");
    assert_eq!(
        scene.layers.last().expect("the box has a layer").scale,
        8.0,
        "2 device px, and the next power of two above 2.04"
    );
}

#[test]
fn a_backdrop_filter_reads_the_layers_below() {
    let items = [
        rect(0.0, 0.0, 160.0, 400.0, RED),
        rect(20.0, 5.0, 30.0, 300.0, GREEN),
        push(GroupTransform::Fixed, false),
        backdrop(Rect::new(10.0, 10.0, 100.0, 40.0), 0),
        rect(10.0, 10.0, 100.0, 40.0, BLUE),
        DisplayItem::PopTransform,
    ];
    let list = finished(&items);
    let mut h = Harness::new();
    for y in [0.0, 33.0] {
        let p = params(Point::new(0.0, y), 2.0);
        let picture = h
            .draw(&list, p, (320, 240), DOWN)
            .expect("the list is divided");
        let expected = full(&list, p, (320, 240), &mut h.fonts);
        let (count, most) = difference(&picture, &expected, 3);
        assert_eq!(count, 0, "scroll {y}: {most}");
    }
}

#[test]
fn a_box_next_to_a_fixed_one_stays_above_it_when_the_page_scrolls_sideways() {
    let list = finished(&[
        push(GroupTransform::Fixed, false),
        rect(0.0, 0.0, 40.0, 120.0, RED),
        DisplayItem::PopTransform,
        rect(60.0, 0.0, 400.0, 100.0, GREEN),
    ]);
    let mut h = Harness::new();
    for x in [0.0, 50.0, 300.0] {
        let p = params(Point::new(x, 0.0), 1.0);
        let picture = h.draw(&list, p, (160, 120), BOTH);
        let picture = picture.expect("the list is divided");
        let expected = full(&list, p, (160, 120), &mut h.fonts);
        assert_eq!(difference(&picture, &expected, 0), (0, 0), "scroll {x}");
    }
}

#[test]
fn a_piece_that_reads_the_pixels_below_is_not_divided_from_them() {
    let turned = Matrix::new(0.9, 0.1, -0.1, 0.9, 0.0, 0.0);
    let bar = [
        rect(0.0, 0.0, 160.0, 400.0, RED),
        push(GroupTransform::Fixed, false),
        rect(0.0, 0.0, 160.0, 20.0, GREEN),
        DisplayItem::PopTransform,
    ];
    for transform in [
        GroupTransform::Matrix(turned),
        sticky(Some(Rect::new(0.0, 0.0, 160.0, 100.0))),
    ] {
        let glass = [
            push(transform.clone(), false),
            backdrop(Rect::new(10.0, 10.0, 60.0, 30.0), 0),
            DisplayItem::PopTransform,
        ];
        let list: Vec<_> = bar.iter().chain(&glass).cloned().collect();
        assert_eq!(divide(&list), Err(Undivided::ReadsBelow));
        // Without the bar, all is one layer.
        let list: Vec<_> = bar[..1].iter().chain(&glass).cloned().collect();
        assert_eq!(divide(&list), Ok(1));
        // A filter that reads a group of its own piece reads nothing below it.
        let mut own = glass.to_vec();
        own.insert(1, DisplayItem::opacity_group(0.5, MixBlendMode::Normal));
        own.insert(3, DisplayItem::PopOpacity);
        let list: Vec<_> = bar.iter().chain(&own).cloned().collect();
        assert!(divide(&list).is_ok());
    }
}

#[test]
fn a_fixed_box_in_a_sticky_one_of_a_scroll_container_is_not_divided() {
    let items = [
        push(sticky(Some(Rect::new(0.0, 0.0, 160.0, 100.0))), false),
        push(GroupTransform::Fixed, false),
        rect(0.0, 0.0, 160.0, 20.0, GREEN),
        DisplayItem::PopTransform,
        DisplayItem::PopTransform,
    ];
    assert_eq!(divide(&items), Err(Undivided::MovesInGroup));
}

#[test]
fn hostile_lists_are_drawn_as_one_picture() {
    // Many groups inside each other, each with something that moves.
    let nested = |depth: usize| {
        let mut items = Vec::new();
        for _ in 0..depth {
            items.push(DisplayItem::opacity_group(0.9, MixBlendMode::Normal));
            items.push(push(GroupTransform::Fixed, false));
            items.push(rect(0.0, 0.0, 50.0, 50.0, BLUE));
            items.push(DisplayItem::PopTransform);
        }
        items.extend((0..depth).map(|_| DisplayItem::PopOpacity));
        items
    };
    assert!(divide(&nested(8)).is_ok());
    assert_eq!(divide(&nested(9)), Err(Undivided::TooMany));

    // Many layers as large as the window.
    let size = (2000, 1000);
    let p = params(Point::default(), 1.0);
    let covers = |count: usize| {
        let cover = [
            push(GroupTransform::Fixed, false),
            rect(0.0, 0.0, 2000.0, 1000.0, BLUE),
            DisplayItem::PopTransform,
        ];
        finished(&vec![cover; count].concat())
    };
    let mut h = Harness::new();
    assert!(h.draw(&covers(5), p, size, DOWN).is_some());
    h.version += 1;
    assert!(h.draw(&covers(100), p, size, DOWN).is_none());
    assert_eq!(h.cache.stats().bytes, 0);
    // The next frames do not try, and then the page can be layers again.
    h.version += 1;
    let again = (0..40).position(|_| h.draw(&covers(2), p, size, DOWN).is_some());
    assert_eq!(again, Some(30));

    // A layer of many tiles that are almost empty.
    let thin = Matrix::new(1.0, 0.0, 0.0, 0.001, 0.0, 0.0);
    let list = finished(&[
        push(GroupTransform::Matrix(thin), true),
        rect(0.0, 0.0, 0.5, 5e6, RED),
        DisplayItem::PopTransform,
    ]);
    let mut h = Harness::new();
    let picture = h.draw(&list, params(Point::default(), 2.0), size, DOWN);
    assert!(picture.is_none() || h.cache.stats().bytes < 600 << 20);
}

/// True for what a raster of the whole list shows in another way:
///
/// - a `backdrop-filter` inside a scaled or rotated group: its backdrop ends at
///   the edge of the group's layer, which depends on what is drawn;
/// - a fixed box inside a clip path, which the builder does not make (the
///   bounds of the group do not hold it).
fn not_comparable(items: &[DisplayItem]) -> bool {
    let mut turned = Vec::new();
    let mut paths = 0;
    items.iter().any(|item| {
        match item {
            DisplayItem::PushTransform {
                transform: GroupTransform::Matrix(m),
                ..
            } => turned.push(!m.is_translation()),
            DisplayItem::PushTransform { .. } => turned.push(false),
            DisplayItem::PopTransform => drop(turned.pop()),
            DisplayItem::PushSvgClip { .. } => paths += 1,
            DisplayItem::PopSvgClip => paths -= 1,
            _ => {}
        }
        let fixed = matches!(
            item,
            DisplayItem::PushTransform {
                transform: GroupTransform::Fixed,
                ..
            }
        );
        matches!(item, DisplayItem::BackdropFilter { .. }) && turned.contains(&true)
            || fixed && paths > 0
    })
}

/// Puts some items and groups of `items` into boxes that are fixed to the
/// viewport or sticky.
fn fix_some(r: &mut Rng, items: &mut Vec<DisplayItem>) {
    let ends = group_ends(items).expect("the groups nest");
    let starts: Vec<usize> = (0..items.len())
        .filter(|i| ends[*i] > *i || !ends.contains(i))
        .collect();
    let i = starts[r.below(starts.len())];
    let last = ends[i].max(i);
    let transform = if r.below(2) == 0 {
        GroupTransform::Fixed
    } else {
        sticky(None)
    };
    let escapes = r.below(3) == 0;
    let mut wrapped = vec![push(transform, false)];
    if escapes {
        wrapped.insert(0, DisplayItem::PushViewportClip);
    }
    wrapped.extend(items.drain(i..=last));
    wrapped.push(DisplayItem::PopTransform);
    if escapes {
        wrapped.push(DisplayItem::PopClip);
    }
    items.splice(i..i, wrapped);
}

/// Random lists with fixed boxes and composited groups, changed and scrolled:
/// the layers show what a raster of the whole list shows. The edges of what is
/// resampled differ (today's layer has its first px at the group's corner, a
/// tile on the grid), so a few px may differ much.
#[test]
fn random_lists_in_layers_look_like_one_raster() {
    let mut divided = 0;
    let mut moves = 0;
    let mut worst = (0, 0, 0);
    for seed in 0..150u64 {
        let mut r = Rng(0x9e37_79b9_7f4a_7c15 ^ (seed + 1).wrapping_mul(0x2545_f491_4f6c_dd1d));
        let mut items = Vec::new();
        generate(&mut r, &mut items, 0, 7);
        let scale = [1.0, 2.0][r.below(2)];
        let size = ((PAGE.0 * scale) as u32, (PAGE.1 * scale) as u32);
        enrich(&mut r, &mut items);
        for _ in 0..r.below(3) {
            fix_some(&mut r, &mut items);
        }
        let mut h = Harness::new();
        for step in 0..4 {
            let list = finished(&items);
            h.version += 1;
            // The second place uses the division of the first one.
            for _ in 0..2 {
                let sideways = [0.0, 0.0, 9.0][r.below(3)];
                let scroll = Point::new(sideways, r.below(4) as f32 * 7.0);
                let p = params(scroll, scale);
                // What the last frame shows there is what this one will show.
                let input = h.input(&list, p, size, BOTH);
                while h.ahead(&input, &[scroll]) {}
                let moved = h.moved(&input, scroll);
                let picture = h.frame(&list, p, size, BOTH);
                if let Some(moved) = moved {
                    let steps = picture.as_ref().map(|p| &p.steps);
                    assert_eq!(steps, Some(&moved.steps), "{seed} {step}");
                    moves += 1;
                }
                let picture = picture.and_then(|p| h.textures.draw(&p));
                if let Some(picture) = picture.filter(|_| !not_comparable(&items)) {
                    divided += 1;
                    let expected = full(&list, p, size, &mut h.fonts);
                    let count = strange_pixels(&picture, &expected, 24);
                    if count > worst.0 {
                        worst = (count, seed, step);
                    }
                }
            }
            mutate(&mut r, &mut items);
        }
    }
    assert!(divided > 100, "only {divided} lists were divided");
    assert!(moves > 100, "only {moves} frames were moved");
    // A layer and what is next to it may round to a gap of one row.
    assert!(worst.0 < 100, "{worst:?}: px, seed, step");
}
