---
name: poe2
description: >-
  Analyse and improve Path of Exile 2 builds with the `poe2` CLI, which runs
  the real Path of Building engine. Use when the user asks about a PoE2
  character or build (DPS, defences, EHP, max hit, skills), whether an item is
  an upgrade, which passives to take next, which mods to look for on a slot,
  or about PoE2 mods, gems and uniques, or wants to buy upgrades on the trade
  site or know prices. Triggers: a poe.ninja/poe2 URL, a PoB build code or
  pobb.in link, pasted item text, "my character", "my build", "is this an
  upgrade", "what should I craft", "which runes", "which passive next",
  "find me boots", "best upgrade for my budget", "what is a divine worth",
  "follow this guide", "what changed on my character", "can I run this
  waystone", "find me tablets".
---

# poe2: PoE2 build analysis

`poe2` calculates builds with Path of Building (PoB-PoE2) running headless
inside the binary, and answers game-data questions from PoB's data. Its numbers
match PoB and poe.ninja. Never estimate stats or state mod, gem or unique facts
from memory when `poe2` can calculate or look them up.

If `poe2` is not installed (`poe2 --version` fails), tell the user how to
install it and wait for them; installing runs code from the internet, so it is
their call. On macOS and Linux:
`curl --proto '=https' --tlsv1.2 -LsSf https://github.com/bkolof/poe2-cli/releases/latest/download/poe2-installer.sh | sh`.
On Windows, in PowerShell:
`powershell -ExecutionPolicy Bypass -c "irm https://github.com/bkolof/poe2-cli/releases/latest/download/poe2-installer.ps1 | iex"`.
A new terminal picks up the PATH change.

If `poe2` is installed but fails with "Access denied" or "not found" inside a
sandbox (Codex on Windows runs only programs from system folders, and `poe2`
needs network access), run it outside the sandbox, asking the user to approve
that. For Codex, a rule in `~/.codex/rules/default.rules` allows it for good:
`prefix_rule(pattern=["poe2"], decision="allow")`, followed by a full restart of
Codex.

## Naming a build

Every build command takes a BUILD, which can be:

- a poe.ninja profile URL, `https://poe.ninja/poe2/profile/<account>/<league>/character/<name>`
- `account/character`, such as `Name#1234/Koftespies` (quote it in the shell)
- a link to a build site PoB imports from: pobb.in, poe.ninja/poe2/pob, Maxroll, poe2db, pastebin
- a file with a build code or PoB XML, `-` for stdin, or a raw build code

`poe2 chars 'Name#1234'` lists an account's public characters. If the user
names a character but not the account, ask for it.

## Commands

| Question | Command |
|---|---|
| What are my stats? | `poe2 stats BUILD` (PoB's sidebar) |
| What gear, gems, passives and config does it have? | `poe2 sheet BUILD` |
| One item's text, to edit and compare | `poe2 sheet BUILD --slot Gloves` |
| Which skills do damage? | `poe2 skills BUILD` |
| Is this item an upgrade? | `poe2 whatif BUILD --item - [--slot "Ring 1"]` with the item text on stdin |
| What if I (un)allocate a passive? | `poe2 whatif BUILD --allocate NAME --unallocate NAME` (repeatable, names or node ids) |
| Several changes together (items, runes, gems, mods, passives) | `poe2 whatif BUILD --item "Weapon 1=staff.txt" --rune "Weapon 1=Soul Core of Topotante" --gem "Spark: +Brutality I"` |
| What if my item had this mod, or lost that one? | `poe2 whatif BUILD --add-mod "Gloves=TEXT" --remove-mod "Gloves=TEXT"` |
| How does my build differ from a guide or another build? | `poe2 diff BUILD OTHER [--variant NAME] [--value]` |
| What changed on my character? | `poe2 diff 'Name#1234/Char' [--value]` |
| Which passives next? | `poe2 tree BUILD [--by balanced\|dps\|ehp] [--distance 4] [--limit 15]` |
| What should I craft or buy for a slot? | `poe2 upgrades BUILD --slot Boots [--by ...]` |
| Buy it or craft it | `poe2 craft BUILD --slot Gloves --mod "Arcane Surge" [--require STAT] [--budget 5] [--no-market]` |
| Which uniques are worth buying? | `poe2 uniques-for BUILD --slot Boots [--budget 2]` |
| Which runes and soul cores for my sockets? | `poe2 runes BUILD [--slot "Weapon 1"] [--by ...] [--limit 5]` |
| Run this waystone or re-roll it? | `poe2 map BUILD --item waystone.txt` |
| Find the best items to buy | `poe2 trade search BUILD --slot Boots --budget 5 [--require "movement speed=25"] [--open]` |
| A specific unique or base, calculated | `poe2 trade search BUILD --slot Boots --name "Atziri's Step"` or `--base "Silk Slippers"` |
| Buy a gem, rune, soul core or unique (no build needed) | `poe2 trade search --name "Oisín's Oath" [--status securable]` |
| Find a jewel | `poe2 trade search BUILD --slot jewel [--jewel-type radius]` |
| Best upgrade in every slot | `poe2 trade scan BUILD --budget 5 [--slot Boots --slot Gloves]` |
| Find a trade site stat | `poe2 trade stats "fire resistance"` |
| What is this item worth? | `poe2 price --item -` with the item text on stdin |
| What is my gear worth? | `poe2 price BUILD` |
| Currency Exchange prices: currency, runes, soul cores, gems, omens, ... | `poe2 prices [--type runes] [NAME]` |
| A page to share with the plan | `poe2 report BUILD --budget 5 [--slot Boots ...] [--scan scan.json] --notes notes.md -o page.html` |
| PoB code for the GUI | `poe2 export BUILD` |
| Mods, gems, uniques | `poe2 mods "movement speed" [--base "Silk Slippers"]`, `poe2 gems NAME`, `poe2 uniques NAME` |

Every command takes `--json`; extract what you need with `jq` rather than
reading it all: `poe2 stats BUILD --json | jq '.stats | {Life, EnergyShield, TotalEHP}'`.
Build commands take a few seconds each; the very first run downloads PoB
(about 430 MB), so tell the user when that happens.

Slots are named `Weapon 1`, `Weapon 2`, `Helmet`, `Body Armour`, `Gloves`,
`Boots`, `Amulet`, `Ring 1`, `Ring 2`, `Belt`, `Charm 1` to `3`, `Flask 1`
and `2`; the weapon swap set's are `Weapon 1 Swap` and `Weapon 2 Swap`, and a
Martial Artist's tattoo slots `Gloves Rune #1` and so on. Jewel sockets are
`Jewel <node id>`; for trade searches and `uniques-for`, `jewel` picks an
empty allocated socket, or the error lists the filled ones.

## The main skill, config and thresholds

These work on every build command (stats, sheet, whatif, tree, upgrades,
runes, craft, trade search and scan, report, export, ...).

- Every header names the main skill PoB calculates. It warns when that skill
  deals no damage (a herald, a buff, a disabled skill), and when a skill in
  the build reads a number option in PoB's config that is unset, or the
  build has a resource PoB counts as none until it is set: Rage (with the
  build's maximum), and charges a mod in the build scales with. PoB counts
  them as 0. poe.ninja's choice of main skill can differ from the one the
  user plays: check the header.
- When the skills reserve more Spirit than the build has, every header (and
  the top of `report`'s page) says so first: each skill's reservation, the
  total and the shortfall (`build.spiritShortfall` in `--json`). PoB still
  calculates every reserving skill as running, so its DPS and EHP include a
  skill the game would not run, and gaining Spirit never shows as a gain in
  PoB's numbers. Tell the user, ask which skill they keep off in the game,
  and look for Spirit before other upgrades.
- Every header also names the enemy PoB calculates against (`build.enemy`
  in `--json`). PoB's "Is the enemy a Boss?" defaults to a Guardian/Pinnacle
  Boss, and most builds never change it: DPS is then against a boss's
  resistances and damage taken, max hits against its damage, and every
  ranking (`tree`, `upgrades`, `runes`, trade searches) is a boss ranking.
  Penetration, for one, gains far more against bosses: jewels that rank +10%
  there can lose DPS against normal monsters. Ask whether the user wants
  their mapping or their bossing improved, and for mapping pass
  `--config "Is the enemy a Boss=No"`. Nothing shows both at once; when both
  matter, run the command once for each and compare.
- PoB counts every equipped charm (within the charm limit) as active all
  the time, so "while you have an active Charm" mods count as always on.
  The game uses a charm only on its condition ("Used when you become
  Frozen"), so those mods are on only for its duration after that. A header
  note names the build's such mods and its charms (`build.charmUptime` in
  `--json`); `whatif` notes it for a change that brings such mods. Judge the
  uptime from the charm's condition and say that PoB's number is an upper
  bound. Trade searches calculate and rank listings with such mods without
  them, a lower bound, so a jewel with "increased Damage while you have an
  active Charm" no longer tops jewel searches on it; a note counts such
  listings and each is marked "active-Charm mods not ranked; with them DPS
  +10.8%, EHP +0.0%" (`charm` in `--json`: the lines and PoB's impact with
  them). When the
  charm is up most of the time, weigh the listing between the two.
- `--skill NAME` makes a skill the main one (case does not matter, a unique
  prefix is enough; otherwise the error lists the build's skills).
  `export --skill` saves the choice in the code.
- `--config OPTION=VALUE` (repeatable) sets a PoB config option by its label
  in PoB's config tab ("Is the enemy Shocked", "Total Resonance Count") or
  its var (`conditionEnemyShocked`). Checks take `true` or `false`, lists a
  choice's label ("Is the enemy a Boss=Standard Boss"), counts a whole
  number. An unknown name lists similar options. `sheet` shows the config the
  build already sets; the rest is PoB's defaults (poe.ninja's for poe.ninja
  builds).
- PoB counts a mod that needs a condition (an Ignited or Chilled enemy,
  "Have you Crit Recently") at full value whenever the config sets that
  condition, and imported configs often set several (the enemy Bleeding,
  Ignited and Chilled at once). So `tree`, `upgrades`, trade
  listings and `whatif` mark candidates whose value depends on a condition
  the config sets, from PoB's reading of their mods, in one note per
  candidate: "counts only while the enemy is Ignited; the config assumes it
  is", or "counts only while the enemy is Chilled or Ignited; the config
  assumes both" (`conditions` in `--json`; `whatif`'s note starts "part of
  the change"). Rankings stay as PoB
  calculates them. A lightning build ranking "against Ignited Enemies"
  passives high usually does not ignite: ask, and turn the condition off with
  `--config "Is the enemy Ignited=false"` when it does not hold.
- Ask the user about the unset options the header names. Trinity's damage
  bonus does nothing until "Total Resonance Count" is set: ask their usual
  count (up to 300) and pass `--config "Total Resonance Count=N"`, or Trinity
  builds look weaker than they are. Rage is more attack damage (1% per
  point at base): ask how much the user usually has in fights (often the
  maximum the header names) and pass `--config "Rage=N"`, or every attack
  looks about that much weaker than in the game.
- Check the thresholds a build depends on for every candidate. Some are
  automatic: a capped resistance that falls below its cap, crit chance that
  falls below 100%, movement speed lost ("loses movement speed: +31.0% to
  +1.9%", PoB's Movement Speed Modifier as `stats` shows it; PoB gives
  movement speed no weight), an augment past its limit, Spirit or attributes the build
  no longer has (PoB keeps counting skills without enough Spirit and items
  and gems with unmet requirements; the game disables them). Enough Spirit
  for the reservations is always checked, also for a build already short of
  it, so `--keep "SpiritUnreserved>=0"` is not needed. Name any other
  with `--keep STAT>=N` (repeatable; also `<=`, `>`, `<`), a key of
  `poe2 stats BUILD --json` (`CritChance`, `FireResist`,
  `LifeRegenRecovery`, `Minion.Life`, ...; case does not matter): for
  example `--keep "CritChance>=100"` for Cast on Critical, or
  `--keep "LifeRegenRecovery>=50"` for a build that needs its regeneration.
  Changes that break a threshold get a warning in `whatif`, `tree` and
  `upgrades`; trade searches leave such items out of the best value list,
  and `uniques-for` lists them apart from the upgrades.
- A threshold the build does not meet as it is (a `--keep` it fails, which
  gets a note, or Spirit short of its reservations) is checked the other
  way: a change that moves further from it is a problem as above ("moves
  further from the unmet --keep ...", "reserves 30 more Spirit than the build
  has, 10 more than before"), and one that meets it or moves toward it is
  marked ("meets --keep ...", "covers the Spirit shortfall", "covers 50% of
  the Spirit shortfall"; `thresholds` in `--json`, with the share of the gap
  closed as `progress`). Rankings credit such a change with up to 100 points
  of the ranking's percent per threshold: 50 in proportion to the gap it
  closes and 50 more for meeting it. So a Spirit amulet that covers the
  shortfall ranks above one with 20% more DPS that does not, as the build
  cannot run all its skills without it. Trade listings, `uniques-for` and
  `runes` show that credit apart from the rest of the score, as "-13.3 + 100 Spirit" (a
  keep threshold is named as given); `--json` keeps `score` as the total and
  adds `scoreBase` and `scoreCredit` (and for `runes`, `notes`: the
  threshold, ward and max hit notes its rows show). A full fix with a negative base still
  costs the build what the base says; tell the user both parts.

## Reading the results

- `stats` starts with the build's warnings: PoB's own (negative unreserved
  Spirit, unmet requirements, augment limits, ...) and elemental resistances
  below their caps (`warnings` in `--json`). Under the header's Spirit
  shortfall line, the text leaves out PoB's "Your unreserved Spirit is
  negative", which says less; `--json` keeps it. The second "Unreserved Spirit"
  row, "(of total)", is the unreserved share in percent.
- `sheet` lists what the build has: each slot's item with its runes and soul
  cores, jewels with their socket node ids, the socket groups (gem levels and
  quality, supports, cost per use, Spirit reserved), allocated keystones,
  notables and ascendancy passives, points used per weapon set, the config
  that differs from PoB's defaults, and PoB's warnings. Use it for a
  character's gear, gems and passives instead of decoding `poe2 export`.
  `sheet --json` has each item's full `text`, and `sheet BUILD --slot SLOT`
  prints just that text; edit it (a mod line, a `Rune:` line) and pass it to
  `whatif --slot SLOT --item FILE`.
- `skills` calculates each skill as if it were the main skill, including the
  weapons' default attacks, marked `(default attack)`. DPS in `stats`,
  `whatif`, `tree` and `upgrades` is the main skill's only; say so.
- "Per use" skills (cooldowns, combos) are rated by PoB by damage per use,
  not per second; do not compare them with DPS figures. For them, attack,
  cast and cooldown speed look worthless: 20% attack speed raises "Attack
  Rate" by 4% but leaves "Combined Total Damage" as it was, and `tree`,
  `upgrades`, `runes` and PoB's trade weights rank speed near zero. Judge
  speed from the rate row yourself, and tell the user it is undervalued.
- `whatif` lists only stats that change, PoB-formatted, with `[better]` or
  `[worse]`. Summarise the trade-off; do not just repeat the list. It names
  the passives it resolved (node ids and points); check they are the ones the
  user meant.
- `tree` totals include the path to each passive, and ranks per point spent.
  `balanced` adds DPS % and EHP %. Passives can share a name; use the node id
  from the output with `whatif --allocate` to check a specific one. In
  `--json`, `maxHitPercent` next to `dpsPercent` and `ehpPercent` is the
  change in the lowest of PoB's max hits per damage type. Passives on paths
  that grant "+5 to any Attribute" count as worth nothing until allocated,
  so paths through them look slightly worse than they are.
- Rankings (`tree`, `upgrades`, `runes`, `uniques-for`, `craft`, trade
  searches and `report`) count defence, which headers name as "defence: EHP,
  or the lowest max hit where noted". The full rule: defence is EHP %, but
  the lowest max hit's change when that falls by more than EHP moves, when
  the change moves Runic Ward, or when PoB's hits survived are whole before
  and after (this point and the two below), and each row where that happens
  says so. A build whose EHP barely depends on energy shield shows EHP -0.0%
  for an item that takes a quarter of it; the lowest max hit's change counts
  instead, and the line says "EHP -0.0% but the lowest max hit -13.3%:
  ranked by the max hit".
- PoB's EHP overweights Runic Ward: it adds the ward on top of life and
  energy shield and swings far more with it than the ward is worth. Taking
  off Runeforged boots with 50 ward can show EHP -38.5% while the max hit
  rises, and Runeforged boots with little else can show EHP +88.4%. So
  whenever a change moves the build's Runic Ward, in either direction,
  rankings count the lowest max hit's change instead of EHP, whatever the
  two do, and the line says "Runic Ward 117 to 67: ranked by the lowest max
  hit (+3.4%) rather than EHP (-38.5%)". `whatif`, which ranks nothing
  itself, notes a change that moves the ward as "Runic Ward 117 to 67:
  searches rank by the lowest max hit (+3.4%) rather than EHP (-38.5%)", so
  a pick checked there reads as the ranking counted it. In `--json`, `ward` holds the ward's `before` and
  `after` when it changes (in `whatif`, under each result's `impact`, with
  the EHP and max hit changes). Without a max hit, EHP
  counts as before. Tell the user both numbers, and do not call a ward item
  an upgrade or a loss by its EHP alone.
- PoB's EHP is the number of hits the build survives times the enemy's hit.
  On some builds PoB's simulation lands on whole hits, and EHP then moves
  only in steps of one hit: with 26 hits, every defence gain is +3.8% or
  nothing, so a +300 ES passive ties with a +375 ES one and a small loss
  shows -0.0%. When the hits are within 0.01 of a whole number before and
  after a change, rankings count the lowest max hit's change instead, in
  both directions. A ranked list says so once, under its header: "Defence:
  the lowest max hit, as PoB's EHP moves in whole hits here (26 hits, steps
  of 3.8%)"; each row that moves EHP or a max hit then shows its own
  "lowest max hit +54.2%" (or how the lowest type moved, below), and rows
  that move neither, such as pure DPS ones, say nothing about it. `whatif`
  prints the whole sentence as a note, "PoB's EHP moves in whole hits here
  (26 hits, steps of 3.8%): searches rank by the lowest max hit (+54.2%)",
  and `runes --json` keeps the ranking's sentence whole in each choice's
  `notes`. Runic Ward's note comes first when both apply. In `--json`,
  `hits` holds PoB's `TotalNumberOfHits` `before` and `after`. Builds whose
  hits are not whole rank as before. Tell the user that EHP moves in steps
  there, and compare defences by the max hits.
- The lowest max hit stops rising once the lowest type passes the next one:
  with chaos lowest and physical just above, +26% chaos resistance and a
  1-point +3% chaos resistance node both score the physical cap. Wherever
  defence counts the lowest max hit, a row then says how the types moved,
  "chaos max hit +54.2%; the lowest is now physical (+2.9%)" (or "the
  lowest is still chaos" for another type). It names a type only when that
  moves more than 10 points further in the better direction than the
  lowest: it rises more, or falls less while the lowest falls. A type that
  moves about as the lowest does, or worse, goes unnamed. A row whose Runic
  Ward or EHP note already gives the lowest max hit leaves it out of this
  one ("...; chaos max hit +29.1%; the lowest is now physical"). `whatif` prints the same line as a note, so a
  +54% chaos max hit that counts as +2.9% reads as such. Rankings (`upgrades`, `tree`, `uniques-for`,
  `runes`, and trade listings at one price) order scores that show the same
  to a tenth by the average change of the max hits over the damage types, so the
  bigger gain comes first; scores stay as they are. In `--json`, `maxHits`
  holds each type's `kind`, `before` and `after`.
- `upgrades` adds the best tier of each mod the slot's item can roll, at a
  middle roll, and shows the item's free prefixes and suffixes. It includes
  the mods only an essence or desecration gives, marked with the essence or
  "desecrated" and the Abyssal lord. Mods marked "needs a free slot" mean
  replacing a mod, so check with `whatif` against the item as it would be.
  When the item is sanctified, corrupted or mirrored, the header says so
  ("The Amulet is sanctified: its mods can't be changed; these show what a
  new base could have"; `locked` in `--json`): the list is then a shopping
  list for a new item, not crafts onto this one.
  Free affixes here and in `craft` are recognised from mod text: a good
  guess, less so with essence, desecrated or hybrid mods.
- `runes` tries every rune, soul core and idol PoB lets each socket take, in
  every socketed item the build uses (seconds for all; `--slot` picks one).
  "In one socket" replaces one augment and keeps the rest; for items with
  several sockets, sets replace more than one, built from the best singles
  and the current augments (it says how many), so check other combinations
  with `whatif --rune`. Augments past a limit PoB counts over the whole
  character (most soul cores are limited to one) and those above the
  character's level are left out and counted; socket-bound ones stay (they
  count as sockets). How many sockets an Artificer's Orb can still add is
  not in PoB's data, so it is not shown. The price is poe.ninja's Currency Exchange price of the augments to buy; "no
  price" includes the "Legacy of" runes, made from uniques and sold on the
  trade site (`trade search --name`). Each slot is ranked with the rest of
  the gear as it is, so picks for two slots can pass a limit together (every
  "Legacy of" rune shares one limit of one): check the final choice with one
  `whatif --rune` per slot.
- `gems` shows a gem's requirements at its max level (character level and
  attributes) and each attribute it needs per gem level; `--json` has the
  character level per gem level too. Support gems need no attributes.
- Some PoB keys are PoE1 leftovers that are always 0 in PoE2, such as
  `SpellSuppressionChance`. Do not present them as weaknesses.

### How fresh the data is

- For a poe.ninja character, every header says how old poe.ninja's snapshot
  is ("updated 2h 14m ago, checked 5m ago"): "updated" is when poe.ninja last
  saw the character change, "checked" when it last looked. `--json` of
  `stats`, `sheet`, `whatif`, `upgrades`, `price BUILD`, `trade search
  --slot` and `trade scan` has it as `snapshot` (the array outputs of
  `skills`, `tree` and `uniques-for` don't). If the user changed gear since,
  say the numbers may be behind, or ask for a PoB code.
- poe.ninja's characters come without weapon set passives: `sheet` shows
  their points as `weapon sets 0 of N` even when the user has spent them, and
  the numbers leave them out. Ask, or use a PoB code of the real build, which
  has them.
- Game data (mods, runes, uniques, the tree) is that of the PoB version the
  poe2 release pins, which can lag behind or run ahead of the game. Runes and
  soul cores are always calculated from PoB's rune data by their names, not
  from the values in the item text; the two can differ (the game's text for
  Soul Core of Topotante says 15% penetration while PoB's data applies 25%).
  When they differ, tell the user which value poe2 used, PoB's.

## Items and what-ifs

Items are compared with the text the game copies with Ctrl+C (in game or on
the trade site). Pass it through a heredoc so nothing needs escaping:

```sh
poe2 whatif 'Name#1234/Char' --item - <<'EOF'
Item Class: Boots
Rarity: Rare
...
EOF
```

Without `--slot`, the item is compared in every slot it fits (both rings, for
example), including the weapon swap set when it has a weapon. Name a swap
slot to compare there anyway; it is compared with that set active. Charms are
compared only in the charm slots the build has.

Several changes are compared together with the unchanged build, in one
result:

```sh
poe2 whatif BUILD \
  --item "Weapon 1=staff.txt" --item "Amulet=amulet.txt" \
  --rune "Weapon 1=Soul Core of Topotante, Greater Iron Rune" \
  --gem "Falling Thunder: -Lightning Attunement" \
  --gem "Falling Thunder: +Brutality I" \
  --gem "Herald of Ice: disable" \
  --add-mod "Gloves=+80 to maximum Life" \
  --allocate "Imbibed Power"
```

- Items: `--item "SLOT=FILE"` (repeatable). With other changes every item
  needs its slot (a single one may take `--slot SLOT` instead); one item
  alone still takes `--item FILE [--slot SLOT]`.
- Runes and soul cores: `--rune "SLOT=NAME, NAME"` sets the augments of the
  item in the slot (after any `--item` for that slot), socket by socket;
  `None` empties a socket, and sockets not listed keep theirs. The item needs
  the sockets already (the error says so; an Artificer's Orb adds one).
  PoB applies an augment past its limit, but `whatif` warns.
- Bonded rune lines count only for a Shaman with Wisdom of the Maji, and a
  Martial Artist with Runic Meridians gets tattoo slots for runes. PoB's
  calculation follows the ascendancy, not the rune text, so the same rune is
  worth more or less by character.
- Gems, in the socket group with a skill (by name or a unique prefix):
  `"SKILL: +SUPPORT"` adds a support at its natural max level,
  `"SKILL: -GEM"` removes a gem, `"SKILL: [GEM] level=N quality=N"` sets a
  gem's level or quality (the skill's own gem without GEM), and
  `"SKILL: disable"` or `"SKILL: enable"` the whole group. Pass a support's
  tier, "Brutality I", not "Brutality" (PoB then says the name is
  ambiguous). A note says when an added support does not support the skill.
- Mod lines: `--add-mod "SLOT=TEXT"` adds a line to the item in the slot, as
  PoB's item editor does (write the rolled value: "12% chance to ...", not a
  range); `--remove-mod "SLOT=TEXT"` takes out the one line that contains
  TEXT (the error lists the lines when none or several do).
- Passives: `--allocate` and `--unallocate`, by name or node id.
- Jewels: a socket that is not allocated yet is allocated in the same
  command, `--allocate 21984 --slot "Jewel 21984"`;
  `whatif BUILD --allocate "Jewel Socket"` names the closest socket.
- Timeless jewels (Undying Hate and the like) are socketed for real, so the
  passives in their radius are conquered as in game. For keystones PoB uses
  only the conqueror, not the seed (nor does it check the seed's range): any
  Tecrod jewel gives the same keystone, so poe2 cannot tell seeds apart
  there. Compare and search by conqueror (`trade search --require "Tecrod"`
  finds that conqueror at any seed). The text needs its `Radius:` line; when
  a hand-typed unique leaves it out, poe2 takes it from PoB's unique.
- Catalysts: items from a build export or `sheet` carry `Catalyst:` and
  `CatalystQuality:` lines with unscaled values, and `whatif` and `price`
  scale the matching mods by them. An export whose values already include
  the catalyst counts it twice; text copied in game shows scaled values with
  a `Quality (... Modifiers)` line instead and counts once. The build's own
  equipped items are calculated as PoB has them, without the catalyst, so its
  stats leave the catalyst out, and comparing an item with itself in its slot
  shows the catalyst's gain.

### Screenshots

When the user shares a screenshot of an item tooltip instead of its text:

1. Transcribe it into Ctrl+C item text: `Item Class`, `Rarity`, the name and
   base on their own lines, then every mod line exactly as shown, with its
   numbers. Keep implicit, rune and enchant lines, and `Corrupted` if shown.
2. Show the transcription to the user and ask them to check it before
   running anything. Digits in screenshots are easy to misread.
3. Run `whatif` with the confirmed text. If PoB does not recognise the item,
   the base name is usually wrong; check it with `poe2 uniques` or
   `poe2 mods --base`.

Say that the numbers come from a transcription; Ctrl+C text is more reliable.

## Following a guide, and what changed

`poe2 diff BUILD OTHER` compares two builds: class and level, passives added
and removed (keystones, notables, jewel sockets and ascendancy passives by
name, small ones counted by name, each weapon set's passives apart), active
skills, the supports of each skill group against its counterpart in OTHER,
and gear per slot with the mods that differ. `+` is what OTHER has and BUILD
lacks, `-` the reverse.

- Groups pair up by their active skills, the most alike first: a skill in
  its own group in both builds pairs with that group, even when OTHER also
  socketed it in a meta gem. A group headed "(the other group also has
  Hollow Form)" is paired with a group of OTHER that has more active skills,
  such as the meta gem the skill sits in there.
- Skills the passive tree grants (an ascendancy's Hollow Focus) are not
  listed as added or removed: their passives are. Their supports are
  compared like any group's.

- "Follow this guide", "what am I missing": the user's character is BUILD,
  the guide is OTHER.
  - A guide on pobb.in, Maxroll or another site PoB imports from: pass the
    link. A PoB code is one build; guides with several stages ("league
    start", "endgame") often have one code for one of them only, so ask which
    stage it is when that matters.
  - A Mobalytics guide cannot be fetched (the site answers anything but a
    real browser with a challenge). Save it from a headed browser: with
    Playwright, `browser_navigate` to the guide, then `browser_evaluate` with
    `() => JSON.stringify(window.__PRELOADED_STATE__)` and save the result
    to a file (the Playwright MCP needs `--isolated` when another browser
    holds its profile), or have the user save the page (Ctrl+S). Pass the
    file as OTHER. Without `--variant`, the error lists the guide's
    variants; `--variant` takes a name, the start or a part of one, or an
    id. The output names the guide's one PoB code if it has one: a single
    build for all variants, usually not the chosen one, so compare with the
    variant unless the user wants that build.
  - Mobalytics items the author put together on the site are lists of the
    mods wanted, at the site's lowest tiers: they show as mods to look for
    (`+#% to Fire Resistance`) and are not valued. Items imported from the
    game or PoB are real and are valued. What PoB does not know (a gem or
    mod id) is listed at the end.
- "What changed", "what did I do since": pass one BUILD, a poe.ninja
  character. Every command that loads a character saves its build (the last
  five different ones); diff compares the current build with the last
  different one. The first time there is none yet, and the error says so.
  `--skill` and `--config` apply to both: the header shows the current build
  with them, and `--value` measures in the saved build with them.
- `--value` adds PoB's value for each piece OTHER has, added on its own to
  BUILD (for one BUILD, to the saved build): each missing keystone, notable
  and ascendancy passive with its path, all missing passives at once (fewer
  points than the paths added up), each item in its slot, and each support
  added to a group that pairs up. It does not value weapon-set passives, new
  skills, gem levels, items in the other weapon set or in unallocated jewel
  sockets, supports of a skill that is not the main one (the reason names
  `--skill`), or ascendancy passives of another ascendancy. DPS is the main
  skill's. Present the valued pieces as a plan: the passives worth their
  points first, then the items, and say what could not be valued.

## Maps and tablets

`poe2 map BUILD --item waystone.txt` takes a waystone's Ctrl+C text (or a
listing's `itemText`) and measures each mod line in the build on its own,
then all together: DPS %, EHP % and max hit (the biggest change of any damage
type's max hit), with the problems the other commands flag (resistances below
their caps, crit chance below 100%, `--keep` thresholds) and regeneration or
leech that falls by 10% or more. "All together" lists PoB's stat changes too.
Set the build's config first (Rage, charges; the header names what is unset).

- How PoB reads each line is shown: PoB's map mod data where it has the line
  (written for PoE1, so only a few lines match), else PoB's mod parser with
  the line in the character's terms ("Monsters have ..." as "Nearby Enemies
  have ...", "Players have ..." as the character's own mod, "-7% maximum
  Player Resistances" as "-7% to all maximum Resistances"). Check the
  modifiers it names.
- Lines PoB cannot read are listed as not modelled: ground effects, "Monsters
  are Armoured" or "Evasive", Break Armour, extra projectiles, ailment
  application. Judge those yourself and say that you did.
- 0% does not always mean harmless: PoB reads some mods but its numbers do not
  use them. Monster penetration (PoB takes the enemy's penetration from its
  config), speed and thresholds change nothing here. Monster life and energy
  shield do not either (DPS is per second, not time to kill), so those lines
  carry a note, "slower kills: enemies have 24% more life"; count them as
  longer fights, worse for builds that already kill slowly. Periodic curses
  count as always on.
- A mod is dangerous for the build when it causes a problem or costs 10% or
  more of DPS, EHP or a max hit. `--json` lists their trade stats as
  `exclude`; pass each as `--exclude ID` to waystone searches, such as
  `trade search BUILD --filter category=map.waystone --filter map_tier=15 --exclude explicit.stat_3376488707`.
  Running `map` on a few waystones collects the build's dangerous mods.

Tablets (and waystones' rewards) are ranked by the user's own priorities:
PoB cannot value map rewards, so there are no built-in weights. Ask what the
user farms, then weigh those stats in a `--sum` and sort by it (a weighted sum
needs the trade login):

```sh
poe2 trade search BUILD --base "Abyss Tablet" --filter rarity=rare \
  --sum "Abyss Pits=3, additional Rogue Exile=2, additional Abyss=2, Rarity of Items found in Map=1" \
  --sort sum:1 [--require "uses remaining=5"] [--budget 1]
```

Keep `--filter rarity=rare` when ranking by a sum: unique tablets roll far
bigger numbers (Unforeseen Consequences' "18 additional Abysses" counts 18
times its weight) and would top every list. Search uniques by `--name`.

The sum is each stat's value times its weight, and a stat without a number
("Abyss Pits in Map are twice as likely to have Rewards") counts as 1, so
"12% increased Rarity" weighted 1 outweighs it at 3: scale the weights to
the numbers. The output lists the listings in the order of the sum, each with
its sum, mods and price, and those with the same sum cheapest first. The site
orders ties as it likes, so only the fetched listings (`--fetch`, default 30)
are put in order: with many ties, fetch more or set a `--budget`. A tablet's
uses are a pseudo stat, `--require "uses remaining=5"`.

## Buying

Budgets are in divines unless marked: `5`, `5div`, `300ex`, `20c`. Prices come
from poe.ninja, for the character's league.

- `uniques-for` needs no login: it calculates every unique that fits the slot
  and joins poe.ninja prices. Try it before a trade search for slots where
  uniques are common. Uniques are judged as trade listings are: those that
  would score but break something the build depends on (a threshold, a
  capped resistance, movement speed, attributes it cannot wear them with, a
  lowest max hit that falls by more than 20%) are not upgrades; they follow
  under "N more would break something the build depends on:", each with
  what it breaks (`upgrade` false in `--json`, which also has `score`,
  `scoreBase` and `scoreCredit`). `--limit` applies to each list.
- `trade search` lets PoB weight a trade site search by what each stat is
  worth to the build, fetches the best matches (`--fetch`, default 30) and
  calculates every one with PoB. It lists the best value at each price: each
  step up in price beats every cheaper listing by more than half a point of
  score, so listings that score the same at a higher price are not steps.
  Items that break a threshold (see
  above) are left out of that list; pass the build's `--keep` thresholds.
  When fewer are ranked than fetched, the line after the query says why:
  listings over the budget at poe.ninja's rates (the site's price filter
  uses its own), or ones PoB could not read (`fetched` and `calculated` in
  `--json`). With a `--budget`, a search fetches more listings to make up
  those over it, up to twice `--fetch`, so it can report more fetched than
  `--fetch`. The site returns listings tied in its sort in any order and
  takes only one sort key, so two runs of a search can fetch different
  listings; those fetched rank the same way every run (listings at the same
  price and score by listing id).
- Weighted searches (`trade search` and `trade scan`) of weapon and armour
  slots require at most the build's Strength, Dexterity and Intelligence,
  with the site's requirement filters, as an item's own attributes never
  meet its requirements; a note says so. `--filter dex=..N` replaces one
  cap, say for a build about to gain Dexterity elsewhere. Jewellery and
  jewels are not capped, as the site would leave out every item without
  attribute requirements.
- PoB only weighs stats that change DPS or EHP. For stats a player still
  wants, add `--require "STAT=N"` (a text to find the trade site stat by,
  then a minimum). Movement speed on boots is kept by default: a weighted
  `trade search`, `trade scan` or `report` (scanning) of boots with movement
  speed requires as much (`--require "movement speed=30"`), and a note says
  so; your own movement speed `--require` replaces it (a lower one lets
  slower boots in, and those still get the "loses movement speed" problem).
  When listings are left out for losing what the current
  item gives (an attribute a gem needs, Spirit for the reservations, a
  capped resistance, the boots' movement speed), the output ends with the exact requirement that keeps
  it: "Keep what the Weapon 2 gives: --require "intelligence=17" (Unleash
  needs 147 Intelligence, the build has 130 without it)". Search again with
  it. A stat text several trade stats share (the two "+# to Spirit" stats)
  matches any of them.
- PoB's weights never include Spirit: it calculates every reserving skill as
  running with or without the Spirit. So when the build is short on Spirit
  (the header says so), a weighted `trade search` or `trade scan` of an
  amulet, body armour or sceptre requires Spirit on its own: what the
  current item gives plus the shortfall (`--require "spirit=N"`, or
  `--filter spirit=N` for a sceptre's base Spirit), with PoB's minimum weight
  at 0, else it would leave out nearly every item with Spirit. When the
  build's smallest Spirit skill reserves less than the shortfall, the
  requirement is only what dropping that skill would leave short, so items
  that close most of the gap show up too; the partial credit (see above)
  ranks those that cover all of it first. The note says so and names the
  skill: ask the user whether they would drop it. A listing that covers
  the shortfall only without that skill is marked "covers 67% of the Spirit
  shortfall (-51 to -17 unreserved), all of it without Convalescence"
  (`without` in its `thresholds`). When dropping it covers
  the shortfall on its own, the search still requires all of it, for items
  that let the build keep every skill. When nothing matches, no single item
  covers it: combine slots or reserve less. Your own `--min-weight` keeps
  that minimum (the note then gives the flags to add), and your own Spirit
  `--require` or `--filter` replaces the automatic one.
- A weighted search whose minimum weight is below PoB's (the Spirit
  search's 0, or your own low `--min-weight`) also requires half of the
  slot item's main defence: the one it gives the build most of, energy
  shield, armour, evasion or life, when at least a tenth of the build's.
  That is `--filter es=N` (or `ar`, `ev`), or `--require "maximum life=N"`.
  Without it the site's first listings are the ones PoB's sum favours, which
  can all trade that defence away for Spirit. A note says what was added;
  your own filter or requirement on it replaces it.
- A listing that lowers the lowest max hit by more than 20% is a problem
  ("lowest max hit falls by more than 20%: -34.0%"), like a resistance
  below its cap, so the Spirit credit alone cannot make it best value. The
  rejected list then ends with the requirement that keeps the main defence:
  "Keep what the Body Armour gives: --filter es=168 (half its 337 energy
  shield, which give 76% of the build's)". Smaller losses are ranked as
  usual, by EHP or the max hit.
- `--name` (a unique) or `--base` (an item base) replaces PoB's weighted
  search: it finds those items, cheapest first, and still calculates each in
  the slot. The advanced options below apply too, except `--min-weight` and
  `--sort pob`.
- In a jewel socket, `--jewel-type radius` searches radius jewels (Time-Lost)
  instead of base jewels. Search both: they weigh different mods.
- Without `--slot`, `trade search --name NAME` lists the cheapest listings of
  a unique, gem, rune, soul core or anything else by name (or `--base` for a
  base), with nothing calculated, so no build is needed; a BUILD only sets
  the league and caps the level to wear it. Names match poe.ninja's without
  accents or case (`oisin's oath`). `--require`, `--filter` and the other
  options still apply. `--filter category=map.waystone` (or `map.tablet`,
  `jewel`, ...: the site's category ids) searches a whole category without a
  name or base. Each listing shows its properties (a waystone's revives,
  item and monster rarity, pack size; stack size, quality; a flask's or
  charm's recovery, duration and charges) and its mod lines, a tablet's uses
  among them; `--json` has them as `properties` (a `name` and `value`, or
  only a `name` such as "Lasts 1 Second" when the values are in the text)
  and `mods`, and items with a rarity have `itemText` for `whatif` and `map`.
- `--status` picks the listings: `securable` is instant buyout only (bought
  on the site, even from offline sellers), `available` (the default) adds
  sellers who are online and trade in person, `online` is only those, and
  `any` includes offline sellers, who cannot sell right now. Only in-person
  listings carry a whisper.
- `--open` opens the search on the trade site in the user's default browser.
  When a browser that a tool drives is running (such as the Playwright MCP's
  Chromium), the page can land there and block the tool; give the user the
  link instead.
- Every listing comes with a trade site link that finds just that listing,
  for anyone, logged in or not: share it with someone who has no trade login.
  With `--json`, each listing has it as `url`, and the search's own page is
  `url` at the top level.
- To check a listing with `whatif`, pass its `itemText` from `--json` as it
  is: `jq -r '.search.listings[0].itemText' > item.txt`, then
  `whatif BUILD --item item.txt`. `--item` also takes the listing's JSON, or
  the quoted string `jq` prints without `-r`. In shell loops, use `read -r`:
  plain `read` drops the backslashes of the JSON and mangles the text.
- Searches count against the trade site's rate limits; `poe2` waits when
  needed. Do not loop over many searches: use `trade scan` for several slots.
  It takes minutes and prints its progress on stderr.

### Currency Exchange

Runes, soul cores, lineage and uncut gems, omens, catalysts, essences,
fragments and other stackables are traded on the in-game Currency Exchange,
often for much less than trade site listings ask. `poe2 prices --type TYPE`
lists poe.ninja's exchange prices (`currency` by default; also `runes`,
`soul-cores`, `lineage-gems`, `uncut-gems`, `omens`, `catalysts`,
`essences`, `fragments`, `idols`, `abyssal-bones`, `expedition`,
`liquid-emotions`, `verisium`), and `poe2 prices NAME` finds an item in all of
them. A slotless `trade search` shows the exchange price next to the
listings and says when the exchange is cheaper; tell the user to buy there
then.

### Advanced searches

PoB's weighted sum stays the core of every search. On top of it (all
repeatable; a stat is a text to find it by or a trade id from `trade stats`):

| Option | Meaning |
|---|---|
| `--require "stat=25"`, `"stat=25..35"`, `"stat=..10"`, `"stat"` | must have the stat in that range, or at any value |
| `--exclude "stat"` | must not have the stat |
| `--count "2: stat, stat, stat"` | at least that many of the stats |
| `--sum "[min:] stat=weight, ..."` | an extra weighted sum, e.g. `"60: fire resistance=1, cold resistance=1, lightning resistance=1"` |
| `--filter name=value` | an item filter: `ilvl`, `quality`, `es`, `ar`, `ev`, `spirit`, `rune_sockets`, `dps`, `pdps`, `edps`, `aps`, `crit`, `block`, `lvl`, `str`/`dex`/`int` (ranges like `80`, `80..`, `..82`); `rarity` (`rare`, `unique`, `any`, ...), `corrupted`, `fractured_item`, `desecrated`, `sanctified`, `mirrored`, ... (`true`/`false`); `indexed` (`1day`, `1week`, ...); `account`; `collapse=true`; `category` (`map.waystone`, `map.tablet`, ...); waystones: `map_tier`, `map_revives`, `map_packsize`, `map_iir` (item rarity), `map_rare_monsters` (monster rarity), `map_magic_monsters` (monster effectiveness), `map_bonus` (waystone drop chance), `map_gold`, `map_experience` |
| `--sort pob\|price\|sum:N\|stat:TEXT` | which listings come first, and so get calculated; without `--slot`, the order shown (`sum:N` and `stat:TEXT` also work there) |
| `--min-weight N` | the minimum for PoB's sum; the output shows PoB's default |
| `--query FILE` | raw trade query JSON merged in last |
| `--show-query` | print the query without searching (needs no login) |

- `--sort price` returns the cheapest listings whose PoB sum reaches the
  minimum. PoB's default minimum is half of what the current item scores, and
  the sum only approximates what PoB then calculates, so most of the cheapest
  listings are not upgrades. Raise `--min-weight` well above the default to
  skip them; the default sort (`pob`) usually finds more real upgrades.
- Stat texts match the most specific trade stat that has all their words,
  preferring pseudo totals ("fire resistance" is "+#% total to Fire
  Resistance"). A first word naming a kind (`pseudo`, `explicit`, `implicit`,
  `desecrated`, `crafted`, `fractured`, `enchant`, `rune`) keeps to that
  kind: `--require "pseudo intelligence=15"`. Check with `trade stats` when a
  text is ambiguous.
- The site words many stats one way only and lists the other way as negative
  values: a 20% reduction is -20 on "#% increased Charges per use". A text
  that finds no stat is tried with its opposite words (reduced and
  increased, less and more, slower and faster, lower and higher, shorter and
  longer), and its values are negated: `--require "reduced charges per
  use=20"` searches increased Charges per use at most -20, a stat without a
  range any negative value, and a `--sum` weight counts negative. The output
  marks such stats "the opposite wording, negated" (`trade stats`:
  "negated").
- The site limits how costly a search is, and extra weighted sums cost the
  most. When it refuses a search, `poe2` retries with fewer of PoB's least
  important weights and says how many it left out.

### Price checks

`poe2 price` prices items the way traders do, without adjusting filters by
hand, and needs no login. A unique is searched by name, with poe.ninja's price
shown too. Anything else is searched by its category and the stats that set
its price, each at `--tolerance` percent below the item's value or more
(default 10; the output shows each minimum). The rules follow Exiled Exchange
2 and are in `src/trade/price/rules.rs`:

- Resistance, life, mana and attribute mods are summed into the site's
  pseudo totals (+58% total Elemental Resistance).
- Armour pieces are compared by armour, evasion, energy shield and Runic
  Ward, and attack weapons by physical DPS (when it is two thirds of the
  damage), elemental DPS, and total DPS; the mods behind those are left out.
  The site compares these at 20% quality, which any item can reach, so the
  output shows both the item's own numbers and the ones searched.
- Key stats set the price and every search requires them: mods at the best
  two tiers for the base (T1 = best), and movement speed, skill levels,
  Spirit, rarity and damage gained as extra damage at any tier. A pseudo
  total is key when such a mod adds to it. Filler (the other totals, and mods
  PoB has no tier for) is required only while enough listings have it. Lower
  tiers, crafted mods (any item with a free affix can have them for the
  craft's price), filler stats (stun threshold, thorns, accuracy and similar)
  and base implicits are left out.
- A hybrid mod's lines count as one mod: they share its tier and are judged
  together. Desecrated mods are ranked among the desecrated mods of the base.
- Rares whose base grants a skill gem (sceptres, wands, staves) are searched
  by their base, as the skill decides what the item is for.
- Normal and magic items are crafting bases: searched by base type and item
  level (up to 82, 81 for wands and staves).
- Rune lines are left out, as runes can be swapped. Mods the trade site has no
  stat for are listed as not searchable.
- Gloves turned into Fists of Stone (the Martial Artist's ascendancy) are
  priced as the gloves they were: each transformed mod is traced back to the
  mod it came from, rolled as high, on any gloves base. Lines several mods
  turn into cannot be traced and are left out.
- When fewer than 10 listings match, it searches again: first with fewer
  filler stats, down to none; then with key stats down to their tier's
  weakest roll; then without the least valuable key stats, down to half.

The output lists what stayed required, what was dropped or left out, and
why. Totals of 10000+ are the site's cap. The estimate is the median of the
cheapest 5 listings: a single fake cheap listing does not set it, and the
high asks of a thin market do not pull it up. When 5 of the fetched listings
are instant buyout, only those count, as they can be bought now; otherwise
in-person listings 14 days old or more are left out, as such sellers often
no longer answer.

The last line says how far to trust it. "The market floor" means enough
listings, every key stat searched as rolled, and the cheapest asks within a
factor of two: items like it sell for about that. "Rough" names why: few
listings, key stats loosened or dropped, or asks far apart. Say what the
search compared and pass that verdict on.

- Estimates are asking prices for gear like the user's, not what they spent:
  self-found gear counts at market value, and items sell below their asks.
  Mid-tier gear with thousands of comparable listings is worth the market
  floor, often 1 exalted.
- `poe2 price BUILD` prices every equipped item, one to four searches each,
  and takes a minute or two within the rate limits. Items nobody lists (some
  quest bases) show `?`.

### Buy it or craft it

For "should I buy gloves with this mod or craft it onto mine?", run
`poe2 craft BUILD --slot Gloves --mod "Arcane Surge"`. `--mod` is text in the
mod's lines. From PoB's data it lists every source of a matching mod for the
slot's item kind:

- regular tiers, best first, with the item level each needs;
- the essences that give it;
- desecrated mods, with their Abyssal lord (Amanamu, Kurgal, Ulaman), level
  and which bases can roll them (the rule from the weight keys, and the
  count of bases);
- corruption, and the runes and soul cores that grant it.

For each it says whether the equipped item can take it: a free affix of the
right kind, the item level, a base that rolls it, not corrupted, no mod of
the same group. For Fists of Stone gloves (Martial Artist), PoB checks the
Fists of Stone base, not the base the gloves really are; it says so.

It shows PoB's value of adding the mod at a middle roll, and how PoB reads it
(mod names and the config conditions they need). The score splits off
threshold credit as rankings do ("score 0.0 + 48 Spirit"), with the note
that explains it ("covers 96% of the Spirit shortfall"). "Not modelled" notes say
when PoB does not read part of the text, when a config condition is off (with
the `--config` to turn it on), or when nothing changes. PoB's value counts
only what it reads: if a guide wants a mod for something else (the Kurgal
Arcane Surge suffix for power charges, say), PoB does not count that, so say
the mod is "modelled as X only" rather than presenting a loss.

The market side (skip it with `--no-market`) runs two trade searches, which
need no login: the cheapest finished item with the mod at its best tier
(at least that tier's low end, which the header shows: "+(47-50) to Spirit
(at least 47)"; `tradeMin` of each source in `--json`), and the cheapest base
to craft on (a free affix of the mod's kind, enough item level, and a base
that can roll it). Add the other mods the item must have with `--require`
(repeatable, as in `trade search`), e.g. the flat damage prefixes a guide
wants; both searches then need them. It prices on poe.ninja the essences and
runes PoB names, and, for desecrated mods, the whole Abyssal Bones list.
In `--json`, each offer of both searches has its `itemText`, to check a base
or a finished item with `whatif --item` as it is.

- There are no odds or expected costs: PoB's mod weights only say whether a
  base can roll a mod. Point the user to Craft of Exile (PoE2 beta) for odds.
- Which bone, omen or Well of Souls step a craft needs is not in poe2. When
  you describe those steps, say they come from general knowledge, not from
  poe2, and price omens with `poe2 prices --type omens`.
- Compare the finished item's price with the base plus the currency, and say
  what the craft risks when it fails.

### A page to share

Asked for a page, report or something to send someone, run `poe2 report`; do
not write HTML yourself. It lays out the top moves by gain per cost (passives
for unspent points first, then one listing per slot) with PoB's before and
after, key stats and the config PoB assumes, warnings, the upgrade plan per
slot with trade links (with why listings were left out and the requirement
that keeps what the slot's item gives, as `trade search` says it, and every
note the terminal prints for the slot: the search's requirements and notes,
such as the boots' movement speed, and each listing's), the best
passives, a "Copy PoB code" button and the
sources with when the listings were fetched. Write only the notes, in
markdown (`--notes FILE` or `-`): the why, what to do first, what to skip and
what PoB does not model, from what the commands showed. Raw HTML in notes
shows as text. Without `--scan` it runs a `trade scan` (minutes, needs the
login); reuse a saved `trade scan --json > scan.json` with `--scan scan.json`,
or pass `--no-scan` for a page without listings. Tell the user where the page
is.

### Trade login

Weighted searches need the user's pathofexile.com session, the POESESSID
cookie. It is as sensitive as a password: never print it, never put it on a
command line, never keep it in the conversation.

- `poe2 trade status` says whether a session is stored and still works.
- The user can run `poe2 trade login` in their own terminal and paste the
  cookie (browser developer tools, Storage or Application, Cookies,
  pathofexile.com). The prompt hides it.
- Or, with the Playwright browser tools: open https://www.pathofexile.com/login
  in a visible browser, let the user log in, then run code in the browser
  context that reads the POESESSID cookie from `page.context().cookies()` and
  passes it on stdin to `poe2 trade login` through `child_process`, returning
  only whether the login succeeded. Never return or log the cookie value.
