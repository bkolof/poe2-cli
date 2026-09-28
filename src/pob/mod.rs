//! Path of Building, running headless in an embedded LuaJIT.

mod code;
mod install;
pub mod model;

use std::collections::BTreeMap;
use std::env;
use std::ffi::c_int;
use std::path::Path;

use anyhow::{Context, Result, anyhow, bail};
use mlua::serde::SerializeOptions;
use mlua::{Function, IntoLuaMulti, Lua, LuaSerdeExt, Table, Value, ffi};
use serde::de::DeserializeOwned;

pub use code::{decode_build_code, encode_build_code};
pub use install::{VERSION, ensure_installed, installed_dir};
use model::{
    BuildInfo, CharmListings, ConfigSetting, Craft, Description, GemInfo, GuideVariant, Keep,
    Listing, MapMods, ModInfo, PriceItem, Runes, RunesRequest, Sheet, SidebarRow, SkillDps,
    SlotNeed, SlotSpirit, SlotUniques, SlotUpgrades, TradeQuery, TradeQueryRequest, TradeStat,
    TreeSuggestion, UniqueBase, UniqueInfo, UnmetKeep, ValueRequest, Valued, WhatIf, WhatIfRequest,
};

unsafe extern "C-unwind" {
    fn luaopen_utf8(state: *mut ffi::lua_State) -> c_int;
}

pub struct Pob {
    lua: Lua,
}

impl Pob {
    /// Boot PoB from an installed release. PoB resolves its files relative to
    /// its `src/` directory, so this changes the process's working directory.
    pub fn start(pob_dir: &Path) -> Result<Self> {
        let src = pob_dir.join("src");
        env::set_current_dir(&src).with_context(|| format!("cannot enter {}", src.display()))?;

        // PoB needs the full standard library (debug, jit, ffi), as under plain luajit.
        let lua = unsafe { Lua::unsafe_new() };
        let preload: Table = lua.globals().get::<Table>("package")?.get("preload")?;
        preload.set("lua-utf8", unsafe { lua.create_c_function(luaopen_utf8)? })?;
        lua.load(include_str!("boot.lua"))
            .set_name("boot.lua")
            .exec()?;

        let pob = Self { lua };

        if pob.lua.globals().get::<Value>("build")?.is_nil() {
            bail!("PoB failed to start:\n{}", pob.log_tail()?);
        }

        pob.lua
            .load(include_str!("api.lua"))
            .set_name("api.lua")
            .exec()?;
        Ok(pob)
    }

    pub fn load(&self, build_xml: &str) -> Result<()> {
        self.call("load", build_xml)
    }

    pub fn build_site_url(&self, link: &str) -> Result<Option<String>> {
        self.call("buildSiteUrl", link)
    }

    pub fn info(&self) -> Result<BuildInfo> {
        self.call("info", ())
    }

    /// Make a skill the main one, by its name or a unique prefix of it.
    pub fn select_skill(&self, name: &str) -> Result<()> {
        self.call("selectSkill", name)
    }

    /// Set config options, by var or label, as PoB's config tab does.
    pub fn set_config(&self, settings: &[ConfigSetting]) -> Result<()> {
        let settings = self.lua.to_value(settings)?;
        self.call("setConfig", settings)
    }

    /// Set the thresholds a change must not break, and return the ones the
    /// build does not meet as it is.
    pub fn set_keep(&self, keep: &[Keep]) -> Result<Vec<UnmetKeep>> {
        let keep = self.lua.to_value(keep)?;
        Ok(self
            .call::<Option<Vec<UnmetKeep>>>("setKeep", keep)?
            .unwrap_or_default())
    }

    /// The build's warnings: PoB's own and uncapped elemental resistances.
    pub fn warnings(&self) -> Result<Vec<String>> {
        Ok(self
            .call::<Option<Vec<String>>>("warnings", ())?
            .unwrap_or_default())
    }

    /// The loaded build as PoB saves it, with any changes made since.
    pub fn save(&self) -> Result<String> {
        self.call("save", ())
    }

    pub fn sidebar(&self) -> Result<Vec<SidebarRow>> {
        self.call("sidebar", ())
    }

    pub fn output(&self) -> Result<BTreeMap<String, serde_json::Value>> {
        self.call("output", ())
    }

    /// Everything the build has: gear, skills, passives, config and warnings.
    pub fn sheet(&self) -> Result<Sheet> {
        self.call("sheet", ())
    }

    pub fn skills(&self) -> Result<Vec<SkillDps>> {
        self.call("skills", ())
    }

    pub fn what_if(&self, request: &WhatIfRequest) -> Result<WhatIf> {
        // Absent options must reach Lua as nil, which it treats as false.
        let options = SerializeOptions::new().serialize_none_to_null(false);
        let request = self.lua.to_value_with(request, options)?;
        self.call("whatIf", request)
    }

    pub fn tree_suggestions(&self, max_distance: u32) -> Result<Vec<TreeSuggestion>> {
        self.call("treeSuggestions", max_distance)
    }

    pub fn slot_upgrades(&self, slot: &str) -> Result<SlotUpgrades> {
        self.call("slotUpgrades", slot)
    }

    /// Every source of a mod matching a text for the item in a slot.
    pub fn craft(&self, slot: &str, query: &str) -> Result<Craft> {
        self.call("craft", (slot, query))
    }

    /// A waystone's mod lines measured in the build, each and together.
    pub fn map_mods(&self, lines: &[String]) -> Result<MapMods> {
        self.call("mapMods", lines.to_vec())
    }

    pub fn uniques_for_slot(&self, slot: &str) -> Result<SlotUniques> {
        self.call("uniquesForSlot", slot)
    }

    pub fn runes(&self, request: &RunesRequest) -> Result<Runes> {
        let options = SerializeOptions::new().serialize_none_to_null(false);
        let request = self.lua.to_value_with(request, options)?;
        self.call("runes", request)
    }

    pub fn trade_query(&self, request: &TradeQueryRequest) -> Result<TradeQuery> {
        let request = self.lua.to_value(request)?;
        self.call("tradeQuery", request)
    }

    /// The slot a trade search calculates in, by its PoB name. `jewel` picks
    /// an empty allocated jewel socket.
    pub fn trade_slot(&self, slot: &str) -> Result<String> {
        self.call("tradeSlot", slot)
    }

    /// The fetched listings whose "while you have an active Charm" mods PoB
    /// counts as always on, if any and the build has charms.
    pub fn charm_listings(&self, bodies: &[String]) -> Result<Option<CharmListings>> {
        self.call("charmListings", bodies.to_vec())
    }

    /// The Spirit the item in a slot gives, and how the slot's items can
    /// have Spirit.
    pub fn slot_spirit(&self, slot: &str) -> Result<SlotSpirit> {
        self.call("slotSpirit", slot)
    }

    /// What the build needs from the item in a slot: attributes, Spirit and
    /// capped resistances it would lose without it.
    pub fn slot_needs(&self, slot: &str) -> Result<Vec<SlotNeed>> {
        let needs: Option<Vec<SlotNeed>> = self.call("slotNeeds", slot)?;
        Ok(needs.unwrap_or_default())
    }

    /// A unique by its exact name, with its base.
    pub fn find_unique(&self, name: &str) -> Result<UniqueBase> {
        self.call("findUnique", name)
    }

    /// A pasted item, described for a price check.
    pub fn price_item(&self, text: &str) -> Result<PriceItem> {
        self.call("priceItem", text)
    }

    /// Every item the loaded build has equipped, described for price checks.
    pub fn equipped_for_price(&self) -> Result<Vec<PriceItem>> {
        self.call("equippedForPrice", ())
    }

    /// Trade site stats matching a text or id, best match first.
    pub fn trade_stats(&self, query: &str) -> Result<Vec<TradeStat>> {
        self.call("tradeStats", query)
    }

    /// Calculate trade listings (fetch response bodies) in a slot.
    pub fn evaluate_listings(&self, slot: &str, bodies: &[String]) -> Result<Vec<Listing>> {
        self.call("evaluateListings", (slot, bodies.to_vec()))
    }

    /// Each listing's item text, by listing id, as PoB's trade window
    /// makes it.
    pub fn listing_texts(&self, bodies: &[String]) -> Result<BTreeMap<String, String>> {
        self.call("listingTexts", bodies.to_vec())
    }

    pub fn search_mods(&self, query: &str, base: Option<&str>) -> Result<Vec<ModInfo>> {
        self.call("searchMods", (query, base))
    }

    pub fn search_gems(&self, query: &str) -> Result<Vec<GemInfo>> {
        self.call("searchGems", query)
    }

    pub fn search_uniques(&self, query: &str) -> Result<Vec<UniqueInfo>> {
        self.call("searchUniques", query)
    }

    /// The loaded build, as `poe2 diff` compares it.
    pub fn describe(&self) -> Result<Description> {
        self.call("describe", ())
    }

    /// A guide's variant resolved through PoB's data, as `describe` describes a build.
    pub fn describe_guide(&self, guide: &GuideVariant) -> Result<Description> {
        let options = SerializeOptions::new().serialize_none_to_null(false);
        let guide = self.lua.to_value_with(guide, options)?;
        self.call("describeGuide", guide)
    }

    /// What each piece would bring the loaded build.
    pub fn value_changes(&self, request: &ValueRequest) -> Result<Vec<Valued>> {
        let request = self.lua.to_value(request)?;
        self.call("valueChanges", request)
    }

    /// Call `poe2.<name>` from `api.lua` and convert what it returns.
    fn call<R: DeserializeOwned>(&self, name: &str, args: impl IntoLuaMulti) -> Result<R> {
        let function: Function = self.lua.load(format!("poe2.{name}")).eval()?;
        let value = function.call::<Value>(args).map_err(lua_error)?;
        self.lua
            .from_value(value)
            .with_context(|| format!("unexpected result from PoB for {name}"))
    }

    fn log_tail(&self) -> Result<String> {
        let log: Vec<String> = self.lua.load("poe2.log").eval()?;
        let start = log.len().saturating_sub(20);
        Ok(log[start..].join("\n"))
    }
}

/// `api.lua` raises user-facing messages; keep those free of Lua tracebacks.
fn lua_error(error: mlua::Error) -> anyhow::Error {
    match error {
        mlua::Error::RuntimeError(message) => {
            anyhow!("{}", message.lines().next().unwrap_or_default())
        }
        mlua::Error::CallbackError { cause, .. } => lua_error((*cause).clone()),
        other => anyhow!(other),
    }
}
