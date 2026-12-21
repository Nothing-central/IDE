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
    let trace = std::env::var_os("NTH_STARTUP_TRACE").is_some_and(|value| value == "1");
    let t0 = std::time::Instant::now();
    let process = Process::current();
    let t1 = std::time::Instant::now();
    let runtime = tokio::runtime::Runtime::new().expect("tokio runtime");
    let t2 = std::time::Instant::now();
    let code = cli::run(&process, |engines| {
        runtime.block_on(cli::entry::cli(&process, engines))
    });
    if trace {
        eprintln!(
            "startup process={:.2}ms runtime={:.2}ms total={:.2}ms",
            (t1 - t0).as_secs_f64() * 1000.0,
            (t2 - t1).as_secs_f64() * 1000.0,
            t0.elapsed().as_secs_f64() * 1000.0
        );
    }
    std::process::exit(code);
}
