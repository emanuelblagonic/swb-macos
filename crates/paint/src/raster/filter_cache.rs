//! A cache of filter results (ADR 0045, amendment of 2026-12-09): the
//! pixels that the steps of a filter group (`crate::filter::apply`) make
//! from the pixels of its layer. A box shadow is a blur group around a
//! fill, and a page that animates elsewhere draws the same shadows again in
//! every frame; the blur is most of their cost.
//!
//! The key is everything that the result depends on: the steps (the filter
//! functions in device px), the size of the layer, and its pixels, as a
//! 128-bit hash with a seed that is random for each cache (a page cannot
//! plan a collision). The pixels are the layer after the group's content is
//! drawn into it, so the shape, the radii, the blur, the spread, the color,
//! the device scale, the offset against the pixel grid, the visible area
//! and the part of a raster of parts are all in them: a hit gives the pixels
//! that the steps give, bit for bit. A hit still draws the content (a fill
//! is cheap), so the budgets of a raster are charged as without the cache.
//!
//! The limits: the cache holds at most [`LIMIT_BYTES`] and [`MAX_ENTRIES`]
//! entries, drops the least recently used to make room, and keeps no result
//! larger than half of the limit. A result is kept only when its key missed
//! before (in one of the last [`RECENT_MISSES`] misses), and layers of
//! fewer than [`MIN_PIXELS`] pixels do not use the cache, so a shadow that
//! changes in every frame costs the hash of its layer (about 1.5 % of the
//! blur) and keeps nothing.

use std::collections::VecDeque;
use std::hash::{BuildHasher, Hasher};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use crate::filter::Op;

/// The memory limit of the results: 48 MiB.
const LIMIT_BYTES: usize = 48 * 1024 * 1024;

/// The most results kept.
const MAX_ENTRIES: usize = 128;

/// The number of recent misses that the cache remembers: a result is kept
/// on its second miss. Two for each entry, so a page that draws up to
/// [`MAX_ENTRIES`] distinct filter layers in each frame sees each key
/// again inside the window.
const RECENT_MISSES: usize = 2 * MAX_ENTRIES;

/// The smallest layer (in pixels) that uses the cache: the blur of a
/// smaller one costs about as much as the lookup.
const MIN_PIXELS: usize = 4096;

/// The inputs of a filter result.
#[derive(Clone, Debug)]
pub(super) struct FilterKey {
    ops: Vec<Op>,
    size: (usize, usize),
    hash: [u64; 2],
    /// A number that equal keys share (and few others do): the hash of the
    /// pixels and of the steps.
    fingerprint: u64,
}

impl FilterKey {
    /// Whether the two keys give the same result.
    fn same(&self, other: &FilterKey) -> bool {
        self.hash == other.hash && self.size == other.size && self.ops == other.ops
    }
}

#[derive(Debug)]
struct Entry {
    key: FilterKey,
    output: Arc<[u8]>,
    last_use: u64,
}

#[derive(Debug, Default)]
struct State {
    entries: Vec<Entry>,
    /// The hashes of the last misses, oldest first.
    misses: VecDeque<u64>,
    bytes: usize,
    clock: u64,
    hits: u64,
    lookups: u64,
    peak_bytes: usize,
}

impl State {
    /// Whether the result of `key` is to be kept: its key missed twice in
    /// the window, and no other raster thread kept it since.
    fn wants(&self, key: &FilterKey) -> bool {
        self.misses
            .iter()
            .filter(|&&m| m == key.fingerprint)
            .count()
            >= 2
            && !self.entries.iter().any(|e| e.key.same(key))
    }
}

/// The counts of a [`FilterCache`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct FilterStats {
    /// The bytes of the results now.
    pub(crate) bytes: usize,
    /// The most bytes at one time.
    pub(crate) peak_bytes: usize,
    /// The results now.
    pub(crate) entries: usize,
    /// Lookups that found a result.
    pub(crate) hits: u64,
    /// Lookups that found none.
    pub(crate) misses: u64,
}

/// The kept results of filters.
#[derive(Debug)]
pub(super) struct FilterCache {
    state: Mutex<State>,
    enabled: AtomicBool,
    /// The seed of the hash.
    seed: u64,
    limit: usize,
    max_entries: usize,
}

impl Default for FilterCache {
    fn default() -> Self {
        FilterCache::with_limits(LIMIT_BYTES, MAX_ENTRIES)
    }
}

impl FilterCache {
    pub(super) fn with_limits(limit: usize, max_entries: usize) -> Self {
        let mut h = std::collections::hash_map::RandomState::new().build_hasher();
        h.write_u64(0x5eed);
        FilterCache {
            state: Mutex::new(State::default()),
            enabled: AtomicBool::new(true),
            seed: h.finish(),
            limit,
            max_entries,
        }
    }

    pub(super) fn set_enabled(&self, enabled: bool) {
        self.enabled.store(enabled, Ordering::Relaxed);
    }

    pub(super) fn clear(&self) {
        let mut state = self.lock();
        state.entries.clear();
        state.misses.clear();
        state.bytes = 0;
    }

    pub(super) fn stats(&self) -> FilterStats {
        let state = self.lock();
        FilterStats {
            bytes: state.bytes,
            peak_bytes: state.peak_bytes,
            entries: state.entries.len(),
            hits: state.hits,
            misses: state.lookups - state.hits,
        }
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The key of the steps `ops` on the layer `data` of `width` by
    /// `height` pixels, or `None` if the layer does not use the cache.
    pub(super) fn key(
        &self,
        ops: &[Op],
        data: &[u8],
        width: usize,
        height: usize,
    ) -> Option<FilterKey> {
        if !self.enabled.load(Ordering::Relaxed)
            || width.saturating_mul(height) < MIN_PIXELS
            || data.len() / 2 > self.limit
        {
            return None;
        }
        let hash = hash_pixels(data, self.seed);
        // The steps go into the fingerprint as their text (a few bytes):
        // the same pixels with other steps are another result. Those of a `filter`
        // element can have many numbers, which `same` compares.
        let mut h = std::collections::hash_map::DefaultHasher::new();
        h.write_u64(hash[0]);
        for op in ops {
            match op {
                Op::Graph(graph) => graph.hash_roughly(&mut h),
                op => h.write(format!("{op:?}").as_bytes()),
            }
        }
        Some(FilterKey {
            ops: ops.to_vec(),
            size: (width, height),
            hash,
            fingerprint: h.finish(),
        })
    }

    /// The result kept for `key`.
    pub(super) fn find(&self, key: &FilterKey) -> Option<Arc<[u8]>> {
        let mut state = self.lock();
        state.clock += 1;
        state.lookups += 1;
        let now = state.clock;
        let found = state.entries.iter_mut().find(|e| e.key.same(key)).map(|e| {
            e.last_use = now;
            Arc::clone(&e.output)
        });
        if found.is_some() {
            state.hits += 1;
        } else {
            if state.misses.len() == RECENT_MISSES {
                state.misses.pop_front();
            }
            state.misses.push_back(key.fingerprint);
        }
        found
    }

    /// Keeps the `output` of `key` if the key missed before.
    pub(super) fn keep(&self, key: FilterKey, output: &[u8]) {
        if output.len() > self.limit / 2
            || !self.enabled.load(Ordering::Relaxed)
            || !self.lock().wants(&key)
        {
            return;
        }
        // The copy is made outside the lock (other raster threads wait
        // less), and only for a result that is kept: a shadow that changes
        // in every frame copies nothing.
        let output: Arc<[u8]> = Arc::from(output);
        let mut state = self.lock();
        if !state.wants(&key) {
            return;
        }
        while state.bytes + output.len() > self.limit || state.entries.len() >= self.max_entries {
            let Some(oldest) = state
                .entries
                .iter()
                .enumerate()
                .min_by_key(|(_, e)| e.last_use)
                .map(|(i, _)| i)
            else {
                break;
            };
            let old = state.entries.swap_remove(oldest);
            state.bytes -= old.output.len();
        }
        state.clock += 1;
        let last_use = state.clock;
        state.bytes += output.len();
        state.peak_bytes = state.peak_bytes.max(state.bytes);
        state.entries.push(Entry {
            key,
            output,
            last_use,
        });
    }
}

/// A 128-bit hash of `data`: four lanes of multiply and rotate over the
/// 8-byte words (a tail is zero-padded and the length is mixed in), mixed
/// at the end. Not a cryptographic hash; the seed is random.
///
/// The multipliers are the first 64 bits of the fractional part of the
/// square roots of 103, 107, 109, 113 and 127, made odd: numbers with
/// no structure, which anyone can compute again.
fn hash_pixels(data: &[u8], seed: u64) -> [u64; 2] {
    const P: [u64; 4] = [
        0x261d_c1f2_b8a9_98c9,
        0x5815_a7be_0543_c11d,
        0x70b7_ed67_fc9b_5c43,
        0xa151_3c69_681a_d6d5,
    ];
    const MIX: u64 = 0x44f9_3635_80e8_3d03;
    let mut lanes = [seed, !seed, seed.rotate_left(17), seed ^ P[0]];
    let (words, tail) = data.as_chunks::<32>();
    for block in words {
        for (i, lane) in lanes.iter_mut().enumerate() {
            let at = i * 8;
            let w = u64::from_le_bytes([
                block[at],
                block[at + 1],
                block[at + 2],
                block[at + 3],
                block[at + 4],
                block[at + 5],
                block[at + 6],
                block[at + 7],
            ]);
            *lane = (lane.rotate_left(27) ^ w).wrapping_mul(P[i]);
        }
    }
    let mut padded = [0_u8; 32];
    padded[..tail.len()].copy_from_slice(tail);
    for (i, lane) in lanes.iter_mut().enumerate() {
        let at = i * 8;
        let mut w = [0_u8; 8];
        w.copy_from_slice(&padded[at..at + 8]);
        *lane = (lane.rotate_left(27) ^ u64::from_le_bytes(w)).wrapping_mul(P[i]);
    }
    let finish = |mut x: u64| {
        x ^= x >> 32;
        x = x.wrapping_mul(MIX);
        x ^= x >> 32;
        x = x.wrapping_mul(MIX);
        x ^ (x >> 32)
    };
    let length = data.len() as u64;
    let a = finish(lanes[0] ^ lanes[1].rotate_left(21) ^ length);
    let b = finish(lanes[2] ^ lanes[3].rotate_left(43) ^ a);
    let c = finish(lanes[0].wrapping_add(lanes[2]) ^ lanes[1].wrapping_mul(lanes[3] | 1));
    [a ^ c.rotate_left(7), b ^ c]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_hash_sees_every_byte_and_the_length() {
        let mut data = vec![0_u8; 1000];
        let base = hash_pixels(&data, 1);
        assert_eq!(base, hash_pixels(&data, 1));
        assert_ne!(base, hash_pixels(&data, 2));
        for at in [0, 7, 31, 32, 500, 991, 999] {
            data[at] = 1;
            assert_ne!(base, hash_pixels(&data, 1), "byte {at}");
            data[at] = 0;
        }
        assert_ne!(base, hash_pixels(&data[..999], 1));
    }

    fn key(cache: &FilterCache, byte: u8) -> FilterKey {
        let data = vec![byte; 100 * 100 * 4];
        cache.key(&[Op::Blur(3.0)], &data, 100, 100).expect("a key")
    }

    #[test]
    fn a_result_is_kept_on_the_second_miss_and_bounded() {
        let cache = FilterCache::with_limits(100 * 100 * 4 * 2, 8);
        let out = vec![9_u8; 100 * 100 * 4];
        let k = key(&cache, 1);
        assert!(cache.find(&k).is_none());
        cache.keep(k.clone(), &out);
        assert_eq!(cache.stats().entries, 0);
        assert!(cache.find(&k).is_none());
        cache.keep(k.clone(), &out);
        assert_eq!(cache.find(&k).as_deref(), Some(out.as_slice()));
        // Two more results exceed the limit of two: the oldest goes.
        for byte in [2, 3] {
            let k = key(&cache, byte);
            for _ in 0..2 {
                assert!(cache.find(&k).is_none());
                cache.keep(k.clone(), &out);
            }
        }
        assert!(cache.stats().bytes <= 100 * 100 * 4 * 2);
        assert!(cache.find(&k).is_none());
        // Other steps, another size or a disabled cache find nothing.
        let data = vec![2_u8; 100 * 100 * 4];
        assert!(cache.key(&[Op::Blur(4.0)], &data, 100, 100).is_some());
        cache.set_enabled(false);
        assert!(cache.key(&[Op::Blur(3.0)], &data, 100, 100).is_none());
    }

    /// The same bytes as a layer of another size or with other steps give
    /// another result, and find nothing.
    #[test]
    fn the_size_and_the_steps_are_in_the_key() {
        let cache = FilterCache::default();
        let data = vec![5_u8; 100 * 100 * 4];
        let out = vec![9_u8; 100 * 100 * 4];
        let kept = cache.key(&[Op::Blur(3.0)], &data, 100, 100).expect("a key");
        for _ in 0..2 {
            assert!(cache.find(&kept).is_none());
            cache.keep(kept.clone(), &out);
        }
        assert!(cache.find(&kept).is_some());
        let other_size = cache.key(&[Op::Blur(3.0)], &data, 50, 200).expect("a key");
        assert!(cache.find(&other_size).is_none());
        let other_steps = cache.key(&[Op::Blur(4.0)], &data, 100, 100).expect("a key");
        assert!(cache.find(&other_steps).is_none());
    }

    /// A result that another raster thread kept first is not kept again.
    #[test]
    fn a_result_is_kept_once() {
        let cache = FilterCache::default();
        let out = vec![9_u8; 100 * 100 * 4];
        let k = key(&cache, 1);
        // Two threads miss twice each before either keeps the result.
        for _ in 0..4 {
            assert!(cache.find(&k).is_none());
        }
        cache.keep(k.clone(), &out);
        cache.keep(k.clone(), &out);
        let stats = cache.stats();
        assert_eq!(stats.entries, 1);
        assert_eq!(stats.bytes, out.len());
    }

    #[test]
    fn small_layers_do_not_use_the_cache() {
        let cache = FilterCache::default();
        let data = vec![0_u8; 10 * 10 * 4];
        assert!(cache.key(&[Op::Blur(1.0)], &data, 10, 10).is_none());
    }
}
