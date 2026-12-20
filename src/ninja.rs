//! What poe2 may use of poe.ninja, and the HTTP agent for it.
//!
//! poe.ninja's API reference (https://poe.ninja/docs/api) supports the
//! economy endpoints alone, which `market.rs` reads, and names the builds,
//! profiles and Path of Building endpoints as internal and not for other
//! programs. Characters and build pastes on poe.ninja are refused with
//! `CLOSED` and `INSTEAD`.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// Why nothing but prices is read from poe.ninja.
pub const CLOSED: &str = "poe.ninja lets other programs read its economy data only \
     (its API reference, https://poe.ninja/docs/api, names the builds, profiles and \
     Path of Building endpoints as internal)";

/// What to pass in place of a character on poe.ninja.
pub const INSTEAD: &str = "Pass the build itself instead: import the character in Path of \
     Building, then give the build file it saved or its build code, or a link to \
     another build site";

/// An HTTP agent that gives up on stalled requests.
pub fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(15)))
        .user_agent(crate::USER_AGENT)
        .build()
        .into()
}

/// A time in UTC to the whole second, `2026-09-25T23:26:13Z` (Howard
/// Hinnant's civil_from_days), for the times saved results carry.
pub fn format_utc(time: SystemTime) -> String {
    let seconds = time
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64;
    let (days, second_of_day) = (seconds.div_euclid(86_400), seconds.rem_euclid(86_400));
    let days = days + 719_468;
    let era = days.div_euclid(146_097);
    let day_of_era = days - era * 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let shifted_month = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * shifted_month + 2) / 5 + 1;
    let month = if shifted_month < 10 {
        shifted_month + 3
    } else {
        shifted_month - 9
    };
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
        second_of_day / 3_600,
        second_of_day / 60 % 60,
        second_of_day % 60
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_utc_times() {
        for (seconds, text) in [
            (1_790_378_773, "2026-09-25T23:26:13Z"),
            (1_709_208_000, "2024-02-29T12:00:00Z"),
            (951_868_859, "2000-03-01T00:00:59Z"),
            (0, "1970-01-01T00:00:00Z"),
            (1_704_067_199, "2023-12-31T23:59:59Z"),
        ] {
            assert_eq!(format_utc(UNIX_EPOCH + Duration::from_secs(seconds)), text);
        }
    }
}
