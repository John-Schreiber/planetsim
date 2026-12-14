//! Runtime data loading: one loader for every data file
//! (`docs/sim-space.md` §8, `docs/data-schemas.md` §1).
//!
//! A data file is named once, with [`data_file!`](crate::data_file), which
//! embeds the crate's copy and remembers where it lives in the worktree. At
//! run time the loader reads it in **layers**, lowest first:
//!
//! 1. **`core`, embedded**: the copy compiled into the binary. Always there.
//! 2. **`core`, dev override** (only with the `dev-data` feature, which the
//!    app's `dev` feature turns on): the same file in a worktree, so a
//!    data edit needs no rebuild. The worktree is `PLANETSIM_DATA` (a
//!    worktree root) when set, else the worktree the binary was built
//!    from. It replaces the embedded copy.
//! 3. **Mods**, in the player's load order (`mods/mods.toml`): each mod's
//!    `mods/<id>/data/<name>`, in every build, release included, because
//!    the game must be moddable without recompiling.
//!
//! What a mod layer *means* is up to each table (`docs/data-schemas.md`
//! §1.7): rows added in the mod's namespace, patches, or nothing. Tables
//! that take rows read [`data_layers`]; singleton tables that mods can't
//! extend yet read [`load_core_table`], which ignores mod layers.
//!
//! Every file read is recorded with a hash of its text ([`data_hashes`]),
//! so saves and replays can say which data they ran on.
//!
//! Ids that data and Luau name are namespaced (`core:name`, `<mod>:name`);
//! [`Id`] parses and qualifies them.

use std::borrow::Cow;
use std::collections::BTreeMap;
use std::fmt;
use std::path::{Component, Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use serde::de::DeserializeOwned;

/// A data file: its name, where it lives in the worktree, and the copy
/// embedded in the binary. Build one with [`data_file!`](crate::data_file).
#[derive(Clone, Copy, Debug)]
pub struct DataFile {
    /// File name, e.g. `space.toml`. Mods use the same name in their `data/`.
    pub name: &'static str,
    /// `CARGO_MANIFEST_DIR` of the crate that named the file.
    pub manifest_dir: &'static str,
    /// The folder under the manifest dir, e.g. `data` or `../sim/data`.
    pub sub: &'static str,
    /// The embedded copy.
    pub embedded: &'static str,
}

/// Name a data file and embed it: `data_file!("space.toml")` for the
/// calling crate's `data/` folder, or `data_file!("assets", "x.toml")` for
/// another folder relative to the crate's manifest.
#[macro_export]
macro_rules! data_file {
    ($name:literal) => {
        $crate::data_file!("data", $name)
    };
    ($sub:literal, $name:literal) => {
        $crate::data::DataFile {
            name: $name,
            manifest_dir: env!("CARGO_MANIFEST_DIR"),
            sub: $sub,
            embedded: include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/", $sub, "/", $name)),
        }
    };
}

impl DataFile {
    /// The file's folder relative to the worktree root, such as
    /// `crates/sim/data` or `app/assets`: the manifest dir and `sub` joined
    /// and normalised, from the last `crates` component (or the crate
    /// folder itself for `app`).
    pub fn worktree_dir(&self) -> PathBuf {
        let full = normalise(&Path::new(self.manifest_dir).join(self.sub));
        let parts: Vec<_> = full.components().collect();
        let start = parts
            .iter()
            .rposition(|c| c.as_os_str() == "crates")
            .or_else(|| parts.iter().rposition(|c| c.as_os_str() == "app"))
            .or_else(|| {
                // Not under crates/ or app/: keep the crate folder and below.
                let manifest = normalise(Path::new(self.manifest_dir));
                let depth = manifest.components().count();
                depth.checked_sub(1)
            });
        parts[start.unwrap_or(0)..].iter().collect()
    }

    /// The worktree root this binary was built from (the manifest dir with
    /// [`worktree_dir`](Self::worktree_dir)'s crate part removed).
    pub fn built_root(&self) -> PathBuf {
        let manifest = normalise(Path::new(self.manifest_dir));
        let parts: Vec<_> = manifest.components().collect();
        match parts.iter().rposition(|c| c.as_os_str() == "crates") {
            Some(i) => parts[..i].iter().collect(),
            None => parts[..parts.len().saturating_sub(1)].iter().collect(),
        }
    }
}

/// Remove `.` and `..` components without touching the disk.
fn normalise(p: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for c in p.components() {
        match c {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

/// Where a layer of a data file came from.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum DataSource {
    /// The copy compiled into the binary.
    Embedded,
    /// A worktree's copy (`PLANETSIM_DATA`, or the build's own worktree in
    /// dev builds).
    Override(PathBuf),
    /// A mod's copy.
    Mod { name: String, path: PathBuf },
}

impl DataSource {
    /// The namespace this layer's bare ids resolve to.
    pub fn namespace(&self) -> &str {
        match self {
            DataSource::Embedded | DataSource::Override(_) => CORE,
            DataSource::Mod { name, .. } => name,
        }
    }
}

impl fmt::Display for DataSource {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            DataSource::Embedded => write!(f, "embedded"),
            DataSource::Override(p) => write!(f, "override {}", p.display()),
            DataSource::Mod { name, path } => write!(f, "mod {name} ({})", path.display()),
        }
    }
}

/// A data error that names the file and where it came from.
#[derive(Clone, Debug, PartialEq)]
pub struct DataError {
    pub file: String,
    pub source: DataSource,
    pub message: String,
}

impl DataError {
    pub fn new(file: &str, source: DataSource, message: impl Into<String>) -> Self {
        DataError { file: file.to_string(), source, message: message.into() }
    }
}

impl fmt::Display for DataError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} ({}): {}", self.file, self.source, self.message)
    }
}

impl std::error::Error for DataError {}

/// One layer of a data file.
#[derive(Clone, Debug)]
pub struct Layer {
    pub source: DataSource,
    pub text: Cow<'static, str>,
}

impl Layer {
    /// The namespace bare ids in this layer resolve to.
    pub fn namespace(&self) -> &str {
        self.source.namespace()
    }

    /// Parse this layer as TOML into `T`, with an error naming file and source.
    pub fn parse<T: DeserializeOwned>(&self, file: &str) -> Result<T, DataError> {
        toml::from_str(&self.text).map_err(|e| DataError::new(file, self.source.clone(), e.to_string()))
    }
}

// ------------------------------------------------------------------ ids

/// The built-in game's namespace.
pub const CORE: &str = "core";

/// A namespaced id, `ns:name`.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Id {
    pub ns: String,
    pub name: String,
}

impl Id {
    /// Parse `ns:name`, or a bare `name` in namespace `default_ns`. Names
    /// are lowercase snake_case (`[a-z][a-z0-9_]*`); dots may separate
    /// words (knob keys keep theirs: `core:planet.radius`).
    pub fn parse(text: &str, default_ns: &str) -> Result<Id, String> {
        let (ns, name) = match text.split_once(':') {
            Some((ns, name)) => (ns, name),
            None => (default_ns, text),
        };
        if !valid_namespace(ns) {
            return Err(format!("'{text}': namespace '{ns}' is not [a-z][a-z0-9_]*"));
        }
        let ok = !name.is_empty()
            && name.split('.').all(|w| {
                let mut c = w.chars();
                c.next().is_some_and(|f| f.is_ascii_lowercase()) && c.all(|ch| ch.is_ascii_lowercase() || ch.is_ascii_digit() || ch == '_')
            });
        if !ok {
            return Err(format!("'{text}': name '{name}' is not lowercase snake_case"));
        }
        Ok(Id { ns: ns.to_string(), name: name.to_string() })
    }

    /// Like [`parse`](Self::parse), but a row may not be defined in another
    /// namespace (`docs/data-schemas.md` §1.4): `core:x` in a mod's file is
    /// an error.
    pub fn define(text: &str, file_ns: &str) -> Result<Id, String> {
        let id = Id::parse(text, file_ns)?;
        if id.ns != file_ns {
            return Err(format!("'{text}': a {file_ns} file can't define an id in namespace '{}' (use a patch)", id.ns));
        }
        Ok(id)
    }
}

impl fmt::Display for Id {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}", self.ns, self.name)
    }
}

fn valid_namespace(ns: &str) -> bool {
    let mut c = ns.chars();
    c.next().is_some_and(|f| f.is_ascii_lowercase()) && c.all(|ch| ch.is_ascii_lowercase() || ch.is_ascii_digit() || ch == '_')
}

/// A mod id: `[a-z][a-z0-9_]{1,31}` (`docs/data-schemas.md` §1.2).
pub fn valid_mod_id(id: &str) -> bool {
    (2..=32).contains(&id.len()) && valid_namespace(id)
}

// ------------------------------------------------------------- mod policy

/// Which writes the permission gate allows across namespaces.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum WritePolicy {
    /// A mod writes only its own ids.
    Own,
    /// Own, plus public ids flagged `writable`, plus ids granted to it.
    #[default]
    Declared,
    /// Any public id. Never a private one.
    Open,
}

/// `crates/sim/data/mod_policy.toml`: the player's permission policy.
#[derive(Clone, Debug, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ModPolicy {
    pub format: u32,
    pub write_policy: WritePolicy,
    pub patch_policy: WritePolicy,
    pub log_writes: bool,
    /// Namespaces no mod may take.
    pub reserved: Vec<String>,
    /// Per core table: whether its rows are patchable under `declared`.
    #[serde(default)]
    pub tables: BTreeMap<String, bool>,
}

/// The policy file. Mods can't change it, so it reads only core layers.
pub fn mod_policy_file() -> DataFile {
    crate::data_file!("../sim/data", "mod_policy.toml")
}

impl ModPolicy {
    /// Load the policy (core layers only: it is the player's file).
    pub fn load() -> Result<ModPolicy, DataError> {
        let p: ModPolicy = load_core_table(&mod_policy_file())?;
        if p.format != 1 {
            return Err(DataError::new("mod_policy.toml", DataSource::Embedded, format!("format {} is not 1", p.format)));
        }
        Ok(p)
    }
}

// -------------------------------------------------------------- mods

/// `mods/mods.toml`: which mods load, in what order.
#[derive(Clone, Debug, Default, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ModList {
    pub format: u32,
    #[serde(default)]
    pub load: Vec<String>,
    #[serde(default)]
    pub off: Vec<String>,
}

/// `mods/<id>/mod.toml`: a mod's manifest.
#[derive(Clone, Debug, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ModManifest {
    pub format: u32,
    pub id: String,
    pub name: String,
    pub version: String,
    pub game: String,
    pub api: String,
    #[serde(default)]
    pub authors: Vec<String>,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub dependencies: BTreeMap<String, String>,
    #[serde(default)]
    pub load_after: Vec<String>,
}

/// A mod that loads: its id and folder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModInfo {
    pub id: String,
    pub dir: PathBuf,
}

/// Where the loader looks: the dev override root and the mods in load order.
#[derive(Clone, Debug, Default)]
pub struct Roots {
    /// A worktree root whose data folders override the embedded copies.
    pub dev_root: Option<PathBuf>,
    /// Mods in load order.
    pub mods: Vec<ModInfo>,
    /// Problems found while resolving mods (also printed once at startup).
    pub warnings: Vec<String>,
}

impl Roots {
    /// Embedded data only: no override, no mods (tests, and the baseline).
    pub fn embedded_only() -> Roots {
        Roots::default()
    }

    /// Roots from explicit folders: an override worktree and a mods folder
    /// (with its `mods.toml`). Mod errors are fatal here; the process-wide
    /// [`roots`] turns them into warnings.
    pub fn explicit(dev_root: Option<PathBuf>, mods_dir: Option<&Path>, reserved: &[String]) -> Result<Roots, String> {
        let mods = match mods_dir {
            Some(d) => discover_mods(d, reserved)?,
            None => Vec::new(),
        };
        Ok(Roots { dev_root, mods, warnings: Vec::new() })
    }
}

/// Read `mods.toml` in `dir` and the manifests of the mods it loads.
pub fn discover_mods(dir: &Path, reserved: &[String]) -> Result<Vec<ModInfo>, String> {
    let list_path = dir.join("mods.toml");
    let text = match std::fs::read_to_string(&list_path) {
        Ok(t) => t,
        Err(_) => return Ok(Vec::new()),
    };
    let list: ModList = toml::from_str(&text).map_err(|e| format!("{}: {e}", list_path.display()))?;
    if list.format != 1 {
        return Err(format!("{}: format {} is not 1", list_path.display(), list.format));
    }
    let mut out: Vec<ModInfo> = Vec::new();
    for id in &list.load {
        if list.off.contains(id) {
            return Err(format!("{}: '{id}' is both in load and off", list_path.display()));
        }
        if !valid_mod_id(id) || reserved.iter().any(|r| r == id) {
            return Err(format!("{}: '{id}' is not a valid mod id (lowercase, 2–32 chars, not reserved)", list_path.display()));
        }
        if out.iter().any(|m| &m.id == id) {
            return Err(format!("{}: '{id}' is listed twice", list_path.display()));
        }
        let mdir = dir.join(id);
        let mpath = mdir.join("mod.toml");
        let mtext = std::fs::read_to_string(&mpath).map_err(|e| format!("{}: {e}", mpath.display()))?;
        let m: ModManifest = toml::from_str(&mtext).map_err(|e| format!("{}: {e}", mpath.display()))?;
        if m.id != *id {
            return Err(format!("{}: id '{}' differs from its folder '{id}'", mpath.display(), m.id));
        }
        for dep in m.dependencies.keys().chain(m.load_after.iter()) {
            let required = m.dependencies.contains_key(dep);
            if dep == CORE {
                continue;
            }
            let earlier = out.iter().any(|o| &o.id == dep);
            let later = list.load.iter().any(|l| l == dep);
            if !earlier && (required || later) {
                return Err(format!("{}: '{id}' needs '{dep}' loaded before it", list_path.display()));
            }
        }
        out.push(ModInfo { id: id.clone(), dir: mdir });
    }
    Ok(out)
}

static ROOTS: OnceLock<Roots> = OnceLock::new();

/// Fix the process-wide roots before anything reads data, instead of
/// resolving them from the environment: the headless checker points them at
/// the worktree and mods it checks, in any build. Fails if data were already
/// read (the roots are then fixed).
pub fn set_roots(r: Roots) -> Result<(), String> {
    ROOTS.set(r).map_err(|_| "data roots are already fixed (data was read before set_roots)".to_string())
}

/// The process-wide roots, resolved once from the environment:
/// `PLANETSIM_DATA` (dev builds), and the mods folder `PLANETSIM_MODS`,
/// else (dev builds) the worktree's `mods/`, else `mods/` beside the
/// executable. Bad mods are dropped with a warning, never fatal.
pub fn roots() -> &'static Roots {
    ROOTS.get_or_init(|| {
        let policy_file = mod_policy_file();
        let dev_root: Option<PathBuf> = if cfg!(feature = "dev-data") {
            Some(std::env::var_os("PLANETSIM_DATA").map(PathBuf::from).unwrap_or_else(|| policy_file.built_root()))
        } else {
            None
        };
        let mods_dir = std::env::var_os("PLANETSIM_MODS").map(PathBuf::from).or_else(|| {
            let dev = dev_root.as_ref().map(|r| r.join("mods")).filter(|d| d.is_dir());
            dev.or_else(|| std::env::current_exe().ok().and_then(|e| e.parent().map(|p| p.join("mods"))))
        });
        // The reserved list from the embedded policy (the override isn't
        // read yet: the roots decide where overrides come from).
        let reserved = toml::from_str::<ModPolicy>(policy_file.embedded).map(|p| p.reserved).unwrap_or_default();
        let mut warnings = Vec::new();
        let mods = match mods_dir.as_deref().map(|d| discover_mods(d, &reserved)) {
            Some(Ok(m)) => m,
            Some(Err(e)) => {
                warnings.push(format!("mods not loaded: {e}"));
                Vec::new()
            }
            None => Vec::new(),
        };
        for w in &warnings {
            eprintln!("planetsim data: {w}");
        }
        Roots { dev_root, mods, warnings }
    })
}

// ------------------------------------------------------------ loading

/// Every layer of `f` under `roots`, lowest first (embedded or its
/// override, then each mod that has the file).
pub fn data_layers_in(roots: &Roots, f: &DataFile) -> Result<Vec<Layer>, DataError> {
    let mut core = Layer { source: DataSource::Embedded, text: Cow::Borrowed(f.embedded) };
    if let Some(root) = &roots.dev_root {
        let path = root.join(f.worktree_dir()).join(f.name);
        if let Ok(text) = std::fs::read_to_string(&path) {
            core = Layer { source: DataSource::Override(path), text: Cow::Owned(text) };
        }
    }
    let mut out = vec![core];
    for m in &roots.mods {
        let path = m.dir.join("data").join(f.name);
        if path.is_file() {
            let text = std::fs::read_to_string(&path)
                .map_err(|e| DataError::new(f.name, DataSource::Mod { name: m.id.clone(), path: path.clone() }, e.to_string()))?;
            out.push(Layer { source: DataSource::Mod { name: m.id.clone(), path }, text: Cow::Owned(text) });
        }
    }
    for l in &out {
        record(f.name, &l.source, &l.text);
    }
    Ok(out)
}

/// Every layer of `f` under the process-wide [`roots`].
pub fn data_layers(f: &DataFile) -> Result<Vec<Layer>, DataError> {
    data_layers_in(roots(), f)
}

/// The core layer of `f` (embedded, or its dev override); mods ignored.
pub fn core_layer_in(roots: &Roots, f: &DataFile) -> Result<Layer, DataError> {
    let only_core = Roots { dev_root: roots.dev_root.clone(), mods: Vec::new(), warnings: Vec::new() };
    Ok(data_layers_in(&only_core, f)?.remove(0))
}

/// Parse the core layer of a singleton table. A mod file of the same name
/// is reported, not applied: the table doesn't take mod rows or patches
/// yet (patches are the table registry's job, `docs/data-schemas.md` §7).
pub fn load_core_table_in<T: DeserializeOwned>(roots: &Roots, f: &DataFile) -> Result<T, DataError> {
    if let Some(m) = roots.mods.iter().find(|m| m.dir.join("data").join(f.name).is_file()) {
        eprintln!("planetsim data: mod {} has {}, which mods can't change yet; ignored", m.id, f.name);
    }
    core_layer_in(roots, f)?.parse(f.name)
}

/// [`load_core_table_in`] under the process-wide [`roots`].
pub fn load_core_table<T: DeserializeOwned>(f: &DataFile) -> Result<T, DataError> {
    load_core_table_in(roots(), f)
}

// ------------------------------------------------------------- hashes

/// The hash of one loaded layer, for saves and replays.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, serde::Serialize, serde::Deserialize)]
pub struct DataHash {
    pub file: String,
    pub source: String,
    /// FNV-1a 64 of the file's text.
    pub hash: u64,
}

fn hashes() -> &'static Mutex<BTreeMap<(String, String), u64>> {
    static H: OnceLock<Mutex<BTreeMap<(String, String), u64>>> = OnceLock::new();
    H.get_or_init(|| Mutex::new(BTreeMap::new()))
}

fn record(file: &str, source: &DataSource, text: &str) {
    if let Ok(mut h) = hashes().lock() {
        h.insert((file.to_string(), source.to_string()), crate::rng::hash_str(text));
    }
}

/// Every data layer this process has loaded, with its hash, sorted by file
/// and source. Saves and replays record this list, so a run against
/// different data says so instead of diverging silently.
pub fn data_hashes() -> Vec<DataHash> {
    hashes()
        .lock()
        .map(|h| h.iter().map(|((file, source), &hash)| DataHash { file: file.clone(), source: source.clone(), hash }).collect())
        .unwrap_or_default()
}

/// The ids of the mods that load, in load order.
pub fn mod_ids() -> Vec<String> {
    roots().mods.iter().map(|m| m.id.clone()).collect()
}

/// Where two lists of loaded data (`saved`, from a save or replay, and
/// `now`, this process's [`data_hashes`]) disagree: each file both read,
/// whose layers' hashes differ, by name. Sources are not compared, since
/// a dev override names its worktree's path; a file only one side read
/// can't be judged and is skipped.
pub fn data_differences(saved: &[DataHash], now: &[DataHash]) -> Vec<String> {
    fn by_file(list: &[DataHash]) -> BTreeMap<&str, Vec<u64>> {
        let mut m: BTreeMap<&str, Vec<u64>> = BTreeMap::new();
        for h in list {
            m.entry(h.file.as_str()).or_default().push(h.hash);
        }
        m
    }
    let (saved, now) = (by_file(saved), by_file(now));
    saved.iter().filter(|(f, s)| now.get(*f).is_some_and(|n| n != *s)).map(|(f, _)| f.to_string()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn data_differences_compare_hashes_not_sources() {
        let h = |file: &str, source: &str, hash| DataHash { file: file.into(), source: source.into(), hash };
        let saved = [h("a.toml", "core", 1), h("b.toml", "core", 2), h("c.toml", "core", 3)];
        let now = [h("a.toml", "override C:/w", 1), h("b.toml", "core", 2), h("b.toml", "mod x", 9)];
        assert_eq!(data_differences(&saved, &now), vec!["b.toml".to_string()]);
        assert!(data_differences(&saved, &saved).is_empty());
    }

    fn scratch(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("planetsim-data-test-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn worktree_dirs() {
        let f = DataFile { name: "x.toml", manifest_dir: "C:/w/crates/sim-core", sub: "../sim/data", embedded: "" };
        assert_eq!(f.worktree_dir(), PathBuf::from("crates/sim/data"));
        assert_eq!(f.built_root(), PathBuf::from("C:/w"));
        let a = DataFile { name: "x.toml", manifest_dir: "C:/w/app", sub: "assets", embedded: "" };
        assert_eq!(a.worktree_dir(), PathBuf::from("app/assets"));
        assert_eq!(a.built_root(), PathBuf::from("C:/w"));
    }

    #[test]
    fn ids() {
        assert_eq!(Id::parse("water", "core").unwrap().to_string(), "core:water");
        assert_eq!(Id::parse("example:spores", "core").unwrap().ns, "example");
        assert_eq!(Id::parse("planet.radius", "core").unwrap().name, "planet.radius");
        assert!(Id::parse("Water", "core").is_err());
        assert!(Id::parse("core:", "core").is_err());
        assert!(Id::parse("Core:x", "core").is_err());
        assert!(Id::define("core:x", "example").is_err());
        assert!(Id::define("x", "example").is_ok());
        assert!(valid_mod_id("example") && !valid_mod_id("e") && !valid_mod_id("Ex"));
    }

    #[test]
    fn layers_override_and_mods() {
        let root = scratch("layers");
        let f = DataFile { name: "t.toml", manifest_dir: "C:/w/crates/sim-space", sub: "data", embedded: "v = 1\n" };
        // Embedded only.
        let l = data_layers_in(&Roots::embedded_only(), &f).unwrap();
        assert_eq!((l.len(), l[0].source.clone()), (1, DataSource::Embedded));
        // A worktree override replaces the embedded copy.
        std::fs::create_dir_all(root.join("crates/sim-space/data")).unwrap();
        std::fs::write(root.join("crates/sim-space/data/t.toml"), "v = 2\n").unwrap();
        // Two mods, one with the file; load order as written.
        let mods = root.join("mods");
        for id in ["beta", "alpha"] {
            std::fs::create_dir_all(mods.join(id).join("data")).unwrap();
            std::fs::write(
                mods.join(id).join("mod.toml"),
                format!("format = 1\nid = \"{id}\"\nname = \"x\"\nversion = \"0.1.0\"\ngame = \"*\"\napi = \"*\"\n"),
            )
            .unwrap();
        }
        std::fs::write(mods.join("alpha/data/t.toml"), "v = 3\n").unwrap();
        std::fs::write(mods.join("mods.toml"), "format = 1\nload = [\"beta\", \"alpha\"]\n").unwrap();
        let roots = Roots::explicit(Some(root.clone()), Some(&mods), &["core".into()]).unwrap();
        assert_eq!(roots.mods.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), ["beta", "alpha"]);
        let l = data_layers_in(&roots, &f).unwrap();
        assert_eq!(l.len(), 2);
        assert!(matches!(l[0].source, DataSource::Override(_)));
        assert_eq!(l[0].text, "v = 2\n");
        assert_eq!(l[1].namespace(), "alpha");
        #[derive(serde::Deserialize)]
        struct T {
            v: i32,
        }
        assert_eq!(load_core_table_in::<T>(&roots, &f).unwrap().v, 2);
        // Hashes are recorded per layer.
        assert!(data_hashes().iter().any(|h| h.file == "t.toml" && h.source.starts_with("mod alpha")));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn bad_mod_lists_fail() {
        let root = scratch("bad");
        std::fs::write(root.join("mods.toml"), "format = 1\nload = [\"core\"]\n").unwrap();
        assert!(discover_mods(&root, &["core".into()]).is_err());
        std::fs::write(root.join("mods.toml"), "format = 1\nload = [\"ghost\"]\n").unwrap();
        assert!(discover_mods(&root, &[]).is_err(), "a listed mod without a manifest fails");
        std::fs::write(root.join("mods.toml"), "format = 1\nlaod = []\n").unwrap();
        assert!(discover_mods(&root, &[]).is_err(), "unknown keys fail");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn errors_name_file_and_source() {
        let f = DataFile { name: "bad.toml", manifest_dir: "C:/w/crates/x", sub: "data", embedded: "v = = 1" };
        #[derive(Debug, serde::Deserialize)]
        #[allow(dead_code)]
        struct T {
            v: i32,
        }
        let e = load_core_table_in::<T>(&Roots::embedded_only(), &f).unwrap_err();
        assert_eq!((e.file.as_str(), e.source.clone()), ("bad.toml", DataSource::Embedded));
        assert!(e.to_string().starts_with("bad.toml (embedded): "));
    }

    /// The shipped policy and mod list parse, and the shipped mods folder
    /// loads nothing by default.
    #[test]
    fn shipped_policy_and_mods() {
        let p = ModPolicy::load().unwrap();
        assert_eq!(p.write_policy, WritePolicy::Declared);
        assert!(p.reserved.iter().any(|r| r == CORE));
        let mods = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../mods");
        assert!(discover_mods(&mods, &p.reserved).unwrap().is_empty());
    }
}
