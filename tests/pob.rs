//! Runs against the real, pinned PoB. Booting PoB takes seconds, so each test
//! boots it once and checks several things. The tests skip themselves when the
//! pinned PoB is not installed yet.

use std::path::PathBuf;

use poe2::diff::Diff;
use poe2::mobalytics::Guide;
use poe2::pob::model::{
    GuideGem, GuideGroup, GuideVariant, RunesRequest, SlotItem, SlotMod, TradeQueryRequest,
    WhatIfRequest,
};
use poe2::pob::{self, Pob};
use poe2::trade::price;

const BUILD_CODE: &str = include_str!("fixtures/koftespies.pob");

const CHARM: &str = "Item Class: Charms
Rarity: Magic
Thawing Charm of the Lizard
Grants Immunity to Freeze";

const STAFF: &str = "Item Class: Quarterstaves
Rarity: Rare
Armageddon Mast
Sinister Quarterstaff
Adds 88 to 140 Fire Damage
23% increased Attack Speed";

const JEWEL: &str = "Item Class: Jewels
Rarity: Rare
Empyrean Essence
Emerald
10% increased Attack Speed with Quarterstaves";

/// Typed by hand: no Radius line, and a seed beyond the range PoB's data has.
const TIMELESS_JEWEL: &str = "Item Class: Jewels
Rarity: Unique
Undying Hate
Timeless Jewel
Glorifying the defilement of 8125 souls in tribute to Tecrod
Passives in radius are Conquered by the Abyssals
Historic";

/// The build's amulet as a build export has it, with a catalyst added: the
/// values are unscaled and the mods carry no tags.
const CATALYSED_AMULET: &str = "Rarity: RARE
Vortex Braid
Bloodstone Amulet
Item Level: 81
LevelReq: 59
Catalyst: Flesh
CatalystQuality: 20
Implicits: 1
+32 to maximum Life
22% increased Spell Damage
+73 to maximum Life
+43 to Spirit
+19 to all Attributes
+33 to Strength
+39% to Lightning Resistance";

/// A fetched listing as the trade site sends it, with a made-up seller: mod
/// lines carry the site's markup, and desecrated ones a flag.
const LISTING: &str = r#"{"result": [{
    "id": "abc",
    "listing": {"price": {"amount": 1, "currency": "exalted"}, "account": {"name": "Seller#1234"}},
    "item": {
        "rarity": "Rare", "name": "Demon Heart", "typeLine": "Solar Amulet", "baseType": "Solar Amulet",
        "ilvl": 80,
        "implicitMods": [{"description": "+10 to [Spirit|Spirit]", "hash": "stat.implicit.stat_3981240776"}],
        "explicitMods": [
            {"description": "+91 to maximum Life", "hash": "stat.explicit.stat_3299347043"},
            {"description": "+13 to [Dexterity|Dexterity]", "hash": "stat.desecrated.stat_3261801346",
             "flags": {"desecrated": true}},
            {"description": "5% increased maximum Life", "hash": "stat.desecrated.stat_983749596",
             "flags": {"desecrated": true}}
        ]
    }
}]}"#;

fn installed() -> Option<PathBuf> {
    let dir = pob::installed_dir();

    if dir.is_none() {
        eprintln!(
            "skipped: PoB {} not installed, run any poe2 build command once",
            pob::VERSION
        );
    }

    dir
}

/// Stats the pinned PoB calculates differently from PoB v0.23.1, which
/// poe.ninja stored the fixture's stats with, at their new values.
const CHANGED_SINCE_STORED: &[(&str, f64)] = &[
    // Patch 0.5.5 raised the staff's Soul Core of Topotante from 15% to 25%
    // elemental penetration, and PoB now rebuilds socketed rune mods from its
    // rune data rather than the item's rune lines (PoB-PoE2 #2505 and #2366):
    // elemental hits deal 15% more.
    ("AverageDamage", 12704.503478890707),
    ("AverageBurstDamage", 12704.503478890707),
    ("TotalDPS", 16977.28208891123),
    ("WithBleedDPS", 16977.28208891123),
    ("WithPoisonDPS", 16977.28208891123),
    ("WithIgniteDPS", 16995.202164433293),
    ("CombinedDPS", 16995.202164433293),
    // Upfront costs are whole numbers after cost efficiency (PoB-PoE2 #2458).
    ("ManaCost", 83.0),
    ("ManaPerSecondCost", 110.91456),
    // Runic Ward (PoB-PoE2 #2146): the quest rewards' increased Global
    // Armour, Evasion and Energy Shield no longer raise the boots' Ward (50,
    // was 72), so the hit pool is 22 smaller.
    ("TotalEHP", 10762.207487443186),
    ("PhysicalMaximumHitTaken", 3367.0),
    ("FireMaximumHitTaken", 12904.0),
    ("ColdMaximumHitTaken", 12426.0),
    ("LightningMaximumHitTaken", 11982.0),
    ("ChaosMaximumHitTaken", 3108.0),
    // Damage conversion rounds its percentages instead of the converted
    // damage (PoB-PoE2 #2477), which lowers the physical damage leeched from
    // slightly.
    ("LifeLeechGainRate", 140.61740823435315),
    ("ManaLeechGainRate", 67.75664399041342),
];

/// poe.ninja stores PoB's own results as `PlayerStat` entries in its build
/// export. Headless PoB at the pinned version must reproduce them exactly,
/// apart from the stats it calculates differently from the PoB poe.ninja used.
#[test]
fn calculates_the_stats_poe_ninja_stored() {
    let Some(pob_dir) = installed() else { return };
    let build_xml = pob::decode_build_code(BUILD_CODE).unwrap();

    let pob = Pob::start(&pob_dir).unwrap();
    pob.load(&build_xml).unwrap();
    let output = pob.output().unwrap();

    let expected = player_stats(&build_xml);
    let compared: Vec<_> = expected
        .iter()
        .filter_map(|(key, value)| {
            output
                .get(key)?
                .as_f64()
                .map(|actual| (key, *value, actual))
        })
        .collect();
    assert!(
        compared.len() > 100,
        "only {} stats compared",
        compared.len()
    );

    for (key, stored, actual) in compared {
        let expected = CHANGED_SINCE_STORED
            .iter()
            .find(|(stat, _)| stat == key)
            .map_or(stored, |(_, value)| *value);
        let tolerance = expected.abs().max(1.0) * 1e-9;
        assert!(
            (expected - actual).abs() <= tolerance,
            "{key}: expected {expected}, got {actual}"
        );
    }
}

#[test]
fn analyses_a_build() {
    let Some(pob_dir) = installed() else { return };
    let pob = Pob::start(&pob_dir).unwrap();

    // A broken build is an error, not an empty default build, and PoB
    // recovers from it.
    let broken = pob.load("<notpob/>").unwrap_err().to_string();
    assert!(broken.contains("root element missing"), "{broken}");
    pob.load(&pob::decode_build_code(BUILD_CODE).unwrap())
        .unwrap();

    let info = pob.info().unwrap();
    assert_eq!(info.ascendancy.as_deref(), Some("Martial Artist"));
    assert_eq!(info.main_skill.as_deref(), Some("Falling Thunder"));

    let sidebar = pob.sidebar().unwrap();
    assert!(
        sidebar
            .iter()
            .any(|row| row.label.as_deref() == Some("Total Life"))
    );

    let skills = pob.skills().unwrap();
    let main: Vec<_> = skills
        .iter()
        .filter(|s| s.main)
        .map(|s| s.name.as_str())
        .collect();
    assert_eq!(main, ["Falling Thunder"]);
    assert!(skills.iter().filter(|s| s.combined_dps > 0.0).count() > 5);

    // Trying every skill must leave the build as it was.
    assert_eq!(
        pob.info().unwrap().main_skill.as_deref(),
        Some("Falling Thunder")
    );

    let allocate = pob
        .what_if(&WhatIfRequest {
            allocate: vec!["Imbibed Power".into()],
            ..Default::default()
        })
        .unwrap();
    let total_dps = allocate.results[0]
        .changes
        .iter()
        .find(|c| c.stat == "TotalDPS")
        .expect("allocating Imbibed Power changes DPS");
    assert!(total_dps.better);
    assert!(allocate.points.added > 1, "the path is included");
    assert_eq!(allocate.passives[0].name, "Imbibed Power");
    assert_eq!(allocate.passives[0].points, allocate.points.added);

    let missing = pob.what_if(&WhatIfRequest {
        allocate: vec!["No Such Passive".into()],
        ..Default::default()
    });
    assert_eq!(
        missing.unwrap_err().to_string(),
        "no passive named 'No Such Passive'"
    );

    // 51690 is a Titan passive; this build is a Martial Artist.
    let other_ascendancy = pob.what_if(&WhatIfRequest {
        allocate: vec!["51690".into()],
        ..Default::default()
    });
    assert!(
        other_ascendancy
            .unwrap_err()
            .to_string()
            .contains("belongs to the Titan ascendancy")
    );

    let item_slots = |item: &str, slot: Option<&str>, allocate: &[&str]| {
        pob.what_if(&WhatIfRequest {
            item: Some(item.into()),
            slot: slot.map(Into::into),
            allocate: allocate.iter().map(|a| a.to_string()).collect(),
            ..Default::default()
        })
        .map(|w| {
            w.results
                .into_iter()
                .filter_map(|r| r.slot)
                .collect::<Vec<_>>()
        })
    };

    // PoB counts gems whose requirements a change breaks; whatif warns, and
    // also when a capped resistance is no longer.
    let plain = pob
        .what_if(&WhatIfRequest {
            item: Some("Rarity: Rare\nTest Charm\nLunar Amulet\n+50 to maximum Life".into()),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(
        plain.results[0].problems,
        [
            "Lightning resistance falls below its cap: 56%, 19% short",
            "the support gems need 35 Strength, the build would have 17"
        ]
    );

    // The belt has one charm slot and a quest grants another.
    assert_eq!(
        item_slots(CHARM, None, &[]).unwrap(),
        ["Charm 1", "Charm 2"]
    );

    // The swap set is empty, so it is compared only when asked for, with it
    // active: the staff is then its only weapon. The build keeps its active
    // set afterwards.
    let dps = || pob.output().unwrap()["TotalDPS"].as_f64().unwrap();
    let before = dps();
    assert_eq!(item_slots(STAFF, None, &[]).unwrap(), ["Weapon 1"]);
    let swap = pob
        .what_if(&WhatIfRequest {
            item: Some(STAFF.into()),
            slot: Some("Weapon 1 Swap".into()),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(swap.results[0].slot.as_deref(), Some("Weapon 1 Swap"));
    assert!(
        swap.results[0]
            .changes
            .iter()
            .any(|c| c.stat == "TotalDPS" && c.better)
    );
    assert_eq!(dps(), before);

    // A jewel goes into a socket allocated in the same comparison.
    assert_eq!(
        item_slots(JEWEL, Some("Jewel 21984"), &["21984"]).unwrap(),
        ["Jewel 21984"]
    );
    assert_eq!(
        item_slots(JEWEL, Some("Jewel 21984"), &[])
            .unwrap_err()
            .to_string(),
        "Jewel 21984 is not allocated; add --allocate 21984"
    );

    // A timeless jewel is socketed for real, as conquering passives changes
    // the tree, and the build is put back afterwards. Its missing Radius line
    // comes from PoB's unique.
    let before = pob.output().unwrap();
    let tribute = |slot: &str, allocate: &[&str]| {
        pob.what_if(&WhatIfRequest {
            item: Some(TIMELESS_JEWEL.into()),
            slot: Some(slot.into()),
            allocate: allocate.iter().map(|a| a.to_string()).collect(),
            ..Default::default()
        })
        .unwrap()
        .results[0]
            .changes
            .iter()
            .any(|c| c.stat == "Tribute" && c.better)
    };
    assert!(tribute("Jewel 32763", &[]));
    assert!(tribute("Jewel 21984", &["21984"]));
    assert_eq!(pob.output().unwrap(), before);

    // A catalyst scales an exported item's mods of its kind: +20% of the
    // amulet's +73 life.
    let catalysed = pob
        .what_if(&WhatIfRequest {
            item: Some(CATALYSED_AMULET.into()),
            slot: Some("Amulet".into()),
            ..Default::default()
        })
        .unwrap();
    let life = catalysed.results[0]
        .changes
        .iter()
        .find(|c| c.stat == "Life")
        .expect("the catalyst adds life");
    assert_eq!(life.diff, "+14");
    let priced = pob.price_item(CATALYSED_AMULET).unwrap();
    let texts: Vec<&str> = priced.mods.iter().map(|m| m.text.as_str()).collect();
    assert!(texts.contains(&"+87 to maximum Life"), "{texts:?}");

    // Price checks search equipped items by their mods' trade stats, and
    // leave out the runes socketed in them.
    let equipped = pob.equipped_for_price().unwrap();
    let belt = equipped.iter().find(|i| i.slot == "Belt").unwrap();
    assert_eq!(belt.category.as_deref(), Some("accessory.belt"));
    assert!(belt.mods.iter().any(|m| m.text == "+171 to maximum Life"));
    let tier = |item: &str, text: &str| {
        let item = equipped.iter().find(|i| i.slot == item).unwrap();
        let m = item.mods.iter().find(|m| m.text == text).unwrap();
        (m.tier, m.tiers)
    };
    assert_eq!(
        tier("Boots", "30% increased Movement Speed"),
        (Some(2), Some(6))
    );
    assert_eq!(tier("Belt", "+171 to maximum Life"), (Some(1), Some(10)));
    let staff = equipped.iter().find(|i| i.slot == "Weapon 1").unwrap();
    assert!(staff.weapon.as_ref().unwrap().physical_dps > 200.0);
    let helmet = equipped.iter().find(|i| i.slot == "Helmet").unwrap();
    assert!(!helmet.mods.iter().any(|m| m.text.contains("Bonded")));
    assert!(equipped.iter().any(|i| i.slot == "Jewel 32763"));
    assert!(!equipped.iter().any(|i| i.slot.contains("Swap")));

    // Fists of Stone gloves are priced as the gloves they were.
    let gloves = equipped.iter().find(|i| i.slot == "Gloves").unwrap();
    assert!(gloves.trade_base.is_none() && gloves.note.is_some());
    assert!(
        gloves
            .mods
            .iter()
            .any(|m| m.text == "+28% to Fire Resistance")
    );
    assert!(!gloves.mods.iter().any(|m| m.text.contains("Maximum")));

    let unique = pob
        .price_item("Rarity: Unique\nAtziri's Step\nCinched Boots\n30% increased Movement Speed")
        .unwrap();
    assert!(unique.unique && unique.mods.is_empty());
    assert_eq!(unique.slot, "Boots");

    let suggestions = pob.tree_suggestions(2).unwrap();
    assert!(suggestions.iter().any(|s| s.impact.dps_percent > 0.0));
    assert!(suggestions.iter().all(|s| s.impact.points <= 2));

    // The boots have movement speed, life and stun threshold, cold resistance
    // and freeze duration: two prefixes and three suffixes.
    let uniques = pob.uniques_for_slot("Boots").unwrap();
    let step = uniques
        .candidates
        .iter()
        .find(|c| c.name == "Atziri's Step")
        .expect("Atziri's Step fits the boots slot");
    assert_eq!(step.base, "Cinched Boots");
    assert!(uniques.candidates.iter().all(|c| !c.base.contains("Ring")));

    // PoB weighs more stats for the amulet than a search can hold; the
    // weights are the ones the query has.
    let query = pob
        .trade_query(&TradeQueryRequest {
            slot: "amulet".into(),
            by: "balanced".into(),
            status: "securable".into(),
            max_exalted: 1000.0,
            jewel_type: "Base".into(),
        })
        .unwrap();
    assert_eq!(query.slot, "Amulet");
    let json: serde_json::Value = serde_json::from_str(&query.query).unwrap();
    let filters: Vec<&str> = json["query"]["stats"][0]["filters"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f["id"].as_str().unwrap())
        .collect();
    let weights: Vec<&str> = query.weights.iter().map(|w| w.id.as_str()).collect();
    assert_eq!(filters, weights);

    let boots = pob.slot_upgrades("boots").unwrap();
    assert_eq!((boots.free_prefixes, boots.free_suffixes), (1, 0));
    assert!(
        !boots
            .upgrades
            .iter()
            .any(|u| u.text.contains("Movement Speed"))
    );

    // A listing's item text, as a search calculated it, gives the same
    // change in whatif, flags on its mods included.
    let listing = &pob.evaluate_listings("Amulet", &[LISTING.into()]).unwrap()[0];
    assert!(
        listing
            .item_text
            .contains("\n{desecrated}5% increased maximum Life")
    );
    // The same text, by listing id, for `craft`'s offers.
    assert_eq!(
        pob.listing_texts(&[LISTING.into()]).unwrap()["abc"],
        listing.item_text
    );
    // A slotless search also finds stackables, which have no rarity and no
    // item text.
    let rune = r#"{"result": [{"id": "rune", "listing": {"price": {"amount": 1, "currency": "exalted"}},
        "item": {"typeLine": "Soul Core of Topotante", "baseType": "Soul Core of Topotante"}}]}"#;
    let texts = pob.listing_texts(&[LISTING.into(), rune.into()]).unwrap();
    assert_eq!(texts.keys().collect::<Vec<_>>(), ["abc"]);
    let life = |item: &str| {
        let result = pob
            .what_if(&WhatIfRequest {
                item: Some(item.into()),
                slot: Some("Amulet".into()),
                ..Default::default()
            })
            .unwrap();
        let change = result.results[0]
            .changes
            .iter()
            .find(|c| c.stat == "Life")
            .expect("the amulet changes life")
            .diff
            .replace([',', '+'], "");
        change.parse::<f64>().unwrap()
    };
    let with_desecrated = life(&listing.item_text);
    assert_eq!(with_desecrated, listing.impact.life.round());
    assert!(
        life(
            &listing
                .item_text
                .replace("\n{desecrated}5% increased maximum Life", "")
        ) < with_desecrated
    );

    // `jewel` is an empty allocated jewel socket, as in trade searches.
    let filled = pob.uniques_for_slot("jewel").unwrap_err().to_string();
    assert!(filled.contains("name one: Jewel 32763"), "{filled}");
    let xml = pob::decode_build_code(BUILD_CODE).unwrap().replace(
        r#"<Socket itemId="2" nodeId="32763"/>"#,
        r#"<Socket itemId="0" nodeId="32763"/>"#,
    );
    pob.load(&xml).unwrap();
    let jewels = pob.uniques_for_slot("jewel").unwrap();
    assert_eq!(jewels.slot, "Jewel 32763");
    assert!(jewels.candidates.iter().any(|c| c.name == "Grand Spectrum"));
}

#[test]
fn describes_a_build_on_a_sheet() {
    let Some(pob_dir) = installed() else { return };
    let pob = Pob::start(&pob_dir).unwrap();
    pob.load(&pob::decode_build_code(BUILD_CODE).unwrap())
        .unwrap();
    let sheet = pob.sheet().unwrap();
    let output = pob.output().unwrap();
    let stat = |key: &str| output[key].as_f64().unwrap();

    assert_eq!(sheet.build.ascendancy.as_deref(), Some("Martial Artist"));

    // Gear in PoB's slot order, with runes and soul cores, and jewels with
    // their passive tree sockets.
    let slots: Vec<&str> = sheet.items.iter().map(|i| i.slot.as_str()).collect();
    assert_eq!(
        slots,
        [
            "Weapon 1",
            "Helmet",
            "Body Armour",
            "Gloves",
            "Boots",
            "Amulet",
            "Ring 1",
            "Ring 2",
            "Belt",
            "Charm 1",
            "Flask 1",
            "Flask 2"
        ]
    );
    let weapon = &sheet.items[0];
    assert_eq!(
        weapon.runes,
        ["Greater Glacial Rune", "Soul Core of Topotante"]
    );
    assert_eq!(weapon.sockets, 2);
    assert_eq!(sheet.items[10].active, Some(true));
    assert_eq!(weapon.active, None);
    let jewels: Vec<_> = sheet
        .jewels
        .iter()
        .map(|j| (j.slot.as_str(), j.node_id))
        .collect();
    assert_eq!(
        jewels,
        [("Jewel 32763", Some(32763)), ("Jewel 61834", Some(61834))]
    );
    assert!(sheet.tattoos.is_empty());

    // Gem groups: the main one, gem levels with the bonus from gear, what
    // each skill costs and the Spirit each group reserves.
    let main: Vec<_> = sheet.skill_groups.iter().filter(|g| g.main).collect();
    assert_eq!(main.len(), 1);
    let thunder = main[0];
    assert_eq!(thunder.label, "Falling Thunder");
    let gem = &thunder.gems[0];
    assert_eq!(
        (
            gem.name.as_str(),
            gem.level,
            gem.effective_level,
            gem.support
        ),
        ("Falling Thunder", 15, Some(19), false)
    );
    assert!(thunder.gems[1..].iter().all(|g| g.support && g.enabled));
    let cost = thunder.skills[0]
        .costs
        .iter()
        .find(|c| c.stat == "ManaCost")
        .unwrap();
    assert_eq!(cost.value.parse::<f64>().unwrap(), stat("ManaCost"));
    let spirit: u32 = sheet.skill_groups.iter().map(|g| g.spirit).sum();
    assert_eq!(f64::from(spirit), stat("SpiritReserved"));
    let wind = sheet
        .skill_groups
        .iter()
        .find(|g| g.label == "Wind Dancer")
        .unwrap();
    let skills: Vec<_> = wind.skills.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(skills, ["Wind Dancer", "Gale Force"]);
    let strike = sheet
        .skill_groups
        .iter()
        .find(|g| g.granted_by.as_deref() == Some("default attack"))
        .unwrap();
    assert_eq!(strike.slot.as_deref(), Some("Weapon 1"));

    // Passives by name, and the points PoB's top bar counts.
    let passives = &sheet.passives;
    let ascendancy: Vec<_> = passives
        .ascendancy
        .iter()
        .map(|p| p.name.as_str())
        .collect();
    assert_eq!(
        ascendancy,
        ["Hollow Focus Technique", "Way of the Stonefist"]
    );
    assert!(passives.keystones.is_empty());
    assert!(
        passives
            .notables
            .iter()
            .any(|p| p.name == "Moment of Truth" && p.id == 17548 && p.weapon_set.is_none())
    );
    let points = |p: &Option<pob::model::Points>| p.as_ref().map(|p| (p.used, p.max));
    assert_eq!(points(&passives.points), Some((100, 123)));
    assert_eq!(points(&passives.ascendancy_points), Some((4, 8)));
    let weapon_sets: Vec<_> = passives
        .weapon_set_points
        .iter()
        .map(|p| (p.used, p.max))
        .collect();
    assert_eq!(weapon_sets, [(0, 24), (0, 24)]);
    assert_eq!(passives.required_level, Some(77));

    // Config set away from PoB's defaults, and PoB's own warnings.
    let config = |var: &str| sheet.config.iter().find(|c| c.var.as_deref() == Some(var));
    assert_eq!(
        config("conditionCritRecently").unwrap().value,
        serde_json::json!(true)
    );
    assert_eq!(
        config("multiplierNearbyEnemies").unwrap().value,
        serde_json::json!(1)
    );
    assert!(config("enemyIsBoss").is_none(), "the default is left out");
    assert!(sheet.warnings.is_empty());

    // Each item's text goes back into its slot through whatif and changes
    // nothing, while an edited text does.
    for item in sheet.items.iter().chain(&sheet.jewels) {
        let result = pob
            .what_if(&WhatIfRequest {
                item: Some(item.text.clone()),
                slot: Some(item.slot.clone()),
                ..Default::default()
            })
            .unwrap();
        assert_eq!(result.results.len(), 1);
        assert!(
            result.results[0].changes.is_empty(),
            "{}: {:?}",
            item.slot,
            result.results[0].changes
        );
    }

    let belt = &sheet.items[8];
    let edited = belt
        .text
        .replace("+171 to maximum Life", "+100 to maximum Life");
    assert_ne!(edited, belt.text);
    let result = pob
        .what_if(&WhatIfRequest {
            item: Some(edited),
            slot: Some(belt.slot.clone()),
            ..Default::default()
        })
        .unwrap();
    assert!(
        result.results[0]
            .changes
            .iter()
            .any(|c| c.stat == "Life" && !c.better)
    );
}

/// Several changes compared together, and thresholds the build depends on.
#[test]
fn compares_several_changes_and_keeps_thresholds() {
    let Some(pob_dir) = installed() else { return };
    let pob = Pob::start(&pob_dir).unwrap();
    pob.load(&pob::decode_build_code(BUILD_CODE).unwrap())
        .unwrap();
    let before = pob.output().unwrap();
    let together = |request: WhatIfRequest| pob.what_if(&request);
    let diff = |result: &poe2::pob::model::WhatIf, stat: &str| {
        let change = result.results[0].changes.iter().find(|c| c.stat == stat)?;
        change.diff.replace([',', '+'], "").parse::<f64>().ok()
    };
    let amulet = "Rarity: Rare\nTest Charm\nLunar Amulet\n+50 to maximum Life";

    // Two items at once, each in its slot. The amulet takes the lightning
    // resistance and Strength the build relied on.
    let items = together(WhatIfRequest {
        items: vec![
            SlotItem {
                slot: "Weapon 1".into(),
                item: STAFF.into(),
            },
            SlotItem {
                slot: "Amulet".into(),
                item: amulet.into(),
            },
        ],
        ..Default::default()
    })
    .unwrap();
    assert_eq!(items.actions.len(), 2);
    assert!(items.actions[0].starts_with("equipping Armageddon Mast"));
    assert!(diff(&items, "TotalDPS").unwrap() < 0.0);
    assert!(diff(&items, "Life").unwrap() < 0.0);
    let problems = &items.results[0].problems;
    assert!(
        problems
            .iter()
            .any(|p| p.starts_with("Lightning resistance falls below its cap")),
        "{problems:?}"
    );
    assert!(problems.iter().any(|p| p.contains("35 Strength")));

    // A second Soul Core of Topotante in the staff: PoB counts both and warns
    // that the augment's limit is one.
    let runes = together(WhatIfRequest {
        runes: vec![
            "Weapon 1=Soul Core of Topotante, Soul Core of Topotante"
                .parse()
                .unwrap(),
        ],
        ..Default::default()
    })
    .unwrap();
    assert!(diff(&runes, "TotalDPS").unwrap() > 3000.0);
    assert_eq!(
        runes.results[0].problems,
        ["You are exceeding augment limit with: Soul Core of Topotante"]
    );
    let rune_error = |runes: &str| {
        together(WhatIfRequest {
            runes: vec![runes.parse().unwrap()],
            ..Default::default()
        })
        .unwrap_err()
        .to_string()
    };
    assert_eq!(
        rune_error("Weapon 1=Some Rune"),
        "Some Rune cannot be socketed in Sol Spire, Lunar Quarterstaff"
    );
    assert!(rune_error("Weapon 1=None, None, None").contains("has 2 sockets"));

    // Gem changes, with PoB's own messages for names it cannot resolve.
    let gems = together(WhatIfRequest {
        gems: vec![
            "Falling Thunder: -Lightning Attunement".parse().unwrap(),
            "Falling Thunder: +Spell Echo".parse().unwrap(),
        ],
        ..Default::default()
    })
    .unwrap();
    assert!((diff(&gems, "TotalDPS").unwrap() - 1125.0).abs() < 0.1);
    assert_eq!(
        gems.notes,
        ["Spell Echo does not support Falling Thunder, so it changes nothing"]
    );
    let gem_error = |change: &str| {
        together(WhatIfRequest {
            gems: vec![change.parse().unwrap()],
            ..Default::default()
        })
        .unwrap_err()
        .to_string()
    };
    // PoB names two of the matches, in no fixed order.
    assert!(
        gem_error("Falling Thunder: +Brutality")
            .starts_with("Ambiguous gem name 'Brutality': matches 'Brutality I")
    );
    assert!(gem_error("Falling Thunder: -Nothing").contains("no single gem 'Nothing'"));
    let level = together(WhatIfRequest {
        gems: vec!["falling: level=20 quality=20".parse().unwrap()],
        ..Default::default()
    })
    .unwrap();
    assert_eq!(
        level.actions,
        ["setting Falling Thunder to level 20, quality 20"]
    );

    // Every change was undone.
    assert_eq!(pob.output().unwrap(), before);

    // A kept threshold the build meets is a problem once broken, in whatif
    // and in the listings a trade search ranks; one it does not meet is not
    // checked.
    let spirit = before["Spirit"].as_f64().unwrap();
    let unmet = pob
        .set_keep(&[
            format!("Spirit>={spirit}").parse().unwrap(),
            "critchance>=50".parse().unwrap(),
        ])
        .unwrap();
    assert_eq!(unmet.len(), 1);
    assert_eq!(unmet[0].keep, "CritChance>=50");
    let kept = format!("breaks --keep Spirit>={spirit}: now ");
    let listing = &pob.evaluate_listings("Amulet", &[LISTING.into()]).unwrap()[0];
    assert!(
        listing.impact.problems.iter().any(|p| p.starts_with(&kept)),
        "{:?}",
        listing.impact.problems
    );
    let with_keep = together(WhatIfRequest {
        item: Some(amulet.into()),
        slot: Some("Amulet".into()),
        ..Default::default()
    })
    .unwrap();
    assert!(
        with_keep.results[0]
            .problems
            .iter()
            .any(|p| p.starts_with(&kept))
    );
    assert!(
        pob.set_keep(&["NoSuchStat>=1".parse().unwrap()])
            .unwrap_err()
            .to_string()
            .contains("no number 'NoSuchStat'")
    );
}

#[test]
fn ranks_runes_for_each_socket() {
    let Some(pob_dir) = installed() else { return };
    let pob = Pob::start(&pob_dir).unwrap();
    pob.load(&pob::decode_build_code(BUILD_CODE).unwrap())
        .unwrap();
    let runes = pob
        .runes(&RunesRequest {
            slot: Some("weapon 1".into()),
            by: "dps".into(),
        })
        .unwrap();
    assert_eq!(runes.slots.len(), 1);
    let weapon = &runes.slots[0];
    assert_eq!(weapon.slot, "Weapon 1");
    assert_eq!(
        weapon.current,
        ["Greater Glacial Rune", "Soul Core of Topotante"]
    );

    // Soul cores and runes alike, each in the socket where it helps most.
    let kind = |name: &str| runes.types[name].as_str();
    assert!(
        weapon
            .singles
            .iter()
            .any(|s| kind(&s.runes[0]) == "SoulCore")
    );
    assert!(weapon.singles.iter().any(|s| kind(&s.runes[0]) == "Rune"));
    assert!(weapon.tried as usize > 100);

    // The staff holds a Soul Core of Topotante, whose limit is one: a second
    // one is left out, alone and in sets.
    let topotante = "Soul Core of Topotante";
    assert!(weapon.skipped.over_limit >= 1);
    assert!(!weapon.singles.iter().any(|s| s.runes == [topotante]));
    assert!(!weapon.sets.is_empty());
    assert!(
        weapon
            .sets
            .iter()
            .all(|s| s.runes.iter().filter(|r| *r == topotante).count() < 2)
    );

    // The best single matches whatif with the same augments. Whatif shows
    // hit DPS; the ranking's CombinedDPS adds a little ignite.
    let best = &weapon.singles[0];
    let replacing = best.replacing.as_deref().unwrap();
    let mut socketed = weapon.current.clone();
    let at = socketed.iter().position(|r| r == replacing).unwrap();
    socketed[at] = best.runes[0].clone();
    let what_if = pob
        .what_if(&WhatIfRequest {
            runes: vec![format!("Weapon 1={}", socketed.join(", ")).parse().unwrap()],
            ..Default::default()
        })
        .unwrap();
    let hit_dps = what_if.results[0]
        .changes
        .iter()
        .find(|c| c.stat == "TotalDPS")
        .and_then(|c| c.percent)
        .unwrap();
    assert!(
        (hit_dps - best.impact.dps_percent).abs() < 0.05,
        "{} for {replacing}: whatif {hit_dps}%, runes {}%",
        best.runes[0],
        best.impact.dps_percent
    );
    assert!(
        weapon
            .singles
            .windows(2)
            .all(|w| w[0].impact.dps_percent >= w[1].impact.dps_percent)
    );

    // A socket-bound augment is a socket, but not one to change.
    let xml = pob::decode_build_code(BUILD_CODE).unwrap().replacen(
        "Rune: Greater Body Rune",
        "Rune: Uhtred&apos;s Sidereus",
        1,
    );
    pob.load(&xml).unwrap();
    let boots = pob
        .runes(&RunesRequest {
            slot: Some("Boots".into()),
            by: "dps".into(),
        })
        .unwrap()
        .slots
        .remove(0);
    assert_eq!(boots.sockets, 1);
    assert_eq!(boots.fixed, ["Uhtred's Sidereus"]);
    assert!(boots.current.is_empty() && boots.singles.is_empty());

    assert_eq!(
        pob.runes(&RunesRequest {
            slot: Some("Amulet".into()),
            by: "dps".into(),
        })
        .unwrap_err()
        .to_string(),
        "Vortex Braid, Bloodstone Amulet in Amulet cannot have sockets"
    );
}

#[test]
fn chooses_the_main_skill_and_config() {
    let Some(pob_dir) = installed() else { return };
    let pob = Pob::start(&pob_dir).unwrap();
    // The fixture with a Trinity group added last, so the main group stays.
    let xml = pob::decode_build_code(BUILD_CODE).unwrap().replacen(
        "</SkillSet>",
        r#"<Skill enabled="true"><Gem nameSpec="Trinity" level="20" quality="0" enabled="true"/></Skill></SkillSet>"#,
        1,
    );
    pob.load(&xml).unwrap();
    let dps = || pob.output().unwrap()["CombinedDPS"].as_f64().unwrap();
    let falling_thunder = dps();

    let info = pob.info().unwrap();
    assert_eq!(info.main_skill.as_deref(), Some("Falling Thunder"));
    assert_eq!(info.main_skill_problem, None);
    let unset: Vec<_> = info
        .unset_config
        .unwrap()
        .into_iter()
        .map(|o| (o.var, o.skill))
        .collect();
    assert!(unset.contains(&("configResonanceCount".into(), Some("Trinity".into()))));

    // Rage counts as none until it is set, up to the build's maximum.
    let rage = pob
        .info()
        .unwrap()
        .unset_config
        .unwrap()
        .into_iter()
        .find(|o| o.var == "multiplierRage")
        .unwrap();
    assert_eq!((rage.label.as_str(), rage.maximum), ("Rage", Some(30.0)));
    pob.set_config(&["Rage=30".parse().unwrap()]).unwrap();
    assert!(dps() > falling_thunder * 1.2, "{}", dps());

    // Charges a skill consumes, when the build does not say it uses them.
    pob.load(&xml.replacen(r#"<Input boolean="true" name="usePowerCharges"/>"#, "", 1))
        .unwrap();
    let power = pob
        .info()
        .unwrap()
        .unset_config
        .unwrap()
        .into_iter()
        .find(|o| o.var == "usePowerCharges")
        .unwrap();
    assert!(power.check && power.maximum > Some(0.0));
    pob.load(&xml).unwrap();
    let unset = pob.info().unwrap().unset_config.unwrap();
    assert!(!unset.iter().any(|o| o.var.starts_with("use")));

    // Trinity's bonus reads the resonance count, which stays 0 until set.
    pob.set_config(&["Total Resonance Count=300".parse().unwrap()])
        .unwrap();
    assert!(dps() > falling_thunder * 1.4, "{}", dps());
    let unset = pob.info().unwrap().unset_config.unwrap_or_default();
    assert!(!unset.iter().any(|o| o.var == "configResonanceCount"));

    let error = |setting: &str| {
        pob.set_config(&[setting.parse().unwrap()])
            .unwrap_err()
            .to_string()
    };
    assert!(error("shocked=yes").contains("conditionEnemyShocked"));
    assert!(error("conditionEnemyShocked=maybe").contains("true or false"));
    assert!(error("enemyIsBoss=huge").contains("Pinnacle"));
    assert!(error("configResonanceCount=lots").contains("whole number"));

    // A skill by a prefix of its name, in any case.
    pob.select_skill("whirling").unwrap();
    assert_eq!(
        pob.info().unwrap().main_skill.as_deref(),
        Some("Whirling Assault")
    );
    assert!(dps() > 0.0 && dps() < falling_thunder);

    // The second skill of a group.
    pob.select_skill("Gale Force").unwrap();
    assert_eq!(
        pob.info().unwrap().main_skill.as_deref(),
        Some("Gale Force")
    );

    pob.select_skill("herald of ice").unwrap();
    assert_eq!(
        pob.info().unwrap().main_skill_problem.as_deref(),
        Some("deals no damage")
    );

    for query in ["charged", "no such skill"] {
        let error = pob.select_skill(query).unwrap_err().to_string();
        assert!(
            error.contains("Charged Staff, Charged Shockwave"),
            "{error}"
        );
    }

    // An export keeps the choices.
    let saved = pob.save().unwrap();
    pob.load(&saved).unwrap();
    assert_eq!(
        pob.info().unwrap().main_skill.as_deref(),
        Some("Herald of Ice")
    );
}

#[test]
fn finds_every_source_of_a_mod() {
    let Some(pob_dir) = installed() else { return };
    let pob = Pob::start(&pob_dir).unwrap();
    pob.load(&pob::decode_build_code(BUILD_CODE).unwrap())
        .unwrap();

    // The gloves are Fists of Stone, whose mods show as HandWraps versions
    // that roll on no base: counted as the mods they came from, the gloves
    // have no free affix.
    let gloves = pob.craft("gloves", "Arcane Surge").unwrap();
    assert!(gloves.fists_of_stone);
    assert_eq!((gloves.free_prefixes, gloves.free_suffixes), (0, 0));
    assert_eq!(gloves.category.as_deref(), Some("armour.gloves"));
    let upgrades = pob.slot_upgrades("gloves").unwrap();
    assert_eq!((upgrades.free_prefixes, upgrades.free_suffixes), (0, 0));
    assert!(
        upgrades
            .upgrades
            .iter()
            .any(|u| u.source.as_deref() == Some("desecrated, Kurgal"))
    );

    // The desecrated Kurgal suffix rolls on gloves that aren't strength,
    // dexterity or strength/dexterity armour.
    let kurgal = gloves
        .sources
        .iter()
        .find(|s| s.id == "AbyssModGlovesKurgalSuffixArcaneSurgeOnCriticalHit")
        .unwrap();
    assert_eq!(kurgal.kind, "desecrated");
    assert_eq!(kurgal.source.as_deref(), Some("Kurgal"));
    assert_eq!(kurgal.name.as_deref(), Some("of Kurgal"));
    assert_eq!(kurgal.level, Some(65));
    assert_eq!(
        kurgal.rule.as_deref(),
        Some("gloves bases, except str_armour, dex_armour, str_dex_armour")
    );
    assert!(kurgal.bases.iter().any(|b| b == "Rope Cuffs"));
    assert!(kurgal.bases.iter().any(|b| b == "Linen Wraps"));
    assert!(!kurgal.bases.iter().any(|b| b == "Stocky Mitts"));
    assert_eq!(
        kurgal.trade_stat.as_deref(),
        Some("desecrated.stat_446027070")
    );
    assert!(!kurgal.can_take);
    assert_eq!(kurgal.why_not, ["it has no free suffix"]);

    // PoB reads it as Arcane Surge while the build has crit recently, which
    // only raises mana regeneration here.
    let value = kurgal.value.as_ref().unwrap();
    let stats: Vec<&str> = value.changes.iter().map(|c| c.stat.as_str()).collect();
    assert_eq!(stats, ["ManaRegenRecovery"]);
    assert!(value.reads[0].starts_with("Condition:ArcaneSurge (flag) while"));
    assert!(value.notes.is_empty());

    // Tiers rank by level within their group, and essences name the tier
    // they give.
    let boots = pob.craft("Boots", "to maximum Life").unwrap();
    let life: Vec<_> = boots
        .sources
        .iter()
        .filter(|s| s.kind == "tier" && s.group.as_deref() == Some("IncreasedLife"))
        .collect();
    assert_eq!(life[0].tier, Some(1));
    assert_eq!(life[0].tiers, Some(life.len() as u32));
    assert!(life.windows(2).all(|w| w[0].level >= w[1].level));
    assert!(
        boots
            .sources
            .iter()
            .any(|s| s.kind == "essence" && s.source.as_deref() == Some("Essence of the Body"))
    );

    // The same mod added with whatif, and a line taken out.
    let mods = pob
        .what_if(&WhatIfRequest {
            mods: vec![
                SlotMod::add("Gloves=12% chance to Gain Arcane Surge when you deal a Critical Hit")
                    .unwrap(),
                SlotMod::remove("Gloves=chance to blind").unwrap(),
            ],
            ..Default::default()
        })
        .unwrap();
    assert_eq!(mods.actions.len(), 2);
    assert!(mods.actions[0].starts_with("adding \"12% chance to Gain Arcane Surge"));
    let changed: Vec<&str> = mods.results[0]
        .changes
        .iter()
        .map(|c| c.stat.as_str())
        .collect();
    assert_eq!(changed, ["ManaRegenRecovery"]);
    assert!(
        pob.what_if(&WhatIfRequest {
            mods: vec![SlotMod::remove("Gloves=no such line").unwrap()],
            ..Default::default()
        })
        .unwrap_err()
        .to_string()
        .contains("no mod line")
    );

    // Without crit recently in the config, PoB counts none of it, and says so.
    pob.set_config(&["conditionCritRecently=false".parse().unwrap()])
        .unwrap();
    let gloves = pob.craft("Gloves", "Arcane Surge").unwrap();
    let value = gloves
        .sources
        .iter()
        .find_map(|s| (s.kind == "desecrated").then_some(s.value.as_ref()?))
        .unwrap();
    assert!(value.changes.is_empty());
    assert!(
        value
            .notes
            .iter()
            .any(|n| n.contains("--config \"conditionCritRecently=true\"")),
        "{:?}",
        value.notes
    );
}

#[test]
fn searches_game_data_and_build_sites() {
    let Some(pob_dir) = installed() else { return };
    let pob = Pob::start(&pob_dir).unwrap();

    let mods = pob
        .search_mods("movement speed", Some("Silk Slippers"))
        .unwrap();
    assert!(mods.iter().any(|m| m.name.as_deref() == Some("Cheetah's")));

    // Requirements per gem level, as the game shows them, not PoB's weights.
    let gems = pob.search_gems("Herald of Ash").unwrap();
    let level20 = &gems[0].levels[19];
    assert_eq!(
        (
            level20.level,
            level20.character_level,
            level20.str,
            level20.dex
        ),
        (20, 90, 157, 0)
    );
    assert_eq!(
        (gems[0].levels[0].character_level, gems[0].levels[0].str),
        (0, 0)
    );

    let uniques = pob.search_uniques("Atziri's Acuity").unwrap();
    assert!(!uniques[0].text.contains("{variant"));

    // Only the current version's lines, without the list of versions.
    let flask = pob.search_uniques("Olroth's Resolve").unwrap();
    assert!(flask[0].text.contains("Runic Ward"));
    assert!(!flask[0].text.contains("Version") && !flask[0].text.contains("Instant Recovery"));

    assert_eq!(
        pob.build_site_url("https://pobb.in/abc123")
            .unwrap()
            .as_deref(),
        Some("https://pobb.in/pob/abc123")
    );
    assert_eq!(pob.build_site_url("https://example.com/x").unwrap(), None);

    let stats = pob.trade_stats("movement speed").unwrap();
    assert_eq!(stats[0].id, "pseudo.pseudo_increased_movement_speed");
    let by_id = pob.trade_stats("explicit.stat_3372524247").unwrap();
    assert_eq!(by_id.len(), 1);
    assert!(pob.trade_stats("no such stat").unwrap().is_empty());

    // A kind first keeps to that kind, and a text matches stats with all its
    // words, in any order.
    let pseudo = pob.trade_stats("pseudo intelligence").unwrap();
    assert_eq!(pseudo[0].id, "pseudo.pseudo_total_intelligence");
    assert!(pseudo.iter().all(|s| s.kind == "pseudo"));
    let desecrated = pob.trade_stats("desecrated intelligence").unwrap();
    assert_eq!(desecrated[0].id, "desecrated.stat_328541901");
    assert_eq!(
        pob.trade_stats("resistance fire").unwrap()[0].id,
        "pseudo.pseudo_total_fire_resistance"
    );
    // A kind that has no such stat is an ordinary word.
    assert_eq!(
        pob.trade_stats("crafted modifiers").unwrap()[0].id,
        "pseudo.pseudo_number_of_crafted_mods"
    );

    // A timeless jewel's conqueror is an option of the jewel's stat, and its
    // whole id is what a search needs.
    assert_eq!(
        pob.trade_stats("Tecrod").unwrap()[0].id,
        "explicit.stat_3418580811|27"
    );

    // The site has only "increased Charges per use", and a reduction is a
    // negative value of it; a text it words that way is not negated.
    let reduced = pob.trade_stats("reduced charges per use").unwrap();
    assert_eq!(reduced[0].id, "explicit.stat_388617051");
    assert!(reduced.iter().all(|s| s.negated));
    let explicit = pob.trade_stats("explicit reduced charges per use").unwrap();
    assert_eq!(explicit[0].id, "explicit.stat_388617051");
    assert!(explicit[0].negated);
    assert!(!pob.trade_stats("increased charges per use").unwrap()[0].negated);
    assert!(!stats[0].negated);
}

/// Price checks search what sets an item's price, the way traders do, for
/// the items of the pricing session's reports.
#[test]
fn prices_items_like_a_trader() {
    let Some(pob_dir) = installed() else { return };
    let pob = Pob::start(&pob_dir).unwrap();
    let texts = |stats: &[poe2::pob::model::PriceMod]| {
        stats.iter().map(|m| m.text.clone()).collect::<Vec<_>>()
    };
    let first_query = |item: &poe2::pob::model::PriceItem, selection: &price::Selection| {
        let step = price::steps(selection, 0.1)[0];
        price::query(item, selection, "available", 0.1, step)
    };

    // +2 spell levels, crit and life stay required; mana and attributes are
    // filler, and the low tier evasion is left out.
    let amulet = pob
        .price_item(include_str!("fixtures/stellar-amulet.txt"))
        .unwrap();
    let selection = price::select(&amulet);
    assert_eq!(
        texts(&selection.key),
        [
            "+2 to Level of all Spell Skills",
            "35% increased Critical Hit Chance",
            "+118 total maximum Life"
        ]
    );
    assert_eq!(
        texts(&selection.filler),
        [
            "+10 total maximum Mana",
            "+20 total to Strength",
            "+5 total to Dexterity",
            "+5 total to Intelligence"
        ]
    );
    let steps = price::steps(&selection, 0.1);
    let key_only = steps.iter().find(|s| s.filler == 0).unwrap();
    assert_eq!(key_only.key, 3);
    let query = price::query(&amulet, &selection, "available", 0.1, *key_only);
    let required: Vec<&str> = query["query"]["stats"][0]["filters"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f["id"].as_str().unwrap())
        .collect();
    assert_eq!(
        required,
        [
            "explicit.stat_124131830",
            "explicit.stat_587431675",
            "pseudo.pseudo_total_life"
        ]
    );
    assert!(first_query(&amulet, &selection)["query"]["type"].is_null());

    // The crafted hybrid is judged whole and left out; the desecrated gain as
    // extra Chaos is a tier 1 desecrated mod and stays required.
    let staff = pob
        .price_item(include_str!("fixtures/paralysing-staff.txt"))
        .unwrap();
    let hybrid: Vec<_> = staff.mods.iter().filter(|m| m.crafted).collect();
    assert_eq!(hybrid.len(), 2);
    assert_eq!(hybrid[0].mod_ids, hybrid[1].mod_ids);
    let selection = price::select(&staff);
    assert!(
        selection
            .key
            .iter()
            .any(|m| m.text == "Gain 50% of Damage as Extra Chaos Damage")
    );
    assert!(
        selection
            .key
            .iter()
            .any(|m| m.text == "+6 to Level of all Lightning Spell Skills")
    );
    assert!(
        selection
            .key
            .iter()
            .any(|m| m.text == "Gain 58% of Damage as Extra Lightning Damage")
    );
    let crafted: Vec<&str> = selection
        .left_out
        .iter()
        .filter(|l| l.reason.starts_with("crafted"))
        .map(|l| l.text.as_str())
        .collect();
    assert_eq!(
        crafted,
        [
            "40% increased Cast Speed",
            "Gain 14% of Elemental Damage as Extra Cold Damage"
        ]
    );

    // A sceptre's base grants its skill, so its base is searched.
    let sceptre = pob
        .price_item(include_str!("fixtures/rattling-sceptre.txt"))
        .unwrap();
    assert_eq!(
        sceptre.base_skill.as_deref(),
        Some("Skeletal Warrior Minion")
    );
    let selection = price::select(&sceptre);
    assert_eq!(
        first_query(&sceptre, &selection)["query"]["type"],
        "Rattling Sceptre"
    );
    assert_eq!(texts(&selection.key).len(), 3);

    // Defences are compared at 20% quality, next to the ones the item shows;
    // a hybrid's life line shares the mod's tier.
    let mask = pob
        .price_item(include_str!("fixtures/veiled-mask.txt"))
        .unwrap();
    assert_eq!(mask.defences["ev"], 199.0);
    assert_eq!(mask.shown_defences["ev"], 166.0);
    let life = mask
        .mods
        .iter()
        .find(|m| m.text == "+22 to maximum Life")
        .unwrap();
    assert_eq!((life.tier, life.tiers), (Some(4), Some(6)));
    assert!(price::select(&mask).key.is_empty());
}

#[test]
fn compares_builds_and_guides() {
    let Some(pob_dir) = installed() else { return };
    let state = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/mobalytics-state.json"
    ))
    .unwrap();
    let pob = Pob::start(&pob_dir).unwrap();
    let xml = pob::decode_build_code(BUILD_CODE).unwrap();
    pob.load(&xml).unwrap();
    let full = pob.describe().unwrap();

    // The fixture without Dizzying Sweep and without the main skill's
    // Lightning Attunement.
    let support = xml.find(r#"nameSpec="Lightning Attunement""#).unwrap();
    let start = xml[..support].rfind("<Gem ").unwrap();
    let end = support + xml[support..].find("/>").unwrap() + 2;
    let less = format!("{}{}", &xml[..start], &xml[end..]).replacen(",1420,", ",", 1);
    pob.load(&less).unwrap();
    let less = pob.describe().unwrap();

    let diff = Diff::new(&less, &full);
    assert!(diff.class.is_none() && diff.level.is_none() && diff.items.is_empty());
    let added: Vec<_> = diff
        .passives
        .added
        .iter()
        .map(|p| (p.id, p.name.as_str(), p.kind.as_str()))
        .collect();
    assert_eq!(added, [(1420, "Dizzying Sweep", "notable")]);
    assert!(diff.passives.removed.is_empty());
    assert!(diff.skills.added.is_empty() && diff.skills.removed.is_empty());
    assert_eq!(diff.skills.supports.len(), 1);
    assert_eq!(diff.skills.supports[0].skill, "Falling Thunder");
    assert_eq!(diff.skills.supports[0].added, ["Lightning Attunement"]);
    assert!(Diff::new(&full, &full).is_empty());

    let values = pob.value_changes(&diff.value_request()).unwrap();
    let value = |key: &str| values.iter().find(|v| v.key == key).unwrap();
    assert_eq!(value("1420").impact.as_ref().unwrap().points, 1);
    let support = value("Falling Thunder/Lightning Attunement");
    // The support costs this build DPS; that it changes at all shows it applied.
    assert!(support.impact.as_ref().unwrap().dps_percent < -1.0);
    assert!(value("all").impact.is_some());
    // Valuing puts the build back as it was.
    assert!(Diff::new(&less, &pob.describe().unwrap()).is_empty());

    // A second Whirling Assault group with a support of its own, as a guide
    // socketing it in a meta gem has: the build's own group still matches.
    let skill = xml.find(r#"nameSpec="Whirling Assault""#).unwrap();
    let start = xml[..skill].rfind("<Skill ").unwrap();
    let end = skill + xml[skill..].find("</Skill>").unwrap();
    let support = xml.find(r#"nameSpec="Lightning Attunement""#).unwrap();
    let gem = &xml[xml[..support].rfind("<Gem ").unwrap()..support];
    let gem = format!(
        "{gem}{}",
        &xml[support..support + xml[support..].find("/>").unwrap() + 2]
    );
    let second = format!("{}{gem}</Skill>", &xml[start..end]);
    pob.load(&format!("{}{second}{}", &xml[..start], &xml[start..]))
        .unwrap();
    let extended = pob.describe().unwrap();
    let with_skill = extended
        .skills
        .iter()
        .filter(|g| g.gems.iter().any(|gem| gem.name == "Whirling Assault"))
        .count();
    assert_eq!(with_skill, 2);
    let two_groups = Diff::new(&full, &extended);
    assert!(two_groups.skills.supports.is_empty());
    assert!(two_groups.value_request().supports.is_empty());

    let guide = Guide::recognise(&state).unwrap().unwrap();
    let variant = &guide.variant(Some("early maps")).unwrap().build;
    let described = pob.describe_guide(variant).unwrap();
    let passive = |name: &str| described.passives.iter().find(|p| p.name == name).unwrap();
    assert_eq!(passive("Chaos Inoculation").kind, "keystone");
    assert_eq!(passive("Pure Energy").weapon_set, Some(1));
    let gems: Vec<_> = described.skills[0]
        .gems
        .iter()
        .map(|g| (g.name.as_str(), g.support))
        .collect();
    assert_eq!(gems, [("Ice Nova", false), ("Concentrated Area", true)]);
    assert_eq!(described.unresolved, ["gem nosuchgemplayer"]);

    let item = |slot: &str| described.items.iter().find(|i| i.slot == slot).unwrap();
    assert_eq!(item("Amulet").name, "The Anvil");
    assert_eq!(item("Amulet").rarity, "UNIQUE");
    assert!(item("Gloves").wishlist);
    assert!(
        item("Gloves")
            .mods
            .iter()
            .any(|m| m.ends_with("to maximum Life"))
    );
    assert_eq!(
        item("Boots").mods,
        ["+50 to maximum Life", "30% increased Movement Speed"]
    );
    assert_eq!(item("Jewel 61419").base.as_deref(), Some("Sapphire"));
    assert!(item("Jewel 61419").mods[0].ends_with("increased Spell Damage"));
    assert_eq!(item("Jewel 7960").name, "Undying Hate");

    // The build's Hollow Focus comes from its ascendancy, and PoB merges the
    // supports the build gives it into the group the passive grants.
    let focus: Vec<_> = full
        .skills
        .iter()
        .filter(|g| g.gems.iter().any(|gem| gem.name == "Hollow Focus"))
        .collect();
    assert_eq!(focus.len(), 1);
    assert!(
        focus[0]
            .gems
            .iter()
            .any(|g| g.name == "Hollow Focus" && g.granted)
    );
    assert!(focus[0].gems.iter().any(|g| g.name == "Magnified Area II"));

    let gem = |id: &str| GuideGem {
        id: id.into(),
        level: None,
    };
    let guide = pob
        .describe_guide(&GuideVariant {
            skills: vec![GuideGroup {
                gems: vec![gem("hollowfocusplayer"), gem("supportmaimplayer")],
            }],
            ..Default::default()
        })
        .unwrap();
    assert!(guide.skills[0].gems[0].granted);
    let diff = Diff::new(&full, &guide);
    assert!(!diff.skills.added.iter().any(|s| s == "Hollow Focus"));
    let focus = diff
        .skills
        .supports
        .iter()
        .find(|c| c.skill == "Hollow Focus")
        .unwrap();
    assert_eq!(focus.added, ["Maim"]);
}

#[test]
fn measures_a_waystones_mods() {
    let Some(pob_dir) = installed() else { return };
    // Real T15 waystones, as `trade search --json` gives their `itemText`.
    let lines = |text: &str| -> Vec<String> {
        text.lines()
            .skip_while(|l| !l.starts_with("Implicits:"))
            .skip(1)
            .map(str::to_string)
            .collect()
    };
    let max_res = lines(include_str!("fixtures/waystone-max-res.txt"));
    let crit = lines(include_str!("fixtures/waystone-crit.txt"));
    let pob = Pob::start(&pob_dir).unwrap();
    pob.load(&pob::decode_build_code(BUILD_CODE).unwrap())
        .unwrap();

    let found = pob.map_mods(&max_res).unwrap();
    let by_line = |line: &str| found.mods.iter().find(|m| m.line == line).unwrap();
    // Lower maximum resistances leave the resistances capped, but lower the
    // max hits of the elements.
    let res = by_line("-7% maximum Player Resistances");
    assert!(
        res.source
            .as_deref()
            .unwrap()
            .starts_with("PoB's mod parser")
    );
    assert!(
        res.reads
            .contains(&"ElementalResistMax (base -7)".to_string())
    );
    assert!(res.impact.as_ref().unwrap().max_hit_percent.unwrap() < -15.0);
    assert_eq!(res.trade_stat.as_deref(), Some("explicit.stat_3376488707"));
    // PoB's own map mod data, for a line it has.
    let curses = by_line("44% less effect of Curses on Monsters");
    assert_eq!(curses.source.as_deref(), Some("PoB's map mod Hexwarded"));
    assert_eq!(curses.reads, ["enemy CurseEffectOnSelf (more -44)"]);
    // Ground effects are not in PoB.
    let ground = by_line("Area has patches of Ignited Ground");
    assert!(ground.source.is_none() && ground.impact.is_none());
    assert!(found.together.ehp_percent < 0.0);
    // Monster life leaves PoB's numbers alone, so a note says what it does.
    let life = by_line("20% more Monster Life");
    assert_eq!(life.impact.as_ref().unwrap().dps_percent, 0.0);
    assert_eq!(life.notes, ["slower kills: enemies have 20% more life"]);
    assert!(curses.notes.is_empty() && res.notes.is_empty());

    // As does the energy shield monsters gain, read by PoB's map mod data,
    // and their life read by its mod parser; the character's own life is not.
    let pools = [
        "Monsters gain 19% of maximum Life as Extra maximum Energy Shield",
        "Monsters have 20% increased maximum Life",
        "Players have 20% less maximum Life",
    ]
    .map(String::from);
    let found = pob.map_mods(&pools).unwrap();
    let notes: Vec<&[String]> = found.mods.iter().map(|m| m.notes.as_slice()).collect();
    assert_eq!(
        notes,
        [
            &["slower kills: enemies gain 19% of their life as extra energy shield".to_string()][..],
            &["slower kills: enemies have 20% increased life".to_string()][..],
            &[][..],
        ]
    );

    let found = pob.map_mods(&crit).unwrap();
    let by_line = |line: &str| found.mods.iter().find(|m| m.line == line).unwrap();
    let recovery = by_line("Players have 39% less Recovery Rate of Life and Energy Shield");
    assert!(
        recovery.impact.as_ref().unwrap().problems[0].starts_with("life regeneration falls by 39%")
    );
    let enfeeble = by_line("Players are periodically Cursed with Enfeeble");
    assert!(enfeeble.impact.as_ref().unwrap().dps_percent < -10.0);
    let bonus = by_line("Monsters have +21% Critical Damage Bonus");
    assert_eq!(bonus.reads, ["enemy CritMultiplier (base 21)"]);
    assert!(found.together.dps_percent < -10.0);
    assert!(found.changes.iter().any(|c| c.stat == "LifeRegenRecovery"));
}

/// `<PlayerStat stat="Life" value="1754"/>` entries from the build XML.
fn player_stats(build_xml: &str) -> Vec<(String, f64)> {
    build_xml
        .lines()
        .filter_map(|line| {
            let line = line.trim().strip_prefix("<PlayerStat stat=\"")?;
            let (stat, rest) = line.split_once("\" value=\"")?;
            let (value, _) = rest.split_once('"')?;
            Some((stat.to_string(), value.parse().ok()?))
        })
        .collect()
}

/// The fixture reserving more Spirit than it has: the amulet's +43 to Spirit
/// taken out, which leaves 100, and an Arctic Armour group added after the
/// others, which reserves 30 more than the 90 of the heralds and Wind Dancer.
fn spirit_short_xml() -> String {
    let xml = pob::decode_build_code(BUILD_CODE).unwrap();
    let xml = xml.replacen("+43 to Spirit\n", "", 1);
    let end = xml.rfind("</Skill>").unwrap() + "</Skill>".len();
    let group = "\n<Skill enabled=\"true\" label=\"\"><Gem enabled=\"true\" level=\"10\" nameSpec=\"Arctic Armour\" quality=\"0\" count=\"1\"/></Skill>";
    format!("{}{group}{}", &xml[..end], &xml[end..])
}

#[test]
fn headlines_a_spirit_shortfall() {
    let Some(pob_dir) = installed() else { return };
    let pob = Pob::start(&pob_dir).unwrap();
    pob.load(&pob::decode_build_code(BUILD_CODE).unwrap())
        .unwrap();
    assert!(pob.info().unwrap().spirit_shortfall.is_none());

    pob.load(&spirit_short_xml()).unwrap();
    let info = pob.info().unwrap();
    assert_eq!(info.main_skill.as_deref(), Some("Falling Thunder"));
    let shortfall = info.spirit_shortfall.unwrap();
    assert_eq!(
        (shortfall.spirit, shortfall.reserved, shortfall.short),
        (100.0, 120.0, 20.0)
    );
    let skills: Vec<(&str, f64)> = shortfall
        .skills
        .iter()
        .map(|s| (s.name.as_str(), s.spirit))
        .collect();
    assert_eq!(
        skills,
        [
            ("Arctic Armour", 30.0),
            ("Herald of Ash", 30.0),
            ("Herald of Ice", 30.0),
            ("Wind Dancer", 30.0)
        ]
    );
}

#[test]
fn finds_the_spirit_an_item_gives() {
    let Some(pob_dir) = installed() else { return };
    let pob = Pob::start(&pob_dir).unwrap();
    pob.load(&pob::decode_build_code(BUILD_CODE).unwrap())
        .unwrap();

    let amulet = pob.slot_spirit("Amulet").unwrap();
    assert_eq!(amulet.spirit, 43.0);
    assert_eq!(amulet.rolls.as_deref(), Some("mod"));
    let boots = pob.slot_spirit("Boots").unwrap();
    assert_eq!(boots.spirit, 0.0);
    assert_eq!(boots.rolls, None);
}

#[test]
fn ranks_changes_toward_thresholds_the_build_fails() {
    let Some(pob_dir) = installed() else { return };
    let pob = Pob::start(&pob_dir).unwrap();
    pob.load(&spirit_short_xml()).unwrap();
    let what_if = |request: WhatIfRequest| {
        let mut result = pob.what_if(&request).unwrap();
        result.results.swap_remove(0)
    };

    // Freeing Spirit covers the 20 short; nothing flags it.
    let freed = what_if(WhatIfRequest {
        gems: vec!["Arctic Armour: disable".parse().unwrap()],
        ..Default::default()
    });
    assert!(freed.problems.is_empty(), "{:?}", freed.problems);
    assert_eq!(freed.thresholds.len(), 1);
    let covered = &freed.thresholds[0];
    assert_eq!(covered.keep, "SpiritUnreserved>=0");
    assert_eq!((covered.before, covered.after), (-20.0, 10.0));
    assert!(covered.fixed);

    // Less Spirit deepens the shortfall.
    let less = what_if(WhatIfRequest {
        mods: vec![SlotMod::add("Amulet=10% reduced Spirit").unwrap()],
        ..Default::default()
    });
    assert_eq!(
        less.problems,
        ["reserves 30 more Spirit than the build has, 10 more than before"]
    );
    assert!(less.thresholds.is_empty());

    // A listing with 10 Spirit closes half the gap and ranks with credit.
    let listing = &pob.evaluate_listings("Amulet", &[LISTING.into()]).unwrap()[0];
    let toward = &listing.impact.thresholds[0];
    assert!(!toward.fixed);
    assert_eq!((toward.before, toward.after), (-20.0, -10.0));
    assert!((toward.progress - 0.5).abs() < 1e-9);

    // A --keep the build fails: moving away is a problem, toward it a gain.
    pob.load(&pob::decode_build_code(BUILD_CODE).unwrap())
        .unwrap();
    let unmet = pob.set_keep(&["Life>=5000".parse().unwrap()]).unwrap();
    assert_eq!(unmet[0].keep, "Life>=5000");
    let away = what_if(WhatIfRequest {
        mods: vec![SlotMod::remove("Amulet=+73 to maximum Life").unwrap()],
        ..Default::default()
    });
    assert!(
        away.problems.iter().any(
            |p| p.starts_with("moves further from the unmet --keep Life>=5000: was 1754, now ")
        ),
        "{:?}",
        away.problems
    );
    let closer = what_if(WhatIfRequest {
        mods: vec![SlotMod::add("Amulet=+100 to maximum Life").unwrap()],
        ..Default::default()
    });
    assert!(closer.problems.is_empty(), "{:?}", closer.problems);
    assert_eq!(closer.thresholds[0].keep, "Life>=5000");
    assert!(closer.thresholds[0].progress > 0.0 && !closer.thresholds[0].fixed);
}

#[test]
fn names_the_enemy_it_calculates_against() {
    let Some(pob_dir) = installed() else { return };
    let pob = Pob::start(&pob_dir).unwrap();
    pob.load(&pob::decode_build_code(BUILD_CODE).unwrap())
        .unwrap();

    let enemy = pob.info().unwrap().enemy.unwrap();
    assert_eq!(enemy.label, "Guardian/Pinnacle Boss");
    assert!(enemy.boss && enemy.default);
    let boss_dps = pob.output().unwrap()["CombinedDPS"].as_f64().unwrap();

    pob.set_config(&["Is the enemy a Boss=No".parse().unwrap()])
        .unwrap();
    let enemy = pob.info().unwrap().enemy.unwrap();
    assert_eq!(enemy.label, "No");
    assert!(!enemy.boss && !enemy.default);
    assert!(pob.output().unwrap()["CombinedDPS"].as_f64().unwrap() > boss_dps);
}

const CHARM_JEWEL: &str = "Item Class: Jewels
Rarity: Rare
Charm Eye
Emerald
20% increased Damage while you have an active Charm";

#[test]
fn notes_that_charms_are_not_always_active() {
    let Some(pob_dir) = installed() else { return };
    let pob = Pob::start(&pob_dir).unwrap();
    let xml = pob::decode_build_code(BUILD_CODE).unwrap();
    pob.load(&xml).unwrap();
    assert!(pob.info().unwrap().charm_uptime.is_none());

    // A jewel with such a mod: PoB counts the Silver Charm as active.
    let jewel = pob
        .what_if(&WhatIfRequest {
            item: Some(CHARM_JEWEL.into()),
            slot: Some("Jewel 32763".into()),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(jewel.notes.len(), 1);
    assert!(
        jewel.notes[0].starts_with(
            "not modelled: charm uptime; PoB counts the item's \"while you have an active Charm\" mods as always on"
        ),
        "{:?}",
        jewel.notes
    );
    assert!(jewel.notes[0].contains("(Silver Charm: Used when "));

    // Listings without such mods need no note.
    assert!(pob.charm_listings(&[LISTING.into()]).unwrap().is_none());
    let charmed_listing = LISTING.replace(
        "+91 to maximum Life",
        "20% increased Damage while you have an active Charm",
    );
    let listings = pob.charm_listings(&[charmed_listing]).unwrap().unwrap();
    assert_eq!(listings.names, ["Demon Heart, Solar Amulet"]);
    assert!(listings.note.contains("PoB counts one listing's"));

    // The build with such a mod on its amulet says so in its header.
    let charmed = xml.replacen(
        "+33 to Strength\n",
        "+33 to Strength\n20% increased Damage while you have an active Charm\n",
        1,
    );
    pob.load(&charmed).unwrap();
    let uptime = pob.info().unwrap().charm_uptime.unwrap();
    assert_eq!(uptime.sources, ["Vortex Braid, Bloodstone Amulet"]);
    assert_eq!(uptime.charms[0].name, "Silver Charm");
}

#[test]
fn caps_requirements_at_the_build_attributes() {
    let Some(pob_dir) = installed() else { return };
    let pob = Pob::start(&pob_dir).unwrap();
    pob.load(&pob::decode_build_code(BUILD_CODE).unwrap())
        .unwrap();
    let query = |slot: &str| {
        pob.trade_query(&TradeQueryRequest {
            slot: slot.into(),
            by: "balanced".into(),
            status: "securable".into(),
            max_exalted: 1000.0,
            jewel_type: "Base".into(),
        })
        .unwrap()
    };

    // Armour has attribute requirements: capped at the build's own.
    let body = query("Body Armour").attributes.unwrap();
    assert_eq!((body.str, body.dex, body.int), (69, 181, 121));
    // The site would leave out every amulet under a cap, as they have none.
    assert!(query("Amulet").attributes.is_none());
}

#[test]
fn ranks_listings_without_their_charm_mods() {
    let Some(pob_dir) = installed() else { return };
    let pob = Pob::start(&pob_dir).unwrap();
    pob.load(&pob::decode_build_code(BUILD_CODE).unwrap())
        .unwrap();
    let evaluate = |body: &str| {
        pob.evaluate_listings("Amulet", &[body.into()])
            .unwrap()
            .remove(0)
    };
    let life =
        r#"{"description": "+91 to maximum Life", "hash": "stat.explicit.stat_3299347043"},"#;

    // A listing without such mods is ranked as PoB calculates it.
    assert!(evaluate(LISTING).charm.is_none());

    // With one, the ranking leaves it out, as if the line were not there,
    // and keeps PoB's number, which counts the Silver Charm as always on.
    let charmed = evaluate(&LISTING.replace(
        "+91 to maximum Life",
        "20% increased Damage while you have an active Charm",
    ));
    let without = evaluate(&LISTING.replace(life, ""));
    let charm = charmed.charm.as_ref().unwrap();
    assert_eq!(
        charm.lines,
        ["20% increased Damage while you have an active Charm"]
    );
    assert!((charmed.impact.dps_percent - without.impact.dps_percent).abs() < 1e-9);
    assert!(charm.impact.dps_percent > charmed.impact.dps_percent + 5.0);
    // The item text stays the listing's own.
    assert!(charmed.item_text.contains("while you have an active Charm"));
}

#[test]
fn names_the_smallest_spirit_reservation_for_searches() {
    let Some(pob_dir) = installed() else { return };
    let pob = Pob::start(&pob_dir).unwrap();
    pob.load(&pob::decode_build_code(BUILD_CODE).unwrap())
        .unwrap();
    assert!(pob.slot_spirit("Amulet").unwrap().smallest.is_none());

    // Four skills reserve 30 each; ties go by name, so the last is smallest.
    pob.load(&spirit_short_xml()).unwrap();
    let smallest = pob.slot_spirit("Amulet").unwrap().smallest.unwrap();
    assert_eq!(
        (smallest.name.as_str(), smallest.spirit),
        ("Wind Dancer", 30.0)
    );
}

#[test]
fn finds_what_the_build_needs_from_a_slot() {
    let Some(pob_dir) = installed() else { return };
    let pob = Pob::start(&pob_dir).unwrap();
    let xml = pob::decode_build_code(BUILD_CODE).unwrap();
    pob.load(&xml).unwrap();
    let needs = |slot: &str| -> Vec<(String, f64, String)> {
        pob.slot_needs(slot)
            .unwrap()
            .into_iter()
            .map(|n| (n.stat, n.value, n.reason))
            .collect()
    };

    // The amulet's Strength keeps the support gems usable, and its
    // lightning resistance keeps that capped.
    let amulet = needs("Amulet");
    assert_eq!(
        amulet[0],
        (
            "strength".into(),
            18.0,
            "the support gems need 35 Strength, the build has 17 without it".into()
        )
    );
    assert_eq!(amulet[1].0, "lightning resistance");
    assert_eq!(needs("Boots")[0].0, "cold resistance");
    assert!(needs("Weapon 1").is_empty());

    // Another 30 Spirit reserved: the amulet's 43 is what covers it.
    let end = xml.rfind("</Skill>").unwrap() + "</Skill>".len();
    let group = "\n<Skill enabled=\"true\" label=\"\"><Gem enabled=\"true\" level=\"10\" nameSpec=\"Arctic Armour\" quality=\"0\" count=\"1\"/></Skill>";
    pob.load(&format!("{}{group}{}", &xml[..end], &xml[end..]))
        .unwrap();
    let spirit = pob
        .slot_needs("Amulet")
        .unwrap()
        .into_iter()
        .find(|n| n.stat == "spirit")
        .unwrap();
    assert_eq!(spirit.value, 20.0);
    assert!(!spirit.filter);
    assert_eq!(
        spirit.reason,
        "the skills reserve 120 Spirit, the build has 100 without it"
    );
}

#[test]
fn judges_listing_requirements_as_whatif_does() {
    let Some(pob_dir) = installed() else { return };
    let pob = Pob::start(&pob_dir).unwrap();
    pob.load(&pob::decode_build_code(BUILD_CODE).unwrap())
        .unwrap();
    // A Chieftain Cuirass needs 80 Strength, above the build's 69; 25%
    // reduced Attribute Requirements takes it to 60.
    let listing = |suffix: &str| {
        format!(
            r#"{{"result": [{{
            "id": "cuirass",
            "listing": {{"price": {{"amount": 1, "currency": "exalted"}}, "account": {{"name": "Seller#1234"}}}},
            "item": {{
                "rarity": "Rare", "name": "Grim Shell", "typeLine": "Chieftain Cuirass", "baseType": "Chieftain Cuirass",
                "ilvl": 80,
                "explicitMods": [
                    {{"description": "+80 to maximum Life", "hash": "stat.explicit.stat_3299347043"}}{suffix}
                ]
            }}
        }}]}}"#
        )
    };
    let reduced = r#", {"description": "25% reduced Attribute Requirements", "hash": "stat.explicit.stat_3639275092"}"#;
    let evaluate = |body: String| {
        pob.evaluate_listings("Body Armour", &[body])
            .unwrap()
            .remove(0)
    };
    let whatif_problems = |item: &str| {
        pob.what_if(&WhatIfRequest {
            item: Some(item.into()),
            slot: Some("Body Armour".into()),
            ..Default::default()
        })
        .unwrap()
        .results
        .remove(0)
        .problems
    };

    let plain = evaluate(listing(""));
    assert!(!plain.meets_requirements);
    assert!(
        whatif_problems(&plain.item_text)
            .iter()
            .any(|p| p.contains("80 Strength")),
    );

    let worn = evaluate(listing(reduced));
    assert!(worn.meets_requirements, "{:?}", worn.impact.problems);
    assert!(
        !whatif_problems(&worn.item_text)
            .iter()
            .any(|p| p.contains("Strength")),
    );
}

#[test]
fn names_the_skill_without_which_spirit_is_covered() {
    let Some(pob_dir) = installed() else { return };
    let pob = Pob::start(&pob_dir).unwrap();
    pob.load(&spirit_short_xml()).unwrap();
    let short = pob.info().unwrap().spirit_shortfall.unwrap().short;
    let amulet = |spirit: f64| {
        let item = format!("Rarity: Rare\nTest Charm\nLunar Amulet\n+{spirit} to Spirit");
        pob.what_if(&WhatIfRequest {
            item: Some(item),
            slot: Some("Amulet".into()),
            ..Default::default()
        })
        .unwrap()
        .results
        .remove(0)
        .thresholds
    };
    let base = pob.slot_spirit("Amulet").unwrap().spirit;

    // Short of covering it with every skill, but enough without Wind Dancer,
    // the smallest (30).
    let close = amulet(base + short - 10.0);
    assert!(!close[0].fixed);
    assert_eq!(close[0].without.as_deref(), Some("Wind Dancer"));

    // Covering it names no skill.
    let covered = amulet(base + short);
    assert!(covered[0].fixed);
    assert!(covered[0].without.is_none());
}

#[test]
fn keeps_what_the_item_protects_the_build_with() {
    let Some(pob_dir) = installed() else { return };
    let pob = Pob::start(&pob_dir).unwrap();
    pob.load(&spirit_short_xml()).unwrap();

    // The body armour's energy shield is most of the build's; a search that
    // lowers PoB's minimum weight requires half of the item's own.
    let defence = pob
        .slot_needs("Body Armour")
        .unwrap()
        .into_iter()
        .find(|n| n.defence)
        .unwrap();
    assert_eq!((defence.stat.as_str(), defence.value), ("es", 168.0));
    assert!(defence.filter);
    assert_eq!(
        defence.reason,
        "half its 337 energy shield, which give 76% of the build's"
    );

    // Coats that cover the Spirit shortfall: one without energy shield loses
    // more than a fifth of the lowest max hit, which is a problem, so the
    // Spirit credit cannot make it best value; an energy shield base loses
    // less, which is not.
    let coat = |base: &str| {
        let body = format!(
            r#"{{"result": [{{
            "id": "coat",
            "listing": {{"price": {{"amount": 1, "currency": "exalted"}}, "account": {{"name": "Seller#1234"}}}},
            "item": {{
                "rarity": "Rare", "name": "Grim Shell", "typeLine": "{base}", "baseType": "{base}",
                "ilvl": 80,
                "explicitMods": [{{"description": "+50 to Spirit", "hash": "stat.explicit.stat_3981240776"}}]
            }}
        }}]}}"#
        );
        pob.evaluate_listings("Body Armour", &[body])
            .unwrap()
            .remove(0)
            .impact
    };
    let max_hit_problem = |impact: &poe2::pob::model::Impact| {
        impact
            .problems
            .iter()
            .find(|p| p.contains(&defence.problem))
            .cloned()
    };

    let garb = coat("Hermit Garb");
    assert!(garb.thresholds[0].fixed);
    assert!(garb.max_hit_percent.unwrap() < -20.0);
    let problem = max_hit_problem(&garb).unwrap();
    assert!(
        problem.starts_with("lowest max hit falls by more than 20%: -"),
        "{problem}"
    );

    let robe = coat("Vile Robe");
    assert!(robe.thresholds[0].fixed);
    assert!(robe.max_hit_percent.unwrap() < 0.0);
    assert_eq!(max_hit_problem(&robe), None);
}

#[test]
fn ranks_defence_by_the_worse_of_ehp_and_the_max_hit() {
    let Some(pob_dir) = installed() else { return };
    let pob = Pob::start(&pob_dir).unwrap();
    pob.load(&pob::decode_build_code(BUILD_CODE).unwrap())
        .unwrap();

    // Ring 2 without its chaos resistance: EHP falls, and the lowest max hit
    // (chaos) falls much further, which is what the ranking then counts.
    let body = r#"{"result": [{
        "id": "ring",
        "listing": {"price": {"amount": 1, "currency": "exalted"}, "account": {"name": "Seller#1234"}},
        "item": {
            "rarity": "Rare", "name": "Hate Gyre", "typeLine": "Topaz Ring", "baseType": "Topaz Ring",
            "ilvl": 81,
            "implicitMods": [{"description": "+22% to Lightning Resistance"}],
            "explicitMods": [
                {"description": "Adds 14 to 23 Cold damage to Attacks"},
                {"description": "27% increased Chaos Damage"},
                {"description": "+28 to maximum Life"},
                {"description": "+37% to Cold Resistance"},
                {"description": "Leech 6.29% of Physical Attack Damage as Mana"}
            ]
        }
    }]}"#;
    let ring = pob
        .evaluate_listings("Ring 2", &[body.into()])
        .unwrap()
        .remove(0)
        .impact;
    let max_hit = ring.max_hit_percent.unwrap();
    assert!(ring.ehp_percent < 0.0);
    assert!(max_hit < ring.ehp_percent - 5.0, "{ring:?}");

    // The rune ranking by EHP counts the worse of the two whenever the max
    // hit falls, also when EHP falls with it.
    let defence = |impact: &poe2::pob::model::Impact| match impact.max_hit_percent {
        Some(max_hit) if impact.ward.is_some() => max_hit,
        Some(max_hit) if max_hit < 0.0 => max_hit.min(impact.ehp_percent),
        _ => impact.ehp_percent,
    };
    let runes = pob
        .runes(&RunesRequest {
            slot: None,
            by: "ehp".into(),
        })
        .unwrap();
    let singles: Vec<_> = runes.slots.iter().flat_map(|s| &s.singles).collect();

    for slot in &runes.slots {
        assert!(
            slot.singles
                .windows(2)
                .all(|w| defence(&w[0].impact) >= defence(&w[1].impact)),
            "{}",
            slot.slot
        );
    }

    assert!(singles.iter().any(|c| {
        c.impact
            .max_hit_percent
            .is_some_and(|max_hit| max_hit < c.impact.ehp_percent && c.impact.ehp_percent < 0.0)
    }));
}

#[test]
fn ranks_defence_by_the_max_hit_when_runic_ward_changes() {
    let Some(pob_dir) = installed() else { return };
    let pob = Pob::start(&pob_dir).unwrap();
    pob.load(&pob::decode_build_code(BUILD_CODE).unwrap())
        .unwrap();

    // A plain rare in place of the Runeforged boots and their 50 Runic Ward:
    // EHP falls while the lowest max hit rises, and the impact says the ward
    // moved, so rankings count the max hit.
    let body = r#"{"result": [{
        "id": "boots",
        "listing": {"price": {"amount": 1, "currency": "exalted"}, "account": {"name": "Seller#1234"}},
        "item": {
            "rarity": "Rare", "name": "Gale Stride", "typeLine": "Cinched Boots", "baseType": "Cinched Boots",
            "ilvl": 80,
            "explicitMods": [
                {"description": "+280 to maximum Life"},
                {"description": "30% increased Movement Speed"},
                {"description": "+40% to Cold Resistance"}
            ]
        }
    }]}"#;
    let boots = pob
        .evaluate_listings("Boots", &[body.into()])
        .unwrap()
        .remove(0)
        .impact;
    let ward = boots.ward.as_ref().unwrap();
    assert_eq!((ward.before, ward.after), (50.0, 0.0));
    assert!(boots.ehp_percent < 0.0, "{boots:?}");
    assert!(boots.max_hit_percent.unwrap() > 0.0, "{boots:?}");

    // Ward runes in the helmet add ward while EHP falls and the lowest max
    // hit rises: the rune ranking by EHP counts their max hit.
    let runes = pob
        .runes(&RunesRequest {
            slot: Some("Helmet".into()),
            by: "ehp".into(),
        })
        .unwrap();
    let singles = &runes.slots[0].singles;
    let defence = |impact: &poe2::pob::model::Impact| match impact.max_hit_percent {
        Some(max_hit) if impact.ward.is_some() => max_hit,
        Some(max_hit) if max_hit < 0.0 => max_hit.min(impact.ehp_percent),
        _ => impact.ehp_percent,
    };

    assert!(singles.iter().any(|c| {
        c.runes.iter().any(|r| r.contains("Ward Rune"))
            && c.impact.ward.as_ref().is_some_and(|w| w.after > w.before)
            && c.impact.ehp_percent < 0.0
            && c.impact
                .max_hit_percent
                .is_some_and(|max_hit| max_hit > 0.0)
    }));
    assert!(
        singles
            .windows(2)
            .all(|w| defence(&w[0].impact) >= defence(&w[1].impact))
    );
}

/// Rare boots without movement speed, for the fixture's boots with 30%.
const SLIPPERS: &str = "Item Class: Boots
Rarity: Rare
Gale Spark
Luxurious Slippers
+120 to maximum Life
+40% to Cold Resistance";

#[test]
fn keeps_the_boots_movement_speed() {
    let Some(pob_dir) = installed() else { return };
    let pob = Pob::start(&pob_dir).unwrap();
    pob.load(&pob::decode_build_code(BUILD_CODE).unwrap())
        .unwrap();

    // Searches for boots require the 30% the fixture's boots have.
    let needs = pob.slot_needs("Boots").unwrap();
    let speed = needs
        .iter()
        .find(|n| n.stat == "movement speed")
        .expect("the boots' movement speed is a need");
    assert_eq!(speed.value, 30.0);
    assert_eq!(speed.problem, "loses movement speed");
    assert!(
        !pob.slot_needs("Gloves")
            .unwrap()
            .iter()
            .any(|n| n.stat == "movement speed")
    );

    // Boots without it are a problem wherever they are ranked, with PoB's
    // Movement Speed Modifier before and after.
    let whatif = pob
        .what_if(&WhatIfRequest {
            item: Some(SLIPPERS.into()),
            slot: Some("Boots".into()),
            ..Default::default()
        })
        .unwrap();
    let problem = whatif.results[0]
        .problems
        .iter()
        .find(|p| p.starts_with("loses movement speed: "))
        .expect("losing movement speed is a problem");
    assert!(
        problem.starts_with("loses movement speed: +31.0% to +"),
        "{problem}"
    );
    assert!(problem.contains(&speed.problem));

    let body = r#"{"result": [{
        "id": "slippers",
        "listing": {"price": {"amount": 1, "currency": "exalted"}, "account": {"name": "Seller#1234"}},
        "item": {
            "rarity": "Rare", "name": "Gale Spark", "typeLine": "Luxurious Slippers", "baseType": "Luxurious Slippers",
            "ilvl": 80,
            "explicitMods": [
                {"description": "+120 to maximum Life"},
                {"description": "+40% to Cold Resistance"}
            ]
        }
    }]}"#;
    let listing = pob
        .evaluate_listings("Boots", &[body.into()])
        .unwrap()
        .remove(0);
    assert!(
        listing
            .impact
            .problems
            .iter()
            .any(|p| p.starts_with("loses movement speed: "))
    );

    // Boots that keep it are not.
    let kept = pob
        .what_if(&WhatIfRequest {
            item: Some(format!("{SLIPPERS}\n30% increased Movement Speed")),
            slot: Some("Boots".into()),
            ..Default::default()
        })
        .unwrap();
    assert!(
        !kept.results[0]
            .problems
            .iter()
            .any(|p| p.contains("movement speed"))
    );
}

#[test]
fn shows_movement_speed_in_whatif_as_stats_does() {
    let Some(pob_dir) = installed() else { return };
    let pob = Pob::start(&pob_dir).unwrap();
    pob.load(&pob::decode_build_code(BUILD_CODE).unwrap())
        .unwrap();

    let sidebar = pob.sidebar().unwrap();
    let shown = |label: &str| {
        sidebar
            .iter()
            .find(|r| r.label.as_deref() == Some(label))
            .and_then(|r| r.value.clone())
    };
    assert_eq!(shown("Movement Speed Modifier").as_deref(), Some("+31.0%"));

    let whatif = pob
        .what_if(&WhatIfRequest {
            item: Some(SLIPPERS.into()),
            slot: Some("Boots".into()),
            ..Default::default()
        })
        .unwrap();
    let speed = whatif.results[0]
        .changes
        .iter()
        .find(|c| c.stat == "EffectiveMovementSpeedMod")
        .unwrap();
    assert_eq!(speed.label, "Movement Speed Modifier");
    assert_eq!(Some(speed.before.clone()), shown("Movement Speed Modifier"));
    assert_eq!(speed.diff, "-29.1%");
    assert_eq!(speed.after, "+1.9%");

    // Slippers with the same 30% leave it unchanged.
    let worn = pob
        .what_if(&WhatIfRequest {
            item: Some(format!("{SLIPPERS}\n30% increased Movement Speed")),
            slot: Some("Boots".into()),
            ..Default::default()
        })
        .unwrap();
    assert!(
        !worn.results[0]
            .changes
            .iter()
            .any(|c| c.stat == "EffectiveMovementSpeedMod")
    );
}

#[test]
fn gives_the_least_roll_of_each_crafted_tier() {
    let Some(pob_dir) = installed() else { return };
    let pob = Pob::start(&pob_dir).unwrap();
    pob.load(&pob::decode_build_code(BUILD_CODE).unwrap())
        .unwrap();

    // The finished item search asks for the chosen tier's low end.
    let spirit = pob.craft("Amulet", "to Spirit").unwrap();
    let best = &spirit.sources[0];
    assert_eq!(best.lines, ["+(47-50) to Spirit"]);
    assert_eq!(best.trade_min, Some(47.0));
    assert!(
        spirit
            .sources
            .iter()
            .filter(|s| s.kind == "tier")
            .all(|s| s.trade_min.is_some())
    );

    // Added damage is valued as the average of its two ends.
    let cold = pob.craft("Gloves", "Cold damage to Attacks").unwrap();
    let tier = cold
        .sources
        .iter()
        .find(|s| s.lines == ["Adds (21-24) to (32-37) Cold damage to Attacks"])
        .unwrap();
    assert_eq!(tier.trade_min, Some(26.5));
}

#[test]
fn whatif_gives_the_ward_rankings_would_count() {
    let Some(pob_dir) = installed() else { return };
    let pob = Pob::start(&pob_dir).unwrap();
    pob.load(&pob::decode_build_code(BUILD_CODE).unwrap())
        .unwrap();

    // Plain slippers in place of the Runeforged boots and their 50 ward.
    let whatif = pob
        .what_if(&WhatIfRequest {
            item: Some(SLIPPERS.into()),
            slot: Some("Boots".into()),
            ..Default::default()
        })
        .unwrap();
    let impact = whatif.results[0].impact.as_ref().unwrap();
    let ward = impact.ward.as_ref().unwrap();
    assert_eq!((ward.before, ward.after), (50.0, 0.0));
    assert!(impact.ehp_percent < 0.0, "{impact:?}");
    assert!(impact.max_hit_percent.is_some(), "{impact:?}");
    assert!(impact.problems.is_empty() && impact.thresholds.is_empty());

    // A change that leaves the ward alone has none.
    let passive = pob
        .what_if(&WhatIfRequest {
            allocate: vec!["Imbibed Power".into()],
            ..Default::default()
        })
        .unwrap();
    assert!(passive.results[0].impact.as_ref().unwrap().ward.is_none());
}

/// Whether PoB's hits survived are whole before and after a change, as the
/// rankings decide it.
fn quantised(impact: &poe2::pob::model::Impact) -> bool {
    let whole = |value: f64| (value - value.round()).abs() <= 0.01;
    impact
        .hits
        .as_ref()
        .is_some_and(|h| h.before >= 1.0 && whole(h.before) && whole(h.after))
}

/// The defence the rankings count: the lowest max hit when Runic Ward moves,
/// the hits survived are whole, or the max hit falls further than EHP.
fn ranked_defence(impact: &poe2::pob::model::Impact) -> f64 {
    match impact.max_hit_percent {
        Some(max_hit) if impact.ward.is_some() || quantised(impact) => max_hit,
        Some(max_hit) if max_hit < 0.0 => max_hit.min(impact.ehp_percent),
        _ => impact.ehp_percent,
    }
}

#[test]
fn exposes_the_hits_survived_and_ranks_the_fixture_as_before() {
    let Some(pob_dir) = installed() else { return };
    let pob = Pob::start(&pob_dir).unwrap();
    pob.load(&pob::decode_build_code(BUILD_CODE).unwrap())
        .unwrap();

    // PoB's hits survived come with every impact: 2.53 for the fixture, not
    // whole, so its rankings stay what they were.
    let tree = pob.tree_suggestions(4).unwrap();
    assert!(!tree.is_empty());

    for suggestion in &tree {
        let hits = suggestion.impact.hits.as_ref().unwrap();
        assert!((hits.before - 2.5347).abs() < 0.001, "{hits:?}");
        assert!(!quantised(&suggestion.impact), "{}", suggestion.name);
    }

    let whatif = pob
        .what_if(&WhatIfRequest {
            allocate: vec!["Imbibed Power".into()],
            ..Default::default()
        })
        .unwrap();
    let impact = whatif.results[0].impact.as_ref().unwrap();
    assert!(impact.hits.is_some() && !quantised(impact), "{impact:?}");

    // The rune ranking by EHP counts EHP, or the max hit when it falls
    // further or Runic Ward moves, as before.
    let runes = pob
        .runes(&RunesRequest {
            slot: None,
            by: "ehp".into(),
        })
        .unwrap();
    let old_rule = |impact: &poe2::pob::model::Impact| match impact.max_hit_percent {
        Some(max_hit) if impact.ward.is_some() => max_hit,
        Some(max_hit) if max_hit < 0.0 => max_hit.min(impact.ehp_percent),
        _ => impact.ehp_percent,
    };

    for slot in &runes.slots {
        assert!(slot.singles.iter().all(|c| !quantised(&c.impact)));
        assert!(
            slot.singles
                .windows(2)
                .all(|w| old_rule(&w[0].impact) >= old_rule(&w[1].impact)),
            "{}",
            slot.slot
        );
    }
}

#[test]
fn ranks_defence_by_the_max_hit_when_the_hits_survived_are_whole() {
    let Some(pob_dir) = installed() else { return };
    let pob = Pob::start(&pob_dir).unwrap();
    // The fixture with Chaos Inoculation (life 1) against weak untyped hits,
    // which evasion does not avoid: PoB's simulation runs to its iteration
    // limit and lands on whole hits, so EHP moves in steps of one hit.
    let xml = pob::decode_build_code(BUILD_CODE)
        .unwrap()
        .replacen("nodes=\"", "nodes=\"56349,", 1);
    pob.load(&xml).unwrap();
    let mut config = vec!["enemyDamageType=Untyped".parse().unwrap()];

    for kind in ["Physical", "Fire", "Cold", "Lightning", "Chaos"] {
        config.push(format!("enemy{kind}Damage=1").parse().unwrap());
    }

    pob.set_config(&config).unwrap();

    let whatif = pob
        .what_if(&WhatIfRequest {
            mods: vec![SlotMod {
                slot: "Amulet".into(),
                add: Some("48% increased maximum Energy Shield".into()),
                remove: None,
            }],
            ..Default::default()
        })
        .unwrap();
    let impact = whatif.results[0].impact.as_ref().unwrap();
    let hits = impact.hits.as_ref().unwrap();
    assert_eq!(hits.before.fract(), 0.0, "{hits:?}");
    assert_eq!(hits.after.fract(), 0.0, "{hits:?}");
    assert!(hits.after > hits.before, "{hits:?}");
    assert!(quantised(impact));
    assert!(impact.max_hit_percent.unwrap() > 0.0, "{impact:?}");

    // The rune ranking by EHP counts the max hit for every such change.
    let runes = pob
        .runes(&RunesRequest {
            slot: None,
            by: "ehp".into(),
        })
        .unwrap();
    let singles: Vec<_> = runes.slots.iter().flat_map(|s| &s.singles).collect();
    assert!(singles.iter().any(|c| quantised(&c.impact)));

    for slot in &runes.slots {
        assert!(
            slot.singles
                .windows(2)
                .all(|w| ranked_defence(&w[0].impact) >= ranked_defence(&w[1].impact)),
            "{}",
            slot.slot
        );
    }
}

#[test]
fn judges_uniques_as_trade_listings() {
    let Some(pob_dir) = installed() else { return };
    let pob = Pob::start(&pob_dir).unwrap();
    pob.load(&pob::decode_build_code(BUILD_CODE).unwrap())
        .unwrap();

    // Uniques that take much of the lowest max hit have that as a problem,
    // as listings do, next to the ones PoB's impact already names.
    let uniques = pob.uniques_for_slot("Amulet").unwrap();
    let eye = uniques
        .candidates
        .iter()
        .find(|c| c.name == "Eye of Chayula")
        .unwrap();
    assert!(
        eye.impact
            .problems
            .iter()
            .any(|p| p.starts_with("lowest max hit falls by more than 20%")),
        "{:?}",
        eye.impact
    );

    for candidate in &uniques.candidates {
        let lost = candidate
            .impact
            .max_hit_percent
            .is_some_and(|max_hit| max_hit < -20.0);
        let flagged = candidate
            .impact
            .problems
            .iter()
            .any(|p| p.starts_with("lowest max hit falls by more than 20%"));
        assert_eq!(lost, flagged, "{}: {:?}", candidate.name, candidate.impact);
    }

    // Uniques whose attributes the build lacks are marked, as listings are.
    let boots = pob.uniques_for_slot("Boots").unwrap();
    let json = serde_json::to_value(&boots.candidates).unwrap();
    assert!(
        json.as_array()
            .unwrap()
            .iter()
            .all(|c| c["meetsRequirements"].is_boolean())
    );
}

#[test]
fn says_when_the_upgraded_item_cannot_be_changed() {
    let Some(pob_dir) = installed() else { return };
    let pob = Pob::start(&pob_dir).unwrap();
    pob.load(&pob::decode_build_code(BUILD_CODE).unwrap())
        .unwrap();
    assert_eq!(pob.slot_upgrades("Amulet").unwrap().locked, None);

    // The same amulet, sanctified: `upgrades` says so, as `craft` does.
    let xml = pob::decode_build_code(BUILD_CODE).unwrap().replacen(
        "+39% to Lightning Resistance\n",
        "+39% to Lightning Resistance\nSanctified\n",
        1,
    );
    pob.load(&xml).unwrap();
    let upgrades = pob.slot_upgrades("Amulet").unwrap();
    assert_eq!(upgrades.locked.as_deref(), Some("sanctified"));
    assert!(!upgrades.corrupted);

    let craft = pob.craft("Amulet", "Spirit").unwrap();
    assert_eq!(craft.locked.as_deref(), Some("sanctified"));
}

#[test]
fn notes_config_conditions_a_candidate_depends_on() {
    let Some(pob_dir) = installed() else { return };
    let pob = Pob::start(&pob_dir).unwrap();
    pob.load(&pob::decode_build_code(BUILD_CODE).unwrap())
        .unwrap();
    let chilled = "counts only while the enemy is Chilled; the config assumes it is";
    let crit =
        "counts only with \"Have you Crit Recently\" on in PoB's config; the config assumes it is";

    // The fixture's config assumes the enemy is Chilled and Ignited, and that
    // the character has crit recently: passives and mods that count only
    // then say so, and the others do not.
    let tree = pob.tree_suggestions(8).unwrap();
    let chakra = tree
        .iter()
        .find(|s| s.name == "Chakra of Elements")
        .unwrap();
    assert_eq!(chakra.impact.conditions, [chilled]);
    assert!(tree.iter().any(|s| s.impact.conditions.is_empty()));

    let upgrades = pob.slot_upgrades("Gloves").unwrap();
    let surge = upgrades
        .upgrades
        .iter()
        .find(|u| u.text.contains("Arcane Surge"))
        .unwrap();
    assert_eq!(surge.impact.conditions, [crit]);

    let body = r#"{"result": [{
        "id": "ring",
        "listing": {"price": {"amount": 1, "currency": "exalted"}, "account": {"name": "Seller#1234"}},
        "item": {
            "rarity": "Rare", "name": "Frost Loop", "typeLine": "Topaz Ring", "baseType": "Topaz Ring",
            "ilvl": 81,
            "explicitMods": [
                {"description": "30% increased Damage with Hits against Chilled Enemies"},
                {"description": "+40% to Lightning Resistance"}
            ]
        }
    }]}"#;
    let ring = pob
        .evaluate_listings("Ring 2", &[body.into()])
        .unwrap()
        .remove(0);
    assert_eq!(ring.impact.conditions, [chilled]);

    let whatif = pob
        .what_if(&WhatIfRequest {
            mods: vec![SlotMod {
                slot: "Gloves".into(),
                add: Some("30% increased Damage with Hits against Chilled Enemies".into()),
                remove: None,
            }],
            ..Default::default()
        })
        .unwrap();
    assert_eq!(
        whatif.notes,
        [format!("part of the change {chilled}")],
        "{:?}",
        whatif.notes
    );

    // With the condition off in the config, nothing to note; PoB's numbers
    // stay what it calculates.
    pob.set_config(&["conditionEnemyChilled=false".parse().unwrap()])
        .unwrap();
    let ring = pob
        .evaluate_listings("Ring 2", &[body.into()])
        .unwrap()
        .remove(0);
    assert!(ring.impact.conditions.is_empty());
    let tree = pob.tree_suggestions(8).unwrap();
    let chakra = tree.iter().find(|s| s.name == "Chakra of Elements");
    assert!(chakra.is_none_or(|s| s.impact.conditions.is_empty()));
}

#[test]
fn the_report_carries_the_passives_config_conditions() {
    if installed().is_none() {
        return;
    }

    // The fixture's config assumes the character has been hit recently, and
    // `poe2 tree` notes the passives that count only then. The report ranks
    // the same passives, and its tree section carries the same notes.
    let fixture = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/koftespies.pob");
    let poe2 = |args: &[&str]| {
        let output = std::process::Command::new(env!("CARGO_BIN_EXE_poe2"))
            .args(args)
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        String::from_utf8(output.stdout).unwrap()
    };
    let tree = poe2(&["tree", fixture, "--distance", "4", "--limit", "8"]);
    let notes: Vec<&str> = tree
        .lines()
        .map(str::trim)
        .filter(|l| l.starts_with("counts only"))
        .collect();
    assert!(!notes.is_empty(), "{tree}");

    let dir = std::env::temp_dir().join(format!("poe2-report-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let page = dir.join("report.html");
    poe2(&["report", fixture, "--no-scan", "-o", page.to_str().unwrap()]);
    let html = std::fs::read_to_string(&page).unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
    let section = &html[html.find("id=\"tree\"").unwrap()..];
    let section = &section[..section.find("</section>").unwrap()];

    for note in notes {
        let escaped = note.replace('"', "&quot;").replace('\'', "&#39;");
        assert!(
            section.contains(&format!("<span class=\"note\">{escaped}</span>")),
            "{note} not in {section}"
        );
    }
}

#[test]
fn impacts_carry_each_types_max_hit() {
    let Some(pob_dir) = installed() else { return };
    let pob = Pob::start(&pob_dir).unwrap();
    pob.load(&pob::decode_build_code(BUILD_CODE).unwrap())
        .unwrap();

    // Every type PoB reports, and the lowest max hit's change is that of the
    // lowest type before to the lowest after.
    for suggestion in pob.tree_suggestions(4).unwrap() {
        let impact = &suggestion.impact;
        assert_eq!(impact.max_hits.len(), 5, "{impact:?}");
        let lowest = |value: fn(&poe2::pob::model::MaxHitChange) -> f64| {
            impact
                .max_hits
                .iter()
                .map(value)
                .fold(f64::INFINITY, f64::min)
        };
        let change = lowest(|m| m.after) / lowest(|m| m.before) * 100.0 - 100.0;
        assert!(
            (impact.max_hit_percent.unwrap() - change).abs() < 1e-6,
            "{}: {impact:?}",
            suggestion.name
        );
    }
}

#[test]
fn merges_a_candidates_config_conditions_into_one_note() {
    let Some(pob_dir) = installed() else { return };
    let pob = Pob::start(&pob_dir).unwrap();
    pob.load(&pob::decode_build_code(BUILD_CODE).unwrap())
        .unwrap();

    // The fixture's config assumes the enemy is Chilled and Ignited, and that
    // the character has crit recently: a ring with mods for each gets one
    // note for all of them.
    let ring = |mods: &[&str]| {
        let mods: Vec<String> = mods
            .iter()
            .map(|m| format!("{{\"description\": \"{m}\"}}"))
            .collect();
        let body = format!(
            r#"{{"result": [{{
                "id": "ring",
                "listing": {{"price": {{"amount": 1, "currency": "exalted"}}, "account": {{"name": "Seller#1234"}}}},
                "item": {{
                    "rarity": "Rare", "name": "Frost Loop", "typeLine": "Topaz Ring", "baseType": "Topaz Ring",
                    "ilvl": 81,
                    "explicitMods": [{}]
                }}
            }}]}}"#,
            mods.join(",")
        );
        pob.evaluate_listings("Ring 2", &[body])
            .unwrap()
            .remove(0)
            .impact
            .conditions
    };
    let chilled = "30% increased Damage with Hits against Chilled Enemies";
    let ignited = "30% increased Damage with Hits against Ignited Enemies";
    let crit = "10% increased Attack Speed if you've dealt a Critical Hit Recently";

    assert_eq!(
        ring(&[ignited, chilled]),
        ["counts only while the enemy is Chilled or Ignited; the config assumes both"]
    );
    assert_eq!(
        ring(&[chilled, crit, ignited]),
        [
            "counts only while the enemy is Chilled or Ignited or with \"Have you Crit Recently\" on in PoB's config; the config assumes all of them"
        ]
    );

    let whatif = pob
        .what_if(&WhatIfRequest {
            mods: vec![
                SlotMod {
                    slot: "Gloves".into(),
                    add: Some(chilled.into()),
                    remove: None,
                },
                SlotMod {
                    slot: "Gloves".into(),
                    add: Some(ignited.into()),
                    remove: None,
                },
            ],
            ..Default::default()
        })
        .unwrap();
    assert_eq!(
        whatif.notes,
        [
            "part of the change counts only while the enemy is Chilled or Ignited; the config assumes both"
        ]
    );
}
