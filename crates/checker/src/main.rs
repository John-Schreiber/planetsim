//! `planetsim-check`: the headless checker (`docs/data-schemas.md` §5,
//! replan "Build-free work runs against a previous build").
//!
//! Runs from a published build (`scripts/published.ps1`) against a
//! worktree's data, rules and mods, so an agent without the build slot can
//! check its work without compiling:
//!
//! ```text
//! planetsim-check [--data <worktree>] [--rules <dir>] [--mods <dir> | --no-mods]
//!                 [--run <steps>] [--level <n>] [--seed <n>] [--json]
//! ```
//!
//! - `--data`: the worktree root whose data files to check (default
//!   `PLANETSIM_DATA`; without either, the build's embedded data).
//! - `--rules`: the Luau rules folder (default `PLANETSIM_RULES`, else
//!   `<worktree>/rules`).
//! - `--mods`: the mods folder with its `mods.toml` (default
//!   `PLANETSIM_MODS`, else `<worktree>/mods` if it exists).
//! - `--run`: also run a seeded world for that many 0.1 Myr steps on the
//!   checked data and print its digest (`World::digest`), so two builds or
//!   two data sets compare in one line.
//!
//! What it checks today: every table on the data loader (`space`, `shells`,
//! `schedule`, `refinement`, `fields`, `mod_policy`, the knob defaults,
//! `coasts`) with the game's own loaders and range checks; the mod list and
//! manifests; the tables still compiled in (traits, capabilities,
//! milestones, biospheres, bodies, roots, palette) with their parse checks,
//! plus a needs-Rust note when the worktree's copy differs from the build's
//! (the game won't see the change until the table moves to the loader,
//! `docs/sim-space.md` §13); the Luau rules load. Not yet: patches and the
//! table registry, cross-references between tables, the Luau environments
//! (data-schemas §5 B7, C, D17, E, F19–22).
//!
//! Exit code: 0 clean, 1 any error, 2 only needs-Rust notes.

use std::path::{Path, PathBuf};
use std::time::Instant;

use serde::Serialize;
use sim_core::data::{DataError, DataFile, Roots, core_layer_in, data_layers_in};

/// How bad a message is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "kebab-case")]
enum Severity {
    Info,
    Note,
    NeedsRust,
    Error,
}

#[derive(Clone, Debug, Serialize)]
struct Msg {
    severity: Severity,
    /// Stable code, e.g. `E-DATA-001`.
    code: &'static str,
    file: String,
    message: String,
}

#[derive(Debug, Default, Serialize)]
struct Report {
    data: Option<String>,
    rules: Option<String>,
    mods: Vec<String>,
    messages: Vec<Msg>,
    /// `--run`: digest at step 0 and at the end, steps and ms per step.
    run: Option<RunReport>,
}

#[derive(Debug, Serialize)]
struct RunReport {
    level: u32,
    seed: u32,
    steps: usize,
    digest_start: String,
    digest_end: String,
    ms_per_step: f64,
    space_hash: String,
}

impl Report {
    fn push(&mut self, severity: Severity, code: &'static str, file: impl Into<String>, message: impl Into<String>) {
        self.messages.push(Msg { severity, code, file: file.into(), message: message.into() });
    }

    fn data_error(&mut self, e: &DataError) {
        let sev = if e.message.starts_with("needs Rust") { Severity::NeedsRust } else { Severity::Error };
        self.push(sev, if sev == Severity::NeedsRust { "N-RUST-001" } else { "E-DATA-001" }, &e.file, format!("{} ({})", e.message, e.source));
    }

    fn exit_code(&self) -> i32 {
        let worst = self.messages.iter().map(|m| m.severity).max().unwrap_or(Severity::Info);
        match worst {
            Severity::Error => 1,
            Severity::NeedsRust => 2,
            _ => 0,
        }
    }
}

#[derive(Debug, Default)]
struct Opts {
    data: Option<PathBuf>,
    rules: Option<PathBuf>,
    mods: Option<PathBuf>,
    no_mods: bool,
    run: Option<usize>,
    level: u32,
    seed: u32,
    json: bool,
}

const USAGE: &str = "usage: planetsim-check [--data <worktree>] [--rules <dir>] [--mods <dir> | --no-mods] [--run <steps>] [--level <n>] [--seed <n>] [--json] | planetsim-check vocab marks [--markdown]";

fn parse_args(args: &[String]) -> Result<Opts, String> {
    let mut o = Opts { level: 4, seed: 1, ..Opts::default() };
    let mut i = 0;
    let value = |i: &mut usize| -> Result<String, String> {
        *i += 1;
        args.get(*i).cloned().ok_or_else(|| format!("{} needs a value", args[*i - 1]))
    };
    while i < args.len() {
        match args[i].as_str() {
            "--data" => o.data = Some(PathBuf::from(value(&mut i)?)),
            "--rules" => o.rules = Some(PathBuf::from(value(&mut i)?)),
            "--mods" => o.mods = Some(PathBuf::from(value(&mut i)?)),
            "--no-mods" => o.no_mods = true,
            "--run" => o.run = Some(value(&mut i)?.parse().map_err(|e| format!("--run: {e}"))?),
            "--level" => o.level = value(&mut i)?.parse().map_err(|e| format!("--level: {e}"))?,
            "--seed" => o.seed = value(&mut i)?.parse().map_err(|e| format!("--seed: {e}"))?,
            "--json" => o.json = true,
            "-h" | "--help" => return Err(USAGE.into()),
            a => return Err(format!("unknown argument {a:?}\n{USAGE}")),
        }
        i += 1;
    }
    if o.data.is_none() {
        o.data = std::env::var_os("PLANETSIM_DATA").map(PathBuf::from);
    }
    if o.rules.is_none() {
        o.rules = std::env::var_os("PLANETSIM_RULES").map(PathBuf::from).or_else(|| o.data.as_ref().map(|d| d.join("rules")));
    }
    if o.mods.is_none() && !o.no_mods {
        o.mods = std::env::var_os("PLANETSIM_MODS").map(PathBuf::from).or_else(|| o.data.as_ref().map(|d| d.join("mods")).filter(|d| d.is_dir()));
    }
    if o.no_mods {
        o.mods = None;
    }
    Ok(o)
}

/// The roots the checked data come from. Mod-list problems are errors here
/// (the game would drop the mods with a warning).
fn resolve_roots(o: &Opts, report: &mut Report) -> Roots {
    let reserved = toml_reserved();
    match Roots::explicit(o.data.clone(), o.mods.as_deref(), &reserved) {
        Ok(r) => r,
        Err(e) => {
            report.push(Severity::Error, "E-MOD-001", "mods.toml", e);
            Roots { dev_root: o.data.clone(), ..Roots::default() }
        }
    }
}

/// The reserved mod ids from the embedded policy (as the game does).
fn toml_reserved() -> Vec<String> {
    #[derive(serde::Deserialize)]
    struct P {
        #[serde(default)]
        reserved: Vec<String>,
    }
    toml::from_str::<P>(sim_core::data::mod_policy_file().embedded).map(|p| p.reserved).unwrap_or_default()
}

/// A singleton table: core layer, parsed and checked by `parse`.
fn singleton<T>(report: &mut Report, roots: &Roots, f: &DataFile, parse: impl Fn(&str) -> Result<T, String>) -> Option<T> {
    let layer = match core_layer_in(roots, f) {
        Ok(l) => l,
        Err(e) => {
            report.data_error(&e);
            return None;
        }
    };
    match parse(&layer.text) {
        Ok(t) => {
            report.push(Severity::Info, "I-DATA-001", f.name, format!("parses ({})", layer.source));
            Some(t)
        }
        Err(m) => {
            report.data_error(&DataError::new(f.name, layer.source.clone(), m));
            None
        }
    }
}

/// Check the tables on the data loader.
fn check_loader_tables(report: &mut Report, roots: &Roots) {
    use sim_space::config::{ShellsConfig, SpaceConfig};
    use sim_space::{RefineConfig, ScheduleConfig};

    singleton(report, roots, &SpaceConfig::file(), SpaceConfig::parse);
    singleton(report, roots, &ShellsConfig::file(), ShellsConfig::parse);
    singleton(report, roots, &sim_core::data::mod_policy_file(), |t| {
        let p: sim_core::data::ModPolicy = toml::from_str(t).map_err(|e| e.to_string())?;
        if p.format != 1 { Err(format!("format {} is not 1", p.format)) } else { Ok(p) }
    });
    let mut ctx = sim_detail::tables::ValidationContext::default();
    for d in sim::fields::all() {
        ctx.fields.insert(d.id.to_string());
    }
    for k in sim::knobs::KNOBS {
        ctx.knobs.insert(k.key.to_string());
        ctx.knobs.insert(format!("core:{}", k.key));
    }
    match data_layers_in(roots, &ScheduleConfig::file()).and_then(|l| ScheduleConfig::from_layers(&l)) {
        Ok(s) => {
            for p in s.processes() {
                ctx.processes.insert(p.to_string());
            }
            report.push(Severity::Info, "I-DATA-001", "schedule.toml", format!("{} processes", s.processes().count()));
        }
        Err(e) => report.data_error(&e),
    }
    match data_layers_in(roots, &RefineConfig::file()).and_then(|l| RefineConfig::from_layers(&l)) {
        Ok(r) => {
            if let Err(missing) = r.bind(&sim::signals::SIGNALS) {
                for m in missing {
                    report.push(Severity::Error, "E-DATA-002", "refinement.toml", m);
                }
            }
            report.push(Severity::Info, "I-DATA-001", "refinement.toml", format!("max_level {}, budget {}", r.max_level, r.budget));
        }
        Err(e) => report.data_error(&e),
    }
    let fields = sim_space::fields::fields_file();
    match data_layers_in(roots, &fields).and_then(|l| {
        let mut set = sim_space::FieldSet::new(0);
        set.load_data(fields.name, &l).map(|_| set)
    }) {
        Ok(set) => {
            for (_, d) in set.decls() {
                ctx.fields.insert(d.id.to_string());
            }
            report.push(Severity::Info, "I-DATA-001", "fields.toml", format!("{} data fields", set.decls().count()));
        }
        Err(e) => report.data_error(&e),
    }
    match sim::knobs::load_defaults_in(roots) {
        Ok(rows) => {
            let rust = sim::Params::rust_defaults();
            let changed = rows.iter().filter(|(k, v)| rust.knob(k).map(f64::to_bits) != Some(v.to_bits())).count();
            report.push(Severity::Info, "I-DATA-001", "knobs/*.toml", format!("{} knob defaults, {changed} differ from the built-in values", rows.len()));
        }
        Err(e) => report.data_error(&e),
    }
    match sim::coast::CoastTable::load_in(roots) {
        Ok(t) => report.push(Severity::Info, "I-DATA-001", "coasts.toml", format!("{} coast types", t.types.len())),
        Err(e) => report.data_error(&e),
    }
    match sim::baseline::pulse::PulseConfig::load_in(roots) {
        Ok(p) => report.push(
            Severity::Info,
            "I-DATA-001",
            "pulse.toml",
            format!("field_peak <= {}, cost_spread <= {}", p.field_peak_ratio_max, p.cost_spread_max),
        ),
        Err(e) => report.data_error(&e),
    }
    check_layer1_tables(report, roots, &ctx);
}

/// Check every Layer 1 table (`bands`, `detail`, `patterns`, `materials`,
/// `looks`, `weather`, `microclimate`, `roles`, `marks`, `pace`, `scenes`)
/// and run cross-table validation.
fn check_layer1_tables(report: &mut Report, roots: &Roots, ctx: &sim_detail::tables::ValidationContext) {
    use sim_detail::scene::ScenesTable;
    use sim_detail::tables::{
        BandsTable, DetailTable, LooksTable, MarksTable, MaterialsTable, MicroclimateTable, PaceTable, PatternsTable, RolesTable, StrataTable, WeatherTable,
    };

    let bands = match BandsTable::load_in(roots) {
        Ok(t) => {
            report.push(Severity::Info, "I-DATA-001", "bands.toml", format!("{} bands, {} mosaic processes", t.bands.len(), t.mosaic.process.len()));
            Some(t)
        }
        Err(e) => { report.data_error(&e); None }
    };
    match DetailTable::load_in(roots) {
        Ok(_) => report.push(Severity::Info, "I-DATA-001", "detail.toml", "7 detail sections"),
        Err(e) => report.data_error(&e),
    }
    let patterns = match PatternsTable::load_in(roots) {
        Ok(t) => {
            report.push(Severity::Info, "I-DATA-001", "patterns.toml", format!("{} patterns", t.rows.len()));
            Some(t)
        }
        Err(e) => { report.data_error(&e); None }
    };
    let materials = match MaterialsTable::load_in(roots) {
        Ok(t) => {
            report.push(Severity::Info, "I-DATA-001", "materials.toml", format!("{} materials", t.rows.len()));
            Some(t)
        }
        Err(e) => { report.data_error(&e); None }
    };
    let strata = match StrataTable::load_in(roots) {
        Ok(t) => {
            report.push(
                Severity::Info,
                "I-DATA-001",
                "strata.toml",
                format!("{} named columns, {} stratum rules", t.columns.len(), t.rules.len()),
            );
            Some(t)
        }
        Err(e) => { report.data_error(&e); None }
    };
    let looks = match LooksTable::load_in(roots) {
        Ok(t) => {
            report.push(Severity::Info, "I-DATA-001", "looks.toml", format!("{} bindings", t.bindings.len()));
            Some(t)
        }
        Err(e) => { report.data_error(&e); None }
    };
    let weather = match WeatherTable::load_in(roots) {
        Ok(t) => {
            report.push(Severity::Info, "I-DATA-001", "weather.toml", format!("{} weather types", t.rows.len()));
            Some(t)
        }
        Err(e) => { report.data_error(&e); None }
    };
    let micro = match MicroclimateTable::load_in(roots) {
        Ok(t) => {
            report.push(
                Severity::Info,
                "I-DATA-001",
                "microclimate.toml",
                format!("{} life responses, {} modifiers", t.life_responses.len(), t.modifiers.len()),
            );
            Some(t)
        }
        Err(e) => { report.data_error(&e); None }
    };
    let roles = match RolesTable::load_in(roots) {
        Ok(t) => {
            report.push(
                Severity::Info,
                "I-DATA-001",
                "roles.toml",
                format!("{} roles, {} figures, {} budgets", t.roles.len(), t.figures.len(), t.budgets.len()),
            );
            Some(t)
        }
        Err(e) => { report.data_error(&e); None }
    };
    let marks = match MarksTable::load_in(roots) {
        Ok(t) => {
            report.push(Severity::Info, "I-DATA-001", "marks.toml", format!("{} mark kinds", t.kinds.len()));
            Some(t)
        }
        Err(e) => { report.data_error(&e); None }
    };
    let pace = match PaceTable::load_in(roots) {
        Ok(t) => {
            report.push(Severity::Info, "I-DATA-001", "pace.toml", format!("{} eras, {} eases", t.eras.len(), t.eases.len()));
            Some(t)
        }
        Err(e) => { report.data_error(&e); None }
    };
    let scenes = match ScenesTable::load_in(roots) {
        Ok(t) => {
            report.push(Severity::Info, "I-DATA-001", "scenes.toml", format!("{} scene presets", t.scenes.len()));
            Some(t)
        }
        Err(e) => { report.data_error(&e); None }
    };

    let mut issues = Vec::new();
    if let (Some(m), Some(p)) = (&materials, &patterns) {
        m.validate_against(p, &mut issues);
    }
    if let (Some(st), Some(m)) = (&strata, &materials) {
        st.validate_against(m, &mut issues);
    }
    if let (Some(l), Some(m)) = (&looks, &materials) {
        l.validate_against(m, ctx, &mut issues);
    }
    if let Some(mu) = &micro {
        mu.validate_against(ctx, &mut issues);
    }
    if let (Some(r), Some(b)) = (&roles, &bands) {
        r.validate_against(b, &mut issues);
    }
    if let (Some(mk), Some(b), Some(m)) = (&marks, &bands, &materials) {
        mk.validate_against(b, m, ctx, &mut issues);
    }
    if let Some(pc) = &pace {
        pc.validate_against(ctx, &mut issues);
    }
    if let (Some(sc), Some(b), Some(m), Some(r), Some(mk), Some(w)) = (&scenes, &bands, &materials, &roles, &marks, &weather) {
        sc.validate_against(b, m, r, mk, w, &mut issues);
    }
    for issue in issues {
        if issue.needs_rust {
            report.push(Severity::NeedsRust, "N-RUST-003", issue.file, issue.message);
        } else {
            report.push(Severity::Error, "E-DATA-003", issue.file, issue.message);
        }
    }
}

/// A table still compiled in with `include_str!`: its worktree path, the
/// build's copy, and the game's own check.
struct Compiled {
    rel: &'static str,
    file: DataFile,
    check: fn(&str) -> Result<String, String>,
}

fn compiled_tables() -> Vec<Compiled> {
    vec![
        Compiled {
            rel: "crates/sim/data/traits.toml",
            file: sim_core::data_file!("../sim/data", "traits.toml"),
            check: |t| sim::traits::parse(t).map(|v| format!("{} traits", v.len())),
        },
        Compiled {
            rel: "crates/sim/data/capabilities.toml",
            file: sim_core::data_file!("../sim/data", "capabilities.toml"),
            check: |t| sim::traits::parse_capabilities(t).map(|v| format!("{} capabilities", v.len())),
        },
        Compiled {
            rel: "crates/sim/data/milestones.toml",
            file: sim_core::data_file!("../sim/data", "milestones.toml"),
            check: |t| sim::milestones::parse(t).map(|v| format!("{} milestones", v.len())),
        },
        Compiled {
            rel: "crates/sim/data/biospheres.toml",
            file: sim_core::data_file!("../sim/data", "biospheres.toml"),
            check: |t| sim::biospheres::parse(t).map(|v| format!("{} biospheres", v.len())),
        },
        Compiled {
            rel: "crates/sim/data/bodies.toml",
            file: sim_core::data_file!("../sim/data", "bodies.toml"),
            check: |t| sim::bodies::check(t).map(|(p, m)| format!("{p} plans, {m} marks")),
        },
        Compiled {
            rel: "crates/sim/data/roots.toml",
            file: sim_core::data_file!("../sim/data", "roots.toml"),
            check: |t| sim::names::check_roots(t).map(|(r, e, f)| format!("{r} roots, {e} endings, {f} form roots")),
        },
        Compiled {
            rel: "crates/sim/data/palette.toml",
            file: sim_core::data_file!("../sim/data", "palette.toml"),
            check: |t| sim::palette::parse(t).map(|p| format!("{} coast colours", p.coast.len())),
        },
    ]
}

/// Check the compiled-in tables: the worktree's copy if there is one.
fn check_compiled_tables(report: &mut Report, data: Option<&Path>) {
    for c in compiled_tables() {
        let (text, from_worktree) = match data.map(|d| d.join(c.rel)) {
            Some(p) => match std::fs::read_to_string(&p) {
                Ok(t) => (t, true),
                Err(e) => {
                    report.push(Severity::Error, "E-DATA-002", c.rel, format!("{}: {e}", p.display()));
                    continue;
                }
            },
            None => (c.file.embedded.to_string(), false),
        };
        match (c.check)(&text) {
            Ok(summary) => report.push(Severity::Info, "I-DATA-001", c.rel, summary),
            Err(m) => report.push(Severity::Error, "E-DATA-001", c.rel, m),
        }
        if from_worktree && text.replace("\r\n", "\n") != c.file.embedded.replace("\r\n", "\n") {
            report.push(
                Severity::NeedsRust,
                "N-RUST-002",
                c.rel,
                "differs from this build's compiled-in copy: the game reads the compiled copy until the table moves to the data loader (sim-space §13), so the change needs a build",
            );
        }
    }
}

/// Load the Luau rules the way the game does.
fn check_rules(report: &mut Report, dir: Option<&Path>) {
    let Some(dir) = dir else {
        report.push(Severity::Note, "N-RULES-001", "rules", "no rules folder given (--rules, PLANETSIM_RULES or --data)");
        return;
    };
    if !dir.is_dir() {
        report.push(Severity::Error, "E-RULES-001", dir.display().to_string(), "not a folder");
        return;
    }
    let r = rules::Rules::load(dir);
    match &r.error {
        Some(e) => report.push(Severity::Error, "E-RULES-002", dir.display().to_string(), e.clone()),
        None => report.push(Severity::Info, "I-RULES-001", dir.display().to_string(), "rules load"),
    }
}

/// A short seeded world on the checked data (the process-wide roots must
/// already point at them).
fn run_world(o: &Opts, steps: usize) -> RunReport {
    let mut w = sim::World::new(o.level, o.seed, sim::Params::default());
    let start = w.digest();
    let t = Instant::now();
    for _ in 0..steps {
        w.step(1e5);
    }
    let ms = t.elapsed().as_secs_f64() * 1e3 / steps.max(1) as f64;
    let cfg = sim_space::SpaceConfig::load().unwrap_or_default();
    let space = sim_space::Space::uniform(5, o.seed as u64, &cfg);
    RunReport {
        level: o.level,
        seed: o.seed,
        steps,
        digest_start: format!("{start:016x}"),
        digest_end: format!("{:016x}", w.digest()),
        ms_per_step: ms,
        space_hash: format!("{:016x}", space.hash()),
    }
}

fn check(o: &Opts) -> Report {
    let mut report = Report {
        data: o.data.as_ref().map(|p| p.display().to_string()),
        rules: o.rules.as_ref().map(|p| p.display().to_string()),
        ..Report::default()
    };
    let roots = resolve_roots(o, &mut report);
    if o.run.is_some()
        && let Err(e) = sim_core::data::set_roots(roots.clone())
    {
        report.push(Severity::Error, "E-RUN-001", "", e);
    }
    report.mods = roots.mods.iter().map(|m| m.id.clone()).collect();
    check_loader_tables(&mut report, &roots);
    check_compiled_tables(&mut report, o.data.as_deref());
    check_rules(&mut report, o.rules.as_deref());
    if let Some(steps) = o.run {
        report.run = Some(run_world(o, steps));
    }
    report
}

fn print_text(r: &Report) {
    println!("planetsim-check (build {})", env!("PLANETSIM_BUILD"));
    println!("  data:  {}", r.data.as_deref().unwrap_or("embedded"));
    println!("  rules: {}", r.rules.as_deref().unwrap_or("none"));
    println!("  mods:  {}", if r.mods.is_empty() { "none".to_string() } else { r.mods.join(", ") });
    for m in &r.messages {
        let tag = match m.severity {
            Severity::Info => "ok",
            Severity::Note => "note",
            Severity::NeedsRust => "needs Rust",
            Severity::Error => "ERROR",
        };
        println!("{tag:>10} {:<11} {}: {}", m.code, m.file, m.message);
    }
    if let Some(run) = &r.run {
        println!(
            "run: level {} seed {} {} steps, {:.1} ms/step; digest {} -> {}; space L5 {}",
            run.level, run.seed, run.steps, run.ms_per_step, run.digest_start, run.digest_end, run.space_hash
        );
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().map(String::as_str) == Some("vocab") {
        match args.get(1).map(String::as_str) {
            Some("marks") => {
                print!("{}", sim_detail::tables::marks_vocab_markdown());
                std::process::exit(0);
            }
            other => {
                eprintln!("unknown vocab target {other:?} (supported: marks)\n{USAGE}");
                std::process::exit(64);
            }
        }
    }
    let o = match parse_args(&args) {
        Ok(o) => o,
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(64);
        }
    };
    let report = check(&o);
    if o.json {
        println!("{}", serde_json::to_string_pretty(&report).expect("report serialises"));
    } else {
        print_text(&report);
    }
    std::process::exit(report.exit_code());
}

#[cfg(test)]
mod tests {
    use super::*;

    fn worktree() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
    }

    fn opts(data: Option<PathBuf>) -> Opts {
        Opts { data, level: 3, seed: 1, ..Opts::default() }
    }

    #[test]
    fn embedded_data_are_clean() {
        let r = check(&opts(None));
        let bad: Vec<&Msg> = r.messages.iter().filter(|m| m.severity >= Severity::NeedsRust).collect();
        assert!(bad.is_empty(), "{bad:#?}");
        assert_eq!(r.exit_code(), 0);
    }

    #[test]
    fn this_worktree_is_clean_with_its_rules() {
        let mut o = opts(Some(worktree()));
        o.rules = Some(worktree().join("rules"));
        let r = check(&o);
        let bad: Vec<&Msg> = r.messages.iter().filter(|m| m.severity >= Severity::NeedsRust).collect();
        assert!(bad.is_empty(), "{bad:#?}");
    }

    /// A copy of the data folders in a temp worktree, edited.
    fn edited(name: &str, rel: &str, edit: impl Fn(&str) -> String) -> PathBuf {
        let root = std::env::temp_dir().join(format!("planetsim-check-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        for dir in ["crates/sim/data", "crates/sim/data/knobs", "crates/sim-space/data", "app/assets"] {
            std::fs::create_dir_all(root.join(dir)).expect("temp dir");
            for e in std::fs::read_dir(worktree().join(dir)).expect("data dir").flatten() {
                if e.path().is_file() {
                    std::fs::copy(e.path(), root.join(dir).join(e.file_name())).expect("copy");
                }
            }
        }
        let p = root.join(rel);
        let text = std::fs::read_to_string(&p).expect("read");
        std::fs::write(&p, edit(&text)).expect("write");
        root
    }

    #[test]
    fn a_bad_loader_table_is_an_error() {
        let root = edited("coast", "crates/sim/data/coasts.toml", |t| t.replace("min_score = 0.05", "min_score = 5.0"));
        let r = check(&opts(Some(root.clone())));
        assert!(r.messages.iter().any(|m| m.code == "E-DATA-001" && m.file == "coasts.toml"), "{:#?}", r.messages);
        assert_eq!(r.exit_code(), 1);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn a_knob_default_out_of_range_is_an_error() {
        let root = edited("knob", "crates/sim/data/knobs/planet.toml", |t| t.replacen("default = 6371000.0", "default = 1.0", 1));
        let r = check(&opts(Some(root.clone())));
        assert!(r.messages.iter().any(|m| m.code == "E-DATA-001" && m.file == "planet.toml" && m.message.contains("outside")), "{:#?}", r.messages);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn an_edited_compiled_table_needs_rust() {
        let root = edited("milestones", "crates/sim/data/milestones.toml", |t| format!("{t}\n# a comment\n"));
        let r = check(&opts(Some(root.clone())));
        assert!(r.messages.iter().any(|m| m.code == "N-RUST-002" && m.file.ends_with("milestones.toml")));
        assert_eq!(r.exit_code(), 2);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn args_parse() {
        let a: Vec<String> = ["--run", "5", "--level", "3", "--json", "--no-mods"].iter().map(|s| s.to_string()).collect();
        let o = parse_args(&a).expect("parses");
        assert_eq!((o.run, o.level, o.json, o.no_mods), (Some(5), 3, true, true));
        assert!(parse_args(&["--bogus".to_string()]).is_err());
    }

    #[test]
    fn example_mod_validates_cleanly() {
        let root = std::env::temp_dir().join(format!("planetsim-check-exmod-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let ex_dst = root.join("example");
        fn copy_dir(src: &Path, dst: &Path) {
            std::fs::create_dir_all(dst).expect("mkdir");
            for e in std::fs::read_dir(src).expect("readdir").flatten() {
                let p = e.path();
                let d = dst.join(e.file_name());
                if p.is_dir() {
                    copy_dir(&p, &d);
                } else {
                    std::fs::copy(&p, &d).expect("copy");
                }
            }
        }
        copy_dir(&worktree().join("mods/example"), &ex_dst);
        std::fs::write(root.join("mods.toml"), "format = 1\nload = [\"example\"]\n").expect("write mods.toml");

        let mut o = opts(Some(worktree()));
        o.mods = Some(root.clone());
        o.rules = Some(worktree().join("rules"));
        let r = check(&o);
        let bad: Vec<&Msg> = r.messages.iter().filter(|m| m.severity >= Severity::NeedsRust).collect();
        assert!(bad.is_empty(), "{bad:#?}");
        assert_eq!(r.mods, vec!["example".to_string()]);
        assert_eq!(r.exit_code(), 0);
        let _ = std::fs::remove_dir_all(root);
    }
}
