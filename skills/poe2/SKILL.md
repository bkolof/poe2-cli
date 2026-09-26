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
  "follow this guide", "what changed on my character".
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
| Calculate another skill as the main one | any build command with `--skill "Whirling Assault"` |
| Change PoB's config (enemy, buffs, skill counters) | any build command with `--config "Total Resonance Count=300"` (repeatable) |
| Is this item an upgrade? | `poe2 whatif BUILD --item - [--slot "Ring 1"]` with the item text on stdin |
| What if I (un)allocate a passive? | `poe2 whatif BUILD --allocate NAME --unallocate NAME` (repeatable, names or node ids) |
| Several changes together (items, runes, gems, passives) | `poe2 whatif BUILD --item "Weapon 1=staff.txt" --item "Amulet=amulet.txt" --rune "Weapon 1=Soul Core of Topotante" --gem "Spark: +Brutality I"` |
| Does a change break what the build needs? | any build command with `--keep "CritChance>=100"` (repeatable) |
| How does my build differ from a guide or another build? | `poe2 diff BUILD OTHER [--variant NAME] [--value]` |
| What changed on my character? | `poe2 diff 'Name#1234/Char' [--value]` |
| Which passives next? | `poe2 tree BUILD [--by balanced\|dps\|ehp] [--distance 4] [--limit 15]` |
| What should I craft or buy for a slot? | `poe2 upgrades BUILD --slot Boots [--by ...]` |
| Buy it or craft it: where a mod comes from, can my item take it, what it costs | `poe2 craft BUILD --slot Gloves --mod "Arcane Surge" [--require STAT] [--no-market]` |
| What if my item had this mod, or lost that one? | `poe2 whatif BUILD --add-mod "Gloves=TEXT" --remove-mod "Gloves=TEXT"` |
| Which uniques are worth buying? | `poe2 uniques-for BUILD --slot Boots [--budget 2]` |
| Which runes and soul cores for my sockets? | `poe2 runes BUILD [--slot "Weapon 1"] [--by ...] [--limit 5]` |
| Find the best items to buy | `poe2 trade search BUILD --slot Boots --budget 5 [--require "movement speed=25"] [--open]` |
| Price a specific unique or base, calculated | `poe2 trade search BUILD --slot Boots --name "Atziri's Step"` or `--base "Silk Slippers"` |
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

Every command takes `--json`. Build commands take a few seconds each; the very
first run downloads PoB (about 430 MB), so tell the user when that happens.

Slots are named `Weapon 1`, `Weapon 2`, `Helmet`, `Body Armour`, `Gloves`,
`Boots`, `Amulet`, `Ring 1`, `Ring 2`, `Belt`, `Charm 1` to `3`, `Flask 1`
and `2`. Jewel sockets are `Jewel <node id>`; for trade searches and
`uniques-for`, `jewel` picks an empty allocated socket, or the error lists the
filled ones.

### Buying

Budgets are in divines unless marked: `5`, `5div`, `300ex`, `20c`. Prices come
from poe.ninja, for the character's league.

- `uniques-for` needs no login: it calculates every unique that fits the slot
  and joins poe.ninja prices. Try it before a trade search for slots where
  uniques are common.
- `trade search` lets PoB weight a trade site search by what each stat is
  worth to the build, fetches the best matches (`--fetch`, default 30) and
  calculates every one with PoB. It lists the best value at each price: each
  step up in price is a real improvement. Items the character lacks the
  attributes for are left out of that list.
- PoB only weighs stats that change DPS or EHP. For stats a player still
  wants, such as movement speed on boots, add `--require "movement speed=25"`
  (a text to find the trade site stat by, then a minimum). Ask the user about
  this for boots.
- PoB keeps counting skills with too little Spirit, and items and gems whose
  attribute requirements are no longer met; the game disables them. Items that
  would cause that are never listed as upgrades, `whatif` prints a warning,
  and `uniques-for` names the problem. When the current item gives Spirit or
  attributes the build needs, add `--require "spirit=N"` (or
  `"intelligence=N"`) to search items that keep enough.
- The same goes for thresholds the build met before: a capped resistance
  that falls below its cap, crit chance that falls below 100%, an augment
  past its limit (PoB's "exceeding augment limit" warning), and every
  `--keep` threshold. Check the thresholds a build depends on for every
  candidate: pass them as `--keep` to `trade search` and `trade scan`, such
  as `--keep "CritChance>=100"` for a build with Cast on Critical, or
  `--keep "LifeRegenRecovery>=50"` for one that needs its regeneration.
- A stat text several trade stats share (the two "+# to Spirit" stats) matches
  any of them.
- `--open` opens the search on the trade site in the user's default browser,
  where they can buy. When a browser that a tool drives is running (such as
  the Playwright MCP's Chromium), the page can land there and block the tool;
  give the user the link instead. Only listings from sellers who trade in
  person carry a whisper; instant buyout listings are bought on the site.
- Every listing comes with a trade site link that finds just that listing
  (its base, seller and two of its stats), for anyone, logged in or not:
  share it with someone who has no trade login. With `--json`, each listing
  has it as `url`, and the search's own page is `url` at the top level.
- To check a listing with `whatif`, pass its `itemText` from `--json` as it
  is: `jq -r '.search.listings[0].itemText' > item.txt`, then
  `whatif BUILD --item item.txt`. `--item` also takes the listing's JSON, or
  the quoted string `jq` prints without `-r`. In shell loops, use `read -r`:
  plain `read` drops the backslashes of the JSON and mangles the text.
- Searches count against the trade site's rate limits; `poe2` waits when
  needed. Do not loop over many searches: use `trade scan` for several slots.
  It takes minutes and prints its progress on stderr.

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
  options above still apply.
- `--status` picks the listings: `securable` is instant buyout only (bought
  on the site, even from offline sellers), `available` (the default) adds
  sellers who are online and trade in person, `online` is only those, and
  `any` includes offline sellers, who cannot sell right now.

#### Currency Exchange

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

#### Advanced searches

PoB's weighted sum stays the core of every search. On top of it (all
repeatable; a stat is a text to find it by or a trade id from `trade stats`):

| Option | Meaning |
|---|---|
| `--require "stat=25"`, `"stat=25..35"`, `"stat=..10"`, `"stat"` | must have the stat in that range, or at any value |
| `--exclude "stat"` | must not have the stat |
| `--count "2: stat, stat, stat"` | at least that many of the stats |
| `--sum "[min:] stat=weight, ..."` | an extra weighted sum, e.g. `"60: fire resistance=1, cold resistance=1, lightning resistance=1"` |
| `--filter name=value` | an item filter: `ilvl`, `quality`, `es`, `ar`, `ev`, `spirit`, `rune_sockets`, `dps`, `pdps`, `edps`, `aps`, `crit`, `block`, `lvl`, `str`/`dex`/`int` (ranges like `80`, `80..`, `..82`); `rarity` (`rare`, `unique`, `any`, ...), `corrupted`, `fractured_item`, `desecrated`, `sanctified`, `mirrored`, ... (`true`/`false`); `indexed` (`1day`, `1week`, ...); `account`; `collapse=true` |
| `--sort pob\|price\|sum:N\|stat:TEXT` | which listings come first, and so get calculated |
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
- A timeless jewel's conqueror is part of its trade stat, so
  `--require "Tecrod"` finds jewels for that conqueror, at any seed.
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
listings, key stats loosened or dropped, or asks far apart. Pass that on.

- Estimates are asking prices for gear like the user's, not what they spent:
  self-found gear counts at market value, and items sell below their asks.
  Mid-tier gear with thousands of comparable listings is worth the market
  floor, often 1 exalted.
- Say what the search compared, and whether the estimate is the market floor
  or rough.
- Rune lines are left out, as runes can be swapped. Mods the trade site has no
  stat for are listed as not searchable.
- Gloves turned into Fists of Stone (the Martial Artist's ascendancy) are
  priced as the gloves they were: each transformed mod is traced back to the
  mod it came from, rolled as high, on any gloves base. Lines several mods
  turn into cannot be traced and are left out.
- `poe2 price BUILD` prices every equipped item, one to four searches each,
  and takes a minute or two within the rate limits. Items nobody lists (some
  quest bases) show `?`.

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

### Items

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
example), including the weapon swap set when it has a weapon. Name a slot such
as `Weapon 1 Swap` to compare there anyway; a swap slot is compared with that
set active. Charms are compared only in the charm slots the build has.

A jewel can go into a socket that is not allocated yet by allocating it in the
same command: `--allocate 21984 --slot "Jewel 21984"`. Find a nearby socket
with `whatif BUILD --allocate "Jewel Socket"`, which names the closest one.

A timeless jewel (Undying Hate and the like) is socketed for real in
`whatif`, so the passives in its radius are conquered as in game. For
keystones PoB uses only the conqueror, not the seed: any Tecrod jewel gives
the same keystone. Its text needs its `Radius:` line; when a hand-typed text
leaves it out, poe2 takes it from PoB's unique of that name.

#### Several changes at once

`whatif` compares a set of changes together with the unchanged build, in one
result:

```sh
poe2 whatif BUILD \
  --item "Weapon 1=staff.txt" --item "Amulet=amulet.txt" \
  --rune "Weapon 1=Soul Core of Topotante, Greater Iron Rune" \
  --gem "Falling Thunder: -Lightning Attunement" \
  --gem "Falling Thunder: +Brutality I" \
  --gem "Herald of Ice: disable" \
  --allocate "Imbibed Power"
```

- Items: `--item "SLOT=FILE"` (repeatable). With other changes every item
  needs its slot (a single one may take `--slot SLOT` instead); one item
  alone still takes `--item FILE [--slot SLOT]`.
- Runes and soul cores: `--rune "SLOT=NAME, NAME"` sets the augments of the
  item in the slot (after any `--item` for that slot), socket by socket;
  `None` empties a socket, and sockets not listed keep theirs. PoB rebuilds
  the rune mods from the names with its current data, as its item editor
  does. The item needs the sockets already (the error says so; an
  Artificer's Orb adds one). PoB applies an augment past its limit (most soul
  cores are limited to one on the whole character) but `whatif` warns.
- Gems, in the socket group with a skill (by name or a unique prefix):
  `"SKILL: +SUPPORT"` adds a support at its natural max level,
  `"SKILL: -GEM"` removes a gem, `"SKILL: [GEM] level=N quality=N"` sets a
  gem's level or quality (the skill's own gem without GEM), and
  `"SKILL: disable"` or `"SKILL: enable"` the whole group. Support names
  are resolved as PoB does, so pass the tier: "Brutality I", not
  "Brutality" (PoB then says the name is ambiguous). A note says when an
  added support does not support the skill.
- Mod lines: `--add-mod "SLOT=TEXT"` adds a line to the item in the slot, as
  PoB's item editor does (write the rolled value: "12% chance to ...", not a
  range); `--remove-mod "SLOT=TEXT"` takes out the one line that contains
  TEXT (the error lists the lines when none or several do).
- Passives with `--allocate` and `--unallocate`, as for a single change.
- A jewel socket that is not allocated needs `--allocate <node id>` too.

Items from a build export or `sheet` carry their catalyst as `Catalyst:` and
`CatalystQuality:` lines with unscaled values, and `whatif` and `price` scale
the matching mods by it. An export whose values already include the catalyst
would count it twice; text copied in game shows the scaled values with a
`Quality (... Modifiers)` line instead, and counts once. The build's own
equipped items are calculated as PoB has them, without the catalyst, so
comparing an item with itself in its slot shows the catalyst's gain.

#### Screenshots

When the user shares a screenshot of an item tooltip instead of its text:

1. Transcribe it into Ctrl+C item text: `Item Class`, `Rarity`, the name and
   base on their own lines, then every mod line exactly as shown, with its
   numbers. Keep implicit, rune and enchant lines, and `Corrupted` if shown.
2. Show the transcription to the user and ask them to check it before
   running anything. Digits in screenshots are easy to misread, and one wrong
   number changes the result.
3. Run `whatif` with the confirmed text. If PoB does not recognise the item,
   the base name is usually wrong; check it with `poe2 uniques` or
   `poe2 mods --base`.

Say that the numbers come from a transcription. Ctrl+C text, when the user can
copy it, is always more reliable.

### Following a guide, and what changed

`poe2 diff BUILD OTHER` compares two builds: class and level, passives added
and removed (keystones, notables, jewel sockets and ascendancy passives by
name, small ones counted by name, each weapon set's passives apart), active
skills and the supports of the skills both have, and gear per slot with the
mods that differ. `+` is what OTHER has and BUILD lacks, `-` the reverse.

- "Follow this guide", "what am I missing": the user's character is BUILD, the
  guide is OTHER.
  - A guide on pobb.in, Maxroll or another site PoB imports from: pass the
    link. A PoB code is one build; guides with several stages ("league
    start", "endgame") often have one code for one of them only, so ask which
    stage it is when that matters.
  - A Mobalytics guide cannot be fetched (the site answers anything but a
    real browser with a challenge). Save it from a browser, headed, not
    headless: with Playwright, `browser_navigate` to the guide, then
    `browser_evaluate` with `() => JSON.stringify(window.__PRELOADED_STATE__)`
    and save the result to a file (the Playwright MCP needs `--isolated` when
    another browser holds its profile), or have the user save the page
    (Ctrl+S). Pass the file as OTHER. A guide has variants: without
    `--variant`, the error lists them; `--variant` takes a name, the start or
    a part of one, or an id. The output names the guide's one PoB code if it
    has one: it is a single build for all variants, usually not the variant
    chosen, so compare with the variant rather than the code unless the user
    wants that build.
  - Mobalytics items the author put together on the site are lists of the
    mods wanted, at the site's lowest tiers: they show as mods to look for
    (`+#% to Fire Resistance`) and are not valued. Items imported from the
    game or PoB are real and are valued. What PoB does not know (a gem or
    mod id) is listed at the end.
- "What changed", "what did I do since": pass one BUILD, a poe.ninja
  character. Every command that loads a character saves its build (the last
  five different ones); diff compares the current build with the last
  different one. The first time there is none yet, and the error says so.
- `--value` adds PoB's value for each piece OTHER has, added on its own to
  BUILD (for one BUILD, to the saved build): each missing keystone, notable
  and ascendancy passive with its path, all missing passives at once (the
  sum of their points is less than the paths added up), each item in its
  slot, and each support added to a skill both have. It does not value
  weapon-set passives, new skills, gem levels, items in the other weapon set
  or in unallocated jewel sockets, or supports of a skill that is not the
  main one (the reason names `--skill` for that). DPS is the main skill's.
  Ascendancy passives of another ascendancy cannot be valued. Present the
  valued pieces as a plan: the passives worth their points first, then the
  items, and say what the output could not value.

### The main skill and config

- `--skill NAME` makes a skill the main one for any build command (stats,
  whatif, tree, upgrades, trade search and scan, export, ...). Case does not
  matter and a unique prefix is enough; otherwise the error lists the build's
  skills. poe.ninja's choice of main skill can be a different skill than the
  one the user plays, so check the header and pass `--skill` when it is
  wrong or deals no damage. `export --skill` saves the choice in the code.
- `--config OPTION=VALUE` (repeatable) sets a PoB config option before
  calculating, by its label in PoB's config tab ("Is the enemy Shocked",
  "Total Resonance Count") or its var (`conditionEnemyShocked`,
  `configResonanceCount`). Checks take `true` or `false`, lists a choice's
  label ("Is the enemy a Boss=Standard Boss"), counts a whole number. An
  unknown name lists similar options. `sheet` shows the config the build
  already sets.
- `--keep STAT>=N` (repeatable; also `<=`, `>`, `<`) names a stat of PoB's
  output the build depends on, by its key in `poe2 stats BUILD --json`
  (`CritChance`, `SpiritUnreserved`, `FireResist`, `LifeRegenRecovery`,
  `Minion.Life`, ...; case does not matter). Any change that breaks it gets a
  warning in `whatif`, `tree`, `upgrades` and `uniques-for`, and trade
  searches leave such items out of the best value list. A threshold the
  build does not meet as it is gets a note and is not checked.
- Trinity: ask the user their usual resonance count (up to 300) and pass
  `--config "Total Resonance Count=N"`; without it, Trinity builds look
  weaker than they are. The same goes for the other unset options the header
  names.

## Reading the results

- `sheet` lists what the build has: each slot's item with its runes and soul
  cores, jewels with their socket node ids, the socket groups (gem levels and
  quality, supports, cost per use, Spirit reserved), allocated keystones,
  notables and ascendancy passives with the points used per weapon set, the
  config values that differ from PoB's defaults, and PoB's warnings. Use it
  for a character's gear, gems and passives instead of decoding
  `poe2 export`. `sheet --json` has each item's full `text`, and
  `sheet BUILD --slot SLOT` prints just that text; edit it (a mod line, a
  `Rune:` line) and pass it to `whatif --slot SLOT --item FILE`.
- For a poe.ninja character, every build command's header says how old
  poe.ninja's snapshot is ("updated 2h 14m ago, checked 5m ago"), and
  `--json` of `stats`, `sheet`, `whatif`, `upgrades`, `price BUILD`,
  `trade search --slot` and `trade scan` has a `snapshot` object (the array
  outputs of `skills`, `tree` and `uniques-for` don't). "Updated" is when
  poe.ninja last saw the character change, "checked" when it last looked. If
  the user changed gear since then, say the numbers may be behind.

- Every build command's header names the main skill PoB calculates, and
  warns when it deals no damage (a herald, a buff, a disabled skill) and
  when a skill in the build reads a number option in PoB's config that is
  unset. PoB counts those as 0: Trinity's damage bonus scales with "Total
  Resonance Count", which does nothing until it is set, and nothing else
  says so.

- `stats` starts with the build's warnings: PoB's own (negative unreserved
  Spirit, unmet requirements, augment limits, ...) and elemental
  resistances below their caps. `--json` has them as `warnings`. The second
  "Unreserved Spirit" row, "(of total)", is the unreserved share in percent.
- `gems` shows a gem's requirements at its max level (character level and
  attributes) and each attribute it needs per gem level; `--json` has the
  character level per gem level too. Support gems need no attributes.
- `whatif` lists only stats that change, PoB-formatted, with `[better]` or
  `[worse]`. Summarise the trade-off; do not just repeat the list.
- `tree` totals include the path to each passive, and ranks per point spent.
  `balanced` adds DPS % and EHP %. Passives can share a name; use the node id
  from the output with `whatif --allocate` to check a specific one. In
  `--json`, `maxHitPercent` next to `dpsPercent` and `ehpPercent` is the
  change in the lowest of PoB's max hits per damage type.
- `runes` tries every rune, soul core and idol PoB lets each socket take,
  in every socketed item the build uses (one run covers them all in seconds;
  `--slot` picks one). "In one socket" replaces one augment and keeps the
  rest; for items with several sockets, sets replace more than one, built
  from the best singles and the current augments (it says how many), so
  check a combination outside them with `whatif --rune`. Augments past a
  limit PoB counts over the whole character (most soul cores are limited to
  one) and those above the character's level are left out and counted;
  socket-bound ones stay. The price is poe.ninja's Currency Exchange price
  of the augments to buy, in the character's league; "no price" includes
  the "Legacy of" runes, made from uniques and sold on the trade site
  (`trade search --name`). Bonded lines count only for the Shaman with
  Wisdom of the Maji, and a Martial Artist with Runic Meridians also gets
  its tattoo slots ("Gloves Rune #1"): the ranking follows PoB's
  calculation, not the rune text, so these depend on the ascendancy. Each
  slot is ranked with the rest of the gear as it is, so picks for two slots
  can pass a limit together (every "Legacy of" rune shares one limit of
  one): check the final choice with one `whatif --rune` per slot.
- `upgrades` adds the best tier of each mod the slot's item can roll, at a
  middle roll, and shows the item's free prefixes and suffixes (recognised from
  its mod text). It includes the mods only an essence or desecration gives,
  marked with the essence or "desecrated" and the Abyssal lord. Mods marked
  "needs a free slot" mean replacing a mod, so check with `whatif` against the
  item as it would be.
- `skills` calculates each skill as if it were the main skill, including the
  weapons' default attacks, marked `(default attack)`. PoB rates some
  skills (cooldowns, combos) by damage per use rather than per second; those
  show "per use" and must not be compared with DPS figures. DPS in `stats`,
  `whatif`, `tree` and `upgrades` is for the main skill only; say so.
- Asked for a page, report or something to send someone, run `poe2 report`;
  do not write HTML yourself. It lays out the top moves by gain per cost
  (passives for unspent points first, then one listing per slot) with PoB's
  before and after, key stats and the config PoB assumes, warnings, the
  upgrade plan per slot with trade links, the best passives, a "Copy PoB
  code" button and the sources with when the listings were fetched. Write
  only the notes, in markdown (`--notes FILE` or `-`): the why, what to do
  first, what to skip and what PoB does not model, from what the commands
  showed. Raw HTML in notes shows as text. Without `--scan` it runs a
  `trade scan` (minutes, needs the login); reuse a saved
  `trade scan --json > scan.json` with `--scan scan.json`, or pass
  `--no-scan` for a page without listings. Tell the user where the page is.
- With `--json`, extract what you need with `jq` rather than reading it all:
  `poe2 stats BUILD --json | jq '.stats | {Life, EnergyShield, TotalEHP}'`.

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
(mod names and the config conditions they need). "Not modelled" notes say
when PoB does not read part of the text, when a config condition is off (with
the `--config` to turn it on), or when nothing changes. PoB's value counts
only what it reads: if a guide wants a mod for something else (the Kurgal
Arcane Surge suffix for power charges, say), PoB does not count that, so say
the mod is "modelled as X only" rather than presenting a loss.

The market side (skip it with `--no-market`) runs two trade searches, which
need no login: the cheapest finished item with the mod, and the cheapest base
to craft on (a free affix of the mod's kind, enough item level, and a base
that can roll it). Add the other mods the item must have with `--require`
(repeatable, as in `trade search`), e.g. the flat damage prefixes a guide
wants; both searches then need them. It prices on poe.ninja the essences and
runes PoB names, and, for desecrated mods, the whole Abyssal Bones list.

- There are no odds or expected costs: PoB's mod weights only say whether a
  base can roll a mod. Point the user to Craft of Exile (PoE2 beta) for odds.
- Which bone, omen or Well of Souls step a craft needs is not in poe2. When
  you describe those steps, say they come from general knowledge, not from
  poe2, and price omens with `poe2 prices --type omens`.
- Compare the finished item's price with the base plus the currency, and say
  what the craft risks when it fails.

## Caveats

- `whatif` names the passives it resolved (with node ids and points); check
  they are the ones the user meant. Passives on paths that grant "+5 to any
  Attribute" count as worth nothing until allocated, so paths through them look
  slightly worse than they are.
- The free affixes in `upgrades` and `craft` are recognised from mod text, so
  treat them as a good guess, especially with essence, desecrated or hybrid
  mods.

- Numbers use the PoB configuration saved with the build (enemy type, buffs,
  charges, flask uptime). poe.ninja builds use poe.ninja's defaults.
- poe.ninja only refreshes a character every so often. If the user just
  changed gear, the numbers may be behind.
- Some PoB keys are PoE1 leftovers that are always 0 in PoE2, such as
  `SpellSuppressionChance`. Do not present them as weaknesses.
