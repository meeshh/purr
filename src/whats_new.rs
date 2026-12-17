//! Decides whether to tell the user about a new version after an update.

use std::time::Duration;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// How long the notice stays up.
pub const SHOW_FOR: Duration = Duration::from_secs(12);

pub fn release_url(version: &str) -> String {
    format!("{}/releases/tag/v{version}", crate::menu::WEBSITE)
}

pub(crate) fn parse(version: &str) -> Option<Vec<u64>> {
    version.strip_prefix('v').unwrap_or(version).split('.').map(|part| part.parse().ok()).collect()
}

/// The version to announce, if the notice should show: `last_seen` is what ran last, `had_state` whether
/// a state file existed (no file means a fresh install).
pub fn whats_new(last_seen: Option<&str>, had_state: bool, current: &str) -> Option<String> {
    if !had_state {
        return None;
    }
    let Some(last) = last_seen else { return Some(current.to_string()) };
    if last == current {
        return None;
    }
    match (parse(last), parse(current)) {
        (Some(last), Some(now)) if now <= last => None,
        _ => Some(current.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fresh_install_is_silent() {
        assert_eq!(whats_new(None, false, "0.1.5"), None);
    }

    #[test]
    fn state_without_the_field_shows() {
        assert_eq!(whats_new(None, true, "0.1.5"), Some("0.1.5".into()));
    }

    #[test]
    fn same_version_is_silent() {
        assert_eq!(whats_new(Some("0.1.5"), true, "0.1.5"), None);
    }

    #[test]
    fn upgrade_shows() {
        assert_eq!(whats_new(Some("0.1.2"), true, "0.1.5"), Some("0.1.5".into()));
    }

    #[test]
    fn downgrade_is_silent() {
        assert_eq!(whats_new(Some("0.1.5"), true, "0.1.2"), None);
    }

    #[test]
    fn compares_numbers_not_text() {
        assert_eq!(whats_new(Some("0.1.9"), true, "0.1.10"), Some("0.1.10".into()));
        assert_eq!(whats_new(Some("0.1.10"), true, "0.1.9"), None);
    }

    #[test]
    fn unparseable_shows() {
        assert_eq!(whats_new(Some("garbage"), true, "0.1.5"), Some("0.1.5".into()));
        assert_eq!(whats_new(Some("0.1.5"), true, "0.2.0-beta"), Some("0.2.0-beta".into()));
    }

    #[test]
    fn release_url_points_at_the_tag() {
        assert_eq!(release_url("0.1.5"), "https://github.com/meeshh/purr/releases/tag/v0.1.5");
    }
}
