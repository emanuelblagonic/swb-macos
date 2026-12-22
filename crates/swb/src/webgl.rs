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
        Ok(binary) => Some(swb_engine::WebGlHost::new(GpuHost::new(HostConfig::new(
            binary,
        )))),
        Err(error) => {
            log::warn!("WebGL is off: the browser's own binary is not found ({error})");
            None
        }
    })
    .clone()
}
