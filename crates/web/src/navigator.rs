//! `navigator` (HTML §8.9,
//! <https://html.spec.whatwg.org/multipage/system-state.html#the-navigator-object>;
//! ADR 0028 section 13): the identity and the settings of the browser.
//!
//! `userAgent` is the user agent string of swb's requests (ADR 0030:
//! Chrome's string with swb's token at the end), and `appVersion` is that
//! string without `Mozilla/`. The other values do not claim to be Chromium
//! and do not depend on the machine that runs swb (only `platform` depends
//! on the build target), so that pages and tests see the same on every run:
//!
//! | Member | Value | Chromium (measured) |
//! |---|---|---|
//! | `appCodeName`, `appName`, `product`, `productSub`, `vendorSub` | the constants of the standard | the same |
//! | `platform` | the operating system and CPU of the build | `Linux x86_64` here |
//! | `vendor` | empty | `Google Inc.` |
//! | `language`, `languages` | `en-US`, `["en-US"]` | the same |
//! | `onLine` | true (swb does not watch the connection) | true |
//! | `cookieEnabled` | true | true |
//! | `hardwareConcurrency` | 4 (a constant keeps runs equal; ADR 0057 section 9) | the machine's cores |
//! | `deviceMemory` | 32 (a constant, see [`DEVICE_MEMORY`]) | the host's memory class |
//! | `connection` | a `NetworkInformation`: `4g`, `downlink` 10, `rtt` 0, `saveData` false | the same, with the measured `downlink` |
//! | `maxTouchPoints` | 0 | 0 |
//! | `webdriver` | false (swb's automation is not `WebDriver`) | true under Playwright |
//! | `doNotTrack` | null | null |
//! | `pdfViewerEnabled`, `javaEnabled()` | false | false (headless) |
//! | `plugins`, `mimeTypes` | empty `PluginArray`, `MimeTypeArray` | the same (headless) |
//!
//! `languages` is a new frozen array at each read, as in Chromium
//! (measured: `navigator.languages === navigator.languages` is false).

use swb_js::{Gc, Object};

use crate::bindings::{self as b, Cx, Platform};
use crate::generated as g;
use crate::state::{WebState, engine, no_data, state_mut, window_object};

/// The language of the browser (`navigator.language`).
const LANGUAGE: &str = "en-US";

/// The value of `navigator.hardwareConcurrency`.
const HARDWARE_CONCURRENCY: u64 = 4;

/// The value of `navigator.deviceMemory`, in GiB. Chromium 148 on the
/// machine of the tests reports 32 (measured, `web-navigator-connection.json`;
/// the value is the host's memory class, not a cap of 8), and `YouTube`'s
/// `next` requests carry it (`memoryTotalKbytes`), so the replayed fixtures
/// match the bodies only with this value. A constant keeps runs equal.
const DEVICE_MEMORY: f64 = 32.0;

/// The length of the array of `navigator.getGamepads()`: the slots of
/// Chromium 148 on Linux.
const GAMEPAD_SLOTS: usize = 4;

/// `navigator.connection` (Network Information API,
/// <https://wicg.github.io/netinfo/>): a fixed good connection, as
/// Chromium's `effectiveType` `4g` with `rtt` 0 and `saveData` false.
/// `downlink` is 10 Mbit/s (Chromium's estimate varies, 9.3 when measured,
/// and is capped at 10). The values never change, so `change` never fires.
impl g::network_information::NetworkInformationImpl for WebState {
    fn downlink(_cx: &mut Cx<'_>, _this: Platform) -> b::Result<f64> {
        Ok(10.0)
    }

    fn effective_type(
        _cx: &mut Cx<'_>,
        _this: Platform,
    ) -> b::Result<g::types::EffectiveConnectionType> {
        Ok(g::types::EffectiveConnectionType::V4g)
    }

    fn rtt(_cx: &mut Cx<'_>, _this: Platform) -> b::Result<u64> {
        Ok(0)
    }

    fn save_data(_cx: &mut Cx<'_>, _this: Platform) -> b::Result<bool> {
        Ok(false)
    }
}

/// The operating system and CPU of the build, as `navigator.platform`.
fn platform() -> &'static str {
    if cfg!(target_os = "macos") {
        "MacIntel"
    } else if cfg!(target_os = "windows") {
        "Win32"
    } else if cfg!(target_arch = "x86_64") {
        "Linux x86_64"
    } else {
        "Linux"
    }
}

/// The user agent string of the document's engine.
fn user_agent(cx: &Cx<'_>) -> b::Result<String> {
    Ok(engine(cx.rt)?.user_agent().to_owned())
}

/// The most bytes of beacons that are queued at once (Chromium: 64 KiB,
/// measured; the quota returns when a beacon is sent).
const BEACON_QUOTA: usize = 65_536;

/// `navigator.sendBeacon(url, data)` (Beacon "sendBeacon",
/// <https://w3c.github.io/beacon/#sendbeacon-method>): a `POST` with the
/// credentials of the page and no handler for the result. Chromium's rules,
/// measured: a body of a CORS-safelisted type goes in `no-cors` mode, any
/// other type in `cors` mode (with a preflight); the queued bytes may not
/// pass 64 KiB (the answer is `false`).
fn send_beacon(cx: &mut Cx<'_>, url: &str, data: swb_js::Value) -> b::Result<bool> {
    let bad_url = || b::Exception::type_error("The URL argument is ill-formed or unsupported.");
    let parsed = crate::fetch::engine_parse_url(cx.rt, url)?.ok_or_else(bad_url)?;
    let parsed = swb_net::Url::parse(&parsed).map_err(|_| bad_url())?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return Err(b::Exception::type_error(
            "Beacons are only supported over HTTP(S).",
        ));
    }
    let extracted = if data.is_nullish() {
        None
    } else {
        Some(crate::fetch::body::extract(cx.rt, data)?)
    };
    let size = extracted.as_ref().map_or(0, |e| e.bytes.len());
    if state_mut(cx.rt)?.doc.beacon_bytes + size > BEACON_QUOTA {
        return Ok(false);
    }
    let mut request = swb_net::Request::get(parsed, swb_net::Destination::Other);
    request.method = swb_net::Method::Post;
    request.credentials = swb_net::CredentialsMode::Include;
    request.mode = swb_net::RequestMode::NoCors;
    if let Some(extracted) = extracted {
        if let Some(content_type) = extracted.content_type {
            let essence = crate::mime::essence(&content_type);
            let safelisted = matches!(
                essence.as_str(),
                "text/plain" | "application/x-www-form-urlencoded" | "multipart/form-data"
            );
            if !safelisted {
                request.mode = swb_net::RequestMode::Cors;
            }
            request.headers.append("content-type", content_type);
        }
        request.body = Some(extracted.bytes);
    }
    let Some(id) = crate::fetch::start_request(cx.rt, request, "beacon")? else {
        return Ok(false);
    };
    let state = state_mut(cx.rt)?;
    state.doc.beacon_bytes += size;
    state.doc.fetches.beacons.insert(id, size);
    Ok(true)
}

impl g::navigator::NavigatorImpl for WebState {
    fn send_beacon(
        cx: &mut Cx<'_>,
        _this: Platform,
        url: String,
        data: swb_js::Value,
    ) -> b::Result<bool> {
        send_beacon(cx, &url, data)
    }

    /// Without a gamepad Chromium 148 gives a new array of four `null`s for
    /// each call (measured on Linux, `tools/probes/script-interfaces.json`).
    /// swb knows no gamepads. Games call it in every frame.
    fn get_gamepads(_cx: &mut Cx<'_>, _this: Platform) -> b::Result<Vec<swb_js::Value>> {
        Ok(vec![swb_js::Value::Null; GAMEPAD_SLOTS])
    }

    fn storage(cx: &mut Cx<'_>, _this: Platform) -> b::Result<Gc<Object>> {
        crate::indexed_db::storage_manager_object(cx)
    }

    fn clipboard(cx: &mut Cx<'_>, _this: Platform) -> b::Result<Gc<Object>> {
        crate::clipboard::clipboard_object(cx)
    }

    /// `navigator.connection` ([`SameObject`]): one object per window. An
    /// `EventTarget` keeps its listeners in its data.
    fn connection(cx: &mut Cx<'_>, _this: Platform) -> b::Result<Gc<Object>> {
        window_object(
            cx,
            |d| &mut d.network_information,
            g::NETWORK_INFORMATION,
            crate::state::target_data,
        )
    }

    fn device_memory(_cx: &mut Cx<'_>, _this: Platform) -> b::Result<f64> {
        Ok(DEVICE_MEMORY)
    }

    fn max_touch_points(_cx: &mut Cx<'_>, _this: Platform) -> b::Result<i32> {
        Ok(0)
    }

    /// `navigator.userActivation` ([`SameObject`]).
    fn user_activation(cx: &mut Cx<'_>, _this: Platform) -> b::Result<Gc<Object>> {
        window_object(cx, |d| &mut d.user_activation, g::USER_ACTIVATION, no_data)
    }

    fn webdriver(_cx: &mut Cx<'_>, _this: Platform) -> b::Result<bool> {
        Ok(false)
    }

    fn do_not_track(_cx: &mut Cx<'_>, _this: Platform) -> b::Result<Option<String>> {
        Ok(None)
    }

    fn app_code_name(_cx: &mut Cx<'_>, _this: Platform) -> b::Result<String> {
        Ok("Mozilla".to_owned())
    }

    fn app_name(_cx: &mut Cx<'_>, _this: Platform) -> b::Result<String> {
        Ok("Netscape".to_owned())
    }

    fn app_version(cx: &mut Cx<'_>, _this: Platform) -> b::Result<String> {
        let agent = user_agent(cx)?;
        Ok(agent.strip_prefix("Mozilla/").unwrap_or(&agent).to_owned())
    }

    fn platform(_cx: &mut Cx<'_>, _this: Platform) -> b::Result<String> {
        Ok(platform().to_owned())
    }

    fn product(_cx: &mut Cx<'_>, _this: Platform) -> b::Result<String> {
        Ok("Gecko".to_owned())
    }

    fn product_sub(_cx: &mut Cx<'_>, _this: Platform) -> b::Result<String> {
        Ok("20030107".to_owned())
    }

    fn user_agent(cx: &mut Cx<'_>, _this: Platform) -> b::Result<String> {
        user_agent(cx)
    }

    fn vendor(_cx: &mut Cx<'_>, _this: Platform) -> b::Result<String> {
        Ok(String::new())
    }

    fn vendor_sub(_cx: &mut Cx<'_>, _this: Platform) -> b::Result<String> {
        Ok(String::new())
    }

    fn language(_cx: &mut Cx<'_>, _this: Platform) -> b::Result<String> {
        Ok(LANGUAGE.to_owned())
    }

    fn languages(_cx: &mut Cx<'_>, _this: Platform) -> b::Result<Vec<String>> {
        Ok(vec![LANGUAGE.to_owned()])
    }

    fn on_line(_cx: &mut Cx<'_>, _this: Platform) -> b::Result<bool> {
        Ok(true)
    }

    fn cookie_enabled(_cx: &mut Cx<'_>, _this: Platform) -> b::Result<bool> {
        Ok(true)
    }

    fn pdf_viewer_enabled(_cx: &mut Cx<'_>, _this: Platform) -> b::Result<bool> {
        Ok(false)
    }

    /// `navigator.plugins` ([`SameObject`]): the empty `PluginArray`.
    fn plugins(cx: &mut Cx<'_>, _this: Platform) -> b::Result<Gc<Object>> {
        window_object(cx, |d| &mut d.plugins, g::PLUGIN_ARRAY, no_data)
    }

    /// `navigator.mimeTypes` ([`SameObject`]): the empty `MimeTypeArray`.
    fn mime_types(cx: &mut Cx<'_>, _this: Platform) -> b::Result<Gc<Object>> {
        window_object(cx, |d| &mut d.mime_types, g::MIME_TYPE_ARRAY, no_data)
    }

    fn hardware_concurrency(_cx: &mut Cx<'_>, _this: Platform) -> b::Result<u64> {
        Ok(HARDWARE_CONCURRENCY)
    }

    fn java_enabled(_cx: &mut Cx<'_>, _this: Platform) -> b::Result<bool> {
        Ok(false)
    }
}

// `UserActivation` (HTML "user activation", the `userActivation` attribute of
// `Navigator`): the state of the window's user activation, as the engine
// tracks it (the presses and keys of the user, the frame, its ancestors and the
// frames of its origin).

impl g::user_activation::UserActivationImpl for WebState {
    fn has_been_active(cx: &mut Cx<'_>, _this: Platform) -> b::Result<bool> {
        let now = crate::state::state(cx.rt)?.doc.clock.page_now();
        Ok(engine(cx.rt)?.user_activation(now).0)
    }

    fn is_active(cx: &mut Cx<'_>, _this: Platform) -> b::Result<bool> {
        let now = crate::state::state(cx.rt)?.doc.clock.page_now();
        Ok(engine(cx.rt)?.user_activation(now).1)
    }
}

// `PluginArray` and `MimeTypeArray` (HTML §8.9.1.5): swb has no plugins and
// no PDF viewer, so both are empty. Chromium's headless shell is the same
// (measured: `length` 0, `pdfViewerEnabled` false, every `item()` and
// `namedItem()` null). A page that tests `navigator.plugins.length` (an
// analytics script) needs the arrays to exist.

impl g::plugin_array::PluginArrayImpl for WebState {
    fn length(_cx: &mut Cx<'_>, _this: Platform) -> b::Result<u32> {
        Ok(0)
    }

    fn refresh(_cx: &mut Cx<'_>, _this: Platform) -> b::Result<()> {
        Ok(())
    }

    fn item(_cx: &mut Cx<'_>, _this: Platform, _index: u32) -> b::Result<Option<Gc<Object>>> {
        Ok(None)
    }

    fn named_item(
        _cx: &mut Cx<'_>,
        _this: Platform,
        _name: String,
    ) -> b::Result<Option<Gc<Object>>> {
        Ok(None)
    }

    fn index_count(_cx: &mut Cx<'_>, _this: Platform) -> b::Result<u32> {
        Ok(0)
    }

    fn supported_names(_cx: &mut Cx<'_>, _this: Platform) -> b::Result<Vec<String>> {
        Ok(Vec::new())
    }
}

impl g::mime_type_array::MimeTypeArrayImpl for WebState {
    fn length(_cx: &mut Cx<'_>, _this: Platform) -> b::Result<u32> {
        Ok(0)
    }

    fn item(_cx: &mut Cx<'_>, _this: Platform, _index: u32) -> b::Result<Option<Gc<Object>>> {
        Ok(None)
    }

    fn named_item(
        _cx: &mut Cx<'_>,
        _this: Platform,
        _name: String,
    ) -> b::Result<Option<Gc<Object>>> {
        Ok(None)
    }

    fn index_count(_cx: &mut Cx<'_>, _this: Platform) -> b::Result<u32> {
        Ok(0)
    }

    fn supported_names(_cx: &mut Cx<'_>, _this: Platform) -> b::Result<Vec<String>> {
        Ok(Vec::new())
    }
}

/// The window's `Navigator` object, made at the first access.
pub(crate) fn navigator_object(cx: &mut Cx<'_>) -> b::Result<Gc<Object>> {
    window_object(cx, |d| &mut d.navigator, g::NAVIGATOR, no_data)
}
