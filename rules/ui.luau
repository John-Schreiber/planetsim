--!strict
-- Declarative UI specs: edit and save to hot-reload the panel layout
-- without touching Rust. Rust passes plain context tables and renders the
-- returned node tree (`rules.ui.<panel>(ctx)` -> `UiPanelSpec`).

rules.ui = rules.ui or {}

local function kv(key: string, value: string, role: string?): { [string]: any }
	return { kind = "key_value", key = key, value = value, role = role }
end

local function text(msg: string, opts: { size: number?, role: string?, bold: boolean? }?): { [string]: any }
	local o = opts or {}
	return { kind = "text", text = msg, size = o.size, role = o.role, bold = o.bold }
end

rules.ui.inspect = function(ctx: any)
	local nodes: { any } = {}
	local elev = ctx.elevation_m or 0
	local temp = ctx.temp_c or 0
	local fert_pct = (ctx.fertility or 0) * 100

	if ctx.is_land then
		table.insert(nodes, {
			kind = "row",
			gap = 12,
			children = {
				kv("land", string.format("%.0f m", elev), "accent"),
				kv("temp", string.format("%.0f °C", temp), "accent"),
				kv("rain", string.format("%.2f m/yr", ctx.precip_m_yr or 0), "accent"),
			},
		})
		local soil_row = {
			kv("soil", string.format("%.0f %%", fert_pct), if fert_pct >= 50 then "good" else "default"),
		}
		if ctx.vegetation_pct ~= nil then
			table.insert(soil_row, kv("plant cover", string.format("%.0f %%", ctx.vegetation_pct), "default"))
		end
		table.insert(nodes, { kind = "row", gap = 12, children = soil_row })
		if ctx.ground and ctx.ground ~= "" then
			table.insert(nodes, text(ctx.ground, { role = "dim" }))
		end
	else
		table.insert(nodes, {
			kind = "row",
			gap = 12,
			children = {
				kv("sea", string.format("%.0f m deep", -elev), "accent"),
				kv("temp", string.format("%.0f °C", temp), "accent"),
			},
		})
		table.insert(nodes, kv("nutrients", string.format("%.0f %%", fert_pct), if fert_pct >= 50 then "good" else "default"))
	end

	local species = ctx.species or {}
	table.insert(nodes, { kind = "divider" })

	if #species == 0 then
		table.insert(nodes, text("nothing lives here", { role = "dim" }))
	else
		local total = ctx.total_species or #species
		local era = if ctx.era and ctx.era ~= "" then string.format(", %s era", ctx.era) else ""
		table.insert(
			nodes,
			text(
				string.format("%d species in %d orders here%s (click an order for its field guide)", total, ctx.total_orders or #species, era),
				{ size = 12, role = "dim" }
			)
		)
		local list: { any } = {}
		for _, sp in species do
			local label = string.format("%3.0f %%  %s (%s) · %d species", sp.share_pct or 0, sp.name or "", sp.kind or "", sp.species_here or 1)
			if sp.drawn and sp.drawn ~= "" then
				label = label .. ", e.g. " .. sp.drawn
			end
			table.insert(list, {
				kind = "button",
				label = label,
				action = "guide_lineage:" .. tostring(sp.lineage_id or 0),
			})
		end
		table.insert(nodes, { kind = "col", gap = 2, children = list })
		if ctx.lead_genus and ctx.lead_genus ~= "" and ctx.lead_etymology and ctx.lead_etymology ~= "" then
			table.insert(nodes, { kind = "divider" })
			table.insert(nodes, kv(ctx.lead_genus, ctx.lead_etymology, "dim"))
		end
		if (ctx.total_orders or #species) > #species then
			table.insert(nodes, text(string.format("… and %d more orders", (ctx.total_orders or #species) - #species), { size = 12, role = "dim" }))
		end
	end

	return {
		title = ctx.lat_lon,
		nodes = nodes,
	}
end

rules.ui.status = function(ctx: any)
	local left: { any } = {}
	if ctx.where_text and ctx.where_text ~= "" then
		table.insert(left, text(ctx.where_text, { size = 12, role = "accent" }))
	end
	if ctx.altitude_km ~= nil then
		table.insert(left, kv("alt", string.format("%.0f km", ctx.altitude_km), "default"))
	end
	if ctx.layer and ctx.layer ~= "" then
		table.insert(left, kv("layer", ctx.layer, "default"))
	end
	if ctx.tool and ctx.tool ~= "" then
		local cost_str = if type(ctx.cost) == "number"
			then string.format("%.0f credits", ctx.cost)
			else tostring(ctx.cost or "")
		local tool_val = if cost_str ~= "" then string.format("%s (%s)", ctx.tool, cost_str) else ctx.tool
		table.insert(left, kv("tool", tool_val, "default"))
	end
	if ctx.paused then
		table.insert(left, text("PAUSED", { size = 12, role = "warn", bold = true }))
	end
	if ctx.mouselook then
		table.insert(left, text("LOOK", { size = 12, role = "good", bold = true }))
	end

	return {
		nodes = {
			{ kind = "row", gap = 14, children = left },
		},
	}
end
