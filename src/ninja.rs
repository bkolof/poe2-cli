//! poe.ninja profile API: public characters, no auth.
//!
//! A character is fetched in two steps. An SSE endpoint announces the current
//! model version, and the model endpoint returns the character for that version.

use std::io::{BufRead, BufReader};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};

const BASE_URL: &str = "https://poe.ninja/poe2/api";

#[derive(Debug, PartialEq, Eq)]
pub struct CharacterRef {
    /// poe.ninja's form of the account name, with `-` in place of `#`.
    pub account: String,
    pub league: String,
    pub character: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Character {
    pub name: String,
    pub level: u32,
    pub class: String,
    pub league: String,
    pub path_of_building_export: String,
    /// When poe.ninja last saw the character change, in UTC.
    pub updated_utc: Option<String>,
    /// When poe.ninja last looked at the character. A model version is
    /// cached for good, so this is the check that produced it.
    pub last_checked_utc: Option<String>,
}

/// How old poe.ninja's snapshot of a character is.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    pub character: String,
    pub league: String,
    /// When poe.ninja last saw the character change, in UTC.
    pub updated: Option<String>,
    /// When poe.ninja last looked at the character, in UTC.
    pub checked: Option<String>,
    pub updated_minutes_ago: Option<u64>,
    pub checked_minutes_ago: Option<u64>,
}

impl Character {
    /// The snapshot's age at `now`.
    pub fn snapshot(&self, now: SystemTime) -> Snapshot {
        let minutes_ago = |time: &Option<String>| {
            let then = UNIX_EPOCH + Duration::from_secs(parse_utc(time.as_deref()?)?);
            // A clock behind poe.ninja's makes the snapshot "just now".
            Some(now.duration_since(then).unwrap_or_default().as_secs() / 60)
        };

        Snapshot {
            character: self.name.clone(),
            league: self.league.clone(),
            updated_minutes_ago: minutes_ago(&self.updated_utc),
            checked_minutes_ago: minutes_ago(&self.last_checked_utc),
            updated: self.updated_utc.clone(),
            checked: self.last_checked_utc.clone(),
        }
    }
}

/// A character in an account's list, before fetching its model.
#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CharacterSummary {
    pub name: String,
    pub level: u32,
    /// poe.ninja leaves this empty for characters it has not processed.
    pub class_name: Option<String>,
    pub league: String,
    pub league_url: String,
    pub is_current: bool,
}

impl CharacterSummary {
    pub fn profile_url(&self, account: &str) -> String {
        format!(
            "https://poe.ninja/poe2/profile/{}/{}/character/{}",
            account_slug(account),
            self.league_url,
            self.name
        )
    }
}

/// poe.ninja writes `Name#1234` as `Name-1234` in its URLs.
pub fn account_slug(account: &str) -> String {
    account.replace('#', "-")
}

/// Parse `https://poe.ninja/poe2/profile/<account>/<league>/character/<name>`.
pub fn parse_profile_url(url: &str) -> Result<CharacterRef> {
    let path = url
        .split(['?', '#'])
        .next()
        .unwrap_or_default()
        .trim_start_matches("https://")
        .trim_start_matches("http://")
        .trim_start_matches("www.");
    let parts: Vec<&str> = path.split('/').filter(|part| !part.is_empty()).collect();

    match parts.as_slice() {
        [
            "poe.ninja",
            "poe2",
            "profile",
            account,
            league,
            "character",
            character,
        ] => Ok(CharacterRef {
            account: account.to_string(),
            league: league.to_string(),
            character: character.to_string(),
        }),
        _ => bail!(
            "not a poe.ninja character URL: {url}\n\
             expected https://poe.ninja/poe2/profile/<account>/<league>/character/<name>"
        ),
    }
}

/// Every character on an account's public profile.
pub fn list_characters(account: &str) -> Result<Vec<CharacterSummary>> {
    let agent = agent();
    let account = account_slug(account);
    let version = read_sse_version(&agent, &format!("{BASE_URL}/events/characters/{account}"))?
        .with_context(|| {
            format!(
                "poe.ninja has no account {account}; check the name and that the profile is public"
            )
        })?;

    Ok(agent
        .get(format!("{BASE_URL}/profile/characters/{account}/{version}"))
        .call()?
        .body_mut()
        .read_json()?)
}

pub fn fetch_character(character: &CharacterRef) -> Result<Character> {
    #[derive(Deserialize)]
    struct Model {
        #[serde(rename = "charModel")]
        char_model: Character,
    }

    let agent = agent();
    let path = format!(
        "{}/{}/{}",
        character.account, character.league, character.character
    );
    let version = read_sse_version(&agent, &format!("{BASE_URL}/events/character/{path}"))?
        .with_context(|| {
            format!(
                "poe.ninja has no character {path}; check the URL and that the profile is public"
            )
        })?;
    let model: Model = agent
        .get(format!(
            "{BASE_URL}/profile/characters/{path}/model/{version}"
        ))
        .call()?
        .body_mut()
        .read_json()?;

    Ok(model.char_model)
}

/// An HTTP agent that gives up on stalled requests.
pub fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(15)))
        .user_agent(crate::USER_AGENT)
        .build()
        .into()
}

/// The first event's version, or `None` when poe.ninja answers `event: notfound`.
fn read_sse_version(agent: &ureq::Agent, url: &str) -> Result<Option<u64>> {
    #[derive(Deserialize)]
    struct Event {
        version: u64,
    }

    let response = agent
        .get(url)
        .call()
        .with_context(|| format!("requesting {url}"))?;
    let reader = BufReader::new(response.into_body().into_reader());

    for line in reader.lines() {
        let line = line?;

        if line == "event: notfound" {
            return Ok(None);
        }

        if let Some(data) = line.strip_prefix("data:") {
            return Ok(Some(serde_json::from_str::<Event>(data.trim())?.version));
        }
    }

    bail!("poe.ninja sent no version for {url}")
}

/// Seconds since the Unix epoch for a UTC time as poe.ninja writes it,
/// `2026-09-25T23:26:13.939421Z`, to the whole second.
fn parse_utc(text: &str) -> Option<u64> {
    let (date, time) = text.strip_suffix('Z')?.split_once('T')?;
    let number = |part: Option<&str>| part?.parse::<i64>().ok();
    let mut date = date.split('-');
    let (year, month, day) = (
        number(date.next())?,
        number(date.next())?,
        number(date.next())?,
    );
    let mut time = time.split(':');
    let (hour, minute) = (number(time.next())?, number(time.next())?);
    let second = number(time.next()?.split('.').next())?;

    // Days since 1970-01-01, counting years from March so that the leap day
    // ends a year (Howard Hinnant's days_from_civil).
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let year_of_era = year - era * 400;
    let day_of_year = (153 * ((month + 9) % 12) + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    let days = era * 146_097 + day_of_era - 719_468;

    u64::try_from(days * 86_400 + hour * 3_600 + minute * 60 + second).ok()
}

/// A time as poe.ninja writes it, to the whole second: `parse_utc` in
/// reverse (Howard Hinnant's civil_from_days), so that saved results carry
/// times in the same form as the snapshots they come with.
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
    fn parses_profile_url() {
        let url = "https://poe.ninja/poe2/profile/Exile-1234/forbiddenrites/character/Koftespies";

        assert_eq!(
            parse_profile_url(url).unwrap(),
            CharacterRef {
                account: "Exile-1234".into(),
                league: "forbiddenrites".into(),
                character: "Koftespies".into(),
            }
        );
    }

    #[test]
    fn ignores_trailing_slash_and_query() {
        let parsed =
            parse_profile_url("https://poe.ninja/poe2/profile/a-1/std/character/b/?tab=items");

        assert_eq!(parsed.unwrap().character, "b");
    }

    #[test]
    fn parses_utc_times() {
        assert_eq!(
            parse_utc("2026-09-25T23:26:13.939421Z"),
            Some(1_790_378_773)
        );
        assert_eq!(parse_utc("2024-02-29T12:00:00Z"), Some(1_709_208_000));
        assert_eq!(parse_utc("2000-03-01T00:00:59Z"), Some(951_868_859));
        assert_eq!(parse_utc("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(parse_utc("2026-09-25 23:26:13"), None);
    }

    #[test]
    fn formats_utc_times() {
        for text in [
            "2026-09-25T23:26:13Z",
            "2024-02-29T12:00:00Z",
            "2000-03-01T00:00:59Z",
            "1970-01-01T00:00:00Z",
            "2023-12-31T23:59:59Z",
        ] {
            let time = UNIX_EPOCH + Duration::from_secs(parse_utc(text).unwrap());
            assert_eq!(format_utc(time), text);
        }
    }

    #[test]
    fn snapshot_ages_in_minutes() {
        let character = Character {
            name: "Character".into(),
            level: 82,
            class: "Martial Artist".into(),
            league: "Forbidden Rites".into(),
            path_of_building_export: String::new(),
            updated_utc: Some("2026-09-25T23:26:13.939421Z".into()),
            last_checked_utc: None,
        };
        let now = UNIX_EPOCH + Duration::from_secs(1_790_385_084);
        let snapshot = character.snapshot(now);

        assert_eq!(snapshot.updated_minutes_ago, Some(105));
        assert_eq!(snapshot.checked_minutes_ago, None);
        let before = character.snapshot(UNIX_EPOCH);
        assert_eq!(before.updated_minutes_ago, Some(0));
    }

    #[test]
    fn rejects_other_urls() {
        for url in [
            "https://poe.ninja/poe2/builds/runesofaldur",
            "https://poe.ninja/poe2/profile/a-1/std",
            "https://poe.ninja/poe1/profile/a-1/std/character/b",
            "https://example.com/poe2/profile/a-1/std/character/b",
        ] {
            assert!(parse_profile_url(url).is_err(), "{url}");
        }
    }
}
