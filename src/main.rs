mod compare;
mod craft;
mod map;
mod page;
mod report;
mod runes;
mod shop;

use std::fs;
use std::io::{self, IsTerminal, Read};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use anyhow::{Context, Result};
use clap::{Args, Parser, Subcommand, ValueEnum};
use poe2::market::{self, ExchangeType, Price, Rates};
use poe2::ninja::{self, Character};
use poe2::pob::model::{
    Attributes, ConfigSetting, GemChange, Keep, RunesRequest, SlotItem, SlotMod, SlotNeed,
    SlotRunes, SlotSpirit, TradeQueryRequest, TradeStat, WhatIfRequest,
};
use poe2::pob::{self, Pob};
use poe2::source::{LoadedBuild, Source};
use poe2::trade::price;
use poe2::trade::query::{self, Additions, Count, Filter, Require, Search, Sort, Sum};
use poe2::trade::{self, session};
use serde::Serialize;
use shop::{ItemSearch, NinjaPrice, SlotSearch};

/// Path of Exile 2 build analysis, backed by headless Path of Building.
///
/// Wherever a command takes a BUILD, it accepts a poe.ninja profile URL,
/// `account/character` (as in `Name#1234/Character`), a link to a build site
/// PoB imports from (pobb.in, poe.ninja/poe2/pob, Maxroll, ...), a file with
/// a build code or PoB XML, `-` for stdin, or a build code.
#[derive(Parser)]
#[command(version)]
struct Cli {
    /// Print JSON instead of text
    #[arg(long, global = true)]
    json: bool,
    #[command(flatten)]
    calc: Calc,
    #[command(subcommand)]
    command: Command,
}

/// How PoB calculates a build, for every command that loads one.
#[derive(Args, Default)]
struct Calc {
    /// The main skill PoB calculates, by name or a unique prefix of it
    /// (default: the build's own)
    #[arg(long, global = true)]
    skill: Option<String>,
    /// Set a PoB config option, by its var or its label in PoB's config tab, as
    /// `option=value`, e.g. "Total Resonance Count=300" (repeatable)
    #[arg(long, global = true, value_name = "OPTION=VALUE")]
    config: Vec<ConfigSetting>,
    /// A stat of PoB's output the build depends on, e.g. "CritChance>=100" or
    /// "LifeRegenRecovery>=50" (>=, <=, >, <); a change that breaks it, or
    /// moves further from one the build fails, is flagged, and trade searches
    /// leave such items out of the best value; one that meets a failed
    /// threshold or moves toward it ranks higher (repeatable)
    #[arg(long, global = true, value_name = "STAT>=N")]
    keep: Vec<Keep>,
}

impl Calc {
    fn is_empty(&self) -> bool {
        self.skill.is_none() && self.config.is_empty()
    }

    /// Apply the options to the loaded build.
    fn apply(&self, pob: &Pob) -> Result<()> {
        self.apply_skill_and_config(pob)?;

        // After the skill and config, which the thresholds are measured with.
        if !self.keep.is_empty() {
            for unmet in pob.set_keep(&self.keep)? {
                eprintln!(
                    "Note: the build does not meet --keep {} as it is ({}): changes that move further from it are flagged, and ones that meet it or move toward it rank higher",
                    unmet.keep,
                    (unmet.value * 100.0).round() / 100.0
                );
            }
        }

        Ok(())
    }

    /// The main skill and config alone, for a build that is shown but not
    /// measured against the thresholds.
    fn apply_skill_and_config(&self, pob: &Pob) -> Result<()> {
        if !self.config.is_empty() {
            pob.set_config(&self.config)?;
        }

        if let Some(skill) = &self.skill {
            pob.select_skill(skill)?;
        }

        Ok(())
    }
}

// The commands are parsed once per run, so their size does not matter.
#[allow(clippy::large_enum_variant)]
#[derive(Subcommand)]
enum Command {
    /// PoB's sidebar stats for a build
    Stats {
        /// The build: a poe.ninja URL, account/character, build site link, file, `-` or build code
        build: String,
    },
    /// What a build has: gear, skills and gems, passives, the config it sets
    /// and PoB's warnings
    Sheet {
        /// The build: a poe.ninja URL, account/character, build site link, file, `-` or build code
        build: String,
        /// Print only the item in this slot (e.g. "Gloves", "Jewel 32763") as
        /// the text `whatif --item` takes
        #[arg(long)]
        slot: Option<String>,
    },
    /// DPS of every active skill, each calculated as the main skill
    Skills {
        /// The build: a poe.ninja URL, account/character, build site link, file, `-` or build code
        build: String,
    },
    /// Stat changes from equipping items, changing runes, mods and gems, or
    /// (un)allocating passives
    ///
    /// Several changes are compared together with the unchanged build: give
    /// each item its slot as `SLOT=FILE`.
    #[command(visible_alias = "what-if")]
    Whatif {
        /// The build: a poe.ninja URL, account/character, build site link, file, `-` or build code
        build: String,
        /// Item text as copied in game with Ctrl+C, or a listing's `itemText` from
        /// `trade search --json`: a file, or `-` for stdin; `SLOT=FILE` puts it in that
        /// slot, e.g. "Ring 1=ring.txt" (repeatable)
        #[arg(long, value_name = "[SLOT=]FILE")]
        item: Vec<String>,
        /// Only compare the item in this slot (e.g. "Ring 1"), not every slot it fits
        #[arg(long, requires = "item")]
        slot: Option<String>,
        /// The runes and soul cores for the item in a slot, socket by socket, as
        /// `SLOT=NAME, NAME, ...`; "None" empties a socket, later sockets keep
        /// theirs (repeatable)
        #[arg(long, value_name = "SLOT=NAMES")]
        rune: Vec<SlotRunes>,
        /// Add a mod line to the item in a slot, as `SLOT=TEXT`, e.g.
        /// "Gloves=12% chance to Gain Arcane Surge when you deal a Critical Hit"
        /// (repeatable)
        #[arg(long, value_name = "SLOT=TEXT", value_parser = SlotMod::add)]
        add_mod: Vec<SlotMod>,
        /// Take the mod line with TEXT in it out of the item in a slot, as
        /// `SLOT=TEXT`, e.g. "Gloves=chance to Blind" (repeatable)
        #[arg(long, value_name = "SLOT=TEXT", value_parser = SlotMod::remove)]
        remove_mod: Vec<SlotMod>,
        /// A gem change in the group with a skill: "SKILL: +SUPPORT", "SKILL: -GEM",
        /// "SKILL: [GEM] level=N quality=N", "SKILL: disable" or "SKILL: enable"
        /// (repeatable)
        #[arg(long, value_name = "SKILL: CHANGE")]
        gem: Vec<GemChange>,
        /// Allocate a passive and the path to it, by name or node id (repeatable)
        #[arg(long)]
        allocate: Vec<String>,
        /// Unallocate a passive and the passives depending on it, by name or node id (repeatable)
        #[arg(long)]
        unallocate: Vec<String>,
    },
    /// What differs between two builds: class and level, passives, gems and
    /// gear; with one build, what changed on a poe.ninja character
    ///
    /// The second build can also be a Mobalytics guide saved from a browser
    /// (the page, or its `window.__PRELOADED_STATE__` as JSON), with
    /// --variant. With one build, a poe.ninja character is compared with its
    /// last different build seen: every command that loads a character saves
    /// its build.
    Diff {
        /// The build: a poe.ninja URL, account/character, build site link, file, `-` or build code
        build: String,
        /// The build to compare with, as BUILD, or a saved Mobalytics guide page or state
        other: Option<String>,
        /// The Mobalytics guide's variant, by name, a part of its name, or id
        #[arg(long, requires = "other")]
        variant: Option<String>,
        /// Value what the second build has in the first with PoB: passives,
        /// items and support gems, each on its own
        #[arg(long)]
        value: bool,
    },
    /// The best unallocated passives within reach, including their paths
    Tree {
        /// The build: a poe.ninja URL, account/character, build site link, file, `-` or build code
        build: String,
        /// What to rank by, per passive point spent
        #[arg(long, value_enum, default_value_t = Rank::Balanced)]
        by: Rank,
        /// Only consider passives at most this many points away
        #[arg(long, default_value_t = 4)]
        distance: u32,
        #[arg(long, default_value_t = 15)]
        limit: usize,
    },
    /// The mods that would help most on the item in a slot
    Upgrades {
        /// The build: a poe.ninja URL, account/character, build site link, file, `-` or build code
        build: String,
        /// The item slot, e.g. "Boots", "Ring 1", "Weapon 1"
        #[arg(long)]
        slot: String,
        /// What to rank by
        #[arg(long, value_enum, default_value_t = Rank::Balanced)]
        by: Rank,
        #[arg(long, default_value_t = 15)]
        limit: usize,
    },
    /// Buy it or craft it: every source of a mod for a slot (tiers, essences,
    /// desecration, corruption, runes), whether the equipped item can take
    /// it, PoB's value of adding it, and the cheapest finished item and
    /// crafting base on the trade site
    ///
    /// Without --no-market, it runs two trade searches (no login needed) and
    /// prices essences and Abyssal bones on poe.ninja.
    Craft {
        /// The build: a poe.ninja URL, account/character, build site link, file, `-` or build code
        build: String,
        /// The item slot, e.g. "Gloves", "Ring 1", "Weapon 1"
        #[arg(long)]
        slot: String,
        /// Text in the mod's lines, e.g. "Arcane Surge"
        #[arg(long = "mod", value_name = "TEXT")]
        query: String,
        /// Another stat both items must have, as for `trade search`, e.g.
        /// "adds physical damage to attacks" (repeatable)
        #[arg(long)]
        require: Vec<Require>,
        /// Leave out the trade searches and poe.ninja prices
        #[arg(long)]
        no_market: bool,
        #[command(flatten)]
        trade: TradeArgs,
    },
    /// What a waystone's mods do to the build: each mod and all together, with
    /// DPS, EHP, max hits and what they break
    ///
    /// PoB reads a mod with its map mod data, or with its mod parser on the
    /// line in the character's terms ("Monsters have ..." as "Nearby Enemies
    /// have ..."); the rest are listed as not modelled. With --json, `exclude`
    /// lists the dangerous mods' trade stats for waystone searches.
    Map {
        /// The build: a poe.ninja URL, account/character, build site link, file, `-` or build code
        build: String,
        /// The waystone's text as copied in game with Ctrl+C, or a listing's `itemText`
        /// from `trade search --json`: a file, or `-` for stdin
        #[arg(long)]
        item: String,
    },
    /// The build's PoB build code, for the PoB GUI's "Import from code"
    Export {
        /// The build: a poe.ninja URL, account/character, build site link, file, `-` or build code
        build: String,
    },
    /// The public characters on a poe.ninja account (`Name#1234`)
    Chars { account: String },
    /// Search item mods by text
    Mods {
        query: String,
        /// Only mods that can roll on this item base, e.g. "Silk Slippers"
        #[arg(long)]
        base: Option<String>,
    },
    /// Search skill and support gems by name or tag
    Gems { query: String },
    /// Search unique items by name or text
    Uniques {
        query: String,
        #[arg(long, default_value_t = 10)]
        limit: usize,
    },
    /// The uniques that would improve a slot, with poe.ninja prices
    UniquesFor {
        /// The build: a poe.ninja URL, account/character, build site link, file, `-` or build code
        build: String,
        /// The item slot, e.g. "Boots", "Ring 1", "Weapon 1"; a jewel socket as
        /// "Jewel <node id>", or "jewel" for an empty allocated one
        #[arg(long)]
        slot: String,
        /// The most to spend: `5` (divines), `5div`, `300ex` or `20c`
        #[arg(long)]
        budget: Option<Price>,
        /// What to rank by
        #[arg(long, value_enum, default_value_t = Rank::Balanced)]
        by: Rank,
        #[arg(long, default_value_t = 15)]
        limit: usize,
        /// The league to price in (default: the character's, or the current league)
        #[arg(long)]
        league: Option<String>,
    },
    /// The best runes, soul cores and idols for the sockets of each item, with
    /// Currency Exchange prices from poe.ninja
    ///
    /// Tries every augment PoB lets each socket take, one socket at a time,
    /// then sets for items with several sockets from the best of those. Leaves
    /// out augments past a limit PoB counts over the whole character, and
    /// those above the character's level.
    Runes {
        /// The build: a poe.ninja URL, account/character, build site link, file, `-` or build code
        build: String,
        /// Only this slot, e.g. "Weapon 1", "Body Armour", or a Martial Artist
        /// tattoo slot such as "Gloves Rune #1"
        #[arg(long)]
        slot: Option<String>,
        /// What to rank by
        #[arg(long, value_enum, default_value_t = Rank::Balanced)]
        by: Rank,
        /// How many singles and sets to show per slot
        #[arg(long, default_value_t = 5)]
        limit: usize,
        /// The league to price in (default: the character's, or the current league)
        #[arg(long)]
        league: Option<String>,
    },
    /// Trade site searches for the best items for a build (needs `trade login`)
    #[command(subcommand)]
    Trade(TradeCommand),
    /// Price check an item on the trade site, or every item a build has equipped
    ///
    /// Searches listings like the item (a unique by name; anything else by its
    /// mods at a tolerance, requiring fewer of them until enough listings match)
    /// and estimates the price from the cheapest. Needs no login.
    Price {
        /// The build whose equipped items to price: a poe.ninja URL, account/character,
        /// build site link, file, `-` or build code
        #[arg(required_unless_present = "item", conflicts_with = "item")]
        build: Option<String>,
        /// Item text as copied in game with Ctrl+C: a file, or `-` for stdin
        #[arg(long)]
        item: Option<String>,
        /// How far below the item's values a listing's mods may be, in percent
        #[arg(long, default_value_t = 10.0)]
        tolerance: f64,
        /// Which listings to include
        #[arg(long, value_enum, default_value_t = Status::Available)]
        status: Status,
        /// How many of the cheapest listings to fetch per item
        #[arg(long, default_value_t = 10)]
        fetch: usize,
        /// The league (default: the character's, or the current league)
        #[arg(long)]
        league: Option<String>,
        /// Open the search on the trade site (with --item)
        #[arg(long, requires = "item")]
        open: bool,
    },
    /// Currency Exchange prices from poe.ninja: currency, runes, soul cores,
    /// gems, omens and the rest
    Prices {
        /// Only items whose name contains this; without --type, every type is searched
        name: Option<String>,
        /// What to price: currency (the default), fragments, abyssal-bones, uncut-gems,
        /// lineage-gems, essences, soul-cores, idols, runes, omens, expedition,
        /// liquid-emotions, catalysts or verisium
        #[arg(long = "type", value_parser = ExchangeType::find)]
        kind: Option<&'static ExchangeType>,
        /// The league (default: the current challenge league)
        #[arg(long)]
        league: Option<String>,
        /// How many to show per type
        #[arg(long, default_value_t = 20)]
        limit: usize,
    },
    /// A shareable HTML page: top moves, key stats and PoB's assumptions,
    /// warnings, the upgrade plan from a trade scan, passives and your notes
    ///
    /// Everything on it comes from PoB, the trade site and poe.ninja; only
    /// --notes comes from you. Without --scan, it runs `trade scan` first,
    /// which takes minutes and needs `trade login`.
    Report {
        /// The build: a poe.ninja URL, account/character, build site link, file, `-` or build code
        build: String,
        /// Where to write the page
        #[arg(short, long)]
        output: PathBuf,
        /// A saved `trade scan --json` to take the listings from, instead of scanning
        #[arg(long, conflicts_with_all = ["slot", "no_scan"])]
        scan: Option<String>,
        /// Leave out the trade scan: no listings, only passives among the moves
        #[arg(long)]
        no_scan: bool,
        /// A slot to scan (repeatable; default: the ones `trade scan` searches)
        #[arg(long, visible_alias = "slots")]
        slot: Vec<String>,
        /// Notes in markdown for the page: a file, or `-` for stdin
        #[arg(long)]
        notes: Option<String>,
        #[command(flatten)]
        trade: TradeArgs,
    },
}

#[allow(clippy::large_enum_variant)]
#[derive(Subcommand)]
enum TradeCommand {
    /// Store your pathofexile.com session (the POESESSID cookie), read from stdin
    Login,
    /// Check whether the stored session still works
    Status,
    /// Delete the stored session
    Logout,
    /// Find the best value items for a slot: PoB weights the search, then
    /// calculates every listing it fetches
    ///
    /// Without --slot, finds the cheapest listings of a unique, gem, rune,
    /// soul core or other item by --name (or a base by --base, or a category
    /// by --filter, such as category=map.waystone), with poe.ninja's price
    /// next to them, and each listing's properties and mods; the build is then
    /// optional and only sets the league and the level to wear it.
    ///
    /// Stats are given by their trade site text or id (see `trade stats`).
    Search {
        /// The build: a poe.ninja URL, account/character, build site link, file, `-` or build code
        #[arg(required_unless_present_any = ["name", "base", "filter"])]
        build: Option<String>,
        /// The item slot, e.g. "Boots", "Ring 1", "Weapon 1"; a jewel socket as
        /// "Jewel <node id>", or "jewel" for an empty allocated one
        #[arg(long, requires = "build")]
        slot: Option<String>,
        #[command(flatten)]
        trade: TradeArgs,
        /// Search for a unique by name instead of PoB's weighted search; without
        /// --slot, also a gem, rune, soul core or anything else by its name
        #[arg(long)]
        name: Option<String>,
        /// Search for an item base, e.g. "Silk Slippers", instead of PoB's weighted search
        #[arg(long)]
        base: Option<String>,
        /// The jewels to search for in a jewel socket
        #[arg(long, value_enum, default_value_t = JewelType::Base)]
        jewel_type: JewelType,
        /// A stat the item must have, as `stat=min`, `stat=min..max`, `stat=..max` or
        /// `stat` for any value, e.g. "movement speed=25" or a timeless jewel's
        /// conqueror, "Tecrod" (repeatable)
        #[arg(long)]
        require: Vec<Require>,
        /// A stat the item must not have (repeatable)
        #[arg(long)]
        exclude: Vec<String>,
        /// At least N of some stats, as `N: stat, stat, ...` (repeatable)
        #[arg(long)]
        count: Vec<Count>,
        /// A weighted sum of stats with an optional minimum, as `[min:] stat=weight, ...`,
        /// e.g. "60: fire resistance=1, cold resistance=1" (repeatable)
        #[arg(long)]
        sum: Vec<Sum>,
        /// An item filter, as `name=value` or `name=min..max`, e.g. ilvl=80, es=150..,
        /// rune_sockets=2, corrupted=false, indexed=1week, rarity=any, map_tier=15,
        /// category=map.tablet (repeatable)
        #[arg(long)]
        filter: Vec<Filter>,
        /// Which listings come first, and so get calculated: pob (PoB's weighted sum,
        /// the default), price (cheapest; the default for --name and --base),
        /// sum:N (the Nth --sum) or stat:TEXT
        #[arg(long)]
        sort: Option<Sort>,
        /// The minimum for PoB's weighted sum (default: half of what the current item scores)
        #[arg(long)]
        min_weight: Option<f64>,
        /// Trade site query JSON to merge into the search: a file, or `-` for stdin
        #[arg(long)]
        query: Option<String>,
        /// Print the search's query instead of running it
        #[arg(long)]
        show_query: bool,
        /// Open the search on the trade site
        #[arg(long)]
        open: bool,
    },
    /// The best value upgrades across the gear slots: one weighted search per slot
    Scan {
        /// The build: a poe.ninja URL, account/character, build site link, file, `-` or build code
        build: String,
        /// A slot to search (repeatable; default: weapons, armour, jewellery and belt)
        #[arg(long)]
        slot: Vec<String>,
        #[command(flatten)]
        trade: TradeArgs,
    },
    /// Look up trade site stats by text, for the stats in `trade search`
    Stats {
        query: String,
        #[arg(long, default_value_t = 20)]
        limit: usize,
    },
}

/// What every trade search takes.
#[derive(Args)]
struct TradeArgs {
    /// The most to spend: `5` (divines), `5div`, `300ex` or `20c`
    #[arg(long)]
    budget: Option<Price>,
    /// What to optimise for
    #[arg(long, value_enum, default_value_t = Rank::Balanced)]
    by: Rank,
    /// Which listings to include
    #[arg(long, value_enum, default_value_t = Status::Available)]
    status: Status,
    /// How many of the best matching listings to calculate with PoB, per
    /// search; with a --budget, up to twice as many are fetched to make up
    /// those over it at poe.ninja's rates
    #[arg(long, default_value_t = 30)]
    fetch: usize,
    /// The league (default: the character's, or the current league)
    #[arg(long)]
    league: Option<String>,
}

/// The slots `trade scan` searches by default.
const SCAN_SLOTS: &[&str] = &[
    "Weapon 1",
    "Weapon 2",
    "Helmet",
    "Body Armour",
    "Gloves",
    "Boots",
    "Amulet",
    "Ring 1",
    "Ring 2",
    "Belt",
];

#[derive(Clone, Copy, ValueEnum)]
enum JewelType {
    /// Jewels without a radius
    Base,
    /// Radius jewels, such as Time-Lost ones
    Radius,
}

/// What a trade search looks for.
enum Target {
    /// PoB's weighted search, with the jewel type for a jewel socket.
    Weighted(JewelType),
    /// A unique by name, an item base, or both.
    Item {
        name: Option<String>,
        base: Option<String>,
    },
}

#[derive(Clone, Copy, ValueEnum)]
enum Status {
    /// Instant buyout only
    Securable,
    /// Instant buyout, or a seller who is online
    Available,
    /// Sellers who are online
    Online,
    /// Every listing
    Any,
}

#[derive(Clone, Copy, ValueEnum)]
pub enum Rank {
    /// DPS and defence percentage changes added together (defence: half EHP,
    /// half the average max hit)
    Balanced,
    Dps,
    /// Defence alone: half EHP, half the average max hit
    Ehp,
}

fn main() -> Result<()> {
    // Exit quietly when the reader goes away (`poe2 ... | head`) instead of
    // panicking on the failed write.
    #[cfg(unix)]
    unsafe {
        libc::signal(libc::SIGPIPE, libc::SIG_DFL);
    }

    let cli = Cli::parse();
    let json = cli.json;
    let calc = cli.calc;

    match cli.command {
        Command::Stats { build } => {
            let (pob, loaded) = open(&build, &calc)?;
            let info = pob.info()?;
            let warnings = pob.warnings()?;

            if json {
                let stats = pob.output()?;
                return print_build_json(
                    &serde_json::json!({ "build": info, "warnings": warnings, "stats": stats }),
                    loaded.character.as_ref(),
                );
            }

            report::header(&info, loaded.character.as_ref());
            report::warnings(&warnings, &info);
            report::sidebar(&pob.sidebar()?);
        }
        Command::Sheet { build, slot } => {
            let (pob, loaded) = open(&build, &calc)?;
            let sheet = pob.sheet()?;

            if let Some(slot) = slot {
                let mut items = sheet.items.iter().chain(&sheet.jewels);
                let Some(item) = items.find(|i| i.slot.eq_ignore_ascii_case(&slot)) else {
                    let slots: Vec<&str> = sheet
                        .items
                        .iter()
                        .chain(&sheet.jewels)
                        .map(|i| i.slot.as_str())
                        .collect();
                    anyhow::bail!(
                        "no item in '{slot}'; the build has items in {}",
                        slots.join(", ")
                    );
                };

                if json {
                    return print_build_json(item, loaded.character.as_ref());
                }

                println!("{}", item.text);
                return Ok(());
            }

            if json {
                return print_build_json(&sheet, loaded.character.as_ref());
            }

            report::header(&sheet.build, loaded.character.as_ref());
            report::sheet(&sheet);
        }
        Command::Skills { build } => {
            let (pob, loaded) = open(&build, &calc)?;
            let skills = pob.skills()?;

            if json {
                return print_json(&skills);
            }

            report::header(&pob.info()?, loaded.character.as_ref());
            report::skills(skills);
        }
        Command::Whatif {
            build,
            item,
            slot,
            allocate,
            unallocate,
            rune,
            add_mod,
            remove_mod,
            gem,
        } => {
            let items: Vec<(Option<String>, String)> =
                item.iter().map(|arg| slot_and_file(arg)).collect();
            let stdin =
                items.iter().filter(|(_, path)| path == "-").count() + usize::from(build == "-");

            if stdin > 1 {
                anyhow::bail!("only one of the build and the items can come from stdin");
            }

            let mut items = items
                .into_iter()
                .map(|(slot, path)| Ok((slot, read_input(&path).map(item_text)?)))
                .collect::<Result<Vec<_>>>()?;
            let mut request = WhatIfRequest {
                runes: rune,
                mods: remove_mod.into_iter().chain(add_mod).collect(),
                gems: gem,
                allocate,
                unallocate,
                ..Default::default()
            };

            // One item alone is compared in every slot it fits, or in the one
            // given; with other changes, each item needs its slot.
            if items.len() == 1
                && request.runes.is_empty()
                && request.mods.is_empty()
                && request.gems.is_empty()
            {
                let (item_slot, text) = items.remove(0);

                if item_slot.is_some() && slot.is_some() {
                    anyhow::bail!("give the item's slot once, with --slot or as SLOT=FILE");
                }

                request.item = Some(text);
                request.slot = item_slot.or(slot);
            } else {
                // --slot is the slot of a single item given without one.
                if let Some(slot) = slot {
                    match items.as_mut_slice() {
                        [(item_slot @ None, _)] => *item_slot = Some(slot),
                        _ => anyhow::bail!(
                            "--slot goes with a single --item; with several, give each item as SLOT=FILE"
                        ),
                    }
                }

                for (item_slot, item) in items {
                    let slot = item_slot.context(
                        "with other changes, give each item its slot as --item \"SLOT=FILE\"",
                    )?;
                    request.items.push(SlotItem { slot, item });
                }
            }

            if request.item.is_none()
                && request.items.is_empty()
                && request.runes.is_empty()
                && request.mods.is_empty()
                && request.gems.is_empty()
                && request.allocate.is_empty()
                && request.unallocate.is_empty()
            {
                anyhow::bail!(
                    "nothing to compare: pass --item, --rune, --add-mod, --remove-mod, --gem, --allocate or --unallocate"
                );
            }

            let (pob, loaded) = open(&build, &calc)?;
            let result = pob.what_if(&request)?;

            if json {
                return print_build_json(&result, loaded.character.as_ref());
            }

            report::header(&pob.info()?, loaded.character.as_ref());
            report::what_if(&result);
        }
        Command::Diff {
            build,
            other,
            variant,
            value,
        } => compare::run(
            &build,
            other.as_deref(),
            variant.as_deref(),
            value,
            json,
            &calc,
        )?,
        Command::Tree {
            build,
            by,
            distance,
            limit,
        } => {
            let (pob, loaded) = open(&build, &calc)?;
            let mut suggestions = pob.tree_suggestions(distance)?;
            suggestions.retain(|s| report::score(&s.impact, by) > 0.0);
            report::rank_by_score(
                &mut suggestions,
                |s| report::score(&s.impact, by),
                |s| &s.impact,
            );
            suggestions.truncate(limit);

            if json {
                return print_json(&suggestions);
            }

            report::header(&pob.info()?, loaded.character.as_ref());
            report::tree(&suggestions, by);
        }
        Command::Upgrades {
            build,
            slot,
            by,
            limit,
        } => {
            let (pob, loaded) = open(&build, &calc)?;
            let mut upgrades = pob.slot_upgrades(&slot)?;
            upgrades
                .upgrades
                .retain(|u| report::score(&u.impact, by) > 0.0);
            report::rank_by_score(
                &mut upgrades.upgrades,
                |u| report::score(&u.impact, by),
                |u| &u.impact,
            );
            upgrades.upgrades.truncate(limit);

            if json {
                return print_build_json(&upgrades, loaded.character.as_ref());
            }

            report::header(&pob.info()?, loaded.character.as_ref());
            report::upgrades(&upgrades, by);
        }
        Command::Map { build, item } => {
            // Read before PoB starts, which changes the working directory.
            let lines = map::mod_lines(&item_text(read_input(&item)?));

            if lines.is_empty() {
                anyhow::bail!(
                    "{item} has no mod lines; paste the waystone's text copied with Ctrl+C"
                );
            }

            let (pob, loaded) = open(&build, &calc)?;
            let mut found = pob.map_mods(&lines)?;
            let exclude = map::judge(&mut found);

            if json {
                return print_build_json(
                    &serde_json::json!({ "map": found, "exclude": exclude }),
                    loaded.character.as_ref(),
                );
            }

            report::header(&pob.info()?, loaded.character.as_ref());
            map::print(&found, &exclude);
        }
        Command::Craft {
            build,
            slot,
            query,
            require,
            no_market,
            trade,
        } => {
            let (pob, loaded) = open(&build, &calc)?;
            let found = pob.craft(&slot, &query)?;
            let market = if no_market {
                None
            } else {
                let market = TradeMarket::new(&trade, loaded.character.as_ref())?;
                let found = craft::market(&pob, &found, &require, &trade, &market)?;
                Some((found, market.rates))
            };

            if json {
                return print_build_json(
                    &serde_json::json!({ "craft": found, "market": market.as_ref().map(|m| &m.0) }),
                    loaded.character.as_ref(),
                );
            }

            report::header(&pob.info()?, loaded.character.as_ref());
            craft::report(
                &found,
                &query,
                market.as_ref().map(|(m, rates)| (m, rates)),
                trade.by,
            );
        }
        Command::Export { build } => {
            // The code alone goes to stdout, to be copied or piped.
            let snapshot_note = |character: &Character| {
                if let Some(line) = report::snapshot_line(character) {
                    eprintln!("{line}");
                }
            };

            // A chosen skill or config only exists once PoB has the build.
            if !calc.is_empty() {
                let (pob, loaded) = open(&build, &calc)?;

                if let Some(character) = &loaded.character {
                    snapshot_note(character);
                }

                println!("{}", pob::encode_build_code(&pob.save()?)?);
                return Ok(());
            }

            let source = Source::read(&build)?;

            if let Source::Profile(reference) = &source {
                let character = ninja::fetch_character(reference)?;
                snapshot_note(&character);
                println!("{}", character.path_of_building_export);
                return Ok(());
            }

            let pob = Pob::start(&pob::ensure_installed()?)?;
            let loaded = source.fetch(&pob)?;

            if let Some(character) = &loaded.character {
                snapshot_note(character);
            }

            println!("{}", pob::encode_build_code(&loaded.xml)?);
        }
        Command::Chars { account } => {
            let characters = ninja::list_characters(&account)?;

            if json {
                return print_json(&characters);
            }

            report::characters(&account, &characters);
        }
        Command::Mods { query, base } => {
            let pob = Pob::start(&pob::ensure_installed()?)?;
            let mods = pob.search_mods(&query, base.as_deref())?;

            if json {
                return print_json(&mods);
            }

            report::mods(mods);
        }
        Command::Gems { query } => {
            let pob = Pob::start(&pob::ensure_installed()?)?;
            let gems = pob.search_gems(&query)?;

            if json {
                return print_json(&gems);
            }

            report::gems(gems);
        }
        Command::Uniques { query, limit } => {
            let pob = Pob::start(&pob::ensure_installed()?)?;
            let mut uniques = pob.search_uniques(&query)?;
            uniques.sort_by(|a, b| a.name.cmp(&b.name));

            if json {
                return print_json(&uniques);
            }

            report::uniques(&uniques, limit);
        }
        Command::UniquesFor {
            build,
            slot,
            budget,
            by,
            limit,
            league,
        } => {
            let (pob, loaded) = open(&build, &calc)?;
            let league = shop::league(league, loaded.character.as_ref())?;
            let rates = market::currency_rates(&league)?;
            let budget = shop::budget_in_divines(budget.as_ref(), &rates)?;
            let info = pob.info()?;
            let slot = pob.uniques_for_slot(&slot)?;
            let prices = market::unique_prices(&league)?;
            let uniques =
                shop::rank_uniques(slot.candidates, &prices, budget, info.level, by, limit);

            if json {
                return print_json(&uniques);
            }

            report::header(&info, loaded.character.as_ref());
            report::uniques_for(&slot.slot, &league, &uniques, &rates, by);
        }
        Command::Runes {
            build,
            slot,
            by,
            limit,
            league,
        } => {
            let (pob, loaded) = open(&build, &calc)?;
            let info = pob.info()?;
            let found = pob.runes(&RunesRequest {
                slot,
                by: rank_id(by).into(),
            })?;
            let league = shop::league(league, loaded.character.as_ref())?;
            let prices = runes::prices(&league, &found)?;
            let level = found.level;
            let slots = runes::rank(found, &prices, by, limit);

            if json {
                return print_build_json(
                    &serde_json::json!({ "league": league, "slots": slots }),
                    loaded.character.as_ref(),
                );
            }

            let rates = market::currency_rates(&league)?;
            report::header(&info, loaded.character.as_ref());
            runes::print(&slots, level, &league, &rates, by);
        }
        Command::Trade(command) => trade_command(command, json, &calc)?,
        Command::Price {
            build,
            item,
            tolerance,
            status,
            fetch,
            league,
            open,
        } => {
            let (character, items) = match (build, item) {
                (Some(build), _) => {
                    let (pob, loaded) = self::open(&build, &calc)?;

                    // Pricing takes a while; say first which build it prices.
                    if !json {
                        report::header(&pob.info()?, loaded.character.as_ref());
                    }

                    (loaded.character, pob.equipped_for_price()?)
                }
                (None, Some(path)) => {
                    // Read before PoB starts, which changes the working directory.
                    let text = item_text(read_input(&path)?);
                    let pob = Pob::start(&pob::ensure_installed()?)?;
                    (None, vec![pob.price_item(&text)?])
                }
                (None, None) => unreachable!("clap requires a build or --item"),
            };
            let league = shop::league(league, character.as_ref())?;
            let rates = market::currency_rates(&league)?;
            let uniques = if items.iter().any(|i| i.unique) {
                market::unique_prices(&league)?
            } else {
                Vec::new()
            };
            let client = trade::Client::new()?;
            let mut checks = Vec::new();

            let whole_build = items.len() > 1;
            let mut failed = Vec::new();

            for item in items {
                let (slot, name) = (item.slot.clone(), item.name.clone());
                let result = price::check(
                    &client,
                    &league,
                    &rates,
                    item,
                    status_id(status),
                    tolerance / 100.0,
                    fetch,
                );
                // One item the site refuses to search does not stop pricing the rest.
                let mut check = match result {
                    Err(error) if whole_build && error.is::<trade::TooComplex>() => {
                        failed.push(serde_json::json!({ "slot": slot, "name": name, "reason": error.to_string() }));
                        continue;
                    }
                    result => result?,
                };

                if check.item.unique {
                    check.ninja =
                        market::unique_price(&uniques, &check.item.name, &check.item.base)
                            .map(|p| p.divines);
                }

                checks.push(check);
            }

            if open {
                open::that(&checks[0].url)
                    .with_context(|| format!("cannot open {}", checks[0].url))?;
            }

            if json {
                return print_build_json(
                    &serde_json::json!({ "league": league, "items": checks, "failed": failed }),
                    character.as_ref(),
                );
            }

            report::price_checks(&checks, &failed, &league, &rates);
        }
        Command::Prices {
            name,
            kind,
            league,
            limit,
        } => {
            let league = league.map_or_else(market::current_league, Ok)?;
            let rates = market::currency_rates(&league)?;
            let kinds = match (kind, &name) {
                (Some(kind), _) => vec![kind],
                (None, Some(_)) => market::EXCHANGE_TYPES.iter().collect(),
                (None, None) => vec![&market::EXCHANGE_TYPES[0]],
            };
            let mut groups = Vec::new();

            for kind in kinds {
                // The rates also have the divine orb, which is the unit.
                let mut prices = if *kind == market::EXCHANGE_TYPES[0] {
                    rates.currencies.clone()
                } else {
                    market::exchange_prices(&league, kind)?
                };

                if let Some(name) = &name {
                    prices.retain(|p| market::fold(&p.name).contains(&market::fold(name)));
                }

                if !prices.is_empty() {
                    groups.push((kind, prices));
                }
            }

            if json {
                let currencies: Vec<_> = groups
                    .iter()
                    .flat_map(|(kind, prices)| {
                        prices.iter().map(|price| {
                            serde_json::json!({
                                "type": kind.name(),
                                "id": price.id,
                                "name": price.name,
                                "divines": price.divines,
                            })
                        })
                    })
                    .collect();
                return print_json(
                    &serde_json::json!({ "league": league, "currencies": currencies }),
                );
            }

            report::prices(&league, &groups, &rates, name.as_deref(), limit);
        }
        Command::Report {
            build,
            output,
            scan,
            no_scan,
            slot,
            notes,
            trade,
        } => {
            // Read and resolve files before PoB starts, which changes the
            // working directory.
            let notes = notes.map(|path| read_input(&path)).transpose()?;
            let saved = scan.map(|path| page::Scan::read(&path)).transpose()?;
            let output = std::path::absolute(&output)
                .with_context(|| format!("cannot write to {}", output.display()))?;
            let (pob, loaded) = open(&build, &calc)?;
            report::header(&pob.info()?, loaded.character.as_ref());

            let scan = match (saved, no_scan) {
                (_, true) => None,
                (Some(mut scan), false) => {
                    if trade.budget.is_some() {
                        let rates = market::currency_rates(&scan.league)?;
                        let budget = shop::budget_in_divines(trade.budget.as_ref(), &rates)?;
                        scan.limit_to(budget.expect("a budget was given"));
                    }

                    Some(scan)
                }
                (None, false) => {
                    let market = TradeMarket::new(&trade, loaded.character.as_ref())?;
                    let slots = scan_slots(slot);
                    let (found, skipped) = market.scan(&pob, &slots, &trade)?;
                    Some(page::Scan::from_searches(
                        market.league,
                        market.budget,
                        found,
                        skipped,
                        SystemTime::now(),
                    ))
                }
            };
            let html = page::gather(&pob, &build, &loaded, scan, notes, trade.by)?.render();
            fs::write(&output, html)
                .with_context(|| format!("cannot write {}", output.display()))?;
            println!("Wrote {}", output.display());
        }
    }

    Ok(())
}

fn trade_command(command: TradeCommand, json: bool, calc: &Calc) -> Result<()> {
    match command {
        TradeCommand::Login => {
            let input = if io::stdin().is_terminal() {
                rpassword::prompt_password("Paste your POESESSID cookie: ")?
            } else {
                read_input("-")?
            };
            let value = session::normalise(&input)?;

            if !trade::Client::with_session(Some(value.clone())).session_valid()? {
                anyhow::bail!(
                    "pathofexile.com did not accept this session; log in again and copy a fresh POESESSID"
                );
            }

            session::save(&value)?;
            println!("Logged in. The session is stored for trade searches.");
        }
        TradeCommand::Status => {
            let client = trade::Client::new()?;

            if !client.has_session() {
                println!("Not logged in: run `poe2 trade login`.");
            } else if client.session_valid()? {
                println!("Logged in; the session works.");
            } else {
                println!("The stored session expired: run `poe2 trade login`.");
            }
        }
        TradeCommand::Logout => {
            if session::delete()? {
                println!("Deleted the stored session.");
            } else {
                println!("No session was stored.");
            }
        }
        TradeCommand::Search {
            build,
            slot,
            trade,
            name,
            base,
            jewel_type,
            require,
            exclude,
            count,
            sum,
            filter,
            sort,
            min_weight,
            query,
            show_query,
            open,
        } => {
            let raw = query
                .map(|path| -> Result<serde_json::Value> {
                    serde_json::from_str(&read_input(&path)?)
                        .with_context(|| format!("{path} is not JSON"))
                })
                .transpose()?;
            let additions = Additions {
                require,
                exclude,
                count,
                sum,
                filter,
                sort,
                min_weight,
                raw,
            };

            // Without a slot there is nothing to calculate, so no build is needed.
            let Some(slot) = slot else {
                let (pob, market, search, ninja) =
                    item_search_query(build.as_deref(), calc, name, base, &trade, &additions)?;

                if show_query {
                    return print_json(&search.query);
                }

                let client = trade::Client::new()?;
                let found = market.find(&pob, &client, search, ninja, trade.fetch)?;

                if open {
                    open::that(&found.url).with_context(|| format!("cannot open {}", found.url))?;
                }

                if json {
                    return print_json(
                        &serde_json::json!({ "league": market.league, "url": found.url, "search": found }),
                    );
                }

                report::item_search(&found, &market.league, &market.rates);
                return Ok(());
            };

            let build = build.context("a search for a slot needs a build")?;
            let (pob, loaded) = self::open(&build, calc)?;
            let market = TradeMarket::new(&trade, loaded.character.as_ref())?;
            let target = if name.is_some() || base.is_some() {
                Target::Item { name, base }
            } else {
                Target::Weighted(jewel_type)
            };
            let search = market.query(&pob, &slot, &trade, &target, &additions)?;

            if show_query {
                return print_json(&search.1.query);
            }

            // Searching takes a while; say first which build it searches for.
            if !json {
                report::header(&pob.info()?, loaded.character.as_ref());
            }

            let client = trade::Client::new()?;
            let mut found = market.search(&pob, &client, search, trade.by, trade.fetch)?;

            if let Target::Item { name: Some(_), .. } = &target {
                let item = &found.search.query["query"];
                found.ninja = market.unique_price(
                    item["name"].as_str().unwrap_or_default(),
                    item["type"].as_str().unwrap_or_default(),
                )?;
            }

            if open {
                open::that(&found.url).with_context(|| format!("cannot open {}", found.url))?;
            }

            if json {
                return print_build_json(
                    &serde_json::json!({ "league": market.league, "url": found.url, "search": found }),
                    loaded.character.as_ref(),
                );
            }

            report::trade_search(&found, &market.league, &market.rates, trade.by);
        }
        TradeCommand::Scan { build, slot, trade } => {
            let slots = scan_slots(slot);
            let (pob, loaded) = open(&build, calc)?;
            let market = TradeMarket::new(&trade, loaded.character.as_ref())?;

            // The scan takes minutes; say first which build it scans for.
            if !json {
                report::header(&pob.info()?, loaded.character.as_ref());
            }

            let (found, skipped) = market.scan(&pob, &slots, &trade)?;

            if json {
                let skipped: Vec<_> = skipped
                    .iter()
                    .map(|(slot, reason)| serde_json::json!({ "slot": slot, "reason": reason }))
                    .collect();
                // `report --scan` shows when the listings were fetched and
                // the budget they were found within.
                return print_build_json(
                    &serde_json::json!({
                        "league": market.league,
                        "budget": market.budget,
                        "fetched": ninja::format_utc(SystemTime::now()),
                        "searches": found,
                        "skipped": skipped,
                    }),
                    loaded.character.as_ref(),
                );
            }

            report::trade_scan(
                &found,
                &skipped,
                &market.league,
                &market.rates,
                market.budget,
                trade.by,
            );
        }
        TradeCommand::Stats { query, limit } => {
            let pob = Pob::start(&pob::ensure_installed()?)?;
            let stats = pob.trade_stats(&query)?;

            if json {
                return print_json(&stats);
            }

            report::trade_stats(&stats, limit);
        }
    }

    Ok(())
}

/// Prices and the budget for trade searches in one league.
struct TradeMarket {
    league: String,
    rates: Rates,
    /// In divines.
    budget: Option<f64>,
}

impl TradeMarket {
    fn new(trade: &TradeArgs, character: Option<&Character>) -> Result<Self> {
        let league = shop::league(trade.league.clone(), character)?;
        let rates = market::currency_rates(&league)?;
        let budget = shop::budget_in_divines(trade.budget.as_ref(), &rates)?;
        Ok(Self {
            league,
            rates,
            budget,
        })
    }

    /// The query for a slot, PoB's weighted one or one by name or base, with
    /// the user's additions.
    fn query(
        &self,
        pob: &Pob,
        slot: &str,
        trade: &TradeArgs,
        target: &Target,
        additions: &Additions,
    ) -> Result<(String, Search)> {
        let slot = pob.trade_slot(slot)?;
        let max_exalted = self.max_exalted()?;
        let resolve = |text: &str| resolve_stat(pob, text);

        let search = match target {
            Target::Weighted(jewel_type) => {
                let generated = pob.trade_query(&TradeQueryRequest {
                    slot: slot.clone(),
                    by: rank_id(trade.by).into(),
                    status: status_id(trade.status).into(),
                    max_exalted,
                    jewel_type: jewel_type_id(*jewel_type).into(),
                })?;
                let needs = pob.slot_needs(&slot)?;
                let (additions, spirit) = spirit_additions(pob, &slot, additions)?;
                let (additions, defence) =
                    keep_defence(&needs, pob_min_weight(&generated.query)?, &slot, &additions)?;
                let (additions, speed) = keep_movement_speed(&needs, &slot, &additions)?;
                let (additions, caps) = cap_requirements(generated.attributes, &additions)?;
                let mut search = additions.apply(&generated.query, generated.weights, resolve)?;
                search.notes.extend(spirit);
                search.notes.extend(defence);
                search.notes.extend(speed);
                search.notes.extend(caps);
                search
            }
            Target::Item { name, base } => {
                let unique = name.as_deref().map(|n| pob.find_unique(n)).transpose()?;

                if let (Some(unique), Some(base)) = (&unique, base)
                    && !unique.base.eq_ignore_ascii_case(base)
                {
                    anyhow::bail!("{} is a {}, not a {base}", unique.name, unique.base);
                }

                let query = query::item_query(
                    status_id(trade.status),
                    unique.as_ref().map(|u| u.name.as_str()),
                    unique.as_ref().map(|u| u.base.as_str()).or(base.as_deref()),
                    max_exalted,
                    Some(pob.info()?.level),
                );
                additions.apply(&query, Vec::new(), resolve)?
            }
        };
        Ok((slot, search))
    }

    /// PoB's weighted search for each slot, calculated. A slot PoB cannot
    /// search is skipped with the reason; a failing search stops the scan.
    #[allow(clippy::type_complexity)]
    fn scan(
        &self,
        pob: &Pob,
        slots: &[String],
        trade: &TradeArgs,
    ) -> Result<(Vec<SlotSearch>, Vec<(String, String)>)> {
        let client = trade::Client::new()?;
        let mut found = Vec::new();
        let mut skipped = Vec::new();
        let started = Instant::now();

        for (done, slot) in slots.iter().enumerate() {
            // The rate limits make a scan take minutes.
            eprintln!(
                "{}",
                scan_progress(slot, done, slots.len(), started.elapsed())
            );
            let target = Target::Weighted(JewelType::Base);

            match self.query(pob, slot, trade, &target, &Additions::default()) {
                Ok(search) => {
                    found.push(self.search(pob, &client, search, trade.by, trade.fetch)?)
                }
                Err(error) => skipped.push((slot.clone(), error.to_string())),
            }
        }

        Ok((found, skipped))
    }

    /// Run a search, then calculate and rank the best matches it finds.
    fn search(
        &self,
        pob: &Pob,
        client: &trade::Client,
        (slot, mut search): (String, Search),
        by: Rank,
        fetch: usize,
    ) -> Result<SlotSearch> {
        // What a search costs the site depends on its stats and groups, so a
        // search it finds too complex is retried with fewer of PoB's weights.
        let result = loop {
            match client.search(&self.league, &search.query) {
                Err(error) if error.is::<trade::TooComplex>() && search.weights.len() > 1 => {
                    search.keep_weights(search.weights.len() * 2 / 3);
                }
                result => break result,
            }
        };
        let result = result.map_err(|error| {
            if client.has_session() {
                error
            } else {
                error.context("weighted searches need a session: run `poe2 trade login`")
            }
        })?;
        let mut fetched = fetch.min(result.result.len());
        let mut bodies = client.fetch(&result.id, &result.result[..fetched])?;

        // The site's price filter converts at its own rates, so some of the
        // listings can be over the budget at poe.ninja's; more are fetched to
        // rank as many within it.
        while let Some(budget) = self.budget {
            let within = price::offers(&bodies, &self.rates, &self.league)?
                .iter()
                .filter(|o| o.divines.is_some_and(|d| d <= budget))
                .count();
            let more = top_up(within, fetch, fetched, result.result.len());

            if more == 0 {
                break;
            }

            bodies.extend(client.fetch(&result.id, &result.result[fetched..fetched + more])?);
            fetched += more;
        }

        let evaluated = pob.evaluate_listings(&slot, &bodies)?;
        let calculated = evaluated.len();
        let mut listings = shop::rank_listings(evaluated, &self.rates, self.budget, by);

        // Each such listing is marked where it is listed.
        if let Some(charmed) = pob.charm_listings(&bodies)? {
            search.notes.push(charm_listings_note(&charmed.note));
        }

        let urls = trade::listing_urls(&self.league, &bodies);

        for listing in &mut listings {
            listing.url = urls.get(&listing.listing.id).cloned();
        }

        Ok(SlotSearch {
            url: trade::search_url(&self.league, &result.id),
            needs: pob.slot_needs(&slot)?,
            slot,
            total: result.total(),
            search,
            listings,
            fetched: trade::listing_count(&bodies),
            calculated,
            ninja: None,
        })
    }

    /// Run a search without a slot and fetch its cheapest listings, each with
    /// PoB's item text for `whatif` and `map`. The site converts prices at its
    /// own rates, so listings over the budget at poe.ninja's rates are left
    /// out here.
    fn find(
        &self,
        pob: &Pob,
        client: &trade::Client,
        search: Search,
        ninja: Option<NinjaPrice>,
        fetch: usize,
    ) -> Result<ItemSearch> {
        let result = client.search(&self.league, &search.query)?;
        let ids: Vec<String> = result.result.iter().take(fetch).cloned().collect();
        let bodies = if ids.is_empty() {
            Vec::new()
        } else {
            client.fetch(&result.id, &ids)?
        };
        let texts = pob.listing_texts(&bodies)?;
        let mut offers = price::offers(&bodies, &self.rates, &self.league)?;

        for offer in &mut offers {
            offer.item_text = offer.id.as_ref().and_then(|id| texts.get(id).cloned());
        }

        offers.retain(|o| match (self.budget, o.divines) {
            (Some(budget), Some(divines)) => divines <= budget,
            (Some(_), None) => false,
            (None, _) => true,
        });
        // Sorted by a sum or a stat, the site's order is the one asked for.
        if search.by_price() {
            offers.sort_by(|a, b| {
                let price = |o: &price::Offer| o.divines.unwrap_or(f64::INFINITY);
                price(a).total_cmp(&price(b))
            });
        } else {
            price::cheapest_among_ties(&mut offers);
        }

        Ok(ItemSearch {
            url: trade::search_url(&self.league, &result.id),
            total: result.total(),
            search,
            offers,
            ninja,
        })
    }

    /// The largest price to search for, in exalted orbs.
    fn max_exalted(&self) -> Result<f64> {
        let exalted = self
            .rates
            .divines("exalted")
            .context("poe.ninja has no exalted orb rate")?;
        // Without a budget, a very high cap still leaves out unpriced listings.
        Ok(self.budget.map_or(1e7, |divines| divines / exalted))
    }

    /// poe.ninja's price for a unique, from its trade listings.
    fn unique_price(&self, name: &str, base: &str) -> Result<Option<NinjaPrice>> {
        let prices = market::unique_prices(&self.league)?;
        Ok(
            market::unique_price(&prices, name, base).map(|p| NinjaPrice {
                divines: p.divines,
                exchange: None,
            }),
        )
    }
}

/// How many more listings a search fetches when `within` of the `fetched`
/// are within the budget: enough to make up `fetch`, in whole fetch requests
/// of 10 listings, up to twice `fetch` in all and the listings the search
/// found. Twice keeps the rate limits' wait to about as long again, and a
/// budget that cuts more than half is one the site's rates are far from.
fn top_up(within: usize, fetch: usize, fetched: usize, found: usize) -> usize {
    let missing = fetch.saturating_sub(within);
    let limit = (fetch * 2).min(found).saturating_sub(fetched);
    (missing.div_ceil(10) * 10).min(limit)
}

/// The note on the fetched listings with "while you have an active Charm"
/// mods: how many, and that they are ranked without them and marked.
fn charm_listings_note(note: &str) -> String {
    format!("{note}; they are ranked without those mods, marked \"active-Charm mods not ranked\"")
}

/// For a build short on Spirit, a weighted search in a slot whose items can
/// have Spirit requires enough of it to cover the shortfall, and drops PoB's
/// minimum weight. PoB calculates the reserving skills as running with or
/// without the Spirit, so Spirit earns no weight, and the minimum leaves out
/// nearly every item that has it. The note says what was done, or, when the
/// user set the minimum, the flags that would do it. The user's own Spirit
/// requirement or filter replaces all of this.
fn spirit_additions(
    pob: &Pob,
    slot: &str,
    additions: &Additions,
) -> Result<(Additions, Option<String>)> {
    match pob.info()?.spirit_shortfall {
        Some(shortfall) => cover_spirit(shortfall.short, &pob.slot_spirit(slot)?, slot, additions),
        None => Ok((additions.clone(), None)),
    }
}

/// `spirit_additions` for a build `short` of Spirit, with the item in the slot.
fn cover_spirit(
    short: f64,
    item: &SlotSpirit,
    slot: &str,
    additions: &Additions,
) -> Result<(Additions, Option<String>)> {
    let mut additions = additions.clone();
    let own = additions
        .require
        .iter()
        .any(|r| r.stat.to_lowercase().contains("spirit"))
        || additions
            .filter
            .iter()
            .any(|f| f.text.trim().to_lowercase().starts_with("spirit"));
    let Some(rolls) = item.rolls.as_deref().filter(|_| !own) else {
        return Ok((additions, None));
    };
    let mut short_text = if item.spirit > 0.0 {
        format!(
            "The build is {} Spirit short and the {slot} gives {}",
            report::thousands(short),
            report::thousands(item.spirit)
        )
    } else {
        format!("The build is {} Spirit short", report::thousands(short))
    };
    // Dropping the smallest reservation lowers what an item must give. The
    // search requires only what is left then, so items that close most of
    // the gap surface too, and the partial credit ranks those that close
    // all of it first. When dropping it covers the shortfall on its own, the
    // search keeps looking for items that let the build keep every skill.
    let mut lowered = false;
    let target = match &item.smallest {
        Some(skill) if skill.spirit < short => {
            short_text.push_str(&format!(
                "; dropping {} ({}), its smallest Spirit skill, leaves it {} short",
                skill.name,
                report::thousands(skill.spirit),
                report::thousands(short - skill.spirit)
            ));
            lowered = true;
            short - skill.spirit
        }
        Some(skill) => {
            short_text.push_str(&format!(
                "; dropping {} ({}), its smallest Spirit skill, covers that",
                skill.name,
                report::thousands(skill.spirit)
            ));
            short
        }
        None => short,
    };
    let need = (item.spirit + target).ceil();
    let short = short_text;
    let (flag, value) = if rolls == "property" {
        (format!("--filter spirit={need}"), format!("spirit={need}"))
    } else {
        (
            format!("--require \"spirit={need}\""),
            format!("spirit={need}"),
        )
    };

    if additions.min_weight.is_some() {
        return Ok((
            additions,
            Some(format!(
                "{short}: add {flag} --min-weight 0 to search items that cover it; PoB gives Spirit no weight"
            )),
        ));
    }

    if rolls == "property" {
        additions.filter.push(value.parse()?);
    } else {
        additions.require.push(value.parse()?);
    }

    additions.min_weight = Some(0.0);
    let (more, what) = if lowered {
        (", and listings with more rank higher", "even that")
    } else {
        ("", "the shortfall")
    };
    Ok((
        additions,
        Some(format!(
            "{short}, so this search requires Spirit {need} ({flag}){more}; if nothing matches, no single item covers {what}. PoB gives Spirit no weight, so the search takes any PoB weight; your own --min-weight or Spirit requirement replaces both"
        )),
    ))
}

/// The minimum PoB's query sets for its weighted sum.
fn pob_min_weight(query: &str) -> Result<Option<f64>> {
    let query: serde_json::Value =
        serde_json::from_str(query).context("PoB generated an invalid query")?;
    Ok(query["query"]["stats"][0]["value"]["min"].as_f64())
}

/// A weighted search whose minimum weight is below PoB's (for Spirit, or the
/// user's own) lets in items that give up what the slot's item protects the
/// build with, as the minimum no longer asks for what PoB weighs. So it
/// requires half the item's main defence (see `mainDefence` in `api.lua`),
/// the requirement the rejected listings' hint gives. The user's own filter
/// or requirement on that defence replaces it.
fn keep_defence(
    needs: &[SlotNeed],
    pob_min: Option<f64>,
    slot: &str,
    additions: &Additions,
) -> Result<(Additions, Option<String>)> {
    let mut additions = additions.clone();
    let lowered = matches!((additions.min_weight, pob_min), (Some(min), Some(pob)) if min < pob);
    let Some(need) = needs.iter().find(|n| n.defence).filter(|_| lowered) else {
        return Ok((additions, None));
    };
    let value = format!("{}={}", need.stat, need.value);
    // "maximum life" is found by "life" too.
    let word = need.stat.rsplit(' ').next().unwrap_or(&need.stat);
    let (own, flag) = if need.filter {
        (
            additions.filter.iter().any(|f| f.id() == need.stat),
            format!("--filter {value}"),
        )
    } else {
        (
            additions
                .require
                .iter()
                .any(|r| r.stat.to_lowercase().contains(word)),
            format!("--require \"{value}\""),
        )
    };

    if own {
        return Ok((additions, None));
    }

    if need.filter {
        additions.filter.push(value.parse()?);
    } else {
        additions.require.push(value.parse()?);
    }

    Ok((
        additions,
        Some(format!(
            "Below PoB's minimum weight, listings need not keep what the {slot} protects the build with, so this search requires {flag} ({}); your own {} {} replaces it",
            need.reason,
            if need.filter { "--filter" } else { "--require" },
            if need.filter {
                need.stat.as_str()
            } else {
                word
            }
        )),
    ))
}

/// A weighted search for boots with movement speed requires as much of it
/// (see `slotNeeds` in `api.lua`): PoB gives it no weight, so the search
/// would find boots without it, and players never want to lose it. The
/// user's own movement speed requirement replaces it.
fn keep_movement_speed(
    needs: &[SlotNeed],
    slot: &str,
    additions: &Additions,
) -> Result<(Additions, Option<String>)> {
    let mut additions = additions.clone();
    let Some(need) = needs.iter().find(|n| n.stat == "movement speed") else {
        return Ok((additions, None));
    };
    let own = additions
        .require
        .iter()
        .any(|r| r.stat.to_lowercase().contains("movement speed"));

    if own {
        return Ok((additions, None));
    }

    let value = format!("{}={}", need.stat, need.value);
    additions.require.push(value.parse()?);
    Ok((
        additions,
        Some(format!(
            "PoB gives movement speed no weight, so this search keeps what the {slot} give, {}: --require \"{value}\"; your own movement speed requirement replaces it",
            need.reason
        )),
    ))
}

/// A weighted search requires at most the build's attributes (for a slot
/// whose items have attribute requirements), as an item's own attributes
/// never meet its requirements: items the build cannot wear otherwise fill
/// the fetched listings, above all when the minimum weight is low. The
/// user's own `--filter str=...` replaces that attribute's cap.
fn cap_requirements(
    attributes: Option<Attributes>,
    additions: &Additions,
) -> Result<(Additions, Option<String>)> {
    let mut additions = additions.clone();
    let Some(attributes) = attributes else {
        return Ok((additions, None));
    };
    let mut capped = Vec::new();

    for (id, name, value) in [
        ("str", "Strength", attributes.str),
        ("dex", "Dexterity", attributes.dex),
        ("int", "Intelligence", attributes.int),
    ] {
        if additions.filter.iter().any(|f| f.id() == id) {
            continue;
        }

        additions.filter.push(format!("{id}=..{value}").parse()?);
        capped.push((id, format!("{value} {name}")));
    }

    let example = match capped.first() {
        Some((id, _)) => format!("--filter {id}=..N"),
        None => return Ok((additions, None)),
    };
    let names: Vec<String> = capped.into_iter().map(|(_, name)| name).collect();
    let names = match names.split_last() {
        Some((last, rest)) if !rest.is_empty() => format!("{} and {last}", rest.join(", ")),
        _ => names.join(""),
    };
    Ok((
        additions,
        Some(format!(
            "Listings need at most the build's {names}, as it cannot wear items that need more; {example} replaces a cap"
        )),
    ))
}

/// The query for a search by name or base without a slot, and poe.ninja's
/// price for what it finds. A name is a unique's when PoB knows one, else
/// an item poe.ninja prices on the Currency Exchange (a gem, rune, soul core,
/// ...), whose exact name the site needs; else it is searched as written.
fn item_search_query(
    build: Option<&str>,
    calc: &Calc,
    name: Option<String>,
    base: Option<String>,
    trade: &TradeArgs,
    additions: &Additions,
) -> Result<(Pob, TradeMarket, Search, Option<NinjaPrice>)> {
    if name.is_none() && base.is_none() && !additions.filter.iter().any(Filter::is_category) {
        anyhow::bail!(
            "pass --slot for PoB's weighted search, or --name, --base or --filter category=... to search without one"
        );
    }

    let (pob, character, level) = match build {
        Some(build) => {
            let (pob, loaded) = open(build, calc)?;
            let level = pob.info()?.level;
            (pob, loaded.character, Some(level))
        }
        None => (Pob::start(&pob::ensure_installed()?)?, None, None),
    };
    let market = TradeMarket::new(trade, character.as_ref())?;
    let unique = name.as_deref().and_then(|n| pob.find_unique(n).ok());
    let (item_name, item_type, ninja) = match (unique, name) {
        (Some(unique), _) => {
            if let Some(base) = &base
                && !unique.base.eq_ignore_ascii_case(base)
            {
                anyhow::bail!("{} is a {}, not a {base}", unique.name, unique.base);
            }

            let ninja = market.unique_price(&unique.name, &unique.base)?;
            (Some(unique.name), Some(unique.base), ninja)
        }
        (None, Some(name)) => {
            if base.is_some() {
                anyhow::bail!("'{name}' is not a unique, so it has no base to search with");
            }

            match market::find_exchange(&market.league, &name)? {
                Some((kind, price)) => {
                    let ninja = NinjaPrice {
                        divines: price.divines,
                        exchange: Some(kind.title),
                    };
                    (None, Some(price.name), Some(ninja))
                }
                None => (None, Some(name), None),
            }
        }
        (None, None) => (None, base, None),
    };
    let query = query::item_query(
        status_id(trade.status),
        item_name.as_deref(),
        item_type.as_deref(),
        market.max_exalted()?,
        level,
    );
    let search = additions.apply(&query, Vec::new(), |text| resolve_stat(&pob, text))?;
    Ok((pob, market, search, ninja))
}

/// The trade stats a text finds. Stats can share a text: two "+# to Spirit"
/// stats come from different mods, and an item with either will do.
fn resolve_stat(pob: &Pob, text: &str) -> Result<Vec<TradeStat>> {
    let stats = pob.trade_stats(text)?;
    let best = stats
        .first()
        .with_context(|| format!("no trade site stat matches '{text}'"))?;
    Ok(stats
        .iter()
        .filter(|s| s.text == best.text && s.kind == best.kind)
        .cloned()
        .collect())
}

/// The slots to scan: the ones given, else the gear slots.
fn scan_slots(given: Vec<String>) -> Vec<String> {
    if given.is_empty() {
        SCAN_SLOTS.iter().map(|s| s.to_string()).collect()
    } else {
        given
    }
}

/// Where a `trade scan` is: the slot it searches, and the time left judged by
/// the slots done so far.
fn scan_progress(slot: &str, done: usize, total: usize, elapsed: Duration) -> String {
    let mut line = format!("Searching {slot}, slot {} of {total}", done + 1);

    if done > 0 {
        let left = elapsed.as_secs_f64() / done as f64 * (total - done) as f64;
        let left = if left < 60.0 {
            format!("{left:.0}s")
        } else {
            format!("{:.0} min", left / 60.0)
        };
        line.push_str(&format!(", about {left} left"));
    }

    line
}

fn rank_id(rank: Rank) -> &'static str {
    match rank {
        Rank::Balanced => "balanced",
        Rank::Dps => "dps",
        Rank::Ehp => "ehp",
    }
}

fn jewel_type_id(jewel_type: JewelType) -> &'static str {
    match jewel_type {
        JewelType::Base => "Base",
        JewelType::Radius => "Radius",
    }
}

fn status_id(status: Status) -> &'static str {
    match status {
        Status::Securable => "securable",
        Status::Available => "available",
        Status::Online => "online",
        Status::Any => "any",
    }
}

/// Read the build source, start PoB and load the build into it, with the
/// main skill and config the user chose.
fn open(build: &str, calc: &Calc) -> Result<(Pob, LoadedBuild)> {
    let source = Source::read(build)?;
    let pob = Pob::start(&pob::ensure_installed()?)?;
    let loaded = source.fetch(&pob)?;
    pob.load(&loaded.xml)?;
    calc.apply(&pob)?;
    Ok((pob, loaded))
}

/// A file's contents, or stdin for `-`.
fn read_input(path: &str) -> Result<String> {
    if path == "-" {
        let mut text = String::new();
        io::stdin().read_to_string(&mut text)?;
        return Ok(text);
    }

    fs::read_to_string(path).with_context(|| format!("cannot read {path}"))
}

/// An `--item` as its slot, if it names one as `SLOT=FILE`, and its file. A
/// file that exists is taken whole, even when its name has a `=`.
fn slot_and_file(arg: &str) -> (Option<String>, String) {
    if arg != "-"
        && !Path::new(arg).exists()
        && let Some((slot, path)) = arg.split_once('=')
    {
        return (Some(slot.trim().into()), path.trim().into());
    }

    (None, arg.into())
}

/// Item text as given, or out of the JSON a script may hand over instead:
/// `jq` without `-r` writes a listing's `itemText` as a JSON string, and a
/// listing from `trade search --json` holds it as `itemText`.
fn item_text(input: String) -> String {
    match serde_json::from_str(input.trim()) {
        Ok(serde_json::Value::String(text)) => text,
        Ok(serde_json::Value::Object(listing)) => match listing.get("itemText") {
            Some(serde_json::Value::String(text)) => text.clone(),
            _ => input,
        },
        _ => input,
    }
}

fn print_json(value: &impl Serialize) -> Result<()> {
    println!("{}", serde_json::to_string_pretty(value)?);
    Ok(())
}

/// A build command's JSON object, and how old poe.ninja's snapshot is when
/// the build came from there. Other sources have none.
#[derive(Serialize)]
struct WithSnapshot<'a, T> {
    #[serde(flatten)]
    value: &'a T,
    #[serde(skip_serializing_if = "Option::is_none")]
    snapshot: Option<ninja::Snapshot>,
}

fn print_build_json<T: Serialize>(value: &T, character: Option<&Character>) -> Result<()> {
    print_json(&WithSnapshot {
        value,
        snapshot: character.map(|c| c.snapshot(SystemTime::now())),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(args: &[&str]) -> Result<Cli, clap::Error> {
        Cli::try_parse_from(std::iter::once("poe2").chain(args.iter().copied()))
    }

    #[test]
    fn searches_need_a_slot_and_build_or_a_name() {
        let search = |args: &[&str]| match parse(args).map(|cli| cli.command) {
            Ok(Command::Trade(TradeCommand::Search {
                build, slot, name, ..
            })) => Ok((build, slot, name)),
            Ok(_) => unreachable!("not a search"),
            Err(error) => Err(error.kind()),
        };

        assert_eq!(
            search(&["trade", "search", "--name", "Oisín's Oath"]),
            Ok((None, None, Some("Oisín's Oath".into())))
        );
        assert_eq!(
            search(&["trade", "search", "b", "--slot", "Boots"]),
            Ok((Some("b".into()), Some("Boots".into()), None))
        );
        assert!(search(&["trade", "search", "--slot", "Boots", "--name", "x"]).is_err());
        assert!(search(&["trade", "search"]).is_err());
    }

    #[test]
    fn every_build_command_takes_a_skill_and_config() {
        let calc = |args: &[&str]| parse(args).map(|cli| (cli.calc.skill, cli.calc.config));

        assert_eq!(
            calc(&[
                "stats",
                "b",
                "--skill",
                "Whirling Assault",
                "--config",
                "Total Resonance Count=300",
                "--config",
                "conditionEnemyShocked=true",
            ])
            .unwrap(),
            (
                Some("Whirling Assault".into()),
                vec![
                    ConfigSetting {
                        key: "Total Resonance Count".into(),
                        value: "300".into(),
                    },
                    ConfigSetting {
                        key: "conditionEnemyShocked".into(),
                        value: "true".into(),
                    },
                ]
            )
        );
        assert_eq!(
            calc(&["trade", "scan", "b", "--skill", "gale"]).unwrap().0,
            Some("gale".into())
        );
        assert!(calc(&["stats", "b"]).unwrap().1.is_empty());
        assert!(calc(&["stats", "b", "--config", "shocked"]).is_err());
    }

    #[test]
    fn build_json_says_how_old_a_ninja_snapshot_is() {
        let character: Character = serde_json::from_value(serde_json::json!({
            "name": "Character",
            "level": 82,
            "class": "Monk",
            "league": "Standard",
            "pathOfBuildingExport": "",
            "updatedUtc": "2026-09-25T23:26:13.939421Z",
            "lastCheckedUtc": "2026-09-26T01:11:24.431146Z",
        }))
        .unwrap();
        let stats = serde_json::json!({ "build": {}, "stats": {} });
        let json = |character: Option<&Character>| {
            serde_json::to_value(WithSnapshot {
                value: &stats,
                snapshot: character.map(|c| c.snapshot(SystemTime::now())),
            })
            .unwrap()
        };

        let from_ninja = json(Some(&character));
        assert_eq!(from_ninja["stats"], serde_json::json!({}));
        assert_eq!(
            from_ninja["snapshot"]["checked"],
            "2026-09-26T01:11:24.431146Z"
        );
        assert!(from_ninja["snapshot"]["updatedMinutesAgo"].is_u64());
        assert_eq!(json(None), stats);
    }

    #[test]
    fn items_name_their_slot_unless_they_are_a_file() {
        assert_eq!(
            slot_and_file("Ring 1 = ring.txt"),
            (Some("Ring 1".into()), "ring.txt".into())
        );
        assert_eq!(slot_and_file("ring.txt"), (None, "ring.txt".into()));
        assert_eq!(slot_and_file("-"), (None, "-".into()));
    }

    #[test]
    fn reads_item_text_out_of_json() {
        let text = "Rarity: Rare\nDemon Heart\nSolar Amulet\n{desecrated}+13 to Dexterity";
        assert_eq!(item_text(text.into()), text);

        // As `jq` without `-r` writes `itemText`, and a whole listing.
        let quoted = serde_json::to_string(text).unwrap() + "\n";
        assert_eq!(item_text(quoted), text);
        let listing = serde_json::json!({ "id": "abc", "itemText": text }).to_string();
        assert_eq!(item_text(listing), text);
    }

    #[test]
    fn estimates_the_time_a_scan_has_left() {
        assert_eq!(
            scan_progress("Boots", 0, 10, Duration::ZERO),
            "Searching Boots, slot 1 of 10"
        );
        assert_eq!(
            scan_progress("Gloves", 2, 10, Duration::from_secs(60)),
            "Searching Gloves, slot 3 of 10, about 4 min left"
        );
        assert_eq!(
            scan_progress("Belt", 9, 10, Duration::from_secs(270)),
            "Searching Belt, slot 10 of 10, about 30s left"
        );
    }

    #[test]
    fn prices_take_an_exchange_type() {
        let Command::Prices { name, kind, .. } =
            parse(&["prices", "--type", "soul cores", "atziri"])
                .unwrap()
                .command
        else {
            unreachable!("not prices");
        };

        assert_eq!(kind.map(|k| k.id), Some("SoulCores"));
        assert_eq!(name.as_deref(), Some("atziri"));
        assert!(parse(&["prices", "--type", "maps"]).is_err());
    }

    #[test]
    fn searches_spirit_for_a_build_short_of_it() {
        let item = |spirit, rolls: Option<&str>| SlotSpirit {
            spirit,
            rolls: rolls.map(Into::into),
            smallest: None,
        };
        let none = Additions::default();

        // An amulet giving 43: the new one needs that and the 20 short.
        let (amulet, note) = cover_spirit(20.0, &item(43.0, Some("mod")), "Amulet", &none).unwrap();
        assert_eq!(amulet.require.len(), 1);
        assert_eq!(amulet.require[0].stat, "spirit");
        assert_eq!(amulet.require[0].range.min, Some(63.0));
        assert_eq!(amulet.min_weight, Some(0.0));
        assert!(note.unwrap().starts_with(
            "The build is 20 Spirit short and the Amulet gives 43, so this search requires Spirit 63 (--require \"spirit=63\")"
        ));

        // A sceptre's Spirit is its base's, searched by the item filter.
        let (sceptre, _) =
            cover_spirit(20.5, &item(100.0, Some("property")), "Weapon 2", &none).unwrap();
        assert!(sceptre.require.is_empty());
        assert_eq!(sceptre.filter[0].text, "spirit=121");

        // Slots without Spirit are searched as they are.
        let (boots, note) = cover_spirit(20.0, &item(0.0, None), "Boots", &none).unwrap();
        assert!(boots.require.is_empty() && boots.min_weight.is_none() && note.is_none());

        // The user's own minimum stays, with the flags as a hint.
        let min_weight = Additions {
            min_weight: Some(5.0),
            ..Default::default()
        };
        let (kept, note) =
            cover_spirit(20.0, &item(0.0, Some("mod")), "Amulet", &min_weight).unwrap();
        assert!(kept.require.is_empty());
        assert_eq!(kept.min_weight, Some(5.0));
        assert_eq!(
            note.unwrap(),
            "The build is 20 Spirit short: add --require \"spirit=20\" --min-weight 0 to search items that cover it; PoB gives Spirit no weight"
        );

        // And the user's own Spirit requirement replaces it all.
        let own = Additions {
            require: vec!["spirit=30".parse().unwrap()],
            ..Default::default()
        };
        let (kept, note) = cover_spirit(20.0, &item(0.0, Some("mod")), "Amulet", &own).unwrap();
        assert_eq!(kept.require.len(), 1);
        assert!(kept.min_weight.is_none() && note.is_none());
    }

    #[test]
    fn caps_requirements_at_the_build_attributes() {
        let attributes = Some(Attributes {
            str: 69,
            dex: 49,
            int: 150,
        });
        let (capped, note) = cap_requirements(attributes, &Additions::default()).unwrap();
        let filters: Vec<&str> = capped.filter.iter().map(|f| f.text.as_str()).collect();
        assert_eq!(filters, ["str=..69", "dex=..49", "int=..150"]);
        assert_eq!(
            note.unwrap(),
            "Listings need at most the build's 69 Strength, 49 Dexterity and 150 Intelligence, as it cannot wear items that need more; --filter str=..N replaces a cap"
        );
        let search = capped
            .apply(
                r#"{"query": {"stats": []}}"#,
                Vec::new(),
                |_| Ok(Vec::new()),
            )
            .unwrap();
        assert_eq!(
            search.query["query"]["filters"]["req_filters"]["filters"]["dex"],
            serde_json::json!({ "max": 49.0 })
        );

        // The user's own filter replaces that attribute's cap.
        let own = Additions {
            filter: vec!["dex=..120".parse().unwrap()],
            ..Default::default()
        };
        let (capped, note) = cap_requirements(attributes, &own).unwrap();
        let filters: Vec<&str> = capped.filter.iter().map(|f| f.text.as_str()).collect();
        assert_eq!(filters, ["dex=..120", "str=..69", "int=..150"]);
        assert!(
            note.unwrap()
                .starts_with("Listings need at most the build's 69 Strength and 150 Intelligence")
        );

        // Jewellery and jewels have no attribute requirements to cap.
        let (kept, note) = cap_requirements(None, &Additions::default()).unwrap();
        assert!(kept.filter.is_empty() && note.is_none());
    }

    #[test]
    fn searches_less_spirit_when_a_skill_can_be_dropped() {
        let item = |spirit, smallest: f64| SlotSpirit {
            spirit,
            rolls: Some("mod".into()),
            smallest: Some(poe2::pob::model::SpiritReservation {
                name: "Convalescence".into(),
                spirit: smallest,
            }),
        };
        let none = Additions::default();

        // 51 short, and dropping a 30 Spirit skill leaves 21: items that
        // give 21 surface, and the partial credit ranks the rest.
        let (body, note) = cover_spirit(51.0, &item(0.0, 30.0), "Body Armour", &none).unwrap();
        assert_eq!(body.require[0].range.min, Some(21.0));
        assert_eq!(body.min_weight, Some(0.0));
        let note = note.unwrap();
        assert!(
            note.starts_with(
                "The build is 51 Spirit short; dropping Convalescence (30), its smallest Spirit skill, leaves it 21 short, so this search requires Spirit 21 (--require \"spirit=21\")"
            ),
            "{note}"
        );
        assert!(note.contains("listings with more rank higher"));

        // With the current item's Spirit on top.
        let (amulet, _) = cover_spirit(51.0, &item(43.0, 30.0), "Amulet", &none).unwrap();
        assert_eq!(amulet.require[0].range.min, Some(64.0));

        // A skill that covers the shortfall on its own is named, and the
        // search still looks for items that keep every skill.
        let (amulet, note) = cover_spirit(20.0, &item(0.0, 30.0), "Amulet", &none).unwrap();
        assert_eq!(amulet.require[0].range.min, Some(20.0));
        assert!(note.unwrap().starts_with(
            "The build is 20 Spirit short; dropping Convalescence (30), its smallest Spirit skill, covers that, so this search requires Spirit 20"
        ));
    }

    #[test]
    fn notes_the_spirit_requirement_then_how_to_override_it() {
        let item = SlotSpirit {
            spirit: 0.0,
            rolls: Some("mod".into()),
            smallest: Some(poe2::pob::model::SpiritReservation {
                name: "Convalescence".into(),
                spirit: 30.0,
            }),
        };
        let none = Additions::default();

        let (_, note) = cover_spirit(51.0, &item, "Body Armour", &none).unwrap();
        assert_eq!(
            note.unwrap(),
            "The build is 51 Spirit short; dropping Convalescence (30), its smallest Spirit skill, leaves it 21 short, so this search requires Spirit 21 (--require \"spirit=21\"), and listings with more rank higher; if nothing matches, no single item covers even that. PoB gives Spirit no weight, so the search takes any PoB weight; your own --min-weight or Spirit requirement replaces both"
        );

        let (_, note) = cover_spirit(
            20.0,
            &SlotSpirit {
                smallest: None,
                ..item
            },
            "Amulet",
            &none,
        )
        .unwrap();
        assert_eq!(
            note.unwrap(),
            "The build is 20 Spirit short, so this search requires Spirit 20 (--require \"spirit=20\"); if nothing matches, no single item covers the shortfall. PoB gives Spirit no weight, so the search takes any PoB weight; your own --min-weight or Spirit requirement replaces both"
        );
    }

    #[test]
    fn notes_charm_listings_by_count() {
        assert_eq!(
            charm_listings_note(
                "not modelled: charm uptime; PoB counts 13 listings' \"while you have an active Charm\" mods as always on, but the game uses charms only on their condition (Silver Charm: Used when you become Frozen)"
            ),
            "not modelled: charm uptime; PoB counts 13 listings' \"while you have an active Charm\" mods as always on, but the game uses charms only on their condition (Silver Charm: Used when you become Frozen); they are ranked without those mods, marked \"active-Charm mods not ranked\""
        );
    }

    #[test]
    fn keeps_the_main_defence_below_pobs_minimum_weight() {
        let need = |stat: &str, value, filter| SlotNeed {
            stat: stat.into(),
            value,
            reason: format!(
                "half its {} {stat}, which give 76% of the build's",
                value * 2.0
            ),
            problem: "lowest max hit falls by more than".into(),
            filter,
            defence: true,
        };
        let es = [need("es", 168.0, true)];
        let with = |min_weight: Option<f64>| Additions {
            min_weight,
            ..Default::default()
        };
        let filters =
            |a: &Additions| -> Vec<String> { a.filter.iter().map(|f| f.text.clone()).collect() };

        // PoB's own minimum, or none lowered, needs nothing more.
        for additions in [with(None), with(Some(10.0)), with(Some(25.0))] {
            let (kept, note) = keep_defence(&es, Some(10.0), "Body Armour", &additions).unwrap();
            assert!(kept.filter.is_empty() && note.is_none());
        }

        // The Spirit search's 0, or the user's own low minimum.
        for min in [0.0, 4.0] {
            let (kept, note) =
                keep_defence(&es, Some(10.0), "Body Armour", &with(Some(min))).unwrap();
            assert_eq!(filters(&kept), ["es=168"]);
            assert_eq!(
                note.unwrap(),
                "Below PoB's minimum weight, listings need not keep what the Body Armour protects the build with, so this search requires --filter es=168 (half its 336 es, which give 76% of the build's); your own --filter es replaces it"
            );
        }

        // The user's own filter on it replaces it.
        let own = Additions {
            filter: vec!["es=100".parse().unwrap()],
            ..with(Some(0.0))
        };
        let (kept, note) = keep_defence(&es, Some(10.0), "Body Armour", &own).unwrap();
        assert_eq!(filters(&kept), ["es=100"]);
        assert!(note.is_none());

        // Life is a stat to require, and any requirement on life replaces it.
        let life = [need("maximum life", 52.0, false)];
        let (kept, note) = keep_defence(&life, Some(10.0), "Amulet", &with(Some(0.0))).unwrap();
        assert_eq!(kept.require[0].stat, "maximum life");
        assert!(note.unwrap().contains("--require \"maximum life=52\""));
        let own = Additions {
            require: vec!["Life=80".parse().unwrap()],
            ..with(Some(0.0))
        };
        let (kept, note) = keep_defence(&life, Some(10.0), "Amulet", &own).unwrap();
        assert_eq!(kept.require.len(), 1);
        assert!(note.is_none());

        // An item that protects little has no main defence to keep.
        let (kept, note) = keep_defence(&[], Some(10.0), "Ring 1", &with(Some(0.0))).unwrap();
        assert!(kept.filter.is_empty() && kept.require.is_empty() && note.is_none());
    }

    #[test]
    fn keeps_the_boots_movement_speed() {
        let speed = [SlotNeed {
            stat: "movement speed".into(),
            value: 30.0,
            reason: "their 30% increased Movement Speed".into(),
            problem: "loses movement speed".into(),
            filter: false,
            defence: false,
        }];
        let none = Additions::default();

        let (kept, note) = keep_movement_speed(&speed, "Boots", &none).unwrap();
        assert_eq!(kept.require.len(), 1);
        assert_eq!(kept.require[0].stat, "movement speed");
        assert_eq!(kept.require[0].range.min, Some(30.0));
        assert_eq!(
            note.unwrap(),
            "PoB gives movement speed no weight, so this search keeps what the Boots give, their 30% increased Movement Speed: --require \"movement speed=30\"; your own movement speed requirement replaces it"
        );

        // The user's own requirement replaces it.
        let own = Additions {
            require: vec!["Movement Speed=20".parse().unwrap()],
            ..Default::default()
        };
        let (kept, note) = keep_movement_speed(&speed, "Boots", &own).unwrap();
        assert_eq!(kept.require.len(), 1);
        assert_eq!(kept.require[0].range.min, Some(20.0));
        assert!(note.is_none());

        // Boots without movement speed have none to keep.
        let (kept, note) = keep_movement_speed(&[], "Boots", &none).unwrap();
        assert!(kept.require.is_empty() && note.is_none());
    }

    #[test]
    fn fetches_more_listings_when_the_budget_cuts_them() {
        // Nothing cut, or no more to fetch.
        assert_eq!(top_up(30, 30, 30, 100), 0);
        assert_eq!(top_up(13, 30, 30, 30), 0);
        // 17 cut: two more requests of 10.
        assert_eq!(top_up(13, 30, 30, 100), 20);
        // 24 cut: at most twice what was asked for.
        assert_eq!(top_up(6, 30, 30, 100), 30);
        assert_eq!(top_up(20, 30, 60, 100), 0);
        // Up to what the search found.
        assert_eq!(top_up(6, 30, 30, 45), 15);
    }
}
