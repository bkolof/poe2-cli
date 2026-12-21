//! The pathofexile.com trade API for PoE2: searches and listing fetches,
//! within the site's rate limits, with the user's session when there is one.

pub mod limits;
pub mod price;
pub mod query;
pub mod session;

use std::collections::HashMap;
use std::time::Duration;

use anyhow::{Context, Result, anyhow, bail};
use serde::Deserialize;
use serde_json::{Value, json};
use ureq::http::Response;

use limits::{Limits, Policy};

const SITE: &str = "https://www.pathofexile.com";
/// The trade site returns at most this many listings per fetch.
const FETCH_BATCH: usize = 10;

#[derive(Debug, Deserialize)]
pub struct SearchResult {
    /// The search's id, which also forms its trade site URL.
    pub id: String,
    /// Listing ids in the search's sort order.
    pub result: Vec<String>,
    pub total: Option<u64>,
    /// Set when the site stopped counting at `total`.
    #[serde(default)]
    pub inexact: bool,
}

/// The site stops counting matches here.
const MOST_COUNTED: u64 = 10_000;

impl SearchResult {
    /// How many listings match, as far as the site counts. Some capped
    /// searches (with equipment filters) leave out `inexact`.
    pub fn total(&self) -> Option<Total> {
        self.total.map(|count| Total {
            count,
            capped: self.inexact || count >= MOST_COUNTED,
        })
    }
}

/// How many listings a search matches. Past 10,000 the site stops counting,
/// which shows as "10000+", in JSON too.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Total {
    pub count: u64,
    pub capped: bool,
}

impl std::fmt::Display for Total {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        let more = if self.capped { "+" } else { "" };
        write!(f, "{}{more}", self.count)
    }
}

impl serde::Serialize for Total {
    fn serialize<S: serde::Serializer>(
        &self,
        serializer: S,
    ) -> std::result::Result<S::Ok, S::Error> {
        if self.capped {
            serializer.collect_str(self)
        } else {
            serializer.serialize_u64(self.count)
        }
    }
}

/// A saved total: a number, or "10000+" when the site stopped counting.
impl<'de> serde::Deserialize<'de> for Total {
    fn deserialize<D: serde::Deserializer<'de>>(
        deserializer: D,
    ) -> std::result::Result<Self, D::Error> {
        #[derive(serde::Deserialize)]
        #[serde(untagged)]
        enum Saved {
            Count(u64),
            Text(String),
        }

        match Saved::deserialize(deserializer)? {
            Saved::Count(count) => Ok(Self {
                count,
                capped: false,
            }),
            Saved::Text(text) => {
                let count = text
                    .trim_end_matches('+')
                    .parse()
                    .map_err(serde::de::Error::custom)?;
                Ok(Self {
                    count,
                    capped: text.ends_with('+'),
                })
            }
        }
    }
}

/// The site refuses searches whose stats cost too much to run. The cost
/// depends on the stats (a pseudo total covers many mods), so it cannot be
/// known before searching.
#[derive(Debug)]
pub struct TooComplex(String);

impl std::fmt::Display for TooComplex {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "the trade site refused the search: {}", self.0)
    }
}

impl std::error::Error for TooComplex {}

pub struct Client {
    agent: ureq::Agent,
    session: Option<String>,
}

impl Client {
    /// A client with the stored session, if the user logged in.
    pub fn new() -> Result<Self> {
        Ok(Self::with_session(session::load()?))
    }

    pub fn with_session(session: Option<String>) -> Self {
        let agent = ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_secs(30)))
            .http_status_as_error(false)
            .max_redirects(0)
            .user_agent(crate::USER_AGENT)
            .build()
            .into();
        Self { agent, session }
    }

    pub fn has_session(&self) -> bool {
        self.session.is_some()
    }

    /// Whether pathofexile.com accepts the session. Uses the account page,
    /// which does not count against the trade limits.
    pub fn session_valid(&self) -> Result<bool> {
        let Some(session) = &self.session else {
            return Ok(false);
        };
        let response = self
            .agent
            .get(format!("{SITE}/my-account"))
            .header("Cookie", format!("POESESSID={session}"))
            .call()?;
        Ok(response.status() == 200)
    }

    pub fn search(&self, league: &str, query: &serde_json::Value) -> Result<SearchResult> {
        let url = format!("{SITE}/api/trade2/search/poe2/{}", encode(league));
        let response = self.limited(Policy::Search, || {
            let mut request = self.agent.post(&url);

            if let Some(session) = &self.session {
                request = request.header("Cookie", format!("POESESSID={session}"));
            }

            Ok(request.send_json(query)?)
        })?;
        read_json(response)
    }

    /// The raw listing JSON for the given listing ids, in batches of ten.
    pub fn fetch(&self, search_id: &str, ids: &[String]) -> Result<Vec<String>> {
        let mut bodies = Vec::new();

        for batch in ids.chunks(FETCH_BATCH) {
            let url = format!(
                "{SITE}/api/trade2/fetch/{}?query={search_id}",
                batch.join(",")
            );
            let response = self.limited(Policy::Fetch, || {
                let mut request = self.agent.get(&url);

                if let Some(session) = &self.session {
                    request = request.header("Cookie", format!("POESESSID={session}"));
                }

                Ok(request.call()?)
            })?;
            bodies.push(read_body(response)?);
        }

        Ok(bodies)
    }

    /// Run a request inside the rate limit and learn the limits it reports.
    /// poe2's processes share the limit, but anything else on the IP (the
    /// trade site in a browser) can still use it up, so a 429 is sent once
    /// more after the lockout it reports, which the limiter waits out (or
    /// refuses, when it is too long to wait).
    fn limited(
        &self,
        policy: Policy,
        send: impl Fn() -> Result<Response<ureq::Body>>,
    ) -> Result<Response<ureq::Body>> {
        let response = self.limited_once(policy, &send)?;

        if response.status() != 429 {
            return Ok(response);
        }

        eprintln!("The trade site rate-limited this IP; sending again after its lockout");
        let response = self.limited_once(policy, &send)?;

        if response.status() == 429 {
            bail!("the trade site rate-limited this IP; poe2 will wait it out on the next run");
        }

        Ok(response)
    }

    fn limited_once(
        &self,
        policy: Policy,
        send: &impl Fn() -> Result<Response<ureq::Body>>,
    ) -> Result<Response<ureq::Body>> {
        Limits::acquire(policy)?;
        let response = send()?;

        let header = |name: &str| {
            response
                .headers()
                .get(name)
                .and_then(|v| v.to_str().ok())
                .map(str::to_string)
        };
        // A response names its rule sets (e.g. `Ip`, `Account`); each has its own headers.
        let names = header("X-Rate-Limit-Rules").unwrap_or_default();
        let joined = |suffix: &str| {
            let values: Vec<String> = names
                .split(',')
                .filter_map(|name| header(&format!("X-Rate-Limit-{}{suffix}", name.trim())))
                .collect();
            (!values.is_empty()).then(|| values.join(","))
        };
        Limits::record(
            policy,
            joined("").as_deref(),
            joined("-State").as_deref(),
            header("Retry-After").as_deref(),
        )?;
        Ok(response)
    }
}

/// The trade site page for a search, where the listings can be bought.
pub fn search_url(league: &str, search_id: &str) -> String {
    format!("{SITE}/trade2/search/poe2/{}/{search_id}", encode(league))
}

/// How many listings fetch responses hold, which can be fewer than the ids
/// asked for.
pub fn listing_count(bodies: &[String]) -> usize {
    bodies
        .iter()
        .filter_map(|body| serde_json::from_str::<Value>(body).ok())
        .flat_map(|body| body["result"].as_array().cloned().unwrap_or_default())
        .filter(|entry| !entry.is_null())
        .count()
}

/// A trade site link for each listing in fetch responses, by listing id.
pub fn listing_urls(league: &str, bodies: &[String]) -> HashMap<String, String> {
    bodies
        .iter()
        .filter_map(|body| serde_json::from_str::<Value>(body).ok())
        .flat_map(|body| body["result"].as_array().cloned().unwrap_or_default())
        .filter_map(|entry| Some((entry["id"].as_str()?.into(), listing_url(league, &entry)?)))
        .collect()
}

/// A trade site link that finds just one listing, for anyone, logged in or
/// not: its base (and name, for a unique), its seller, and two of its stats,
/// at any listing status so that it works while the seller is offline. PoB
/// builds the same kind of link for listings it cannot whisper for.
fn listing_url(league: &str, entry: &Value) -> Option<String> {
    let item = &entry["item"];
    let mut query = json!({
        "status": { "option": "any" },
        "type": item["baseType"].as_str().or(item["typeLine"].as_str())?,
        "filters": { "trade_filters": { "filters": {
            "account": { "input": entry["listing"]["account"]["name"].as_str()? },
        } } },
    });

    if item["rarity"] == "Unique"
        && let Some(name) = item["name"].as_str().filter(|n| !n.is_empty())
    {
        query["name"] = json!(name);
    }

    let stats = identifying_stats(item);

    if !stats.is_empty() {
        query["stats"] = json!([{ "type": "and", "filters": stats }]);
    }

    Some(query_url(
        league,
        &json!({ "query": query, "sort": { "price": "asc" } }),
    ))
}

/// A trade site link that runs a query when opened. Unlike a search id,
/// which the site forgets, it keeps working, and runs under the login of
/// whoever opens it.
pub fn query_url(league: &str, query: &Value) -> String {
    format!(
        "{SITE}/trade2/search/poe2/{}?q={}",
        encode(league),
        encode(&query.to_string())
    )
}

/// Two stat filters an item matches: its mods' trade stats (explicit ones
/// first), each at least the one number its line shows. A line with several
/// numbers, or a "reduced" one the site may count as negative, only needs the
/// stat, as does a line without a number.
fn identifying_stats(item: &Value) -> Vec<Value> {
    let mut valued = Vec::new();
    let mut present = Vec::new();

    for kind in ["explicitMods", "implicitMods", "enchantMods"] {
        for line in item[kind].as_array().into_iter().flatten() {
            let (Some(hash), Some(text)) = (line["hash"].as_str(), line["description"].as_str())
            else {
                continue;
            };
            let id = hash.strip_prefix("stat.").unwrap_or(hash);
            let text = plain_text(text).to_lowercase();
            let numbers: Vec<f64> = text
                .split(|c: char| !(c.is_ascii_digit() || c == '.' || c == '-'))
                .filter_map(|n| n.parse().ok())
                .collect();

            match numbers[..] {
                [value] if !text.contains("reduced") && !text.contains("less") => {
                    valued.push(json!({ "id": id, "value": { "min": value.floor() } }));
                }
                _ => present.push(json!({ "id": id })),
            }
        }
    }

    valued.into_iter().chain(present).take(2).collect()
}

/// A mod line without the site's markup: `[Resistances|Fire Resistance]`
/// reads "Fire Resistance", and `[Spell]` "Spell".
fn plain_text(line: &str) -> String {
    let mut text = String::new();
    let mut rest = line;

    while let Some(start) = rest.find('[') {
        let Some(end) = rest[start..].find(']') else {
            break;
        };
        let inner = &rest[start + 1..start + end];
        text.push_str(&rest[..start]);
        text.push_str(inner.rsplit('|').next().unwrap_or(inner));
        rest = &rest[start + end + 1..];
    }

    text.push_str(rest);
    text
}

fn read_json<T: serde::de::DeserializeOwned>(response: Response<ureq::Body>) -> Result<T> {
    let body = read_body(response)?;
    serde_json::from_str(&body).context("unexpected response from the trade site")
}

/// The body of a successful response; the site's own message otherwise.
fn read_body(mut response: Response<ureq::Body>) -> Result<String> {
    let status = response.status();
    let body = response.body_mut().read_to_string()?;

    if status.is_success() {
        return Ok(body);
    }

    #[derive(Deserialize)]
    struct Error {
        error: Message,
    }

    #[derive(Deserialize)]
    struct Message {
        message: String,
    }

    let message = serde_json::from_str::<Error>(&body)
        .map(|e| e.error.message)
        .unwrap_or_else(|_| format!("HTTP {status}"));

    if status == 401 || status == 403 {
        return Err(anyhow!(
            "the trade site refused the request ({message}); if you logged in, the session may have expired: run `poe2 trade login`"
        ));
    }

    if message.starts_with("Query is too complex") {
        return Err(TooComplex(message).into());
    }

    Err(anyhow!("the trade site refused the search: {message}"))
}

/// Percent-encode everything but letters, digits and `-._~`: a `#` in an
/// account name would otherwise end the link.
fn encode(text: &str) -> String {
    text.bytes()
        .map(|byte| match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                char::from(byte).to_string()
            }
            _ => format!("%{byte:02X}"),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_a_saved_total() {
        let total = |json: &str| serde_json::from_str::<Total>(json).unwrap();

        assert_eq!(
            total("1520"),
            Total {
                count: 1520,
                capped: false
            }
        );
        assert_eq!(
            total("\"10000+\""),
            Total {
                count: 10000,
                capped: true
            }
        );
        assert_eq!(
            serde_json::to_string(&total("\"10000+\"")).unwrap(),
            "\"10000+\""
        );
    }

    /// The query a listing's link carries.
    fn link_query(url: &str) -> Value {
        let (_, encoded) = url.split_once("?q=").unwrap();
        let mut bytes = Vec::new();
        let mut rest = encoded.as_bytes();

        while let Some((&byte, tail)) = rest.split_first() {
            if byte == b'%' {
                let hex = std::str::from_utf8(&tail[..2]).unwrap();
                bytes.push(u8::from_str_radix(hex, 16).unwrap());
                rest = &tail[2..];
            } else {
                bytes.push(byte);
                rest = tail;
            }
        }

        serde_json::from_slice(&bytes).unwrap()
    }

    fn body(item: Value) -> String {
        json!({ "result": [
            { "id": "abc", "listing": { "account": { "name": "Seller#1234" } }, "item": item },
            null,
        ] })
        .to_string()
    }

    #[test]
    fn links_a_listing_by_its_seller_base_and_stats() {
        // As the site sends a rare with an implicit, a desecrated mod and a
        // "reduced" line.
        let rare = json!({
            "rarity": "Rare", "name": "Demon Heart", "typeLine": "Solar Amulet", "baseType": "Solar Amulet",
            "implicitMods": [{ "description": "+10 to [Spirit|Spirit]", "hash": "stat.implicit.stat_3981240776" }],
            "explicitMods": [
                { "description": "5% reduced [Spell] Damage", "hash": "stat.explicit.stat_2974417149" },
                { "description": "+91 to maximum Life", "hash": "stat.explicit.stat_3299347043" },
                { "description": "+13 to [Dexterity|Dexterity]", "hash": "stat.desecrated.stat_3261801346",
                  "flags": { "desecrated": true } },
            ],
        });
        let urls = listing_urls("Forbidden Rites", &[body(rare)]);
        let url = &urls["abc"];

        assert!(url.starts_with(
            "https://www.pathofexile.com/trade2/search/poe2/Forbidden%20Rites?q=%7B%22query%22"
        ));
        assert!(url.contains("Seller%231234"));
        assert_eq!(
            link_query(url),
            json!({
                "query": {
                    "status": { "option": "any" },
                    "type": "Solar Amulet",
                    "filters": { "trade_filters": { "filters": { "account": { "input": "Seller#1234" } } } },
                    "stats": [{ "type": "and", "filters": [
                        { "id": "explicit.stat_3299347043", "value": { "min": 91.0 } },
                        { "id": "desecrated.stat_3261801346", "value": { "min": 13.0 } },
                    ] }],
                },
                "sort": { "price": "asc" },
            })
        );

        // A unique by name, and an option stat by its whole id, at least the
        // seed its line shows.
        let unique = json!({
            "rarity": "Unique", "name": "Undying Hate", "typeLine": "Timeless Jewel", "baseType": "Timeless Jewel",
            "explicitMods": [
                { "description": "Glorifying the defilement of 5473 souls in tribute to Tecrod\nPassives in radius are Conquered by the Abyssals\n[UnstableDesecration|Desecration makes this item unstable]",
                  "hash": "stat.explicit.stat_3418580811|27" },
                { "description": "[Historic]", "hash": "stat.explicit.stat_3787436548" },
            ],
        });
        let query = link_query(&listing_urls("Standard", &[body(unique)])["abc"]);
        assert_eq!(query["query"]["name"], "Undying Hate");
        assert_eq!(
            query["query"]["stats"][0]["filters"],
            json!([
                { "id": "explicit.stat_3418580811|27", "value": { "min": 5473.0 } },
                { "id": "explicit.stat_3787436548" },
            ])
        );

        let anonymous = json!({ "result": [{ "id": "abc", "listing": {}, "item": { "baseType": "Solar Amulet" } }] });
        assert!(listing_urls("Standard", &[anonymous.to_string()]).is_empty());
    }
}
