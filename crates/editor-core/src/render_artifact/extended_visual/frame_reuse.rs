//! Exact cross-frame reuse for sampled visual preparation.
//!
//! Sampled export composes every output frame on the CPU. Most of that time
//! went to work that produces identical bytes every frame: allocating and
//! zeroing full-canvas linear rasters, relaunching the decoder for a still
//! image, and re-encoding a frame whose composed pixels did not change. This
//! module removes that repeated work without changing any output byte:
//!
//! - recycled pixel buffers are always fully refilled before use;
//! - a still image is decoded once, because every decode returns the same
//!   bytes for the same path and size;
//! - an unchanged composed frame reuses the previous frame's encoded bytes,
//!   because encoding is a pure function of the composed pixels.
//!
//! Everything retained here is reclaimable. [`FrameReuse::fit_within`] drops
//! retained buffers until they fit the headroom left by the certified live
//! composition memory of the layer about to be drawn, so the certified
//! per-request composition memory ceiling continues to hold. Scenes whose
//! certification adds mask, matte or group program memory retain nothing.

use super::{CoreError, Raster, raster_pixel_count, row_bands};
use std::{
    cell::RefCell,
    collections::HashMap,
    path::{Path, PathBuf},
    rc::Rc,
};

/// Smaller rasters are cheap to allocate and are never retained.
const MIN_RETAINED_PIXELS: usize = 256 * 1024;
/// Upper bound on idle recycled buffers.
const MAX_IDLE_BUFFERS: usize = 4;
const F32_PIXEL_BYTES: u64 = 16;

type StillKey = (PathBuf, (u32, u32));
/// The previous frame's composed pixels and their encoded bytes.
type EncodedFrame = (Vec<[f32; 4]>, Vec<u8>);

pub(super) struct FrameReuse {
    enabled: bool,
    idle: RefCell<Vec<Vec<[f32; 4]>>>,
    stills: RefCell<HashMap<StillKey, Rc<Vec<u8>>>>,
    previous: RefCell<Option<EncodedFrame>>,
}

impl FrameReuse {
    /// `enabled == false` keeps the exact per-frame behavior with no
    /// retained memory: every buffer is freshly allocated and dropped.
    pub(super) fn new(enabled: bool) -> Self {
        Self {
            enabled,
            idle: RefCell::default(),
            stills: RefCell::default(),
            previous: RefCell::default(),
        }
    }

    /// Returns a raster whose every pixel equals `fill`, recycling an idle
    /// buffer when one of a suitable size is retained.
    pub(super) fn take(
        &self,
        width: usize,
        height: usize,
        fill: [f32; 4],
    ) -> Result<Raster, CoreError> {
        let count = raster_pixel_count(width, height)?;
        let recycled = if count >= MIN_RETAINED_PIXELS {
            let mut idle = self.idle.borrow_mut();
            idle.iter()
                .enumerate()
                // Never hand a much larger buffer to a smaller raster.
                .filter(|(_, b)| b.len() >= count && b.len() / 2 <= count)
                .min_by_key(|(_, b)| b.len())
                .map(|(i, _)| i)
                .map(|i| idle.swap_remove(i))
        } else {
            None
        };
        let Some(mut pixels) = recycled else {
            let mut raster = Raster::empty(width, height)?;
            if fill != [0.0; 4] {
                raster.pixels.fill(fill);
            }
            return Ok(raster);
        };
        pixels.truncate(count);
        row_bands::for_each_band(&mut pixels, width, 1, |_, band| band.fill(fill));
        Ok(Raster {
            width,
            height,
            pixels,
        })
    }

    /// Returns a buffer that is no longer used by the current frame.
    pub(super) fn give(&self, pixels: Vec<[f32; 4]>) {
        if !self.enabled || pixels.len() < MIN_RETAINED_PIXELS {
            return;
        }
        let mut idle = self.idle.borrow_mut();
        if idle.len() < MAX_IDLE_BUFFERS {
            idle.push(pixels);
        } else if let Some(smallest) = idle
            .iter_mut()
            .min_by_key(|b| b.len())
            .filter(|b| b.len() < pixels.len())
        {
            *smallest = pixels;
        }
    }

    /// Decodes a still image once per export and shares the bytes.
    pub(super) fn still(
        &self,
        path: &Path,
        size: (u32, u32),
        decode: impl FnOnce() -> Result<Vec<u8>, CoreError>,
    ) -> Result<Rc<Vec<u8>>, CoreError> {
        let key = (path.to_path_buf(), size);
        if let Some(bytes) = self.stills.borrow().get(&key) {
            return Ok(bytes.clone());
        }
        let bytes = Rc::new(decode()?);
        if self.enabled {
            self.stills.borrow_mut().insert(key, bytes.clone());
        }
        Ok(bytes)
    }

    /// Encodes a composed frame, reusing the previous frame's bytes when the
    /// composed pixels are identical.
    pub(super) fn encode(&self, composed: Raster) -> Vec<u8> {
        let mut previous = self.previous.borrow_mut();
        if let Some((pixels, bytes)) = previous.as_ref()
            && *pixels == composed.pixels
        {
            let bytes = bytes.clone();
            drop(previous);
            self.give(composed.pixels);
            return bytes;
        }
        let bytes = composed.pam_bytes();
        if !self.enabled {
            return bytes;
        }
        let replaced = previous.replace((composed.pixels, bytes.clone()));
        drop(previous);
        if let Some((pixels, _)) = replaced {
            self.give(pixels);
        }
        bytes
    }

    /// Bytes currently retained beyond the frame being composed.
    pub(super) fn retained_bytes(&self) -> u64 {
        let idle = self
            .idle
            .borrow()
            .iter()
            .map(|b| b.len() as u64 * F32_PIXEL_BYTES)
            .sum::<u64>();
        let stills = self
            .stills
            .borrow()
            .values()
            .map(|b| b.len() as u64)
            .sum::<u64>();
        let previous = self.previous.borrow().as_ref().map_or(0, |(p, b)| {
            p.len() as u64 * F32_PIXEL_BYTES + b.len() as u64
        });
        idle + stills + previous
    }

    /// Drops retained buffers, largest idle buffers first, then cached
    /// stills, then the previous frame, until at most `allowed` bytes remain.
    pub(super) fn fit_within(&self, allowed: u64) {
        while self.retained_bytes() > allowed {
            let mut idle = self.idle.borrow_mut();
            if let Some(i) = idle
                .iter()
                .enumerate()
                .max_by_key(|(_, b)| b.len())
                .map(|(i, _)| i)
            {
                idle.swap_remove(i);
                continue;
            }
            drop(idle);
            let mut stills = self.stills.borrow_mut();
            if let Some(key) = stills
                .iter()
                .max_by_key(|(_, b)| b.len())
                .map(|(k, _)| k.clone())
            {
                stills.remove(&key);
                continue;
            }
            drop(stills);
            if self.previous.borrow_mut().take().is_none() {
                break;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BIG: usize = 1024; // width; rasters below are BIG x 512 = MIN_RETAINED_PIXELS * 2

    fn raster(fill: f32) -> Raster {
        let mut raster = Raster::empty(BIG, 512).unwrap();
        raster.pixels.fill([fill, fill, fill, 1.0]);
        raster
    }

    #[test]
    fn recycled_buffers_are_fully_refilled() {
        let reuse = FrameReuse::new(true);
        let mut dirty = raster(0.25);
        dirty.pixels[7] = [0.5; 4];
        reuse.give(dirty.pixels);
        let taken = reuse.take(BIG, 512, [0.0, 0.0, 0.0, 1.0]).unwrap();
        let mut fresh = Raster::empty(BIG, 512).unwrap();
        fresh.pixels.fill([0.0, 0.0, 0.0, 1.0]);
        assert_eq!(taken, fresh);
        assert_eq!(reuse.retained_bytes(), 0);
    }

    #[test]
    fn unchanged_frame_reuses_exact_bytes_and_changed_frame_reencodes() {
        let reuse = FrameReuse::new(true);
        let first = reuse.encode(raster(0.5));
        assert_eq!(first, raster(0.5).pam_bytes());
        assert_eq!(reuse.encode(raster(0.5)), first);
        let changed = reuse.encode(raster(0.25));
        assert_eq!(changed, raster(0.25).pam_bytes());
        assert_ne!(changed, first);
    }

    #[test]
    fn still_images_decode_once_when_enabled() {
        for (enabled, expected) in [(true, 1), (false, 3)] {
            let reuse = FrameReuse::new(enabled);
            let calls = std::cell::Cell::new(0);
            for _ in 0..3 {
                let bytes = reuse
                    .still(Path::new("still.png"), (1, 1), || {
                        calls.set(calls.get() + 1);
                        Ok(vec![1, 2, 3, 4])
                    })
                    .unwrap();
                assert_eq!(*bytes, vec![1, 2, 3, 4]);
            }
            assert_eq!(calls.get(), expected);
        }
    }

    #[test]
    fn disabled_reuse_retains_nothing() {
        let reuse = FrameReuse::new(false);
        reuse.give(raster(0.5).pixels);
        let first = reuse.encode(raster(0.5));
        assert_eq!(reuse.encode(raster(0.5)), first);
        assert_eq!(reuse.retained_bytes(), 0);
    }

    #[test]
    fn fit_within_trims_retained_memory_to_the_allowed_headroom() {
        let reuse = FrameReuse::new(true);
        reuse.encode(raster(0.5));
        reuse.give(raster(0.5).pixels);
        reuse.give(raster(0.5).pixels);
        reuse
            .still(Path::new("still.png"), (2, 2), || Ok(vec![0; 16]))
            .unwrap();
        let frame = (BIG * 512) as u64;
        let encoded = raster(0.5).pam_bytes().len() as u64;
        assert_eq!(reuse.retained_bytes(), frame * 16 * 3 + encoded + 16);
        reuse.fit_within(frame * 21);
        assert!(reuse.retained_bytes() <= frame * 21);
        reuse.fit_within(0);
        assert_eq!(reuse.retained_bytes(), 0);
        // Trimming never changes what a later frame encodes.
        assert_eq!(reuse.encode(raster(0.5)), raster(0.5).pam_bytes());
    }
}
