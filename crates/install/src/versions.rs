//! Each harness's version record (`docs/harnesses.md`, Reference versions):
//! the oldest release it accepts and the release its tests are taken at,
//! read the same way for every harness, and how release versions compare.
//! The records are compiled in; nothing is written to the shared folder.

use crate::api::Harness;

/// A harness's Minimum Version and Tested Version.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Versions {
    pub minimum: &'static str,
    pub tested: &'static str,
}

/// The version record of each harness.
pub const fn versions(harness: Harness) -> Versions {
    match harness {
        Harness::Codex => Versions { minimum: "0.174.0", tested: "0.174.0" },
        Harness::ClaudeCode => Versions { minimum: "2.1.337", tested: "2.1.337" },
        Harness::Antigravity => Versions { minimum: "1.5.22", tested: "1.5.22" },
    }
}

/// The harness's minimum, when `version` is below it.
pub(crate) fn below_minimum(harness: Harness, version: &str) -> Option<&'static str> {
    let minimum = versions(harness).minimum;
    older(version, minimum).then_some(minimum)
}

/// The refusal of a release below the harness's minimum.
pub(crate) fn too_old(harness: Harness, version: &str, minimum: &str) -> String {
    format!("{} {version} is older than {minimum}.", harness.name())
}

/// The first `major.minor.patch` in a version probe's output (`codex-cli 0.171.0`, `2.1.332 (Claude Code)`).
pub(crate) fn parse_version(output: &str) -> Option<String> {
    let bytes = output.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        let starts = bytes[i].is_ascii_digit() && (i == 0 || !bytes[i - 1].is_ascii_alphanumeric() || bytes[i - 1] == b'v');
        if starts {
            let end = bytes[i..].iter().position(|b| !(b.is_ascii_digit() || *b == b'.')).map_or(bytes.len(), |n| i + n);
            let text = output[i..end].trim_end_matches('.');
            if numbers(text).is_some() {
                return Some(text.to_string());
            }
            i = end;
        } else {
            i += 1;
        }
    }
    None
}

/// `major.minor.patch`, each ASCII digits only with no leading zero (`0` itself is one).
pub(crate) fn numbers(version: &str) -> Option<(u64, u64, u64)> {
    let number = |p: &str| {
        let plain = !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()) && (p == "0" || !p.starts_with('0'));
        plain.then(|| p.parse::<u64>().ok()).flatten()
    };
    let mut parts = version.split('.').map(number);
    let (major, minor, patch) = (parts.next()??, parts.next()??, parts.next()??);
    parts.next().is_none().then_some((major, minor, patch))
}

/// `version` is below `minimum`.
pub(crate) fn older(version: &str, minimum: &str) -> bool {
    match (numbers(version), numbers(minimum)) {
        (Some(v), Some(m)) => v < m,
        _ => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Each Tested Version is the supplier version the Interface Register
    /// names as its `DefinedBy` (`IF-09` `codex-0.174.0`, `IF-11`
    /// `agy-1.5.22`, `IF-12` `claude-code-2.1.337`), and no harness accepts a
    /// release older than the one it is tested at.
    #[test]
    fn every_harness_has_one_record_at_its_registered_version() {
        let register = [(Harness::Codex, "0.174.0"), (Harness::Antigravity, "1.5.22"), (Harness::ClaudeCode, "2.1.337")];
        for (harness, defined_by) in register {
            let record = versions(harness);
            assert_eq!(record.tested, defined_by, "{harness:?}");
            assert!(!older(record.tested, record.minimum), "{harness:?}");
            assert_eq!(below_minimum(harness, record.minimum), None);
        }
    }

    #[test]
    fn a_release_below_the_minimum_is_refused_the_same_way_on_every_harness() {
        assert_eq!(below_minimum(Harness::Codex, "0.173.9"), Some("0.174.0"));
        assert_eq!(below_minimum(Harness::ClaudeCode, "2.1.336"), Some("2.1.337"));
        assert_eq!(below_minimum(Harness::Antigravity, "1.5.21"), Some("1.5.22"));
        assert_eq!(below_minimum(Harness::Antigravity, "1.6.0"), None);
        assert_eq!(below_minimum(Harness::ClaudeCode, "garbage"), Some("2.1.337"), "a version that cannot be compared is not enough");
        assert_eq!(too_old(Harness::ClaudeCode, "2.1.336", "2.1.337"), "Claude Code 2.1.336 is older than 2.1.337.");
    }
}
