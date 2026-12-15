// utils.rs
pub struct PlatformOpts {
    pub fake_platform: Option<String>,
}

pub fn is_windows(opts: &PlatformOpts) -> bool {
    let platform = opts
        .fake_platform
        .as_deref()
        .unwrap_or(std::env::consts::OS);
    platform == "win32" || platform == "windows"
    // NOTE: std::env::consts::OS returns "windows" on Windows, not "win32" like
    // Node's process.platform does. Checking both strings so a real run (which
    // produces "windows") and a test override using JS-style "win32" (if someone
    // copies that convention) both work. If you want strict 1:1 matching, drop
    // the "windows" check and only accept "win32" as fake_platform — your call,
    // this is a naming convention difference between Node and Rust, not a logic gap.
}
