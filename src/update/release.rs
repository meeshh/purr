//! Reads GitHub's "latest release" JSON.

use serde::Deserialize;

use super::{REPO, asset_name};
use crate::whats_new;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Release {
    pub version: String,
    pub zip: Option<String>,
    pub sig: Option<String>,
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
    browser_download_url: String,
}

fn trusted(url: &str) -> bool {
    url.starts_with(&format!("https://github.com/{REPO}/releases/download/"))
}

fn find(assets: &[Asset], name: &str) -> Option<String> {
    assets.iter().find(|a| a.name == name && trusted(&a.browser_download_url)).map(|a| a.browser_download_url.clone())
}

/// The release described by `json`, if it is newer than `current`.
pub fn parse(json: &str, current: &str) -> Result<Option<Release>, String> {
    let raw: Raw = serde_json::from_str(json).map_err(|e| format!("bad release JSON: {e}"))?;
    let version = raw.tag_name.strip_prefix('v').unwrap_or(&raw.tag_name).to_string();
    let (Some(latest), Some(now)) = (whats_new::parse(&version), whats_new::parse(current)) else {
        return Err(format!("unreadable version {:?}", raw.tag_name));
    };
    if latest <= now {
        return Ok(None);
    }
    let zip_name = asset_name(&version);
    let zip = find(&raw.assets, &zip_name);
    let sig = find(&raw.assets, &format!("{zip_name}.sig"));
    Ok(Some(Release { version, zip, sig }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn json(tag: &str, host: &str) -> String {
        let base = format!("{host}/{REPO}/releases/download/{tag}");
        let name = asset_name(tag.trim_start_matches('v'));
        format!(
            r#"{{"tag_name":"{tag}","assets":[
            {{"name":"{name}","browser_download_url":"{base}/{name}"}},
            {{"name":"{name}.sig","browser_download_url":"{base}/{name}.sig"}}]}}"#
        )
    }

    #[test]
    fn newer_release() {
        let r = parse(&json("v0.2.0", "https://github.com"), "0.1.9").unwrap().unwrap();
        assert_eq!(r.version, "0.2.0");
        assert!(r.zip.unwrap().ends_with("purr-0.2.0-macos-universal.zip"));
        assert!(r.sig.unwrap().ends_with(".zip.sig"));
    }

    #[test]
    fn same_or_older_is_none() {
        assert_eq!(parse(&json("v0.1.9", "https://github.com"), "0.1.9"), Ok(None));
        assert_eq!(parse(&json("v0.1.8", "https://github.com"), "0.1.9"), Ok(None));
    }

    #[test]
    fn missing_assets() {
        let r = parse(r#"{"tag_name":"v0.3.0"}"#, "0.1.9").unwrap().unwrap();
        assert_eq!((r.zip, r.sig), (None, None));
    }

    #[test]
    fn bad_json() {
        assert!(parse("nope", "0.1.9").is_err());
        assert!(parse(r#"{"tag_name":"latest"}"#, "0.1.9").is_err());
    }

    #[test]
    fn wrong_host_is_dropped() {
        let r = parse(&json("v0.2.0", "https://evil.example"), "0.1.9").unwrap().unwrap();
        assert_eq!((r.zip, r.sig), (None, None));
    }
}
