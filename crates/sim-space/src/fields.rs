//! Fields: one declaration each, values per leaf, conserving remap,
//! tendencies, and the mod permission gate (`docs/sim-space.md` §4 and §7;
//! `docs/data-schemas.md` §1.5 and §2.1).
//!
//! Two kinds of declaration share one [`FieldSet`]:
//! - **Rust fields**, declared in Rust beside the module that reads them,
//!   with a typed handle [`Field<U>`] so values read and write as `In<U>`;
//! - **data fields**, declared in `fields.toml` (core's, or a mod's), which
//!   only Luau rules read and write. They get the same remap, snapshot slot
//!   by name, and listing in [`FieldSet::decls`], plus built-in per-tick
//!   processes (decay, diffusion, relaxation) that run in Rust.
//!
//! Every id is namespaced (`core:water`, `example:spores`). Handles are
//! interned in declaration order: Rust fields, then core's data fields in
//! file order, then each mod's in load order (data-schemas decision 5), so
//! core handles never move when a mod is added. Saves use names.
//!
//! Every write a mod makes goes through one gate, [`FieldSet::write_as`],
//! which reads the field's visibility, `writable` and `grant` and the
//! [`WritePolicy`]; nothing else checks permissions.

use std::marker::PhantomData;

use sim_core::data::{CORE, DataError, DataFile, Id, Layer, WritePolicy};
use sim_core::dmath::DetMath;
use sim_core::geom::{dot, sub, tangent_frame};
use sim_core::units::{In, SiInfo, SimUnit};

use crate::space::{Origin, Remap, Space};

/// How a field's values follow refine and coarsen.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    /// A total per leaf (kg, m³): split by area, summed on merge.
    Stock,
    /// Per area or per mass (m of water, °C): interpolated on split
    /// (keeping the area-weighted mean), area-weighted mean on merge.
    Intensive,
}

/// Whether the sim keeps a field or recomputes it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Storage {
    Stored,
    /// Recomputed by its owner; NaN after a remap until then.
    Derived,
}

/// Who may see a field.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Visibility {
    /// Other namespaces can read it.
    Public,
    /// Only its own namespace (and its `grant` list) sees it.
    Private,
}

/// How the viewer shows a field between two keyframes (pace spec §2.3).
/// Every declaration carries one; the default follows from the kind
/// (stocks and intensive fields are `linear`), and a declaration or a
/// `fields.toml` row overrides it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Present {
    /// Lerp between keyframes (planet-frame fields: temperature, ice, cover).
    Linear,
    /// Rides the crust: lerp in the plate frame at positions turned by the
    /// plate's slerped rotation (relief, crust thickness, rock).
    Plate,
    /// Ids and classes: the old value until the change's ease blends it.
    Discrete,
    /// Written in jumps (Luau writes outside tendencies): a minimum-jerk
    /// path over four keyframes.
    Smooth,
    /// One component of a vector: lerped per component.
    Vector,
}

impl Present {
    /// The id the pace spec and `fields.toml` use.
    pub fn name(self) -> &'static str {
        match self {
            Present::Linear => "linear",
            Present::Plate => "plate",
            Present::Discrete => "discrete",
            Present::Smooth => "smooth",
            Present::Vector => "vector",
        }
    }
}

/// Where a declaration came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Declared {
    Rust,
    Data,
}

/// A built-in per-tick process for data fields, run in Rust.
#[derive(Clone, Debug, PartialEq, serde::Deserialize)]
#[serde(rename_all = "lowercase", deny_unknown_fields)]
pub enum Builtin {
    /// Exponential decay with a half-life.
    Decay { half_life_yr: f64 },
    /// Diffusion that spreads about `length_m` in `time_yr`
    /// (diffusivity `length² / time`).
    Diffuse { length_m: f64, time_yr: f64 },
    /// Relaxation toward `to` with time constant `time_yr`.
    Relax { to: f64, time_yr: f64 },
}

/// One field's declaration.
#[derive(Clone, Debug, PartialEq)]
pub struct FieldDecl {
    /// Namespaced id: snapshots, render fields, the companion and Luau
    /// name the field by it.
    pub id: Id,
    pub label: String,
    pub doc: String,
    pub kind: Kind,
    pub storage: Storage,
    /// In snapshots.
    pub saved: bool,
    /// The unit as written (`U::SYMBOL` for Rust fields).
    pub unit: String,
    /// Dimension and SI factor, for display and edge conversion.
    pub si: Option<SiInfo>,
    /// Starting value on every leaf.
    pub default: f64,
    pub min: Option<f64>,
    pub max: Option<f64>,
    pub visibility: Visibility,
    /// Other namespaces may write it (public fields), if the policy allows.
    pub writable: bool,
    /// Mod ids that may see it (and write it, see [`FieldSet::can_write`]).
    pub grant: Vec<String>,
    /// Built-in processes, in order (data fields).
    pub process: Vec<Builtin>,
    /// The palette ramp of its map layer, if any (data fields).
    pub ramp: Option<String>,
    pub declared: Declared,
    /// How the viewer shows it between keyframes.
    pub present: Present,
}

impl FieldDecl {
    fn rust<U: SimUnit>(id: &str, kind: Kind) -> FieldDecl {
        FieldDecl {
            id: Id::parse(id, CORE).unwrap_or_else(|e| panic!("field id {e}")),
            label: String::new(),
            doc: String::new(),
            kind,
            storage: Storage::Stored,
            saved: true,
            unit: U::SYMBOL.to_string(),
            si: U::si(),
            default: 0.0,
            min: None,
            max: None,
            visibility: Visibility::Public,
            writable: false,
            grant: Vec::new(),
            process: Vec::new(),
            ramp: None,
            declared: Declared::Rust,
            present: Present::Linear,
        }
    }

    /// A Rust stock field (bare ids are `core:`).
    pub fn stock<U: SimUnit>(id: &str) -> FieldDecl {
        FieldDecl::rust::<U>(id, Kind::Stock)
    }

    /// A Rust intensive field (bare ids are `core:`).
    pub fn intensive<U: SimUnit>(id: &str) -> FieldDecl {
        FieldDecl::rust::<U>(id, Kind::Intensive)
    }

    /// Recomputed by its owner, not saved.
    pub fn derived(mut self) -> FieldDecl {
        self.storage = Storage::Derived;
        self.saved = false;
        self
    }

    pub fn unsaved(mut self) -> FieldDecl {
        self.saved = false;
        self
    }

    pub fn with_default(mut self, v: f64) -> FieldDecl {
        self.default = v;
        self
    }

    /// What the UI shows: a short label and the definition.
    pub fn about(mut self, label: &str, doc: &str) -> FieldDecl {
        self.label = label.to_string();
        self.doc = doc.to_string();
        self
    }

    /// Override the presentation kind.
    pub fn present(mut self, p: Present) -> FieldDecl {
        self.present = p;
        self
    }
}

/// An untyped field handle (data fields, and the gate).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct FieldId(pub u16);

/// A typed handle: values read and write as `In<U>`.
pub struct Field<U> {
    id: u16,
    unit: PhantomData<U>,
}

impl<U> Clone for Field<U> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<U> Copy for Field<U> {}
impl<U> std::fmt::Debug for Field<U> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Field({})", self.id)
    }
}

impl<U> Field<U> {
    pub fn id(self) -> FieldId {
        FieldId(self.id)
    }
}

/// How a mod writes (data-schemas decision 20: `set` only on data fields;
/// Rust fields take `add`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WriteOp {
    Set,
    Add,
}

/// One logged write through the gate.
#[derive(Clone, Debug, PartialEq)]
pub struct WriteRecord {
    pub tick: u64,
    /// The writing namespace.
    pub ns: String,
    pub field: String,
    pub op: WriteOp,
    pub leaves: u32,
    /// Whether it crossed namespaces.
    pub cross: bool,
}

/// Why the gate refused a write.
#[derive(Clone, Debug, PartialEq)]
pub enum AccessError {
    /// The field is private to another namespace (reported as unknown).
    Unknown(String),
    /// Visible, but not writable by this namespace under this policy.
    NotWritable { field: String, ns: String },
    /// `set` on a Rust field.
    SetOnRustField(String),
}

/// All fields of a world: declarations, values parallel to the leaves,
/// tendencies, and the write log.
///
/// Serde (G12): a snapshot holds the `saved` fields' values and
/// tendencies by id, never the declarations; the loader declares the
/// fields again (Rust registry, then `fields.toml` layers) and calls
/// [`FieldSet::adopt_saved`]. The write log is not saved.
#[derive(Clone, Debug, Default)]
pub struct FieldSet {
    decls: Vec<FieldDecl>,
    values: Vec<Vec<f64>>,
    tend: Vec<Option<Vec<f64>>>,
    len: usize,
    log: Vec<WriteRecord>,
    /// Saved fields not (yet) declared: a set fresh from a snapshot, or ids
    /// of mods that aren't loaded, kept so a save round-trips them.
    orphans: Vec<SavedField>,
    /// Spread writes still landing (`spread_as`), saved.
    spreads: Vec<Spread>,
}

/// One leaf's share of a spread write.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
struct Spread {
    field: String,
    leaf: u32,
    rate: f64,
    left: u32,
}

/// One field in a snapshot.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
struct SavedField {
    id: String,
    values: Vec<f64>,
    tendency: Option<Vec<f64>>,
}

#[derive(serde::Serialize, serde::Deserialize)]
struct SavedFields {
    leaves: usize,
    fields: Vec<SavedField>,
    spreads: Vec<Spread>,
}

impl serde::Serialize for FieldSet {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let mut fields: Vec<SavedField> = self
            .decls
            .iter()
            .enumerate()
            .filter(|(_, d)| d.saved && d.storage == Storage::Stored)
            .map(|(k, d)| SavedField { id: d.id.to_string(), values: self.values[k].clone(), tendency: self.tend[k].clone() })
            .collect();
        fields.extend(self.orphans.iter().cloned());
        SavedFields { leaves: self.len, fields, spreads: self.spreads.clone() }.serialize(s)
    }
}

impl<'de> serde::Deserialize<'de> for FieldSet {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let saved = SavedFields::deserialize(d)?;
        Ok(FieldSet { len: saved.leaves, orphans: saved.fields, spreads: saved.spreads, ..Default::default() })
    }
}

impl FieldSet {
    /// An empty set for `leaves` leaves.
    pub fn new(leaves: usize) -> FieldSet {
        FieldSet { len: leaves, ..Default::default() }
    }

    pub fn leaves(&self) -> usize {
        self.len
    }

    fn push(&mut self, d: FieldDecl) -> u16 {
        assert!(self.find(&d.id.to_string()).is_none(), "field {} declared twice", d.id);
        assert!(self.decls.len() < u16::MAX as usize);
        self.values.push(vec![d.default; self.len]);
        self.tend.push(None);
        self.decls.push(d);
        (self.decls.len() - 1) as u16
    }

    /// Declare a Rust field. Panics on a duplicate id or a unit mismatch.
    pub fn declare<U: SimUnit>(&mut self, d: FieldDecl) -> Field<U> {
        assert_eq!(d.unit, U::SYMBOL, "field {}: declared unit differs from its handle's", d.id);
        Field { id: self.push(d), unit: PhantomData }
    }

    /// The field named `name` (`ns:name`, or bare for `core`).
    pub fn find(&self, name: &str) -> Option<FieldId> {
        let id = Id::parse(name, CORE).ok()?;
        self.decls.iter().position(|d| d.id == id).map(|i| FieldId(i as u16))
    }

    /// Every declaration, in handle order: the one list UI, snapshots and
    /// Luau views derive from.
    pub fn decls(&self) -> impl Iterator<Item = (FieldId, &FieldDecl)> {
        self.decls.iter().enumerate().map(|(i, d)| (FieldId(i as u16), d))
    }

    pub fn decl(&self, f: FieldId) -> &FieldDecl {
        &self.decls[f.0 as usize]
    }

    pub fn get<U>(&self, f: Field<U>, leaf: usize) -> In<U> {
        In::new(self.values[f.id as usize][leaf])
    }

    pub fn set<U>(&mut self, f: Field<U>, leaf: usize, v: In<U>) {
        self.values[f.id as usize][leaf] = v.get();
    }

    /// Bare values, for hot loops.
    pub fn values<U>(&self, f: Field<U>) -> &[f64] {
        &self.values[f.id as usize]
    }

    pub fn values_mut<U>(&mut self, f: Field<U>) -> &mut [f64] {
        &mut self.values[f.id as usize]
    }

    /// Two fields' values at once, both writable. Panics if `a == b`.
    pub fn values_mut2<A, B>(&mut self, a: Field<A>, b: Field<B>) -> (&mut [f64], &mut [f64]) {
        let [x, y] = self.values.get_disjoint_mut([a.id as usize, b.id as usize]).expect("two distinct fields");
        (x, y)
    }

    /// Three fields' values at once, all writable. Panics on a repeat.
    pub fn values_mut3<A, B, C>(&mut self, a: Field<A>, b: Field<B>, c: Field<C>) -> (&mut [f64], &mut [f64], &mut [f64]) {
        let [x, y, z] =
            self.values.get_disjoint_mut([a.id as usize, b.id as usize, c.id as usize]).expect("three distinct fields");
        (x, y, z)
    }

    /// One field writable and the rest readable: `f(values_mut, set)`
    /// where reading `f`'s own values from the set panics.
    pub fn with_mut<U, R>(&mut self, f: Field<U>, body: impl FnOnce(&mut [f64], &FieldSet) -> R) -> R {
        let mut v = std::mem::take(&mut self.values[f.id as usize]);
        let r = body(&mut v, self);
        self.values[f.id as usize] = v;
        r
    }

    /// Bare values of any field.
    pub fn raw(&self, f: FieldId) -> &[f64] {
        &self.values[f.0 as usize]
    }

    pub fn raw_mut(&mut self, f: FieldId) -> &mut [f64] {
        &mut self.values[f.0 as usize]
    }

    /// Σ v (stock) or Σ v·area (intensive), in leaf order.
    pub fn total_raw(&self, f: FieldId, space: &Space) -> f64 {
        let v = &self.values[f.0 as usize];
        match self.decls[f.0 as usize].kind {
            Kind::Stock => v.iter().sum(),
            Kind::Intensive => v.iter().zip(space.areas()).map(|(v, a)| v * a).sum(),
        }
    }

    pub fn total<U>(&self, f: Field<U>, space: &Space) -> f64 {
        self.total_raw(f.id(), space)
    }

    // ---------------------------------------------------------- tendencies

    /// The field's rate per base tick, created (zero) on first use.
    pub fn tendency_mut<U>(&mut self, f: Field<U>) -> &mut [f64] {
        self.tendency_raw_mut(f.id())
    }

    pub fn tendency_raw_mut(&mut self, f: FieldId) -> &mut [f64] {
        let len = self.len;
        self.tend[f.0 as usize].get_or_insert_with(|| vec![0.0; len])
    }

    pub fn tendency(&self, f: FieldId) -> Option<&[f64]> {
        self.tend[f.0 as usize].as_deref()
    }

    /// `v += rate · dt` for every field with a tendency, in order.
    pub fn apply_tendencies(&mut self, dt: f64) {
        for (k, t) in self.tend.iter().enumerate() {
            if let Some(t) = t {
                for (v, r) in self.values[k].iter_mut().zip(t) {
                    *v += r * dt;
                }
            }
        }
    }

    // --------------------------------------------------------------- remap

    /// Follow a refine or coarsen: stocks split by area and sum, intensive
    /// fields split by a limited linear reconstruction and merge by area,
    /// derived fields become NaN. Tendencies and pending spread writes follow
    /// as rates (no reconstruction). `space` is the new space.
    pub fn remap(&mut self, r: &Remap, space: &Space) {
        use rayon::prelude::*;
        assert_eq!(r.origin.len(), space.len());
        let old_values = std::mem::take(&mut self.values);
        let old_tend = std::mem::take(&mut self.tend);
        let decls = &self.decls;
        let (new_values, new_tend): (Vec<Vec<f64>>, Vec<Option<Vec<f64>>>) = old_values
            .into_par_iter()
            .zip(old_tend.into_par_iter())
            .enumerate()
            .map(|(k, (old, tend))| {
                let kind = decls[k].kind;
                let vals = match (decls[k].storage, kind) {
                    (Storage::Derived, _) => vec![f64::NAN; space.len()],
                    (_, Kind::Stock) => remap_stock(&old, r, space),
                    (_, Kind::Intensive) => remap_intensive(&old, r, space),
                };
                let t = tend.map(|t| match kind {
                    Kind::Stock => remap_stock(&t, r, space),
                    Kind::Intensive => remap_mean(&t, r, space),
                });
                (vals, t)
            })
            .unzip();
        self.values = new_values;
        self.tend = new_tend;
        if !self.spreads.is_empty() {
            // Map each old leaf index to its new index (and how it changed).
            enum OldDest {
                Same(u32),
                Split(u32),
                Merged(u32, f64),
            }
            let mut dest: Vec<OldDest> = Vec::with_capacity(r.old_keys.len());
            dest.resize_with(r.old_keys.len(), || OldDest::Same(0));
            for_each_origin(r, |n, o| match o {
                Origin::Same { old } => dest[old as usize] = OldDest::Same(n as u32),
                Origin::Child { parent, .. } => dest[parent as usize] = OldDest::Split(n as u32),
                Origin::Merged { first } => {
                    let f = first as usize;
                    let total_a: f64 = (f..f + 4).map(|i| r.old_area(i)).sum();
                    for (i, slot) in dest.iter_mut().enumerate().skip(f).take(4) {
                        *slot = OldDest::Merged(n as u32, r.old_area(i) / total_a);
                    }
                }
            });
            let old_spreads = std::mem::take(&mut self.spreads);
            let mut new_spreads = Vec::with_capacity(old_spreads.len());
            for sp in old_spreads {
                let kind = self.find(&sp.field).map_or(Kind::Intensive, |f| self.decls[f.0 as usize].kind);
                match dest[sp.leaf as usize] {
                    OldDest::Same(new_leaf) => new_spreads.push(Spread { leaf: new_leaf, ..sp }),
                    OldDest::Split(first_child) => {
                        let n = first_child as usize;
                        match kind {
                            Kind::Stock => {
                                let total: f64 = (n..n + 4).map(|c| space.area(c)).sum();
                                let mut given = 0.0;
                                for c in n..n + 3 {
                                    let part = sp.rate * space.area(c) / total;
                                    given += part;
                                    new_spreads.push(Spread { field: sp.field.clone(), leaf: c as u32, rate: part, left: sp.left });
                                }
                                new_spreads.push(Spread { field: sp.field, leaf: (n + 3) as u32, rate: sp.rate - given, left: sp.left });
                            }
                            Kind::Intensive => {
                                for c in n..n + 4 {
                                    new_spreads.push(Spread { field: sp.field.clone(), leaf: c as u32, rate: sp.rate, left: sp.left });
                                }
                            }
                        }
                    }
                    OldDest::Merged(parent, weight) => {
                        let rate = match kind {
                            Kind::Stock => sp.rate,
                            Kind::Intensive => sp.rate * weight,
                        };
                        new_spreads.push(Spread { leaf: parent, rate, ..sp });
                    }
                }
            }
            self.spreads = new_spreads;
        }
        self.len = space.len();
    }

    // ------------------------------------------------------- data fields

    /// Declare the data fields and apply the Rust-field flags of every
    /// layer of `fields.toml`, in layer order (core first, then mods in
    /// load order; rows in file order). Rust fields must be declared first.
    pub fn load_data(&mut self, file: &str, layers: &[Layer]) -> Result<(), DataError> {
        for layer in layers {
            let ns = layer.namespace().to_string();
            let err = |m: String| DataError::new(file, layer.source.clone(), m);
            let f: FieldsFile = layer.parse(file)?;
            if f.format != 1 {
                return Err(err(format!("format {} is not 1", f.format)));
            }
            for row in f.field {
                let d = row.into_decl(&ns).map_err(&err)?;
                if self.find(&d.id.to_string()).is_some() {
                    return Err(err(format!("field {} is declared twice", d.id)));
                }
                self.push(d);
            }
            for row in f.rust_field {
                let id = Id::parse(&row.id, &ns).map_err(&err)?;
                if id.ns != ns {
                    return Err(err(format!("{id}: only its own namespace flags a Rust field")));
                }
                let Some(k) = self.find(&id.to_string()) else {
                    return Err(err(format!("rust_field {id}: no Rust declaration has this id (needs Rust)")));
                };
                let d = &mut self.decls[k.0 as usize];
                if d.declared != Declared::Rust {
                    return Err(err(format!("rust_field {id} is a data field")));
                }
                if let Some(v) = row.visibility {
                    d.visibility = v;
                }
                d.writable = row.writable.unwrap_or(d.writable);
                d.grant = row.grant;
                if let Some(p) = row.present {
                    d.present = p;
                }
            }
        }
        Ok(())
    }

    /// Run the built-in processes of every data field for `dt_yr` years on
    /// a planet of radius `radius_m`, then clamp to `min`/`max`.
    pub fn apply_builtins(&mut self, space: &Space, dt_yr: f64, radius_m: f64) {
        for k in 0..self.decls.len() {
            let procs = self.decls[k].process.clone();
            let kind = self.decls[k].kind;
            for p in &procs {
                let v = &mut self.values[k];
                match *p {
                    Builtin::Decay { half_life_yr } => {
                        let f = (-dt_yr / half_life_yr).exp2_d();
                        v.iter_mut().for_each(|x| *x *= f);
                    }
                    Builtin::Relax { to, time_yr } => {
                        let f = (-dt_yr / time_yr).exp_d();
                        v.iter_mut().for_each(|x| *x = to + (*x - to) * f);
                    }
                    Builtin::Diffuse { length_m, time_yr } => {
                        let d = length_m * length_m / time_yr / (radius_m * radius_m);
                        diffuse(v, kind, space, d * dt_yr);
                    }
                }
            }
            let (lo, hi) = (self.decls[k].min, self.decls[k].max);
            if lo.is_some() || hi.is_some() {
                for x in self.values[k].iter_mut() {
                    *x = x.max(lo.unwrap_or(f64::MIN)).min(hi.unwrap_or(f64::MAX));
                }
            }
        }
    }

    // ------------------------------------------------------- permissions

    /// Whether namespace `ns` can see field `f`.
    pub fn can_read(&self, ns: &str, f: FieldId) -> bool {
        let d = &self.decls[f.0 as usize];
        d.id.ns == ns || d.visibility == Visibility::Public || d.grant.iter().any(|g| g == ns)
    }

    /// Whether namespace `ns` may write field `f` under `policy`
    /// (data-schemas §1.5). A namespace always writes its own fields; no
    /// policy opens a private field beyond its `grant`.
    pub fn can_write(&self, ns: &str, f: FieldId, policy: WritePolicy) -> bool {
        let d = &self.decls[f.0 as usize];
        if d.id.ns == ns {
            return true;
        }
        let granted = d.grant.iter().any(|g| g == ns);
        match (policy, d.visibility) {
            (WritePolicy::Own, _) => false,
            (_, Visibility::Private) => granted && d.writable,
            (WritePolicy::Declared, Visibility::Public) => d.writable || granted,
            (WritePolicy::Open, Visibility::Public) => true,
        }
    }

    /// The gate: every write a mod makes. Checks the permission, applies
    /// `writes` (leaf, value) with `op`, clamps, and logs it.
    pub fn write_as(&mut self, ns: &str, name: &str, op: WriteOp, writes: &[(u32, f64)], tick: u64, policy: WritePolicy) -> Result<(), AccessError> {
        let f = self.find_for(ns, name).ok_or_else(|| AccessError::Unknown(name.to_string()))?;
        if !self.can_write(ns, f, policy) {
            return Err(AccessError::NotWritable { field: self.decls[f.0 as usize].id.to_string(), ns: ns.to_string() });
        }
        let d = &self.decls[f.0 as usize];
        if op == WriteOp::Set && d.declared == Declared::Rust {
            return Err(AccessError::SetOnRustField(d.id.to_string()));
        }
        let (lo, hi) = (d.min.unwrap_or(f64::MIN), d.max.unwrap_or(f64::MAX));
        let record = WriteRecord { tick, ns: ns.to_string(), field: d.id.to_string(), op, leaves: writes.len() as u32, cross: d.id.ns != ns };
        let v = &mut self.values[f.0 as usize];
        for &(leaf, x) in writes {
            let slot = &mut v[leaf as usize];
            *slot = match op {
                WriteOp::Set => x,
                WriteOp::Add => *slot + x,
            }
            .max(lo)
            .min(hi);
        }
        self.log.push(record);
        Ok(())
    }

    /// A periodic hook's write, spread in equal parts over `ticks` base
    /// ticks instead of landing at once (pace spec §8 request 5;
    /// data-schemas §4.1): through the same gate as [`FieldSet::write_as`],
    /// always an `add` (the hook's change over its cadence), clamped as
    /// it lands. [`FieldSet::apply_spreads`] lands one part per tick.
    pub fn spread_as(&mut self, ns: &str, name: &str, writes: &[(u32, f64)], ticks: u32, tick: u64, policy: WritePolicy) -> Result<(), AccessError> {
        let f = self.find_for(ns, name).ok_or_else(|| AccessError::Unknown(name.to_string()))?;
        if !self.can_write(ns, f, policy) {
            return Err(AccessError::NotWritable { field: self.decls[f.0 as usize].id.to_string(), ns: ns.to_string() });
        }
        let d = &self.decls[f.0 as usize];
        let ticks = ticks.max(1);
        self.log.push(WriteRecord { tick, ns: ns.to_string(), field: d.id.to_string(), op: WriteOp::Add, leaves: writes.len() as u32, cross: d.id.ns != ns });
        for &(leaf, x) in writes {
            self.spreads.push(Spread { field: d.id.to_string(), leaf, rate: x / ticks as f64, left: ticks });
        }
        Ok(())
    }

    /// Land one part of every spread write (in the order they were made),
    /// clamped to the field's `min`/`max`; finished ones drop out.
    pub fn apply_spreads(&mut self) {
        if self.spreads.is_empty() {
            return;
        }
        let mut spreads = std::mem::take(&mut self.spreads);
        for sp in &mut spreads {
            let Some(f) = self.find(&sp.field) else {
                sp.left = 0;
                continue;
            };
            let d = &self.decls[f.0 as usize];
            let (lo, hi) = (d.min.unwrap_or(f64::MIN), d.max.unwrap_or(f64::MAX));
            let v = &mut self.values[f.0 as usize][sp.leaf as usize];
            *v = (*v + sp.rate).max(lo).min(hi);
            sp.left -= 1;
        }
        spreads.retain(|sp| sp.left > 0);
        self.spreads = spreads;
    }

    /// Spread writes still landing.
    pub fn pending_spreads(&self) -> usize {
        self.spreads.len()
    }

    /// The field `name` as namespace `ns` sees it: bare names resolve to
    /// `ns`; a field `ns` can't see is `None`, as if it didn't exist.
    pub fn find_for(&self, ns: &str, name: &str) -> Option<FieldId> {
        let id = Id::parse(name, ns).ok()?;
        let f = self.decls.iter().position(|d| d.id == id).map(|i| FieldId(i as u16))?;
        self.can_read(ns, f).then_some(f)
    }

    /// Every write through the gate, in order.
    pub fn write_log(&self) -> &[WriteRecord] {
        &self.log
    }

    // --------------------------------------------------------------- saves

    /// Take the saved values of `from` (a set read from a snapshot, which
    /// holds values by id but no declarations) into this freshly declared
    /// set, by id. Saved ids this set lacks (a mod that isn't loaded) are
    /// kept as named blobs and listed in the result; declared fields the
    /// save lacks keep their defaults. Tendencies come back with values.
    pub fn adopt_saved(&mut self, from: FieldSet) -> Result<Vec<String>, String> {
        let mut missing = Vec::new();
        self.spreads = from.spreads;
        for f in from.orphans {
            let Some(k) = self.find(&f.id) else {
                missing.push(f.id.clone());
                self.orphans.push(f);
                continue;
            };
            let k = k.0 as usize;
            if f.values.len() != self.len {
                return Err(format!("field {}: {} saved values for {} leaves", f.id, f.values.len(), self.len));
            }
            self.values[k] = f.values;
            self.tend[k] = f.tendency;
        }
        Ok(missing)
    }

    /// A stable hash of ids and value bits, in handle and leaf order.
    pub fn hash(&self) -> u64 {
        let mut h = 0xcbf2_9ce4_8422_2325u64;
        let mut eat = |b: &[u8]| {
            for &x in b {
                h ^= x as u64;
                h = h.wrapping_mul(0x0100_0000_01b3);
            }
        };
        for (d, v) in self.decls.iter().zip(&self.values) {
            eat(d.id.to_string().as_bytes());
            v.iter().for_each(|x| eat(&x.to_bits().to_le_bytes()));
        }
        h
    }
}

/// Conservative implicit (Backward Euler) diffusion across leaf faces,
/// `k = D·dt` in steradians. Solves `(A + k L) c = A c_0` with deterministic
/// Jacobi-preconditioned conjugate gradient, so it is unconditionally stable
/// on adaptive trees with fine leaves (0d plan §3.2) and conserves `Σ v`
/// (stock) or `Σ v·area` (intensive) to machine precision.
fn diffuse(v: &mut [f64], kind: Kind, space: &Space, k: f64) {
    let n = space.len();
    if n == 0 || k <= 0.0 {
        return;
    }
    let mut x: Vec<f64> = (0..n)
        .map(|i| match kind {
            Kind::Stock => v[i] / space.area(i),
            Kind::Intensive => v[i],
        })
        .collect();
    let b: Vec<f64> = (0..n)
        .map(|i| match kind {
            Kind::Stock => v[i],
            Kind::Intensive => v[i] * space.area(i),
        })
        .collect();
    let total_before: f64 = b.iter().sum();

    // Diagonal of M = A + k L: diag[i] = area_i + k · Σ (len / dist).
    let diag: Vec<f64> = (0..n)
        .map(|i| {
            let s: f64 = space.neighbours(i).iter().map(|nb| nb.length / nb.dist).sum();
            space.area(i) + k * s
        })
        .collect();

    // Matrix-vector product y = (A + k L) p.
    let apply = |p: &[f64], y: &mut [f64]| {
        for i in 0..n {
            let pi = p[i];
            let mut lap = 0.0;
            for nb in space.neighbours(i) {
                lap += (nb.length / nb.dist) * (pi - p[nb.leaf as usize]);
            }
            y[i] = space.area(i) * pi + k * lap;
        }
    };

    let mut ap = vec![0.0; n];
    apply(&x, &mut ap);
    let mut r: Vec<f64> = (0..n).map(|i| b[i] - ap[i]).collect();
    let b_inf = b.iter().map(|&val| val.abs()).fold(0.0, f64::max);
    let tol = 1e-12 * b_inf.max(1e-30);

    let mut z: Vec<f64> = (0..n).map(|i| r[i] / diag[i]).collect();
    let mut p = z.clone();
    let mut rz: f64 = r.iter().zip(&z).map(|(&ri, &zi)| ri * zi).sum();
    let rz_tol = 1e-24 * rz.max(1e-300);

    let max_iters = n.clamp(64, 512);
    for _ in 0..max_iters {
        let r_inf = r.iter().map(|&val| val.abs()).fold(0.0, f64::max);
        if r_inf <= tol || rz <= rz_tol {
            break;
        }
        apply(&p, &mut ap);
        let pap: f64 = p.iter().zip(&ap).map(|(&pi, &api)| pi * api).sum();
        if pap <= 0.0 {
            break;
        }
        let alpha = rz / pap;
        for i in 0..n {
            x[i] += alpha * p[i];
            r[i] -= alpha * ap[i];
        }
        let mut rz_new = 0.0;
        for i in 0..n {
            z[i] = r[i] / diag[i];
            rz_new += r[i] * z[i];
        }
        let beta = rz_new / rz;
        for i in 0..n {
            p[i] = z[i] + beta * p[i];
        }
        rz = rz_new;
    }

    // Remove any tiny CG stopping residual uniformly so conservation is exact.
    let total_after: f64 = (0..n).map(|i| x[i] * space.area(i)).sum();
    let total_area: f64 = space.areas().iter().sum();
    let corr = (total_before - total_after) / total_area;
    for i in 0..n {
        let ci = x[i] + corr;
        v[i] = match kind {
            Kind::Stock => ci * space.area(i),
            Kind::Intensive => ci,
        };
    }
}

/// Groups of new leaves: `(first new index, origin of the first)`.
fn for_each_origin(r: &Remap, mut f: impl FnMut(usize, Origin)) {
    let mut n = 0;
    while n < r.origin.len() {
        let o = r.origin[n];
        f(n, o);
        n += if matches!(o, Origin::Child { .. }) { 4 } else { 1 };
    }
}

pub fn remap_stock(old: &[f64], r: &Remap, space: &Space) -> Vec<f64> {
    let mut out = vec![0.0; space.len()];
    for_each_origin(r, |n, o| match o {
        Origin::Same { old: i } => out[n] = old[i as usize],
        Origin::Merged { first } => {
            let f = first as usize;
            out[n] = ((old[f] + old[f + 1]) + old[f + 2]) + old[f + 3];
        }
        Origin::Child { parent, .. } => {
            let v = old[parent as usize];
            let total: f64 = (n..n + 4).map(|c| space.area(c)).sum();
            let mut given = 0.0;
            for (c, slot) in out.iter_mut().enumerate().skip(n).take(3) {
                *slot = v * space.area(c) / total;
                given += *slot;
            }
            out[n + 3] = v - given;
        }
    });
    out
}

pub fn remap_mean(old: &[f64], r: &Remap, _space: &Space) -> Vec<f64> {
    use rayon::prelude::*;
    r.origin
        .par_iter()
        .map(|&o| match o {
            Origin::Same { old: i } => old[i as usize],
            Origin::Merged { first } => area_mean(old, r, first as usize),
            Origin::Child { parent, .. } => old[parent as usize],
        })
        .collect()
}

fn area_mean(old: &[f64], r: &Remap, first: usize) -> f64 {
    // Equal values merge to themselves exactly (a constant stays constant).
    if old[first + 1..first + 4].iter().all(|&v| v == old[first]) {
        return old[first];
    }
    let (mut num, mut den) = (0.0, 0.0);
    for (i, v) in old.iter().enumerate().skip(first).take(4) {
        num += v * r.old_area(i);
        den += r.old_area(i);
    }
    num / den
}

pub fn remap_intensive(old: &[f64], r: &Remap, space: &Space) -> Vec<f64> {
    use rayon::prelude::*;
    r.origin
        .par_iter()
        .enumerate()
        .map(|(n, &o)| match o {
            Origin::Same { old: i } => old[i as usize],
            Origin::Merged { first } => area_mean(old, r, first as usize),
            Origin::Child { parent, q } => {
                let p = parent as usize;
                let base = n - q as usize;
                split_intensive(old, r, p, space, base)[q as usize]
            }
        })
        .collect()
}

/// A limited linear reconstruction of old leaf `p`'s value onto its four
/// children (new leaves `n..n + 4`), keeping the area-weighted mean.
fn split_intensive(old: &[f64], r: &Remap, p: usize, space: &Space, n: usize) -> [f64; 4] {
    let vp = old[p];
    if !vp.is_finite() {
        return [vp; 4];
    }
    let sp = r.old_sample(p);
    let (e, north) = tangent_frame(sp);
    let proj = |q| {
        let d = sub(q, sp);
        (dot(d, e), dot(d, north))
    };
    // Least-squares gradient over the old neighbours.
    let (mut sxx, mut sxy, mut syy, mut sxv, mut syv) = (0.0, 0.0, 0.0, 0.0, 0.0);
    let (mut lo, mut hi) = (vp, vp);
    for nb in r.old_neighbours(p) {
        let j = nb.leaf as usize;
        let vj = old[j];
        if !vj.is_finite() {
            continue;
        }
        let (x, y) = proj(r.old_sample(j));
        let dv = vj - vp;
        sxx += x * x;
        sxy += x * y;
        syy += y * y;
        sxv += x * dv;
        syv += y * dv;
        lo = lo.min(vj);
        hi = hi.max(vj);
    }
    let det = sxx * syy - sxy * sxy;
    if det.abs() <= 1e-12 * (sxx * syy).max(1e-300) || hi == lo {
        return [vp; 4];
    }
    let gx = (syy * sxv - sxy * syv) / det;
    let gy = (sxx * syv - sxy * sxv) / det;
    // Children's offsets from their area-weighted centroid.
    let a: [f64; 4] = std::array::from_fn(|c| space.area(n + c));
    let at: f64 = a.iter().sum();
    let pts: [(f64, f64); 4] = std::array::from_fn(|c| proj(space.sample_pos(n + c)));
    let cx = (0..4).map(|c| a[c] * pts[c].0).sum::<f64>() / at;
    let cy = (0..4).map(|c| a[c] * pts[c].1).sum::<f64>() / at;
    let delta: [f64; 4] = std::array::from_fn(|c| gx * (pts[c].0 - cx) + gy * (pts[c].1 - cy));
    // Barth–Jespersen: no child leaves [lo, hi].
    let mut phi: f64 = 1.0;
    for &d in &delta {
        if d > 0.0 {
            phi = phi.min((hi - vp) / d);
        } else if d < 0.0 {
            phi = phi.min((lo - vp) / d);
        }
    }
    let phi = phi.clamp(0.0, 1.0);
    if phi == 0.0 {
        return [vp; 4];
    }
    let mut kids: [f64; 4] = std::array::from_fn(|c| vp + phi * delta[c]);
    // Rounding residue to the last child, so Σ a v = vp Σ a.
    let given: f64 = (0..3).map(|c| a[c] * kids[c]).sum();
    kids[3] = (vp * at - given) / a[3];
    kids
}

// ------------------------------------------------------------ fields.toml

/// The core `fields.toml` (in `crates/sim/data`, because the fields it
/// declares are the sim's).
pub fn fields_file() -> DataFile {
    sim_core::data_file!("../sim/data", "fields.toml")
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct FieldsFile {
    format: u32,
    #[serde(default)]
    field: Vec<DataFieldRow>,
    #[serde(default)]
    rust_field: Vec<RustFieldRow>,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct LayerRow {
    ramp: String,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct DataFieldRow {
    id: String,
    #[serde(default)]
    label: String,
    #[serde(default)]
    doc: String,
    unit: String,
    kind: Kind,
    default: f64,
    min: Option<f64>,
    max: Option<f64>,
    #[serde(default = "yes")]
    saved: bool,
    #[serde(default)]
    process: Vec<Builtin>,
    visibility: Option<Visibility>,
    #[serde(default)]
    writable: bool,
    #[serde(default)]
    grant: Vec<String>,
    layer: Option<LayerRow>,
    present: Option<Present>,
}

fn yes() -> bool {
    true
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct RustFieldRow {
    id: String,
    visibility: Option<Visibility>,
    writable: Option<bool>,
    #[serde(default)]
    grant: Vec<String>,
    present: Option<Present>,
}

impl DataFieldRow {
    fn into_decl(self, ns: &str) -> Result<FieldDecl, String> {
        let id = Id::define(&self.id, ns)?;
        let si = if self.unit.trim() == "1" {
            None
        } else {
            let u = sim_core::units::edge::parse_unit(&self.unit).map_err(|e| format!("field {id}: unit '{}': {e:?}", self.unit))?;
            Some(sim_core::units::edge::si_info(&u).map_err(|e| format!("field {id}: unit '{}': {e}", self.unit))?)
        };
        let visibility = self.visibility.unwrap_or(if ns == CORE { Visibility::Public } else { Visibility::Private });
        if self.writable && visibility == Visibility::Private && self.grant.is_empty() {
            return Err(format!("field {id}: writable has no effect on a private field without grant"));
        }
        if let (Some(lo), Some(hi)) = (self.min, self.max)
            && lo > hi
        {
            return Err(format!("field {id}: min {lo} > max {hi}"));
        }
        for p in &self.process {
            let ok = match *p {
                Builtin::Decay { half_life_yr } => half_life_yr > 0.0,
                Builtin::Diffuse { length_m, time_yr } => length_m > 0.0 && time_yr > 0.0,
                Builtin::Relax { time_yr, .. } => time_yr > 0.0,
            };
            if !ok {
                return Err(format!("field {id}: process {p:?} needs positive times and lengths"));
            }
        }
        Ok(FieldDecl {
            id,
            label: self.label,
            doc: self.doc,
            kind: self.kind,
            storage: Storage::Stored,
            saved: self.saved,
            unit: self.unit,
            si,
            default: self.default,
            min: self.min,
            max: self.max,
            visibility,
            writable: self.writable,
            grant: self.grant,
            process: self.process,
            ramp: self.layer.map(|l| l.ramp),
            declared: Declared::Data,
            // A Luau write outside tendencies lands in a jump; a row can say
            // otherwise (pace spec §8, request 5).
            present: self.present.unwrap_or(Present::Linear),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::SpaceConfig;
    use sim_core::data::{DataSource, Roots, data_layers_in};
    use sim_core::rng::Rng;
    use sim_core::units::{Celsius, Kg, M};
    use std::borrow::Cow;

    fn world() -> (Space, FieldSet, Field<Kg>, Field<M>, Field<Celsius>) {
        let space = Space::uniform(3, 1, &SpaceConfig::default());
        let mut fs = FieldSet::new(space.len());
        let sed = fs.declare::<Kg>(FieldDecl::stock::<Kg>("sediment"));
        let water = fs.declare::<M>(FieldDecl::intensive::<M>("water"));
        let temp = fs.declare::<Celsius>(FieldDecl::intensive::<Celsius>("temperature").with_default(15.0));
        (space, fs, sed, water, temp)
    }

    #[test]
    fn spread_writes_land_in_equal_parts_and_keep_the_total() {
        let (space, mut fs, sed, _, _) = world();
        let before = fs.total(sed, &space);
        fs.spread_as("core", "sediment", &[(3, 10.0), (5, -4.0)], 4, 0, WritePolicy::Declared).unwrap();
        for k in 0..4 {
            assert_eq!(fs.pending_spreads(), 2);
            fs.apply_spreads();
            assert!((fs.values(sed)[3] - 2.5 * (k + 1) as f64).abs() < 1e-12);
        }
        assert_eq!(fs.pending_spreads(), 0);
        assert!((fs.total(sed, &space) - before - 6.0).abs() < 1e-9);
    }

    #[test]
    fn saved_set_round_trips_by_id() {
        let (space, mut fs, sed, water, temp) = world();
        let relief = fs.declare::<M>(FieldDecl::intensive::<M>("relief").derived().present(Present::Plate));
        for i in 0..space.len() {
            fs.values_mut(sed)[i] = i as f64 * 0.5;
            fs.values_mut(water)[i] = (i as f64).sqrt();
            fs.values_mut(relief)[i] = 7.0;
        }
        fs.tendency_mut(temp)[3] = 0.25;
        assert_eq!(fs.decl(relief.id()).present, Present::Plate);
        let bytes = postcard::to_stdvec(&fs).unwrap();
        let back: FieldSet = postcard::from_bytes(&bytes).unwrap();
        // Declared again in another order, plus a field the save lacks.
        let mut fresh = FieldSet::new(space.len());
        let t2 = fresh.declare::<Celsius>(FieldDecl::intensive::<Celsius>("temperature").with_default(15.0));
        let extra = fresh.declare::<M>(FieldDecl::intensive::<M>("snow").with_default(2.0));
        let w2 = fresh.declare::<M>(FieldDecl::intensive::<M>("water"));
        let missing = fresh.adopt_saved(back).unwrap();
        assert_eq!(missing, vec!["core:sediment".to_string()]);
        assert_eq!(fresh.values(w2), fs.values(water));
        assert_eq!(fresh.tendency(t2.id()).unwrap()[3], 0.25);
        assert!(fresh.values(extra).iter().all(|&v| v == 2.0));
        // The unknown field survives the next save.
        let again: FieldSet = postcard::from_bytes(&postcard::to_stdvec(&fresh).unwrap()).unwrap();
        let mut third = FieldSet::new(space.len());
        let s3 = third.declare::<Kg>(FieldDecl::stock::<Kg>("sediment"));
        third.adopt_saved(again).unwrap();
        assert_eq!(third.values(s3), fs.values(sed));
        let (a, b) = fs.values_mut2(sed, water);
        a[0] = 1.0;
        b[0] = 2.0;
        assert_eq!(fs.values(sed)[0] + fs.values(water)[0], 3.0);
    }

    #[test]
    fn conservation_over_random_refine_and_coarsen() {
        let (mut space, mut fs, sed, water, temp) = world();
        let mut rng = Rng::new(3);
        for i in 0..space.len() {
            fs.set(sed, i, In::new(rng.range(0.0, 1e6)));
            fs.set(water, i, In::new(rng.range(0.0, 50.0)));
        }
        let (s0, w0) = (fs.total(sed, &space), fs.total(water, &space));
        for round in 0..12 {
            let pick: Vec<bool> = (0..space.len()).map(|_| rng.f64() < 0.2).collect();
            let r = if round % 3 == 2 { space.coarsen(|i, _| pick[i]) } else { space.refine(|i, _| pick[i]) };
            fs.remap(&r, &space);
            let (s, w) = (fs.total(sed, &space), fs.total(water, &space));
            assert!(((s - s0) / s0).abs() < 1e-12, "stock drift {}", (s - s0) / s0);
            assert!(((w - w0) / w0).abs() < 1e-12, "intensive drift {}", (w - w0) / w0);
            // A constant intensive field stays exactly constant.
            assert!(fs.values(temp).iter().all(|&t| t == 15.0));
            // Non-negative inputs stay non-negative.
            assert!(fs.values(water).iter().all(|&x| x >= 0.0));
        }
    }

    #[test]
    fn stock_split_is_exact_per_parent() {
        let (mut space, mut fs, sed, _, _) = world();
        fs.values_mut(sed).iter_mut().enumerate().for_each(|(i, v)| *v = 0.1 + i as f64 * 1.3);
        let old = fs.values(sed).to_vec();
        let r = space.refine(|i, _| i % 5 == 0);
        fs.remap(&r, &space);
        let mut n = 0;
        while n < r.origin.len() {
            match r.origin[n] {
                Origin::Child { parent, .. } => {
                    let v = fs.values(sed);
                    assert_eq!(((v[n] + v[n + 1]) + v[n + 2]) + v[n + 3], old[parent as usize]);
                    n += 4;
                }
                _ => n += 1,
            }
        }
    }

    #[test]
    fn derived_fields_are_nan_after_remap_and_tendencies_follow() {
        let (mut space, mut fs, sed, _, _) = world();
        let d = fs.declare::<M>(FieldDecl::intensive::<M>("relief").derived());
        fs.tendency_mut(sed).iter_mut().for_each(|t| *t = 2.0);
        let r = space.refine(|i, _| i < 10);
        fs.remap(&r, &space);
        assert!(fs.values(d).iter().all(|x| x.is_nan()));
        let total_rate: f64 = fs.tendency(sed.id()).unwrap().iter().sum();
        assert!((total_rate - 2.0 * 384.0).abs() < 1e-9);
        let before = fs.total(sed, &space);
        fs.apply_tendencies(0.5);
        assert!((fs.total(sed, &space) - before - 384.0).abs() < 1e-9);
    }

    fn layer(ns: Option<&str>, text: &'static str) -> Layer {
        let source = match ns {
            None => DataSource::Embedded,
            Some(n) => DataSource::Mod { name: n.into(), path: "x".into() },
        };
        Layer { source, text: Cow::Borrowed(text) }
    }

    const MOD_FIELDS: &str = r#"
format = 1
[[field]]
id = "spores"
unit = "kg/m^2"
kind = "intensive"
default = 1.0
process = [{ decay = { half_life_yr = 10.0 } }]
[[field]]
id = "glow"
unit = "1"
kind = "intensive"
default = 0.0
visibility = "public"
writable = true
"#;

    #[test]
    fn shipped_fields_toml_loads_with_mods_and_gate() {
        let (space, mut fs, ..) = world();
        let mut layers = data_layers_in(&Roots::embedded_only(), &fields_file()).unwrap();
        layers.push(layer(Some("example"), MOD_FIELDS));
        fs.load_data("fields.toml", &layers).unwrap();
        // Handles: Rust fields, then core data fields, then the mod's.
        let names: Vec<String> = fs.decls().map(|(_, d)| d.id.to_string()).collect();
        assert_eq!(&names[3..], ["core:soil_organic", "core:salinity", "example:spores", "example:glow"]);
        let spores = fs.find("example:spores").unwrap();
        assert_eq!(fs.decl(spores).visibility, Visibility::Private);
        // Private: invisible to other namespaces, even under "open".
        assert!(fs.find_for("other", "example:spores").is_none());
        assert!(!fs.can_write("other", spores, WritePolicy::Open));
        assert!(fs.find_for("example", "spores").is_some());
        // Core Rust fields are public but closed; data field soil_organic is writable.
        let sed = fs.find("core:sediment").unwrap();
        assert!(fs.can_read("example", sed) && !fs.can_write("example", sed, WritePolicy::Declared));
        assert!(fs.can_write("example", sed, WritePolicy::Open));
        let soil = fs.find("core:soil_organic").unwrap();
        assert!(fs.can_write("example", soil, WritePolicy::Declared) && !fs.can_write("example", soil, WritePolicy::Own));
        // The gate applies, clamps and logs.
        fs.write_as("example", "core:soil_organic", WriteOp::Add, &[(0, 500.0)], 7, WritePolicy::Declared).unwrap();
        assert_eq!(fs.raw(soil)[0], 200.0, "clamped to max");
        assert!(fs.write_log()[0].cross);
        assert_eq!(
            fs.write_as("example", "core:sediment", WriteOp::Set, &[(0, 1.0)], 7, WritePolicy::Open),
            Err(AccessError::SetOnRustField("core:sediment".into()))
        );
        assert!(matches!(fs.write_as("example", "core:sediment", WriteOp::Add, &[(0, 1.0)], 7, WritePolicy::Declared), Err(AccessError::NotWritable { .. })));
        // Built-in decay: one half-life halves.
        fs.apply_builtins(&space, 10.0, 6.371e6);
        assert!((fs.raw(spores)[5] - 0.5).abs() < 1e-15);
    }

    #[test]
    fn bad_field_rows_fail() {
        let (_, mut fs, ..) = world();
        let bad = |t: &'static str| FieldSet::new(1).load_data("fields.toml", &[layer(Some("m"), t)]).is_err();
        assert!(bad("format = 1\n[[field]]\nid = \"core:x\"\nunit = \"m\"\nkind = \"stock\"\ndefault = 0.0\n"), "defining in core");
        assert!(bad("format = 1\n[[field]]\nid = \"x\"\nunit = \"furlongs\"\nkind = \"stock\"\ndefault = 0.0\n"), "bad unit");
        assert!(bad("format = 1\n[[field]]\nid = \"x\"\nunit = \"m\"\nkind = \"stock\"\ndefault = 0.0\ncolour = 1\n"), "unknown key");
        assert!(fs.load_data("fields.toml", &[layer(None, "format = 1\n[[rust_field]]\nid = \"nothing\"\nwritable = true\n")]).is_err(), "needs Rust");
        fs.load_data("fields.toml", &[layer(None, "format = 1\n[[rust_field]]\nid = \"water\"\nwritable = true\n")]).unwrap();
        assert!(fs.decl(fs.find("water").unwrap()).writable);
    }

    #[test]
    fn diffusion_conserves_and_smooths() {
        let (space, mut fs, ..) = world();
        let t = "format = 1\n[[field]]\nid = \"heat\"\nunit = \"1\"\nkind = \"intensive\"\ndefault = 0.0\nprocess = [{ diffuse = { length_m = 2.0e6, time_yr = 1.0 } }]\n";
        fs.load_data("fields.toml", &[layer(None, t)]).unwrap();
        let h = fs.find("heat").unwrap();
        fs.raw_mut(h)[100] = 1.0 / space.area(100);
        let before = fs.total_raw(h, &space);
        fs.apply_builtins(&space, 1.0, 6.371e6);
        assert!((fs.total_raw(h, &space) - before).abs() < 1e-12);
        assert!(fs.raw(h)[100] < 1.0 / space.area(100));
        assert!(fs.raw(h).iter().all(|&x| x >= -1e-12));
    }

    #[test]
    fn diffusion_implicit_stable_on_refined_tree() {
        let (mut space, mut fs, ..) = world();
        let t = "format = 1\n[[field]]\nid = \"heat\"\nunit = \"1\"\nkind = \"intensive\"\ndefault = 0.0\nprocess = [{ diffuse = { length_m = 2.0e6, time_yr = 1.0 } }]\n[[field]]\nid = \"mass\"\nunit = \"kg\"\nkind = \"stock\"\ndefault = 0.0\nprocess = [{ diffuse = { length_m = 2.0e6, time_yr = 1.0 } }]\n";
        fs.load_data("fields.toml", &[layer(None, t)]).unwrap();
        // Refine three rounds around one point (8x finer leaves).
        for _ in 0..3 {
            let samples = space.samples().to_vec();
            let r = space.refine(|i, _| samples[i][2] > 0.92);
            fs.remap(&r, &space);
        }
        let h = fs.find("heat").unwrap();
        let m = fs.find("mass").unwrap();
        let finest = (0..space.len()).max_by_key(|&i| space.key(i).level()).unwrap();
        fs.raw_mut(h)[finest] = 1.0 / space.area(finest);
        fs.raw_mut(m)[finest] = 10.0;
        let h_before = fs.total_raw(h, &space);
        let m_before = fs.total_raw(m, &space);
        fs.apply_builtins(&space, 1.0, 6.371e6);
        assert!((fs.total_raw(h, &space) - h_before).abs() < 1e-12);
        assert!((fs.total_raw(m, &space) - m_before).abs() < 1e-12);
        assert!(fs.raw(h).iter().all(|&x| x >= -1e-12));
        assert!(fs.raw(m).iter().all(|&x| x >= -1e-12));
    }
}
