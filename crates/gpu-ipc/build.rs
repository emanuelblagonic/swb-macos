//! The build id of the GPU process (ADR 0060 section 1, "A wrong binary is
//! found at once"): a hash of the sources of the crates that make up the
//! GPU process, so that a browser and a GPU process of different builds
//! find out in their first message (`Hello`).
//!
//! The hash covers `Cargo.toml`, `build.rs` and every file under `src/` of
//! each crate of `CRATES` (paths relative to this crate), in the order of
//! their sorted paths. Step 5a2 adds `swb-gpu` (`../gpu`) to the list.
//! FNV-1a (64 bits): not cryptographic, it only tells builds apart.

use std::fs;
use std::path::{Path, PathBuf};

/// The crates of the GPU process, relative to this crate.
const CRATES: &[&str] = &[".", "../gl-ffi"];

fn main() {
    let manifest = PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").expect("set by Cargo"));
    // (the crate's name in `CRATES`, the path relative to the crate, the
    // file), so that the hash does not depend on where the checkout is.
    let mut files: Vec<(&str, String, PathBuf)> = Vec::new();
    for name in CRATES {
        let root = manifest.join(name);
        let mut paths = Vec::new();
        for file in ["Cargo.toml", "build.rs"] {
            let path = root.join(file);
            if path.is_file() {
                paths.push(path);
            }
        }
        collect(&root.join("src"), &mut paths);
        for path in paths {
            let relative = path.strip_prefix(&root).unwrap_or(&path);
            let relative = relative.to_string_lossy().into_owned();
            files.push((name, relative, path));
        }
        println!("cargo::rerun-if-changed={}", root.join("src").display());
        println!(
            "cargo::rerun-if-changed={}",
            root.join("Cargo.toml").display()
        );
    }
    files.sort();
    let mut hash = Fnv::new();
    for (name, relative, path) in &files {
        hash.write(name.as_bytes());
        hash.write(b"/");
        hash.write(relative.as_bytes());
        hash.write(&[0]);
        hash.write(&fs::read(path).expect("the sources are readable"));
        hash.write(&[0]);
    }
    let out = PathBuf::from(std::env::var_os("OUT_DIR").expect("set by Cargo"));
    fs::write(
        out.join("build_id.rs"),
        format!(
            "/// The hash of the GPU process's sources (`build.rs`).\npub const BUILD_ID: u64 = 0x{:04x}_{:04x}_{:04x}_{:04x};\n",
            hash.0 >> 48,
            (hash.0 >> 32) & 0xffff,
            (hash.0 >> 16) & 0xffff,
            hash.0 & 0xffff
        ),
    )
    .expect("OUT_DIR is writable");
}

/// Every file under `directory`.
fn collect(directory: &Path, files: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(directory) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect(&path, files);
        } else {
            files.push(path);
        }
    }
}

/// FNV-1a with 64 bits.
struct Fnv(u64);

impl Fnv {
    fn new() -> Fnv {
        Fnv(0xcbf2_9ce4_8422_2325)
    }

    fn write(&mut self, bytes: &[u8]) {
        for &byte in bytes {
            self.0 ^= u64::from(byte);
            self.0 = self.0.wrapping_mul(0x0100_0000_01b3);
        }
    }
}
