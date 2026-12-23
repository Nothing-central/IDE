//! Port of `@npmcli/config@11.2.1` (`workspaces/config/lib/`).
//!
//! One JS file in `lib/` maps to one Rust module:
//!
//! | JS                                   | Rust                          |
//! |--------------------------------------|-------------------------------|
//! | `lib/index.js`                       | `src/index.rs` (`Config`)     |
//! | `lib/errors.js`                      | `src/errors.rs`               |
//! | `lib/env-replace.js`                 | `src/env_replace.rs`          |
//! | `lib/nerf-dart.js`                   | `src/nerf_dart.rs`            |
//! | `lib/type-defs.js`                   | `src/type_defs.rs`            |
//! | `lib/type-description.js`            | `src/type_description.rs`     |
//! | `lib/parse-allow-scripts-list.js`    | `src/parse_allow_scripts_list.rs` |
//! | `lib/umask.js`                       | `src/umask.rs`                |
//! | `lib/parse-field.js`                 | `src/parse_field.rs`          |
//! | `lib/set-envs.js`                    | `src/set_envs.rs`             |
//! | `lib/definitions/definition.js`      | `src/definitions/definition.rs` |
//! | `lib/definitions/definitions.js`     | `src/definitions/definitions.rs` + generated `table.rs` |
//! | `lib/definitions/index.js`           | `src/definitions/index.rs`    |
//!
//! Two dependency packages are ported inside this crate because the workspace
//! has no Rust equivalent for them:
//!
//! * `src/nopt.rs` — port of `nopt@10.0.1` (`nopt-lib.js`, `type-defs.js`).
//! * `src/ini.rs`  — port of `ini@7.0.0` (`lib/ini.js`).
//!
//! Both are flagged at the top of the file.
//!
//! General Rust mappings:
//!
//! * JS objects become [`Map`] (`serde_json::Map<String, Value>` with the
//!   `preserve_order` feature), so key order matches the JS object order.
//! * JS `undefined` is [`Value::Undefined`]; `Date` is [`Value::Date`]
//!   (epoch milliseconds) so `before` keeps its type; `Infinity` is a normal
//!   `f64` value.
//! * `Config#load()` is `async` in JS only because of `fs/promises`. Rust file
//!   IO here is blocking, so the port is synchronous. The method names and the
//!   load order are unchanged.

/// The nth release version (must match `nth/Cargo.toml`).
pub const NTH_VERSION: &str = "0.3.0";
/// The npm release whose behavior this port follows (`cli-latest` package version).
pub const NPM_COMPAT_VERSION: &str = "12.2.3";

pub mod definitions;
pub mod env_replace;
pub mod errors;
pub mod ini;
pub mod nerf_dart;
pub mod nopt;
pub mod parse_allow_scripts_list;
pub mod parse_field;
pub mod set_envs;
pub mod type_defs;
pub mod type_description;
pub mod umask;
pub mod value;

mod index;

pub use definitions::definition::{Def, Definition, Flatten};
pub use definitions::index::{flatten, DefinitionSet};
pub use definitions::Definitions;
pub use errors::{AuthAction, AuthProblem, ErrInvalidAuth};
pub use index::{
    get_types_from_definitions, Config, ConfigData, ConfigError, ConfigOptions,
    TypesFromDefinitions,
};
pub use value::{Map, Value};
