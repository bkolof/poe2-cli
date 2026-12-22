-- The functions the Rust side calls on a booted PoB. Each returns plain tables,
-- which mlua converts to Rust structs. Everything is computed by PoB itself:
-- stat comparisons go through the same calculator PoB uses for its item and
-- passive tooltips, and the stat lists are PoB's own sidebar definitions.

local function stripColors(text)
	return (text:gsub("%^x%x%x%x%x%x%x", ""):gsub("%^%d", ""))
end

local configOptions = require("Modules.ConfigOptions")

-- PoB's EHP adds Runic Ward on top of life and energy shield and swings far
-- more with it than the ward is worth, so rankings count EHP without it; the
-- max hits keep it. Every calculation also runs PoB's defence estimation for
-- an actor with ward as if it had none, and keeps that pass's EHP as
-- `TotalEHPWithoutWard`; the pass with the ward runs last, so every other
-- output is PoB's own.
do
	local calcs = require("Modules.CalcBase")
	local buildDefenceEstimations = calcs.buildDefenceEstimations

	function calcs.buildDefenceEstimations(env, actor)
		local output = actor.output
		local ward = output.Ward or 0

		if ward > 0 then
			output.Ward = 0
			buildDefenceEstimations(env, actor)
			output.Ward = ward
			local withoutWard = output.TotalEHP
			buildDefenceEstimations(env, actor)
			output.TotalEHPWithoutWard = withoutWard
		else
			buildDefenceEstimations(env, actor)
			output.TotalEHPWithoutWard = output.TotalEHP
		end
	end
end

local function recalculate()
	build.buildFlag = true
	runCallback("OnFrame")
end

-- Runs measure() with apply()'s changes made to the build for real, then puts
-- the build back as it was with PoB's undo states. For changes a calculator
-- override cannot make, such as a jewel that reshapes the passive tree.
local function withChanges(apply, measure)
	local spec = build.spec
	local allocated = copyTable(spec.allocNodes, true)
	local itemsUndo = build.itemsTab:CreateUndoState()
	local skillsUndo = build.skillsTab:CreateUndoState()
	local configUndo = build.configTab:CreateUndoState()
	local ok, result = pcall(function()
		apply()
		build.configTab:BuildModList()
		recalculate()
		return measure()
	end)

	-- The tree's undo state would reselect the class; only allocations change here.
	for id, node in pairs(spec.allocNodes) do
		if not allocated[id] then
			node.alloc = false
			spec.allocNodes[id] = nil
		end
	end

	build.itemsTab:RestoreUndoState(itemsUndo)
	build.skillsTab:RestoreUndoState(skillsUndo)
	build.configTab:RestoreUndoState(configUndo)
	build.configTab:BuildModList()
	spec:BuildAllDependsAndPaths()
	recalculate()

	if not ok then
		error(result, 0)
	end

	return result
end

-- Puts an item in a slot for real, within withChanges. A jewel socket holds a
-- jewel only when it is allocated, so it is allocated with it.
local function equip(slotName, item)
	local slot = build.itemsTab.slots[slotName]
	item.id = nil
	build.itemsTab:AddItem(item, true)

	if slot.nodeId then
		local socket = build.spec.nodes[slot.nodeId]
		socket.alloc = true
		build.spec.allocNodes[socket.id] = socket
	end

	slot:SetSelItemId(item.id)
end

-- The item warnings of the main calculation (augment, jewel and lineage
-- limits, too many gems or groups), in PoB's own words.
local function itemWarningLines()
	local lines = {}
	local shown = build.controls.warnings.lines
	build.controls.warnings.lines = lines
	build:InsertItemWarnings()
	build.controls.warnings.lines = shown
	return lines
end

-- The augment limit warnings PoB raises for one calculator pass. A pass adds
-- them to the main calculation's table, which nothing clears, so that is
-- swapped out meanwhile. The other item warnings go to the pass's own env,
-- where they are lost; only a real recalculation has them.
local function withItemWarnings(calc)
	local env = build.calcsTab.mainEnv
	local saved = env.itemWarnings
	env.itemWarnings = {}
	local ok, output = pcall(calc)
	local lines = ok and itemWarningLines() or {}
	env.itemWarnings = saved

	if not ok then
		error(output, 0)
	end

	return output, lines
end

-- The warnings in after that base does not have.
local function newWarnings(base, after)
	local known, found = {}, {}

	for _, line in ipairs(base) do
		known[line] = true
	end

	for _, line in ipairs(after) do
		if not known[line] then
			table.insert(found, line)
		end
	end

	return found
end

local function formatStat(fmt, value, signed)
	return formatNumSep(string.format("%" .. (signed and "+" or "") .. fmt, value))
end

-- The stats that differ between two outputs, using PoB's display stat list
-- (the one behind its "Equipping this item will give you" tooltips).
local function compare(baseOutput, output)
	local changes = {}
	local env = build.calcsTab.mainEnv

	local function addChanges(statList, actor, before, after, prefix)
		for _, statData in ipairs(statList) do
			local shown = statData.stat and not statData.childStat and statData.stat ~= "SkillDPS"
				and (not statData.flag or actor.mainSkill.activeEffect.statSet.skillFlags[statData.flag])
			local old, new = before[statData.stat] or 0, after[statData.stat] or 0

			if shown and type(old) == "number" and type(new) == "number" then
				local diff = new - old
				local relevant = not statData.condFunc or statData.condFunc(new, after) or statData.condFunc(old, before)

				if math.abs(diff) > 0.001 and relevant then
					local scale = (statData.pc or statData.mod) and 100 or 1
					-- A modifier (1.3) shows as its change from 1 (+30%), as
					-- PoB's sidebar and `stats` show it.
					local offset = statData.mod and 100 or 0
					table.insert(changes, {
						stat = statData.stat,
						-- PoB labels a pool's unreserved share like its unreserved amount.
						label = prefix .. statData.label .. (statData.stat:match("UnreservedPercent$") and " (of total)" or ""),
						before = formatStat(statData.fmt, old * scale - offset),
						after = formatStat(statData.fmt, new * scale - offset),
						diff = formatStat(statData.fmt, diff * scale, true),
						percent = statData.compPercent and old ~= 0 and (new / old * 100 - 100) or nil,
						better = (statData.lowerIsBetter and diff < 0) or (not statData.lowerIsBetter and diff > 0),
					})
				end
			end
		end
	end

	if env.player.mainSkill.minion and baseOutput.Minion and output.Minion then
		addChanges(build.minionDisplayStats, env.minion, baseOutput.Minion, output.Minion, "Minion: ")
	end

	addChanges(build.displayStats, env.player, baseOutput, output, "")
	return changes
end

-- The thresholds the user says the build depends on (--keep), as
-- { stat, op, value }. A stat is an output key, or "Minion.<key>".
local keeps = {}

local keepTests = {
	[">="] = function(a, b) return a >= b end,
	["<="] = function(a, b) return a <= b end,
	[">"] = function(a, b) return a > b end,
	["<"] = function(a, b) return a < b end,
}

local function keptValue(output, stat)
	local minionStat = stat:match("^Minion%.(.+)")

	if minionStat then
		return output.Minion and output.Minion[minionStat]
	end

	return output[stat]
end

local function formatKept(value)
	return (string.format("%.2f", value):gsub("%.?0+$", ""))
end

-- Set the --keep thresholds, with stat names matched case-insensitively
-- against PoB's output. Returns the ones the build does not meet now: no
-- change can break those, but one can move away from them or toward them.
function poe2.setKeep(thresholds)
	local output = build.calcsTab.mainOutput
	local unmet = {}
	keeps = {}

	for _, keep in ipairs(thresholds) do
		local lower = keep.stat:lower():gsub("^minion%.", "")
		local minion = keep.stat:lower():match("^minion%.") ~= nil
		local stats = minion and (output.Minion or {}) or output
		local stat, similar = nil, {}

		for key, value in pairs(stats) do
			if type(value) == "number" then
				if key:lower() == lower then
					stat = key
				elseif key:lower():find(lower, 1, true) then
					table.insert(similar, key)
				end
			end
		end

		if not stat then
			table.sort(similar)
			local hint = #similar > 0 and ("; similar: " .. table.concat(similar, ", ", 1, math.min(#similar, 10)))
				or "; `poe2 stats --json` lists them"
			error("PoB's output has no number '" .. keep.stat .. "'" .. hint, 0)
		end

		local kept = { stat = (minion and "Minion." or "") .. stat, op = keep.op, value = keep.value }
		local value = keptValue(output, kept.stat)
		table.insert(keeps, kept)

		if not keepTests[kept.op](value, kept.value) then
			table.insert(unmet, { keep = kept.stat .. kept.op .. formatKept(kept.value), value = value })
		end
	end

	return #unmet > 0 and unmet or nil
end

-- Enough Spirit for every reservation, which every build depends on: PoB
-- counts the reserving skills as running either way, the game does not.
local spiritKeep = { stat = "SpiritUnreserved", op = ">=", value = 0 }

-- The thresholds checked for a build that does not meet them now: the
-- --keep ones it fails, and Spirit short of its reservations unless a --keep
-- names SpiritUnreserved.
local function unmetKeeps(baseOutput)
	local unmet, spiritKept = {}, false

	for _, keep in ipairs(keeps) do
		spiritKept = spiritKept or keep.stat == spiritKeep.stat

		if not keepTests[keep.op](keptValue(baseOutput, keep.stat) or 0, keep.value) then
			table.insert(unmet, keep)
		end
	end

	if not spiritKept and (baseOutput.SpiritUnreserved or 0) < 0 then
		table.insert(unmet, spiritKeep)
	end

	return unmet
end

-- How a change moves a threshold the build does not meet: "fixed" when it
-- meets it after, else "worse" or "closer" by the gap to it, with the share
-- of the gap closed.
local function unmetMove(keep, before, after)
	if keepTests[keep.op](after, keep.value) then
		return "fixed", 1
	end

	local gapBefore, gapAfter = math.abs(before - keep.value), math.abs(after - keep.value)

	if gapAfter > gapBefore + 1e-6 then
		return "worse"
	elseif gapAfter < gapBefore - 1e-6 then
		return "closer", (gapBefore - gapAfter) / gapBefore
	end
end

-- What a change breaks that the build depends on. Skills reserving more
-- Spirit than the build has, and items and gems whose attribute requirements
-- it no longer meets, which PoB still counts and the game would not; capped
-- resistances and 100% crit chance that no longer are; movement speed lost;
-- the --keep thresholds; and new item warnings from PoB (warnings), such as an augment limit. Only
-- new problems are listed, and for the thresholds the build already fails,
-- changes that move further from them.
local attributeNames = { Str = "Strength", Dex = "Dexterity", Int = "Intelligence" }

local function problems(baseOutput, output, warnings)
	local found = {}
	local keptStats = {}

	if (output.SpiritUnreserved or 0) < 0 and (baseOutput.SpiritUnreserved or 0) >= 0 then
		table.insert(found, string.format("reserves %d more Spirit than the build has", -output.SpiritUnreserved))
	end

	for _, keep in ipairs(keeps) do
		local test = keepTests[keep.op]
		local before, after = keptValue(baseOutput, keep.stat) or 0, keptValue(output, keep.stat) or 0
		keptStats[keep.stat] = true

		if test(before, keep.value) and not test(after, keep.value) then
			table.insert(found, string.format("breaks --keep %s%s%s: now %s",
				keep.stat, keep.op, formatKept(keep.value), formatKept(after)))
		end
	end

	for _, keep in ipairs(unmetKeeps(baseOutput)) do
		local before, after = keptValue(baseOutput, keep.stat) or 0, keptValue(output, keep.stat) or 0
		local worse = unmetMove(keep, before, after) == "worse"

		if worse and keep == spiritKeep then
			table.insert(found, string.format("reserves %d more Spirit than the build has, %d more than before",
				-after, before - after))
		elseif worse then
			table.insert(found, string.format("moves further from the unmet --keep %s%s%s: was %s, now %s",
				keep.stat, keep.op, formatKept(keep.value), formatKept(before), formatKept(after)))
		end
	end

	for _, elem in ipairs({ "Fire", "Cold", "Lightning", "Chaos" }) do
		local key, resist = "Missing" .. elem .. "Resist", elem .. "Resist"

		-- A raised cap also leaves a resistance short of it without lowering it.
		if (baseOutput[key] or 0) == 0 and (output[key] or 0) > 0 and (output[resist] or 0) < (baseOutput[resist] or 0) then
			table.insert(found, string.format("%s resistance falls below its cap: %d%%, %d%% short",
				elem, output[elem .. "Resist"] or 0, output[key]))
		end
	end

	-- The sidebar's crit chance, or the effective one where they differ,
	-- unless a --keep already watches it.
	local critKept = keptStats.PreEffectiveCritChance or keptStats.CritChance

	for _, stat in ipairs({ "PreEffectiveCritChance", "CritChance" }) do
		if not critKept and (baseOutput[stat] or 0) >= 100 and (output[stat] or 0) < 100 then
			table.insert(found, string.format("crit chance falls below 100%%: %s%%", formatKept(output[stat] or 0)))
			break
		end
	end

	-- PoB gives movement speed no weight, so rankings would not see it lost,
	-- and players never want to lose it.
	local oldSpeed, newSpeed = baseOutput.EffectiveMovementSpeedMod, output.EffectiveMovementSpeedMod

	if oldSpeed and newSpeed and newSpeed < oldSpeed - 0.0005 then
		table.insert(found, string.format("loses movement speed: %+.1f%% to %+.1f%%",
			(oldSpeed - 1) * 100, (newSpeed - 1) * 100))
	end

	for _, warning in ipairs(warnings or {}) do
		table.insert(found, warning)
	end

	for _, attr in ipairs({ "Str", "Dex", "Int" }) do
		local function unmet(o)
			return (o["Req" .. attr] or 0) > (o[attr] or 0)
		end

		if unmet(output) and not unmet(baseOutput) then
			local source = output["Req" .. attr .. "Item"] or {}
			local name = source.sourceItem and source.sourceItem.name
				or source.sourceGem and source.sourceGem.nameSpec
			table.insert(found, string.format("%s %d %s, the build would have %d",
				name and (name .. " needs") or "the support gems need",
				output["Req" .. attr], attributeNames[attr], output[attr] or 0))
		end
	end

	-- An empty table would reach Rust as a map, not an empty list.
	return #found > 0 and found or nil
end

-- The skills that reserve Spirit, when together they reserve more than the
-- build has. PoB only shows that as a warning: its calculation still counts
-- every one of them as running, so its DPS and EHP include a skill the game
-- would not run.
local function spiritShortfall()
	local output = build.calcsTab.mainOutput

	if (output.SpiritUnreserved or 0) >= 0 then
		return nil
	end

	local skills = {}

	for _, activeSkill in ipairs(build.calcsTab.mainEnv.player.activeSkillList) do
		local reserved = activeSkill.skillData.SpiritReservedBase

		if reserved and reserved > 0 then
			table.insert(skills, {
				name = build.calcsTab.calcs.getActiveSkillDisplayName(activeSkill),
				spirit = reserved,
			})
		end
	end

	table.sort(skills, function(a, b)
		return a.spirit > b.spirit or (a.spirit == b.spirit and a.name < b.name)
	end)

	return {
		spirit = output.Spirit or 0,
		reserved = (output.Spirit or 0) - output.SpiritUnreserved,
		short = -output.SpiritUnreserved,
		skills = skills,
	}
end

-- The thresholds the build fails that a change meets or moves toward, which
-- the ranking credits (see `score` on the Rust side).
local function thresholdMoves(baseOutput, output)
	local found = {}

	for _, keep in ipairs(unmetKeeps(baseOutput)) do
		local before, after = keptValue(baseOutput, keep.stat) or 0, keptValue(output, keep.stat) or 0
		local move, progress = unmetMove(keep, before, after)

		-- Trade searches for Spirit ask for less than the shortfall when the
		-- player can drop the smallest Spirit skill, and credit only against
		-- the full one, so a change that covers it without that skill says so.
		local without

		if move == "closer" and keep == spiritKeep then
			local shortfall = spiritShortfall()
			local smallest = shortfall and shortfall.skills[#shortfall.skills]

			if smallest and after + smallest.spirit >= 0 then
				without = smallest.name
			end
		end

		if move == "fixed" or move == "closer" then
			table.insert(found, {
				keep = keep.stat .. keep.op .. formatKept(keep.value),
				before = before,
				after = after,
				progress = progress,
				fixed = move == "fixed",
				without = without,
			})
		end
	end

	return #found > 0 and found or nil
end

-- The headline numbers used to rank passives and mods against each other.
local function impact(baseOutput, output, points, warnings)
	local function total(o, stat)
		return (o[stat] or 0) + (o.Minion and o.Minion[stat] or 0)
	end

	local function percent(stat)
		local old = total(baseOutput, stat)
		return old ~= 0 and (total(output, stat) / old * 100 - 100) or 0
	end

	-- The hit the build survives worst, of PoB's max hit per damage type.
	local function lowestMaxHit(o)
		local lowest

		for _, kind in ipairs({ "Physical", "Fire", "Cold", "Lightning", "Chaos" }) do
			local hit = o[kind .. "MaximumHitTaken"]

			if hit and (not lowest or hit < lowest) then
				lowest = hit
			end
		end

		return lowest
	end

	local function finite(value)
		return value and value == value and value ~= math.huge
	end

	local oldMaxHit, newMaxHit = lowestMaxHit(baseOutput), lowestMaxHit(output)
	-- Each type's max hit before and after, and the average of their
	-- changes, which rankings count as half of defence (see `defence_percent`
	-- on the Rust side). Types the build is immune to have no finite max hit.
	local maxHits, changes, change = {}, 0, 0

	for _, kind in ipairs({ "Physical", "Fire", "Cold", "Lightning", "Chaos" }) do
		local before, after = baseOutput[kind .. "MaximumHitTaken"], output[kind .. "MaximumHitTaken"]

		if before and after then
			table.insert(maxHits, { kind = kind, before = before, after = after })
		end

		if finite(before) and finite(after) and before ~= 0 then
			changes = changes + 1
			change = change + after / before * 100 - 100
		end
	end

	return {
		points = points,
		dpsPercent = percent("CombinedDPS"),
		ehpPercent = percent("TotalEHPWithoutWard"),
		maxHitPercent = oldMaxHit and newMaxHit and oldMaxHit ~= 0 and (newMaxHit / oldMaxHit * 100 - 100) or nil,
		maxHits = #maxHits > 0 and maxHits or nil,
		averageMaxHitPercent = changes > 0 and change / changes or nil,
		life = (output.Life or 0) - (baseOutput.Life or 0),
		energyShield = (output.EnergyShield or 0) - (baseOutput.EnergyShield or 0),
		problems = problems(baseOutput, output, warnings),
		thresholds = thresholdMoves(baseOutput, output),
	}
end

local function findSlot(name)
	for slotName, slot in pairs(build.itemsTab.slots) do
		if slotName:lower() == name:lower() then
			return slotName, slot
		end
	end

	error("no item slot named '" .. name .. "'", 0)
end

-- Whether what a slot holds is the build's. PoB shows the weapon slots of the
-- active set only; every weapon set the build has counts here, the third only
-- for a build that gains one.
local function slotInUse(slot)
	if slot.inactive then
		return false
	end

	if slot.weaponSet then
		return slot.weaponSet <= build.itemsTab:GetWeaponSetCount()
	end

	return slot.shown()
end

-- A passive by node id or name. Several passives can share a name, so a name
-- resolves to the allocated one (to unallocate) or the nearest reachable one.
-- Allocating needs a path from the tree, and ascendancy passives must belong
-- to the build's ascendancy, as in PoB itself.
local function findNode(name, allocated)
	local ascendancy = build.spec.curAscendClassName

	local function usable(node)
		if (node.alloc or false) ~= allocated then
			return false
		end

		if allocated then
			return true
		end

		return node.path ~= nil and (not node.ascendancyName or node.ascendancyName == ascendancy)
	end

	local byId = tonumber(name) and build.spec.nodes[tonumber(name)]
	local candidates = {}

	if byId then
		candidates = { byId }
	else
		for _, node in pairs(build.spec.nodes) do
			if node.dn and node.dn:lower() == name:lower() then
				table.insert(candidates, node)
			end
		end
	end

	if #candidates == 0 then
		error("no passive named '" .. name .. "'", 0)
	end

	local found

	for _, node in ipairs(candidates) do
		if usable(node) and (not found or (node.pathDist or math.huge) < (found.pathDist or math.huge)) then
			found = node
		end
	end

	if found then
		return found
	end

	local node = candidates[1]

	if allocated then
		error("'" .. node.dn .. "' is not allocated", 0)
	elseif node.alloc then
		error("'" .. node.dn .. "' is already allocated", 0)
	elseif node.ascendancyName and node.ascendancyName ~= ascendancy then
		error("'" .. node.dn .. "' belongs to the " .. node.ascendancyName .. " ascendancy", 0)
	end

	error("'" .. node.dn .. "' cannot be reached from the allocated passives", 0)
end

-- The raw-code download URL for a link to a build site PoB knows (pobb.in,
-- Maxroll, poe.ninja, ...), converted the way PoB's own import does it. The
-- caller decides which of them it may download from.
function poe2.buildSiteUrl(link)
	for _, site in ipairs(buildSites.websiteList) do
		if link:match(site.matchURL) then
			return (link:gsub(site.regexURL, site.downloadURL))
		end
	end

	return nil
end

-- PoB reports load errors through its GUI prompt, which also stops it from
-- processing further frames. Turn the prompt into an error and dismiss it.
function poe2.load(xml)
	launch.promptMsg = nil
	loadBuildFromXML(xml, "poe2")

	if launch.promptMsg then
		local prompt = stripColors(launch.promptMsg)
		launch.promptMsg = nil
		error("PoB could not load the build: " .. (prompt:match("Error:%s*\n\n(.-)\n") or prompt), 0)
	end
end

-- The build XML, as PoB's own "Generate" of a build code saves it.
function poe2.save()
	return build:SaveDB("code")
end

-- Why the main skill deals no damage, if it doesn't. PoB's own signal is the
-- disable flag; skill types are none, since heralds count as hits.
local function mainSkillProblem()
	local skill = build.calcsTab.mainEnv.player.mainSkill
	local output = build.calcsTab.mainOutput

	if skill.activeEffect.statSet.skillFlags.disable then
		return "is disabled: " .. (skill.disableReason or "PoB gives no reason")
	end

	if (output.CombinedDPS or 0) == 0 and (not output.Minion or (output.Minion.CombinedDPS or 0) == 0) then
		return "deals no damage"
	end
end

-- The most a still unset option could be, when it is a resource the build
-- has and PoB counts it as none: Rage ("multiplierRage") up to MaximumRage,
-- and charges ("usePowerCharges") up to PowerChargesMax when a mod in the
-- build scales with them. Everyone has charge maximums, so without such a
-- mod they are not worth a warning.
local function unsetResourceMaximum(option)
	local output = build.calcsTab.mainOutput
	local env = build.calcsTab.mainEnv
	local minionResource = option.var:match("^multiplierMinion(%u%a*)$")
	local resource = option.var:match("^multiplier(%u%a*)$")

	if option.type == "count" and minionResource then
		return output.Minion and output.Minion["Maximum" .. minionResource]
	elseif option.type == "count" and resource then
		return output["Maximum" .. resource]
	end

	local charge = option.type == "check" and option.var:match("^use(%u%a*)Charges$")

	if charge and (env.multipliersUsed[charge .. "Charge"] or env.multipliersUsed["Removable" .. charge .. "Charge"]) then
		return output[charge .. "ChargesMax"]
	end
end

-- The options the config tab shows that are still unset while the build
-- depends on them: numbers a skill in the build reads, and resources the
-- build has (Rage, charges). PoB counts them as 0, so a skill that scales
-- with one (Trinity's resonance, Rage's more attack damage) silently loses
-- that part of its damage. Other checks and lists are left out: their
-- defaults are real choices.
local function unsetSkillConfig()
	local configTab = build.configTab
	local unset, seen = {}, {}

	for _, option in ipairs(configOptions) do
		local control = option.var and not seen[option.var] and configTab.varControls[option.var]
		local shownUnset = control and control.shown() and configTab.input[option.var] == nil and configTab.placeholder[option.var] == nil
		local number = option.type == "count" or option.type == "countAllowZero" or option.type == "integer" or option.type == "float"
		local maximum = shownUnset and unsetResourceMaximum(option)
		local entry

		if maximum and maximum > 0 then
			entry = { maximum = maximum }
		elseif shownUnset and option.ifSkill and number then
			local skills = type(option.ifSkill) == "table" and option.ifSkill or { option.ifSkill }
			entry = { skill = skills[1] }

			for _, name in ipairs(skills) do
				if build.calcsTab.mainEnv.skillsUsed[name] then
					entry.skill = name
					break
				end
			end
		end

		if entry then
			seen[option.var] = true
			entry.var = option.var
			entry.label = (stripColors(option.label):gsub("[:?]%s*$", ""))
			entry.check = option.type == "check" or nil
			table.insert(unset, entry)
		end
	end

	return #unset > 0 and unset or nil
end

-- How many charms PoB's calculation counts, as it does; it only reports the
-- count in breakdowns.
local function charmLimit()
	local modDB = build.calcsTab.mainEnv.modDB
	return math.min(modDB:Override(nil, "CharmLimit") or modDB:Sum("BASE", nil, "CharmLimit"), 3)
end

-- The equipped charms within the limit, which PoB counts as always active,
-- with the condition the game uses each on ("Used when you become Frozen").
local function activeCharms()
	local charms = {}

	for index = 1, charmLimit() do
		local slot = build.itemsTab.slots["Charm " .. index]
		local item = slot and build.itemsTab.items[slot.selItemId]

		if item and item.base and item.base.implicit then
			table.insert(charms, { name = item.baseName, used = item.base.implicit })
		end
	end

	return charms
end

-- Whether a mod applies only "while you have an active Charm", which PoB
-- takes as always true while a charm is equipped.
local function needsActiveCharm(mod)
	for _, tag in ipairs(mod) do
		for _, var in ipairs(tag.type == "Condition" and (tag.varList or { tag.var }) or {}) do
			if var == "UsingCharm" then
				return true
			end
		end
	end

	return false
end

local function anyNeedsActiveCharm(modList)
	for _, mod in ipairs(modList or {}) do
		if needsActiveCharm(mod) then
			return true
		end
	end

	return false
end

-- A parsed item's mods, for the slot it goes in first.
local function itemMods(item)
	return item.modList or (item.slotModList and item.slotModList[1])
end

-- Where the build's "while you have an active Charm" mods come from, with the
-- charms PoB counts as active for them. Charms are used only on their
-- condition in the game, so PoB counts those mods as always on while they
-- are not.
local function charmUptime()
	local charms = activeCharms()

	if #charms == 0 then
		return nil
	end

	local sources, seen = {}, {}

	for _, mods in pairs(build.calcsTab.mainEnv.modDB.mods) do
		for _, mod in ipairs(mods) do
			-- Items and passives; PoB also adds scaled copies of some items'
			-- mods from "Many Sources", such as the amulet's.
			local source = mod.source or ""
			local node = build.spec.nodes[tonumber(source:match("^Tree:(%d+)"))]
			local name = node and node.dn or source:match("^Item:[^:]*:(.+)")

			if name and needsActiveCharm(mod) and not seen[name] then
				seen[name] = true
				table.insert(sources, name)
			end
		end
	end

	table.sort(sources)
	return #sources > 0 and { sources = sources, charms = charms } or nil
end

-- Whether passives being allocated have "while you have an active Charm" mods.
local function nodesNeedActiveCharm(nodes)
	for node in pairs(nodes or {}) do
		if anyNeedsActiveCharm(node.modList) then
			return true
		end
	end

	return false
end

-- The note for a change whose "while you have an active Charm" mods change
-- the numbers: none without charms, as then PoB never counts them.
local function charmNote(what)
	local charms = activeCharms()

	if #charms == 0 then
		return nil
	end

	local uses = {}

	for _, charm in ipairs(charms) do
		table.insert(uses, charm.name .. ": " .. charm.used)
	end

	return string.format("not modelled: charm uptime; PoB counts %s \"while you have an active Charm\" mods as always on, but the game uses charms only on their condition (%s)",
		what, table.concat(uses, "; "))
end

-- The conditions the build's config sets, for the player and the enemy, with
-- the option that sets each. PoB's check options add "Condition:X" flags to
-- the player's or the enemy's mod list, and some imply others (an Ignited
-- enemy is Burning).
local function configConditions()
	local found = { player = {}, enemy = {} }
	local input = build.configTab.input

	for _, option in ipairs(configOptions) do
		if option.type == "check" and option.apply and input[option.var] then
			local lists = { player = new("ModList"):ModList(), enemy = new("ModList"):ModList() }

			if pcall(option.apply, true, lists.player, lists.enemy, build) then
				for actor, list in pairs(lists) do
					local set = false

					for _, mod in ipairs(list) do
						local condition = mod.type == "FLAG" and mod.name:match("^Condition:(.+)$")

						if condition then
							found[actor][condition] = found[actor][condition] or option
							set = true
						end
					end

					for _, implied in ipairs(set and (option.implyCondList or { option.implyCond }) or {}) do
						found[actor][implied] = found[actor][implied] or option
					end
				end
			end
		end
	end

	return found
end

-- "A", "A or B", "A, B or C".
local function orList(items)
	if #items < 2 then
		return items[1]
	end

	return table.concat(items, ", ", 1, #items - 1) .. " or " .. items[#items]
end

-- One note for the config options a candidate's mods count only with:
-- "counts only while the enemy is Chilled or Ignited; the config assumes
-- both", naming the player's own conditions by their option's label.
local function conditionNote(options)
	local enemy, labels = {}, {}

	for _, option in ipairs(options) do
		local label = stripColors(option.label):gsub("[:?]%s*$", "")
		local state = label:match("^Is the enemy (.+)$")

		if state then
			table.insert(enemy, state)
		else
			table.insert(labels, '"' .. label .. '"')
		end
	end

	-- Passives' mods come in no fixed order; the note should not vary.
	table.sort(enemy)
	table.sort(labels)
	local parts = {}

	if #enemy > 0 then
		table.insert(parts, "while the enemy is " .. orList(enemy))
	end

	if #labels > 0 then
		table.insert(parts, "with " .. orList(labels) .. " on in PoB's config")
	end

	local assumed = (#options == 1 and "it is") or (#options == 2 and "both") or "all of them"
	return string.format("counts only %s; the config assumes %s", table.concat(parts, " or "), assumed)
end

-- The note for the mods among the lists whose value depends on a condition
-- the build's config sets. PoB counts such a mod as always on, so a
-- candidate can rank on a condition the build rarely meets.
local function assumedConditions(modLists, conditions)
	conditions = conditions or configConditions()
	local options, seen = {}, {}

	for _, list in ipairs(modLists) do
		for _, mod in ipairs(list or {}) do
			for _, tag in ipairs(mod) do
				local actor = (tag.type == "Condition" and "player")
					or (tag.type == "ActorCondition" and tag.actor == "enemy" and "enemy")

				for _, var in ipairs(actor and not tag.neg and (tag.varList or { tag.var }) or {}) do
					local option = conditions[actor][var]

					if option and not seen[option] then
						seen[option] = true
						table.insert(options, option)
					end
				end
			end
		end
	end

	return #options > 0 and { conditionNote(options) } or nil
end

-- A candidate's notes with a short charm note added when its mods include
-- "while you have an active Charm" ones and the build has charms: PoB counts
-- those as always on, and the game only on each charm's condition. A ranked
-- list names the build's charms once (`build.charms`).
local function withCharmNote(notes, modLists)
	if #activeCharms() == 0 then
		return notes
	end

	for _, list in ipairs(modLists) do
		if anyNeedsActiveCharm(list) then
			notes = notes or {}
			table.insert(notes, "counts active-Charm mods as always on")
			break
		end
	end

	return notes
end

-- `assumedConditions` for a what-if, added to its notes: what of the change
-- counts only on a condition the config assumes.
local function noteAssumedConditions(notes, modLists)
	for _, note in ipairs(assumedConditions(modLists) or {}) do
		table.insert(notes, "part of the change " .. note)
	end
end

-- The mods of passives, for `assumedConditions`.
local function nodeMods(nodes)
	local lists = {}

	for node in pairs(nodes or {}) do
		table.insert(lists, node.modList)
	end

	return lists
end

-- The enemy PoB calculates against. Its config defaults to a Guardian or
-- Pinnacle Boss, which most builds never change: DPS against a boss's
-- resistances and damage taken, and max hits against its damage.
local function enemyType()
	local configTab = build.configTab
	local default = configTab:GetDefaultState("enemyIsBoss", "string")
	local value = configTab.input.enemyIsBoss or default

	for _, option in ipairs(configOptions) do
		for _, entry in ipairs(option.var == "enemyIsBoss" and option.list or {}) do
			if entry.val == value then
				return { label = stripColors(entry.label), boss = value ~= "None", default = value == default }
			end
		end
	end
end

function poe2.info()
	local ascendancy = build.spec.curAscendClassName

	return {
		class = build.spec.curClassName,
		ascendancy = ascendancy ~= "None" and ascendancy or nil,
		level = build.characterLevel,
		-- The skill PoB calculates, not the group's label: a group can hold
		-- several skills (Wind Dancer and Gale Force).
		mainSkill = build.calcsTab.calcs.getActiveSkillDisplayName(build.calcsTab.mainEnv.player.mainSkill),
		mainSkillProblem = mainSkillProblem(),
		unsetConfig = unsetSkillConfig(),
		spiritShortfall = spiritShortfall(),
		enemy = enemyType(),
		charmUptime = charmUptime(),
		charms = #activeCharms() > 0 and activeCharms() or nil,
	}
end

-- PoB's sidebar, as label/value rows. A row with neither is a section break.
function poe2.sidebar()
	build:RefreshStatList()
	local rows = {}

	for _, entry in ipairs(build.controls.statBox.list) do
		local label = entry[1] and stripColors(entry[1]):gsub(":$", "")
		local value = entry[2] and stripColors(entry[2])

		local previous = rows[#rows]

		-- PoB labels a pool's unreserved share like the pool's unreserved amount.
		if previous and previous.label == label and value and value:match("%%$") then
			label = label .. " (of total)"
		end

		if label and label ~= "" then
			table.insert(rows, { label = label, value = value })
		elseif rows[#rows] and rows[#rows].label then
			table.insert(rows, {})
		end
	end

	return rows
end

-- The build's warnings: PoB's own (such as negative unreserved Spirit and
-- unmet requirements) and elemental resistances below their caps, which PoB
-- shows without a warning.
function poe2.warnings()
	build:RefreshStatList()
	local output = build.calcsTab.mainOutput
	local warnings = {}

	for _, line in ipairs(build.controls.warnings.lines) do
		table.insert(warnings, stripColors(line))
	end

	for _, elem in ipairs({ "Fire", "Cold", "Lightning" }) do
		local missing = output["Missing" .. elem .. "Resist"] or 0

		if missing > 0 then
			table.insert(warnings, string.format("%s resistance is %d%%, %d%% below its cap",
				elem, output[elem .. "Resist"] or 0, missing))
		end
	end

	return #warnings > 0 and warnings or nil
end

-- Every number in PoB's main output. Non-finite numbers are dropped because
-- JSON cannot represent them.
function poe2.output()
	local stats = {}

	for key, value in pairs(build.calcsTab.mainOutput) do
		local kind = type(value)
		local finite = kind == "number" and value == value and math.abs(value) ~= math.huge

		if finite or kind == "string" or kind == "boolean" then
			stats[key] = value
		end
	end

	return stats
end

-- Where a socket group's skills come from when not from gems.
local function grantedBy(group)
	local source = group.source
	return source and ((source:match("^Tree") and "passive tree") or (source:match("^Item") and "item") or source:lower())
end

-- Calculates each active skill as if it were the main skill.
function poe2.skills()
	local groups = build.skillsTab.socketGroupList
	local mainGroup = build.mainSocketGroup
	local skills = {}

	for groupIndex, group in ipairs(groups) do
		local mainActive = group.mainActiveSkill

		for skillIndex, activeSkill in ipairs(group.displaySkillList or {}) do
			build.mainSocketGroup = groupIndex
			group.mainActiveSkill = skillIndex
			recalculate()
			local output = build.calcsTab.mainOutput

			table.insert(skills, {
				name = activeSkill.activeEffect.grantedEffect.name,
				group = group.displayLabel,
				slot = group.slot,
				grantedBy = grantedBy(group),
				main = groupIndex == mainGroup and skillIndex == (mainActive or 1),
				-- PoB rates some skills (cooldowns, combos) by damage per use;
				-- their CombinedDPS is then that damage, not a rate.
				perUse = activeSkill.skillData.showAverage and true or false,
				combinedDps = output.CombinedDPS or 0,
				hitDps = output.TotalDPS or 0,
				dotDps = output.TotalDotDPS or 0,
				minionDps = output.Minion and output.Minion.CombinedDPS or 0,
				averageDamage = output.AverageHit or output.AverageDamage or 0,
				speed = output.Speed or 0,
			})
		end

		group.mainActiveSkill = mainActive
	end

	build.mainSocketGroup = mainGroup
	recalculate()
	return skills
end

-- Make a skill the main one, as PoB's main skill dropdowns do. The name is
-- matched case-insensitively, whole or by a unique prefix. Groups bound to
-- the weapon set PoB is not calculating have no skill list yet, so their
-- active gems stand in until the group is chosen.
function poe2.selectSkill(query)
	local calcs = build.calcsTab.calcs
	local lower = query:lower()
	local exact, prefix, names, listed = {}, {}, {}, {}

	for groupIndex, group in ipairs(build.skillsTab.socketGroupList) do
		local groupNames = {}

		for _, activeSkill in ipairs(group.displaySkillList or {}) do
			table.insert(groupNames, calcs.getActiveSkillDisplayName(activeSkill))
		end

		if #groupNames == 0 then
			for _, gem in ipairs(group.gemList) do
				local grantedEffect = gem.gemData and gem.gemData.grantedEffect

				if grantedEffect and not grantedEffect.support then
					table.insert(groupNames, grantedEffect.name)
				end
			end
		end

		for _, name in ipairs(groupNames) do
			local entry = { groupIndex = groupIndex, name = name }

			if not listed[name] then
				listed[name] = true
				table.insert(names, name)
			end

			if name:lower() == lower then
				table.insert(exact, entry)
			elseif name:lower():sub(1, #lower) == lower then
				table.insert(prefix, entry)
			end
		end
	end

	local matches = #exact > 0 and exact or prefix
	local distinct = {}

	for _, entry in ipairs(matches) do
		distinct[entry.name] = true
	end

	-- The same skill in several groups is one choice: take the first.
	if next(distinct) == nil or next(distinct, next(distinct)) ~= nil then
		error("no single skill matches '" .. query .. "'; the build's skills: " .. table.concat(names, ", "), 0)
	end

	local entry = matches[1]
	local group = build.skillsTab.socketGroupList[entry.groupIndex]
	build.mainSocketGroup = entry.groupIndex
	recalculate()

	-- Choosing the group calculates its weapon set, which fills its skill list.
	for skillIndex, activeSkill in ipairs(group.displaySkillList or {}) do
		if calcs.getActiveSkillDisplayName(activeSkill) == entry.name then
			group.mainActiveSkill = skillIndex
			recalculate()
			return
		end
	end
end

-- A config option by its var or its label, as the config tab shows it.
local function findConfig(key)
	local lower = key:lower()
	local byLabel, labelled, similar = {}, {}, {}

	for _, option in ipairs(configOptions) do
		if option.var then
			local label = stripColors(option.label or ""):gsub("[:?]%s*$", "")

			if option.var:lower() == lower then
				return option
			end

			if label:lower() == lower and not labelled[option.var] then
				labelled[option.var] = true
				table.insert(byLabel, option)
			end

			if #similar < 10 and (option.var:lower():find(lower, 1, true) or label:lower():find(lower, 1, true)) then
				table.insert(similar, option.var .. " (" .. label .. ")")
			end
		end
	end

	if #byLabel == 1 then
		return byLabel[1]
	end

	if #similar > 0 then
		error("no single PoB config option '" .. key .. "'; similar: " .. table.concat(similar, ", "), 0)
	end

	error("no PoB config option '" .. key .. "'; `poe2 sheet` lists the ones a build sets", 0)
end

-- A config value from text, checked against the option's type.
local function configValue(option, text)
	local lower = text:lower()

	if option.type == "check" then
		if lower == "true" or lower == "yes" or lower == "on" or lower == "1" then
			return true
		elseif lower == "false" or lower == "no" or lower == "off" or lower == "0" then
			return false
		end

		error(option.var .. " is a check: pass true or false", 0)
	end

	if option.type == "list" then
		local choices = {}

		for _, entry in ipairs(option.list) do
			local label = stripColors(entry.label)

			if tostring(entry.val):lower() == lower or label:lower() == lower then
				return entry.val
			end

			table.insert(choices, label)
		end

		error("'" .. text .. "' is not a choice for " .. option.var .. "; choices: " .. table.concat(choices, ", "), 0)
	end

	local number = tonumber(text)

	if not number or ((option.type == "count" or option.type == "countAllowZero" or option.type == "integer") and number % 1 ~= 0) then
		error(option.var .. " takes " .. (option.type == "float" and "a number" or "a whole number"), 0)
	end

	return number
end

-- Set config options, as the config tab does, and recalculate.
function poe2.setConfig(settings)
	for _, setting in ipairs(settings) do
		local option = findConfig(setting.key)
		build.configTab.input[option.var] = configValue(option, setting.value)
	end

	build.configTab:BuildModList()
	recalculate()
end

-- Pasted item text as PoB parses it, completed where build exports and
-- hand-typed text leave out what PoB needs. Defined with the price checks,
-- whose mod matching it uses.
local parseItem

-- Replace the augments in a slot's item, as PoB's item editor does, and
-- equip the result. runeNames[i] goes in socket i ("None" empties it); later
-- sockets keep theirs. PoB rebuilds the augment mods from these names with
-- its current data, and applies an augment past its limit with a warning.
local function socketAugments(slotName, runeNames)
	local name, slot = findSlot(slotName)
	local item = build.itemsTab.items[slot.selItemId] or error("nothing is equipped in " .. name, 0)
	-- PoB drops runes beyond the socket count.
	local sockets = item.itemSocketCount or 0

	if #runeNames > sockets then
		error(string.format("%s in %s has %d socket%s; an Artificer's Orb adds one",
			item.name, name, sockets, sockets == 1 and "" or "s"), 0)
	end

	local copy = new("Item"):Item(item:BuildRaw())
	local valid = {}

	for _, rune in ipairs(build.itemsTab:GetValidRunesForItem(copy)) do
		valid[rune.name:lower()] = rune
	end

	for i, runeName in ipairs(runeNames) do
		local rune = valid[runeName:lower()] or error(runeName .. " cannot be socketed in " .. item.name, 0)
		copy.runes[i] = rune.name
	end

	copy:UpdateRunes()
	copy:BuildAndParseRaw()
	equip(name, copy)
	return string.format("socketing %s in %s", table.concat(copy.runes, ", "), name)
end

-- Add a mod line to the item in a slot, or take one out, as PoB's item editor
-- does, and equip the result. A line to remove is found by a part of its text.
local function changeMod(change)
	local name, slot = findSlot(change.slot)
	local item = build.itemsTab.items[slot.selItemId] or error("nothing is equipped in " .. name, 0)
	local copy = new("Item"):Item(item:BuildRaw())

	if change.add then
		table.insert(copy.explicitModLines, { line = change.add, custom = true })
		copy:BuildAndParseRaw()
		equip(name, copy)
		return string.format("adding \"%s\" to %s in %s", change.add, item.name, name)
	end

	local found, lines = {}, {}

	for _, list in ipairs({ copy.explicitModLines, copy.implicitModLines, copy.enchantModLines }) do
		for index, modLine in ipairs(list) do
			table.insert(lines, modLine.line)

			if modLine.line:lower():find(change.remove:lower(), 1, true) then
				table.insert(found, { list = list, index = index, line = modLine.line })
			end
		end
	end

	if #found ~= 1 then
		error(string.format("%s mod line of %s has '%s'; its lines: %s", #found == 0 and "no" or "more than one",
			item.name, change.remove, table.concat(lines, "; ")), 0)
	end

	table.remove(found[1].list, found[1].index)
	copy:BuildAndParseRaw()
	equip(name, copy)
	return string.format("removing \"%s\" from %s in %s", found[1].line, item.name, name)
end

-- The socket group with a skill, by the skill's name whole or by a unique
-- prefix, as for --skill. The main skill's group wins when several have it.
local function findSkillGroup(query)
	local lower = query:lower()
	local exact, prefix, names = {}, {}, {}

	for index, group in ipairs(build.skillsTab.socketGroupList) do
		for _, gem in ipairs(group.gemList) do
			local grantedEffect = gem.gemData and gem.gemData.grantedEffect or gem.grantedEffect

			if grantedEffect and not grantedEffect.support then
				local entry = { index = index, name = grantedEffect.name }
				table.insert(names, grantedEffect.name)

				if grantedEffect.name:lower() == lower then
					table.insert(exact, entry)
				elseif grantedEffect.name:lower():sub(1, #lower) == lower then
					table.insert(prefix, entry)
				end
			end
		end
	end

	local matches = #exact > 0 and exact or prefix
	local distinct = {}

	for _, entry in ipairs(matches) do
		distinct[entry.name] = true
	end

	if next(distinct) == nil or next(distinct, next(distinct)) ~= nil then
		error("no single skill matches '" .. query .. "'; the build's skills: " .. table.concat(names, ", "), 0)
	end

	local found = matches[1]

	for _, entry in ipairs(matches) do
		if entry.index == build.mainSocketGroup then
			found = entry
		end
	end

	return build.skillsTab.socketGroupList[found.index], found.name
end

-- A gem in a group by its name, whole or by a unique prefix.
local function findGem(group, skill, query)
	local lower = query:lower()
	local prefix, names = {}, {}

	for index, gem in ipairs(group.gemList) do
		local name = gem.gemData and gem.gemData.name or gem.nameSpec

		if name:lower() == lower then
			return index, gem, name
		end

		if name:lower():sub(1, #lower) == lower then
			table.insert(prefix, { index = index, gem = gem, name = name })
		end

		table.insert(names, name)
	end

	if #prefix == 1 then
		return prefix[1].index, prefix[1].gem, prefix[1].name
	end

	error("no single gem '" .. query .. "' in the group with " .. skill .. "; it has " .. table.concat(names, ", "), 0)
end

-- Change the gems of a socket group as PoB's skills tab does. Returns what
-- was done, and an added support to check once the build is calculated.
local function changeGems(change)
	local group, skill = findSkillGroup(change.skill)
	local skillsTab = build.skillsTab

	if change.add then
		-- `new` makes PoB give the gem its natural maximum level, as the GUI does.
		local gem = { nameSpec = change.add, level = 1, quality = 0, enabled = true, enableGlobal1 = true,
			enableGlobal2 = true, count = 1, new = true }
		table.insert(group.gemList, gem)
		skillsTab:ProcessSocketGroup(group)

		if not gem.gemData then
			error(gem.errMsg or ("Unrecognised gem name '" .. change.add .. "'"), 0)
		end

		if not gem.gemData.grantedEffect.support then
			error(gem.gemData.name .. " is not a support gem", 0)
		end

		return string.format("adding %s to %s", gem.gemData.name, skill), { gem = gem, group = group, skill = skill }
	end

	if change.remove then
		local index, _, name = findGem(group, skill, change.remove)

		if index == 1 and group.source then
			error(name .. " comes from the " .. grantedBy(group) .. "; disable its group instead", 0)
		end

		table.remove(group.gemList, index)
		skillsTab:ProcessSocketGroup(group)
		return string.format("removing %s from %s", name, skill)
	end

	if change.enabled ~= nil then
		group.enabled = change.enabled
		return string.format("%s the group with %s", change.enabled and "enabling" or "disabling", skill)
	end

	local _, gem, name = findGem(group, skill, change.gem or skill)
	gem.level = change.level or gem.level
	gem.quality = change.quality or gem.quality
	-- This also clamps the level to what the gem has.
	skillsTab:ProcessSocketGroup(group)
	return string.format("setting %s to level %d, quality %d", name, gem.level, gem.quality)
end

-- Several changes at once, made for real and compared with the unchanged
-- build: items per slot, then the augments and mod lines in them, then gem
-- changes, with passives through the calculator as usual.
-- A whatif change's headline numbers, for what rankings would count as its
-- defence; its problems and thresholds are the result's own.
local function whatIfImpact(baseOutput, output)
	local result = impact(baseOutput, output, 0)
	result.problems, result.thresholds = nil, nil
	return result
end

-- The main skill, as followMainSkill needs it to find the skill again.
local function mainSkillRef()
	local group = build.skillsTab.socketGroupList[build.mainSocketGroup]

	if not group then
		return nil
	end

	local activeSkill = (group.displaySkillList or {})[group.mainActiveSkill or 1]
	local gem = group.gemList[1]

	return {
		group = group,
		slot = group.slot,
		skillId = gem and gem.skillId,
		name = activeSkill and build.calcsTab.calcs.getActiveSkillDisplayName(activeSkill),
	}
end

-- Keeps the main skill on the skill it was after items were equipped for
-- real. PoB keeps a skill an item grants in a group of that item: replacing
-- the item removes the group and makes one for the new item, and the main
-- skill is left on whichever group took the old one's place. The group the
-- new item's skill got becomes the main one. An item without the skill leaves
-- the main skill on another group, and the problem returned says so: a
-- comparison that stops here would also stop a report or a list of slots.
local function followMainSkill(ref)
	local groups = build.skillsTab.socketGroupList

	if not ref or groups[build.mainSocketGroup] == ref.group then
		return nil
	end

	for index, group in ipairs(groups) do
		local gem = group.gemList[1]

		if group == ref.group or (group.sourceItem and group.slot == ref.slot and gem and gem.skillId == ref.skillId) then
			build.mainSocketGroup = index
			recalculate()

			for skillIndex, activeSkill in ipairs(group.displaySkillList or {}) do
				if build.calcsTab.calcs.getActiveSkillDisplayName(activeSkill) == ref.name then
					if skillIndex ~= (group.mainActiveSkill or 1) then
						group.mainActiveSkill = skillIndex
						recalculate()
					end

					break
				end
			end

			return nil
		end
	end

	local now = mainSkillRef()
	return string.format("%s is granted by the item in %s, and the item replacing it does not grant it, so the numbers are %s; compare another skill with --skill",
		ref.name or "the main skill", ref.slot or "its slot",
		now and now.name and ("for " .. now.name) or "without a main skill")
end

-- A result's problems with the main skill's loss first, as problems() gives
-- none as nil.
local function withLostSkill(found, lost)
	if not lost then
		return found
	end

	found = found or {}
	table.insert(found, 1, lost)
	return found
end

local function whatIfTogether(request, override)
	-- A fresh calculation, as after the changes, for PoB's item warnings.
	recalculate()
	local calcFunc, baseOutput = build.calcsTab:GetMiscCalculator()
	local baseWarnings = itemWarningLines()
	local mainSkill = mainSkillRef()
	local actions, notes, supports = {}, {}, {}
	local charmed = nodesNeedActiveCharm(override.addNodes)
	local modLists = nodeMods(override.addNodes)

	local measured = withChanges(function()
		local itemsTab = build.itemsTab

		for _, change in ipairs(request.items or {}) do
			local name, slot = findSlot(change.slot)
			local item = parseItem(change.item)
			local current = itemsTab.items[slot.selItemId]
			local socket = slot.nodeId and build.spec.nodes[slot.nodeId]

			if socket and not socket.alloc and not (override.addNodes and override.addNodes[socket]) then
				error(name .. " is not allocated; add --allocate " .. slot.nodeId, 0)
			end

			if not itemsTab:IsItemValidForSlot(item, name) then
				error(item.name .. " cannot go in " .. name, 0)
			end

			charmed = charmed or anyNeedsActiveCharm(itemMods(item))
			table.insert(modLists, itemMods(item))
			equip(name, item)
			table.insert(actions, string.format("equipping %s in %s%s", item.name, name,
				current and (", replacing " .. current.name) or ""))
		end

		for _, change in ipairs(request.runes or {}) do
			table.insert(actions, socketAugments(change.slot, change.runes))
		end

		for _, change in ipairs(request.mods or {}) do
			charmed = charmed or (change.add and anyNeedsActiveCharm(modLib.parseMod(change.add)))

			if change.add then
				table.insert(modLists, (modLib.parseMod(change.add)))
			end

			table.insert(actions, changeMod(change))
		end

		for _, change in ipairs(request.gems or {}) do
			local action, support = changeGems(change)
			table.insert(actions, action)
			table.insert(supports, support)
		end
	end, function()
		local lost = followMainSkill(mainSkill)

		-- A support applies when a skill of its group has it in its effect
		-- list. A disabled group, or one on a weapon set PoB is not
		-- calculating, has no skills to check.
		for _, support in ipairs(supports) do
			local skills = support.group.displaySkillList or {}
			local applied = false

			for _, activeSkill in ipairs(skills) do
				for _, effect in ipairs(activeSkill.effectList or {}) do
					applied = applied or effect.srcInstance == support.gem
				end
			end

			if #skills == 0 then
				table.insert(notes, string.format("the group with %s is not calculated (disabled, or on another weapon set), so %s changes nothing",
					support.skill, support.gem.gemData.name))
			elseif not applied then
				table.insert(notes, string.format("%s does not support %s, so it changes nothing",
					support.gem.gemData.name, support.skill))
			end
		end

		-- The recalculation's warnings, and the augment limits of the pass.
		local output = build.calcsTab:GetMiscCalculator()(override)
		return { output = output, warnings = itemWarningLines(), lost = lost }
	end)

	local charmNoted = charmed and charmNote("the changes'")

	if charmNoted then
		table.insert(notes, charmNoted)
	end

	noteAssumedConditions(notes, modLists)

	return {
		actions = actions,
		notes = #notes > 0 and notes or nil,
		results = { {
			changes = compare(baseOutput, measured.output),
			problems = withLostSkill(problems(baseOutput, measured.output, newWarnings(baseWarnings, measured.warnings)), measured.lost),
			thresholds = thresholdMoves(baseOutput, measured.output),
			impact = whatIfImpact(baseOutput, measured.output),
		} },
	}
end

-- 1 for a passive that costs a point, 0 for one that is free to allocate,
-- such as a quest reward, as PoB's own count (`CountAllocNodes`) has it.
local function costsPoint(node)
	return node.isFreeAllocate and 0 or 1
end

-- Stat changes from equipping an item (in every slot it fits, or one slot)
-- and/or allocating and unallocating passives. Allocating includes the path
-- to the node; unallocating includes the nodes that depend on it.
function poe2.whatIf(request)
	local override = {}
	local points = { added = 0, removed = 0 }
	local passives = {}

	local function describe(node, action, count)
		table.insert(passives, {
			id = node.id,
			name = node.dn,
			action = action,
			ascendancy = node.ascendancyName,
			points = count,
		})
	end

	if request.allocate and #request.allocate > 0 then
		override.addNodes = {}

		for _, name in ipairs(request.allocate) do
			local node = findNode(name, false)
			local count = 0

			-- A path can run through passives that are already allocated.
			for _, pathNode in ipairs(node.path) do
				if not pathNode.alloc and not override.addNodes[pathNode] then
					override.addNodes[pathNode] = true
					count = count + costsPoint(pathNode)
				end
			end

			points.added = points.added + count
			describe(node, "allocate", count)
		end
	end

	if request.unallocate and #request.unallocate > 0 then
		override.removeNodes = {}

		for _, name in ipairs(request.unallocate) do
			local node = findNode(name, true)
			local count = 0

			for _, dependent in ipairs(node.depends or { node }) do
				if not override.removeNodes[dependent] then
					override.removeNodes[dependent] = true
					count = count + costsPoint(dependent)
				end
			end

			points.removed = points.removed + count
			describe(node, "unallocate", count)
		end
	end

	local calcFunc, baseOutput = build.calcsTab:GetMiscCalculator()

	if #(request.items or {}) > 0 or #(request.runes or {}) > 0 or #(request.mods or {}) > 0 or #(request.gems or {}) > 0 then
		local together = whatIfTogether(request, override)
		together.points = points
		together.passives = passives
		return together
	end

	if not request.item then
		local output = calcFunc(override)
		local note = nodesNeedActiveCharm(override.addNodes) and charmNote("the passives'")
		local notes = { note or nil }
		noteAssumedConditions(notes, nodeMods(override.addNodes))

		return { points = points, passives = passives, notes = #notes > 0 and notes or nil, results = { {
			changes = compare(baseOutput, output),
			problems = problems(baseOutput, output),
			thresholds = thresholdMoves(baseOutput, output),
			impact = whatIfImpact(baseOutput, output),
		} } }
	end

	local item = parseItem(request.item)
	local itemsTab = build.itemsTab
	itemsTab:UpdateSockets()

	-- A jewel socket holds a jewel only when it is, or is being, allocated.
	if request.slot then
		local name, slot = findSlot(request.slot)
		local allocating = override.addNodes and override.addNodes[build.spec.nodes[slot.nodeId]]

		if slot.nodeId and slot.inactive and not allocating then
			error(name .. " is not allocated; add --allocate " .. slot.nodeId, 0)
		end
	end

	local activeSet = itemsTab.activeItemSet.weaponSet
	local slots = { {}, {}, {} }
	local charms = charmLimit()

	for slotName, slot in pairs(itemsTab.slots) do
		local wanted = not request.slot or slotName:lower() == request.slot:lower()
		-- A jewel socket being allocated in the same comparison can take a jewel.
		local allocating = slot.nodeId and override.addNodes and override.addNodes[build.spec.nodes[slot.nodeId]]
		-- Every weapon set the build has is compared.
		local active = allocating or slotInUse(slot)
		-- PoB's calculation ignores charms beyond the belt's charm slots.
		local charm = tonumber(slotName:match("^Charm (%d)$"))
		local usable = not charm or charm <= charms

		if wanted and active and usable and itemsTab:IsItemValidForSlot(item, slotName) then
			table.insert(slots[slot.weaponSet or activeSet], slotName)
		end
	end

	local results = {}
	local _, baseWarnings = withItemWarnings(function() return calcFunc({}) end)
	local mainSkill = mainSkillRef()

	-- Equipping an item for real puts PoB's undo state back, which replaces
	-- the active item set with a copy: the set is looked up at every switch.
	local function showWeaponSet(set)
		itemsTab.activeItemSet.weaponSet = set
	end

	local function compareIn(slotNames, calc, setBase, baseWarnings)
		for _, slotName in ipairs(slotNames) do
			local slot = itemsTab.slots[slotName]
			local current = itemsTab.items[slot.selItemId]
			local base, output, warnings, lost = setBase

			-- A timeless jewel conquers the passives in its radius, which PoB
			-- applies to the tree when the jewel is socketed, never through a
			-- calculator override.
			if slot.nodeId and item.jewelData and item.jewelData.conqueredBy then
				output = withChanges(function() equip(slotName, item) end, function()
					local passives = { addNodes = override.addNodes, removeNodes = override.removeNodes }
					return build.calcsTab:GetMiscCalculator()(passives)
				end)
			-- The slot's item grants the main skill: an override would keep that
			-- skill at its level, whatever the new item grants. Equipped for
			-- real, the new item's skill is compared. PoB calculates the main
			-- skill's weapon set, so the Items tab's set stays as the build
			-- has it, which keeps the recalculation from rebinding skills; the
			-- base is calculated with that set too, so both sides match.
			elseif mainSkill and mainSkill.group.sourceItem and mainSkill.slot == slotName then
				local shownSet = itemsTab.activeItemSet.weaponSet
				showWeaponSet(activeSet)
				recalculate()
				local known = itemWarningLines()
				base = calcFunc({})
				local equipped = withChanges(function() equip(slotName, item) end, function()
					local lost = followMainSkill(mainSkill)
					local passives = { addNodes = override.addNodes, removeNodes = override.removeNodes }
					return { output = build.calcsTab:GetMiscCalculator()(passives), warnings = itemWarningLines(), lost = lost }
				end)
				showWeaponSet(shownSet)
				output = equipped.output
				warnings = newWarnings(known, equipped.warnings)
				lost = equipped.lost
			else
				override.repSlotName = slotName
				override.repItem = item
				output, warnings = withItemWarnings(function() return calc(override) end)
				warnings = newWarnings(baseWarnings, warnings)
			end

			table.insert(results, {
				slot = slotName,
				replacing = current and current.name,
				changes = compare(base, output),
				problems = withLostSkill(problems(base, output, warnings), lost),
				thresholds = thresholdMoves(base, output),
				impact = whatIfImpact(base, output),
			})
		end
	end

	compareIn(slots[activeSet], calcFunc, baseOutput, baseWarnings)

	-- Another weapon set is compared with it active, as when swapping to it:
	-- when asked for, or when it has a weapon.
	for otherSet, otherSlots in ipairs(slots) do
		local otherWeapon = itemsTab.slots[weaponSetSlotName("Weapon 1", otherSet)].selItemId or 0
		local useOther = otherSet ~= activeSet and (request.slot or otherWeapon ~= 0)

		if useOther and #otherSlots > 0 then
			-- Skills that every set can use follow the Items tab's active set,
			-- so switching it compares the other set. The build is not
			-- recalculated after the switch: PoB would then bind every skill
			-- the other set's current weapons cannot use to this set, and they
			-- would stay bound.
			showWeaponSet(otherSet)
			local ok, err = pcall(function()
				local otherBase, otherWarnings = withItemWarnings(function() return calcFunc({}) end)
				compareIn(otherSlots, calcFunc, otherBase, otherWarnings)
			end)
			showWeaponSet(activeSet)

			if not ok then
				error(err, 0)
			end
		end
	end

	if #results == 0 then
		error("the item fits no usable slot" .. (request.slot and (" named '" .. request.slot .. "'") or ""), 0)
	end

	table.sort(results, function(a, b) return a.slot < b.slot end)
	local charmed = anyNeedsActiveCharm(itemMods(item)) or nodesNeedActiveCharm(override.addNodes)
	local note = charmed and charmNote("the item's")
	local notes = { note or nil }
	local modLists = nodeMods(override.addNodes)
	table.insert(modLists, itemMods(item))
	noteAssumedConditions(notes, modLists)

	return {
		item = item.name,
		points = points,
		passives = passives,
		notes = #notes > 0 and notes or nil,
		results = results,
	}
end

-- The impact of every unallocated passive within reach, including the path
-- to it. Ascendancy nodes are left out, as they come from a separate budget,
-- and so are quest rewards, which no point can buy.
function poe2.treeSuggestions(maxDistance)
	local calcFunc, baseOutput = build.calcsTab:GetMiscCalculator()
	local granted = build.calcsTab.mainEnv.grantedPassives
	local conditions = configConditions()
	local suggestions = {}

	for nodeId, node in pairs(build.spec.nodes) do
		local reachable = node.path and node.pathDist and node.pathDist <= maxDistance and not node.isFreeAllocate

		if not node.alloc and reachable and node.modKey ~= "" and not granted[nodeId] and not node.ascendancyName then
			local path = {}

			for _, pathNode in ipairs(node.path) do
				path[pathNode] = true
			end

			local result = impact(baseOutput, calcFunc({ addNodes = path }), node.pathDist)
			result.id = nodeId
			result.name = node.dn
			result.kind = node.type
			result.stats = node.sd
			local mods = nodeMods(path)
			result.conditions = withCharmNote(assumedConditions(mods, conditions), mods)
			table.insert(suggestions, result)
		end
	end

	return suggestions
end

-- A mod line with its numbers and value ranges replaced by #, so rolled item
-- text and the mod database's range text can be compared.
local function modTemplate(line)
	return (line:gsub("%(%-?[%d%.]+%-%-?[%d%.]+%)", "#"):gsub("[%d%.]+", "#"))
end

-- Defined with the price checks, whose mod matching it uses.
local untransformFistsOfStone

-- The mods an item can roll and the affixes it has left. Imported items only
-- carry mod text, so mods the item already has are recognised by their text
-- with the numbers ignored. Fists of Stone gloves show their mods as HandWraps
-- versions, which roll on no base: those are traced back to the mods they
-- came from, and counted as themselves where they cannot be.
local function affixUse(item)
	-- The mod pool and affix limits PoB uses for this kind of item.
	local modPools = { Jewel = data.itemMods.Jewel, Flask = data.itemMods.Flask, Charm = data.itemMods.Charm }
	local modPool = modPools[item.type] or data.itemMods.Item
	local limit = item.rarity == "MAGIC" and 1 or (item.type == "Jewel" and 2 or 3)
	local fistsOfStone = item.baseName:match("Fists of Stone$") ~= nil
	local existing, untraced = {}, {}

	if fistsOfStone then
		local original, lines = untransformFistsOfStone(item)

		for _, line in ipairs(original) do
			existing[modTemplate(line)] = true
		end

		for _, line in ipairs(lines) do
			untraced[modTemplate(line)] = true
		end
	else
		for _, modLine in ipairs(item.explicitModLines) do
			existing[modTemplate(modLine.line)] = true
		end
	end

	-- A mod is on the item when all its lines are; matching one line of a
	-- hybrid mod is not enough.
	local function onItem(mod, lines)
		for _, line in ipairs(mod) do
			if not lines[modTemplate(line)] then
				return false
			end
		end

		return true
	end

	-- The groups the item has (a hybrid mod counts once). An item cannot have
	-- two mods of one group.
	local rollable = {}
	local used = { Prefix = {}, Suffix = {} }

	for modId, mod in pairs(modPool) do
		local affix = mod.type == "Prefix" or mod.type == "Suffix"

		if affix and item:GetModSpawnWeight(mod) > 0 then
			rollable[modId] = mod

			if onItem(mod, existing) then
				used[mod.type][mod.group] = true
			end
		elseif affix and fistsOfStone and modId:match("^HandWraps") and onItem(mod, untraced) then
			used[mod.type][mod.group] = true
		end
	end

	local free = {}

	for affix, groups in pairs(used) do
		local count = 0

		for _ in pairs(groups) do
			count = count + 1
		end

		free[affix] = math.max(0, limit - count)
	end

	return { rollable = rollable, used = used, free = free, fistsOfStone = fistsOfStone }
end

-- The Abyssal lord of a desecrated mod, from its tags.
local function desecratedLord(mod)
	for _, tag in ipairs(mod.modTags or {}) do
		local lord = tag:match("^(%a+)_mod$")

		if lord and lord ~= "unveiled" then
			return lord:sub(1, 1):upper() .. lord:sub(2)
		end
	end
end

-- Whether a desecrated mod is one that desecration reveals, as PoB's crafting
-- list for desecrated mods decides.
local function isDesecratedMod(mod)
	for _, tag in ipairs(mod.modTags or {}) do
		if tag == "ulaman_mod" or tag == "amanamu_mod" or tag == "kurgal_mod" or tag == "unveiled_mod" then
			return true
		end
	end

	return false
end

-- The item type essences name their mods by; quarterstaves are "Warstaff".
local function essenceItemType(item)
	return (item.type == "Staff" and item.base.subType) or item.type
end

-- Why an item's mods cannot be changed any more, if they cannot.
local function lockedBy(item)
	return item.corrupted and "corrupted" or item.mirrored and "mirrored" or item.sanctified and "sanctified" or nil
end

-- The impact of adding each mod the item in a slot could roll, one at a time,
-- at the middle of its value range. Uses the best tier the item level allows,
-- and also the mods only essences and desecration give.
function poe2.slotUpgrades(slotName)
	local name, slot = findSlot(slotName)
	local item = build.itemsTab.items[slot.selItemId]

	if not item then
		error("nothing is equipped in " .. name, 0)
	end

	if item.rarity ~= "MAGIC" and item.rarity ~= "RARE" then
		error(item.name .. " in " .. name .. " is " .. item.rarity:lower() .. "; upgrades works on magic and rare items", 0)
	end

	local itemLevel = item.itemLevel or 100
	local use = affixUse(item)
	local used = use.used

	-- The best of each group the item could gain, per source.
	local best = {}

	local function consider(key, candidate)
		local absent = not used.Prefix[candidate.mod.group] and not used.Suffix[candidate.mod.group]

		if absent and (not best[key] or candidate.level > best[key].level) then
			best[key] = candidate
		end
	end

	for _, mod in pairs(use.rollable) do
		if (mod.level or 0) <= itemLevel then
			consider(mod.group, { mod = mod, level = mod.level })
		end
	end

	for _, essence in pairs(data.essences) do
		local modId = essence.mods[essenceItemType(item)]
		local mod = modId and not use.rollable[modId] and (item.affixes[modId] or data.itemMods.Exclusive[modId])

		if mod then
			consider("essence:" .. mod.group, { mod = mod, level = essence.tierLevel, source = essence.name })
		end
	end

	for _, mod in pairs(data.itemMods.Desecrated) do
		if isDesecratedMod(mod) and item:GetModSpawnWeight(mod) > 0 and (mod.level or 0) <= itemLevel then
			local lord = desecratedLord(mod)
			consider("desecrated:" .. mod.group, { mod = mod, level = mod.level,
				source = "desecrated" .. (lord and (", " .. lord) or "") })
		end
	end

	local calcFunc, baseOutput = build.calcsTab:GetMiscCalculator()
	local raw = item:BuildRaw()
	local conditions = configConditions()
	local upgrades = {}

	for _, tier in pairs(best) do
		local testItem = new("Item"):Item(raw)
		local lines, mods = {}, {}
		-- PoB's crafting lists call a mod without a type, such as an essence's
		-- own, a suffix.
		local affix = tier.mod.type or "Suffix"

		for _, line in ipairs(tier.mod) do
			local rolled = itemLib.applyRange(line, 0.5)
			table.insert(lines, rolled)
			table.insert(mods, (modLib.parseMod(rolled)))
			table.insert(testItem.explicitModLines, { line = rolled, custom = true })
		end

		testItem:BuildAndParseRaw()
		local result = impact(baseOutput, calcFunc({ repSlotName = name, repItem = testItem }), 1)
		result.mod = table.concat(lines, " / ")
		result.affix = affix
		result.level = tier.level or 1
		result.source = tier.source
		result.fits = use.free[affix] > 0
		result.conditions = withCharmNote(assumedConditions(mods, conditions), mods)
		table.insert(upgrades, result)
	end

	return {
		slot = name,
		item = item.name,
		itemLevel = itemLevel,
		corrupted = item.corrupted or false,
		locked = lockedBy(item),
		freePrefixes = use.free.Prefix,
		freeSuffixes = use.free.Suffix,
		upgrades = upgrades,
	}
end

-- How far, in percent, an item to buy (a trade listing, a unique) may lower
-- the lowest max hit before that is a problem. Ordinary swaps trade a few
-- percent between defences, and ranking by EHP or the max hit weighs that; a
-- fifth of the biggest hit the build survives is a loss the player feels as
-- deaths to hits it survived.
local maxHitLoss = 20

-- An item to buy that gives up much of what keeps the build alive has a
-- problem, like a resistance below its cap: a threshold credit (a Spirit
-- coat) could otherwise rank it best value.
local function addMaxHitLoss(result)
	if (result.maxHitPercent or 0) < -maxHitLoss then
		result.problems = result.problems or {}
		table.insert(result.problems, string.format("lowest max hit falls by more than %d%%: %.1f%%",
			maxHitLoss, result.maxHitPercent))
	end
end

-- Whether the character can wear an item in a slot after the swap. PoB
-- calculates items the character cannot wear without complaint. Its
-- requirement on the slot comes after the item's own "reduced Attribute
-- Requirements" and the build's global ones, and its ReqStr and so on are 0
-- when the build ignores requirements.
local function meetsRequirements(output, slotName)
	for _, attr in ipairs({ "Str", "Dex", "Int" }) do
		local have = output[attr] or 0

		if (output[attr .. "RequirementsOn" .. slotName] or 0) > have and (output["Req" .. attr] or 0) > have then
			return false
		end
	end

	return true
end

-- The impact of equipping each unique that fits a slot, in its current
-- version and with middle rolls, in place of what the slot holds now. The
-- slot is named as for trade searches, so `jewel` is an empty jewel socket.
-- Each is judged as trade listings are: PoB's new item warnings and a large
-- loss of the lowest max hit are problems, and requirements are checked.
function poe2.uniquesForSlot(slotName)
	local name = poe2.tradeSlot(slotName)
	local calcFunc, baseOutput = build.calcsTab:GetMiscCalculator()
	local _, baseWarnings = withItemWarnings(function() return calcFunc({}) end)
	local candidates = {}

	for _, list in pairs(data.uniques) do
		for _, raw in ipairs(list) do
			local item = new("Item"):Item(raw)

			if item.base and build.itemsTab:IsItemValidForSlot(item, name) then
				local output, warnings = withItemWarnings(function() return calcFunc({ repSlotName = name, repItem = item }) end)
				local result = impact(baseOutput, output, 1, newWarnings(baseWarnings, warnings))
				addMaxHitLoss(result)
				result.name = item.title
				result.base = item.baseName
				result.levelRequired = item.requirements.level or 0
				result.meetsRequirements = meetsRequirements(output, name)
				result.conditions = withCharmNote(nil, { itemMods(item) })
				table.insert(candidates, result)
			end
		end
	end

	return { slot = name, candidates = candidates }
end

-- Rune optimiser.

-- The most socket sets tried per item; the best single augments fill the
-- pool until the sets over it would pass this.
local maxAugmentSets = 120

-- As `score` on the Rust side ranks, before the passive points: the
-- ranking's percent, with defence as half EHP (without Runic Ward) and half
-- the average max hit, and up to 100 for each threshold the build fails that
-- the change meets or moves toward.
local function rankScore(result, by)
	local credit = 0
	local defence = result.ehpPercent

	for _, threshold in ipairs(result.thresholds or {}) do
		credit = credit + 50 * (math.min(threshold.progress, 1) + (threshold.fixed and 1 or 0))
	end

	if result.averageMaxHitPercent then
		defence = (defence + result.averageMaxHitPercent) / 2
	end

	if by == "dps" then
		return result.dpsPercent + credit
	elseif by == "ehp" then
		return defence + credit
	end

	return result.dpsPercent + defence + credit
end

-- Every multiset of size n from pool, as lists of pool entries.
local function multisets(pool, n)
	local sets = {}

	local function extend(set, from)
		if #set == n then
			table.insert(sets, copyTable(set, true))
			return
		end

		for i = from, #pool do
			table.insert(set, pool[i])
			extend(set, i)
			table.remove(set)
		end
	end

	extend({}, 1)
	return sets
end

local function multisetCount(poolSize, n)
	local count = 1

	for i = 1, n do
		count = count * (poolSize + i - 1) / i
	end

	return count
end

-- Every rune, soul core and other augment that fits the sockets of each
-- equipped item (or of one slot), calculated as PoB's item editor would
-- socket it: one socket at a time, then whole socket sets from the best
-- singles. Also the Martial Artist's tattoo slots when the build has them.
-- Augments past a limit PoB counts over the whole character, and augments
-- above the character's level, are left out and counted. Socket-bound
-- augments are left alone: they cannot be taken out again.
function poe2.runes(request)
	local itemsTab = build.itemsTab
	local calcFunc, baseOutput = build.calcsTab:GetMiscCalculator()
	local _, baseWarnings = withItemWarnings(function() return calcFunc({}) end)
	local level = build.characterLevel
	local wanted = request.slot and request.slot:lower()
	local types = {}
	local slots = {}

	local function measure(override)
		local output, warnings = withItemWarnings(function() return calcFunc(override) end)
		local new = newWarnings(baseWarnings, warnings)

		if #new > 0 then
			return nil
		end

		local result = impact(baseOutput, output, 1)
		result.score = rankScore(result, request.by)
		return result
	end

	local function byScore(a, b)
		return a.score > b.score
	end

	for _, slot in ipairs(itemsTab.orderedSlots) do
		local slotName = slot.slotName
		local item = itemsTab.items[slot.selItemId]
		local used = not slot.nodeId and not slot.inactive and slot.shown()

		if item and used and (not wanted or slotName:lower() == wanted) and (item.base.socketLimit or 0) > 0 then
			local valid = itemsTab:GetValidRunesForItem(item)
			local current, open, fixed = {}, {}, {}

			for i = 1, item.itemSocketCount or 0 do
				local runeName = item.runes[i] or "None"
				current[i] = runeName

				if itemsTab:IsSocketBoundRune(item, runeName, valid) then
					table.insert(fixed, runeName)
				else
					table.insert(open, i)
				end
			end

			local raw = item:BuildRaw()

			local function socketed(runeNames)
				local copy = new("Item"):Item(raw)

				for k, runeName in ipairs(runeNames) do
					copy.runes[open[k]] = runeName
				end

				copy:UpdateRunes()
				copy:BuildAndParseRaw()
				return copy
			end

			local skipped = { overLimit = 0, level = 0 }
			local singles, candidates = {}, {}

			for _, rune in ipairs(valid) do
				if rune.name ~= "None" and not rune.isSocketBound then
					types[rune.name] = rune.type

					if (rune.req or 0) > level then
						skipped.level = skipped.level + 1
					else
						table.insert(candidates, rune)
					end
				end
			end

			-- The socket to replace matters only by what it holds.
			local distinct, seen = {}, {}

			for k, i in ipairs(open) do
				if not seen[current[i]] then
					seen[current[i]] = true
					table.insert(distinct, k)
				end
			end

			for _, rune in ipairs(#open > 0 and candidates or {}) do
				local best

				for _, k in ipairs(distinct) do
					if current[open[k]] ~= rune.name then
						local runeNames = {}

						for j, i in ipairs(open) do
							runeNames[j] = j == k and rune.name or current[i]
						end

						local result = measure({ repSlotName = slotName, repItem = socketed(runeNames) })

						if result and (not best or result.score > best.score) then
							result.runes = { rune.name }
							result.replacing = current[open[k]]
							best = result
						end
					end
				end

				if best then
					table.insert(singles, best)
				elseif #distinct > 1 or current[open[1]] ~= rune.name then
					skipped.overLimit = skipped.overLimit + 1
				end
			end

			table.sort(singles, byScore)

			-- Sets for items with several open sockets: the current augments
			-- and the best singles, as many as fit maxAugmentSets. Only sets
			-- that change more than one socket, the rest being singles.
			local sets, pool = {}, {}

			if #open > 1 then
				local inPool = {}

				local function addToPool(runeName)
					if runeName ~= "None" and not inPool[runeName] then
						inPool[runeName] = true
						table.insert(pool, runeName)
					end
				end

				for _, i in ipairs(open) do
					addToPool(current[i])
				end

				for _, single in ipairs(singles) do
					if multisetCount(#pool + (inPool[single.runes[1]] and 0 or 1), #open) > maxAugmentSets then
						break
					end

					addToPool(single.runes[1])
				end

				-- How many sockets a set changes: sets changing one are singles.
				local function changes(runeNames)
					local left = {}

					for _, i in ipairs(open) do
						left[current[i]] = (left[current[i]] or 0) + 1
					end

					local changed = 0

					for _, runeName in ipairs(runeNames) do
						if (left[runeName] or 0) > 0 then
							left[runeName] = left[runeName] - 1
						else
							changed = changed + 1
						end
					end

					return changed
				end

				for _, runeNames in ipairs(multisets(pool, #open)) do
					if changes(runeNames) > 1 then
						local result = measure({ repSlotName = slotName, repItem = socketed(runeNames) })

						if result then
							result.runes = runeNames
							table.insert(sets, result)
						end
					end
				end

				table.sort(sets, byScore)
			end

			local augments = {}

			for _, i in ipairs(open) do
				table.insert(augments, current[i])
			end

			table.insert(slots, {
				slot = slotName,
				item = item.name,
				sockets = item.itemSocketCount or 0,
				current = #augments > 0 and augments or nil,
				fixed = #fixed > 0 and fixed or nil,
				tried = #open > 0 and #candidates or 0,
				skipped = skipped,
				singles = #singles > 0 and singles or nil,
				sets = #sets > 0 and sets or nil,
				pool = #pool,
			})
		end
	end

	-- Runic Meridians' tattoo slots each take one augment on the character.
	if build.calcsTab.mainEnv.modDB:Flag(nil, "SocketRunesOnCharacter") then
		for _, slotName in ipairs(itemsTab.runeSlotOrder) do
			local runeSlot = itemsTab.runeSlots[slotName]

			if not wanted or slotName:lower() == wanted then
				local currentName = runeSlot:GetSelValue().name
				local skipped = { overLimit = 0, level = 0 }
				local singles, tried = {}, 0

				for _, rune in ipairs(runeSlot.list) do
					if rune.name ~= "None" and rune.name ~= currentName then
						types[rune.name] = rune.type

						if (rune.req or 0) > level then
							skipped.level = skipped.level + 1
						else
							tried = tried + 1
							local result = measure({ repSlotName = slotName, repRune = rune })

							if result then
								result.runes = { rune.name }
								result.replacing = currentName
								table.insert(singles, result)
							else
								skipped.overLimit = skipped.overLimit + 1
							end
						end
					end
				end

				table.sort(singles, byScore)
				table.insert(slots, {
					slot = slotName,
					item = "tattoo slot",
					sockets = 1,
					current = { currentName },
					tried = tried,
					skipped = skipped,
					singles = #singles > 0 and singles or nil,
					pool = 0,
				})
			end
		end
	end

	if wanted and #slots == 0 then
		local _, slot = findSlot(request.slot)
		local item = itemsTab.items[slot.selItemId]

		if not item then
			error("nothing is equipped in " .. slot.slotName, 0)
		elseif (item.base.socketLimit or 0) == 0 then
			error(item.name .. " in " .. slot.slotName .. " cannot have sockets", 0)
		end

		error(slot.slotName .. " is not in use (the weapon set PoB does not calculate, or a jewel socket)", 0)
	end

	return { level = level, slots = slots, types = types }
end

local function contains(text, query)
	return text and text:lower():find(query:lower(), 1, true) ~= nil
end

-- Item mods whose text matches, optionally only those that can roll on a base.
function poe2.searchMods(query, baseName)
	local testItem

	if baseName then
		testItem = new("Item"):Item("Rarity: RARE\nTest\n" .. baseName)

		if not testItem.base then
			error("no item base named '" .. baseName .. "'", 0)
		end
	end

	local mods = {}

	for kind, list in pairs(data.itemMods) do
		for modId, mod in pairs(list) do
			local matches = type(mod) == "table" and type(mod[1]) == "string" and (contains(mod[1], query) or contains(mod[2], query))

			if matches and (not testItem or (mod.weightKey and testItem:GetModSpawnWeight(mod) > 0)) then
				local lines = {}

				for _, line in ipairs(mod) do
					table.insert(lines, line)
				end

				local tags = {}

				for i, key in ipairs(mod.weightKey or {}) do
					if (mod.weightVal[i] or 0) > 0 then
						table.insert(tags, key)
					end
				end

				table.insert(mods, {
					id = modId,
					kind = kind,
					affix = mod.type,
					name = mod.affix,
					group = mod.group,
					level = mod.level,
					lines = lines,
					tags = tags,
				})
			end
		end
	end

	return mods
end

function poe2.searchGems(query)
	local gems = {}

	for _, gem in pairs(data.gems) do
		if contains(gem.name, query) or contains(gem.tagString, query) then
			local effect = gem.grantedEffect or {}
			-- PoB keeps attribute requirements as weights; the game's
			-- requirement grows with the gem level's character level.
			local levels = {}

			for level = 1, gem.naturalMaxLevel or 0 do
				local levelData = effect.levels and effect.levels[level]

				if levelData then
					local req = levelData.levelRequirement or 1
					table.insert(levels, {
						level = level,
						characterLevel = req,
						str = calcLib.getGemStatRequirement(req, gem.reqStr or 0, effect.support),
						dex = calcLib.getGemStatRequirement(req, gem.reqDex or 0, effect.support),
						int = calcLib.getGemStatRequirement(req, gem.reqInt or 0, effect.support),
					})
				end
			end

			table.insert(gems, {
				name = gem.name,
				kind = gem.gemType,
				tags = gem.tagString,
				support = effect.support or false,
				description = effect.description,
				levels = levels,
				maxLevel = gem.naturalMaxLevel,
			})
		end
	end

	return gems
end

-- The ids in a line's {variant:1,2} style marker, as PoB's item parser keeps them.
local function markerIds(line, marker)
	local spec = line:match("{" .. marker .. ":([^}]*)}")

	if not spec then
		return nil
	end

	local ids = {}

	for id in spec:gmatch("%d+") do
		ids[tonumber(id)] = true
	end

	return ids
end

-- A unique's text as PoB shows it by default: the current game version, with
-- PoB's default choice of variants. PoB keeps the lines of older versions and
-- of other variants behind {version}, {variant}, {group} and {base} markers,
-- and decides which apply itself.
local function currentVariantText(raw)
	local item = new("Item"):Item(raw)
	local lines = {}

	for line in raw:gmatch("[^\n]+") do
		local markers = {
			variantList = markerIds(line, "variant"),
			versionList = markerIds(line, "version"),
			variantGroupList = markerIds(line, "group"),
			baseVariantList = markerIds(line, "base"),
		}
		-- Lines such as "Version: Pre 0.5.0" and "Selected Alt Variant: 5"
		-- list the choices; they are not part of the item.
		local choice = line:match("^[%a ]*Variants?[%a ]*:") or line:match("^[%a ]*Version:")

		if not choice and item:CheckModLineVariant(markers) then
			table.insert(lines, (line:gsub("{[^}]*}", "")))
		end
	end

	return table.concat(lines, "\n")
end

function poe2.searchUniques(query)
	local uniques = {}

	for kind, list in pairs(data.uniques) do
		for _, raw in ipairs(list) do
			if contains(raw, query) then
				table.insert(uniques, { name = raw:match("^[^\n]+"), kind = kind, text = currentVariantText(raw) })
			end
		end
	end

	return uniques
end

-- The character sheet ---------------------------------------------------------

-- The equipped items in PoB's slot order, with the text PoB saves each one as,
-- and the jewels in allocated passive tree sockets.
local function sheetItems()
	local itemsTab = build.itemsTab
	itemsTab:UpdateSockets()
	local items, jewels = {}, {}

	for _, slot in ipairs(itemsTab.orderedSlots) do
		local item = itemsTab.items[slot.selItemId]

		-- Every weapon set the build has is listed.
		if item and slotInUse(slot) then
			local runes = {}

			for i = 1, item.itemSocketCount or 0 do
				if item.runes[i] and item.runes[i] ~= "None" then
					table.insert(runes, item.runes[i])
				end
			end

			local entry = {
				slot = slot.slotName,
				nodeId = slot.nodeId,
				name = item.title or item.name,
				base = item.baseName,
				rarity = item.rarity,
				sockets = item.itemSocketCount or 0,
				runes = #runes > 0 and runes or nil,
				text = item:BuildRaw(),
			}

			-- Flasks and charms count in PoB's calculation only when active.
			if slot.slotName:match("Flask") or slot.slotName:match("Charm") then
				entry.active = slot.active and true or false
			end

			table.insert(slot.nodeId and jewels or items, entry)
		end
	end

	return items, jewels
end

-- Runes the Martial Artist's Runic Meridians socket into the character.
local function sheetTattoos()
	local itemsTab = build.itemsTab
	local tattoos = {}

	if build.calcsTab.mainEnv.modDB:Flag(nil, "SocketRunesOnCharacter") then
		for _, slotName in ipairs(itemsTab.runeSlotOrder) do
			local rune = itemsTab.activeItemSet[slotName] and itemsTab.activeItemSet[slotName].runeName

			if rune and rune ~= "None" then
				table.insert(tattoos, { slot = slotName, rune = rune })
			end
		end
	end

	return #tattoos > 0 and tattoos or nil
end

-- What using a skill costs, with the labels and formats of PoB's sidebar.
-- Building its output, PoB calculates every skill as the main skill and
-- caches the results.
local function skillCosts(activeSkill)
	local cached = GlobalCache.cachedData.MAIN[cacheSkillUUID(activeSkill, build.calcsTab.mainEnv)]
	local output = cached and cached.Env.player.output
	local costs = {}

	for _, statData in ipairs(output and build.displayStats or {}) do
		local value = statData.stat and statData.stat:match("Cost$") and output[statData.stat]

		if value and value > 0 and (not statData.condFunc or statData.condFunc(value, output)) then
			table.insert(costs, { stat = statData.stat, label = statData.label, value = formatStat(statData.fmt, value) })
		end
	end

	return #costs > 0 and costs or nil
end

-- The socket groups of PoB's skills tab: each gem with its level and quality
-- (and the level gear raises it to), the active skills with their costs, and
-- the Spirit the group reserves.
local function sheetSkillGroups()
	local groups = {}

	for index, group in ipairs(build.skillsTab.socketGroupList) do
		local gems, skills, spirit = {}, {}, 0

		for _, gem in ipairs(group.gemList) do
			local effect = gem.displayEffect or gem
			local grantedEffect = gem.gemData and gem.gemData.grantedEffect

			table.insert(gems, {
				name = gem.gemData and gem.gemData.name or gem.nameSpec,
				level = gem.level,
				quality = gem.quality,
				effectiveLevel = effect.level ~= gem.level and effect.level or nil,
				support = grantedEffect and grantedEffect.support or false,
				enabled = gem.enabled and true or false,
			})
		end

		for skillIndex, activeSkill in ipairs(group.displaySkillList or {}) do
			spirit = spirit + (activeSkill.skillData.SpiritReservedBase or 0)
			table.insert(skills, {
				name = build.calcsTab.calcs.getActiveSkillDisplayName(activeSkill),
				main = skillIndex == (group.mainActiveSkill or 1),
				costs = skillCosts(activeSkill),
			})
		end

		-- "Set 2" for a group used with one weapon set; with every set, or with
		-- two of three, PoB's label names no single set.
		local weaponSets = build.skillsTab:GetSocketGroupWeaponSetLabel(group)

		table.insert(groups, {
			label = group.displayLabel or group.label or "",
			enabled = group.enabled and true or false,
			main = index == build.mainSocketGroup,
			slot = group.slot,
			grantedBy = grantedBy(group),
			weaponSet = tonumber(weaponSets:match("^Set (%d)$")),
			spirit = spirit,
			gems = #gems > 0 and gems or nil,
			skills = #skills > 0 and skills or nil,
		})
	end

	return #groups > 0 and groups or nil
end

-- The allocated keystones and notables, and the ascendancy's notables. The
-- points are the ones PoB's top bar shows: passives, each weapon set's
-- passives and ascendancy passives, used and at most, with the level PoB
-- estimates the passives need.
local function sheetPassives()
	local passives = { keystones = {}, notables = {}, ascendancy = {} }

	for id, node in pairs(build.spec.allocNodes) do
		local list = node.type == "Keystone" and passives.keystones
			or node.type == "Notable" and (node.ascendancyName and passives.ascendancy or passives.notables)

		if list then
			table.insert(list, { id = id, name = node.dn, weaponSet = (node.allocMode or 0) > 0 and node.allocMode or nil })
		end
	end

	for kind, list in pairs(passives) do
		table.sort(list, function(a, b) return a.name < b.name end)
		passives[kind] = #list > 0 and list or nil
	end

	local display = build.controls.pointDisplay
	local points = {}

	for used, max in stripColors(display.str or ""):gmatch("(%d+) / (%d+)") do
		table.insert(points, { used = tonumber(used), max = tonumber(max) })
	end

	-- The passives first and the ascendancy last, with a pair for each weapon
	-- set the build has between them.
	if #points >= 4 then
		passives.points = points[1]
		passives.weaponSetPoints = { unpack(points, 2, #points - 1) }
		passives.ascendancyPoints = points[#points]
	end

	passives.requiredLevel = tonumber((display.req or ""):match("Required Level: (%d+)"))
	return passives
end

-- The config values the build sets away from PoB's defaults, in the config
-- tab's order and sections, and its enabled custom modifiers.
local function sheetConfig()
	local configTab = build.configTab
	local config, seen, section = {}, {}, nil

	for _, option in ipairs(configOptions) do
		section = option.section or section
		local value = option.var and configTab.input[option.var]

		-- One option is listed twice.
		if value ~= nil and not seen[option.var] and value ~= configTab:GetDefaultState(option.var, type(value)) then
			seen[option.var] = true
			local choice

			for _, entry in ipairs(option.list or {}) do
				local label = stripColors(entry.label)

				if entry.val == value and label ~= value then
					choice = label
				end
			end

			table.insert(config, {
				section = section,
				var = option.var,
				label = (stripColors(option.label or option.var):gsub(":$", "")),
				value = value,
				choice = choice,
			})
		end
	end

	for _, block in ipairs(configTab.configSets[configTab.activeConfigSetId].customModsList or {}) do
		if block.enabled and (block.text or "") ~= "" then
			table.insert(config, { section = "Custom Modifiers", label = block.title, value = block.text })
		end
	end

	return #config > 0 and config or nil
end

-- What the build has, as PoB shows it: the items with the text whatif takes
-- back, the skills, the passives, the config it sets and PoB's warnings.
function poe2.sheet()
	-- This also fills PoB's warnings and the points in its top bar.
	build:RefreshStatList()
	local items, jewels = sheetItems()
	local warnings = {}

	for _, line in ipairs(build.controls.warnings.lines) do
		table.insert(warnings, stripColors(line))
	end

	return {
		build = poe2.info(),
		items = #items > 0 and items or nil,
		jewels = #jewels > 0 and jewels or nil,
		tattoos = sheetTattoos(),
		skillGroups = sheetSkillGroups(),
		passives = sheetPassives(),
		config = sheetConfig(),
		warnings = #warnings > 0 and warnings or nil,
	}
end

-- Trade searches -------------------------------------------------------------

local tradeHelpers = LoadModule("Classes/TradeHelpers")
local dkjson = require("dkjson")

-- What each ranking weighs, in PoB's trade weight terms: PoB's own default
-- for balanced, with EHP without Runic Ward, as rankings count it.
local tradeStatWeights = {
	balanced = { { stat = "FullDPS", weightMult = 1 }, { stat = "TotalEHPWithoutWard", weightMult = 0.5 } },
	dps = { { stat = "FullDPS", weightMult = 1 } },
	ehp = { { stat = "TotalEHPWithoutWard", weightMult = 1 } },
}

-- The listing statuses PoB's generator knows, by its index.
local tradeStatuses = { securable = 1, available = 2, onlineleague = 3, online = 4, any = 5 }

-- Trade site stats whose text has all the words (of one kind, or of any), best
-- first: texts with the words as one phrase, then pseudo totals, explicit,
-- implicit and other mods; within those, the shortest text is the most
-- specific.
local tradeStatRank = { pseudo = 0, explicit = 1, implicit = 2 }

local function findTradeStats(words, kind)
	local phrase = table.concat(words, " ")
	local matches = {}

	for _, category in ipairs(tradeHelpers.getTradeStats()) do
		if not kind or category.id == kind then
			for _, entry in ipairs(category.entries) do
				local text = entry.text:lower()
				local found = true

				for _, word in ipairs(words) do
					found = found and text:find(word, 1, true) ~= nil
				end

				if found then
					table.insert(matches, {
						id = entry.id,
						text = entry.text,
						kind = category.id,
						phrase = text:find(phrase, 1, true) ~= nil,
						rank = tradeStatRank[category.id] or 3,
					})
				end
			end
		end
	end

	table.sort(matches, function(a, b)
		if a.phrase ~= b.phrase then
			return a.phrase
		end

		if a.rank ~= b.rank then
			return a.rank < b.rank
		end

		if #a.text ~= #b.text then
			return #a.text < #b.text
		end

		return a.id < b.id
	end)

	for _, match in ipairs(matches) do
		match.phrase = nil
		match.rank = nil
	end

	return matches
end

-- Trade site stats matching words. A first word naming a kind (pseudo,
-- explicit, implicit, desecrated, ...) keeps to that kind, unless nothing
-- there matches: "crafted modifiers" is still the pseudo count of crafted
-- mods.
local function findTradeStatsOfKind(words)
	if #words > 1 then
		for _, category in ipairs(tradeHelpers.getTradeStats()) do
			if words[1] == category.id or words[1] == category.label:lower() then
				local matches = findTradeStats({ select(2, unpack(words)) }, category.id)

				if #matches > 0 then
					return matches
				end
			end
		end
	end

	return findTradeStats(words)
end

-- The site words many stats one way only and rolls the other way as a
-- negative value: "#% increased Charges per use" is -20 for a 20% reduction.
-- These are its opposite words, as phrasing rather than game data.
local tradeStatOpposites = {
	increased = "reduced",
	reduced = "increased",
	more = "less",
	less = "more",
	faster = "slower",
	slower = "faster",
	higher = "lower",
	lower = "higher",
	longer = "shorter",
	shorter = "longer",
}

-- Trade site stats matching an id, or a text by its words. A text that finds
-- nothing is tried with its opposite words, and those stats are `negated`:
-- the text's values are theirs with the sign flipped.
function poe2.tradeStats(query)
	for _, category in ipairs(tradeHelpers.getTradeStats()) do
		for _, entry in ipairs(category.entries) do
			if entry.id == query then
				return { { id = entry.id, text = entry.text, kind = category.id } }
			end
		end
	end

	local words, opposites, swapped = {}, {}, false

	for word in query:lower():gmatch("%S+") do
		table.insert(words, word)
		table.insert(opposites, tradeStatOpposites[word] or word)
		swapped = swapped or tradeStatOpposites[word] ~= nil
	end

	if #words == 0 then
		return {}
	end

	local matches = findTradeStatsOfKind(words)

	if #matches > 0 or not swapped then
		return matches
	end

	matches = findTradeStatsOfKind(opposites)

	for _, match in ipairs(matches) do
		match.negated = true
	end

	return matches
end

local function tradeStatText(id)
	for _, category in ipairs(tradeHelpers.getTradeStats()) do
		for _, entry in ipairs(category.entries) do
			if entry.id == id then
				return entry.text
			end
		end
	end
end

-- The slot a trade search (or `uniques-for`) calculates in. `jewel` picks an
-- allocated jewel socket that has no jewel; a socket holds a jewel only when
-- allocated.
function poe2.tradeSlot(slotName)
	local sockets = {}

	for nodeId, socket in pairs(build.itemsTab.sockets) do
		if build.spec.allocNodes[nodeId] then
			table.insert(sockets, socket)
		end
	end

	table.sort(sockets, function(a, b)
		return a.nodeId < b.nodeId
	end)

	if slotName:lower() == "jewel" then
		local filled = {}

		for _, socket in ipairs(sockets) do
			local jewel = build.itemsTab.items[socket.selItemId]

			if not jewel then
				return socket.slotName
			end

			table.insert(filled, socket.slotName .. " (" .. jewel.name .. ")")
		end

		if #filled == 0 then
			error("the build has no allocated jewel socket", 0)
		end

		error("every allocated jewel socket has a jewel; name one: " .. table.concat(filled, ", "), 0)
	end

	local name, slot = findSlot(slotName)

	if slot.nodeId and not build.spec.allocNodes[slot.nodeId] then
		error(name .. " is not allocated", 0)
	end

	return name
end

-- The Spirit the item in a slot gives the build, calculated with the slot
-- emptied, and how items for the slot can have Spirit: amulets and body
-- armours as a mod, sceptres as a property of the base. For trade searches of
-- a build short on Spirit, with its smallest reservation, as dropping that
-- skill lowers the Spirit a new item needs.
function poe2.slotSpirit(slotName)
	local name, slot = findSlot(slotName)
	local item = build.itemsTab.items[slot.selItemId]
	local calcFunc, baseOutput = build.calcsTab:GetMiscCalculator()
	local without = calcFunc({ repSlotName = name })
	local kind = item and item.base and item.base.type
	local shortfall = spiritShortfall()

	return {
		spirit = (baseOutput.Spirit or 0) - (without.Spirit or 0),
		rolls = (kind == "Amulet" or kind == "Body Armour") and "mod" or kind == "Sceptre" and "property" or nil,
		smallest = shortfall and shortfall.skills[#shortfall.skills],
	}
end

-- The share of its main defence a search that lowers PoB's minimum weight
-- requires of a new item. Half keeps out the items that give it up for what
-- the search asks instead (Spirit), which the weighted sum would not, while
-- items that make up the rest elsewhere still match.
local defenceKept = 0.5

-- The defence the item in a slot gives the build most of, as a share of the
-- build's total with the slot emptied: energy shield, armour, evasion or
-- life, when at least a tenth. As a need (see `slotNeeds`): half the item's
-- own number, which the trade site's filter (or its life stat) tests, and the
-- max hit problem trade listings that lose it get (see `evaluateListings`).
local function mainDefence(item, baseOutput, without)
	if not item then
		return nil
	end

	local main, mainShare

	for _, defence in ipairs({
		{ stat = "EnergyShield", id = "es", name = "energy shield" },
		{ stat = "Armour", id = "ar", name = "armour" },
		{ stat = "Evasion", id = "ev", name = "evasion" },
		{ stat = "Life", id = "maximum life", name = "life" },
	}) do
		local total = baseOutput[defence.stat] or 0
		local share = total > 0 and (total - (without[defence.stat] or 0)) / total or 0

		if share >= 0.1 and (not main or share > mainShare) then
			main, mainShare = defence, share
		end
	end

	if not main then
		return nil
	end

	local own = 0

	if main.stat == "Life" then
		for _, mod in ipairs(itemMods(item) or {}) do
			if mod.name == "Life" and mod.type == "BASE" and #mod == 0 then
				own = own + mod.value
			end
		end
	else
		own = (item.armourData or {})[main.stat] or 0
	end

	if own <= 0 then
		return nil
	end

	return {
		stat = main.id,
		value = math.floor(own * defenceKept),
		reason = string.format("half its %d %s, which give %d%% of the build's", own, main.name,
			math.floor(mainShare * 100 + 0.5)),
		problem = "lowest max hit falls by more than",
		filter = main.stat ~= "Life",
		defence = true,
	}
end

-- What the build needs from the item in a slot, calculated with the slot
-- emptied: an attribute a gem or item needs, Spirit for the reservations, a
-- capped resistance, its main defence (see `mainDefence`) and the boots'
-- movement speed, each with how much a new item must give and the
-- problem text a listing without it gets (see problems). For a trade
-- search's hint on the listings it rejected.
function poe2.slotNeeds(slotName)
	local name, slot = findSlot(slotName)
	local item = build.itemsTab.items[slot.selItemId]
	local calcFunc, baseOutput = build.calcsTab:GetMiscCalculator()
	local without = calcFunc({ repSlotName = name })
	local needs = {}

	for _, attr in ipairs({ "Str", "Dex", "Int" }) do
		local required, has = without["Req" .. attr] or 0, without[attr] or 0

		if required > has and (baseOutput["Req" .. attr] or 0) <= (baseOutput[attr] or 0) then
			local source = without["Req" .. attr .. "Item"] or {}
			local by = source.sourceItem and source.sourceItem.name
				or source.sourceGem and source.sourceGem.nameSpec
				or "the support gems"
			table.insert(needs, {
				stat = attributeNames[attr]:lower(),
				value = math.ceil(required - has),
				reason = string.format("%s %s %d %s, the build has %d without it",
					by, by == "the support gems" and "need" or "needs", required, attributeNames[attr], has),
				problem = attributeNames[attr] .. ", the build would have",
			})
		end
	end

	-- A build already short on Spirit has its search require it on its own.
	if (without.SpiritUnreserved or 0) < 0 and (baseOutput.SpiritUnreserved or 0) >= 0 then
		local kind = item and item.base and item.base.type
		table.insert(needs, {
			stat = "spirit",
			value = math.ceil(-without.SpiritUnreserved),
			reason = string.format("the skills reserve %d Spirit, the build has %d without it",
				(without.Spirit or 0) - without.SpiritUnreserved, without.Spirit or 0),
			problem = "Spirit than the build has",
			filter = kind == "Sceptre",
		})
	end

	for _, elem in ipairs({ "Fire", "Cold", "Lightning", "Chaos" }) do
		local key = "Missing" .. elem .. "Resist"

		if (baseOutput[key] or 0) == 0 and (without[key] or 0) > 0 then
			table.insert(needs, {
				stat = elem:lower() .. " resistance",
				value = math.ceil(without[key]),
				reason = string.format("%s resistance is capped, %d%% short without it", elem, without[key]),
				problem = elem .. " resistance falls below its cap",
			})
		end
	end

	local defence = mainDefence(item, baseOutput, without)

	if defence then
		table.insert(needs, defence)
	end

	-- Boots keep their movement speed, which PoB gives no weight.
	local speed = 0

	if name == "Boots" and item then
		for _, mod in ipairs(itemMods(item) or {}) do
			if mod.name == "MovementSpeed" and mod.type == "INC" and #mod == 0 then
				speed = speed + mod.value
			end
		end
	end

	if speed > 0 then
		table.insert(needs, {
			stat = "movement speed",
			value = speed,
			reason = string.format("their %d%% increased Movement Speed", speed),
			problem = "loses movement speed",
		})
	end

	-- An empty table would reach Rust as a map, not an empty list.
	return #needs > 0 and needs or nil
end

-- A unique by its exact name, with its base, for a trade search by name.
function poe2.findUnique(query)
	for _, list in pairs(data.uniques) do
		for _, raw in ipairs(list) do
			if raw:match("^[^\n]+"):lower() == query:lower() then
				local item = new("Item"):Item(raw)
				return { name = item.title, base = item.baseName }
			end
		end
	end

	error("no unique named '" .. query .. "'", 0)
end

-- A weighted trade search for a slot, generated by PoB's own trade query
-- generator: each stat's weight is what PoB calculates it is worth to the
-- build, most important first. Prices are capped in exalted orb equivalents.
-- The Rust side adds the user's own stat groups, filters and sort.
function poe2.tradeQuery(request)
	local name, slot = findSlot(request.slot)

	-- Without an item, PoB cannot tell which item category to search. An
	-- empty jewel socket is searched for jewels of the requested type.
	if not slot.nodeId and (slot.selItemId or 0) == 0 then
		error("nothing is equipped in " .. name, 0)
	end

	local status = tradeStatuses[request.status]
	local weights = tradeStatWeights[request.by]

	if not status or not weights then
		error("unknown status or ranking", 0)
	end

	local generator = new("TradeQueryGenerator"):TradeQueryGenerator({ itemsTab = build.itemsTab })
	local generated = {}
	generator.requesterCallback = function(_, query, err)
		generated.query, generated.err = query, err
	end
	generator.requesterContext = {}
	generator.tradeTypeIndex = status
	generator:StartQuery(slot, {
		statWeights = weights,
		maxPrice = request.maxExalted,
		maxLevel = build.characterLevel,
		includeCorrupted = true,
		includeMirrored = false,
		jewelType = request.jewelType,
	})

	-- The generator is a coroutine PoB steps once per frame.
	while generator.calcContext.co do
		generator:OnFrame()
	end

	if generated.err then
		error(generated.err, 0)
	end

	if not generated.query then
		error("PoB cannot generate a trade search for " .. name, 0)
	end

	-- PoB weighs more stats than fit within the site's limit on how complex a
	-- search can be, and leaves the least important out of the query.
	local weightList = {}

	for _, filter in ipairs(generated.query.stats[1].filters) do
		table.insert(weightList, { id = filter.id, text = tradeStatText(filter.id), weight = filter.value.weight })
	end

	-- PoB generates the search's filters alone, as its trade links carry
	-- them. The search endpoint takes them as `query`, sorted by the weighted
	-- sum, which is how PoB itself posts them.
	local query = dkjson.encode({ query = generated.query, sort = { ["statgroup.0"] = "desc" } })

	-- The build's attributes, which listings' requirements are capped at, as
	-- an item's own attributes never meet its requirements. Under any such
	-- cap the site leaves out items with no attribute requirement at all, so
	-- only for slots whose item has one (weapons and armour, not jewellery).
	local item = build.itemsTab.items[slot.selItemId]
	local requires = item and item.requirements or {}
	local attributes

	if (requires.str or 0) + (requires.dex or 0) + (requires.int or 0) > 0 then
		local output = build.calcsTab.mainOutput
		attributes = {
			str = math.floor(output.Str or 0),
			dex = math.floor(output.Dex or 0),
			int = math.floor(output.Int or 0),
		}
	end

	return { slot = name, query = query, weights = weightList, attributes = attributes }
end

-- Crafting --------------------------------------------------------------------

-- The config option that sets a condition a mod depends on, as PoB's config
-- tab names them.
local function conditionOption(var)
	for _, option in ipairs(configOptions) do
		if option.var == "condition" .. var then
			return option
		end
	end
end

-- How PoB reads a mod line, and what of it PoB does not count: text it
-- cannot parse, and conditions the config leaves off.
local function modReading(line)
	local modList, extra = modLib.parseMod(line)
	local reads, notes = {}, {}

	if extra then
		table.insert(notes, string.format("PoB does not read \"%s\" in \"%s\"", extra:match("^%s*(.-)%s*$"), line))
	end

	if not modList or #modList == 0 then
		table.insert(notes, string.format("PoB does not read \"%s\" at all", line))
	end

	for _, mod in ipairs(modList or {}) do
		local text = mod.name .. " (" .. mod.type:lower() .. (type(mod.value) == "number" and (" " .. formatKept(mod.value)) or "") .. ")"

		for _, tag in ipairs(mod) do
			if tag.type == "Condition" and tag.var then
				local option = conditionOption(tag.var)

				if option then
					local value = build.configTab.input[option.var]
					local on = value ~= nil and value ~= false and value ~= 0
					local label = stripColors(option.label):gsub("[:?]%s*$", "")
					text = text .. string.format(" while \"%s\" is %s in the config", label, on and "on" or "off")

					if not on then
						table.insert(notes, string.format("counts only with \"%s\" on in PoB's config: add --config \"%s=true\"", label, option.var))
					end
				else
					text = text .. " while " .. (tag.neg and "not " or "") .. tag.var
				end
			end
		end

		table.insert(reads, text)
	end

	return reads, notes
end

-- The order in which a mod's weight keys decide, as words: the first key a
-- base has sets its weight.
local function weightRule(mod)
	local on, off = {}, {}

	for i, key in ipairs(mod.weightKey or {}) do
		if key == "default" then
			break
		end

		table.insert((mod.weightVal[i] or 0) > 0 and on or off, key)
	end

	if #on == 0 then
		return nil
	end

	return table.concat(on, ", ") .. (#off > 0 and (" bases, except " .. table.concat(off, ", ")) or " bases")
end

-- The bases of the item's kind that can roll a mod. Staves and quarterstaves
-- share a type; armour's subtype is its defences. PoB keys the bases by
-- their id in the game, and several can share the name the trade site
-- searches by.
local function basesFor(item, mod)
	local rolls, names, count = {}, {}, 0

	for _, base in pairs(data.itemBases) do
		local kind = base.type == item.base.type and (item.base.type ~= "Staff" or base.subType == item.base.subType)

		if kind and not base.hidden then
			if rolls[base.name] == nil then
				rolls[base.name] = false
				count = count + 1
			end

			if not rolls[base.name] and item.GetModSpawnWeight({ base = base }, mod) > 0 then
				rolls[base.name] = true
				table.insert(names, base.name)
			end
		end
	end

	table.sort(names)
	return names, count
end

-- The least a mod line rolls, as the trade site values the line: the low
-- end of its range, the average of them for several ("Adds (3-5) to (8-12)"),
-- or its one fixed number.
local function lowestRoll(line)
	local lows = {}
	local rest = line:gsub("%((%d+%.?%d*)%-(%d+%.?%d*)%)", function(low, high)
		table.insert(lows, math.min(tonumber(low), tonumber(high)))
		return "#"
	end)

	if #lows == 0 then
		for number in rest:gmatch("%d+%.?%d*") do
			table.insert(lows, tonumber(number))
		end

		if #lows ~= 1 then
			return nil
		end
	end

	local sum = 0

	for _, low in ipairs(lows) do
		sum = sum + low
	end

	return sum / #lows
end

-- The trade site stat for a mod, on the line that matched the text, and the
-- least that line rolls.
local function modTradeStat(mod, kind, query)
	local fallback

	for hash, lines in pairs(mod.tradeHashes or {}) do
		local id = kind .. ".stat_" .. hash

		if tradeStatText(id) then
			for _, line in ipairs(lines) do
				if contains(line, query) then
					return id, lowestRoll(line)
				end
			end

			fallback = fallback or id
		end
	end

	return fallback
end

-- Every source of a mod whose text has the query, for the item in a slot:
-- regular tiers, essences, desecration, corruption and runes, all from PoB's
-- data. Each says whether the equipped item can take it and which bases of
-- its kind can roll it. For the ones the item gains as an affix, it also says
-- what adding it at a middle roll is worth in PoB and how PoB reads it.
function poe2.craft(slotName, query)
	local name, slot = findSlot(slotName)
	local item = build.itemsTab.items[slot.selItemId] or error("nothing is equipped in " .. name, 0)
	local itemLevel = item.itemLevel or 100
	local use = affixUse(item)
	local unique = item.rarity == "UNIQUE" or item.rarity == "RELIC"
	local locked = lockedBy(item)
	local calcFunc, baseOutput = build.calcsTab:GetMiscCalculator()
	local raw = item:BuildRaw()
	local sources = {}

	local function matches(lines)
		for _, line in ipairs(lines) do
			if contains(line, query) then
				return true
			end
		end

		return false
	end

	local function lines(mod)
		local list = {}

		for _, line in ipairs(mod) do
			table.insert(list, line)
		end

		return list
	end

	-- Why the item cannot gain a mod as an affix.
	local function affixProblems(mod, affix, checkLevel)
		local why = {}

		if unique then
			table.insert(why, "it is unique")
		end

		if locked then
			table.insert(why, "it is " .. locked)
		end

		if mod.weightKey and #mod.weightKey > 0 and item:GetModSpawnWeight(mod) == 0 then
			table.insert(why, "its base cannot roll it")
		end

		if checkLevel and (mod.level or 0) > itemLevel then
			table.insert(why, string.format("it needs item level %d, the item is %d", mod.level, itemLevel))
		end

		if use.used.Prefix[mod.group] or use.used.Suffix[mod.group] then
			table.insert(why, "it has a mod of this group already")
		elseif use.free[affix] == 0 then
			table.insert(why, "it has no free " .. affix:lower())
		end

		return why
	end

	-- What adding the mod at a middle roll is worth, and how PoB reads it.
	local function value(mod, desecrated)
		local testItem = new("Item"):Item(raw)
		local reads, notes = {}, {}

		for _, line in ipairs(mod) do
			local rolled = itemLib.applyRange(line, 0.5)
			table.insert(testItem.explicitModLines, { line = rolled, custom = true, desecrated = desecrated })
			local lineReads, lineNotes = modReading(rolled)

			for _, text in ipairs(lineReads) do
				table.insert(reads, text)
			end

			for _, text in ipairs(lineNotes) do
				table.insert(notes, text)
			end
		end

		testItem:BuildAndParseRaw()
		local output = calcFunc({ repSlotName = name, repItem = testItem })
		local result = impact(baseOutput, output, 0)
		local changes = compare(baseOutput, output)

		if #changes == 0 then
			table.insert(notes, "PoB shows no stat change from it for this build")
		end

		-- Empty tables would reach Rust as maps, not empty lists.
		result.changes = #changes > 0 and changes or nil
		result.reads = #reads > 0 and reads or nil
		result.notes = #notes > 0 and notes or nil
		return result
	end

	local function add(source)
		source.canTake = #source.whyNot == 0
		source.whyNot = #source.whyNot > 0 and source.whyNot or nil
		source.bases = source.bases and #source.bases > 0 and source.bases or nil
		table.insert(sources, source)
	end

	-- Regular tiers, ranked by level within their group, with a value for the
	-- best tier the item level allows (or the lowest when none is).
	local groups = {}

	for modId, mod in pairs(use.rollable) do
		if matches(mod) then
			local key = mod.type .. ":" .. mod.group
			groups[key] = groups[key] or {}
			table.insert(groups[key], { id = modId, mod = mod })
		end
	end

	for _, tiers in pairs(groups) do
		table.sort(tiers, function(a, b) return a.mod.level > b.mod.level end)
		local valued = #tiers

		for index, tier in ipairs(tiers) do
			if tier.mod.level <= itemLevel then
				valued = index
				break
			end
		end

		for index, tier in ipairs(tiers) do
			local mod = tier.mod
			local bases, baseCount = basesFor(item, mod)
			local tradeStat, tradeMin = modTradeStat(mod, "explicit", query)
			add({
				kind = "tier", id = tier.id, affix = mod.type, name = mod.affix, group = mod.group,
				level = mod.level, tier = index, tiers = #tiers, lines = lines(mod), rule = weightRule(mod),
				bases = bases, baseCount = baseCount,
				tradeStat = tradeStat, tradeMin = tradeMin,
				whyNot = affixProblems(mod, mod.type, true),
				value = index == valued and value(mod) or nil,
			})
		end
	end

	for _, essence in pairs(data.essences) do
		local modId = essence.mods[essenceItemType(item)]
		local mod = modId and (item.affixes[modId] or data.itemMods.Exclusive[modId])

		if mod and matches(mod) then
			-- PoB's crafting list calls an essence's own mod without a type a suffix.
			local affix = mod.type or "Suffix"
			local tradeStat, tradeMin = modTradeStat(mod, "explicit", query)
			add({
				kind = "essence", source = essence.name, id = modId, affix = affix, name = mod.affix ~= "" and mod.affix or nil,
				group = mod.group, level = essence.tierLevel, lines = lines(mod),
				tradeStat = tradeStat, tradeMin = tradeMin,
				whyNot = affixProblems(mod, affix, false),
				value = value(mod),
			})
		end
	end

	for modId, mod in pairs(data.itemMods.Desecrated) do
		if isDesecratedMod(mod) and matches(mod) then
			local bases, baseCount = basesFor(item, mod)

			-- Mods for other kinds of item roll on none of these bases.
			if #bases > 0 then
				local tradeStat, tradeMin = modTradeStat(mod, "desecrated", query)
				add({
					kind = "desecrated", source = desecratedLord(mod), id = modId, affix = mod.type, name = mod.affix,
					group = mod.group, level = mod.level, lines = lines(mod), rule = weightRule(mod),
					bases = bases, baseCount = baseCount,
					tradeStat = tradeStat, tradeMin = tradeMin,
					whyNot = affixProblems(mod, mod.type, true),
					value = value(mod, true),
				})
			end
		end
	end

	for modId, mod in pairs(data.itemMods.Corruption) do
		if mod.type == "Corrupted" and matches(mod) then
			local bases, baseCount = basesFor(item, mod)

			if #bases > 0 then
				local why = {}

				if locked then
					table.insert(why, "it is " .. locked)
				end

				if item:GetModSpawnWeight(mod) == 0 then
					table.insert(why, "its base cannot roll it")
				end

				add({
					kind = "corruption", id = modId, level = mod.level, lines = lines(mod), rule = weightRule(mod),
					bases = bases, baseCount = baseCount, tradeStat = modTradeStat(mod, "implicit", query),
					whyNot = why,
				})
			end
		end
	end

	for _, rune in ipairs(build.itemsTab:GetValidRunesForItem(item)) do
		-- Most runes share their Bonded lines, which only some builds get.
		local own = {}

		for _, line in ipairs(rune.lines) do
			if not line:match("^Bonded: ") then
				table.insert(own, line)
			end
		end

		if rune.name ~= "None" and matches(own) then
			local sockets = math.max(item.itemSocketCount or 0, #item.runes)
			add({
				kind = "rune", source = rune.name, id = rune.name, level = rune.req ~= 0 and rune.req or nil, lines = rune.lines,
				whyNot = sockets == 0 and { "it has no socket" } or {},
			})
		end
	end

	local kindOrder = { tier = 1, essence = 2, desecrated = 3, corruption = 4, rune = 5 }

	table.sort(sources, function(a, b)
		if a.kind ~= b.kind then
			return kindOrder[a.kind] < kindOrder[b.kind]
		end

		if (a.group or "") ~= (b.group or "") then
			return (a.group or "") < (b.group or "")
		end

		return (a.level or 0) > (b.level or 0)
	end)

	return {
		slot = name,
		item = item.name,
		base = item.baseName,
		rarity = item.rarity,
		itemLevel = itemLevel,
		locked = locked or nil,
		fistsOfStone = use.fistsOfStone,
		freePrefixes = use.free.Prefix,
		freeSuffixes = use.free.Suffix,
		category = (tradeHelpers.getTradeCategory(name, item)),
		sources = #sources > 0 and sources or nil,
	}
end

-- Price checks ----------------------------------------------------------------

local buySimilar = LoadModule("Classes/CompareBuySimilar")

-- The slot whose trade category an item is searched in.
local function priceSlot(item)
	local itemType = item.type

	if itemType == "Ring" then
		return "Ring 1"
	elseif itemType == "Jewel" then
		return item.base.subType == "Charm" and "Charm 1" or "Jewel"
	elseif itemType == "Charm" then
		return "Charm 1"
	elseif itemType == "Flask" then
		return item.base.subType == "Mana" and "Flask 2" or "Flask 1"
	end

	for _, slotName in ipairs({ "Body Armour", "Helmet", "Gloves", "Boots", "Amulet", "Belt" }) do
		if itemType == slotName then
			return slotName
		end
	end

	return "Weapon 1"
end

-- A mod line with every number and range replaced by #, and its ranges in
-- order (a fixed number is a range of one value).
local function rangeTemplate(line)
	local ranges, i = {}, 1

	while true do
		local rangeStart, rangeEnd, low, high = line:find("%((%d+%.?%d*)%-(%d+%.?%d*)%)", i)
		local numberStart, numberEnd, number = line:find("(%d+%.?%d*)", i)

		if not numberStart then
			break
		end

		if rangeStart and rangeStart < numberStart then
			table.insert(ranges, { tonumber(low), tonumber(high) })
			i = rangeEnd + 1
		else
			table.insert(ranges, { tonumber(number), tonumber(number) })
			i = numberEnd + 1
		end
	end

	local template = line:gsub("%((%d+%.?%d*)%-(%d+%.?%d*)%)", "#"):gsub("%d+%.?%d*", "#")
	return template, ranges
end

-- How high a line rolled within a mod line's ranges (0 to 1), or nil when it
-- is not that mod line.
local function rollWithin(itemLine, modLine)
	local itemTemplate, values = rangeTemplate(itemLine)
	local modTemplate, ranges = rangeTemplate(modLine)

	if itemTemplate ~= modTemplate or #values ~= #ranges then
		return nil
	end

	local roll = 0.5

	for index, range in ipairs(ranges) do
		local low, high = math.min(range[1], range[2]), math.max(range[1], range[2])
		local value = values[index][1]

		if value < low or value > high then
			return nil
		end

		if high > low then
			roll = (value - low) / (high - low)
		end
	end

	return roll
end

-- A mod line with its ranges rolled at `roll` (0 to 1).
local function rollLine(line, roll)
	return (line:gsub("%((%d+%.?%d*)%-(%d+%.?%d*)%)", function(low, high)
		local value = tonumber(low) + roll * (tonumber(high) - tonumber(low))
		local whole = not low:find("%.") and not high:find("%.")
		return whole and tostring(math.floor(value + 0.5)) or string.format("%.1f", value)
	end))
end

-- The Martial Artist's Fists of Stone turns equipped gloves into Fists of
-- Stone and each explicit mod into a HandWraps version of it. The gloves are
-- listed as they were, so each HandWraps mod is matched by its lines and
-- values, and replaced by the mod it came from (HandWrapsFireResist4 from
-- FireResist4), rolled as high within its range. Several mods can become the
-- same HandWraps lines; those cannot be traced back.
untransformFistsOfStone = function(item)
	local lines = {}

	for _, list in ipairs({ item.implicitModLines, item.explicitModLines }) do
		for _, modLine in ipairs(list) do
			table.insert(lines, modLine.line)
		end
	end

	local matches = {}

	for modId, mod in pairs(data.itemMods.Item) do
		if modId:match("^HandWraps") then
			local used, roll = {}, nil

			for _, modLine in ipairs(mod) do
				local found

				for index, line in ipairs(lines) do
					local lineRoll = not used[index] and rollWithin(line, modLine)

					if lineRoll then
						found = index
						roll = roll or lineRoll
						break
					end
				end

				if not found then
					used = nil
					break
				end

				used[found] = true
			end

			if used then
				local indices = {}

				for index in pairs(used) do
					table.insert(indices, index)
				end

				table.sort(indices)
				local key = table.concat(indices, ",")
				matches[key] = matches[key] or { indices = indices, origins = {} }
				matches[key].origins[modId:gsub("^HandWraps", "")] = roll
			end
		end
	end

	local ordered = {}

	for _, match in pairs(matches) do
		table.insert(ordered, match)
	end

	-- Mods with more lines first, so a two-line mod is not split up.
	table.sort(ordered, function(a, b)
		if #a.indices ~= #b.indices then
			return #a.indices > #b.indices
		end

		return a.indices[1] < b.indices[1]
	end)

	local taken, original, untraced = {}, {}, {}

	for _, match in ipairs(ordered) do
		local free = true

		for _, index in ipairs(match.indices) do
			free = free and not taken[index]
		end

		if free then
			local groups, originId, roll = {}, nil, nil

			for id, idRoll in pairs(match.origins) do
				groups[(id:gsub("%d+$", ""))] = true
				originId, roll = id, idRoll
			end

			local count = 0

			for _ in pairs(groups) do
				count = count + 1
			end

			local origin = count == 1 and data.itemMods.Item[originId]

			for _, index in ipairs(match.indices) do
				taken[index] = true

				if not origin then
					table.insert(untraced, lines[index])
				end
			end

			if origin then
				for _, modLine in ipairs(origin) do
					table.insert(original, rollLine(modLine, roll))
				end
			end
		end
	end

	return original, untraced
end

-- Each explicit mod line's mod, and its tier among the mods of its kind that
-- can roll on the item's base, 1 being the best: the line (with the other
-- lines of its mod) is matched to a mod by text and values, and ranked by
-- level within its group. Desecrated lines come from the desecrated mods, and
-- crafted lines from mods that cannot roll, which have no tier. Keyed by the
-- line as shown, with the value its tier's weakest roll has on the trade site;
-- lines PoB has no mod for only say whether they are crafted.
local function modTiers(item)
	local lines, tiers = {}, {}

	for _, modLine in ipairs(item.explicitModLines) do
		local shown = itemLib.formatModLine(modLine)

		if shown then
			local line = { text = stripColors(shown), crafted = modLine.crafted or false, desecrated = modLine.desecrated or false }
			table.insert(lines, line)
			tiers[line.text] = { crafted = line.crafted }
		end
	end

	local levels, found = {}, {}
	-- Jewels, flasks and charms roll from mod lists of their own.
	local modLists = { Jewel = data.itemMods.Jewel, Flask = data.itemMods.Flask, Charm = data.itemMods.Charm }
	local subType = item.base.subType == "Charm" and "Charm"
	local lists = {
		{ mods = modLists[subType or item.type] or data.itemMods.Item, desecrated = false },
		{ mods = data.itemMods.Desecrated, desecrated = true },
	}

	for _, list in ipairs(lists) do
		for modId, mod in pairs(list.mods) do
			if mod.group then
				local rolls = item:GetModSpawnWeight(mod) > 0
				local key = (list.desecrated and "Desecrated:" or "") .. mod.group .. ":" .. tostring(mod.type)

				if rolls then
					levels[key] = levels[key] or {}
					table.insert(levels[key], mod.level)
				end

				local used = {}

				for _, modLine in ipairs(mod) do
					local match, roll

					for index, line in ipairs(lines) do
						local eligible = not used[index] and line.desecrated == list.desecrated and (rolls or line.crafted)
						roll = eligible and rollWithin(line.text, modLine)

						if roll then
							match = index
							break
						end
					end

					if not match then
						used = nil
						break
					end

					used[match] = { roll = roll, modLine = modLine }
				end

				for index, use in pairs(used or {}) do
					-- A mod matching more lines explains them better.
					if not found[index] or #mod > found[index].lines then
						found[index] = { id = modId, data = mod, key = key, level = mod.level, lines = #mod, rolls = rolls, roll = use.roll, modLine = use.modLine }
					end
				end
			end
		end
	end

	for index, match in pairs(found) do
		local info = tiers[lines[index].text]
		info.mod, info.modData, info.roll = match.id, match.data, match.roll
		info.lowest = select(2, tradeHelpers.findTradeHash(itemLib.applyRange(match.modLine, 0)))

		if match.rolls then
			info.tier, info.tiers = 1, #levels[match.key]

			for _, level in ipairs(levels[match.key]) do
				if level > match.level then
					info.tier = info.tier + 1
				end
			end
		end
	end

	return tiers
end

-- The skill a rare's base grants when that decides what the item is for, and
-- so its price: sceptres grant a Spirit skill, wands and staves a spell. Such
-- bases grant a skill gem with a level; skills every base of a class grants,
-- such as Spear Throw or Raise Shield, have none.
local function baseSkill(item)
	-- Bases like Absent Amulet grant one of many skills, which the base type
	-- alone doesn't search for.
	if item.base.variantList or not (item.base.implicit or ""):find("Grants Skill: Level") then
		return nil
	end

	for _, modLine in ipairs(item.implicitModLines) do
		local skill = modLine.line:match("^Grants Skill: Level %d+ (.+)$")

		if skill then
			return skill
		end
	end

	return (item.base.implicit:match("Grants Skill: Level %b() ([^\n]+)"))
end

-- What a price check searches for: a unique by name, or an item's category,
-- defences and mods, matched to trade stats the way PoB's "Buy similar" does.
local function describeForPrice(item, slotName)
	local unique = item.rarity == "UNIQUE" or item.rarity == "RELIC"
	local mods, unsearchable, defences, shownDefences = {}, {}, {}, {}
	local fistsOfStone = item.baseName:match("Fists of Stone$") ~= nil
	local searched = item
	local note
	local weapon, shownWeapon

	-- The trade site compares weapon damage and defences at 20% quality, as a
	-- buyer can raise it.
	local full = item

	if (item.quality or 0) < 20 then
		full = new("Item"):Item(item:BuildRaw())
		full.quality = 20
		full:BuildModList()
	end

	-- Attack weapons are compared by their damage, which PoB calculates.
	local function weaponStats(of)
		local stats = of.weaponData and of.weaponData[1]

		return stats and {
			physicalDps = stats.PhysicalDPS or 0,
			elementalDps = stats.ElementalDPS or 0,
			totalDps = stats.TotalDPS or 0,
			critChance = stats.CritChance or 0,
			attackRate = stats.AttackRate or 0,
		}
	end

	if not unique then
		weapon, shownWeapon = weaponStats(full), weaponStats(item)
	end

	if fistsOfStone and not unique then
		-- Search for the gloves as they were, on any base: the original base and
		-- its defences are not known.
		local original, untraced = untransformFistsOfStone(item)
		searched = new("Item"):Item("Rarity: RARE\nPrice Check\nStocky Mitts\nImplicits: 0\n" .. table.concat(original, "\n"))
		note = "Fists of Stone gloves are priced as the gloves they were, on any base, with each mod turned back into the one it came from"

		for _, line in ipairs(untraced) do
			table.insert(unsearchable, line .. " (not traceable to one original mod)")
		end
	end

	if not unique then
		local tiers = modTiers(searched)
		local entries = buySimilar.addModEntries(searched, {
			{ list = searched.enchantModLines, type = "enchant" },
			{ list = searched.implicitModLines, type = "implicit" },
			{ list = searched.explicitModLines, type = "explicit" },
		})

		for _, entry in ipairs(entries) do
			local lines, tier, modIds, crafted, lowest = {}, nil, {}, false, 0

			for _, line in ipairs(entry.formattedLines) do
				local plain = stripColors(line)
				local info = tiers[plain] or {}
				table.insert(lines, plain)
				crafted = crafted or info.crafted == true
				lowest = lowest and info.lowest and lowest + info.lowest

				-- The lines of a hybrid mod share its id, to be judged together.
				if info.mod and not isValueInArray(modIds, info.mod) then
					table.insert(modIds, info.mod)
				end

				-- An aggregated entry is as good as its best line.
				if info.tier and (not tier or info.tier < tier.tier) then
					tier = info
				end
			end

			local text = table.concat(lines, ", ")

			if #entry.tradeIds == 0 then
				table.insert(unsearchable, text)
			else
				table.insert(mods, {
					text = text,
					ids = entry.tradeIds,
					value = entry.value,
					invert = entry.invert or false,
					option = entry.isOption,
					kind = entry.type,
					tier = tier and tier.tier,
					tiers = tier and tier.tiers,
					roll = tier and tier.roll,
					lowest = lowest,
					modIds = modIds,
					crafted = crafted,
				})
			end
		end

		for key, id in pairs({ Armour = "ar", Evasion = "ev", EnergyShield = "es", Ward = "ward" }) do
			local value = not fistsOfStone and full.armourData and full.armourData[key]

			if value and value > 0 then
				defences[id] = value
				shownDefences[id] = item.armourData[key]
			end
		end
	end

	return {
		slot = slotName,
		name = item.title or item.name,
		base = item.baseName,
		-- The base to search by, when it is a real one.
		tradeBase = not fistsOfStone and item.baseName or nil,
		note = note,
		rarity = item.rarity,
		unique = unique,
		category = (tradeHelpers.getTradeCategory(slotName, item)),
		corrupted = item.corrupted or false,
		mods = mods,
		unsearchable = unsearchable,
		defences = defences,
		shownDefences = shownDefences,
		quality = item.quality or 0,
		itemLevel = item.itemLevel,
		weapon = weapon,
		shownWeapon = shownWeapon,
		baseSkill = not unique and not fistsOfStone and baseSkill(item) or nil,
	}
end

-- Build exports and trade listings carry no mod tags, and PoB scales only
-- tagged lines by a catalyst: tag each explicit line like the mod it matches,
-- with the prefix or suffix flag the beta's catalysts also read, and parse
-- the item again.
local function restoreModTags(item)
	local tiers = modTiers(item)

	for _, modLine in ipairs(item.explicitModLines) do
		local shown = itemLib.formatModLine(modLine)
		local match = shown and tiers[stripColors(shown)]
		local mod = match and match.modData

		if mod and #modLine.modTags == 0 then
			modLine.modTags = mod.modTags
			modLine.prefix = mod.type == "Prefix" or nil
			modLine.suffix = mod.type == "Suffix" or nil
		end
	end

	return new("Item"):Item(item:BuildRaw())
end

parseItem = function(text)
	local item = new("Item"):Item(text)

	if not item.base then
		error("PoB does not recognise this item; paste the full text copied in game with Ctrl+C", 0)
	end

	-- Only PoB's format names the catalyst on a line of its own and keeps the
	-- values unscaled; text copied in game shows them scaled already.
	if item.catalyst and ("\n" .. text):find("\nCatalyst: ") then
		item = restoreModTags(item)
	end

	-- Hand-typed jewels often lack the Radius line, without which a jewel
	-- affects no passives. PoB's unique of the same name has it.
	local unique = item.rarity == "UNIQUE" and item.type == "Jewel" and not item.jewelRadiusIndex
		and main.uniqueDB.list[item.name]

	if unique and unique.jewelRadiusIndex then
		item.jewelRadiusIndex = unique.jewelRadiusIndex
		item.jewelRadiusLabel = unique.jewelRadiusLabel
	end

	return item
end

-- A pasted item, described for a price check.
function poe2.priceItem(text)
	local item = parseItem(text)
	return describeForPrice(item, priceSlot(item))
end

-- Every item the build has equipped, described for price checks.
function poe2.equippedForPrice()
	local itemsTab = build.itemsTab
	itemsTab:UpdateSockets()
	local items = {}

	for _, slot in ipairs(itemsTab.orderedSlots) do
		local item = itemsTab.items[slot.selItemId]
		-- Sockets in items (Abyss-style) are priced with the item holding them.
		local inItem = slot.slotName:find("Jewel Socket") ~= nil
		local active = not slot.inactive and (slot.nodeId ~= nil or slot.shown())

		if item and item.base and active and not inItem then
			table.insert(items, describeForPrice(item, slot.slotName))
		end
	end

	return items
end

-- A fetch response with the skills its items grant as implicit lines. PoB's
-- trade window leaves a listing's `grantedSkills` out of the item text, so a
-- staff would come without its spell and a sceptre without its Spirit skill.
-- The lines are written as PoB's character import writes them. A listing
-- gone since the search is a null in `result`: decoded as dkjson's null, it
-- keeps its place, where a hole would stop the walk and the encoding.
local function withGrantedSkills(body)
	local decoded = dkjson.decode(body, 1, dkjson.null)
	local changed = false

	for _, entry in ipairs(decoded and decoded.result or {}) do
		local item = type(entry) == "table" and entry.item

		for _, skill in ipairs(item and item.grantedSkills or {}) do
			-- The value is the line's text after the label, "Level 13 Firebolt".
			local level = skill.values and skill.values[1] and skill.values[1][1]

			if skill.name and level then
				item.implicitMods = item.implicitMods or {}
				table.insert(item.implicitMods, { description = skill.name .. ": " .. level })
				changed = true
			end
		end
	end

	return changed and dkjson.encode(decoded) or body
end

-- Trade listings (the fetch responses' JSON) converted to item text the way
-- PoB's own trade window does it, with the skills the items grant.
local function tradeListings(bodies)
	local requests = new("TradeQueryRequests"):TradeQueryRequests()
	local listings = {}

	for _, body in ipairs(bodies) do
		body = withGrantedSkills(body)

		requests:FetchResultBlock("", function(items, err)
			if err then
				error(err, 0)
			end

			for _, entry in ipairs(items) do
				table.insert(listings, entry)
			end
		end)
		table.remove(requests.requestQueue.fetch).callback(body)
	end

	return listings
end

-- The item text of each listing, by listing id, for `whatif --item`. PoB
-- writes item text only for items with a rarity, so stackables such as runes
-- and currency get none.
function poe2.listingTexts(bodies)
	local texts = {}
	local items = {}

	for _, body in ipairs(bodies) do
		-- A listing gone since the search is a null, kept in its place.
		local decoded = dkjson.decode(body, 1, dkjson.null)
		local kept = {}

		for _, entry in ipairs(decoded and decoded.result or {}) do
			if type(entry) == "table" and entry.item and entry.item.rarity then
				table.insert(kept, entry)
			end
		end

		if #kept > 0 then
			table.insert(items, dkjson.encode({ result = kept }))
		end
	end

	for _, listing in ipairs(tradeListings(items)) do
		texts[listing.id] = listing.item_string
	end

	return texts
end

-- The names of listings whose "while you have an active Charm" mods PoB
-- counts as always on, with the note to show; nil when none do, or the build
-- has no charm that would make them count.
function poe2.charmListings(bodies)
	local names = {}

	for _, listing in ipairs(tradeListings(bodies)) do
		local item = new("Item"):Item(listing.item_string)

		if item.base and anyNeedsActiveCharm(itemMods(item)) then
			table.insert(names, item.name)
		end
	end

	local note = #names > 0 and charmNote(#names == 1 and "one listing's" or (#names .. " listings'"))
	return note and { names = names, note = note } or nil
end

-- Trade listings calculated in a slot, each as PoB counts it; a listing
-- with "while you have an active Charm" mods says so (`withCharmNote`).
function poe2.evaluateListings(slotName, bodies)
	local name = findSlot(slotName)
	local listings = tradeListings(bodies)
	local calcFunc, baseOutput = build.calcsTab:GetMiscCalculator()
	local _, baseWarnings = withItemWarnings(function() return calcFunc({}) end)
	local conditions = configConditions()
	local results = {}

	for _, listing in ipairs(listings) do
		local item = new("Item"):Item(listing.item_string)

		if item.base then
			local output, warnings = withItemWarnings(function() return calcFunc({ repSlotName = name, repItem = item }) end)
			local result = impact(baseOutput, output, 1, newWarnings(baseWarnings, warnings))
			local mods = { itemMods(item) }
			addMaxHitLoss(result)
			result.id = listing.id
			result.name = item.name
			result.amount = listing.amount
			result.currency = listing.currency
			result.seller = listing.trader
			result.whisper = listing.whisper
			result.itemText = listing.item_string
			result.meetsRequirements = meetsRequirements(output, name)
			result.conditions = withCharmNote(assumedConditions(mods, conditions), mods)
			table.insert(results, result)
		end
	end

	return results
end

-- Map mods --------------------------------------------------------------------

-- PoB's map mods (Data/ModMap.lua) as Lua patterns for a waystone's lines,
-- with the tooltip's numbers as captures. Each fills the mod's values in the
-- order its highest tier lists them; a "(%d to %d)" range fills two, as the
-- line shows one rolled number. Only mods of one line: the values of several
-- lines are not always in the order of the lines (of Miring's apply reads its
-- accuracy second), and the mod parser reads those lines alone.
local mapModPatterns

local function countLeaves(value)
	if type(value) ~= "table" then
		return value == nil and 0 or 1
	end

	local count = 0

	for _, inner in ipairs(value) do
		count = count + countLeaves(inner)
	end

	return count
end

local function withLeaves(template, leaves)
	local index = 0

	local function rebuild(value)
		if type(value) == "table" then
			local copy = {}

			for i, inner in ipairs(value) do
				copy[i] = rebuild(inner)
			end

			return copy
		end

		index = index + 1
		return leaves[index]
	end

	return rebuild(template)
end

local function buildMapModPatterns()
	local patterns = {}

	for name, affix in pairs(data.mapMods.AffixData) do
		local tips = affix.tooltipLines or {}

		if affix.apply and #tips == 1 then
			-- PoB's data still says "Critical Strike" where the game says "Critical Hit".
			local text = tips[1]:gsub("Critical Strike", "Critical Hit"):lower()
				:gsub("%(%%d to %%d%)", "\1"):gsub("%%d", "\2"):gsub("%%%%", "%%")
			local widths, slots = {}, 0

			for kind in text:gmatch("[\1\2]") do
				table.insert(widths, kind == "\1" and 2 or 1)
				slots = slots + widths[#widths]
			end

			local template = affix.values and affix.values[#affix.values]

			-- Values that do not line up with the text cannot be filled in.
			if countLeaves(template) == slots then
				table.insert(patterns, {
					name = name,
					affix = affix,
					template = template,
					widths = widths,
					pattern = "^" .. text:gsub("[%^%$%(%)%%%.%[%]%*%+%-%?]", "%%%0"):gsub("[\1\2]", "([%%d%%.]+)") .. "$",
				})
			end
		end
	end

	-- A line two mods share goes to the same one every time.
	table.sort(patterns, function(a, b) return a.name < b.name end)
	return patterns
end

-- The mods PoB's map mod data gives a waystone line, and the map mod's name.
local function mapModFromData(line)
	mapModPatterns = mapModPatterns or buildMapModPatterns()

	for _, entry in ipairs(mapModPatterns) do
		-- Without captures, a match gives the whole line.
		local numbers = { line:lower():match(entry.pattern) }

		if #numbers > 0 then
			local leaves = {}

			for i, width in ipairs(entry.widths) do
				for _ = 1, width do
					table.insert(leaves, tonumber(numbers[i]))
				end
			end

			local values = { withLeaves(entry.template, leaves) }
			local modList, enemyModList = new("ModList"):ModList(), new("ModList"):ModList()

			if entry.affix.type == "list" then
				entry.affix.apply(1, 1, values, modList, enemyModList)
			elseif entry.affix.type == "count" then
				entry.affix.apply(1, 0, 1, values, modList, enemyModList)
			else
				entry.affix.apply(true, 1, modList, enemyModList)
			end

			return modList, enemyModList, entry.name
		end
	end
end

-- The game words waystone mods from the map's side: monsters are PoB's
-- nearby enemies, players are the character. The first matching subject
-- rewrite applies, then every phrase rewrite, and PoB's mod parser reads the
-- result.
local mapSubjects = {
	{ "^Monster Damage ", "Nearby Enemies' Damage " },
	{ "^Monsters? have ", "Nearby Enemies have " },
	{ "^Monsters? ", "Nearby Enemies " },
	{ "^([^%a]+ %a+) Monster ", "Nearby Enemies have %1 " },
	{ "^([^%a]+) Monster ", "Nearby Enemies have %1 to " },
	{ "^([^%a]+) maximum Player Resistances$", "%1 to all maximum Resistances" },
	{ "^Players are periodically ", "You are " },
	{ "^Players are ", "You are " },
	{ "^Players have ", "" },
	{ "^Players gain (.+)$", "%1 gained" },
}
local mapPhrases = {
	{ " as Extra (%a+)$", " as Extra %1 Damage" },
	{ "have %+?([%d%.]+%%) Critical Damage Bonus$", "have +%1 to Critical Damage Bonus" },
}

local function mapModFromParser(line)
	local text = line

	for _, rewrite in ipairs(mapSubjects) do
		local rewritten, count = text:gsub(rewrite[1], rewrite[2])

		if count > 0 then
			text = rewritten
			break
		end
	end

	for _, rewrite in ipairs(mapPhrases) do
		text = text:gsub(rewrite[1], rewrite[2])
	end

	local mods, extra = modLib.parseMod(text)

	if mods and #mods > 0 and not extra then
		local modList = new("ModList"):ModList()

		for _, mod in ipairs(mods) do
			modList:AddMod(modLib.setSource(mod, "Waystone"))
		end

		return modList, new("ModList"):ModList(), text
	end
end

local function describeMapMod(mod, enemy)
	if mod.name == "EnemyModifier" and type(mod.value) == "table" and mod.value.mod then
		return describeMapMod(mod.value.mod, true)
	end

	local value = type(mod.value) == "number" and (" " .. formatKept(mod.value))
		or type(mod.value) == "table" and mod.value.skillId and (" " .. mod.value.skillId)
		or ""
	return (enemy and "enemy " or "") .. mod.name .. " (" .. mod.type:lower() .. value .. ")"
end

-- The enemy's pools. PoB's DPS is per second and never uses the enemy's
-- life, so mods that add to it show 0% where kills take longer.
local enemyPools = { Life = true, EnergyShield = true, Ward = true }

-- Notes on the enemy pools PoB reads a waystone line to change.
local function poolNotes(player, enemy)
	local notes = {}

	-- The character's own life is EHP's, which PoB counts.
	local function note(mod, enemy)
		if mod.name == "EnemyModifier" and type(mod.value) == "table" and mod.value.mod then
			return note(mod.value.mod, true)
		end

		if not enemy or type(mod.value) ~= "number" or mod.value == 0 then
			return
		end

		local words = function(name) return name:gsub("(%l)(%u)", "%1 %2"):lower() end
		local amount = formatKept(math.abs(mod.value))
		local from, to = mod.name:match("^(%a+)GainAs(%a+)$")
		local text

		if from and enemyPools[from] and enemyPools[to] and mod.type == "BASE" then
			text = string.format("enemies gain %s%% of their %s as extra %s", amount, words(from), words(to))
		elseif enemyPools[mod.name] and mod.type == "MORE" then
			text = string.format("enemies have %s%% %s %s", amount, mod.value > 0 and "more" or "less", words(mod.name))
		elseif enemyPools[mod.name] and mod.type == "INC" then
			text = string.format("enemies have %s%% %s %s", amount, mod.value > 0 and "increased" or "reduced", words(mod.name))
		elseif enemyPools[mod.name] and mod.type == "BASE" then
			text = string.format("enemies have %s%s %s", mod.value > 0 and "+" or "-", amount, words(mod.name))
		end

		if text then
			table.insert(notes, (mod.value > 0 and "slower kills: " or "faster kills: ") .. text)
		end
	end

	for _, mod in ipairs(player or {}) do
		note(mod, false)
	end

	for _, mod in ipairs(enemy or {}) do
		note(mod, true)
	end

	return #notes > 0 and notes or nil
end

-- The trade site stat of a waystone line, for --exclude in waystone searches.
local function mapTradeStat(line)
	local template = tradeHelpers.modLineTemplate(line):gsub("%+", ""):lower()

	for _, category in ipairs(tradeHelpers.getTradeStats()) do
		if category.id == "explicit" then
			for _, entry in ipairs(category.entries) do
				if entry.text:gsub("%+", ""):lower() == template then
					return entry.id
				end
			end
		end
	end
end

-- Recovery a waystone takes away, which max hits and EHP do not show.
local recoveryStats = {
	{ "LifeRegenRecovery", "life regeneration" },
	{ "LifeLeechGainRate", "life leech" },
	{ "EnergyShieldRegenRecovery", "energy shield regeneration" },
	{ "ManaRegenRecovery", "mana regeneration" },
	{ "ManaLeechGainRate", "mana leech" },
}

local function lostRecovery(baseOutput, output, found)
	for _, stat in ipairs(recoveryStats) do
		local before, after = baseOutput[stat[1]] or 0, output[stat[1]] or 0

		if before > 0 and after <= 0 then
			table.insert(found, string.format("%s stops (was %s per second)", stat[2], formatKept(before)))
		elseif before > 0 and after <= before * 0.9 then
			table.insert(found, string.format("%s falls by %d%%: %s to %s per second",
				stat[2], math.floor((1 - after / before) * 100 + 0.5), formatKept(before), formatKept(after)))
		end
	end

	return #found > 0 and found or nil
end

-- A waystone's mod lines in the build, each on its own and all together:
-- how PoB reads each (its map mod data, else its mod parser on the line in
-- the character's terms), and the change to DPS, EHP and max hits with the
-- problems. The mods go into the config's mod lists, as the config tab's
-- own options and custom modifiers do.
function poe2.mapMods(lines)
	local configTab = build.configTab
	local calcFunc, baseOutput = build.calcsTab:GetMiscCalculator()
	local results, modelled = {}, {}

	local function measure(lists)
		configTab:BuildModList()

		for _, list in ipairs(lists) do
			for _, mod in ipairs(list.player) do
				configTab.modList:AddMod(mod)
			end

			for _, mod in ipairs(list.enemy) do
				configTab.enemyModList:AddMod(mod)
			end
		end

		local ok, output = pcall(calcFunc, {})
		configTab:BuildModList()

		if not ok then
			error(output, 0)
		end

		local result = impact(baseOutput, output, 0)
		result.problems = lostRecovery(baseOutput, output, result.problems or {})
		-- Map mods hit one damage type at a time (lower maximum resistances
		-- leave physical and chaos hits alone), so the worst change of any
		-- type's max hit, not that of the lowest max hit.
		result.maxHitPercent = nil

		for _, kind in ipairs({ "Physical", "Fire", "Cold", "Lightning", "Chaos" }) do
			local before, after = baseOutput[kind .. "MaximumHitTaken"], output[kind .. "MaximumHitTaken"]

			if before and after and before ~= 0 then
				local change = after / before * 100 - 100
				result.maxHitPercent = math.min(result.maxHitPercent or change, change)
			end
		end

		return result, output
	end

	for _, line in ipairs(lines) do
		local result = { line = line, reads = {}, tradeStat = mapTradeStat(line) }
		local player, enemy, name = mapModFromData(line)

		if player then
			result.source = "PoB's map mod " .. name
		else
			player, enemy, name = mapModFromParser(line)
			result.source = player and ("PoB's mod parser, as \"" .. name .. "\"") or nil
		end

		for _, mod in ipairs(player or {}) do
			table.insert(result.reads, describeMapMod(mod))
		end

		for _, mod in ipairs(enemy or {}) do
			table.insert(result.reads, describeMapMod(mod, true))
		end

		result.notes = poolNotes(player, enemy)

		if #result.reads > 0 then
			local lists = { player = player, enemy = enemy }
			result.impact = measure({ lists })
			table.insert(modelled, lists)
		else
			-- An empty table would reach Rust as a map, not an empty list.
			result.source, result.reads = nil, nil
		end

		table.insert(results, result)
	end

	local together, output = measure(modelled)
	local changes = compare(baseOutput, output)
	return { mods = results, together = together, changes = #changes > 0 and changes or nil }
end

-- Build diffs -----------------------------------------------------------------

-- How a diff calls out a passive. Ascendancy passives come from their own
-- points; keystones and notables are named; small passives are counted.
local function passiveKind(node)
	if node.ascendancyName then
		return "ascendancy"
	elseif node.type == "Keystone" then
		return "keystone"
	elseif node.type == "Notable" then
		return "notable"
	elseif node.type == "Socket" then
		return "jewel socket"
	end

	return "small"
end

local function describePassive(node, weaponSet)
	return { id = node.id, name = node.dn, kind = passiveKind(node), weaponSet = weaponSet }
end

-- The class starts are allocated in every build and are not choices.
local function isStart(node)
	return node.type == "ClassStart" or node.type == "AscendClassStart"
end

-- An item as a diff compares it: what it is, and its explicit mods as PoB
-- applies them (a unique's lines of other variants left out).
local function describeItem(slotName, item)
	local mods = {}

	for _, modLine in ipairs(item.explicitModLines) do
		if item:CheckModLineVariant(modLine) then
			table.insert(mods, stripColors(modLine.line))
		end
	end

	return {
		slot = slotName,
		name = item.title or item.name,
		base = item.baseName,
		rarity = item.rarity,
		mods = #mods > 0 and mods or nil,
		text = item:BuildRaw(),
	}
end

local function sortPassives(passives)
	table.sort(passives, function(a, b)
		if a.name ~= b.name then
			return a.name < b.name
		end

		return a.id < b.id
	end)
end

-- The loaded build, as a diff compares it: class, passives with each weapon
-- set's passives apart, the socket groups' gems and the gear per slot.
function poe2.describe()
	local passives = {}

	for _, node in pairs(build.spec.allocNodes) do
		if not isStart(node) then
			table.insert(passives, describePassive(node, (node.allocMode or 0) > 0 and node.allocMode or nil))
		end
	end

	sortPassives(passives)
	local skills = {}

	-- Skills from items and weapons' default attacks come with what grants
	-- them; only gems are the build's choice. A skill from the tree is
	-- compared for the supports in its group, which PoB merges into the group
	-- it grants.
	for index, group in ipairs(build.skillsTab.socketGroupList) do
		local gems = {}
		local chosen = not group.source or group.source:match("^Tree:")

		for _, gem in ipairs(chosen and group.gemList or {}) do
			if gem.gemData then
				local grantedEffect = gem.gemData.grantedEffect
				table.insert(gems, {
					name = gem.gemData.name,
					level = gem.level,
					support = grantedEffect.support or false,
					granted = gem.fromTree or grantedEffect.fromTree or false,
				})
			end
		end

		if #gems > 0 then
			table.insert(skills, { index = index, gems = gems })
		end
	end

	local items, jewels = sheetItems()
	local described = {}

	for _, list in ipairs({ items, jewels }) do
		for _, entry in ipairs(list) do
			local slot = build.itemsTab.slots[entry.slot]
			table.insert(described, describeItem(entry.slot, build.itemsTab.items[slot.selItemId]))
		end
	end

	local ascendancy = build.spec.curAscendClassName
	return {
		class = build.spec.curClassName,
		ascendancy = ascendancy ~= "None" and ascendancy or nil,
		level = build.characterLevel,
		passives = #passives > 0 and passives or nil,
		skills = #skills > 0 and skills or nil,
		items = #described > 0 and described or nil,
	}
end

-- Gems by their granted effect id in lower case, as build guides name them.
local gemsBySkillId

local function findGemBySkillId(id)
	if not gemsBySkillId then
		gemsBySkillId = {}

		for _, gem in pairs(data.gems) do
			if gem.grantedEffectId then
				gemsBySkillId[gem.grantedEffectId:lower()] = gem
			end
		end
	end

	return gemsBySkillId[id:lower()]
end

local function findGemByName(name)
	for _, gem in pairs(data.gems) do
		if gem.name:lower() == name:lower() then
			return gem
		end
	end
end

-- A mod's lines by its key in PoB's mod data, rolled at the middle of its
-- ranges.
local function modLinesByKey(key)
	for _, pool in ipairs({ "Item", "Jewel", "Flask", "Charm" }) do
		local mod = data.itemMods[pool] and data.itemMods[pool][key]

		if mod then
			local lines = {}

			for _, line in ipairs(mod) do
				table.insert(lines, itemLib.applyRange(line, 0.5))
			end

			return lines
		end
	end
end

-- An item a guide names: a unique by its name from PoB's unique data, or an
-- item of a base with the guide's mod lines, or else the lines of its mod
-- keys at middle rolls.
local function guideItem(entry, unresolved)
	-- Guides name some uniques only by a slug of the name.
	local function fold(name)
		return (name:lower():gsub("[^%w]", ""))
	end

	if entry.unique then
		for _, list in pairs(data.uniques) do
			for _, raw in ipairs(list) do
				if fold(raw:match("^[^\n]+")) == fold(entry.name) then
					return new("Item"):Item(raw)
				end
			end
		end

		table.insert(unresolved, entry.slot .. ": no unique named '" .. entry.name .. "'")
		return nil
	end

	local lines = { "Rarity: " .. entry.rarity }

	-- A rare's first line is its name; a guide's rares have none.
	if entry.rarity == "RARE" then
		table.insert(lines, entry.base)
	end

	table.insert(lines, entry.base)

	if entry.itemLevel then
		table.insert(lines, "Item Level: " .. entry.itemLevel)
	end

	if entry.quality then
		table.insert(lines, "Quality: +" .. entry.quality .. "%")
	end

	if entry.mods and #entry.mods > 0 then
		for _, line in ipairs(entry.mods) do
			table.insert(lines, line)
		end
	else
		for _, key in ipairs(entry.affixes or {}) do
			local modLines = modLinesByKey(key)

			if modLines then
				for _, line in ipairs(modLines) do
					table.insert(lines, line)
				end
			else
				table.insert(unresolved, entry.slot .. ": no mod '" .. key .. "'")
			end
		end
	end

	local item = new("Item"):Item(table.concat(lines, "\n"))

	if not item.base then
		table.insert(unresolved, entry.slot .. ": no item base named '" .. entry.base .. "'")
		return nil
	end

	return item
end

-- A build guide's variant, as `describe` describes a build: passives by node
-- id, gems by their granted effect id and items by unique name or base and
-- mods, all resolved through PoB's data. What PoB does not know is listed.
function poe2.describeGuide(guide)
	local unresolved = {}
	local passives = {}

	local function addPassives(ids, weaponSet)
		for _, id in ipairs(ids or {}) do
			local node = build.spec.nodes[id]

			if not node then
				table.insert(unresolved, "passive " .. id)
			elseif not isStart(node) then
				table.insert(passives, describePassive(node, weaponSet))
			end
		end
	end

	addPassives(guide.passives)
	addPassives(guide.set1, 1)
	addPassives(guide.set2, 2)
	addPassives(guide.ascendancyPassives)
	sortPassives(passives)
	local skills = {}

	for _, group in ipairs(guide.skills or {}) do
		local gems = {}

		for _, entry in ipairs(group.gems or {}) do
			local gem = findGemBySkillId(entry.id)

			if gem then
				table.insert(gems, {
					name = gem.name,
					level = entry.level,
					support = gem.grantedEffect.support or false,
					granted = gem.grantedEffect.fromTree or false,
				})
			else
				table.insert(unresolved, "gem " .. entry.id)
			end
		end

		if #gems > 0 then
			table.insert(skills, { gems = gems })
		end
	end

	local items = {}

	for _, entry in ipairs(guide.items or {}) do
		local item = guideItem(entry, unresolved)

		if item then
			local described = describeItem(entry.slot, item)
			described.wishlist = entry.wishlist
			table.insert(items, described)
		end
	end

	return {
		class = guide.class,
		ascendancy = guide.ascendancy,
		passives = #passives > 0 and passives or nil,
		skills = #skills > 0 and skills or nil,
		items = #items > 0 and items or nil,
		unresolved = #unresolved > 0 and unresolved or nil,
	}
end

-- What each piece another build has would bring the loaded one, where PoB can
-- tell cheaply: a passive with the path to it, a set of passives at once, an
-- item in its slot and a support gem in a skill group. Each piece is
-- valued on its own, through the calculator behind PoB's tooltips; a piece
-- that cannot be valued says why.
function poe2.valueChanges(request)
	local calcFunc, baseOutput = build.calcsTab:GetMiscCalculator()
	local values = {}

	local function add(kind, key, name, measure)
		local ok, result, reason = pcall(measure)
		local entry = { kind = kind, key = key, name = name }

		if not ok then
			entry.reason = tostring(result)
		elseif result then
			entry.impact = result
		else
			entry.reason = reason
		end

		table.insert(values, entry)
	end

	local ascendancy = build.spec.curAscendClassName
	local together, togetherCount = {}, 0

	local function pathTo(node)
		if node.alloc then
			return nil, "already allocated"
		elseif node.ascendancyName and node.ascendancyName ~= ascendancy then
			return nil, "belongs to the " .. node.ascendancyName .. " ascendancy"
		elseif not node.path then
			return nil, "cannot be reached from the allocated passives"
		end

		return node.path
	end

	for _, id in ipairs(request.passives or {}) do
		local node = build.spec.nodes[id]

		if node then
			add("passive", tostring(id), node.dn, function()
				local path, reason = pathTo(node)

				if not path then
					return nil, reason
				end

				local nodes = {}

				for _, pathNode in ipairs(path) do
					nodes[pathNode] = true
				end

				return impact(baseOutput, calcFunc({ addNodes = nodes }), #path)
			end)
		end
	end

	-- The paths overlap, so all the passives cost fewer points than their
	-- paths added up.
	for _, id in ipairs(request.together or {}) do
		local node = build.spec.nodes[id]
		local path = node and pathTo(node)

		for _, pathNode in ipairs(path or {}) do
			if not together[pathNode] then
				together[pathNode] = true
				togetherCount = togetherCount + 1
			end
		end
	end

	if togetherCount > 0 then
		add("passives", "all", "all of them", function()
			return impact(baseOutput, calcFunc({ addNodes = together }), togetherCount)
		end)
	end

	local activeSet = build.itemsTab.activeItemSet.weaponSet

	for _, entry in ipairs(request.items or {}) do
		add("item", entry.slot, entry.slot, function()
			local item = new("Item"):Item(entry.text)
			local slotName, slot = findSlot(entry.slot)

			if slot.weaponSet and slot.weaponSet ~= activeSet then
				return nil, "PoB calculates another weapon set"
			elseif slot.nodeId and not build.spec.allocNodes[slot.nodeId] then
				return nil, "the jewel socket is not allocated"
			elseif not build.itemsTab:IsItemValidForSlot(item, slotName) then
				return nil, "the item does not fit " .. slotName
			end

			return impact(baseOutput, calcFunc({ repSlotName = slotName, repItem = item }), 0)
		end)
	end

	for _, entry in ipairs(request.supports or {}) do
		add("support", entry.skill .. "/" .. entry.support, entry.support .. " on " .. entry.skill, function()
			local gemData = findGemByName(entry.support)

			if not gemData then
				return nil, "PoB has no gem named " .. entry.support
			elseif entry.group ~= build.mainSocketGroup then
				-- PoB calculates the main skill only; a support elsewhere shows as nothing.
				return nil, "not the main skill; value it with --skill \"" .. entry.skill .. "\""
			end

			local output = withChanges(function()
				-- The undo state copies the groups, so each piece finds its group anew.
				local group = build.skillsTab.socketGroupList[entry.group]
				table.insert(group.gemList, {
					nameSpec = "",
					gemId = gemData.id,
					level = build.skillsTab:ProcessGemLevel(gemData),
					quality = 0,
					enabled = true,
					enableGlobal1 = true,
					enableGlobal2 = true,
					count = 1,
					corrupted = false,
					corruptLevel = 0,
				})
				build.skillsTab:ProcessSocketGroup(group)
			end, function()
				local _, output = build.calcsTab:GetMiscCalculator()
				return output
			end)

			return impact(baseOutput, output, 0)
		end)
	end

	return values
end
