//! The browser's one GPU host (ADR 0060 section 1, "How many"): with the
//! Cargo feature `webgl`, every page of the process (the window's and the
//! headless ones) gets the same `swb_engine::WebGlHost`, made at the first
//! page. The host starts the GPU process (`swb --gpu-process`, this
//! binary, or `SWB_GPU_BINARY`) only at the first `getContext('webgl2')`.
//! Without the feature, pages have no WebGL.

use swb_engine::Page;

/// Gives `page` the browser's GPU host (nothing without the feature).
pub(crate) fn give_host(page: &mut Page) {
    #[cfg(feature = "webgl")]
    page.set_webgl_host(host());
    #[cfg(not(feature = "webgl"))]
    let _ = page;
}

/// The host of the process; `None` (with a warning, once) when the binary
/// cannot be found.
#[cfg(feature = "webgl")]
fn host() -> Option<swb_engine::WebGlHost> {
    use std::sync::OnceLock;

    use swb_engine::swb_gpu_ipc::{GpuHost, HostConfig, browser_binary};

    static HOST: OnceLock<Option<swb_engine::WebGlHost>> = OnceLock::new();
    HOST.get_or_init(|| match browser_binary() {
        Ok(binary) => {
            let mut config = HostConfig::new(binary);
            if let Some(deadline) = shorter_deadline() {
                config.deadline = deadline;
            }
            Some(swb_engine::WebGlHost::new(GpuHost::new(config)))
        }
        Err(error) => {
            log::warn!("WebGL is off: the browser's own binary is not found ({error})");
            None
        }
    })
    .clone()
}

/// The environment variable of a shorter deadline for the GPU process's
/// replies, in milliseconds (100 to 5,000; ADR 0060 section 5 has 5 s):
/// the hostile-page set's endless shaders and long draws
/// (`tools/swbtools/hostile_cases/webgl.py`) end sooner with it. Other
/// values are ignored.
#[cfg(feature = "webgl")]
const DEADLINE_ENV: &str = "SWB_GPU_DEADLINE_MS";

/// The deadline of [`DEADLINE_ENV`], if it is set and in range.
#[cfg(feature = "webgl")]
fn shorter_deadline() -> Option<std::time::Duration> {
    let text = std::env::var(DEADLINE_ENV).ok()?;
    parse_deadline(&text)
}

/// A deadline in milliseconds from 100 to 5,000.
#[cfg(any(feature = "webgl", test))]
fn parse_deadline(text: &str) -> Option<std::time::Duration> {
    let ms: u64 = text.trim().parse().ok()?;
    (100..=5000)
        .contains(&ms)
        .then(|| std::time::Duration::from_millis(ms))
}

#[cfg(test)]
mod tests {
    use super::parse_deadline;
    use std::time::Duration;

    #[test]
    fn a_deadline_from_100_to_5000_ms() {
        assert_eq!(parse_deadline("1500"), Some(Duration::from_millis(1500)));
        assert_eq!(parse_deadline(" 100 "), Some(Duration::from_millis(100)));
        assert_eq!(parse_deadline("99"), None);
        assert_eq!(parse_deadline("5001"), None);
        assert_eq!(parse_deadline("-1"), None);
        assert_eq!(parse_deadline("fast"), None);
    }
}
