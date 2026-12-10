//! The resident's E-Call pendant in the World (docs/devices/ECALL.md, "In the World").
//!
//! The simulator makes the physics: the press, each unit's reference error
//! (its TCXO's datasheet terms) and the radio link from the pendant to its
//! apartment's receiver. The product does everything else:
//! - the pendant's state machine and its frames, the same bytes the firmware
//!   sends (vigil-ecall `pendant`, `frame`): the burst and slow retries, the
//!   acknowledgement, the give-up, the supervision check-ins, and the carrier
//!   correction it takes from an acknowledgement;
//! - the link budget (vigil-ecall `link`, `radio`): DEVICES' full-wave channel
//!   maps of the wing and the CC1312R's bit errors;
//! - the per-unit carrier calibration (vigil-ecall `calibration`, ledger N-08):
//!   each unit's factory record, the dock's measurement at pairing, and the
//!   receiver's tracking of the pendant from the modem's DEMMAFC0 readings with
//!   its corrections in the acknowledgements;
//! - the receiver modem's messages on the RCU's UART (vigil-ecall `modem`), read
//!   by the RCU's bridge (vigil-nodes `ecall_modem`: `Bridge::push`,
//!   `modem_reset`, `handle`, `supervise`) against the receiver and its radio's
//!   calibration (vigil-ecall `EcallService`). The World hands the bridge's
//!   events to the care rules over its product bus, as the bridge's care
//!   worker does on the RCU.
//!
//! The modem itself (code/firmware/ecall) is C: the World plays its radio
//! front end with the link codec it implements. It reads DEMMAFC0 after every
//! packet it hears (`RxFrameAfc`: the two carriers' difference as
//! `calibration::demmafc0_reading` gives it, with the assumed noise), stamps
//! it with its millisecond clock (which runs from the receiver's TCXO), and
//! runs on the radio setting the bridge gives it (`Radio`, answered with
//! `RadioSet`). Its own guard (ecall_guard.c: ack deadline, duty cycle, one
//! transmission at a time) is not run. The World answers every frame in zero
//! time, so the 20 ms ack deadline always holds, and the receiver keeps its
//! own duty cycle.

use crate::world::{doors_at_rest, AptSetup, ResidentNow};
use rand::{Rng, SeedableRng};
use rand_chacha::ChaCha8Rng;
use std::path::PathBuf;
use std::sync::{mpsc, Arc};
use vigil_contract::door::{varied_leaf, DOOR_CLOSED_RAD, DOOR_OPEN_RAD};
use vigil_contract::{ChannelSet, DoorFrame, EnsuiteDoor, Layout, PendantAttempt, PendantLoss, PendantPress, Posture, WingApartment};
use vigil_ecall::calibration::{
    carrier_hz, correction_for_ppm, demmafc0_reading, DockResult, RadioSetting, DEMMAFC0_NOISE_LSB, DOCK_FRAMES, FACTORY_ACCURACY_PPM,
    PAIRING_RX_BW_HZ, PAIRING_RX_BW_SETTING,
};
use vigil_ecall::frame::{Ack, Frame, Kind, ACK_BODY_BYTES, AIR_BYTES};
use vigil_ecall::link::{repo_root, Channel, ChannelRun, DoorSets, FullSet, CHANNEL_EXTRACT, CHANNEL_RUNS};
use vigil_ecall::modem::{Bridge, Deframer, Message, PROTOCOL};
use vigil_ecall::pendant::{Action, Pendant, SUPERVISION_S};
use vigil_ecall::radio::{airtime_s, frame_success, inside_filter, offset_limit_for_hz, TxPower, RX_BW_HZ, SENSITIVITY_DBM};
use vigil_ecall::radio_inputs::{check_channel_manifest_set, check_layout, InteriorDoors, RadioInputs};
use vigil_ecall::receiver::{ECallEvent, Pairing};
use vigil_ecall::service::{EcallNode, EcallRep, EcallReq, EcallService, RadioReq};
use vigil_ecall::units::{calibration_rng, normal};
/// The units' TCXO terms and their draw are vigil-ecall's (units.rs), the one
/// draw the World and DEVICES' 200 000-pair coverage run share.
pub use vigil_ecall::units::{draw_units, UnitTerms, Units, UNIT_SEED};
use vigil_nodes::ecall_modem::{self, EcallLink, Outcome, TICK_S};

/// The pendant's transmit power [D]: +10 dBm, within the band's 10 mW e.r.p.
/// whatever its antenna (+14 dBm needs the body-worn antenna measured, ECALL.md).
pub const PENDANT_TX: TxPower = TxPower::Dbm10;
/// The receiver modem's, for its acknowledgements: +10 dBm, as its radio
/// configuration sets it (code/firmware/ecall/README.md).
pub const MODEM_TX: TxPower = TxPower::Dbm10;
/// Loss of the body-worn antenna, dB [D]: 10 dB, the largest of the 0, 5 and
/// 10 dB DEVICES' coverage sweeps. It is not computed full-wave (no tissue
/// model, ECALL.md "What is not modelled yet").
pub const BODY_LOSS_DB: f64 = 10.0;
/// The cell voltage the pairing reports as low [D: vigil-ecall's own tests'
/// value; the cell is not chosen, DS pending]. The pendant's cell is vigil-ecall's
/// 3.0 V, so nothing here reports it.
pub const LOW_BATTERY_VOLTS: f64 = 2.6;
/// Each unit's terms and the pairing key come from the apartment's seed plus
/// `UNIT_SEED` (`draw_units`), the factory records and the modem's DEMMAFC0
/// noise from the pair's calibration stream (`units::calibration_rng`), and the
/// link's bit errors from the seed plus this [D].
pub const BIT_ERROR_SEED: u64 = 21;
/// The units' age at the fitting, years from their reflow: N-08's year-1 case
/// (ECALL.md "Frequency calibration": the TCXO ages ±1.5 ppm in year 1 and
/// ±5 ppm by 10 years). It is held over the night: at the year-1 rate a unit
/// ages 3.6 Hz a day (calibration.rs).
pub const UNIT_AGE_YEARS: f64 = 1.0;
/// The pendant is paired at its dock this long before it is worn [D]: its
/// `DOCK_FRAMES` check-ins at the dock and half a period, so the dock's last
/// check-in is 5 min before the fitting.
pub const DOCK_LEAD_S: f64 = (DOCK_FRAMES as f64 + 0.5) * SUPERVISION_S;

/// Apartment `number`'s pendant id [D]: vigil-ecall has no numbering scheme
/// (an id comes with its pairing); site 1 in the high half, the apartment in the low.
pub fn pendant_id(number: u32) -> u32 {
    0x0101_0000 | number
}

/// A unit's factory record, fractFreq steps: its carrier measured after reflow
/// with `FACTORY_ACCURACY_PPM` (uniform within it [D]) and the correction that
/// removes it, as vigil-ecall's pair draw takes it (units.rs `calibrated_pair`).
fn factory_steps(unit: &UnitTerms, rng: &mut impl Rng) -> i32 {
    correction_for_ppm(unit.reflow_ppm + rng.gen_range(-FACTORY_ACCURACY_PPM..=FACTORY_ACCURACY_PPM))
}

/// The receive filter a modem setting runs, Hz: the PHY's own (0) or the dock's
/// wide one (`PAIRING_RX_BW_SETTING`); the World models no other.
fn rx_bw_hz(setting: &RadioSetting) -> f64 {
    match setting.rx_bw {
        0 => RX_BW_HZ,
        PAIRING_RX_BW_SETTING => PAIRING_RX_BW_HZ,
        other => panic!("the modem was set to receive filter {other}, which the World does not model"),
    }
}

/// How the pair was calibrated before the night (calibration.rs, ledger N-08).
#[derive(Clone, Copy, Debug, PartialEq)]
#[derive(serde::Serialize, serde::Deserialize)]
pub struct Calibration {
    /// Each unit's factory record, fractFreq steps (the receiver's is what
    /// `ecall-node --radio` holds at install).
    pub pendant_factory_steps: i32,
    pub receiver_factory_steps: i32,
    /// The pendant's carrier minus the receiver's on the factory records alone, Hz.
    pub factory_offset_hz: f64,
    /// The dock's measurement at pairing (`DockCalibration`, through `EcallService`).
    pub dock: DockResult,
    /// The pair's offset once the dock's correction is in the pendant, Hz.
    pub docked_offset_hz: f64,
}

/// The en-suite door of an apartment, from the angle of its varied leaf
/// (vigil-contract `door::varied_leaf`: the one leaf without a rest angle) in
/// `doors`: the one place that names which door selects the E-Call channel set
/// (`channel_set`). At the leaf's closed angle (`DOOR_CLOSED_RAD`) the door is
/// Closed, at its open angle (`DOOR_OPEN_RAD`, square to its wall) Open, and
/// anywhere between PartOpen: the two angles the closed and the open sets are
/// solved at (vigil-ecall `radio_inputs::leaf_angle`). An apartment without a
/// varied leaf has its en-suite doorway open in both sets: Open. None when
/// `doors` holds no angle for the leaf.
///
/// `layout` is one apartment's own (vigil-contract `door::apartment_of`: ""), as
/// the World holds it. `doors` are the leaves at their angles: `AptNow::doors`
/// at a step, or `world::doors_at_rest` where nobody has moved them.
pub fn ensuite_door_state(layout: &Layout, doors: &[DoorFrame]) -> Option<EnsuiteDoor> {
    // World::new refuses a layout with more than one varied leaf (door::check_leaves).
    let Some(leaf) = varied_leaf(layout, "").unwrap_or_else(|e| panic!("{e}")) else {
        return Some(EnsuiteDoor::Open);
    };
    let a = doors.iter().find(|d| d.id == leaf.id)?.open_rad;
    Some(if a <= DOOR_CLOSED_RAD {
        EnsuiteDoor::Closed
    } else if a >= DOOR_OPEN_RAD {
        EnsuiteDoor::Open
    } else {
        EnsuiteDoor::PartOpen
    })
}

/// The channel set an en-suite door selects (ECALL.md "In the World"): open, the
/// open set; closed, the closed set; part-open, the per-cell worse of the two [D]
/// (`DoorSets::per_cell_worse`). The other apartments' leaves are as the chosen
/// set solved them [D].
pub fn channel_set(door: EnsuiteDoor) -> ChannelSet {
    match door {
        EnsuiteDoor::Open => ChannelSet::Open,
        EnsuiteDoor::Closed => ChannelSet::Closed,
        EnsuiteDoor::PartOpen => ChannelSet::PerCellWorse,
    }
}

/// The layout guard on DEVICES' channel maps (#154: B32 records the
/// fingerprint, B33 compares it): maps solved on another layout than the
/// World's are never used. `wing` is the wing's layout (every apartment's
/// elements prefixed "apt-N/") and `apartments` its placements, as in
/// WingRecording. First the layout itself (vigil-ecall `check_layout`, which
/// `RadioInputs::from_layout` needs); then each of the full set's four runs
/// (vigil-ecall `CHANNEL_RUNS`) must be the one solved for this wing, its
/// interior-door state and its polarisation (`check_channel_set`: the manifest's
/// layout fingerprint is `RadioInputs::from_layout(wing, apartments,
/// doors).fingerprint()`, it was solved at the radio's carrier, and its tag and
/// source axis are the run's). Every refused run is named. Each run's
/// committed-copy pin and its maps' sha256 come after this, in vigil-ecall
/// `Channel::load_full`, before any map is read.
pub fn check_runs(full: &FullSet, wing: &Layout, apartments: &[WingApartment]) -> Result<(), String> {
    check_runs_at(full.runs.iter().map(|r| (r.run, r.dir.join("manifest.json"))), wing, apartments)
}

/// The same layout guard on the committed extract: each of `CHANNEL_RUNS`'
/// committed manifests (docs/devices/radio_channel/<set>.manifest.json), the
/// manifests the extract's windows are sha256-linked to (vigil-ecall
/// `Channel::load_extract_of_committed_runs` refuses an extract linked to any
/// other), must be the
/// run solved for this wing, its interior-door state and its polarisation.
pub fn check_extract_runs(wing: &Layout, apartments: &[WingApartment]) -> Result<(), String> {
    let root = repo_root();
    check_runs_at(CHANNEL_RUNS.iter().map(|r| (*r, root.join(r.committed))), wing, apartments)
}

/// `check_runs` on each run's manifest file.
fn check_runs_at(runs: impl Iterator<Item = (ChannelRun, PathBuf)>, wing: &Layout, apartments: &[WingApartment]) -> Result<(), String> {
    check_layout(wing).map_err(|e| format!("the World's wing is refused, so no E-Call channel map is read: {e}"))?;
    let open = RadioInputs::from_layout(wing, apartments, InteriorDoors::Open);
    let closed = RadioInputs::from_layout(wing, apartments, InteriorDoors::Closed);
    let refused: Vec<String> = runs
        .filter_map(|(run, manifest)| {
            let inputs = match run.doors {
                InteriorDoors::Open => &open,
                InteriorDoors::Closed => &closed,
            };
            check_channel_manifest_set(&manifest, inputs, run.polarisation).err().map(|e| format!("[{}] {e}", run.dir))
        })
        .collect();
    if refused.is_empty() {
        return Ok(());
    }
    Err(format!(
        "DEVICES' E-Call channel maps are refused, so none is loaded: {} of the 4 runs were not solved for this wing. {}",
        refused.len(),
        refused.join(" ")
    ))
}

/// DEVICES' full-wave channel of the wing (tools/radio/fdtd869.py): the path
/// gain from a 2.5 cm pendant position, at three heights, to each apartment's
/// receiver, the worse of the receiver's two polarisations per cell
/// (`Channel::worse_of`, as the coverage tool and the website take it [D]), in
/// each door set: solved with every apartment's varied leaf closed and with it
/// open (vigil-ecall `CHANNEL_RUNS`), and their per-cell worse
/// (`DoorSets::per_cell_worse`). A transmission reads the set its apartment's
/// en-suite door selects at its own step (`ensuite_door_state`, `channel_set`).
///
/// It comes in only through the layout guard: from the full set
/// `$VIGIL_ECALL_CHANNEL` names (`load_for_night`, `check_runs`; the unit tests give it a
/// synthetic one), or from the committed extract the tests read (`extract`,
/// `check_extract_runs`).
pub struct EcallChannel {
    open: Channel,
    closed: Channel,
    worse: Channel,
}

impl EcallChannel {
    /// A night's maps: the full set `$VIGIL_ECALL_CHANNEL` names, through the
    /// layout guard for `wing` and its `apartments` (`check_runs`), every file
    /// pinned (vigil-ecall `Channel::load_for_night`).
    pub fn load_for_night(wing: &Layout, apartments: &[WingApartment]) -> Result<EcallChannel, String> {
        let (sets, _source) = Channel::load_for_night(|full| check_runs(full, wing, apartments))?;
        EcallChannel::of(sets)
    }

    /// The full set `full` (a test's synthetic one), as `load_for_night` takes it.
    #[cfg(test)]
    fn load(full: &FullSet, wing: &Layout, apartments: &[WingApartment]) -> Result<EcallChannel, String> {
        EcallChannel::of(Channel::load_full(full, |f| check_runs(f, wing, apartments))?)
    }

    fn of(sets: DoorSets) -> Result<EcallChannel, String> {
        let worse = sets.per_cell_worse()?;
        Ok(EcallChannel { open: sets.open, closed: sets.closed, worse })
    }

    /// The committed extract, fixtures/radio/ecall_channel_extract.json, which
    /// the tests read: only the windows they use, of the four door sets. It is
    /// held to `wing` and its `apartments` through the committed manifests its
    /// windows are linked to (`check_extract_runs`), then read by vigil-ecall's
    /// reader (`Channel::load_extract_of_committed_runs`: every set linked to its
    /// run's committed manifest, every window's map and cells against it and their
    /// sha256).
    pub fn extract(wing: &Layout, apartments: &[WingApartment]) -> Result<EcallChannel, String> {
        let path = repo_root().join(CHANNEL_EXTRACT);
        check_extract_runs(wing, apartments).map_err(|e| format!("the committed extract {} is refused: {e}", path.display()))?;
        EcallChannel::of(Channel::load_extract_of_committed_runs(&path).map_err(|e| format!("the committed extract is refused: {e}"))?)
    }

    fn set(&self, set: ChannelSet) -> &Channel {
        match set {
            ChannelSet::Open => &self.open,
            ChannelSet::Closed => &self.closed,
            ChannelSet::PerCellWorse => &self.worse,
        }
    }

    fn map(&self, set: ChannelSet, apartment: &str) -> Option<&vigil_ecall::link::ChannelMap> {
        self.set(set).maps.iter().find(|m| m.apartment == apartment)
    }

    /// The solved heights nearest `z`: (its index, the height), m. Every set has
    /// the same heights (`Channel::worse_of` refuses another grid).
    pub fn height_for(&self, z: f64) -> (usize, f64) {
        let hs = &self.open.manifest.heights_m;
        let i = (0..hs.len()).min_by(|&a, &b| (hs[a] - z).abs().total_cmp(&(hs[b] - z).abs())).expect("the maps have heights");
        (i, hs[i])
    }

    /// Path gain in channel set `set` from a pendant at `wing` (x, y, z; the
    /// nearest solved height) to `apartment`'s receiver, dB; None outside the
    /// solved grid.
    pub fn path_gain_db(&self, set: ChannelSet, apartment: &str, wing: [f64; 3]) -> Option<f64> {
        let (h, _) = self.height_for(wing[2]);
        self.map(set, apartment)?.pg_db(h, wing[0], wing[1])
    }

    /// `apartment`'s receiver antenna, wing frame, m: the same in every set
    /// (`Channel::worse_of` refuses another receiver position).
    pub fn receiver_m(&self, apartment: &str) -> Option<[f64; 3]> {
        self.map(ChannelSet::Open, apartment).map(|m| m.position_m)
    }
}

/// How the pendant is installed in an apartment.
#[derive(Clone)]
pub struct PendantInstall {
    /// The wing's channel, loaded once and shared by every apartment.
    pub channel: Arc<EcallChannel>,
    /// The apartment's placement in the wing, as the wing recording gives it
    /// (`WingApartment` origin and yaw_rad; vigil-wing `Placement`): wing =
    /// origin + R(yaw) · apartment.
    pub origin: [f32; 2],
    pub yaw_rad: f32,
    /// The body-worn antenna's loss, dB (`BODY_LOSS_DB`).
    pub body_loss_db: f64,
}

/// The link from where the pendant is now to its apartment's receiver.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Budget {
    /// The pendant (the chest point of the torso model) and the receiver
    /// antenna, apartment frame, and the distance between them, m.
    pub pendant_m: [f64; 3],
    pub receiver_m: [f64; 3],
    pub distance_m: f64,
    /// The en-suite door's state (None: the World holds none, as at the dock),
    /// and the channel set the path gain is read from (`channel_set`).
    pub ensuite_door: Option<EnsuiteDoor>,
    pub channel_set: ChannelSet,
    /// The solved height the path gain is read at (the nearest to the chest), m.
    pub map_height_m: f64,
    /// Path gain in that set (walls, floors and door leaves in it), dB.
    pub path_gain_db: f64,
    pub body_loss_db: f64,
    /// At the receiver, dBm, and its margin over the CC1312R's sensitivity, dB.
    pub rx_dbm: f64,
    pub margin_db: f64,
    /// The acknowledgement at the pendant, dBm (the same path, reciprocal).
    pub ack_rx_dbm: f64,
    /// Probability that one transmission's frame, and one acknowledgement, arrive without a bit error.
    pub frame_success: f64,
    pub ack_success: f64,
    /// The pendant's carrier minus the one the modem runs on (`WornPendant::offset_hz`),
    /// and the most the modem's receive filter holds (TI SWRA682 eq. 2), Hz.
    pub offset_hz: f64,
    pub offset_limit_hz: f64,
}

impl Budget {
    pub fn inside_filter(&self) -> bool {
        self.offset_hz.abs() <= self.offset_limit_hz
    }
}

/// One frame the pendant put on air: the bytes after the sync word, as the
/// modem hands them to the Pi when it hears them.
#[derive(Clone, Debug, PartialEq)]
#[derive(serde::Serialize, serde::Deserialize)]
pub struct AirFrame {
    pub t: f64,
    pub frame: Frame,
    pub bytes: Vec<u8>,
}

/// Where the pendant is when it transmits.
#[derive(Clone, Copy)]
enum At<'a> {
    /// On its dock, being paired (`WornPendant::fit`).
    Dock,
    /// Worn by the resident, the en-suite door as the World has it at this step.
    Worn(&'a ResidentNow<'a>, EnsuiteDoor),
}

/// What the modem reads from the bridge on its UART, in order.
enum ToModem {
    /// An acknowledgement to transmit at once.
    Ack(Vec<u8>),
    /// The radio setting to run on.
    Radio(RadioSetting),
}

/// The resident's pendant, its apartment's receiver modem and the RCU's E-Call
/// bridge and receiver (World::fit_pendant).
pub struct WornPendant {
    apartment: String,
    origin: [f64; 2],
    yaw: f64,
    channel: Arc<EcallChannel>,
    body_loss_db: f64,
    pairing: Pairing,
    units: Units,
    pendant: Pendant,
    /// The RCU: the bridge reading the modem's UART, the receiver and its radio's
    /// calibration it asks, its events for the care rules, and the modem reading
    /// what the bridge writes back.
    bridge: Bridge,
    receiver: EcallService,
    to_care: mpsc::Sender<Vec<ECallEvent>>,
    from_bridge: mpsc::Receiver<Vec<ECallEvent>>,
    modem_reads: Deframer,
    /// The setting the modem's radio runs on: the last `Radio` the bridge gave it.
    radio: RadioSetting,
    /// The pendant on its dock: the chest point it is read at (`dock`), and the
    /// en-suite door then, as the World has it at rest (None: no state).
    dock_m: [f64; 3],
    dock_door: Option<EnsuiteDoor>,
    /// The modem's reset (its `rx_ms` clock counts from here), and the bridge's next supervision tick.
    t_reset: f64,
    next_tick_t: f64,
    bit_errors: ChaCha8Rng,
    /// The pair's calibration stream (`units::calibration_rng`): the two factory
    /// records, then the noise of each DEMMAFC0 reading.
    calibration_draws: ChaCha8Rng,
    calibration: Option<Calibration>,
    presses: Vec<PendantPress>,
    on_air: Vec<AirFrame>,
}

/// Everything a `WornPendant` has become, for the simulator's checkpoint: the
/// pendant, the RCU's bridge, receiver and modem reader, the radio setting,
/// the clocks, both noise streams, the calibration, the presses and every
/// frame put on air. The events queued for the care rules are carried too;
/// every call that queues them drains them before it returns, so between
/// two ticks the queue is empty (tests/pendant.rs `a_world_restored_mid_press_goes_on_as_the_original`).
/// The channel map, the placement and the en-suite door at the dock (as the
/// layout rests it) are what the pendant was fitted with.
#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub struct WornPendantState {
    pairing: Pairing,
    units: Units,
    pendant: Pendant,
    bridge: Bridge,
    receiver: vigil_ecall::service::EcallServiceState,
    queued: Vec<Vec<ECallEvent>>,
    modem_reads: Deframer,
    radio: RadioSetting,
    dock_m: [f64; 3],
    t_reset: f64,
    next_tick_t: f64,
    bit_errors: vigil_sim::rng_state::RngState,
    calibration_draws: vigil_sim::rng_state::RngState,
    calibration: Option<Calibration>,
    // A contract type, which leaves fields out by default: into a checkpoint as JSON.
    #[serde(with = "vigil_contract::checkpoint_json")]
    presses: Vec<PendantPress>,
    on_air: Vec<AirFrame>,
}

impl WornPendant {
    /// A press or check-in waits for its acknowledgement.
    pub fn awaiting_ack(&self) -> bool {
        self.pendant.awaiting_ack()
    }
}

impl WornPendant {
    /// The pendant's state (`WornPendantState`). The events queued for the care
    /// rules are read and queued again, so the pendant goes on as it was.
    pub fn export_state(&mut self) -> Result<WornPendantState, String> {
        let WornPendant {
            apartment: _,
            origin: _,
            yaw: _,
            channel: _,
            body_loss_db: _,
            pairing,
            units,
            pendant,
            bridge,
            receiver,
            to_care,
            from_bridge,
            modem_reads,
            radio,
            dock_m,
            // The en-suite door at the dock as the layout rests it: set when fitted, never after.
            dock_door: _,
            t_reset,
            next_tick_t,
            bit_errors,
            calibration_draws,
            calibration,
            presses,
            on_air,
        } = self;
        let queued: Vec<Vec<ECallEvent>> = from_bridge.try_iter().collect();
        for q in &queued {
            to_care.send(q.clone()).map_err(|e| format!("pendant: the events queue: {e}"))?;
        }
        Ok(WornPendantState {
            pairing: pairing.clone(),
            units: *units,
            pendant: pendant.clone(),
            bridge: bridge.clone(),
            receiver: receiver.export_state()?,
            queued,
            modem_reads: modem_reads.clone(),
            radio: *radio,
            dock_m: *dock_m,
            t_reset: *t_reset,
            next_tick_t: *next_tick_t,
            bit_errors: vigil_sim::rng_state::RngState::of(bit_errors),
            calibration_draws: vigil_sim::rng_state::RngState::of(calibration_draws),
            calibration: *calibration,
            presses: presses.clone(),
            on_air: on_air.clone(),
        })
    }

    /// Continue from `s` (`export_state` of a pendant fitted as this one was).
    pub fn import_state(&mut self, s: WornPendantState) -> Result<(), String> {
        let WornPendantState {
            pairing,
            units,
            pendant,
            bridge,
            receiver,
            queued,
            modem_reads,
            radio,
            dock_m,
            t_reset,
            next_tick_t,
            bit_errors,
            calibration_draws,
            calibration,
            presses,
            on_air,
        } = s;
        // Whatever the fitting queued is the fitting's: the checkpoint's queue replaces it.
        let _: Vec<Vec<ECallEvent>> = self.from_bridge.try_iter().collect();
        for q in queued {
            self.to_care.send(q).map_err(|e| format!("pendant: the events queue: {e}"))?;
        }
        self.receiver.import_state(receiver)?;
        self.pairing = pairing;
        self.units = units;
        self.pendant = pendant;
        self.bridge = bridge;
        self.modem_reads = modem_reads;
        self.radio = radio;
        self.dock_m = dock_m;
        self.t_reset = t_reset;
        self.next_tick_t = next_tick_t;
        self.bit_errors = bit_errors.rng();
        self.calibration_draws = calibration_draws.rng();
        self.calibration = calibration;
        self.presses = presses;
        self.on_air = on_air;
        Ok(())
    }

    /// The resident's pendant, paired with the apartment's receiver at its dock
    /// (onboarding) and worn from `t0`. The placement must put the
    /// installation's receiver antenna (vigil_hw::room::INSTALL) where DEVICES
    /// solved this apartment's receiver.
    ///
    /// Before `t0`, as ledger N-08 has it (calibration.rs): both units leave the
    /// factory with their record; the RCU and its modem start `DOCK_LEAD_S`
    /// before `t0`, and the modem takes the receiver's setting after its `Hello`
    /// (`ecall_modem::modem_reset`); then the pendant is paired at its dock
    /// (`dock`). The receiver's own discipline does not run: nothing on the RCU
    /// tells it the clock is NTP-synchronised yet (`RadioReq::Reference`,
    /// ECALL.md), so the modem stays on the receiver's factory record.
    pub fn fit(setup: &AptSetup, install: PendantInstall, t0: f64) -> Result<WornPendant, String> {
        let mut w = WornPendant::new(setup, install, t0 - DOCK_LEAD_S);
        let solved = w.channel.receiver_m(&w.apartment).ok_or_else(|| format!("{}: no channel map for this apartment", w.apartment))?;
        let a = vigil_hw::room::INSTALL.antenna;
        let here = w.to_wing([a[0], a[1], a[2]]);
        let off = (0..3).map(|i| (here[i] - solved[i]).abs()).fold(0.0, f64::max);
        if off > 0.01 {
            return Err(format!(
                "{}: the placement puts the receiver antenna at {here:?}, the channel map solved it at {solved:?}",
                w.apartment
            ));
        }
        // The modem resets with the RCU, says which protocol it speaks, and gets the receiver's setting.
        let t_reset = w.t_reset;
        w.modem_says(&Message::Hello { protocol: PROTOCOL }.encode(), t_reset)?;
        let (pendant_factory_steps, receiver_factory_steps) = (w.pendant.carrier_correction(), w.receiver.discipline().applied_steps);
        let factory_offset_hz = w.offset_hz();
        let dock = w.dock(t0)?;
        w.calibration = Some(Calibration { pendant_factory_steps, receiver_factory_steps, factory_offset_hz, dock, docked_offset_hz: w.offset_hz() });
        // Events the bridge raised at the dock would reach the care rules before the night.
        let early: Vec<ECallEvent> = w.from_bridge.try_iter().flatten().collect();
        if !early.is_empty() {
            return Err(format!("{}: the pairing at the dock raised {early:?}", w.apartment));
        }
        Ok(w)
    }

    fn new(setup: &AptSetup, install: PendantInstall, t_reset: f64) -> WornPendant {
        let (key, units) = draw_units(setup.seed);
        let id = pendant_id(setup.number);
        let pairing = Pairing { pendant: id, key, resident: setup.resident.id.clone(), low_battery_volts: LOW_BATTERY_VOLTS };
        let (to_care, from_bridge) = mpsc::channel();
        // Both units leave the factory with their record: the pendant's in its
        // flash, the receiver's in what `ecall-node --radio` holds at install.
        let mut calibration_draws = calibration_rng(setup.seed);
        let pendant_steps = factory_steps(&units.pendant, &mut calibration_draws);
        let receiver_steps = factory_steps(&units.receiver, &mut calibration_draws);
        // A new pendant: its counter journal starts at 0.
        let mut pendant = Pendant::new(id, PENDANT_TX, 0, t_reset);
        pendant.set_carrier_correction(pendant_steps);
        let apt = crate::apartment::build();
        let dock = crate::resident::body_points::torso(apt.places.standing_at_bed, -std::f32::consts::FRAC_PI_2, Posture::Standing, 0.0).chest;
        // Before the night nobody has moved a leaf: the door as the layout rests it.
        let dock_door = ensuite_door_state(&apt.layout, &doors_at_rest(&apt.layout, &[], false));
        WornPendant {
            apartment: setup.id.clone(),
            origin: [install.origin[0] as f64, install.origin[1] as f64],
            yaw: install.yaw_rad as f64,
            channel: install.channel,
            body_loss_db: install.body_loss_db,
            receiver: EcallService::new(EcallNode::new(vec![pairing.clone()], t_reset), receiver_steps, None),
            pairing,
            units,
            pendant,
            bridge: Bridge::new(),
            to_care,
            from_bridge,
            modem_reads: Deframer::new(),
            // Until the bridge gives it the receiver's: the PHY's word and filter.
            radio: RadioSetting::default(),
            dock_m: [dock.x, dock.y, dock.z],
            dock_door,
            t_reset,
            next_tick_t: t_reset + TICK_S,
            bit_errors: ChaCha8Rng::seed_from_u64(setup.seed.wrapping_add(BIT_ERROR_SEED)),
            calibration_draws,
            calibration: None,
            presses: Vec::new(),
            on_air: Vec::new(),
        }
    }

    /// Pairing at the dock, before `t0` (calibration.rs `DockCalibration`, which
    /// the receiver's `EcallService` runs): the modem on the wide filter
    /// (`RadioReq::DockStart`), the pendant's next `DOCK_FRAMES` check-ins heard
    /// through it and read, then `RadioReq::DockFinish`, the modem back on the
    /// PHY's filter, and the correction written into the pendant
    /// (`Pendant::set_carrier_correction`). Nothing writes the pendant's pairing
    /// record (id, key, correction, CRC) yet, ledger N-34, so the World stands
    /// in for that correction. The World plays the dock: it asks the service
    /// and hands the modem each setting through the bridge (`Bridge::radio`).
    /// The pendant on its dock is read beside the bed at a standing resident's
    /// chest facing the room, with the body loss: the link N-08's calibration
    /// test takes for the dock (vigil-ecall tests/calibration.rs). Its channel
    /// set is the en-suite door's as the layout rests it before the night
    /// (`ensuite_door_state` on `world::doors_at_rest`); the varied leaf has no
    /// rest angle, so the World holds no state for it there, and the dock reads
    /// the per-cell worse of the two sets. A reading at
    /// the end of DEMMAFC0's range asks for another round
    /// (`DockResult::saturated`), which the World does not run before `t0`: it
    /// is refused.
    fn dock(&mut self, t0: f64) -> Result<DockResult, String> {
        let id = self.pairing.pendant;
        let start = RadioReq::DockStart { pendant: id, applied_steps: self.pendant.carrier_correction(), t: self.t_reset };
        let wide = match self.receiver.request(&EcallReq::Radio(start)).map_err(|e| format!("{}: vigil-ecall: {e}", self.apartment))? {
            EcallRep::Radio(s) => s,
            other => return Err(format!("{}: vigil-ecall answered {other:?} to the dock's start", self.apartment)),
        };
        self.give_modem(wide);
        let (mut heard, mut last_t) = (0, self.t_reset);
        while heard < DOCK_FRAMES {
            let wake = self.pendant.next_wake();
            if wake >= t0 {
                return Err(format!("{}: {heard} of the dock's {DOCK_FRAMES} check-ins were heard before the fitting", self.apartment));
            }
            self.supervise_to(wake);
            for a in self.pendant.tick(wake) {
                if let Action::Transmit(f) = a {
                    heard += self.transmit(f, wake, At::Dock) as usize;
                    last_t = wake;
                }
            }
        }
        let finish = RadioReq::DockFinish { pendant: id, t: last_t + airtime_s(AIR_BYTES) };
        let (result, radio) = match self.receiver.request(&EcallReq::Radio(finish)).map_err(|e| format!("{}: vigil-ecall: {e}", self.apartment))? {
            EcallRep::Docked { result: Some(r), radio } => (r, radio),
            other => return Err(format!("{}: vigil-ecall answered {other:?} to the dock's finish", self.apartment)),
        };
        self.give_modem(radio);
        if result.saturated {
            return Err(format!("{}: the dock's reading saturated ({:.0} Hz): another round is needed", self.apartment, result.offset_hz));
        }
        self.pendant.set_carrier_correction(result.correction_steps);
        Ok(result)
    }

    /// The bridge gives the modem a radio setting (`Bridge::radio`), as after a reset or a retune.
    fn give_modem(&mut self, s: RadioSetting) {
        let bytes = self.bridge.radio(s);
        for m in self.read_at_modem(&bytes) {
            match m {
                ToModem::Radio(s) => self.set_radio(s),
                ToModem::Ack(_) => unreachable!("Bridge::radio writes one Radio"),
            }
        }
    }

    /// The modem runs on `s` from now and confirms it (`RadioSet`).
    fn set_radio(&mut self, s: RadioSetting) {
        rx_bw_hz(&s);
        self.radio = s;
        let heard = self.bridge.push(&Message::RadioSet { correction_steps: s.correction_steps, rx_bw: s.rx_bw }.encode()).expect("the bridge reads the modem's RadioSet");
        assert!(heard.is_empty(), "a RadioSet is no packet");
    }

    /// What the modem reads of `bytes` the bridge wrote, in order; anything but
    /// an acknowledgement or a radio setting is a fault.
    fn read_at_modem(&mut self, bytes: &[u8]) -> Vec<ToModem> {
        let apartment = &self.apartment;
        self.modem_reads
            .push(bytes)
            .into_iter()
            .map(|m| match m {
                Ok(Message::TxAck { body, .. }) => ToModem::Ack(body),
                Ok(Message::Radio { correction_steps, rx_bw }) => ToModem::Radio(RadioSetting { correction_steps, rx_bw }),
                other => panic!("{apartment}: the bridge wrote {other:?} to the modem"),
            })
            .collect()
    }

    /// Bytes the modem sends the Pi at `t` (the receiver's clock): the bridge
    /// reads them and, after a reset, gives the modem the receiver's setting
    /// (`ecall_modem::modem_reset`). Returns the packets heard.
    fn modem_says(&mut self, bytes: &[u8], t: f64) -> Result<Vec<vigil_ecall::modem::Heard>, String> {
        let heard = self.bridge.push(bytes)?;
        if self.bridge.take_reset() {
            let mut to_modem = Vec::new();
            ecall_modem::modem_reset(&mut self.bridge, &mut to_modem, &mut self.receiver, t).map_err(|e| format!("{}: the E-Call bridge: {e}", self.apartment))?;
            for m in self.read_at_modem(&to_modem) {
                match m {
                    ToModem::Radio(s) => self.set_radio(s),
                    ToModem::Ack(_) => return Err(format!("{}: the bridge acknowledged on a modem reset", self.apartment)),
                }
            }
        }
        Ok(heard)
    }

    /// The bridge's supervision ticks due by `t`.
    fn supervise_to(&mut self, t: f64) {
        while self.next_tick_t <= t {
            let tick = self.next_tick_t;
            ecall_modem::supervise(&mut self.receiver, &self.to_care, tick).expect("the receiver answers in this process");
            self.next_tick_t += TICK_S;
        }
    }

    /// The pendant's carrier minus the one the modem runs on, Hz: each unit's
    /// word (its correction) through its TCXO's error at `UNIT_AGE_YEARS`
    /// (calibration.rs `carrier_hz`).
    pub fn offset_hz(&self) -> f64 {
        carrier_hz(self.pendant.carrier_correction(), self.units.pendant.error_ppm(UNIT_AGE_YEARS))
            - carrier_hz(self.radio.correction_steps as i32, self.units.receiver.error_ppm(UNIT_AGE_YEARS))
    }

    /// The modem's stamp of a packet ending at `t`: its millisecond clock since
    /// its reset, which runs from the receiver's TCXO (calibration.rs `Discipline`).
    fn rx_ms(&self, t: f64) -> u32 {
        ((t - self.t_reset) * (1.0 + self.units.receiver.error_ppm(UNIT_AGE_YEARS) * 1e-6) * 1000.0).floor() as u64 as u32
    }

    fn to_wing(&self, p: [f64; 3]) -> [f64; 3] {
        let (s, c) = self.yaw.sin_cos();
        [self.origin[0] + c * p[0] - s * p[1], self.origin[1] + s * p[0] + c * p[1], p[2]]
    }

    pub fn pairing(&self) -> &Pairing {
        &self.pairing
    }

    pub fn units(&self) -> Units {
        self.units
    }

    pub fn presses(&self) -> &[PendantPress] {
        &self.presses
    }

    pub fn on_air(&self) -> &[AirFrame] {
        &self.on_air
    }

    /// How the pair was calibrated before the night (`fit`).
    pub fn calibration(&self) -> Option<&Calibration> {
        self.calibration.as_ref()
    }

    /// The pendant's carrier correction now, fractFreq steps (its flash: the dock's, or the last one taken).
    pub fn carrier_correction(&self) -> i32 {
        self.pendant.carrier_correction()
    }

    /// The setting the receiver modem runs on.
    pub fn radio(&self) -> RadioSetting {
        self.radio
    }

    /// The receiver's estimate of this pendant's offset (`EcallService::tracker`).
    pub fn tracker(&self) -> Option<&vigil_ecall::calibration::OffsetTracker> {
        self.receiver.tracker(self.pairing.pendant)
    }

    /// When the RCU's modem reset and the dock began (`DOCK_LEAD_S` before the fitting).
    pub fn paired_from_t(&self) -> f64 {
        self.t_reset
    }

    /// The link from the resident's chest now, with the en-suite door `door`
    /// (`ensuite_door_state`); None out of the apartment.
    pub fn budget(&self, r: &ResidentNow, door: EnsuiteDoor) -> Option<Budget> {
        if !r.inside {
            return None;
        }
        let c = r.torso.chest;
        Some(self.budget_at([c.x, c.y, c.z], Some(door)))
    }

    /// The link from a pendant at `pendant_m` (apartment frame), through the set
    /// the en-suite door selects; with no door state, the per-cell worse of the
    /// two sets [D: the rule of a leaf the World holds between closed and open].
    fn budget_at(&self, pendant_m: [f64; 3], door: Option<EnsuiteDoor>) -> Budget {
        let a = vigil_hw::room::INSTALL.antenna;
        let receiver_m = [a[0], a[1], a[2]];
        let set = door.map_or(ChannelSet::PerCellWorse, channel_set);
        let pg = self.channel.path_gain_db(set, &self.apartment, self.to_wing(pendant_m)).unwrap_or_else(|| {
            panic!("{}: the pendant at {pendant_m:?} is outside the channel loaded ({set:?} set)", self.apartment)
        });
        let rx_dbm = PENDANT_TX.dbm() + pg - self.body_loss_db;
        let ack_rx_dbm = MODEM_TX.dbm() + pg - self.body_loss_db;
        let d = (0..3).map(|i| (pendant_m[i] - receiver_m[i]).powi(2)).sum::<f64>().sqrt();
        Budget {
            pendant_m,
            receiver_m,
            distance_m: d,
            ensuite_door: door,
            channel_set: set,
            map_height_m: self.channel.height_for(pendant_m[2]).1,
            path_gain_db: pg,
            body_loss_db: self.body_loss_db,
            rx_dbm,
            margin_db: rx_dbm - SENSITIVITY_DBM,
            ack_rx_dbm,
            frame_success: vigil_ecall::link::attempt_success(&[rx_dbm]),
            ack_success: frame_success(ack_rx_dbm, ACK_BODY_BYTES * 8),
            offset_hz: self.offset_hz(),
            offset_limit_hz: offset_limit_for_hz(rx_bw_hz(&self.radio)),
        }
    }

    /// The pendant's and the bridge's timers up to `t`, in time order: the
    /// pendant's retries, give-up and check-ins (each over the link from where
    /// the resident is now, through the channel set the en-suite door `door`
    /// selects now), and the bridge's supervision tick every `TICK_S`.
    /// Returns the bridge's events for the care rules.
    pub fn step(&mut self, t: f64, r: &ResidentNow, door: EnsuiteDoor) -> Vec<ECallEvent> {
        loop {
            let wake = self.pendant.next_wake();
            if wake.min(self.next_tick_t) > t + 1e-9 {
                break;
            }
            if self.next_tick_t <= wake {
                let tick = self.next_tick_t;
                ecall_modem::supervise(&mut self.receiver, &self.to_care, tick).expect("the receiver answers in this process");
                self.next_tick_t += TICK_S;
            } else {
                let acts = self.pendant.tick(wake);
                self.act(acts, wake, At::Worn(r, door));
            }
        }
        self.from_bridge.try_iter().flatten().collect()
    }

    /// The resident presses the pendant at `t` (after `step` to `t`), the
    /// en-suite door `door`.
    pub fn press(&mut self, t: f64, r: &ResidentNow, door: EnsuiteDoor) -> Vec<ECallEvent> {
        let acts = self.pendant.press(t);
        let counter = acts
            .iter()
            .find_map(|a| match a {
                Action::Transmit(f) => Some(f.counter),
                _ => None,
            })
            .expect("a press transmits");
        self.presses.push(PendantPress {
            t: t as f32,
            counter,
            ensuite_door: door,
            channel_set: channel_set(door),
            attempts: Vec::new(),
            heard_t: None,
            acked_t: None,
            gave_up_t: None,
        });
        self.act(acts, t, At::Worn(r, door));
        self.from_bridge.try_iter().flatten().collect()
    }

    fn press_of(&mut self, f: &Frame) -> Option<&mut PendantPress> {
        (f.kind == Kind::Alarm).then(|| self.presses.iter_mut().rev().find(|p| p.counter == f.counter)).flatten()
    }

    fn act(&mut self, acts: Vec<Action>, t: f64, at: At) {
        for a in acts {
            match a {
                // The wearer feels it; the World keeps the acknowledgement in the press.
                Action::Buzz(_) => {}
                Action::Transmit(f) => {
                    self.transmit(f, t, at);
                }
                Action::GaveUp(f) => {
                    if let Some(p) = self.press_of(&f) {
                        p.gave_up_t = Some(t as f32);
                    }
                }
                // Only an acknowledgement retunes the pendant (`Pendant::on_ack`, in `transmit`).
                Action::Retune(_) => {}
            }
        }
    }

    /// One transmission of `f` at `t`: over the link to the receiver modem, which
    /// hands what it hears to the bridge on the UART with its DEMMAFC0 reading;
    /// the bridge's acknowledgement goes back on air to the pendant, which takes
    /// any carrier correction in it. Returns whether the receiver accepted it.
    fn transmit(&mut self, f: Frame, t: f64, at: At) -> bool {
        let bytes = f.encode(&self.pairing.key);
        self.on_air.push(AirFrame { t, frame: f, bytes: bytes.clone() });
        let budget = match at {
            At::Dock => Some(self.budget_at(self.dock_m, self.dock_door)),
            At::Worn(r, door) => self.budget(r, door),
        };
        let offset_hz = self.offset_hz();
        let lost = match &budget {
            None => Some(PendantLoss::OutOfApartment),
            Some(b) if !b.inside_filter() => Some(PendantLoss::FrequencyOffset),
            Some(b) if self.bit_errors.gen::<f64>() >= b.frame_success => Some(PendantLoss::Power),
            Some(_) => None,
        };
        let (mut heard, mut acked) = (false, false);
        // The frame ends on air, and the modem hands it to the Pi then.
        let end = t + airtime_s(AIR_BYTES);
        if let (None, Some(b)) = (lost, &budget) {
            let rssi = b.rx_dbm.round().clamp(i8::MIN as f64, i8::MAX as f64) as i8;
            // The modem reads DEMMAFC0 after the packet: the two carriers' difference, with the assumed noise.
            let demmafc0 = demmafc0_reading(offset_hz, DEMMAFC0_NOISE_LSB * normal(&mut self.calibration_draws));
            let uart = Message::RxFrameAfc { rx_ms: self.rx_ms(end), rssi_dbm: rssi, demmafc0, body: bytes }.encode();
            let frames = self.modem_says(&uart, end).unwrap_or_else(|e| panic!("{e}"));
            for h in frames {
                let mut to_modem = Vec::new();
                match ecall_modem::handle(&mut self.bridge, &mut to_modem, &mut self.receiver, &self.to_care, h, end) {
                    Ok(Outcome::Accepted { .. }) => heard = true,
                    Ok(Outcome::Refused(why)) => panic!("{}: the receiver refused its own pendant's frame: {why}", self.apartment),
                    Err(e) => panic!("{}: the E-Call bridge: {e}", self.apartment),
                }
                if let Some(p) = self.press_of(&f) {
                    p.heard_t.get_or_insert(end as f32);
                }
                for m in self.read_at_modem(&to_modem) {
                    let body = match m {
                        // The receiver retuned (its discipline): the modem runs on the new setting.
                        ToModem::Radio(s) => {
                            self.set_radio(s);
                            continue;
                        }
                        ToModem::Ack(body) => body,
                    };
                    // The modem sends the acknowledgement at once. The pendant hears it through
                    // its own receive filter, the PHY's [D], and decodes it if no bit is lost; the
                    // ack of the frame it has just sent ends the pending event, and a carrier
                    // correction in it is taken once (`Pendant::on_ack`, `Action::Retune`).
                    if inside_filter(self.offset_hz()) && self.bit_errors.gen::<f64>() < b.ack_success {
                        let ack = Ack::decode(&body, &self.pairing.key).unwrap_or_else(|e| panic!("{}: an ack the pendant refuses: {e:?}", self.apartment));
                        acked |= self.pendant.on_ack(&ack).iter().any(|a| !matches!(a, Action::Retune(_)));
                    }
                }
            }
        }
        if acked {
            // The acknowledgement has arrived once its own airtime is over.
            let at = end + airtime_s(vigil_ecall::frame::ACK_AIR_BYTES);
            if let Some(p) = self.press_of(&f) {
                p.acked_t.get_or_insert(at as f32);
            }
        }
        let attempt = PendantAttempt {
            t: t as f32,
            rx_dbm: budget.map(|b| b.rx_dbm as f32),
            offset_hz: offset_hz as f32,
            channel_set: budget.map(|b| b.channel_set),
            lost,
            acked,
        };
        if let Some(p) = self.press_of(&f) {
            p.attempts.push(attempt);
        }
        heard
    }
}

#[cfg(test)]
mod tests {
    //! The guard and the door sets on a synthetic full set: four runs written by
    //! each test in a directory of its own, in fdtd869.py's formats (manifests,
    //! float32 maps, committed copies, sums), with small values. One apartment
    //! (`apt-1`, the World's own, at the wing's origin unrotated) on a 0.25 m grid.
    use super::*;
    use crate::breathing::BreathingState;
    use crate::resident::body_points::torso;
    use crate::world::AidMove;
    use vigil_contract::{NightTruth, ResidentInfo};
    use vigil_core::state::PersonState;
    use vigil_ecall::link::sums_of_full_set;
    use vigil_ecall::radio_inputs::Polarisation;
    use std::path::Path;

    const DX: f64 = 0.25;
    const ORIGIN: [f64; 2] = [-0.5, -0.5];
    const NX: usize = 38;
    const NY: usize = 20;
    const HEIGHTS: [f64; 3] = [0.15, 0.6, 1.2];

    /// The World's apartment as a one-apartment wing: its layout with every id
    /// prefixed "apt-1/", placed at the origin unrotated.
    fn wing() -> (Layout, Vec<WingApartment>) {
        let a = crate::apartment::build();
        let mut l = a.layout.clone();
        let p = |id: &mut String| *id = format!("apt-1/{id}");
        l.walls.iter_mut().for_each(|w| p(&mut w.id));
        l.openings.iter_mut().for_each(|o| {
            p(&mut o.id);
            p(&mut o.wall_id);
            if let Some(leaf) = o.leaf.as_mut().filter(|l| l.swings_into != vigil_contract::door::OUTSIDE) {
                p(&mut leaf.swings_into);
            }
        });
        l.furniture.iter_mut().for_each(|f| p(&mut f.id));
        l.rooms.iter_mut().for_each(|r| p(&mut r.id));
        let apt = serde_json::from_value(serde_json::json!({
            "id": "apt-1", "number": 1, "name": "Room 1", "residentId": "resident-1", "robotId": "robot-1",
            "ceilingNodeId": "ceiling-node-1", "origin": [0.0, 0.0], "yawRad": 0.0,
            "door": [0.0, 0.0], "bed": a.places.in_bed, "dock": [a.places.robot_dock.x, a.places.robot_dock.y],
        }))
        .expect("a WingApartment's JSON");
        (l, vec![apt])
    }

    /// Run `k`'s (`CHANNEL_RUNS` order) path gain at height `h`, row `j`, column
    /// `i`, dB: each of the four is the lowest somewhere. The bedroom (x < 3 m,
    /// the dock beside the bed) is well above the receiver's sensitivity, the
    /// rest of the apartment below it.
    fn pg(k: usize, h: usize, j: usize, i: usize) -> f32 {
        let x = ORIGIN[0] + (i as f64 + 0.5) * DX;
        let base = if x < 3.0 { -40.0 } else { -140.0 };
        base - ((i * 7 + j * 13 + h * 5 + k * 11) % 23) as f32
    }

    /// The manifest's radioInputs entry as fdtd869.py writes it, for `inputs`.
    fn radio_inputs(inputs: &RadioInputs, doors: InteriorDoors) -> serde_json::Value {
        serde_json::json!({
            "file": format!("docs/devices/radio_channel/radio_inputs.{}.json", doors.as_str()),
            "layoutFingerprint": inputs.fingerprint(),
            "apartmentFingerprints": inputs.apartment_fingerprints(),
            "interiorDoors": doors.as_str(),
        })
    }

    /// Run `k`'s map file in `dir` for `pol`, and its manifest (returned, not
    /// written) with the radioInputs entry `radio`.
    fn write_run(dir: &Path, k: usize, radio: serde_json::Value, pol: Polarisation) -> serde_json::Value {
        std::fs::create_dir_all(dir).unwrap();
        let file = if pol == Polarisation::CrossPolar { "apt-1.h.f32" } else { "apt-1.f32" };
        let bytes: Vec<u8> = (0..HEIGHTS.len()).flat_map(|h| (0..NY).flat_map(move |j| (0..NX).flat_map(move |i| pg(k, h, j, i).to_le_bytes()))).collect();
        std::fs::write(dir.join(file), &bytes).unwrap();
        let ant = vigil_hw::room::INSTALL.antenna;
        serde_json::json!({
            "tool": "tools/radio/fdtd869.py",
            "radioInputs": radio,
            "frequencyHz": vigil_hw::radio::PHY.carrier_hz,
            "dxM": DX,
            "periods": 420,
            "heightsM": HEIGHTS,
            "sourceAxis": pol.axis(),
            "tag": pol.tag(),
            "receivers": [{
                "apartment": "apt-1", "positionM": [ant[0], ant[1], ant[2]], "file": file,
                "sha256": vigil_optics::stream::sha256_hex(&bytes), "shape": [HEIGHTS.len(), NY, NX],
                "originM": ORIGIN, "convergenceMedianDb": 0.01,
            }],
        })
    }

    /// Four runs solved for `wing()`, their committed copies and their sums,
    /// under a temporary directory of the test's own.
    struct Fixture {
        full: FullSet,
        wing: Layout,
        apartments: Vec<WingApartment>,
    }

    impl Fixture {
        fn new(name: &str) -> Fixture {
            let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
            let base = std::env::temp_dir().join(format!("vigil-world-pendant-{name}-{}-{stamp}", std::process::id()));
            let mut full = FullSet::under(&base);
            full.sums = base.join("SHA256SUMS");
            for r in &mut full.runs {
                r.committed = base.join("committed").join(format!("{}.manifest.json", r.run.dir));
            }
            std::fs::create_dir_all(base.join("committed")).unwrap();
            let (wing, apartments) = wing();
            let f = Fixture { full, wing, apartments };
            for k in 0..4 {
                let doors = f.full.runs[k].run.doors;
                f.write(k, radio_inputs(&RadioInputs::from_layout(&f.wing, &f.apartments, doors), doors), f.full.runs[k].run.polarisation);
            }
            f.pin();
            f
        }

        /// Run `k` with this radioInputs entry and polarisation, its committed copy the same bytes.
        fn write(&self, k: usize, radio: serde_json::Value, pol: Polarisation) {
            let m = write_run(&self.full.runs[k].dir, k, radio, pol);
            self.write_manifest(k, &m);
        }

        fn write_manifest(&self, k: usize, m: &serde_json::Value) {
            let bytes = serde_json::to_vec_pretty(m).unwrap();
            std::fs::write(self.full.runs[k].dir.join("manifest.json"), &bytes).unwrap();
            std::fs::write(&self.full.runs[k].committed, &bytes).unwrap();
        }

        /// The sums of the runs as they are now.
        fn pin(&self) {
            std::fs::write(&self.full.sums, sums_of_full_set(&self.full).unwrap()).unwrap();
        }

        fn manifest(&self, k: usize) -> serde_json::Value {
            serde_json::from_slice(&std::fs::read(self.full.runs[k].dir.join("manifest.json")).unwrap()).unwrap()
        }

        fn load(&self) -> Result<EcallChannel, String> {
            EcallChannel::load(&self.full, &self.wing, &self.apartments)
        }

        /// The runs the guard's refusal names.
        fn named(e: &str) -> Vec<&'static str> {
            vigil_ecall::link::CHANNEL_RUNS.iter().map(|r| r.dir).filter(|d| e.contains(&format!("[{d}]"))).collect()
        }
    }

    /// The centre of cell (j, i) at height h, wing frame.
    fn cell(h: usize, j: usize, i: usize) -> [f64; 3] {
        [ORIGIN[0] + (i as f64 + 0.5) * DX, ORIGIN[1] + (j as f64 + 0.5) * DX, HEIGHTS[h]]
    }

    #[test]
    fn four_runs_solved_for_this_wing_are_accepted_and_each_set_reads_its_own() {
        let f = Fixture::new("accepted");
        assert_eq!(check_runs(&f.full, &f.wing, &f.apartments), Ok(()));
        let c = f.load().unwrap();
        for (h, j, i) in [(0, 0, 0), (1, 7, 20), (2, 19, 37)] {
            let x = cell(h, j, i);
            assert_eq!(c.path_gain_db(ChannelSet::Open, "apt-1", x), Some(pg(0, h, j, i).min(pg(1, h, j, i)) as f64));
            assert_eq!(c.path_gain_db(ChannelSet::Closed, "apt-1", x), Some(pg(2, h, j, i).min(pg(3, h, j, i)) as f64));
        }
        let ant = vigil_hw::room::INSTALL.antenna;
        assert_eq!(c.receiver_m("apt-1"), Some([ant[0], ant[1], ant[2]]));
    }

    #[test]
    fn a_run_without_a_layout_fingerprint_is_refused() {
        let f = Fixture::new("no-fingerprint");
        let mut m = f.manifest(0);
        m.as_object_mut().unwrap().remove("radioInputs");
        f.write_manifest(0, &m);
        f.pin();
        let e = f.load().err().expect("refused");
        assert!(e.contains("no radioInputs.layoutFingerprint") && e.contains("solved before layout fingerprints"), "{e}");
        assert_eq!(Fixture::named(&e), ["radio-open"], "{e}");
    }

    #[test]
    fn a_run_solved_for_another_layout_is_refused_naming_both_fingerprints() {
        let f = Fixture::new("other-layout");
        // Solved before the apartment's first wall moved 5 cm.
        let mut before = f.wing.clone();
        before.walls[0].a[0] -= 0.05;
        before.walls[0].b[0] -= 0.05;
        let theirs = RadioInputs::from_layout(&before, &f.apartments, InteriorDoors::Closed);
        f.write(2, radio_inputs(&theirs, InteriorDoors::Closed), Polarisation::Vertical);
        f.pin();
        let ours = RadioInputs::from_layout(&f.wing, &f.apartments, InteriorDoors::Closed);
        assert_ne!(theirs.fingerprint(), ours.fingerprint());
        let e = f.load().err().expect("refused");
        assert!(e.contains(&theirs.fingerprint()) && e.contains(&ours.fingerprint()), "{e}");
        assert!(e.contains("apartments that differ: apt-1"), "{e}");
        assert_eq!(Fixture::named(&e), ["radio-closed"], "{e}");
    }

    #[test]
    fn a_run_solved_for_the_other_door_state_is_refused() {
        let f = Fixture::new("door-state");
        // The closed set's cross-polar run, solved with the doors open.
        let open = RadioInputs::from_layout(&f.wing, &f.apartments, InteriorDoors::Open);
        f.write(3, radio_inputs(&open, InteriorDoors::Open), Polarisation::CrossPolar);
        f.pin();
        let e = f.load().err().expect("refused");
        assert!(e.contains("interior doors open there, closed here"), "{e}");
        assert_eq!(Fixture::named(&e), ["radio-closed-h"], "{e}");
    }

    /// vigil-ecall's `check_channel_set`: a run must be the polarisation of its directory.
    #[test]
    fn a_vertical_run_in_the_cross_polar_directory_is_refused() {
        let f = Fixture::new("polarisation");
        let doors = InteriorDoors::Open;
        f.write(1, radio_inputs(&RadioInputs::from_layout(&f.wing, &f.apartments, doors), doors), Polarisation::Vertical);
        f.pin();
        let e = f.load().err().expect("refused");
        assert!(e.contains("a Vertical set, not the CrossPolar one"), "{e}");
        assert_eq!(Fixture::named(&e), ["radio-open-h"], "{e}");
    }

    /// vigil-ecall's `check_channel_set`: a run solved off the radio's carrier is refused.
    #[test]
    fn a_run_at_another_frequency_is_refused() {
        let f = Fixture::new("frequency");
        let mut m = f.manifest(2);
        m["frequencyHz"] = (vigil_hw::radio::PHY.carrier_hz + 25e3).into();
        f.write_manifest(2, &m);
        f.pin();
        let e = f.load().err().expect("refused");
        assert!(e.contains("but the radio's carrier is"), "{e}");
        assert_eq!(Fixture::named(&e), ["radio-closed"], "{e}");
    }

    #[test]
    fn one_bad_run_of_the_four_refuses_the_whole_load() {
        for k in 0..4 {
            let f = Fixture::new(&format!("one-of-four-{k}"));
            let run = f.full.runs[k].run;
            let other = match run.doors {
                InteriorDoors::Open => InteriorDoors::Closed,
                InteriorDoors::Closed => InteriorDoors::Open,
            };
            f.write(k, radio_inputs(&RadioInputs::from_layout(&f.wing, &f.apartments, other), other), run.polarisation);
            f.pin();
            let e = f.load().err().expect("the whole load is refused");
            assert!(e.contains("none is loaded") && e.contains("1 of the 4 runs were not solved for this wing"), "{e}");
            assert_eq!(Fixture::named(&e), [run.dir], "{e}");
        }
    }

    /// After the guard: each run's manifest must be its committed copy, and each
    /// map the bytes its sums and its manifest record (vigil-ecall `check_full_set`).
    #[test]
    fn the_pin_refuses_a_changed_or_missing_committed_copy_and_a_changed_map() {
        let f = Fixture::new("pin");
        let committed = f.full.runs[1].committed.clone();
        let good = std::fs::read(&committed).unwrap();
        let mut changed = good.clone();
        let at = changed.iter().position(|&b| b == b'4').unwrap();
        changed[at] = b'5';
        std::fs::write(&committed, &changed).unwrap();
        let e = f.load().err().expect("refused");
        assert!(e.contains("radio-open-h/manifest.json: not the committed"), "{e}");
        std::fs::write(&committed, &good).unwrap();
        assert!(f.load().is_ok());
        // No committed copy: the run is not pinned.
        let mut absent = f.full.clone();
        absent.runs[2].committed = committed.with_file_name("absent.manifest.json");
        let e = EcallChannel::load(&absent, &f.wing, &f.apartments).err().expect("refused");
        assert!(e.contains("absent.manifest.json: the committed copy of radio-closed/manifest.json is not in the checkout, so the run is not pinned"), "{e}");
        // A map that is not the bytes its sums and its manifest record.
        let map = f.full.runs[0].dir.join("apt-1.f32");
        let mut bytes = std::fs::read(&map).unwrap();
        bytes[0] ^= 1;
        std::fs::write(&map, &bytes).unwrap();
        let e = f.load().err().expect("refused");
        assert!(e.contains("radio-open/apt-1.f32: sha256") && e.contains("its manifest says"), "{e}");
    }

    /// `check_layout` first: a wing whose wall states no construction is refused
    /// before any run is read.
    #[test]
    fn a_wing_the_radio_cannot_model_is_refused_before_any_map() {
        let f = Fixture::new("layout");
        let mut wing = f.wing.clone();
        wing.walls[0].construction = None;
        let e = EcallChannel::load(&f.full, &wing, &f.apartments).err().expect("refused");
        assert!(e.starts_with("the World's wing is refused, so no E-Call channel map is read"), "{e}");
    }

    #[test]
    fn part_open_reads_exactly_the_per_cell_worse_of_the_two_sets() {
        let f = Fixture::new("per-cell-worse");
        let c = f.load().unwrap();
        let (mut open_lower, mut closed_lower) = (0, 0);
        for h in 0..HEIGHTS.len() {
            for j in 0..NY {
                for i in 0..NX {
                    let x = cell(h, j, i);
                    let get = |s| c.path_gain_db(s, "apt-1", x).unwrap();
                    let (open, closed, worse) = (get(ChannelSet::Open), get(ChannelSet::Closed), get(ChannelSet::PerCellWorse));
                    assert_eq!(worse, open.min(closed), "cell {h} {j} {i}");
                    // Per polarisation, then the worse of the two: the lowest of the four runs.
                    assert_eq!(worse, (0..4).map(|k| pg(k, h, j, i)).fold(f32::INFINITY, f32::min) as f64);
                    open_lower += (open < closed) as usize;
                    closed_lower += (closed < open) as usize;
                }
            }
        }
        assert!(open_lower > 0 && closed_lower > 0, "both sets are the worse somewhere: {open_lower} {closed_lower}");
        let doors = [EnsuiteDoor::Open, EnsuiteDoor::Closed, EnsuiteDoor::PartOpen];
        assert_eq!(doors.map(channel_set), [ChannelSet::Open, ChannelSet::Closed, ChannelSet::PerCellWorse]);
    }

    /// The en-suite door is its varied leaf's angle: Closed at the closed angle,
    /// Open at the open one, PartOpen between, None with no angle; a layout
    /// without a varied leaf is Open. At rest (the dock, before the night) the
    /// World's leaf has no angle, since nobody sets it.
    #[test]
    fn the_en_suite_door_is_the_varied_leafs_angle() {
        let layout = crate::apartment::build().layout;
        let leaf = varied_leaf(&layout, "").unwrap().expect("the World's en-suite leaf").id.clone();
        let at = |a: f32| ensuite_door_state(&layout, &[DoorFrame { id: leaf.clone(), open_rad: a }]);
        assert_eq!(at(DOOR_CLOSED_RAD), Some(EnsuiteDoor::Closed));
        assert_eq!(at(DOOR_OPEN_RAD), Some(EnsuiteDoor::Open));
        assert_eq!(at(0.5 * DOOR_OPEN_RAD), Some(EnsuiteDoor::PartOpen));
        assert_eq!(at(1e-3), Some(EnsuiteDoor::PartOpen));
        assert_eq!(ensuite_door_state(&layout, &[]), None);
        assert_eq!(ensuite_door_state(&layout, &doors_at_rest(&layout, &[], false)), None);
        let mut leafless = layout.clone();
        leafless.openings.iter_mut().filter(|o| o.id == leaf).for_each(|o| o.leaf = None);
        assert_eq!(ensuite_door_state(&leafless, &[]), Some(EnsuiteDoor::Open));
    }

    fn setup(seed: u64) -> AptSetup {
        let p = crate::apartment::build().places;
        AptSetup {
            number: 1,
            id: "apt-1".into(),
            resident: ResidentInfo {
                id: "resident-1".into(),
                display_name: "Resident 1".into(),
                room: "apt-1/bedroom".into(),
                uses_walking_aid: false,
                fall_risk: "high".into(),
            },
            // Resident 1's commissioned values (the demo home's file).
            thresholds: crate::demo_home::home().thresholds("resident-1").unwrap().clone(),
            dispatch: crate::demo_home::home().dispatch_policy.clone(),
            emergency_video: false,
            walker_start: vigil_nav::Pose2 { x: p.walker_start[0], y: p.walker_start[1], yaw: 0.0 },
            seed,
            // Apartment 1: the site's origin, unturned (R1: given, never defaulted).
            site_from_apartment: crate::site_frame::Placement::identity(),
        }
    }

    /// Standing beside the bed, facing south; or lying on the bathroom floor at
    /// the toilet approach (`bathroom_inside`, where the synthetic maps are
    /// below the receiver's sensitivity).
    fn resident(b: &BreathingState, bathroom: bool) -> ResidentNow<'_> {
        let p = crate::apartment::build().places;
        let (pos, yaw, posture, state) = if bathroom {
            (p.bathroom_inside, p.toilet_yaw, Posture::OnFloor, PersonState::LyingOnFloor)
        } else {
            (p.standing_at_bed, -std::f32::consts::FRAC_PI_2, Posture::Standing, PersonState::Standing)
        };
        ResidentNow {
            inside: true,
            pos,
            yaw,
            state,
            aid: AidMove::Rest,
            walk_speed_m_s: 0.6,
            on_floor: posture == Posture::OnFloor,
            torso: torso(pos, yaw, posture, 0.0),
            breathing: b,
        }
    }

    fn fitted(f: &Fixture) -> WornPendant {
        let install = PendantInstall { channel: Arc::new(f.load().unwrap()), origin: [0.0, 0.0], yaw_rad: 0.0, body_loss_db: BODY_LOSS_DB };
        WornPendant::fit(&setup(1), install, 0.0).expect("fitted")
    }

    /// The angle the home hands for the World's en-suite leaf, as `AptNow::doors`.
    fn leaf_at(a: f32) -> Vec<DoorFrame> {
        let layout = crate::apartment::build().layout;
        vec![DoorFrame { id: varied_leaf(&layout, "").unwrap().expect("the en-suite leaf").id.clone(), open_rad: a }]
    }

    #[test]
    fn the_press_records_the_door_and_the_set_and_night_truth_carries_them() {
        let f = Fixture::new("night-truth");
        let mut w = fitted(&f);
        let breathing = BreathingState::new(14.0, 0.005);
        let r = resident(&breathing, false);
        w.press(10.0, &r, EnsuiteDoor::Open);
        let p = &w.presses()[0];
        assert_eq!((p.ensuite_door, p.channel_set), (EnsuiteDoor::Open, ChannelSet::Open));
        assert_eq!(p.attempts.iter().map(|a| a.channel_set).collect::<Vec<_>>(), [Some(ChannelSet::Open)]);
        assert!(p.attempts[0].acked, "{p:?}");
        let truth = NightTruth {
            states: vec![],
            asleep: vec![],
            in_apartment: vec![],
            reference_alerts: vec![],
            aid_deliveries: vec![],
            pendant_presses: w.presses().to_vec(),
        };
        let json = serde_json::to_string(&truth).unwrap();
        assert!(json.contains(r#""ensuiteDoor":"Open","channelSet":"Open","attempts":[{"#), "{json}");
        assert!(json.contains(r#""channelSet":"Open","acked":true"#), "{json}");
        assert_eq!(serde_json::from_str::<NightTruth>(&json).unwrap(), truth);
        // Out of the apartment there is no link, so no set.
        let away = ResidentNow { inside: false, ..r };
        w.press(700.0, &away, EnsuiteDoor::Open);
        assert_eq!(w.presses()[1].attempts[0].channel_set, None);
    }

    /// M4: the en-suite leaf at its closed angle during a press. The door the
    /// World takes from the leaf (`ensuite_door_state`) is Closed, and the
    /// attempt reads the closed set.
    #[test]
    fn a_press_with_the_en_suite_door_closed_reads_the_closed_set() {
        let f = Fixture::new("closed-press");
        let mut w = fitted(&f);
        let breathing = BreathingState::new(14.0, 0.005);
        let r = resident(&breathing, false);
        let door = ensuite_door_state(&crate::apartment::build().layout, &leaf_at(DOOR_CLOSED_RAD)).expect("the leaf's angle is handed");
        assert_eq!(door, EnsuiteDoor::Closed);
        w.press(10.0, &r, door);
        let p = &w.presses()[0];
        assert_eq!((p.ensuite_door, p.channel_set), (EnsuiteDoor::Closed, ChannelSet::Closed));
        let a = &p.attempts[0];
        assert_eq!(a.channel_set, Some(ChannelSet::Closed));
        let c = r.torso.chest;
        let pg = w.channel.path_gain_db(ChannelSet::Closed, "apt-1", w.to_wing([c.x, c.y, c.z])).unwrap();
        assert_eq!(a.rx_dbm, Some((PENDANT_TX.dbm() + pg - BODY_LOSS_DB) as f32));
    }

    /// A press that is never heard (the bathroom floor, below the receiver's
    /// sensitivity on the synthetic maps) retries for 10 min. The en-suite door
    /// closes 30 s in and is left part-open 5 min in: each transmission reads
    /// the set of its own step, and the record shows the change.
    #[test]
    fn a_door_closing_during_the_retries_switches_the_set_from_that_step() {
        let f = Fixture::new("retries");
        let mut w = fitted(&f);
        let breathing = BreathingState::new(14.0, 0.005);
        let r = resident(&breathing, true);
        let door_at = |t: f64| match t {
            t if t < 40.0 => EnsuiteDoor::Open,
            t if t < 310.0 => EnsuiteDoor::Closed,
            _ => EnsuiteDoor::PartOpen,
        };
        w.press(10.0, &r, door_at(10.0));
        let mut t = 10.0;
        while t < 700.0 {
            t += 0.25;
            w.step(t, &r, door_at(t));
        }
        let p = &w.presses()[0];
        assert_eq!((p.ensuite_door, p.channel_set), (EnsuiteDoor::Open, ChannelSet::Open));
        assert!(p.gave_up_t.is_some() && p.attempts.len() > 10, "{p:?}");
        let c = r.torso.chest;
        let x = w.to_wing([c.x, c.y, c.z]);
        let mut seen = Vec::new();
        for a in &p.attempts {
            // The step that sent it: the first on the 0.25 s grid at or after it.
            let set = channel_set(door_at(a.t as f64 + 0.25 - 1e-9));
            assert_eq!(a.channel_set, Some(set), "{a:?}");
            let want = PENDANT_TX.dbm() + w.channel.path_gain_db(set, "apt-1", x).unwrap() - BODY_LOSS_DB;
            assert_eq!(a.rx_dbm, Some(want as f32), "{a:?}");
            assert_eq!(a.lost, Some(PendantLoss::Power), "{a:?}");
            if seen.last() != Some(&set) {
                seen.push(set);
            }
        }
        assert_eq!(seen, [ChannelSet::Open, ChannelSet::Closed, ChannelSet::PerCellWorse]);
    }
}
