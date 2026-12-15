// FLAG: This character scanner preserves common replacement boundaries but
// is not the upstream bounded digit-run scanner.
pub fn trim_comparator_whitespace(input: &str) -> String {
    let chars: Vec<char> = input.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < chars.len() {
        if matches!(chars[i], '>' | '<' | '=') {
            out.push(chars[i]);
            i += 1;
            if chars.get(i) == Some(&'=') && matches!(chars[i - 1], '>' | '<') {
                out.push('=');
                i += 1;
            }
            while chars
                .get(i)
                .is_some_and(|c| crate::internal::constants::is_ecmascript_whitespace(*c))
            {
                i += 1;
            }
            continue;
        }
        out.push(chars[i]);
        i += 1;
    }
    out
}

#[cfg(test)]
mod tests {
    #[test]
    fn removes_whitespace_after_comparator_operators() {
        assert_eq!(
            super::trim_comparator_whitespace(">  1.2.3 <= 2.0.0"),
            ">1.2.3 <=2.0.0"
        );
    }
}
