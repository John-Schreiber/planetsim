--!strict
-- Credits: what the planet pays you. Edit and save; the game reloads.
--
-- Income comes from the biosphere (DESIGN.md, "Credits"): a living, varied
-- planet pays well, and a planet you keep shaking pays less, because fast
-- change kills. Milestones pay once, however they came about.

-- Credits per Myr. w = { myr, biomass, alive, complex, temperature_c }
rules.income = function(w)
	-- biomass is about 1 on a lush planet; diversity counts with diminishing
	-- returns; many-celled life adds a little on top.
	-- A lush planet with 200 lineages pays about 500 per Myr.
	return 100 * w.biomass * math.log(1 + w.alive) + 0.5 * w.complex
end

-- One-off rewards by milestone key (crates/sim/src/milestones.rs).
local bonuses = {
	first_life = 0,
	photosynthesis = 40,
	oxygenic = 60,
	great_oxidation = 120,
	multicellular = 120,
	land = 150,
	forests = 150,
	flight = 120,
	recovery = 100,
	tool_users = 200,
	societies = 200,
	language = 400,
}

-- m = { slug, myr }
rules.bonus = function(m)
	return bonuses[m.slug] or 50
end
