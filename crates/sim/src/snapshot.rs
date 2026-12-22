//! Snapshots: exact save and load of a whole planet.
//!
//! On the build that wrote it, loading a snapshot and running on gives a
//! bit-identical future to never having saved. Saves from another build load
//! (if the format matches) but needn't replay exactly.
//!
//! File layout:
//! - 8 bytes magic `PLANSNAP`
//! - u32 LE format version (`FORMAT`)
//! - u32 LE header length, then the header (`SnapshotInfo`, postcard):
//!   build, time, seed, level, and the hash of every data file the writing
//!   process had read and its mods in load order (`docs/sim-space.md` §8),
//!   so a load against other data can say so ([`SnapshotInfo::data_differences`])
//! - the world: postcard, deflate-compressed
//!
//! The space saves as its seed, configuration and level (a uniform tree)
//! or leaf keys; its geometry, the climate's coarse view and stencils, the
//! life regions' owners and the coast are rebuilt on load. Crust particles
//! save in their plate frames with each plate's rotation; the crust grid
//! saves as its level, its transfer to the leaves is rebuilt. Everything else,
//! including every RNG and solver warm start, is saved.
//!
//! Bump `FORMAT` whenever saved state changes shape (a field added, removed
//! or retyped in any serialized struct). Older formats are refused, not
//! migrated, until 1.0.

use std::fs::File;
use std::io::{BufReader, BufWriter, Read, Write};
use std::path::Path;

use flate2::Compression;
use flate2::read::DeflateDecoder;
use flate2::write::DeflateEncoder;
use serde::{Deserialize, Serialize};

use crate::world::World;
use sim_core::data::{self, DataHash};

pub const MAGIC: &[u8; 8] = b"PLANSNAP";
pub const FORMAT: u32 = 44;
/// Conventional file extension.
pub const EXTENSION: &str = "psnap";

/// The header: cheap to read without loading the world.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SnapshotInfo {
    pub format: u32,
    /// Git commit of the build that wrote it.
    pub build: String,
    pub time_yr: f64,
    pub seed: u32,
    pub level: u32,
    pub cells: u64,
    /// Living lineages when saved (0: a lifeless planet), for menus.
    pub lineages: u32,
    /// Every data layer the writing process had read, with its hash
    /// (`sim_core::data::data_hashes`).
    pub data: Vec<DataHash>,
    /// The mods that loaded, in load order.
    pub mods: Vec<String>,
}

impl SnapshotInfo {
    /// How the data and mods this process runs on differ from the ones the
    /// snapshot was written with, one line each; empty when they agree as
    /// far as both read. The world still loads: it runs on, but needn't
    /// replay as it would have.
    pub fn data_differences(&self) -> Vec<String> {
        let mut out = Vec::new();
        let mods = data::mod_ids();
        if mods != self.mods {
            let list = |m: &[String]| if m.is_empty() { "none".to_string() } else { m.join(", ") };
            out.push(format!("saved with mods {}, running with {}", list(&self.mods), list(&mods)));
        }
        let files = data::data_differences(&self.data, &data::data_hashes());
        if !files.is_empty() {
            out.push(format!("data files differ from the save's: {}", files.join(", ")));
        }
        out
    }
}

#[derive(Debug)]
pub enum SnapshotError {
    Io(std::io::Error),
    /// No magic number: not a snapshot at all.
    NotASnapshot,
    /// A snapshot from a build with a different format.
    Format { found: u32, expected: u32 },
    Encode(postcard::Error),
    Decode(postcard::Error),
    /// Saved fields that don't fit the declared ones (wrong leaf count).
    Fields(String),
}

impl std::fmt::Display for SnapshotError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SnapshotError::Io(e) => write!(f, "{e}"),
            SnapshotError::NotASnapshot => write!(f, "not a planetsim snapshot"),
            SnapshotError::Format { found, expected } => {
                write!(f, "snapshot format {found}, this build reads format {expected} (saved by a different build)")
            }
            SnapshotError::Encode(e) => write!(f, "encoding snapshot: {e}"),
            SnapshotError::Decode(e) => write!(f, "decoding snapshot: {e}"),
            SnapshotError::Fields(e) => write!(f, "snapshot fields: {e}"),
        }
    }
}

impl std::error::Error for SnapshotError {}

impl From<std::io::Error> for SnapshotError {
    fn from(e: std::io::Error) -> Self {
        SnapshotError::Io(e)
    }
}

fn info(world: &World) -> SnapshotInfo {
    SnapshotInfo {
        format: FORMAT,
        build: env!("PLANETSIM_BUILD").to_string(),
        time_yr: world.time_yr,
        seed: world.seed,
        level: world.level(),
        cells: world.space.len() as u64,
        lineages: world.life.lineages.len() as u32,
        data: data::data_hashes(),
        mods: data::mod_ids(),
    }
}

/// Magic, format and header; leaves `r` at the start of the world.
fn read_header(r: &mut impl Read) -> Result<SnapshotInfo, SnapshotError> {
    let mut magic = [0u8; 8];
    r.read_exact(&mut magic).map_err(|_| SnapshotError::NotASnapshot)?;
    if &magic != MAGIC {
        return Err(SnapshotError::NotASnapshot);
    }
    let mut word = [0u8; 4];
    r.read_exact(&mut word)?;
    let format = u32::from_le_bytes(word);
    if format != FORMAT {
        return Err(SnapshotError::Format { found: format, expected: FORMAT });
    }
    r.read_exact(&mut word)?;
    let mut header = vec![0u8; u32::from_le_bytes(word) as usize];
    r.read_exact(&mut header)?;
    postcard::from_bytes(&header).map_err(SnapshotError::Decode)
}

/// Read a snapshot's header without loading the world.
pub fn peek(path: impl AsRef<Path>) -> Result<SnapshotInfo, SnapshotError> {
    read_header(&mut BufReader::new(File::open(path)?))
}

impl World {
    /// The saved state, uncompressed. Two worlds with equal bytes evolve
    /// identically (on one build).
    pub fn snapshot_bytes(&self) -> Result<Vec<u8>, SnapshotError> {
        postcard::to_stdvec(self).map_err(SnapshotError::Encode)
    }

    /// Write a snapshot. The file appears only once complete (written
    /// beside it, then renamed).
    pub fn save(&self, path: impl AsRef<Path>) -> Result<(), SnapshotError> {
        let path = path.as_ref();
        let tmp = path.with_extension(format!("{EXTENSION}.partial"));
        {
            let mut w = BufWriter::new(File::create(&tmp)?);
            let header = postcard::to_stdvec(&info(self)).map_err(SnapshotError::Encode)?;
            w.write_all(MAGIC)?;
            w.write_all(&FORMAT.to_le_bytes())?;
            w.write_all(&(header.len() as u32).to_le_bytes())?;
            w.write_all(&header)?;
            let mut z = DeflateEncoder::new(w, Compression::fast());
            postcard::to_io(self, &mut z).map_err(SnapshotError::Encode)?;
            z.finish()?.flush()?;
        }
        std::fs::rename(&tmp, path)?;
        Ok(())
    }

    /// Load a snapshot written by `save`.
    pub fn load(path: impl AsRef<Path>) -> Result<World, SnapshotError> {
        let mut r = BufReader::new(File::open(path)?);
        read_header(&mut r)?;
        let mut bytes = Vec::new();
        DeflateDecoder::new(r).read_to_end(&mut bytes)?;
        Self::from_snapshot_bytes(&bytes)
    }

    /// Inverse of `snapshot_bytes`.
    pub fn from_snapshot_bytes(bytes: &[u8]) -> Result<World, SnapshotError> {
        let mut world: World = postcard::from_bytes(bytes).map_err(SnapshotError::Decode)?;
        world.plates.restore_attrs();
        world.restore_fields().map_err(SnapshotError::Fields)?;
        world.restore_materials().map_err(SnapshotError::Fields)?;
        world.climate_grid.restore_geometry(&world.space);
        world.life.restore_geometry(&world.space);
        world.climate_region = crate::world::climate_regions(&world.climate_grid, &world.life);
        world.update_coast();
        Ok(world)
    }
}
