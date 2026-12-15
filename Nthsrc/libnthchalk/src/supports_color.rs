//! Port of `chalk/source/vendor/supports-color/index.js`.
//!
//! Reads `process.env`, `process.argv`, and the stream's `isTTY`. `os.release()`
//! is needed only on Windows and has no `std` equivalent; it is read from
//! `NTH_OS_RELEASE` when present and treated as unknown otherwise (flagged).

use regex::Regex;
use std::collections::BTreeMap;
use std::sync::OnceLock;

/// `translateLevel(level)`; `0` is `false` in JS, i.e. `None` here.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SupportsColor {
    pub level: u8,
    pub has_basic: bool,
    pub has_256: bool,
    pub has_16m: bool,
}

fn translate_level(level: u8) -> Option<SupportsColor> {
    if level == 0 {
        return None;
    }
    Some(SupportsColor {
        level,
        has_basic: true,
        has_256: level >= 2,
        has_16m: level >= 3,
    })
}

/// `hasFlag(flag, argv)` — `-` for one-character flags, `--` otherwise.
pub fn has_flag(flag: &str, argv: &[String]) -> bool {
    let prefix = if flag.starts_with('-') {
        ""
    } else if flag.len() == 1 {
        "-"
    } else {
        "--"
    };
    let needle = format!("{prefix}{flag}");
    let position = argv.iter().position(|a| *a == needle);
    let terminator = argv.iter().position(|a| a == "--");
    match position {
        Some(position) => match terminator {
            Some(terminator) => position < terminator,
            None => true,
        },
        None => false,
    }
}

fn flag_force_color(argv: &[String]) -> Option<u8> {
    if has_flag("no-color", argv)
        || has_flag("no-colors", argv)
        || has_flag("color=false", argv)
        || has_flag("color=never", argv)
    {
        return Some(0);
    }
    if has_flag("color", argv)
        || has_flag("colors", argv)
        || has_flag("color=true", argv)
        || has_flag("color=always", argv)
    {
        return Some(1);
    }
    None
}

fn env_force_color(env: &BTreeMap<String, String>) -> Option<u8> {
    let value = env.get("FORCE_COLOR")?;
    if value == "true" {
        return Some(1);
    }
    if value == "false" {
        return Some(0);
    }
    if value.is_empty() {
        return Some(1);
    }
    let level = value
        .trim()
        .parse::<i64>()
        .map(|n| n.min(3))
        .unwrap_or(-1);
    if (0..=3).contains(&level) {
        Some(level as u8)
    } else {
        // NaN or out of range: `undefined`
        None
    }
}

fn teamcity_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^(9\.(0*[1-9]\d*)\.|\d{2,}\.)").expect("teamcity regex"))
}

fn term_256_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?i)-256(color)?$").expect("term 256 regex"))
}

fn ansi_term_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(?i)^screen|^xterm|^vt100|^vt220|^rxvt|color|ansi|cygwin|linux")
            .expect("ansi term regex")
    })
}

/// `_supportsColor(haveStream, { streamIsTTY, sniffFlags })`
///
/// `have_stream` is `false` for the `createSupportsColor(null)` call in
/// `display.js`.
pub fn supports_color_level(
    have_stream: bool,
    stream_is_tty: Option<bool>,
    sniff_flags: bool,
    env: &BTreeMap<String, String>,
    argv: &[String],
    os_release: Option<&str>,
) -> u8 {
    let mut flag_force = flag_force_color(argv);
    let no_flag_force = env_force_color(env);
    if let Some(level) = no_flag_force {
        flag_force = Some(level);
    }

    let force_color = if sniff_flags { flag_force } else { no_flag_force };

    if force_color == Some(0) {
        return 0;
    }

    if sniff_flags {
        if has_flag("color=16m", argv)
            || has_flag("color=full", argv)
            || has_flag("color=truecolor", argv)
        {
            return 3;
        }
        if has_flag("color=256", argv) {
            return 2;
        }
    }

    // Check for Azure DevOps pipelines. Has to be above the !streamIsTTY check.
    if env.contains_key("TF_BUILD") && env.contains_key("AGENT_NAME") {
        return 1;
    }

    if have_stream && stream_is_tty != Some(true) && force_color.is_none() {
        return 0;
    }

    let min = force_color.unwrap_or(0);

    if env.get("TERM").map(String::as_str) == Some("dumb") {
        return min;
    }

    if cfg!(target_os = "windows") || env.get("NTH_PLATFORM").map(String::as_str) == Some("win32") {
        // Windows 10 build 10586 is the first release that supports 256 colors;
        // build 14931 the first with 16m/TrueColor.
        if let Some(release) = os_release {
            let parts: Vec<&str> = release.split('.').collect();
            let major = parts.first().and_then(|p| p.parse::<u64>().ok()).unwrap_or(0);
            let build = parts.get(2).and_then(|p| p.parse::<u64>().ok()).unwrap_or(0);
            if major >= 10 && build >= 10_586 {
                return if build >= 14_931 { 3 } else { 2 };
            }
        }
        return 1;
    }

    if env.contains_key("CI") {
        if ["GITHUB_ACTIONS", "GITEA_ACTIONS", "CIRCLECI"]
            .iter()
            .any(|key| env.contains_key(*key))
        {
            return 3;
        }
        if ["TRAVIS", "APPVEYOR", "GITLAB_CI", "BUILDKITE", "DRONE"]
            .iter()
            .any(|key| env.contains_key(*key))
            || env.get("CI_NAME").map(String::as_str) == Some("codeship")
        {
            return 1;
        }
        return min;
    }

    if let Some(version) = env.get("TEAMCITY_VERSION") {
        return if teamcity_re().is_match(version) { 1 } else { 0 };
    }

    if env.get("COLORTERM").map(String::as_str) == Some("truecolor") {
        return 3;
    }
    match env.get("TERM").map(String::as_str) {
        Some("xterm-kitty") | Some("xterm-ghostty") | Some("wezterm") => return 3,
        _ => {}
    }

    if let Some(program) = env.get("TERM_PROGRAM") {
        let version = env
            .get("TERM_PROGRAM_VERSION")
            .map(|v| v.split('.').next().unwrap_or(""))
            .and_then(|v| v.parse::<i64>().ok())
            .unwrap_or(0);
        match program.as_str() {
            "iTerm.app" => return if version >= 3 { 3 } else { 2 },
            "Apple_Terminal" => return 2,
            _ => {}
        }
    }

    let term = env.get("TERM").map(String::as_str).unwrap_or("");
    if !term.is_empty() && term_256_re().is_match(term) {
        return 2;
    }
    if !term.is_empty() && ansi_term_re().is_match(term) {
        return 1;
    }
    if env.contains_key("COLORTERM") {
        return 1;
    }

    min
}

/// `createSupportsColor(stream, options)`
pub fn create_supports_color(
    have_stream: bool,
    stream_is_tty: Option<bool>,
    env: &BTreeMap<String, String>,
    argv: &[String],
) -> Option<SupportsColor> {
    let os_release = env.get("NTH_OS_RELEASE").map(String::as_str);
    translate_level(supports_color_level(
        have_stream,
        stream_is_tty,
        true,
        env,
        argv,
        os_release,
    ))
}

/// The level chalk picks for stdout when it builds its default instance.
pub fn default_stdout_level() -> u8 {
    let env: BTreeMap<String, String> = std::env::vars().collect();
    let argv: Vec<String> = std::env::args().collect();
    create_supports_color(true, None, &env, &argv)
        .map(|c| c.level)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
        pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect()
    }

    #[test]
    fn force_color_zero_disables() {
        let env = env(&[("FORCE_COLOR", "0")]);
        assert_eq!(create_supports_color(true, Some(true), &env, &[]), None);
    }

    #[test]
    fn flags_beat_environment() {
        let env = env(&[]);
        let argv = vec!["nth".to_string(), "--color=256".to_string()];
        assert_eq!(create_supports_color(false, None, &env, &argv).unwrap().level, 2);
    }

    #[test]
    fn ci_providers_are_detected() {
        let env = env(&[("CI", "1"), ("GITHUB_ACTIONS", "1")]);
        assert_eq!(create_supports_color(false, None, &env, &[]).unwrap().level, 3);
    }
}
