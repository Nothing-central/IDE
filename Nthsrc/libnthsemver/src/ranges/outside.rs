use crate::classes::comparator::Comparator;
use crate::classes::range::Range;
use crate::classes::semver::{SemVer, SemverError};
use crate::functions::satisfies::satisfies;
use crate::internal::parse_options::Options;

// FLAG: This direct endpoint comparison simplifies upstream's flipped-comparator
// checks; unusual prerelease boundaries may classify differently.
pub fn outside(
    version: &str,
    range: &str,
    hilo: &str,
    options: impl Into<Options>,
) -> Result<bool, SemverError> {
    let options = options.into();
    let version = SemVer::new(version, options)?;
    let range = Range::new(range, options)?;
    if hilo != ">" && hilo != "<" {
        return Err(SemverError(
            "Must provide a hilo val of \"<\" or \">\"".into(),
        ));
    }
    if satisfies(&version.version, &range.raw, options) {
        return Ok(false);
    }
    let gtr = hilo == ">";
    for set in &range.set {
        let mut comps = Vec::new();
        for c in set {
            if c.semver.is_none() {
                comps.push(Comparator::new(">=0.0.0", options)?);
            } else {
                comps.push(c.clone());
            }
        }
        let mut high = comps
            .first()
            .cloned()
            .ok_or_else(|| SemverError("Invalid comparator".into()))?;
        let mut low = high.clone();
        for comp in comps.iter().skip(1) {
            let cv = comp.semver.as_ref().expect("non-any comparator");
            let hv = high.semver.as_ref().expect("non-any comparator");
            let lv = low.semver.as_ref().expect("non-any comparator");
            if if gtr {
                cv.compare(hv) > 0
            } else {
                cv.compare(hv) < 0
            } {
                high = comp.clone();
            } else if if gtr {
                cv.compare(lv) < 0
            } else {
                cv.compare(lv) > 0
            } {
                low = comp.clone();
            }
        }
        let edge_op = if gtr { ">" } else { "<" };
        let inclusive_edge = if gtr { ">=" } else { "<=" };
        if high.operator == edge_op || high.operator == inclusive_edge {
            return Ok(false);
        }
        let lv = low.semver.as_ref().expect("normalized comparator");
        let relation = version.compare(lv);
        if (!low.operator.is_empty() && low.operator != edge_op && low.operator != inclusive_edge)
            || (gtr && relation <= 0)
            || (!gtr && relation >= 0)
        {
            return Ok(false);
        }
    }
    Ok(true)
}

#[cfg(test)]
mod tests {
    #[test]
    fn classifies_versions_outside_ranges() {
        assert!(super::outside("3.0.0", "^1.0.0", ">", false).unwrap());
        assert!(!super::outside("1.5.0", "^1.0.0", ">", false).unwrap());
    }
}
