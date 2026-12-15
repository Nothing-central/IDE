//! Port of `lib/utils/ping.js`.
//!
//! JS:
//! ```js
//! const npmFetch = require('npm-registry-fetch')
//! module.exports = async (flatOptions) => {
//!   const res = await npmFetch('/-/ping', { ...flatOptions, cache: false })
//!   return res.json().catch(() => ({}))
//! }
//! ```
//!
//! `npm-registry-fetch` is the real port in `libnthfetch`. Its `cache: false`
//! knob has no cache layer behind it (flagged in that crate), so there is
//! nothing to disable here.

use libnthfetch::{reg_fetch, FetchError, FetchOpts};
use serde_json::Value;

/// `pingUtil(flatOptions)` — returns `{}` when the body is not JSON.
pub async fn ping(opts: &FetchOpts) -> Result<Value, FetchError> {
    let res = reg_fetch("/-/ping", opts).await?;
    Ok(serde_json::from_slice(&res.body).unwrap_or_else(|_| Value::Object(Default::default())))
}
