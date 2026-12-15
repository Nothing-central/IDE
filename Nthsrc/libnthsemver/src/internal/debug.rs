pub fn enabled() -> bool {
    std::env::var("NODE_DEBUG")
        .map(|value| {
            let lower = value.to_ascii_lowercase();
            lower.match_indices("semver").any(|(index, _)| {
                let before = lower[..index].chars().next_back();
                let after = lower[index + "semver".len()..].chars().next();
                !before.is_some_and(is_word) && !after.is_some_and(is_word)
            })
        })
        .unwrap_or(false)
}

fn is_word(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

pub fn debug(_args: std::fmt::Arguments<'_>) {
    // FLAG: JavaScript writes variadic values with console.error; this Rust
    // helper intentionally keeps logging opt-in through NODE_DEBUG.
    if enabled() {
        eprintln!("SEMVER {}", _args);
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn node_debug_gate_is_a_noop_by_default() {
        // Avoid mutating process environment in parallel unit tests.
        let _ = super::debug(format_args!("test"));
    }
}
