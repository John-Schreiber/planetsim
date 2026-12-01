//! Build the "Earth today" scenario from ETOPO 2022.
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
//! 2. cargo run --release -p sim --example earth_import -- data/etopo/etopo2022_surface_s5.dods scenarios/earth-today [level] [factor]
//!
//! It block-averages by `factor` (default 3: 1/4°), writes elevation.tif and
//! a scenario.toml (Earth-default knobs, no life, settle on load). Plates are
//! grown from random seeds until the loader takes plate ids and Euler poles.
//!
//! Surface elevation includes the ice sheets: the sim reads Antarctica and
//! Greenland as high land, and their ice regrows from the climate.

use std::path::Path;

use sim::raster::Raster;
use sim::scenario::{FieldFiles, LifeSpec, LifeStart, MANIFEST, Manifest, RelaxSpec};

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

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.len() < 2 {
        eprintln!("usage: earth_import <etopo.dods|etopo.tif> <out dir> [level=7] [factor=3]");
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
    let manifest = Manifest {
        name: "Earth today".into(),
        description: "Present-day surface elevation (ice sheets included) from ETOPO 2022 (NOAA NCEI, public domain), \
            Earth-default knobs, no life. Plates are grown at random until plate ids and Euler poles are supported."
            .into(),
        level,
        seed: 1,
        epoch_ma: 0.0,
        relax: Some(RelaxSpec::default()),
        knobs: Default::default(),
        life: LifeSpec { start: LifeStart::None },
        fields: FieldFiles { elevation: "elevation.tif".into(), uplift: None },
    };
    std::fs::write(out.join(MANIFEST), toml::to_string_pretty(&manifest).unwrap()).unwrap();
    println!("wrote {}", out.display());
}
