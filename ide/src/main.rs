#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod android;
mod android_bridge;
mod app;
mod git;
mod git_bridge;
mod icons;
mod lint;
mod node;
mod nth_embed;
mod process;
mod scaffold;
mod self_test;
mod settings;
mod templates;
mod terminal;
mod theme;
mod ui;

#[cfg(windows)]
fn attach_parent_console() {
    #[link(name = "kernel32")]
    extern "system" {
        fn AttachConsole(dw_process_id: u32) -> i32;
    }
    const ATTACH_PARENT_PROCESS: u32 = 0xFFFF_FFFF;
    // Safe: AttachConsole only takes a process id; failure (no parent
    // console, for example when started from Explorer) leaves output
    // detached, which is fine for a GUI binary.
    unsafe {
        AttachConsole(ATTACH_PARENT_PROCESS);
    }
}

fn print_usage() {
    println!("Nothing IDE (nth-ide)");
    println!();
    println!("Usage: nth-ide [OPTIONS]");
    println!();
    println!("Options:");
    println!("  --version, -V   Print the version and exit");
    println!("  --self-test     Check git, embedded nth, templates and settings without a GUI");
    println!("  --help, -h      Print this help and exit");
}

fn main() -> eframe::Result {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let is_cli = args.iter().any(|arg| {
        matches!(
            arg.as_str(),
            "--version" | "-V" | "--self-test" | "--help" | "-h"
        )
    });
    #[cfg(windows)]
    if is_cli {
        attach_parent_console();
    }
    if is_cli {
        if args.iter().any(|arg| arg == "--version" || arg == "-V") {
            println!("nth-ide {}", env!("CARGO_PKG_VERSION"));
            return Ok(());
        }
        if args.iter().any(|arg| arg == "--self-test") {
            let code = self_test::run_and_print();
            std::process::exit(code);
        }
        print_usage();
        return Ok(());
    }

    let options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_title("Nothing IDE")
            .with_app_id("nth-ide")
            .with_inner_size([1280.0, 800.0])
            .with_min_inner_size([720.0, 480.0]),
        ..Default::default()
    };
    eframe::run_native(
        "Nothing IDE",
        options,
        Box::new(|cc| Ok(Box::new(app::IdeApp::new(cc)))),
    )
}
