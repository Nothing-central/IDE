//! `lib/commands/` — one module per ported command.
//!
//! FLAG: npm 12 ships 68 command modules. Only `config`, `exec`, `install`,
//! `pack`, `ping`, `prefix` and `uninstall` are ported here; the rest need
//! functionality that is not ported yet (workspaces, audit, `libnpmpublish`,
//! ...). `Npm::exec` reports them as `ENOTPORTED` instead of pretending they
//! ran.

pub mod cache;
pub mod config;
pub mod exec;
pub mod install;
pub mod pack;
pub mod ping;
pub mod prefix;
pub mod uninstall;
