//! `poe2 craft`: where a mod comes from for a slot, whether the equipped
//! item can take it, and what buying the finished item or a crafting base
//! costs.

use std::collections::BTreeSet;

use anyhow::Result;
use poe2::market::{self, EXCHANGE_TYPES, Rates};
use poe2::pob::Pob;
use poe2::pob::model::{Craft, Impact, ModSource};
use poe2::trade::price::{self, Offer};
use poe2::trade::query::{self, Additions, Filter, Range, Require};
use poe2::trade::{self, Total};
use serde::Serialize;

use crate::{Rank, TradeArgs, TradeMarket, resolve_stat, status_id};

/// How many of the cheapest listings the text output shows per search.
const SHOWN: usize = 5;

/// The market side of a craft: the finished item and a base to craft on,
/// cheapest first, and poe.ninja's prices for the currency involved.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CraftMarket {
    pub league: String,
    /// The trade stat searched for, when the text matches one mod.
    pub stat: Option<String>,
    /// Why there are no searches, when there are none.
    pub skipped: Option<String>,
    pub finished: Option<Found>,
    pub base: Option<Found>,
    pub currency: Vec<CurrencyPrice>,
}

/// A trade search and its cheapest listings.
#[derive(Debug, Serialize)]
pub struct Found {
    pub url: String,
    pub total: Option<Total>,
    /// What the search asked for, for display.
    pub wanted: Vec<String>,
    pub offers: Vec<Offer>,
}

#[derive(Debug, Serialize)]
pub struct CurrencyPrice {
    pub name: String,
    pub divines: f64,
    /// poe.ninja's exchange type.
    pub exchange: &'static str,
    /// "PoB's essence data", or "poe.ninja's list" for what PoB does not know.
    pub matched_by: &'static str,
}

/// The one trade stat the matching affix mods share, with the mods that
/// have it; an error message when they have none or several.
fn target(craft: &Craft) -> Result<(String, Vec<&ModSource>), String> {
    let affixes = || {
        craft
            .sources
            .iter()
            .filter(|s| matches!(s.kind.as_str(), "tier" | "essence" | "desecrated"))
    };
    let stats: BTreeSet<&str> = affixes().filter_map(|s| s.trade_stat.as_deref()).collect();

    match stats.len() {
        0 => Err(
            "no mod the item gains as an affix matches, so there is nothing to search for".into(),
        ),
        1 => {
            let stat = stats.into_iter().next().unwrap_or_default().to_string();
            let sources = affixes()
                .filter(|s| s.trade_stat.as_deref() == Some(stat.as_str()))
                .collect();
            Ok((stat, sources))
        }
        _ => {
            let lines: BTreeSet<String> = affixes().map(|s| s.lines.join(" / ")).collect();
            Err(format!(
                "several mods match, so --mod needs to be narrowed to one to search the market: {}",
                lines.into_iter().collect::<Vec<_>>().join("; ")
            ))
        }
    }
}

/// Search the trade site for the finished item and for a crafting base, and
/// price the currency involved on poe.ninja.
pub fn market(
    pob: &Pob,
    craft: &Craft,
    require: &[Require],
    trade: &TradeArgs,
    market: &TradeMarket,
) -> Result<CraftMarket> {
    let currency = currency(craft, &market.league)?;
    let mut result = CraftMarket {
        league: market.league.clone(),
        stat: None,
        skipped: None,
        finished: None,
        base: None,
        currency,
    };
    let (stat, sources) = match (target(craft), &craft.category) {
        (Ok(target), Some(_)) => target,
        (Err(reason), _) => {
            result.skipped = Some(reason);
            return Ok(result);
        }
        (_, None) => {
            result.skipped = Some(format!("the trade site has no category for {}", craft.base));
            return Ok(result);
        }
    };
    let category = craft.category.clone().unwrap_or_default();
    let client = trade::Client::new()?;
    let resolve = |text: &str| resolve_stat(pob, text);
    let search = |additions: Additions| -> Result<query::Search> {
        let base = query::item_query(
            status_id(trade.status),
            None,
            None,
            market.max_exalted()?,
            None,
        );
        additions.apply(&base, Vec::new(), resolve)
    };
    let raw = serde_json::json!({ "query": { "filters": { "type_filters": { "filters": {
        "category": { "option": category },
    } } } } });

    // The finished item: the mod and the other stats wanted.
    let mut wanted_stats = require.to_vec();
    wanted_stats.push(finished_require(&stat, sources[0]));
    let finished = search(Additions {
        require: wanted_stats,
        filter: vec!["rarity=nonunique".parse()?],
        raw: Some(raw.clone()),
        ..Default::default()
    })?;
    let mut wanted = vec![finished_wanted(&category, sources[0])];
    wanted.extend(require.iter().map(|r| r.stat.clone()));
    result.finished = Some(find(
        pob,
        &client,
        market,
        finished,
        None,
        trade.fetch,
        wanted,
    )?);

    // A base to craft on: the other stats wanted, a free affix of the mod's
    // kind, enough item level, and a base that can roll it.
    let affix = sources[0]
        .affix
        .as_deref()
        .unwrap_or("Suffix")
        .to_lowercase();
    let level = sources
        .iter()
        .filter(|s| s.kind != "essence")
        .filter_map(|s| s.level)
        .min();
    let bases: BTreeSet<&str> = sources
        .iter()
        .flat_map(|s| s.bases.iter().map(String::as_str))
        .collect();
    let mut open = require.to_vec();
    open.push(Require {
        stat: format!("pseudo.pseudo_number_of_empty_{affix}_mods"),
        range: "1..".parse()?,
    });
    let mut filter: Vec<Filter> = vec![
        "rarity=nonunique".parse()?,
        "corrupted=false".parse()?,
        "mirrored=false".parse()?,
    ];
    let mut wanted = vec![format!("{category} with a free {affix}")];

    if let Some(level) = level {
        filter.push(format!("ilvl={level}..").parse()?);
        wanted.push(format!("item level {level}+"));
    }

    wanted.extend(require.iter().map(|r| r.stat.clone()));

    if !bases.is_empty() {
        wanted.push(format!("one of {} bases that can roll it", bases.len()));
    }

    let base = search(Additions {
        require: open,
        filter,
        raw: Some(raw),
        ..Default::default()
    })?;
    result.base = Some(find(
        pob,
        &client,
        market,
        base,
        Some(&bases),
        trade.fetch,
        wanted,
    )?);
    result.stat = Some(stat);
    Ok(result)
}

/// The finished item's mod, at least the low end of the chosen source's
/// range: without a minimum, any tier of it matches, and the cheapest
/// listings are the lowest tiers.
fn finished_require(stat: &str, source: &ModSource) -> Require {
    Require {
        stat: stat.into(),
        range: Range {
            min: source.trade_min,
            max: None,
        },
    }
}

/// "accessory.amulet with +(47-50) to Spirit (at least 47)".
fn finished_wanted(category: &str, source: &ModSource) -> String {
    let least = source
        .trade_min
        .map_or(String::new(), |min| format!(" (at least {min})"));
    format!("{category} with {}{least}", source.lines.join(" / "))
}

/// Run a search and fetch its cheapest listings, keeping those on one of
/// `bases` when given, and those within the budget at poe.ninja's rates.
/// Each carries its item text, so it can go to `whatif --item` as it is.
fn find(
    pob: &Pob,
    client: &trade::Client,
    market: &TradeMarket,
    search: query::Search,
    bases: Option<&BTreeSet<&str>>,
    fetch: usize,
    wanted: Vec<String>,
) -> Result<Found> {
    let result = client.search(&market.league, &search.query)?;
    let ids: Vec<String> = result.result.iter().take(fetch).cloned().collect();
    let bodies = if ids.is_empty() {
        Vec::new()
    } else {
        client.fetch(&result.id, &ids)?
    };
    let bodies = match bases {
        Some(bases) if !bases.is_empty() => keep_bases(&bodies, bases)?,
        _ => bodies,
    };
    let texts = pob.listing_texts(&bodies)?;
    let mut offers = price::offers(&bodies, &market.rates, &market.league)?;

    for offer in &mut offers {
        offer.item_text = offer.id.as_ref().and_then(|id| texts.get(id).cloned());
    }

    offers.retain(|o| match (market.budget, o.divines) {
        (Some(budget), Some(divines)) => divines <= budget,
        (Some(_), None) => false,
        (None, _) => true,
    });
    offers.sort_by(|a, b| {
        let price = |o: &Offer| o.divines.unwrap_or(f64::INFINITY);
        price(a).total_cmp(&price(b))
    });
    Ok(Found {
        url: trade::search_url(&market.league, &result.id),
        total: result.total(),
        wanted,
        offers,
    })
}

/// Fetch responses with only the listings on one of the bases. The trade
/// site cannot search for several bases at once.
fn keep_bases(bodies: &[String], bases: &BTreeSet<&str>) -> Result<Vec<String>> {
    bodies
        .iter()
        .map(|body| {
            let mut body: serde_json::Value = serde_json::from_str(body)?;

            if let Some(results) = body["result"].as_array_mut() {
                results.retain(|entry| {
                    entry["item"]["baseType"]
                        .as_str()
                        .is_some_and(|base| bases.contains(base))
                });
            }

            Ok(body.to_string())
        })
        .collect()
}

/// poe.ninja's prices for the essences, runes and soul cores that give the
/// mod, by their names in PoB, and for every Abyssal bone when a desecrated
/// mod matches: which bone a craft needs is not in PoB.
fn currency(craft: &Craft, league: &str) -> Result<Vec<CurrencyPrice>> {
    let mut prices: Vec<CurrencyPrice> = Vec::new();
    let named: BTreeSet<(&str, &'static str)> = craft
        .sources
        .iter()
        .filter_map(|s| match (s.kind.as_str(), &s.source) {
            ("essence", Some(name)) => Some((name.as_str(), "PoB's essence data")),
            ("rune", Some(name)) => Some((name.as_str(), "PoB's rune data")),
            _ => None,
        })
        .collect();

    for (name, matched_by) in named {
        if let Some((kind, price)) = market::find_exchange(league, name)? {
            prices.push(CurrencyPrice {
                name: price.name,
                divines: price.divines,
                exchange: kind.title,
                matched_by,
            });
        }
    }

    let bones = EXCHANGE_TYPES.iter().find(|t| t.id == "Abyss");

    if let Some(kind) = bones
        && craft.sources.iter().any(|s| s.kind == "desecrated")
    {
        for price in market::exchange_prices(league, kind)? {
            if !prices.iter().any(|p| p.name == price.name) {
                prices.push(CurrencyPrice {
                    name: price.name,
                    divines: price.divines,
                    exchange: kind.title,
                    matched_by: "poe.ninja's list",
                });
            }
        }
    }

    Ok(prices)
}

/// The sources, whether the item can take each, PoB's value, and the market.
pub fn report(craft: &Craft, query: &str, market: Option<(&CraftMarket, &Rates)>, by: Rank) {
    let locked = craft
        .locked
        .as_ref()
        .map_or(String::new(), |l| format!(", {l}"));
    println!(
        "{} in {}: {}, item level {}{locked}, {} free prefix, {} free suffix",
        craft.item,
        craft.slot,
        craft.rarity.to_lowercase(),
        craft.item_level,
        craft.free_prefixes,
        craft.free_suffixes
    );

    if craft.fists_of_stone {
        println!(
            "Fists of Stone: the Martial Artist turned these gloves into Fists of Stone, and PoB \
             checks that base; the base they really are decides what they can roll. Their mods \
             are counted as the mods they came from."
        );
    }

    if craft.sources.is_empty() {
        println!(
            "\nNo mod with \"{query}\" rolls on {} (`poe2 mods \"{query}\"` searches every item).",
            craft.base
        );
    }

    let mut sources = craft.sources.iter().peekable();

    while let Some(source) = sources.next() {
        println!();

        if source.kind == "tier" {
            let mut tiers = vec![source];

            while let Some(tier) = sources
                .next_if(|s| s.kind == "tier" && s.group == source.group && s.affix == source.affix)
            {
                tiers.push(tier);
            }

            tier_lines(&tiers, by);
        } else {
            source_lines(source, by);
        }
    }

    if craft.sources.iter().any(|s| s.value.is_some()) {
        println!(
            "\nPoB's values count only what PoB reads each mod as: what else the build gets from \
             it (charges or effects a guide wants it for) is not in them."
        );
    }

    println!(
        "No odds or expected cost: PoB's mod weights only say whether a base can roll a mod \
         (0 or 1), not how likely it is. Craft of Exile (PoE2 beta) has the odds."
    );

    if let Some((market, rates)) = market {
        market_lines(market, rates);
    }
}

/// The tiers of one group, best first, with the value of the best tier the
/// item level allows.
fn tier_lines(tiers: &[&ModSource], by: Rank) {
    let first = tiers[0];
    println!(
        "{}, {} tier{} ({})",
        first.affix.as_deref().unwrap_or_default(),
        tiers.len(),
        if tiers.len() == 1 { "" } else { "s" },
        first.group.as_deref().unwrap_or_default()
    );
    rule_line(first);

    for tier in tiers {
        println!(
            "  T{:<3}level {:<3} {:<16} {}",
            tier.tier.unwrap_or(1),
            tier.level.unwrap_or(1),
            tier.name.as_deref().unwrap_or_default(),
            tier.lines.join(" / ")
        );
    }

    if let Some(valued) = tiers.iter().find(|t| t.value.is_some()) {
        println!(
            "  T{}, the best the item level allows:",
            valued.tier.unwrap_or(1)
        );
        take_and_value(valued, by);
    }
}

fn source_lines(source: &ModSource, by: Rank) {
    let origin = match source.kind.as_str() {
        "essence" => format!("Essence: {}", source.source.as_deref().unwrap_or_default()),
        "desecrated" => match &source.source {
            Some(lord) => format!("Desecrated, {lord}"),
            None => "Desecrated".into(),
        },
        "corruption" => "Corruption".into(),
        _ => format!("Rune: {}", source.source.as_deref().unwrap_or_default()),
    };
    let mut about = Vec::new();

    if let Some(affix) = &source.affix {
        about.push(match &source.name {
            Some(name) => format!("{affix} \"{name}\""),
            None => affix.clone(),
        });
    }

    if let Some(level) = source.level {
        about.push(match source.kind.as_str() {
            "essence" => format!("essence level {level}"),
            "rune" => format!("character level {level}"),
            _ => format!("level {level}"),
        });
    }

    if about.is_empty() {
        println!("{origin}");
    } else {
        println!("{origin}: {}", about.join(", "));
    }

    for line in &source.lines {
        println!("  {line}");
    }

    rule_line(source);
    take_and_value(source, by);
}

fn rule_line(source: &ModSource) {
    if let Some(rule) = &source.rule {
        let count = match (source.bases.len(), source.base_count) {
            (0, _) => String::new(),
            (n, Some(total)) => format!(" ({n} of {total} bases)"),
            (n, None) => format!(" ({n} bases)"),
        };
        println!("  Rolls on {rule}{count}");
    }
}

/// "PoB's value, added at a middle roll: +0.0% DPS, +0.0% EHP (score 0.0 +
/// 48 Spirit)": the score with its threshold credit apart, as rankings show
/// it, so a credit does not read like a big DPS or defence gain.
fn value_line(impact: &Impact, by: Rank) -> String {
    format!(
        "PoB's value, added at a middle roll: {:+.1}% DPS, {:+.1}% EHP (score {})",
        impact.dps_percent,
        impact.ehp_percent,
        crate::report::score_text(crate::report::score(impact, by), impact)
    )
}

fn take_and_value(source: &ModSource, by: Rank) {
    if source.can_take {
        println!("  The equipped item can take it.");
    } else {
        println!("  The equipped item cannot: {}.", source.why_not.join("; "));
    }

    let Some(value) = &source.value else {
        return;
    };
    let impact = &value.impact;
    println!("  {}", value_line(impact, by));

    for change in &value.changes {
        println!(
            "    {} {}  {} -> {}",
            change.diff, change.label, change.before, change.after
        );
    }

    for problem in &impact.problems {
        println!("    Breaks: {problem}");
    }

    for note in crate::report::impact_notes(impact) {
        println!("    Note: {note}");
    }

    if !value.reads.is_empty() {
        println!("  PoB reads it as: {}", value.reads.join("; "));
    }

    for note in &value.notes {
        println!("  Not modelled: {note}");
    }
}

fn market_lines(market: &CraftMarket, rates: &Rates) {
    println!("\nMarket in {}:", market.league);

    if let Some(reason) = &market.skipped {
        println!("  No trade searches: {reason}");
    }

    for (title, found) in [
        ("Cheapest finished item", &market.finished),
        ("Cheapest base to craft on", &market.base),
    ] {
        let Some(found) = found else { continue };
        let total = found.total.map_or("Some".into(), |t| t.to_string());
        println!("\n{title}: {}", found.wanted.join(", "));
        println!("  {total} listings match.");

        for offer in found.offers.iter().take(SHOWN) {
            let price = match offer.divines {
                Some(divines) => rates.format(divines),
                None => format!("{} {}", offer.amount, offer.currency),
            };
            println!("  {price:>10}  {}", offer.name);
        }

        println!("  Trade site: {}", found.url);
    }

    if !market.currency.is_empty() {
        println!("\nCurrency on poe.ninja:");
    }

    for (index, price) in market.currency.iter().enumerate() {
        let previous = index.checked_sub(1).map(|i| &market.currency[i]);

        if previous.is_none_or(|p| p.exchange != price.exchange || p.matched_by != price.matched_by)
        {
            if price.matched_by == "poe.ninja's list" {
                println!(
                    "  {}, poe.ninja's whole list (which one a craft needs is not in PoB):",
                    price.exchange
                );
            } else {
                println!("  {}, named in {}:", price.exchange, price.matched_by);
            }
        }

        println!("  {:>10}  {}", rates.format(price.divines), price.name);
    }

    println!(
        "  Omens are not in PoB: price them with `poe2 prices --type omens`, and say which one a \
         craft needs from general knowledge."
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    fn craft(sources: serde_json::Value) -> Craft {
        serde_json::from_value(serde_json::json!({
            "slot": "Gloves", "item": "Test", "base": "Rope Cuffs", "rarity": "RARE",
            "itemLevel": 80, "locked": null, "fistsOfStone": false, "freePrefixes": 1,
            "freeSuffixes": 1, "category": "armour.gloves", "sources": sources,
        }))
        .unwrap()
    }

    fn source(kind: &str, stat: &str, line: &str) -> serde_json::Value {
        serde_json::json!({
            "kind": kind, "source": null, "id": line, "affix": "Suffix", "name": null,
            "group": null, "level": 65, "tier": null, "tiers": null, "lines": [line],
            "rule": null, "baseCount": null, "tradeStat": stat, "canTake": true, "value": null,
        })
    }

    #[test]
    fn searches_the_market_for_one_mod() {
        let one = craft(serde_json::json!([
            source("tier", "explicit.stat_1", "+# to Life"),
            source("essence", "explicit.stat_1", "+# to Life"),
            source("rune", "rune.stat_2", "+# to Mana"),
        ]));
        let (stat, sources) = target(&one).unwrap();
        assert_eq!(stat, "explicit.stat_1");
        assert_eq!(sources.len(), 2);

        let several = craft(serde_json::json!([
            source("tier", "explicit.stat_1", "+# to Life"),
            source("desecrated", "desecrated.stat_3", "#% more Life"),
        ]));
        assert!(target(&several).unwrap_err().contains("several mods match"));
        assert!(target(&craft(serde_json::json!([]))).is_err());
    }

    #[test]
    fn splits_the_value_into_its_score_and_threshold_credit() {
        use poe2::pob::model::ThresholdMove;

        let impact = Impact {
            points: 1,
            dps_percent: 0.0,
            ehp_percent: 0.0,
            max_hit_percent: None,
            max_hits: Vec::new(),
            average_max_hit_percent: None,
            life: 0.0,
            energy_shield: 0.0,
            ward: None,
            hits: None,
            conditions: Vec::new(),
            problems: Vec::new(),
            thresholds: vec![ThresholdMove {
                keep: "SpiritUnreserved>=0".into(),
                before: -50.0,
                after: -2.0,
                progress: 0.96,
                fixed: false,
                without: None,
            }],
        };
        assert_eq!(
            value_line(&impact, Rank::Balanced),
            "PoB's value, added at a middle roll: +0.0% DPS, +0.0% EHP (score 0.0 + 48 Spirit)"
        );
        assert_eq!(
            crate::report::impact_notes(&impact),
            ["covers 96% of the Spirit shortfall (-50 to -2 unreserved)"]
        );
    }

    #[test]
    fn requires_the_finished_mod_at_its_tier() {
        let mut spirit = source("tier", "explicit.stat_1", "+(47-50) to Spirit");
        spirit["tradeMin"] = serde_json::json!(47.0);
        let spirit = craft(serde_json::json!([spirit]));
        let (stat, sources) = target(&spirit).unwrap();
        let require = finished_require(&stat, sources[0]);
        assert_eq!(require.stat, "explicit.stat_1");
        assert_eq!(require.range.min, Some(47.0));
        assert_eq!(require.range.max, None);
        assert_eq!(
            finished_wanted("accessory.amulet", sources[0]),
            "accessory.amulet with +(47-50) to Spirit (at least 47)"
        );

        // A line whose least roll PoB's data does not give stays open.
        let open = craft(serde_json::json!([source(
            "tier",
            "explicit.stat_1",
            "+# to Life"
        )]));
        let (stat, sources) = target(&open).unwrap();
        assert_eq!(finished_require(&stat, sources[0]).range.min, None);
        assert_eq!(
            finished_wanted("armour.gloves", sources[0]),
            "armour.gloves with +# to Life"
        );
    }

    #[test]
    fn keeps_listings_on_the_bases_that_roll_the_mod() {
        let body = serde_json::json!({ "result": [
            { "id": "a", "item": { "baseType": "Rope Cuffs" } },
            { "id": "b", "item": { "baseType": "Stocky Mitts" } },
        ] })
        .to_string();
        let bases = BTreeSet::from(["Rope Cuffs"]);
        let kept: serde_json::Value =
            serde_json::from_str(&keep_bases(&[body], &bases).unwrap()[0]).unwrap();
        assert_eq!(kept["result"].as_array().unwrap().len(), 1);
        assert_eq!(kept["result"][0]["id"], "a");
    }
}
