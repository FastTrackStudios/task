//! Spaced-repetition snooze: a port of the obsidian-spaced-repetition
//! plugin's SM-2 `schedule()`, which old Task used for its inbox. The old
//! code used floating point; this is the same arithmetic in integers (round
//! half up), so no device can disagree about the day, and it works without
//! `std`.
//!
//! | Label   | [`Response`] | plugin       |
//! |---------|--------------|--------------|
//! | Soon    | `Hard`       | again/hard   |
//! | Maybe   | `Good`       | good         |
//! | Someday | `Easy`       | easy         |

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// Starting ease, times 100 (the plugin's `baseEase`, 2.5).
pub const BASE_EASE: i64 = 250;
/// The least ease, times 100 (`minimumEase`, 1.3).
pub const MIN_EASE: i64 = 130;
/// The most days (`maximumInterval`, a hundred years).
pub const MAX_INTERVAL: i64 = 36525;

/// How well a resurfaced capture held up.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Response {
    /// Soon: shorten the interval and lower the ease.
    Hard,
    /// Maybe: grow the interval by the ease.
    Good,
    /// Someday: grow it more and raise the ease.
    Easy,
}

/// Half-up division of a non-negative `num` by a positive `den`.
fn rounded(num: i64, den: i64) -> i64 {
    (2 * num + den) / (2 * den)
}

/// The SM-2 step: `(new_interval_days, new_ease)`.
///
/// - `interval_days`: the current interval; 0 (new) reads as 1.
/// - `ease`: the current ease times 100; 0 reads as [`BASE_EASE`].
/// - `delay_days`: how late the review is.
///
/// The interval is rounded to a whole day, at least 1, at most
/// [`MAX_INTERVAL`].
pub fn schedule(response: Response, interval_days: i64, ease: i64, delay_days: i64) -> (i64, i64) {
    let mut ease = if ease == 0 { BASE_EASE } else { ease };
    let interval = if interval_days == 0 {
        1
    } else {
        interval_days.clamp(1, MAX_INTERVAL)
    };
    let delay = delay_days.clamp(0, MAX_INTERVAL);
    let days = match response {
        Response::Easy => {
            ease += 20;
            // (i + delay) * ease/100 * 1.3
            rounded((interval + delay) * ease * 13, 1000)
        }
        Response::Good => {
            // (i + delay/2) * ease/100
            rounded((2 * interval + delay) * ease, 200)
        }
        Response::Hard => {
            ease = MIN_EASE.max(ease - 20);
            // max(1, (i + delay/4) * 0.5)
            rounded(4 * interval + delay, 8).max(1)
        }
    };
    (days.clamp(1, MAX_INTERVAL), ease)
}
