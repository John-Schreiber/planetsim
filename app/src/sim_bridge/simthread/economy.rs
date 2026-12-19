//! Rules VM integration on the simulation thread: economy (credits, charges,
//! tool price previews), pace calculation, generated life/body traits, and
//! meteor shower salvos.

use sim::World;

use crate::input::interact::Tool;
use crate::sim_bridge::mailbox::SimMailbox;

/// How many traits the rules make for a new world.
const WORLD_TRAITS: u32 = 16;

/// How many body plans of its own a new world asks for.
const WORLD_BODIES: u32 = 6;

/// Pay for a player action from the ledger, at the rules' price.
pub(super) fn charge(world: &mut World, rules: &rules::Rules, a: &rules::Action, what: &str) -> Result<(), String> {
    let myr = world.time_yr / 1e6;
    match rules.cost(a, &rules_world(world)) {
        rules::CostResult::Forbidden(Some(why)) => Err(format!("{what}: {why}")),
        rules::CostResult::Forbidden(None) => Err(format!("the rules don't allow {what}")),
        rules::CostResult::Allowed(c) if world.ledger.spend(myr, c, what) => Ok(()),
        rules::CostResult::Allowed(c) => Err(format!("{what} costs {c:.0} credits; you have {:.0}", world.ledger.credits)),
    }
}

/// Note a refused action (shown once per message every few seconds, so a
/// held brush doesn't flood the notices).
pub(super) fn refuse(refusal: &mut Option<String>, m: String) {
    *refusal = Some(m);
}

/// The world as the rules see it.
pub(super) fn rules_world(world: &World) -> rules::World {
    let s = world.rules_world_snapshot();
    let all_milestones = sim::milestones::milestones();
    let reached_milestones = world
        .life
        .reached
        .iter()
        .filter_map(|r| all_milestones.get(r.milestone as usize).map(|m| m.key.clone()))
        .collect();
    rules::World {
        myr: s.myr,
        biomass: s.biomass,
        alive: s.alive as f64,
        ways: s.ways as f64,
        complex: s.complex as f64,
        temperature_c: s.temperature_c,
        o2_bar: s.o2_bar,
        co2_ppm: s.co2_ppm,
        land_biomass: s.land_biomass,
        fire: s.fire,
        tool_users: s.tool_users,
        oxygenic_share: s.oxygenic_share,
        multicellular_share: s.multicellular_share,
        flight_share: s.flight_share,
        land_share: s.land_share,
        tool_user_share: s.tool_user_share,
        reached_milestones,
    }
}

/// Game speed (Myr per second) from `rules.pace(w, mode)` (hot-reloadable).
pub(crate) fn life_pace(world: &World, rules: &rules::Rules) -> f64 {
    rules.pace(&rules_world(world), "gameplay")
}

/// Generate a meteor shower salvo on the sim thread's sole `Rules` VM.
pub(super) fn shower_drops(world: &World, rules: &rules::Rules, seed: u64) -> Vec<rules::ShowerDrop> {
    rules.shower(&rules_world(world), seed)
}

/// Evaluate every tool's preview price on the sim thread's sole `Rules` VM and
/// publish the snapshot to the UI thread via `mailbox`.
pub(super) fn publish_tool_prices(world: &World, rules: &rules::Rules, brush_km: f32, mailbox: &SimMailbox) {
    let w = rules_world(world);
    let prices = Tool::ALL.map(|tool| rules.cost(&tool.preview_action(brush_km as f64), &w));
    mailbox.set_tool_prices(prices);
}

pub(super) fn credit(world: &mut World, rules: &rules::Rules, dt_myr: f64) -> (f64, Vec<String>) {
    let w = rules_world(world);
    let rate = rules.income(&w);
    world.ledger.earn(rate * dt_myr);
    let notes = world.pay_new_rewards(
        |slug, myr| rules.bonus(&rules::Milestone { slug: slug.to_string(), myr }),
        |spec, myr| {
            rules.discovery(&rules::Discovery {
                slug: spec.slug.clone(),
                name: spec.name.clone(),
                generated: spec.generated,
                myr,
            })
        },
    );
    (rate, notes)
}

/// Give a newly made world its own traits (`rules.traits` in
/// rules/life.luau), once. Saves already carry theirs, so this is never
/// called on a loaded world. Returns notes for the player.
pub(super) fn new_life(world: &mut World, rules: &rules::Rules) -> Vec<String> {
    let ctx = world.life_context(WORLD_TRAITS);
    let mut notes = match rules.generate::<_, Vec<sim::traits::TraitRow>>("traits", &ctx, world.seed as u64 ^ 0x7ea1_7500) {
        Ok(None) => Vec::new(),
        Ok(Some(rows)) => {
            let mut notes = world.add_generated_traits(&rows);
            let made: Vec<String> = world.life.generated.iter().map(|t| t.name.clone()).collect();
            if !made.is_empty() {
                notes.insert(0, format!("this world's own traits: {}", made.join(", ")));
            }
            notes
        }
        Err(e) => vec![format!("rules: {e}")],
    };
    notes.extend(new_bodies(world, rules));
    notes
}

/// Give a newly made world its own body plans and trait marks for the
/// plates (`rules.bodies` in rules/bodies.luau), after its traits.
fn new_bodies(world: &mut World, rules: &rules::Rules) -> Vec<String> {
    let ctx = world.body_context(WORLD_BODIES);
    match rules.generate::<_, sim::bodies::WorldBodies>("bodies", &ctx, world.seed as u64 ^ 0xb0d1_e500) {
        Ok(None) => Vec::new(),
        Ok(Some(b)) => world.add_bodies(b),
        Err(e) => vec![format!("rules: {e}")],
    }
}
