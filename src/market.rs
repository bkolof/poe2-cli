//! Market data from poe.ninja: the current league, Currency Exchange prices
//! (currency, runes, soul cores, gems, omens and more) and unique item
//! prices. Responses are cached on disk for an hour, about as often as
//! poe.ninja refreshes them, and then revalidated with their ETags.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};

use crate::ninja;

const BASE_URL: &str = "https://poe.ninja/poe2/api";
const CACHE_TTL: Duration = Duration::from_secs(60 * 60);

/// The poe.ninja economy categories that hold unique items.
const UNIQUE_TYPES: &[&str] = &[
    "UniqueWeapons",
    "UniqueArmours",
    "UniqueAccessories",
    "UniqueJewels",
    "UniqueFlasks",
    "UniqueCharms",
];

/// The current challenge league, which poe.ninja's economy leagues list
/// first. Their ids are the trade site's league names.
pub fn current_league() -> Result<String> {
    #[derive(Deserialize)]
    struct League {
        id: String,
    }

    let body = cached_get("leagues", &format!("{BASE_URL}/economy/leagues"))?;
    let leagues: Vec<League> = serde_json::from_str(&body)?;
    leagues
        .into_iter()
        .next()
        .map(|league| league.id)
        .context("poe.ninja lists no economy leagues")
}

/// Currency values in divine orbs, keyed by the currency ids the trade site
/// also uses (`divine`, `exalted`, `chaos`, ...).
#[derive(Debug, Serialize)]
pub struct Rates {
    pub league: String,
    pub currencies: Vec<Currency>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Currency {
    pub id: String,
    pub name: String,
    pub divines: f64,
}

impl Rates {
    pub fn divines(&self, currency: &str) -> Option<f64> {
        self.currencies
            .iter()
            .find(|c| c.id == currency)
            .map(|c| c.divines)
    }

    pub fn to_divines(&self, amount: f64, currency: &str) -> Option<f64> {
        self.divines(currency).map(|value| amount * value)
    }

    /// A price in divines, written in exalted orbs below one divine.
    pub fn format(&self, divines: f64) -> String {
        match self.divines("exalted") {
            Some(exalted) if divines < 1.0 => format!("{:.0} ex", divines / exalted),
            _ => format!("{divines:.1} div"),
        }
    }
}

pub fn currency_rates(league: &str) -> Result<Rates> {
    let mut currencies = exchange_prices(league, &EXCHANGE_TYPES[0])?;

    if currencies.is_empty() {
        bail!("poe.ninja has no currency prices for league '{league}'");
    }

    // Divine is the unit, so poe.ninja does not list it as a line.
    if !currencies.iter().any(|c| c.id == "divine") {
        currencies.push(Currency {
            id: "divine".into(),
            name: "Divine Orb".into(),
            divines: 1.0,
        });
        currencies.sort_by(|a, b| b.divines.total_cmp(&a.divines));
    }

    Ok(Rates {
        league: league.to_string(),
        currencies,
    })
}

/// One of poe.ninja's Currency Exchange overviews, as its economy menu lists
/// them.
#[derive(Debug, PartialEq)]
pub struct ExchangeType {
    /// The overview's `type` in poe.ninja's API.
    pub id: &'static str,
    /// The page's name in poe.ninja's URLs.
    pub slug: &'static str,
    pub title: &'static str,
}

/// Every exchange overview, currency first, in poe.ninja's order.
pub const EXCHANGE_TYPES: &[ExchangeType] = &[
    exchange("Currency", "currency", "Currency"),
    exchange("Fragments", "fragments", "Fragments"),
    exchange("Abyss", "abyssal-bones", "Abyssal Bones"),
    exchange("UncutGems", "uncut-gems", "Uncut Gems"),
    exchange("LineageSupportGems", "lineage-support-gems", "Lineage Gems"),
    exchange("Essences", "essences", "Essences"),
    exchange("SoulCores", "soul-cores", "Soul Cores"),
    exchange("Idols", "idols", "Idols"),
    exchange("Runes", "runes", "Runes"),
    exchange("Ritual", "omens", "Omens"),
    exchange("Expedition", "expedition", "Expedition"),
    exchange("Delirium", "liquid-emotions", "Liquid Emotions"),
    exchange("Breach", "breach-catalyst", "Catalysts"),
    exchange("Verisium", "verisium", "Verisium"),
    exchange(
        "Forgemarks",
        "forgemarks-and-bloodmarks",
        "Forgemarks & Bloodmarks",
    ),
];

const fn exchange(id: &'static str, slug: &'static str, title: &'static str) -> ExchangeType {
    ExchangeType { id, slug, title }
}

impl ExchangeType {
    /// The name to type: the title in lower case, with dashes and a spelled
    /// out `&`.
    pub fn name(&self) -> String {
        self.title
            .to_lowercase()
            .replace('&', "and")
            .replace(' ', "-")
    }

    /// By poe.ninja's title, page name or API type, in any case, with or
    /// without spaces, dashes and a plural `s`: `runes`, `soul cores`,
    /// `omens`, `Ritual`, `catalyst`, `breach-catalyst`.
    pub fn find(text: &str) -> Result<&'static Self, String> {
        let squash = |text: &str| -> String {
            text.chars()
                .filter(char::is_ascii_alphanumeric)
                .collect::<String>()
                .to_ascii_lowercase()
        };
        let wanted = squash(text);

        EXCHANGE_TYPES
            .iter()
            .find(|t| {
                [t.id, t.slug, t.title].iter().any(|name| {
                    let name = squash(name);
                    !wanted.is_empty() && (name == wanted || name == format!("{wanted}s"))
                })
            })
            .ok_or_else(|| {
                let names: Vec<String> = EXCHANGE_TYPES.iter().map(Self::name).collect();
                format!("unknown type '{text}'; types: {}", names.join(", "))
            })
    }
}

/// Everything poe.ninja prices in one exchange overview, dearest first, in
/// divines.
pub fn exchange_prices(league: &str, kind: &ExchangeType) -> Result<Vec<Currency>> {
    let url = format!(
        "{BASE_URL}/economy/exchange/current/overview?league={}&type={}",
        encode(league),
        kind.id
    );
    let key = format!("{league}-{}", kind.id.to_lowercase());
    parse_exchange(&cached_get(&key, &url)?)
}

/// An exchange overview's prices: `lines` hold the values by id, `items`
/// the names.
fn parse_exchange(body: &str) -> Result<Vec<Currency>> {
    #[derive(Deserialize)]
    struct Overview {
        lines: Vec<Line>,
        items: Vec<Item>,
    }

    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Line {
        id: String,
        primary_value: f64,
    }

    #[derive(Deserialize)]
    struct Item {
        id: String,
        name: String,
    }

    let overview: Overview = serde_json::from_str(body)?;
    let names: HashMap<String, String> = overview
        .items
        .into_iter()
        .map(|item| (item.id, item.name))
        .collect();
    let mut prices: Vec<Currency> = overview
        .lines
        .into_iter()
        .map(|line| Currency {
            name: names
                .get(&line.id)
                .cloned()
                .unwrap_or_else(|| line.id.clone()),
            id: line.id,
            divines: line.primary_value,
        })
        .collect();
    prices.sort_by(|a, b| b.divines.total_cmp(&a.divines));
    Ok(prices)
}

/// The exchange price of an item by its full name, from the first overview
/// that has it.
pub fn find_exchange(
    league: &str,
    name: &str,
) -> Result<Option<(&'static ExchangeType, Currency)>> {
    for kind in EXCHANGE_TYPES {
        let found = exchange_prices(league, kind)?
            .into_iter()
            .find(|c| fold(&c.name) == fold(name));

        if let Some(found) = found {
            return Ok(Some((kind, found)));
        }
    }

    Ok(None)
}

/// A name in lower case without accents, so that "oisin" finds "Oisín".
pub fn fold(text: &str) -> String {
    text.to_lowercase()
        .chars()
        .map(|c| match c {
            'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' => 'a',
            'è' | 'é' | 'ê' | 'ë' => 'e',
            'ì' | 'í' | 'î' | 'ï' => 'i',
            'ò' | 'ó' | 'ô' | 'õ' | 'ö' => 'o',
            'ù' | 'ú' | 'û' | 'ü' => 'u',
            'ñ' => 'n',
            'ç' => 'c',
            c => c,
        })
        .collect()
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UniquePrice {
    pub name: String,
    pub base_type: String,
    /// Price in divine orbs.
    #[serde(rename = "primaryValue")]
    pub divines: f64,
    pub listing_count: u32,
}

/// Every unique poe.ninja prices in the league.
pub fn unique_prices(league: &str) -> Result<Vec<UniquePrice>> {
    #[derive(Deserialize)]
    struct Overview {
        lines: Vec<UniquePrice>,
    }

    let mut prices = Vec::new();

    for kind in UNIQUE_TYPES {
        let url = format!(
            "{BASE_URL}/economy/stash/current/item/overview?league={}&type={kind}",
            encode(league)
        );
        let overview: Overview =
            serde_json::from_str(&cached_get(&format!("{league}-{kind}"), &url)?)?;
        prices.extend(overview.lines);
    }

    Ok(prices)
}

/// The price of a unique: the listing on the same base if poe.ninja has one
/// (a unique can come on several bases), else the cheapest one.
pub fn unique_price<'a>(
    prices: &'a [UniquePrice],
    name: &str,
    base: &str,
) -> Option<&'a UniquePrice> {
    let same_name = || prices.iter().filter(|p| p.name.eq_ignore_ascii_case(name));

    same_name()
        .find(|p| p.base_type.eq_ignore_ascii_case(base))
        .or_else(|| same_name().min_by(|a, b| a.divines.total_cmp(&b.divines)))
}

/// An amount of currency as the user writes it: `5` (divines), `5div`,
/// `300ex`, `20c`, `2 divine`.
#[derive(Debug, Clone, PartialEq)]
pub struct Price {
    pub amount: f64,
    /// A trade site currency id.
    pub currency: String,
}

impl std::str::FromStr for Price {
    type Err = String;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let text = text.trim().to_lowercase();
        let split = text
            .find(|c: char| !(c.is_ascii_digit() || c == '.'))
            .unwrap_or(text.len());
        let (number, unit) = text.split_at(split);
        let amount: f64 = number
            .parse()
            .map_err(|_| format!("'{text}' does not start with an amount"))?;
        let currency = match unit.trim() {
            "" | "d" | "div" | "divs" | "divine" | "divines" => "divine",
            "e" | "ex" | "exa" | "exalt" | "exalts" | "exalted" => "exalted",
            "c" | "chaos" => "chaos",
            other => return Err(format!("unknown currency '{other}': use div, ex or c")),
        };

        Ok(Self {
            amount,
            currency: currency.into(),
        })
    }
}

fn encode(text: &str) -> String {
    text.replace(' ', "%20")
}

/// A response from the disk cache when it is younger than the TTL, else from
/// the network. poe.ninja's API docs ask clients to revalidate rather than
/// refetch: an older copy is checked with its ETag, and an unchanged response
/// comes back as an empty 304. When the network fails, a stale cached copy is
/// still better than nothing.
fn cached_get(key: &str, url: &str) -> Result<String> {
    let path = cache_dir()?.join(format!("{}.json", key.replace([' ', '/'], "_")));
    cached_get_at(&path, url)
}

fn cached_get_at(path: &Path, url: &str) -> Result<String> {
    let etag_path = path.with_extension("etag");
    let age = fs::metadata(path)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|modified| SystemTime::now().duration_since(modified).ok());

    if age.is_some_and(|age| age < CACHE_TTL) {
        return Ok(fs::read_to_string(path)?);
    }

    let mut request = ninja::agent().get(url);

    // poe.ninja's ETags are weak and unquoted (`W/0e9f...`), and match only
    // when sent back exactly as they came.
    if path.exists()
        && let Ok(etag) = fs::read_to_string(&etag_path)
    {
        request = request.header("If-None-Match", etag.trim());
    }

    let fetched = request
        .call()
        .with_context(|| format!("requesting {url}"))
        .and_then(|mut response| {
            if response.status() == 304 {
                return Ok(None);
            }

            let etag = response
                .headers()
                .get("ETag")
                .and_then(|v| v.to_str().ok())
                .map(str::to_string);
            Ok(Some((response.body_mut().read_to_string()?, etag)))
        });

    match fetched {
        // Unchanged, so the cached copy is fresh for another TTL.
        Ok(None) => {
            fs::File::options()
                .write(true)
                .open(path)?
                .set_modified(SystemTime::now())?;
            Ok(fs::read_to_string(path)?)
        }
        Ok(Some((body, etag))) => {
            fs::write(path, &body)?;

            // A copy without an ETag must not be revalidated with an older one.
            match etag {
                Some(etag) => fs::write(&etag_path, etag)?,
                None => {
                    let _ = fs::remove_file(&etag_path);
                }
            }

            Ok(body)
        }
        Err(error) if path.exists() => {
            eprintln!("Using cached poe.ninja data; refreshing failed: {error:#}");
            Ok(fs::read_to_string(path)?)
        }
        Err(error) => Err(error),
    }
}

fn cache_dir() -> Result<PathBuf> {
    let dir = dirs::cache_dir()
        .context("cannot determine the user cache directory")?
        .join("poe2")
        .join("market");
    fs::create_dir_all(&dir)?;
    Ok(dir)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_prices() {
        let price = |text: &str| text.parse::<Price>().unwrap();

        assert_eq!(price("5").currency, "divine");
        assert_eq!(price("2.5div").amount, 2.5);
        assert_eq!(price("300ex").currency, "exalted");
        assert_eq!(price("20 c").currency, "chaos");
        assert!("ex".parse::<Price>().is_err());
        assert!("5 mirrors".parse::<Price>().is_err());
    }

    #[test]
    fn finds_exchange_types_by_any_name() {
        let id = |text: &str| ExchangeType::find(text).unwrap().id;

        assert_eq!(id("runes"), "Runes");
        assert_eq!(id("rune"), "Runes");
        assert_eq!(id("Soul Cores"), "SoulCores");
        assert_eq!(id("soul-core"), "SoulCores");
        assert_eq!(id("omens"), "Ritual");
        assert_eq!(id("ritual"), "Ritual");
        assert_eq!(id("catalysts"), "Breach");
        assert_eq!(id("breach-catalyst"), "Breach");
        assert_eq!(id("lineage-gems"), "LineageSupportGems");
        assert_eq!(id("lineage-support-gems"), "LineageSupportGems");
        assert_eq!(id("abyssal bones"), "Abyss");
        assert_eq!(id("forgemarks"), "Forgemarks");
        assert_eq!(id("forgemarks-and-bloodmarks"), "Forgemarks");
        assert_eq!(id("Forgemarks & Bloodmarks"), "Forgemarks");
        assert!(ExchangeType::find("").is_err());

        let error = ExchangeType::find("maps").unwrap_err();
        assert!(error.contains("soul-cores"), "{error}");
        assert!(error.contains("liquid-emotions"), "{error}");
        assert!(error.contains("forgemarks-and-bloodmarks"), "{error}");
    }

    #[test]
    fn parses_exchange_overviews() {
        let body = r#"{
            "core": { "primary": "divine" },
            "lines": [
                { "id": "adept-rune", "primaryValue": 0.05, "volumePrimaryValue": 1.0 },
                { "id": "aldurs-legacy", "primaryValue": 396.5 },
                { "id": "unnamed", "primaryValue": 1.5 }
            ],
            "items": [
                { "id": "adept-rune", "name": "Adept Rune", "category": "Runes" },
                { "id": "aldurs-legacy", "name": "Aldur's Legacy", "category": "Runes" }
            ]
        }"#;
        let prices = parse_exchange(body).unwrap();
        let names: Vec<&str> = prices.iter().map(|p| p.name.as_str()).collect();

        assert_eq!(names, ["Aldur's Legacy", "unnamed", "Adept Rune"]);
        assert_eq!(prices[0].divines, 396.5);
    }

    #[test]
    fn folds_accents() {
        assert_eq!(fold("Oisín's Oath"), "oisin's oath");
        assert_eq!(fold("oisin's oath"), fold("OISÍN'S OATH"));
    }

    #[test]
    fn prefers_the_same_base() {
        let price = |base: &str, divines: f64| UniquePrice {
            name: "Atziri's Step".into(),
            base_type: base.into(),
            divines,
            listing_count: 10,
        };
        let prices = [
            price("Runemastered Cinched Boots", 1.8),
            price("Cinched Boots", 0.01),
        ];

        assert_eq!(
            unique_price(&prices, "Atziri's Step", "Cinched Boots")
                .unwrap()
                .divines,
            0.01
        );
        assert_eq!(
            unique_price(&prices, "atziri's step", "Other Boots")
                .unwrap()
                .divines,
            0.01
        );
        assert!(unique_price(&prices, "Nope", "Cinched Boots").is_none());
    }

    #[test]
    fn revalidates_an_expired_copy_with_its_etag() {
        use std::io::{BufRead, BufReader, Write};
        use std::net::TcpListener;

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/overview", listener.local_addr().unwrap());
        // Answers with a body and an ETag, then with a 304, and hands back
        // each request's headers.
        let server = std::thread::spawn(move || {
            let mut requests = Vec::new();

            for response in [
                "HTTP/1.1 200 OK\r\nETag: W/0e9f\r\nContent-Length: 7\r\nConnection: close\r\n\r\n{\"a\":1}",
                "HTTP/1.1 304 Not Modified\r\nETag: W/0e9f\r\nConnection: close\r\n\r\n",
            ] {
                let (mut stream, _) = listener.accept().unwrap();
                let mut headers = Vec::new();

                for line in BufReader::new(stream.try_clone().unwrap()).lines() {
                    let line = line.unwrap();

                    if line.is_empty() {
                        break;
                    }

                    if let Some((name, value)) = line.split_once(": ") {
                        headers.push((name.to_ascii_lowercase(), value.to_string()));
                    }
                }

                stream.write_all(response.as_bytes()).unwrap();
                requests.push(headers);
            }

            requests
        });

        let dir = std::env::temp_dir().join(format!("poe2-market-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("overview.json");

        assert_eq!(cached_get_at(&path, &url).unwrap(), r#"{"a":1}"#);
        let expired = SystemTime::now() - CACHE_TTL - Duration::from_secs(60);
        fs::File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_modified(expired)
            .unwrap();
        assert_eq!(cached_get_at(&path, &url).unwrap(), r#"{"a":1}"#);
        let modified = fs::metadata(&path).unwrap().modified().unwrap();
        fs::remove_dir_all(&dir).unwrap();

        let requests = server.join().unwrap();
        let header = |request: usize, name: &str| {
            requests[request]
                .iter()
                .find(|(n, _)| n == name)
                .map(|(_, v)| v.as_str())
        };
        assert_eq!(header(0, "user-agent"), Some(crate::USER_AGENT));
        assert_eq!(header(0, "if-none-match"), None);
        assert_eq!(header(1, "if-none-match"), Some("W/0e9f"));
        // The unchanged copy counts as fresh again.
        assert!(modified > expired + Duration::from_secs(60));
    }
}
