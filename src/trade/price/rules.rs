//! Which mods set an item's price, and which are filler: the trading
//! judgement behind price checks, kept in one place to tune. The defaults
//! follow Exiled Exchange 2, the PoE2 fork of Awakened PoE Trade, and
//! community pricing guides.

use crate::pob::model::{PriceItem, PriceMod};

/// A weapon is searched by its physical or elemental DPS when that makes up
/// at least this share of its damage, else by its total DPS.
pub const MAIN_DAMAGE_SHARE: f64 = 0.67;

/// Elemental damage makes a weapon's total DPS count too from this share on.
pub const MINOR_DAMAGE_SHARE: f64 = 0.15;

/// Tiers from the best down to this one set an item's price; lower ones are
/// left out. Exiled Exchange 2 enables mods of tier 2 or better.
pub const BEST_TIERS: u32 = 2;

/// Stats that set an item's price at any tier. Rarity's tiers top out at low
/// item levels, so its tier says little about its value. Damage gained as
/// extra damage is the best damage stat weapons roll.
const ALWAYS: &[&str] = &[
    "increased Movement Speed",
    "to Level of all",
    "to Spirit",
    "increased Rarity of Items found",
    "as Extra",
];

/// Stats traders do not pay for.
const NEVER: &[&str] = &[
    "Light Radius",
    "reduced Attribute Requirements",
    "to Stun Threshold",
    "Thorns damage",
    "per enemy killed",
    "Stun Buildup",
    "Stun Duration",
    "Duration on you",
    "Duration of Bleeding on You",
    "to Accuracy Rating",
    "Life Regeneration per second",
];

/// How a price check uses a stat.
#[derive(Debug, Clone, PartialEq)]
pub enum Use {
    /// It sets the price: every search requires it, dropping it only last.
    Key,
    /// It adds a little: searches require it only while enough listings have it.
    Filler,
    /// Not searched, for this reason.
    LeftOut(String),
}

/// Whether a stat sets an item's price at any tier.
pub fn sets_price(m: &PriceMod) -> bool {
    ALWAYS.iter().any(|t| m.text.contains(t))
}

/// How a price check uses a stat. A hybrid mod's lines are judged together:
/// they share its tier, and `sets_price` says whether any of them sets
/// prices at any tier. Crafted mods cost any item with a free affix no more
/// than the craft, so they are left out.
pub fn judge(m: &PriceMod, sets_price: bool) -> Use {
    if m.crafted {
        return Use::LeftOut("crafted, which any item with a free affix can have".into());
    }

    if m.kind == "implicit" {
        return Use::LeftOut("comes with the base".into());
    }

    if NEVER.iter().any(|t| m.text.contains(t)) {
        return Use::LeftOut("rarely adds value".into());
    }

    if sets_price {
        return Use::Key;
    }

    match (m.tier, m.tiers) {
        (Some(tier), Some(tiers)) if tier > BEST_TIERS => {
            Use::LeftOut(format!("low tier, {tier} of {tiers}"))
        }
        (Some(_), _) => Use::Key,
        // PoB knows no mod for it, so its worth is unknown.
        (None, _) => Use::Filler,
    }
}

/// The item level a normal or magic base is searched at: its own, capped at
/// the level where the best mods can roll, or none when it is too low to be
/// worth crafting on. Jewels, flasks and charms are not priced by item level.
pub fn base_item_level(item: &PriceItem) -> Option<u32> {
    let category = item.category.as_deref().unwrap_or_default();
    let level = item.item_level?;

    if !(item.rarity == "NORMAL" || item.rarity == "MAGIC")
        || category.starts_with("jewel")
        || category.starts_with("flask")
    {
        return None;
    }

    // Spell skill levels, the best mods on wands and staves, roll at 81.
    let cap = if category == "weapon.wand" || category == "weapon.staff" {
        81
    } else {
        82
    };
    (level + 15 >= cap).then(|| level.min(cap))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn m(text: &str, kind: &str, tier: Option<u32>) -> PriceMod {
        PriceMod {
            text: text.into(),
            kind: kind.into(),
            tier,
            tiers: tier.map(|_| 8),
            ..Default::default()
        }
    }

    fn item(rarity: &str, category: &str, level: u32) -> PriceItem {
        serde_json::from_value(serde_json::json!({
            "slot": "Boots", "name": "x", "base": "x", "rarity": rarity, "unique": false,
            "category": category, "corrupted": false, "itemLevel": level,
        }))
        .unwrap()
    }

    #[test]
    fn keeps_the_best_tiers_and_stats_that_set_prices() {
        let use_of = |m: PriceMod| {
            let sets = sets_price(&m);
            judge(&m, sets)
        };
        let left_out = |u: Use| matches!(u, Use::LeftOut(_));

        assert!(left_out(use_of(m(
            "+89 to Stun Threshold",
            "explicit",
            Some(1)
        ))));
        assert!(left_out(use_of(m(
            "5% increased Movement Speed",
            "implicit",
            None
        ))));
        assert_eq!(
            use_of(m("15% increased Movement Speed", "explicit", Some(6))),
            Use::Key
        );
        assert_eq!(
            use_of(m(
                "Gain 26% of Damage as Extra Chaos Damage",
                "explicit",
                Some(6)
            )),
            Use::Key
        );
        assert_eq!(
            use_of(m("30% increased Spell Damage", "explicit", Some(2))),
            Use::Key
        );
        assert_eq!(
            use_of(m("12% increased Spell Damage", "explicit", Some(5))),
            Use::LeftOut("low tier, 5 of 8".into())
        );
        assert_eq!(use_of(m("Some new mod", "explicit", None)), Use::Filler);

        // A crafted mod is left out even when it sets prices elsewhere.
        let mut crafted = m("+1 to Level of all Spell Skills", "explicit", None);
        crafted.crafted = true;
        assert!(left_out(use_of(crafted)));

        // A hybrid mod's low tier line is key when another of its lines is.
        assert_eq!(
            judge(&m("+30 to maximum Mana", "explicit", Some(4)), true),
            Use::Key
        );
    }

    #[test]
    fn prices_crafting_bases_by_item_level() {
        assert_eq!(
            base_item_level(&item("NORMAL", "armour.boots", 84)),
            Some(82)
        );
        assert_eq!(base_item_level(&item("MAGIC", "weapon.wand", 81)), Some(81));
        assert_eq!(base_item_level(&item("NORMAL", "armour.boots", 60)), None);
        assert_eq!(base_item_level(&item("RARE", "armour.boots", 84)), None);
        assert_eq!(base_item_level(&item("MAGIC", "jewel", 84)), None);
    }
}
