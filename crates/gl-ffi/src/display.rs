//! An EGL display without a window (ADR 0060 section 1, "The display"):
//! EGL 1.5, `EGL_EXT_device_enumeration`, `EGL_EXT_platform_device`,
//! `EGL_MESA_platform_surfaceless`, `EGL_KHR_surfaceless_context`,
//! `EGL_EXT_create_context_robustness`.
//!
//! The candidates: the surfaceless platform first, then the devices of
//! `eglQueryDevicesEXT` in their order (M23 step 2: Mesa crashes in
//! `eglInitialize` of a hardware device when `LIBGL_ALWAYS_SOFTWARE` is
//! set; the surfaceless platform works on both drivers of the test
//! machine). The WebGL tests set that variable (ADR 0060 section 13), so
//! the surfaceless platform must stay the first candidate. The first
//! display on which an OpenGL ES 3.0 context with robust buffer access and
//! the reset strategy `LOSE_CONTEXT_ON_RESET` can be made current without a
//! surface wins. No vendor or device names.
//!
//! A display is never terminated: EGL gives the same handle to every
//! `eglGetPlatformDisplay` of one device in a process, and `eglTerminate`
//! would end every context on it (EGL 1.5 §3.2). This holds for a candidate
//! that failed too (another thread of the process may be trying it); the
//! end of the process frees them.

use std::rc::Rc;

use crate::Error;
use crate::consts::{
    EGL_CLIENT_APIS, EGL_CONTEXT_MAJOR_VERSION, EGL_CONTEXT_MINOR_VERSION,
    EGL_CONTEXT_OPENGL_RESET_NOTIFICATION_STRATEGY,
    EGL_CONTEXT_OPENGL_RESET_NOTIFICATION_STRATEGY_EXT, EGL_CONTEXT_OPENGL_ROBUST_ACCESS,
    EGL_CONTEXT_OPENGL_ROBUST_ACCESS_EXT, EGL_EXTENSIONS, EGL_LOSE_CONTEXT_ON_RESET, EGL_NONE,
    EGL_OPENGL_ES_API, EGL_OPENGL_ES3_BIT, EGL_PLATFORM_DEVICE_EXT, EGL_PLATFORM_SURFACELESS_MESA,
    EGL_RENDERABLE_TYPE, EGL_SURFACE_TYPE, EGL_TRUE, EGL_VENDOR, EGL_VERSION,
    GL_CONTEXT_ROBUST_ACCESS, GL_VERSION,
};
use crate::loader::{Api, EglHandle, api, driver_string};

/// How the display was found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DisplayKind {
    /// The surfaceless platform.
    Surfaceless,
    /// The device of this index in `eglQueryDevicesEXT`'s list.
    Device(usize),
}

/// What the display reports.
#[derive(Clone, Debug)]
pub struct DisplayInfo {
    /// The way to the display.
    pub kind: DisplayKind,
    /// `EGL_VENDOR`.
    pub vendor: String,
    /// `EGL_VERSION`.
    pub version: String,
    /// `EGL_CLIENT_APIS`.
    pub client_apis: String,
    /// The display's extensions.
    pub extensions: String,
    /// The client extensions (`eglQueryString(EGL_NO_DISPLAY, ...)`).
    pub client_extensions: String,
    /// The candidates that were tried before this one, each with the
    /// reason why it was not taken.
    pub skipped: Vec<String>,
}

/// Which attributes give robust access and the reset strategy.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Robustness {
    /// `EGL_EXT_create_context_robustness`.
    Extension,
    /// EGL 1.5 §3.7.1.
    Core,
}

/// An initialized EGL display on which OpenGL ES 3.0 contexts with robust
/// buffer access can be made current without a surface. Its contexts share
/// it (`Rc`, so neither `Send` nor `Sync`: the GL thread owns it).
pub struct Display {
    pub(crate) raw: EglHandle,
    pub(crate) api: &'static Api,
    /// The config of the contexts, or null with `EGL_KHR_no_config_context`.
    pub(crate) config: EglHandle,
    pub(crate) robustness: Robustness,
    info: DisplayInfo,
}

impl std::fmt::Debug for Display {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Display")
            .field("info", &self.info)
            .finish_non_exhaustive()
    }
}

impl Display {
    /// Opens the first display that gives an OpenGL ES 3.0 context with
    /// robust buffer access (module docs). The error lists the candidates
    /// and why each failed.
    pub fn open() -> Result<Rc<Display>, Error> {
        let api = api()?;
        let egl = &api.egl;
        // SAFETY: a query of the client extensions with EGL_NO_DISPLAY
        // (EGL 1.5 §3.3); returns a static string or null.
        let client_extensions =
            driver_string(unsafe { (egl.query_string)(std::ptr::null_mut(), EGL_EXTENSIONS) });
        let has = |name: &str| has_extension(&client_extensions, name);
        let mut candidates = Vec::new();
        if has("EGL_MESA_platform_surfaceless") {
            candidates.push((DisplayKind::Surfaceless, std::ptr::null_mut()));
        }
        if has("EGL_EXT_platform_device")
            && (has("EGL_EXT_device_enumeration") || has("EGL_EXT_device_base"))
        {
            for (index, device) in devices(api).into_iter().enumerate() {
                candidates.push((DisplayKind::Device(index), device));
            }
        }
        let mut skipped = Vec::new();
        for (kind, native) in candidates {
            match try_candidate(api, kind, native) {
                Ok((raw, config, robustness)) => {
                    let query = |name| {
                        // SAFETY: `raw` is an initialized display; the
                        // query returns a static string or null.
                        driver_string(unsafe { (egl.query_string)(raw, name) })
                    };
                    let info = DisplayInfo {
                        kind,
                        vendor: query(EGL_VENDOR),
                        version: query(EGL_VERSION),
                        client_apis: query(EGL_CLIENT_APIS),
                        extensions: query(EGL_EXTENSIONS),
                        client_extensions,
                        skipped,
                    };
                    return Ok(Rc::new(Display {
                        raw,
                        api,
                        config,
                        robustness,
                        info,
                    }));
                }
                Err(reason) => skipped.push(format!("{kind:?}: {reason}")),
            }
        }
        Err(Error::NoDisplay(if skipped.is_empty() {
            "no device and no surfaceless platform".to_owned()
        } else {
            skipped.join("; ")
        }))
    }

    /// What the display reports.
    pub fn info(&self) -> &DisplayInfo {
        &self.info
    }
}

/// True if the space-separated list `extensions` names `name`.
pub(crate) fn has_extension(extensions: &str, name: &str) -> bool {
    extensions.split(' ').any(|e| e == name)
}

/// The devices of `eglQueryDevicesEXT`, at most 64.
fn devices(api: &Api) -> Vec<EglHandle> {
    let Some(functions) = &api.devices else {
        return Vec::new();
    };
    let mut count = 0;
    // SAFETY: asks for the number of devices only (no list, size 0); the
    // count is written.
    let ok = unsafe { (functions.query_devices)(0, std::ptr::null_mut(), &raw mut count) };
    if ok != EGL_TRUE || count <= 0 {
        return Vec::new();
    }
    let count = count.min(64);
    let mut devices = vec![std::ptr::null_mut(); count as usize];
    let mut written = 0;
    // SAFETY: `devices` has room for `count` handles, the size passed.
    let ok = unsafe { (functions.query_devices)(count, devices.as_mut_ptr(), &raw mut written) };
    if ok != EGL_TRUE {
        return Vec::new();
    }
    devices.truncate(written.clamp(0, count) as usize);
    devices
}

/// The last EGL error of the thread, as an error of `call`.
pub(crate) fn egl_error(api: &Api, call: &'static str) -> Error {
    // SAFETY: no arguments; reads the thread's last error.
    let code = unsafe { (api.egl.get_error)() };
    Error::Egl { call, code }
}

/// Initializes the candidate's display and makes a test context current
/// without a surface; gives the display (initialized), the config and the
/// robustness attributes that worked.
fn try_candidate(
    api: &Api,
    kind: DisplayKind,
    native: EglHandle,
) -> Result<(EglHandle, EglHandle, Robustness), String> {
    let egl = &api.egl;
    let platform = match kind {
        DisplayKind::Device(_) => EGL_PLATFORM_DEVICE_EXT,
        DisplayKind::Surfaceless => EGL_PLATFORM_SURFACELESS_MESA,
    };
    let attributes = [EGL_NONE as isize];
    // SAFETY: `native` is a device handle from `eglQueryDevicesEXT` (device
    // platform) or null (the surfaceless platform takes no native display);
    // the attribute list ends with EGL_NONE.
    let raw = unsafe { (egl.get_platform_display)(platform, native, attributes.as_ptr()) };
    if raw.is_null() {
        return Err(egl_error(api, "eglGetPlatformDisplay").to_string());
    }
    let (mut major, mut minor) = (0, 0);
    // SAFETY: `raw` is a display handle; the two integers are written.
    if unsafe { (egl.initialize)(raw, &raw mut major, &raw mut minor) } != EGL_TRUE {
        return Err(egl_error(api, "eglInitialize").to_string());
    }
    // SAFETY: selects OpenGL ES for this thread's EGL calls.
    if unsafe { (egl.bind_api)(EGL_OPENGL_ES_API) } != EGL_TRUE {
        return Err(egl_error(api, "eglBindAPI").to_string());
    }
    // SAFETY: `raw` is initialized; a static string or null.
    let extensions = driver_string(unsafe { (egl.query_string)(raw, EGL_EXTENSIONS) });
    let has = |name: &str| has_extension(&extensions, name);
    if !has("EGL_KHR_surfaceless_context") {
        return Err("no EGL_KHR_surfaceless_context".to_owned());
    }
    let config = if has("EGL_KHR_no_config_context") {
        std::ptr::null_mut()
    } else {
        choose_config(api, raw).map_err(|e| e.to_string())?
    };
    let robustness = if has("EGL_EXT_create_context_robustness") {
        Robustness::Extension
    } else if (major, minor) >= (1, 5) {
        Robustness::Core
    } else {
        return Err("no robust context attributes (EGL 1.4 without the extension)".to_owned());
    };
    let context = create_context(api, raw, config, robustness).map_err(|e| e.to_string())?;
    let null = std::ptr::null_mut();
    // SAFETY: `context` was made on `raw`; no surface (surfaceless
    // context, checked above).
    let current = unsafe { (egl.make_current)(raw, null, null, context) } == EGL_TRUE;
    let checked = if current {
        let result = check_current_context(api);
        // SAFETY: releases the context from this thread.
        unsafe { (egl.make_current)(raw, null, null, null) };
        result
    } else {
        Err(egl_error(api, "eglMakeCurrent").to_string())
    };
    // The test context replaced (or failed to replace) whatever context was
    // current on this thread: the next call of a `GlContext` must make its
    // own context current again.
    crate::context::forget_current();
    // SAFETY: the context is no longer current on this thread and no other
    // thread has it.
    unsafe { (egl.destroy_context)(raw, context) };
    checked.map(|()| (raw, config, robustness))
}

/// Checks the context that is current on this thread: OpenGL ES 3 and
/// robust buffer access (`GL_CONTEXT_ROBUST_ACCESS`, ADR 0060 section 7).
fn check_current_context(api: &Api) -> Result<(), String> {
    // SAFETY: a context is current on this thread; a static string or null.
    let version = driver_string(unsafe { (api.gl.get_string)(GL_VERSION) }.cast());
    if gles_major(&version) < 3 {
        return Err(format!("version {version:?}"));
    }
    let mut robust = 0;
    // SAFETY: the query gives one integer (KHR_robustness, OpenGL ES 3.2);
    // a driver without it raises INVALID_ENUM and writes nothing.
    unsafe { (api.gl.get_integerv)(GL_CONTEXT_ROBUST_ACCESS, &raw mut robust) };
    // SAFETY: no arguments; clears that error, if any.
    unsafe { (api.gl.get_error)() };
    if robust != 1 {
        return Err("no robust buffer access (GL_CONTEXT_ROBUST_ACCESS is not 1)".to_owned());
    }
    Ok(())
}

/// The major version of an OpenGL ES version string ("OpenGL ES 3.2 ...").
pub(crate) fn gles_major(version: &str) -> u32 {
    gles_version(version).0
}

/// The major and minor version of an OpenGL ES version string; (0, 0) if
/// it is not one.
pub(crate) fn gles_version(version: &str) -> (u32, u32) {
    let numbers = version
        .strip_prefix("OpenGL ES ")
        .and_then(|rest| rest.split(' ').next())
        .unwrap_or("");
    let mut parts = numbers.split('.').map(|p| p.parse::<u32>().ok());
    match (parts.next().flatten(), parts.next().flatten()) {
        (Some(major), Some(minor)) => (major, minor),
        _ => (0, 0),
    }
}

/// A config with OpenGL ES 3 rendering, for drivers without
/// `EGL_KHR_no_config_context`. The drawing buffer is a framebuffer object,
/// so the config's own buffers do not matter.
fn choose_config(api: &Api, raw: EglHandle) -> Result<EglHandle, Error> {
    let attributes = [
        EGL_RENDERABLE_TYPE,
        EGL_OPENGL_ES3_BIT,
        EGL_SURFACE_TYPE,
        0,
        EGL_NONE,
    ];
    let mut config = std::ptr::null_mut();
    let mut count = 0;
    // SAFETY: the list ends with EGL_NONE; room for one config (size 1).
    let ok = unsafe {
        (api.egl.choose_config)(raw, attributes.as_ptr(), &raw mut config, 1, &raw mut count)
    };
    if ok != EGL_TRUE || count < 1 {
        return Err(egl_error(api, "eglChooseConfig"));
    }
    Ok(config)
}

/// An OpenGL ES 3.0 context with robust buffer access and the reset
/// strategy `LOSE_CONTEXT_ON_RESET`, with the attributes of `robustness`.
/// There is no fallback without robustness (ADR 0060 section 7).
pub(crate) fn create_context(
    api: &Api,
    raw: EglHandle,
    config: EglHandle,
    robustness: Robustness,
) -> Result<EglHandle, Error> {
    let (robust_access, strategy) = match robustness {
        Robustness::Extension => (
            EGL_CONTEXT_OPENGL_ROBUST_ACCESS_EXT,
            EGL_CONTEXT_OPENGL_RESET_NOTIFICATION_STRATEGY_EXT,
        ),
        Robustness::Core => (
            EGL_CONTEXT_OPENGL_ROBUST_ACCESS,
            EGL_CONTEXT_OPENGL_RESET_NOTIFICATION_STRATEGY,
        ),
    };
    let attributes = [
        EGL_CONTEXT_MAJOR_VERSION,
        3,
        EGL_CONTEXT_MINOR_VERSION,
        0,
        robust_access,
        1,
        strategy,
        EGL_LOSE_CONTEXT_ON_RESET,
        EGL_NONE,
    ];
    // SAFETY: `raw` is initialized, `config` is one of its configs or null
    // (EGL_KHR_no_config_context); no share context; the list ends with
    // EGL_NONE.
    let context =
        unsafe { (api.egl.create_context)(raw, config, std::ptr::null_mut(), attributes.as_ptr()) };
    if context.is_null() {
        return Err(egl_error(api, "eglCreateContext"));
    }
    Ok(context)
}

#[cfg(test)]
mod tests {
    use super::{gles_major, gles_version, has_extension};

    #[test]
    fn version_strings() {
        assert_eq!(gles_major("OpenGL ES 3.2 Mesa 25.0.7"), 3);
        assert_eq!(gles_version("OpenGL ES 3.2 Mesa 25.0.7"), (3, 2));
        assert_eq!(gles_version("OpenGL ES 3.0"), (3, 0));
        assert_eq!(gles_major("OpenGL ES 2.0 Mesa"), 2);
        assert_eq!(gles_major("4.6.0 Core"), 0);
        assert_eq!(gles_version("OpenGL ES x.y"), (0, 0));
    }

    #[test]
    fn extension_lists() {
        assert!(has_extension("EGL_A EGL_B", "EGL_B"));
        assert!(!has_extension("EGL_A EGL_BC", "EGL_B"));
        assert!(!has_extension("", "EGL_B"));
    }
}
