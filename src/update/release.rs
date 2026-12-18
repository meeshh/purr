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
}

/// The release described by `json`, if it is newer than `current`.
pub fn parse(json: &str, current: &str) -> Result<Option<Release>, String> {
    let raw: Raw = serde_json::from_str(json).map_err(|e| format!("bad release JSON: {e}"))?;
    let version = raw.tag_name.strip_prefix('v').unwrap_or(&raw.tag_name).to_string();
    let (Some(latest), Some(now)) = (whats_new::parse(&version), whats_new::parse(current)) else {
        return Err(format!("unreadable version {:?}", raw.tag_name));
    };
    Ok((latest > now).then_some(Release { version }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn json(tag: &str) -> String {
        format!(r#"{{"tag_name":"{tag}","assets":[]}}"#)
    }

    #[test]
    fn newer_release() {
        let r = parse(&json("v0.2.0"), "0.1.9").unwrap().unwrap();
        assert_eq!(r.version, "0.2.0");
    }

    #[test]
    fn same_or_older_is_none() {
        assert_eq!(parse(&json("v0.1.9"), "0.1.9"), Ok(None));
        assert_eq!(parse(&json("v0.1.8"), "0.1.9"), Ok(None));
    }

    #[test]
    fn bad_json() {
        assert!(parse("nope", "0.1.9").is_err());
        assert!(parse(r#"{"tag_name":"latest"}"#, "0.1.9").is_err());
    }
}
