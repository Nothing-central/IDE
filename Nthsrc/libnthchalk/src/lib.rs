//! Port of `chalk@5.6.2` (`source/index.js`, `source/utilities.js`,
//! `source/vendor/ansi-styles/index.js`, `source/vendor/supports-color/index.js`).
//!
//! ## Shape
//!
//! JS chalk is a callable function whose style properties are lazily created
//! builder functions, so `chalk.blue.bold(text)` composes. Rust cannot return a
//! callable object with dynamic properties, so this port exposes:
//!
//! * [`Chalk::apply`] — the composition point, taking style names outermost
//!   first (`apply(&["blue", "dim"], text)` is `chalk.blue.dim(text)`).
//! * one method per style name for the direct cases (`chalk.red(text)`).
//! * [`Chalk::level`] and [`Chalk::rgb`]/[`Chalk::ansi256`] for color models.
//!
//! `chalk.visible` is present in JS to mark an empty string as "was styled".
//! Nothing under `lib/` uses it; it is not ported and that is flagged rather
//! than silently dropped.

pub mod ansi_styles;
pub mod supports_color;

pub use ansi_styles::{background_color_names, color_names, foreground_color_names, modifier_names};

use ansi_styles::{bg_color_close, color_close, style_codes};

/// `new Chalk({ level })`
#[derive(Debug, Clone, Copy)]
pub struct Chalk {
    /// 0 = no color, 1 = basic, 2 = 256 colors, 3 = truecolor.
    pub level: u8,
}

impl Default for Chalk {
    fn default() -> Self {
        Self {
            level: supports_color::default_stdout_level(),
        }
    }
}

impl Chalk {
    pub fn new(level: u8) -> Self {
        Chalk { level }
    }

    /// `chalk(...strings)` — the bare function joins with spaces and styles
    /// nothing.
    pub fn bare(&self, strings: &[&str]) -> String {
        strings.join(" ")
    }

    /// `applyStyle(self, string)` for a single style name.
    pub fn style(&self, name: &str, string: &str) -> String {
        self.apply(&[name], string)
    }

    /// `chalk.<a>.<b>.<c>(string)` — `names` outermost first.
    ///
    /// Unknown names behave like JS's `undefined` styler: the string is
    /// returned unchanged (in JS, `chalk.notAStyle` is `undefined` and calling
    /// it throws; a port cannot throw at runtime for a compile-time-unchecked
    /// name, so unknown names are inert and flagged).
    pub fn apply(&self, names: &[&str], string: &str) -> String {
        if self.level <= 0 || string.is_empty() {
            return string.to_string();
        }

        let mut codes: Vec<(String, String)> = Vec::with_capacity(names.len());
        for name in names {
            match style_codes(name) {
                Some((open, close)) => codes.push((open, close)),
                None => return string.to_string(),
            }
        }
        if codes.is_empty() {
            return string.to_string();
        }

        let open_all: String = codes.iter().map(|(open, _)| open.clone()).collect();
        let close_all: String = codes.iter().rev().map(|(_, close)| close.clone()).collect();

        let mut string = string.to_string();
        if string.contains('\u{1b}') {
            // Replace any instances already present with a re-opening code,
            // otherwise only the part of the string until said closing code will
            // be colored. JS walks innermost styler outwards.
            for (open, close) in codes.iter().rev() {
                string = string_replace_all(&string, close, open);
            }
        }

        // Close the styling before a linebreak and reopen after, so color does
        // not bleed on macOS terminals.
        if let Some(lf) = string.find('\n') {
            string = string_encase_crlf_with_first_index(&string, &close_all, &open_all, lf);
        }

        format!("{open_all}{string}{close_all}")
    }

    /// `chalk.rgb(r, g, b)(string)`
    pub fn rgb(&self, red: u8, green: u8, blue: u8, string: &str) -> String {
        let open = match self.level {
            3 => ansi_styles::color_ansi16m(red, green, blue),
            2 => ansi_styles::color_ansi256(ansi_styles::rgb_to_ansi256(red, green, blue)),
            _ if self.level >= 1 => ansi_styles::color_ansi(ansi_styles::rgb_to_ansi(red, green, blue)),
            _ => return string.to_string(),
        };
        format!("{open}{string}{}", color_close())
    }

    /// `chalk.bgRgb(r, g, b)(string)`
    pub fn bg_rgb(&self, red: u8, green: u8, blue: u8, string: &str) -> String {
        let open = match self.level {
            3 => ansi_styles::bg_color_ansi16m(red, green, blue),
            2 => ansi_styles::bg_color_ansi256(ansi_styles::rgb_to_ansi256(red, green, blue)),
            _ if self.level >= 1 => {
                ansi_styles::bg_color_ansi(ansi_styles::rgb_to_ansi(red, green, blue))
            }
            _ => return string.to_string(),
        };
        format!("{open}{string}{}", bg_color_close())
    }

    /// `chalk.hex('#rrggbb')`
    pub fn hex(&self, hex_value: &str, string: &str) -> String {
        let (r, g, b) = ansi_styles::hex_to_rgb(hex_value);
        self.rgb(r, g, b, string)
    }

    /// `chalk.ansi256(code)`
    pub fn ansi256(&self, code: u8) -> String {
        if self.level < 1 {
            return String::new();
        }
        let open = if self.level >= 2 {
            ansi_styles::color_ansi256(code)
        } else {
            ansi_styles::color_ansi(ansi_styles::ansi256_to_ansi(code))
        };
        format!("{open}{}", color_close())
    }

    // Direct style methods for the names `lib/` uses. Every one of these is
    // `style("<name>", string)`; they exist so the port reads like the JS.

    pub fn bold(&self, s: &str) -> String {
        self.style("bold", s)
    }
    pub fn dim(&self, s: &str) -> String {
        self.style("dim", s)
    }
    pub fn italic(&self, s: &str) -> String {
        self.style("italic", s)
    }
    pub fn underline(&self, s: &str) -> String {
        self.style("underline", s)
    }
    pub fn overline(&self, s: &str) -> String {
        self.style("overline", s)
    }
    pub fn inverse(&self, s: &str) -> String {
        self.style("inverse", s)
    }
    pub fn hidden(&self, s: &str) -> String {
        self.style("hidden", s)
    }
    pub fn strikethrough(&self, s: &str) -> String {
        self.style("strikethrough", s)
    }
    pub fn reset(&self, s: &str) -> String {
        self.style("reset", s)
    }

    pub fn black(&self, s: &str) -> String {
        self.style("black", s)
    }
    pub fn red(&self, s: &str) -> String {
        self.style("red", s)
    }
    pub fn green(&self, s: &str) -> String {
        self.style("green", s)
    }
    pub fn yellow(&self, s: &str) -> String {
        self.style("yellow", s)
    }
    pub fn blue(&self, s: &str) -> String {
        self.style("blue", s)
    }
    pub fn magenta(&self, s: &str) -> String {
        self.style("magenta", s)
    }
    pub fn cyan(&self, s: &str) -> String {
        self.style("cyan", s)
    }
    pub fn white(&self, s: &str) -> String {
        self.style("white", s)
    }

    pub fn black_bright(&self, s: &str) -> String {
        self.style("blackBright", s)
    }
    pub fn gray(&self, s: &str) -> String {
        self.style("gray", s)
    }
    pub fn grey(&self, s: &str) -> String {
        self.style("grey", s)
    }
    pub fn red_bright(&self, s: &str) -> String {
        self.style("redBright", s)
    }
    pub fn green_bright(&self, s: &str) -> String {
        self.style("greenBright", s)
    }
    pub fn yellow_bright(&self, s: &str) -> String {
        self.style("yellowBright", s)
    }
    pub fn blue_bright(&self, s: &str) -> String {
        self.style("blueBright", s)
    }
    pub fn magenta_bright(&self, s: &str) -> String {
        self.style("magentaBright", s)
    }
    pub fn cyan_bright(&self, s: &str) -> String {
        self.style("cyanBright", s)
    }
    pub fn white_bright(&self, s: &str) -> String {
        self.style("whiteBright", s)
    }
}

/// `stringReplaceAll(string, substring, replacer)` from utilities.js.
pub fn string_replace_all(string: &str, substring: &str, replacer: &str) -> String {
    let Some(first) = string.find(substring) else {
        return string.to_string();
    };
    let mut end_index = 0usize;
    let mut index = first;
    let mut result = String::with_capacity(string.len());
    loop {
        result.push_str(&string[end_index..index]);
        result.push_str(substring);
        result.push_str(replacer);
        end_index = index + substring.len();
        match string[end_index..].find(substring) {
            Some(next) => index = end_index + next,
            None => break,
        }
    }
    result.push_str(&string[end_index..]);
    result
}

/// `stringEncaseCRLFWithFirstIndex(string, prefix, postfix, index)`.
pub fn string_encase_crlf_with_first_index(
    string: &str,
    prefix: &str,
    postfix: &str,
    first_index: usize,
) -> String {
    let bytes = string.as_bytes();
    let mut end_index = 0usize;
    let mut index = first_index;
    let mut result = String::with_capacity(string.len());
    loop {
        let got_cr = index > 0 && bytes.get(index - 1) == Some(&b'\r');
        let slice_end = if got_cr { index - 1 } else { index };
        result.push_str(&string[end_index..slice_end]);
        result.push_str(prefix);
        result.push_str(if got_cr { "\r\n" } else { "\n" });
        result.push_str(postfix);
        end_index = index + 1;
        match string[end_index..].find('\n') {
            Some(next) => index = end_index + next,
            None => break,
        }
    }
    result.push_str(&string[end_index..]);
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn level_zero_is_plain() {
        assert_eq!(Chalk::new(0).red("x"), "x");
        assert_eq!(Chalk::new(1).red("x"), "\u{1b}[31mx\u{1b}[39m");
    }

    #[test]
    fn chained_styles_open_outside_in_and_close_inside_out() {
        assert_eq!(
            Chalk::new(1).apply(&["blue", "dim"], "x"),
            "\u{1b}[34m\u{1b}[2mx\u{1b}[22m\u{1b}[39m"
        );
    }

    #[test]
    fn newlines_close_and_reopen() {
        assert_eq!(
            Chalk::new(1).red("a\nb"),
            "\u{1b}[31ma\u{1b}[39m\n\u{1b}[31mb\u{1b}[39m"
        );
    }
}
