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
}

/// A config option a skill reads that PoB counts as 0 until it is set.
#[derive(Debug, Deserialize, Serialize)]
pub struct UnsetConfig {
    pub var: String,
    pub label: String,
    pub skill: String,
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
}

#[derive(Debug, Deserialize, Serialize)]
pub struct WhatIf {
    pub item: Option<String>,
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
    pub life: f64,
    pub energy_shield: f64,
    /// What the change breaks that PoB still counts and the game would not:
    /// Spirit short of reservations, unmet attribute requirements.
    #[serde(default)]
    pub problems: Vec<String>,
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
    /// Whether the item has a free affix of this kind.
    pub fits: bool,
    #[serde(flatten)]
    pub impact: Impact,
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
    #[serde(flatten)]
    pub impact: Impact,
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
}
