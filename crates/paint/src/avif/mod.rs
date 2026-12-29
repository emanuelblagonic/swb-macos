//! AVIF still images (ADR 0055): the container ([`container`]), the AV1
//! decoder (the `re_rav1d` crate), the color conversion ([`yuv`]) and the
//! rotation and mirroring ([`transform`]).
//!
//! An AVIF file is a HEIF file whose primary item is an AV1 image (`av01`)
//! or a grid of them (`grid`), optionally with an auxiliary alpha image.
//! The specification is <https://aomediacodec.github.io/av1-avif/>. The
//! result is premultiplied RGBA, 8 bits per channel. Not supported: image
//! sequences (`avis` files show their primary item if they have one),
//! overlay items, ICC profiles and the conversion of other primaries and
//! transfer functions than sRGB, depth maps, and `grid` items inside
//! `grid` items.

mod container;
mod obu;
mod transform;
mod yuv;

use std::panic::{AssertUnwindSafe, catch_unwind};

use re_rav1d::dav1d::{Decoder, Picture, Settings};
use thiserror::Error;

use self::container::{Container, Property};
use self::transform::Transform;
use crate::image::MAX_DIMENSION;

/// The most pixels of an AVIF image (4096 x 4096). Lower than the limit of the
/// other formats (`MAX_PIXELS`): detailed content takes up to 3.7 s at this cap
/// (ADR 0055 section 8), on the page thread in a run without a window (ADR 0188).
const MAX_PIXELS: u64 = 16 * 1024 * 1024;

/// The most tiles of a grid.
const MAX_TILES: usize = 1024;

/// What can go wrong with an AVIF file.
#[derive(Debug, Error)]
pub(crate) enum AvifError {
    /// The file is malformed.
    #[error("invalid AVIF file: {0}")]
    Invalid(&'static str),
    /// The file uses a feature that swb does not support.
    #[error("unsupported AVIF feature: {0}")]
    Unsupported(&'static str),
    /// The image is larger than the limits.
    #[error("image too large: {0}x{1}")]
    TooLarge(u32, u32),
    /// The AV1 decoder refused the data.
    #[error("AV1 decoder: {0}")]
    Av1(String),
}

/// A decoded image: premultiplied RGBA, 8 bits per channel.
#[derive(Debug)]
pub(crate) struct Rgba {
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) data: Vec<u8>,
}

/// True if `data` is an AVIF file, by its `ftyp` brands.
pub(crate) fn is_avif(data: &[u8]) -> bool {
    container::sniff(data)
}

/// The size of the image, from the container only. Checks the limits.
pub(crate) fn dimensions(data: &[u8]) -> Result<(u32, u32), AvifError> {
    let container = Container::parse(data)?;
    let plan = Plan::new(&container)?;
    Ok(plan.output_size)
}

/// Decodes the primary image of an AVIF file.
pub(crate) fn decode(data: &[u8]) -> Result<Rgba, AvifError> {
    let container = Container::parse(data)?;
    let plan = Plan::new(&container)?;
    // The decoder is C-like code ported to Rust (ADR 0055): a bug in it
    // must not take the page down.
    catch_unwind(AssertUnwindSafe(|| plan.decode(&container)))
        .unwrap_or(Err(AvifError::Av1("the decoder failed".into())))
}

/// What to decode, from the container.
struct Plan {
    /// The primary image item and its type.
    primary: Item,
    /// The alpha image, and whether the color is premultiplied by it.
    alpha: Option<(Item, bool)>,
    nclx: Option<(u16, bool)>,
    /// The rotation and the mirroring of the item.
    transform: Transform,
    /// The size before the transformations: `ispe` of the primary item.
    size: (u32, u32),
    /// The size after the transformations.
    output_size: (u32, u32),
}

/// An image item: an `av01` image or a grid.
#[derive(Debug, Clone, Copy)]
struct Item {
    id: u32,
    grid: bool,
}

/// The URNs of the auxiliary type of an alpha image
/// (<https://aomediacodec.github.io/av1-avif/#alpha-aux>, and the
/// HEVC one that older files use).
const ALPHA_TYPES: [&str; 2] = [
    "urn:mpeg:mpegB:cicp:systems:auxiliary:alpha",
    "urn:mpeg:hevc:2015:auxid:1",
];

impl Plan {
    fn new(container: &Container<'_>) -> Result<Plan, AvifError> {
        if !container.is_avif {
            return Err(AvifError::Invalid("no avif brand"));
        }
        // Chromium shows nothing for a file without `pitm`.
        let id = container
            .primary
            .ok_or(AvifError::Invalid("the file has no primary item"))?;
        let primary = item(container, id)?;
        let size = ispe(container, id).ok_or(AvifError::Invalid("the primary item has no ispe"))?;
        check_size(size)?;
        let nclx = container.properties(id).find_map(|p| match p {
            Property::Nclx {
                matrix, full_range, ..
            } => Some((*matrix, *full_range)),
            _ => None,
        });
        let alpha = find_alpha(container, id)?;
        if let Some((alpha, _)) = alpha
            && ispe(container, alpha.id) != Some(size)
        {
            return Err(AvifError::Invalid("the alpha image has another size"));
        }
        let transform = Transform::from_properties(container.properties(id));
        let output_size = transform.output_size(size);
        Ok(Plan {
            primary,
            alpha,
            nclx,
            transform,
            size,
            output_size,
        })
    }

    fn decode(&self, container: &Container<'_>) -> Result<Rgba, AvifError> {
        let (width, height) = self.size;
        // The color image and the alpha image each have their own budget.
        let rgb = decode_color(
            container,
            self.primary,
            self.size,
            self.nclx,
            &mut Budget(MAX_PIXELS),
        )?;
        let alpha = match self.alpha {
            Some((alpha, premultiplied)) => Some((
                decode_alpha(container, alpha, self.size, &mut Budget(MAX_PIXELS))?,
                premultiplied,
            )),
            None => None,
        };
        let data = premultiplied_rgba(&rgb, alpha.as_ref().map(|(p, m)| (p.as_slice(), *m)));
        let image = Rgba {
            width,
            height,
            data,
        };
        Ok(self.transform.apply(image))
    }
}

/// Premultiplied RGBA from RGB (3 bytes per pixel) and an alpha plane,
/// which says whether the color is premultiplied already.
fn premultiplied_rgba(rgb: &[u8], alpha: Option<(&[u8], bool)>) -> Vec<u8> {
    let (colors, _) = rgb.as_chunks::<3>();
    let mut data = Vec::with_capacity(colors.len() * 4);
    for (i, color) in colors.iter().enumerate() {
        let [red, green, blue] = *color;
        let pixel = match alpha {
            Some((plane, premultiplied)) => {
                let a = plane.get(i).copied().unwrap_or(255);
                if a == 255 {
                    [red, green, blue, a]
                } else if premultiplied {
                    // A premultiplied channel cannot exceed the alpha
                    // (Chromium clamps it).
                    [red.min(a), green.min(a), blue.min(a), a]
                } else {
                    let scale = |c: u8| crate::image::mul_255(u32::from(c), u32::from(a)) as u8;
                    [scale(red), scale(green), scale(blue), a]
                }
            }
            None => [red, green, blue, 255],
        };
        data.extend_from_slice(&pixel);
    }
    data
}

/// The type check of an item: `av01` or `grid`.
fn item(container: &Container<'_>, id: u32) -> Result<Item, AvifError> {
    match container.item_type(id) {
        Some(t) if &t == b"av01" => Ok(Item { id, grid: false }),
        Some(t) if &t == b"grid" => Ok(Item { id, grid: true }),
        Some(_) => Err(AvifError::Unsupported("the primary item is not AV1")),
        None => Err(AvifError::Invalid("the primary item does not exist")),
    }
}

/// The `ispe` property of an item.
fn ispe(container: &Container<'_>, id: u32) -> Option<(u32, u32)> {
    container.properties(id).find_map(|p| match p {
        Property::Ispe(w, h) => Some((*w, *h)),
        _ => None,
    })
}

/// The alpha auxiliary image of an item (an item with an alpha `auxC`
/// that refers to it with `auxl`), and whether the color is premultiplied
/// (a `prem` reference from the item to the alpha image).
fn find_alpha(container: &Container<'_>, id: u32) -> Result<Option<(Item, bool)>, AvifError> {
    for candidate in container.references_to(id, *b"auxl") {
        let is_alpha = container
            .properties(candidate)
            .any(|p| matches!(p, Property::AuxC(t) if ALPHA_TYPES.contains(&t.as_str())));
        if is_alpha {
            let premultiplied = container.references_from(id, *b"prem").contains(&candidate);
            return Ok(Some((item(container, candidate)?, premultiplied)));
        }
    }
    Ok(None)
}

/// Rejects sizes beyond the limits of images (as the other formats).
fn check_size((width, height): (u32, u32)) -> Result<(), AvifError> {
    if width == 0
        || height == 0
        || width > MAX_DIMENSION
        || height > MAX_DIMENSION
        || u64::from(width) * u64::from(height) > MAX_PIXELS
    {
        return Err(AvifError::TooLarge(width, height));
    }
    Ok(())
}

/// The pixels that the decoders may still produce for one image.
struct Budget(u64);

impl Budget {
    fn charge(&mut self, (width, height): (u32, u32)) -> Result<(), AvifError> {
        let pixels = u64::from(width) * u64::from(height);
        self.0 = self
            .0
            .checked_sub(pixels)
            .ok_or(AvifError::TooLarge(width, height))?;
        Ok(())
    }
}

/// Decodes a color item to RGB (3 bytes per pixel) of `size`.
fn decode_color(
    container: &Container<'_>,
    item: Item,
    size: (u32, u32),
    nclx: Option<(u16, bool)>,
    budget: &mut Budget,
) -> Result<Vec<u8>, AvifError> {
    let convert = |picture: &Picture| {
        let (matrix, full) = color_of(picture, nclx);
        yuv::to_rgb(picture, matrix, full)
    };
    compose(container, item, size, 3, budget, &convert)
}

/// Decodes an alpha item to alpha values (1 byte per pixel).
fn decode_alpha(
    container: &Container<'_>,
    item: Item,
    size: (u32, u32),
    budget: &mut Budget,
) -> Result<Vec<u8>, AvifError> {
    let convert = |picture: &Picture| Ok(yuv::to_alpha(picture, picture_full_range(picture)));
    compose(container, item, size, 1, budget, &convert)
}

fn picture_full_range(picture: &Picture) -> bool {
    use re_rav1d::dav1d::pixel::YUVRange;
    matches!(picture.color_range(), YUVRange::Full)
}

/// The matrix and the range for a picture: the matrix of `colr` if there
/// is one, else the one of the AV1 sequence header; the range of `colr` if
/// there is one, else the one of the sequence header (Chromium follows
/// `colr` when it disagrees with the sequence header: measured with
/// `variant-colr-*`).
fn color_of(picture: &Picture, nclx: Option<(u16, bool)>) -> (yuv::Matrix, bool) {
    let code = match nclx {
        Some((matrix, _)) if matrix != 2 => matrix,
        _ => picture.matrix_coefficients() as u16,
    };
    let matrix = yuv::Matrix::from_code(code).unwrap_or(yuv::Matrix::YCbCr {
        kr: 0.299,
        kb: 0.114,
    });
    let full = nclx.map_or_else(|| picture_full_range(picture), |(_, full)| full);
    (matrix, full)
}

/// Decodes an item to `channels` bytes per pixel, converting each AV1
/// picture with `convert`. A grid is composed of its tiles.
fn compose(
    container: &Container<'_>,
    item: Item,
    size: (u32, u32),
    channels: usize,
    budget: &mut Budget,
    convert: &dyn Fn(&Picture) -> Result<Vec<u8>, AvifError>,
) -> Result<Vec<u8>, AvifError> {
    if !item.grid {
        budget.charge(size)?;
        let picture = decode_av1(container, item.id, size)?;
        if (picture.width(), picture.height()) != size {
            return Err(AvifError::Invalid("the picture is not the size of ispe"));
        }
        return convert(&picture);
    }
    let grid = Grid::read(container, item.id)?;
    if (grid.width, grid.height) != size {
        return Err(AvifError::Invalid("the grid is not the size of ispe"));
    }
    let tile = grid_tile_size(container, &grid)?;
    let (width, height) = (size.0 as usize, size.1 as usize);
    let (tw, th) = (tile.0 as usize, tile.1 as usize);
    let mut canvas = vec![0u8; width * height * channels];
    for (i, &tile_id) in grid.tiles.iter().enumerate() {
        budget.charge(tile)?;
        let picture = decode_av1(container, tile_id, tile)?;
        if (picture.width(), picture.height()) != tile {
            return Err(AvifError::Invalid("the tiles of a grid differ in size"));
        }
        let pixels = convert(&picture)?;
        let (col, row) = (i % grid.columns, i / grid.columns);
        let (x0, y0) = (col * tw, row * th);
        let copy = tw.min(width.saturating_sub(x0)) * channels;
        for y in 0..th.min(height.saturating_sub(y0)) {
            let src = pixels.get(y * tw * channels..y * tw * channels + copy);
            let at = ((y0 + y) * width + x0) * channels;
            if let (Some(src), Some(dst)) = (src, canvas.get_mut(at..at + copy)) {
                dst.copy_from_slice(src);
            }
        }
    }
    Ok(canvas)
}

/// The size of the tiles of a grid, from the container, checked against the
/// output before any tile decodes: all tiles have one size, the tiles cover
/// the output (section 6.6.2.3.1 of ISO/IEC 23008-12), and none starts
/// outside it (Chromium shows nothing for such a grid).
fn grid_tile_size(container: &Container<'_>, grid: &Grid) -> Result<(u32, u32), AvifError> {
    let mut size: Option<(u32, u32)> = None;
    for &tile_id in &grid.tiles {
        if container.item_type(tile_id).as_ref() != Some(b"av01") {
            return Err(AvifError::Unsupported("a grid tile that is not AV1"));
        }
        let declared = ispe(container, tile_id).ok_or(AvifError::Invalid("a tile has no ispe"))?;
        check_size(declared)?;
        if *size.get_or_insert(declared) != declared {
            return Err(AvifError::Invalid("the tiles of a grid differ in size"));
        }
    }
    let tile = size.ok_or(AvifError::Invalid("a grid without tiles"))?;
    let (width, height) = (u64::from(grid.width), u64::from(grid.height));
    let (columns, rows) = (grid.columns as u64, grid.rows as u64);
    let (tw, th) = (u64::from(tile.0), u64::from(tile.1));
    if tw * columns < width || th * rows < height {
        return Err(AvifError::Invalid("the tiles do not cover the grid"));
    }
    if tw * (columns - 1) >= width || th * (rows - 1) >= height {
        return Err(AvifError::Invalid("a grid tile lies outside the image"));
    }
    Ok(tile)
}

/// A `grid` item (ISO/IEC 23008-12 section 6.6.2.3).
struct Grid {
    rows: usize,
    columns: usize,
    width: u32,
    height: u32,
    tiles: Vec<u32>,
}

impl Grid {
    fn read(container: &Container<'_>, id: u32) -> Result<Grid, AvifError> {
        let data = container.item_data(id)?;
        let [version, flags, rows, columns, rest @ ..] = data.as_slice() else {
            return Err(AvifError::Invalid("a truncated grid"));
        };
        if *version != 0 {
            return Err(AvifError::Unsupported("grid version"));
        }
        let wide = flags & 1 != 0;
        // The output size: two 16-bit or two 32-bit numbers.
        let field = if wide { 4 } else { 2 };
        let number = |at: usize| -> Option<u32> {
            let bytes = rest.get(at..at + field)?;
            Some(bytes.iter().fold(0, |n, &b| n << 8 | u32::from(b)))
        };
        let (Some(width), Some(height)) = (number(0), number(field)) else {
            return Err(AvifError::Invalid("a truncated grid"));
        };
        let (rows, columns) = (usize::from(*rows) + 1, usize::from(*columns) + 1);
        let tiles = container.references_from(id, *b"dimg");
        if rows * columns > MAX_TILES || tiles.len() != rows * columns {
            return Err(AvifError::Invalid("the grid and its tiles do not match"));
        }
        check_size((width, height))?;
        Ok(Grid {
            rows,
            columns,
            width,
            height,
            tiles,
        })
    }
}

/// Decodes the AV1 data of an `av01` item. `size` is the size that the
/// container declares: the decoder refuses a larger frame before it
/// allocates it.
fn decode_av1(container: &Container<'_>, id: u32, size: (u32, u32)) -> Result<Picture, AvifError> {
    let mut data = container
        .properties(id)
        .find_map(|p| match p {
            Property::Av1c(obus) => Some(obus.clone()),
            _ => None,
        })
        .unwrap_or_default();
    data.extend(container.item_data(id)?);
    // The decoder checks its arguments and aborts the process, not the
    // thread, for empty data.
    if data.is_empty() {
        return Err(AvifError::Invalid("an item has no data"));
    }
    obu::check_one_frame(&data)?;
    let area = u64::from(size.0) * u64::from(size.1);
    let av1 = |e: re_rav1d::dav1d::Error| AvifError::Av1(e.to_string());
    let mut settings = Settings::new();
    // One thread: a still image is one frame, and a window decodes several
    // images at once (ADR 0188).
    settings.set_n_threads(1);
    settings.set_max_frame_delay(1);
    settings.set_all_layers(false);
    settings.set_frame_size_limit(u32::try_from(area).unwrap_or(u32::MAX));
    let mut decoder = Decoder::with_settings(&settings).map_err(av1)?;
    let mut pending = match decoder.send_data(data, None, None, None) {
        Ok(()) => false,
        Err(e) if e.is_again() => true,
        Err(e) => return Err(av1(e)),
    };
    for _ in 0..4 {
        match decoder.get_picture() {
            Ok(picture) => return Ok(picture),
            Err(e) if e.is_again() => {}
            Err(e) => return Err(av1(e)),
        }
        if !pending {
            break;
        }
        pending = match decoder.send_pending_data() {
            Ok(()) => false,
            Err(e) if e.is_again() => true,
            Err(e) => return Err(av1(e)),
        };
    }
    Err(AvifError::Av1("no picture in the data".into()))
}
