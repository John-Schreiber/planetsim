//! K9 of docs/layer1-plan.md: the focus patch stays gone. Fails if a
//! `patch` module, its viewer or its names come back in `sim` or `app`.
//! Words that merely contain "patch" (`rock_patch_km`, "dispatch") are
//! unrelated and pass.

use std::path::{Path, PathBuf};

/// Names the patch used. Built with `concat!` so this file doesn't match.
const BANNED: [&str; 6] = [
    concat!("patch", "::"),
    concat!("mod ", "patch;"),
    concat!("mod ", "patch {"),
    concat!("patch", "view"),
    concat!("patch", "_relief"),
    concat!("Focus", "Patch"),
];

fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
    for e in std::fs::read_dir(dir).unwrap_or_else(|e| panic!("{}: {e}", dir.display())) {
        let p = e.unwrap().path();
        if p.is_dir() {
            walk(&p, out);
        } else if matches!(p.extension().and_then(|x| x.to_str()), Some("rs" | "wgsl" | "wesl" | "toml" | "luau")) {
            out.push(p);
        }
    }
}

#[test]
fn no_focus_patch_code_remains() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let dirs = ["crates/sim/src", "crates/sim/examples", "crates/sim/tests", "crates/sim/data", "app/src", "app/assets"];
    for d in ["crates/sim/src/patch", "app/src/patch"] {
        assert!(!root.join(d).exists(), "{d} is back");
    }
    let mut files = Vec::new();
    for d in dirs {
        let d = root.join(d);
        if d.exists() {
            walk(&d, &mut files);
        }
    }
    assert!(files.len() > 50, "found only {} files: wrong root?", files.len());
    let mut hits = Vec::new();
    for f in &files {
        let Ok(text) = std::fs::read_to_string(f) else { continue };
        for (n, line) in text.lines().enumerate() {
            if let Some(b) = BANNED.iter().find(|b| line.contains(**b)) {
                hits.push(format!("{}:{}: {b}", f.display(), n + 1));
            }
        }
    }
    assert!(hits.is_empty(), "focus patch code is back:\n{}", hits.join("\n"));
}
