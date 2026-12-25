//! The browser's and the driver layer's copies of the pixel transfer size
//! (OpenGL ES 3.0.6 §3.7.2) agree: `swb_gpu_ipc::transfer_size` (the browser's
//! check that a view has enough bytes) and `swb_gl_ffi::transfer_size` (the
//! check before an `unsafe` call, ADR 0060 section 8) over every format and
//! type of the protocol, the pixel store values that the tests use and
//! sizes up to the overflow of a `u64`.

use swb_gl_ffi::PixelLayout;
use swb_gpu_ipc::{PixelFormat, PixelStore};

const STORES: [PixelStore; 6] = [
    PixelStore::TIGHT,
    PixelStore {
        alignment: 4,
        ..PixelStore::TIGHT
    },
    PixelStore {
        alignment: 8,
        row_length: 10,
        image_height: 6,
        skip_pixels: 2,
        skip_rows: 1,
        skip_images: 1,
    },
    PixelStore {
        alignment: 2,
        row_length: 3,
        ..PixelStore::TIGHT
    },
    PixelStore {
        alignment: 1,
        skip_pixels: i32::MAX as u32,
        skip_rows: i32::MAX as u32,
        skip_images: i32::MAX as u32,
        row_length: i32::MAX as u32,
        image_height: i32::MAX as u32,
    },
    PixelStore {
        alignment: 4,
        skip_images: 5,
        ..PixelStore::TIGHT
    },
];

const SIZES: [[u32; 3]; 8] = [
    [0, 4, 1],
    [1, 1, 1],
    [5, 3, 1],
    [4, 3, 2],
    [16, 16, 16],
    [4096, 4096, 1],
    [u32::MAX, 1, 1],
    [u32::MAX, u32::MAX, u32::MAX],
];

fn layout(store: &PixelStore) -> PixelLayout {
    PixelLayout {
        alignment: store.alignment,
        row_length: store.row_length,
        image_height: store.image_height,
        skip_pixels: store.skip_pixels,
        skip_rows: store.skip_rows,
        skip_images: store.skip_images,
    }
}

#[test]
fn the_group_sizes_agree() {
    for format in PixelFormat::ALL {
        for kind in swb_gpu_ipc::PixelType::ALL {
            assert_eq!(
                swb_gpu_ipc::group_size(format.gl(), kind.gl()),
                swb_gl_ffi::group_size(format.gl(), kind.gl()),
                "{format:?} {kind:?}"
            );
        }
    }
    // Values outside the sets.
    for (format, kind) in [(0x1234, 0x1401), (0x1908, 0x1234), (0, 0)] {
        assert_eq!(
            swb_gpu_ipc::group_size(format, kind),
            swb_gl_ffi::group_size(format, kind)
        );
    }
}

#[test]
fn the_transfer_sizes_agree() {
    for format in PixelFormat::ALL {
        for kind in swb_gpu_ipc::PixelType::ALL {
            let Some(group) = swb_gpu_ipc::group_size(format.gl(), kind.gl()) else {
                continue;
            };
            for store in &STORES {
                for size in SIZES {
                    let browser = swb_gpu_ipc::transfer_size(group, size, store);
                    let driver =
                        swb_gl_ffi::transfer_size(format.gl(), kind.gl(), size, &layout(store));
                    assert_eq!(
                        browser,
                        driver.ok(),
                        "{format:?} {kind:?} {size:?} {store:?}"
                    );
                }
            }
        }
    }
}
