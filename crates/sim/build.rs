//! Stamp the git commit into the crate, for snapshot headers. Snapshots
//! replay exactly only on the build that wrote them; the stamp says which.

fn main() {
    let hash = std::process::Command::new("git")
        .args(["rev-parse", "--short=12", "HEAD"])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .unwrap_or_else(|| "unknown".into());
    println!("cargo:rustc-env=PLANETSIM_BUILD={hash}");
}
