//! Port of `lib/utils/npm-usage.js`.
//!
//! FLAG: `cmdUsages()` (`npm -l`) asks every command class for its usage. Only
//! the commands in `commands/` are ported, so `-l` cannot build that table
//! faithfully yet. `long` is therefore ignored here and the plain command list
//! is printed; unported commands still appear in the list.

use super::cmd_list::COMMANDS;

const COL_MAX: usize = 60;
const COL_MIN: usize = 24;
const COL_GUTTER: usize = 16;
const INDENT: usize = 4;

fn indent(repeat: usize) -> String {
    " ".repeat(repeat)
}

fn indent_newline(repeat: usize) -> String {
    format!("\n{}", indent(repeat))
}

/// `module.exports = (npm) => string`
pub fn usage(columns: Option<usize>, userconfig: &str, version: &str, npm_root: &str) -> String {
    let all_commands = cmd_names(columns);

    format!(
        "nth <command>\n\nUsage:\n\n\
nth install        install all the dependencies in your project\n\
nth install <foo>  add the <foo> dependency to your project\n\
nth test           run this project's tests\n\
nth run <foo>      run the script named <foo>\n\
nth <command> -h   quick help on <command>\n\
nth -l             display usage info for all commands\n\
nth help <term>    search for help on <term>\n\
nth help nth       more involved overview\n\n\
All commands:\n{all_commands}\n\n\
Specify configs in the ini-formatted file:\n{}{userconfig}\n\
or on the command line via: nth <command> --key=value\n\n\
More configuration info: nth help config\n\
Configuration fields: nth help 7 config\n\n\
nth@{version} {npm_root}",
        indent(INDENT)
    )
}

/// `cmdNames()`
fn cmd_names(columns: Option<usize>) -> String {
    let mut out: Vec<String> = vec![String::new()];

    let line = match columns {
        None | Some(0) => COL_MAX,
        Some(columns) => COL_MAX.min(COL_MIN.max(columns.saturating_sub(COL_GUTTER))),
    };

    let mut l = 0usize;
    for c in COMMANDS {
        if out[l].chars().count() + c.chars().count() + 2 < line {
            out[l].push_str(", ");
            out[l].push_str(c);
        } else {
            out[l].push(',');
            l += 1;
            out.push(c.to_string());
        }
    }

    // `indentNewline() + out.join(indentNewline()).slice(2)`
    let joined = out.join(&indent_newline(INDENT));
    let sliced = joined.get(2..).unwrap_or("");
    format!("{}{sliced}", indent_newline(INDENT))
}
