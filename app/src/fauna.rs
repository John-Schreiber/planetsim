//! Animals as moving specks on the globe (A toggles them).
//!
//! The simulation tracks animal (consumer) lineages as densities per life
//! region, not as individuals, so these are symbols of that life, not
//! simulated creatures: groups of specks, scattered over the regions in
//! proportion to how dense animals are there, each group in its lineage's
//! colour. Herds amble over land, flocks of fliers move faster just above
//! it, shoals drift at sea. Specks live a few seconds and are replaced, so
//! the picture follows the simulation as ranges shift. They fade in as the
//! camera comes down (at globe scale they would only be noise) and hide on
//! the flat map.

use bevy::prelude::*;
use sim::render::FaunaSpot;

use crate::camera::Orbit;
use crate::globe::Globe;
use crate::to_bevy;

/// Most specks at once.
const MAX_SPECKS: usize = 3000;
/// Specks per unit of summed density over all regions.
const SPECKS_PER_DENSITY: f32 = 6.0;
/// Speeds over the ground, radians per second, by kind.
const WALK: f64 = 0.0012;
const FLY: f64 = 0.0045;
const SWIM: f64 = 0.0016;

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Herd,
    Flock,
    Shoal,
}

#[derive(Clone, Copy)]
struct Speck {
    /// Unit vector, simulation axes.
    pos: [f64; 3],
    /// Unit heading along the surface.
    heading: [f64; 3],
    kind: Kind,
    colour: [f32; 3],
    /// Nearest simulation cell (walk hint).
    cell: u32,
    age: f32,
    life: f32,
}

#[derive(Resource)]
pub(crate) struct Fauna {
    pub(crate) on: bool,
    spots: Vec<FaunaSpot>,
    /// Cumulative spawn weight over `spots`.
    cumulative: Vec<f32>,
    specks: Vec<Speck>,
    rng: u64,
}

impl Default for Fauna {
    fn default() -> Self {
        Fauna { on: true, spots: Vec::new(), cumulative: Vec::new(), specks: Vec::new(), rng: 0x5eed_fa0a }
    }
}

impl Fauna {
    /// New per-region animal data from a frame.
    pub(crate) fn set_spots(&mut self, spots: Vec<FaunaSpot>) {
        let mut acc = 0.0;
        self.cumulative = spots
            .iter()
            .map(|s| {
                acc += s.land_density + 0.5 * s.sea_density;
                acc
            })
            .collect();
        self.spots = spots;
    }

    fn random(&mut self) -> f64 {
        // xorshift64*
        self.rng ^= self.rng >> 12;
        self.rng ^= self.rng << 25;
        self.rng ^= self.rng >> 27;
        (self.rng.wrapping_mul(0x2545_f491_4f6c_dd1d) >> 11) as f64 / (1u64 << 53) as f64
    }

    /// A random unit vector in the tangent plane at `p`.
    fn tangent(&mut self, p: [f64; 3]) -> [f64; 3] {
        let (e, n) = sim::mesh::tangent_frame(p);
        let a = self.random() * std::f64::consts::TAU;
        [0, 1, 2].map(|d| e[d] * a.cos() + n[d] * a.sin())
    }

    /// Spawn a group of specks at a region chosen by animal density: a
    /// herd or flock on land, a shoal at sea, whichever the spot lands on.
    fn spawn_group(&mut self, globe: &Globe, spacing: f64) {
        let Some(&total) = self.cumulative.last() else { return };
        if total <= 0.0 {
            return;
        }
        let x = self.random() as f32 * total;
        let r = self.cumulative.partition_point(|&c| c < x).min(self.spots.len() - 1);
        let spot = self.spots[r];
        let off = self.tangent(spot.dir);
        let reach = spacing * 0.6 * self.random().sqrt();
        let centre = sim::mesh::normalize([0, 1, 2].map(|d| spot.dir[d] + off[d] * reach));
        let cell = globe.topology.nearest_fast(centre);
        let land = globe.elevation.get(cell as usize).is_some_and(|&e| e > globe.sea_level);
        let (density, colour, kind) = if land {
            (spot.land_density, spot.land_colour, if spot.land_flies { Kind::Flock } else { Kind::Herd })
        } else {
            (spot.sea_density, spot.sea_colour, Kind::Shoal)
        };
        // Sparse animal life spawns rarely.
        if density <= 0.0 || self.random() as f32 > density.min(1.0) {
            return;
        }
        let heading = self.tangent(centre);
        let size = 3 + (self.random() * 6.0) as usize;
        let life = 3.0 + 5.0 * self.random() as f32;
        for _ in 0..size {
            let o = self.tangent(centre);
            let spread = spacing * 0.04 * self.random();
            let pos = sim::mesh::normalize([0, 1, 2].map(|d| centre[d] + o[d] * spread));
            let life = life * (0.8 + 0.4 * self.random() as f32);
            self.specks.push(Speck { pos, heading, kind, colour, cell, age: 0.0, life });
        }
    }
}

/// Move, respawn and draw the specks.
pub(crate) fn update_fauna(
    mut fauna: ResMut<Fauna>,
    globe: Res<Globe>,
    orbit: Res<Orbit>,
    map: Res<crate::mapview::MapView>,
    keys: Res<ButtonInput<KeyCode>>,
    time: Res<Time>,
    mut gizmos: Gizmos,
) {
    if crate::keys::just(crate::keys::Action::Animals, &keys) {
        fauna.on = !fauna.on;
    }
    // Fade in from 1,000 km up; full below about 300 km.
    let t = ((orbit.altitude - 0.05) / (0.16 - 0.05)).clamp(0.0, 1.0);
    let shown = 1.0 - t * t * (3.0 - 2.0 * t);
    if !fauna.on || map.t > 0.0 || shown <= 0.0 || globe.elevation.len() != globe.topology.len() || fauna.spots.is_empty() {
        fauna.specks.clear();
        return;
    }
    let spacing = (4.0 * std::f64::consts::PI / fauna.spots.len() as f64).sqrt();
    let total = fauna.cumulative.last().copied().unwrap_or(0.0);
    let target = ((total * SPECKS_PER_DENSITY) as usize).min(MAX_SPECKS);
    // A few groups per frame, so the specks build up rather than pop in.
    for _ in 0..8 {
        if fauna.specks.len() >= target {
            break;
        }
        fauna.spawn_group(&globe, spacing);
    }
    let dt = time.delta_secs().min(0.1);
    let relief = globe.shown_exaggeration / globe.radius_m;
    let topo = &globe.topology;
    let mut specks = std::mem::take(&mut fauna.specks);
    specks.retain_mut(|s| {
        s.age += dt;
        if s.age > s.life {
            return false;
        }
        let speed = match s.kind {
            Kind::Herd => WALK,
            Kind::Flock => FLY,
            Kind::Shoal => SWIM,
        };
        let step = speed * dt as f64;
        let next = sim::mesh::normalize([0, 1, 2].map(|d| s.pos[d] + s.heading[d] * step));
        let cell = topo.nearest(next, s.cell);
        let land = globe.elevation[cell as usize] > globe.sea_level;
        // Herds keep to land and shoals to the sea: turn back at the shore.
        if (s.kind == Kind::Herd && !land) || (s.kind == Kind::Shoal && land) {
            s.heading = s.heading.map(|c| -c);
        } else {
            s.pos = next;
            s.cell = cell;
        }
        // Keep the heading in the tangent plane as the speck moves.
        let up = s.pos;
        let along = s.heading[0] * up[0] + s.heading[1] * up[1] + s.heading[2] * up[2];
        s.heading = sim::mesh::normalize([0, 1, 2].map(|d| s.heading[d] - along * up[d]));
        true
    });
    for s in &specks {
        let e = (globe.elevation[s.cell as usize] - globe.sea_level).max(0.0);
        let lift = match s.kind {
            Kind::Flock => 0.0015,
            _ => 0.0002,
        };
        let r = 1.0 + relief * e + lift;
        let fade = (s.age / 0.6).min(1.0) * ((s.life - s.age) / 0.8).clamp(0.0, 1.0);
        let len = match s.kind {
            Kind::Flock => 0.0012,
            _ => 0.0006,
        };
        let tail = sim::mesh::normalize([0, 1, 2].map(|d| s.pos[d] - s.heading[d] * len));
        let c = Color::srgba(s.colour[0], s.colour[1], s.colour[2], 0.95 * fade * shown);
        gizmos.line(to_bevy(tail) * r, to_bevy(s.pos) * r, c);
    }
    fauna.specks = specks;
}
