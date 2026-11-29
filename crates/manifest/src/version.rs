//! Version numbers as OpenGrid publishes them: `v1.6.13`, `1.1`, `1.2.3-beta.1`, or a release
//! title such as `Tube Channel 1.2.1 — Offline Bounce`.

use std::cmp::Ordering;
use std::fmt;

/// Up to four numeric parts and an optional pre-release tag. Missing parts count as zero, so
/// `1.2` equals `1.2.0`. A pre-release sorts before the release it leads up to.
#[derive(Clone, Debug)]
pub struct Version {
    parts: Vec<u64>,
    pre: Option<String>,
}

impl Version {
    /// Strict parse: an optional leading `v`, one to four dot-separated numbers, and an optional
    /// `-pre-release` suffix. Build metadata after `+` is ignored.
    pub fn parse(text: &str) -> Option<Version> {
        let s = text.trim();
        let s = s.strip_prefix('v').or_else(|| s.strip_prefix('V')).unwrap_or(s);
        let s = s.split('+').next()?;
        let (core, pre) = match s.split_once('-') {
            Some((core, pre)) => (core, Some(pre.to_string())),
            None => (s, None),
        };
        let mut parts = Vec::new();
        for part in core.split('.') {
            if part.is_empty() || !part.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            parts.push(part.parse().ok()?);
        }
        if parts.is_empty() || parts.len() > 4 {
            return None;
        }
        Some(Version { parts, pre: pre.filter(|p| !p.is_empty()) })
    }

    /// The first `number.number` run in free text, such as a release title.
    pub fn find_in(text: &str) -> Option<Version> {
        let bytes = text.as_bytes();
        let mut i = 0;
        while i < bytes.len() {
            let starts_token = bytes[i].is_ascii_digit() && (i == 0 || !bytes[i - 1].is_ascii_alphanumeric());
            if !starts_token {
                i += 1;
                continue;
            }
            let mut end = i;
            while end < bytes.len()
                && (bytes[end].is_ascii_digit() || (bytes[end] == b'.' && end + 1 < bytes.len() && bytes[end + 1].is_ascii_digit()))
            {
                end += 1;
            }
            let candidate = &text[i..end];
            if candidate.contains('.') {
                if let Some(v) = Version::parse(candidate) {
                    return Some(v);
                }
            }
            i = end.max(i + 1);
        }
        None
    }

    /// Builds a version from numeric parts, dropping trailing zeros beyond the third part, so
    /// `1.6.13.0` becomes `1.6.13`.
    pub fn from_parts(mut parts: Vec<u64>) -> Version {
        while parts.len() > 3 && parts.last() == Some(&0) {
            parts.pop();
        }
        Version { parts, pre: None }
    }

    /// The first three numeric parts, missing ones as zero. Used to compare with a system version.
    pub fn triple(&self) -> [u64; 3] {
        let p = |i: usize| self.parts.get(i).copied().unwrap_or(0);
        [p(0), p(1), p(2)]
    }

    /// True when the first number is at least `major`.
    pub fn major_at_least(&self, major: u64) -> bool {
        self.parts.first().copied().unwrap_or(0) >= major
    }
}

/// Pre-release tags compared by dot-separated identifier: numbers numerically, numbers before
/// words, and a shorter tag first when one is a prefix of the other (`beta.2` < `beta.10`).
fn cmp_pre(a: &str, b: &str) -> Ordering {
    let num = |s: &str| if !s.is_empty() && s.bytes().all(|c| c.is_ascii_digit()) { s.parse::<u64>().ok() } else { None };
    let (mut x, mut y) = (a.split('.'), b.split('.'));
    loop {
        let o = match (x.next(), y.next()) {
            (None, None) => return Ordering::Equal,
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(p), Some(q)) => match (num(p), num(q)) {
                (Some(m), Some(n)) => m.cmp(&n),
                (Some(_), None) => Ordering::Less,
                (None, Some(_)) => Ordering::Greater,
                (None, None) => p.cmp(q),
            },
        };
        if o != Ordering::Equal {
            return o;
        }
    }
}

impl Ord for Version {
    fn cmp(&self, other: &Self) -> Ordering {
        let n = self.parts.len().max(other.parts.len());
        for i in 0..n {
            let a = self.parts.get(i).copied().unwrap_or(0);
            let b = other.parts.get(i).copied().unwrap_or(0);
            match a.cmp(&b) {
                Ordering::Equal => continue,
                o => return o,
            }
        }
        match (&self.pre, &other.pre) {
            (None, None) => Ordering::Equal,
            (Some(_), None) => Ordering::Less,
            (None, Some(_)) => Ordering::Greater,
            (Some(a), Some(b)) => cmp_pre(a, b),
        }
    }
}

impl PartialOrd for Version {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl PartialEq for Version {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other) == Ordering::Equal
    }
}

impl Eq for Version {}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let parts: Vec<String> = self.parts.iter().map(|p| p.to_string()).collect();
        write!(f, "{}", parts.join("."))?;
        if let Some(pre) = &self.pre {
            write!(f, "-{}", pre)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(s: &str) -> Version {
        Version::parse(s).unwrap_or_else(|| panic!("{s} should parse"))
    }

    #[test]
    fn parses_tags_and_pads_with_zeros() {
        assert_eq!(v("v1.6.13").to_string(), "1.6.13");
        assert_eq!(v("1.1"), v("1.1.0"));
        assert_eq!(v("1.1.0.0"), v("1.1"));
        assert!(Version::parse("1.x").is_none());
        assert!(Version::parse("").is_none());
        assert!(Version::parse("1.2.3.4.5").is_none());
        assert!(Version::parse("1..2").is_none());
    }

    #[test]
    fn orders_numerically_not_as_text() {
        assert!(v("1.10.0") > v("1.9.9"));
        assert!(v("1.6.13") > v("1.6.8"));
        assert!(v("2.0") > v("1.99.99"));
    }

    #[test]
    fn prerelease_sorts_before_release() {
        assert!(v("1.2.0-beta.1") < v("1.2.0"));
        assert!(v("1.2.0-beta.2") > v("1.2.0-beta.1"));
        assert!(v("1.2.0-beta.10") > v("1.2.0-beta.2"));
        assert!(v("1.2.0-rc.1") > v("1.2.0-beta.10"));
        assert!(v("1.2.0-beta") < v("1.2.0-beta.1"));
        assert_eq!(v("1.2.0+build.7"), v("1.2.0"));
    }

    #[test]
    fn finds_version_inside_titles() {
        assert_eq!(Version::find_in("Tube Channel 1.2.1 — Offline Bounce"), Some(v("1.2.1")));
        assert_eq!(Version::find_in("HybridEQ 1.6.13"), Some(v("1.6.13")));
        assert_eq!(Version::find_in("Release 3 notes"), None);
        assert_eq!(Version::find_in("build2 of 1.0"), Some(v("1.0")));
    }

    #[test]
    fn from_parts_trims_fourth_zero() {
        assert_eq!(Version::from_parts(vec![1, 6, 13, 0]).to_string(), "1.6.13");
        assert_eq!(Version::from_parts(vec![2, 0, 0, 1]).to_string(), "2.0.0.1");
    }
}
