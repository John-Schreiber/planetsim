--!strict
-- Credits: what the planet pays you. Edit and save; the game reloads.
--
-- Income comes from the biosphere (DESIGN.md, "Credits"): a living, varied
-- planet pays well, and a planet you keep shaking pays less, because fast
-- change kills. Milestones pay once, however they came about.

-- Credits per Myr. w = {
--   myr, temperature_c,
--   biomass, land_biomass, tool_users  (life's index: about 1 when lush),
--   alive, ways, complex               (living orders; distinct ways of life
--                                       among them; many-celled orders),
--   o2_bar, co2_ppm                    (Earth today: 0.21, 280),
--   fire                               (wildfire activity, 0-1, land mean),
-- }
rules.income = function(w)
	-- biomass is about 1 on a lush planet; diversity counts with diminishing
	-- returns; many-celled life adds a little on top.
	-- Income pays for filled ways of life (habitat, energy, tier, traits),
	-- not for the number of kinds. A lush planet with 200 ways pays about
	-- 500 per Myr.
	local base = 100 * w.biomass * math.log(1 + w.ways) + 0.5 * w.complex
	-- Green continents pay a little extra: life that left the sea is the
	-- harder-won part of a biosphere (up to +20% when land holds half).
	local landed = 1 + 0.4 * math.min(w.land_biomass / math.max(w.biomass, 1e-9), 0.5)
	-- Tool users are worth watching: a few credits more per Myr.
	return base * landed + 50 * w.tool_users
end

-- One-off rewards by milestone key (crates/sim/data/milestones.toml).
local bonuses = {
	first_life = 0,
	photosynthesis = 40,
	oxygenic = 60,
	great_oxidation = 120,
	multicellular = 120,
	land = 150,
	forests = 150,
	wildfire = 80,
	fire_makers = 250,
	flight = 120,
	recovery = 100,
	tool_users = 200,
	societies = 200,
	language = 400,
	flowers = 120,
	backbones = 150,
	eggs_on_land = 100,
	reefs = 100,
	grasslands = 100,
	colonies = 120,
	farmers = 400,
	metal = 400,
	writing = 500,
}

rules.bonuses = bonuses

-- m = { slug, myr }
rules.bonus = function(m)
	return bonuses[m.slug] or 50
end
