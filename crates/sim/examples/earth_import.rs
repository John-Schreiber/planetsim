//! Build the "Earth today" scenario from ETOPO 2022 and Bird's PB2002 plates.
//!
//! 1. Download surface elevation (public domain, NOAA NCEI), every 5th
//!    sample of the 60 arc-second grid (1/12°, ~37 MB), through OPeNDAP:
//!
//!    curl -o data/etopo/etopo2022_surface_s5.dods "https://www.ngdc.noaa.gov/thredds/dodsC/global/ETOPO2022/60s/60s_surface_elev_netcdf/ETOPO_2022_v1_60s_N90W180_surface.nc.dods?z%5B2:5:10799%5D%5B2:5:21599%5D"
//!
//!    (THREDDS serves ETOPO only as netCDF; its OPeNDAP binary form is easy
//!    to read without a netCDF library. A global single-band GeoTIFF works
//!    too.)
//!
//! 2. Optional, for real plates: Bird (2003), "An updated digital model of
//!    plate boundaries", G-cubed 4(3), 1027. Plate outlines and Euler poles:
//!
//!    curl -o data/pb2002/PB2002_plates.dig.txt http://peterbird.name/oldFTP/PB2002/PB2002_plates.dig.txt
//!    curl -o data/pb2002/PB2002_poles.dat.txt  http://peterbird.name/oldFTP/PB2002/PB2002_poles.dat.txt
//!
//! 3. cargo run --release -p sim --example earth_import -- data/etopo/etopo2022_surface_s5.dods scenarios/earth-today [level] [factor] [--plates data/pb2002] [--preset bare|today|primordial]
//!
//! Presets (default `bare`):
//! - `bare`: Earth-default knobs, no life (a geology and climate test bed).
//! - `today`: the same with a modern biosphere, so land is green and the
//!   climate starts near Earth's.
//! - `primordial`: today's map under early-Earth conditions (about 3.8 Ga):
//!   a faint young Sun (75 %), a 14-hour day, anoxic air with 0.3 bar CO2
//!   and 10 mbar methane, and the primordial vent biosphere. With less
//!   greenhouse it settles into a snowball (the faint young Sun paradox);
//!   the carbon cycle then thaws it over a few Myr. The map is still today's; no
//!   reconstruction of early continents exists to use instead.
//!
//! It block-averages elevation by `factor` (default 3: 1/4°) and writes
//! elevation.tif and a scenario.toml (Earth-default knobs, no life, settle on
//! load). With `--plates`, it also writes plate_id.tif and each plate's Euler
//! pole. PB2002's poles are relative to the Pacific plate; they are shifted to
//! the no-net-rotation frame (the lithosphere as a whole doesn't turn), which
//! is the sim's mantle frame. Without `--plates`, plates are grown at random.
//!
//! Surface elevation includes the ice sheets: the sim reads Antarctica and
//! Greenland as high land, and their ice regrows from the climate.

use std::collections::BTreeMap;
use std::path::Path;

use rayon::prelude::*;
use sim::dmath::DetMath;
use sim::mesh::{V3, cross, dot, from_lon_lat, normalize, scale, sub};
use sim::raster::Raster;
use sim::scenario::{FieldFiles, KnobSetting, LifeSpec, LifeStart, MANIFEST, Manifest, PlatePole, RelaxSpec};

/// The float32 array from a DAP2 `.dods` response holding one 2-D grid
/// (`z[lat][lon]`), latitude ascending. Returns a north-up raster.
fn read_dods(path: &Path) -> Raster {
    let bytes = std::fs::read(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    let marker = b"\nData:\n";
    let start = bytes.windows(marker.len()).position(|w| w == marker).expect("no DAP2 data section") + marker.len();
    let header = String::from_utf8_lossy(&bytes[..start]);
    // "Float32 z[lat = H][lon = W];"
    let dims: Vec<usize> = header
        .lines()
        .find(|l| l.contains("Float32"))
        .expect("no Float32 array in the DDS")
        .split('=')
        .skip(1)
        .map(|s| s.trim_start().split(']').next().unwrap().trim().parse().expect("array size"))
        .collect();
    let (h, w) = (dims[0], dims[1]);
    let be_u32 = |i: usize| u32::from_be_bytes(bytes[i..i + 4].try_into().unwrap()) as usize;
    // XDR arrays carry their length twice.
    assert_eq!((be_u32(start), be_u32(start + 4)), (h * w, h * w), "unexpected array length");
    let values = &bytes[start + 8..start + 8 + 4 * h * w];
    let mut data = vec![0.0f32; h * w];
    for y in 0..h {
        // Flip: row 0 of the file is the southernmost.
        let src = &values[4 * (h - 1 - y) * w..4 * (h - y) * w];
        for (x, c) in src.chunks_exact(4).enumerate() {
            data[y * w + x] = f32::from_be_bytes(c.try_into().unwrap());
        }
    }
    Raster::new(w, h, data).unwrap()
}

/// A plate outline on the unit sphere, with a bounding cap for quick rejects.
struct Outline {
    code: String,
    verts: Vec<V3>,
    centre: V3,
    /// cos of the cap's angular radius.
    cos_radius: f64,
}

impl Outline {
    fn new(code: String, verts: Vec<V3>) -> Self {
        let centre = normalize(verts.iter().fold([0.0; 3], |a, &v| [a[0] + v[0], a[1] + v[1], a[2] + v[2]]));
        // A cap smaller than a hemisphere is convex, so a cap around the
        // vertices also holds the outline. Pad it a little.
        let cos_radius = verts.iter().map(|&v| dot(v, centre)).fold(1.0, f64::min) - 1e-6;
        assert!(cos_radius > 0.0, "plate {code} spans more than a hemisphere");
        Outline { code, verts, centre, cos_radius }
    }

    /// Winding test: the edges seen from `p` turn through ±2π if `p` is
    /// inside, 0 if outside. Works across the dateline and around the poles.
    fn contains(&self, p: V3) -> bool {
        if dot(p, self.centre) < self.cos_radius {
            return false;
        }
        let tangent = |v: V3| sub(v, scale(p, dot(v, p)));
        let mut turn = 0.0;
        let n = self.verts.len();
        for k in 0..n {
            let (a, b) = (tangent(self.verts[k]), tangent(self.verts[(k + 1) % n]));
            turn += dot(cross(a, b), p).atan2_d(dot(a, b));
        }
        turn.abs() > std::f64::consts::PI
    }
}

/// PB2002_plates.dig.txt: a two-letter code, then "lon,lat" lines, then
/// "*** end of line segment ***", per plate.
fn read_outlines(path: &Path) -> Vec<Outline> {
    let text = std::fs::read_to_string(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    let mut out = Vec::new();
    let mut code: Option<String> = None;
    let mut verts = Vec::new();
    for line in text.lines().map(str::trim).filter(|l| !l.is_empty()) {
        if line.starts_with("***") {
            let mut v: Vec<V3> = std::mem::take(&mut verts);
            if v.len() > 1 && dot(v[0], v[v.len() - 1]) > 1.0 - 1e-15 {
                v.pop(); // closing point repeats the first
            }
            out.push(Outline::new(code.take().expect("outline without a code"), v));
        } else if let Some((lon, lat)) = line.split_once(',') {
            let (lon, lat): (f64, f64) = (lon.trim().parse().expect("lon"), lat.trim().parse().expect("lat"));
            verts.push(from_lon_lat(lon.to_radians(), lat.to_radians()));
        } else {
            code = Some(line.to_string());
        }
    }
    out
}

/// PB2002_poles.dat.txt: code, pole latitude, longitude, °/Myr relative to
/// the Pacific plate.
fn read_poles(path: &Path) -> BTreeMap<String, V3> {
    let text = std::fs::read_to_string(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    text.lines()
        .filter_map(|l| {
            let mut f = l.split_whitespace();
            let code = f.next()?.to_string();
            let lat: f64 = f.next()?.parse().ok()?;
            let lon: f64 = f.next()?.parse().ok()?;
            let rate: f64 = f.next()?.parse().ok()?;
            Some((code, scale(from_lon_lat(lon.to_radians(), lat.to_radians()), rate.to_radians() / 1e6)))
        })
        .collect()
}

/// Solve the 3×3 system `m x = b` (Cramer's rule; `m` is well conditioned).
fn solve3(m: [[f64; 3]; 3], b: V3) -> V3 {
    let det = |m: [[f64; 3]; 3]| dot(m[0], cross(m[1], m[2]));
    let d = det(m);
    let col = |k: usize| {
        let mut c = m;
        for (r, row) in c.iter_mut().enumerate() {
            row[k] = b[r];
        }
        det(c) / d
    };
    [col(0), col(1), col(2)]
}

/// Plate id per pixel and each plate's Euler vector in the no-net-rotation
/// frame. Ids index the returned list, in outline-file order.
fn plates(dir: &Path, width: usize, height: usize) -> (Raster, Vec<(String, V3)>) {
    let outlines = read_outlines(&dir.join("PB2002_plates.dig.txt"));
    let poles = read_poles(&dir.join("PB2002_poles.dat.txt"));
    let mut raster = Raster::new(width, height, vec![-1.0; width * height]).unwrap();
    let geo = raster.clone();
    raster.data.par_chunks_mut(width).enumerate().for_each(|(y, row)| {
        for (x, v) in row.iter_mut().enumerate() {
            let (lon, lat) = geo.lon_lat(x, y);
            let p = from_lon_lat(lon, lat);
            if let Some(k) = outlines.iter().position(|o| o.contains(p)) {
                *v = k as f32;
            }
        }
    });
    // Pixels on a shared edge can fall in no outline: take a neighbour's.
    let mut missing = raster.data.iter().filter(|&&v| v < 0.0).count();
    println!("plates: {} outlines, {missing} unassigned pixels before filling", outlines.len());
    while missing > 0 {
        let prev = raster.data.clone();
        for y in 0..height {
            for x in 0..width {
                if prev[y * width + x] >= 0.0 {
                    continue;
                }
                let around = [(x + width - 1) % width, (x + 1) % width].map(|xx| prev[y * width + xx]);
                let vert = [y.saturating_sub(1), (y + 1).min(height - 1)].map(|yy| prev[yy * width + x]);
                if let Some(&k) = around.iter().chain(&vert).find(|&&k| k >= 0.0) {
                    raster.data[y * width + x] = k;
                }
            }
        }
        let now = raster.data.iter().filter(|&&v| v < 0.0).count();
        assert!(now < missing, "plate fill stalled");
        missing = now;
    }

    // No net rotation: shift every pole by the area-weighted mean rotation,
    // Σ_k M_k ω_k = M ω_shift with M_k = Σ_cells area (I − r rᵀ).
    let rel: Vec<V3> =
        outlines.iter().map(|o| *poles.get(&o.code).unwrap_or_else(|| panic!("no pole for plate {}", o.code))).collect();
    let mut m = [[0.0; 3]; 3];
    let mut rhs = [0.0; 3];
    for y in 0..height {
        let (_, lat) = raster.lon_lat(0, y);
        let w = lat.cos_d();
        for x in 0..width {
            let (lon, lat) = raster.lon_lat(x, y);
            let r = from_lon_lat(lon, lat);
            let om = rel[raster.data[y * width + x] as usize];
            for i in 0..3 {
                for j in 0..3 {
                    let a = w * (if i == j { 1.0 } else { 0.0 } - r[i] * r[j]);
                    m[i][j] += a;
                    rhs[i] += a * om[j];
                }
            }
        }
    }
    let shift = solve3(m, rhs);
    let to_cm_yr = |o: V3| o.iter().map(|c| c * c).sum::<f64>().sqrt() * 6.371e6 * 100.0;
    println!("no-net-rotation shift: {:.4} °/Myr", (to_cm_yr(shift) / 6.371e8 * 1e6).to_degrees());
    let list = outlines.iter().zip(&rel).map(|(o, &om)| (o.code.clone(), sub(om, shift))).collect();
    (raster, list)
}

fn main() {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let plates_dir = args.iter().position(|a| a == "--plates").map(|i| {
        let dir = args.get(i + 1).expect("--plates needs a directory").clone();
        args.drain(i..=i + 1);
        dir
    });
    let preset = args.iter().position(|a| a == "--preset").map(|i| {
        let v = args.get(i + 1).expect("--preset needs bare, today or primordial").clone();
        args.drain(i..=i + 1);
        v
    });
    let preset = preset.as_deref().unwrap_or("bare");
    if !matches!(preset, "bare" | "today" | "primordial") {
        eprintln!("unknown --preset {preset}: use bare, today or primordial");
        std::process::exit(2);
    }
    if args.len() < 2 {
        eprintln!("usage: earth_import <etopo.dods|etopo.tif> <out dir> [level=7] [factor=3] [--plates <PB2002 dir>] [--preset bare|today|primordial]");
        std::process::exit(2);
    }
    let input = Path::new(&args[0]);
    let out = Path::new(&args[1]);
    let level: u32 = args.get(2).map_or(7, |s| s.parse().expect("level"));
    let factor: usize = args.get(3).map_or(3, |s| s.parse().expect("factor"));

    let raw = if input.extension().is_some_and(|e| e == "dods") {
        read_dods(input)
    } else {
        Raster::read_tiff(input).unwrap_or_else(|e| panic!("{}: {e}", input.display()))
    };
    assert_eq!(raw.width, 2 * raw.height, "expected a whole-globe raster (width = 2 × height)");
    let fill = raw.data.iter().filter(|&&v| !(-12000.0..=9000.0).contains(&v)).count();
    assert_eq!(fill, 0, "{fill} samples outside Earth's range (fill values?)");
    let r = raw.downsample(factor);
    let land = r.data.iter().filter(|&&v| v > 0.0).count() as f64 / r.data.len() as f64;
    let (lo, hi) = r.data.iter().fold((f32::MAX, f32::MIN), |(a, b), &v| (a.min(v), b.max(v)));
    println!("{}×{} → {}×{}: {lo:.0} to {hi:.0} m, land {:.1} % of pixels", raw.width, raw.height, r.width, r.height, 100.0 * land);

    std::fs::create_dir_all(out).unwrap();
    r.write_tiff(out.join("elevation.tif")).unwrap();

    let (name, epoch_ma, start, knobs, conditions) = match preset {
        "today" => ("Earth today", 0.0, LifeStart::Modern, BTreeMap::new(), "Earth-default knobs, a modern biosphere."),
        "primordial" => (
            "Primordial Earth",
            3800.0,
            LifeStart::Primordial,
            BTreeMap::from([
                ("planet.solar_constant".to_string(), 0.75 * 1361.0),
                ("planet.rotation".to_string(), 14.0),
                ("planet.co2".to_string(), 300_000.0),
                ("planet.ch4".to_string(), 10_000.0),
                ("planet.o2".to_string(), 0.0),
            ]),
            "Early-Earth conditions on today's map: a faint young Sun (75 %), a 14-hour day, \
             0.3 bar CO2 and 10 mbar methane (enough to keep the faint-Sun world from \
             starting as a snowball), no oxygen, vent microbes.",
        ),
        _ => ("Earth today (bare)", 0.0, LifeStart::None, BTreeMap::new(), "Earth-default knobs, no life."),
    };
    let mut description =
        format!("Present-day surface elevation (ice sheets included) from ETOPO 2022 (NOAA NCEI, public domain). {conditions}");
    let mut fields = FieldFiles {
        elevation: "elevation.tif".into(),
        uplift: None,
        plate_id: None,
        crust_age: None,
        continental: None,
        thickness: None,
    };
    let mut poles = BTreeMap::new();
    if let Some(dir) = plates_dir {
        // Half the elevation resolution is plenty for plate outlines.
        let (ids, list) = plates(Path::new(&dir), r.width / 2, r.height / 2);
        ids.write_tiff(out.join("plate_id.tif")).unwrap();
        fields.plate_id = Some("plate_id.tif".into());
        for (k, (code, omega)) in list.into_iter().enumerate() {
            poles.insert(k.to_string(), PlatePole::from_omega(omega, &code));
        }
        description += " Plates and Euler poles from Bird (2003) PB2002, shifted to no net rotation.";
    } else {
        description += " Plates are grown at random (no --plates given).";
    }
    let manifest = Manifest {
        name: name.into(),
        description,
        level,
        seed: 1,
        epoch_ma,
        relax: Some(RelaxSpec::default()),
        knobs: knobs.into_iter().map(|(k, v)| (k, KnobSetting::Number(v))).collect(),
        life: LifeSpec { start },
        fields,
        plates: poles,
        snapshot: None,
    };
    std::fs::write(out.join(MANIFEST), toml::to_string_pretty(&manifest).unwrap()).unwrap();
    println!("wrote {}", out.display());
}
