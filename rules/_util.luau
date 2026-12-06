--!strict
-- Shared helpers for rules/*.luau.
-- Files whose names start with `_` are loaded before all other rules scripts.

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

local function find_by_key(list: { any }, key: string): any?
	for _, x in list do
		if x.key == key then
			return x
		end
	end
	return nil
end

rules.util = {
	pick = pick,
	weighted = weighted,
	find_by_key = find_by_key,
}
