//! `poe2 diff`: two builds, or a build and a guide, compared through PoB's
//! descriptions of both.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use anyhow::{Result, bail};
use poe2::diff::{Diff, ItemChange, ItemName};
use poe2::mobalytics::Guide;
use poe2::pob::model::{DescribedPassive, Valued};
use poe2::pob::{self, Pob};
use poe2::source::Source;
use serde::Serialize;

use crate::{Calc, print_json, report};

/// What the build is compared with.
#[derive(Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
enum Compared {
    #[serde(rename_all = "camelCase")]
    Build { argument: String },
    #[serde(rename_all = "camelCase")]
    Guide {
        title: String,
        variant: String,
        variant_id: String,
        /// The guide's one PoB code, shared by all its variants.
        pob_code: Option<String>,
    },
}

pub fn run(
    build: &str,
    other: &str,
    variant: Option<&str>,
    value: bool,
    json: bool,
    calc: &Calc,
) -> Result<()> {
    // Local files are read before PoB starts, which changes the working directory.
    let guide = if Path::new(other).is_file() {
        Guide::recognise(&fs::read_to_string(other)?).transpose()?
    } else {
        None
    };

    if variant.is_some() && guide.is_none() {
        bail!("--variant chooses a variant of a saved Mobalytics guide, the second BUILD");
    }

    let other_source = Source::read(other)?;
    let source = Source::read(build)?;
    let pob = Pob::start(&pob::ensure_installed()?)?;
    let loaded = source.fetch(&pob)?;

    // The build the diff goes from is loaded last, to value the other
    // build's pieces in it.
    let (from, to, compared) = if let Some(guide) = &guide {
        let chosen = guide.variant(variant)?;
        pob.load(&loaded.xml)?;
        let to = pob.describe_guide(&chosen.build)?;
        let compared = Compared::Guide {
            title: guide.title.clone(),
            variant: chosen.title.clone(),
            variant_id: chosen.id.clone(),
            pob_code: guide.pob_code.clone(),
        };
        (pob.describe()?, to, compared)
    } else {
        let other_build = other_source.fetch(&pob)?;
        pob.load(&other_build.xml)?;
        let to = pob.describe()?;
        pob.load(&loaded.xml)?;
        let compared = Compared::Build {
            argument: other.to_string(),
        };
        (pob.describe()?, to, compared)
    };

    calc.apply(&pob)?;
    let info = pob.info()?;
    let diff = Diff::new(&from, &to);
    let values = if value {
        pob.value_changes(&diff.value_request())?
    } else {
        Vec::new()
    };

    if json {
        return print_json(
            &serde_json::json!({ "compared": compared, "diff": diff, "values": values }),
        );
    }

    report::header(&info);
    print(&diff, &compared, value.then_some(values.as_slice()));
    Ok(())
}

fn print(diff: &Diff, compared: &Compared, values: Option<&[Valued]>) {
    match compared {
        Compared::Build { argument } => {
            println!(
                "Compared with {argument}: + is what it has and this build lacks, - the reverse."
            );
        }
        Compared::Guide {
            title,
            variant,
            pob_code,
            ..
        } => {
            println!("Compared with the guide \"{title}\", variant \"{variant}\":");
            println!("+ is what the guide has and this build lacks, - the reverse.");

            if let Some(code) = pob_code {
                println!(
                    "The guide's PoB build, one for all its variants: {code} (a second BUILD for diff)"
                );
            }
        }
    }

    println!();

    if diff.is_empty() {
        println!("No differences.");
    }

    let values: BTreeMap<(&str, &str), &Valued> = values
        .unwrap_or_default()
        .iter()
        .map(|v| ((v.kind.as_str(), v.key.as_str()), v))
        .collect();
    let value_of = |kind: &str, key: &str| {
        values
            .get(&(kind, key))
            .map(|v| value_text(v))
            .unwrap_or_default()
    };

    if let Some(class) = &diff.class {
        println!("Class: {} -> {}", class.from, class.to);
    }

    if let Some(level) = &diff.level {
        println!("Level: {} -> {}", level.from, level.to);
    }

    print_passives(diff, &value_of);
    print_skills(diff, &value_of);

    // A guide leaves out the slots it has no advice for.
    let guide = matches!(compared, Compared::Guide { .. });
    let (unnamed, items): (Vec<&ItemChange>, Vec<&ItemChange>) = diff
        .items
        .iter()
        .partition(|change| guide && change.to.is_none());

    if !items.is_empty() {
        println!("\nGear:");

        for change in items {
            print_item(change, &value_of("item", &change.slot));
        }
    }

    if !unnamed.is_empty() {
        let slots: Vec<&str> = unnamed.iter().map(|c| c.slot.as_str()).collect();
        println!("  The guide names no item for {}", slots.join(", "));
    }

    if !diff.unresolved.is_empty() {
        println!(
            "\nNot in PoB's data, so not compared: {}",
            diff.unresolved.join(", ")
        );
    }

    if !values.is_empty() {
        println!(
            "\nValues are PoB's, each piece added on its own to this build (DPS of its main \
             skill; passives with their paths). Not valued: small passives and jewel sockets one by one \
             (they count in \"all + passives\"), weapon-set passives, new skills and gem levels."
        );
    }
}

fn value_text(value: &Valued) -> String {
    match (&value.impact, &value.reason) {
        (Some(impact), _) => {
            let points = if value.kind.starts_with("passive") {
                format!(", {}", report::plural(impact.points, "point"))
            } else {
                String::new()
            };
            let problems = if impact.problems.is_empty() {
                String::new()
            } else {
                format!("; but {}", impact.problems.join("; "))
            };
            format!(
                "\n      {}{points}{problems}",
                report::impact_columns(impact)
            )
        }
        (None, Some(reason)) => format!("  (not valued: {reason})"),
        (None, None) => String::new(),
    }
}

fn print_passives(diff: &Diff, value_of: &dyn Fn(&str, &str) -> String) {
    let groups = [
        (None, "Passives"),
        (Some(1), "Weapon set 1 passives"),
        (Some(2), "Weapon set 2 passives"),
        (Some(3), "Weapon set 3 passives"),
    ];

    for (weapon_set, title) in groups {
        let pick = |list: &[DescribedPassive]| -> Vec<DescribedPassive> {
            list.iter()
                .filter(|p| p.weapon_set == weapon_set)
                .cloned()
                .collect()
        };
        let (added, removed) = (pick(&diff.passives.added), pick(&diff.passives.removed));

        if added.is_empty() && removed.is_empty() {
            continue;
        }

        println!("\n{title}: {} +, {} -", added.len(), removed.len());

        for (sign, list) in [("+", &added), ("-", &removed)] {
            for passive in list.iter().filter(|p| p.kind != "small") {
                let value = if sign == "+" && weapon_set.is_none() {
                    value_of("passive", &passive.id.to_string())
                } else {
                    String::new()
                };
                println!(
                    "  {sign} {} ({}, id {}){value}",
                    passive.name, passive.kind, passive.id
                );
            }

            let small = count_names(list.iter().filter(|p| p.kind == "small"));

            if !small.is_empty() {
                println!("  {sign} small: {small}");
            }
        }

        let all = value_of("passives", "all");

        if weapon_set.is_none() && !all.is_empty() {
            println!("  All + passives at once:{all}");
        }
    }
}

/// Names with how often each occurs, as "Strength x2, Life".
fn count_names<'a>(passives: impl Iterator<Item = &'a DescribedPassive>) -> String {
    let mut counts: BTreeMap<&str, u32> = BTreeMap::new();

    for passive in passives {
        *counts.entry(&passive.name).or_default() += 1;
    }

    counts
        .into_iter()
        .map(|(name, count)| {
            if count > 1 {
                format!("{name} x{count}")
            } else {
                name.to_string()
            }
        })
        .collect::<Vec<_>>()
        .join(", ")
}

fn print_skills(diff: &Diff, value_of: &dyn Fn(&str, &str) -> String) {
    let skills = &diff.skills;

    if skills.added.is_empty()
        && skills.removed.is_empty()
        && skills.supports.is_empty()
        && skills.levels.is_empty()
    {
        return;
    }

    println!("\nSkills:");

    for skill in &skills.added {
        println!("  + {skill}");
    }

    for skill in &skills.removed {
        println!("  - {skill}");
    }

    for change in &skills.supports {
        if change.with.is_empty() {
            println!("  {}:", change.skill);
        } else {
            println!(
                "  {} (the other group also has {}):",
                change.skill,
                change.with.join(", ")
            );
        }

        for support in &change.added {
            let key = format!("{}/{support}", change.skill);
            println!("    + {support}{}", value_of("support", &key));
        }

        for support in &change.removed {
            println!("    - {support}");
        }
    }

    for level in &skills.levels {
        println!("  {}: level {} -> {}", level.skill, level.from, level.to);
    }
}

fn item_name(item: &Option<ItemName>) -> String {
    match item {
        None => "nothing".into(),
        Some(item) => match &item.base {
            Some(base) if *base != item.name => format!("{} ({base})", item.name),
            _ => item.name.clone(),
        },
    }
}

fn print_item(change: &ItemChange, value: &str) {
    let same = match (&change.from, &change.to) {
        (Some(a), Some(b)) => a.name == b.name && a.base == b.base,
        _ => false,
    };
    let value = if change.wishlist {
        " (a list of the mods the guide wants, not an item; not valued)"
    } else {
        value
    };

    if same {
        println!("  {}: {}{value}", change.slot, item_name(&change.to));
    } else {
        println!(
            "  {}: {} -> {}{value}",
            change.slot,
            item_name(&change.from),
            item_name(&change.to)
        );
    }

    for line in &change.added_mods {
        println!("      + {line}");
    }

    for line in &change.removed_mods {
        println!("      - {line}");
    }

    for line in &change.changed_mods {
        println!("      ~ {} (was {})", line.to, line.from);
    }
}
