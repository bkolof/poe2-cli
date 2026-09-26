//! Mobalytics build guides, from a saved guide page or the page's state.
//!
//! Mobalytics answers plain HTTP clients, and even headless browsers, with a
//! Cloudflare challenge, so guides cannot be fetched here. A normal browser
//! gets the page, and the page carries the whole guide as JSON in
//! `window.__PRELOADED_STATE__`. This reads that JSON into PoB's terms: its
//! passives are PoB's node ids, its gems PoB's granted effect ids and its mod
//! keys PoB's `ModItem.lua` keys, which `api.lua` resolves.

use anyhow::{Context, Result, bail};
use serde_json::Value;

use crate::pob::model::{GuideGem, GuideGroup, GuideItem, GuideVariant};

const STATE_START: &str = "window.__PRELOADED_STATE__=";

/// The query in the state that holds the guide document.
const DOCUMENT_QUERY: &str = "ngf-ug-featured-document-page";

/// The equipment slots, as Mobalytics and PoB name them.
const SLOTS: &[(&str, &str)] = &[
    ("helmet", "Helmet"),
    ("body", "Body Armour"),
    ("gloves", "Gloves"),
    ("boots", "Boots"),
    ("amulet", "Amulet"),
    ("leftRing", "Ring 1"),
    ("rightRing", "Ring 2"),
    ("extraRing", "Ring 3"),
    ("belt", "Belt"),
    ("flask1", "Flask 1"),
    ("flask2", "Flask 2"),
    ("charm1", "Charm 1"),
    ("charm2", "Charm 2"),
    ("charm3", "Charm 3"),
];

/// The weapon slots per weapon set.
const WEAPON_SLOTS: &[(&str, &str, &str)] = &[
    ("mainHand", "set1", "Weapon 1"),
    ("offHand", "set1", "Weapon 2"),
    ("mainHand", "set2", "Weapon 1 Swap"),
    ("offHand", "set2", "Weapon 2 Swap"),
];

#[derive(Debug)]
pub struct Guide {
    pub title: String,
    /// The guide's one PoB code, for all its variants: a code or a link.
    pub pob_code: Option<String>,
    pub variants: Vec<Variant>,
}

#[derive(Debug)]
pub struct Variant {
    pub id: String,
    pub title: String,
    pub build: GuideVariant,
}

impl Guide {
    /// Reads a saved guide page or its state JSON. Returns None for anything
    /// else, which is then some other kind of build.
    pub fn recognise(text: &str) -> Option<Result<Self>> {
        let trimmed = text.trim_start();
        let state = if let Some(start) = text.find(STATE_START) {
            let rest = &text[start + STATE_START.len()..];
            let end = rest.find(";</script>").unwrap_or(rest.len());
            &rest[..end]
        } else if trimmed.starts_with('{') && text.contains("\"poe2State\"") {
            trimmed
        } else {
            return None;
        };

        Some(
            serde_json::from_str(state)
                .context("the Mobalytics state is not valid JSON")
                .and_then(|state| Self::from_state(&state)),
        )
    }

    fn from_state(state: &Value) -> Result<Self> {
        let queries = state
            .pointer("/poe2State/apollo/graphqlV2/queries")
            .and_then(Value::as_array)
            .context("no guide in the Mobalytics state; save the page of a build guide")?;
        let document = queries
            .iter()
            .find(|q| q.pointer("/queryKey/0").and_then(Value::as_str) == Some(DOCUMENT_QUERY))
            .and_then(|q| {
                q.pointer("/state/data/0/game/documents/userGeneratedDocumentBySlug/data")
            })
            .context("no guide in the Mobalytics state; save the page of a build guide")?;

        let (class, ascendancy) = class_tags(document);
        let titles = variant_titles(document);
        let variants = document
            .pointer("/data/buildVariants/values")
            .and_then(Value::as_array)
            .context("the guide has no build variants")?
            .iter()
            .map(|variant| {
                let id = text(variant, "/id").unwrap_or_default();
                let title = titles
                    .iter()
                    .find(|(i, _)| *i == id)
                    .map(|(_, title)| title.clone())
                    .unwrap_or_else(|| id.clone());
                let mut build = variant_build(variant);
                build.class = class.clone();
                build.ascendancy = ascendancy.clone();
                Variant { id, title, build }
            })
            .collect();

        Ok(Self {
            title: text(document, "/data/name").unwrap_or_default(),
            pob_code: text(document, "/data/pobCode"),
            variants,
        })
    }

    /// A variant by its id, its title, or a part of its title only one
    /// variant has. A guide with one variant needs none.
    pub fn variant(&self, query: Option<&str>) -> Result<&Variant> {
        let listing = || {
            self.variants
                .iter()
                .map(|v| format!("  {} ({})", v.title, v.id))
                .collect::<Vec<_>>()
                .join("\n")
        };

        let Some(query) = query else {
            if let [variant] = self.variants.as_slice() {
                return Ok(variant);
            }

            bail!(
                "the guide has {} variants; choose one with --variant:\n{}",
                self.variants.len(),
                listing()
            );
        };

        let query = query.to_lowercase();
        let exact = self
            .variants
            .iter()
            .find(|v| v.id.to_lowercase() == query || v.title.to_lowercase() == query);

        if let Some(variant) = exact {
            return Ok(variant);
        }

        // "$$-Spark" is part of "$$$-Spark" too, but only the start of one.
        let starting: Vec<&Variant> = self
            .variants
            .iter()
            .filter(|v| v.title.to_lowercase().starts_with(&query))
            .collect();
        let matching: Vec<&Variant> = if starting.len() == 1 {
            starting
        } else {
            self.variants
                .iter()
                .filter(|v| v.title.to_lowercase().contains(&query))
                .collect()
        };

        match matching.as_slice() {
            [variant] => Ok(variant),
            [] => bail!("the guide has no variant '{query}'; it has:\n{}", listing()),
            _ => bail!(
                "'{query}' matches several variants; name one:\n{}",
                listing()
            ),
        }
    }
}

fn text(value: &Value, pointer: &str) -> Option<String> {
    value
        .pointer(pointer)
        .and_then(Value::as_str)
        .map(str::to_string)
}

fn array<'a>(value: &'a Value, pointer: &str) -> &'a [Value] {
    value
        .pointer(pointer)
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or_default()
}

/// The class and ascendancy from the guide's tags.
fn class_tags(document: &Value) -> (Option<String>, Option<String>) {
    let tag = |group: &str| {
        array(document, "/tags/data")
            .iter()
            .find(|t| t.get("groupSlug").and_then(Value::as_str) == Some(group))
            .and_then(|t| text(t, "/name"))
    };
    (tag("class"), tag("ascendancy"))
}

/// Variant ids and titles, from the guide's variant widget; the build
/// variants themselves carry no titles.
fn variant_titles(document: &Value) -> Vec<(String, String)> {
    array(document, "/content")
        .iter()
        .filter(|block| {
            block.get("__typename").and_then(Value::as_str)
                == Some("NgfDocumentCmWidgetContentVariantsV1")
        })
        .flat_map(|block| array(block, "/data/childrenVariants"))
        .filter_map(|v| Some((text(v, "/id")?, text(v, "/title")?)))
        .collect()
}

/// Node ids from slugs such as `node-56349`.
fn node_ids(slugs: &[Value]) -> Vec<u32> {
    slugs
        .iter()
        .filter_map(|slug| slug.as_str()?.strip_prefix("node-")?.parse().ok())
        .collect()
}

fn variant_build(variant: &Value) -> GuideVariant {
    let tree = |name: &str| {
        node_ids(array(
            variant,
            &format!("/passiveTree/{name}/selectedSlugs"),
        ))
    };
    let mut items: Vec<GuideItem> = SLOTS
        .iter()
        .filter_map(|(key, slot)| {
            common_item(
                variant.pointer(&format!("/equipment/{key}/commonItem"))?,
                slot,
            )
        })
        .collect();

    for (hand, set, slot) in WEAPON_SLOTS {
        if let Some(item) = variant.pointer(&format!("/equipment/{hand}/{set}/commonItem")) {
            items.extend(common_item(item, slot));
        }
    }

    items.extend(
        array(variant, "/passiveTree/jewels")
            .iter()
            .filter_map(jewel),
    );

    GuideVariant {
        passives: tree("mainTree"),
        set1: tree("set1Tree"),
        set2: tree("set2Tree"),
        ascendancy_passives: tree("ascendancyTree"),
        skills: array(variant, "/skillGems/gems")
            .iter()
            .map(|group| GuideGroup {
                gems: group
                    .get("activeSkill")
                    .into_iter()
                    .chain(array(group, "/subSkills"))
                    .filter_map(|gem| {
                        Some(GuideGem {
                            id: text(gem, "/gemSlug")?,
                            level: gem.get("level").and_then(Value::as_u64).map(|l| l as u32),
                        })
                    })
                    .collect(),
            })
            .collect(),
        items,
        ..Default::default()
    }
}

fn common_item(item: &Value, slot: &str) -> Option<GuideItem> {
    let name = text(item, "/name")?;
    let stat = |label: &str| {
        array(item, "/stats")
            .iter()
            .find(|s| s.get("name").and_then(Value::as_str) == Some(label))
            .and_then(|s| text(s, "/value"))
            .and_then(|v| v.trim_matches(['+', '%']).parse().ok())
    };
    let affixes = array(item, "/prefixes")
        .iter()
        .chain(array(item, "/suffixes"))
        .filter_map(|affix| text(affix, "/slug").filter(|s| !s.is_empty()))
        .collect();
    let unique = item.get("isUnique").and_then(Value::as_bool) == Some(true);
    let imported = item.get("isImported").and_then(Value::as_bool) == Some(true);
    // Flasks and charms (utility flasks) with affixes are magic.
    let magic = text(item, "/itemClassSlug").is_some_and(|c| c.ends_with("flask"));

    Some(GuideItem {
        slot: slot.to_string(),
        unique,
        // Items the author put together on the site list the mods they want,
        // at the tier the site starts with; imported ones are real items.
        wishlist: !unique && !imported,
        base: name.clone(),
        name,
        rarity: if magic { "MAGIC" } else { "RARE" }.to_string(),
        mods: array(item, "/explicitDescriptions")
            .iter()
            .filter_map(|m| text(m, "/description"))
            .collect(),
        affixes,
        item_level: stat("Item Level"),
        quality: stat("Quality"),
    })
}

/// A jewel in a passive tree socket. A unique is named only by its slug
/// (`jewel-fouruniquejewel11-undying-hate`), and a rare's base only by its
/// icon (`SapphireJewel.avif`).
fn jewel(jewel: &Value) -> Option<GuideItem> {
    let node: u32 = text(jewel, "/nodeSlug")?
        .strip_prefix("node-")?
        .parse()
        .ok()?;
    let unique = jewel.get("isUnique").and_then(Value::as_bool) == Some(true);
    let name = if unique {
        let slug = text(jewel, "/jewelSlug")?;
        slug.splitn(3, '-').nth(2)?.replace('-', " ")
    } else {
        let icon = text(jewel, "/iconURL")?;
        let stem = icon.rsplit('/').next()?.split('.').next()?.to_string();
        // PoB names the bases without "Jewel": "Sapphire", "Time-Lost Ruby".
        split_camel_case(&stem)
            .trim_end_matches(" Jewel")
            .to_string()
    };
    let affixes = array(jewel, "/prefixSlugs")
        .iter()
        .chain(array(jewel, "/suffixSlugs"))
        .filter_map(|slug| slug.as_str().filter(|s| !s.is_empty()).map(str::to_string))
        .collect();

    Some(GuideItem {
        slot: format!("Jewel {node}"),
        unique,
        wishlist: false,
        base: name.clone(),
        name,
        rarity: "RARE".to_string(),
        mods: Vec::new(),
        affixes,
        item_level: None,
        quality: None,
    })
}

fn split_camel_case(text: &str) -> String {
    let mut words = String::new();

    for (i, c) in text.chars().enumerate() {
        if i > 0 && c.is_uppercase() {
            words.push(' ');
        }

        words.push(c);
    }

    words
}

#[cfg(test)]
mod tests {
    use super::*;

    fn guide() -> Guide {
        let state = std::fs::read_to_string("tests/fixtures/mobalytics-state.json").unwrap();
        Guide::recognise(&state).unwrap().unwrap()
    }

    #[test]
    fn reads_the_state_and_the_saved_page() {
        let state = std::fs::read_to_string("tests/fixtures/mobalytics-state.json").unwrap();
        let page = format!("<html><script>{STATE_START}{state};</script></html>");
        let from_page = Guide::recognise(&page).unwrap().unwrap();

        assert_eq!(from_page.variants.len(), guide().variants.len());
        assert!(Guide::recognise("<PathOfBuilding2/>").is_none());
        assert!(Guide::recognise("eNrtPW1z2").is_none());
    }

    #[test]
    fn reads_variants() {
        let guide = guide();
        assert_eq!(guide.title, "Test Guide");
        assert_eq!(guide.pob_code.as_deref(), Some("https://pobb.in/example"));

        let early = guide.variant(Some("early")).unwrap();
        assert_eq!(early.id, "1");
        assert_eq!(guide.variant(Some("2")).unwrap().title, "Endgame");
        assert_eq!(guide.variant(Some("ENDGAME")).unwrap().id, "2");
        assert!(guide.variant(None).is_err());
        assert!(guide.variant(Some("nope")).is_err());

        let build = &early.build;
        assert_eq!(build.class.as_deref(), Some("Monk"));
        assert_eq!(build.ascendancy.as_deref(), Some("Invoker"));
        assert_eq!(build.passives, [56349, 44871]);
        assert_eq!(build.set1, [2254]);
        assert_eq!(build.skills[0].gems[0].id, "iceNovaPlayer");
        assert_eq!(build.skills[0].gems[1].level, None);

        let gloves = build.items.iter().find(|i| i.slot == "Gloves").unwrap();
        assert_eq!(gloves.base, "Vaal Gloves");
        assert_eq!(gloves.item_level, Some(80));
        assert_eq!(gloves.affixes, ["IncreasedLife4", "ColdResist6"]);

        let jewel = build
            .items
            .iter()
            .find(|i| i.slot == "Jewel 61419")
            .unwrap();
        assert_eq!(jewel.base, "Sapphire");
        let unique = build.items.iter().find(|i| i.slot == "Jewel 7960").unwrap();
        assert_eq!(unique.name, "undying hate");
        assert!(build.items.iter().any(|i| i.slot == "Weapon 1"));
    }
}
