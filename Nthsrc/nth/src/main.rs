// Ported from bin/npm-cli.js:
//   #!/usr/bin/env node
//   require('../lib/cli.js')(process)
//
// `lib/cli/entry.js` is now ported, so the chain runs end to end:
// `main` -> `cli::run` -> `cli::entry::cli` -> `Npm::load`/`Npm::exec`.
//
// The code lives in the `nth` library (`src/lib.rs`) so the same engine can be
// embedded without a binary. This file only owns the Node process stand-in and
// the exit code, like `bin/npm-cli.js` does.
//
// FLAG: Node starts the event loop; here `tokio` provides it, and the process
// code is handed to `std::process::exit`.

use nth::cli;
use nth::process::Process;

fn main() {
    let process = Process::current();
    let runtime = tokio::runtime::Runtime::new().expect("tokio runtime");
    let code = cli::run(&process, |engines| {
        runtime.block_on(cli::entry::cli(&process, engines))
    });
    std::process::exit(code);
}
