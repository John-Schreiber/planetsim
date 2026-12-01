//! Equirectangular rasters: the interchange format for scenarios.
//!
//! A raster covers the whole globe. Row 0 is the northern edge, column 0 the
//! antimeridian (−180°), and pixel values sit at pixel centres. Files are
//! single-band TIFFs; values are read as any integer or float type and
//! written as 32-bit float.

use crate::dmath::DetMath;
use std::f64::consts::PI;
use std::fs::File;
use std::io::{BufReader, BufWriter};
use std::path::Path;

use rayon::prelude::*;
use tiff::decoder::{Decoder, DecodingResult};
use tiff::encoder::{Compression, DeflateLevel, TiffEncoder, colortype};

use crate::mesh::{Mesh, from_lon_lat};

#[derive(Debug)]
pub enum RasterError {
    Io(std::io::Error),
    Tiff(tiff::TiffError),
    /// Data length doesn't match width × height (multi-band files land here).
    Shape { width: usize, height: usize, len: usize },
}

impl std::fmt::Display for RasterError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            RasterError::Io(e) => write!(f, "{e}"),
            RasterError::Tiff(e) => write!(f, "TIFF: {e}"),
            RasterError::Shape { width, height, len } => {
                write!(f, "{len} values for a {width}×{height} raster (only single-band rasters are supported)")
            }
        }
    }
}

impl std::error::Error for RasterError {}

impl From<std::io::Error> for RasterError {
    fn from(e: std::io::Error) -> Self {
        RasterError::Io(e)
    }
}

impl From<tiff::TiffError> for RasterError {
    fn from(e: tiff::TiffError) -> Self {
        RasterError::Tiff(e)
    }
}

/// How a field is resampled onto the mesh.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Area-weighted mean (elevation, age, thickness).
    Continuous,
    /// Area-weighted majority (plate ids, masks).
    Categorical,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Raster {
    pub width: usize,
    pub height: usize,
    pub data: Vec<f32>,
}

impl Raster {
    pub fn new(width: usize, height: usize, data: Vec<f32>) -> Result<Self, RasterError> {
        if data.len() != width * height || width == 0 || height == 0 {
            return Err(RasterError::Shape { width, height, len: data.len() });
        }
        Ok(Raster { width, height, data })
    }

    /// Longitude and latitude of a pixel centre, radians.
    pub fn lon_lat(&self, x: usize, y: usize) -> (f64, f64) {
        (-PI + (x as f64 + 0.5) / self.width as f64 * 2.0 * PI, PI / 2.0 - (y as f64 + 0.5) / self.height as f64 * PI)
    }

    /// Fractional pixel coordinates of a point (pixel centres at .0).
    fn pixel_coords(&self, lon: f64, lat: f64) -> (f64, f64) {
        let x = (lon + PI) / (2.0 * PI) * self.width as f64 - 0.5;
        let y = (PI / 2.0 - lat) / PI * self.height as f64 - 0.5;
        (x, y)
    }

    fn at(&self, x: isize, y: isize) -> f32 {
        let x = x.rem_euclid(self.width as isize) as usize;
        let y = y.clamp(0, self.height as isize - 1) as usize;
        self.data[y * self.width + x]
    }

    /// Bilinear sample; wraps in longitude, clamps at the poles.
    pub fn bilinear(&self, lon: f64, lat: f64) -> f64 {
        let (x, y) = self.pixel_coords(lon, lat);
        let (x0, y0) = (x.floor(), y.floor());
        let (fx, fy) = (x - x0, y - y0);
        let (x0, y0) = (x0 as isize, y0 as isize);
        let v = |dx, dy| self.at(x0 + dx, y0 + dy) as f64;
        (v(0, 0) * (1.0 - fx) + v(1, 0) * fx) * (1.0 - fy) + (v(0, 1) * (1.0 - fx) + v(1, 1) * fx) * fy
    }

    pub fn nearest(&self, lon: f64, lat: f64) -> f64 {
        let (x, y) = self.pixel_coords(lon, lat);
        self.at(x.round() as isize, y.round() as isize) as f64
    }

    pub fn read_tiff(path: impl AsRef<Path>) -> Result<Self, RasterError> {
        let mut dec = Decoder::new(BufReader::new(File::open(path)?))?;
        let (w, h) = dec.dimensions()?;
        let data: Vec<f32> = match dec.read_image()? {
            DecodingResult::U8(v) => v.into_iter().map(|x| x as f32).collect(),
            DecodingResult::U16(v) => v.into_iter().map(|x| x as f32).collect(),
            DecodingResult::U32(v) => v.into_iter().map(|x| x as f32).collect(),
            DecodingResult::U64(v) => v.into_iter().map(|x| x as f32).collect(),
            DecodingResult::F16(v) => v.into_iter().map(f32::from).collect(),
            DecodingResult::F32(v) => v,
            DecodingResult::F64(v) => v.into_iter().map(|x| x as f32).collect(),
            DecodingResult::I8(v) => v.into_iter().map(|x| x as f32).collect(),
            DecodingResult::I16(v) => v.into_iter().map(|x| x as f32).collect(),
            DecodingResult::I32(v) => v.into_iter().map(|x| x as f32).collect(),
            DecodingResult::I64(v) => v.into_iter().map(|x| x as f32).collect(),
        };
        Raster::new(w as usize, h as usize, data)
    }

    pub fn write_tiff(&self, path: impl AsRef<Path>) -> Result<(), RasterError> {
        let mut enc =
            TiffEncoder::new(BufWriter::new(File::create(path)?))?.with_compression(Compression::Deflate(DeflateLevel::Balanced));
        enc.write_image::<colortype::Gray32Float>(self.width as u32, self.height as u32, &self.data)?;
        Ok(())
    }

    /// Block mean over `factor`×`factor` pixels (width and height must divide).
    pub fn downsample(&self, factor: usize) -> Raster {
        assert!(factor > 0 && self.width.is_multiple_of(factor) && self.height.is_multiple_of(factor), "factor must divide the raster");
        let (w, h) = (self.width / factor, self.height / factor);
        let data = (0..w * h)
            .into_par_iter()
            .map(|i| {
                let (bx, by) = (i % w, i / w);
                let mut s = 0.0f64;
                for y in by * factor..(by + 1) * factor {
                    for x in bx * factor..(bx + 1) * factor {
                        s += self.data[y * self.width + x] as f64;
                    }
                }
                (s / (factor * factor) as f64) as f32
            })
            .collect();
        Raster { width: w, height: h, data }
    }

    /// A mesh field drawn as a raster: linear inside triangles for
    /// continuous fields, the dominant cell for categorical ones.
    pub fn from_mesh(mesh: &Mesh, field: &[f64], kind: Kind, width: usize, height: usize) -> Raster {
        assert_eq!(field.len(), mesh.len());
        let grid = crate::render::sample_grid(mesh, width, height);
        let data = grid
            .par_iter()
            .map(|s| match kind {
                Kind::Continuous => s.of(field) as f32,
                Kind::Categorical => field[s.nearest()] as f32,
            })
            .collect();
        Raster { width, height, data }
    }

    /// The mesh cell each pixel centre falls in (nearest cell). `to_mesh`
    /// and `from_mesh_cells` share it, so a field written per cell reads
    /// back exactly.
    fn owners(width: usize, height: usize, mesh: &Mesh) -> Vec<u32> {
        let geo = Raster { width, height, data: Vec::new() };
        let geo = &geo;
        (0..height)
            .into_par_iter()
            .flat_map_iter(|y| {
                let mut hint = 0u32;
                (0..width).map(move |x| {
                    let (lon, lat) = geo.lon_lat(x, y);
                    hint = mesh.nearest(from_lon_lat(lon, lat), hint);
                    hint
                })
            })
            .collect()
    }

    /// A mesh field drawn cell by cell: every pixel takes the value of the
    /// cell it falls in. Blocky, but `to_mesh` reads it back exactly (up to
    /// f32 rounding) wherever a cell owns at least one pixel.
    pub fn from_mesh_cells(mesh: &Mesh, field: &[f64], width: usize, height: usize) -> Raster {
        assert_eq!(field.len(), mesh.len());
        let data = Self::owners(width, height, mesh).into_par_iter().map(|c| field[c as usize] as f32).collect();
        Raster { width, height, data }
    }

    /// Resample onto the mesh. Each pixel votes for its nearest cell with
    /// its area; cells no pixel lands in (raster coarser than the mesh) take
    /// a bilinear (continuous) or nearest (categorical) sample instead.
    /// Deterministic: votes are tallied in pixel order.
    pub fn to_mesh(&self, mesh: &Mesh, kind: Kind) -> Vec<f64> {
        let n = mesh.len();
        let owner = Self::owners(self.width, self.height, mesh);
        let row_weight: Vec<f64> = (0..self.height).map(|y| self.lon_lat(0, y).1.cos_d()).collect();
        let fill = |i: usize| {
            let (lon, lat) = crate::mesh::to_lon_lat(mesh.pos[i]);
            match kind {
                Kind::Continuous => self.bilinear(lon, lat),
                Kind::Categorical => self.nearest(lon, lat),
            }
        };
        match kind {
            Kind::Continuous => {
                let mut sum = vec![0.0f64; n];
                let mut wsum = vec![0.0f64; n];
                for (p, &c) in owner.iter().enumerate() {
                    let wt = row_weight[p / self.width];
                    sum[c as usize] += wt * self.data[p] as f64;
                    wsum[c as usize] += wt;
                }
                (0..n).map(|i| if wsum[i] > 0.0 { sum[i] / wsum[i] } else { fill(i) }).collect()
            }
            Kind::Categorical => {
                // (cell, value, weight), sorted so each cell's votes for a
                // value are adjacent; ties go to the smaller value.
                let mut votes: Vec<(u32, u32, f64)> = owner
                    .iter()
                    .enumerate()
                    .map(|(p, &c)| (c, self.data[p].to_bits(), row_weight[p / self.width]))
                    .collect();
                votes.sort_by(|a, b| (a.0, f32::from_bits(a.1)).partial_cmp(&(b.0, f32::from_bits(b.1))).unwrap());
                let mut out: Vec<Option<(f32, f64)>> = vec![None; n];
                let mut k = 0;
                while k < votes.len() {
                    let (c, v) = (votes[k].0, votes[k].1);
                    let mut w = 0.0;
                    while k < votes.len() && votes[k].0 == c && votes[k].1 == v {
                        w += votes[k].2;
                        k += 1;
                    }
                    let slot = &mut out[c as usize];
                    if slot.is_none_or(|(_, bw)| w > bw) {
                        *slot = Some((f32::from_bits(v), w));
                    }
                }
                out.iter().enumerate().map(|(i, o)| o.map_or_else(|| fill(i), |(v, _)| v as f64)).collect()
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn smooth(lon: f64, lat: f64) -> f64 {
        1000.0 * lat.sin_d() + 300.0 * (2.0 * lon).cos_d() * lat.cos_d()
    }

    fn raster_of(w: usize, h: usize, f: impl Fn(f64, f64) -> f64) -> Raster {
        let mut r = Raster { width: w, height: h, data: vec![0.0; w * h] };
        for y in 0..h {
            for x in 0..w {
                let (lon, lat) = r.lon_lat(x, y);
                r.data[y * w + x] = f(lon, lat) as f32;
            }
        }
        r
    }

    #[test]
    fn tiff_round_trip() {
        let r = raster_of(64, 32, smooth);
        let path = std::env::temp_dir().join(format!("planetsim-raster-{}.tif", std::process::id()));
        r.write_tiff(&path).unwrap();
        let back = Raster::read_tiff(&path).unwrap();
        std::fs::remove_file(&path).ok();
        assert_eq!(r, back);
    }

    #[test]
    fn to_mesh_matches_smooth_field() {
        let mesh = Mesh::icosphere(4);
        // Finer than the mesh (area means) and coarser (bilinear fill).
        for (w, h) in [(720, 360), (24, 12)] {
            let r = raster_of(w, h, smooth);
            let f = r.to_mesh(&mesh, Kind::Continuous);
            let worst = (0..mesh.len())
                .map(|i| {
                    let (lon, lat) = crate::mesh::to_lon_lat(mesh.pos[i]);
                    (f[i] - smooth(lon, lat)).abs()
                })
                .fold(0.0, f64::max);
            assert!(worst < 150.0, "{w}×{h}: worst error {worst} m");
        }
    }

    #[test]
    fn categorical_keeps_labels() {
        let mesh = Mesh::icosphere(4);
        let r = raster_of(360, 180, |lon, lat| if lat > 0.3 { 7.0 } else if lon > 0.0 { 2.0 } else { 3.0 });
        let f = r.to_mesh(&mesh, Kind::Categorical);
        assert!(f.iter().all(|&v| v == 7.0 || v == 2.0 || v == 3.0));
        let back = Raster::from_mesh(&mesh, &f, Kind::Categorical, 360, 180);
        let agree = back.data.iter().zip(&r.data).filter(|(a, b)| a == b).count() as f64 / r.data.len() as f64;
        assert!(agree > 0.97, "agreement {agree}");
    }

    #[test]
    fn downsample_means_blocks() {
        let r = Raster::new(4, 2, vec![0.0, 2.0, 4.0, 6.0, 2.0, 4.0, 6.0, 8.0]).unwrap();
        assert_eq!(r.downsample(2).data, vec![2.0, 6.0]);
    }
}
