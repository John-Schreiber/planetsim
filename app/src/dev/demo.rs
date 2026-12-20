//! Scripted automation runs (`PLANETSIM_DEMO=1`, `ui`, `focus`, `coast`,
//! `descend`, `fire`) for testing tools, panels, and close-up rendering
//! without a mouse, saving screenshots to `out/demo-*.png`.

use bevy::prelude::*;

use crate::input::interact::{IMPACT_KM, Interact};
use crate::input::pick::to_sim;
use crate::sim_bridge::mailbox::SimMailbox;
use crate::sim_bridge::simthread::{Command, Link};

/// `PLANETSIM_DEMO=1`: try every tool at the middle of the screen on a
/// script and save screenshots to `out/demo-*.png`, so the effects can be
/// checked without a mouse. The steps are (time s, what):
const DEMO: &[(f32, &str)] = &[
    (8.0, "impact"),
    (8.4, "shot"),
    (8.9, "shot"),
    (9.3, "shot"),
    (10.5, "shot"),
    (14.0, "shot"),
    (20.0, "raise"),
    (21.0, "shot"),
    (23.0, "shower"),
    (24.5, "shot"),
    (28.0, "plume"),
    (30.0, "shot"),
    (36.0, "shot"),
    (37.0, "life"),
    (39.0, "shot"),
    (39.5, "cull"),
    (42.0, "shot"),
    (43.0, "pick"),
    (44.0, "plant"),
    (45.0, "shot"),
    (52.0, "shot"),
    (53.0, "inspect"),
    (54.5, "shot"),
    (55.0, "guide"),
    (57.0, "shot"),
    (57.05, "range"),
    (57.4, "shot"),
    (57.45, "species"),
    (57.75, "search"),
    (57.95, "shot"),
    (58.0, "zoom"),
    (62.0, "focus"),
    (66.0, "shot"),
    (78.0, "shot"),
    (79.0, "clades"),
    (92.0, "shot"),
];

/// `PLANETSIM_DEMO=ui`: the panels (status line, telemetry strip, knobs
/// panel, forecast fans), with a place inspected.
const UI_DEMO: &[(f32, &str)] = &[
    (8.0, "inspect"),
    (10.0, "shot"),
    (10.1, "knobs"),
    (10.2, "fans"),
    (10.3, "small-knobs"),
    (12.0, "shot"),
];

/// `PLANETSIM_DEMO=spaceview`: the sim-space inspector on (B), off, on
/// again, with a shot in each state (it must vanish when off).
const SPACEVIEW_DEMO: &[(f32, &str)] = &[
    (6.0, "shot"),
    (6.5, "spaceview"),
    (10.0, "shot"),
    (10.5, "spaceview"),
    (12.0, "shot"),
    (12.5, "spaceview"),
    (16.0, "shot"),
];

/// `PLANETSIM_DEMO=ground`: fly down to 1.7 m eye height on rugged terrain and
/// capture a ground-level screenshot (`out/demo-01.png`, L1-2 K2).
const GROUND_DEMO: &[(f32, &str)] = &[
    (4.0, "rugged"),
    (4.5, "zoom"),
    (5.0, "uninspect"),
    (5.1, "bare"),
    (5.2, "eye"),
    (5.3, "look=0.25"),
    (8.5, "shot"),
];

/// `PLANETSIM_DEMO=topo`: the contour overlay (T) over the highest land (or
/// `PLANETSIM_DEMO_SITE=coast`) from the whole globe down to eye level, on
/// Temperature, on the flat map, and on the night side.
const TOPO_DEMO: &[(f32, &str)] = &[
    (5.0, "rugged"),
    (5.1, "uninspect"),
    (5.2, "bare"),
    (5.25, "zoom"),
    (5.3, "topo"),
    (5.4, "alt=3.0"),
    (10.0, "shot"),
    (10.1, "alt=0.235"),
    (15.0, "shot"),
    (15.1, "alt=0.055"),
    (20.0, "shot"),
    (20.1, "alt=0.006"),
    (25.0, "shot"),
    (25.1, "alt=0.0003"),
    (30.0, "shot"),
    (30.1, "alt=0.00031"),
    (33.0, "shot"),
    (33.1, "eye"),
    (36.0, "shot"),
    (36.1, "alt=0.055"),
    (37.0, "layer3"),
    (41.0, "shot"),
    (41.1, "layer1"),
    (41.2, "lit"),
    (41.3, "real"),
    (41.4, "sunaz=0,-30"),
    (45.0, "shot"),
    (45.1, "alt=0.006"),
    (49.0, "shot"),
    (49.1, "alt=3.0"),
    (49.2, "mapkey"),
    (54.0, "shot"),
    (54.1, "alt=0.4"),
    (58.0, "shot"),
    (58.1, "alt=0.003"),
    (63.0, "shot"),
    (67.0, "shot"),
];

/// `PLANETSIM_DEMO=focus`: only the focus patch, shot close and low.
const FOCUS_DEMO: &[(f32, &str)] = &[
    (5.0, "rugged"),
    (6.0, "zoom"),
    (7.5, "uninspect"),
    (7.6, "bare"),
    (8.6, "shot"),
    (9.0, "focus"),
    (14.0, "shot"),
    (24.0, "shot"),
    (25.0, "low"),
    (30.0, "shot"),
    (36.0, "shot"),
];

/// `PLANETSIM_DEMO=coast`: a steep shore (as `PLANETSIM_DEMO_SITE=coast`),
/// patch and all, shot low over a minute while the land and sea move, to
/// see the coast change (DESIGN 28, rough coasts).
const COAST_DEMO: &[(f32, &str)] = &[
    (5.0, "rugged"),
    (5.5, "zoom"),
    (5.6, "alt=0.03"),
    (5.7, "look=-0.45"),
    (5.8, "uninspect"),
    (5.9, "bare"),
    (9.0, "shot"),
    (9.1, "alt=0.006"),
    (12.0, "shot"),
    (12.5, "focus"),
    (18.0, "shot"),
    (20.0, "alt=0.0045"),
    (26.0, "shot"),
    (34.0, "shot"),
    (42.0, "shot"),
    (50.0, "shot"),
    (60.0, "shot"),
];

/// `PLANETSIM_DEMO=descend`: the most rugged land, shot at a ladder of
/// camera heights (globe radii) on the way down, to compare the look
/// through the close-up range.
const DESCEND_DEMO: &[(f32, &str)] = &[
    (5.0, "rugged"),
    (5.1, "uninspect"),
    (5.2, "bare"),
    (5.25, "zoom"),
    (5.3, "alt=0.04"),
    (9.0, "shot"),
    (9.1, "alt=0.02"),
    (13.0, "shot"),
    (13.1, "alt=0.012"),
    (17.0, "shot"),
    (24.0, "shot"),
    (24.1, "alt=0.008"),
    (28.0, "shot"),
    (28.1, "alt=0.006"),
    (32.0, "shot"),
    (32.1, "alt=0.004"),
    (36.0, "shot"),
    (44.0, "shot"),
];

/// `PLANETSIM_DEMO=holes`: high land near snow from a few thousand km,
/// shot every second while the sim runs, then paused while the camera
/// turns, then still: to tell holes that follow sim ticks from holes that
/// follow the view (owner feedback 2026-12-12).
const HOLES_DEMO: &[(f32, &str)] = &[
    (5.0, "rugged"),
    (5.1, "uninspect"),
    (5.2, "bare"),
    (5.25, "zoom"),
    (5.3, "alt=0.3"),
    (10.0, "shot"),
    (11.0, "shot"),
    (12.0, "shot"),
    (13.0, "shot"),
    (14.0, "shot"),
    (15.0, "shot"),
    (16.0, "shot"),
    (17.0, "shot"),
    (17.5, "pause"),
    (18.0, "shot"),
    (18.1, "turn"),
    (19.0, "shot"),
    (19.1, "turn"),
    (20.0, "shot"),
    (20.1, "turn"),
    (21.0, "shot"),
    (21.1, "alt=0.15"),
    (24.0, "shot"),
    (25.0, "shot"),
    (25.5, "pause"),
    (27.0, "shot"),
    (29.0, "shot"),
    (31.0, "shot"),
];

/// `PLANETSIM_DEMO=relief`: one spot (the highest land, or a shore with
/// `PLANETSIM_DEMO_SITE=coast`) shot at 500, 130, 60 and 25 km, then at
/// 25 km turned and while orbiting: the relief curve, near detail, coasts
/// and cliffs (owner feedback 2026-12-13).
const RELIEF_DEMO: &[(f32, &str)] = &[
    (5.0, "rugged"),
    (5.1, "uninspect"),
    (5.2, "bare"),
    (5.25, "zoom"),
    (5.3, "alt=0.0785"),
    (10.0, "shot"),
    (10.1, "alt=0.0204"),
    (15.0, "shot"),
    (15.1, "alt=0.00942"),
    (20.0, "shot"),
    (20.1, "alt=0.004"),
    (26.0, "shot"),
    (26.1, "turn"),
    (28.0, "shot"),
    (28.1, "spin"),
    (29.0, "shot"),
    (30.0, "shot"),
    (31.0, "shot"),
];

/// `PLANETSIM_DEMO=sky`: rugged land from about 200 km: rivers on the
/// ground, then the view tilted to the horizon and up to the zenith (owner,
/// 2026-12-18: rivers hung in the sky, and the view stopped at horizontal).
const SKY_DEMO: &[(f32, &str)] = &[
    (5.0, "rugged"),
    (5.1, "uninspect"),
    (5.25, "zoom"),
    (5.3, "alt=0.032"),
    (9.0, "shot"),
    (9.1, "look=0.8"),
    (10.0, "shot"),
    (10.1, "look=3.0"),
    (11.0, "shot"),
    (11.1, "look=0.0"),
    (11.2, "river"),
    (11.3, "zoom"),
    (11.4, "alt=0.3"),
    (15.0, "shot"),
    (15.1, "alt=0.032"),
    (19.0, "shot"),
];

/// `PLANETSIM_DEMO=lowsun`: polar ice under a low sun from nine heights, to
/// see that the sunlight's colour has no edge that follows the camera (the
/// blue step in a circle, worklogs/2026-12-20-blue-circle.md).
const LOWSUN_DEMO: &[(f32, &str)] = &[
    (4.0, "uninspect"),
    (4.2, "bare"),
    (4.3, "pause"),
    (4.4, "viewpole=12,0.03,-16"),
    (9.4, "shot"),
    (9.5, "viewpole=12,0.1,-16"),
    (14.5, "shot"),
    (14.6, "viewpole=12,0.3,-16"),
    (19.6, "shot"),
    (19.7, "viewpole=12,0.5,-16"),
    (24.7, "shot"),
    (24.8, "viewpole=12,0.7,-16"),
    (29.8, "shot"),
    (29.9, "viewpole=12,0.85,-16"),
    (34.9, "shot"),
    (35.0, "viewpole=12,1.0,-16"),
    (40.0, "shot"),
    (40.1, "viewpole=12,1.3,-16"),
    (45.1, "shot"),
    (45.2, "viewpole=12,2.9,-16"),
    (50.2, "shot"),
];

/// `PLANETSIM_DEMO=seaice`: the edge of the sea ice in a frozen channel near
/// the pole, from afar and close up (worklogs/2026-12-20-sea-ice.md).
const SEAICE_DEMO: &[(f32, &str)] = &[
    (4.0, "uninspect"),
    (4.2, "bare"),
    (4.3, "pause"),
    (4.4, "viewpole=12,0.7,-16"),
    (10.0, "shot"),
    (10.1, "viewpole=12,1.0,-16"),
    (15.7, "shot"),
    (15.8, "at=65.93,28.75,0.1"),
    (21.4, "shot"),
    (21.5, "at=69.2,24.6,0.05"),
    (27.1, "shot"),
    (27.2, "viewpole=12,0.5,-20"),
    (27.3, "look=0.2"),
    (32.9, "shot"),
    (33.0, "viewpole=8,0.006,-20"),
    (33.1, "look=0.3"),
    (38.7, "shot"),
    (38.8, "at=56.2,-46.1,0.1"),
    (44.4, "shot"),
];

/// `PLANETSIM_DEMO=aurora` (with `PLANETSIM_DEMO_SITE=polar`: the highest
/// land north of 57°): the aurora from orbit, at the limb and from the ground
/// (docs/deprecated/aurora.md, phase 1 and 4), at a held hour with the sun on
/// the far side of the planet; then a sunset from the same spot, for
/// comparing the sky with and without the aurora, and the air variants.
/// `view=lat,lon,alt[,heading]` places the camera (degrees; longitude from
/// the site, altitude in radii), `sunaz=az,el` the sun (degrees, from the
/// site).
const AURORA_DEMO: &[(f32, &str)] = &[
    (4.0, "rugged"),
    (4.1, "uninspect"),
    (4.2, "bare"),
    (4.3, "pause"),
    // A sunset: the sun a degree above the horizon, same camera as the next.
    (4.4, "sunaz=0,1.5"),
    (4.5, "view=site,0,eye,0"),
    (4.6, "look=0.45"),
    (9.0, "shot"),
    (9.1, "sunaz=0,40"),
    (11.0, "shot"),
    // Night, from the ground 7° equatorward of the midnight oval: low and up at the
    // curtains, the clock stepped 3 s at a time (600 s, 603 s … 612 s) in five frames, straight overhead, lit mode,
    // then orbit, above the pole, the limb, a storm, no oxygen, CO2 air.
    (11.1, "viewpole=30,eye"),
    (11.2, "aurora=time:600"),
    (11.3, "look=1.0"),
    (13.8, "shot"),
    (13.9, "look=1.25"),
    // The camera needs a few seconds to settle on its look; then five frames,
    // the clock held at 600, 603 … 612 s.
    (21.0, "aurora=time:600"),
    (22.0, "shot"),
    (22.1, "aurora=time:603"),
    (25.0, "shot"),
    (25.1, "aurora=time:606"),
    (28.0, "shot"),
    (28.1, "aurora=time:609"),
    (31.0, "shot"),
    (31.1, "aurora=time:612"),
    (34.0, "shot"),
    (35.2, "aurora=time:600"),
    (35.3, "aurora=storm:0"),
    (35.35, "viewpole=24.5,eye"),
    (35.4, "look=3.0"),
    (37.4, "shot"),
    (37.5, "look=2.5"),
    (39.0, "shot"),
    (39.05, "aurora=reset"),
    (39.1, "viewpole=30,eye"),
    (39.2, "look=1.25"),
    (39.3, "lit"),
    (41.3, "shot"),
    (41.4, "real"),
    (41.5, "viewpole=62,0.6"),
    (41.6, "look=0.70"),
    (43.6, "shot"),
    (43.7, "viewpole=4,1.0,30"),
    (43.8, "look=0.0"),
    (45.8, "shot"),
    (45.85, "viewpole=23,0.5,30"),
    (45.86, "look=0.0"),
    (47.0, "shot"),
    (47.1, "viewpole=55,0.15"),
    (47.2, "look=0.62"),
    (48.0, "shot"),
    (48.1, "look=0.72"),
    (49.6, "shot"),
    (49.7, "aurora=storm:0.9"),
    (49.8, "aurora=sub:14"),
    (51.8, "shot"),
    (51.9, "aurora=reset"),
    (52.0, "aurora=air:0,0.8,0.82"),
    (54.0, "shot"),
    (54.1, "aurora=air:0,0,0.04"),
    (56.1, "shot"),
    (56.2, "aurora=reset"),
    // The same sky with the aurora off, to see that the dark sky is as dark.
    (56.5, "viewpole=30,eye"),
    (56.6, "look=0.75"),
    (56.7, "aurora=time:600"),
    (58.5, "shot"),
    (58.6, "aurora=off"),
    (60.5, "shot"),
    (60.6, "aurora=reset"),
    // Rising through the ribbon's fade (105 to 205 km): no switch, only a gradual change.
    (61.0, "aurora=time:600"),
    (61.1, "viewpole=23,0.0165,30"),
    (61.2, "look=0.9"),
    (62.0, "alt=0.0165"),
    (64.0, "shot"),
    (65.0, "alt=0.021"),
    (67.0, "shot"),
    (68.0, "alt=0.026"),
    (70.0, "shot"),
    (71.0, "alt=0.032"),
    (73.0, "shot"),
    (74.0, "alt=0.04"),
    (76.0, "shot"),
    (77.0, "aurora=reset"),
];

/// `PLANETSIM_DEMO=overhead`: the same spot looking straight down from 100
/// and 500 km, at noon (overhead slope contrast off, then the default) and
/// at dusk, the sim paused (relief under a high sun; owner feedback
/// 2026-12-13, part D). `PLANETSIM_DEMO_SITE=tropics` puts the sun nearly
/// overhead.
const OVERHEAD_DEMO: &[(f32, &str)] = &[
    (5.0, "rugged"),
    (5.1, "uninspect"),
    (5.2, "bare"),
    (5.25, "zoom"),
    (5.3, "alt=0.0157"),
    (5.4, "look=-1.5"),
    (5.5, "sun=0"),
    (5.6, "pause"),
    (10.0, "contrast=0"),
    (10.5, "shot"),
    (10.6, "contrast"),
    (11.0, "shot"),
    (11.1, "alt=0.0785"),
    (16.0, "contrast=0"),
    (16.5, "shot"),
    (16.6, "contrast"),
    (17.0, "shot"),
    (17.1, "sun=1.35"),
    (19.0, "shot"),
    (19.1, "alt=0.0157"),
    (24.0, "shot"),
];

/// `PLANETSIM_DEMO=coastab`: a shore (`PLANETSIM_DEMO_SITE=coast` or
/// `tropics-coast`) looking straight down from 500, 130 and 60 km, each
/// shot with the vertex coast and then the per-pixel coast, the sim paused;
/// then orbiting at 60 km with the sim running (owner feedback 2026-12-13, part A).
const COASTAB_DEMO: &[(f32, &str)] = &[
    (5.0, "rugged"),
    (5.1, "uninspect"),
    (5.2, "bare"),
    (5.25, "zoom"),
    (5.3, "alt=0.0785"),
    (5.4, "look=-1.5"),
    (5.5, "pause"),
    (10.0, "pixelcoast=0"),
    (10.5, "shot"),
    (10.6, "pixelcoast=1"),
    (11.0, "shot"),
    (11.1, "alt=0.0204"),
    (16.0, "pixelcoast=0"),
    (16.5, "shot"),
    (16.6, "pixelcoast=1"),
    (17.0, "shot"),
    (17.1, "alt=0.00942"),
    (22.0, "pixelcoast=0"),
    (22.5, "shot"),
    (22.6, "pixelcoast=1"),
    (23.0, "shot"),
    (23.1, "pause"),
    (23.2, "spin"),
    (24.0, "shot"),
    (25.0, "shot"),
    (26.0, "shot"),
];

/// `PLANETSIM_DEMO=fire`: the most fire-prone land at midnight, from afar
/// and closer.
const FIRE_DEMO: &[(f32, &str)] = &[
    (6.0, "bare"),
    (6.1, "fire"),
    (10.0, "shot"),
    (11.0, "closer"),
    (16.0, "shot"),
    (17.0, "ignite"),
    (19.0, "shot"),
    (26.0, "shot"),
];

/// Note where fire is fiercest, only when the fire demo runs.
pub(crate) fn note_fire(world: &sim::World, fire: &[f32], mailbox: &SimMailbox) {
    if crate::util::config::AppConfig::get().demo_name() != Some("fire") {
        return;
    }
    if let Some(i) = (0..fire.len()).max_by(|&a, &b| fire[a].total_cmp(&fire[b])) {
        mailbox.set_fire_peak(world.space.sample_pos(i));
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn demo(
    mut commands: Commands,
    time: Res<Time>,
    link: Res<Link>,
    // Grouped: a system takes at most 16 inputs.
    (mailbox, latest): (Res<SimMailbox>, Res<crate::ui::Latest>),
    window: Query<&Window, With<bevy::window::PrimaryWindow>>,
    camera: Query<(&Camera, &GlobalTransform), With<Camera3d>>,
    floating_origin: Res<crate::input::camera::FloatingOrigin>,
    globe: Res<crate::render::globe::Globe>,
    map: Res<crate::input::mapview::MapView>,
    mut orbit: ResMut<crate::input::camera::Orbit>,
    mut day: ResMut<crate::input::camera::DayNight>,
    mut ui_state: ResMut<crate::ui::UiState>,
    mut state: ResMut<Interact>,
    // The next step, and the last ground seen at the middle of the screen.
    mut progress: Local<(usize, Option<crate::input::pick::Hit>)>,
    mut shots: Local<u32>,
    mut inspected: Local<Option<Vec3>>,
) {
    let cfg = crate::util::config::AppConfig::get();
    if !cfg.is_demo() {
        return;
    }
    let now = time.elapsed_secs();
    let (Ok(window), Ok((cam, tf))) = (window.single(), camera.single()) else { return };
    let (step, last_hit) = &mut *progress;
    // Looking at the sky, the script goes on with the last ground it saw.
    *last_hit = crate::input::pick::screen_center(window, cam, tf, &floating_origin, &globe, &map).or(*last_hit);
    let Some(h) = *last_hit else { return };
    // Keep the brush ring up through the raise step.
    let script = match cfg.demo_name() {
        Some("focus") => FOCUS_DEMO,
        Some("fire") => FIRE_DEMO,
        Some("descend") => DESCEND_DEMO,
        Some("coast") => COAST_DEMO,
        Some("holes") => HOLES_DEMO,
        Some("relief") => RELIEF_DEMO,
        Some("sky") => SKY_DEMO,
        Some("overhead") => OVERHEAD_DEMO,
        Some("aurora") => AURORA_DEMO,
        Some("lowsun") => LOWSUN_DEMO,
        Some("seaice") => SEAICE_DEMO,
        Some("coastab") => COASTAB_DEMO,
        Some("ui") => UI_DEMO,
        Some("spaceview") => SPACEVIEW_DEMO,
        Some("ground") => GROUND_DEMO,
        Some("topo") => TOPO_DEMO,
        _ => DEMO,
    };
    while let Some(&(at, what)) = script.get(*step) {
        if now < at {
            break;
        }
        *step += 1;
        match what {
            "impact" => state.strike(&link, now, h.bevy_dir, IMPACT_KM, false, false),
            "raise" => {
                state.ring_until = now + 2.0;
                state.brushing = 1.0;
                let _ = link.tx.send(Command::Reshape(h.dir, state.brush_km as f64 * 1000.0, 3000.0));
            }
            "shower" => state.request_shower(&link, h.bevy_dir, true),
            "plume" => state.plume(&link, now, h),
            "life" => {
                let _ = link.tx.send(Command::Layer(sim::render::Layer::Life));
            }
            "cull" => {
                let _ = link.tx.send(Command::Cull(h.dir, state.brush_radians() * 2.0, 0.95));
            }
            "inspect" => {
                *inspected = Some(h.bevy_dir);
                let _ = link.tx.send(Command::Inspect(Some(h.dir)));
            }
            "clades" => {
                ui_state.tree = true;
                let _ = link.tx.send(Command::ShowTree(true));
                let _ = link.tx.send(Command::TreeClades(!cfg.demo_rows));
            }
            "zoom" => {
                // Down near the ground, so the focus patch is worth seeing.
                orbit.spin = false;
                orbit.target_altitude = 0.006;
                // Over the place inspected earlier (land, with life).
                if let Some(d) = *inspected {
                    orbit.pitch = (d.y as f64).clamp(-1.0, 1.0).asin();
                    orbit.yaw = (d.x as f64).atan2(d.z as f64);
                }
                // Lit from over the shoulder, whatever the hour there.
                day.on = false;
                let _ = link.tx.send(Command::Layer(sim::render::Layer::Terrain));
                mailbox.clear_guide();
            }
            "rugged" => {
                // The highest land: mountains, where detail shows best.
                let t = &globe.topology;
                let sea = globe.sea_level;
                // PLANETSIM_DEMO_SITE=tropics: the highest land within 25°
                // of the equator, mostly below the snow, to see rock colours.
                let tropics = cfg.demo_site.as_deref().is_some_and(|x| x.contains("tropics"));
                // PLANETSIM_DEMO_SITE=polar: the highest land north of 57°.
                let polar = cfg.demo_site.as_deref().is_some_and(|x| x.contains("polar"));
                let warm = |i: usize| (!tropics || crate::to_bevy(t.pos[i]).normalize().y.abs() < 0.42) && (!polar || crate::to_bevy(t.pos[i]).normalize().y > 0.84);
                // PLANETSIM_DEMO_SITE=coast: a low shore cell (land with sea
                // beside it) under the highest land, to see the coast.
                // Both combine: `tropics-coast`.
                let coast = cfg.demo_site.as_deref().is_some_and(|x| x.contains("coast")) || cfg.demo_name() == Some("coast");
                let e = &globe.elevation;
                let n = t.len().min(e.len());
                let score = |i: usize| -> f32 {
                    if !coast {
                        return e[i];
                    }
                    let nb = t.neighbors(i);
                    // A low shore (within 300 m of the sea), backed by hills.
                    if e[i] > sea + 300.0 || !nb.iter().any(|&j| (j as usize) < n && e[j as usize] < sea) {
                        return f32::MIN;
                    }
                    nb.iter().filter(|&&j| (j as usize) < n).map(|&j| e[j as usize]).fold(e[i], f32::max)
                };
                let best = (0..n).filter(|&i| e[i] > sea && warm(i)).max_by(|&a, &b| score(a).total_cmp(&score(b)));
                if let Some(i) = best {
                    let p = crate::to_bevy(t.pos[i]).normalize();
                    eprintln!("demo: site at {:.1}° N, yaw {:.1}°", p.y.asin().to_degrees(), p.x.atan2(p.z).to_degrees());
                    *inspected = Some(crate::to_bevy(t.pos[i]).normalize());
                }
            }
            "river" => {
                // The biggest river reach, to see that rivers lie on the land.
                let reach = latest.0.iter().flat_map(|f| &f.rivers).max_by(|a, b| a.2.total_cmp(&b.2));
                info!("demo: biggest river reach {reach:?}");
                if let Some(p) = reach.and_then(|r| globe.topology.pos.get(r.0 as usize)) {
                    *inspected = Some(crate::to_bevy(*p).normalize());
                }
            }
            "bare" => {
                // No panels over the shot (they fill a small window).
                ui_state.help = false;
                commands.queue(|w: &mut World| {
                    let mut q = w.query_filtered::<&mut Node, With<crate::ui::windows::Win>>();
                    for mut n in q.iter_mut(w) {
                        n.display = Display::None;
                    }
                });
            }
            "fire" => {
                // Face the fiercest fire, with the sun behind the planet,
                // and hold the hour still.
                if let Some(p) = mailbox.fire_peak() {
                    let d = crate::to_bevy(p).normalize();
                    orbit.spin = false;
                    orbit.pitch = (d.y as f64).clamp(-1.0, 1.0).asin();
                    orbit.yaw = (d.x as f64).atan2(d.z as f64);
                    orbit.target_altitude = 0.8;
                    day.on = true;
                    day.season = 0.0;
                    day.day_seconds = 1e9;
                    day.hour_angle = (p[1].atan2(p[0]) as f32 + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU);
                }
            }
            "ignite" => {
                // Beside the fiercest fire (on land, unlike the screen
                // centre, which may be sea).
                let at = mailbox.fire_peak().unwrap_or(h.dir);
                let _ = link.tx.send(Command::Ignite(at, state.brush_radians() * 2.0));
            }
            "lit" => day.on = false,
            "real" => day.on = true,
            _ if what.starts_with("aurora=") => {
                // `aurora=storm:x`, `air:o2,n2,bar`, `time:s`, `sub:age`,
                // `off`, `reset`: the aurora's debug overrides.
                let what = what[7..].to_string();
                commands.queue(move |w: &mut World| {
                    let mut d = w.resource_mut::<crate::render::aurora::AuroraDebug>();
                    let (key, val) = what.split_once(':').unwrap_or((what.as_str(), ""));
                    let nums: Vec<f32> = val.split(',').filter_map(|v| v.parse().ok()).collect();
                    match key {
                        "storm" => d.storm = nums.first().copied(),
                        "air" if nums.len() == 3 => d.air = Some((nums[0], nums[1], nums[2])),
                        "time" => d.time = nums.first().copied(),
                        "sub" => d.substorm_age = nums.first().copied(),
                        "off" => d.off = true,
                        _ => *d = Default::default(),
                    }
                });
            }
            "pause" => {
                let _ = link.tx.send(Command::TogglePause);
            }
            "turn" => {
                orbit.yaw += 0.05;
            }
            "spin" => orbit.spin = true,
            "closer" => {
                orbit.target_altitude = 0.15;
            }
            "uninspect" => {
                let _ = link.tx.send(Command::Inspect(None));
            }
            _ if what.starts_with("pixelcoast=") => {
                let on = what.ends_with('1');
                commands.queue(move |w: &mut World| w.resource_mut::<crate::render::effects::PixelCoast>().0 = on);
            }
            _ if what.starts_with("contrast") => {
                // `contrast=x` sets the overhead slope contrast, `contrast`
                // puts back the default (relief.toml).
                let default = crate::input::camera::relief_config().overhead_slope_contrast;
                let x = what.strip_prefix("contrast=").and_then(|v| v.parse().ok()).unwrap_or(default);
                commands.queue(move |w: &mut World| w.resource_mut::<crate::Exaggeration>().overhead_contrast = x);
            }
            _ if what.starts_with("sun=") => {
                // The real sun, held still: its hour angle past noon over
                // the spot (radians; 0 noon), at equinox.
                let past: f32 = what[4..].parse().unwrap_or(0.0);
                let d = to_sim(inspected.unwrap_or(h.bevy_dir));
                day.on = true;
                day.season = 0.0;
                day.day_seconds = 1e9;
                day.hour_angle = ((d[1].atan2(d[0])) as f32 + past).rem_euclid(std::f32::consts::TAU);
            }
            _ if what.starts_with("view=") => {
                // `view=lat,lon,alt[,heading]`: degrees (`site` = the site's
                // latitude), longitude from the site's, altitude in radii or
                // `eye`, heading clockwise from north.
                let f: Vec<&str> = what[5..].split(',').collect();
                let site = inspected.unwrap_or(h.bevy_dir);
                let (site_lat, site_lon) = ((site.y as f64).clamp(-1.0, 1.0).asin(), (site.x as f64).atan2(site.z as f64));
                orbit.spin = false;
                orbit.flying = None;
                orbit.pitch = if f[0] == "site" { site_lat } else { f[0].parse::<f64>().unwrap_or(0.0).to_radians() };
                orbit.yaw = site_lon + f.get(1).and_then(|v| v.parse::<f64>().ok()).unwrap_or(0.0).to_radians();
                let alt = match f.get(2) {
                    Some(&"eye") => crate::input::camera::eye_altitude_radii(globe.radius_m as f64),
                    Some(v) => v.parse().unwrap_or(orbit.altitude),
                    None => orbit.altitude,
                };
                orbit.altitude = alt;
                orbit.target_altitude = alt;
                orbit.heading = f.get(3).and_then(|v| v.parse::<f32>().ok()).unwrap_or(0.0).to_radians();
                orbit.look_pitch = 0.0;
            }
            _ if what.starts_with("at=") => {
                // `at=lat,yaw,alt`: straight down on a place of the globe, whatever
                // site was picked: degrees, altitude in radii; the sun stays.
                let f: Vec<f64> = what[3..].split(',').filter_map(|v| v.parse().ok()).collect();
                if let [lat, yaw, alt] = f[..] {
                    orbit.spin = false;
                    orbit.flying = None;
                    (orbit.pitch, orbit.yaw) = (lat.to_radians(), yaw.to_radians());
                    (orbit.altitude, orbit.target_altitude) = (alt, alt);
                    orbit.look_pitch = 0.0;
                }
            }
            _ if what.starts_with("viewpole=") => {
                // `viewpole=D,alt[,tip]`: the camera `D`° from the magnetic pole on
                // the midnight side (the sun held opposite), facing the pole,
                // so the oval lies ahead whatever the land below.
                let f: Vec<f64> = what[9..].split(',').filter_map(|v| v.parse().ok()).collect();
                let v = crate::render::aurora::pole_view(crate::render::aurora::config(), f.first().copied().unwrap_or(30.0), f.get(2).copied().unwrap_or(0.0));
                orbit.spin = false;
                orbit.flying = None;
                orbit.pitch = v.pitch;
                orbit.yaw = v.yaw;
                orbit.heading = v.heading;
                let alt = if what.ends_with("eye") {
                    crate::input::camera::eye_altitude_radii(globe.radius_m as f64)
                } else {
                    f.get(1).copied().unwrap_or(0.1)
                };
                orbit.altitude = alt;
                orbit.target_altitude = alt;
                orbit.look_pitch = 0.0;
                day.on = true;
                // A third number tips the sun that many degrees below the pole's
                // horizon (polar night: the whole oval in the dark).
                day.fixed = Some(v.sun);
            }
            _ if what.starts_with("sunaz=") => {
                // `sunaz=az,el`: a held sun, `az` degrees clockwise from
                // north and `el` above the horizon, as seen from the site.
                let f: Vec<f64> = what[6..].split(',').filter_map(|v| v.parse().ok()).collect();
                let site = inspected.unwrap_or(h.bevy_dir);
                let (out, north, east) = crate::input::camera::frame_f64(
                    (site.x as f64).atan2(site.z as f64),
                    (site.y as f64).clamp(-1.0, 1.0).asin(),
                );
                let (az, el) = (f.first().copied().unwrap_or(0.0).to_radians(), f.get(1).copied().unwrap_or(0.0).to_radians());
                let d = out * el.sin() + (north * az.cos() + east * az.sin()) * el.cos();
                day.on = true;
                day.fixed = Some(d.as_vec3().normalize());
            }
            _ if what.starts_with("look=") => {
                orbit.look_pitch = what[5..].parse().unwrap_or(orbit.look_pitch);
            }
            _ if what.starts_with("alt=") => {
                orbit.spin = false;
                orbit.target_altitude = what[4..].parse().unwrap_or(orbit.target_altitude);
            }
            "low" => {
                // As low as the camera goes (legacy 25 km close-up).
                orbit.target_altitude = crate::input::camera::LEGACY_LOW_ALTITUDE;
            }
            "eye" => {
                // Band 0 eye height (1.7 m) over the limit surface.
                orbit.spin = false;
                let eye = crate::input::camera::eye_altitude_radii(globe.radius_m as f64);
                orbit.target_altitude = eye;
                orbit.altitude = eye;
            }
            "focus" => {
                // Where the camera looks, as the real trigger does.
                let _ = link.tx.send(Command::FocusPatch(Some(crate::render::patchview::Focus::at(h.dir, &globe))));
            }
            "knobs" => ui_state.knobs = true,
            "small-knobs" => commands.queue(|w: &mut World| {
                // As if the player dragged its grip: a short window that scrolls.
                let mut q = w.query::<&mut crate::ui::windows::Win>();
                for mut win in q.iter_mut(w) {
                    if win.key == "knobs" {
                        win.resize_to(Some(Vec2::new(460.0, 180.0)));
                    }
                }
            }),
            "spaceview" => crate::input::keys::press(crate::input::keys::Action::SpaceView, false),
            "topo" => crate::input::keys::press(crate::input::keys::Action::Topo, false),
            "layer3" => crate::input::keys::press(crate::input::keys::Action::LayerTemperature, false),
            "layer1" => crate::input::keys::press(crate::input::keys::Action::LayerTerrain, false),
            "mapkey" => crate::input::keys::press(crate::input::keys::Action::Map, false),
            "fans" => commands.queue(|w: &mut World| w.resource_mut::<crate::ui::ForecastFans>().0 = true),
            "species" => {
                let _ = link.tx.send(Command::Page(sim_lore::encyclopedia::Topic::Species));
            }
            "range" => {
                let lead = mailbox.inspected().and_then(|p| p.species.first().map(|s| s.0));
                let _ = link.tx.send(Command::ShowRange(lead));
            }
            "search" => {
                commands.queue(|w: &mut World| {
                    let mut q = w.query_filtered::<&mut crate::ui::text_input::TextInput, With<crate::ui::search::SearchBox>>();
                    if let Some(mut inp) = q.iter_mut(w).next() {
                        inp.text = "rhiz".into();
                        inp.focused = true;
                        inp.changed = true;
                    }
                });
            }
            "guide" => {
                let lead = mailbox.inspected().and_then(|p| p.species.first().map(|s| s.0));
                if let Some(node) = lead {
                    let _ = link.tx.send(Command::FieldGuide(node));
                }
            }
            "pick" => {
                let _ = link.tx.send(Command::Carry(h.dir, state.brush_radians()));
            }
            "plant" => {
                // Somewhere else: a stretch east of the centre.
                let there = Quat::from_rotation_y(1.0) * h.bevy_dir;
                let _ = link.tx.send(Command::Carry(to_sim(there), state.brush_radians() * 2.0));
            }
            _ => {
                if let Some(f) = crate::render::patchview::SHOWN.lock().ok().as_deref().and_then(|f| f.as_ref()) {
                    let c = crate::to_bevy(f.center).normalize();
                    eprintln!(
                        "demo: patch {:.1} Myr, {:.2}° from the screen centre, h {:.0}..{:.0} m, altitude {:.4}",
                        f.myr,
                        c.angle_between(h.bevy_dir).to_degrees(),
                        f.surface.mesh_h.iter().cloned().fold(f32::MAX, f32::min),
                        f.surface.mesh_h.iter().cloned().fold(f32::MIN, f32::max),
                        orbit.altitude
                    );
                }
                let path = crate::sim_bridge::simthread::repo_dir("out").join(format!("demo-{:02}-{:.1}s.png", *shots, now));
                *shots += 1;
                commands
                    .spawn(bevy::render::view::screenshot::Screenshot::primary_window())
                    .observe(bevy::render::view::screenshot::save_to_disk(path));
            }
        }
    }
    if *step >= script.len() && now > script[script.len() - 1].0 + 2.0 {
        std::process::exit(0);
    }
}
