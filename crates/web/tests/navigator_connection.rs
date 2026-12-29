//! `navigator.connection`, `navigator.deviceMemory` and `navigator.getGamepads` (M20 step 6a): the case of the Chromium
//! probe `tools/probes/web-navigator-connection.json`, with Chromium 148's values (one run of
//! `just probe --json`; `downlink` and `deviceMemory` are the machine's and the network's).
//! `YouTube`'s requests put `effectiveType` (as `connectionType`) and `deviceMemory` into their
//! bodies. Each case runs with and without the GC stress mode, in virtual time.

#![allow(clippy::unwrap_used, reason = "the setup of test runtimes")]

mod common;

use common::{Case, Departure, probe_failures_in};
use swb_web::ClockMode;

const CASES: &[Case] = &[Case {
    name: "navigator-connection",
    html: r"<!DOCTYPE html><html><head></head><body><script>
function E(f) { try { const v = f(); return v === undefined ? 'undefined' : v; } catch (e) { return e.constructor.name + ': ' + e.message; } }
</script></body></html>",
    queries: &[
        (
            r"[typeof NetworkInformation, typeof navigator.connection, Object.prototype.toString.call(navigator.connection), navigator.connection === navigator.connection, navigator.connection instanceof EventTarget, Object.getPrototypeOf(NetworkInformation.prototype) === EventTarget.prototype].join()",
            r#""function,object,[object NetworkInformation],true,true,true""#,
        ),
        (
            r"Object.getOwnPropertyNames(NetworkInformation.prototype).sort().join()",
            r#""constructor,downlink,effectiveType,onchange,rtt,saveData""#,
        ),
        (
            r"[NetworkInformation.name, NetworkInformation.length, E(() => new NetworkInformation()), E(() => NetworkInformation())].join('|')",
            r#""NetworkInformation|0|TypeError: Failed to construct 'NetworkInformation': Illegal constructor|TypeError: Illegal constructor""#,
        ),
        (
            r"[navigator.connection.effectiveType, navigator.connection.downlink, navigator.connection.rtt, navigator.connection.saveData, navigator.connection.type, typeof navigator.connection.onchange, navigator.connection.onchange, navigator.connection.downlinkMax].join()",
            r#""4g,9.3,0,false,,object,,""#,
        ),
        (
            // Chromium 148 on Linux without a gamepad (Chrome 159 on macOS has eight slots).
            r"[JSON.stringify(navigator.getGamepads()), Array.isArray(navigator.getGamepads()), navigator.getGamepads() === navigator.getGamepads(), navigator.getGamepads.length, E(() => navigator.getGamepads.call({}).length)].join('|')",
            r#""[null,null,null,null]|true|false|0|TypeError: Illegal invocation""#,
        ),
        (
            r"Object.keys(navigator).join() + '|' + Object.getOwnPropertyNames(navigator).join()",
            r#""|""#,
        ),
        (
            r"['connection', 'webkitConnection', 'mozConnection', 'deviceMemory'].map(n => n + ':' + (n in navigator) + ':' + (Object.getOwnPropertyDescriptor(Navigator.prototype, n) ? 'proto' : 'noproto') + ':' + typeof navigator[n]).join()",
            r#""connection:true:proto:object,webkitConnection:false:noproto:undefined,mozConnection:false:noproto:undefined,deviceMemory:true:proto:number""#,
        ),
        (
            r"[navigator.deviceMemory, typeof navigator.deviceMemory, Object.getOwnPropertyDescriptor(Navigator.prototype, 'deviceMemory').enumerable, typeof Object.getOwnPropertyDescriptor(Navigator.prototype, 'deviceMemory').get, Object.getOwnPropertyDescriptor(Navigator.prototype, 'deviceMemory').set].join()",
            r#""32,number,true,function,""#,
        ),
        (
            r"(() => { const d = Object.getOwnPropertyDescriptor(Navigator.prototype, 'connection'); return [typeof d.get, d.set, d.enumerable, d.configurable, E(() => d.get.call({}))].join('|'); })()",
            r#""function||true|true|TypeError: Illegal invocation""#,
        ),
        (
            r"(() => { const d = Object.getOwnPropertyDescriptor(NetworkInformation.prototype, 'effectiveType'); return [typeof d.get, d.set, d.enumerable, d.configurable, E(() => d.get.call({})), d.get.name].join('|'); })()",
            r#""function||true|true|TypeError: Illegal invocation|get effectiveType""#,
        ),
        (
            r"(() => { const c = navigator.connection; let n = 0; c.addEventListener('change', () => n++); c.dispatchEvent(new Event('change')); return [n, String(c), Object.prototype.toString.call(c), Object.getOwnPropertyDescriptor(NetworkInformation.prototype, Symbol.toStringTag).value].join(); })()",
            r#""1,[object NetworkInformation],[object NetworkInformation],NetworkInformation""#,
        ),
    ],
}];

/// The values where swb departs from Chromium on purpose.
const SWB_VALUES: &[Departure] = &[(
    "navigator-connection",
    3,
    r#""4g,10,0,false,,object,,""#,
    "`downlink` is 10: Chromium estimates it from the network (9.3 when measured)",
)];

#[test]
fn probe_cases() {
    let failures = probe_failures_in(CASES, SWB_VALUES, ClockMode::Virtual);
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
