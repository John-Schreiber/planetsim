--!strict
-- Life: traits made for each world, and rewards for discoveries.
--
-- rules.traits(ctx) runs once when a planet is made. It returns new trait
-- rows, built from the same vocabulary as crates/sim/data/traits.toml
-- (pressure signals, effect channels), so every world grows a few
-- adaptations no other world has. The sim checks each row: it must
-- relieve the pressure that makes it appear, may not use hooks or change
-- a lineage's habitat or energy, and must pay upkeep for what it gives
-- (an upkeep asked too low is raised; a row that breaks the rules is
-- refused and the player told why). Edit and start a new planet to see
-- the change; a world keeps the traits it was made with.
--
-- ctx = {
--   seed, count,                       (how many to make: a suggestion)
--   world = { temperature_c, o2_bar, co2_ppm, land,   (at creation)
--             biosphere },  ("lifeless", "primordial", "modern")
--   traits = { { slug, name }, ... },  (the table so far, to require)
--   random = function() -> 0..1,       (seeded by the world: use this,
--                                       not math.random)
-- }

local function pick<T>(ctx: any, list: { T }): T
	return list[1 + math.floor(ctx.random() * #list)]
end

local function weighted(ctx: any, list: { any }): any
	local total = 0
	for _, x in list do
		total += x.w
	end
	local t = ctx.random() * total
	for _, x in list do
		t -= x.w
		if t <= 0 then
			return x
		end
	end
	return list[#list]
end

local function round(x: number, step: number): number
	return math.floor(x / step + 0.5) * step
end

-- Who a trait is for: a gate, and the words its name and note use.
local groups = {
	{ key = "drifters", w = 1, early = 3, gate = { habitat = "sea", energy = "photo" }, who = "drifting sea algae", tag = "plankton" },
	{ key = "microbes", w = 1, early = 3, gate = { lacks = { "multicellularity" } }, who = "single cells", tag = "microbe" },
	{ key = "vent", w = 1, early = 3, gate = { habitat = "sea", energy = "chemo" }, who = "vent and seabed microbes", tag = "microbe" },
	{ key = "plants", w = 1, early = 0.3, gate = { habitat = "land", energy = "photo" }, requires = { "roots" }, who = "land plants", tag = "plant" },
	{ key = "sea_animals", w = 1, early = 0.3, gate = { habitat = "sea", energy = "hetero", has = { "multicellularity" } }, requires = { "multicellularity" }, who = "sea animals", tag = "animal" },
	{ key = "land_animals", w = 1, early = 0.2, gate = { habitat = "land", energy = "hetero", has = { "multicellularity" } }, requires = { "multicellularity" }, who = "land animals", tag = "animal" },
}

-- Pressures, and the ways to answer them. Each answer is a channel (the
-- helpful sign of k), the groups it suits, and the parts of its name.
local answers = {
	cold = {
		{ channel = "cold_tolerance", k = { 0.2, 0.45 }, groups = "any", nouns = { plankton = "frost-proof oils", microbe = "antifreeze sugars", plant = "frost-hardened sap", animal = "winter coat" } },
		{ channel = "capacity", signal = "cold", k = { 0.2, 0.4 }, groups = "any", nouns = { plankton = "cold blooms", microbe = "slow cold metabolism", plant = "cushion growth", animal = "stored winter fat" } },
	},
	heat = {
		{ channel = "heat_tolerance", k = { 0.2, 0.45 }, groups = "any", nouns = { plankton = "heat-shock proteins", microbe = "heat-proof membranes", plant = "pale waxy leaves", animal = "heat-shedding skin" } },
	},
	arid = {
		{ channel = "capacity", signal = "arid", k = { 0.25, 0.5 }, groups = { "plants", "land_animals" }, nouns = { plant = "water-hoarding roots", animal = "water-saving kidneys" } },
	},
	infertile = {
		{ channel = "capacity", signal = "infertile", k = { 0.15, 0.35 }, groups = { "drifters", "microbes", "plants", "vent" }, nouns = { plankton = "mineral-scavenging cells", microbe = "iron-gathering molecules", plant = "deep taproots" } },
	},
	predation = {
		{ channel = "predation", k = { -0.15, -0.35 }, groups = "any", nouns = { plankton = "spined cases", microbe = "slime capsules", plant = "thorns", animal = "armoured scales" } },
	},
	dark = {
		{ channel = "capacity", signal = "dark", k = { 0.2, 0.4 }, groups = { "drifters", "plants", "sea_animals", "land_animals" }, nouns = { plankton = "dim-light pigments", plant = "broad shade leaves", animal = "night eyes" } },
	},
	fire = {
		{ channel = "fire_loss", k = { -0.2, -0.5 }, groups = { "plants" }, nouns = { plant = "fireproof buds" } },
		{ channel = "capacity", signal = "fire", k = { 0.2, 0.4 }, groups = { "plants", "land_animals" }, nouns = { plant = "ash-loving seedlings", animal = "fire-front foraging" } },
	},
	crowd = {
		{ channel = "overlap", k = { -0.15, -0.35 }, groups = "any", nouns = { plankton = "off-season bloom", microbe = "narrow diet", plant = "private niche", animal = "specialist diet" } },
		{ channel = "hunting", k = { 0.1, 0.25 }, groups = { "sea_animals", "land_animals" }, nouns = { animal = "ambush hunting" } },
	},
	dominance = {
		{ channel = "disease", k = { -0.25, -0.5 }, groups = "any", nouns = { plankton = "viral defences", microbe = "phage defences", plant = "resistance genes", animal = "hardy immune system" } },
	},
	vent = {
		{ channel = "capacity", signal = "vent", k = { 0.25, 0.5 }, groups = { "vent", "sea_animals" }, nouns = { microbe = "metal-eating enzymes", animal = "vent-microbe gardens" } },
	},
	ice = {
		{ channel = "capacity", signal = "ice", k = { 0.2, 0.4 }, groups = { "drifters", "sea_animals", "land_animals" }, nouns = { plankton = "under-ice films", animal = "ice-edge hunting" } },
	},
	coast = {
		{ channel = "capacity", signal = "coast", k = { 0.2, 0.4 }, groups = { "drifters", "sea_animals", "plants" }, nouns = { plankton = "tide-pool blooms", animal = "tidal foraging", plant = "salt-tolerant roots" } },
	},
}

-- Adjectives by pressure: what drove it.
local drivers = {
	cold = { "frost", "boreal", "rime", "winter" },
	heat = { "furnace", "sun-scorched", "fever", "torrid" },
	arid = { "drought", "dust", "salt-pan", "dry-season" },
	infertile = { "starveling", "bare-rock", "lean", "thin-soil" },
	predation = { "hunted", "embattled", "wary", "besieged" },
	dark = { "twilight", "polar-night", "gloom", "dusk" },
	fire = { "ember", "cinder", "burn-scar", "smoke" },
	crowd = { "crowded", "jostling", "teeming", "cramped" },
	dominance = { "plague-born", "fevered", "sickly-shore", "contagion" },
	vent = { "sulphur", "smoker", "brimstone", "black-water" },
	ice = { "ice-shelf", "floe", "glacier", "pack-ice" },
	coast = { "tidal", "surf", "estuary", "shore" },
}

-- What each pressure is, for notes: "evolved by land animals against
-- hunters".
local against = {
	cold = "in the cold", heat = "in the heat", arid = "in drought", infertile = "on starved ground",
	predation = "against hunters", dark = "in the long dark", fire = "among wildfires",
	crowd = "where space is tight", dominance = "against epidemics", vent = "around hot vents",
	ice = "at the edge of the ice", coast = "along the shore",
}

local themes = {
	cold = "cold", heat = "hot", arid = "dry", infertile = "rock", predation = "shell",
	dark = "dark", fire = "hearth", crowd = "many", dominance = "many", vent = "vent",
	ice = "cold", coast = "sea",
}

-- Side costs that come with some answers: a trait buys one thing and
-- loses another (it also pays upkeep).
local tradeoffs = {
	{ channel = "speciation", k = -0.15, why = "it breeds slowly" },
	{ channel = "disease", k = 0.2, why = "it falls sick more easily" },
	{ channel = "heat_tolerance", k = -0.15, why = "it suffers in the heat" },
	{ channel = "cold_tolerance", k = -0.15, why = "it suffers in the cold" },
	{ channel = "overlap", k = 0.15, why = "it competes harder with its neighbours" },
}

-- Which pressures this world will push hardest, from its starting climate.
local function pressures(w: any): { any }
	local cold = math.clamp((12 - w.temperature_c) / 10, 0.2, 3)
	local hot = math.clamp((w.temperature_c - 14) / 8, 0.2, 3)
	local dry = 0.5 + w.land
	return {
		{ key = "cold", w = cold },
		{ key = "ice", w = 0.5 * cold },
		{ key = "heat", w = hot },
		{ key = "arid", w = dry },
		{ key = "infertile", w = 1 },
		{ key = "predation", w = 1.5 },
		{ key = "dark", w = 0.7 },
		{ key = "fire", w = if w.o2_bar > 0.15 then 0.8 else 0 },
		{ key = "crowd", w = 1.2 },
		{ key = "dominance", w = 0.8 },
		{ key = "vent", w = 1, early = 3, w = 0.5 },
		{ key = "coast", w = 0.6 },
	}
end

local function suits(answer: any, group: any): boolean
	if answer.groups == "any" then
		return answer.nouns[group.tag] ~= nil
	end
	for _, g in answer.groups do
		if g == group.key then
			return answer.nouns[group.tag] ~= nil
		end
	end
	return false
end

-- A world's own ways to provide a capability (crates/sim/src/traits.rs,
-- TAGS). Earth's traits need capabilities, not particular traits: tool use
-- needs a manipulator, hands need a skeleton, schooling needs a sense. A
-- world that grows its own manipulator can come to tools by a road Earth
-- never took. Each still has to answer a pressure and pay for itself.
local capabilities = {
	{ tag = "manipulator", pressure = "crowd", channel = "hunting", k = { 0.08, 0.15 },
		nouns = { "prehensile lips", "grasping tail", "feeding palps", "hooked forelimbs", "sucker pads", "trunk", "clasping jaws", "finger-fins" } },
	{ tag = "skeleton", pressure = "predation", channel = "predation", k = { -0.1, -0.2 },
		nouns = { "fluid-pressure skeleton", "cartilage rods", "woven fibre frame", "glass struts", "coiled spring bones", "stone ossicles" } },
	{ tag = "sensor", pressure = "dark", channel = "capacity", signal = "dark", k = { 0.15, 0.3 },
		nouns = { "heat pits", "electric sense", "scent plumes", "pressure whiskers", "magnetic sense", "eye-spot clusters", "taste skin" } },
	{ tag = "lung", pressure = "arid", channel = "capacity", signal = "arid", k = { 0.15, 0.3 }, land = true,
		nouns = { "air sacs", "skin-breathing folds", "gill-lungs", "breathing tubes" } },
	{ tag = "covering", pressure = "cold", channel = "cold_tolerance", k = { 0.15, 0.35 },
		nouns = { "down", "blubber", "felted scales", "wax plumes", "quill coat", "hair-scales" } },
}

-- The share of a world's own traits that are capabilities.
local CAPABILITY_SHARE = 0.35

local function capitalise(s: string): string
	return string.upper(string.sub(s, 1, 1)) .. string.sub(s, 2)
end

rules.traits = function(ctx: any): { any }
	local out = {}
	local used: { [string]: boolean } = {}
	local tries = 0
	while #out < ctx.count and tries < 200 do
		tries += 1
		if ctx.random() < CAPABILITY_SHARE then
			local c = pick(ctx, capabilities)
			local sea = not c.land and ctx.random() < 0.5
			local group = if sea then groups[5] else groups[6]
			local noun = pick(ctx, c.nouns)
			local driver = pick(ctx, drivers[c.pressure])
			local name = driver .. " " .. noun
			local slug = "w_cap_" .. string.lower((string.gsub(group.key .. "_" .. driver .. "_" .. noun, "[^%a]+", "_")))
			if used[name] or used[slug] then
				continue
			end
			used[name] = true
			used[slug] = true
			local k = round(c.k[1] + (c.k[2] - c.k[1]) * ctx.random(), 0.05)
			local helpful = math.abs(k) * (if c.signal then 0.5 else 1)
			table.insert(out, {
				slug = slug,
				name = name,
				note = capitalise(noun) .. ": this world's own " .. c.tag .. ", grown by " .. group.who .. " " .. against[c.pressure] .. "; found on no other world.",
				phrase = noun,
				requires = { "multicellularity" },
				provides = { c.tag },
				upkeep = round(1 - 0.16 * helpful - 0.01, 0.005),
				rarity = round(0.25 + 0.3 * ctx.random(), 0.05),
				transferable = false,
				theme = themes[c.pressure],
				pressure = { gate = group.gate, terms = { { c.pressure, round(1.5 + ctx.random(), 0.25) }, { "crowd", 0.5 } } },
				effect = { { channel = c.channel, k = k, signal = c.signal } },
			})
			continue
		end
		local pr = weighted(ctx, pressures(ctx.world))
		-- A world that starts with microbes alone gets mostly microbial
		-- traits: plants and animals may never come.
		local early = ctx.world.biosphere ~= "modern"
		local choices = {}
		for _, g in groups do
			table.insert(choices, { w = if early then g.early else g.w, g = g })
		end
		local group = weighted(ctx, choices).g
		local options = {}
		for _, a in answers[pr.key] do
			if suits(a, group) then
				table.insert(options, a)
			end
		end
		local key = pr.key .. "/" .. group.key
		if #options > 0 and not used[key] then
			used[key] = true
			local a = pick(ctx, options)
			local k = round(a.k[1] + (a.k[2] - a.k[1]) * ctx.random(), 0.05)
			local effect = { { channel = a.channel, k = k, signal = a.signal } }
			local helpful = math.abs(k) * (if a.signal then 0.5 else 1)
			local cost = ""
			if ctx.random() < 0.5 then
				local t = pick(ctx, tradeoffs)
				if t.channel ~= a.channel then
					table.insert(effect, { channel = t.channel, k = t.k })
					cost = ", but " .. t.why
				end
			end
			local driver = pick(ctx, drivers[pr.key])
			local noun = a.nouns[group.tag]
			local name = driver .. " " .. noun
			if used[name] then
				continue
			end
			used[name] = true
			-- A second pressure term keeps it from appearing everywhere.
			local terms = { { pr.key, round(1.5 + ctx.random() * 1.5, 0.25) } }
			if pr.key ~= "crowd" then
				table.insert(terms, { "crowd", 0.5 })
			end
			local slug = string.lower(group.key .. "_" .. driver .. "_" .. noun)
			slug = (string.gsub(slug, "[^%a]+", "_"))
			table.insert(out, {
				slug = "w_" .. slug,
				name = name,
				note = capitalise(noun) .. ", evolved by " .. group.who .. " " .. against[pr.key] .. "; found on no other world" .. cost .. ".",
				requires = group.requires,
				upkeep = round(1 - 0.16 * helpful - 0.01, 0.005),
				rarity = round(0.2 + 0.3 * ctx.random(), 0.05),
				transferable = group.tag == "microbe" or group.tag == "plankton",
				theme = themes[pr.key],
				pressure = { gate = group.gate, terms = terms },
				effect = effect,
			})
		end
	end
	return out
end

-- Credits for the first time any trait appears on the world (landmarks
-- also pay their milestone bonus in credits.luau). d = { slug, name,
-- generated, myr }. A world's own traits pay more: they are its story.
rules.discovery = function(d: any): number
	if d.generated then
		return 60
	end
	return 20
end
