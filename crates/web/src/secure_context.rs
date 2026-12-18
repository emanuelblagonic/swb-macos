//! Secure contexts (Secure Contexts, <https://w3c.github.io/webappsec-secure-contexts/>):
//! the flag of a realm, `isSecureContext`, and what the flag hides.
//!
//! The flag is part of the realm's traits ([`crate::bindings::RealmTraits`]) and is fixed
//! when the realm is made: the engine tells it from the URLs of the document and of its
//! ancestors ([`crate::FrameHost::secure_context`], [`crate::ScriptRuntime::new_in_context`]),
//! and a worker takes its owner's. `[SecureContext]` interfaces and members (`SubtleCrypto`,
//! `CryptoKey`, `crypto.subtle`, `crypto.randomUUID`, `Clipboard`, `navigator.clipboard`) do not exist in
//! a realm without it.
//!
//! Chromium 148, measured (docs/testing.md "Secure contexts"): the sandbox of a frame does not
//! matter (a sandboxed `https:` frame is secure), `about:blank`, `about:srcdoc` and `blob:`
//! documents follow their creator, a `data:` document is not secure, a frame below an insecure
//! ancestor is not, and a worker (also from a `data:` or `blob:` URL) is secure when its
//! owner is. A window that a navigation reuses (HTML "initial about:blank") keeps its flag.

use swb_js::{Runtime, VmResult};

use crate::bindings::glue::realm_traits;
use crate::state::{WebState, doc_realm};

/// Whether the current document's realm is a secure context.
pub(crate) fn is_secure(rt: &mut Runtime) -> VmResult<bool> {
    let realm = doc_realm(rt)?;
    Ok(realm_traits::<WebState>(rt, realm)?.secure)
}
