//! The rune optimiser: PoB's ranking of every augment a slot can take,
//! joined with poe.ninja's Currency Exchange prices.

use std::collections::HashMap;

use anyhow::Result;
use poe2::market::{self, Rates};
use poe2::pob::model::{RuneChoice, RuneSlot, Runes};
use serde::Serialize;

use crate::Rank;
use crate::report::{
    impact_columns, impact_notes, print_whole_hits, rank_by_score, rank_name, row_notes, score,
    score_credit, score_text,
};

/// The exchange overviews that price augments, by PoB's augment type.
const AUGMENT_EXCHANGES: &[(&str, &str)] = &[
    ("Rune", "Runes"),
    ("SoulCore", "SoulCores"),
    ("Idol", "Idols"),
];

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PricedSlot {
    #[serde(flatten)]
    pub slot: RuneSlot,
    pub singles: Vec<PricedChoice>,
    pub sets: Vec<PricedChoice>,
}

#[derive(Debug)]
pub struct PricedChoice {
    pub choice: RuneChoice,
    /// What the augments the item does not hold yet cost on poe.ninja, in
    /// divines; none when one of them has no price.
    pub divines: Option<f64>,
    /// The ranking score, as `score` gives it.
    pub score: f64,
}

/// As trade listings: the choice, its price and score, the score's parts
/// (`scoreCredit` for the thresholds it meets or moves toward, `scoreBase`
/// for the rest) and its notes, each complete in itself (`impact_notes`),
/// as JSON has no list header to say how defence was counted.
impl Serialize for PricedChoice {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        #[derive(Serialize)]
        #[serde(rename_all = "camelCase")]
        struct Parts<'a> {
            #[serde(flatten)]
            choice: &'a RuneChoice,
            divines: Option<f64>,
            score: f64,
            score_base: f64,
            score_credit: f64,
            #[serde(skip_serializing_if = "Vec::is_empty")]
            notes: Vec<String>,
        }

        let credit = score_credit(&self.choice.impact);
        Parts {
            choice: &self.choice,
            divines: self.divines,
            score: self.score,
            score_base: self.score - credit,
            score_credit: credit,
            notes: impact_notes(&self.choice.impact),
        }
        .serialize(serializer)
    }
}

/// poe.ninja's prices for the augment types in the ranking, by folded name.
pub fn prices(league: &str, runes: &Runes) -> Result<HashMap<String, f64>> {
    let mut prices = HashMap::new();

    for (pob_type, exchange) in AUGMENT_EXCHANGES {
        if !runes.types.values().any(|t| t == pob_type) {
            continue;
        }

        let kind = market::ExchangeType::find(exchange).map_err(anyhow::Error::msg)?;

        for currency in market::exchange_prices(league, kind)? {
            prices.insert(market::fold(&currency.name), currency.divines);
        }
    }

    Ok(prices)
}

/// The choices that improve the build, best first, at most `limit` of each
/// kind per slot, priced.
pub fn rank(
    runes: Runes,
    prices: &HashMap<String, f64>,
    by: Rank,
    limit: usize,
) -> Vec<PricedSlot> {
    runes
        .slots
        .into_iter()
        .map(|mut slot| {
            let current = slot.current.clone();
            let priced = |choices: Vec<RuneChoice>| -> Vec<PricedChoice> {
                let mut choices: Vec<PricedChoice> = choices
                    .into_iter()
                    .filter(|c| score(&c.impact, by) > 0.0)
                    .map(|choice| PricedChoice {
                        divines: cost(&choice, &current, prices),
                        score: score(&choice.impact, by),
                        choice,
                    })
                    .collect();
                rank_by_score(&mut choices, |c| c.score, |c| &c.choice.impact);
                choices.truncate(limit);
                choices
            };
            let singles = priced(std::mem::take(&mut slot.singles));
            let sets = priced(std::mem::take(&mut slot.sets));
            PricedSlot {
                slot,
                singles,
                sets,
            }
        })
        .collect()
}

/// The price of the augments a choice needs beyond what the item holds.
fn cost(choice: &RuneChoice, current: &[String], prices: &HashMap<String, f64>) -> Option<f64> {
    let mut held: Vec<&String> = current.iter().collect();
    let mut total = 0.0;

    for rune in &choice.runes {
        if let Some(at) = held.iter().position(|h| *h == rune) {
            held.remove(at);
            continue;
        }

        total += prices.get(&market::fold(rune))?;
    }

    Some(total)
}

pub fn print(slots: &[PricedSlot], level: u32, league: &str, rates: &Rates, by: Rank) {
    println!(
        "Augments ranked by {}, priced on poe.ninja's Currency Exchange in {league}.",
        rank_name(by)
    );
    print_whole_hits(
        slots
            .iter()
            .flat_map(|s| s.singles.iter().chain(&s.sets))
            .map(|c| &c.choice.impact),
    );

    for priced in slots {
        let slot = &priced.slot;
        println!("\n{}", slot_line(slot));

        if slot.current.is_empty() {
            println!("  No socket to change.");
            continue;
        }

        let mut left_out = Vec::new();

        if slot.skipped.over_limit > 0 {
            left_out.push(format!("{} past an augment limit", slot.skipped.over_limit));
        }

        if slot.skipped.level > 0 {
            left_out.push(format!("{} above level {level}", slot.skipped.level));
        }

        println!(
            "  {} tried{}",
            slot.tried,
            if left_out.is_empty() {
                String::new()
            } else {
                format!("; left out: {}", left_out.join(", "))
            }
        );

        if priced.singles.is_empty() {
            println!("  Nothing improves on what it holds.");
        } else {
            println!("  In one socket:");

            for choice in &priced.singles {
                let replacing = match choice.choice.replacing.as_deref() {
                    Some("None") => ", in the empty socket".to_string(),
                    Some(rune) => format!(", replacing {rune}"),
                    None => String::new(),
                };
                println!(
                    "{}",
                    choice_line(choice, &choice.choice.runes.join(""), &replacing, rates)
                );
            }
        }

        if !priced.sets.is_empty() {
            println!(
                "  In {} sockets, sets of {} augments (the best singles and the current ones):",
                slot.current.len(),
                slot.pool
            );

            for choice in &priced.sets {
                println!(
                    "{}",
                    choice_line(choice, &choice.choice.runes.join(" + "), "", rates)
                );
            }
        }
    }
}

/// "Boots: Ghoul Pace, Daggerfoot Shoes, 1 socket, socket-bound: Uhtred's
/// Sidereus", with the augments that can change after the count.
fn slot_line(slot: &RuneSlot) -> String {
    let mut line = format!(
        "{}: {}, {} socket{}",
        slot.slot,
        slot.item,
        slot.sockets,
        if slot.sockets == 1 { "" } else { "s" }
    );

    if !slot.current.is_empty() {
        line.push_str(&format!(": {}", slot.current.join(", ")));
    }

    if !slot.fixed.is_empty() {
        let separator = if slot.current.is_empty() { "," } else { ";" };
        line.push_str(&format!(
            "{separator} socket-bound: {}",
            slot.fixed.join(", ")
        ));
    }

    line
}

/// A choice's row: its score as trade listings show it (threshold credit
/// apart), what it changes, its price, and its problems and notes.
fn choice_line(choice: &PricedChoice, names: &str, note: &str, rates: &Rates) -> String {
    let impact = &choice.choice.impact;
    let price = match choice.divines {
        Some(divines) => {
            let text = rates.format(divines);

            // Cheap runes round to nothing in exalted orbs.
            if divines > 0.0 && text == "0 ex" {
                "<1 ex".to_string()
            } else {
                text
            }
        }
        None => "no price".into(),
    };
    let mut note = note.to_string();

    for problem in impact.problems.iter().chain(&row_notes(impact)) {
        note.push_str(&format!(", {problem}"));
    }

    format!(
        "  {:>6}  {}  {:<10}{names}{note}",
        score_text(choice.score, impact),
        impact_columns(impact),
        price
    )
}

#[cfg(test)]
mod tests {
    use poe2::pob::model::{Impact, RuneSkips, ThresholdMove, WardChange};

    use super::*;

    #[test]
    fn prices_only_the_augments_to_buy() {
        let choice = |runes: &[&str]| RuneChoice {
            runes: runes.iter().map(|r| r.to_string()).collect(),
            replacing: None,
            impact: Impact {
                points: 1,
                dps_percent: 1.0,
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
                thresholds: Vec::new(),
            },
        };
        let prices = HashMap::from([("iron rune".into(), 0.5), ("soul core".into(), 2.0)]);
        let current = ["Iron Rune".to_string(), "Storm Rune".to_string()];

        assert_eq!(
            cost(&choice(&["Iron Rune", "Soul Core"]), &current, &prices),
            Some(2.0)
        );
        assert_eq!(
            cost(&choice(&["Iron Rune", "Iron Rune"]), &current, &prices),
            Some(0.5)
        );
        assert_eq!(
            cost(&choice(&["Iron Rune", "Unpriced"]), &current, &prices),
            None
        );
    }

    #[test]
    fn explains_a_score_as_trade_listings_do() {
        let rates = Rates {
            league: "Test".into(),
            currencies: vec![market::Currency {
                id: "exalted".into(),
                name: "Exalted Orb".into(),
                divines: 0.01,
            }],
        };
        let choice = RuneChoice {
            runes: vec!["Rune of the Blossom".into()],
            replacing: None,
            impact: Impact {
                points: 1,
                dps_percent: 0.0,
                ehp_percent: -0.02,
                max_hit_percent: Some(-2.0),
                max_hits: Vec::new(),
                average_max_hit_percent: Some(-3.98),
                life: 0.0,
                energy_shield: -208.0,
                ward: Some(WardChange {
                    before: 117.0,
                    after: 67.0,
                }),
                hits: None,
                conditions: Vec::new(),
                problems: Vec::new(),
                thresholds: vec![ThresholdMove {
                    keep: "SpiritUnreserved>=0".into(),
                    before: -20.0,
                    after: -7.0,
                    progress: 0.138,
                    fixed: false,
                    without: None,
                }],
            },
        };
        let priced = PricedChoice {
            score: score(&choice.impact, Rank::Balanced),
            divines: Some(0.61),
            choice,
        };

        let line = choice_line(&priced, "Rune of the Blossom", "", &rates);
        assert!(
            line.starts_with(
                "  -2.0 + 6.9 Spirit      0.0% DPS    -0.0% EHP    -4.0% max hit       0 life   -208 ES  61 ex"
            ),
            "{line}"
        );
        assert!(line.ends_with(
            "Rune of the Blossom, covers 14% of the Spirit shortfall (-20 to -7 unreserved), \
             Runic Ward 117 to 67: ranked by the lowest max hit (-2.0%) rather than EHP (-0.0%)"
        ));

        let json = serde_json::to_value(&priced).unwrap();
        assert!((json["score"].as_f64().unwrap() - 4.9).abs() < 1e-9);
        assert!((json["scoreBase"].as_f64().unwrap() + 2.0).abs() < 1e-9);
        assert!((json["scoreCredit"].as_f64().unwrap() - 6.9).abs() < 1e-9);
        assert_eq!(json["notes"].as_array().unwrap().len(), 2);
        assert_eq!(json["runes"][0], "Rune of the Blossom");
        assert_eq!(json["divines"], 0.61);
    }

    #[test]
    fn counts_socket_bound_augments_as_sockets() {
        let slot = |sockets, current: &[&str], fixed: &[&str]| RuneSlot {
            slot: "Boots".into(),
            item: "Ghoul Pace, Daggerfoot Shoes".into(),
            sockets,
            current: current.iter().map(|r| r.to_string()).collect(),
            fixed: fixed.iter().map(|r| r.to_string()).collect(),
            tried: 0,
            skipped: RuneSkips {
                over_limit: 0,
                level: 0,
            },
            singles: Vec::new(),
            sets: Vec::new(),
            pool: 0,
        };

        assert_eq!(
            slot_line(&slot(1, &[], &["Uhtred's Sidereus"])),
            "Boots: Ghoul Pace, Daggerfoot Shoes, 1 socket, socket-bound: Uhtred's Sidereus"
        );
        assert_eq!(
            slot_line(&slot(2, &["Iron Rune"], &["Uhtred's Sidereus"])),
            "Boots: Ghoul Pace, Daggerfoot Shoes, 2 sockets: Iron Rune; socket-bound: Uhtred's Sidereus"
        );
        assert_eq!(
            slot_line(&slot(0, &[], &[])),
            "Boots: Ghoul Pace, Daggerfoot Shoes, 0 sockets"
        );
    }
}
