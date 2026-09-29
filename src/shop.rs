//! Buying advice: PoB's verdict on an item joined with what it costs.

use anyhow::{Context, Result};
use poe2::market::{self, Price, Rates};
use poe2::ninja::Character;
use poe2::pob::model::{Listing, SlotNeed, UniqueCandidate};
use poe2::trade::Total;
use poe2::trade::price::Offer;
use poe2::trade::query::Search;
use serde::{Deserialize, Serialize};

use crate::Rank;
use crate::report::{score, score_credit};

/// The league to price in: the one given, the character's own, or the
/// current challenge league.
pub fn league(given: Option<String>, character: Option<&Character>) -> Result<String> {
    match (given, character) {
        (Some(league), _) => Ok(league),
        (None, Some(character)) => Ok(character.league.clone()),
        (None, None) => market::current_league(),
    }
}

pub fn budget_in_divines(budget: Option<&Price>, rates: &Rates) -> Result<Option<f64>> {
    budget
        .map(|b| {
            rates
                .to_divines(b.amount, &b.currency)
                .with_context(|| format!("poe.ninja has no rate for {}", b.currency))
        })
        .transpose()
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PricedUnique {
    #[serde(flatten)]
    pub candidate: UniqueCandidate,
    /// poe.ninja's price in divines, if it has one.
    pub divines: Option<f64>,
    pub listings: Option<u32>,
    /// Whether the character's level is high enough to equip it.
    pub equippable: bool,
}

/// The uniques that improve the build, affordable within the budget, best
/// first. Without a budget, uniques poe.ninja has no price for are kept.
pub fn rank_uniques(
    candidates: Vec<UniqueCandidate>,
    prices: &[market::UniquePrice],
    budget: Option<f64>,
    level: u32,
    by: Rank,
) -> Vec<PricedUnique> {
    let mut priced: Vec<PricedUnique> = candidates
        .into_iter()
        .filter(|c| score(&c.impact, by) > 0.0)
        .map(|candidate| {
            let price = market::unique_price(prices, &candidate.name, &candidate.base);
            PricedUnique {
                divines: price.map(|p| p.divines),
                listings: price.map(|p| p.listing_count),
                equippable: candidate.level_required <= level,
                candidate,
            }
        })
        .filter(|u| match (budget, u.divines) {
            (Some(budget), Some(price)) => price <= budget,
            (Some(_), None) => false,
            (None, _) => true,
        })
        .collect();

    priced
        .sort_by(|a, b| score(&b.candidate.impact, by).total_cmp(&score(&a.candidate.impact, by)));
    priced
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PricedListing {
    #[serde(flatten)]
    pub listing: Listing,
    /// The asking price in divines, when poe.ninja knows the currency.
    pub divines: Option<f64>,
    pub score: f64,
    /// No cheaper listing is as good, or within `BEST_VALUE_MARGIN` of it.
    pub best_value: bool,
    /// A trade site link that finds just this listing, for anyone.
    pub url: Option<String>,
}

/// As derived, plus the score's parts: `scoreCredit` for the thresholds the
/// listing meets or moves toward and `scoreBase` for the rest. They follow
/// from the score and the thresholds, so they are not stored.
impl Serialize for PricedListing {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        #[derive(Serialize)]
        #[serde(rename_all = "camelCase")]
        struct Parts<'a> {
            #[serde(flatten)]
            listing: &'a Listing,
            divines: Option<f64>,
            score: f64,
            score_base: f64,
            score_credit: f64,
            best_value: bool,
            url: &'a Option<String>,
        }

        let credit = score_credit(&self.listing.impact);
        Parts {
            listing: &self.listing,
            divines: self.divines,
            score: self.score,
            score_base: self.score - credit,
            score_credit: credit,
            best_value: self.best_value,
            url: &self.url,
        }
        .serialize(serializer)
    }
}

/// A trade search for one slot and the listings it found, calculated.
#[derive(Debug, Serialize)]
pub struct SlotSearch {
    pub slot: String,
    /// The search on the trade site, where the listings can be bought.
    pub url: String,
    /// How many listings match, as far as the site counts.
    pub total: Option<Total>,
    #[serde(flatten)]
    pub search: Search,
    pub listings: Vec<PricedListing>,
    /// How many listings were fetched, and of those how many PoB calculated
    /// and the budget then left out (see `rank_listings`), to say why fewer
    /// than fetched are listed.
    pub fetched: usize,
    pub calculated: usize,
    /// What the build needs from the slot's item, for the hint on listings
    /// that break it.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub needs: Vec<SlotNeed>,
    /// poe.ninja's price for a unique searched by name.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ninja: Option<NinjaPrice>,
}

/// A search by name or base without a slot: the cheapest listings, with
/// nothing for PoB to calculate.
#[derive(Debug, Serialize)]
pub struct ItemSearch {
    pub url: String,
    pub total: Option<Total>,
    #[serde(flatten)]
    pub search: Search,
    /// Cheapest first at poe.ninja's rates, unless sorted by a sum or a stat;
    /// then those with the same sum cheapest first.
    pub offers: Vec<Offer>,
    pub ninja: Option<NinjaPrice>,
}

/// What poe.ninja says something costs.
#[derive(Debug, Serialize)]
pub struct NinjaPrice {
    /// In divines.
    pub divines: f64,
    /// The Currency Exchange category it is priced in; none for a unique,
    /// which poe.ninja prices from trade listings.
    pub exchange: Option<&'static str>,
}

/// How many points a listing's score must beat the previous best value's by
/// to be the next one. Scores that differ by less are PoB's rounding noise or
/// a stat the build barely uses, and a price step without a real gain is not
/// worth taking.
pub const BEST_VALUE_MARGIN: f64 = 0.5;

/// Price the listings and mark the best value ones: going up in price, each
/// must beat every cheaper listing by more than `BEST_VALUE_MARGIN`. Listings the character cannot wear, and
/// ones that do not improve the build, are never best value. The trade site
/// converts prices at its own rates, so listings over the budget at
/// poe.ninja's rates are left out here.
pub fn rank_listings(
    listings: Vec<Listing>,
    rates: &Rates,
    budget: Option<f64>,
    by: Rank,
) -> Vec<PricedListing> {
    let mut priced: Vec<PricedListing> = listings
        .into_iter()
        .map(|listing| PricedListing {
            divines: match (listing.amount, &listing.currency) {
                (Some(amount), Some(currency)) => rates.to_divines(amount, currency),
                _ => None,
            },
            score: score(&listing.impact, by),
            best_value: false,
            url: None,
            listing,
        })
        .filter(|l| match (budget, l.divines) {
            (Some(budget), Some(price)) => price <= budget,
            (Some(_), None) => false,
            (None, _) => true,
        })
        .collect();

    // The site returns ties in its sort in any order, so ties here go by
    // listing id: the same listings rank the same way every run.
    priced.sort_by(|a, b| {
        let price = |p: &PricedListing| p.divines.unwrap_or(f64::INFINITY);
        price(a)
            .total_cmp(&price(b))
            .then(b.score.total_cmp(&a.score))
            .then_with(|| a.listing.id.cmp(&b.listing.id))
    });
    let mut best_so_far: Option<f64> = None;

    for listing in &mut priced {
        let eligible = listing.divines.is_some()
            && listing.listing.meets_requirements
            && listing.listing.impact.problems.is_empty();
        let beats = match best_so_far {
            Some(best) => listing.score > best + BEST_VALUE_MARGIN,
            None => listing.score > 0.0,
        };

        if eligible && beats {
            listing.best_value = true;
            best_so_far = Some(listing.score);
        }
    }

    priced
}

#[cfg(test)]
mod tests {
    use super::*;
    use poe2::market::Currency;
    use poe2::pob::model::Impact;

    fn listing(id: &str, exalted: f64, dps_percent: f64, meets_requirements: bool) -> Listing {
        Listing {
            id: id.into(),
            name: id.into(),
            amount: Some(exalted),
            currency: Some("exalted".into()),
            seller: None,
            whisper: None,
            item_text: String::new(),
            meets_requirements,
            charm: None,
            impact: Impact {
                points: 1,
                dps_percent,
                ehp_percent: 0.0,
                max_hit_percent: None,
                life: 0.0,
                energy_shield: 0.0,
                ward: None,
                hits: None,
                problems: Vec::new(),
                thresholds: Vec::new(),
            },
        }
    }

    #[test]
    fn marks_the_best_value_at_each_price() {
        let rates = Rates {
            league: "Test".into(),
            currencies: vec![Currency {
                id: "exalted".into(),
                name: "Exalted Orb".into(),
                divines: 0.01,
            }],
        };
        let listings = vec![
            listing("cheap", 10.0, 2.0, true),
            listing("worse and dearer", 20.0, 1.0, true),
            listing("better", 50.0, 5.0, true),
            listing("unwearable", 5.0, 9.0, false),
            listing("downgrade", 1.0, -3.0, true),
            listing("over budget", 80.0, 9.0, true),
            Listing {
                impact: Impact {
                    problems: vec!["reserves 10 more Spirit than the build has".into()],
                    ..listing("spirit short", 3.0, 9.0, true).impact
                },
                ..listing("spirit short", 3.0, 9.0, true)
            },
        ];

        let ranked = rank_listings(listings, &rates, Some(0.6), Rank::Dps);

        let best: Vec<&str> = ranked
            .iter()
            .filter(|l| l.best_value)
            .map(|l| l.listing.id.as_str())
            .collect();
        assert_eq!(best, ["cheap", "better"]);
    }

    #[test]
    fn breaks_ties_by_listing_id() {
        let rates = Rates {
            league: "Test".into(),
            currencies: vec![Currency {
                id: "exalted".into(),
                name: "Exalted Orb".into(),
                divines: 0.01,
            }],
        };
        let order = |ids: [&str; 3]| -> Vec<String> {
            let listings = ids.iter().map(|id| listing(id, 10.0, 2.0, true)).collect();
            rank_listings(listings, &rates, None, Rank::Dps)
                .into_iter()
                .map(|l| format!("{}{}", l.listing.id, if l.best_value { "*" } else { "" }))
                .collect()
        };

        // The same price and score in any order the site returns them.
        assert_eq!(order(["c", "a", "b"]), ["a*", "b", "c"]);
        assert_eq!(order(["b", "c", "a"]), ["a*", "b", "c"]);
    }

    #[test]
    fn steps_to_a_dearer_best_value_only_for_a_real_gain() {
        let rates = Rates {
            league: "Test".into(),
            currencies: vec![Currency {
                id: "exalted".into(),
                name: "Exalted Orb".into(),
                divines: 0.01,
            }],
        };
        let listings = vec![
            listing("first", 5.0, 0.2, true),
            listing("equal", 15.0, 0.2, true),
            listing("near equal", 20.0, 0.7, true),
            listing("real gain", 30.0, 0.71, true),
            listing("near again", 40.0, 1.2, true),
        ];

        let best: Vec<String> = rank_listings(listings, &rates, None, Rank::Dps)
            .into_iter()
            .filter(|l| l.best_value)
            .map(|l| l.listing.id)
            .collect();
        assert_eq!(best, ["first", "real gain"]);
    }

    #[test]
    fn serialises_the_score_with_its_parts() {
        let rates = Rates {
            league: "Test".into(),
            currencies: Vec::new(),
        };
        let mut spirit = listing("spirit", 5.0, 0.0, true);
        spirit.impact.max_hit_percent = Some(-13.3);
        spirit.impact.thresholds = vec![poe2::pob::model::ThresholdMove {
            keep: "SpiritUnreserved>=0".into(),
            before: -20.0,
            after: 5.0,
            progress: 1.0,
            fixed: true,
            without: None,
        }];

        let ranked = rank_listings(vec![spirit], &rates, None, Rank::Balanced);
        let json = serde_json::to_value(&ranked[0]).unwrap();
        assert!((json["score"].as_f64().unwrap() - 86.7).abs() < 1e-9);
        assert!((json["scoreBase"].as_f64().unwrap() + 13.3).abs() < 1e-9);
        assert_eq!(json["scoreCredit"], 100.0);
        assert_eq!(json["id"], "spirit");
        assert_eq!(json["bestValue"], false);

        let back: PricedListing = serde_json::from_value(json).unwrap();
        assert!((back.score - 86.7).abs() < 1e-9);
    }
}
