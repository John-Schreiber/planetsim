--!strict
-- Pace: automatic simulation speed (Myr per real second). Edit and save; the
-- game reloads.
--
-- Fast through deep time while the planet is barren or microbial, slowing as
-- life spreads and grows more complex, so there is time to watch it. Each
-- stage slows the clock by its factor in proportion to how much of the
-- biomass has reached it (fully at the given share).
--
-- mode is "gameplay" (default) or "snowglobe" (relaxed observation: brisker
-- through deep time and gentler slowdowns for late-era milestones).

local stages = {
	{ field = "oxygenic_share", full = 0.2, factor = 0.5 },
	{ field = "multicellular_share", full = 0.1, factor = 0.5 },
	{ field = "land_share", full = 0.2, factor = 0.5 },
	{ field = "flight_share", full = 0.02, factor = 0.7 },
	{ field = "tool_user_share", full = 0.01, factor = 0.3 },
}

rules.pace = function(w: any, mode: string?): number
	local snowglobe = mode == "snowglobe"
	if (w.alive or 0) <= 0 or (w.biomass or 0) <= 0 then
		return if snowglobe then 6.0 else 4.0
	end
	local pace = if snowglobe then 3.0 else 2.0
	for _, s in stages do
		local share = w[s.field] or 0
		local frac = math.clamp(share / s.full, 0, 1)
		local factor = if snowglobe then math.sqrt(s.factor) else s.factor
		pace *= factor ^ frac
	end
	return pace
end
