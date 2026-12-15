mod clone;
pub mod errors;
mod find;
pub mod is;
pub mod is_clean;
mod revs;
pub mod spawn;

// internal helpers, not re-exported
mod lines_to_revs;
mod make_error;
mod opts;
pub mod utils;
pub mod which;

pub use clone::{clone, CloneError, CloneOpts, CloneSpec};
pub use errors::*;
pub use find::find;
pub use is::is;
pub use is_clean::is_clean;
pub use lines_to_revs::RefType;
pub use revs::{get_revs as revs, RevDoc, Revs, RevsOpts};
pub use spawn::{spawn, SpawnOpts};
