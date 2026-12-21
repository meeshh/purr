//! Reads GitHub's "latest release" JSON.

use serde::Deserialize;

use crate::whats_new;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Release {
    pub version: String,
}

#[derive(Deserialize)]
struct Raw {
    tag_name: String,
    #[serde(default)]
    assets: Vec<Asset>,
}

#[derive(Deserialize)]
struct Asset {
    name: String,
}

/// How this platform's build ends its name among a release's files.
pub fn build_suffix() -> String {
    if cfg!(target_os = "macos") { "-macos-universal.zip".to_string() } else { format!("-linux-{}.tar.gz", std::env::consts::ARCH) }
}

/// The release described by `json`, if it is newer than `current` and its build for this platform (a file
/// ending in `suffix`) is attached. A release is published before its builds are uploaded, and offering it
/// then sends Homebrew looking for a cask that isn't there yet.
pub fn parse(json: &str, current: &str, suffix: &str) -> Result<Option<Release>, String> {
    let raw: Raw = serde_json::from_str(json).map_err(|e| format!("bad release JSON: {e}"))?;
    let version = raw.tag_name.strip_prefix('v').unwrap_or(&raw.tag_name).to_string();
    let (Some(latest), Some(now)) = (whats_new::parse(&version), whats_new::parse(current)) else {
        return Err(format!("unreadable version {:?}", raw.tag_name));
    };
    let built = raw.assets.iter().any(|a| a.name.ends_with(suffix));
    Ok((latest > now && built).then_some(Release { version }))
}

#[cfg(test)]
mod tests {
    use super::*;

    const MAC: &str = "-macos-universal.zip";

    fn json(tag: &str) -> String {
        let v = tag.trim_start_matches('v');
        format!(
            r#"{{"tag_name":"{tag}","assets":[{{"name":"purr-{v}-macos-universal.zip"}},{{"name":"purr-{v}-macos-universal.zip.sha256"}}]}}"#
        )
    }

    #[test]
    fn newer_release() {
        let r = parse(&json("v0.2.0"), "0.1.9", MAC).unwrap().unwrap();
        assert_eq!(r.version, "0.2.0");
    }

    #[test]
    fn same_or_older_is_none() {
        assert_eq!(parse(&json("v0.1.9"), "0.1.9", MAC), Ok(None));
        assert_eq!(parse(&json("v0.1.8"), "0.1.9", MAC), Ok(None));
    }

    #[test]
    fn newer_without_this_platforms_build_is_none() {
        assert_eq!(parse(r#"{"tag_name":"v0.2.0","assets":[]}"#, "0.1.9", MAC), Ok(None));
        assert_eq!(parse(r#"{"tag_name":"v0.2.0"}"#, "0.1.9", MAC), Ok(None));
        assert_eq!(parse(&json("v0.2.0"), "0.1.9", "-linux-x86_64.tar.gz"), Ok(None));
        // The checksum alone isn't the build.
        let sum_only = r#"{"tag_name":"v0.2.0","assets":[{"name":"purr-0.2.0-macos-universal.zip.sha256"}]}"#;
        assert_eq!(parse(sum_only, "0.1.9", MAC), Ok(None));
    }

    #[test]
    fn build_suffix_names_this_platform() {
        let suffix = build_suffix();
        if cfg!(target_os = "macos") {
            assert_eq!(suffix, MAC);
        } else {
            assert!(suffix == "-linux-x86_64.tar.gz" || suffix == "-linux-aarch64.tar.gz", "{suffix}");
        }
    }

    #[test]
    fn bad_json() {
        assert!(parse("nope", "0.1.9", MAC).is_err());
        assert!(parse(r#"{"tag_name":"latest"}"#, "0.1.9", MAC).is_err());
    }
}
