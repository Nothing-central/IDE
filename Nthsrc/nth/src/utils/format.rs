//! Port of `lib/utils/format.js`.
//!
//! All logging goes through here, both to the console and to log files.
//!
//! JS shape: `formatWithOptions(options, ...args)` where `args` are arbitrary
//! values handed to `node:util`'s formatter. Rust has no variadic `any`, so the
//! port takes `&[String]`: every call site in `lib/` either passes strings or
//! stringifies its arguments first. FLAG: `node:util`'s object/inspect
//! formatting (`%o`/`%O` of non-strings, extra arguments that are objects) is
//! therefore reduced to the string form.
//!
//! The `@npmcli/redact` dependency is the real port in `libnthredact`.

/// `HAS_C01 = /[\x00-\x08\x0c\x0e-\x1f\x7f-\x9f]/`
fn has_c01(c: char) -> bool {
    matches!(c as u32, 0x00..=0x08 | 0x0c | 0x0e..=0x1f | 0x7f..=0x9f)
}

/// `ALLOWED_SGR = /^\[[0-9;]{0,8}m/`
fn allowed_sgr(chars: &[char]) -> bool {
    // `^\[` then `[0-9;]{0,8}` then `m`
    if chars.first() != Some(&'[') {
        return false;
    }
    let mut i = 1usize;
    let mut count = 0usize;
    while i < chars.len() && count <= 8 {
        if chars[i] == 'm' {
            return true;
        }
        if !(chars[i].is_ascii_digit() || chars[i] == ';') {
            return false;
        }
        i += 1;
        count += 1;
    }
    false
}

/// `'[38;5;255m'.length`
const SGR_MAX_LEN: usize = 10;

/// `STRIP_C01(str)` — strips ANSI C0 and C1 control characters, except SGR up
/// to 8-bit notation.
///
/// JS walks UTF-16 code units; this walks Unicode scalar values. For ASCII
/// control characters (all this ever sees) the two agree; for astral-plane
/// characters JS would visit two surrogate halves, neither in the C0/C1 range,
/// so the output is the same.
pub fn strip_c01(s: &str) -> String {
    if !s.chars().any(has_c01) {
        return s.to_string();
    }

    let chars: Vec<char> = s.chars().collect();
    let mut result = String::with_capacity(s.len());
    for (i, ch) in chars.iter().copied().enumerate() {
        let code = ch as u32;
        if !has_c01(ch) {
            // Most characters are in this set so continue early if we can
            result.push(ch);
        } else if code == 27
            && i + 1 < chars.len()
            && allowed_sgr(&chars[i + 1..(i + 1 + SGR_MAX_LEN).min(chars.len())])
        {
            // \x1b with allowed SGR
            result.push('\x1b');
        } else if code <= 31 {
            // escape all other C0 control characters besides \x7f
            result.push('^');
            result.push(char::from_u32(code + 64).unwrap_or('?'));
        } else {
            // has_c01 ensures this is now a C1 control character or \x7f
            result.push('^');
            result.push(char::from_u32(code - 64).unwrap_or('?'));
        }
    }
    result
}

/// The options object from `formatWithOptions({ prefix, eol, redact, ...options }, ...args)`.
///
/// The `...options` rest is `node:util`'s `formatWithOptions` options
/// (`colors`, `depth`, ...). They only affect inspection of non-string values,
/// which this port does not perform; they are accepted as `util_options` and
/// otherwise ignored, flagged.
pub struct FormatOptions {
    /// `prefix: prefixes = []`
    pub prefix: Vec<Option<String>>,
    /// `eol = '\n'`
    pub eol: String,
    /// `redact = true`
    pub redact: bool,
    /// the `...options` rest, kept so the caller's shape survives.
    pub util_options: Vec<(String, String)>,
}

impl Default for FormatOptions {
    fn default() -> Self {
        FormatOptions {
            prefix: Vec::new(),
            eol: "\n".to_string(),
            redact: true,
            util_options: Vec::new(),
        }
    }
}

/// `node:util`'s `formatWithOptions` reduced to string arguments.
fn base_format_with_options(args: &[String]) -> String {
    if args.is_empty() {
        return String::new();
    }
    let first = &args[0];
    let mut out = String::with_capacity(first.len());
    let mut arg_index = 1usize;
    let bytes: Vec<char> = first.chars().collect();
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == '%' && i + 1 < bytes.len() {
            let spec = bytes[i + 1];
            let consumed = match spec {
                '%' => {
                    out.push('%');
                    i += 2;
                    continue;
                }
                'c' => {
                    // %c consumes an argument and prints nothing
                    if arg_index < args.len() {
                        arg_index += 1;
                    }
                    i += 2;
                    continue;
                }
                's' | 'd' | 'i' | 'f' | 'j' | 'o' | 'O' if arg_index < args.len() => {
                    let value = &args[arg_index];
                    arg_index += 1;
                    match spec {
                        's' => out.push_str(value),
                        'd' | 'i' => out.push_str(value),
                        'f' => out.push_str(value),
                        // JSON.stringify(string)
                        'j' => out.push_str(&json_string(value)),
                        // %o / %O inspect objects; for a string that is the
                        // quoted form, which is what util.inspect prints.
                        _ => out.push_str(&format!("'{}'", value.replace('\'', "\\'"))),
                    }
                    i += 2;
                    continue;
                }
                _ => (),
            };
            let _ = consumed;
        }
        out.push(bytes[i]);
        i += 1;
    }

    // Extra arguments are appended space-separated, as util.format does.
    for extra in args.iter().skip(arg_index) {
        out.push(' ');
        out.push_str(extra);
    }
    out
}

/// `JSON.stringify(value)` for a string.
fn json_string(value: &str) -> String {
    let mut out = String::with_capacity(value.len() + 2);
    out.push('"');
    for ch in value.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{08}' => out.push_str("\\b"),
            '\u{0c}' => out.push_str("\\f"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// `formatWithOptions({ prefix, eol, redact, ...options }, ...args)`
pub fn format_with_options(options: &FormatOptions, args: &[String]) -> String {
    let prefix = options
        .prefix
        .iter()
        .flatten()
        .cloned()
        .collect::<Vec<String>>()
        .join(" ");

    let mut formatted = strip_c01(&base_format_with_options(args));
    if options.redact {
        formatted = libnthredact::redact_log(&formatted);
    }

    // Splitting could be changed to only `\n` once we are sure we only emit unix
    // newlines. The eol param puts the correct newlines in place for the
    // returned string.
    let lines: Vec<&str> = formatted.split('\n').map(strip_cr).collect();
    let mut acc = String::new();
    for line in lines {
        acc.push_str(&prefix);
        if !prefix.is_empty() && !line.is_empty() {
            acc.push(' ');
        }
        acc.push_str(line);
        acc.push_str(&options.eol);
    }
    acc
}

/// `/\r?\n/` — drop a single trailing carriage return per line.
fn strip_cr(line: &str) -> &str {
    line.strip_suffix('\r').unwrap_or(line)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn opts() -> FormatOptions {
        FormatOptions::default()
    }

    #[test]
    fn prefixes_every_line() {
        let options = FormatOptions {
            prefix: vec![Some("verbose".into()), Some("cli".into())],
            ..opts()
        };
        assert_eq!(
            format_with_options(&options, &["one\ntwo".to_string()]),
            "verbose cli one\nverbose cli two\n"
        );
    }

    #[test]
    fn strips_control_characters_but_keeps_sgr() {
        assert_eq!(strip_c01("a\u{1}b"), "a^Ab");
        assert_eq!(strip_c01("\u{1b}[38;5;255mred"), "\u{1b}[38;5;255mred");
        assert_eq!(strip_c01("a\tb\nc"), "a\tb\nc");
    }

    #[test]
    fn redacts_by_default() {
        let value = format!("npm_{}", "a".repeat(36));
        assert_eq!(format_with_options(&opts(), &[value]), "npm_***\n");
    }
}
