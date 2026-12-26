//! What the bands of one raster share (`raster/bands.rs`): the composited
//! layers and the coverages of clip paths, and the account of their work. Each
//! band needs the whole of a layer (or finds it in the raster cache); the first
//! band that comes to one makes it, and the others wait for it.
//!
//! A thread that makes a layer can wait for a layer or a coverage inside its
//! content, never for one around it, so the threads cannot wait for each other
//! in a circle.
//!
//! Each band has the budgets of one raster and tells what it did
//! ([`Share::charge`], `Budget::work`). When the bands did more together than
//! `Budget::most_of_bands`, or the shared layers take more memory than the open
//! layers of one pass may, all bands stop, and the frame is drawn in one pass.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

use tiny_skia::Pixmap;

use super::cache::{Charges, Coverage, CoverageKey, LayerParts};
use super::layers::Work;
use crate::display_list::DisplayItem;

/// The place of a shared result: empty until its maker is done, `None` if it
/// did not fit into the budgets.
type Place<T> = Arc<OnceLock<Option<(Arc<T>, Charges)>>>;

/// The first item of a layer's content and the number of items. All bands draw
/// the same lists, so the address stands for the content.
type Content = (usize, usize);

/// The places of the results that differ in their inputs `K` only.
type Places<K, T> = Vec<(K, Place<T>)>;

/// The results that the bands of one raster share.
#[derive(Default)]
pub(super) struct Share {
    layers: Mutex<HashMap<Content, Places<LayerParts, Pixmap>>>,
    /// By [`CoverageKey::fingerprint`].
    coverages: Mutex<HashMap<u64, Places<CoverageKey, Coverage>>>,
    /// The work of all bands, and the pixels of the shared layers that no cache
    /// had.
    total: Mutex<(Work, u64)>,
    stopped: AtomicBool,
}

impl Share {
    /// Adds the work of a band to that of all bands: it had told `told`, and
    /// has done `work`. The bands stop if they are beyond `most` together.
    pub(super) fn charge(&self, told: &Work, work: &Work, most: &Work) {
        let mut total = self.total.lock().unwrap_or_else(PoisonError::into_inner);
        let sum = &mut total.0;
        let add = |sum: &mut u64, told: u64, work: u64| {
            *sum = sum.saturating_add(work).saturating_sub(told);
        };
        add(&mut sum.mask, told.mask, work.mask);
        add(&mut sum.filter, told.filter, work.filter);
        add(&mut sum.transform, told.transform, work.transform);
        add(&mut sum.frame_items, told.frame_items, work.frame_items);
        add(&mut sum.open_layers, told.open_layers, work.open_layers);
        sum.path += work.path - told.path;
        let fits = sum.mask <= most.mask
            && sum.filter <= most.filter
            && sum.transform <= most.transform
            && sum.frame_items <= most.frame_items
            && sum.open_layers <= most.open_layers
            && sum.path <= most.path;
        if !fits && !self.stopped() {
            log::debug!("raster: the bands did {sum:?}, more than {most:?}");
            self.stop();
        }
    }

    /// Counts `pixels` of a layer that the raster holds until its end. The bands
    /// stop if they are more than `most` together.
    pub(super) fn hold(&self, pixels: u64, most: u64) {
        let mut total = self.total.lock().unwrap_or_else(PoisonError::into_inner);
        total.1 = total.1.saturating_add(pixels);
        if total.1 > most && !self.stopped() {
            log::debug!(
                "raster: the bands hold {} px of layers, more than {most}",
                total.1
            );
            self.stop();
        }
    }

    fn stop(&self) {
        self.stopped.store(true, Ordering::Relaxed);
    }

    /// True if the pixels of the bands are not used.
    pub(super) fn stopped(&self) -> bool {
        self.stopped.load(Ordering::Relaxed)
    }

    /// The place of the composited layer with the content `items` and the
    /// other inputs `parts`.
    pub(super) fn layer(&self, items: &[DisplayItem], parts: &LayerParts) -> Place<Pixmap> {
        let content = (items.as_ptr().addr(), items.len());
        let mut layers = self.layers.lock().unwrap_or_else(PoisonError::into_inner);
        let places = layers.entry(content).or_default();
        if let Some((_, place)) = places.iter().find(|(p, _)| p == parts) {
            return Arc::clone(place);
        }
        let place = Place::default();
        places.push((parts.clone(), Arc::clone(&place)));
        place
    }

    /// The place of the coverage with the inputs `key`.
    pub(super) fn coverage(&self, key: &CoverageKey) -> Place<Coverage> {
        let mut coverages = self
            .coverages
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let places = coverages.entry(key.fingerprint()).or_default();
        if let Some((_, place)) = places.iter().find(|(k, _)| k.matches(key)) {
            return Arc::clone(place);
        }
        let place = Place::default();
        places.push((key.clone(), Arc::clone(&place)));
        place
    }
}
