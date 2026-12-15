// escape.rs
// Windows/shell command-line argument escaping, adapted from:
// https://blogs.msdn.microsoft.com/twistylittlepassagesallalike/2011/04/23/everyone-quotes-command-line-arguments-the-wrong-way/

pub fn cmd(input: &str, double_escape: bool) -> String {
    if input.is_empty() {
        return "\"\"".to_string();
    }

    let needs_quotes = input
        .chars()
        .any(|c| matches!(c, ' ' | '\t' | '\n' | '\x0B' | '"'));

    let mut result = if !needs_quotes {
        input.to_string()
    } else {
        let chars: Vec<char> = input.chars().collect();
        let mut out = String::from("\"");
        let mut i = 0;
        while i <= chars.len() {
            let mut slash_count = 0;
            while i < chars.len() && chars[i] == '\\' {
                i += 1;
                slash_count += 1;
            }

            if i == chars.len() {
                out.push_str(&"\\".repeat(slash_count * 2));
                break;
            }

            if chars[i] == '"' {
                out.push_str(&"\\".repeat(slash_count * 2 + 1));
                out.push(chars[i]);
            } else {
                out.push_str(&"\\".repeat(slash_count));
                out.push(chars[i]);
            }
            i += 1;
        }
        out.push('"');
        out
    };

    result = escape_meta_chars(&result);
    if double_escape {
        result = escape_meta_chars(&result);
    }

    result
}

fn escape_meta_chars(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        if matches!(
            c,
            ' ' | '!' | '%' | '^' | '&' | '(' | ')' | '<' | '>' | '|' | '"'
        ) {
            out.push('^');
        }
        out.push(c);
    }
    out
}

pub fn sh(input: &str) -> String {
    if input.is_empty() {
        return "''".to_string();
    }

    let needs_quotes = input.chars().any(|c| {
        matches!(
            c,
            '\t' | '\n'
                | '\r'
                | ' '
                | '"'
                | '#'
                | '$'
                | '&'
                | '\''
                | '('
                | ')'
                | '*'
                | ';'
                | '<'
                | '>'
                | '?'
                | '\\'
                | '`'
                | '|'
                | '~'
        )
    });

    if !needs_quotes {
        return input.to_string();
    }

    let escaped = input.replace('\'', "'\\''");
    let wrapped = format!("'{}'", escaped);
    let cleaned = strip_leading_empty_quotes(&wrapped);
    cleaned.replace("\\'''", "\\'")
}

// JS regex: /^(?:'')+(?!$)/ — strips leading repeated '' pairs from the start,
// UNLESS doing so would consume the entire string (negative lookahead for end).
// Regex backtracking means: try the greedy max number of pairs first, and if
// that reaches the string's end, back off one pair at a time until it doesn't.
fn strip_leading_empty_quotes(s: &str) -> String {
    let chars: Vec<char> = s.chars().collect();
    let mut max_pairs = 0;
    let mut idx = 0;
    while idx + 1 < chars.len() && chars[idx] == '\'' && chars[idx + 1] == '\'' {
        idx += 2;
        max_pairs += 1;
    }

    for pairs in (1..=max_pairs).rev() {
        let consumed = pairs * 2;
        if consumed != chars.len() {
            return chars[consumed..].iter().collect();
        }
    }
    s.to_string()
}
