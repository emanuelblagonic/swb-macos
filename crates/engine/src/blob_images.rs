//! The images of `blob:` URLs: their pixels can go before the document does.
//!
//! A document keeps the images of its other URLs until it goes. A page can make any number of
//! Blob URLs, though, one for each frame of a camera, and shows only the last of them. So:
//!
//! - an image that no element, style or waiting load names goes with its pixels;
//! - an image that only elements outside the document have (`new Image()`) can still be drawn
//!   into a canvas, also after its URL was revoked. When such images have more than
//!   [`MAX_DETACHED_PIXELS`], the pixels of those that were not used for the longest time go,
//!   and come back from the file ([`ImageState::Packed`]). The image that was used last keeps
//!   its pixels at any size, so that a script that draws one large image again and again does
//!   not decode it each time. Past [`MAX_DETACHED_FILES`] the files go too: a script never
//!   tells when it is done with an element.
//!
//! The search for these images costs a pass over the images of the document. It runs when the
//! images that came since the last one have [`SWEEP_PIXELS`] or are [`SWEEP_IMAGES`].

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use swb_net::{Response, Url};

use crate::resources::{ImageState, Images};

/// The bytes of pixels after which the unused images are searched.
const SWEEP_PIXELS: usize = 64 << 20;

/// The number of images after which they are searched.
const SWEEP_IMAGES: usize = 1_024;

/// The most bytes of pixels of images that only elements outside the document have.
const MAX_DETACHED_PIXELS: usize = 256 << 20;

/// The most bytes of their files.
const MAX_DETACHED_FILES: usize = 256 << 20;

/// The `blob:` images of a document.
#[derive(Debug, Default)]
pub(crate) struct BlobImages {
    images: HashMap<Url, BlobImage>,
    /// The images that styles asked for: they stay, as the styles that name them can come back.
    styled: HashSet<Url>,
    new_pixels: usize,
    new_images: usize,
    uses: u64,
    warned: bool,
}

#[derive(Debug, Default)]
struct BlobImage {
    /// The file and its type, for a raster image without animation.
    file: Option<(Vec<u8>, Option<String>)>,
    /// The number of the last use: the smallest is the oldest.
    used: u64,
}

/// Which images the elements of a document name.
#[derive(Debug, Default)]
pub(crate) struct NamedImages {
    /// Those of elements in the document, and those that something waits for.
    pub(crate) shown: HashSet<Url>,
    /// Those of other elements.
    pub(crate) detached: HashSet<Url>,
}

impl BlobImages {
    /// True if enough images came for a search.
    pub(crate) fn sweep_is_due(&self) -> bool {
        self.new_pixels >= SWEEP_PIXELS || self.new_images >= SWEEP_IMAGES
    }

    /// True if there is nothing to search.
    pub(crate) fn is_empty(&self) -> bool {
        self.images.is_empty()
    }

    /// A style asks for the image of `key`.
    pub(crate) fn note_style(&mut self, key: &Url) {
        if is_blob(key) {
            self.styled.insert(key.clone());
        }
    }

    fn touch(&mut self, key: &Url) {
        if let Some(image) = self.images.get_mut(key) {
            self.uses += 1;
            image.used = self.uses;
        }
    }
}

fn is_blob(key: &Url) -> bool {
    key.scheme() == "blob"
}

impl Images {
    /// Records the image of `key`, which has just come with `response` (`None`: an animated
    /// image, whose decoder has the file). Does nothing for the images of other URLs.
    pub(crate) fn note_blob(&mut self, key: &Url, response: Option<Response>) {
        if !is_blob(key) {
            return;
        }
        let pixels = self.pixels_of(key);
        let file = response.filter(|_| pixels > 0).map(|response| {
            let kind = response.content_type().map(|c| c.essence);
            (response.body, kind)
        });
        let blobs = &mut self.blobs;
        blobs
            .images
            .insert(key.clone(), BlobImage { file, used: 0 });
        blobs.touch(key);
        blobs.new_images += 1;
        blobs.new_pixels = blobs.new_pixels.saturating_add(pixels);
    }

    /// The bytes of the pixels of the loaded raster image of `key`.
    fn pixels_of(&self, key: &Url) -> usize {
        match self.by_url.get(key) {
            Some(ImageState::Loaded(image)) => image.raster().map_or(0, |pixels| {
                (pixels.width() as usize)
                    .saturating_mul(pixels.height() as usize)
                    .saturating_mul(4)
            }),
            _ => 0,
        }
    }

    /// The image of `key` is used now: its pixels come back if they went.
    pub(crate) fn unpack(&mut self, key: &Url) {
        if self.blobs.is_empty() {
            return;
        }
        self.blobs.touch(key);
        let Some(&ImageState::Packed(size)) = self.by_url.get(key) else {
            return;
        };
        let Some((body, kind)) = self.blobs.images.get(key).and_then(|i| i.file.as_ref()) else {
            return;
        };
        let bytes = body.len();
        match swb_paint::decode_in_document(body, kind.as_deref(), &self.counting) {
            Ok(image) => {
                self.by_url
                    .insert(key.clone(), ImageState::Loaded(Arc::new(image)));
                if self.admit(key, bytes) {
                    let pixels = self.pixels_of(key);
                    self.blobs.new_pixels = self.blobs.new_pixels.saturating_add(pixels);
                } else {
                    // The page has no room now; it can have some later. Until then a canvas
                    // draws nothing of it (ADR 0065 section 3).
                    log::warn!("image {key}: no room for its pixels; it is not drawn");
                    self.by_url.insert(key.clone(), ImageState::Packed(size));
                }
            }
            Err(e) => log::warn!("image {key}: {e}"),
        }
    }

    /// Drops the images that nothing names, and packs those of detached elements that are too
    /// many; all of them for `room`, when the page has no room for the next image.
    pub(crate) fn sweep_blobs(&mut self, named: &NamedImages, room: bool) {
        self.sweep_blobs_to(
            named,
            if room { 0 } else { MAX_DETACHED_PIXELS },
            MAX_DETACHED_FILES,
        );
    }

    fn sweep_blobs_to(&mut self, named: &NamedImages, max_pixels: usize, max_files: usize) {
        self.blobs.new_pixels = 0;
        self.blobs.new_images = 0;
        let mut detached = Vec::new();
        let mut unused = Vec::new();
        for (key, image) in &self.blobs.images {
            if named.shown.contains(key) || self.blobs.styled.contains(key) {
                continue;
            }
            if named.detached.contains(key) {
                detached.push((image.used, key.clone()));
            } else {
                unused.push(key.clone());
            }
        }
        for key in unused {
            self.drop_blob(&key);
        }
        // The last used first.
        detached.sort_unstable_by_key(|(used, _)| std::cmp::Reverse(*used));
        let (mut pixels, mut files) = (0_usize, 0_usize);
        for (used, key) in detached {
            let file = self.blobs.images.get(&key).and_then(|i| i.file.as_ref());
            let Some(file) = file.map(|(body, _)| body.len()) else {
                // A vector or animated image stays: there is nothing to make it from.
                continue;
            };
            files = files.saturating_add(file);
            if files > max_files {
                if !std::mem::replace(&mut self.blobs.warned, true) {
                    log::warn!(
                        "the images of blobs that elements outside the document have are too large: the oldest go"
                    );
                }
                self.drop_blob(&key);
                continue;
            }
            pixels = pixels.saturating_add(self.pixels_of(&key));
            // `max_pixels` is 0 when the page needs the room.
            let last = used == self.blobs.uses && max_pixels > 0;
            if pixels > max_pixels
                && !last
                && let Some(ImageState::Loaded(image)) = self.by_url.get(&key)
            {
                let size = image.natural_size();
                self.by_url.insert(key.clone(), ImageState::Packed(size));
                self.held.remove(&key);
            }
        }
    }

    fn drop_blob(&mut self, key: &Url) {
        self.blobs.images.remove(key);
        self.by_url.remove(key);
        self.cross_origin.remove(key);
        self.held.remove(key);
        self.animated.forget(key);
    }
}

#[cfg(test)]
mod tests {
    use swb_net::{ByteBudget, Headers};
    use swb_paint::{ImageRef, ImageSizes};

    use super::*;

    /// The bytes of the pixels of a test image of 100 x 100 px.
    const PIXELS: usize = 100 * 100 * 4;

    fn key(name: &str) -> Url {
        Url::parse(&format!("blob:http://a.test/{name}")).unwrap()
    }

    fn load(images: &mut Images, key: &Url) -> usize {
        let png = swb_paint::Pixmap::new(100, 100)
            .unwrap()
            .encode_png()
            .unwrap();
        let bytes = png.len();
        let response = Response {
            url: key.clone(),
            status: 200,
            headers: Headers::new(),
            body: png,
            redirected: false,
        };
        let state = ImageState::decode(key, &response, &images.counting);
        images.by_url.insert(key.clone(), state);
        assert!(images.admit(key, bytes));
        images.note_blob(key, Some(response));
        bytes
    }

    fn state(images: &Images, key: &Url) -> &'static str {
        match images.by_url.get(key) {
            None => "gone",
            Some(ImageState::Loaded(_)) => "loaded",
            Some(ImageState::Packed(_)) => "packed",
            Some(_) => "other",
        }
    }

    #[test]
    fn unused_images_go_and_detached_ones_are_packed() {
        let budget = ByteBudget::new(10 * PIXELS);
        let mut images = Images::default();
        images.attach_budget(Arc::clone(&budget), Arc::default(), Arc::default());
        let [shown, styled, unused, old, new] =
            ["shown", "styled", "unused", "old", "new"].map(key);
        images.blobs.note_style(&styled);
        let mut file = 0;
        for key in [&shown, &styled, &unused, &old, &new] {
            file = load(&mut images, key);
        }
        assert_eq!(budget.used(), 5 * PIXELS);
        let named = NamedImages {
            shown: [shown.clone()].into(),
            detached: [old.clone(), new.clone()].into(),
        };
        images.sweep_blobs_to(&named, PIXELS, 10 * file);
        let states =
            |images: &Images| [&shown, &styled, &unused, &old, &new].map(|k| state(images, k));
        assert_eq!(
            states(&images),
            ["loaded", "loaded", "gone", "packed", "loaded"]
        );
        assert_eq!(budget.used(), 3 * PIXELS);

        // A packed image has its size, and its pixels again when it is used.
        let size_of = |images: &Images, key: &Url| images.size(&ImageRef::Url(key.as_str().into()));
        assert!(size_of(&images, &old).is_some());
        assert_eq!(size_of(&images, &old), size_of(&images, &new));
        images.unpack(&old);
        assert_eq!(state(&images, &old), "loaded");
        assert_eq!(budget.used(), 4 * PIXELS);
        // It is the last used now.
        images.sweep_blobs_to(&named, PIXELS, 10 * file);
        assert_eq!(
            states(&images),
            ["loaded", "loaded", "gone", "loaded", "packed"]
        );

        // The last used one keeps its pixels, however large it is.
        images.sweep_blobs_to(&named, PIXELS / 2, 10 * file);
        assert_eq!(state(&images, &old), "loaded");

        // Past the limit of the files the oldest goes.
        images.sweep_blobs_to(&named, PIXELS, file);
        assert_eq!(
            states(&images),
            ["loaded", "loaded", "gone", "loaded", "gone"]
        );
        // Nothing of other URLs is touched.
        let other = Url::parse("http://a.test/x.png").unwrap();
        images.by_url.insert(other.clone(), ImageState::Loading);
        images.sweep_blobs(&NamedImages::default(), true);
        assert_eq!(states(&images), ["gone", "loaded", "gone", "gone", "gone"]);
        assert_eq!(state(&images, &other), "other");
        assert_eq!(budget.used(), PIXELS);
    }

    #[test]
    fn a_packed_image_waits_for_room() {
        let budget = ByteBudget::new(PIXELS);
        let mut images = Images::default();
        images.attach_budget(Arc::clone(&budget), Arc::default(), Arc::default());
        let (first, second) = (key("first"), key("second"));
        load(&mut images, &first);
        let named = NamedImages {
            detached: [first.clone(), second.clone()].into(),
            ..NamedImages::default()
        };
        images.sweep_blobs(&named, true);
        load(&mut images, &second);
        images.unpack(&first);
        assert_eq!(state(&images, &first), "packed");
        images.sweep_blobs(&named, true);
        images.unpack(&first);
        assert_eq!(state(&images, &first), "loaded");
    }
}
