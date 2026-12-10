//! Pendant → receiver reachability from the full-wave channel maps of
//! tools/radio/fdtd869.py (ITU-R P.2040-4 walls, 869.225 MHz).
//!
//! For a pendant at x and receiver k, the map gives the path gain PG_k(x)
//! between an isotropic, randomly polarised pendant antenna and the
//! receiver's dipole, including every wall, slab and steel bed the wave
//! meets and the standing-wave pattern they create. The receiver's meander
//! antenna is mostly vertical with a cross-polar part along (0.707, 0.707, 0);
//! both are solved and `Channel::worse_of` keeps the lower of the two per
//! cell [D]. The received power is P_tx + PG_k(x) - body loss.
//!
//! The channel is static for a motionless wearer (lying after a fall), so a
//! retry sees the same mean power: retries only beat noise, not a fade.
//! Space diversity does beat fades: every RCU on the site's network decodes
//! every pendant, and an alarm counts as delivered when any receiver decodes
//! one attempt. Delivery probability for n attempts:
//! 1 - (prod_k (1 - p_k))^n with p_k = frame_success(P_rx,k).
//!
//! Frequency: a receiver decodes nothing from a pendant whose carrier is outside
//! its filter, SBW + 2·|Δf| > RX BW (radio::inside_filter; TI SWRA682 eq. 2), at
//! any power: `attempt_success_at` takes each receiver's carrier difference.
//!
//! The maps' storage, one table (`CHANNEL_RUNS`): the full set is four runs, interior
//! doors open and closed, each for both polarisations (tools/radio/solve_sets.sh;
//! apt-1..8, ~14 MB each). It is not in git: its files' sha256 are in
//! tools/radio/SHA256SUMS and each run's manifest is committed (`check_full_set`).
//! Tests read a committed extract of exactly the windows they use
//! (`CHANNEL_EXTRACT`, `EXTRACT_WINDOWS`), each window sha256-linked to its map's
//! entry in the committed manifest; a night reads the full set `$VIGIL_ECALL_CHANNEL`
//! names (`FullSet::named`, `Channel::load_for_night`), through its reader's layout
//! guard. The committed sums and extract are those of the four door sets solved at one
//! commit (docs/devices/ECALL.md, "Channel map provenance").

use crate::frame::BODY_BYTES;
use crate::radio::{frame_success, inside_filter, TxPower};
use crate::radio_inputs::{InteriorDoors, Polarisation};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ReceiverEntry {
    apartment: String,
    position_m: [f64; 3],
    file: String,
    sha256: String,
    shape: [usize; 3],
    origin_m: [f64; 2],
    convergence_median_db: f64,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Manifest {
    #[serde(rename = "dxM")]
    pub dx_m: f64,
    pub heights_m: Vec<f64>,
    pub frequency_hz: f64,
    receivers: Vec<ReceiverEntry>,
    /// The run's input files and their sha256 (fdtd869.py records the layout it solved).
    #[serde(default)]
    pub inputs: std::collections::BTreeMap<String, String>,
    /// A run from a radio-inputs record (vigil_ecall::radio_inputs): the record's layout
    /// fingerprint and door state. None for the runs solved before records.
    #[serde(default)]
    pub radio_inputs: Option<RecordOfRun>,
}

/// The part of a manifest's radioInputs the layout check reads.
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecordOfRun {
    /// The record's sha256 (`RadioInputs::fingerprint`).
    pub layout_fingerprint: String,
    pub interior_doors: crate::radio_inputs::InteriorDoors,
}

impl Manifest {
    /// The layout this run was solved on must be `layout` (a wing file's bytes, plain JSON or
    /// gzip). Otherwise points would be scored on geometry the maps were not solved for.
    /// - A run from a record: the record `radio_inputs::record_from_wing` rebuilds from
    ///   `layout` for the run's interior doors has the run's layout fingerprint. So what is
    ///   held is the geometry the solver read, and a wing file that differs only elsewhere
    ///   (an apartment's care places) passes.
    /// - A run from before records: `layout`'s sha256, or its inflated JSON's, equals the
    ///   run's one JSON input.
    pub fn check_layout(&self, layout: &[u8]) -> Result<(), String> {
        if let Some(r) = &self.radio_inputs {
            let have = crate::radio_inputs::record_from_wing(layout, r.interior_doors)
                .map_err(|e| format!("the wing for a run from a record: {e}"))?
                .fingerprint();
            if have == r.layout_fingerprint {
                return Ok(());
            }
            return Err(format!(
                "the wing gives layout fingerprint {have} with interior doors {}, but the maps were solved for layout fingerprint {}",
                r.interior_doors.as_str(),
                r.layout_fingerprint
            ));
        }
        let (name, want) = self
            .inputs
            .iter()
            .find(|(k, _)| k.ends_with(".json") || k.ends_with(".json.gz"))
            .ok_or_else(|| "the channel manifest records no layout input".to_string())?;
        let file = hex(&Sha256::digest(layout));
        let inflated = layout.starts_with(&[0x1f, 0x8b]).then(|| {
            let mut out = Vec::new();
            std::io::Read::read_to_end(&mut flate2::read::GzDecoder::new(layout), &mut out).ok().map(|_| hex(&Sha256::digest(&out)))
        });
        let inflated = inflated.flatten();
        if &file == want || inflated.as_ref() == Some(want) {
            return Ok(());
        }
        Err(format!("the layout's sha256 is {file}, but the maps were solved on {name} with sha256 {want}"))
    }
}

#[derive(Clone)]
pub struct ChannelMap {
    pub apartment: String,
    pub position_m: [f64; 3],
    pub origin: [f64; 2],
    pub dx: f64,
    pub nx: usize,
    pub ny: usize,
    pub convergence_db: f64,
    pub sha256: String,
    /// (height, y, x) path gain in dB; empty for a map read from the extract.
    data: Vec<f32>,
    /// A map read from the extract: only these windows of it.
    windows: Vec<Window>,
}

/// A rectangle of one height of a map: cells i0..i0+nx, j0..j0+ny.
#[derive(Clone, Debug, PartialEq)]
pub struct Window {
    pub h: usize,
    pub i0: usize,
    pub j0: usize,
    pub nx: usize,
    pub ny: usize,
    /// (y, x) path gain in dB.
    pub pg_db: Vec<f32>,
}

impl Window {
    fn get(&self, h: usize, i: usize, j: usize) -> Option<f32> {
        (h == self.h && (self.i0..self.i0 + self.nx).contains(&i) && (self.j0..self.j0 + self.ny).contains(&j))
            .then(|| self.pg_db[(j - self.j0) * self.nx + (i - self.i0)])
    }

    /// The sha256 of the window's cells as the map file holds them: f32 little-endian, row by row.
    pub fn sha256(&self) -> String {
        hex(&Sha256::digest(self.pg_db.iter().flat_map(|v| v.to_le_bytes()).collect::<Vec<u8>>()))
    }
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

impl ChannelMap {
    pub fn pg_db(&self, h: usize, x: f64, y: f64) -> Option<f64> {
        let i = ((x - self.origin[0]) / self.dx).floor();
        let j = ((y - self.origin[1]) / self.dx).floor();
        if i < 0.0 || j < 0.0 || i as usize >= self.nx || j as usize >= self.ny {
            return None;
        }
        if self.data.is_empty() {
            return self.windows.iter().find_map(|w| w.get(h, i as usize, j as usize)).map(f64::from);
        }
        Some(self.data[(h * self.ny + j as usize) * self.nx + i as usize] as f64)
    }

    /// The cells of a window of this (full) map.
    pub fn window(&self, h: usize, i0: usize, j0: usize, nx: usize, ny: usize) -> Option<Window> {
        if self.data.is_empty() || i0 + nx > self.nx || j0 + ny > self.ny {
            return None;
        }
        let mut pg_db = Vec::with_capacity(nx * ny);
        for j in j0..j0 + ny {
            let row = (h * self.ny + j) * self.nx;
            pg_db.extend_from_slice(&self.data[row + i0..row + i0 + nx]);
        }
        Some(Window { h, i0, j0, nx, ny, pg_db })
    }

    /// The cell holding (x, y).
    pub fn cell(&self, x: f64, y: f64) -> (i64, i64) {
        (((x - self.origin[0]) / self.dx).floor() as i64, ((y - self.origin[1]) / self.dx).floor() as i64)
    }
}

#[derive(Clone)]
pub struct Channel {
    pub manifest: Manifest,
    pub maps: Vec<ChannelMap>,
    pub dir: PathBuf,
}

/// The wing's channel in each interior-door state (`CHANNEL_RUNS`), each state's two
/// polarisations combined per cell (`Channel::worse_of`).
#[derive(Clone)]
pub struct DoorSets {
    pub open: Channel,
    pub closed: Channel,
}

impl DoorSets {
    /// The worse (lower) path gain of the two door states in every cell, by the rule
    /// `worse_of` applies to the two polarisations [D]: for a leaf between closed and
    /// open, or at a position its reader does not know.
    pub fn per_cell_worse(&self) -> Result<Channel, String> {
        let mut worse = self.open.clone();
        worse.worse_of(&self.closed)?;
        Ok(worse)
    }
}

impl Channel {
    pub fn load(dir: &Path) -> Result<Channel, String> {
        let mpath = dir.join("manifest.json");
        let manifest: Manifest = serde_json::from_slice(&std::fs::read(&mpath).map_err(|e| format!("{}: {e}", mpath.display()))?)
            .map_err(|e| format!("{}: {e}", mpath.display()))?;
        let mut maps = Vec::new();
        for r in &manifest.receivers {
            let p = dir.join(&r.file);
            let bytes = std::fs::read(&p).map_err(|e| format!("{}: {e}", p.display()))?;
            let [nh, ny, nx] = r.shape;
            if bytes.len() != nh * ny * nx * 4 {
                return Err(format!("{}: {} bytes for shape {:?}", p.display(), bytes.len(), r.shape));
            }
            let data = bytes.chunks_exact(4).map(|c| f32::from_le_bytes(c.try_into().unwrap())).collect();
            maps.push(ChannelMap {
                apartment: r.apartment.clone(),
                position_m: r.position_m,
                origin: r.origin_m,
                dx: manifest.dx_m,
                nx,
                ny,
                convergence_db: r.convergence_median_db,
                sha256: r.sha256.clone(),
                data,
                windows: Vec::new(),
            });
        }
        Ok(Channel { manifest, maps, dir: dir.to_path_buf() })
    }

    /// The four runs of `full`, once `guard` accepts them (its reader's layout guard:
    /// vigil-world `pendant::check_runs`) and every file is pinned (`check_full_set`), each
    /// door state's two polarisations combined (`worse_of`). Nothing is read before both.
    pub fn load_full(full: &FullSet, guard: impl FnOnce(&FullSet) -> Result<(), String>) -> Result<DoorSets, String> {
        guard(full)?;
        let problems = check_full_set(full)?;
        if !problems.is_empty() {
            return Err(format!("{}: not the full set {} pins: {}", full.base.display(), full.sums.display(), problems.join("; ")));
        }
        let state = |doors| -> Result<Channel, String> {
            let mut ch = Channel::load(&full.run(doors, Polarisation::Vertical).dir)?;
            ch.worse_of(&Channel::load(&full.run(doors, Polarisation::CrossPolar).dir)?)?;
            Ok(ch)
        };
        Ok(DoorSets { open: state(InteriorDoors::Open)?, closed: state(InteriorDoors::Closed)? })
    }

    /// One run's maps from the extract at `path` (`set`, a `CHANNEL_RUNS` directory):
    /// only the extract's windows, each checked against its sha256, and the manifest the
    /// extract names checked against the committed one.
    pub fn load_extract_set(path: &Path, set: &str) -> Result<Channel, String> {
        let x = read_extract(path)?;
        let link = x.manifests.iter().find(|m| m.set == set).ok_or_else(|| format!("{}: no manifest for {set}", path.display()))?;
        let committed = repo_root().join(&link.committed);
        let bytes = std::fs::read(&committed).map_err(|e| format!("{}: {e}", committed.display()))?;
        if hex(&Sha256::digest(&bytes)) != link.sha256 {
            return Err(format!("{}: {} is not the manifest the extract was cut from", path.display(), link.committed));
        }
        let manifest: Manifest = serde_json::from_slice(&bytes).map_err(|e| format!("{}: {e}", committed.display()))?;
        let mut maps: Vec<ChannelMap> = Vec::new();
        for w in x.windows.iter().filter(|w| w.set == set) {
            let r = manifest.receivers.iter().find(|r| r.apartment == w.apartment).ok_or_else(|| format!("{}: no {} in {}", path.display(), w.apartment, link.committed))?;
            if r.file != w.file || r.sha256 != w.file_sha256 {
                return Err(format!("{}: window {} names {} {}, the manifest {} {}", path.display(), w.name, w.file, w.file_sha256, r.file, r.sha256));
            }
            let win = Window { h: w.height, i0: w.i0, j0: w.j0, nx: w.nx, ny: w.ny, pg_db: w.pg_db.clone() };
            if win.pg_db.len() != w.nx * w.ny || win.sha256() != w.sha256 {
                return Err(format!("{}: window {} does not match its sha256", path.display(), w.name));
            }
            let [_, ny, nx] = r.shape;
            match maps.iter_mut().find(|m| m.apartment == w.apartment) {
                Some(m) => m.windows.push(win),
                None => maps.push(ChannelMap {
                    apartment: r.apartment.clone(),
                    position_m: r.position_m,
                    origin: r.origin_m,
                    dx: manifest.dx_m,
                    nx,
                    ny,
                    convergence_db: r.convergence_median_db,
                    sha256: r.sha256.clone(),
                    data: Vec::new(),
                    windows: vec![win],
                }),
            }
        }
        Ok(Channel { manifest, maps, dir: path.to_path_buf() })
    }

    /// The four door sets from the extract at `path`, each door state's polarisations
    /// combined as the full set's are (`worse_of`). Refused unless the extract's sets are
    /// exactly `CHANNEL_RUNS`' directories.
    pub fn load_extract(path: &Path) -> Result<DoorSets, String> {
        let x = read_extract(path)?;
        let have: BTreeSet<&str> = x.manifests.iter().map(|m| m.set.as_str()).collect();
        let want: BTreeSet<&str> = CHANNEL_RUNS.iter().map(|r| r.dir).collect();
        if have != want || x.manifests.len() != CHANNEL_RUNS.len() {
            let list = |s: &BTreeSet<&str>| s.iter().copied().collect::<Vec<_>>().join(", ");
            return Err(format!("{}: its sets ({}) are not the four door sets of CHANNEL_RUNS ({})", path.display(), list(&have), list(&want)));
        }
        let state = |doors| -> Result<Channel, String> {
            let run = |pol| CHANNEL_RUNS.iter().find(|r| (r.doors, r.polarisation) == (doors, pol)).expect("CHANNEL_RUNS has every door state and polarisation").dir;
            let mut ch = Channel::load_extract_set(path, run(Polarisation::Vertical))?;
            ch.worse_of(&Channel::load_extract_set(path, run(Polarisation::CrossPolar))?)?;
            Ok(ch)
        };
        Ok(DoorSets { open: state(InteriorDoors::Open)?, closed: state(InteriorDoors::Closed)? })
    }

    /// `load_extract` of an extract whose every set is linked to its run's committed
    /// manifest (`ChannelRun::committed`, from the repository root): then the manifests a
    /// reader's layout guard holds to its wing (vigil-world `pendant::check_extract_runs`)
    /// are the ones every window was cut from (each window's map and cells are checked
    /// against them and their sha256 here).
    pub fn load_extract_of_committed_runs(path: &Path) -> Result<DoorSets, String> {
        for m in &read_extract(path)?.manifests {
            let run = CHANNEL_RUNS.iter().find(|r| r.dir == m.set).ok_or_else(|| format!("{}: {} is not a CHANNEL_RUNS set", path.display(), m.set))?;
            if m.committed != run.committed {
                return Err(format!("{}: {} is linked to {}, not its run's committed manifest {}", path.display(), m.set, m.committed, run.committed));
            }
        }
        Channel::load_extract(path)
    }

    /// What a night reads, chosen explicitly: the full set `$VIGIL_ECALL_CHANNEL` names
    /// (`FullSet::named`), through `guard` and every file pinned (`load_full`). Nothing else:
    /// with no set named it is refused (the committed extract's windows cover only the tests'
    /// positions). The night records `ChannelSource::provenance()` so its output says which
    /// maps it read.
    pub fn load_for_night(guard: impl FnOnce(&FullSet) -> Result<(), String>) -> Result<(DoorSets, ChannelSource), String> {
        let full = FullSet::named()?;
        let sets = Channel::load_full(&full, guard)?;
        Ok((sets, ChannelSource::Full(full.base)))
    }

    /// Combine a second receiver polarisation into these maps, keeping the worse
    /// (lower) path gain in every cell [D]: the pendant's orientation on a lanyard
    /// varies, and the receiver's antenna is mostly but not purely vertical
    /// (vigil_hw::room). Every map must have a partner on the same grid.
    pub fn worse_of(&mut self, other: &Channel) -> Result<(), String> {
        if (other.manifest.dx_m - self.manifest.dx_m).abs() > 1e-12 || other.manifest.heights_m != self.manifest.heights_m {
            return Err(format!("{}: a different grid (dx or heights)", other.dir.display()));
        }
        for m in &mut self.maps {
            let o = other
                .maps
                .iter()
                .find(|o| o.apartment == m.apartment)
                .ok_or_else(|| format!("{}: no map for {}", other.dir.display(), m.apartment))?;
            if (o.nx, o.ny, o.origin) != (m.nx, m.ny, m.origin) || o.position_m != m.position_m {
                return Err(format!("{}: {} is on a different grid or receiver position", other.dir.display(), m.apartment));
            }
            if m.data.len() != o.data.len() {
                return Err(format!("{}: {} is a full map on one side and an extract on the other", other.dir.display(), m.apartment));
            }
            for (a, b) in m.data.iter_mut().zip(&o.data) {
                *a = a.min(*b);
            }
            for w in &mut m.windows {
                let ow = o
                    .windows
                    .iter()
                    .find(|ow| (ow.h, ow.i0, ow.j0, ow.nx, ow.ny) == (w.h, w.i0, w.j0, w.nx, w.ny))
                    .ok_or_else(|| format!("{}: {} has no window at height {} cell ({}, {})", other.dir.display(), m.apartment, w.h, w.i0, w.j0))?;
                for (a, b) in w.pg_db.iter_mut().zip(&ow.pg_db) {
                    *a = a.min(*b);
                }
            }
            m.convergence_db = m.convergence_db.max(o.convergence_db);
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct LinkParams {
    pub power: TxPower,
    /// Loss of the body-worn antenna relative to an isotropic one, dB. Not yet computed
    /// full-wave (no tissue model in the solver); swept as a parameter [D].
    pub body_loss_db: f64,
    pub attempts: u32,
}

/// Probability that one attempt is decoded by at least one of the receivers at these powers.
pub fn attempt_success(rx_dbm: &[f64]) -> f64 {
    let bits = BODY_BYTES * 8;
    1.0 - rx_dbm.iter().map(|&p| 1.0 - frame_success(p, bits)).product::<f64>()
}

pub fn delivery_probability(rx_dbm: &[f64], attempts: u32) -> f64 {
    1.0 - (1.0 - attempt_success(rx_dbm)).powi(attempts as i32)
}

/// `attempt_success` with each receiver's carrier difference: `rx` is (received
/// power dBm, pendant carrier minus that receiver's, Hz). A receiver whose filter does
/// not hold the signal (SBW + 2·|Δf| > RX BW, radio::inside_filter) decodes nothing.
pub fn attempt_success_at(rx: &[(f64, f64)]) -> f64 {
    let bits = BODY_BYTES * 8;
    1.0 - rx.iter().map(|&(p, df)| if inside_filter(df) { 1.0 - frame_success(p, bits) } else { 1.0 }).product::<f64>()
}

pub fn delivery_probability_at(rx: &[(f64, f64)], attempts: u32) -> f64 {
    1.0 - (1.0 - attempt_success_at(rx)).powi(attempts as i32)
}

// ---------------------------------------------------------------- the maps' storage

/// The committed extract, from the repository root.
pub const CHANNEL_EXTRACT: &str = "fixtures/radio/ecall_channel_extract.json";
/// The full set's sha256, from the repository root; paths in it are relative to the
/// directory holding the runs (`CHANNEL_RUNS`, code/target-devices/out).
pub const CHANNEL_SUMS: &str = "tools/radio/SHA256SUMS";
/// Where the full set is found: this variable only (`full_set_dir`).
pub const CHANNEL_ENV: &str = "VIGIL_ECALL_CHANNEL";

/// One of the full set's four runs (tools/radio/solve_sets.sh): the interior-door state
/// and the receiver polarisation it is solved for, its directory under the full set's
/// base, and its manifest's committed copy, from the repository root.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ChannelRun {
    pub doors: InteriorDoors,
    pub polarisation: Polarisation,
    pub dir: &'static str,
    pub committed: &'static str,
}

/// The four runs: the one table of the maps' storage. Every reader here takes its runs from
/// it (`FullSet`, `check_full_set`, `sums_of_full_set`, `extract`, `Channel::load_extract`).
/// The committed copies are the solve's manifests, byte for byte (docs/devices/ECALL.md,
/// "Channel map provenance"); a run whose committed copy is not in the checkout is refused.
pub const CHANNEL_RUNS: [ChannelRun; 4] = [
    ChannelRun {
        doors: InteriorDoors::Open,
        polarisation: Polarisation::Vertical,
        dir: "radio-open",
        committed: "docs/devices/radio_channel/open.manifest.json",
    },
    ChannelRun {
        doors: InteriorDoors::Open,
        polarisation: Polarisation::CrossPolar,
        dir: "radio-open-h",
        committed: "docs/devices/radio_channel/open-h.manifest.json",
    },
    ChannelRun {
        doors: InteriorDoors::Closed,
        polarisation: Polarisation::Vertical,
        dir: "radio-closed",
        committed: "docs/devices/radio_channel/closed.manifest.json",
    },
    ChannelRun {
        doors: InteriorDoors::Closed,
        polarisation: Polarisation::CrossPolar,
        dir: "radio-closed-h",
        committed: "docs/devices/radio_channel/closed-h.manifest.json",
    },
];

/// One run on this host: its table entry, its directory and its manifest's committed copy.
#[derive(Clone, Debug, PartialEq)]
pub struct RunPaths {
    pub run: ChannelRun,
    pub dir: PathBuf,
    pub committed: PathBuf,
}

/// The full set on this host: the directory holding its runs, the sums that pin its files,
/// and its four runs in `CHANNEL_RUNS`' order.
#[derive(Clone, Debug, PartialEq)]
pub struct FullSet {
    pub base: PathBuf,
    pub sums: PathBuf,
    pub runs: [RunPaths; 4],
}

impl FullSet {
    /// `CHANNEL_RUNS` under `base`, with this checkout's committed manifests and `CHANNEL_SUMS`.
    pub fn under(base: &Path) -> FullSet {
        let root = repo_root();
        FullSet {
            base: base.to_path_buf(),
            sums: root.join(CHANNEL_SUMS),
            runs: CHANNEL_RUNS.map(|run| RunPaths { run, dir: base.join(run.dir), committed: root.join(run.committed) }),
        }
    }

    /// The full set `$VIGIL_ECALL_CHANNEL` names (`full_set_dir`), every run's directory present.
    pub fn named() -> Result<FullSet, String> {
        FullSet::named_from(full_set_dir())
    }

    /// `named` with the variable's value given: refused when there is none, or a run's
    /// directory is missing under it.
    pub fn named_from(base: Option<PathBuf>) -> Result<FullSet, String> {
        let base = base.ok_or_else(|| {
            format!(
                "{CHANNEL_ENV} is not set, so no full channel set is named: the four door sets ({}) under one directory, as tools/radio/solve_sets.sh writes them",
                CHANNEL_RUNS.map(|r| r.dir).join(", ")
            )
        })?;
        let full = FullSet::under(&base);
        let missing: Vec<String> = full
            .runs
            .iter()
            .filter(|r| !r.dir.is_dir())
            .map(|r| format!("{} (interior doors {}, {:?})", r.run.dir, r.run.doors.as_str(), r.run.polarisation))
            .collect();
        if !missing.is_empty() {
            return Err(format!("{CHANNEL_ENV}={}: not the four door sets: no {}", base.display(), missing.join(", no ")));
        }
        Ok(full)
    }

    /// The run solved for `doors` and `polarisation`.
    pub fn run(&self, doors: InteriorDoors, polarisation: Polarisation) -> &RunPaths {
        self.runs.iter().find(|r| (r.run.doors, r.run.polarisation) == (doors, polarisation)).expect("CHANNEL_RUNS has every door state and polarisation")
    }
}

/// The repository root (this crate is code/crates/vigil-ecall).
pub fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..")
}

/// Where a night's maps came from: the full set, the only source a night reads.
#[derive(Clone, Debug, PartialEq)]
pub enum ChannelSource {
    Full(PathBuf),
}

impl ChannelSource {
    /// What a night's provenance records about its maps, by content and not by where they
    /// sit: the full set as the sha256 of the SHA256SUMS that pinned it (checked by
    /// `load_for_night`).
    pub fn provenance(&self) -> Result<serde_json::Value, String> {
        let sha = |rel: &str| -> Result<String, String> {
            let p = repo_root().join(rel);
            std::fs::read(&p).map(|b| hex(&Sha256::digest(&b))).map_err(|e| format!("{}: {e}", p.display()))
        };
        Ok(match self {
            ChannelSource::Full(_) => serde_json::json!({ "source": "full", "sums": CHANNEL_SUMS, "sumsSha256": sha(CHANNEL_SUMS)? }),
        })
    }
}

/// The full set's directory, only when `$VIGIL_ECALL_CHANNEL` names it. There is no default
/// location and no search: which maps a night, a tool or a test reads is chosen explicitly,
/// never by what happens to sit on the machine (an uncommitted copy above a scratch tree
/// once made the same test read different maps on different checkouts).
pub fn full_set_dir() -> Option<PathBuf> {
    std::env::var_os(CHANNEL_ENV).filter(|d| !d.is_empty()).map(PathBuf::from)
}

/// The windows the tests read (vigil-ecall tests/calibration.rs; vigil-world's pendant
/// tests), apartment 1 at the wing's origin: name, apartment, centre (x, y) m, height
/// index into the manifest's heightsM (0.15, 0.6, 1.2 m). The centres are
/// vigil_world::apartment's places: standing_at_bed [1.3, 1.95], bathroom_inside
/// [5.25, 3.0] before the toilet faced into the bathroom, in_bed [1.15, 2.75], and
/// bathroom_inside since then, the toilet approach [5.70, 3.55] (0.6 m in front of the
/// toilet, apartment.rs); with the en-suite of N-07, the curtained shower's centre
/// [6.56, 4.06] (apartment.rs `en_suite`, the lying pose nearest it: vigil-world
/// tests/pendant.rs `presses_from_the_en_suite_floor`) and bathroom_inside, the toilet
/// approach [5.59, 2.96]. Each window is ±`EXTRACT_HALF_CELLS` cells (±0.4 m) around it,
/// wide enough for the chest point the World reads (at most 0.35 m away). A window is only
/// ever added: the tests that read an earlier one keep reading the same cells.
pub const EXTRACT_WINDOWS: [(&str, &str, [f64; 2], usize); 6] = [
    ("beside the bed, standing chest", "apt-1", [1.3, 1.95], 2),
    ("on the bathroom floor at the toilet's foot", "apt-1", [5.25, 3.0], 0),
    ("in bed", "apt-1", [1.15, 2.75], 1),
    ("on the bathroom floor at the toilet approach", "apt-1", [5.70, 3.55], 0),
    ("on the shower floor", "apt-1", [6.56, 4.06], 0),
    ("on the bathroom floor at the toilet approach of the en-suite of N-07", "apt-1", [5.59, 2.96], 0),
];
pub const EXTRACT_HALF_CELLS: usize = 16;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExtractManifest {
    pub set: String,
    pub committed: String,
    pub sha256: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExtractWindow {
    pub name: String,
    pub set: String,
    pub apartment: String,
    pub file: String,
    pub file_sha256: String,
    pub height: usize,
    pub i0: usize,
    pub j0: usize,
    pub nx: usize,
    pub ny: usize,
    /// The sha256 of the window's cells, f32 little-endian row by row, as in the file.
    pub sha256: String,
    pub pg_db: Vec<f32>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Extract {
    pub about: String,
    pub tool: String,
    pub manifests: Vec<ExtractManifest>,
    pub windows: Vec<ExtractWindow>,
}

/// The extract file at `path`, parsed.
fn read_extract(path: &Path) -> Result<Extract, String> {
    serde_json::from_slice(&std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?).map_err(|e| format!("{}: {e}", path.display()))
}

/// The extract of the full set `full`: every `EXTRACT_WINDOWS` window of each of its four
/// runs. The full set is checked first (`check_full_set`). Each run's committed manifest is
/// named by its path from the repository root (as given, when it lies outside it).
pub fn extract(full: &FullSet) -> Result<Extract, String> {
    let problems = check_full_set(full)?;
    if !problems.is_empty() {
        return Err(problems.join("; "));
    }
    let root = repo_root();
    let mut manifests = Vec::new();
    let mut windows = Vec::new();
    for r in &full.runs {
        let set = r.run.dir;
        let bytes = std::fs::read(&r.committed).map_err(|e| format!("{}: {e}", r.committed.display()))?;
        let committed = r.committed.strip_prefix(&root).unwrap_or(&r.committed).to_string_lossy().into_owned();
        manifests.push(ExtractManifest { set: set.into(), committed, sha256: hex(&Sha256::digest(&bytes)) });
        let ch = Channel::load(&r.dir)?;
        for (name, apt, [x, y], h) in EXTRACT_WINDOWS {
            let entry = ch.manifest.receivers.iter().find(|r| r.apartment == apt).ok_or_else(|| format!("{set}: no {apt}"))?;
            let m = ch.maps.iter().find(|m| m.apartment == apt).expect("a map per manifest entry");
            let (i, j) = m.cell(x, y);
            let (i0, j0) = ((i - EXTRACT_HALF_CELLS as i64) as usize, (j - EXTRACT_HALF_CELLS as i64) as usize);
            let n = 2 * EXTRACT_HALF_CELLS + 1;
            let w = m.window(h, i0, j0, n, n).ok_or_else(|| format!("{set}: {name} is off the {apt} map"))?;
            windows.push(ExtractWindow {
                name: name.into(),
                set: set.into(),
                apartment: apt.into(),
                file: entry.file.clone(),
                file_sha256: entry.sha256.clone(),
                height: h,
                i0,
                j0,
                nx: n,
                ny: n,
                sha256: w.sha256(),
                pg_db: w.pg_db,
            });
        }
    }
    Ok(Extract {
        about: "The FDTD channel maps' windows the E-Call tests read (vigil-ecall link.rs EXTRACT_WINDOWS): path gain, dB, f32, for each of the four door sets (CHANNEL_RUNS). \
                Each window names its map file and that file's sha256 in the committed manifest, and its own cells' sha256. \
                Written by vigil_ecall_channel --extract; never edited by hand."
            .into(),
        tool: "vigil_ecall_channel --extract".into(),
        manifests,
        windows,
    })
}

/// The full set `full` against its sums (lines `sha256  run/file`): one problem per file
/// that is missing, differs or is not listed; each run's manifest must be its committed
/// copy, and each map the sha256 its manifest records. Err when the sums cannot be read, or
/// pin runs outside `CHANNEL_RUNS` (such as the two runs solved before the door sets,
/// radio and radio-h, which the sums pinned until the four were solved).
pub fn check_full_set(full: &FullSet) -> Result<Vec<String>, String> {
    let sums = &full.sums;
    let text = std::fs::read_to_string(sums).map_err(|e| format!("{}: {e}", sums.display()))?;
    let dirs: Vec<&str> = full.runs.iter().map(|r| r.run.dir).collect();
    let mut listed = Vec::new();
    let mut foreign = BTreeSet::new();
    let mut problems = Vec::new();
    for line in text.lines().filter(|l| !l.trim().is_empty() && !l.starts_with('#')) {
        let Some((want, rel)) = line.split_once("  ") else {
            problems.push(format!("{}: a line that is not `sha256  path`: {line}", sums.display()));
            continue;
        };
        let run = rel.split_once('/').map_or(rel, |(run, _)| run);
        if !dirs.contains(&run) {
            foreign.insert(run.to_string());
            continue;
        }
        listed.push(rel.to_string());
        match std::fs::read(full.base.join(rel)) {
            Err(e) => problems.push(format!("{rel}: missing ({e})")),
            Ok(b) => {
                let got = hex(&Sha256::digest(&b));
                if got != want {
                    problems.push(format!("{rel}: sha256 {got}, SHA256SUMS says {want}"));
                }
            }
        }
    }
    if !foreign.is_empty() {
        let pins = foreign.into_iter().collect::<Vec<_>>().join(", ");
        return Err(format!(
            "{}: it pins the runs {pins}, not the four door sets ({}): sums of other runs",
            sums.display(),
            dirs.join(", ")
        ));
    }
    for r in &full.runs {
        let set = r.run.dir;
        let rel = format!("{set}/manifest.json");
        match (std::fs::read(r.dir.join("manifest.json")), std::fs::read(&r.committed)) {
            (_, Err(e)) if e.kind() == std::io::ErrorKind::NotFound => problems.push(format!(
                "{}: the committed copy of {rel} is not in the checkout, so the run is not pinned",
                r.committed.display()
            )),
            (_, Err(e)) => problems.push(format!("{}: {e}", r.committed.display())),
            // Missing and listed is named above.
            (Err(e), Ok(_)) if !listed.contains(&rel) => problems.push(format!("{rel}: missing ({e}), and not in SHA256SUMS")),
            (Err(_), Ok(_)) => {}
            (Ok(a), Ok(b)) if a != b => problems.push(format!("{rel}: not the committed {}", r.committed.display())),
            (Ok(a), Ok(_)) => match serde_json::from_slice::<Manifest>(&a) {
                Err(e) => problems.push(format!("{rel}: {e}")),
                Ok(m) => {
                    for e in &m.receivers {
                        if let Ok(b) = std::fs::read(r.dir.join(&e.file)) {
                            let got = hex(&Sha256::digest(&b));
                            if got != e.sha256 {
                                problems.push(format!("{set}/{}: sha256 {got}, its manifest says {}", e.file, e.sha256));
                            }
                        }
                    }
                }
            },
        }
        if let Ok(rd) = std::fs::read_dir(&r.dir) {
            let mut extra: Vec<String> = rd
                .filter_map(|e| e.ok())
                .map(|e| format!("{set}/{}", e.file_name().to_string_lossy()))
                .filter(|r| (r.ends_with(".f32") || r.ends_with("manifest.json")) && !listed.contains(r))
                .collect();
            extra.sort();
            problems.extend(extra.into_iter().map(|r| format!("{r}: not in SHA256SUMS")));
        }
    }
    Ok(problems)
}

/// SHA256SUMS lines for the full set `full`: each run's manifest and every map it names.
pub fn sums_of_full_set(full: &FullSet) -> Result<String, String> {
    let mut out = String::from(
        "# sha256 of the E-Call FDTD channel maps (tools/radio/fdtd869.py), relative to the full set's directory:\n\
         # the four door sets of vigil-ecall link.rs CHANNEL_RUNS (tools/radio/solve_sets.sh).\n\
         # Not in git (14 MB each); the committed extract is fixtures/radio/ecall_channel_extract.json.\n\
         # Written by vigil_ecall_channel --sums; checked by vigil_ecall_channel --check-full.\n",
    );
    for r in &full.runs {
        let (set, dir) = (r.run.dir, &r.dir);
        let manifest: Manifest = serde_json::from_slice(&std::fs::read(dir.join("manifest.json")).map_err(|e| format!("{}: {e}", dir.display()))?)
            .map_err(|e| format!("{}: {e}", dir.display()))?;
        let mut files = vec!["manifest.json".to_string()];
        files.extend(manifest.receivers.iter().map(|r| r.file.clone()));
        for f in files {
            let b = std::fs::read(dir.join(&f)).map_err(|e| format!("{}/{f}: {e}", dir.display()))?;
            out.push_str(&format!("{}  {set}/{f}\n", hex(&Sha256::digest(&b))));
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn diversity_beats_a_fade_that_retries_cannot() {
        // One receiver 6 dB below sensitivity: retries barely help.
        let alone = delivery_probability(&[-124.0], 6);
        assert!(alone < 0.01, "{alone}");
        // A second receiver at a comfortable level delivers.
        let both = delivery_probability(&[-124.0, -105.0], 6);
        assert!(both > 0.999999, "{both}");
    }

    fn one_receiver(apartment: &str, data: Vec<f32>, convergence_db: f64) -> Channel {
        let entry = ReceiverEntry {
            apartment: apartment.into(),
            position_m: [1.0, 1.0, 2.4],
            file: format!("{apartment}.f32"),
            sha256: String::new(),
            shape: [1, 1, data.len()],
            origin_m: [0.0, 0.0],
            convergence_median_db: convergence_db,
        };
        let map = ChannelMap {
            apartment: apartment.into(),
            position_m: entry.position_m,
            origin: entry.origin_m,
            dx: 0.025,
            nx: data.len(),
            ny: 1,
            convergence_db,
            sha256: String::new(),
            data,
            windows: Vec::new(),
        };
        Channel {
            manifest: Manifest {
                dx_m: 0.025,
                heights_m: vec![0.6],
                frequency_hz: 869.225e6,
                receivers: vec![entry],
                inputs: Default::default(),
                radio_inputs: None,
            },
            maps: vec![map],
            dir: PathBuf::from(apartment),
        }
    }

    #[test]
    fn worse_of_keeps_the_lower_path_gain_per_cell() {
        let mut v = one_receiver("apt-1", vec![-60.0, -90.0, -75.0], 0.001);
        let h = one_receiver("apt-1", vec![-70.0, -80.0, -75.0], 0.002);
        v.worse_of(&h).unwrap();
        let got: Vec<f64> = (0..3).map(|i| v.maps[0].pg_db(0, 0.025 * i as f64 + 0.01, 0.01).unwrap()).collect();
        assert_eq!(got, vec![-70.0, -90.0, -75.0]);
        assert_eq!(v.maps[0].convergence_db, 0.002);
        // A partner on another grid, or for another apartment, is refused.
        let mut v = one_receiver("apt-1", vec![-60.0; 3], 0.001);
        assert!(v.worse_of(&one_receiver("apt-1", vec![-60.0; 4], 0.001)).is_err());
        assert!(v.worse_of(&one_receiver("apt-2", vec![-60.0; 3], 0.001)).is_err());
    }

    #[test]
    fn a_pendant_outside_the_receive_filter_is_not_heard_at_any_power() {
        // -60 dBm is 58 dB over the sensitivity: certain inside the filter, nothing outside it.
        assert!(attempt_success_at(&[(-60.0, 1_350.0)]) > 0.999_999);
        assert_eq!(attempt_success_at(&[(-60.0, 1_351.0)]), 0.0);
        assert_eq!(attempt_success_at(&[(-60.0, -2_000.0)]), 0.0);
        assert_eq!(delivery_probability_at(&[(-40.0, 1_738.0)], 25), 0.0, "+2 ppm: never, however often it retries");
        // Inside the filter it is the power-only model.
        assert_eq!(attempt_success_at(&[(-124.0, 0.0), (-105.0, 100.0)]), attempt_success(&[-124.0, -105.0]));
        // Two receivers: the one outside the filter adds nothing, the other carries the pendant.
        let both = delivery_probability_at(&[(-124.0, 0.0), (-105.0, 5_000.0)], 6);
        assert!((both - delivery_probability(&[-124.0], 6)).abs() < 1e-15);
    }

    /// The grid of `synthetic_full_set`'s maps: apt-1 at the wing's origin, every
    /// `EXTRACT_WINDOWS` window on it.
    const NX: usize = 320;
    const NY: usize = 240;
    const DX: f64 = 0.025;
    const ORIGIN: [f64; 2] = [-0.5, -0.5];

    /// Run `k`'s (`CHANNEL_RUNS` order) path gain at height `h`, row `j`, column `i`, dB:
    /// each of the four is the lowest somewhere.
    fn pg(k: usize, h: usize, j: usize, i: usize) -> f32 {
        -40.0 - ((i * 7 + j * 13 + h * 5 + k * 11) % 23) as f32
    }

    /// A full set of the four runs in fdtd869.py's formats, written by the test in a
    /// directory of its own (apt-1's map per run, small synthetic values), with its committed
    /// copies beside it and its sums from `sums_of_full_set`.
    fn synthetic_full_set(name: &str) -> FullSet {
        let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        let base = std::env::temp_dir().join(format!("vigil-ecall-four-{name}-{}-{stamp}", std::process::id()));
        let mut full = FullSet::under(&base);
        full.sums = base.join("SHA256SUMS");
        std::fs::create_dir_all(base.join("committed")).unwrap();
        for (k, r) in full.runs.iter_mut().enumerate() {
            r.committed = base.join("committed").join(format!("{}.manifest.json", r.run.dir));
            std::fs::create_dir_all(&r.dir).unwrap();
            let bytes: Vec<u8> = (0..3).flat_map(|h| (0..NY).flat_map(move |j| (0..NX).flat_map(move |i| pg(k, h, j, i).to_le_bytes()))).collect();
            let file = if r.run.polarisation == Polarisation::CrossPolar { "apt-1.h.f32" } else { "apt-1.f32" };
            std::fs::write(r.dir.join(file), &bytes).unwrap();
            let manifest = serde_json::to_vec_pretty(&serde_json::json!({
                "dxM": DX, "heightsM": [0.15, 0.6, 1.2], "frequencyHz": 869.225e6,
                "receivers": [{"apartment": "apt-1", "positionM": [4.38, 0.12, 2.2], "file": file, "sha256": hex(&Sha256::digest(&bytes)),
                               "shape": [3, NY, NX], "originM": ORIGIN, "convergenceMedianDb": 0.01}],
            }))
            .unwrap();
            std::fs::write(r.dir.join("manifest.json"), &manifest).unwrap();
            std::fs::write(&r.committed, &manifest).unwrap();
        }
        std::fs::write(&full.sums, sums_of_full_set(&full).unwrap()).unwrap();
        full
    }

    /// The extract is the tests' windows of the four door sets, each sha256-linked to its
    /// map's entry in its run's committed manifest. The committed extract is the four door
    /// sets, each linked to its run's committed copy; a synthetic one, linked to other
    /// manifests, is not an extract of the committed runs.
    #[test]
    fn the_extract_is_the_tests_windows_of_the_four_door_sets_sha256_linked_to_their_manifests() {
        let full = synthetic_full_set("extract");
        let x = extract(&full).unwrap();
        let path = full.base.join("extract.json");
        std::fs::write(&path, serde_json::to_vec(&x).unwrap()).unwrap();
        let sets = Channel::load_extract(&path).unwrap();
        // Whether a window at height `h` holds (x, y) (the windows of the en-suite of N-07
        // overlap the earlier ones).
        let held = |h: usize, x: f64, y: f64| EXTRACT_WINDOWS.iter().any(|&(_, _, [cx, cy], wh)| wh == h && (x - cx).abs() <= 0.4 && (y - cy).abs() <= 0.4);
        for (doors, ch, runs) in [("open", &sets.open, [0, 1]), ("closed", &sets.closed, [2, 3])] {
            let m = ch.maps.iter().find(|m| m.apartment == "apt-1").unwrap();
            for (name, _, [x, y], h) in EXTRACT_WINDOWS {
                let (i, j) = m.cell(x, y);
                let want = runs.map(|k| pg(k, h, j as usize, i as usize)).into_iter().fold(f32::INFINITY, f32::min) as f64;
                assert_eq!(m.pg_db(h, x, y), Some(want), "{doors}: {name}");
                // 0.4 m away is still inside; 0.5 m is not in the extract unless another
                // window holds it.
                assert!(m.pg_db(h, x + 0.39, y - 0.39).is_some(), "{name}");
                assert_eq!(m.pg_db(h, x + 0.5, y).is_some(), held(h, x + 0.5, y), "{name}");
                assert!(m.pg_db((h + 1) % 3, x, y).is_none(), "{name}: only the height the test reads");
            }
        }
        // Its sets are linked to the test's own manifests, not the runs' committed copies.
        let e = Channel::load_extract_of_committed_runs(&path).err().expect("not an extract of the committed runs");
        assert!(e.contains("radio-open is linked to") && e.contains("not its run's committed manifest docs/devices/radio_channel/open.manifest.json"), "{e}");
        // A window whose cells were edited no longer matches its sha256.
        let mut edited = x.clone();
        edited.windows[0].pg_db[5] += 0.5;
        std::fs::write(&path, serde_json::to_vec(&edited).unwrap()).unwrap();
        let e = Channel::load_extract(&path).err().expect("an edited window is refused");
        assert!(e.contains("does not match its sha256"), "{e}");
        // An extract of other sets (the two runs solved before the door sets) is refused.
        let mut two = x.clone();
        two.manifests.retain(|m| m.set == "radio-open" || m.set == "radio-open-h");
        two.manifests[0].set = "radio".into();
        two.manifests[1].set = "radio-h".into();
        std::fs::write(&path, serde_json::to_vec(&two).unwrap()).unwrap();
        let e = Channel::load_extract(&path).err().expect("the two-set extract is refused");
        assert!(e.contains("its sets (radio, radio-h) are not the four door sets of CHANNEL_RUNS"), "{e}");
        // The committed extract: the four door sets, each linked to its run's committed copy.
        let committed = Channel::load_extract_of_committed_runs(&repo_root().join(CHANNEL_EXTRACT)).unwrap_or_else(|e| panic!("{e}"));
        for (doors, ch) in [("open", &committed.open), ("closed", &committed.closed)] {
            let m = ch.maps.iter().find(|m| m.apartment == "apt-1").unwrap_or_else(|| panic!("{doors}: apt-1"));
            for (name, _, [x, y], h) in EXTRACT_WINDOWS {
                assert!(m.pg_db(h, x, y).is_some_and(f64::is_finite), "{doors}: {name}");
            }
        }
    }

    /// With the solved four-set named by $VIGIL_ECALL_CHANNEL: every file is pinned and the
    /// committed extract is exactly its windows. Ignored by default: the set is not in git
    /// (tools/radio/SHA256SUMS pins it; tools/radio/solve_sets.sh solves it).
    #[test]
    #[ignore = "needs VIGIL_ECALL_CHANNEL: the solved four-set (tools/radio/solve_sets.sh), which is not in git"]
    fn the_extract_equals_the_full_set_it_was_cut_from() {
        let full = FullSet::named().unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(check_full_set(&full).unwrap(), Vec::<String>::new());
        let path = repo_root().join(CHANNEL_EXTRACT);
        let fresh = extract(&full).unwrap();
        let have: Extract = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        assert_eq!(serde_json::to_value(&fresh.windows).unwrap(), serde_json::to_value(&have.windows).unwrap());
    }

    /// The committed runs repeat from the repository alone: each of `CHANNEL_RUNS`' committed
    /// manifests is its run's (door state and polarisation), every input it names is a file of
    /// the repository with that sha256 (the record and its fingerprints file), the record is the
    /// one its radioInputs name (its sha256 the layout fingerprint), the fingerprints file is the
    /// record's own (`check_record`), and the wing file the record names as its source
    /// regenerates the record byte for byte (`record_from_wing`). The wing file's own bytes may
    /// have changed since elsewhere (an apartment's care places): its geometry may not.
    #[test]
    fn the_committed_runs_repeat_from_the_repository() {
        use crate::radio_inputs::{check_record, fingerprints_path, record_from_wing};
        let root = repo_root();
        let read = |rel: &str| std::fs::read(root.join(rel)).unwrap_or_else(|e| panic!("{rel}: {e}"));
        for run in CHANNEL_RUNS {
            let m: serde_json::Value = serde_json::from_slice(&read(run.committed)).unwrap_or_else(|e| panic!("{}: {e}", run.committed));
            let ri = &m["radioInputs"];
            assert_eq!(ri["interiorDoors"].as_str(), Some(run.doors.as_str()), "{}", run.committed);
            assert_eq!(Polarisation::of_manifest(&m), Ok(run.polarisation), "{}", run.committed);
            let inputs = m["inputs"].as_object().unwrap_or_else(|| panic!("{}: no inputs", run.committed));
            let record_path = ri["file"].as_str().unwrap();
            let side = fingerprints_path(Path::new(record_path)).to_string_lossy().into_owned();
            assert_eq!(inputs.keys().map(String::as_str).collect::<Vec<_>>(), vec![record_path, side.as_str()], "{}", run.committed);
            for (rel, sha) in inputs {
                assert_eq!(Some(hex(&Sha256::digest(read(rel)))).as_deref(), sha.as_str(), "{}: {rel}", run.committed);
            }
            let record = read(record_path);
            assert_eq!(Some(hex(&Sha256::digest(&record))).as_deref(), ri["layoutFingerprint"].as_str(), "{record_path}");
            check_record(&record, &read(&side)).unwrap_or_else(|e| panic!("{record_path}: {e}"));
            let source = ri["source"]["recording"].as_str().unwrap();
            let again = record_from_wing(&read(source), run.doors).unwrap_or_else(|e| panic!("{source}: {e}"));
            assert!(again.canonical_bytes() == record, "{source} no longer makes {record_path} (interior doors {})", run.doors.as_str());
        }
    }

    /// A night reads only the full set $VIGIL_ECALL_CHANNEL names, after its reader's guard
    /// and with every file pinned, and records the sums that pinned it.
    #[test]
    fn a_night_reads_only_the_named_full_set_and_records_which() {
        let e = FullSet::named_from(None).unwrap_err();
        assert!(e.starts_with("VIGIL_ECALL_CHANNEL is not set") && e.contains("radio-open, radio-open-h, radio-closed, radio-closed-h"), "{e}");
        // A directory holding the two runs solved before the door sets is not the full set.
        let dir = std::env::temp_dir().join(format!("vigil-ecall-notaset-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("radio")).unwrap();
        let e = FullSet::named_from(Some(dir.clone())).unwrap_err();
        assert!(e.contains("not the four door sets: no radio-open (interior doors open, Vertical), no radio-open-h"), "{e}");
        // The four runs present, but not the files this checkout's sums pin (the solved maps).
        let full = synthetic_full_set("night");
        let committed = FullSet { sums: repo_root().join(CHANNEL_SUMS), ..full.clone() };
        let e = Channel::load_full(&committed, |_| Ok(())).err().expect("other files than the committed sums pin are refused");
        assert!(e.contains("not the full set") && e.contains("radio-open/manifest.json: sha256 ") && e.contains("SHA256SUMS says"), "{e}");
        // The guard runs first: its refusal is the load's.
        let e = Channel::load_full(&full, |_| Err("refused by the guard".to_string())).err().expect("refused");
        assert_eq!(e, "refused by the guard");
        // Pinned: each door state's two polarisations combined.
        let sets = Channel::load_full(&full, |f| if f == &full { Ok(()) } else { Err("another set".into()) }).unwrap();
        let (open, closed) = (&sets.open.maps[0], &sets.closed.maps[0]);
        let (x, y) = (ORIGIN[0] + 100.5 * DX, ORIGIN[1] + 50.5 * DX);
        assert_eq!(open.pg_db(1, x, y), Some(pg(0, 1, 50, 100).min(pg(1, 1, 50, 100)) as f64));
        assert_eq!(closed.pg_db(1, x, y), Some(pg(2, 1, 50, 100).min(pg(3, 1, 50, 100)) as f64));
        // The full set's provenance names the SHA256SUMS that pinned it, not the directory.
        let p = ChannelSource::Full(full.base.clone()).provenance().unwrap();
        assert_eq!(p["source"].as_str(), Some("full"));
        assert!(p.get("dir").is_none() && p["sumsSha256"].as_str().is_some_and(|s| s.len() == 64));
    }

    #[test]
    fn a_layout_the_maps_were_not_solved_on_is_refused_naming_both_sha256() {
        use std::io::Write as _;
        // The two runs solved before records (and before the door sets): their manifests keep
        // the older rule, the layout input's sha256.
        for committed in ["docs/devices/radio_channel_manifest.json", "docs/devices/radio_channel_manifest_h.json"] {
            let m: Manifest = serde_json::from_slice(&std::fs::read(repo_root().join(committed)).unwrap()).unwrap();
            let want = m.inputs.get("web/public/recordings/wing_night.json").expect("the run records its layout").clone();
            assert_eq!(want, "d234ffaa88d0b14f29d5d80dd481ae8e7f1c94790606853aad88ffe661e55b9e", "{committed}");
            // Another night's layout (the site's current wing_night.json.gz) is refused, both sha256 named.
            let other = std::fs::read(repo_root().join("web/public/recordings/wing_night.json.gz")).unwrap();
            let e = m.check_layout(&other).unwrap_err();
            assert!(e.contains(&want) && e.contains(&hex(&Sha256::digest(&other))), "{e}");
            // A file whose bytes hash to the recorded input passes, plain or gzipped.
            let fake = Manifest { inputs: [("web/public/recordings/wing_night.json".to_string(), hex(&Sha256::digest(b"{}")))].into(), ..m.clone() };
            assert!(fake.check_layout(b"{}").is_ok());
            let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
            gz.write_all(b"{}").unwrap();
            assert!(fake.check_layout(&gz.finish().unwrap()).is_ok());
            assert!(fake.check_layout(b"{ }").is_err());
        }
        let none = Manifest { inputs: Default::default(), ..one_receiver("apt-1", vec![0.0], 0.0).manifest };
        assert!(none.check_layout(b"{}").unwrap_err().contains("no layout input"));
    }

    /// The decided wing's committed layout record, and its JSON.
    fn wing_fixture() -> (Vec<u8>, serde_json::Value) {
        let bytes = std::fs::read(repo_root().join("fixtures/wing/layout.json")).unwrap();
        let json = serde_json::from_slice(&bytes).unwrap();
        (bytes, json)
    }

    /// A manifest as fdtd869.py writes one for a run from `r`: its radioInputs, and its inputs
    /// the record and its fingerprints file.
    fn manifest_of_record(r: &crate::radio_inputs::RadioInputs) -> Manifest {
        let file = format!("docs/devices/radio_channel/radio_inputs.{}.json", r.interior_doors.as_str());
        serde_json::from_value(serde_json::json!({
            "dxM": 0.025, "heightsM": [0.6], "frequencyHz": 869.225e6, "receivers": [],
            "inputs": {file.clone(): r.fingerprint(), format!("{file}.fingerprints.json"): "the sidecar's sha256"},
            "radioInputs": {"file": file, "sha256": r.fingerprint(), "layoutFingerprint": r.fingerprint(),
                            "apartmentFingerprints": r.apartment_fingerprints(), "interiorDoors": r.interior_doors,
                            "source": {"recording": "fixtures/wing/layout.json", "sha256": "the wing file's", "command": "vigil_radio_inputs"}},
        }))
        .unwrap()
    }

    /// The care places an apartment's installer enters (CAREHOME's WingApartment.places,
    /// ApartmentPlaces): not geometry the radio reads. Both variants come from the committed
    /// fixture, whichever it is: every apartment's places removed, and then one set added per
    /// apartment. Their files differ; their records, both door sets, are the committed
    /// fixture's byte for byte, and a manifest of a run from that record takes all three.
    #[test]
    fn a_wings_care_places_change_its_file_not_its_record_or_the_layout_check() {
        use crate::radio_inputs::{record_from_wing, InteriorDoors};
        let (committed, json) = wing_fixture();
        let mut without = json.clone();
        for a in without["apartments"].as_array_mut().unwrap() {
            a.as_object_mut().unwrap().remove("places");
        }
        let mut with = without.clone();
        for a in with["apartments"].as_array_mut().unwrap() {
            let (dock, door, bed) = (a["dock"].clone(), a["door"].clone(), a["bed"].clone());
            a["places"] = serde_json::json!({"dock": [dock[0], dock[1], 0.0], "waitPoint": door, "aidBedside": bed,
                                             "standUp": bed, "aidParkedYaw": 0.0});
        }
        let without = serde_json::to_vec_pretty(&without).unwrap();
        let with = serde_json::to_vec_pretty(&with).unwrap();
        assert_ne!(hex(&Sha256::digest(&without)), hex(&Sha256::digest(&with)));
        for doors in [InteriorDoors::Open, InteriorDoors::Closed] {
            let r = record_from_wing(&committed, doors).unwrap();
            for (what, wing) in [("without places", &without), ("with places", &with)] {
                let other = record_from_wing(wing, doors).unwrap();
                assert_eq!(other.canonical_bytes(), r.canonical_bytes(), "{what}, {doors:?}");
                assert_eq!(other.fingerprint(), r.fingerprint(), "{what}, {doors:?}");
            }
            let m = manifest_of_record(&r);
            for wing in [&committed, &without, &with] {
                assert_eq!(m.check_layout(wing), Ok(()), "{doors:?}");
            }
        }
    }

    /// A millimetre of geometry the solver reads is another layout: a wall's end moved 1 mm, or
    /// an apartment's origin (and so its receiver) moved 1 mm. Its fingerprint differs, and a
    /// manifest of a run from the committed record refuses it, naming both fingerprints.
    #[test]
    fn a_millimetre_of_geometry_is_refused_naming_both_fingerprints() {
        use crate::radio_inputs::{record_from_wing, InteriorDoors};
        let (committed, json) = wing_fixture();
        let r = record_from_wing(&committed, InteriorDoors::Closed).unwrap();
        let m = manifest_of_record(&r);
        let mut wall = json.clone();
        let x = wall["layout"]["walls"][0]["a"][0].as_f64().unwrap();
        wall["layout"]["walls"][0]["a"][0] = (x + 0.001).into();
        let mut origin = json.clone();
        let x = origin["apartments"][0]["origin"][0].as_f64().unwrap();
        origin["apartments"][0]["origin"][0] = (x + 0.001).into();
        for (what, v) in [("a wall's end", wall), ("an apartment's origin", origin)] {
            let bytes = serde_json::to_vec(&v).unwrap();
            let other = record_from_wing(&bytes, InteriorDoors::Closed).unwrap().fingerprint();
            assert_ne!(other, r.fingerprint(), "{what}");
            let e = m.check_layout(&bytes).unwrap_err();
            assert!(e.contains(&other) && e.contains(&r.fingerprint()) && e.contains("interior doors closed"), "{what}: {e}");
        }
        // Bytes that are no wing are refused too.
        assert!(m.check_layout(b"{}").unwrap_err().contains("not a wing file"));
    }

    #[test]
    fn the_full_set_check_names_the_file_that_is_missing_or_differs() {
        let full = synthetic_full_set("sums");
        assert_eq!(check_full_set(&full).unwrap(), Vec::<String>::new());
        // A map changed: its sums line and its manifest's sha256 both say so.
        let map = full.runs[0].dir.join("apt-1.f32");
        let mut b = std::fs::read(&map).unwrap();
        b[0] ^= 1;
        std::fs::write(&map, &b).unwrap();
        // A file not listed, and a listed one gone.
        std::fs::write(full.runs[1].dir.join("apt-3.h.f32"), [0u8; 4]).unwrap();
        std::fs::rename(full.runs[2].dir.join("apt-1.f32"), full.base.join("apt-1.f32.moved")).unwrap();
        // A run's manifest that is not its committed copy, and a committed copy not in the checkout.
        std::fs::write(&full.runs[3].committed, b"{}").unwrap();
        let mut absent = full.clone();
        absent.runs[1].committed = full.base.join("committed/absent.manifest.json");
        let p = check_full_set(&absent).unwrap();
        let has = |want: &dyn Fn(&str) -> bool| p.iter().any(|l| want(l));
        assert!(has(&|l| l.starts_with("radio-open/apt-1.f32: sha256 ") && l.contains("SHA256SUMS says")), "{p:?}");
        assert!(has(&|l| l.starts_with("radio-open/apt-1.f32: sha256 ") && l.contains("its manifest says")), "{p:?}");
        assert!(has(&|l| l == "radio-open-h/apt-3.h.f32: not in SHA256SUMS"), "{p:?}");
        assert!(has(&|l| l.starts_with("radio-closed/apt-1.f32: missing")), "{p:?}");
        assert!(has(&|l| l == format!("radio-closed-h/manifest.json: not the committed {}", full.runs[3].committed.display())), "{p:?}");
        assert!(
            has(&|l| l.contains("absent.manifest.json: the committed copy of radio-open-h/manifest.json is not in the checkout, so the run is not pinned")),
            "{p:?}"
        );
        // Sums that pin other runs are refused whole, as the two runs solved before the door sets.
        let two = full.base.join("SHA256SUMS.two-set");
        std::fs::write(&two, format!("{}  radio/apt-1.f32\n{}  radio-h/apt-1.h.f32\n", "0".repeat(64), "0".repeat(64))).unwrap();
        let e = check_full_set(&FullSet { sums: two, ..full.clone() }).unwrap_err();
        assert!(e.contains("it pins the runs radio, radio-h, not the four door sets (radio-open, radio-open-h, radio-closed, radio-closed-h)"), "{e}");
        // The committed sums pin the four door sets, every receiver's map and each run's manifest:
        // against the synthetic set each of its files differs or is missing.
        let p = check_full_set(&FullSet { sums: repo_root().join(CHANNEL_SUMS), ..full }).unwrap_or_else(|e| panic!("{e}"));
        for run in CHANNEL_RUNS {
            let tag = if run.polarisation == Polarisation::CrossPolar { ".h" } else { "" };
            for n in 1..=8 {
                let f = format!("{}/apt-{n}{tag}.f32", run.dir);
                assert!(p.iter().any(|l| l.starts_with(&format!("{f}: "))), "{f} is not pinned: {p:?}");
            }
            assert!(p.iter().any(|l| l.starts_with(&format!("{}/manifest.json: sha256 ", run.dir))), "{p:?}");
        }
    }
}
