//! Port of `chalk/source/vendor/ansi-styles/index.js`.
//!
//! JS builds a flat `styles` object from three groups (modifier, color,
//! bgColor) and hangs `ansi`/`ansi256`/`ansi16m` wrap functions and the color
//! converters off it. Rust keeps the group tables as `match` arms (the name is
//! looked up at run time by `Chalk::apply`) and the helpers as functions.

use std::sync::OnceLock;

/// `ANSI_BACKGROUND_OFFSET = 10`
pub const ANSI_BACKGROUND_OFFSET: u8 = 10;

/// The three groups, in the order `Object.entries(styles)` visits them.
pub fn modifier_names() -> &'static [&'static str] {
    &[
        "reset",
        "bold",
        "dim",
        "italic",
        "underline",
        "overline",
        "inverse",
        "hidden",
        "strikethrough",
    ]
}

pub fn foreground_color_names() -> &'static [&'static str] {
    &[
        "black",
        "red",
        "green",
        "yellow",
        "blue",
        "magenta",
        "cyan",
        "white",
        "blackBright",
        "gray",
        "grey",
        "redBright",
        "greenBright",
        "yellowBright",
        "blueBright",
        "magentaBright",
        "cyanBright",
        "whiteBright",
    ]
}

pub fn background_color_names() -> &'static [&'static str] {
    &[
        "bgBlack",
        "bgRed",
        "bgGreen",
        "bgYellow",
        "bgBlue",
        "bgMagenta",
        "bgCyan",
        "bgWhite",
        "bgBlackBright",
        "bgGray",
        "bgGrey",
        "bgRedBright",
        "bgGreenBright",
        "bgYellowBright",
        "bgBlueBright",
        "bgMagentaBright",
        "bgCyanBright",
        "bgWhiteBright",
    ]
}

/// `colorNames = [...foregroundColorNames, ...backgroundColorNames]`
pub fn color_names() -> Vec<&'static str> {
    let mut names = foreground_color_names().to_vec();
    names.extend_from_slice(background_color_names());
    names
}

/// The `[open, close]` code pair for a style name, as `style_codes`.
fn code_pair(name: &str) -> Option<(u8, u8)> {
    Some(match name {
        // modifier
        "reset" => (0, 0),
        // 21 isn't widely supported and 22 does the same thing
        "bold" => (1, 22),
        "dim" => (2, 22),
        "italic" => (3, 23),
        "underline" => (4, 24),
        "overline" => (53, 55),
        "inverse" => (7, 27),
        "hidden" => (8, 28),
        "strikethrough" => (9, 29),

        // color
        "black" => (30, 39),
        "red" => (31, 39),
        "green" => (32, 39),
        "yellow" => (33, 39),
        "blue" => (34, 39),
        "magenta" => (35, 39),
        "cyan" => (36, 39),
        "white" => (37, 39),
        "blackBright" | "gray" | "grey" => (90, 39),
        "redBright" => (91, 39),
        "greenBright" => (92, 39),
        "yellowBright" => (93, 39),
        "blueBright" => (94, 39),
        "magentaBright" => (95, 39),
        "cyanBright" => (96, 39),
        "whiteBright" => (97, 39),

        // bgColor
        "bgBlack" => (40, 49),
        "bgRed" => (41, 49),
        "bgGreen" => (42, 49),
        "bgYellow" => (43, 49),
        "bgBlue" => (44, 49),
        "bgMagenta" => (45, 49),
        "bgCyan" => (46, 49),
        "bgWhite" => (47, 49),
        "bgBlackBright" | "bgGray" | "bgGrey" => (100, 49),
        "bgRedBright" => (101, 49),
        "bgGreenBright" => (102, 49),
        "bgYellowBright" => (103, 49),
        "bgBlueBright" => (104, 49),
        "bgMagentaBright" => (105, 49),
        "bgCyanBright" => (106, 49),
        "bgWhiteBright" => (107, 49),

        _ => return None,
    })
}

/// The assembled `{ open, close }` strings for a style name.
pub fn style_codes(name: &str) -> Option<(String, String)> {
    let (open, close) = code_pair(name)?;
    Some((format!("\u{1b}[{open}m"), format!("\u{1b}[{close}m")))
}

/// `styles.color.close`
pub fn color_close() -> &'static str {
    "\u{1b}[39m"
}

/// `styles.bgColor.close`
pub fn bg_color_close() -> &'static str {
    "\u{1b}[49m"
}

/// `wrapAnsi16(offset)(code)`
pub fn wrap_ansi16(code: u8, offset: u8) -> String {
    format!("\u{1b}[{}m", code.saturating_add(offset))
}

/// `wrapAnsi256(offset)(code)`
pub fn wrap_ansi256(code: u8, offset: u8) -> String {
    format!("\u{1b}[{};5;{code}m", 38u8.saturating_add(offset))
}

/// `wrapAnsi16m(offset)(r, g, b)`
pub fn wrap_ansi16m(red: u8, green: u8, blue: u8, offset: u8) -> String {
    format!("\u{1b}[{};2;{red};{green};{blue}m", 38u8.saturating_add(offset))
}

pub fn color_ansi(code: u8) -> String {
    wrap_ansi16(code, 0)
}

pub fn color_ansi256(code: u8) -> String {
    wrap_ansi256(code, 0)
}

pub fn color_ansi16m(red: u8, green: u8, blue: u8) -> String {
    wrap_ansi16m(red, green, blue, 0)
}

pub fn bg_color_ansi(code: u8) -> String {
    wrap_ansi16(code, ANSI_BACKGROUND_OFFSET)
}

pub fn bg_color_ansi256(code: u8) -> String {
    wrap_ansi256(code, ANSI_BACKGROUND_OFFSET)
}

pub fn bg_color_ansi16m(red: u8, green: u8, blue: u8) -> String {
    wrap_ansi16m(red, green, blue, ANSI_BACKGROUND_OFFSET)
}

/// `rgbToAnsi256(red, green, blue)`
pub fn rgb_to_ansi256(red: u8, green: u8, blue: u8) -> u8 {
    // We use the extended greyscale palette here, with the exception of
    // black and white. normal palette only has 4 greyscale shades.
    if red == green && green == blue {
        if red < 8 {
            return 16;
        }
        if red > 248 {
            return 231;
        }
        return (f64::round(((red as f64 - 8.0) / 247.0) * 24.0) as u8).saturating_add(232);
    }

    16 + (36.0 * f64::round((red as f64 / 255.0) * 5.0)) as u8
        + (6.0 * f64::round((green as f64 / 255.0) * 5.0)) as u8
        + f64::round((blue as f64 / 255.0) * 5.0) as u8
}

/// `hexToRgb(hex)` — `/[a-f\d]{6}|[a-f\d]{3}/i` against `hex.toString(16)`.
pub fn hex_to_rgb(hex: &str) -> (u8, u8, u8) {
    let Some(color_string) = find_hex_run(hex) else {
        return (0, 0, 0);
    };
    let color_string = if color_string.len() == 3 {
        color_string
            .chars()
            .map(|c| format!("{c}{c}"))
            .collect::<String>()
    } else {
        color_string
    };
    let integer = u32::from_str_radix(&color_string, 16).unwrap_or(0);
    (
        ((integer >> 16) & 0xFF) as u8,
        ((integer >> 8) & 0xFF) as u8,
        (integer & 0xFF) as u8,
    )
}

/// The first six- or three-character hex run, preferring six as the JS
/// alternation does.
fn find_hex_run(input: &str) -> Option<String> {
    let chars: Vec<char> = input.chars().collect();
    for i in 0..chars.len() {
        if i + 6 <= chars.len() && chars[i..i + 6].iter().all(|c| c.is_ascii_hexdigit()) {
            return Some(chars[i..i + 6].iter().collect());
        }
    }
    for i in 0..chars.len() {
        if i + 3 <= chars.len() && chars[i..i + 3].iter().all(|c| c.is_ascii_hexdigit()) {
            return Some(chars[i..i + 3].iter().collect());
        }
    }
    None
}

/// `hexToAnsi256(hex)`
pub fn hex_to_ansi256(hex: &str) -> u8 {
    let (r, g, b) = hex_to_rgb(hex);
    rgb_to_ansi256(r, g, b)
}

/// `ansi256ToAnsi(code)`
pub fn ansi256_to_ansi(code: u8) -> u8 {
    if code < 8 {
        return 30 + code;
    }
    if code < 16 {
        return 90 + (code - 8);
    }

    let mut code = code;
    let (red, green, blue): (f64, f64, f64);

    if code >= 232 {
        red = (((code as f64 - 232.0) * 10.0) + 8.0) / 255.0;
        green = red;
        blue = red;
    } else {
        code -= 16;
        let remainder = code % 36;
        red = f64::floor(code as f64 / 36.0) / 5.0;
        green = f64::floor(remainder as f64 / 6.0) / 5.0;
        blue = (remainder as f64 % 6.0) / 5.0;
    }

    let value = red.max(green).max(blue) * 2.0;
    if value == 0.0 {
        return 30;
    }

    let mut result = 30 + (((f64::round(blue) as u8) << 2)
        | ((f64::round(green) as u8) << 1)
        | (f64::round(red) as u8));
    if value == 2.0 {
        result += 60;
    }
    result
}

/// `rgbToAnsi(red, green, blue)`
pub fn rgb_to_ansi(red: u8, green: u8, blue: u8) -> u8 {
    ansi256_to_ansi(rgb_to_ansi256(red, green, blue))
}

/// `hexToAnsi(hex)`
pub fn hex_to_ansi(hex: &str) -> u8 {
    ansi256_to_ansi(hex_to_ansi256(hex))
}

/// `styles.codes` as a lookup, for parity with the JS export.
pub fn codes() -> &'static std::collections::BTreeMap<u8, u8> {
    static CODES: OnceLock<std::collections::BTreeMap<u8, u8>> = OnceLock::new();
    CODES.get_or_init(|| {
        let mut map = std::collections::BTreeMap::new();
        for group in [
            modifier_names(),
            foreground_color_names(),
            background_color_names(),
        ] {
            for name in group {
                if let Some((open, close)) = code_pair(name) {
                    map.insert(open, close);
                }
            }
        }
        map
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rgb_greyscale_uses_extended_palette() {
        assert_eq!(rgb_to_ansi256(0, 0, 0), 16);
        assert_eq!(rgb_to_ansi256(255, 255, 255), 231);
    }

    #[test]
    fn hex_parses_short_and_long_forms() {
        assert_eq!(hex_to_rgb("ff0000"), (255, 0, 0));
        assert_eq!(hex_to_rgb("#f00"), (255, 0, 0));
        assert_eq!(hex_to_rgb("nope"), (0, 0, 0));
    }
}
