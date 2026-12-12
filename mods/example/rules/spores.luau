--!strict
-- Example mod: lantern caves (docs/data-schemas.md, "The Luau surface").
--
-- Fires above the caves feed the mats below; when enough fire has fed a
-- place, the mats bloom and release spores, which glow at night through
-- the binding in data/looks.toml. Everything here goes through the API
-- every mod sees: reads of any visible field, writes through the
-- permission gate, hooks registered under this mod's namespace.
--
-- Bare ids resolve to `example`; core ids are written in full.

local SPORES = "spore_load"   -- example:spore_load (public, read-only to others)
local DEBT = "bloom_debt"     -- example:bloom_debt (private)

-- A fire burned somewhere (an event core emits). Only the burned leaves
-- that lie in the caves realm count.
mod.on("core:fire.burned", function(ev: Event, w: World)
	if ev.leaves == nil then
		return
	end
	local caves = w:select({ { realm = "caves" } }, ev.leaves)
	if w:count(caves) == 0 then
		return
	end
	local per_fire = w.knobs:get("spores_per_fire")
	local intensity = ev.intensity or 1
	-- Writes are queued and applied at the end of the tick, in load order.
	w.fields:add(DEBT, caves, intensity)
	w.fields:add(SPORES, caves, 0.25 * per_fire * intensity)
end)

-- Every `blooms` cycle (data/schedule.toml): places whose debt passed the
-- threshold bloom, pay the debt back, and release a burst of spores.
mod.every("blooms", function(w: World)
	local threshold = w.knobs:get("bloom_threshold")
	local ready = w:select({ { field = DEBT, above = threshold } })
	local n = w:count(ready)
	if n == 0 then
		return
	end
	local debt = w.fields:read(DEBT, ready)
	local burst = {}
	for i, d in debt do
		burst[i] = w.knobs:get("spores_per_fire") * d
	end
	w.fields:set(DEBT, ready, 0)
	w.fields:add(SPORES, ready, burst)
	-- The events log line comes from the event's row (data/events.toml).
	mod.emit("spore_bloom", { leaves = ready, intensity = n })
end)

-- A function other mods may call: the mean spore load in a set of leaves.
-- Public, so it is part of this mod's interface (the checker lists it).
mod.export("mean_spores", function(w: World, at: Leaves): number
	local v = w.fields:read(SPORES, at)
	local sum = 0
	for _, x in v do
		sum += x
	end
	return if #v > 0 then sum / #v else 0
end, { visibility = "public" })

-- A small panel in the inspector when the pointer is over spores.
mod.panel("spores", function(ctx: PanelContext): UiNode?
	local v = ctx:field(SPORES) -- the field sampled under the pointer
	if v == nil or v < 0.5 then
		return nil
	end
	return { kind = "key_value", key = "cave spores", value = string.format("%.1f g/m²", v), role = "accent" }
end)

-- ANCHOR: marks
-- A big fire over the caves leaves a pale scar of spent spores: a mark of
-- this mod's own kind (data/marks.toml). The mark is placed where the
-- event says and lives by its row's cover fade; Rust stores, moves, fades
-- and draws it. `w.marks:add` is queued like every write and takes the
-- next mark id when applied at the end of the tick (docs/marks-spec.md §5).
mod.on("core:fire.burned", function(ev: Event, w: World)
	local radius = ev.size or 0
	if ev.lat == nil or ev.lon == nil or radius < w.knobs:get("scar_min_fire_m") then
		return
	end
	local caves = if ev.leaves then w:select({ { realm = "caves" } }, ev.leaves) else nil
	if caves == nil or w:count(caves) == 0 then
		return
	end
	w.marks:add("spore_scar", { disc = { lat = ev.lat, lon = ev.lon, radius = radius } }, {
		pallor = math.clamp(ev.intensity or 1, 0, 1),
	})
end)
-- ANCHOR_END: marks
