pub use super::comparator::Comparator;
pub use super::range::Range;
pub use super::semver::SemVer;

#[cfg(test)]
mod tests {
    #[test]
    fn exports_the_three_semver_classes() {
        let _ = std::any::type_name::<super::SemVer>();
        let _ = std::any::type_name::<super::Range>();
        let _ = std::any::type_name::<super::Comparator>();
    }
}
