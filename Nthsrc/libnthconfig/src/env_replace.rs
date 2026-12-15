//! Port of `lib/env-replace.js`.
//!
//! The JS regex is `/(?<!\\)(\\*)\$\{([^${}?]+)(\?)?\}/g`. Rust's `regex`
//! crate has no lookbehind, so the same match is found with a hand-written
//! scanner. The scanner is equivalent because the capture is a *maximal* run of
//! backslashes immediately before `${`: the lookbehind can never fail for a
//! greedy run that starts the match, and `${` without a preceding backslash has
//! an empty capture. Every other rule (name character class, optional `?`,
//! escape-halving) is unchanged.

/// `envReplace(f, env)`
pub fn env_replace(value: &str, env: &impl Fn(&str) -> Option<String>) -> String {
    let bytes = value.as_bytes();
    let mut output = String::with_capacity(value.len());
    let mut i = 0usize;

    while i < bytes.len() {
        if bytes[i] != b'$' || i + 1 >= bytes.len() || bytes[i + 1] != b'{' {
            let ch = value[i..].chars().next().unwrap();
            output.push(ch);
            i += ch.len_utf8();
            continue;
        }

        // Count the maximal run of backslashes immediately before `$`.
        let mut esc = 0usize;
        while esc < i && bytes[i - 1 - esc] == b'\\' {
            esc += 1;
        }
        // Those backslashes were already copied to the output as ordinary
        // characters. The JS regex captures them as part of the match, so take
        // them back out before applying the escape rule.
        output.truncate(output.len() - esc);
        // The lookbehind `(?<!\\)` is satisfied because the run is maximal: if
        // there were another backslash it would be part of the run.
        let name_start = i + 2;
        let mut j = name_start;
        while j < bytes.len() && !matches!(bytes[j], b'$' | b'{' | b'}' | b'?') {
            j += 1;
        }
        if j == name_start {
            // `([^${}?]+)` requires at least one character.
            output.push('$');
            i += 1;
            continue;
        }
        let name = &value[name_start..j];
        let mut modifier = false;
        let mut end = j;
        if end < bytes.len() && bytes[end] == b'?' {
            modifier = true;
            end += 1;
        }
        if end >= bytes.len() || bytes[end] != b'}' {
            // Not a match; emit the `$` and continue scanning after it so the
            // rest of the input is still considered (the JS regex would try
            // later positions too).
            output.push('$');
            i += 1;
            continue;
        }

        let fallback = if modifier {
            String::new()
        } else {
            format!("${{{name}}}")
        };
        let replacement = env(name).unwrap_or(fallback);

        let backslashes = &value[i - esc..i];
        if esc % 2 == 1 {
            // `orig.slice((esc.length + 1) / 2)` — drop the escaped backslash
            // and keep `${name}` verbatim.
            output.push_str(&backslashes[(esc + 1) / 2..]);
            output.push_str(&value[i..end + 1]);
        } else {
            // `esc.slice(esc.length / 2) + val`
            output.push_str(&backslashes[esc / 2..]);
            output.push_str(&replacement);
        }
        i = end + 1;
    }

    output
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env(name: &str) -> Option<String> {
        match name {
            "FOO" => Some("bar".to_string()),
            "EMPTY" => Some(String::new()),
            _ => None,
        }
    }

    #[test]
    fn replaces_defined_and_keeps_undefined() {
        assert_eq!(env_replace("a${FOO}b", &env), "abarb".to_string());
        assert_eq!(env_replace("${MISSING}", &env), "${MISSING}");
        assert_eq!(env_replace("${MISSING?}", &env), "");
    }

    #[test]
    fn escapes_halve_backslashes() {
        assert_eq!(env_replace(r"\${FOO}", &env), "${FOO}");
        assert_eq!(env_replace(r"\\${FOO}", &env), "\\bar");
        assert_eq!(env_replace(r"\\\${FOO}", &env), r"\${FOO}");
    }
}
