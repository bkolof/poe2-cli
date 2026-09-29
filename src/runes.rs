//! The rune optimiser: PoB's ranking of every augment a slot can take,
//! joined with poe.ninja's Currency Exchange prices.

use std::collections::HashMap;

use anyhow::Result;
use poe2::market::{self, Rates};
use poe2::pob::model::{RuneChoice, RuneSlot, Runes};
use serde::Serialize;

use crate::Rank;
use crate::report::{impact_columns, rank_name, score};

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

#[derive(Debug, Serialize)]
pub struct PricedChoice {
    #[serde(flatten)]
    pub choice: RuneChoice,
    /// What the augments the item does not hold yet cost on poe.ninja, in
    /// divines; none when one of them has no price.
    pub divines: Option<f64>,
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
                        choice,
                    })
                    .collect();
                choices.sort_by(|a, b| {
                    score(&b.choice.impact, by).total_cmp(&score(&a.choice.impact, by))
                });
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
                print_choice(choice, &choice.choice.runes.join(""), &replacing, rates, by);
            }
        }

        if !priced.sets.is_empty() {
            println!(
                "  In {} sockets, sets of {} augments (the best singles and the current ones):",
                slot.current.len(),
                slot.pool
            );

            for choice in &priced.sets {
                print_choice(choice, &choice.choice.runes.join(" + "), "", rates, by);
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

fn print_choice(choice: &PricedChoice, names: &str, note: &str, rates: &Rates, by: Rank) {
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

    for problem in &impact.problems {
        note.push_str(&format!(", {problem}"));
    }

    println!(
        "  {:>6.1}  {}  {:<10}{names}{note}",
        score(impact, by),
        impact_columns(impact),
        price
    );
}

#[cfg(test)]
mod tests {
    use poe2::pob::model::{Impact, RuneSkips};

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
                life: 0.0,
                energy_shield: 0.0,
                ward: None,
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
