//! Text output for people. `--json` bypasses all of this.

use std::time::SystemTime;

use poe2::ninja::{Character, CharacterSummary};
use poe2::pob::model::{
    BuildInfo, GemInfo, GemLevel, Impact, MaxHitChange, ModInfo, SidebarRow, SkillDps,
    SlotUpgrades, TreeSuggestion, UniqueInfo, WhatIf,
};

use crate::Rank;
use crate::shop::{ItemSearch, NinjaPrice, PricedListing, PricedUnique, SlotSearch};
use poe2::market::{Currency, ExchangeType, Rates};
use poe2::pob::model::PriceMod;
use poe2::pob::model::TradeStat;
use poe2::pob::model::{
    CharmUptime, ConfigValue, Enemy, Gem, ListingCharm, Passive, Passives, Sheet, SheetItem,
    SkillGroup, SlotNeed, SpiritShortfall, ThresholdMove, UnsetConfig,
};
use poe2::trade::price::{self, Offer, PriceCheck};
use poe2::trade::query::{Group, Search};

pub fn header(info: &BuildInfo, character: Option<&Character>) {
    for line in header_lines(info, character) {
        println!("{line}");
    }

    println!();
}

/// The build, its main skill and enemy, then after a blank line its warnings
/// and notes, so the enemy line does not run into them.
fn header_lines(info: &BuildInfo, character: Option<&Character>) -> Vec<String> {
    let class = info.ascendancy.as_deref().unwrap_or(&info.class);
    let mut lines = vec![match character {
        Some(c) => format!("{}, level {} {class} ({})", c.name, info.level, c.league),
        None => format!("Level {} {class}", info.level),
    }];
    lines.extend(character.and_then(snapshot_line));
    let main_skill = info.main_skill.as_deref().unwrap_or("none");
    lines.push(format!("Main skill: {main_skill}"));
    lines.extend(info.enemy.as_ref().map(enemy_line));
    let mut notes = Vec::new();

    if let Some(problem) = &info.main_skill_problem {
        notes.push(format!(
            "Warning: {main_skill} {problem}; choose another main skill with --skill"
        ));
    }

    if let Some(shortfall) = &info.spirit_shortfall {
        notes.push(format!("Warning: {}", spirit_shortfall_line(shortfall)));
    }

    if let Some(unset) = &info.unset_config {
        notes.push(unset_config_line(unset));
    }

    if let Some(uptime) = &info.charm_uptime {
        notes.push(format!("Note: {}", charm_uptime_line(uptime)));
    }

    if !notes.is_empty() {
        lines.push(String::new());
        lines.extend(notes);
    }

    lines
}

/// "Enemy: Guardian/Pinnacle Boss (PoB's default); for maps, --config ...":
/// the enemy every number and ranking is against, and how to switch.
pub fn enemy_line(enemy: &Enemy) -> String {
    let default = if enemy.default {
        " (PoB's default)"
    } else {
        ""
    };

    if enemy.boss {
        format!(
            "Enemy: {}{default}; for maps, --config \"Is the enemy a Boss=No\"",
            enemy.label
        )
    } else {
        format!(
            "Enemy: not a boss{default}; for bosses, --config \"Is the enemy a Boss=Guardian/Pinnacle Boss\""
        )
    }
}

/// "Not modelled: charm uptime; PoB counts ... as always on ...", for a
/// build with "while you have an active Charm" mods.
pub fn charm_uptime_line(uptime: &CharmUptime) -> String {
    let charms: Vec<String> = uptime
        .charms
        .iter()
        .map(|c| format!("{}: {}", c.name, c.used))
        .collect();
    format!(
        "not modelled: charm uptime; PoB counts the \"while you have an active Charm\" mods of {} as always on, but the game uses charms only on their condition ({})",
        uptime.sources.join(", "),
        charms.join("; ")
    )
}

/// "active-Charm mods not ranked; with them DPS +10.8%, EHP +0.0%": the
/// marker of a listing ranked without its "while you have an active Charm"
/// mods, with PoB's numbers that count them as always on.
pub fn charm_listing_note(charm: &ListingCharm) -> String {
    format!(
        "active-Charm mods not ranked; with them DPS {:+.1}%, EHP {:+.1}%",
        charm.impact.dps_percent, charm.impact.ehp_percent
    )
}

/// "The skills reserve 120 Spirit, 20 more than the build's 100: Herald of
/// Ice 30, ...", and what that does to PoB's numbers.
pub fn spirit_shortfall_line(shortfall: &SpiritShortfall) -> String {
    let skills: Vec<String> = shortfall
        .skills
        .iter()
        .map(|s| format!("{} {}", s.name, thousands(s.spirit)))
        .collect();
    format!(
        "the skills reserve {} Spirit, {} more than the build's {}: {}. PoB still counts every one as running; the game would not, so DPS and EHP include skills that cannot be active",
        thousands(shortfall.reserved),
        thousands(shortfall.short),
        thousands(shortfall.spirit),
        skills.join(", ")
    )
}

/// PoB's warning for negative unreserved Spirit, which says less than
/// `spirit_shortfall_line`.
const POB_SPIRIT_WARNING: &str = "Your unreserved Spirit is negative";

/// PoB's warnings, less its Spirit one where the build's header already
/// says how much Spirit the skills reserve (see `spirit_shortfall_line`).
pub fn pob_warnings<'a>(warnings: &'a [String], info: &BuildInfo) -> Vec<&'a String> {
    warnings
        .iter()
        .filter(|w| info.spirit_shortfall.is_none() || w.as_str() != POB_SPIRIT_WARNING)
        .collect()
}

/// "Unset config, counted as 0: Total Resonance Count (Trinity), Rage (up to
/// 30); set with --config ...", with an example for each kind of option.
fn unset_config_line(unset: &[UnsetConfig]) -> String {
    let options: Vec<String> = unset
        .iter()
        .map(|o| match (&o.skill, o.maximum) {
            (Some(skill), _) => format!("{} ({skill})", o.label),
            (None, Some(maximum)) => format!("{} (up to {maximum})", o.label),
            (None, None) => o.label.clone(),
        })
        .collect();
    let mut examples = Vec::new();

    // A resource's own maximum makes the best example.
    let numbers = || unset.iter().filter(|o| !o.check);

    if let Some(option) = numbers()
        .find(|o| o.maximum.is_some())
        .or_else(|| numbers().next())
    {
        let value = option.maximum.map_or("N".into(), |m| m.to_string());
        examples.push(format!("--config \"{}={value}\"", option.label));
    }

    if let Some(option) = unset.iter().find(|o| o.check) {
        examples.push(format!("--config \"{}=true\"", option.var));
    }

    format!(
        "Unset config, counted as 0: {}; set with {}",
        options.join(", "),
        examples.join(" or ")
    )
}

/// How old poe.ninja's copy of a character is, e.g. "poe.ninja snapshot:
/// updated 2h 14m ago, checked 5m ago".
pub fn snapshot_line(character: &Character) -> Option<String> {
    let snapshot = character.snapshot(SystemTime::now());
    let ages: Vec<String> = [
        ("updated", snapshot.updated_minutes_ago),
        ("checked", snapshot.checked_minutes_ago),
    ]
    .into_iter()
    .filter_map(|(what, minutes)| Some(format!("{what} {}", ago(minutes?))))
    .collect();

    (!ages.is_empty()).then(|| format!("poe.ninja snapshot: {}", ages.join(", ")))
}

pub fn ago(minutes: u64) -> String {
    match minutes {
        0 => "just now".into(),
        1..60 => format!("{minutes}m ago"),
        60..1440 => format!("{}h {}m ago", minutes / 60, minutes % 60),
        _ => format!("{}d {}h ago", minutes / 1440, minutes / 60 % 24),
    }
}

/// What a build has, in a screen or two: gear, skills, passives, the config
/// it sets and PoB's warnings.
pub fn sheet(sheet: &Sheet) {
    let items: Vec<&SheetItem> = sheet.items.iter().chain(&sheet.jewels).collect();
    let width = items
        .iter()
        .map(|i| i.slot.as_str())
        .chain(sheet.tattoos.iter().map(|t| t.slot.as_str()))
        .map(|slot| slot.chars().count())
        .max()
        .unwrap_or(0)
        + 2;
    println!("Gear:");

    for item in &items {
        println!("  {:<width$}{}", item.slot, sheet_item(item));
    }

    for tattoo in &sheet.tattoos {
        println!("  {:<width$}{} (tattoo)", tattoo.slot, tattoo.rune);
    }

    println!("An item's text, for whatif --item: poe2 sheet BUILD --slot SLOT");
    println!("\nSkills (* main; gem level+bonus/quality):");

    for group in &sheet.skill_groups {
        skill_group(group);
    }

    passives(&sheet.passives);

    if !sheet.config.is_empty() {
        println!("\nConfig, where it differs from PoB's defaults:");
        let mut sections: Vec<(&str, Vec<String>)> = Vec::new();

        for value in &sheet.config {
            let section = value.section.as_deref().unwrap_or("Other");

            match sections.iter_mut().find(|(name, _)| *name == section) {
                Some((_, values)) => values.push(config_value(value)),
                None => sections.push((section, vec![config_value(value)])),
            }
        }

        for (section, values) in &sections {
            print_wrapped(&format!("  {section}: "), values, "; ", 4);
        }
    }

    let warnings = pob_warnings(&sheet.warnings, &sheet.build);

    if warnings.is_empty() {
        println!("\nPoB warnings: none");
    } else {
        println!("\nPoB warnings:");

        for warning in warnings {
            println!("  {warning}");
        }
    }
}

fn sheet_item(item: &SheetItem) -> String {
    let mut line = if item.name.contains(&item.base) {
        item.name.clone()
    } else {
        format!("{}, {}", item.name, item.base)
    };

    if matches!(item.rarity.as_str(), "UNIQUE" | "RELIC") {
        line.push_str(&format!(" ({})", item.rarity.to_lowercase()));
    }

    if item.active == Some(false) {
        line.push_str(" (not active)");
    }

    if item.sockets > 0 {
        let mut sockets = item.runes.clone();
        let empty = item.sockets.saturating_sub(item.runes.len() as u32);

        if empty > 0 {
            sockets.push(plural(empty, "empty socket"));
        }

        line.push_str(&format!("; sockets: {}", sockets.join(", ")));
    }

    line
}

/// A socket group on one line, with its supports on the next.
fn skill_group(group: &SkillGroup) {
    let (supports, gems): (Vec<&Gem>, Vec<&Gem>) = group.gems.iter().partition(|g| g.support);
    let mut line: Vec<String> = gems
        .iter()
        .map(|gem| {
            let bonus = gem
                .effective_level
                .map_or(String::new(), |level| format!("+{}", level - gem.level));
            let disabled = if gem.enabled { "" } else { " (disabled)" };
            format!(
                "{} {}{bonus}/{}{disabled}",
                gem.name, gem.level, gem.quality
            )
        })
        .collect();
    // Skills the gems grant under other names, such as Gale Force.
    let others: Vec<&str> = group
        .skills
        .iter()
        .map(|s| s.name.as_str())
        .filter(|name| !gems.iter().any(|g| g.name == *name))
        .collect();

    if !others.is_empty() {
        line.push(format!("also {}", others.join(", ")));
    }

    let mut notes: Vec<String> = [&group.granted_by, &group.slot]
        .into_iter()
        .flatten()
        .cloned()
        .collect();

    if let Some(set) = group.weapon_set {
        notes.push(format!("weapon set {set}"));
    }

    if !group.enabled {
        notes.push("disabled".into());
    }

    let notes = if notes.is_empty() {
        String::new()
    } else {
        format!(" ({})", notes.join(", "))
    };
    let mut uses = Vec::new();

    for skill in &group.skills {
        // Costs per second are what a use costs at the skill's speed; they
        // are its only costs for channelled skills.
        let upfront: Vec<_> = skill
            .costs
            .iter()
            .filter(|c| !c.stat.contains("PerSecond"))
            .collect();
        let costs = if upfront.is_empty() {
            skill.costs.iter().collect()
        } else {
            upfront
        };
        let named = if group.skills.len() > 1 {
            format!("{} ", skill.name)
        } else {
            String::new()
        };

        for cost in costs {
            uses.push(format!("{named}{} {}", cost.label, cost.value));
        }
    }

    if group.spirit > 0 {
        uses.push(format!("reserves {} Spirit", group.spirit));
    }

    let uses = if uses.is_empty() {
        String::new()
    } else {
        format!(": {}", uses.join(", "))
    };
    let marker = if group.main { "*" } else { " " };
    println!("{marker} {}{notes}{uses}", line.join(", "));

    if !supports.is_empty() {
        let supports: Vec<String> = supports
            .iter()
            .map(|s| {
                let disabled = if s.enabled { "" } else { " (disabled)" };
                format!("{}{disabled}", s.name)
            })
            .collect();
        print_wrapped("    ", &supports, ", ", 4);
    }
}

fn passives(passives: &Passives) {
    let mut points = Vec::new();

    if let Some(p) = &passives.points {
        let level = passives.required_level.map_or(String::new(), |l| {
            format!(" (PoB estimates they need level {l})")
        });
        points.push(format!("{} of {} points{level}", p.used, p.max));
    }

    if let Some(p) = &passives.ascendancy_points {
        points.push(format!("ascendancy {} of {}", p.used, p.max));
    }

    if let [one, two] = passives.weapon_set_points.as_slice() {
        points.push(format!(
            "weapon sets {} of {} and {} of {}",
            one.used, one.max, two.used, two.max
        ));
    }

    println!("\nPassives: {}", points.join(", "));
    let names = |passives: &[Passive], set: Option<u32>| -> Vec<String> {
        passives
            .iter()
            .filter(|p| p.weapon_set == set)
            .map(|p| p.name.clone())
            .collect()
    };
    let mut lists = vec![
        ("Ascendancy", names(&passives.ascendancy, None)),
        ("Keystones", names(&passives.keystones, None)),
        ("Notables", names(&passives.notables, None)),
    ];

    for set in [1, 2] {
        let mut set_passives = names(&passives.keystones, Some(set));
        set_passives.extend(names(&passives.notables, Some(set)));
        lists.push((
            if set == 1 {
                "Weapon set 1"
            } else {
                "Weapon set 2"
            },
            set_passives,
        ));
    }

    for (label, list) in lists {
        if !list.is_empty() {
            print_wrapped(&format!("  {label}: "), &list, ", ", 4);
        }
    }
}

/// A config value as the config tab reads: a question or setting alone when
/// it is on, else followed by the value.
pub fn config_value(value: &ConfigValue) -> String {
    let shown = match (&value.value, &value.choice) {
        (serde_json::Value::Bool(true), _) => return value.label.clone(),
        (serde_json::Value::Bool(false), _) => "no".to_string(),
        (_, Some(choice)) => choice.clone(),
        (serde_json::Value::String(text), None) => text.replace("\n\t", ", ").replace('\n', ", "),
        (other, None) => other.to_string(),
    };
    let separator = if value.label.ends_with('?') {
        " "
    } else {
        ": "
    };
    format!("{}{separator}{shown}", value.label)
}

/// Print `lead` and the items between separators, wrapping at 100 columns
/// and indenting the lines after the first.
fn print_wrapped(lead: &str, items: &[String], separator: &str, indent: usize) {
    let mut line = lead.to_string();
    let mut empty = true;

    for (i, item) in items.iter().enumerate() {
        let piece = if i + 1 < items.len() {
            format!("{item}{separator}")
        } else {
            item.clone()
        };

        if !empty && line.chars().count() + piece.trim_end().chars().count() > 100 {
            println!("{}", line.trim_end());
            line = " ".repeat(indent);
        }

        line.push_str(&piece);
        empty = false;
    }

    println!("{line}");
}

/// The build's warnings, before its stats.
pub fn warnings(warnings: &[String], info: &BuildInfo) {
    let warnings = pob_warnings(warnings, info);

    if warnings.is_empty() {
        return;
    }

    for warning in warnings {
        println!("Warning: {warning}");
    }

    println!();
}

pub fn sidebar(rows: &[SidebarRow]) {
    for row in rows {
        match (&row.label, &row.value) {
            (Some(label), Some(value)) => println!("{label:<32}{value}"),
            (Some(label), None) => println!("{label}"),
            _ => println!(),
        }
    }
}

pub fn skills(mut skills: Vec<SkillDps>) {
    // Per-use skills have no comparable rate, so they sort after the others.
    skills.sort_by(|a, b| {
        a.per_use
            .cmp(&b.per_use)
            .then(total_dps(b).total_cmp(&total_dps(a)))
    });
    let name = |skill: &SkillDps| match &skill.granted_by {
        Some(source) => format!("{} ({source})", skill.name),
        None => skill.name.clone(),
    };
    // Weapons' default attacks carry long names, such as "Quarterstaff Strike
    // (default attack)".
    let width = skills
        .iter()
        .map(|s| name(s).chars().count())
        .max()
        .unwrap_or(0)
        .max(32);
    println!(
        "  {:<width$}{:>12}{:>12}{:>10}{:>12}{:>9}",
        "Skill", "DPS", "Hit DPS", "DoT DPS", "Avg damage", "Speed"
    );

    for skill in &skills {
        let marker = if skill.main { "*" } else { " " };
        let name = name(skill);
        let (dps, hit_dps) = if skill.per_use {
            ("per use".to_string(), "-".to_string())
        } else if skill.minion_dps > 0.0 {
            (
                format!("{} (minions)", thousands(skill.minion_dps)),
                "-".to_string(),
            )
        } else {
            (
                thousands_or_dash(skill.combined_dps),
                thousands_or_dash(skill.hit_dps),
            )
        };

        println!(
            "{marker} {name:<width$}{dps:>12}{hit_dps:>12}{:>10}{:>12}{:>9}",
            thousands_or_dash(skill.dot_dps),
            thousands_or_dash(skill.average_damage),
            if skill.speed > 0.0 {
                format!("{:.2}/s", skill.speed)
            } else {
                "-".into()
            },
        );
    }

    println!("\n* main skill in the build");

    if skills.iter().any(|s| s.per_use) {
        println!(
            "per use: PoB rates this skill by its damage per use (Avg damage), not per second"
        );
    }
}

pub fn what_if(result: &WhatIf) {
    let passives: Vec<String> = result
        .passives
        .iter()
        .map(|p| {
            let ascendancy = p
                .ascendancy
                .as_ref()
                .map(|a| format!("{a} "))
                .unwrap_or_default();
            let verb = if p.action == "allocate" {
                "allocating"
            } else {
                "unallocating"
            };
            format!(
                "{verb} {} ({ascendancy}id {}, {})",
                p.name,
                p.id,
                plural(p.points, "point")
            )
        })
        .collect();

    for (i, entry) in result.results.iter().enumerate() {
        if i > 0 {
            println!();
        }

        let mut action = result.actions.clone();

        if let (Some(item), Some(slot)) = (&result.item, &entry.slot) {
            let replacing = entry
                .replacing
                .as_ref()
                .map(|r| format!(", replacing {r}"))
                .unwrap_or_default();
            action.push(format!("equipping {item} in {slot}{replacing}"));
        }

        action.extend(passives.iter().cloned());

        // Several changes read better one per line.
        let joined = match action.split_last() {
            Some((last, rest)) if rest.len() > 1 => format!("{},\nand {last}", rest.join(",\n")),
            _ => action.join(" and "),
        };
        println!("{}:", capitalise(&joined));

        if entry.changes.is_empty() {
            println!("  no stat changes");
        }

        for note in &result.notes {
            println!("  Note: {note}");
        }

        for problem in &entry.problems {
            let counted = if still_counted(problem) {
                "; PoB still counts it, the game would not."
            } else {
                ""
            };
            println!("  Warning: {problem}{counted}");
        }

        for threshold in &entry.thresholds {
            println!("  Gain: {}", threshold_note(threshold));
        }

        for note in entry.impact.iter().flat_map(whatif_notes) {
            println!("  Note: {note}");
        }

        for change in &entry.changes {
            let percent = change
                .percent
                .map(|p| format!(" ({p:+.1}%)"))
                .unwrap_or_default();
            let verdict = if change.better { "better" } else { "worse" };
            println!(
                "  {:>12} {:<32}{} -> {}{percent}  [{verdict}]",
                change.diff, change.label, change.before, change.after
            );
        }
    }
}

pub fn tree(suggestions: &[TreeSuggestion], by: Rank) {
    if suggestions.is_empty() {
        println!("No passive within reach improves the build.");
        return;
    }

    println!(
        "Ranked per point by {}. Totals include the path to each passive.",
        rank_name(by)
    );
    print_whole_hits(suggestions.iter().map(|s| &s.impact));
    println!();

    for suggestion in suggestions {
        println!(
            "{:>6.1}/pt {}  {} ({}, {}, id {})",
            score(&suggestion.impact, by),
            impact_columns(&suggestion.impact),
            suggestion.name,
            suggestion.kind,
            plural(suggestion.impact.points, "point"),
            suggestion.id,
        );

        if !suggestion.stats.is_empty() {
            println!("{:>52}{}", "", suggestion.stats.join("; "));
        }

        for note in row_notes(&suggestion.impact) {
            println!("{:>52}{note}", "");
        }
    }
}

pub fn upgrades(upgrades: &SlotUpgrades, by: Rank) {
    println!(
        "{} in {} (item level {}): the best tier of each mod it can roll, one at a time, mid roll",
        upgrades.item, upgrades.slot, upgrades.item_level
    );

    if let Some(line) = locked_line(upgrades) {
        println!("{line}");
    }

    println!(
        "Free affixes: {} prefix, {} suffix\n",
        upgrades.free_prefixes, upgrades.free_suffixes
    );

    if upgrades.upgrades.is_empty() {
        println!("No mod improves the build.");
        return;
    }

    println!("Ranked by {}:", rank_name(by));
    print_whole_hits(upgrades.upgrades.iter().map(|u| &u.impact));
    println!();

    for upgrade in &upgrades.upgrades {
        let fits = if upgrade.fits {
            ""
        } else {
            ", needs a free slot"
        };
        let source = upgrade
            .source
            .as_ref()
            .map(|s| format!(", {s}"))
            .unwrap_or_default();
        println!(
            "{:>6.1}  {}  {} ({}, level {}{source}{fits})",
            score(&upgrade.impact, by),
            impact_columns(&upgrade.impact),
            upgrade.text,
            upgrade.affix,
            upgrade.level
        );

        for note in row_notes(&upgrade.impact) {
            println!("{:>60}{note}", "");
        }
    }
}

/// For an item whose mods cannot be changed (as `craft` finds it), that the
/// mods ranked are what a new base could have, not crafts onto this item.
fn locked_line(upgrades: &SlotUpgrades) -> Option<String> {
    let locked = upgrades.locked.as_ref()?;
    Some(format!(
        "The {} is {locked}: its mods can't be changed; these show what a new base could have.",
        upgrades.slot
    ))
}

pub fn characters(account: &str, characters: &[CharacterSummary]) {
    for c in characters {
        let current = if c.is_current { " (current)" } else { "" };
        println!(
            "{:<24}{:>4}  {:<22}{:<20}{}",
            format!("{}{current}", c.name),
            c.level,
            c.class_name.as_deref().unwrap_or("?"),
            c.league,
            c.profile_url(account)
        );
    }
}

pub fn mods(mut mods: Vec<ModInfo>) {
    if mods.is_empty() {
        println!("No matching mods.");
        return;
    }

    mods.sort_by(|a, b| (&a.kind, &a.group, a.level).cmp(&(&b.kind, &b.group, b.level)));
    let mut last_group = None;

    for m in &mods {
        let group = (m.kind.as_str(), m.group.as_deref());

        if last_group != Some(group) {
            let affix = m.affix.as_deref().unwrap_or("");
            println!(
                "\n{} {} {affix} [{}]",
                m.kind,
                m.group.as_deref().unwrap_or(&m.id),
                m.tags.join(", ")
            );
            last_group = Some(group);
        }

        let name = m.name.as_deref().filter(|n| !n.is_empty()).unwrap_or("-");
        println!(
            "  level {:>3}  {:<28}{}",
            m.level.unwrap_or(0),
            name,
            m.lines.join(" / ")
        );
    }
}

pub fn gems(mut gems: Vec<GemInfo>) {
    if gems.is_empty() {
        println!("No matching gems.");
        return;
    }

    gems.sort_by(|a, b| a.name.cmp(&b.name));

    for (i, gem) in gems.iter().enumerate() {
        if i > 0 {
            println!();
        }

        let kind = if gem.support {
            "Support"
        } else {
            gem.kind.as_deref().unwrap_or("Skill")
        };
        println!(
            "{} ({kind}): {}",
            gem.name,
            gem.tags.as_deref().unwrap_or("")
        );

        match gem.levels.last() {
            Some(max) => {
                let mut requires = format!("character level {}", max.character_level);

                for (name, value) in [("str", max.str), ("dex", max.dex), ("int", max.int)] {
                    if value > 0 {
                        requires.push_str(&format!(", {name} {value}"));
                    }
                }

                println!("  max level {}: requires {requires}", max.level);
            }
            None => println!("  max level {}", gem.max_level.unwrap_or(0)),
        }

        type Attribute = fn(&GemLevel) -> u32;
        let attributes: [(&str, Attribute); 3] =
            [("str", |l| l.str), ("dex", |l| l.dex), ("int", |l| l.int)];

        for (name, value) in attributes {
            if gem.levels.iter().any(|l| value(l) > 0) {
                let by_level: Vec<String> = gem
                    .levels
                    .iter()
                    .map(|l| format!("{}:{}", l.level, value(l)))
                    .collect();
                println!("  {name} by gem level: {}", by_level.join(" "));
            }
        }

        if let Some(description) = &gem.description {
            println!("  {description}");
        }
    }
}

pub fn uniques(uniques: &[UniqueInfo], limit: usize) {
    if uniques.is_empty() {
        println!("No matching uniques.");
        return;
    }

    for (i, unique) in uniques.iter().take(limit).enumerate() {
        if i > 0 {
            println!();
        }

        println!("{}", unique.text);
    }

    if uniques.len() > limit {
        let rest: Vec<&str> = uniques[limit..].iter().map(|u| u.name.as_str()).collect();
        println!("\n{} more: {}", rest.len(), rest.join(", "));
    }
}

pub fn uniques_for(slot: &str, league: &str, uniques: &[PricedUnique], rates: &Rates, by: Rank) {
    for line in uniques_for_lines(slot, league, uniques, rates, by) {
        println!("{line}");
    }
}

/// The uniques that improve the build, then, as trade search leaves such
/// listings out of the best value, those that would but break something the
/// build depends on, each with what it breaks.
fn uniques_for_lines(
    slot: &str,
    league: &str,
    uniques: &[PricedUnique],
    rates: &Rates,
    by: Rank,
) -> Vec<String> {
    let whole_hits = whole_hits_line(uniques.iter().map(|u| &u.candidate.impact))
        .map_or(String::new(), |line| format!("\n{}.", capitalise(&line)));
    let mut lines = vec![format!(
        "Uniques for {slot}, ranked by {}, priced by poe.ninja in {league}:{whole_hits}\n",
        rank_name(by)
    )];
    let (upgrades, broken): (Vec<&PricedUnique>, Vec<&PricedUnique>) =
        uniques.iter().partition(|u| u.upgrade);

    if upgrades.is_empty() {
        lines.push("No unique improves the build within the budget.".into());
    }

    for unique in &upgrades {
        let c = &unique.candidate;
        let mut notes = unique_level(unique);
        notes.extend(row_notes(&c.impact));
        lines.push(unique_row(unique, rates, &notes));
    }

    if !broken.is_empty() {
        lines.push(format!(
            "\n{} more would break something the build depends on:",
            broken.len()
        ));
    }

    for unique in &broken {
        let c = &unique.candidate;
        let mut notes = unique_level(unique);
        let attributes = c
            .impact
            .problems
            .iter()
            .any(|p| p.contains(", the build would have"));

        if !c.meets_requirements && !attributes {
            notes.push("would need higher attributes than the build has".into());
        }

        notes.extend(c.impact.problems.iter().cloned());
        notes.extend(row_notes(&c.impact));
        lines.push(unique_row(unique, rates, &notes));
    }

    lines
}

fn unique_level(unique: &PricedUnique) -> Vec<String> {
    if unique.equippable {
        Vec::new()
    } else {
        vec![format!("needs level {}", unique.candidate.level_required)]
    }
}

/// A unique's score, with threshold credit apart, its numbers, price and
/// name, and the notes after its base.
fn unique_row(unique: &PricedUnique, rates: &Rates, notes: &[String]) -> String {
    let c = &unique.candidate;
    let price = match (unique.divines, unique.listings) {
        (Some(divines), Some(listings)) => {
            format!("{} ({listings} listed)", rates.format(divines))
        }
        _ => "no price".into(),
    };
    let notes: String = notes.iter().map(|n| format!(", {n}")).collect();
    format!(
        "{:>6}  {}  {:<24}{} ({}{notes})",
        score_text(unique.score, &c.impact),
        impact_columns(&c.impact),
        price,
        c.name,
        c.base
    )
}

pub fn trade_search(found: &SlotSearch, league: &str, rates: &Rates, by: Rank) {
    let search = &found.search;
    let min = search
        .min_weight
        .map_or(String::new(), |min| format!(", sum at least {min:.1}"));
    let dropped = match search.dropped_weights {
        0 => String::new(),
        n => format!(" ({n} less important ones left out to fit the site's limits)"),
    };
    if search.weights.is_empty() {
        let item = &search.query["query"];
        let wanted: Vec<&str> = [&item["name"], &item["type"]]
            .iter()
            .filter_map(|v| v.as_str())
            .collect();
        println!("{} in {league}: {}", found.slot, wanted.join(", "));
    } else {
        println!(
            "{} in {league}: PoB weighted {} stats{min}{dropped}",
            found.slot,
            search.weights.len()
        );
    }

    search_additions(search);

    for note in &search.notes {
        println!("Note: {note}.");
    }

    println!(
        "{} listings match, sorted by {}; calculated the best {} with PoB, ranked by {}{}.",
        found.total.map_or("Some".into(), |t| t.to_string()),
        search.sort,
        found.listings.len(),
        rank_name(by),
        left_out(found.fetched, found.calculated, found.listings.len())
    );
    let best: Vec<&PricedListing> = found.listings.iter().filter(|l| l.best_value).collect();
    print_whole_hits(best.iter().map(|l| &l.listing.impact));
    println!();

    if best.is_empty() {
        println!("No listing improves the build.");
    } else {
        println!("Best value at each price:\n");
    }

    for listing in &best {
        println!("{}", listing_line(listing, rates));

        if let Some(whisper) = &listing.listing.whisper {
            println!("{:>19}{whisper}", "");
        }

        if let Some(url) = &listing.url {
            println!("{:>19}{url}", "");
        }
    }

    for line in rejected(&found.listings, &found.needs, &found.slot) {
        println!("{line}");
    }

    if let Some(ninja) = &found.ninja {
        println!("\n{}", ninja_line(ninja, rates));
    }

    println!("\nTrade site: {}", found.url);
}

/// Why fewer listings are ranked than were fetched: those PoB could not
/// read, and those the budget left out after calculating them, at poe.ninja's
/// rates, which differ from the ones the site's price filter uses.
pub fn left_out(fetched: usize, calculated: usize, ranked: usize) -> String {
    let mut reasons = Vec::new();

    if calculated < fetched {
        reasons.push(format!("{} PoB could not read", fetched - calculated));
    }

    if ranked < calculated {
        reasons.push(format!(
            "{} over the budget at poe.ninja's rates or priced in a currency it does not list",
            calculated - ranked
        ));
    }

    if reasons.is_empty() {
        String::new()
    } else {
        format!(" (of the {fetched} fetched, {})", reasons.join(", and "))
    }
}

/// Why the listings that are not best value were rejected, each counted
/// once, as the terminal and the page show it.
pub struct Rejected {
    /// Listings the build cannot wear.
    pub unwearable: usize,
    /// Listings the build can wear that break something it depends on.
    pub broken: usize,
    /// Each kind of problem, with how many listings have it.
    pub problems: Vec<(String, usize)>,
    /// For problems that come from losing what the slot's item gives
    /// (`needs`), the requirements that keep it.
    pub keeps: Vec<String>,
}

/// `Rejected` for a search's listings, with what the build needs from the
/// slot's item.
pub fn rejections(listings: &[PricedListing], needs: &[SlotNeed]) -> Rejected {
    let unwearable = listings
        .iter()
        .filter(|l| !l.listing.meets_requirements)
        .count();
    // Unwearable listings break their own requirements too; they are counted
    // above.
    let broken: Vec<&PricedListing> = listings
        .iter()
        .filter(|l| l.listing.meets_requirements && !l.listing.impact.problems.is_empty())
        .collect();
    // The same problem with different numbers counts once: the numbers
    // follow ", the build would have" or the last ": " (PoB's own item
    // warnings excepted, which name what they are about there).
    let kind = |problem: &str| -> String {
        if problem.contains("Spirit than the build has") {
            "too little Spirit for the build's reservations".into()
        } else if let Some((kind, _)) = problem.split_once(", the build would have") {
            kind.into()
        } else if let Some((kind, _)) = problem
            .rsplit_once(": ")
            .filter(|_| !problem.starts_with("You "))
        {
            kind.into()
        } else {
            problem.into()
        }
    };
    let mut problems: Vec<(String, usize)> = Vec::new();

    for problem in broken.iter().flat_map(|l| &l.listing.impact.problems) {
        let kind = kind(problem);

        match problems.iter_mut().find(|(k, _)| *k == kind) {
            Some((_, count)) => *count += 1,
            None => problems.push((kind, 1)),
        }
    }

    let all = || listings.iter().flat_map(|l| &l.listing.impact.problems);
    let keeps = needs
        .iter()
        .filter(|n| all().any(|p| p.contains(&n.problem)))
        .map(|n| {
            let flag = if n.filter {
                format!("--filter {}={}", n.stat, n.value)
            } else {
                format!("--require \"{}={}\"", n.stat, n.value)
            };
            format!("{flag} ({})", n.reason)
        })
        .collect();

    Rejected {
        unwearable,
        broken: broken.len(),
        problems,
        keeps,
    }
}

/// Why the listings that are not best value were rejected: those the build
/// cannot wear, then those that break something it depends on, by problem,
/// and the requirements that keep what the slot's item gives.
fn rejected(listings: &[PricedListing], needs: &[SlotNeed], slot: &str) -> Vec<String> {
    let rejected = rejections(listings, needs);
    let mut lines = Vec::new();

    if rejected.unwearable > 0 {
        lines.push(format!(
            "\n{} more would need higher attributes than the build has.",
            rejected.unwearable
        ));
    }

    if rejected.broken > 0 {
        lines.push(format!(
            "{} more would break something the build depends on:",
            rejected.broken
        ));
    }

    for (problem, count) in &rejected.problems {
        lines.push(format!("  {problem} ({count})"));
    }

    if !rejected.keeps.is_empty() {
        lines.push(format!(
            "Keep what the {slot} gives: {}.",
            rejected.keeps.join("; ")
        ));
    }

    lines
}

/// The cheapest listings of an item searched for without a slot.
pub fn item_search(found: &ItemSearch, league: &str, rates: &Rates) {
    let item = &found.search.query["query"];
    let wanted: Vec<&str> = [&item["name"], &item["type"]]
        .iter()
        .filter_map(|v| v.as_str())
        .collect();
    let status = match item["status"]["option"].as_str() {
        Some("securable") => "instant buyout only",
        Some("available") => "instant buyout or sellers online",
        Some("online") => "sellers online",
        _ => "every listing",
    };
    // A search by category alone names no item; its filters follow.
    let wanted = if wanted.is_empty() {
        "Items".into()
    } else {
        wanted.join(", ")
    };
    println!("{wanted} in {league}, {status}");
    search_additions(&found.search);
    let total = found.total.map_or("Some".into(), |t| t.to_string());

    if found.offers.is_empty() {
        println!("{total} listings match.");
    } else if found.search.by_price() {
        println!("{total} listings match. The cheapest:\n");
    } else {
        println!(
            "{total} listings match. The first by {}:\n",
            found.search.sort
        );
    }

    for offer in &found.offers {
        let listed = offer.indexed.as_deref().map_or(String::new(), |i| {
            format!(", listed {}", i.split('T').next().unwrap_or(i))
        });
        let sum = offer.sum.map_or(String::new(), |s| format!(", sum {s}"));
        println!(
            "{:>10}  {}{listed}{sum}",
            offer_price(offer, rates),
            offer.name
        );

        if !offer.properties.is_empty() {
            let properties: Vec<String> = offer
                .properties
                .iter()
                .map(|p| format!("{} {}", p.name, p.value).trim_end().to_string())
                .collect();
            println!("{:>12}{}", "", properties.join(", "));
        }

        for line in &offer.mods {
            println!("{:>12}{line}", "");
        }

        match (&offer.whisper, offer.instant_buyout) {
            (Some(whisper), _) => println!("{:>12}{whisper}", ""),
            (None, true) => println!("{:>12}instant buyout on the trade site", ""),
            (None, false) => println!("{:>12}seller offline", ""),
        }

        if let Some(url) = &offer.url {
            println!("{:>12}{url}", "");
        }
    }

    if let Some(ninja) = &found.ninja {
        println!("\n{}", ninja_line(ninja, rates));
        let cheapest = found.offers.iter().filter_map(|o| o.divines).next();

        if ninja.exchange.is_some() {
            match cheapest {
                None => println!("No priced listings here: buy it on the Currency Exchange."),
                Some(cheapest) if ninja.divines < cheapest => {
                    println!("Cheaper than any listing here: buy it on the Currency Exchange.");
                }
                Some(_) => {}
            }
        }
    }

    println!("\nTrade site: {}", found.url);
}

fn ninja_line(ninja: &NinjaPrice, rates: &Rates) -> String {
    match ninja.exchange {
        Some(exchange) => format!(
            "poe.ninja: {} on the Currency Exchange ({exchange}).",
            rates.format(ninja.divines)
        ),
        None => format!("poe.ninja: {}.", rates.format(ninja.divines)),
    }
}

/// The stat groups and filters the user added to a search.
fn search_additions(search: &Search) {
    for line in addition_lines(&search.groups, &search.filters) {
        println!("  {line}");
    }
}

/// What the user and poe2 added to a search on top of PoB's weights, one
/// line each ("requires +#% increased Movement Speed >= 30"), on the
/// terminal and the page.
pub fn addition_lines(groups: &[Group], filters: &[String]) -> Vec<String> {
    let mut lines = Vec::new();

    for group in groups {
        let stats = |weighted: bool| -> String {
            group
                .stats
                .iter()
                .map(|s| {
                    // A timeless jewel's stat spans lines.
                    let text = s.text.replace('\n', " / ");
                    let mut line = match (weighted, s.weight) {
                        (true, Some(weight)) => format!("{text} x{weight}"),
                        _ => format!("{text} {}", s.range).trim_end().to_string(),
                    };

                    // The site words it the other way, so the values flip sign.
                    if s.negated {
                        line.push_str(" (the opposite wording, negated)");
                    }

                    line
                })
                .collect::<Vec<_>>()
                .join(", ")
        };

        match group.kind.as_str() {
            "and" => lines.push(format!("requires {}", stats(false))),
            "not" => lines.push(format!("excludes {}", stats(false))),
            "count" => lines.push(format!(
                "at least {} of: {}",
                group.range.min.unwrap_or(1.0),
                stats(false)
            )),
            "weight" => lines.push(format!("weighted sum {}: {}", group.range, stats(true))),
            _ => {}
        }
    }

    if !filters.is_empty() {
        lines.push(format!("filters: {}", filters.join(", ")));
    }

    lines
}

/// Each slot's best value listings, the slots with the biggest upgrade first.
pub fn trade_scan(
    found: &[SlotSearch],
    skipped: &[(String, String)],
    league: &str,
    rates: &Rates,
    budget: Option<f64>,
    by: Rank,
) {
    let within = budget.map_or(String::new(), |b| format!(" within {}", rates.format(b)));
    println!(
        "Best upgrades per slot in {league}{within}, ranked by {}.",
        rank_name(by)
    );
    print_whole_hits(
        found
            .iter()
            .flat_map(|s| &s.listings)
            .filter(|l| l.best_value)
            .map(|l| &l.listing.impact),
    );
    println!("Each slot's biggest upgrade comes first, then cheaper ones.\n");

    fn best(search: &SlotSearch) -> Vec<&PricedListing> {
        let mut best: Vec<&PricedListing> =
            search.listings.iter().filter(|l| l.best_value).collect();
        best.reverse();
        best
    }

    let mut slots: Vec<&SlotSearch> = found.iter().collect();
    slots.sort_by(|a, b| {
        let top = |s: &SlotSearch| best(s).first().map_or(0.0, |l| l.score);
        top(b).total_cmp(&top(a))
    });

    for search in &slots {
        let listings = best(search);

        if listings.is_empty() {
            println!("{:<12} no upgrade found", search.slot);
        }

        for (i, listing) in listings.iter().enumerate() {
            let slot = if i == 0 { search.slot.as_str() } else { "" };
            println!("{slot:<12}{}", listing_line(listing, rates));

            if let Some(url) = &listing.url {
                println!("{:>31}{url}", "");
            }
        }

        for note in &search.search.notes {
            println!("{:>12}Note: {note}.", "");
        }
    }

    for (slot, reason) in skipped {
        println!("{slot:<12} skipped: {reason}");
    }

    println!("\nTrade site searches:");

    for search in &slots {
        println!("  {:<12}{}", search.slot, search.url);
    }
}

pub fn trade_stats(stats: &[TradeStat], limit: usize) {
    if stats.is_empty() {
        println!("No trade site stat matches.");
    }

    for stat in stats.iter().take(limit) {
        let negated = if stat.negated { " (negated)" } else { "" };
        println!(
            "{:<9} {:<45} {}{negated}",
            stat.kind,
            stat.id,
            stat.text.replace('\n', " / ")
        );
    }

    if stats.len() > limit {
        println!("... and {} more", stats.len() - limit);
    }
}

pub fn price_checks(
    checks: &[PriceCheck],
    failed: &[serde_json::Value],
    league: &str,
    rates: &Rates,
) {
    match (checks, failed) {
        ([check], []) => price_check(check, league, rates),
        _ => price_summary(checks, league, rates),
    }

    for item in failed {
        println!(
            "{} ({}) could not be priced: {}",
            item["slot"].as_str().unwrap_or_default(),
            item["name"].as_str().unwrap_or_default(),
            item["reason"].as_str().unwrap_or_default()
        );
    }
}

fn price_check(check: &PriceCheck, league: &str, rates: &Rates) {
    let item = &check.item;
    println!(
        "{}, {} ({}) in {league}",
        item.name,
        item.base,
        item.rarity.to_lowercase()
    );

    if let Some(note) = &item.note {
        println!("{note}.");
    }

    let step = check.step;
    let percent = format!("{}%", ((1.0 - check.tolerance) * 100.0).round());

    if item.unique {
        println!("Searched by name{}.", corrupted(item.corrupted));
    } else if let Some(skill) = &item.base_skill {
        println!(
            "Searched {} bases only, as the base grants {skill}{}.",
            item.base,
            corrupted(item.corrupted)
        );
    } else if item.rarity == "NORMAL" || item.rarity == "MAGIC" {
        println!(
            "Searched {} bases, as a crafting base{}.",
            item.base,
            corrupted(item.corrupted)
        );
    } else {
        println!(
            "Searched any base of its kind{}.",
            corrupted(item.corrupted)
        );
    }

    let at_least = |m: &PriceMod, loosened: bool| {
        price::least(m, check.tolerance, loosened).map_or(String::new(), |least| {
            if m.invert {
                format!(": reduced by {least} or more")
            } else {
                format!(": {least} or more")
            }
        })
    };
    let (required, dropped) = check.key.split_at(step.key);

    if !required.is_empty() {
        if step.loosened {
            println!("Required, down to the weakest roll of each one's tier:");
        } else {
            println!("Required, each at {percent} of the item's value or more:");
        }

        for m in required {
            println!("  {}{}", m.text, at_least(m, step.loosened));
        }
    }

    if !dropped.is_empty() {
        println!("Dropped, as too few listings had every required stat:");

        for m in dropped {
            println!("  {}", m.text);
        }
    }

    if !check.filler.is_empty() {
        let filler = check.filler.len();

        match step.filler {
            0 => println!("Filler, not required, as too few listings had it:"),
            n if n == filler => println!("Filler, also required:"),
            n => println!("Filler, any {n} of these {filler}:"),
        }

        for m in &check.filler {
            println!("  {}{}", m.text, at_least(m, false));
        }
    }

    // The site compares defences and weapon damage at 20% quality, which any
    // item can be raised to; say so when the item shows other numbers.
    let quality = |searched: f64, shown: Option<f64>| match shown {
        Some(shown) if item.quality < 20 && shown != searched => {
            format!("{searched:.0} at 20% quality ({shown:.0} as shown)")
        }
        _ => format!("{searched:.0}"),
    };

    if !item.defences.is_empty() {
        println!("Defences, compared at 20% quality as the trade site does:");

        for (id, value) in &item.defences {
            println!(
                "  {} {}: {} or more",
                defence_name(id),
                quality(*value, item.shown_defences.get(id).copied()),
                price::at_least(*value, check.tolerance)
            );
        }
    }

    if let Some(weapon) = &item.weapon
        && weapon.total_dps > 0.0
        && !item.unique
    {
        println!("Weapon damage, compared at 20% quality as the trade site does:");

        for (id, dps) in price::weapon_filters(weapon) {
            let shown = item.shown_weapon.as_ref().map(|w| match id {
                "pdps" => w.physical_dps,
                "edps" => w.elemental_dps,
                _ => w.total_dps,
            });
            let name = match id {
                "pdps" => "physical DPS",
                "edps" => "elemental DPS",
                _ => "total DPS",
            };
            println!(
                "  {name} {}: {} or more",
                quality(dps, shown),
                price::at_least(dps, check.tolerance)
            );
        }
    }

    if !check.left_out.is_empty() {
        println!("Left out:");

        for left_out in &check.left_out {
            println!("  {} ({})", left_out.text, left_out.reason);
        }
    }

    if !item.unsearchable.is_empty() {
        println!("Not on the trade site: {}", item.unsearchable.join(", "));
    }

    let total = check.total.map_or("Some".into(), |t| t.to_string());

    if check.offers.is_empty() {
        println!("\n{total} listings match.");
    } else {
        println!("\n{total} listings match. The cheapest:\n");
    }

    let today = price::today();

    for offer in &check.offers {
        let how = if offer.instant_buyout {
            "instant buyout"
        } else {
            "in person"
        };
        let listed = offer.indexed.as_deref().map_or(String::new(), |i| {
            format!(", listed {}", i.split('T').next().unwrap_or(i))
        });
        let stale = if price::is_stale(offer, today) {
            " (weeks old)"
        } else {
            ""
        };
        println!(
            "{:>10}  {}  {how}{listed}{stale}",
            offer_price(offer, rates),
            offer.name
        );
    }

    println!();

    match &check.estimate {
        Some(estimate) => {
            let which = if estimate.instant_buyout {
                " instant buyout"
            } else {
                ""
            };
            let asks = match (estimate.asks.first(), estimate.asks.last()) {
                (Some(low), Some(high)) if estimate.asks.len() > 1 => {
                    format!(", asking {} to {}", rates.format(*low), rates.format(*high))
                }
                _ => String::new(),
            };
            println!(
                "Estimate: about {}, the median of the cheapest {}{which} listings{asks}.",
                rates.format(estimate.divines),
                estimate.asks.len()
            );

            if estimate.stale > 0 {
                println!(
                    "Left out {} in-person listings {} or more days old, as such sellers often no longer answer.",
                    estimate.stale,
                    price::STALE_DAYS
                );
            }

            if estimate.rough.is_empty() {
                println!("This is the market floor: many listings like it ask about that much.");
            } else {
                println!("This is rough: {}.", estimate.rough.join(", "));
            }
        }
        None => println!("No priced listings to estimate from."),
    }

    if let Some(ninja) = check.ninja {
        println!("poe.ninja: {}.", rates.format(ninja));
    }

    println!("\nTrade site: {}", check.url);
}

fn defence_name(id: &str) -> &str {
    match id {
        "ar" => "armour",
        "ev" => "evasion",
        "es" => "energy shield",
        "ward" => "Runic Ward",
        _ => id,
    }
}

fn price_summary(checks: &[PriceCheck], league: &str, rates: &Rates) {
    println!("Equipped items priced on the trade site in {league}:\n");
    println!(
        "{:<14}{:>10}  {:>8}  {:<6}  Item",
        "Slot", "Estimate", "Listings", "Basis"
    );

    for check in checks {
        let item = &check.item;
        let estimate = check
            .estimate
            .as_ref()
            .map_or("?".into(), |e| rates.format(e.divines));
        let basis = match &check.estimate {
            Some(e) if e.rough.is_empty() => "floor",
            Some(_) => "rough",
            None => "",
        };
        println!(
            "{:<14}{estimate:>10}  {:>8}  {basis:<6}  {}, {}",
            item.slot,
            check.total.map_or("?".into(), |t| t.to_string()),
            item.name,
            item.base
        );
    }

    let total: f64 = checks
        .iter()
        .filter_map(|c| c.estimate.as_ref())
        .map(|e| e.divines)
        .sum();
    let unpriced = checks.iter().filter(|c| c.estimate.is_none()).count();
    println!("\nTotal: about {}", rates.format(total));

    match unpriced {
        0 => {}
        1 => println!("1 item had no priced listings and is left out."),
        n => println!("{n} items had no priced listings and are left out."),
    }

    println!(
        "floor: many listings like it ask about that much. rough: few listings, a relaxed search, or asks far apart."
    );
}

fn corrupted(corrupted: bool) -> &'static str {
    if corrupted { ", corrupted" } else { "" }
}

fn offer_price(offer: &Offer, rates: &Rates) -> String {
    match offer.divines {
        Some(divines) => rates.format(divines),
        None => format!("{} {}", offer.amount, offer.currency),
    }
}

/// What a listing's row notes, on the terminal and the page: thresholds,
/// how defence was ranked, and active-Charm mods left out.
pub fn listing_notes(listing: &PricedListing) -> Vec<String> {
    let mut notes = row_notes(&listing.listing.impact);
    notes.extend(listing.listing.charm.as_ref().map(charm_listing_note));
    notes
}

fn listing_line(listing: &PricedListing, rates: &Rates) -> String {
    let price = listing.divines.map_or("?".into(), |d| rates.format(d));
    let notes = listing_notes(listing);
    let notes = if notes.is_empty() {
        String::new()
    } else {
        format!(" ({})", notes.join("; "))
    };
    format!(
        "{price:>9}  {:>6}  {}  {}{notes}",
        score_text(listing.score, &listing.listing.impact),
        impact_columns(&listing.listing.impact),
        listing.listing.name
    )
}

pub fn prices(
    league: &str,
    groups: &[(&ExchangeType, Vec<Currency>)],
    rates: &Rates,
    name: Option<&str>,
    limit: usize,
) {
    if groups.is_empty() {
        println!(
            "Nothing on poe.ninja's Currency Exchange in {league} is named like '{}'.",
            name.unwrap_or_default()
        );
        return;
    }

    let exalted = rates.divines("exalted");

    for (index, (kind, prices)) in groups.iter().enumerate() {
        let separator = if index == 0 { "" } else { "\n" };
        println!(
            "{separator}{} in {league}, from poe.ninja's Currency Exchange:\n",
            kind.title
        );
        let width = prices
            .iter()
            .map(|p| p.name.chars().count())
            .max()
            .unwrap_or(0)
            + 2;

        for price in prices.iter().take(limit) {
            let in_exalted = exalted
                .map(|e| format!("{:>12.2} ex", price.divines / e))
                .unwrap_or_default();
            println!(
                "{:<width$}{:>12.4} div{in_exalted}",
                price.name, price.divines
            );
        }

        if prices.len() > limit {
            println!("... and {} more (--limit).", prices.len() - limit);
        }
    }
}

/// What meeting a threshold the build fails (a --keep one, or Spirit short
/// of its reservations) adds to a score, in the ranking's percent: half for
/// closing the gap, in proportion to how much of it a change closes, and half
/// for meeting it. The build depends on the threshold, so meeting it outranks
/// any change in DPS or EHP up to that size. `rankScore` in `api.lua` counts
/// it the same way.
pub const THRESHOLD_CREDIT: f64 = 100.0;

/// The ranking score per passive point, with the credit for thresholds the
/// build fails that a change meets or moves toward. Defence is EHP %, or the
/// lowest max hit's change when that falls further, Runic Ward changes or
/// the hits survived are whole (see `defence_percent`).
pub fn score(impact: &Impact, by: Rank) -> f64 {
    let total = match by {
        Rank::Balanced => impact.dps_percent + defence_percent(impact),
        Rank::Dps => impact.dps_percent,
        Rank::Ehp => defence_percent(impact),
    };
    let credit: f64 = impact.thresholds.iter().map(threshold_credit).sum();
    (total + credit) / f64::from(impact.points.max(1))
}

/// Scores that show the same to a tenth tie, and a ranking orders them by
/// the average max hit change instead. Where defence counts the lowest max
/// hit, every change that lifts the lowest type past the next one scores the
/// same, as that type then caps it; the average tells a big gain from a
/// small one. A window measured from the first of a run could leave two
/// rows that read the same apart and out of that order.
fn score_tie(score: f64) -> f64 {
    (score * 10.0).round()
}

/// The average change of PoB's max hits, in percent, over the damage types
/// it reports.
pub fn average_max_hit(impact: &Impact) -> Option<f64> {
    let changes: Vec<f64> = impact.max_hits.iter().filter_map(max_hit_change).collect();
    (!changes.is_empty()).then(|| changes.iter().sum::<f64>() / changes.len() as f64)
}

fn max_hit_change(max_hit: &MaxHitChange) -> Option<f64> {
    (max_hit.before != 0.0).then(|| max_hit.after / max_hit.before * 100.0 - 100.0)
}

/// Sorts rows best first by score, then breaks ties (see `break_ties`).
pub fn rank_by_score<T>(rows: &mut [T], score: impl Fn(&T) -> f64, impact: impl Fn(&T) -> &Impact) {
    rows.sort_by(|a, b| score(b).total_cmp(&score(a)));
    break_ties(rows, score, impact);
}

/// Among rows sorted best first by score, puts those that tie (see
/// `score_tie`) in order of the average max hit change, highest first. It
/// only orders ties: no score changes.
pub fn break_ties<T>(rows: &mut [T], score: impl Fn(&T) -> f64, impact: impl Fn(&T) -> &Impact) {
    let average = |row: &T| average_max_hit(impact(row)).unwrap_or(f64::NEG_INFINITY);

    for tied in rows.chunk_by_mut(|a, b| score_tie(score(a)) == score_tie(score(b))) {
        tied.sort_by(|a, b| average(b).total_cmp(&average(a)));
    }
}

/// How much further another type's max hit must rise than the lowest max
/// hit's change, in points, for a row to name it.
const MAX_HIT_SPREAD: f64 = 10.0;

/// "chaos max hit +54.2%; the lowest is now physical (+2.9%)": when another
/// type, the one that was lowest or any other, moves much further in the
/// better direction than the lowest: it rises more, or falls less while the
/// lowest falls. The lowest max hit alone cannot show that a change lifted
/// the weakest type past the next one, which then caps the gain. A type
/// that moves about as the lowest does, or worse, adds nothing to it.
pub fn lowest_type_note(impact: &Impact) -> Option<String> {
    type_note(impact, true)
}

/// `lowest_type_note`, with the lowest max hit's change left out unless
/// `with_lowest`: a row whose other note already gives it says it once.
fn type_note(impact: &Impact, with_lowest: bool) -> Option<String> {
    let lowest = impact.max_hit_percent?;
    let known = || impact.max_hits.iter().filter(|m| m.before != 0.0);
    let before = known().min_by(|a, b| a.before.total_cmp(&b.before))?;
    let after = known().min_by(|a, b| a.after.total_cmp(&b.after))?;
    let line = |max_hit: &MaxHitChange, now: &str| {
        let value = if with_lowest {
            format!(" ({lowest:+.1}%)")
        } else {
            String::new()
        };
        format!(
            "{} max hit {:+.1}%; the lowest is {now} {}{value}",
            max_hit.kind.to_lowercase(),
            max_hit_change(max_hit).unwrap_or(0.0),
            after.kind.to_lowercase()
        )
    };
    let spread = |max_hit: &MaxHitChange| max_hit_change(max_hit).unwrap_or(0.0) - lowest;

    if before.kind != after.kind {
        return (spread(before) > MAX_HIT_SPREAD).then(|| line(before, "now"));
    }

    let furthest = known()
        .filter(|m| m.kind != after.kind)
        .max_by(|a, b| spread(a).total_cmp(&spread(b)))?;
    (spread(furthest) > MAX_HIT_SPREAD).then(|| line(furthest, "still"))
}

/// One threshold's credit (see `THRESHOLD_CREDIT`).
fn threshold_credit(threshold: &ThresholdMove) -> f64 {
    THRESHOLD_CREDIT / 2.0 * (threshold.progress.min(1.0) + f64::from(u8::from(threshold.fixed)))
}

/// The part of a score, per passive point, that is threshold credit.
pub fn score_credit(impact: &Impact) -> f64 {
    impact.thresholds.iter().map(threshold_credit).sum::<f64>() / f64::from(impact.points.max(1))
}

/// A score with its threshold credit apart from the rest, as
/// "-13.3 + 100 Spirit": a full credit would otherwise read like a perfect
/// item whatever the change does to DPS and defence.
pub fn score_text(score: f64, impact: &Impact) -> String {
    let points = f64::from(impact.points.max(1));
    let mut text = format!("{:.1}", score - score_credit(impact));

    for threshold in &impact.thresholds {
        let credit = format!("{:.1}", threshold_credit(threshold) / points);
        let name = if threshold.keep == "SpiritUnreserved>=0" {
            "Spirit"
        } else {
            &threshold.keep
        };
        text.push_str(&format!(" + {} {name}", credit.trim_end_matches(".0")));
    }

    text
}

/// The max hit change that stands in for EHP: when the lowest max hit falls
/// by more than EHP moves, so defence counts the worse of the two, or when
/// the change moves Runic Ward. PoB's EHP can miss what a build loses. It
/// adds Runic Ward on top of life and energy shield and swings far more with
/// it than the ward is worth, so an item that brings or takes some (a
/// Runeforged base, a Ward rune) ranks mostly by ward in either direction;
/// and a build whose EHP barely depends on energy shield shows EHP flat
/// while an item takes a quarter of it. The ranking then counts the max hit,
/// so EHP alone cannot hide such a loss or fake a gain. The same goes for a
/// build whose hits survived come out whole (see `quantised_hits`): its EHP
/// moves in steps of a whole hit, so a big gain and a small one tie.
pub fn ehp_by_max_hit(impact: &Impact) -> Option<f64> {
    let max_hit = impact.max_hit_percent?;
    (impact.ward.is_some()
        || quantised_hits(impact).is_some()
        || (max_hit < 0.0 && max_hit < impact.ehp_percent))
        .then_some(max_hit)
}

/// How close to a whole number PoB's hits survived must be, before and
/// after, for its EHP to count as moving in whole-hit steps.
const WHOLE_HITS: f64 = 0.01;

/// The hits the build survives before a change, when PoB's simulation lands
/// on whole hits both before and after it. PoB's EHP is the hits survived
/// times the enemy's hit, so it then moves only in steps of one hit.
pub fn quantised_hits(impact: &Impact) -> Option<f64> {
    let hits = impact.hits.as_ref()?;
    let whole = |value: f64| (value - value.round()).abs() <= WHOLE_HITS;
    (hits.before >= 1.0 && whole(hits.before) && whole(hits.after)).then_some(hits.before)
}

/// The defence a ranking counts: EHP %, or the lowest max hit's change when
/// that stands in for it.
pub fn defence_percent(impact: &Impact) -> f64 {
    ehp_by_max_hit(impact).unwrap_or(impact.ehp_percent)
}

/// What a candidate does that its numbers alone do not show: thresholds the
/// build fails that it meets or moves toward, EHP ranked by the max hit (and
/// then how the lowest type moved), and config conditions its value depends
/// on. Each note is complete in itself; a ranked list's rows use
/// `row_notes`.
pub fn impact_notes(impact: &Impact) -> Vec<String> {
    notes(impact, false)
}

/// `impact_notes` for a row of a ranked list, whose header says once that
/// defence counts the lowest max hit because the hits survived are whole
/// (`whole_hits_line`): the row keeps only its own lowest max hit change for
/// that, or how the lowest type moved.
pub fn row_notes(impact: &Impact) -> Vec<String> {
    notes(impact, true)
}

fn notes(impact: &Impact, listed: bool) -> Vec<String> {
    let mut notes: Vec<String> = impact.thresholds.iter().map(threshold_note).collect();
    let by_max_hit = ehp_by_max_hit(impact);
    let types = |with_lowest| by_max_hit.and_then(|_| type_note(impact, with_lowest));

    match by_max_hit {
        Some(max_hit) if listed && impact.ward.is_none() && quantised_hits(impact).is_some() => {
            if defence_moves(impact) {
                notes.push(types(true).unwrap_or_else(|| format!("lowest max hit {max_hit:+.1}%")));
            }
        }
        _ => {
            let defence = defence_note(impact);
            // A row reads as one line, and the defence note gives the
            // lowest max hit already.
            let types = types(!listed || defence.is_none());
            notes.extend(defence);
            notes.extend(types);
        }
    }

    notes.extend(impact.conditions.iter().cloned());
    notes
}

/// Whether a change moves EHP or any max hit, as shown to a tenth of a
/// percent. A change that moves neither needs no word on how defence is
/// counted.
fn defence_moves(impact: &Impact) -> bool {
    let moves = |percent: f64| percent.abs() >= 0.05;
    moves(impact.ehp_percent)
        || impact.max_hit_percent.is_some_and(moves)
        || impact.max_hits.iter().filter_map(max_hit_change).any(moves)
}

/// "defence: the lowest max hit, as PoB's EHP moves in whole hits here (26
/// hits, steps of 3.8%)", for the header of a ranked list with a row whose
/// defence changes and counts the lowest max hit for that reason.
pub fn whole_hits_line<'a>(impacts: impl IntoIterator<Item = &'a Impact>) -> Option<String> {
    let hits = impacts.into_iter().find_map(|impact| {
        (impact.max_hit_percent.is_some() && defence_moves(impact))
            .then(|| quantised_hits(impact))
            .flatten()
    })?;
    Some(format!(
        "defence: the lowest max hit, as {}",
        whole_hits(hits)
    ))
}

/// `whole_hits_line` on a line of its own under a ranked list's header.
pub fn print_whole_hits<'a>(impacts: impl IntoIterator<Item = &'a Impact>) {
    if let Some(line) = whole_hits_line(impacts) {
        println!("{}.", capitalise(&line));
    }
}

/// "PoB's EHP moves in whole hits here (26 hits, steps of 3.8%)".
fn whole_hits(hits: f64) -> String {
    format!(
        "PoB's EHP moves in whole hits here ({hits:.0} hits, steps of {:.1}%)",
        100.0 / hits.round()
    )
}

/// Why a ranking counts the lowest max hit rather than EHP, when it does.
/// For whole hits, only when the change moves EHP or a max hit.
pub fn defence_note(impact: &Impact) -> Option<String> {
    defence_sentence(impact, "ranked by")
}

/// `defence_note`, with how the ranking counts the change said by `ranked`.
fn defence_sentence(impact: &Impact, ranked: &str) -> Option<String> {
    let max_hit = ehp_by_max_hit(impact)?;

    match (&impact.ward, quantised_hits(impact)) {
        (Some(ward), _) => Some(format!(
            "Runic Ward {:.0} to {:.0}: {ranked} the lowest max hit ({max_hit:+.1}%) rather than EHP ({:+.1}%)",
            ward.before, ward.after, impact.ehp_percent
        )),
        (None, Some(hits)) => defence_moves(impact).then(|| {
            format!(
                "{}: {ranked} the lowest max hit ({max_hit:+.1}%)",
                whole_hits(hits)
            )
        }),
        (None, None) => Some(format!(
            "EHP {:+.1}% but the lowest max hit {max_hit:+.1}%: ranked by the max hit",
            impact.ehp_percent
        )),
    }
}

/// `defence_note` for a change that moves Runic Ward, or whose hits survived
/// are whole: what `whatif` says, as the rankings would count the change.
/// `whatif` ranks nothing itself, so it says how searches rank.
pub fn ward_note(impact: &Impact) -> Option<String> {
    (impact.ward.is_some() || quantised_hits(impact).is_some())
        .then(|| defence_sentence(impact, "searches rank by"))
        .flatten()
}

/// What `whatif` notes about how the rankings would count a change: PoB's
/// EHP swings with Runic Ward far more than the ward is worth, and moves in
/// whole-hit steps where the hits survived are whole (`ward_note`); then how
/// the lowest type moved, as a ranked row says it, so a big gain on one type
/// that counts as a small one reads as such.
pub fn whatif_notes(impact: &Impact) -> Vec<String> {
    let types = ehp_by_max_hit(impact).and_then(|_| lowest_type_note(impact));
    ward_note(impact).into_iter().chain(types).collect()
}

/// "meets --keep CritChance>=100 (92 to 100)", or for Spirit, "covers the
/// Spirit shortfall (-20 to 5 unreserved)". Partial Spirit credit stays
/// measured against the whole shortfall, and names the skill without which
/// it covers it.
pub fn threshold_note(threshold: &ThresholdMove) -> String {
    let number = |v: f64| {
        let text = format!("{v:.2}");
        text.trim_end_matches('0').trim_end_matches('.').to_string()
    };
    let values = format!(
        "{} to {}",
        number(threshold.before),
        number(threshold.after)
    );

    match (threshold.keep == "SpiritUnreserved>=0", threshold.fixed) {
        (true, true) => format!("covers the Spirit shortfall ({values} unreserved)"),
        (true, false) => format!(
            "covers {}% of the Spirit shortfall ({values} unreserved){}",
            (threshold.progress * 100.0).round(),
            threshold
                .without
                .as_ref()
                .map_or(String::new(), |skill| format!(
                    ", all of it without {skill}"
                ))
        ),
        (false, true) => format!("meets --keep {} ({values})", threshold.keep),
        (false, false) => format!(
            "closes {}% of the gap to --keep {} ({values})",
            (threshold.progress * 100.0).round(),
            threshold.keep
        ),
    }
}

pub fn impact_columns(impact: &Impact) -> String {
    format!(
        "{:>7.1}% DPS {:>7.1}% EHP {:>7} life {:>6} ES",
        impact.dps_percent,
        impact.ehp_percent,
        signed(impact.life),
        signed(impact.energy_shield)
    )
}

pub fn rank_name(by: Rank) -> &'static str {
    match by {
        Rank::Balanced => "DPS % + defence % (defence: EHP, or the lowest max hit where noted)",
        Rank::Dps => "DPS %",
        Rank::Ehp => "defence % (EHP, or the lowest max hit where noted)",
    }
}

fn total_dps(skill: &SkillDps) -> f64 {
    skill.combined_dps.max(skill.minion_dps)
}

pub fn signed(value: f64) -> String {
    let rounded = value.round() as i64;
    if rounded > 0 {
        format!("+{}", thousands(value))
    } else {
        thousands(value)
    }
}

fn thousands_or_dash(value: f64) -> String {
    if value.abs() < 0.5 {
        "-".into()
    } else {
        thousands(value)
    }
}

pub fn thousands(value: f64) -> String {
    let rounded = value.round() as i64;
    let digits = rounded.unsigned_abs().to_string();
    let mut grouped = String::new();

    for (i, digit) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            grouped.push(',');
        }

        grouped.push(digit);
    }

    if rounded < 0 {
        format!("-{grouped}")
    } else {
        grouped
    }
}

pub fn plural(count: u32, noun: &str) -> String {
    if count == 1 {
        format!("1 {noun}")
    } else {
        format!("{count} {noun}s")
    }
}

/// Whether a problem is one PoB calculates past, as the game would not let
/// it be: Spirit short of reservations, unmet attribute requirements.
pub fn still_counted(problem: &str) -> bool {
    problem.contains("Spirit than the build has") || problem.contains(", the build would have")
}

pub fn capitalise(text: &str) -> String {
    let mut chars = text.chars();
    chars
        .next()
        .map(|first| first.to_uppercase().chain(chars).collect())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use poe2::pob::model::WardChange;

    #[test]
    fn groups_thousands() {
        assert_eq!(thousands(0.0), "0");
        assert_eq!(thousands(999.4), "999");
        assert_eq!(thousands(15106.07), "15,106");
        assert_eq!(thousands(-1234567.0), "-1,234,567");
    }

    #[test]
    fn names_unset_config_with_an_example() {
        let option = |label: &str, skill: Option<&str>, maximum: Option<f64>, check| UnsetConfig {
            var: format!("var{}", label.len()),
            label: label.into(),
            skill: skill.map(Into::into),
            maximum,
            check,
        };

        assert_eq!(
            unset_config_line(&[
                option("Total Resonance Count", Some("Trinity"), None, false),
                option("Rage", None, Some(30.0), false),
                option("Do you use Power Charges", None, Some(5.0), true),
            ]),
            "Unset config, counted as 0: Total Resonance Count (Trinity), Rage (up to 30), \
             Do you use Power Charges (up to 5); set with --config \"Rage=30\" or \
             --config \"var24=true\""
        );
        assert_eq!(
            unset_config_line(&[option(
                "Overkill damage",
                Some("Herald of Ash"),
                None,
                false
            )]),
            "Unset config, counted as 0: Overkill damage (Herald of Ash); set with \
             --config \"Overkill damage=N\""
        );
    }

    #[test]
    fn says_how_long_ago() {
        assert_eq!(ago(0), "just now");
        assert_eq!(ago(5), "5m ago");
        assert_eq!(ago(134), "2h 14m ago");
        assert_eq!(ago(3 * 1440 + 4 * 60 + 59), "3d 4h ago");
    }

    #[test]
    fn reads_config_values_like_the_config_tab() {
        let value = |label: &str, value: serde_json::Value, choice: Option<&str>| {
            config_value(&ConfigValue {
                section: None,
                var: None,
                label: label.into(),
                value,
                choice: choice.map(Into::into),
            })
        };

        assert_eq!(
            value("Have you Crit Recently?", true.into(), None),
            "Have you Crit Recently?"
        );
        assert_eq!(
            value("Have you Crit Recently?", false.into(), None),
            "Have you Crit Recently? no"
        );
        assert_eq!(
            value("# of nearby Enemies", 3.into(), None),
            "# of nearby Enemies: 3"
        );
        assert_eq!(
            value(
                "Is the enemy a Boss?",
                "Uber".into(),
                Some("Uber Pinnacle Boss")
            ),
            "Is the enemy a Boss? Uber Pinnacle Boss"
        );
        assert_eq!(
            value(
                "Act 2: Valley of the Titans",
                "30% increased Charm Charges Gained\n\t+1 Charm Slot".into(),
                None
            ),
            "Act 2: Valley of the Titans: 30% increased Charm Charges Gained, +1 Charm Slot"
        );
    }

    #[test]
    fn scores_per_point() {
        let impact = Impact {
            points: 2,
            dps_percent: 10.0,
            ehp_percent: -4.0,
            max_hit_percent: None,
            max_hits: Vec::new(),
            life: 0.0,
            energy_shield: 0.0,
            ward: None,
            hits: None,
            conditions: Vec::new(),
            problems: Vec::new(),
            thresholds: Vec::new(),
        };

        assert_eq!(score(&impact, Rank::Balanced), 3.0);
        assert_eq!(score(&impact, Rank::Dps), 5.0);
        assert_eq!(score(&impact, Rank::Ehp), -2.0);
    }

    #[test]
    fn names_each_skill_short_of_spirit() {
        let shortfall = SpiritShortfall {
            spirit: 100.0,
            reserved: 151.0,
            short: 51.0,
            skills: vec![
                poe2::pob::model::SpiritReservation {
                    name: "Cast on Critical".into(),
                    spirit: 91.0,
                },
                poe2::pob::model::SpiritReservation {
                    name: "Arctic Armour".into(),
                    spirit: 30.0,
                },
            ],
        };

        assert_eq!(
            spirit_shortfall_line(&shortfall),
            "the skills reserve 151 Spirit, 51 more than the build's 100: Cast on Critical 91, Arctic Armour 30. PoB still counts every one as running; the game would not, so DPS and EHP include skills that cannot be active"
        );
    }

    #[test]
    fn credits_moves_toward_thresholds_the_build_fails() {
        let threshold = |keep: &str, before, after, progress, fixed| ThresholdMove {
            keep: keep.into(),
            before,
            after,
            progress,
            fixed,
            without: None,
        };
        let impact = |thresholds| Impact {
            points: 1,
            dps_percent: -20.0,
            ehp_percent: 0.0,
            max_hit_percent: None,
            max_hits: Vec::new(),
            life: 0.0,
            energy_shield: 0.0,
            ward: None,
            hits: None,
            conditions: Vec::new(),
            problems: Vec::new(),
            thresholds,
        };

        // Half the credit for half the gap, all of it for meeting it.
        let half = impact(vec![threshold(
            "SpiritUnreserved>=0",
            -20.0,
            -10.0,
            0.5,
            false,
        )]);
        assert_eq!(score(&half, Rank::Dps), 5.0);
        let met = impact(vec![threshold(
            "SpiritUnreserved>=0",
            -20.0,
            5.0,
            1.0,
            true,
        )]);
        assert_eq!(score(&met, Rank::Dps), 80.0);
        assert_eq!(score(&met, Rank::Ehp), 100.0);

        assert_eq!(
            impact_notes(&half),
            ["covers 50% of the Spirit shortfall (-20 to -10 unreserved)"]
        );
        assert_eq!(
            impact_notes(&met),
            ["covers the Spirit shortfall (-20 to 5 unreserved)"]
        );
        assert_eq!(
            threshold_note(&threshold("CritChance>=100", 92.5, 100.0, 1.0, true)),
            "meets --keep CritChance>=100 (92.5 to 100)"
        );
        assert_eq!(
            threshold_note(&threshold("Life>=5000", 1754.0, 1854.0, 0.0308, false)),
            "closes 3% of the gap to --keep Life>=5000 (1754 to 1854)"
        );
    }

    #[test]
    fn names_the_skill_without_which_partial_spirit_covers_it() {
        let threshold = ThresholdMove {
            keep: "SpiritUnreserved>=0".into(),
            before: -51.0,
            after: -17.0,
            progress: 34.0 / 51.0,
            fixed: false,
            without: Some("Convalescence".into()),
        };

        assert_eq!(
            threshold_note(&threshold),
            "covers 67% of the Spirit shortfall (-51 to -17 unreserved), all of it without Convalescence"
        );
    }

    #[test]
    fn says_why_fewer_listings_are_ranked_than_fetched() {
        assert_eq!(left_out(30, 30, 30), "");
        assert_eq!(left_out(4, 4, 4), "");
        assert_eq!(
            left_out(30, 30, 5),
            " (of the 30 fetched, 25 over the budget at poe.ninja's rates or priced in a currency it does not list)"
        );
        assert_eq!(
            left_out(30, 28, 5),
            " (of the 30 fetched, 2 PoB could not read, and 23 over the budget at poe.ninja's rates or priced in a currency it does not list)"
        );
    }

    #[test]
    fn names_the_enemy_and_how_to_switch() {
        let enemy = |label: &str, boss, default| Enemy {
            label: label.into(),
            boss,
            default,
        };

        assert_eq!(
            enemy_line(&enemy("Guardian/Pinnacle Boss", true, true)),
            "Enemy: Guardian/Pinnacle Boss (PoB's default); for maps, --config \"Is the enemy a Boss=No\""
        );
        assert_eq!(
            enemy_line(&enemy("No", false, false)),
            "Enemy: not a boss; for bosses, --config \"Is the enemy a Boss=Guardian/Pinnacle Boss\""
        );
    }

    #[test]
    fn notes_charm_uptime() {
        let uptime = CharmUptime {
            sources: vec!["Charm Eye, Emerald".into()],
            charms: vec![poe2::pob::model::ActiveCharm {
                name: "Thawing Charm".into(),
                used: "Used when you become Frozen".into(),
            }],
        };

        assert_eq!(
            charm_uptime_line(&uptime),
            "not modelled: charm uptime; PoB counts the \"while you have an active Charm\" mods of Charm Eye, Emerald as always on, but the game uses charms only on their condition (Thawing Charm: Used when you become Frozen)"
        );
    }

    #[test]
    fn ranks_ehp_by_the_max_hit_when_that_falls() {
        let impact = |ehp_percent, max_hit_percent| Impact {
            points: 1,
            dps_percent: 2.0,
            ehp_percent,
            max_hit_percent,
            max_hits: Vec::new(),
            life: 0.0,
            energy_shield: 0.0,
            ward: None,
            hits: None,
            conditions: Vec::new(),
            problems: Vec::new(),
            thresholds: Vec::new(),
        };

        // Runic Ward: EHP up 92% while every max hit falls.
        let ward = impact(92.0, Some(-5.0));
        assert_eq!(score(&ward, Rank::Balanced), -3.0);
        assert_eq!(score(&ward, Rank::Ehp), -5.0);
        assert_eq!(score(&ward, Rank::Dps), 2.0);
        assert_eq!(
            impact_notes(&ward),
            ["EHP +92.0% but the lowest max hit -5.0%: ranked by the max hit"]
        );

        // Both up, EHP falling more, or no max hit: EHP counts as it is.
        for (ehp, max_hit) in [(10.0, Some(3.0)), (-6.0, Some(-4.0)), (10.0, None)] {
            let impact = impact(ehp, max_hit);
            assert_eq!(score(&impact, Rank::Ehp), ehp);
            assert!(impact_notes(&impact).is_empty());
        }
    }

    #[test]
    fn ranks_defence_by_the_worse_of_ehp_and_the_max_hit() {
        let impact = |ehp_percent, max_hit_percent| Impact {
            points: 1,
            dps_percent: 0.0,
            ehp_percent,
            max_hit_percent: Some(max_hit_percent),
            max_hits: Vec::new(),
            life: 0.0,
            energy_shield: 0.0,
            ward: None,
            hits: None,
            conditions: Vec::new(),
            problems: Vec::new(),
            thresholds: Vec::new(),
        };

        // EHP flat, rising, or falling less than the max hit: the max hit.
        for (ehp, max_hit) in [(-0.002, -13.3), (0.0, -9.0), (5.0, -2.0), (-4.0, -6.0)] {
            assert_eq!(defence_percent(&impact(ehp, max_hit)), max_hit);
            assert_eq!(score(&impact(ehp, max_hit), Rank::Ehp), max_hit);
        }

        assert_eq!(
            impact_notes(&impact(-0.002, -13.3)),
            ["EHP -0.0% but the lowest max hit -13.3%: ranked by the max hit"]
        );
        assert_eq!(
            impact_notes(&impact(-4.0, -6.0)),
            ["EHP -4.0% but the lowest max hit -6.0%: ranked by the max hit"]
        );

        // EHP falling more, both rising, or the max hit unchanged: EHP.
        for (ehp, max_hit) in [
            (-6.0, -4.0),
            (-5.0, -5.0),
            (4.0, 7.0),
            (-3.0, 2.0),
            (-1.0, 0.0),
        ] {
            assert_eq!(defence_percent(&impact(ehp, max_hit)), ehp);
            assert!(impact_notes(&impact(ehp, max_hit)).is_empty());
        }
    }

    #[test]
    fn ranks_defence_by_the_max_hit_when_runic_ward_changes() {
        let impact = |ehp_percent, max_hit_percent, ward: Option<(f64, f64)>| Impact {
            points: 1,
            dps_percent: 0.0,
            ehp_percent,
            max_hit_percent,
            max_hits: Vec::new(),
            life: 0.0,
            energy_shield: 0.0,
            ward: ward.map(|(before, after)| WardChange { before, after }),
            hits: None,
            conditions: Vec::new(),
            problems: Vec::new(),
            thresholds: Vec::new(),
        };

        // A plain rare in place of Runeforged boots: EHP falls while the max
        // hit rises, and the max hit counts.
        let plain = impact(-38.5, Some(3.4), Some((117.0, 67.0)));
        assert_eq!(defence_percent(&plain), 3.4);
        assert_eq!(score(&plain, Rank::Ehp), 3.4);
        assert_eq!(
            impact_notes(&plain),
            ["Runic Ward 117 to 67: ranked by the lowest max hit (+3.4%) rather than EHP (-38.5%)"]
        );

        // Runeforged boots with a little more life: EHP up hugely, the max
        // hit barely moving.
        let runeforged = impact(88.4, Some(0.6), Some((67.0, 117.0)));
        assert_eq!(defence_percent(&runeforged), 0.6);
        assert_eq!(score(&runeforged, Rank::Balanced), 0.6);
        assert_eq!(
            impact_notes(&runeforged),
            ["Runic Ward 67 to 117: ranked by the lowest max hit (+0.6%) rather than EHP (+88.4%)"]
        );

        // Ward unchanged: EHP, or the max hit only when it falls further.
        for (ehp, max_hit, defence) in [
            (-38.5, Some(3.4), -38.5),
            (88.4, Some(0.6), 88.4),
            (92.0, Some(-5.0), -5.0),
            (-6.0, Some(-4.0), -6.0),
        ] {
            assert_eq!(defence_percent(&impact(ehp, max_hit, None)), defence);
        }

        assert!(impact_notes(&impact(-38.5, Some(3.4), None)).is_empty());

        // No max hit: EHP, and no note, even with the ward moving.
        let unknown = impact(-38.5, None, Some((117.0, 67.0)));
        assert_eq!(defence_percent(&unknown), -38.5);
        assert!(impact_notes(&unknown).is_empty());
    }

    #[test]
    fn notes_the_ward_in_whatif_as_rankings_count_it() {
        let impact = |max_hit_percent, ward: Option<(f64, f64)>| Impact {
            points: 0,
            dps_percent: 0.0,
            ehp_percent: -38.5,
            max_hit_percent,
            max_hits: Vec::new(),
            life: 0.0,
            energy_shield: 0.0,
            ward: ward.map(|(before, after)| WardChange { before, after }),
            hits: None,
            conditions: Vec::new(),
            problems: Vec::new(),
            thresholds: Vec::new(),
        };

        let plain = impact(Some(3.4), Some((117.0, 67.0)));
        assert_eq!(
            ward_note(&plain).unwrap(),
            "Runic Ward 117 to 67: searches rank by the lowest max hit (+3.4%) rather than EHP (-38.5%)"
        );
        assert_eq!(impact_notes(&plain), [defence_note(&plain).unwrap()]);

        // Only for a change that moves the ward, and with a max hit.
        assert!(ward_note(&impact(Some(-40.0), None)).is_none());
        assert!(defence_note(&impact(Some(-40.0), None)).is_some());
        assert!(ward_note(&impact(None, Some((117.0, 67.0)))).is_none());
    }

    #[test]
    fn ranks_defence_by_the_max_hit_when_the_hits_survived_are_whole() {
        use poe2::pob::model::HitsChange;

        let impact = |ehp_percent, max_hit_percent, hits: Option<(f64, f64)>| Impact {
            points: 1,
            dps_percent: 1.0,
            ehp_percent,
            max_hit_percent,
            max_hits: Vec::new(),
            life: 0.0,
            energy_shield: 0.0,
            ward: None,
            hits: hits.map(|(before, after)| HitsChange { before, after }),
            conditions: Vec::new(),
            problems: Vec::new(),
            thresholds: Vec::new(),
        };
        let step = "PoB's EHP moves in whole hits here (26 hits, steps of 3.8%)";

        // A gain: EHP one hit up, the chaos max hit far more; the max hit
        // counts.
        let gain = impact(3.8, Some(54.2), Some((26.0026, 27.0031)));
        assert_eq!(quantised_hits(&gain), Some(26.0026));
        assert_eq!(defence_percent(&gain), 54.2);
        assert_eq!(score(&gain, Rank::Ehp), 54.2);
        assert_eq!(score(&gain, Rank::Balanced), 55.2);
        assert_eq!(
            impact_notes(&gain),
            [format!("{step}: ranked by the lowest max hit (+54.2%)")]
        );
        assert_eq!(
            ward_note(&gain).unwrap(),
            format!("{step}: searches rank by the lowest max hit (+54.2%)")
        );

        // A loss that shows as no EHP change at all: the max hit counts, in
        // this direction too.
        let loss = impact(-0.0, Some(-8.1), Some((26.0026, 26.0024)));
        assert_eq!(defence_percent(&loss), -8.1);
        assert_eq!(
            impact_notes(&loss),
            [format!("{step}: ranked by the lowest max hit (-8.1%)")]
        );

        // A max hit gain smaller than EHP's step counts as it is.
        assert_eq!(
            defence_percent(&impact(3.8, Some(1.5), Some((26.0, 27.0)))),
            1.5
        );

        // Hits that are not whole, before or after: as before, EHP unless
        // the max hit falls further.
        for hits in [(2.53, 2.61), (26.0, 26.4), (25.6, 27.0), (0.0, 0.0)] {
            let plain = impact(3.8, Some(54.2), Some(hits));
            assert_eq!(quantised_hits(&plain), None);
            assert_eq!(defence_percent(&plain), 3.8);
            assert!(impact_notes(&plain).is_empty());
            assert!(ward_note(&plain).is_none());
            assert_eq!(defence_percent(&impact(-1.0, Some(-6.0), Some(hits))), -6.0);
        }

        // No hit counts: as before.
        assert_eq!(defence_percent(&impact(3.8, Some(54.2), None)), 3.8);

        // No max hit: EHP, and no note, even with whole hits.
        let unknown = impact(3.8, None, Some((26.0, 27.0)));
        assert_eq!(defence_percent(&unknown), 3.8);
        assert!(impact_notes(&unknown).is_empty());
        assert!(ward_note(&unknown).is_none());

        // Runic Ward moving says so first.
        let mut ward = impact(-38.5, Some(3.4), Some((26.0, 25.0)));
        ward.ward = Some(WardChange {
            before: 117.0,
            after: 67.0,
        });
        assert_eq!(
            impact_notes(&ward),
            ["Runic Ward 117 to 67: ranked by the lowest max hit (+3.4%) rather than EHP (-38.5%)"]
        );
    }

    #[test]
    fn lists_uniques_that_break_something_apart() {
        use poe2::pob::model::UniqueCandidate;

        let unique = |name: &str, dps_percent: f64, problems: &[&str], upgrade| {
            let impact = Impact {
                points: 1,
                dps_percent,
                ehp_percent: 0.0,
                max_hit_percent: None,
                max_hits: Vec::new(),
                life: 0.0,
                energy_shield: 0.0,
                ward: None,
                hits: None,
                conditions: Vec::new(),
                problems: problems.iter().map(|p| p.to_string()).collect(),
                thresholds: Vec::new(),
            };
            PricedUnique {
                score: dps_percent,
                score_base: dps_percent,
                score_credit: 0.0,
                upgrade,
                divines: None,
                listings: None,
                equippable: true,
                candidate: UniqueCandidate {
                    name: name.into(),
                    base: "Solar Amulet".into(),
                    level_required: 1,
                    meets_requirements: upgrade,
                    impact,
                },
            }
        };
        let mut beacon = unique(
            "Beacon of Azis",
            -30.5,
            &["Unleash needs 147 Intelligence, the build would have 121"],
            false,
        );
        beacon.candidate.meets_requirements = true;
        beacon.candidate.impact.thresholds = vec![ThresholdMove {
            keep: "SpiritUnreserved>=0".into(),
            before: -20.0,
            after: -3.0,
            progress: 0.84,
            fixed: false,
            without: None,
        }];
        beacon.score = 11.5;
        let rates = Rates {
            league: "Test".into(),
            currencies: Vec::new(),
        };
        let lines = uniques_for_lines(
            "Amulet",
            "Test",
            &[
                unique("Choir", 2.0, &[], true),
                beacon,
                unique("Heavy", 9.0, &[], false),
            ],
            &rates,
            Rank::Dps,
        );

        assert_eq!(
            lines[0],
            "Uniques for Amulet, ranked by DPS %, priced by poe.ninja in Test:\n"
        );
        assert!(lines[1].starts_with("   2.0 "), "{}", lines[1]);
        assert!(lines[1].ends_with("Choir (Solar Amulet)"), "{}", lines[1]);
        assert_eq!(
            lines[2],
            "\n2 more would break something the build depends on:"
        );
        assert!(lines[3].starts_with("-30.5 + 42 Spirit "), "{}", lines[3]);
        assert!(
            lines[3].ends_with(
                "Beacon of Azis (Solar Amulet, Unleash needs 147 Intelligence, the build would have 121, covers 84% of the Spirit shortfall (-20 to -3 unreserved))"
            ),
            "{}",
            lines[3]
        );
        assert!(
            lines[4]
                .ends_with("Heavy (Solar Amulet, would need higher attributes than the build has)"),
            "{}",
            lines[4]
        );
        assert_eq!(lines.len(), 5);

        // Nothing that improves the build: said, and the others still listed.
        let lines = uniques_for_lines(
            "Amulet",
            "Test",
            &[unique("Heavy", 9.0, &[], false)],
            &rates,
            Rank::Dps,
        );
        assert_eq!(lines[1], "No unique improves the build within the budget.");
        assert_eq!(
            lines[2],
            "\n1 more would break something the build depends on:"
        );
    }

    #[test]
    fn says_when_the_upgraded_item_cannot_be_changed() {
        let upgrades = |locked: Option<&str>| SlotUpgrades {
            slot: "Amulet".into(),
            item: "Vortex Braid".into(),
            item_level: 81,
            corrupted: locked == Some("corrupted"),
            locked: locked.map(String::from),
            free_prefixes: 1,
            free_suffixes: 0,
            upgrades: Vec::new(),
        };

        assert_eq!(
            locked_line(&upgrades(Some("sanctified"))).unwrap(),
            "The Amulet is sanctified: its mods can't be changed; these show what a new base could have."
        );
        assert_eq!(
            locked_line(&upgrades(Some("corrupted"))).unwrap(),
            "The Amulet is corrupted: its mods can't be changed; these show what a new base could have."
        );
        assert!(locked_line(&upgrades(None)).is_none());
    }

    #[test]
    fn notes_the_config_conditions_a_candidate_depends_on() {
        let impact = Impact {
            points: 1,
            dps_percent: 5.0,
            ehp_percent: 1.0,
            max_hit_percent: Some(-4.0),
            max_hits: Vec::new(),
            life: 0.0,
            energy_shield: 0.0,
            ward: None,
            hits: None,
            problems: Vec::new(),
            thresholds: Vec::new(),
            conditions: vec![
                "counts only while the enemy is Ignited; the config assumes it is".into(),
            ],
        };

        // Rankings stay as PoB calculates; the row says what they assume.
        assert_eq!(score(&impact, Rank::Dps), 5.0);
        assert_eq!(
            impact_notes(&impact),
            [
                "EHP +1.0% but the lowest max hit -4.0%: ranked by the max hit",
                "counts only while the enemy is Ignited; the config assumes it is"
            ]
        );
    }

    #[test]
    fn names_the_ranking_briefly() {
        assert_eq!(
            rank_name(Rank::Balanced),
            "DPS % + defence % (defence: EHP, or the lowest max hit where noted)"
        );
        assert_eq!(rank_name(Rank::Dps), "DPS %");
        assert_eq!(
            rank_name(Rank::Ehp),
            "defence % (EHP, or the lowest max hit where noted)"
        );
    }

    #[test]
    fn shows_threshold_credit_apart_from_the_score() {
        let threshold = |keep: &str, progress, fixed| ThresholdMove {
            keep: keep.into(),
            before: 0.0,
            after: 0.0,
            progress,
            fixed,
            without: None,
        };
        let impact = |thresholds, points| Impact {
            points,
            dps_percent: 0.0,
            ehp_percent: -0.002,
            max_hit_percent: Some(-13.3),
            max_hits: Vec::new(),
            life: 0.0,
            energy_shield: 0.0,
            ward: None,
            hits: None,
            conditions: Vec::new(),
            problems: Vec::new(),
            thresholds,
        };

        let covered = impact(vec![threshold("SpiritUnreserved>=0", 1.0, true)], 1);
        assert_eq!(score_credit(&covered), 100.0);
        assert_eq!(
            score_text(score(&covered, Rank::Balanced), &covered),
            "-13.3 + 100 Spirit"
        );

        let both = impact(
            vec![
                threshold("SpiritUnreserved>=0", 0.25, false),
                threshold("CritChance>=100", 1.0, true),
            ],
            1,
        );
        assert_eq!(
            score_text(score(&both, Rank::Balanced), &both),
            "-13.3 + 12.5 Spirit + 100 CritChance>=100"
        );

        // Per passive point, as the score is.
        let tree = impact(vec![threshold("CritChance>=100", 1.0, true)], 2);
        assert_eq!(
            score_text(score(&tree, Rank::Dps), &tree),
            "0.0 + 50 CritChance>=100"
        );

        let plain = impact(Vec::new(), 1);
        assert_eq!(score_credit(&plain), 0.0);
        assert_eq!(score_text(score(&plain, Rank::Balanced), &plain), "-13.3");
    }

    #[test]
    fn marks_listings_ranked_without_their_charm_mods() {
        let charm = ListingCharm {
            lines: vec!["20% increased Damage while you have an active Charm".into()],
            impact: Impact {
                points: 1,
                dps_percent: 10.84,
                ehp_percent: 0.0,
                max_hit_percent: None,
                max_hits: Vec::new(),
                life: 0.0,
                energy_shield: 0.0,
                ward: None,
                hits: None,
                conditions: Vec::new(),
                problems: Vec::new(),
                thresholds: Vec::new(),
            },
        };
        assert_eq!(
            charm_listing_note(&charm),
            "active-Charm mods not ranked; with them DPS +10.8%, EHP +0.0%"
        );
    }

    #[test]
    fn counts_each_rejected_listing_once() {
        let listing = |meets_requirements, problems: &[&str]| PricedListing {
            listing: poe2::pob::model::Listing {
                id: String::new(),
                name: String::new(),
                amount: None,
                currency: None,
                seller: None,
                whisper: None,
                item_text: String::new(),
                meets_requirements,
                impact: Impact {
                    points: 1,
                    dps_percent: 1.0,
                    ehp_percent: 0.0,
                    max_hit_percent: None,
                    max_hits: Vec::new(),
                    life: 0.0,
                    energy_shield: 0.0,
                    ward: None,
                    hits: None,
                    conditions: Vec::new(),
                    problems: problems.iter().map(|p| p.to_string()).collect(),
                    thresholds: Vec::new(),
                },
                charm: None,
            },
            divines: Some(1.0),
            score: 1.0,
            best_value: false,
            url: None,
        };
        // Unwearable listings also break their own requirements.
        let coat = "Pine Coat needs 121 Dexterity, the build would have 49";
        let fire = "Fire resistance falls below its cap: 70%, 5% short";
        let listings = [
            listing(false, &[coat]),
            listing(false, &[coat, fire]),
            listing(true, &[fire]),
            listing(true, &[]),
        ];
        let lines = rejected(&listings, &[], "Body Armour");
        assert_eq!(
            lines[..3],
            [
                "\n2 more would need higher attributes than the build has.",
                "1 more would break something the build depends on:",
                "  Fire resistance falls below its cap (1)",
            ]
        );
    }

    #[test]
    fn hints_the_requirement_that_keeps_what_broke() {
        let listing = |problems: &[&str]| PricedListing {
            listing: poe2::pob::model::Listing {
                id: String::new(),
                name: String::new(),
                amount: None,
                currency: None,
                seller: None,
                whisper: None,
                item_text: String::new(),
                meets_requirements: true,
                impact: Impact {
                    points: 1,
                    dps_percent: 1.0,
                    ehp_percent: 0.0,
                    max_hit_percent: None,
                    max_hits: Vec::new(),
                    life: 0.0,
                    energy_shield: 0.0,
                    ward: None,
                    hits: None,
                    conditions: Vec::new(),
                    problems: problems.iter().map(|p| p.to_string()).collect(),
                    thresholds: Vec::new(),
                },
                charm: None,
            },
            divines: Some(1.0),
            score: 1.0,
            best_value: false,
            url: None,
        };
        let need = |stat: &str, value, reason: &str, problem: &str, filter| SlotNeed {
            stat: stat.into(),
            value,
            reason: reason.into(),
            problem: problem.into(),
            filter,
            defence: false,
        };
        let needs = [
            need(
                "intelligence",
                17.0,
                "Unleash needs 147 Intelligence, the build has 130 without it",
                "Intelligence, the build would have",
                false,
            ),
            need(
                "fire resistance",
                12.0,
                "Fire resistance is capped, 12% short without it",
                "Fire resistance falls below its cap",
                false,
            ),
            need(
                "spirit",
                20.0,
                "the skills reserve 120 Spirit, the build has 100 without it",
                "Spirit than the build has",
                true,
            ),
        ];

        // Only what broke is hinted: here Unleash's Intelligence and Spirit.
        let listings = [
            listing(&["Unleash needs 147 Intelligence, the build would have 130"]),
            listing(&["reserves 20 more Spirit than the build has"]),
        ];
        let lines = rejected(&listings, &needs, "Weapon 2");
        assert_eq!(
            lines.last().unwrap(),
            "Keep what the Weapon 2 gives: --require \"intelligence=17\" (Unleash needs 147 Intelligence, the build has 130 without it); --filter spirit=20 (the skills reserve 120 Spirit, the build has 100 without it)."
        );

        // Problems that no need explains get no hint.
        let listings = [listing(&["crit chance falls below 100%: 92%"])];
        let lines = rejected(&listings, &needs, "Weapon 2");
        assert!(!lines.last().unwrap().starts_with("Keep what"));
    }

    #[test]
    fn separates_the_header_from_its_warnings() {
        let info = |spirit_shortfall| BuildInfo {
            class: "Monk".into(),
            ascendancy: Some("Martial Artist".into()),
            level: 79,
            main_skill: Some("Falling Thunder".into()),
            main_skill_problem: None,
            unset_config: None,
            spirit_shortfall,
            enemy: Some(Enemy {
                label: "Guardian/Pinnacle Boss".into(),
                boss: true,
                default: true,
            }),
            charm_uptime: None,
        };
        let shortfall = SpiritShortfall {
            spirit: 100.0,
            reserved: 120.0,
            short: 20.0,
            skills: Vec::new(),
        };
        let lines = header_lines(&info(Some(shortfall)), None);
        assert_eq!(lines.len(), 5);
        assert!(lines[2].starts_with("Enemy: "));
        assert_eq!(lines[3], "");
        assert!(lines[4].starts_with("Warning: the skills reserve 120 Spirit"));

        // Nothing to warn of: no blank line of its own.
        assert_eq!(header_lines(&info(None), None).len(), 3);
    }

    #[test]
    fn leaves_out_pobs_spirit_warning_under_the_shortfall_line() {
        let info = |spirit_shortfall| BuildInfo {
            class: "Monk".into(),
            ascendancy: None,
            level: 79,
            main_skill: None,
            main_skill_problem: None,
            unset_config: None,
            spirit_shortfall,
            enemy: None,
            charm_uptime: None,
        };
        let shortfall = SpiritShortfall {
            spirit: 100.0,
            reserved: 151.0,
            short: 51.0,
            skills: Vec::new(),
        };
        let warnings = vec![
            "Your unreserved Spirit is negative".to_string(),
            "Fire resistance is 60%, 15% below its cap".to_string(),
        ];
        assert_eq!(
            pob_warnings(&warnings, &info(Some(shortfall))),
            [&warnings[1]]
        );
        assert_eq!(pob_warnings(&warnings, &info(None)).len(), 2);
    }

    #[test]
    fn rejects_a_big_max_hit_loss_with_the_defence_that_keeps_it() {
        let listing = |max_hit: f64| PricedListing {
            listing: poe2::pob::model::Listing {
                id: String::new(),
                name: String::new(),
                amount: None,
                currency: None,
                seller: None,
                whisper: None,
                item_text: String::new(),
                meets_requirements: true,
                impact: Impact {
                    points: 1,
                    dps_percent: 1.0,
                    ehp_percent: 4.5,
                    max_hit_percent: Some(max_hit),
                    max_hits: Vec::new(),
                    life: 0.0,
                    energy_shield: -2659.0,
                    ward: None,
                    hits: None,
                    conditions: Vec::new(),
                    problems: vec![format!(
                        "lowest max hit falls by more than 20%: {max_hit:.1}%"
                    )],
                    thresholds: Vec::new(),
                },
                charm: None,
            },
            divines: Some(1.0),
            score: 1.0,
            best_value: false,
            url: None,
        };
        let needs = [SlotNeed {
            stat: "es".into(),
            value: 168.0,
            reason: "half its 337 energy shield, which give 76% of the build's".into(),
            problem: "lowest max hit falls by more than".into(),
            filter: true,
            defence: true,
        }];

        // Different losses count as one problem.
        let lines = rejected(&[listing(-34.0), listing(-31.9)], &needs, "Body Armour");
        assert_eq!(
            lines,
            [
                "2 more would break something the build depends on:",
                "  lowest max hit falls by more than 20% (2)",
                "Keep what the Body Armour gives: --filter es=168 (half its 337 energy shield, which give 76% of the build's).",
            ]
        );
    }

    /// An impact ranked by the lowest max hit, as with whole hits, with each
    /// type's max hit before and after.
    fn max_hits_impact(max_hit_percent: f64, max_hits: &[(&str, f64, f64)]) -> Impact {
        use poe2::pob::model::{HitsChange, MaxHitChange};

        Impact {
            points: 1,
            dps_percent: 0.0,
            ehp_percent: 3.8,
            max_hit_percent: Some(max_hit_percent),
            max_hits: max_hits
                .iter()
                .map(|&(kind, before, after)| MaxHitChange {
                    kind: kind.into(),
                    before,
                    after,
                })
                .collect(),
            life: 0.0,
            energy_shield: 0.0,
            ward: None,
            hits: Some(HitsChange {
                before: 26.0,
                after: 27.0,
            }),
            conditions: Vec::new(),
            problems: Vec::new(),
            thresholds: Vec::new(),
        }
    }

    #[test]
    fn orders_tied_scores_by_the_average_max_hit() {
        // Chaos is lowest at 7,224, physical next at 7,430. Chaos resistance
        // lifts chaos past physical, and both rows score the physical cap.
        let big = max_hits_impact(
            2.85,
            &[("Physical", 7430.0, 7430.0), ("Chaos", 7224.0, 11140.0)],
        );
        let small = max_hits_impact(
            2.85,
            &[("Physical", 7430.0, 7430.0), ("Chaos", 7224.0, 7500.0)],
        );
        assert!(average_max_hit(&big).unwrap() > average_max_hit(&small).unwrap());

        let mut rows = vec![("small", 2.9, &small), ("big", 2.86, &big)];
        rank_by_score(&mut rows, |r| r.1, |r| r.2);
        let names: Vec<&str> = rows.iter().map(|r| r.0).collect();
        assert_eq!(names, ["big", "small"]);

        // Scores further apart than a tie keep their order, whatever the
        // average; scores stay as they were.
        let mut rows = vec![("big", 2.8, &big), ("small", 2.9, &small)];
        rank_by_score(&mut rows, |r| r.1, |r| r.2);
        let order: Vec<(&str, f64)> = rows.iter().map(|r| (r.0, r.1)).collect();
        assert_eq!(order, [("small", 2.9), ("big", 2.8)]);

        // Without max hits, ties keep their order.
        let none = Impact {
            max_hits: Vec::new(),
            ..max_hits_impact(2.85, &[])
        };
        assert_eq!(average_max_hit(&none), None);
        let mut rows = vec![
            ("first", 1.0, &none),
            ("second", 1.0, &none),
            ("big", 1.0, &big),
        ];
        rank_by_score(&mut rows, |r| r.1, |r| r.2);
        let names: Vec<&str> = rows.iter().map(|r| r.0).collect();
        assert_eq!(names, ["big", "first", "second"]);
    }

    #[test]
    fn orders_scores_that_show_the_same_by_the_average_max_hit() {
        // The live Amulet upgrades: the global defences mod moves every type
        // a little, chaos resistance and the resistance pairs lift chaos past
        // physical. All read 2.9, further apart than the old window.
        let global = max_hits_impact(
            2.94,
            &[
                ("Physical", 7430.0, 7749.0),
                ("Fire", 9000.0, 9378.0),
                ("Chaos", 7224.0, 7434.0),
            ],
        );
        let chaos = max_hits_impact(
            2.86,
            &[
                ("Physical", 7430.0, 7430.0),
                ("Fire", 9000.0, 9000.0),
                ("Chaos", 7224.0, 11140.0),
            ],
        );
        let pair = max_hits_impact(
            2.86,
            &[
                ("Physical", 7430.0, 7430.0),
                ("Fire", 9000.0, 9000.0),
                ("Chaos", 7224.0, 9059.0),
            ],
        );
        let mut rows = vec![
            ("global", 2.94, &global),
            ("pair", 2.86, &pair),
            ("chaos", 2.86, &chaos),
        ];
        rank_by_score(&mut rows, |r| r.1, |r| r.2);
        let names: Vec<&str> = rows.iter().map(|r| r.0).collect();
        assert_eq!(names, ["chaos", "pair", "global"]);

        // Rows that read differently keep the score order, so the scores
        // shown never go up down a list.
        let mut rows = vec![("chaos", 2.86, &chaos), ("global", 2.96, &global)];
        rank_by_score(&mut rows, |r| r.1, |r| r.2);
        let names: Vec<&str> = rows.iter().map(|r| r.0).collect();
        assert_eq!(names, ["global", "chaos"]);

        // A score just below zero ties one just above: both read 0.0.
        let mut rows = vec![("global", 0.04, &global), ("chaos", -0.04, &chaos)];
        break_ties(&mut rows, |r| r.1, |r| r.2);
        let names: Vec<&str> = rows.iter().map(|r| r.0).collect();
        assert_eq!(names, ["chaos", "global"]);
    }

    #[test]
    fn notes_when_the_lowest_max_hit_type_changes() {
        // Chaos lifted past physical: the lowest is physical now.
        let passed = max_hits_impact(
            2.9,
            &[("Physical", 7430.0, 7430.0), ("Chaos", 7224.0, 11140.0)],
        );
        assert_eq!(
            lowest_type_note(&passed).unwrap(),
            "chaos max hit +54.2%; the lowest is now physical (+2.9%)"
        );
        assert!(
            impact_notes(&passed)
                .contains(&"chaos max hit +54.2%; the lowest is now physical (+2.9%)".into())
        );

        // Another type moving much more than the lowest.
        let fire = max_hits_impact(
            1.0,
            &[
                ("Physical", 7430.0, 7430.0),
                ("Fire", 9000.0, 11700.0),
                ("Chaos", 7224.0, 7296.0),
            ],
        );
        assert_eq!(
            lowest_type_note(&fire).unwrap(),
            "fire max hit +30.0%; the lowest is still chaos (+1.0%)"
        );

        // Every type moving alike, or no per-type max hits: no note.
        let alike = max_hits_impact(
            5.0,
            &[("Physical", 7430.0, 7800.0), ("Chaos", 7224.0, 7585.0)],
        );
        assert_eq!(lowest_type_note(&alike), None);
        assert_eq!(lowest_type_note(&max_hits_impact(5.0, &[])), None);

        // Rankings that count EHP leave it out of the row's notes.
        let by_ehp = Impact {
            hits: None,
            ..max_hits_impact(
                2.9,
                &[("Physical", 7430.0, 7430.0), ("Chaos", 7224.0, 11140.0)],
            )
        };
        assert!(impact_notes(&by_ehp).is_empty());
    }

    #[test]
    fn names_another_type_only_when_it_moves_much_further_the_better_way() {
        // Plague Curtain: chaos falls 8.7%, physical is now lowest at -10.1%
        // of the old lowest. Chaos moved about as the lowest did.
        let plague = max_hits_impact(
            -10.1,
            &[("Physical", 7430.0, 6494.0), ("Chaos", 7224.0, 6596.0)],
        );
        assert_eq!(lowest_type_note(&plague), None);
        assert!(
            row_notes(&plague)
                .iter()
                .all(|n| !n.contains("the lowest is"))
        );

        // Chaos falls little while the lowest falls far: named.
        let held = max_hits_impact(
            -15.0,
            &[("Physical", 7430.0, 6140.0), ("Chaos", 7224.0, 7080.0)],
        );
        assert_eq!(
            lowest_type_note(&held).unwrap(),
            "chaos max hit -2.0%; the lowest is now physical (-15.0%)"
        );

        // Another type falling much further than the lowest: not named.
        let fire = max_hits_impact(
            1.0,
            &[
                ("Physical", 7430.0, 7430.0),
                ("Fire", 9000.0, 7200.0),
                ("Chaos", 7224.0, 7296.0),
            ],
        );
        assert_eq!(lowest_type_note(&fire), None);
    }

    #[test]
    fn gives_the_lowest_max_hit_once_in_a_row() {
        use poe2::pob::model::WardChange;

        // The boots: Runic Ward falls, chaos rises, physical is now lowest.
        let boots = Impact {
            ehp_percent: -34.6,
            ward: Some(WardChange {
                before: 117.0,
                after: 67.0,
            }),
            hits: None,
            ..max_hits_impact(
                3.0,
                &[("Physical", 7430.0, 7430.0), ("Chaos", 7214.0, 9313.0)],
            )
        };
        assert_eq!(
            row_notes(&boots).join("; "),
            "Runic Ward 117 to 67: ranked by the lowest max hit (+3.0%) rather than EHP (-34.6%); \
             chaos max hit +29.1%; the lowest is now physical"
        );
        // Standing alone, each note stays complete.
        assert_eq!(
            impact_notes(&boots)[1],
            "chaos max hit +29.1%; the lowest is now physical (+3.0%)"
        );
    }

    #[test]
    fn whatif_says_how_the_lowest_type_moved() {
        let step = "PoB's EHP moves in whole hits here (26 hits, steps of 3.8%)";
        let chaos = max_hits_impact(
            2.9,
            &[("Physical", 7430.0, 7430.0), ("Chaos", 7224.0, 11140.0)],
        );
        assert_eq!(
            whatif_notes(&chaos),
            [
                format!("{step}: searches rank by the lowest max hit (+2.9%)"),
                "chaos max hit +54.2%; the lowest is now physical (+2.9%)".into(),
            ]
        );

        // Counted by EHP, whatif notes neither.
        let by_ehp = Impact {
            hits: None,
            ..max_hits_impact(
                2.9,
                &[("Physical", 7430.0, 7430.0), ("Chaos", 7224.0, 11140.0)],
            )
        };
        assert!(whatif_notes(&by_ehp).is_empty());
    }

    #[test]
    fn notes_whole_hits_only_with_a_defence_change_and_once_per_list() {
        use poe2::pob::model::UniqueCandidate;

        let step = "PoB's EHP moves in whole hits here (26 hits, steps of 3.8%)";
        // Pure DPS: neither EHP nor any max hit moves.
        let dps = || Impact {
            dps_percent: 4.0,
            ehp_percent: 0.0,
            ..max_hits_impact(
                0.0,
                &[("Physical", 7430.0, 7430.0), ("Chaos", 7224.0, 7224.0)],
            )
        };
        assert_eq!(defence_note(&dps()), None);
        assert_eq!(ward_note(&dps()), None);
        assert!(impact_notes(&dps()).is_empty());
        assert!(row_notes(&dps()).is_empty());
        assert_eq!(whole_hits_line([&dps()]), None);

        // A defence change: the full note alone, and in a list the header
        // says it once while the row keeps its own max hit change.
        let armour = || {
            max_hits_impact(
                1.5,
                &[("Physical", 7430.0, 7600.0), ("Chaos", 7224.0, 7332.0)],
            )
        };
        assert_eq!(
            impact_notes(&armour()),
            [format!("{step}: ranked by the lowest max hit (+1.5%)")]
        );
        assert_eq!(row_notes(&armour()), ["lowest max hit +1.5%"]);
        assert_eq!(
            whole_hits_line([&dps(), &armour()]).unwrap(),
            format!("defence: the lowest max hit, as {step}")
        );

        // How the lowest type moved says the lowest max hit's change too.
        let chaos = max_hits_impact(
            2.9,
            &[("Physical", 7430.0, 7430.0), ("Chaos", 7224.0, 11140.0)],
        );
        assert_eq!(
            row_notes(&chaos),
            ["chaos max hit +54.2%; the lowest is now physical (+2.9%)"]
        );

        let unique = |name: &str, impact: Impact| PricedUnique {
            score: 1.0,
            score_base: 1.0,
            score_credit: 0.0,
            upgrade: true,
            divines: None,
            listings: None,
            equippable: true,
            candidate: UniqueCandidate {
                name: name.into(),
                base: "Solar Amulet".into(),
                level_required: 1,
                meets_requirements: true,
                impact,
            },
        };
        let rates = Rates {
            league: "Test".into(),
            currencies: Vec::new(),
        };
        let lines = uniques_for_lines(
            "Amulet",
            "Test",
            &[unique("Choir", dps()), unique("Plate", armour())],
            &rates,
            Rank::Balanced,
        );
        assert_eq!(
            lines[0],
            format!(
                "Uniques for Amulet, ranked by {}, priced by poe.ninja in Test:\nDefence: the lowest max hit, as {step}.\n",
                rank_name(Rank::Balanced)
            )
        );
        assert!(lines[1].ends_with("Choir (Solar Amulet)"), "{}", lines[1]);
        assert!(
            lines[2].ends_with("Plate (Solar Amulet, lowest max hit +1.5%)"),
            "{}",
            lines[2]
        );
        assert_eq!(lines.concat().matches("whole hits").count(), 1);

        // Only pure DPS rows: no header note.
        let lines = uniques_for_lines(
            "Amulet",
            "Test",
            &[unique("Choir", dps())],
            &rates,
            Rank::Dps,
        );
        assert!(!lines.concat().contains("whole hits"));
    }
}
