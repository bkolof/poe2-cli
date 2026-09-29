//! `poe2 report`: one self-contained HTML page to share, another view of
//! what the other commands find. Numbers, rankings and links all come from
//! PoB, the trade scan and poe.ninja; only the notes come from outside, so
//! the same inputs give the same page.

use std::collections::BTreeMap;
use std::fmt::Write;
use std::fs;
use std::time::SystemTime;

use anyhow::{Context, Result};
use poe2::ninja::{self, Snapshot};
use poe2::pob::model::{
    BuildInfo, Impact, Sheet, SidebarRow, SlotNeed, StatChange, TreeSuggestion, WhatIfRequest,
};
use poe2::pob::{self, Pob};
use poe2::source::LoadedBuild;
use poe2::trade;
use poe2::trade::query::Group;
use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd};
use serde::Deserialize;
use serde_json::Value;

use crate::Rank;
use crate::report::{
    addition_lines, capitalise, charm_listing_note, charm_uptime_line, config_value, enemy_line,
    left_out, listing_notes, pob_warnings, rank_by_score, rejections, row_notes, score, score_text,
    spirit_shortfall_line, thousands, whole_hits_line,
};
use crate::shop::{PricedListing, SlotSearch};

/// Top moves smaller than this, in percent by the ranking, are not worth a
/// card; the upgrade plan still lists them.
const MIN_MOVE_GAIN: f64 = 1.0;
const MAX_MOVES: usize = 5;
const TREE_SUGGESTIONS: usize = 8;
/// How far away `tree` looks by default.
const TREE_DISTANCE: u32 = 4;
/// The stat changes a card shows before folding the rest away.
const CARD_CHANGES: usize = 8;

/// A `trade scan`, as `trade scan --json` saves it.
#[derive(Debug, Deserialize)]
pub struct Scan {
    pub league: String,
    /// The budget it searched within, in divines.
    #[serde(default)]
    pub budget: Option<f64>,
    /// When the listings were fetched, in UTC.
    #[serde(default)]
    pub fetched: Option<String>,
    pub searches: Vec<ScanSlot>,
    #[serde(default)]
    pub skipped: Vec<Skipped>,
}

#[derive(Debug, Deserialize)]
pub struct ScanSlot {
    pub slot: String,
    /// The search's results page, which the site forgets after a while.
    pub url: String,
    pub total: Option<trade::Total>,
    /// The trade site query, to run the search again.
    pub query: Value,
    pub listings: Vec<PricedListing>,
    /// How many listings were fetched and calculated, to say why fewer are
    /// ranked; scans saved before they recorded it have neither.
    #[serde(default)]
    pub fetched: usize,
    #[serde(default)]
    pub calculated: usize,
    /// What the build needs from the slot's item, for the hint on rejected
    /// listings.
    #[serde(default)]
    pub needs: Vec<SlotNeed>,
    /// What the search requires on top of PoB's weights, and what poe2
    /// added to it on its own and why, as the terminal prints them.
    #[serde(default)]
    pub groups: Vec<Group>,
    #[serde(default)]
    pub filters: Vec<String>,
    #[serde(default)]
    pub notes: Vec<String>,
}

#[derive(Debug, Deserialize)]
pub struct Skipped {
    pub slot: String,
    pub reason: String,
}

impl Scan {
    /// A saved `trade scan --json`. Scans saved before they recorded the
    /// time were fetched when the file was written.
    pub fn read(path: &str) -> Result<Self> {
        let text = fs::read_to_string(path).with_context(|| format!("cannot read {path}"))?;
        let mut scan: Scan = serde_json::from_str(&text)
            .with_context(|| format!("{path} is not the JSON of `poe2 trade scan --json`"))?;

        if scan.fetched.is_none() {
            scan.fetched = fs::metadata(path)
                .and_then(|m| m.modified())
                .ok()
                .map(ninja::format_utc);
        }

        Ok(scan)
    }

    pub fn from_searches(
        league: String,
        budget: Option<f64>,
        searches: Vec<SlotSearch>,
        skipped: Vec<(String, String)>,
        fetched: SystemTime,
    ) -> Self {
        Self {
            league,
            budget,
            fetched: Some(ninja::format_utc(fetched)),
            searches: searches
                .into_iter()
                .map(|s| ScanSlot {
                    slot: s.slot,
                    url: s.url,
                    total: s.total,
                    query: s.search.query,
                    listings: s.listings,
                    fetched: s.fetched,
                    calculated: s.calculated,
                    needs: s.needs,
                    groups: s.search.groups,
                    filters: s.search.filters,
                    notes: s.search.notes,
                })
                .collect(),
            skipped: skipped
                .into_iter()
                .map(|(slot, reason)| Skipped { slot, reason })
                .collect(),
        }
    }

    /// Leave out listings over a budget, in divines. Best value marks stay
    /// right: each is set against cheaper listings only.
    pub fn limit_to(&mut self, budget: f64) {
        for search in &mut self.searches {
            search
                .listings
                .retain(|l| l.divines.is_some_and(|d| d <= budget));
        }

        self.budget = Some(self.budget.map_or(budget, |b| b.min(budget)));
    }
}

/// Everything the page shows, gathered from PoB.
pub struct Page {
    info: BuildInfo,
    snapshot: Option<Snapshot>,
    /// The build's link, when it came from one.
    link: Option<String>,
    sheet: Sheet,
    stats: BTreeMap<String, Value>,
    sidebar: Vec<SidebarRow>,
    scan: Option<Scan>,
    tree: Vec<TreeSuggestion>,
    /// Passive points the character has and the tree does not use yet.
    unspent: u32,
    moves: Vec<Move>,
    notes: Option<String>,
    code: String,
    by: Rank,
}

enum MoveKind {
    /// A listing: indexes into the scan's searches and their listings.
    Buy { search: usize, listing: usize },
    /// A passive the unspent points reach: an index into the suggestions.
    Allocate(usize),
}

struct Move {
    kind: MoveKind,
    changes: Vec<StatChange>,
}

/// Run what the page needs through PoB. `build` is the argument as given,
/// linked on the page when it is a URL.
pub fn gather(
    pob: &Pob,
    build: &str,
    loaded: &LoadedBuild,
    scan: Option<Scan>,
    notes: Option<String>,
    by: Rank,
) -> Result<Page> {
    let sheet = pob.sheet()?;
    let mut tree = pob.tree_suggestions(TREE_DISTANCE)?;
    tree.retain(|s| score(&s.impact, by) > 0.0);
    rank_by_score(&mut tree, |s| score(&s.impact, by), |s| &s.impact);
    tree.truncate(TREE_SUGGESTIONS);
    // PoB estimates the level the allocated passives need; the levels
    // beyond it are points to spend.
    let unspent = sheet
        .passives
        .required_level
        .map_or(0, |needed| sheet.build.level.saturating_sub(needed));
    let mut moves = top_moves(scan.as_ref(), &tree, unspent, by);

    for candidate in &mut moves {
        let request = match candidate.kind {
            MoveKind::Buy { search, listing } => {
                let search = &scan.as_ref().expect("buy moves come from a scan").searches[search];
                WhatIfRequest {
                    item: Some(search.listings[listing].listing.item_text.clone()),
                    slot: Some(search.slot.clone()),
                    ..Default::default()
                }
            }
            MoveKind::Allocate(index) => WhatIfRequest {
                allocate: vec![tree[index].id.to_string()],
                ..Default::default()
            },
        };
        let mut result = pob.what_if(&request)?;

        if !result.results.is_empty() {
            candidate.changes = result.results.swap_remove(0).changes;
        }
    }

    Ok(Page {
        info: pob.info()?,
        snapshot: loaded
            .character
            .as_ref()
            .map(|c| c.snapshot(SystemTime::now())),
        link: build.starts_with("https://").then(|| build.to_string()),
        stats: pob.output()?,
        sidebar: pob.sidebar()?,
        sheet,
        scan,
        tree,
        unspent,
        moves,
        notes,
        code: pob::encode_build_code(&loaded.xml)?,
        by,
    })
}

/// The best moves by gain per cost. Passives the unspent points reach cost
/// nothing and come first; then one listing per slot, the one that gains
/// most per divine among the best value ones.
fn top_moves(scan: Option<&Scan>, tree: &[TreeSuggestion], unspent: u32, by: Rank) -> Vec<Move> {
    let mut moves = Vec::new();
    let mut points = unspent;

    for (index, suggestion) in tree.iter().enumerate() {
        let gain = score(&suggestion.impact, by) * f64::from(suggestion.impact.points);

        if suggestion.impact.points <= points
            && gain >= MIN_MOVE_GAIN
            && suggestion.impact.problems.is_empty()
        {
            points -= suggestion.impact.points;
            moves.push(Move {
                kind: MoveKind::Allocate(index),
                changes: Vec::new(),
            });
        }
    }

    let mut bought: Vec<(f64, Move)> = Vec::new();
    let mut seen: Vec<&str> = Vec::new();

    for (search_index, search) in scan
        .map(|s| &s.searches[..])
        .unwrap_or_default()
        .iter()
        .enumerate()
    {
        let best = search
            .listings
            .iter()
            .enumerate()
            .filter(|(_, l)| {
                l.best_value && l.score >= MIN_MOVE_GAIN && !seen.contains(&l.listing.id.as_str())
            })
            .filter_map(|(i, l)| Some((i, l, l.score / l.divines?.max(0.01))))
            .max_by(|a, b| a.2.total_cmp(&b.2));

        if let Some((listing, priced, per_divine)) = best {
            // Both ring slots can find the same ring.
            seen.push(&priced.listing.id);
            bought.push((
                per_divine,
                Move {
                    kind: MoveKind::Buy {
                        search: search_index,
                        listing,
                    },
                    changes: Vec::new(),
                },
            ));
        }
    }

    bought.sort_by(|a, b| b.0.total_cmp(&a.0));
    moves.extend(bought.into_iter().map(|(_, m)| m));
    moves.truncate(MAX_MOVES);
    moves
}

impl Page {
    fn move_impact(&self, candidate: &Move) -> &Impact {
        match candidate.kind {
            MoveKind::Buy { search, listing } => {
                &self
                    .scan
                    .as_ref()
                    .expect("buy moves come from a scan")
                    .searches[search]
                    .listings[listing]
                    .listing
                    .impact
            }
            MoveKind::Allocate(index) => &self.tree[index].impact,
        }
    }

    pub fn render(&self) -> String {
        let mut html = String::with_capacity(64 * 1024);
        let class = self.info.ascendancy.as_deref().unwrap_or(&self.info.class);
        let title = match &self.snapshot {
            Some(snapshot) => format!("{}: build report", snapshot.character),
            None => format!("Level {} {class}: build report", self.info.level),
        };
        let _ = write!(
            html,
            "<!doctype html>\n<html lang=\"en\">\n<head>\n<meta charset=\"utf-8\">\n\
             <meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n\
             <title>{}</title>\n<link rel=\"icon\" href=\"data:,\">\n<style>{STYLE}</style>\n</head>\n<body>\n<main>\n<h1>{}</h1>\n",
            esc(&title),
            esc(&title)
        );
        self.intro(&mut html);
        self.moves_section(&mut html);
        self.stats_section(&mut html);
        self.warnings_section(&mut html);
        self.plan_section(&mut html);
        self.tree_section(&mut html);
        self.notes_section(&mut html);
        self.code_section(&mut html);
        self.sources_section(&mut html);
        html.push_str("</main>\n<script>");
        html.push_str(SCRIPT);
        html.push_str("</script>\n</body>\n</html>\n");
        html
    }

    fn intro(&self, html: &mut String) {
        let class = match &self.info.ascendancy {
            Some(ascendancy) => format!("{ascendancy} ({})", self.info.class),
            None => self.info.class.clone(),
        };
        let league = self
            .snapshot
            .as_ref()
            .map(|s| s.league.as_str())
            .or(self.scan.as_ref().map(|s| s.league.as_str()));
        let mut line = format!("Level {} {}", self.info.level, esc(&class));

        if let Some(league) = league {
            let _ = write!(line, ", {}", esc(league));
        }

        let _ = write!(
            line,
            ". Main skill: <strong>{}</strong>.",
            esc(self.info.main_skill.as_deref().unwrap_or("none"))
        );

        if let Some(enemy) = &self.info.enemy {
            let default = if enemy.default { ", PoB's default" } else { "" };
            let against = if enemy.boss {
                enemy.label.clone()
            } else {
                "not a boss".into()
            };
            let _ = write!(line, " Enemy: <strong>{}</strong>{default}.", esc(&against));
        }

        if let Some(updated) = self.snapshot.as_ref().and_then(|s| s.updated.as_deref()) {
            let _ = write!(line, " poe.ninja snapshot from {}.", esc(&utc(updated)));
        }

        let _ = writeln!(html, "<p class=\"sub\">{line}</p>");

        if let Some(shortfall) = &self.info.spirit_shortfall {
            let _ = writeln!(
                html,
                "<p class=\"warn\"><strong>Spirit:</strong> {}.</p>",
                esc(&capitalise(&spirit_shortfall_line(shortfall)))
            );
        }
    }

    fn moves_section(&self, html: &mut String) {
        html.push_str("<section id=\"moves\">\n<h2>Top moves</h2>\n");

        if self.moves.is_empty() {
            let why = if self.scan.is_some() {
                "No listing or unspent passive point gains enough to be worth a card here; the upgrade plan below has the smaller steps."
            } else {
                "No unspent passive point gains enough to be worth a card, and no trade scan was part of this report."
            };
            let _ = writeln!(html, "<p>{why}</p>");
        } else {
            let _ = writeln!(
                html,
                "<p>Ranked by gain per cost ({}), as Path of Building calculates each one on its own. Passives for unspent points cost nothing and come first.</p>",
                rank_phrase(self.by)
            );
            whole_hits_note(html, self.moves.iter().map(|m| self.move_impact(m)));
        }

        for candidate in &self.moves {
            match candidate.kind {
                MoveKind::Buy { search, listing } => {
                    let search = &self
                        .scan
                        .as_ref()
                        .expect("buy moves come from a scan")
                        .searches[search];
                    buy_card(html, search, &search.listings[listing], &candidate.changes);
                }
                MoveKind::Allocate(index) => {
                    allocate_card(html, &self.tree[index], self.unspent, &candidate.changes);
                }
            }
        }

        html.push_str("</section>\n");
    }

    fn stats_section(&self, html: &mut String) {
        html.push_str("<section id=\"stats\">\n<h2>Key stats</h2>\n");
        let number = |key: &str| self.stats.get(key).and_then(Value::as_f64);
        let mut rows: Vec<(String, String, Option<String>)> = Vec::new();
        let mut add = |label: &str, key: &str| {
            if let Some(value) = number(key) {
                rows.push((label.into(), thousands(value), None));
            }
        };

        add("Combined DPS", "CombinedDPS");
        add("Effective hit pool", "TotalEHP");
        add("Life", "Life");
        add("Energy Shield", "EnergyShield");
        add("Mana", "Mana");
        add("Armour", "Armour");
        add("Evasion", "Evasion");

        if let (Some(unreserved), Some(spirit)) = (number("SpiritUnreserved"), number("Spirit")) {
            rows.push((
                "Spirit unreserved".into(),
                format!("{} of {}", thousands(unreserved), thousands(spirit)),
                None,
            ));
        }

        for kind in ["Fire", "Cold", "Lightning", "Chaos"] {
            if let Some(value) = number(&format!("{kind}Resist")) {
                let missing = number(&format!("Missing{kind}Resist")).unwrap_or(0.0);
                let note =
                    (missing > 0.0).then(|| format!("{} short of the cap", thousands(missing)));
                rows.push((format!("{kind} resistance"), format!("{value:.0}%"), note));
            }
        }

        if let Some((kind, hit)) = ["Physical", "Fire", "Cold", "Lightning", "Chaos"]
            .iter()
            .filter_map(|k| Some((*k, number(&format!("{k}MaximumHitTaken"))?)))
            .min_by(|a, b| a.1.total_cmp(&b.1))
        {
            rows.push((
                "Lowest max hit".into(),
                thousands(hit),
                Some(format!("{} damage", kind.to_lowercase())),
            ));
        }

        html.push_str("<div class=\"tbl-wrap\"><table>\n<thead><tr><th class=\"l\">Stat</th><th>Value</th></tr></thead>\n<tbody>\n");

        for (label, value, note) in &rows {
            let note = note.as_ref().map_or(String::new(), |n| {
                format!(" <span class=\"note\">{}</span>", esc(n))
            });
            let _ = writeln!(
                html,
                "<tr><td class=\"l\">{}</td><td>{}{note}</td></tr>",
                esc(label),
                esc(value)
            );
        }

        html.push_str("</tbody></table></div>\n");
        html.push_str("<h3>What Path of Building assumes</h3>\n<p>PoB counts a charge, buff or enemy condition only when its configuration turns it on. Everything not listed here is at PoB's default.</p>\n");

        if let Some(enemy) = &self.info.enemy {
            let _ = writeln!(
                html,
                "<p>{}. Every number and ranking here is against that enemy: its resistances for DPS, its damage for max hits. Rankings for the other can differ.</p>",
                esc(&enemy_line(enemy))
            );
        }

        if self.sheet.config.is_empty() {
            html.push_str("<p>This build sets nothing: every option is at PoB's default.</p>\n");
        } else {
            let mut sections: Vec<(&str, Vec<String>)> = Vec::new();

            for value in &self.sheet.config {
                let section = value.section.as_deref().unwrap_or("Other");

                match sections.iter_mut().find(|(name, _)| *name == section) {
                    Some((_, values)) => values.push(config_value(value)),
                    None => sections.push((section, vec![config_value(value)])),
                }
            }

            html.push_str("<dl class=\"config\">\n");

            for (section, values) in &sections {
                let values: Vec<String> = values.iter().map(|v| esc(v)).collect();
                let _ = writeln!(
                    html,
                    "<dt>{}</dt><dd>{}</dd>",
                    esc(section),
                    values.join("; ")
                );
            }

            html.push_str("</dl>\n");
        }

        html.push_str("<details><summary>Everything PoB's sidebar shows</summary>\n<div class=\"tbl-wrap\"><table>\n<tbody>\n");

        for row in &self.sidebar {
            if let Some(label) = &row.label {
                let _ = writeln!(
                    html,
                    "<tr><td class=\"l\">{}</td><td>{}</td></tr>",
                    esc(label),
                    esc(row.value.as_deref().unwrap_or(""))
                );
            }
        }

        html.push_str("</tbody></table></div>\n</details>\n</section>\n");
    }

    fn warnings_section(&self, html: &mut String) {
        html.push_str("<section id=\"warnings\">\n<h2>Warnings</h2>\n");
        let mut warnings: Vec<String> = pob_warnings(&self.sheet.warnings, &self.info)
            .into_iter()
            .cloned()
            .collect();

        if let Some(uptime) = &self.info.charm_uptime {
            warnings.push(format!("{}.", capitalise(&charm_uptime_line(uptime))));
        }

        for kind in ["Fire", "Cold", "Lightning"] {
            let missing = self
                .stats
                .get(&format!("Missing{kind}Resist"))
                .and_then(Value::as_f64)
                .unwrap_or(0.0);

            if missing > 0.0 {
                warnings.push(format!(
                    "{kind} resistance is {} short of its cap: items that add it rank higher in the plan.",
                    thousands(missing)
                ));
            }
        }

        if warnings.is_empty() {
            html.push_str("<p>Path of Building has no warnings for this build, and the elemental resistances are capped.</p>\n");
        } else {
            html.push_str("<ul class=\"notes\">\n");

            for warning in &warnings {
                let _ = writeln!(html, "<li>{}</li>", esc(warning));
            }

            html.push_str("</ul>\n");
        }

        html.push_str("</section>\n");
    }

    fn plan_section(&self, html: &mut String) {
        html.push_str("<section id=\"plan\">\n<h2>Upgrade plan</h2>\n");
        let Some(scan) = &self.scan else {
            html.push_str("<p>No trade scan was part of this report.</p>\n</section>\n");
            return;
        };
        let within = scan
            .budget
            .map_or(String::new(), |b| format!(" within {}", divines(b)));
        let fetched = scan
            .fetched
            .as_deref()
            .map_or(String::new(), |f| format!(", fetched {}", esc(&utc(f))));
        let _ = writeln!(
            html,
            "<p>PoB weighted a trade search for each slot{within} in {}{fetched}, and calculated the best matches. Each row is the best value at its price: nothing cheaper is as good, or within half a point of it. Listings sell, so check them before you buy.</p>",
            esc(&scan.league)
        );
        whole_hits_note(
            html,
            scan.searches
                .iter()
                .flat_map(|s| &s.listings)
                .filter(|l| l.best_value)
                .map(|l| &l.listing.impact),
        );
        let top = |s: &ScanSlot| {
            s.listings
                .iter()
                .filter(|l| l.best_value)
                .map(|l| l.score)
                .fold(0.0, f64::max)
        };
        let mut searches: Vec<&ScanSlot> = scan.searches.iter().collect();
        searches.sort_by(|a, b| top(b).total_cmp(&top(a)));

        for search in searches {
            let best: Vec<&PricedListing> =
                search.listings.iter().filter(|l| l.best_value).collect();
            let total = search.total.map_or("Some".into(), |t| {
                let more = if t.capped { "+" } else { "" };
                format!("{}{more}", thousands(t.count as f64))
            });
            let _ = writeln!(
                html,
                "<article class=\"slotplan\">\n<h3>{}</h3>\n<p class=\"sub\">{total} listings match; {}. <a href=\"{}\" target=\"_blank\" rel=\"noopener\">Run the search</a> (under your own trade site login) or <a href=\"{}\" target=\"_blank\" rel=\"noopener\">see its results</a> (until the site forgets them).</p>",
                esc(&search.slot),
                esc(&calculated(search)),
                esc(&trade::query_url(&scan.league, &search.query)),
                esc(&search.url)
            );

            if best.is_empty() {
                html.push_str("<p>No listing improves the build.</p>\n");
            } else {
                html.push_str("<div class=\"tbl-wrap\"><table>\n<thead><tr><th>Price</th><th class=\"l\">Item</th><th>Score</th><th>DPS</th><th>EHP</th><th>Max hit</th><th>Life</th><th>ES</th></tr></thead>\n<tbody>\n");

                for listing in best {
                    let impact = &listing.listing.impact;
                    let name = match &listing.url {
                        Some(url) => format!(
                            "<a href=\"{}\" target=\"_blank\" rel=\"noopener\">{}</a>",
                            esc(url),
                            esc(&listing.listing.name)
                        ),
                        None => esc(&listing.listing.name),
                    };
                    let notes: String = listing_notes(listing)
                        .iter()
                        .map(|n| format!("<br><span class=\"note\">{}</span>", esc(n)))
                        .collect();
                    let _ = writeln!(
                        html,
                        "<tr><td>{}{}</td><td class=\"l\">{name}{notes}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td></tr>",
                        esc(&price(listing)),
                        in_divines(listing),
                        esc(&score_text(listing.score, impact)),
                        percent(impact.dps_percent),
                        percent(impact.ehp_percent),
                        impact.average_max_hit_percent.map_or("-".into(), percent),
                        esc(&crate::report::signed(impact.life)),
                        esc(&crate::report::signed(impact.energy_shield)),
                    );
                }

                html.push_str("</tbody></table></div>\n");
            }

            html.push_str(&rejected_list(search));

            let additions = addition_lines(&search.groups, &search.filters);

            if !additions.is_empty() || !search.notes.is_empty() {
                html.push_str("<ul class=\"notes\">\n");

                for line in &additions {
                    let _ = writeln!(html, "<li>The search {}.</li>", esc(line));
                }

                for note in &search.notes {
                    let _ = writeln!(html, "<li>Note: {}.</li>", esc(note));
                }

                html.push_str("</ul>\n");
            }

            html.push_str("</article>\n");
        }

        if !scan.skipped.is_empty() {
            html.push_str("<h3>Slots not searched</h3>\n<ul class=\"notes\">\n");

            for skipped in &scan.skipped {
                let _ = writeln!(
                    html,
                    "<li><strong>{}</strong>: {}</li>",
                    esc(&skipped.slot),
                    esc(&skipped.reason)
                );
            }

            html.push_str("</ul>\n");
        }

        html.push_str("</section>\n");
    }

    fn tree_section(&self, html: &mut String) {
        html.push_str("<section id=\"tree\">\n<h2>Passive tree</h2>\n");
        let required = self
            .sheet
            .passives
            .required_level
            .map_or(String::new(), |l| {
                format!(" PoB estimates the allocated passives need level {l}.")
            });
        let unspent = match self.unspent {
            0 => "No passive points are unspent.".to_string(),
            1 => "1 passive point is unspent.".to_string(),
            n => format!("{n} passive points are unspent."),
        };
        let _ = writeln!(
            html,
            "<p>{unspent}{required} The best passives within {TREE_DISTANCE} points, paths included, ranked per point by {}:</p>",
            rank_name(self.by)
        );
        whole_hits_note(html, self.tree.iter().map(|s| &s.impact));

        if self.tree.is_empty() {
            html.push_str("<p>No passive within reach improves the build.</p>\n");
        } else {
            html.push_str("<div class=\"tbl-wrap\"><table>\n<thead><tr><th class=\"l\">Passive</th><th>Points</th><th>DPS</th><th>EHP</th><th>Max hit</th><th class=\"l\">Gives</th></tr></thead>\n<tbody>\n");

            for suggestion in &self.tree {
                let impact = &suggestion.impact;
                let stats: Vec<String> = suggestion.stats.iter().map(|s| esc(s)).collect();
                // What terminal `tree` notes under each passive, such as the
                // config conditions its value depends on.
                let notes: String = row_notes(impact)
                    .iter()
                    .map(|n| format!("<br><span class=\"note\">{}</span>", esc(n)))
                    .collect();
                let _ = writeln!(
                    html,
                    "<tr><td class=\"l\"><strong>{}</strong> <span class=\"note\">{}</span>{notes}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td class=\"l small\">{}</td></tr>",
                    esc(&suggestion.name),
                    esc(&suggestion.kind.to_lowercase()),
                    impact.points,
                    percent(impact.dps_percent),
                    percent(impact.ehp_percent),
                    impact.average_max_hit_percent.map_or("-".into(), percent),
                    stats.join("<br>")
                );
            }

            html.push_str("</tbody></table></div>\n");
        }

        html.push_str("</section>\n");
    }

    fn notes_section(&self, html: &mut String) {
        let Some(notes) = &self.notes else {
            return;
        };
        html.push_str("<section id=\"notes\">\n<h2>Notes</h2>\n<div class=\"notes-body\">\n");
        html.push_str(&markdown(notes));
        html.push_str("</div>\n</section>\n");
    }

    fn code_section(&self, html: &mut String) {
        let _ = writeln!(
            html,
            "<section id=\"code\">\n<h2>Path of Building code</h2>\n<p>Import it in Path of Building with \"Import from code\" to see every number here for yourself.</p>\n<button type=\"button\" class=\"btn\" id=\"copy-code\">Copy PoB code</button>\n<textarea id=\"pob-code\" readonly rows=\"4\" aria-label=\"Path of Building code\">{}</textarea>\n</section>",
            esc(&self.code)
        );
    }

    fn sources_section(&self, html: &mut String) {
        html.push_str("<footer id=\"sources\" class=\"foot\">\n<h2>Sources</h2>\n<ul>\n");
        let build = match &self.snapshot {
            Some(snapshot) => {
                let mut line = format!(
                    "The character as poe.ninja saw it: {}",
                    esc(&snapshot.character)
                );

                if let Some(updated) = &snapshot.updated {
                    let _ = write!(line, ", updated {}", esc(&utc(updated)));
                }

                if let Some(checked) = &snapshot.checked {
                    let _ = write!(line, ", checked {}", esc(&utc(checked)));
                }

                line
            }
            None => "A Path of Building build code or file".into(),
        };
        let link = self.link.as_ref().map_or(String::new(), |l| {
            format!(
                " (<a href=\"{}\" target=\"_blank\" rel=\"noopener\">source</a>)",
                esc(l)
            )
        });
        let _ = writeln!(html, "<li>{build}{link}.</li>");
        let _ = writeln!(
            html,
            "<li>Every stat and ranking: Path of Building (PoB-PoE2 {}), run headless by poe2 {}.</li>",
            esc(pob::VERSION),
            env!("CARGO_PKG_VERSION")
        );

        if let Some(scan) = &self.scan {
            let fetched = scan
                .fetched
                .as_deref()
                .map_or(String::new(), |f| format!(", fetched {}", esc(&utc(f))));
            let _ = writeln!(
                html,
                "<li>Listings: the pathofexile.com trade site, {}{fetched}. Prices in divines at poe.ninja's rates of that time. Listings sell and prices change; the item links find each listing while it is up, no login needed.</li>",
                esc(&scan.league)
            );
        }

        html.push_str("</ul>\n</footer>\n");
    }
}

fn buy_card(html: &mut String, search: &ScanSlot, listing: &PricedListing, changes: &[StatChange]) {
    let (base, mods) = item_lines(&listing.listing.item_text);
    let _ = writeln!(
        html,
        "<article class=\"card\">\n<header><div><span class=\"slot\">{}</span><h3>{}</h3><span class=\"base\">{}</span></div><div class=\"price\">{}{}</div></header>",
        esc(&search.slot),
        esc(&listing.listing.name),
        esc(base.unwrap_or_default()),
        esc(&price(listing)),
        in_divines(listing)
    );
    gain_line(html, &listing.listing.impact);

    if let Some(charm) = &listing.listing.charm {
        let _ = writeln!(
            html,
            "<p class=\"note\">{}</p>",
            esc(&charm_listing_note(charm))
        );
    }

    changes_table(html, changes);

    if !mods.is_empty() {
        html.push_str("<ul class=\"mods\">\n");

        for (line, rune) in mods {
            let class = if rune { " class=\"rune\"" } else { "" };
            let _ = writeln!(html, "<li{class}>{}</li>", esc(&line));
        }

        html.push_str("</ul>\n");
    }

    let seller = listing
        .listing
        .seller
        .as_deref()
        .map_or(String::new(), |s| {
            format!("Seller: <code>{}</code>", esc(s))
        });
    let button = listing.url.as_deref().map_or(String::new(), |url| {
        format!(
            "<a class=\"btn\" href=\"{}\" target=\"_blank\" rel=\"noopener\">Open on trade site</a>",
            esc(url)
        )
    });
    let _ = writeln!(
        html,
        "<footer><span>{seller}</span>{button}</footer>\n</article>"
    );
}

fn allocate_card(
    html: &mut String,
    suggestion: &TreeSuggestion,
    unspent: u32,
    changes: &[StatChange],
) {
    let points = match suggestion.impact.points {
        1 => "1 point".to_string(),
        n => format!("{n} points"),
    };
    let _ = writeln!(
        html,
        "<article class=\"card\">\n<header><div><span class=\"slot\">Passive tree</span><h3>{}</h3><span class=\"base\">{}, {points} with the path, of {unspent} unspent</span></div><div class=\"price\">Free</div></header>",
        esc(&suggestion.name),
        esc(&suggestion.kind)
    );
    gain_line(html, &suggestion.impact);
    changes_table(html, changes);

    if !suggestion.stats.is_empty() {
        html.push_str("<ul class=\"mods\">\n");

        for stat in &suggestion.stats {
            let _ = writeln!(html, "<li>{}</li>", esc(stat));
        }

        html.push_str("</ul>\n");
    }

    let _ = writeln!(
        html,
        "<footer><span>Node id <code>{}</code></span></footer>\n</article>",
        suggestion.id
    );
}

/// The whole-hit note a list states once under its header, as the terminal
/// does (`whole_hits_line`).
fn whole_hits_note<'a>(html: &mut String, impacts: impl IntoIterator<Item = &'a Impact>) {
    if let Some(line) = whole_hits_line(impacts) {
        let _ = writeln!(html, "<p class=\"note\">{}.</p>", esc(&capitalise(&line)));
    }
}

fn gain_line(html: &mut String, impact: &Impact) {
    let mut parts = vec![
        format!("{} DPS", percent(impact.dps_percent)),
        format!("{} EHP", percent(impact.ehp_percent)),
    ];

    if let Some(max_hit) = impact.average_max_hit_percent {
        parts.push(format!("{} average max hit", percent(max_hit)));
    }

    let _ = writeln!(html, "<p class=\"gain\">{}</p>", parts.join(", "));

    for problem in &impact.problems {
        let _ = writeln!(html, "<p class=\"warn\">{}</p>", esc(problem));
    }

    // Lowercase, as under the rows of the plan and the tree: a note
    // continues the gain line rather than starting a sentence of its own.
    for note in row_notes(impact) {
        let _ = writeln!(html, "<p class=\"note\">{}</p>", esc(&note));
    }
}

/// PoB's before and after for the stats a move changes, the first few in
/// PoB's own order and the rest folded away.
fn changes_table(html: &mut String, changes: &[StatChange]) {
    if changes.is_empty() {
        return;
    }

    let row = |change: &StatChange| {
        let class = if change.better { "up" } else { "down" };
        format!(
            "<tr><td class=\"l\">{}</td><td>{}</td><td class=\"{class}\">{} ({})</td></tr>\n",
            esc(&change.label),
            esc(&change.before),
            esc(&change.after),
            esc(&change.diff)
        )
    };
    let head = "<div class=\"tbl-wrap\"><table class=\"changes\">\n<thead><tr><th class=\"l\">Stat</th><th>Now</th><th>After</th></tr></thead>\n<tbody>\n";
    html.push_str(head);

    for change in changes.iter().take(CARD_CHANGES) {
        html.push_str(&row(change));
    }

    html.push_str("</tbody></table></div>\n");

    if changes.len() > CARD_CHANGES {
        let _ = write!(
            html,
            "<details><summary>{} more changes</summary>\n{head}",
            changes.len() - CARD_CHANGES
        );

        for change in &changes[CARD_CHANGES..] {
            html.push_str(&row(change));
        }

        html.push_str("</tbody></table></div>\n</details>\n");
    }
}

/// An item's base and its mod lines, from the text PoB makes of a listing:
/// the lines after `Implicits: N`, with PoB's `{...}` markers taken off.
/// Rune lines are marked.
fn item_lines(text: &str) -> (Option<&str>, Vec<(String, bool)>) {
    let lines: Vec<&str> = text.lines().collect();
    let rarity = lines
        .first()
        .and_then(|l| l.strip_prefix("Rarity: "))
        .unwrap_or_default();
    // Rares and uniques have a name line before the base.
    let base = match rarity.to_ascii_uppercase().as_str() {
        "RARE" | "UNIQUE" | "RELIC" => lines.get(2),
        _ => lines.get(1),
    }
    .copied();
    let mods = lines
        .iter()
        .skip_while(|l| !l.starts_with("Implicits: "))
        .skip(1)
        .map(|line| {
            let mut rest = *line;
            let mut rune = false;

            while let Some(tail) = rest.strip_prefix('{') {
                let Some((marker, after)) = tail.split_once('}') else {
                    break;
                };
                rune |= marker == "rune";
                rest = after;
            }

            (rest.to_string(), rune)
        })
        .collect();
    (base, mods)
}

/// Markdown notes as HTML. Raw HTML in them is shown as text, links other
/// than web and mail ones go nowhere, and images become links, so that the
/// page loads nothing from elsewhere.
fn markdown(text: &str) -> String {
    let safe = |url: &str| {
        let url = url.trim().to_ascii_lowercase();
        url.starts_with("https://")
            || url.starts_with("http://")
            || url.starts_with("mailto:")
            || url.starts_with('#')
    };
    let events = Parser::new_ext(text, Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH).map(
        |event| match event {
            Event::Html(raw) | Event::InlineHtml(raw) => Event::Text(raw),
            Event::Start(Tag::Link {
                link_type,
                dest_url,
                title,
                id,
            })
            | Event::Start(Tag::Image {
                link_type,
                dest_url,
                title,
                id,
            }) => Event::Start(Tag::Link {
                link_type,
                dest_url: if safe(&dest_url) {
                    dest_url
                } else {
                    "#".into()
                },
                title,
                id,
            }),
            Event::End(TagEnd::Image) => Event::End(TagEnd::Link),
            other => other,
        },
    );
    let mut html = String::new();
    pulldown_cmark::html::push_html(&mut html, events);
    html
}

/// A listing's asking price as the seller set it.
fn price(listing: &PricedListing) -> String {
    match (listing.listing.amount, &listing.listing.currency) {
        (Some(amount), Some(currency)) => {
            let amount = format!("{amount:.2}");
            let amount = amount.trim_end_matches('0').trim_end_matches('.');
            format!("{amount} {currency}")
        }
        _ => "no price".into(),
    }
}

/// A price in another currency in divines, as a note under it, since the
/// currencies' worth differs by league.
fn in_divines(listing: &PricedListing) -> String {
    match (&listing.listing.currency, listing.divines) {
        (Some(currency), Some(d)) if currency != "divine" => {
            format!("<small>{}</small>", esc(&divines(d)))
        }
        _ => String::new(),
    }
}

fn divines(value: f64) -> String {
    if value < 0.1 {
        format!("{value:.3} div")
    } else {
        format!("{value:.2} div")
    }
}

fn percent(value: f64) -> String {
    // Adding zero turns -0.0 into 0.0, which prints without a sign.
    let rounded = (value * 10.0).round() / 10.0 + 0.0;
    let class = if rounded > 0.0 {
        "up"
    } else if rounded < 0.0 {
        "down"
    } else {
        "flat"
    };
    let sign = if rounded > 0.0 { "+" } else { "" };
    format!("<span class=\"{class}\">{sign}{rounded:.1}%</span>")
}

/// `2026-09-25T23:26:13.939421Z` as `2026-09-25 23:26 UTC`.
fn utc(time: &str) -> String {
    match time.split_once('T') {
        Some((date, clock)) if clock.len() >= 5 => format!("{date} {} UTC", &clock[..5]),
        _ => time.to_string(),
    }
}

fn rank_name(by: Rank) -> &'static str {
    match by {
        Rank::Balanced => "DPS % plus defence % (defence: half EHP, half the average max hit)",
        Rank::Dps => "DPS %",
        Rank::Ehp => "defence % (half EHP, half the average max hit)",
    }
}

/// `rank_name` for inside parentheses, which it would otherwise nest.
fn rank_phrase(by: Rank) -> &'static str {
    match by {
        Rank::Balanced => "DPS % plus defence %: half EHP, half the average max hit",
        Rank::Dps => "DPS %",
        Rank::Ehp => "defence %: half EHP, half the average max hit",
    }
}

/// Text for HTML, in elements and in quoted attributes alike.
fn esc(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len());

    for c in text.chars() {
        match c {
            '&' => escaped.push_str("&amp;"),
            '<' => escaped.push_str("&lt;"),
            '>' => escaped.push_str("&gt;"),
            '"' => escaped.push_str("&quot;"),
            '\'' => escaped.push_str("&#39;"),
            c => escaped.push(c),
        }
    }

    escaped
}

const STYLE: &str = r#"
:root{--bg:#f6f4ef;--card:#fff;--text:#1f1d1a;--muted:#6b665d;--line:#e3ded3;--accent:#9b2c2c;--accent-text:#fff;--good:#2f7d4a;--warn:#a1620b;--rune:#5b6fb3;--mono:ui-monospace,SFMono-Regular,Menlo,Consolas,monospace}
@media (prefers-color-scheme:dark){:root:not([data-theme="light"]){--bg:#14120f;--card:#1e1b17;--text:#ece7dd;--muted:#a39c90;--line:#2f2a24;--accent:#d45a5a;--accent-text:#14120f;--good:#6cc48a;--warn:#e0a44a;--rune:#93a4e6}}
:root[data-theme="dark"]{--bg:#14120f;--card:#1e1b17;--text:#ece7dd;--muted:#a39c90;--line:#2f2a24;--accent:#d45a5a;--accent-text:#14120f;--good:#6cc48a;--warn:#e0a44a;--rune:#93a4e6}
*{box-sizing:border-box}
body{margin:0;background:var(--bg);color:var(--text);font:16px/1.55 system-ui,-apple-system,"Segoe UI",sans-serif;overflow-wrap:anywhere}
main{max-width:880px;margin:0 auto;padding:32px 16px 64px}
h1{font-size:1.9rem;margin:0 0 4px;letter-spacing:-.01em;overflow-wrap:normal}
h2{font-size:1.25rem;margin:40px 0 12px;padding-bottom:6px;border-bottom:1px solid var(--line)}
h3{font-size:1.05rem;margin:18px 0 6px}
.sub{color:var(--muted);margin:0 0 16px}
a{color:var(--accent)}
table{width:100%;border-collapse:collapse;background:var(--card);border:1px solid var(--line);border-radius:10px;overflow:hidden}
th,td{padding:8px 12px;text-align:right;border-bottom:1px solid var(--line);font-variant-numeric:tabular-nums;vertical-align:top}
th.l,td.l{text-align:left}
th,td{overflow-wrap:normal;white-space:nowrap}td.l{white-space:normal;overflow-wrap:break-word;min-width:8rem}
tr:last-child td{border-bottom:0}
thead th{font-size:.78rem;text-transform:uppercase;letter-spacing:.05em;color:var(--muted);font-weight:600}
.tbl-wrap{overflow-x:auto;margin:8px 0}
.up{color:var(--good);font-weight:600}.down{color:var(--warn)}.flat{color:var(--muted)}
td .up,td .down,td .flat,th{white-space:nowrap}
.note,.small{color:var(--muted);font-size:.85rem}
td small{display:block;color:var(--muted);font-size:.8rem}
.card{background:var(--card);border:1px solid var(--line);border-radius:12px;padding:18px 20px;margin:14px 0}
.card header{display:flex;justify-content:space-between;gap:12px;align-items:flex-start}
.card h3{margin:2px 0 0;font-size:1.15rem}
.card table{background:var(--bg)}
.slot{font-size:.75rem;text-transform:uppercase;letter-spacing:.06em;color:var(--accent);font-weight:700}
.base{color:var(--muted);font-size:.9rem;display:block}
.price{font-weight:700;font-size:1.1rem;white-space:nowrap;text-align:right}
.price small{display:block;font-weight:400;font-size:.8rem;color:var(--muted)}
.gain{margin:10px 0;font-weight:600}
.mods{list-style:none;margin:10px 0 0;padding:10px 12px;border-radius:8px;background:var(--bg);font-family:var(--mono);font-size:.82rem;line-height:1.6}
.mods li.rune{color:var(--rune)}
.card footer{display:flex;justify-content:space-between;align-items:center;gap:12px;flex-wrap:wrap;margin-top:14px;color:var(--muted);font-size:.9rem}
code{font-family:var(--mono);color:var(--text)}
.btn{display:inline-block;background:var(--accent);color:var(--accent-text);text-decoration:none;font:inherit;font-weight:600;padding:8px 14px;border:0;border-radius:8px;cursor:pointer}
.btn:hover{filter:brightness(1.1)}
.warn{border-left:3px solid var(--warn);padding:6px 12px;background:var(--bg);border-radius:0 8px 8px 0;margin:8px 0}
.slotplan{margin:18px 0}
ul.notes li,ul.skipped li{margin:4px 0}
ul.skipped{color:var(--muted);font-size:.9rem}
dl.config{display:grid;grid-template-columns:minmax(0,12rem) minmax(0,1fr);gap:6px 14px;background:var(--card);border:1px solid var(--line);border-radius:10px;padding:12px 14px}
dl.config dt{font-weight:600}dl.config dd{margin:0}
details{margin:10px 0}summary{cursor:pointer;color:var(--muted)}
textarea{display:block;width:100%;margin-top:10px;font-family:var(--mono);font-size:.75rem;background:var(--card);color:var(--text);border:1px solid var(--line);border-radius:8px;padding:8px;resize:vertical}
.notes-body{background:var(--card);border:1px solid var(--line);border-radius:12px;padding:4px 20px}
.foot{margin-top:40px;color:var(--muted);font-size:.85rem}
.foot h2{font-size:1rem}
@media (max-width:560px){.card{padding:14px}.card header{flex-direction:column}.price{text-align:left}th,td{padding:7px 8px}dl.config{grid-template-columns:minmax(0,1fr)}}
"#;

/// The "Copy PoB code" button: the clipboard API where the page is allowed
/// it, else selecting the text so that it can be copied by hand.
/// How many listings of a slot's search PoB ranked, and why fewer than were
/// fetched, as the terminal says it.
fn calculated(search: &ScanSlot) -> String {
    format!(
        "PoB calculated the best {}{}",
        search.listings.len(),
        left_out(search.fetched, search.calculated, search.listings.len())
    )
}

/// The listings of a slot's search that are not best value, counted as the
/// terminal counts them, with the requirements that keep what the slot's
/// item gives.
fn rejected_list(search: &ScanSlot) -> String {
    let rejected = rejections(&search.listings, &search.needs);
    let mut html = String::new();

    if rejected.unwearable == 0 && rejected.broken == 0 {
        return html;
    }

    html.push_str("<ul class=\"skipped\">\n");

    if rejected.unwearable > 0 {
        let _ = writeln!(
            html,
            "<li>Left out {}: the build lacks the attributes to wear them.</li>",
            rejected.unwearable
        );
    }

    // PoB still counts what these break; the game would not.
    if rejected.broken > 0 {
        let problems: Vec<String> = rejected
            .problems
            .iter()
            .map(|(problem, count)| format!("{problem} ({count})"))
            .collect();
        let _ = writeln!(
            html,
            "<li>Left out {}: they break something the build depends on: {}.</li>",
            rejected.broken,
            esc(&problems.join("; "))
        );
    }

    if !rejected.keeps.is_empty() {
        let _ = writeln!(
            html,
            "<li>Keep what the {} gives: {}.</li>",
            esc(&search.slot),
            esc(&rejected.keeps.join("; "))
        );
    }

    html.push_str("</ul>\n");
    html
}

const SCRIPT: &str = r#"
document.getElementById("copy-code").addEventListener("click", function () {
  var button = this, code = document.getElementById("pob-code");
  function done(text) { button.textContent = text; setTimeout(function () { button.textContent = "Copy PoB code"; }, 2000); }
  function select() { code.focus(); code.select(); done(document.execCommand && document.execCommand("copy") ? "Copied" : "Selected: press Ctrl+C"); }
  if (navigator.clipboard && window.isSecureContext) {
    navigator.clipboard.writeText(code.value).then(function () { done("Copied"); }, select);
  } else {
    select();
  }
});
"#;

#[cfg(test)]
mod tests {
    use super::*;

    /// A page for the fixture build from a canned scan, with sellers made up
    /// and a listing and notes that try to bring their own HTML. Skipped when
    /// the pinned PoB is not installed yet.
    #[test]
    fn renders_a_page_from_a_saved_scan() {
        let Some(dir) = pob::installed_dir() else {
            eprintln!("skipped: PoB {} not installed", pob::VERSION);
            return;
        };
        let mut scan: Scan =
            serde_json::from_str(include_str!("../tests/fixtures/koftespies-scan.json")).unwrap();
        let boots = scan
            .searches
            .iter_mut()
            .find(|s| s.slot == "Boots")
            .unwrap();
        let listing = boots.listings.iter_mut().find(|l| l.best_value).unwrap();
        listing.listing.name = "<img src=x onerror=alert(1)> & \"Pace\"".into();
        let loaded = LoadedBuild {
            xml: pob::decode_build_code(include_str!("../tests/fixtures/koftespies.pob")).unwrap(),
            character: None,
        };
        let pob = Pob::start(&dir).unwrap();
        pob.load(&loaded.xml).unwrap();
        let notes = "## Plan\n\nBuy the **boots**. <script>alert(1)</script>".to_string();

        let page = gather(
            &pob,
            "build.pob",
            &loaded,
            Some(scan),
            Some(notes),
            Rank::Balanced,
        )
        .unwrap()
        .render();

        for id in [
            "moves", "stats", "warnings", "plan", "tree", "notes", "code", "sources",
        ] {
            assert!(page.contains(&format!("id=\"{id}\"")), "no {id} section");
        }

        for text in [
            "Top moves",
            "What Path of Building assumes",
            "Do you use Power Charges?",
            "Open on trade site",
            "Seller: <code>Seller#",
            "Run the search",
            "Left out",
            "<strong>Belt</strong>: an example of a slot the scan skipped",
            "fetched 2026-",
            "Copy PoB code",
            "<h2>Plan</h2>",
            "<strong>boots</strong>",
        ] {
            assert!(page.contains(text), "no {text:?}");
        }

        // The move cards come with PoB's before and after.
        assert!(page.contains("<table class=\"changes\">"));
        assert!(page.contains("&lt;img src=x onerror=alert(1)&gt; &amp; &quot;Pace&quot;"));
        assert!(page.contains("&lt;script&gt;alert(1)&lt;/script&gt;"));

        // One inline script, the copy button's, and nothing loaded from elsewhere.
        assert_eq!(page.matches("<script").count(), 1);
        assert!(page.contains("<script>\ndocument.getElementById(\"copy-code\")"));

        for external in ["<img", " src=\"", "url(", "@import", "<iframe"] {
            assert!(!page.contains(external), "{external} on the page");
        }

        assert_eq!(page.matches("<link").count(), 1);
        assert!(page.contains("<link rel=\"icon\" href=\"data:,\">"));
        assert!(!page.contains('\u{2014}'), "an em dash on the page");
    }

    #[test]
    fn escapes_html() {
        assert_eq!(
            esc(r#"<b a="x">'&'</b>"#),
            "&lt;b a=&quot;x&quot;&gt;&#39;&amp;&#39;&lt;/b&gt;"
        );
    }

    /// Every note the terminal prints for a slot of a scan reaches the page:
    /// the search's own (the boots' movement speed) and each listing's.
    #[test]
    fn carries_every_search_note_to_the_page() {
        use poe2::pob::model::ThresholdMove;

        let Some(dir) = pob::installed_dir() else {
            eprintln!("skipped: PoB {} not installed", pob::VERSION);
            return;
        };
        let mut scan: Scan =
            serde_json::from_str(include_str!("../tests/fixtures/koftespies-scan.json")).unwrap();
        let boots = scan
            .searches
            .iter_mut()
            .find(|s| s.slot == "Boots")
            .unwrap();
        boots.notes.push(
            "PoB gives movement speed no weight, so this search keeps what the Boots give, 30% movement speed: --require \"movement speed=30\"; your own movement speed requirement replaces it".into(),
        );
        // As a saved scan has the search's requirement.
        boots.groups = serde_json::from_value(serde_json::json!([{
            "type": "and",
            "stats": [{"id": "explicit.stat_2250533757", "text": "#% increased Movement Speed", "min": 30.0}]
        }]))
        .unwrap();
        let listing = boots.listings.iter_mut().find(|l| l.best_value).unwrap();
        listing.listing.impact.thresholds.push(ThresholdMove {
            keep: "SpiritUnreserved>=0".into(),
            before: -20.0,
            after: 5.0,
            progress: 1.0,
            fixed: true,
            without: None,
        });
        let loaded = LoadedBuild {
            xml: pob::decode_build_code(include_str!("../tests/fixtures/koftespies.pob")).unwrap(),
            character: None,
        };
        let pob = Pob::start(&dir).unwrap();
        pob.load(&loaded.xml).unwrap();

        let page = gather(&pob, "build.pob", &loaded, Some(scan), None, Rank::Balanced)
            .unwrap()
            .render();
        let plan = &page[page.find("id=\"plan\"").unwrap()..page.find("id=\"tree\"").unwrap()];
        assert!(page.contains("paths included, ranked per point by DPS % plus defence % (defence: half EHP, half the average max hit):</p>"));

        assert!(
            plan.contains("<li>Note: PoB gives movement speed no weight, so this search keeps what the Boots give, 30% movement speed: --require &quot;movement speed=30&quot;; your own movement speed requirement replaces it.</li>"),
            "{plan}"
        );
        assert!(
            plan.contains("<li>The search requires #% increased Movement Speed &gt;= 30.</li>"),
            "{plan}"
        );
        assert!(
            plan.contains(
                "<span class=\"note\">covers the Spirit shortfall (-20 to 5 unreserved)</span>"
            ),
            "{plan}"
        );

        // A scan saved before scans kept their notes still reads.
        let old: Scan =
            serde_json::from_str(include_str!("../tests/fixtures/koftespies-scan.json")).unwrap();
        assert!(old.searches.iter().all(|s| s.notes.is_empty()));
    }

    #[test]
    fn notes_cannot_bring_html_scripts_or_images() {
        let html = markdown(
            "# Plan\n\n**Buy** the <script>alert(1)</script> boots.\n\n<div onclick=\"x\">raw</div>\n\n[ok](https://poe.ninja) [bad](javascript:alert(1)) ![pic](https://example.com/a.png)",
        );

        assert!(html.contains("<h1>Plan</h1>"));
        assert!(html.contains("<strong>Buy</strong>"));
        assert!(html.contains("&lt;script&gt;"));
        assert!(html.contains("&lt;div onclick"));
        assert!(!html.contains("<script"));
        assert!(!html.contains("<div"));
        assert!(!html.contains("javascript:"));
        assert!(!html.contains("<img"));
        assert!(html.contains(r#"<a href="https://poe.ninja">ok</a>"#));
        assert!(html.contains(r#"<a href="https://example.com/a.png">pic</a>"#));
    }

    #[test]
    fn reads_base_and_mods_from_listing_text() {
        let text = "Rarity: RARE\nDemon Heart\nSolar Amulet\nItem Level: 80\nImplicits: 2\n{enchant}{rune}+10% to Fire Resistance\n+10 to Spirit\n+91 to maximum Life\n{desecrated}+13 to Dexterity";
        let (base, mods) = item_lines(text);

        assert_eq!(base, Some("Solar Amulet"));
        assert_eq!(
            mods,
            [
                ("+10% to Fire Resistance".to_string(), true),
                ("+10 to Spirit".to_string(), false),
                ("+91 to maximum Life".to_string(), false),
                ("+13 to Dexterity".to_string(), false),
            ]
        );
    }

    #[test]
    fn formats_times_and_prices() {
        assert_eq!(utc("2026-09-25T23:26:13.939421Z"), "2026-09-25 23:26 UTC");
        assert_eq!(divines(0.0412), "0.041 div");
        assert_eq!(divines(1.5), "1.50 div");
        assert_eq!(percent(-0.04), "<span class=\"flat\">0.0%</span>");
        assert_eq!(percent(2.345), "<span class=\"up\">+2.3%</span>");
    }

    #[test]
    fn says_why_listings_were_left_out_as_the_terminal_does() {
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
                    average_max_hit_percent: None,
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
        let search = ScanSlot {
            slot: "Amulet".into(),
            url: String::new(),
            total: None,
            query: Value::Null,
            listings: vec![
                listing(true, &[]),
                listing(false, &["Belt needs 80 Strength, the build would have 69"]),
                listing(
                    true,
                    &[
                        "Fire resistance falls below its cap: 58%, 19% short",
                        "lowest max hit falls by more than 20%: -27.9%",
                    ],
                ),
                listing(
                    true,
                    &["Fire resistance falls below its cap: 70%, 5% short"],
                ),
            ],
            fetched: 30,
            calculated: 30,
            needs: vec![SlotNeed {
                stat: "fire resistance".into(),
                value: 19.0,
                reason: "Fire resistance is capped, 19% short without it".into(),
                problem: "Fire resistance falls below its cap".into(),
                filter: false,
                defence: false,
            }],
            groups: Vec::new(),
            filters: Vec::new(),
            notes: Vec::new(),
        };

        assert_eq!(
            calculated(&search),
            "PoB calculated the best 4 (of the 30 fetched, 26 over the budget at poe.ninja's rates or priced in a currency it does not list)"
        );
        // Each listing counted once, and each kind of problem once per listing.
        assert_eq!(
            rejected_list(&search),
            "<ul class=\"skipped\">\n\
             <li>Left out 1: the build lacks the attributes to wear them.</li>\n\
             <li>Left out 2: they break something the build depends on: Fire resistance falls below its cap (2); lowest max hit falls by more than 20% (1).</li>\n\
             <li>Keep what the Amulet gives: --require &quot;fire resistance=19&quot; (Fire resistance is capped, 19% short without it).</li>\n\
             </ul>\n"
        );

        // A scan saved before it recorded the fetch says nothing more.
        let old = ScanSlot {
            fetched: 0,
            calculated: 0,
            listings: vec![listing(true, &[])],
            needs: Vec::new(),
            ..search
        };
        assert_eq!(calculated(&old), "PoB calculated the best 1");
        assert_eq!(rejected_list(&old), "");
    }

    /// A top move's notes read as the plan's rows do, lowercase.
    #[test]
    fn writes_a_top_moves_notes_as_the_rows_do() {
        use poe2::pob::model::{HitsChange, MaxHitChange};

        let impact = Impact {
            points: 1,
            dps_percent: 0.0,
            ehp_percent: 3.8,
            max_hit_percent: Some(3.0),
            max_hits: vec![
                MaxHitChange {
                    kind: "Physical".into(),
                    before: 7430.0,
                    after: 7430.0,
                },
                MaxHitChange {
                    kind: "Chaos".into(),
                    before: 7214.0,
                    after: 9313.0,
                },
            ],
            average_max_hit_percent: None,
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
        };
        let mut html = String::new();
        gain_line(&mut html, &impact);
        assert!(
            html.contains(
                "<p class=\"note\">chaos max hit +29.1%; the lowest is now physical (+3.0%)</p>"
            ),
            "{html}"
        );
    }

    /// The top moves' ranking sits in parentheses, so its phrase has none of
    /// its own.
    #[test]
    fn names_the_top_moves_ranking_without_nested_parentheses() {
        assert_eq!(
            format!(
                "Ranked by gain per cost ({}), as",
                rank_phrase(Rank::Balanced)
            ),
            "Ranked by gain per cost (DPS % plus defence %: half EHP, half the average max hit), as"
        );

        for by in [Rank::Balanced, Rank::Dps, Rank::Ehp] {
            assert!(!rank_phrase(by).contains('('), "{}", rank_phrase(by));
        }
    }
}
