//! Price checks: listings like an item, found by a search that relaxes until
//! enough match, and an estimate from the cheapest of them.

use std::collections::HashSet;
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::{Client, Total, listing_urls, search_url};
use crate::market::Rates;
use crate::pob::model::{PriceItem, PriceMod, WeaponStats};

mod rules;

/// Enough listings to price from; with fewer, the search relaxes.
pub const ENOUGH_LISTINGS: u64 = 10;
/// How many of the cheapest listings the estimate is the median of. Asking
/// prices above the cheapest few are often far above what items sell for,
/// especially where few listings match.
pub const ESTIMATE_FROM: usize = 5;
/// Searches per item at most, one per step of relaxation.
const MAX_SEARCHES: usize = 6;
/// In-person listings this many days old are left out of an estimate: a
/// seller who has neither sold nor repriced in weeks often no longer answers.
pub const STALE_DAYS: i64 = 14;
/// The cheapest asks are far apart when the highest of them is more than this
/// many times the lowest.
const FAR_APART: f64 = 2.0;

/// One search of a price check, from the strictest to the most relaxed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Step {
    /// How many key stats it requires: the most valuable ones.
    pub key: usize,
    /// Whether they are required only down to their tiers' weakest rolls.
    pub loosened: bool,
    /// How many of the filler stats it requires.
    pub filler: usize,
}

/// The searches a price check makes until enough listings match: every stat
/// first, then fewer filler stats down to none, then the key stats down to
/// their tiers' weakest rolls, then without the least valuable key stats, one
/// at a time, down to half of them.
pub fn steps(selection: &Selection, tolerance: f64) -> Vec<Step> {
    let (key, filler) = (selection.key.len(), selection.filler.len());
    let loosens = selection
        .key
        .iter()
        .any(|m| !m.option && least(m, tolerance, true) < least(m, tolerance, false));
    let mut steps = vec![Step {
        key,
        loosened: false,
        filler,
    }];

    for filler in [filler.div_ceil(2), 0] {
        steps.push(Step {
            key,
            loosened: false,
            filler,
        });
    }

    if loosens {
        steps.push(Step {
            key,
            loosened: true,
            filler: 0,
        });
    }

    for kept in (key.div_ceil(2)..key).rev() {
        steps.push(Step {
            key: kept,
            loosened: loosens,
            filler: 0,
        });
    }

    steps.dedup();
    steps.truncate(MAX_SEARCHES);
    steps
}

/// Pseudo totals the trade site keeps, which traders price by: where a total
/// comes from does not matter.
const TOTALS: &[(&str, &str)] = &[
    (
        "pseudo.pseudo_total_elemental_resistance",
        "% total Elemental Resistance",
    ),
    (
        "pseudo.pseudo_total_chaos_resistance",
        "% total to Chaos Resistance",
    ),
    ("pseudo.pseudo_total_life", " total maximum Life"),
    ("pseudo.pseudo_total_mana", " total maximum Mana"),
    ("pseudo.pseudo_total_strength", " total to Strength"),
    ("pseudo.pseudo_total_dexterity", " total to Dexterity"),
    ("pseudo.pseudo_total_intelligence", " total to Intelligence"),
];

/// Which totals a mod adds to, and how many times its value: "+10% to all
/// Elemental Resistances" adds 30 to the elemental total.
fn totals_of(text: &str) -> Vec<(usize, f64)> {
    let rest = text.trim_start_matches('+');
    let rest = rest.trim_start_matches(|c: char| c.is_ascii_digit() || c == '.');
    let [
        elemental,
        chaos,
        life,
        mana,
        strength,
        dexterity,
        intelligence,
    ] = [0, 1, 2, 3, 4, 5, 6];

    match rest {
        "% to Fire Resistance" | "% to Cold Resistance" | "% to Lightning Resistance" => {
            vec![(elemental, 1.0)]
        }
        "% to all Elemental Resistances" => vec![(elemental, 3.0)],
        "% to Fire and Cold Resistances"
        | "% to Fire and Lightning Resistances"
        | "% to Cold and Lightning Resistances" => vec![(elemental, 2.0)],
        "% to Chaos Resistance" => vec![(chaos, 1.0)],
        " to maximum Life" => vec![(life, 1.0)],
        " to maximum Mana" => vec![(mana, 1.0)],
        " to Strength" => vec![(strength, 1.0)],
        " to Dexterity" => vec![(dexterity, 1.0)],
        " to Intelligence" => vec![(intelligence, 1.0)],
        " to all Attributes" => vec![(strength, 1.0), (dexterity, 1.0), (intelligence, 1.0)],
        " to Strength and Dexterity" => vec![(strength, 1.0), (dexterity, 1.0)],
        " to Strength and Intelligence" => vec![(strength, 1.0), (intelligence, 1.0)],
        " to Dexterity and Intelligence" => vec![(dexterity, 1.0), (intelligence, 1.0)],
        _ => Vec::new(),
    }
}

/// Whether a mod adds to an armour piece's own defences, which the search
/// covers through the item's armour, evasion, energy shield and Runic Ward.
fn local_defence(text: &str) -> bool {
    let defences = [
        "Armour",
        "Evasion Rating",
        "maximum Energy Shield",
        "Energy Shield",
        "maximum Runic Ward",
        "Runic Ward",
        "Armour and Evasion",
        "Armour and Energy Shield",
        "Evasion and Energy Shield",
        "Armour, Evasion and Energy Shield",
    ];
    let flat =
        text.starts_with('+') && defences.iter().any(|d| text.ends_with(&format!(" to {d}")));
    let increased = defences
        .iter()
        .any(|d| text.ends_with(&format!("% increased {d}")));
    flat || increased
}

/// Whether a mod adds to an attack weapon's own damage or attack speed, which
/// the search covers through its DPS. Critical hit chance is not in the DPS
/// filters, so it is judged like any other mod.
fn local_weapon(text: &str) -> bool {
    let adds = text.starts_with("Adds ")
        && ["Physical", "Fire", "Cold", "Lightning", "Chaos"]
            .iter()
            .any(|t| {
                text.ends_with(&format!(" {t} Damage")) || text.ends_with(&format!(" {t} damage"))
            });
    adds || text.ends_with("% increased Physical Damage")
        || text.ends_with("% increased Attack Speed")
}

/// A mod a price check leaves out, and why.
#[derive(Debug, Clone, Serialize)]
pub struct LeftOut {
    pub text: String,
    pub reason: String,
}

/// What a price check searches for, and what it leaves out.
#[derive(Debug, Default)]
pub struct Selection {
    /// Stats that set the price, the most valuable first: every search
    /// requires them, loosening and then dropping them from the end only
    /// when too few listings have them all.
    pub key: Vec<PriceMod>,
    /// Stats that add a little: required at first, then fewer of them.
    pub filler: Vec<PriceMod>,
    pub left_out: Vec<LeftOut>,
}

/// A pseudo total summed from an item's mods.
#[derive(Debug, Clone, Copy, Default)]
struct Sum {
    value: f64,
    /// With every mod in it at its tier's weakest roll.
    lowest: f64,
    /// Whether a mod that sets the price adds to it.
    key: bool,
    /// The best tier of those mods.
    tier: Option<u32>,
}

/// The stats a price check searches for, compared the way traders compare
/// items. Requiring each mod on its own finds only items at least as good in
/// every one, which are few and dearer, so:
/// - resistance, life, mana and attribute mods are summed into the site's
///   pseudo totals, which set the price when a mod that does adds to them;
/// - an armour piece's defence mods, and an attack weapon's damage, attack
///   speed and critical hit mods, are left to its defences and DPS;
/// - the rest are judged by `rules::judge`, a hybrid mod's lines together:
///   key stats set prices, filler adds a little, the rest is left out.
pub fn select(item: &PriceItem) -> Selection {
    let armour = !item.defences.is_empty();
    let weapon = item.weapon.as_ref().is_some_and(|w| w.total_dps > 0.0);
    let setting: HashSet<&str> = item
        .mods
        .iter()
        .filter(|m| rules::sets_price(m))
        .flat_map(|m| m.mod_ids.iter().map(String::as_str))
        .collect();
    let sets_price =
        |m: &PriceMod| rules::sets_price(m) || m.mod_ids.iter().any(|id| setting.contains(&**id));
    let mut sums = [Sum::default(); TOTALS.len()];
    let mut selection = Selection::default();
    let mut leave_out = |text: &str, reason: &str| {
        selection.left_out.push(LeftOut {
            text: text.into(),
            reason: reason.into(),
        })
    };
    let (mut key, mut filler) = (Vec::new(), Vec::new());

    for m in &item.mods {
        // An aggregated mod reads "A, B"; its parts are the same stat.
        let first = m.text.split(", ").next().unwrap_or(&m.text);
        let folds = totals_of(first);
        let judged = rules::judge(m, sets_price(m));

        if armour && local_defence(first) {
            leave_out(&m.text, "counted in the item's defences");
            continue;
        }

        if weapon && local_weapon(first) {
            leave_out(&m.text, "counted in the weapon's DPS");
            continue;
        }

        match (m.value, judged) {
            (_, rules::Use::LeftOut(reason)) if m.crafted => leave_out(&m.text, &reason),
            (Some(value), judged) if !folds.is_empty() && !m.invert && !m.option => {
                let lowest = m.lowest.unwrap_or(value).min(value);

                for (total, times) in folds {
                    let sum = &mut sums[total];
                    sum.value += value * times;
                    sum.lowest += lowest * times;

                    if judged == rules::Use::Key {
                        sum.key = true;
                        sum.tier = match (sum.tier, m.tier) {
                            (Some(a), Some(b)) => Some(a.min(b)),
                            (a, b) => a.or(b),
                        };
                    }
                }
            }
            (_, rules::Use::Key) => key.push(m.clone()),
            (_, rules::Use::Filler) => filler.push(m.clone()),
            (_, rules::Use::LeftOut(reason)) => leave_out(&m.text, &reason),
        }
    }

    for (index, sum) in sums.iter().enumerate() {
        if sum.value > 0.0 {
            let (id, label) = TOTALS[index];
            let total = PriceMod {
                text: format!("+{}{label}", sum.value),
                ids: vec![id.into()],
                value: Some(sum.value),
                lowest: Some(sum.lowest),
                kind: "pseudo".into(),
                tier: sum.tier,
                ..Default::default()
            };

            if sum.key {
                key.push(total);
            } else {
                filler.push(total);
            }
        }
    }

    // Stats that set prices at any tier are worth the most, then the best tiers.
    key.sort_by_key(|m| (!sets_price(m), m.tier.unwrap_or(u32::MAX)));
    selection.key = key;
    selection.filler = filler;
    selection
}

/// The weapon DPS a search requires: physical or elemental DPS when one makes
/// up most of the damage, and the total when no one kind does, or when a
/// physical weapon also has a real share of elemental damage.
pub fn weapon_filters(weapon: &WeaponStats) -> Vec<(&'static str, f64)> {
    let share = |dps: f64| dps / weapon.total_dps;
    let mut filters = Vec::new();

    if share(weapon.physical_dps) >= rules::MAIN_DAMAGE_SHARE {
        filters.push(("pdps", weapon.physical_dps));
    } else if share(weapon.elemental_dps) >= rules::MAIN_DAMAGE_SHARE {
        filters.push(("edps", weapon.elemental_dps));
    }

    if filters.is_empty() || share(weapon.elemental_dps) >= rules::MINOR_DAMAGE_SHARE {
        filters.push(("dps", weapon.total_dps));
    }

    filters
}

/// The search for listings like the item, cheapest first: a unique by name,
/// anything else by category (or base), defences, weapon DPS and the stats
/// `step` requires, each at `1 - tolerance` of its value or more.
pub fn query(
    item: &PriceItem,
    selection: &Selection,
    status: &str,
    tolerance: f64,
    step: Step,
) -> Value {
    let mut query = json!({
        "query": { "status": { "option": status }, "stats": [], "filters": {} },
        "sort": { "price": "asc" },
    });
    let q = &mut query["query"];
    q["filters"]["misc_filters"]["filters"]["corrupted"] =
        json!({ "option": item.corrupted.to_string() });

    if item.unique {
        q["name"] = json!(item.name);

        if let Some(base) = &item.trade_base {
            q["type"] = json!(base);
        }

        return query;
    }

    // Uniques and other rarities with the same stats are priced differently.
    q["filters"]["type_filters"]["filters"]["rarity"] =
        json!({ "option": item.rarity.to_lowercase() });

    if let Some(category) = &item.category {
        q["filters"]["type_filters"]["filters"]["category"] = json!({ "option": category });
    }

    // Normal and magic items are worth their base more than their mods, and
    // crafting bases their item level. A base's skill decides what a rare is
    // for.
    if let Some(base) = &item.trade_base
        && (item.rarity == "NORMAL" || item.rarity == "MAGIC" || item.base_skill.is_some())
    {
        q["type"] = json!(base);
    }

    if let Some(level) = rules::base_item_level(item) {
        q["filters"]["type_filters"]["filters"]["ilvl"] = json!({ "min": level });
    }

    for (id, value) in &item.defences {
        q["filters"]["equipment_filters"]["filters"][id] =
            json!({ "min": at_least(*value, tolerance) });
    }

    if let Some(weapon) = item.weapon.as_ref().filter(|w| w.total_dps > 0.0) {
        for (id, dps) in weapon_filters(weapon) {
            q["filters"]["equipment_filters"]["filters"][id] =
                json!({ "min": at_least(dps, tolerance) });
        }
    }

    let filler = &selection.filler;
    let mut required: Vec<(&PriceMod, bool)> = selection.key[..step.key]
        .iter()
        .map(|m| (m, step.loosened))
        .collect();

    if step.filler == filler.len() {
        required.extend(filler.iter().map(|m| (m, false)));
    }

    let stats = q["stats"].as_array_mut().expect("stats is an array");
    let single: Vec<Value> = required
        .iter()
        .filter(|(m, _)| m.ids.len() == 1)
        .map(|(m, loosened)| stat_filter(m, &m.ids[0], tolerance, *loosened))
        .collect();

    if !single.is_empty() {
        stats.push(json!({ "type": "and", "filters": single }));
    }

    // A text matching several trade stats needs any one of them.
    for (m, loosened) in required.iter().filter(|(m, _)| m.ids.len() > 1) {
        let filters: Vec<Value> = m
            .ids
            .iter()
            .map(|id| stat_filter(m, id, tolerance, *loosened))
            .collect();
        stats.push(json!({ "type": "count", "value": { "min": 1 }, "filters": filters }));
    }

    if step.filler > 0 && step.filler < filler.len() {
        let filters: Vec<Value> = filler
            .iter()
            .flat_map(|m| {
                m.ids
                    .iter()
                    .map(move |id| stat_filter(m, id, tolerance, false))
            })
            .collect();
        stats.push(json!({ "type": "count", "value": { "min": step.filler }, "filters": filters }));
    }

    query
}

fn stat_filter(m: &PriceMod, id: &str, tolerance: f64, loosened: bool) -> Value {
    let value = match (m.value, least(m, tolerance, loosened)) {
        (Some(value), _) if m.option => json!({ "min": value, "max": value }),
        (_, Some(least)) if m.invert => json!({ "max": -least }),
        (_, Some(least)) => json!({ "min": least }),
        _ => json!({}),
    };
    json!({ "id": id, "value": value })
}

/// The least of a stat a listing must have: `tolerance` below the item's
/// value, or down to its tier's weakest roll when `loosened`. For a stat the
/// site counts the other way round, the least it must be reduced by. Whole
/// numbers round up, which finds the same listings.
pub fn least(m: &PriceMod, tolerance: f64, loosened: bool) -> Option<f64> {
    let value = m.value?;
    let mut least = value - value.abs() * tolerance;

    if loosened && let Some(lowest) = m.lowest {
        least = least.min(lowest);
    }

    if value.fract() == 0.0 {
        Some((least - 1e-9).ceil())
    } else {
        Some((least * 100.0).floor() / 100.0)
    }
}

/// The least defence or weapon DPS a listing must have, at 20% quality.
pub fn at_least(value: f64, tolerance: f64) -> f64 {
    (value * (1.0 - tolerance)).floor()
}

/// A listing's asking price.
#[derive(Debug, Serialize)]
pub struct Offer {
    pub name: String,
    pub amount: f64,
    pub currency: String,
    /// In divines, when poe.ninja knows the currency.
    pub divines: Option<f64>,
    pub seller: Option<String>,
    /// When it was listed.
    pub indexed: Option<String>,
    /// The message for the seller, when the seller trades in person.
    pub whisper: Option<String>,
    /// Whether it can be bought on the site right away.
    pub instant_buyout: bool,
    /// A trade site link that finds just this listing, for anyone.
    pub url: Option<String>,
    /// The listing id, to join PoB's item text on.
    #[serde(skip)]
    pub id: Option<String>,
    /// The item as text for `whatif --item`, where a command adds it. Named
    /// as in `trade search` listings, which `whatif` reads it from too.
    #[serde(rename = "itemText", skip_serializing_if = "Option::is_none")]
    pub item_text: Option<String>,
    /// What the trade site lists above the mods: a waystone's revives and
    /// monster rarity, quality, a gem's level.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub properties: Vec<Property>,
    /// The mod lines as the trade site shows them; a tablet's uses are a line
    /// of its implicit.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub mods: Vec<String>,
    /// The listing's value for a search's first weighted sum, which the site
    /// sorts by with `--sort sum:1`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sum: Option<f64>,
}

/// One of a listing's properties, such as "Revives Available" and "0", or a
/// sentence with its values in it ("Lasts 1 Second") and no value of its own.
#[derive(Debug, Serialize)]
pub struct Property {
    pub name: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub value: String,
}

/// The listing JSON's mod kinds, in the order the game shows them.
const MOD_KINDS: &[&str] = &[
    "enchantMods",
    "runeMods",
    "implicitMods",
    "fracturedMods",
    "explicitMods",
    "desecratedMods",
    "craftedMods",
];

/// A listing's properties and mod lines, without the site's markup. A
/// property without a value only names the item's class ("Tablet").
fn properties_and_mods(item: &Value) -> (Vec<Property>, Vec<String>) {
    let properties = item["properties"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|p| {
            let mut name = strip_markup(p["name"].as_str()?);
            let values: Vec<&str> = p["values"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|v| v[0].as_str())
                .collect();

            if values.is_empty() {
                return None;
            }

            // Display mode 3 writes the values into the name at {0}, {1}, ...
            if p["displayMode"] == 3 {
                for (i, value) in values.iter().enumerate() {
                    name = name.replace(&format!("{{{i}}}"), value);
                }

                return Some(Property {
                    name,
                    value: String::new(),
                });
            }

            Some(Property {
                name,
                value: values.join(", "),
            })
        })
        .collect();
    let mods = MOD_KINDS
        .iter()
        .filter_map(|kind| item[*kind].as_array())
        .flatten()
        .filter_map(|m| m.as_str().or_else(|| m["description"].as_str()))
        .flat_map(|text| text.lines().map(|line| strip_markup(line.trim())))
        .filter(|line| !line.is_empty())
        .collect();
    (properties, mods)
}

/// The first weighted sum of a weighted search, which the site adds to each
/// listing as the pseudo mod "Sum: N".
fn weighted_sum(item: &Value) -> Option<f64> {
    let first = &item["pseudoMods"][0];
    let text = first.as_str().or_else(|| first["description"].as_str())?;
    text.strip_prefix("Sum: ")?.trim().parse().ok()
}

/// The site's `[Tag|Text]` and `[Text]` markup as its Text.
fn strip_markup(text: &str) -> String {
    let mut plain = String::new();
    let mut rest = text;

    while let Some(start) = rest.find('[') {
        let Some(length) = rest[start..].find(']') else {
            break;
        };
        let inner = &rest[start + 1..start + length];
        plain.push_str(&rest[..start]);
        plain.push_str(inner.rsplit('|').next().unwrap_or(inner));
        rest = &rest[start + length + 1..];
    }

    plain.push_str(rest);
    plain
}

/// The priced listings in fetch responses, in the order fetched.
pub fn offers(bodies: &[String], rates: &Rates, league: &str) -> Result<Vec<Offer>> {
    #[derive(Deserialize)]
    struct Body {
        result: Vec<Option<Entry>>,
    }

    #[derive(Deserialize)]
    struct Entry {
        id: Option<String>,
        listing: ListingInfo,
        item: ItemInfo,
    }

    #[derive(Deserialize)]
    struct ListingInfo {
        price: Option<PriceInfo>,
        account: Option<Account>,
        indexed: Option<String>,
        whisper: Option<String>,
        /// Instant buyout listings carry the gold fee instead of a whisper,
        /// with or without a login.
        fee: Option<f64>,
        /// Only logged in do instant buyout listings carry this too.
        hideout_token: Option<String>,
    }

    #[derive(Deserialize)]
    struct PriceInfo {
        amount: f64,
        currency: String,
    }

    #[derive(Deserialize)]
    struct Account {
        name: String,
    }

    #[derive(Deserialize)]
    struct ItemInfo {
        #[serde(default)]
        name: String,
        #[serde(rename = "typeLine")]
        type_line: String,
        #[serde(flatten)]
        rest: serde_json::Map<String, Value>,
    }

    let urls = listing_urls(league, bodies);
    let mut offers = Vec::new();

    for body in bodies {
        let body: Body =
            serde_json::from_str(body).context("unexpected listings from the trade site")?;

        for entry in body.result.into_iter().flatten() {
            let Some(price) = entry.listing.price else {
                continue;
            };
            let name = [entry.item.name.as_str(), entry.item.type_line.as_str()]
                .iter()
                .filter(|s| !s.is_empty())
                .copied()
                .collect::<Vec<_>>()
                .join(", ");
            let item = Value::Object(entry.item.rest);
            let (properties, mods) = properties_and_mods(&item);
            offers.push(Offer {
                name,
                divines: rates.to_divines(price.amount, &price.currency),
                amount: price.amount,
                currency: price.currency,
                seller: entry.listing.account.map(|a| a.name),
                indexed: entry.listing.indexed,
                whisper: entry.listing.whisper,
                instant_buyout: entry.listing.fee.is_some()
                    || entry.listing.hideout_token.is_some(),
                url: entry.id.as_ref().and_then(|id| urls.get(id).cloned()),
                id: entry.id,
                item_text: None,
                properties,
                mods,
                sum: weighted_sum(&item),
            });
        }
    }

    Ok(offers)
}

/// What the cheapest listings say an item is worth.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Estimate {
    /// The median of `asks`, in divines.
    pub divines: f64,
    /// The cheapest asks it is the median of, in divines, cheapest first.
    pub asks: Vec<f64>,
    /// Whether they are all instant buyout listings, which can be bought now.
    pub instant_buyout: bool,
    /// In-person listings left out as weeks old.
    pub stale: usize,
    /// Why it is rough; none when it is the market floor.
    pub rough: Vec<String>,
}

/// Listings the site sorted by a weighted sum, with those that tie on it
/// cheapest first. The site takes one sort key only (a second, `price`, is an
/// "Invalid sort key"), so ties come in its own order, and only the fetched
/// listings can be put right.
pub fn cheapest_among_ties(offers: &mut [Offer]) {
    for tied in offers.chunk_by_mut(|a, b| a.sum.is_some() && a.sum == b.sum) {
        tied.sort_by(|a, b| {
            let price = |o: &Offer| o.divines.unwrap_or(f64::INFINITY);
            price(a).total_cmp(&price(b))
        });
    }
}

/// Whether a listing is an in-person one listed weeks ago.
pub fn is_stale(offer: &Offer, today: i64) -> bool {
    !offer.instant_buyout
        && offer
            .indexed
            .as_deref()
            .and_then(|i| days_since(i, today))
            .is_some_and(|days| days >= STALE_DAYS)
}

/// The median of the cheapest few offers poe.ninja can price, so that one
/// unusually cheap listing does not set the price. When enough of them are
/// instant buyout listings, which can be bought right away, only those
/// count; otherwise in-person listings weeks old are left out.
pub fn estimate(offers: &[Offer], today: i64) -> Option<Estimate> {
    let priced: Vec<&Offer> = offers.iter().filter(|o| o.divines.is_some()).collect();
    let instant: Vec<&Offer> = priced
        .iter()
        .copied()
        .filter(|o| o.instant_buyout)
        .collect();
    let instant_buyout = instant.len() >= ESTIMATE_FROM;
    let (basis, stale) = if instant_buyout {
        (instant, 0)
    } else {
        let fresh: Vec<&Offer> = priced
            .iter()
            .copied()
            .filter(|o| !is_stale(o, today))
            .collect();
        let stale = priced.len() - fresh.len();

        if fresh.is_empty() {
            (priced, 0)
        } else {
            (fresh, stale)
        }
    };
    let mut asks: Vec<f64> = basis.iter().filter_map(|o| o.divines).collect();

    if asks.is_empty() {
        return None;
    }

    asks.sort_by(f64::total_cmp);
    asks.truncate(ESTIMATE_FROM);
    let middle = asks.len() / 2;
    let divines = if asks.len().is_multiple_of(2) {
        (asks[middle - 1] + asks[middle]) / 2.0
    } else {
        asks[middle]
    };
    Some(Estimate {
        divines,
        asks,
        instant_buyout,
        stale,
        rough: Vec::new(),
    })
}

/// Why an estimate is rough: few listings, a search that had to give up on
/// key stats, or cheapest asks far apart. None means it is the market floor:
/// many listings like the item ask about the same.
pub fn rough(selection: &Selection, step: Step, total: Option<Total>, asks: &[f64]) -> Vec<String> {
    let mut rough = Vec::new();
    let count = total.map_or(asks.len() as u64, |t| t.count);

    if count < ENOUGH_LISTINGS {
        rough.push(match count {
            1 => "only 1 listing matches".into(),
            n => format!("only {n} listings match"),
        });
    } else if asks.len() < ESTIMATE_FROM {
        // Many match, but most fetched listings were weeks old or unpriced.
        rough.push(match asks.len() {
            1 => "the estimate rests on 1 ask".into(),
            n => format!("the estimate rests on {n} asks"),
        });
    }

    let dropped: Vec<&str> = selection.key[step.key..]
        .iter()
        .map(|m| m.text.as_str())
        .collect();

    if !dropped.is_empty() {
        rough.push(format!("it searched without {}", dropped.join(" and ")));
    } else if step.loosened {
        rough.push("key stats were searched down to their tiers' weakest rolls".into());
    }

    if let (Some(first), Some(last)) = (asks.first(), asks.last())
        && *last > first * FAR_APART
    {
        rough.push("the cheapest asks are far apart".into());
    }

    rough
}

/// Today, in days since 1970-01-01 (UTC).
pub fn today() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| (d.as_secs() / 86_400) as i64)
}

/// How many days before `today` a listing was indexed, from the site's
/// `2026-09-22T15:56:17Z`.
pub fn days_since(indexed: &str, today: i64) -> Option<i64> {
    let mut parts = indexed.get(..10)?.split('-').map(|p| p.parse::<i64>().ok());
    let (year, month, day) = (parts.next()??, parts.next()??, parts.next()??);
    Some(today - days_from_civil(year, month, day))
}

/// Days since 1970-01-01 for a Gregorian date (Howard Hinnant's algorithm).
fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let year_of_era = year - era * 400;
    let day_of_year = (153 * ((month + 9) % 12) + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146_097 + day_of_era - 719_468
}

/// An item's price check.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PriceCheck {
    pub item: PriceItem,
    /// Stats that set its price, the most valuable first.
    pub key: Vec<PriceMod>,
    /// Stats that add a little.
    pub filler: Vec<PriceMod>,
    /// Mods not searched for, and why.
    pub left_out: Vec<LeftOut>,
    /// What the search that found the listings required of them.
    pub step: Step,
    pub tolerance: f64,
    pub total: Option<Total>,
    pub url: String,
    pub offers: Vec<Offer>,
    pub estimate: Option<Estimate>,
    /// poe.ninja's price for a unique, in divines.
    pub ninja: Option<f64>,
    /// The search that found the listings.
    pub query: Value,
}

/// Search for listings like the item, relaxing until enough match, and
/// estimate its price from the cheapest `fetch` of them.
pub fn check(
    client: &Client,
    league: &str,
    rates: &Rates,
    item: PriceItem,
    status: &str,
    tolerance: f64,
    fetch: usize,
) -> Result<PriceCheck> {
    let selection = if item.unique {
        Selection::default()
    } else {
        select(&item)
    };
    let mut found = None;

    for step in steps(&selection, tolerance) {
        let query = query(&item, &selection, status, tolerance, step);
        let result = client.search(league, &query)?;
        let count = result
            .total()
            .map_or(result.result.len() as u64, |t| t.count);
        found = Some((step, result, query));

        if count >= ENOUGH_LISTINGS {
            break;
        }
    }

    let (step, result, query) = found.expect("there is always a first search");
    let ids: Vec<String> = result.result.iter().take(fetch).cloned().collect();
    let mut offers = if ids.is_empty() {
        Vec::new()
    } else {
        offers(&client.fetch(&result.id, &ids)?, rates, league)?
    };
    // The site sorts by its own exchange rates; these are poe.ninja's.
    offers.sort_by(|a, b| {
        let price = |o: &Offer| o.divines.unwrap_or(f64::INFINITY);
        price(a).total_cmp(&price(b))
    });
    let total = result.total();
    let estimate = estimate(&offers, today()).map(|mut estimate| {
        estimate.rough = rough(&selection, step, total, &estimate.asks);
        estimate
    });
    Ok(PriceCheck {
        url: search_url(league, &result.id),
        total,
        estimate,
        ninja: None,
        query,
        item,
        key: selection.key,
        filler: selection.filler,
        left_out: selection.left_out,
        step,
        tolerance,
        offers,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::market::Currency;

    fn stat(text: &str, ids: &[&str], value: f64, tier: Option<u32>) -> PriceMod {
        PriceMod {
            text: text.into(),
            ids: ids.iter().map(|id| id.to_string()).collect(),
            value: Some(value),
            kind: "explicit".into(),
            tier,
            tiers: tier.map(|_| 8),
            ..Default::default()
        }
    }

    fn item() -> PriceItem {
        let mut charm = stat(
            "10% reduced Charm Charges used",
            &["explicit.charm"],
            10.0,
            None,
        );
        charm.invert = true;
        PriceItem {
            slot: "Boots".into(),
            name: "Grim Pace".into(),
            base: "Quickslip Shoes".into(),
            trade_base: Some("Quickslip Shoes".into()),
            note: None,
            rarity: "RARE".into(),
            unique: false,
            category: Some("armour.boots".into()),
            corrupted: false,
            mods: vec![
                stat("+100 to maximum Life", &["explicit.life"], 100.0, Some(1)),
                stat(
                    "30% increased Movement Speed",
                    &["explicit.ms"],
                    30.0,
                    Some(1),
                ),
                charm,
                stat(
                    "+20 to Spirit",
                    &["explicit.spirit_a", "explicit.spirit_b"],
                    20.0,
                    Some(3),
                ),
            ],
            unsearchable: Vec::new(),
            defences: [("es".to_string(), 205.0)].into(),
            shown_defences: [("es".to_string(), 171.0)].into(),
            quality: 0,
            item_level: Some(80),
            weapon: None,
            shown_weapon: None,
            base_skill: None,
        }
    }

    fn step(key: usize, loosened: bool, filler: usize) -> Step {
        Step {
            key,
            loosened,
            filler,
        }
    }

    fn texts(stats: &[PriceMod]) -> Vec<&str> {
        stats.iter().map(|s| s.text.as_str()).collect()
    }

    #[test]
    fn splits_key_stats_from_filler() {
        let selection = select(&item());

        // Stats that set prices at any tier first, then by tier.
        assert_eq!(
            texts(&selection.key),
            [
                "30% increased Movement Speed",
                "+20 to Spirit",
                "+100 total maximum Life"
            ]
        );
        // PoB knows no mod for the charm line, so its worth is unknown.
        assert_eq!(texts(&selection.filler), ["10% reduced Charm Charges used"]);
    }

    #[test]
    fn relaxes_filler_then_loosens_then_drops_key_stats() {
        let mut selection = select(&item());
        assert_eq!(
            steps(&selection, 0.1),
            [step(3, false, 1), step(3, false, 0), step(2, false, 0)]
        );

        // A key stat rolled well above its tier's weakest roll can loosen.
        selection.key[2].lowest = Some(80.0);
        selection
            .filler
            .extend([stat("a", &["x"], 1.0, None), stat("b", &["y"], 1.0, None)]);
        assert_eq!(
            steps(&selection, 0.1),
            [
                step(3, false, 3),
                step(3, false, 2),
                step(3, false, 0),
                step(3, true, 0),
                step(2, true, 0),
            ]
        );

        assert_eq!(steps(&Selection::default(), 0.1), [step(0, false, 0)]);
    }

    #[test]
    fn requires_key_stats_and_counts_filler() {
        let mut selection = select(&item());
        selection.key[2].lowest = Some(80.0);
        selection
            .filler
            .push(stat("+10 to Dexterity", &["explicit.dex"], 10.0, None));
        let all = step(3, false, 2);
        let q = query(&item(), &selection, "available", 0.1, all);

        assert_eq!(q["sort"], json!({ "price": "asc" }));
        assert_eq!(
            q["query"]["filters"]["equipment_filters"]["filters"]["es"],
            json!({ "min": 184.0 })
        );
        let stats = &q["query"]["stats"];
        assert_eq!(stats[0]["type"], "and");
        assert_eq!(
            stats[0]["filters"],
            json!([
                { "id": "explicit.ms", "value": { "min": 27.0 } },
                { "id": "pseudo.pseudo_total_life", "value": { "min": 90.0 } },
                { "id": "explicit.charm", "value": { "max": -9.0 } },
                { "id": "explicit.dex", "value": { "min": 9.0 } },
            ])
        );
        // A text matching several trade stats needs any one of them.
        assert_eq!(stats[1]["type"], "count");
        assert_eq!(stats[1]["filters"].as_array().unwrap().len(), 2);

        // Then fewer filler, and key stats down to their tier's weakest roll.
        let q = query(&item(), &selection, "available", 0.1, step(3, true, 1));
        let stats = q["query"]["stats"].as_array().unwrap();
        assert_eq!(
            stats[0]["filters"][1],
            json!({ "id": "pseudo.pseudo_total_life", "value": { "min": 80.0 } })
        );
        assert_eq!(stats[2]["type"], "count");
        assert_eq!(stats[2]["value"]["min"], 1);

        // Without the least valuable key stat, and no filler.
        let q = query(&item(), &selection, "available", 0.1, step(2, true, 0));
        let stats = q["query"]["stats"].as_array().unwrap();
        assert_eq!(stats.len(), 2);
        assert_eq!(stats[0]["filters"].as_array().unwrap().len(), 1);
    }

    #[test]
    fn judges_a_hybrid_mod_whole() {
        let hybrid = |text: &str, id: &str, value: f64| {
            let mut m = stat(text, &[id], value, Some(4));
            m.mod_ids = vec!["Hybrid4".into()];
            m
        };
        let mut boots = item();
        boots.defences.clear();
        boots.mods = vec![
            hybrid("+15 to Spirit", "explicit.spirit", 15.0),
            hybrid("+30 to maximum Mana", "explicit.mana", 30.0),
            hybrid("12% increased Spell Damage", "explicit.spell", 12.0),
        ];

        // The Spirit line sets prices, so its mod's other lines are key too.
        assert_eq!(
            texts(&select(&boots).key),
            [
                "+15 to Spirit",
                "12% increased Spell Damage",
                "+30 total maximum Mana"
            ]
        );

        // A crafted hybrid is left out whole.
        for m in &mut boots.mods {
            m.crafted = true;
        }
        let selection = select(&boots);
        assert!(selection.key.is_empty() && selection.filler.is_empty());
        assert_eq!(selection.left_out.len(), 3);
    }

    #[test]
    fn folds_mods_into_totals_and_defences() {
        let m = |text: &str, value: f64| stat(text, &[&format!("explicit.{text}")], value, None);
        let mut armour = item();
        armour.mods = vec![
            m("5% increased Movement Speed", 5.0),
            m("+133 to Evasion Rating, +5 to Evasion Rating", 138.0),
            m("+41 to maximum Energy Shield", 41.0),
            m("76% increased Evasion and Energy Shield", 76.0),
            m("30% increased Runic Ward", 30.0),
            m("+16 to Dexterity", 16.0),
            m("+21% to Fire Resistance", 21.0),
            m("+37% to Lightning Resistance", 37.0),
            m("+10% to all Elemental Resistances", 10.0),
            m("+5 to all Attributes", 5.0),
        ];

        let selection = select(&armour);
        let searched: Vec<&str> = texts(&selection.key)
            .into_iter()
            .chain(texts(&selection.filler))
            .collect();
        assert_eq!(
            searched,
            [
                "5% increased Movement Speed",
                "+88% total Elemental Resistance",
                "+5 total to Strength",
                "+21 total to Dexterity",
                "+5 total to Intelligence",
            ]
        );

        // Without defences of its own, an item's defence mods are searched.
        armour.defences.clear();
        assert!(
            select(&armour)
                .filler
                .iter()
                .any(|s| s.text.contains("Evasion Rating"))
        );
    }

    #[test]
    fn compares_attack_weapons_by_dps() {
        let weapon = |physical: f64, elemental: f64| WeaponStats {
            physical_dps: physical,
            elemental_dps: elemental,
            total_dps: physical + elemental,
            crit_chance: 10.0,
            attack_rate: 1.4,
        };
        assert_eq!(weapon_filters(&weapon(300.0, 20.0)), [("pdps", 300.0)]);
        assert_eq!(
            weapon_filters(&weapon(10.0, 300.0)),
            [("edps", 300.0), ("dps", 310.0)]
        );
        assert_eq!(
            weapon_filters(&weapon(211.0, 97.0)),
            [("pdps", 211.0), ("dps", 308.0)]
        );
        assert_eq!(weapon_filters(&weapon(180.0, 120.0)), [("dps", 300.0)]);

        assert!(local_weapon("Adds 33 to 55 Cold Damage"));
        assert!(local_weapon("32% increased Physical Damage"));
        assert!(local_weapon("16% increased Attack Speed"));
        assert!(!local_weapon("+2.5% to Critical Hit Chance"));
        assert!(!local_weapon("Adds 14 to 23 Cold damage to Attacks"));
        assert!(!local_weapon("86% increased Elemental Damage with Attacks"));

        let mut staff = item();
        staff.defences.clear();
        staff.weapon = Some(weapon(180.0, 120.0));
        staff.mods.push(stat(
            "Adds 33 to 55 Cold Damage",
            &["explicit.cold"],
            44.0,
            None,
        ));
        let selection = select(&staff);
        assert!(
            selection
                .left_out
                .iter()
                .any(|l| l.reason == "counted in the weapon's DPS")
        );
        let all = step(selection.key.len(), false, selection.filler.len());
        let q = query(&staff, &selection, "available", 0.1, all);
        assert_eq!(
            q["query"]["filters"]["equipment_filters"]["filters"]["dps"],
            json!({ "min": 270.0 })
        );
    }

    #[test]
    fn searches_skill_granting_bases_by_base() {
        let none = Selection::default();
        let mut sceptre = item();
        sceptre.base_skill = Some("Skeletal Warrior Minion".into());
        let q = query(&sceptre, &none, "available", 0.1, step(0, false, 0));
        assert_eq!(q["query"]["type"], "Quickslip Shoes");

        let q = query(&item(), &none, "available", 0.1, step(0, false, 0));
        assert!(q["query"]["type"].is_null());
    }

    #[test]
    fn searches_uniques_by_name() {
        let mut unique = item();
        unique.unique = true;
        unique.name = "Atziri's Step".into();
        unique.base = "Cinched Boots".into();
        unique.trade_base = Some("Cinched Boots".into());
        let none = Selection::default();
        let q = query(&unique, &none, "available", 0.1, step(0, false, 0));

        assert_eq!(q["query"]["name"], "Atziri's Step");
        assert_eq!(q["query"]["type"], "Cinched Boots");
        assert!(q["query"]["stats"].as_array().unwrap().is_empty());
        assert_eq!(
            q["query"]["filters"]["misc_filters"]["filters"]["corrupted"]["option"],
            "false"
        );
    }

    fn offer(divines: f64, instant_buyout: bool, indexed: &str) -> Offer {
        Offer {
            name: String::new(),
            amount: divines,
            currency: "divine".into(),
            divines: Some(divines),
            seller: None,
            indexed: Some(indexed.into()),
            whisper: None,
            instant_buyout,
            url: None,
            id: None,
            item_text: None,
            properties: Vec::new(),
            mods: Vec::new(),
            sum: None,
        }
    }

    #[test]
    fn reads_listings() {
        let rates = Rates {
            league: "Test".into(),
            currencies: vec![Currency {
                id: "exalted".into(),
                name: "Exalted Orb".into(),
                divines: 0.01,
            }],
        };
        let body = json!({ "result": [
            {
                "id": "abc",
                "listing": {
                    "price": { "amount": 1.0, "currency": "exalted" },
                    "account": { "name": "x" },
                    "hideout_token": "token",
                },
                "item": { "name": "", "typeLine": "Quickslip Shoes" }
            },
            {
                "listing": {
                    "price": { "amount": 20.0, "currency": "exalted" },
                    "whisper": "@x Hi, I would like to buy your Quickslip Shoes",
                },
                "item": { "name": "", "typeLine": "Quickslip Shoes" }
            },
            {
                "listing": {
                    "price": { "amount": 30.0, "currency": "exalted" },
                    "account": { "name": "x", "online": null },
                    "fee": 12297,
                },
                "item": { "name": "", "typeLine": "Quickslip Shoes" }
            },
            { "listing": { "price": null }, "item": { "typeLine": "Quickslip Shoes" } },
        ] })
        .to_string();

        let offers = offers(&[body], &rates, "Standard").unwrap();
        assert_eq!(offers.len(), 3);
        assert_eq!(offers[0].name, "Quickslip Shoes");
        assert!(offers[0].instant_buyout && offers[0].whisper.is_none());
        assert!(
            offers[0]
                .url
                .as_ref()
                .unwrap()
                .contains("Quickslip%20Shoes")
        );
        assert!(!offers[1].instant_buyout);
        assert!(offers[1].whisper.as_ref().unwrap().starts_with("@x Hi"));
        // Without a login, instant buyout shows only as the gold fee.
        assert!(offers[2].instant_buyout && offers[2].whisper.is_none());
        assert_eq!(estimate(&offers, 0).unwrap().divines, 0.2);
        assert!(estimate(&[], 0).is_none());
    }

    #[test]
    fn reads_properties_and_mods_of_maps_and_tablets() {
        let rates = Rates {
            league: "Test".into(),
            currencies: Vec::new(),
        };
        let body = json!({ "result": [
            {
                "id": "waystone",
                "listing": { "price": { "amount": 1.0, "currency": "exalted" } },
                "item": {
                    "name": "Terror Choice",
                    "typeLine": "Waystone (Tier 15)",
                    "properties": [
                        { "name": "[LimitedRespawn|Revives Available]", "values": [["0", 1]], "type": 98 },
                        { "name": "Waystone Drop Chance", "values": [["+100%", 1]], "type": 66 },
                    ],
                    "explicitMods": [
                        { "description": "-6% maximum Player Resistances" },
                        { "description": "Players have 39% less Recovery Rate of Life and [EnergyShield|Energy Shield]" },
                    ],
                }
            },
            {
                "id": "tablet",
                "listing": { "price": { "amount": 2.0, "currency": "exalted" } },
                "item": {
                    "name": "Empyrean Rite",
                    "typeLine": "Abyss Tablet",
                    "properties": [{ "name": "Tablet", "values": [] }],
                    "implicitMods": [{ "description": "Adds [ContainsAbyss|Abysses] to a Map \n10 uses remaining" }],
                    "explicitMods": ["Monsters have 10% increased [MonsterEffectiveness|Effectiveness]"],
                    "pseudoMods": ["Sum: 16"],
                }
            },
        ] })
        .to_string();

        let offers = offers(&[body], &rates, "Standard").unwrap();
        let waystone = &offers[0];
        assert_eq!(
            (
                waystone.properties[0].name.as_str(),
                waystone.properties[0].value.as_str()
            ),
            ("Revives Available", "0")
        );
        assert_eq!(
            waystone.mods,
            [
                "-6% maximum Player Resistances",
                "Players have 39% less Recovery Rate of Life and Energy Shield"
            ]
        );
        assert_eq!(waystone.sum, None);
        // The class name alone is no property; the sum is a weighted search's.
        let tablet = &offers[1];
        assert!(tablet.properties.is_empty());
        assert_eq!(tablet.sum, Some(16.0));
        assert_eq!(
            tablet.mods,
            [
                "Adds Abysses to a Map",
                "10 uses remaining",
                "Monsters have 10% increased Effectiveness"
            ]
        );
    }

    #[test]
    fn fills_the_values_into_property_sentences() {
        let rates = Rates {
            league: "Test".into(),
            currencies: Vec::new(),
        };
        let listing = |id: &str, properties: Value| {
            json!({
                "id": id,
                "listing": { "price": { "amount": 1.0, "currency": "exalted" } },
                "item": { "typeLine": id, "properties": properties },
            })
        };
        let body = json!({ "result": [
            listing("Golden Charm", json!([
                { "name": "Charm", "values": [], "displayMode": 0, "type": 109 },
                { "name": "Lasts {0} Second", "values": [["1", 0]], "displayMode": 3 },
                { "name": "Consumes {0} of {1} Charges on use", "values": [["80", 0], ["80", 0]], "displayMode": 3 },
            ])),
            listing("Transcendent Life Flask", json!([
                { "name": "[Flask]", "values": [], "displayMode": 0, "type": 109 },
                { "name": "Recovers {0} Life over {1} Seconds", "values": [["1445", 1], ["4", 0]], "displayMode": 3 },
                { "name": "Quality", "values": [["+20%", 1]], "displayMode": 0, "type": 6 },
            ])),
        ] })
        .to_string();

        let offers = offers(&[body], &rates, "Standard").unwrap();
        let properties = |offer: &Offer| -> Vec<(String, String)> {
            offer
                .properties
                .iter()
                .map(|p| (p.name.clone(), p.value.clone()))
                .collect()
        };
        assert_eq!(
            properties(&offers[0]),
            [
                ("Lasts 1 Second".into(), String::new()),
                ("Consumes 80 of 80 Charges on use".into(), String::new()),
            ]
        );
        // Other display modes keep the value apart.
        assert_eq!(
            properties(&offers[1]),
            [
                ("Recovers 1445 Life over 4 Seconds".into(), String::new()),
                ("Quality".into(), "+20%".into()),
            ]
        );
        assert_eq!(
            serde_json::to_value(&offers[0].properties[0]).unwrap(),
            json!({ "name": "Lasts 1 Second" })
        );
    }

    #[test]
    fn puts_the_cheapest_first_among_ties() {
        let listed = |divines: f64, sum: Option<f64>| Offer {
            sum,
            ..offer(divines, false, "2026-09-25T00:00:00Z")
        };
        // In the site's order of the sum, ties in its own order.
        let mut offers = vec![
            listed(1.3, Some(6.0)),
            listed(0.8, Some(6.0)),
            listed(5.0, Some(4.0)),
            listed(0.1, Some(4.0)),
            listed(2.0, Some(3.0)),
            listed(9.0, None),
            listed(1.0, None),
        ];
        cheapest_among_ties(&mut offers);
        let order: Vec<(f64, Option<f64>)> = offers.iter().map(|o| (o.amount, o.sum)).collect();
        assert_eq!(
            order,
            [
                (0.8, Some(6.0)),
                (1.3, Some(6.0)),
                (0.1, Some(4.0)),
                (5.0, Some(4.0)),
                (2.0, Some(3.0)),
                // Without a sum, nothing ties: the site's order stays.
                (9.0, None),
                (1.0, None),
            ]
        );
    }

    #[test]
    fn estimates_the_median_of_the_cheapest() {
        let today = days_from_civil(2026, 9, 26);
        assert_eq!(days_from_civil(1970, 1, 1), 0);
        assert_eq!(days_since("2026-09-12T15:56:17Z", today), Some(14));
        let estimate_of = |offers: &[Offer]| estimate(offers, today).unwrap();

        // A thin market's high asks do not pull the estimate up.
        let asks: Vec<Offer> = [70.0, 1.0, 45.0, 2.0, 1.0, 24.0, 3.0, 15.0, 2.0, 5.0]
            .iter()
            .map(|&d| offer(d, false, "2026-09-25T00:00:00Z"))
            .collect();
        assert_eq!(estimate_of(&asks).divines, 2.0);
        assert!(!estimate_of(&asks).instant_buyout);

        // In-person listings weeks old are left out, instant buyout ones kept.
        let mut aged = asks;
        aged[1] = offer(1.0, false, "2026-09-01T00:00:00Z");
        aged[4] = offer(1.0, true, "2026-09-01T00:00:00Z");
        let aged = estimate_of(&aged);
        assert_eq!((aged.stale, aged.asks[0], aged.divines), (1, 1.0, 2.0));

        // With enough instant buyout listings, only those count.
        let mixed: Vec<Offer> = [1.0, 2.0, 3.0, 4.0, 5.0, 6.0]
            .iter()
            .map(|&d| offer(d, d > 1.0, "2026-09-25T00:00:00Z"))
            .collect();
        let mixed = estimate_of(&mixed);
        assert!(mixed.instant_buyout);
        assert_eq!(mixed.divines, 4.0);
    }

    #[test]
    fn says_when_an_estimate_is_rough() {
        let selection = select(&item());
        let total = |count: u64, capped: bool| Some(Total { count, capped });
        let deep = total(10000, true);

        assert!(
            rough(
                &selection,
                step(3, false, 0),
                deep,
                &[1.0, 1.0, 1.0, 1.5, 1.5]
            )
            .is_empty()
        );
        assert_eq!(
            rough(&selection, step(2, true, 0), total(1, false), &[1.0, 3.0]),
            [
                "only 1 listing matches",
                "it searched without +100 total maximum Life",
                "the cheapest asks are far apart"
            ]
        );
        assert_eq!(
            rough(&selection, step(3, true, 0), deep, &[1.0]),
            [
                "the estimate rests on 1 ask",
                "key stats were searched down to their tiers' weakest rolls"
            ]
        );

        // Past 10,000 matches the site stops counting, and says so only
        // sometimes.
        let search = |body: &str| {
            serde_json::from_str::<super::super::SearchResult>(body)
                .unwrap()
                .total()
        };
        assert_eq!(
            search(r#"{"id":"x","result":[],"total":10000,"inexact":true}"#),
            deep
        );
        assert_eq!(search(r#"{"id":"x","result":[],"total":10000}"#), deep);
        assert_eq!(
            search(r#"{"id":"x","result":[],"total":1520}"#),
            total(1520, false)
        );
        assert_eq!(deep.unwrap().to_string(), "10000+");
        assert_eq!(serde_json::to_value(deep).unwrap(), json!("10000+"));
        assert_eq!(serde_json::to_value(total(71, false)).unwrap(), json!(71));
    }
}
