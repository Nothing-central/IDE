#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Options {
    pub loose: bool,
    pub include_prerelease: bool,
    pub rtl: bool,
}

impl From<bool> for Options {
    fn from(loose: bool) -> Self {
        Self {
            loose,
            ..Self::default()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn boolean_is_loose_shorthand() {
        assert_eq!(
            Options::from(true),
            Options {
                loose: true,
                ..Options::default()
            }
        );
        assert_eq!(Options::from(false), Options::default());
    }
}
