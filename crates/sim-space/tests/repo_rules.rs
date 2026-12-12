//! Repo rules this crate's chores added (docs/sim-space.md §8 and §15).

use std::path::{Path, PathBuf};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// sim-space keeps a copy of sim-core's clippy.toml (clippy reads the one
/// beside each crate); the two must not drift.
#[test]
fn clippy_config_matches_sim_core() {
    let a = std::fs::read_to_string(root().join("crates/sim-core/clippy.toml")).unwrap();
    let b = std::fs::read_to_string(root().join("crates/sim-space/clippy.toml")).unwrap();
    assert_eq!(a.replace("\r\n", "\n"), b.replace("\r\n", "\n"), "crates/sim-space/clippy.toml differs from sim-core's");
}

/// The tables still read with `include_str!` + their own parser. The data
/// loader (`sim_core::data`, `data_file!`) is the only reader for new
/// tables; this list shrinks as `docs/data-schemas.md` §7 migrates them.
const ALLOWED: &[(&str, &str)] = &[
    ("app/src/input/keys.rs", "controls.toml"),
    ("app/src/ui/menus.rs", "menus.toml"),
    ("app/src/ui/theme.rs", "theme.toml"),
    ("app/src/ui/windows/layout.rs", "layout.toml"),
    ("crates/sim-core/src/palette.rs", "palette.toml"),
    ("crates/sim-lore/src/stand.rs", "habitus.toml"),
    ("crates/sim-lore/tests/habitus.rs", "habitus.toml"),
    ("crates/sim/src/biospheres.rs", "biospheres.toml"),
    ("crates/sim/src/bodies.rs", "bodies.toml"),
    ("crates/sim/src/milestones.rs", "milestones.toml"),
    ("crates/sim/src/names/lexicon.rs", "roots.toml"),
    ("crates/sim/src/names/lexicon.rs", "adjectives.toml"),
    ("crates/sim/src/names/lexicon.rs", "epithets.toml"),
    ("crates/sim/src/patch/geology.rs", "rocks.toml"),
    ("crates/sim/src/traits/schema.rs", "capabilities.toml"),
    ("crates/sim/src/traits/schema.rs", "traits.toml"),
    ("crates/sim/tests/adjectives.rs", "adjectives.toml"),
    ("crates/sim/tests/roots.rs", "roots.toml"),
];

fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    let mut entries: Vec<_> = rd.flatten().map(|e| e.path()).collect();
    entries.sort();
    for p in entries {
        if p.is_dir() {
            if p.file_name().is_some_and(|n| n != "target") {
                rust_files(&p, out);
            }
        } else if p.extension().is_some_and(|e| e == "rs") {
            out.push(p);
        }
    }
}

#[test]
fn no_new_include_str_tables() {
    let root = root();
    let mut files = Vec::new();
    rust_files(&root.join("crates"), &mut files);
    rust_files(&root.join("app/src"), &mut files);
    let mut bad = Vec::new();
    for f in files {
        let rel = f.strip_prefix(&root).unwrap().to_string_lossy().replace('\\', "/");
        let text = std::fs::read_to_string(&f).unwrap();
        for line in text.lines() {
            let Some(at) = line.find("include_str!(") else { continue };
            let rest = &line[at..];
            let Some(end) = rest.find(".toml") else { continue };
            let name = rest[..end + 5].rsplit(['/', '"']).next().unwrap_or("");
            if !ALLOWED.iter().any(|(p, n)| *p == rel && *n == name) {
                bad.push(format!("{rel}: {}", line.trim()));
            }
        }
    }
    assert!(bad.is_empty(), "read new tables through sim_core::data (data_file!), not include_str!:\n{}", bad.join("\n"));
}
