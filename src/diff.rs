//! What differs between two builds, from PoB's descriptions of both. The
//! comparison goes from one build to the other: "added" is what the second
//! has and the first lacks.

use std::collections::{BTreeMap, BTreeSet};

use serde::Serialize;

use crate::pob::model::{DescribedItem, DescribedPassive, Description, SupportFor, ValueRequest};

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Diff {
    pub class: Option<Change<String>>,
    pub level: Option<Change<u32>>,
    pub passives: Changes<DescribedPassive>,
    pub skills: SkillChanges,
    pub items: Vec<ItemChange>,
    /// What the second build names that PoB does not know.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub unresolved: Vec<String>,
}

#[derive(Debug, PartialEq, Serialize)]
pub struct Change<T> {
    pub from: T,
    pub to: T,
}

#[derive(Debug, Serialize)]
pub struct Changes<T> {
    pub added: Vec<T>,
    pub removed: Vec<T>,
}

#[derive(Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SkillChanges {
    /// Active skill gems.
    pub added: Vec<String>,
    pub removed: Vec<String>,
    /// Support changes for the active skills both builds have.
    pub supports: Vec<SupportChange>,
    /// Active skill gems whose level differs, where both builds give one.
    pub levels: Vec<LevelChange>,
}

#[derive(Debug, Serialize)]
pub struct SupportChange {
    pub skill: String,
    pub added: Vec<String>,
    pub removed: Vec<String>,
}

#[derive(Debug, Serialize)]
pub struct LevelChange {
    pub skill: String,
    pub from: u32,
    pub to: u32,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ItemChange {
    pub slot: String,
    pub from: Option<ItemName>,
    pub to: Option<ItemName>,
    /// Mod lines only the second item has.
    pub added_mods: Vec<String>,
    pub removed_mods: Vec<String>,
    /// Mods both items have, with different values.
    pub changed_mods: Vec<Change<String>>,
    /// The second item is a guide's list of the mods it wants: its values
    /// are the site's lowest tiers, so only the mods missing count.
    pub wishlist: bool,
    /// The second item as PoB saves it, to value it in the first build.
    #[serde(skip)]
    pub text: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct ItemName {
    pub name: String,
    pub base: Option<String>,
    pub rarity: String,
}

impl Diff {
    pub fn new(from: &Description, to: &Description) -> Self {
        let class = |d: &Description| {
            [d.class.as_deref(), d.ascendancy.as_deref()]
                .into_iter()
                .flatten()
                .collect::<Vec<_>>()
                .join(" ")
        };
        let (from_class, to_class) = (class(from), class(to));
        let level = match (from.level, to.level) {
            (Some(a), Some(b)) if a != b => Some(Change { from: a, to: b }),
            _ => None,
        };

        Self {
            class: (from_class != to_class && !to_class.is_empty()).then_some(Change {
                from: from_class,
                to: to_class,
            }),
            level,
            passives: passive_changes(&from.passives, &to.passives),
            skills: skill_changes(from, to),
            items: item_changes(&from.items, &to.items),
            unresolved: to.unresolved.clone(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.class.is_none()
            && self.level.is_none()
            && self.passives.added.is_empty()
            && self.passives.removed.is_empty()
            && self.skills.added.is_empty()
            && self.skills.removed.is_empty()
            && self.skills.supports.is_empty()
            && self.skills.levels.is_empty()
            && self.items.is_empty()
    }

    /// The pieces of the second build that PoB can value in the first:
    /// named passives one by one, all added passives at once, items and
    /// supports for skills both have. Weapon-set passives are left out: the
    /// calculator allocates passives to the main tree.
    pub fn value_request(&self) -> ValueRequest {
        let main_tree = || {
            self.passives
                .added
                .iter()
                .filter(|p| p.weapon_set.is_none())
        };

        ValueRequest {
            passives: main_tree()
                .filter(|p| p.kind != "small" && p.kind != "jewel socket")
                .map(|p| p.id)
                .collect(),
            together: main_tree().map(|p| p.id).collect(),
            items: self
                .items
                .iter()
                .filter_map(|i| {
                    Some(crate::pob::model::ItemInSlot {
                        slot: i.slot.clone(),
                        text: i.text.clone()?,
                    })
                })
                .collect(),
            supports: self
                .skills
                .supports
                .iter()
                .flat_map(|change| {
                    change.added.iter().map(|support| SupportFor {
                        skill: change.skill.clone(),
                        support: support.clone(),
                    })
                })
                .collect(),
        }
    }
}

fn passive_changes(
    from: &[DescribedPassive],
    to: &[DescribedPassive],
) -> Changes<DescribedPassive> {
    let key = |p: &DescribedPassive| (p.id, p.weapon_set);
    let from_keys: BTreeSet<_> = from.iter().map(key).collect();
    let to_keys: BTreeSet<_> = to.iter().map(key).collect();

    Changes {
        added: to
            .iter()
            .filter(|p| !from_keys.contains(&key(p)))
            .cloned()
            .collect(),
        removed: from
            .iter()
            .filter(|p| !to_keys.contains(&key(p)))
            .cloned()
            .collect(),
    }
}

/// Each active skill gem with its level and the supports in its groups.
fn skills(description: &Description) -> BTreeMap<String, (Option<u32>, BTreeSet<String>)> {
    let mut skills: BTreeMap<String, (Option<u32>, BTreeSet<String>)> = BTreeMap::new();

    for group in &description.skills {
        let supports: BTreeSet<String> = group
            .gems
            .iter()
            .filter(|g| g.support)
            .map(|g| g.name.clone())
            .collect();

        for gem in group.gems.iter().filter(|g| !g.support) {
            let entry = skills.entry(gem.name.clone()).or_default();
            entry.0 = entry.0.max(gem.level);
            entry.1.extend(supports.iter().cloned());
        }
    }

    skills
}

fn skill_changes(from: &Description, to: &Description) -> SkillChanges {
    let (from, to) = (skills(from), skills(to));
    let mut changes = SkillChanges {
        added: to
            .keys()
            .filter(|s| !from.contains_key(*s))
            .cloned()
            .collect(),
        removed: from
            .keys()
            .filter(|s| !to.contains_key(*s))
            .cloned()
            .collect(),
        ..Default::default()
    };

    for (skill, (to_level, to_supports)) in &to {
        let Some((from_level, from_supports)) = from.get(skill) else {
            continue;
        };
        let added: Vec<String> = to_supports.difference(from_supports).cloned().collect();
        let removed: Vec<String> = from_supports.difference(to_supports).cloned().collect();

        if !added.is_empty() || !removed.is_empty() {
            changes.supports.push(SupportChange {
                skill: skill.clone(),
                added,
                removed,
            });
        }

        if let (Some(a), Some(b)) = (from_level, to_level)
            && a != b
        {
            changes.levels.push(LevelChange {
                skill: skill.clone(),
                from: *a,
                to: *b,
            });
        }
    }

    changes
}

/// A mod line with its numbers replaced, to pair the same mod at different
/// values.
fn template(line: &str) -> String {
    let mut out = String::new();
    let mut in_number = false;

    for c in line.chars() {
        if c.is_ascii_digit() || (in_number && c == '.') {
            if !in_number {
                out.push('#');
            }

            in_number = true;
        } else {
            in_number = false;
            out.push(c);
        }
    }

    out
}

fn item_changes(from: &[DescribedItem], to: &[DescribedItem]) -> Vec<ItemChange> {
    let mut slots: Vec<&str> = to.iter().map(|i| i.slot.as_str()).collect();

    for item in from {
        if !slots.contains(&item.slot.as_str()) {
            slots.push(&item.slot);
        }
    }

    slots
        .into_iter()
        .filter_map(|slot| {
            let a = from.iter().find(|i| i.slot == slot);
            let b = to.iter().find(|i| i.slot == slot);
            item_change(slot, a, b)
        })
        .collect()
}

/// What makes two items the same: a unique's name, or another item's base.
/// A guide's rares have no names of their own.
fn identity(item: &DescribedItem) -> String {
    if item.rarity == "UNIQUE" || item.rarity == "RELIC" {
        item.name.clone()
    } else {
        item.base.clone().unwrap_or_else(|| item.name.clone())
    }
}

fn item_change(
    slot: &str,
    from: Option<&DescribedItem>,
    to: Option<&DescribedItem>,
) -> Option<ItemChange> {
    let name = |item: &DescribedItem| ItemName {
        name: item.name.clone(),
        base: item.base.clone(),
        rarity: item.rarity.clone(),
    };
    let wishlist = to.is_some_and(|i| i.wishlist);
    let mut change = ItemChange {
        slot: slot.to_string(),
        from: from.map(name),
        to: to.map(name),
        added_mods: Vec::new(),
        removed_mods: Vec::new(),
        changed_mods: Vec::new(),
        wishlist,
        text: to.filter(|i| !i.wishlist).map(|i| i.text.clone()),
    };

    let (Some(a), Some(b)) = (from, to) else {
        return Some(change);
    };
    let same = identity(a) == identity(b);
    let unique = |i: &DescribedItem| i.rarity == "UNIQUE" || i.rarity == "RELIC";

    // A different unique's mods are all different; the name says it all.
    if !same && (unique(a) || unique(b)) {
        return Some(change);
    }

    let mut removed: Vec<&String> = a.mods.iter().filter(|m| !b.mods.contains(m)).collect();
    let mut added: Vec<&String> = b.mods.iter().filter(|m| !a.mods.contains(m)).collect();

    added.retain(|line| {
        let paired = removed
            .iter()
            .position(|old| template(old) == template(line));

        match paired {
            Some(index) => {
                let old = removed.remove(index);

                if !wishlist {
                    change.changed_mods.push(Change {
                        from: old.clone(),
                        to: (*line).clone(),
                    });
                }

                false
            }
            None => true,
        }
    });

    if wishlist {
        // Which mods the guide wants is what counts, not the site's values.
        change.added_mods = added.into_iter().map(|line| template(line)).collect();
    } else {
        change.added_mods = added.into_iter().cloned().collect();
        change.removed_mods = removed.into_iter().cloned().collect();
    }

    let unchanged = change.added_mods.is_empty()
        && change.removed_mods.is_empty()
        && change.changed_mods.is_empty();

    (!same || !unchanged).then_some(change)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pob::model::{DescribedGem, DescribedGroup};

    fn passive(id: u32, name: &str, kind: &str, weapon_set: Option<u8>) -> DescribedPassive {
        DescribedPassive {
            id,
            name: name.into(),
            kind: kind.into(),
            weapon_set,
        }
    }

    fn gem(name: &str, level: Option<u32>, support: bool) -> DescribedGem {
        DescribedGem {
            name: name.into(),
            level,
            support,
        }
    }

    fn item(slot: &str, name: &str, base: &str, rarity: &str, mods: &[&str]) -> DescribedItem {
        DescribedItem {
            slot: slot.into(),
            name: name.into(),
            base: Some(base.into()),
            rarity: rarity.into(),
            mods: mods.iter().map(|m| m.to_string()).collect(),
            text: format!("{name}\n{base}"),
            wishlist: false,
        }
    }

    #[test]
    fn compares_two_descriptions() {
        let from = Description {
            class: Some("Monk".into()),
            ascendancy: Some("Invoker".into()),
            level: Some(90),
            passives: vec![
                passive(1, "Kept", "notable", None),
                passive(2, "Dropped", "keystone", None),
                passive(3, "Swap", "small", Some(1)),
            ],
            skills: vec![DescribedGroup {
                gems: vec![
                    gem("Ice Nova", Some(18), false),
                    gem("Pierce", Some(1), true),
                ],
            }],
            items: vec![
                item(
                    "Gloves",
                    "Grip",
                    "Vaal Gloves",
                    "RARE",
                    &["+40 to maximum Life", "+20% to Fire Resistance"],
                ),
                item(
                    "Boots",
                    "Same",
                    "Stacked Sabatons",
                    "RARE",
                    &["+1 to Level"],
                ),
                item("Belt", "Old Belt", "Plate Belt", "RARE", &[]),
            ],
            unresolved: Vec::new(),
        };
        let to = Description {
            class: Some("Monk".into()),
            ascendancy: Some("Invoker".into()),
            level: Some(92),
            passives: vec![
                passive(1, "Kept", "notable", None),
                passive(3, "Swap", "small", Some(2)),
                passive(4, "New", "notable", None),
            ],
            skills: vec![
                DescribedGroup {
                    gems: vec![
                        gem("Ice Nova", Some(20), false),
                        gem("Concentrated Area", Some(1), true),
                    ],
                },
                DescribedGroup {
                    gems: vec![gem("Spark", None, false)],
                },
            ],
            items: vec![
                item(
                    "Gloves",
                    "Guide",
                    "Vaal Gloves",
                    "RARE",
                    &["+59 to maximum Life", "+35% to Cold Resistance"],
                ),
                item(
                    "Boots",
                    "Same",
                    "Stacked Sabatons",
                    "RARE",
                    &["+1 to Level"],
                ),
                item("Helmet", "Crown", "Iron Crown", "UNIQUE", &["Some mod"]),
            ],
            unresolved: vec!["gem nosuchgem".into()],
        };

        let diff = Diff::new(&from, &to);

        assert!(diff.class.is_none());
        assert_eq!(diff.level, Some(Change { from: 90, to: 92 }));
        let ids = |list: &[DescribedPassive]| {
            list.iter()
                .map(|p| (p.id, p.weapon_set))
                .collect::<Vec<_>>()
        };
        assert_eq!(ids(&diff.passives.added), [(3, Some(2)), (4, None)]);
        assert_eq!(ids(&diff.passives.removed), [(2, None), (3, Some(1))]);

        assert_eq!(diff.skills.added, ["Spark"]);
        assert!(diff.skills.removed.is_empty());
        assert_eq!(diff.skills.supports[0].added, ["Concentrated Area"]);
        assert_eq!(diff.skills.supports[0].removed, ["Pierce"]);
        assert_eq!(diff.skills.levels[0].to, 20);

        let slots: Vec<&str> = diff.items.iter().map(|i| i.slot.as_str()).collect();
        assert_eq!(slots, ["Gloves", "Helmet", "Belt"]);
        let gloves = &diff.items[0];
        assert_eq!(gloves.changed_mods[0].to, "+59 to maximum Life");
        assert_eq!(gloves.added_mods, ["+35% to Cold Resistance"]);
        assert_eq!(gloves.removed_mods, ["+20% to Fire Resistance"]);
        assert!(diff.items[2].to.is_none());
        assert_eq!(diff.unresolved, ["gem nosuchgem"]);

        let request = diff.value_request();
        assert_eq!(request.passives, [4]);
        assert_eq!(request.together, [4]);
        assert_eq!(request.items.len(), 2);
        assert_eq!(request.supports[0].support, "Concentrated Area");

        assert!(Diff::new(&from, &from).is_empty());
    }

    #[test]
    fn templates_numbers() {
        assert_eq!(template("+59 to maximum Life"), "+# to maximum Life");
        assert_eq!(template("1.5% of Damage"), "#% of Damage");
    }
}
