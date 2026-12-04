--!strict
-- What each tool costs. a = { size_km, strength, lead_myr }; w is the world
-- as in credits.luau (o2_bar, fire, biomass, ...).
-- Return nil to forbid an action outright.
--
-- Broad, violent actions cost the most up front; the planet's own response
-- (dead life, lost income) is the rest of the bill, and the rules don't add
-- to it (DESIGN.md, "Why meddling costs you: natural penalties only").

-- An impact's energy grows with the cube of its size; ordering it ahead
-- needs only a small nudge (lead time is leverage).
rules.cost.impact = function(a)
	local lead = math.max(a.lead_myr, 0.1)
	return 2 * a.size_km ^ 3 / math.sqrt(lead / 0.1)
end

rules.cost.comet = function(a)
	return rules.cost.impact(a) * 0.8
end

-- A meteor shower: many small bodies.
rules.cost.shower = function(a)
	return 300
end

-- Brushes are charged as they work: strength is the height moved, m. The
-- default 500 km brush moves 1500 m a second, about 50 credits a second.
rules.cost.raise = function(a)
	return 0.00007 * a.size_km * math.abs(a.strength)
end
rules.cost.lower = rules.cost.raise

rules.cost.plume = function(a)
	return 150 * a.strength
end

-- Acting on life directly.
rules.cost.cull = function(a)
	-- a.strength is the share killed: wiping out a 500 km brush costs 50.
	return 0.1 * a.size_km * a.strength
end
rules.cost.carry = function(a)
	return 80
end

-- Setting land alight. Fire needs oxygen: below about 0.15 bar nothing
-- burns, so the rules refuse rather than charge for a match that won't
-- catch. Where fire is already common it is cheap (a spark in dry country);
-- on a planet that rarely burns it is dearer. The default 500 km brush
-- costs 40 on a fire-prone planet, about 100 on a damp one.
rules.cost.ignite = function(a, w)
	if w.o2_bar < 0.15 then
		return nil
	end
	return (20 + 0.04 * a.size_km) * (1.5 - math.min(w.fire, 1))
end
