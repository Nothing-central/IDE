// Port of `bin/npx-cli.js`.
//
// JS:
//   process.argv[1] = require.resolve('./npm-cli.js')
//   process.argv.splice(2, 0, 'exec')
//   ...rewrite npx-only flags...
//   cli(process)
//
// `ntx` is the same wrapper: it turns its arguments into `nth exec <args>` and
// runs the normal CLI. Only the flag shapes npx documents are rewritten:
// `-p` (`--package`), `-c` (`--call`), `--no`/`--no-install` (`--yes=false`).
//
// FLAG: the removed npm 9 switches (`--always-spawn`, `--ignore-existing`,
// `--shell-auto-fallback`, `--node-arg`) are not warned about; there is one
// npm version in the port, so they are unknown flags instead.

use nth::cli;
use nth::process::Process;

fn rewrite(args: Vec<String>) -> Vec<String> {
    let mut out = Vec::new();
    let mut iter = args.into_iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--no-install" | "--no" => out.push("--yes=false".to_string()),
            "-p" | "--package" => {
                if let Some(value) = iter.next() {
                    out.push(format!("--package={value}"));
                }
            }
            "-c" | "--call" => {
                if let Some(value) = iter.next() {
                    out.push(format!("--call={value}"));
                }
            }
            flag if flag.starts_with('-') => out.push(arg),
            _ => {
                // The first positional argument is the command; everything
                // after it belongs to that command. `--` keeps its flags out
                // of npm's own config parsing, like `npx-cli.js` does.
                out.push("--".to_string());
                out.push(arg);
                out.extend(iter);
                break;
            }
        }
    }
    out
}

fn main() {
    let mut process = Process::current();
    let exe = process
        .argv
        .first()
        .cloned()
        .unwrap_or_else(|| "ntx".to_string());
    let args = rewrite(process.argv.iter().skip(1).cloned().collect());
    // `Npm::new` reads `process.argv` like Node's, where slot 1 is the script.
    process.argv = std::iter::once(exe)
        .chain(std::iter::once("exec".to_string()))
        .chain(args)
        .collect();

    let runtime = tokio::runtime::Runtime::new().expect("tokio runtime");
    let code = cli::run(&process, |engines| {
        runtime.block_on(cli::entry::cli(&process, engines))
    });
    std::process::exit(code);
}
