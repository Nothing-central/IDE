//! libnthpublish — port of libnpmpublish.
//!
//! NEW CRATE, not in the handoff structure. Name follows the locked
//! convention (libnpm<x> -> libnth<x>).
//!
//! Port of `index.js`:
//!
//!   module.exports = {
//!     publish: require('./publish.js'),
//!     unpublish: require('./unpublish.js'),
//!   }
//!
//! Module layout (one Rust file per JS file, hyphens -> underscores):
//!   publish.js     -> publish.rs
//!   unpublish.js   -> unpublish.rs
//!   provenance.js  -> provenance.rs
//!
//! `provenance.js` is NOT in the JS exports (index.js only exports publish and
//! unpublish; publish.js requires provenance.js internally), so it is a
//! private module here. `generate_provenance` / `verify_provenance` stay
//! reachable as `libnthpublish::provenance::*` for callers that need them.
//!
//! NOTE: `publish` and `unpublish` below are each both a module and a
//! re-exported function. Rust keeps modules and functions in separate
//! namespaces, so `libnthpublish::publish(...)` (the function, matching
//! `require('libnpmpublish').publish`) and `libnthpublish::publish::...`
//! (the module) both resolve. Not structurally impossible, just easy to
//! confuse when reading.

mod provenance;
pub mod publish;
pub mod unpublish;

pub use publish::{publish, PublishError, PublishOpts, PublishResponse, PublishSpec};
pub use unpublish::{unpublish, UnpublishOpts};
