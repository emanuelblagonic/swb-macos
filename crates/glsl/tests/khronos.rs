//! The recorded compiles of the Khronos WebGL conformance suite
//! (`tests/data/khronos-glsl3.json`, `swbtools webgl-cts record`, step 4a).
//!
//! Every compile runs on a thread with a 2 MiB stack without a panic. Every
//! compile that Chromium accepts on both renderers compiles in swb, except
//! the shaders that swb rejects on purpose (GLSL ES 1.00 and uniform blocks,
//! ADR 0061 section 1). The counts of the four classes are printed. The
//! score of ADR 0061 section 7 comes with step 4c.

use serde_json::Value;
use swb_glsl::{Limits, Stage, Unsupported, compile};

/// The first `ERROR:` line of an info log.
fn first_error(log: &str) -> &str {
    log.split('\n')
        .find(|l| l.starts_with("ERROR:"))
        .unwrap_or("")
}

#[test]
fn recorded_compiles() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/khronos-glsl3.json");
    let text = std::fs::read_to_string(path).expect("the data file exists");
    let data: Value = serde_json::from_str(&text).expect("the data file is JSON");
    let compiles = data["compiles"].as_array().expect("compile list");

    // (both accept, Chromium only, swb only, both reject with the same
    // first error line, both reject with another one)
    let mut counts = [0usize; 5];
    let mut wrong = Vec::new();
    let mut skipped = 0;
    for c in compiles {
        let source = c["source"].as_str().expect("source").to_owned();
        let stage = if c["stage"] == "vertex" {
            Stage::Vertex
        } else {
            Stage::Fragment
        };
        let shader = std::thread::Builder::new()
            .stack_size(2 << 20)
            .spawn(move || compile(stage, &source, &Limits::default()))
            .expect("the thread starts")
            .join()
            .expect("the compile does not panic");
        let (sw, lp) = (&c["swiftshader"], &c["llvmpipe"]);
        let (Some(sw_status), Some(lp_status)) = (sw["status"].as_bool(), lp["status"].as_bool())
        else {
            skipped += 1; // Only one renderer answered.
            continue;
        };
        let on_purpose = matches!(
            shader.unsupported,
            Some(Unsupported::Essl100 | Unsupported::UniformBlocks)
        );
        match (sw_status && lp_status, shader.compiled) {
            (true, true) => counts[0] += 1,
            (true, false) => {
                counts[1] += 1;
                if !on_purpose {
                    wrong.push(format!("{}: {}", c["id"], shader.log.trim_end()));
                }
            }
            (false, true) => counts[2] += 1,
            (false, false) => {
                let chromium = sw["log"].as_str().unwrap_or("");
                if first_error(chromium) == first_error(&shader.log) {
                    counts[3] += 1;
                } else {
                    counts[4] += 1;
                }
            }
        }
    }
    println!(
        "Khronos compiles: both accept {}, Chromium only {}, swb only {}, both reject with the same first error line {} (another one {}), one renderer only {skipped}",
        counts[0], counts[1], counts[2], counts[3], counts[4]
    );
    assert!(
        wrong.is_empty(),
        "swb rejects what Chromium accepts:\n{}",
        wrong.join("\n")
    );
}
