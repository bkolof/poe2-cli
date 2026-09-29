//! What the Lua API in `api.lua` returns, field for field.

use std::collections::BTreeMap;
use std::str::FromStr;

use anyhow::{Context, bail};
use serde::{Deserialize, Serialize};

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BuildInfo {
    pub class: String,
    pub ascendancy: Option<String>,
    pub level: u32,
    pub main_skill: Option<String>,
    /// Why the main skill deals no damage, when it doesn't.
    pub main_skill_problem: Option<String>,
    /// Number options a skill in the build reads that are still unset.
    pub unset_config: Option<Vec<UnsetConfig>>,
    /// Skills reserving more Spirit than the build has.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spirit_shortfall: Option<SpiritShortfall>,
    /// The enemy PoB calculates against.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub enemy: Option<Enemy>,
    /// "While you have an active Charm" mods, which PoB counts as always on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub charm_uptime: Option<CharmUptime>,
}

/// The build's "while you have an active Charm" mods and the charms PoB
/// counts as active for them. The game uses a charm only on its condition.
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct CharmUptime {
    /// Where the mods come from: items and passives.
    pub sources: Vec<String>,
    pub charms: Vec<ActiveCharm>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct ActiveCharm {
    pub name: String,
    /// When the game uses it, e.g. "Used when you become Frozen".
    pub used: String,
}

/// Listings whose "while you have an active Charm" mods PoB counts as always
/// on, with the note to show.
#[derive(Debug, Deserialize, Serialize)]
pub struct CharmListings {
    pub names: Vec<String>,
    pub note: String,
}

/// PoB's "Is the enemy a Boss?" option, which defaults to a Guardian or
/// Pinnacle Boss.
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct Enemy {
    /// The option's choice, as the config tab labels it ("No", "Standard
    /// Boss", "Guardian/Pinnacle Boss", ...).
    pub label: String,
    pub boss: bool,
    /// Whether it is PoB's default rather than set by the build or --config.
    pub default: bool,
}

/// The build reserves more Spirit than it has. PoB still calculates every
/// reserving skill as running; the game would not run them all.
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct SpiritShortfall {
    pub spirit: f64,
    pub reserved: f64,
    /// How much more Spirit the reservations need.
    pub short: f64,
    /// What each skill reserves, most first.
    #[serde(default)]
    pub skills: Vec<SpiritReservation>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct SpiritReservation {
    pub name: String,
    pub spirit: f64,
}

/// A config option a skill reads, or a resource the build has (Rage,
/// charges), that PoB counts as 0 until it is set.
#[derive(Debug, Deserialize, Serialize)]
pub struct UnsetConfig {
    pub var: String,
    pub label: String,
    /// The skill that reads it.
    pub skill: Option<String>,
    /// The build's maximum of the resource, e.g. MaximumRage.
    pub maximum: Option<f64>,
    /// A yes/no option (whether the build uses its charges), set to `true`.
    #[serde(default)]
    pub check: bool,
}

/// A config option to set, by its var or label, with its value as text.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ConfigSetting {
    pub key: String,
    pub value: String,
}

/// `--config "Total Resonance Count=300"`. PoB checks the key and the value
/// against the option once the build is loaded.
impl FromStr for ConfigSetting {
    type Err = anyhow::Error;

    fn from_str(text: &str) -> anyhow::Result<Self> {
        let (key, value) = text
            .split_once('=')
            .with_context(|| format!("'{text}' is not `option=value`"))?;
        let (key, value) = (key.trim(), value.trim());

        if key.is_empty() || value.is_empty() {
            bail!("'{text}' is not `option=value`");
        }

        Ok(Self {
            key: key.into(),
            value: value.into(),
        })
    }
}

/// `--keep "CritChance>=100"`: a stat of PoB's output the build depends on,
/// which a change must not break. PoB checks the stat once the build is loaded.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Keep {
    pub stat: String,
    pub op: String,
    pub value: f64,
}

impl FromStr for Keep {
    type Err = anyhow::Error;

    fn from_str(text: &str) -> anyhow::Result<Self> {
        let usage = || format!("'{text}' is not `stat>=number` (or <=, >, <)");
        // The two-character operators first, so `>=` is not read as `>`.
        let (stat, op, value) = [">=", "<=", ">", "<"]
            .iter()
            .find_map(|op| {
                text.split_once(op)
                    .map(|(stat, value)| (stat.trim(), *op, value.trim()))
            })
            .with_context(usage)?;
        let value = value.parse::<f64>().ok().with_context(usage)?;

        if stat.is_empty() {
            bail!(usage());
        }

        Ok(Self {
            stat: stat.into(),
            op: op.into(),
            value,
        })
    }
}

/// A --keep threshold the build does not meet as it is.
#[derive(Debug, Deserialize, Serialize)]
pub struct UnmetKeep {
    pub keep: String,
    pub value: f64,
}

/// An item to equip in a slot, as its text.
#[derive(Debug, Clone, Serialize)]
pub struct SlotItem {
    pub slot: String,
    pub item: String,
}

/// `--rune "Weapon 1=Soul Core of Topotante, None"`: the augments for the
/// item in a slot, socket by socket.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SlotRunes {
    pub slot: String,
    pub runes: Vec<String>,
}

impl FromStr for SlotRunes {
    type Err = anyhow::Error;

    fn from_str(text: &str) -> anyhow::Result<Self> {
        let usage = || format!("'{text}' is not `slot=augment, augment, ...`");
        let (slot, runes) = text.split_once('=').with_context(usage)?;
        let runes: Vec<String> = runes.split(',').map(|r| r.trim().to_string()).collect();

        if slot.trim().is_empty() || runes.iter().any(String::is_empty) {
            bail!(usage());
        }

        Ok(Self {
            slot: slot.trim().into(),
            runes,
        })
    }
}

/// `--add-mod "SLOT=TEXT"` or `--remove-mod "SLOT=TEXT"`: a mod line added to
/// the item in a slot, or the one line with TEXT in it taken out.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SlotMod {
    pub slot: String,
    pub add: Option<String>,
    pub remove: Option<String>,
}

impl SlotMod {
    pub fn add(text: &str) -> anyhow::Result<Self> {
        let (slot, line) = Self::split(text)?;
        Ok(Self {
            slot,
            add: Some(line),
            remove: None,
        })
    }

    pub fn remove(text: &str) -> anyhow::Result<Self> {
        let (slot, line) = Self::split(text)?;
        Ok(Self {
            slot,
            add: None,
            remove: Some(line),
        })
    }

    fn split(text: &str) -> anyhow::Result<(String, String)> {
        match text.split_once('=') {
            Some((slot, line)) if !slot.trim().is_empty() && !line.trim().is_empty() => {
                Ok((slot.trim().into(), line.trim().into()))
            }
            _ => bail!("'{text}' is not `slot=mod text`"),
        }
    }
}

/// `--gem "SKILL: CHANGE"`: a change to the socket group with a skill. One
/// of `add`, `remove` or `enabled` is set, or else a level and/or quality
/// for `gem` (the skill's own gem when absent).
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct GemChange {
    pub skill: String,
    pub add: Option<String>,
    pub remove: Option<String>,
    pub enabled: Option<bool>,
    pub gem: Option<String>,
    pub level: Option<u32>,
    pub quality: Option<u32>,
}

impl FromStr for GemChange {
    type Err = anyhow::Error;

    fn from_str(text: &str) -> anyhow::Result<Self> {
        let usage = || {
            format!(
                "'{text}' is not `skill: +support`, `skill: -gem`, `skill: [gem] level=N quality=N`, \
                 `skill: disable` or `skill: enable`"
            )
        };
        let (skill, change) = text.split_once(':').with_context(usage)?;
        let (skill, change) = (skill.trim(), change.trim());
        let mut parsed = Self {
            skill: skill.into(),
            ..Default::default()
        };

        if skill.is_empty() || change.is_empty() {
            bail!(usage());
        }

        if let Some(gem) = change.strip_prefix('+') {
            parsed.add = Some(gem.trim().into());
        } else if let Some(gem) = change.strip_prefix('-') {
            parsed.remove = Some(gem.trim().into());
        } else if change.eq_ignore_ascii_case("disable") || change.eq_ignore_ascii_case("enable") {
            parsed.enabled = Some(change.eq_ignore_ascii_case("enable"));
        } else {
            let mut name = Vec::new();

            for word in change.split_whitespace() {
                let number = |value: &str| value.parse::<u32>().ok().with_context(usage);

                match word.split_once('=') {
                    Some(("level", value)) => parsed.level = Some(number(value)?),
                    Some(("quality", value)) => parsed.quality = Some(number(value)?),
                    Some(_) => bail!(usage()),
                    None => name.push(word),
                }
            }

            if parsed.level.is_none() && parsed.quality.is_none() {
                bail!(usage());
            }

            parsed.gem = (!name.is_empty()).then(|| name.join(" "));
        }

        if [&parsed.add, &parsed.remove]
            .into_iter()
            .flatten()
            .any(String::is_empty)
        {
            bail!(usage());
        }

        Ok(parsed)
    }
}

/// A row of PoB's sidebar. A row without a label is a section break.
#[derive(Debug, Deserialize, Serialize)]
pub struct SidebarRow {
    pub label: Option<String>,
    pub value: Option<String>,
}

/// What a build has, as PoB shows it: gear, skills, passives, config and
/// PoB's warnings.
#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Sheet {
    pub build: BuildInfo,
    /// Equipped items in PoB's slot order, both weapon sets included.
    #[serde(default)]
    pub items: Vec<SheetItem>,
    /// Jewels in allocated passive tree sockets.
    #[serde(default)]
    pub jewels: Vec<SheetItem>,
    /// Runes socketed into the character (the Martial Artist's Runic Meridians).
    #[serde(default)]
    pub tattoos: Vec<Tattoo>,
    #[serde(default)]
    pub skill_groups: Vec<SkillGroup>,
    pub passives: Passives,
    /// Config values that differ from PoB's defaults.
    #[serde(default)]
    pub config: Vec<ConfigValue>,
    #[serde(default)]
    pub warnings: Vec<String>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SheetItem {
    pub slot: String,
    /// The passive tree socket a jewel is in.
    pub node_id: Option<u32>,
    pub name: String,
    pub base: String,
    pub rarity: String,
    /// Rune sockets, filled or not.
    pub sockets: u32,
    /// The runes and soul cores in the sockets.
    #[serde(default)]
    pub runes: Vec<String>,
    /// Whether a flask or charm is active in PoB's calculation.
    pub active: Option<bool>,
    /// The item as PoB saves it, which `whatif --item` takes back.
    pub text: String,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct Tattoo {
    pub slot: String,
    pub rune: String,
}

/// A socket group of PoB's skills tab.
#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SkillGroup {
    pub label: String,
    pub enabled: bool,
    /// The group of the build's main skill.
    pub main: bool,
    /// The item slot of a weapon's default attack or an item's skill.
    pub slot: Option<String>,
    /// "passive tree", "item" or "default attack" when not from a gem.
    pub granted_by: Option<String>,
    /// The one weapon set the group is used with; none for both.
    pub weapon_set: Option<u32>,
    /// The Spirit its skills reserve.
    pub spirit: u32,
    #[serde(default)]
    pub gems: Vec<Gem>,
    /// The active skills the gems make.
    #[serde(default)]
    pub skills: Vec<ActiveSkill>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Gem {
    pub name: String,
    pub level: u32,
    pub quality: u32,
    /// The level it is used at, when bonuses from gear raise it.
    pub effective_level: Option<u32>,
    pub support: bool,
    pub enabled: bool,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct ActiveSkill {
    pub name: String,
    /// The group's main active skill.
    pub main: bool,
    /// What using it costs, as PoB's sidebar shows it for the main skill.
    #[serde(default)]
    pub costs: Vec<SkillCost>,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct SkillCost {
    /// PoB's output key, such as `ManaCost` or `ManaPerSecondCost`.
    pub stat: String,
    pub label: String,
    pub value: String,
}

/// The allocated passives by name, and the points PoB's top bar counts.
#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Passives {
    #[serde(default)]
    pub keystones: Vec<Passive>,
    #[serde(default)]
    pub notables: Vec<Passive>,
    /// The ascendancy's notables.
    #[serde(default)]
    pub ascendancy: Vec<Passive>,
    pub points: Option<Points>,
    /// Each weapon set's own passive points.
    #[serde(default)]
    pub weapon_set_points: Vec<Points>,
    pub ascendancy_points: Option<Points>,
    /// The character level PoB estimates the allocated passives need.
    pub required_level: Option<u32>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Passive {
    /// The node id, which `whatif --unallocate` takes.
    pub id: u32,
    pub name: String,
    /// Set for passives only one weapon set has.
    pub weapon_set: Option<u32>,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct Points {
    pub used: u32,
    /// At most, as PoB counts them for a level 100 character.
    pub max: u32,
}

/// A config option the build sets away from PoB's default.
#[derive(Debug, Deserialize, Serialize)]
pub struct ConfigValue {
    /// The config tab's section.
    pub section: Option<String>,
    /// PoB's name for the option; none for custom modifiers.
    pub var: Option<String>,
    pub label: String,
    /// true or false, a number or a text, as PoB stores it.
    pub value: serde_json::Value,
    /// A list option's choice as PoB labels it, when that differs from the value.
    pub choice: Option<String>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SkillDps {
    pub name: String,
    pub group: Option<String>,
    pub slot: Option<String>,
    /// "passive tree" or "item" when the skill is not from a gem.
    pub granted_by: Option<String>,
    pub main: bool,
    /// PoB rates this skill by damage per use, so `combined_dps` is that
    /// damage rather than a rate.
    pub per_use: bool,
    pub combined_dps: f64,
    pub hit_dps: f64,
    pub dot_dps: f64,
    pub minion_dps: f64,
    pub average_damage: f64,
    pub speed: f64,
}

#[derive(Debug, Default, Serialize)]
pub struct WhatIfRequest {
    /// Item text as copied in game with Ctrl+C.
    pub item: Option<String>,
    /// Only compare the item in this slot, instead of every slot it fits.
    pub slot: Option<String>,
    pub allocate: Vec<String>,
    pub unallocate: Vec<String>,
    /// Items per slot, compared together with the runes and gem changes.
    pub items: Vec<SlotItem>,
    pub runes: Vec<SlotRunes>,
    pub mods: Vec<SlotMod>,
    pub gems: Vec<GemChange>,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct WhatIf {
    pub item: Option<String>,
    /// What several changes compared together did, e.g. "equipping X in
    /// Amulet, replacing Y".
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub actions: Vec<String>,
    /// What else to know, e.g. an added support that supports nothing.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<String>,
    /// Passive points allocated (paths included) and unallocated (dependents included).
    pub points: PassivePoints,
    /// The passives the requested names or ids resolved to.
    #[serde(default)]
    pub passives: Vec<ResolvedPassive>,
    pub results: Vec<WhatIfResult>,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct ResolvedPassive {
    pub id: u32,
    pub name: String,
    /// "allocate" or "unallocate".
    pub action: String,
    pub ascendancy: Option<String>,
    /// Points this passive adds (its path) or removes (its dependents).
    pub points: u32,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct PassivePoints {
    pub added: u32,
    pub removed: u32,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct WhatIfResult {
    pub slot: Option<String>,
    pub replacing: Option<String>,
    #[serde(default)]
    pub changes: Vec<StatChange>,
    /// What the change breaks that PoB still counts; see `Impact::problems`.
    #[serde(default)]
    pub problems: Vec<String>,
    /// Thresholds the build fails that the change meets or moves toward.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub thresholds: Vec<ThresholdMove>,
    /// The headline numbers rankings use, with Runic Ward before and after
    /// when the change moves it; problems and thresholds are the ones above.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub impact: Option<Impact>,
}

/// A stat that changed, formatted the way PoB shows it.
#[derive(Debug, Deserialize, Serialize)]
pub struct StatChange {
    pub stat: String,
    pub label: String,
    pub before: String,
    pub after: String,
    pub diff: String,
    pub percent: Option<f64>,
    pub better: bool,
}

/// How a change moves the headline numbers.
#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Impact {
    /// Passive points the change costs.
    pub points: u32,
    pub dps_percent: f64,
    pub ehp_percent: f64,
    /// The change in the lowest of PoB's max hits per damage type.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_hit_percent: Option<f64>,
    /// PoB's max hit per damage type before and after, for the types it
    /// reports.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub max_hits: Vec<MaxHitChange>,
    /// The average of the max hit changes, in percent, over the types with a
    /// finite max hit: half of the defence rankings count.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub average_max_hit_percent: Option<f64>,
    pub life: f64,
    pub energy_shield: f64,
    /// The build's Runic Ward before and after, when the change moves it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ward: Option<WardChange>,
    /// PoB's number of hits the build survives (`TotalNumberOfHits`) before
    /// and after, which its EHP is a multiple of; none when PoB counts it as
    /// endless.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hits: Option<HitsChange>,
    /// What the change breaks that the build depends on: Spirit short of
    /// reservations and unmet attribute requirements (which PoB still counts
    /// and the game would not), capped resistances, 100% crit chance and
    /// movement speed lost, --keep thresholds, and PoB's new item warnings
    /// (augment limits).
    /// For thresholds the build already fails, moving further from them.
    #[serde(default)]
    pub problems: Vec<String>,
    /// Thresholds the build fails (--keep ones, and Spirit short of its
    /// reservations) that the change meets or moves toward.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub thresholds: Vec<ThresholdMove>,
    /// Notes for the candidate's mods that count only on a condition the
    /// build's config sets ("counts only while the enemy is Ignited; the
    /// config assumes it is"): PoB counts them as always on.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub conditions: Vec<String>,
}

/// PoB's Runic Ward total before and after a change.
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct WardChange {
    pub before: f64,
    pub after: f64,
}

/// PoB's max hit of one damage type before and after a change.
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct MaxHitChange {
    /// "Physical", "Fire", "Cold", "Lightning" or "Chaos".
    pub kind: String,
    pub before: f64,
    pub after: f64,
}

/// PoB's hits survived before and after a change.
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct HitsChange {
    pub before: f64,
    pub after: f64,
}

/// A change toward a threshold the build does not meet.
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct ThresholdMove {
    /// As `--keep` takes it, e.g. "SpiritUnreserved>=0".
    pub keep: String,
    pub before: f64,
    pub after: f64,
    /// The share of the gap closed, 1 when it meets the threshold.
    pub progress: f64,
    /// Whether the build meets it after the change.
    pub fixed: bool,
    /// For Spirit it only moves toward, the build's smallest Spirit skill,
    /// without which it covers the shortfall: trade searches ask for that
    /// much less.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub without: Option<String>,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct TreeSuggestion {
    /// The node id, which `whatif --allocate` accepts when names are shared.
    pub id: u32,
    pub name: String,
    pub kind: String,
    #[serde(default)]
    pub stats: Vec<String>,
    #[serde(flatten)]
    pub impact: Impact,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SlotUpgrades {
    pub slot: String,
    pub item: String,
    pub item_level: u32,
    /// Corrupted items cannot be modified further.
    pub corrupted: bool,
    /// "corrupted", "mirrored" or "sanctified", as `craft` says it: the
    /// item's mods cannot be changed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub locked: Option<String>,
    /// Open affixes on a rare, recognised from the item's mod text.
    pub free_prefixes: u32,
    pub free_suffixes: u32,
    #[serde(default)]
    pub upgrades: Vec<ModUpgrade>,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct ModUpgrade {
    #[serde(rename = "mod")]
    pub text: String,
    pub affix: String,
    pub level: u32,
    /// Where a mod no regular roll gives comes from: an essence by name, or
    /// "desecrated" with the Abyssal lord.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    /// Whether the item has a free affix of this kind.
    pub fits: bool,
    #[serde(flatten)]
    pub impact: Impact,
}

/// A waystone's mods in a build: each on its own, then all that PoB models
/// at once.
#[derive(Debug, Deserialize, Serialize)]
pub struct MapMods {
    pub mods: Vec<MapMod>,
    pub together: Impact,
    /// PoB's stats that change with all of them.
    #[serde(default)]
    pub changes: Vec<StatChange>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MapMod {
    pub line: String,
    /// Where PoB's reading comes from: its map mod data, or its mod parser
    /// with the line in the character's terms. None when PoB does not model
    /// the mod.
    pub source: Option<String>,
    /// The modifiers PoB adds for it.
    #[serde(default)]
    pub reads: Vec<String>,
    pub impact: Option<Impact>,
    /// What PoB reads the mod to change but leaves out of its numbers, such
    /// as the enemies' life: "slower kills: enemies have 24% more life".
    #[serde(default)]
    pub notes: Vec<String>,
    /// The trade site stat, for `--exclude` in waystone searches.
    pub trade_stat: Option<String>,
    /// Whether it costs the build too much, as `poe2 map` judges it.
    #[serde(default)]
    pub dangerous: bool,
}

/// Where a mod comes from for the item in a slot, and whether the item can
/// take it.
#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Craft {
    pub slot: String,
    pub item: String,
    pub base: String,
    pub rarity: String,
    pub item_level: u32,
    /// "corrupted", "mirrored" or "sanctified": the item cannot be modified.
    pub locked: Option<String>,
    /// Gloves the Martial Artist turned into Fists of Stone: what they can
    /// roll depends on the base they were, which PoB does not know.
    pub fists_of_stone: bool,
    pub free_prefixes: u32,
    pub free_suffixes: u32,
    /// The trade site's category for the slot's item, e.g. "armour.gloves".
    pub category: Option<String>,
    #[serde(default)]
    pub sources: Vec<ModSource>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModSource {
    /// "tier", "essence", "desecrated", "corruption" or "rune".
    pub kind: String,
    /// The essence, the Abyssal lord of a desecrated mod, or the rune.
    pub source: Option<String>,
    pub id: String,
    pub affix: Option<String>,
    /// The affix's name, e.g. "of Kurgal".
    pub name: Option<String>,
    pub group: Option<String>,
    /// The item level it needs; for an essence, the essence's level.
    pub level: Option<u32>,
    /// 1 is the best tier of its group that the base can roll.
    pub tier: Option<u32>,
    pub tiers: Option<u32>,
    pub lines: Vec<String>,
    /// Which bases can roll it, from its weight keys, e.g. "gloves bases,
    /// except str_armour".
    pub rule: Option<String>,
    /// The bases of the item's kind that can roll it, for desecrated and
    /// corrupted mods, out of `base_count`.
    #[serde(default)]
    pub bases: Vec<String>,
    pub base_count: Option<u32>,
    /// The trade site stat to search for it.
    pub trade_stat: Option<String>,
    /// The least the stat's line rolls, as the trade site values it: the
    /// low end of the range, e.g. 47 for "+(47-50) to Spirit".
    #[serde(default)]
    pub trade_min: Option<f64>,
    pub can_take: bool,
    /// Why the equipped item cannot take it.
    #[serde(default)]
    pub why_not: Vec<String>,
    /// What adding it at a middle roll is worth in PoB: for the best tier the
    /// item level allows, each essence and each desecrated mod.
    pub value: Option<ModValue>,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct ModValue {
    #[serde(flatten)]
    pub impact: Impact,
    #[serde(default)]
    pub changes: Vec<StatChange>,
    /// How PoB reads the mod: its mod names, with the conditions they need.
    #[serde(default)]
    pub reads: Vec<String>,
    /// What of the mod PoB does not count: unread text, conditions the config
    /// leaves off, or no stat change at all.
    #[serde(default)]
    pub notes: Vec<String>,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct ModInfo {
    pub id: String,
    pub kind: String,
    pub affix: Option<String>,
    pub name: Option<String>,
    pub group: Option<String>,
    pub level: Option<u32>,
    pub lines: Vec<String>,
    #[serde(default)]
    pub tags: Vec<String>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GemInfo {
    pub name: String,
    pub kind: Option<String>,
    pub tags: Option<String>,
    pub support: bool,
    pub description: Option<String>,
    /// Requirements per gem level, up to the gem's natural max level.
    pub levels: Vec<GemLevel>,
    pub max_level: Option<u32>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GemLevel {
    pub level: u32,
    pub character_level: u32,
    pub str: u32,
    pub dex: u32,
    pub int: u32,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct UniqueInfo {
    pub name: String,
    pub kind: String,
    pub text: String,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct SlotUniques {
    pub slot: String,
    #[serde(default)]
    pub candidates: Vec<UniqueCandidate>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UniqueCandidate {
    pub name: String,
    pub base: String,
    pub level_required: u32,
    /// Whether the character has the attributes to wear it, as for listings.
    pub meets_requirements: bool,
    #[serde(flatten)]
    pub impact: Impact,
}

#[derive(Debug, Serialize)]
pub struct RunesRequest {
    /// One slot, or every socketable one.
    pub slot: Option<String>,
    /// "balanced", "dps" or "ehp": what picks the singles that make up sets.
    pub by: String,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct Runes {
    pub level: u32,
    #[serde(default)]
    pub slots: Vec<RuneSlot>,
    /// PoB's augment type (Rune, SoulCore, Idol, ...) by augment name.
    #[serde(default)]
    pub types: BTreeMap<String, String>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RuneSlot {
    pub slot: String,
    pub item: String,
    /// Every socket the item has, socket-bound ones too. The most an
    /// Artificer's Orb can reach is not in PoB's data: its bases' socket
    /// limit is the item editor's, above what the game allows.
    pub sockets: u32,
    /// What the changeable sockets hold, "None" when empty.
    #[serde(default)]
    pub current: Vec<String>,
    /// Socket-bound augments, which stay.
    #[serde(default)]
    pub fixed: Vec<String>,
    /// The augments tried.
    pub tried: u32,
    pub skipped: RuneSkips,
    /// Each augment in the socket where it helps most, best first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub singles: Vec<RuneChoice>,
    /// Sets changing more than one socket, best first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sets: Vec<RuneChoice>,
    /// How many augments the sets were made from.
    pub pool: u32,
}

/// Augments left out of the ranking.
#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RuneSkips {
    /// Past a limit PoB counts over the whole character.
    pub over_limit: u32,
    /// Above the character's level.
    pub level: u32,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct RuneChoice {
    /// The augment, or for a set the augments of every changeable socket.
    pub runes: Vec<String>,
    /// For a single, what the socket held.
    pub replacing: Option<String>,
    #[serde(flatten)]
    pub impact: Impact,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TradeQueryRequest {
    pub slot: String,
    /// "balanced", "dps" or "ehp".
    pub by: String,
    /// A trade site listing status: "securable" (instant buyout), "available", "online" or "any".
    pub status: String,
    /// The price cap in exalted orb equivalents.
    pub max_exalted: f64,
    /// For a jewel socket: "Base" or "Radius" jewels.
    pub jewel_type: String,
}

/// A unique and the base it is made on.
#[derive(Debug, Deserialize, Serialize)]
pub struct UniqueBase {
    pub name: String,
    pub base: String,
}

/// A weighted search generated by PoB for a slot.
#[derive(Debug, Deserialize, Serialize)]
pub struct TradeQuery {
    pub slot: String,
    /// The trade site query, as JSON.
    pub query: String,
    /// The weighted stats, most important first, as in the query.
    #[serde(default)]
    pub weights: Vec<TradeWeight>,
    /// The build's attributes, to cap listings' requirements at; none for a
    /// slot whose item has no attribute requirement.
    #[serde(default)]
    pub attributes: Option<Attributes>,
}

/// Strength, dexterity and intelligence, as the trade site's requirement
/// filters name them.
#[derive(Debug, Clone, Copy, Deserialize, Serialize)]
pub struct Attributes {
    pub str: u32,
    pub dex: u32,
    pub int: u32,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct TradeWeight {
    pub id: String,
    pub text: Option<String>,
    pub weight: f64,
}

/// An item as a price check searches for it.
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PriceItem {
    /// The slot it is equipped in, or whose trade category it belongs to.
    pub slot: String,
    pub name: String,
    pub base: String,
    /// The base to search by; none when the base is not a real one (Fists of Stone).
    pub trade_base: Option<String>,
    /// How the item was searched for when that is not obvious.
    pub note: Option<String>,
    pub rarity: String,
    pub unique: bool,
    /// The trade site category, e.g. "armour.boots".
    pub category: Option<String>,
    pub corrupted: bool,
    /// Mods matched to trade stats; none for uniques, which are searched by name.
    #[serde(default)]
    pub mods: Vec<PriceMod>,
    /// Mods with no trade stat.
    #[serde(default)]
    pub unsearchable: Vec<String>,
    /// Armour ("ar"), evasion ("ev"), energy shield ("es") and Runic Ward
    /// ("ward") at 20% quality, as the trade site compares them.
    #[serde(default)]
    pub defences: BTreeMap<String, f64>,
    /// The same at the item's own quality, as its text shows them.
    #[serde(default)]
    pub shown_defences: BTreeMap<String, f64>,
    /// In percent.
    #[serde(default)]
    pub quality: u32,
    pub item_level: Option<u32>,
    /// An attack weapon's damage at 20% quality, as PoB calculates it.
    pub weapon: Option<WeaponStats>,
    /// The same at the item's own quality.
    pub shown_weapon: Option<WeaponStats>,
    /// The skill a rare's base grants, which makes it priced with its base.
    pub base_skill: Option<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WeaponStats {
    pub physical_dps: f64,
    pub elemental_dps: f64,
    pub total_dps: f64,
    /// In percent.
    pub crit_chance: f64,
    pub attack_rate: f64,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PriceMod {
    pub text: String,
    /// More than one when the text matches several trade stats.
    pub ids: Vec<String>,
    pub value: Option<f64>,
    /// The trade site counts the stat the other way round (reduced for increased).
    pub invert: bool,
    /// An option stat, matched exactly.
    pub option: bool,
    /// "explicit", "implicit" or "enchant".
    #[serde(default)]
    pub kind: String,
    /// Its tier among the mods of its kind that can roll on the base, 1 being
    /// the best, when PoB knows the mod.
    pub tier: Option<u32>,
    /// How many tiers there are.
    pub tiers: Option<u32>,
    /// How high it rolled within its tier's range, from 0 to 1.
    pub roll: Option<f64>,
    /// Its value at its tier's weakest roll, when PoB knows the mod.
    pub lowest: Option<f64>,
    /// PoB's ids for the mods its lines come from: the lines of a hybrid mod
    /// share one.
    #[serde(default)]
    pub mod_ids: Vec<String>,
    /// Crafted onto the item rather than rolled.
    #[serde(default)]
    pub crafted: bool,
}

/// A trade site stat, e.g. `pseudo.pseudo_increased_movement_speed`.
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct TradeStat {
    pub id: String,
    pub text: String,
    /// The stat's category: pseudo, explicit, implicit, rune, ...
    pub kind: String,
    /// Found by the opposite word ("reduced" for "increased"), so the text
    /// asked for is this stat's negative values.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub negated: bool,
}

/// The Spirit an equipped item gives the build.
#[derive(Debug, Deserialize, Serialize)]
pub struct SlotSpirit {
    pub spirit: f64,
    /// How items for the slot have Spirit: "mod" (amulets, body armours),
    /// "property" (sceptres), or none.
    pub rolls: Option<String>,
    /// For a build short on Spirit, its smallest reservation, which the
    /// player can drop to need less.
    #[serde(default)]
    pub smallest: Option<SpiritReservation>,
}

/// Something the build needs from the item in a slot, and how much of it a
/// new item must give.
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct SlotNeed {
    /// A text to find the trade stat by: "intelligence", "spirit", "fire
    /// resistance".
    pub stat: String,
    pub value: f64,
    /// "Unleash needs 147 Intelligence, the build has 130 without it".
    pub reason: String,
    /// The part of a listing's problem that says it lacks this.
    pub problem: String,
    /// Searched with the item filter instead: a sceptre's base Spirit, an
    /// item's energy shield, armour or evasion.
    #[serde(default)]
    pub filter: bool,
    /// The item's main defence, which searches that lower PoB's minimum
    /// weight require.
    #[serde(default)]
    pub defence: bool,
}

/// A trade listing as PoB calculates it in the searched slot.
#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Listing {
    pub id: String,
    pub name: String,
    pub amount: Option<f64>,
    pub currency: Option<String>,
    pub seller: Option<String>,
    pub whisper: Option<String>,
    pub item_text: String,
    /// Whether the character has the attributes to wear it after the swap.
    pub meets_requirements: bool,
    /// Calculated without its "while you have an active Charm" mods, which
    /// PoB counts as always on while a charm is equipped.
    #[serde(flatten)]
    pub impact: Impact,
    /// Those mods and PoB's impact with them, when it has any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub charm: Option<ListingCharm>,
}

/// A listing's "while you have an active Charm" mods, left out of its
/// ranking, and PoB's impact with them counted as always on.
#[derive(Debug, Deserialize, Serialize)]
pub struct ListingCharm {
    pub lines: Vec<String>,
    pub impact: Impact,
}

/// A build as `poe2 diff` compares it, from PoB or resolved from a guide.
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Description {
    pub class: Option<String>,
    pub ascendancy: Option<String>,
    pub level: Option<u32>,
    /// Allocated passives, the class starts left out.
    #[serde(default)]
    pub passives: Vec<DescribedPassive>,
    /// The socket groups with gems, in the skills tab's order.
    #[serde(default)]
    pub skills: Vec<DescribedGroup>,
    /// Gear per slot, jewels as `Jewel <node id>`.
    #[serde(default)]
    pub items: Vec<DescribedItem>,
    /// What a guide names that PoB does not know.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unresolved: Vec<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DescribedPassive {
    pub id: u32,
    pub name: String,
    /// "keystone", "notable", "ascendancy", "jewel socket" or "small".
    pub kind: String,
    /// The weapon set a weapon-set passive belongs to.
    pub weapon_set: Option<u8>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct DescribedGroup {
    /// The group's place in the skills tab, for a loaded build; a guide's
    /// groups have none.
    pub index: Option<usize>,
    pub gems: Vec<DescribedGem>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct DescribedGem {
    pub name: String,
    pub level: Option<u32>,
    pub support: bool,
    /// Granted by a passive, such as an ascendancy's skill.
    #[serde(default)]
    pub granted: bool,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct DescribedItem {
    pub slot: String,
    pub name: String,
    pub base: Option<String>,
    pub rarity: String,
    /// Explicit mod lines.
    #[serde(default)]
    pub mods: Vec<String>,
    /// The item as PoB saves it, which `whatif --item` takes.
    pub text: String,
    /// A guide's list of the mods it wants, rather than an item.
    #[serde(default)]
    pub wishlist: bool,
}

/// A build guide's variant for PoB to resolve into a `Description`, with the
/// ids the guide uses: PoB's node ids, gems' granted effect ids, unique names
/// and mod keys from PoB's `ModItem.lua`.
#[derive(Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GuideVariant {
    pub class: Option<String>,
    pub ascendancy: Option<String>,
    pub passives: Vec<u32>,
    pub set1: Vec<u32>,
    pub set2: Vec<u32>,
    pub ascendancy_passives: Vec<u32>,
    pub skills: Vec<GuideGroup>,
    pub items: Vec<GuideItem>,
}

#[derive(Debug, Serialize)]
pub struct GuideGroup {
    pub gems: Vec<GuideGem>,
}

#[derive(Debug, Serialize)]
pub struct GuideGem {
    /// The granted effect id, in any case.
    pub id: String,
    pub level: Option<u32>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GuideItem {
    pub slot: String,
    pub unique: bool,
    /// Whether the item only lists the mods the guide wants.
    pub wishlist: bool,
    /// A unique's name, or for anything else its base.
    pub name: String,
    pub base: String,
    /// "RARE" or "MAGIC" for items that are not unique.
    pub rarity: String,
    /// Mod lines with their values.
    pub mods: Vec<String>,
    /// Mod keys, used when the guide has no mod lines.
    pub affixes: Vec<String>,
    pub item_level: Option<u32>,
    pub quality: Option<u32>,
}

/// The pieces `diff --value` asks PoB to value on the loaded build.
#[derive(Debug, Default, Serialize)]
pub struct ValueRequest {
    /// Node ids, each valued with its path.
    pub passives: Vec<u32>,
    /// Node ids valued all at once, with their paths.
    pub together: Vec<u32>,
    pub items: Vec<ItemInSlot>,
    pub supports: Vec<SupportFor>,
}

#[derive(Debug, Serialize)]
pub struct ItemInSlot {
    pub slot: String,
    pub text: String,
}

#[derive(Debug, Serialize)]
pub struct SupportFor {
    /// The group's active skill gems, as the output names them.
    pub skill: String,
    /// The group's place in the skills tab.
    pub group: usize,
    pub support: String,
}

/// What one piece would bring, or why it was not valued.
#[derive(Debug, Deserialize, Serialize)]
pub struct Valued {
    /// "passive", "passives" (all of them at once), "item" or "support".
    pub kind: String,
    /// The node id, the slot, or `skill/support`, as requested.
    pub key: String,
    pub name: String,
    pub impact: Option<Impact>,
    pub reason: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn config_settings_are_option_and_value() {
        assert_eq!(
            "Total Resonance Count = 300"
                .parse::<ConfigSetting>()
                .unwrap(),
            ConfigSetting {
                key: "Total Resonance Count".into(),
                value: "300".into(),
            }
        );
        assert_eq!(
            "conditionEnemyShocked=true"
                .parse::<ConfigSetting>()
                .unwrap()
                .key,
            "conditionEnemyShocked"
        );
        assert!("conditionEnemyShocked".parse::<ConfigSetting>().is_err());
        assert!("=1".parse::<ConfigSetting>().is_err());
        assert!("enemyLevel=".parse::<ConfigSetting>().is_err());
    }

    #[test]
    fn keeps_are_stat_operator_and_number() {
        let keep = |text: &str| text.parse::<Keep>().map(|k| (k.stat, k.op, k.value)).ok();

        assert_eq!(
            keep("CritChance >= 100"),
            Some(("CritChance".into(), ">=".into(), 100.0))
        );
        assert_eq!(
            keep("Minion.Life<2.5"),
            Some(("Minion.Life".into(), "<".into(), 2.5))
        );
        assert!(keep("CritChance=100").is_none());
        assert!(keep(">=100").is_none());
        assert!(keep("CritChance>=lots").is_none());
    }

    #[test]
    fn rune_changes_list_a_slots_augments() {
        assert_eq!(
            "Weapon 1 = Soul Core of Topotante, None"
                .parse::<SlotRunes>()
                .unwrap(),
            SlotRunes {
                slot: "Weapon 1".into(),
                runes: vec!["Soul Core of Topotante".into(), "None".into()],
            }
        );
        assert!("Weapon 1".parse::<SlotRunes>().is_err());
        assert!("Weapon 1=a,,b".parse::<SlotRunes>().is_err());
    }

    #[test]
    fn gem_changes_name_a_skill_and_a_change() {
        let gem = |text: &str| text.parse::<GemChange>().unwrap();
        let skill = |change: GemChange| GemChange {
            skill: "Falling Thunder".into(),
            ..change
        };

        assert_eq!(
            gem("Falling Thunder: +Brutality I"),
            skill(GemChange {
                add: Some("Brutality I".into()),
                ..Default::default()
            })
        );
        assert_eq!(
            gem("Falling Thunder: -Lightning Attunement"),
            skill(GemChange {
                remove: Some("Lightning Attunement".into()),
                ..Default::default()
            })
        );
        assert_eq!(
            gem("Falling Thunder: level=20 quality=20"),
            skill(GemChange {
                level: Some(20),
                quality: Some(20),
                ..Default::default()
            })
        );
        assert_eq!(
            gem("Falling Thunder: Lightning Attunement level=3"),
            skill(GemChange {
                gem: Some("Lightning Attunement".into()),
                level: Some(3),
                ..Default::default()
            })
        );
        assert_eq!(gem("Herald of Ice: disable").enabled, Some(false));

        for bad in [
            "Falling Thunder",
            "Falling Thunder: +",
            "Falling Thunder: Lightning Attunement",
            "Falling Thunder: level=high",
            "Falling Thunder: tier=2",
        ] {
            assert!(bad.parse::<GemChange>().is_err(), "{bad}");
        }
    }
}
