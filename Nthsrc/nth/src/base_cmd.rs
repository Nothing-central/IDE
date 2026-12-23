//! Port of `lib/base-cmd.js`.
//!
//! FLAG: this is the subset the ported commands need. The JS class also
//! implements `flags()` (nopt parsing of command definitions), workspace
//! setup, dev-engine checks and subcommand usage tables. Those need
//! `nopt`-per-command and `npm-install-checks`, and no ported command uses
//! them yet, so they are not reproduced. `validateCli()` is ported because it
//! is what turns unknown flags and `.npmrc` keys into the user-facing error.

use crate::npm::{NpmError, NpmErrorKind};
use crate::utils::cmd_list::ALIASES;
use libnthconfig::Config;
use libnthproclog::log;

pub struct BaseCommand {
    pub name: &'static str,
    pub description: &'static str,
    pub usage: &'static [&'static str],
    /// `static params` — the config keys this command understands.
    pub params: &'static [&'static str],
    pub skip_config_validation: bool,
}

impl BaseCommand {
    pub fn usage_error(&self, prefix: &str) -> NpmError {
        let mut text = String::new();
        if !prefix.is_empty() {
            text.push_str(&format!("\n{prefix}\n\n"));
        } else {
            text.push('\n');
        }
        text.push_str(&self.get_usage());
        NpmError::new(text, Some("EUSAGE"), NpmErrorKind::Usage)
    }

    /// `getUsage(parentName = null, includeDescriptions = true)`
    ///
    /// FLAG: subcommand sections and per-parameter details are omitted (no
    /// ported command declares subcommands or per-command definitions).
    pub fn get_usage(&self) -> String {
        let aliases: Vec<&str> = ALIASES
            .iter()
            .filter(|(_, target)| *target == self.name)
            .map(|(alias, _)| *alias)
            .collect();

        let mut lines = vec![
            self.description.to_string(),
            String::new(),
            "Usage:".to_string(),
        ];
        for u in self.usage {
            let line = format!("nth {} {}", self.name, u);
            lines.push(line.trim_end().to_string());
        }

        if !aliases.is_empty() {
            let plural = if aliases.len() == 1 { "" } else { "es" };
            lines.push(String::new());
            lines.push(format!("alias{plural}: {}", aliases.join(", ")));
        }

        lines.push(String::new());
        lines.push(format!("Run \"nth help {}\" for more info", self.name));
        lines.join("\n")
    }

    /// `validateCli(commandDefinitions, remains)` with the definitions reduced
    /// to this command's `params`.
    pub fn validate_cli(&self, config: &mut Config) -> Result<(), NpmError> {
        let allowlist: Vec<&str> = self
            .params
            .iter()
            .copied()
            .chain(std::iter::empty())
            .collect();

        if !self.skip_config_validation {
            let cli_unknowns: Vec<_> = config
                .get_unknown_configs(Some("cli"))
                .into_iter()
                .filter(|u| {
                    !allowlist.contains(&u.key.as_str())
                        && !u
                            .base_key
                            .as_deref()
                            .is_some_and(|k| allowlist.contains(&k))
                })
                .collect();

            let mut file_unknowns = Vec::new();
            for where_ in ["builtin", "project", "user", "global"] {
                file_unknowns.extend(config.get_unknown_configs(Some(where_)));
            }

            let strict_npmrc = config.get("strict-npmrc").as_bool().unwrap_or(false);
            if !strict_npmrc {
                for u in &file_unknowns {
                    let display = match &u.base_key {
                        Some(base) => format!("\"{base}\" ({})", u.key),
                        None => format!("\"{}\"", u.key),
                    };
                    log::warn(vec![
                        format!(
                            "Unknown {} config {display}. This will stop working in the next major version of nth. See `nth help npmrc` for supported config options.",
                            u.where_
                        ),
                    ]);
                }
            }

            let error_file_unknowns = if strict_npmrc {
                &file_unknowns
            } else {
                &Vec::new()
            };
            if !cli_unknowns.is_empty() || !error_file_unknowns.is_empty() {
                let mut sections: Vec<String> = Vec::new();
                if !cli_unknowns.is_empty() {
                    sections.push(format!(
                        "Unknown cli flag{}:",
                        if cli_unknowns.len() > 1 { "s" } else { "" }
                    ));
                    for u in &cli_unknowns {
                        match &u.base_key {
                            Some(base) => sections.push(format!("  - --{base} ({})", u.key)),
                            None => sections.push(format!("  - --{}", u.key)),
                        }
                    }
                    sections.push("Run `nth help config` for supported options.".to_string());
                }
                if !error_file_unknowns.is_empty() {
                    if !sections.is_empty() {
                        sections.push(String::new());
                    }
                    sections.push(format!(
                        "Unknown nth configuration key{}:",
                        if error_file_unknowns.len() > 1 {
                            "s"
                        } else {
                            ""
                        }
                    ));
                    for u in error_file_unknowns {
                        let display = match &u.base_key {
                            Some(base) => format!("\"{base}\" ({})", u.key),
                            None => format!("\"{}\"", u.key),
                        };
                        sections.push(format!(
                            "  - {} config {display} from {}",
                            u.where_,
                            u.source.clone().unwrap_or_default()
                        ));
                    }
                    sections.push("See `nth help npmrc` for supported config options.".to_string());
                }
                return Err(NpmError::new(
                    sections.join("\n"),
                    Some("EUNKNOWNCONFIG"),
                    NpmErrorKind::General,
                ));
            }
        }

        // `remains` is null for the ported commands (they declare no finite
        // `positionals`), so the positional check is a no-op here.
        config.log_warnings();
        Ok(())
    }
}
