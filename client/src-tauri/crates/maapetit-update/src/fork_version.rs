/// The revision is independent of SemVer prerelease ordering.
pub fn key(raw: &str) -> Option<(semver::Version, u32)> {
    let raw = raw.strip_prefix('v').unwrap_or(raw);
    let (base, revision) = match raw.rsplit_once("-r") {
        Some((base, n)) if !n.starts_with("c.") => {
            let r = n.parse::<u32>().ok()?;
            if n != r.to_string() {
                return None;
            }
            (base, r)
        }
        _ => (raw, 0),
    };
    let mut version = semver::Version::parse(base).ok()?;
    if !version.build.is_empty() {
        return None;
    }
    let pre = version.pre.as_str();
    if let Some(beta) = pre.strip_prefix("beta") {
        let beta = beta.strip_prefix('.').unwrap_or(beta);
        let (number, stage) = match beta.split_once("-a") {
            Some((n, a)) if numeric(a) => (n, format!("0.{a}")),
            None => (beta, "1".to_owned()),
            _ => return None,
        };
        if !numeric(number) {
            return None;
        }
        version.pre = semver::Prerelease::new(&format!("beta.{number}.{stage}")).ok()?;
    } else if !pre.is_empty() && !pre.strip_prefix("rc.").is_some_and(numeric) {
        return None;
    }
    Some((version, revision))
}

fn numeric(n: &str) -> bool {
    !n.is_empty() && (n == "0" || !n.starts_with('0')) && n.bytes().all(|b| b.is_ascii_digit())
}

/// The installed version may be an alpha or RC. Only stable and beta targets are offered.
pub fn newer(next: &str, current: &str) -> bool {
    if next.contains("-a") || next.contains("-rc.") {
        return false;
    }
    matches!((key(next), key(current)), (Some(a), Some(b)) if a > b)
}

#[test]
fn revision_ordering() {
    assert!(newer("1.0.0-beta1", "1.0.0-beta1-a10"));
    assert!(key("1.0.0-beta10-a1") > key("1.0.0-beta9"));
    assert!(!newer("1.0.0-beta10-a1", "1.0.0-beta9"));
    assert!(!newer("1.0.0-beta10-a1-r2", "1.0.0-beta9"));
    assert!(!newer("1.0.0-rc.1", "1.0.0-beta9"));
    assert_eq!(key("1.0.0-beta.1"), key("1.0.0-beta1"));
    assert!(newer("v1.0.0-beta.5-r10", "1.0.0-beta.5-r9"));
    assert!(newer("1.0.0-r0", "1.0.0-rc.1-r99"));
    assert_eq!(key("1.0.0"), key("1.0.0-r0"));
    assert!(!newer("1.0.0-r01", "1.0.0"));
}
