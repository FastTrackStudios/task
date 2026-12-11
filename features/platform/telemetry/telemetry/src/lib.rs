//! Telemetry for the whole of Task, in two parts.
//!
//! [`metric`] is every metric's name, in one list. A metric is a field on a
//! `tracing` event and its name is the field's name, so a misspelt name
//! would quietly start a new metric. Using these constants makes that a
//! compile error, and makes this file the answer to "what do we measure?".
//!
//! ```ignore
//! tracing::info!({ metric::APP_STARTS } = 1_u64, "app started");
//! ```
//!
//! [`setup`] (the `setup` feature, apps only) is the one function that
//! decides where spans, events and metrics go.
#![cfg_attr(not(feature = "setup"), no_std)]

#[cfg(feature = "setup")]
pub mod setup;

/// Every metric. The prefix is the kind: `monotonic_counter.` only goes up,
/// `counter.` goes up and down, `gauge.` is a reading, `histogram.` is a
/// spread of values. A new metric is a constant here, and a line in [`ALL`].
pub mod metric {
    /// Times an app process started.
    pub const APP_STARTS: &str = "monotonic_counter.app_starts";
    /// From `main` to ready: telemetry set up and the app built, in milliseconds.
    pub const APP_START_MS: &str = "histogram.app_start_ms";

    /// Every metric above, so a test can check names and kinds.
    pub const ALL: &[&str] = &[APP_STARTS, APP_START_MS];
}

#[cfg(test)]
mod tests {
    use super::metric::ALL;

    #[test]
    fn every_metric_name_is_unique_and_says_its_kind() {
        for (n, name) in ALL.iter().enumerate() {
            let (kind, rest) = name.split_once('.').unwrap_or_else(|| panic!("{name} has no kind"));
            assert!(
                ["monotonic_counter", "counter", "gauge", "histogram"].contains(&kind),
                "{name}: unknown kind {kind}"
            );
            assert!(
                !rest.is_empty() && rest.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_'),
                "{name}"
            );
            assert!(!ALL[n + 1..].contains(name), "{name} is listed twice");
        }
    }
}
