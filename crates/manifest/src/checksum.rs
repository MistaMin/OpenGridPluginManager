//! SHA-256 values as they appear on GitHub and in release checksum files.

/// Normalises a 64-character hexadecimal digest, with or without a `sha256:` prefix.
pub fn normalise(digest: &str) -> Option<String> {
    let hex = digest.trim().strip_prefix("sha256:").unwrap_or(digest.trim());
    if is_sha256_hex(hex) {
        Some(hex.to_ascii_lowercase())
    } else {
        None
    }
}

/// The digest for `file` in a checksum listing. Accepts `<hex>  <name>`, `<hex> *<name>` and
/// `<name>` lines with a path prefix, and a one-line `.sha256` file that names no file.
pub fn from_listing(text: &str, file: &str) -> Option<String> {
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let (hash, name) = match line.split_once(char::is_whitespace) {
            Some((h, n)) => (h, n.trim().trim_start_matches('*')),
            None => (line, ""),
        };
        let name_matches = name.is_empty() || name.rsplit('/').next() == Some(file);
        if name_matches && is_sha256_hex(hash) {
            return Some(hash.to_ascii_lowercase());
        }
    }
    None
}

fn is_sha256_hex(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit())
}

#[cfg(test)]
mod tests {
    use super::*;

    const HASH: &str = "5b2aa1799251b0d5fdeebb32f3be285fda006650ec18094f24ff702c515d083f";

    #[test]
    fn normalises_github_digests() {
        assert_eq!(normalise(&format!("sha256:{HASH}")), Some(HASH.to_string()));
        assert_eq!(normalise(&HASH.to_uppercase()), Some(HASH.to_string()));
        assert_eq!(normalise("md5:abc"), None);
        assert_eq!(normalise("sha256:xyz"), None);
    }

    #[test]
    fn reads_sums_files_and_sidecars() {
        let sums = format!("{HASH}  Other.dmg\nabcdef{}  ./Tube.pkg\n", "0".repeat(58));
        assert_eq!(from_listing(&sums, "Other.dmg"), Some(HASH.to_string()));
        assert_eq!(from_listing(&sums, "Tube.pkg"), Some(format!("abcdef{}", "0".repeat(58))));
        assert_eq!(from_listing(&format!("{HASH} *Star.zip\n"), "Star.zip"), Some(HASH.to_string()));
        assert_eq!(from_listing(&format!("{HASH}\n"), "Any.zip"), Some(HASH.to_string()));
        assert_eq!(from_listing(&format!("{HASH}  Named.zip\n"), "Different.zip"), None);
        assert_eq!(from_listing("not a hash", "x"), None);
    }
}
