--!strict
-- Bodies: body plans and marks made for each world, for the specimen plates.
--
-- rules.bodies(ctx) runs once when a planet is made, after rules.traits. It
-- returns plans in the shape of crates/sim/data/bodies.toml: each picks a
-- drawing frame and narrows its parameters, so this world's creatures have
-- proportions no other world has. It also gives this world's own traits a
-- mark each, so they show on the plates. Earth is not the template: these
-- plans lean strange (STRANGE below), with exaggerated proportions, frames
-- in places Earth never put them, and uncanny marks. The sim checks
-- everything (a known frame and mark, parameters inside the frame's bounds)
-- and tells the player what it refused. Plates only: none of this changes
-- how life evolves.
--
-- ctx = {
--   seed, count, world, traits, random    (as for rules.traits)
--   frames = { { name, kind, habitat, note, params = { name = { lo, hi } } } },
--   marks = { "eyes", "fur", ... },
--   own_traits = { { slug, name, provides } },  (made by rules.traits)
--   plans = { slug, ... },                 (the authored plans)
-- }
--
-- returns {
--   plans = { { slug, name, note, kind, frame, habitat, requires, any,
--               lacks, weight, params = { name = { lo, hi } }, marks } },
--   marks = { { trait, mark, kinds } },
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

-- What each frame is called in a plan's name.
local nouns = {
	cells = "cells", filaments = "threads", spirals = "corkscrews", colony = "spheres",
	diatoms = "glass cells", coccoliths = "plated cells",
	branching = "bush", palm = "crown", conifer = "spire", rosette = "rosette",
	grass = "tussock", kelp = "streamer", cushion = "cushion", column = "pillar", fern = "frond",
	chain = "crawler", worm = "worm", radial = "star", shell = "coil", bell = "bell",
	stalk = "lily", vase = "urn", fish = "swimmer", ray = "glider", quadruped = "walker",
	biped = "strider", cephalopod = "grasper", serpent = "serpent", arthropod = "scuttler",
}

local shapes = {
	"barrel", "whip", "lantern", "comb", "plume", "lattice", "horned", "fringed",
	"hollow", "tufted", "spindle", "knobbed", "pleated", "long-limbed", "squat",
	"crested", "slender", "broad", "tall", "dwarf",
}

-- Marks that suit each kind, for plans and for this world's own traits.
local decorations = {
	animal = { "stripes", "mottle", "spines", "eyespots", "glow", "fur", "feathers", "armour", "ears" },
	producer = { "thorns", "crust", "needles", "flowers", "spores", "bark", "fruit" },
	microbe = { "cilia", "vesicles", "glow", "endospore" },
}

-- Life here owes Earth nothing. These are the marks that make a plate
-- unsettling: eyes where eyes should not be, a second head, mouths along
-- the flank, a plant with a maw.
local uncanny = {
	animal = { "many_eyes", "stalk_eyes", "extra_head", "maw", "mouths", "lure", "claw", "veins", "tentacles", "feathers" },
	producer = { "many_eyes", "stalk_eyes", "maw", "tendrils", "veins", "mouths", "trap" },
	microbe = { "many_eyes", "maw", "veins" },
}

-- Strangeness: the chance a mark is drawn from `uncanny`.
local STRANGE = 0.7

local function mark_for(ctx: any, kind: string): string
	if ctx.random() < STRANGE then
		return pick(ctx, uncanny[kind])
	end
	return pick(ctx, decorations[kind])
end

-- Own traits are named w_<group>_...: their group says what they grow on.
local function kind_of_trait(slug: string): string
	if string.find(slug, "_plants_") then
		return "producer"
	elseif string.find(slug, "_sea_animals_") or string.find(slug, "_land_animals_") then
		return "animal"
	end
	return "microbe"
end

-- How a world's own capability shows on a plate.
local capability_marks = {
	manipulator = { "tentacles", "claw", "hands" },
	skeleton = { "armour", "veins", "spines" },
	sensor = { "many_eyes", "stalk_eyes", "ears", "big_eyes" },
	lung = { "veins", "mouths" },
	covering = { "fur", "feathers" },
}

local function sorted_keys(t: { [string]: any }): { string }
	local keys = {}
	for k in t do
		table.insert(keys, k)
	end
	table.sort(keys)
	return keys
end

local function contains(list: { any }, x: any): boolean
	for _, y in list do
		if y == x then
			return true
		end
	end
	return false
end

rules.bodies = function(ctx: any): any
	local bio = ctx.world.biosphere
	local kinds = if bio == "modern"
		then { { k = "animal", w = 3 }, { k = "producer", w = 2 }, { k = "microbe", w = 1 } }
		else { { k = "animal", w = 1.5 }, { k = "producer", w = 1.5 }, { k = "microbe", w = 2 } }
	local plans = {}
	local used = {}
	local taken = {}
	for _, s in ctx.plans do
		taken[s] = true
	end
	for _ = 1, ctx.count * 3 do
		if #plans >= ctx.count then
			break
		end
		local kind = weighted(ctx, kinds).k
		local frames = {}
		for _, f in ctx.frames do
			if f.kind == kind and not used[f.name] then
				table.insert(frames, f)
			end
		end
		if #frames == 0 then
			continue
		end
		local f = pick(ctx, frames)
		local shape = pick(ctx, shapes)
		local slug = "w_" .. f.name .. "_" .. string.gsub(shape, "-", "_")
		if taken[slug] then
			continue
		end
		used[f.name] = true
		taken[slug] = true
		-- A narrow window of each parameter: this world's proportions,
		-- often pushed to an extreme.
		local params = {}
		for _, k in sorted_keys(f.params) do
			local lo, hi = f.params[k][1], f.params[k][2]
			local width = (hi - lo) * (0.1 + 0.25 * ctx.random())
			local u = ctx.random()
			if ctx.random() < 0.5 then
				u = if u < 0.5 then 0 else 1
			end
			local a = lo + (hi - lo - width) * u
			params[k] = { a, a + width }
		end
		-- Any frame anywhere: a bell drifting over land, a lily rooted in
		-- desert, a swimmer in the air.
		local habitat = f.habitat
		if habitat == nil and ctx.random() < 0.7 then
			habitat = if ctx.random() < 0.5 then "sea" else "land"
		end
		-- Half the time it belongs to carriers of one of this world's own
		-- traits of the same kind; otherwise it competes everywhere, gently.
		local any = nil
		local weight = 1.5 + 1.5 * ctx.random()
		local own = {}
		for _, t in ctx.own_traits do
			if kind_of_trait(t.slug) == kind then
				table.insert(own, t)
			end
		end
		local note = "A body plan of this world only."
		if #own > 0 and ctx.random() < 0.5 then
			local t = pick(ctx, own)
			any = { t.slug }
			weight = 4.0
			note = "The body plan of carriers of " .. t.name .. "."
		end
		local marks = {}
		for _ = 1, 1 + math.floor(ctx.random() * 3) do
			local m = mark_for(ctx, kind)
			if not contains(marks, m) then
				table.insert(marks, m)
			end
		end
		table.insert(plans, {
			slug = slug,
			name = shape .. " " .. nouns[f.name],
			note = note,
			kind = kind,
			frame = f.name,
			habitat = habitat,
			any = any,
			weight = weight,
			params = params,
			marks = marks,
		})
	end
	-- Each of this world's own traits shows: one mark, on its kind.
	local marks = {}
	for _, t in ctx.own_traits do
		local kind = kind_of_trait(t.slug)
		local m = mark_for(ctx, kind)
		local cap = t.provides and t.provides[1]
		if cap and capability_marks[cap] then
			m = pick(ctx, capability_marks[cap])
		end
		if contains(ctx.marks, m) then
			table.insert(marks, { trait = t.slug, mark = m, kinds = { kind } })
		end
	end
	return { plans = plans, marks = marks }
end
