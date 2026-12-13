//! Repository save/scenario filesystem helpers and world startup/persistence.

use std::path::{Path, PathBuf};

use sim::{Params, World};

use super::protocol::Start;

/// The scenario a bare `app LEVEL SEED` starts, at that level and seed.
pub(crate) const DEFAULT_SCENARIO: &str = "generated-modern";

/// Repository folders for saves and scenarios.
///
/// A published build run against another worktree (`scripts/published.ps1`)
/// sets `PLANETSIM_DATA` to that worktree's root, and `PLANETSIM_RULES` for
/// the rules folder; otherwise the checkout this build was compiled from.
pub(crate) fn repo_dir(name: &str) -> PathBuf {
    if name == "rules"
        && let Some(r) = std::env::var_os("PLANETSIM_RULES")
    {
        return PathBuf::from(r);
    }
    if let Some(root) = std::env::var_os("PLANETSIM_DATA") {
        return PathBuf::from(root).join(name);
    }
    let app = Path::new(env!("CARGO_MANIFEST_DIR"));
    app.parent().unwrap_or(app).join(name)
}

/// A new planet from `params`; sea level is solved afresh.
pub(super) fn fresh_world(level: u32, seed: u32, mut params: Params) -> World {
    params.sea_level_m = 0.0;
    World::new(level, seed, params)
}

/// Build the starting planet, or explain why not. Also says whether the
/// world is new (it then needs its own traits and bodies, `new_life`) or
/// restored exactly (a save, or a scenario's snapshot).
///
/// The knob `numerics.leaf_level` is set to the opened world's level, so
/// the knob panel shows the level in play and Restart and New seed build
/// at the knob's level (the same one unless it was changed in the panel).
pub(super) fn open(start: &Start) -> Result<(World, String, bool), String> {
    open_world(start).map(|(mut world, note, fresh)| {
        world.params.leaf_level = world.space.finest_level() as u32;
        (world, note, fresh)
    })
}

fn open_world(start: &Start) -> Result<(World, String, bool), String> {
    use sim::scenario::Opened;
    match start {
        Start::Generate(level, seed) => {
            // The default generated scenario at this level and seed; Earth
            // defaults if it's missing.
            let dir = repo_dir("scenarios").join(DEFAULT_SCENARIO);
            let Ok(mut s) = sim::scenario::Scenario::read(&dir) else {
                return Ok((World::new(*level, *seed, Params::default()), String::new(), true));
            };
            (s.manifest.level, s.manifest.seed) = (*level, *seed);
            let (world, _) = s.build().map_err(|e| format!("scenario {}: {e}", dir.display()))?;
            Ok((world, String::new(), true))
        }
        Start::Scenario(dir) => {
            let scenario = sim::scenario::Scenario::read(dir).map_err(|e| format!("scenario: {e}"))?;
            let name = scenario.manifest.name.clone();
            let (world, how) = scenario.open().map_err(|e| format!("scenario {name}: {e}"))?;
            let mut note = format!("opened scenario \"{name}\" (level {})", world.space.finest_level() as u32);
            let report = match how {
                Opened::Exact => {
                    let snap = scenario.manifest.snapshot.as_ref().map(|f| dir.join(f));
                    return Ok((world, note + ", exactly as saved" + &data_note(snap.as_deref()), false));
                }
                Opened::Built(r) => r,
                Opened::Rebuilt(why, r) => {
                    note += &format!("\nits snapshot can't be read ({why}): built from its maps, with new life");
                    r
                }
            };
            if let Some(r) = report {
                note += &format!("\n{r}");
            }
            Ok((world, note, true))
        }
        Start::Load(path) => {
            let world = World::load(path).map_err(|e| format!("load {}: {e}", path.display()))?;
            let note = format!("loaded {} ({:.1} Myr, level {})", path.display(), world.time_yr / 1e6, world.space.finest_level() as u32)
                + &data_note(Some(path));
            Ok((world, note, false))
        }
    }
}

/// Where the data and mods differ from the ones a snapshot was saved with
/// (its header), as lines to add to the open notice; empty if they agree.
fn data_note(snapshot: Option<&Path>) -> String {
    let Some(info) = snapshot.and_then(|p| sim::snapshot::peek(p).ok()) else {
        return String::new();
    };
    info.data_differences().iter().map(|d| format!("\n{d}: it runs on, but won't replay as saved")).collect()
}

/// Save `world` to `saves/quick.psnap` (`named = false`) or a timestamped snapshot.
pub(super) fn save_world(world: &World, named: bool) -> String {
    let dir = repo_dir("saves");
    let name = if named {
        format!("{}-{:.1}Myr.{}", world.seed, world.time_yr / 1e6, sim::snapshot::EXTENSION)
    } else {
        format!("quick.{}", sim::snapshot::EXTENSION)
    };
    let path = dir.join(name);
    match std::fs::create_dir_all(&dir)
        .map_err(|e| e.to_string())
        .and_then(|_| world.save(&path).map_err(|e| e.to_string()))
    {
        Ok(()) => format!("saved {}", path.display()),
        Err(e) => format!("save failed: {e}"),
    }
}

/// Save `world` as a scenario under `scenarios/`, in a new folder named
/// after it (never over an existing one). Returns the note to show.
pub(super) fn save_scenario(world: &World, name: &str, description: &str) -> String {
    let root = repo_dir("scenarios");
    let base = sim::scenario::folder_name(name);
    let mut dir = root.join(&base);
    let mut n = 2;
    while dir.exists() {
        dir = root.join(format!("{base}-{n}"));
        n += 1;
    }
    match sim::scenario::save(world, &dir, name.trim(), description.trim()) {
        Ok(_) => format!("saved scenario \"{}\" to {}", name.trim(), dir.display()),
        Err(e) => format!("saving scenario failed: {e}"),
    }
}

/// Scenario folders (those with a manifest), sorted by name.
pub(crate) fn scenario_dirs() -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = std::fs::read_dir(repo_dir("scenarios"))
        .map(|it| it.filter_map(|e| e.ok()).map(|e| e.path()).filter(|p| p.join("scenario.toml").is_file()).collect())
        .unwrap_or_default();
    dirs.sort();
    dirs
}
