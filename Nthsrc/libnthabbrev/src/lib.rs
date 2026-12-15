//! Port of `abbrev/lib/index.js` from `abbrev@5.x`.
//!
//! JS signature is `abbrev(...args)` and accepts either a single array/string or
//! variadic strings. In Rust the variadic form has no callers in `lib/`, so the
//! port exposes the single-collection form as `abbrev` (an `&[&str]`) and keeps
//! the `String`-input form as `abbrev_strings`. The variadic JS form is
//! reachable from both by concatenating arguments; no caller in `lib/` uses it,
//! which is why it is not a separate function.
//!
//! Node's `Array.prototype.sort` with the comparator below is a stable
//! lexicographic (UTF-16 code unit) sort; Rust's `sort()` on `String` is a
//! stable byte-wise sort, which matches for the pure-ASCII command names this
//! is used with. Non-ASCII input would order differently and is flagged here.

use std::collections::BTreeMap;

/// Returns every unambiguous abbreviation of every name, plus every full name.
///
/// Mirrors `abbrev(list)`: the returned map maps an abbreviation to the name it
/// resolves to. The JS object is an insertion-ordered plain object; the port
/// uses `BTreeMap`, so iteration order is sorted rather than insertion order.
/// `cmd-list.js` only performs lookups on the result (`abbrevs[c]`), so the
/// order is not observable there.
pub fn abbrev<S: AsRef<str>>(names: &[S]) -> BTreeMap<String, String> {
    let mut list: Vec<Vec<char>> = names.iter().map(|n| n.as_ref().chars().collect()).collect();

    // sort them lexicographically, so that they're next to their nearest kin
    list.sort();

    let mut abbrevs = BTreeMap::new();
    let mut prev: Vec<char> = Vec::new();

    for ii in 0..list.len() {
        let current = &list[ii];
        let empty: Vec<char> = Vec::new();
        let next: &Vec<char> = list.get(ii + 1).unwrap_or(&empty);

        // `if (current === next) { continue }`
        if current == next {
            continue;
        }

        let mut next_matches = true;
        let mut prev_matches = true;
        let cl = current.len();
        let mut j = 0usize;

        while j < cl {
            let cur_char = current[j];
            next_matches = next_matches && next.get(j).copied() == Some(cur_char);
            prev_matches = prev_matches && prev.get(j).copied() == Some(cur_char);
            if !next_matches && !prev_matches {
                j += 1;
                break;
            }
            j += 1;
        }

        prev = current.clone();

        if j == cl {
            abbrevs.insert(current.iter().collect::<String>(), current.iter().collect());
            continue;
        }

        // `for (let a = current.slice(0, j); j <= cl; j++) { abbrevs[a] = current; a += current.charAt(j) }`
        let mut a: String = current[..j].iter().collect();
        while j <= cl {
            abbrevs.insert(a.clone(), current.iter().collect());
            // `charAt(j)` is "" when out of range, so nothing is appended at j == cl.
            if let Some(c) = current.get(j) {
                a.push(*c);
            }
            j += 1;
        }
    }

    abbrevs
}

/// JS takes an array of anything and stringifies non-strings with `String(x)`.
/// Callers with non-string names use this entry point.
pub fn abbrev_strings<T: ToString>(names: &[T]) -> BTreeMap<String, String> {
    let owned: Vec<String> = names.iter().map(|n| n.to_string()).collect();
    abbrev(&owned)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn single_names_are_their_own_abbrev() {
        let a = abbrev(&["install"]);
        assert_eq!(a.get("install").map(String::as_str), Some("install"));
    }

    #[test]
    fn shared_prefixes_are_dropped() {
        let a = abbrev(&["install", "install-test"]);
        // "install" is a full name, so it resolves to itself. There is no
        // shorter key for this pair: the shared prefix is an exact name, and
        // `i` is ambiguous (verified against abbrev@5 with Node).
        assert_eq!(a.get("install").map(String::as_str), Some("install"));
        assert_eq!(a.get("i"), None);
        assert_eq!(a.get("install-t").map(String::as_str), Some("install-test"));
    }
}
