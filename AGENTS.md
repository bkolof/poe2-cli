# poe2-cli

A Rust CLI (`poe2`) for Path of Exile 2 build analysis and trade searches. It
embeds Path of Building (PoB-PoE2) headless on LuaJIT through `mlua`, so every
stat and every piece of game data comes from PoB itself. Nothing is calculated
or hand-maintained here. `skills/poe2` holds the agent skill that teaches
coding agents to use the CLI; users get it as a Claude Code plugin, and a
local checkout links it into the agent's skills directory.

## Commands

- Build and test through mise, which pins Rust in `mise.toml`: `mise x -- cargo build`,
  `mise x -- cargo test`, `mise x -- cargo clippy --all-targets`, `mise x -- cargo fmt`.
- Install the binary the user runs: `mise x -- cargo install --locked --path . --root ~/.local`
  (without `--locked`, newer dependencies break loading PoB).
  Reinstall after every change that should reach `poe2` on PATH.
- `tests/pob.rs` runs against the real pinned PoB and skips itself when PoB is
  not installed yet. Its fixture, `tests/fixtures/blood-mage.pob`, is a
  public level 86 Blood Mage from poe.ninja, saved again with the pinned PoB
  so its stored stats are that PoB's. poe.ninja's PoB predates the quest
  reward nodes, so they were allocated by hand: 16 of the 19, with the
  choices its export recorded as quest config, which reproduces poe.ninja's
  Spirit, life, energy shield and resistances. The three logbook rewards are
  left out, and the Clan Relics choice is a guess.

## Layout

- `src/pob/`: embedded PoB.
  - `boot.lua` boots PoB's `HeadlessWrapper.lua`.
  - `api.lua` holds one Lua function per feature, and Rust calls them through
    `Pob::call` in `mod.rs`.
  - `model.rs` mirrors what `api.lua` returns, field for field.
  - `install.rs` downloads the pinned PoB commit (`COMMIT`, named by
    `VERSION`) into the local data directory.
- `src/source.rs` turns a BUILD argument into build XML.
- `src/ninja.rs` is what poe2 may use of poe.ninja: the HTTP agent, and why
  characters and build pastes there are refused. `src/market.rs` is
  poe.ninja prices, the one thing read from it, cached on disk for an hour.
- `src/trade/` is the pathofexile.com trade API: session storage, and rate
  limits saved to disk across runs, under a file lock that runs at the same
  time share.
- `src/main.rs` holds the clap commands, `src/report.rs` the text output and
  `src/shop.rs` the price-aware ranking.

## How to work on it

- Features belong in `api.lua` and should use PoB's own machinery, not new
  calculations. Examples: `build.calcsTab:GetMiscCalculator()` (the calculator
  behind PoB's tooltips) for comparisons, `build.displayStats` for stat lists,
  PoB's `TradeQueryGenerator` and `TradeQueryRequests` for trade.
- The PoB source to read is in `~/.local/share/poe2/pob/v0.27.0/src`
  (`%LOCALAPPDATA%\poe2\pob\v0.27.0\src` on Windows).
- For quick Lua experiments, the Podman image `localhost/poe2-pob:v0.23.1`
  runs a script against that directory:
  `podman run --rm --network=none --entrypoint luajit -v ~/.local/share/poe2/pob/v0.27.0:/pob:ro,z -v <dir>:/work:ro,z -w /pob/src localhost/poe2-pob:v0.23.1 /work/x.lua`,
  where the script `dofile`s copies of `boot.lua` and `api.lua`. The image
  only provides LuaJIT and lua-utf8: its tag names the PoB it was built with,
  which the mount replaces.
- Gotchas:
  - Raise user-facing Lua errors with `error(msg, 0)`.
  - Serialise requests to Lua with `serialize_none_to_null(false)`, or
    `None` arrives as a truthy userdata instead of nil.
  - `Pob::start` changes the working directory, so read user files before it.
  - PoB reports load errors via `launch.promptMsg`; `poe2.load` turns that
    into an error.
  - PoB classes are constructed as `new("Item"):Item(raw)`; `new` refuses
    constructor arguments.
- Verify changes against the real build, not only the tests:
  `poe2 stats tests/fixtures/blood-mage.pob`, or a current build of the
  user's (ask for a build file, code or link: poe.ninja no longer serves
  characters); trade and price checks use the current challenge league
  unless `--league` names another.

## Reference

Facts checked against the live services; recheck them when something breaks.

- **Trade API.**
  - Search: `POST /api/trade2/search/poe2/<league>`, returning at most 100
    listing ids. Fetch: `GET /api/trade2/fetch/<ids>?query=<search id>`, 10 ids
    per request. Plain searches work anonymously; weighted ones need a login.
    `GET /api/trade2/data/leagues` lists the leagues by the names poe.ninja
    also uses.
  - A search's id is its query (the filters alone, without the sort), gzipped
    and base64url-encoded. PoB builds its trade links the same way,
    `/trade2/search/poe2/<league>/<id>`, and reads a pasted link's query back
    out of the id.
  - Rate limits come from the response headers, one rule set per name in
    `X-Rate-Limit-Rules` (`Ip`, and `Account` when logged in); the limiter
    learns and merges them. Logged in, searches allowed 3 per 5s, 8 per 10s,
    15 per 60s, 60 per 300s and 600 per 3h; fetches 6 and 12 per 4s, 16 per
    12s, 100 per 300s and 1000 per 3h. Anonymously, in December 2026:
    searches 5 per 10s, 15 per 60s, 30 per 300s and 600 per 6h; fetches 12
    per 4s, 16 per 12s, 50 per 300s and 1000 per 6h.
  - `statgroup.N` in a sort counts only the weighted-sum groups, not every
    stat group.
  - "Query is too complex" depends on the stats and on how many weighted sums
    a query has, not on a filter count: one sum passed with 89 filters, three
    failed with 14. Searches retry with fewer of PoB's weights.
  - Instant buyout listings carry a gold `fee` instead of a whisper, and
    only when logged in a hideout token as well. In-person listings of
    offline sellers (status `any`) carry no whisper.
  - The price filter converts currencies at the site's own rates, which
    differ from poe.ninja's; budgets are enforced again after fetching.
- **poe.ninja.** Its API reference (https://poe.ninja/docs/api) supports the
  economy endpoints alone, and names the builds, profiles and Path of
  Building endpoints as internal. The routes `ninja.rs` read characters from
  are gone: do not look for their successors. `source.rs` refuses
  poe.ninja's build pastes as well, though PoB's list of build sites has
  them. Unique prices come from
  `/poe2/api/economy/stash/current/item/overview?league=<name>&type=UniqueArmours`
  (also `UniqueWeapons`, `UniqueAccessories`, `UniqueJewels`, `UniqueFlasks`,
  `UniqueCharms`), with `primaryValue` in divines. Currency comes from
  `/poe2/api/economy/exchange/current/overview?league=<name>&type=Currency`,
  and the other exchange overviews the same way: `Fragments`, `Abyss`,
  `UncutGems`, `LineageSupportGems`, `Essences`, `SoulCores`, `Idols`,
  `Runes`, `Ritual` (omens), `Expedition`, `Delirium` (liquid emotions),
  `Breach` (catalysts), `Verisium` and `Forgemarks` (forgemarks and
  bloodmarks, which the site's sidebar hides). The list is the site's
  economy menu, in its frontend bundle (the pages with
  `availableViews: ["exchange"]`), and in the API reference.
  League names match the trade site's; `/poe2/api/economy/leagues` lists
  them, the current challenge league first. ETags are weak and unquoted
  (`W/0e9f...`) and give a 304 only when sent back verbatim in
  `If-None-Match`; the cache revalidates with them after its hour.
- **Share links.** `?q=<percent-encoded query>` with the base type, the
  seller's `Name#1234` in `filters.trade_filters.filters.account.input`,
  status `any` and two of the item's stats (ids from each mod's `hash`,
  option stats such as conquerors as the whole `id|option`) finds just that
  listing. Desecrated and crafted mods sit in `explicitMods` with their own
  domain and a `flags` entry, which PoB writes as `{desecrated}`. The `?q=`
  form was not rechecked for 1.0, as the site's pages now sit behind a
  browser check. Should it stop working, a link built from the search id
  form above needs no request either, but carries no sort.
- **PoB internals in use.**
  - `CombinedDPS` is damage per use for skills with `skillData.showAverage`
    (the "per use" skills).
  - Skills granted by the tree carry `group.source = "Tree:<id>"`. Weapons'
    default attacks are generated groups with `group.source = "Default Attack"`,
    bound to their weapon's set.
  - A skill an item grants lives in a group of that item (`group.sourceItem`,
    `group.slot`, a `source` naming the item). Equipping another item for real
    removes the group and appends one for the new item's skill, and
    `build.mainSocketGroup` keeps its index: `followMainSkill` moves it. A
    calculator override (`repItem`) leaves the groups alone, so it rates the
    new item with the old item's skill at its level: `whatif` equips an item
    for real in the slot that grants the main skill, while `trade search`
    still ranks that slot's listings with the override.
  - PoB's trade window writes item text without the listing's
    `grantedSkills`; `withGrantedSkills` adds them as implicit lines
    (`Grants Skill: Level 13 Firebolt`), as PoB's character import does.
  - A build has two weapon sets, or three with the `AdditionalWeaponSet`
    flag ("Gain an additional Weapon Set") or with the third active:
    `itemsTab:GetWeaponSetCount()`. The Items tab's active one is
    `activeItemSet.weaponSet` (1 to 3), and `weaponSetSlotName(slot, set)`
    names a set's slots (`Weapon 1`, `Weapon 1 Swap`, `Weapon 1 Set 3`).
  - Skill groups can be bound to weapon sets (`set1`, `set2`, `set3`). PoB
    calculates the main skill's set; groups on every set follow the Items
    tab's active set. A recalculation binds a group the active set's weapons
    cannot use to another set, and it stays bound.
  - PoB rebuilds socketed rune and soul core mods from the item's `Rune:`
    names with its current rune data (inferring the names from `{rune}` lines
    when missing), so rune values follow the data, not the item text.
  - The trade query generator keeps only as many weights as fit the site's
    complexity limit (about 31), and adds empty `and` and `not` groups. It
    hands its callback the query as a table of the filters alone, which PoB
    posts as `{ query = ..., sort = { ["statgroup.0"] = "desc" } }`.
  - `data.itemBases` is keyed by the game's base type id; several bases can
    share one `name`, which is what the trade site searches by.
  - A mod line's tier counts the mods of its group that can roll on the base
    (`item:GetModSpawnWeight(mod)` above 0). 1.0 gave some a weight of 0,
    among them staves' increased Lightning Damage prefixes and their suffixes
    for spell skill levels, so an item from before it can carry lines without
    a tier.
  - PoB keeps a passive tree per game version (`0_1` to `1_0`). A build stays
    on the tree it was saved with until converted
    (`build.treeTab:ConvertToVersion`), which drops passives the new tree
    lacks. Loading a build on an older tree loads that tree as well, about
    two seconds; boot loads only the newest.
  - Quest rewards are passive nodes since 1.0 (PoB-PoE2 #2951 and #2970), and
    their config options are gone: a build from before 1.0 loses its quest
    rewards (Spirit, resistances, charm slots), while a 1.0 import has them
    as allocated nodes.
  - The weighted-search defaults are `FullDPS` 1.0 and `TotalEHP` 0.5.
  - The main skill is `build.mainSocketGroup` and that group's
    `mainActiveSkill` (an index into its `displaySkillList`, which only
    groups on the calculated weapon set have). Config options are
    `build.configTab.input[var]`, followed by `configTab:BuildModList()`;
    `configTab.varControls[var].shown()` is the GUI's test of whether an
    option matters to the build.
  - `output.CharmLimit` is only set in breakdowns; the charm count comes from
    the `CharmLimit` mods, which include quest rewards.
  - Jewel sockets are slots named `Jewel <node id>`, usable when the node is
    in `build.spec.allocNodes`.

## Releases

- `dist` (pinned in `mise.toml`, configured in `dist-workspace.toml`) builds
  Linux, macOS and Windows binaries and shell and PowerShell installers.
  GitHub Actions runs it for a pushed version tag (`.github/workflows/release.yml`,
  generated by `mise x -- dist generate`; regenerate it rather than editing it).
- A release bumps the version in `Cargo.toml` and `.claude-plugin/plugin.json`
  together, then tags `vX.Y.Z` on main.
- `.github/workflows/ci.yml` runs fmt, clippy and the tests, including the PoB
  ones, on Linux, macOS and Windows for every push to main.
- The repo is also a Claude Code plugin marketplace (`.claude-plugin/`) that
  ships `skills/poe2`.

## Conventions

- Commit messages use conventional commits (`feat:`, `fix:`), and carry no
  attribution lines.
- In prose, comments and output, never use em dashes.
- Control flow blocks (`if`, `for`, `match`, ...) get a blank line before and
  after, except as the first or last statement in their block.
- Comment density and naming follow the surrounding code: doc comments explain
  why, not what.
