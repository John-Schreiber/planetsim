//! How steep a column's beds lie. A column has one unconformity: cover laid
//! down flat, on older rock with the dip it had by then. Deposits thicken the
//! cover, erosion thins it until the old dip shows, and collisions tilt both.
//! Constants: `[bedding]` in `strata.toml`. Drawn only; nothing in the sim
//! reads a dip.

use sim_detail::tables::BeddingConfig;

use crate::dmath::DetMath;

/// The beds of one particle's column.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Bedding {
    /// Dip of the rock under the unconformity, radians.
    pub old_dip: f64,
    /// Thickness of the cover above it, m.
    pub cover_m: f64,
    /// Mean dip of the cover, radians.
    pub cover_dip: f64,
}

impl Bedding {
    /// The dip seen `depth_m` below the column's top, radians. The one place
    /// that says which beds show.
    pub fn dip_at(&self, depth_m: f64, c: &BeddingConfig) -> f64 {
        if self.cover_m > 0.0 && self.cover_m - depth_m >= c.show_m { self.cover_dip } else { self.old_dip }
    }

    /// Lay `m` metres down flat.
    pub fn deposit(&mut self, m: f64, c: &BeddingConfig) {
        if m <= 0.0 {
            return;
        }
        if self.cover_dip > c.unconformity_deg.to_radians() {
            self.age_cover(1.0, c);
        }
        let sum = self.cover_m + m;
        self.cover_dip *= self.cover_m / sum;
        self.cover_m = sum;
    }

    /// Take `m` metres off the top.
    pub fn strip(&mut self, m: f64) {
        self.cover_m = (self.cover_m - m).max(0.0);
        if self.cover_m == 0.0 {
            self.cover_dip = 0.0;
        }
    }

    /// The column is only `m` metres deep (its base went with the crust's).
    pub fn limit(&mut self, m: f64) {
        self.strip(self.cover_m - self.cover_m.min(m));
    }

    /// Tilt all the beds for `uplift_m` of collision uplift.
    pub fn tilt(&mut self, uplift_m: f64, c: &BeddingConfig) {
        let by = (c.tilt_deg_per_km * uplift_m / 1000.0).to_radians();
        let max = c.max_dip_deg.to_radians();
        // Rock made steeper than the limit keeps its dip.
        let up = |d: f64| (d + by).min(max).max(d);
        self.old_dip = up(self.old_dip);
        if self.cover_m > 0.0 {
            self.cover_dip = up(self.cover_dip);
        }
    }

    /// A sheet of `m` metres with beds at `dip` is thrust on top: it and what
    /// it buries are old rock. Many thin sheets do what one thick one does.
    pub fn bury(&mut self, m: f64, dip: f64, c: &BeddingConfig) {
        if m <= 0.0 {
            return;
        }
        let share = 1.0 - (-m / c.blend_m).exp_d();
        self.age_cover(share, c);
        self.old_dip += (dip - self.old_dip) * share;
    }

    /// `share` of the cover becomes old rock.
    fn age_cover(&mut self, share: f64, c: &BeddingConfig) {
        let m = self.cover_m * share;
        self.old_dip += (self.cover_dip - self.old_dip) * (1.0 - (-m / c.blend_m).exp_d());
        self.strip(m);
    }

    /// Two columns in one, weighted by their areas.
    pub fn merged(a: Bedding, wa: f64, b: Bedding, wb: f64) -> Bedding {
        let mean = |x: f64, y: f64| (x * wa + y * wb) / (wa + wb);
        let cover_m = mean(a.cover_m, b.cover_m);
        let cover_dip = if cover_m > 0.0 { mean(a.cover_m * a.cover_dip, b.cover_m * b.cover_dip) / cover_m } else { 0.0 };
        Bedding { old_dip: mean(a.old_dip, b.old_dip), cover_m, cover_dip }
    }
}

/// The beds of a run of particles, from their attribute slices.
pub struct BeddingMut<'a> {
    old_dip: &'a mut [f64],
    cover_m: &'a mut [f64],
    cover_dip: &'a mut [f64],
}

impl<'a> BeddingMut<'a> {
    pub fn new([old_dip, cover_m, cover_dip]: [&'a mut [f64]; 3]) -> Self {
        BeddingMut { old_dip, cover_m, cover_dip }
    }

    /// Runs of `n` particles, as `chunks_mut`.
    pub fn chunks(self, n: usize) -> impl Iterator<Item = BeddingMut<'a>> {
        let covers = self.cover_m.chunks_mut(n).zip(self.cover_dip.chunks_mut(n));
        self.old_dip.chunks_mut(n).zip(covers).map(|(old_dip, (cover_m, cover_dip))| BeddingMut { old_dip, cover_m, cover_dip })
    }

    /// Change the beds of particle `k` of the run.
    pub fn with(&mut self, k: usize, f: impl FnOnce(&mut Bedding)) {
        let mut b = Bedding { old_dip: self.old_dip[k], cover_m: self.cover_m[k], cover_dip: self.cover_dip[k] };
        f(&mut b);
        (self.old_dip[k], self.cover_m[k], self.cover_dip[k]) = (b.old_dip, b.cover_m, b.cover_dip);
    }
}

#[cfg(test)]
mod tests {
    use super::Bedding;

    fn cfg() -> sim_detail::tables::BeddingConfig {
        sim_detail::tables::strata().bedding
    }

    fn old(deg: f64) -> Bedding {
        Bedding { old_dip: deg.to_radians(), ..Default::default() }
    }

    #[test]
    fn cover_is_flat_on_tilted_rock_until_erosion_uncovers_it() {
        let (c, mut b) = (cfg(), old(40.0));
        b.deposit(200.0, &c);
        assert_eq!(b.dip_at(0.0, &c), 0.0);
        assert_eq!(b.dip_at(250.0, &c), 40f64.to_radians(), "a valley cut through the cover");
        b.strip(150.0);
        assert_eq!(b.dip_at(0.0, &c), 0.0);
        b.strip(60.0);
        assert_eq!(b.dip_at(0.0, &c), 40f64.to_radians());
    }

    #[test]
    fn collisions_tilt_the_cover_and_the_next_cover_is_flat_again() {
        let (c, mut b) = (cfg(), old(10.0));
        b.deposit(2000.0, &c);
        b.tilt(4000.0, &c);
        let tilt = (4.0 * c.tilt_deg_per_km).to_radians();
        assert!((b.dip_at(0.0, &c) - tilt).abs() < 1e-12);
        assert!((b.old_dip - 10f64.to_radians() - tilt).abs() < 1e-12);
        b.deposit(100.0, &c);
        assert_eq!(b.dip_at(0.0, &c), 0.0);
        assert!((b.old_dip - tilt).abs() < 0.01, "the old cover is what lies below now");
        b.tilt(1e6, &c);
        assert!(b.old_dip <= c.max_dip_deg.to_radians());
    }

    /// Uplift, deposits and thrust sheets together, at a step and half of it:
    /// the dips agree within half a degree, the cover within 2 %.
    #[test]
    fn half_the_step_gives_the_same_beds() {
        let c = cfg();
        let run = |dt: f64| {
            let mut b = old(5.0);
            for i in 0..(60.0 / dt) as usize {
                let t = i as f64 * dt;
                b.deposit(20.0 * dt, &c);
                if t < 30.0 {
                    b.tilt(100.0 * dt, &c);
                    b.bury(2.0 * dt, 0.5, &c);
                } else {
                    b.strip(8.0 * dt);
                }
            }
            b
        };
        let (a, b) = (run(0.5), run(0.25));
        assert!((a.old_dip - b.old_dip).abs().to_degrees() < 0.5, "{a:?} {b:?}");
        assert!((a.cover_dip - b.cover_dip).abs().to_degrees() < 0.5, "{a:?} {b:?}");
        assert!((a.cover_m / b.cover_m - 1.0).abs() < 0.02, "{a:?} {b:?}");
    }

    #[test]
    fn merging_keeps_the_cover_volume() {
        let a = Bedding { old_dip: 0.2, cover_m: 100.0, cover_dip: 0.04 };
        let m = Bedding::merged(a, 1.0, old(0.0), 3.0);
        assert!((m.cover_m - 25.0).abs() < 1e-12 && (m.cover_dip - 0.04).abs() < 1e-12 && (m.old_dip - 0.05).abs() < 1e-12);
    }

    /// A save from before the cover existed: every bed reads as it did then.
    #[test]
    fn an_old_save_loads_without_cover() {
        use crate::{Params, World};
        let mut w = World::new(3, 1, Params::default());
        for _ in 0..4 {
            w.step(5e5);
        }
        let dips = w.plates.particle_bedding_dip_rad().to_vec();
        w.plates.forget_cover();
        let mut w = World::from_snapshot_bytes(&w.snapshot_bytes().expect("saves")).expect("loads");
        assert!((0..dips.len()).all(|k| w.plates.particle_bedding(k) == Bedding { old_dip: dips[k], ..Default::default() }));
        w.step(5e5);
    }
}
