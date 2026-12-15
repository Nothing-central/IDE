pub mod classes;
pub mod functions;
pub mod internal;
pub mod ranges;

pub use classes::comparator::Comparator;
pub use classes::range::Range;
pub use classes::semver::{Identifier, IdentifierBase, SemVer, SemverError};
pub use functions::clean::clean;
pub use functions::cmp::cmp;
pub use functions::coerce::{coerce, coerce_number};
pub use functions::compare::compare;
pub use functions::compare_build::compare_build;
pub use functions::compare_loose::compare_loose;
pub use functions::diff::diff;
pub use functions::eq::eq;
pub use functions::gt::gt;
pub use functions::gte::gte;
pub use functions::inc::{inc, inc_result};
pub use functions::lt::lt;
pub use functions::lte::lte;
pub use functions::major::major;
pub use functions::minor::minor;
pub use functions::neq::neq;
pub use functions::parse::{parse, parse_throw};
pub use functions::patch::patch;
pub use functions::prerelease::prerelease;
pub use functions::rcompare::rcompare;
pub use functions::rsort::rsort;
pub use functions::satisfies::satisfies;
pub use functions::sort::sort;
pub use functions::truncate::truncate;
pub use functions::valid::valid;
pub use internal::constants::{
    MAX_LENGTH, MAX_SAFE_BUILD_LENGTH, MAX_SAFE_COMPONENT_LENGTH, MAX_SAFE_INTEGER, RELEASE_TYPES,
    SEMVER_SPEC_VERSION,
};
pub use internal::identifiers::{compare_identifiers, rcompare_identifiers};
pub use internal::parse_options::Options;
pub use ranges::gtr::gtr;
pub use ranges::intersects::intersects;
pub use ranges::ltr::ltr;
pub use ranges::max_satisfying::max_satisfying;
pub use ranges::min_satisfying::min_satisfying;
pub use ranges::min_version::min_version;
pub use ranges::outside::outside;
pub use ranges::simplify::simplify;
pub use ranges::simplify::simplify as simplify_range;
pub use ranges::subset::subset;
pub use ranges::to_comparators::to_comparators;
pub use ranges::valid::valid_range;

// FLAG: JS exposes compiled RegExp arrays here; this is an ordered source list.
pub fn re() -> Vec<String> {
    internal::re::source_list()
}

pub fn src() -> Vec<String> {
    internal::re::source_list()
}

pub fn safe_re() -> Vec<String> {
    internal::re::safe_source_list()
}

pub fn tokens() -> std::collections::BTreeMap<&'static str, usize> {
    internal::re::tokens()
}

#[cfg(test)]
mod tests {
    #[test]
    fn downstream_surface_is_available_at_crate_root() {
        assert_eq!(super::valid("1.2.3", false).as_deref(), Some("1.2.3"));
        assert!(super::satisfies("1.5.0", "^1.0.0", false));
        assert_eq!(super::SEMVER_SPEC_VERSION, "2.0.0");
    }
}
