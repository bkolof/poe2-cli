//! What the user adds to a PoB weighted trade search: stat groups, item
//! filters and the sort order, written into the trade site's query JSON.

use std::fmt;
use std::str::FromStr;

use anyhow::{Context, Result, anyhow, bail};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use crate::pob::model::{TradeStat, TradeWeight};

/// A minimum, a maximum or both: `25`, `25..`, `..30` or `25..30`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct Range {
    pub min: Option<f64>,
    pub max: Option<f64>,
}

impl FromStr for Range {
    type Err = anyhow::Error;

    fn from_str(text: &str) -> Result<Self> {
        let number = |part: &str| -> Result<Option<f64>> {
            let part = part.trim();

            if part.is_empty() {
                return Ok(None);
            }

            let value = part
                .parse()
                .with_context(|| format!("'{part}' is not a number"))?;
            Ok(Some(value))
        };
        let range = match text.split_once("..") {
            Some((min, max)) => Self {
                min: number(min)?,
                max: number(max)?,
            },
            None => Self {
                min: number(text)?,
                max: None,
            },
        };

        if range.min.is_none() && range.max.is_none() {
            bail!("'{text}' has neither a minimum nor a maximum");
        }

        Ok(range)
    }
}

impl fmt::Display for Range {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match (self.min, self.max) {
            (Some(min), Some(max)) => write!(f, "{min} to {max}"),
            (Some(min), None) => write!(f, ">= {min}"),
            (None, Some(max)) => write!(f, "<= {max}"),
            (None, None) => Ok(()),
        }
    }
}

impl Range {
    fn to_json(self) -> Value {
        let mut value = Map::new();

        if let Some(min) = self.min {
            value.insert("min".into(), json!(min));
        }

        if let Some(max) = self.max {
            value.insert("max".into(), json!(max));
        }

        Value::Object(value)
    }

    /// The range for a stat found by its opposite word, whose values are
    /// negative: reduced by at least 20 is increased by at most -20, and
    /// reduced by any amount is increased by at most 0.
    fn negated(self) -> Self {
        if self == Self::default() {
            return Self {
                min: None,
                max: Some(0.0),
            };
        }

        Self {
            min: self.max.map(|max| -max),
            max: self.min.map(|min| -min),
        }
    }
}

/// `--require "movement speed=25"`: a stat the item must have, within a range.
/// Without one, as for a timeless jewel's conqueror (`--require "Tecrod"`),
/// any value will do.
#[derive(Debug, Clone)]
pub struct Require {
    pub stat: String,
    pub range: Range,
}

impl FromStr for Require {
    type Err = anyhow::Error;

    fn from_str(text: &str) -> Result<Self> {
        let (stat, range) = match text.rsplit_once('=') {
            Some((stat, range)) => (stat, range.parse()?),
            None => (text, Range::default()),
        };
        Ok(Self {
            stat: stat.trim().into(),
            range,
        })
    }
}

/// `--count "2: fire resistance, cold resistance, lightning resistance"`: at
/// least that many of the stats.
#[derive(Debug, Clone)]
pub struct Count {
    pub min: u32,
    pub stats: Vec<String>,
}

impl FromStr for Count {
    type Err = anyhow::Error;

    fn from_str(text: &str) -> Result<Self> {
        let (min, stats) = text
            .split_once(':')
            .with_context(|| format!("'{text}' is not `count: stat, stat, ...`"))?;
        let min = min
            .trim()
            .parse()
            .with_context(|| format!("'{}' is not a whole number", min.trim()))?;
        Ok(Self {
            min,
            stats: list(stats)?,
        })
    }
}

/// `--sum "80: fire resistance=1, cold resistance=1"`: a weighted sum of
/// stats, with an optional minimum.
#[derive(Debug, Clone)]
pub struct Sum {
    pub min: Option<f64>,
    pub stats: Vec<(String, f64)>,
}

impl FromStr for Sum {
    type Err = anyhow::Error;

    fn from_str(text: &str) -> Result<Self> {
        let (min, stats) = match text.split_once(':') {
            Some((min, stats)) if min.trim().parse::<f64>().is_ok() => {
                (Some(min.trim().parse()?), stats)
            }
            _ => (None, text),
        };
        let stats = list(stats)?
            .into_iter()
            .map(|stat| {
                let (stat, weight) = stat
                    .rsplit_once('=')
                    .with_context(|| format!("'{stat}' is not `stat=weight`"))?;
                let weight = weight
                    .trim()
                    .parse()
                    .with_context(|| format!("'{}' is not a weight", weight.trim()))?;
                Ok((stat.trim().to_string(), weight))
            })
            .collect::<Result<_>>()?;
        Ok(Self { min, stats })
    }
}

fn list(text: &str) -> Result<Vec<String>> {
    let items: Vec<String> = text
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect();

    if items.is_empty() {
        bail!("no stats given");
    }

    Ok(items)
}

enum FilterKind {
    Range,
    Options(&'static [&'static str]),
    /// An option the site names, such as the item category `map.tablet`.
    AnyOption,
    Text,
}

const YES_NO: &[&str] = &["true", "false"];

/// The trade site's item filters, by id, with the filter group each is in.
const FILTERS: &[(&str, &str, FilterKind)] = &[
    ("category", "type_filters", FilterKind::AnyOption),
    (
        "rarity",
        "type_filters",
        FilterKind::Options(&[
            "normal",
            "magic",
            "rare",
            "unique",
            "uniquefoil",
            "nonunique",
            "any",
        ]),
    ),
    ("ilvl", "type_filters", FilterKind::Range),
    ("quality", "type_filters", FilterKind::Range),
    ("damage", "equipment_filters", FilterKind::Range),
    ("aps", "equipment_filters", FilterKind::Range),
    ("crit", "equipment_filters", FilterKind::Range),
    ("dps", "equipment_filters", FilterKind::Range),
    ("pdps", "equipment_filters", FilterKind::Range),
    ("edps", "equipment_filters", FilterKind::Range),
    ("reload_time", "equipment_filters", FilterKind::Range),
    ("ar", "equipment_filters", FilterKind::Range),
    ("ev", "equipment_filters", FilterKind::Range),
    ("es", "equipment_filters", FilterKind::Range),
    ("ward", "equipment_filters", FilterKind::Range),
    ("block", "equipment_filters", FilterKind::Range),
    ("spirit", "equipment_filters", FilterKind::Range),
    ("rune_sockets", "equipment_filters", FilterKind::Range),
    (
        "total_augment_sockets",
        "equipment_filters",
        FilterKind::Range,
    ),
    ("lvl", "req_filters", FilterKind::Range),
    ("str", "req_filters", FilterKind::Range),
    ("dex", "req_filters", FilterKind::Range),
    ("int", "req_filters", FilterKind::Range),
    ("map_tier", "map_filters", FilterKind::Range),
    ("map_packsize", "map_filters", FilterKind::Range),
    ("map_iir", "map_filters", FilterKind::Range),
    ("map_magic_monsters", "map_filters", FilterKind::Range),
    ("map_rare_monsters", "map_filters", FilterKind::Range),
    ("map_revives", "map_filters", FilterKind::Range),
    ("map_bonus", "map_filters", FilterKind::Range),
    ("map_gold", "map_filters", FilterKind::Range),
    ("map_experience", "map_filters", FilterKind::Range),
    ("identified", "misc_filters", FilterKind::Options(YES_NO)),
    (
        "fractured_item",
        "misc_filters",
        FilterKind::Options(YES_NO),
    ),
    ("corrupted", "misc_filters", FilterKind::Options(YES_NO)),
    (
        "twice_corrupted",
        "misc_filters",
        FilterKind::Options(YES_NO),
    ),
    ("sanctified", "misc_filters", FilterKind::Options(YES_NO)),
    ("mutated", "misc_filters", FilterKind::Options(YES_NO)),
    ("veiled", "misc_filters", FilterKind::Options(YES_NO)),
    ("desecrated", "misc_filters", FilterKind::Options(YES_NO)),
    ("crafted", "misc_filters", FilterKind::Options(YES_NO)),
    ("foreseeing", "misc_filters", FilterKind::Options(YES_NO)),
    ("mirrored", "misc_filters", FilterKind::Options(YES_NO)),
    ("account", "trade_filters", FilterKind::Text),
    ("collapse", "trade_filters", FilterKind::Options(&["true"])),
    (
        "indexed",
        "trade_filters",
        FilterKind::Options(&[
            "1hour", "3hours", "12hours", "1day", "3days", "1week", "2weeks", "1month", "2months",
        ]),
    ),
    (
        "sale_type",
        "trade_filters",
        FilterKind::Options(&["any", "priced_with_info", "unpriced"]),
    ),
];

/// `--filter ilvl=80`: one of the trade site's item filters.
#[derive(Debug, Clone)]
pub struct Filter {
    /// As the user wrote it, for display.
    pub text: String,
    group: &'static str,
    id: &'static str,
    /// The filter's JSON, or None to remove it (`rarity=any`).
    value: Option<Value>,
}

impl Filter {
    /// Whether it names the item category, which is enough to search by
    /// without a name or base.
    pub fn is_category(&self) -> bool {
        self.id == "category"
    }

    /// The site's id of the filter, such as `ilvl`.
    pub fn id(&self) -> &'static str {
        self.id
    }
}

impl FromStr for Filter {
    type Err = anyhow::Error;

    fn from_str(text: &str) -> Result<Self> {
        let (key, value) = text
            .split_once('=')
            .with_context(|| format!("'{text}' is not `filter=value`"))?;
        let (key, value) = (key.trim(), value.trim());
        let (id, group, kind) = FILTERS.iter().find(|(id, ..)| *id == key).ok_or_else(|| {
            let ids: Vec<&str> = FILTERS.iter().map(|(id, ..)| *id).collect();
            anyhow!("unknown filter '{key}'; filters: {}", ids.join(", "))
        })?;
        let value = match kind {
            FilterKind::Range => Some(value.parse::<Range>()?.to_json()),
            FilterKind::Options(options) => {
                if !options.contains(&value) {
                    bail!("{id} is one of {}", options.join(", "));
                }

                (value != "any").then(|| json!({ "option": value }))
            }
            FilterKind::AnyOption => Some(json!({ "option": value })),
            FilterKind::Text => Some(json!({ "input": value })),
        };
        Ok(Self {
            text: text.trim().into(),
            group,
            id,
            value,
        })
    }
}

/// `--sort`: which listings the trade site returns first, and so which get
/// fetched and calculated.
#[derive(Debug, Clone, PartialEq)]
pub enum Sort {
    /// PoB's weighted sum, highest first.
    Pob,
    /// Cheapest first.
    Price,
    /// A `--sum` group, highest first, counted from 1.
    Sum(usize),
    /// One stat, highest first.
    Stat(String),
}

impl FromStr for Sort {
    type Err = anyhow::Error;

    fn from_str(text: &str) -> Result<Self> {
        let text = text.trim();

        if let Some(index) = text.strip_prefix("sum:") {
            let index = index
                .trim()
                .parse()
                .ok()
                .filter(|i| *i > 0)
                .with_context(|| format!("'{index}' is not a --sum number, counted from 1"))?;
            return Ok(Self::Sum(index));
        }

        if let Some(stat) = text.strip_prefix("stat:") {
            return Ok(Self::Stat(stat.trim().into()));
        }

        match text {
            "pob" => Ok(Self::Pob),
            "price" => Ok(Self::Price),
            _ => bail!("sort by pob, price, sum:N or stat:TEXT"),
        }
    }
}

/// Everything the user adds to a search.
#[derive(Debug, Clone, Default)]
pub struct Additions {
    pub require: Vec<Require>,
    pub exclude: Vec<String>,
    pub count: Vec<Count>,
    pub sum: Vec<Sum>,
    pub filter: Vec<Filter>,
    /// Default: PoB's weighted sum, or the price without it.
    pub sort: Option<Sort>,
    /// Replaces PoB's minimum for its weighted sum.
    pub min_weight: Option<f64>,
    /// Raw query JSON merged in last.
    pub raw: Option<Value>,
}

/// A stat group added to the query, for display, also from a saved scan.
#[derive(Debug, Serialize, Deserialize)]
pub struct Group {
    #[serde(rename = "type")]
    pub kind: String,
    #[serde(flatten)]
    pub range: Range,
    pub stats: Vec<GroupStat>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct GroupStat {
    pub id: String,
    /// Other trade stats with the same text, which any of may stand in for it:
    /// e.g. two "+# to Spirit" stats that different mods roll.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub alternatives: Vec<String>,
    pub text: String,
    #[serde(flatten)]
    pub range: Range,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub weight: Option<f64>,
    /// Found by the opposite word of the text given, so the range and weight
    /// are the given ones negated.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub negated: bool,
}

/// The finished query and what went into it.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Search {
    pub query: Value,
    /// PoB's weights that fit alongside the additions.
    pub weights: Vec<TradeWeight>,
    /// How many of PoB's least important weights were left out to fit.
    pub dropped_weights: usize,
    /// The minimum for PoB's weighted sum.
    pub min_weight: Option<f64>,
    pub groups: Vec<Group>,
    pub filters: Vec<String>,
    pub sort: String,
    /// What poe2 added to the search on its own, and why.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<String>,
}

impl Additions {
    /// Write the additions into a query: PoB's weighted one, whose weights
    /// are given, or one from `item_query`. `resolve` finds a trade stat by
    /// text.
    pub fn apply(
        &self,
        base_query: &str,
        weights: Vec<TradeWeight>,
        resolve: impl Fn(&str) -> Result<Vec<TradeStat>>,
    ) -> Result<Search> {
        let weighted = !weights.is_empty();
        let mut query: Value =
            serde_json::from_str(base_query).context("PoB generated an invalid query")?;
        let groups = self.groups(&resolve)?;
        let stats = query["query"]["stats"]
            .as_array_mut()
            .context("PoB's query has no stat groups")?;
        // PoB's own group of required stats is empty: the additions replace it.
        stats.retain(|g| g["filters"].as_array().is_some_and(|f| !f.is_empty()));

        if let Some(min) = self.min_weight {
            if !weighted {
                bail!(
                    "--min-weight applies to PoB's weighted sum, which a search by name or base has not"
                );
            }

            stats[0]["value"] = json!({ "min": min });
        }

        let min_weight = weighted
            .then(|| stats[0]["value"]["min"].as_f64())
            .flatten();

        for group in &groups {
            stats.extend(group_json(group));
        }

        for filter in &self.filter {
            let filters = &mut query["query"]["filters"][filter.group]["filters"];

            match &filter.value {
                Some(value) => filters[filter.id] = value.clone(),
                None => {
                    if let Some(filters) = filters.as_object_mut() {
                        filters.remove(filter.id);
                    }
                }
            }
        }

        let sort = self
            .sort
            .clone()
            .unwrap_or(if weighted { Sort::Pob } else { Sort::Price });
        query["sort"] = match &sort {
            Sort::Pob if !weighted => {
                bail!("a search by name or base has no PoB weights to sort by")
            }
            Sort::Pob => json!({ "statgroup.0": "desc" }),
            Sort::Price => json!({ "price": "asc" }),
            // The site numbers only the weighted sums; PoB's comes first.
            Sort::Sum(n) => {
                if *n > self.sum.len() {
                    bail!("there is no --sum number {n}");
                }

                json!({ format!("statgroup.{}", n - 1 + usize::from(weighted)): "desc" })
            }
            Sort::Stat(text) => {
                let stats = resolve(text)?;

                // Alternatives are summed in a weighted group after the others.
                if stats.len() > 1 {
                    json!({ format!("statgroup.{}", usize::from(weighted) + self.sum.len()): "desc" })
                } else {
                    let stat = stats
                        .first()
                        .with_context(|| format!("no trade site stat matches '{text}'"))?;
                    // The most reduced is the lowest value of the increased stat.
                    let order = if stat.negated { "asc" } else { "desc" };
                    json!({ format!("stat.{}", stat.id): order })
                }
            }
        };

        if let Some(raw) = &self.raw {
            merge(&mut query, raw);
        }

        Ok(Search {
            query,
            weights,
            dropped_weights: 0,
            min_weight,
            groups,
            filters: self.filter.iter().map(|f| f.text.clone()).collect(),
            sort: sort_name(&sort),
            notes: Vec::new(),
        })
    }

    fn groups(&self, resolve: &impl Fn(&str) -> Result<Vec<TradeStat>>) -> Result<Vec<Group>> {
        let stat = |text: &str, range: Range, weight: Option<f64>| -> Result<GroupStat> {
            let mut found = resolve(text)?.into_iter();
            let best = found
                .next()
                .with_context(|| format!("no trade site stat matches '{text}'"))?;
            let (range, weight) = match (best.negated, weight) {
                (false, _) => (range, weight),
                (true, Some(weight)) => (range, Some(-weight)),
                (true, None) => (range.negated(), None),
            };
            Ok(GroupStat {
                id: best.id,
                alternatives: found.map(|s| s.id).collect(),
                text: best.text,
                range,
                weight,
                negated: best.negated,
            })
        };
        let mut groups = Vec::new();

        if !self.require.is_empty() {
            groups.push(Group {
                kind: "and".into(),
                range: Range::default(),
                stats: self
                    .require
                    .iter()
                    .map(|r| stat(&r.stat, r.range, None))
                    .collect::<Result<_>>()?,
            });
        }

        if !self.exclude.is_empty() {
            groups.push(Group {
                kind: "not".into(),
                range: Range::default(),
                stats: self
                    .exclude
                    .iter()
                    .map(|text| stat(text, Range::default(), None))
                    .collect::<Result<_>>()?,
            });
        }

        for count in &self.count {
            groups.push(Group {
                kind: "count".into(),
                range: Range {
                    min: Some(count.min.into()),
                    max: None,
                },
                stats: count
                    .stats
                    .iter()
                    .map(|text| stat(text, Range::default(), None))
                    .collect::<Result<_>>()?,
            });
        }

        for sum in &self.sum {
            groups.push(Group {
                kind: "weight".into(),
                range: Range {
                    min: sum.min,
                    max: None,
                },
                stats: sum
                    .stats
                    .iter()
                    .map(|(text, weight)| stat(text, Range::default(), Some(*weight)))
                    .collect::<Result<_>>()?,
            });
        }

        // The site sorts only by stats the query has; an `if` group adds one
        // without filtering on it. PoB's weights do not count, as a search the
        // site finds too complex is retried with fewer of them.
        if let Some(Sort::Stat(text)) = &self.sort {
            let sorted = stat(text, Range::default(), None)?;
            let present = groups
                .iter()
                .flat_map(|g| &g.stats)
                .any(|s| s.id == sorted.id);

            if !sorted.alternatives.is_empty() {
                // The site sorts by one stat; a sum of the alternatives is the
                // value of whichever an item has.
                groups.push(Group {
                    kind: "weight".into(),
                    range: Range::default(),
                    stats: vec![GroupStat {
                        weight: Some(if sorted.negated { -1.0 } else { 1.0 }),
                        ..sorted
                    }],
                });
            } else if !present {
                groups.push(Group {
                    kind: "if".into(),
                    range: Range::default(),
                    stats: vec![sorted],
                });
            }
        }

        Ok(groups)
    }
}

impl Search {
    /// Whether the site returns the cheapest listings first.
    pub fn by_price(&self) -> bool {
        self.query["sort"].get("price").is_some()
    }

    /// Keep only PoB's `keep` most important weights.
    pub fn keep_weights(&mut self, keep: usize) {
        self.dropped_weights += self.weights.len().saturating_sub(keep);
        self.weights.truncate(keep);

        if let Some(filters) = self.query["query"]["stats"][0]["filters"].as_array_mut() {
            filters.truncate(keep);
        }
    }
}

/// A search for a unique by name or for an item type (a base, gem, rune, ...),
/// without PoB's weights: capped in price (exalted orb equivalents) and, for
/// a build, in the level to wear it.
pub fn item_query(
    status: &str,
    name: Option<&str>,
    base: Option<&str>,
    max_exalted: f64,
    max_level: Option<u32>,
) -> String {
    let mut query = json!({
        "query": {
            "status": { "option": status },
            "stats": [],
            "filters": {
                "trade_filters": { "filters": { "price": { "max": max_exalted } } },
            },
        },
    });

    if let Some(level) = max_level {
        query["query"]["filters"]["req_filters"]["filters"]["lvl"] = json!({ "max": level });
    }

    if let Some(name) = name {
        query["query"]["name"] = json!(name);
    }

    if let Some(base) = base {
        query["query"]["type"] = json!(base);
    }

    query.to_string()
}

/// A group's stat groups in the query: usually one, but an `and` group
/// cannot say "either", so a stat with alternatives needs any one of them in
/// a group of its own.
fn group_json(group: &Group) -> Vec<Value> {
    let filters = |s: &GroupStat| -> Vec<Value> {
        let mut value = s.range.to_json();

        if let Some(weight) = s.weight {
            value["weight"] = json!(weight);
        }

        std::iter::once(&s.id)
            .chain(&s.alternatives)
            .map(|id| json!({ "id": id, "value": value }))
            .collect()
    };
    let group_of = |kind: &str, range: Value, stats: Vec<Value>| json!({ "type": kind, "value": range, "filters": stats });

    if group.kind != "and" {
        let stats = group.stats.iter().flat_map(filters).collect();
        return vec![group_of(&group.kind, group.range.to_json(), stats)];
    }

    let (single, several): (Vec<&GroupStat>, Vec<&GroupStat>) =
        group.stats.iter().partition(|s| s.alternatives.is_empty());
    let mut groups = Vec::new();

    if !single.is_empty() {
        let stats = single.into_iter().flat_map(filters).collect();
        groups.push(group_of("and", json!({}), stats));
    }

    for s in several {
        groups.push(group_of("count", json!({ "min": 1 }), filters(s)));
    }

    groups
}

fn sort_name(sort: &Sort) -> String {
    match sort {
        Sort::Pob => "PoB's weighted sum".into(),
        Sort::Price => "price".into(),
        Sort::Sum(n) => format!("weighted sum {n}"),
        Sort::Stat(text) => text.clone(),
    }
}

/// Merge `extra` into `base`: objects key by key, arrays appended, anything
/// else replaced.
fn merge(base: &mut Value, extra: &Value) {
    match (base, extra) {
        (Value::Object(base), Value::Object(extra)) => {
            for (key, value) in extra {
                merge(base.entry(key).or_insert(Value::Null), value);
            }
        }
        (Value::Array(base), Value::Array(extra)) => base.extend(extra.iter().cloned()),
        (base, extra) => *base = extra.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const POB_QUERY: &str = r#"{
        "query": {
            "filters": {"type_filters": {"filters": {"category": {"option": "armour.boots"}, "rarity": {"option": "nonunique"}}}},
            "status": {"option": "securable"},
            "stats": [
                {"type": "weight", "value": {"min": 10}, "filters": [
                    {"id": "pseudo.life", "value": {"weight": 2}},
                    {"id": "pseudo.fire", "value": {"weight": 1}}
                ]},
                {"type": "and", "filters": []}
            ]
        },
        "sort": {"statgroup.0": "desc"},
        "engine": "new"
    }"#;

    fn weights() -> Vec<TradeWeight> {
        ["pseudo.life", "pseudo.fire"]
            .iter()
            .map(|id| TradeWeight {
                id: (*id).into(),
                text: None,
                weight: 1.0,
            })
            .collect()
    }

    fn resolve(text: &str) -> Result<Vec<TradeStat>> {
        let stat = |id: String| TradeStat {
            id,
            text: text.into(),
            kind: "explicit".into(),
            negated: false,
        };

        // The site has only the increased stat; a reduction is negative.
        if text == "reduced charges per use" {
            return Ok(vec![TradeStat {
                negated: true,
                ..stat("explicit.stat_388617051".into())
            }]);
        }

        // Two stats share this text, as the two "+# to Spirit" stats do.
        if text == "spirit" {
            return Ok(vec![
                stat("explicit.spirit_a".into()),
                stat("explicit.spirit_b".into()),
            ]);
        }

        // A timeless jewel's conqueror is an option of its stat, in the id.
        if text == "Tecrod" {
            return Ok(vec![stat("explicit.stat_3418580811|27".into())]);
        }

        Ok(vec![stat(format!("pseudo.{}", text.replace(' ', "_")))])
    }

    #[test]
    fn parses_ranges() {
        let range = |text: &str| text.parse::<Range>().unwrap();
        assert_eq!(
            range("25"),
            Range {
                min: Some(25.0),
                max: None
            }
        );
        assert_eq!(
            range("25.."),
            Range {
                min: Some(25.0),
                max: None
            }
        );
        assert_eq!(
            range("..30"),
            Range {
                min: None,
                max: Some(30.0)
            }
        );
        assert_eq!(
            range("2.5..30"),
            Range {
                min: Some(2.5),
                max: Some(30.0)
            }
        );
        assert!("..".parse::<Range>().is_err());
        assert!("lots".parse::<Range>().is_err());
    }

    #[test]
    fn parses_stat_options() {
        let require: Require = "movement speed=25..35".parse().unwrap();
        assert_eq!(require.stat, "movement speed");
        assert_eq!(require.range.max, Some(35.0));

        let count: Count = "2: fire resistance, cold resistance,".parse().unwrap();
        assert_eq!((count.min, count.stats.len()), (2, 2));

        let sum: Sum = "80: fire resistance=1, life=0.5".parse().unwrap();
        assert_eq!(sum.min, Some(80.0));
        assert_eq!(sum.stats[1], ("life".into(), 0.5));
        let sum: Sum = "fire resistance=1".parse().unwrap();
        assert_eq!(sum.min, None);

        assert!("ilvl=80..".parse::<Filter>().is_ok());
        assert!("corrupted=maybe".parse::<Filter>().is_err());
        assert!("colour=red".parse::<Filter>().is_err());

        let tier: Filter = "map_tier=15..16".parse().unwrap();
        assert_eq!(
            (tier.group, tier.value),
            ("map_filters", Some(json!({ "min": 15.0, "max": 16.0 })))
        );
        let category: Filter = "category=map.tablet".parse().unwrap();
        assert!(category.is_category());
        assert_eq!(category.value, Some(json!({ "option": "map.tablet" })));

        assert_eq!("sum:2".parse::<Sort>().unwrap(), Sort::Sum(2));
        assert!("sum:0".parse::<Sort>().is_err());
        assert_eq!(
            "stat: life".parse::<Sort>().unwrap(),
            Sort::Stat("life".into())
        );
    }

    #[test]
    fn requires_a_stat_at_any_value() {
        let require: Require = "Tecrod".parse().unwrap();
        assert_eq!(require.stat, "Tecrod");
        assert_eq!(require.range, Range::default());

        let additions = Additions {
            require: vec![require],
            ..Default::default()
        };
        let search = additions.apply(POB_QUERY, weights(), resolve).unwrap();
        assert_eq!(
            search.query["query"]["stats"][1],
            json!({ "type": "and", "value": {}, "filters": [
                { "id": "explicit.stat_3418580811|27", "value": {} },
            ] })
        );
    }

    #[test]
    fn writes_the_additions_into_the_query() {
        let additions = Additions {
            require: vec!["movement speed=25".parse().unwrap()],
            exclude: vec!["chaos resistance".into()],
            sum: vec!["60: fire=1, cold=1".parse().unwrap()],
            filter: vec![
                "ilvl=80..".parse().unwrap(),
                "rarity=any".parse().unwrap(),
                "corrupted=false".parse().unwrap(),
            ],
            sort: Some(Sort::Sum(1)),
            min_weight: Some(0.0),
            raw: Some(
                json!({ "query": { "filters": { "trade_filters": { "filters": { "collapse": { "option": "true" } } } } } }),
            ),
            ..Default::default()
        };
        let search = additions.apply(POB_QUERY, weights(), resolve).unwrap();
        let q = &search.query;

        let types: Vec<&str> = q["query"]["stats"]
            .as_array()
            .unwrap()
            .iter()
            .map(|g| g["type"].as_str().unwrap())
            .collect();
        assert_eq!(types, ["weight", "and", "not", "weight"]);
        assert_eq!(q["query"]["stats"][0]["value"]["min"], 0.0);
        assert_eq!(
            q["query"]["stats"][1]["filters"][0],
            json!({ "id": "pseudo.movement_speed", "value": { "min": 25.0 } })
        );
        assert_eq!(q["query"]["stats"][3]["value"]["min"], 60.0);
        assert_eq!(q["sort"], json!({ "statgroup.1": "desc" }));

        let type_filters = &q["query"]["filters"]["type_filters"]["filters"];
        assert_eq!(type_filters["ilvl"], json!({ "min": 80.0 }));
        assert!(type_filters.get("rarity").is_none());
        assert_eq!(type_filters["category"]["option"], "armour.boots");
        assert_eq!(
            q["query"]["filters"]["misc_filters"]["filters"]["corrupted"]["option"],
            "false"
        );
        assert_eq!(
            q["query"]["filters"]["trade_filters"]["filters"]["collapse"]["option"],
            "true"
        );
    }

    #[test]
    fn sorting_by_a_stat_keeps_it_in_the_query() {
        let by = |text: &str| Additions {
            sort: Some(Sort::Stat(text.into())),
            ..Default::default()
        };

        // Life is one of PoB's weights, which a retry may drop.
        let mut search = by("life").apply(POB_QUERY, weights(), resolve).unwrap();
        search.keep_weights(0);
        assert_eq!(search.query["query"]["stats"][1]["type"], "if");
        assert_eq!(
            search.query["query"]["stats"][1]["filters"][0]["id"],
            "pseudo.life"
        );
        assert_eq!(search.query["sort"], json!({ "stat.pseudo.life": "desc" }));

        let search = by("rarity").apply(POB_QUERY, weights(), resolve).unwrap();
        assert_eq!(search.query["query"]["stats"][1]["type"], "if");

        // Stats sharing a text are summed, and the sum is sorted by.
        let search = by("spirit").apply(POB_QUERY, weights(), resolve).unwrap();
        let group = &search.query["query"]["stats"][1];
        assert_eq!(group["type"], "weight");
        assert_eq!(group["filters"].as_array().unwrap().len(), 2);
        assert_eq!(search.query["sort"], json!({ "statgroup.1": "desc" }));
    }

    #[test]
    fn accepts_any_stat_sharing_a_text() {
        let additions = Additions {
            require: vec!["spirit=40".parse().unwrap(), "life=80".parse().unwrap()],
            exclude: vec!["spirit".into()],
            ..Default::default()
        };
        let search = additions.apply(POB_QUERY, weights(), resolve).unwrap();
        let stats = search.query["query"]["stats"].as_array().unwrap();
        let types: Vec<&str> = stats.iter().map(|g| g["type"].as_str().unwrap()).collect();

        assert_eq!(types, ["weight", "and", "count", "not"]);
        assert_eq!(stats[1]["filters"][0]["id"], "pseudo.life");
        assert_eq!(
            stats[2],
            json!({ "type": "count", "value": { "min": 1 }, "filters": [
                { "id": "explicit.spirit_a", "value": { "min": 40.0 } },
                { "id": "explicit.spirit_b", "value": { "min": 40.0 } },
            ] })
        );
        assert_eq!(stats[3]["filters"].as_array().unwrap().len(), 2);
    }

    #[test]
    fn drops_the_least_important_weights() {
        let mut search = Additions::default()
            .apply(POB_QUERY, weights(), resolve)
            .unwrap();
        search.keep_weights(1);

        assert_eq!(search.dropped_weights, 1);
        assert_eq!(search.weights[0].id, "pseudo.life");
        assert_eq!(
            search.query["query"]["stats"][0]["filters"],
            json!([{ "id": "pseudo.life", "value": { "weight": 2 } }])
        );
    }

    #[test]
    fn sorting_by_a_missing_sum_is_an_error() {
        let additions = Additions {
            sort: Some(Sort::Sum(1)),
            ..Default::default()
        };
        assert!(additions.apply(POB_QUERY, weights(), resolve).is_err());
    }

    #[test]
    fn searches_by_name_without_pob_weights() {
        let query = item_query(
            "securable",
            Some("Atziri's Step"),
            Some("Cinched Boots"),
            500.0,
            Some(80),
        );
        let additions = Additions {
            sum: vec!["fire=1".parse().unwrap()],
            ..Default::default()
        };
        let search = additions.apply(&query, Vec::new(), resolve).unwrap();

        assert_eq!(search.query["query"]["name"], "Atziri's Step");
        assert_eq!(search.query["query"]["type"], "Cinched Boots");
        assert_eq!(
            search.query["query"]["filters"]["req_filters"]["filters"]["lvl"],
            json!({ "max": 80 })
        );
        assert_eq!(search.query["sort"], json!({ "price": "asc" }));
        assert_eq!(search.min_weight, None);
        assert!(search.by_price());

        let by_sum = Additions {
            sort: Some(Sort::Sum(1)),
            ..additions.clone()
        };
        let search = by_sum.apply(&query, Vec::new(), resolve).unwrap();
        assert_eq!(search.query["sort"], json!({ "statgroup.0": "desc" }));
        // Listings then stay in the order of the sum.
        assert!(!search.by_price());

        let by_pob = Additions {
            sort: Some(Sort::Pob),
            ..Default::default()
        };
        assert!(by_pob.apply(&query, Vec::new(), resolve).is_err());
        let min_weight = Additions {
            min_weight: Some(1.0),
            ..Default::default()
        };
        assert!(min_weight.apply(&query, Vec::new(), resolve).is_err());
    }

    #[test]
    fn searches_a_type_without_a_build() {
        let query = item_query("securable", None, Some("Oisín's Oath"), 1e7, None);
        let additions = Additions {
            filter: vec!["corrupted=false".parse().unwrap()],
            ..Default::default()
        };
        let search = additions.apply(&query, Vec::new(), resolve).unwrap();
        let q = &search.query["query"];

        assert_eq!(q["type"], "Oisín's Oath");
        assert!(q.get("name").is_none());
        assert_eq!(q["status"]["option"], "securable");
        assert!(q["filters"].get("req_filters").is_none());
        assert_eq!(
            q["filters"]["misc_filters"]["filters"]["corrupted"],
            json!({ "option": "false" })
        );
        assert_eq!(search.query["sort"], json!({ "price": "asc" }));
    }

    #[test]
    fn negates_the_range_of_an_opposite_stat() {
        let range = |text: &str| text.parse::<Range>().unwrap().negated();
        // Reduced by at least 20 is increased by at most -20.
        assert_eq!(
            range("20"),
            Range {
                min: None,
                max: Some(-20.0)
            }
        );
        assert_eq!(
            range("..30"),
            Range {
                min: Some(-30.0),
                max: None
            }
        );
        assert_eq!(
            range("10..20"),
            Range {
                min: Some(-20.0),
                max: Some(-10.0)
            }
        );
        // Any reduction at all.
        assert_eq!(
            Range::default().negated(),
            Range {
                min: None,
                max: Some(0.0)
            }
        );
    }

    #[test]
    fn searches_a_reduced_stat_as_negative_values() {
        let text = "reduced charges per use";
        let additions = Additions {
            require: vec![format!("{text}=20").parse().unwrap()],
            count: vec![format!("1: {text}").parse().unwrap()],
            exclude: vec![text.into()],
            sum: vec![format!("{text}=2").parse().unwrap()],
            ..Default::default()
        };
        let search = additions.apply(POB_QUERY, weights(), resolve).unwrap();
        let stats = &search.query["query"]["stats"];
        let filter = |group: usize| &stats[group]["filters"][0];

        assert_eq!(filter(1)["id"], "explicit.stat_388617051");
        assert_eq!(filter(1)["value"], json!({ "max": -20.0 }));
        assert_eq!(filter(2)["value"], json!({ "max": 0.0 }));
        assert_eq!(filter(3)["value"], json!({ "max": 0.0 }));
        assert_eq!(filter(4)["value"], json!({ "weight": -2.0 }));
        assert!(search.groups[0].stats[0].negated);

        let sorted = Additions {
            sort: Some(Sort::Stat(text.into())),
            ..Default::default()
        };
        let search = sorted.apply(POB_QUERY, weights(), resolve).unwrap();
        assert_eq!(
            search.query["sort"],
            json!({ "stat.explicit.stat_388617051": "asc" })
        );
    }
}
