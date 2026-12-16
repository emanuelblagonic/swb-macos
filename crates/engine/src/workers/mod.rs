//! Dedicated workers (ADR 0057). So far only the host of a worker's script
//! runtime ([`WorkerHost`]): nothing starts a worker yet, and `new Worker` on
//! a page is the stand-in of `swb_web`.

mod host;

pub use host::WorkerHost;
