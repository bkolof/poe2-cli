//! `poe2 map`: what a waystone's mods do to a build, to run it or re-roll it.

use poe2::pob::model::{Impact, MapMods};

use crate::report::{still_counted, thousands};

/// A mod is dangerous when it breaks something the build depends on, or
/// costs this many percent of DPS, EHP or the lowest max hit.
const DANGER: f64 = 10.0;

/// The mod lines of a waystone's text, as copied in game or as a listing's
/// `itemText`: everything but the name, the properties and the notes.
pub fn mod_lines(text: &str) -> Vec<String> {
    let mut lines = Vec::new();
    // After "Rarity:", the name lines: a rare's name and base, or one line.
    let mut naming = 0;

    for line in text.lines().map(str::trim) {
        if let Some(rarity) = line.strip_prefix("Rarity:") {
            let rarity = rarity.trim().to_lowercase();
            naming = if rarity == "rare" || rarity == "unique" {
                2
            } else {
                1
            };
            continue;
        }

        if naming > 0 {
            naming -= 1;
            continue;
        }

        // Tags PoB writes before a line, and the kind the game writes after it.
        let line = match line.strip_prefix('{').and_then(|l| l.rsplit_once('}')) {
            Some((_, rest)) => rest.trim(),
            None => line,
        };
        let line = match line.rsplit_once(" (") {
            Some((mod_line, kind)) if kind.ends_with(')') && !kind.contains(' ') => mod_line,
            _ => line,
        };

        if !is_mod_line(line) {
            continue;
        }

        lines.push(line.to_string());
    }

    lines
}

/// Mod lines have no `Key: value` form and no closing full stop, which the
/// properties and the item's description have.
fn is_mod_line(line: &str) -> bool {
    let property = line.split_once(": ").is_some_and(|(key, _)| {
        key.chars()
            .all(|c| c.is_ascii_alphabetic() || c == ' ' || c == '\'')
    });
    let marker = matches!(
        line,
        "Corrupted" | "Twice Corrupted" | "Unidentified" | "Mirrored" | "Sanctified"
    );
    !line.is_empty() && !line.starts_with("---") && !line.ends_with('.') && !property && !marker
}

fn dangerous(impact: &Impact) -> bool {
    !impact.problems.is_empty()
        || impact.dps_percent <= -DANGER
        || impact.ehp_percent <= -DANGER
        || impact.max_hit_percent.is_some_and(|p| p <= -DANGER)
}

/// Mark the dangerous mods, and return their trade stats for `--exclude`.
pub fn judge(found: &mut MapMods) -> Vec<String> {
    let mut exclude = Vec::new();

    for m in &mut found.mods {
        m.dangerous = m.impact.as_ref().is_some_and(dangerous);

        if m.dangerous
            && let Some(stat) = &m.trade_stat
            && !exclude.contains(stat)
        {
            exclude.push(stat.clone());
        }
    }

    exclude
}

fn columns(impact: &Impact) -> String {
    let max_hit = impact
        .max_hit_percent
        .map_or("-".into(), |p| format!("{p:.1}%"));
    format!(
        "{:>7.1}% DPS {:>7.1}% EHP {max_hit:>7} max hit",
        impact.dps_percent, impact.ehp_percent
    )
}

fn problems(impact: &Impact, indent: &str) {
    for problem in &impact.problems {
        let counted = if still_counted(problem) {
            "; PoB still counts it, the game would not."
        } else {
            ""
        };
        println!("{indent}Warning: {problem}{counted}");
    }
}

pub fn print(found: &MapMods, exclude: &[String]) {
    println!("Each mod on its own (max hit: the biggest change of any damage type's):\n");

    for m in &found.mods {
        let Some(impact) = &m.impact else {
            continue;
        };
        let mark = if m.dangerous { "  [dangerous]" } else { "" };
        println!("{}  {}{mark}", columns(impact), m.line);
        let source = m.source.as_deref().unwrap_or_default();
        println!("{:>40}{source}: {}", "", m.reads.join(", "));
        problems(impact, &format!("{:>40}", ""));

        for note in &m.notes {
            println!("{:>40}Note: {note}; PoB's numbers leave this out.", "");
        }
    }

    let unmodelled: Vec<&str> = found
        .mods
        .iter()
        .filter(|m| m.impact.is_none())
        .map(|m| m.line.as_str())
        .collect();

    if !unmodelled.is_empty() {
        println!("\nNot modelled by PoB (judge these yourself):");

        for line in unmodelled {
            println!("  {line}");
        }
    }

    println!("\nAll together:\n\n{}", columns(&found.together));
    problems(&found.together, "  ");

    for change in &found.changes {
        let percent = change
            .percent
            .map(|p| format!(" ({p:+.1}%)"))
            .unwrap_or_default();
        println!(
            "  {:>12} {:<32}{} -> {}{percent}",
            change.diff, change.label, change.before, change.after
        );
    }

    if exclude.is_empty() {
        println!(
            "\nNo mod costs the build {}% or more, or breaks what it depends on.",
            thousands(DANGER)
        );
    } else {
        let options: Vec<String> = exclude.iter().map(|s| format!("--exclude {s}")).collect();
        println!(
            "\nDangerous for this build (a problem, or {}% or more lost); for waystone searches:\n  {}",
            thousands(DANGER),
            options.join(" ")
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_mod_lines_of_a_waystone() {
        // As copied in game, with the properties, the description and markers.
        let game = "Item Class: Waystones
Rarity: Rare
Forsaken Stone
Waystone (Tier 15)
--------
Waystone Tier: 15
Revives Available: 1
Item Rarity: +15%
--------
Item Level: 81
--------
Area has patches of Ignited Ground
Players are periodically Cursed with Enfeeble
-7% maximum Player Resistances
--------
Can be used in a Map Device, allowing you to enter a Map. Waystones can only be used once.
--------
Corrupted";
        assert_eq!(
            mod_lines(game),
            [
                "Area has patches of Ignited Ground",
                "Players are periodically Cursed with Enfeeble",
                "-7% maximum Player Resistances"
            ]
        );

        // A listing's itemText, PoB's format, with a tag.
        let listing = include_str!("../tests/fixtures/waystone-crit.txt");
        let lines = mod_lines(listing);
        assert_eq!(lines.len(), 6);
        assert_eq!(lines[0], "Area has patches of Ignited Ground");

        // A magic waystone names its base on one line.
        assert_eq!(
            mod_lines(
                "Rarity: Magic\nSavage Waystone (Tier 15)\n{explicit}21% increased Monster Damage (explicit)"
            ),
            ["21% increased Monster Damage"]
        );
    }
}
