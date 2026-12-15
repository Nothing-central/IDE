use libnthsemver::{clean, coerce, inc, rcompare, satisfies, valid, IdentifierBase, Options};
use std::process;

// FLAG: Node process/console exit and warning behavior is not byte-for-byte represented.
const HELP: &str = "SemVer 7.8.6\n\nA Rust implementation of the https://semver.org/ specification\n\nUsage: semver [options] <version> [<version> [...]]\nPrints valid versions sorted by SemVer precedence\n\n-r --range <range>\n-i --increment [<level>]\n--preid <identifier>\n-l --loose\n-p --include-prerelease\n-c --coerce\n--rtl / --ltr\n-n <base>\n";

fn main() {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() {
        println!("{HELP}");
        return;
    }
    let mut versions = Vec::new();
    let mut ranges = Vec::new();
    let mut loose = false;
    let mut include_prerelease = false;
    let mut do_coerce = false;
    let mut rtl = false;
    let mut reverse = false;
    let mut increment: Option<String> = None;
    let mut preid = None;
    let mut identifier_base: Option<IdentifierBase> = None;
    while !args.is_empty() {
        let mut arg = args.remove(0);
        if let Some((flag, value)) = arg
            .split_once('=')
            .map(|(flag, value)| (flag.to_owned(), value.to_owned()))
        {
            arg = flag;
            args.insert(0, value);
        }
        match arg.as_str() {
            "-rv" | "-rev" | "--rev" | "--reverse" => reverse = true,
            "-l" | "--loose" => loose = true,
            "-p" | "--include-prerelease" => include_prerelease = true,
            "-v" | "--version" => {
                if let Some(v) = args.first().cloned() {
                    versions.push(v);
                    args.remove(0);
                }
            }
            "-r" | "--range" => {
                if let Some(r) = args.first().cloned() {
                    ranges.push(r);
                    args.remove(0);
                }
            }
            "-c" | "--coerce" => do_coerce = true,
            "--rtl" => rtl = true,
            "--ltr" => rtl = false,
            "--preid" => preid = args.first().cloned().map(|_| args.remove(0)),
            "-n" => {
                if let Some(base) = args.first().cloned() {
                    args.remove(0);
                    identifier_base = Some(IdentifierBase::from_cli_value(&base));
                }
            }
            "-i" | "--inc" | "--increment" => {
                let val = args.first().cloned();
                if val.as_deref().is_some_and(|v| {
                    [
                        "major",
                        "premajor",
                        "minor",
                        "preminor",
                        "patch",
                        "prepatch",
                        "prerelease",
                        "release",
                    ]
                    .contains(&v)
                }) {
                    increment = Some(args.remove(0));
                } else {
                    increment = Some("patch".into());
                }
            }
            "-h" | "--help" | "-?" => {
                println!("{HELP}");
                return;
            }
            _ => versions.push(arg),
        }
    }
    let options = Options {
        loose,
        include_prerelease,
        rtl,
    };
    if do_coerce {
        versions = versions
            .into_iter()
            .map(|v| coerce(&v, options).map(|p| p.version).unwrap_or(v))
            .collect();
    }
    versions.retain(|v| valid(v, options).is_some());
    if versions.is_empty() || (increment.is_some() && (versions.len() != 1 || !ranges.is_empty())) {
        process::exit(1);
    }
    for range in ranges {
        versions.retain(|v| satisfies(v, &range, options));
    }
    if versions.is_empty() {
        process::exit(1);
    }
    versions.sort_by(|a, b| {
        let order = if reverse {
            rcompare(a, b, options)
        } else {
            libnthsemver::compare(a, b, options)
        };
        order.unwrap_or(0).cmp(&0)
    });
    for version in versions {
        let output = clean(&version, options).unwrap_or(version);
        println!(
            "{}",
            increment
                .as_ref()
                .and_then(|i| inc(&output, i, options, preid.as_deref(), identifier_base))
                .unwrap_or(output)
        );
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn cli_help_tracks_the_pinned_upstream_version() {
        assert!(super::HELP.starts_with("SemVer 7.8.6"));
    }
}
