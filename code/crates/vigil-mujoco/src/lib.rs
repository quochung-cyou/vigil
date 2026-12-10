//! The simulator's one physics engine: MuJoCo 4.0.0 behind a safe Rust API.
//!
//! Why: the simulator steps the robot and the resident's walking aid in rigid-body physics, and
//! every consumer (the world loop, its sensors, the checks) has to read one engine's contacts,
//! rays and poses, not a second hand-written model that drifts from it. That engine is MuJoCo
//! 4.0.0 (Google DeepMind, Apache-2.0), the same engine `hardware/robot`'s MuJoCo checks run.
//!
//! Where it comes from: the pinned pip wheel at
//! `$HOME/tools/venvs/mujoco/lib/python3.14/site-packages/mujoco` (`libmujoco.so.4.0.0` and
//! `include/mujoco/*.h`; set `MUJOCO_DIR` at build time to use another copy of that wheel).
//! There is no fallback: the build stops if the header or the library is missing, and loading a
//! model fails unless the library reports exactly 4.0.0 and the version the shim was compiled
//! against. Models with flex (deformable) objects are refused at load, because their contacts
//! and ray hits carry no geom id.
//!
//! How: a small C shim (`src/shim.c`) owns `mjModel*` and `mjData*` behind an opaque handle, so
//! Rust never mirrors a MuJoCo struct. Arrays reach Rust as slices sized by the shim from the
//! model's own sizes; every index is bounds-checked here (None or Err, never undefined
//! behaviour); `unsafe` appears only at the FFI calls.
//!
//! MuJoCo's log messages come to Rust: before the first load the shim installs one log handler
//! for the process (`mju_setLogHandler`, MuJoCo 4.0's replacement for `mju_user_warning` and
//! `mju_user_error`), which calls this crate. A warning is printed with `eprintln!`, so a test
//! harness captures it with the test that raised it (and shows it if that test fails); it never
//! reaches the process's raw output, where it could land inside another test's verdict line.
//! Nothing is written to `MUJOCO_LOG.TXT`. A runtime error (`mju_error`) still ends the process,
//! as MuJoCo specifies (its error handlers must not return): the message, naming the thread that
//! raised it, goes to the process's stderr in one write, not into a captured buffer that would
//! end with the process, and the process exits with status 1. Nothing unwinds into MuJoCo's C
//! frames. This API checks its inputs so that none of its calls can raise one.
//!
//! When derived quantities are valid: loading and [`Model::reset`] run `mj_forward`, so poses,
//! contacts and sensors describe the initial state. `mj_step` computes them before it
//! integrates, so after [`Model::step`] they describe the state at the start of that step; call
//! [`Model::forward`] to bring them to the new `qpos` (for example after [`Model::set_qpos`] or
//! [`Model::set_mocap`]).
//!
//! Linking a dependent's binary: this crate's own tests carry an rpath to the wheel. Cargo gives
//! that link argument to this package only, so a crate that depends on vigil-mujoco and builds a
//! binary adds `-Wl,-rpath,$DEP_MUJOCO_LIB_DIR` in its build script (`links = "mujoco"`).

use std::ffi::{c_char, c_int, c_uchar, c_void, CStr, CString};
use std::fmt;
use std::ptr::NonNull;
use std::sync::{Mutex, Once, PoisonError};

/// The MuJoCo version this crate is written and tested against; loading refuses any other.
pub const MUJOCO_VERSION: &str = "4.0.0";

/// The highest actuator group MuJoCo can disable: `mjOption.disableactuator` is a bitfield over
/// groups 0..=30 (mjACTUATORDISABLED in mjmacro.h); actuators in other groups always act.
pub const MAX_ACTUATOR_GROUP: u32 = 30;

mod ffi {
    use std::ffi::{c_char, c_int, c_uchar, c_void};

    /// The shim's `vg_handle` (mjModel* and mjData*), never dereferenced in Rust.
    #[repr(C)]
    pub struct Handle {
        _opaque: [u8; 0],
    }

    extern "C" {
        pub fn vg_set_log(f: extern "C" fn(level: c_int, subject: *const c_char, body: *const c_char));
        pub fn vg_version_string() -> *const c_char;
        pub fn vg_version_number() -> c_int;
        pub fn vg_header_version() -> c_int;
        pub fn vg_count(h: *const Handle, what: c_int) -> i64;
        pub fn vg_joint_types(out: *mut c_int);
        pub fn vg_solid_types(out: *mut c_int);
        // The shim's field tables, read by the unit test that checks the Num / Int order.
        #[cfg(test)]
        pub fn vg_num_count() -> c_int;
        #[cfg(test)]
        pub fn vg_int_count() -> c_int;
        #[cfg(test)]
        pub fn vg_num_name(f: c_int) -> *const c_char;
        #[cfg(test)]
        pub fn vg_int_name(f: c_int) -> *const c_char;
        pub fn vg_num(h: *mut Handle, f: c_int, rows: *mut i64, cols: *mut i64) -> *mut f64;
        pub fn vg_int(h: *mut Handle, f: c_int, rows: *mut i64, cols: *mut i64) -> *mut c_int;
        #[allow(clippy::too_many_arguments)]
        pub fn vg_load(
            name: *const c_char,
            xml: *const c_char,
            xml_len: c_int,
            nasset: c_int,
            asset_names: *const *const c_char,
            asset_bufs: *const *const c_void,
            asset_lens: *const c_int,
            err: *mut c_char,
            err_sz: c_int,
        ) -> *mut Handle;
        pub fn vg_free(h: *mut Handle);
        pub fn vg_timestep(h: *const Handle) -> f64;
        pub fn vg_time(h: *const Handle) -> f64;
        pub fn vg_step(h: *mut Handle);
        pub fn vg_forward(h: *mut Handle);
        pub fn vg_reset(h: *mut Handle);
        pub fn vg_disableactuator(h: *const Handle) -> c_int;
        pub fn vg_set_disableactuator(h: *mut Handle, bits: c_int);
        pub fn vg_name2id(h: *const Handle, kind: c_int, name: *const c_char) -> c_int;
        pub fn vg_id2name(h: *const Handle, kind: c_int, id: c_int) -> *const c_char;
        pub fn vg_body_velocity(h: *const Handle, body: c_int, res: *mut f64);
        pub fn vg_ncon(h: *const Handle) -> c_int;
        pub fn vg_contact(
            h: *const Handle,
            i: c_int,
            geom: *mut c_int,
            pos: *mut f64,
            frame: *mut f64,
            dist: *mut f64,
            force: *mut f64,
        );
        pub fn vg_state_size(h: *const Handle) -> i64;
        pub fn vg_get_state(h: *const Handle, out: *mut f64);
        #[allow(clippy::too_many_arguments)]
        pub fn vg_ray(
            h: *const Handle,
            pnt: *const f64,
            vec: *const f64,
            geomgroup: *const c_uchar,
            flg_static: c_int,
            bodyexclude: c_int,
            geomid: *mut c_int,
            normal: *mut f64,
        ) -> f64;
        #[allow(clippy::too_many_arguments)]
        pub fn vg_multi_ray(
            h: *mut Handle,
            pnt: *const f64,
            vec: *const f64,
            geomgroup: *const c_uchar,
            flg_static: c_int,
            bodyexclude: c_int,
            geomid: *mut c_int,
            dist: *mut f64,
            normal: *mut f64,
            nray: c_int,
            cutoff: f64,
        );
    }
}

/// The version string the linked libmujoco reports (`mj_versionString`).
pub fn version() -> String {
    // SAFETY: mj_versionString returns a static NUL-terminated string.
    unsafe { CStr::from_ptr(ffi::vg_version_string()) }.to_string_lossy().into_owned()
}

/// Object kinds that have names and ids.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Obj {
    Body,
    Joint,
    Geom,
    Site,
    Actuator,
    Sensor,
}

impl Obj {
    /// The shim's code for this kind (also its vg_count code).
    fn code(self) -> c_int {
        match self {
            Obj::Body => 0,
            Obj::Joint => 1,
            Obj::Geom => 2,
            Obj::Site => 3,
            Obj::Actuator => 4,
            Obj::Sensor => 5,
        }
    }
}

// vg_count codes beyond the Obj kinds (src/shim.c).
const COUNT_NU: c_int = 6;
const COUNT_NV: c_int = 8;
const COUNT_NMOCAP: c_int = 9;
const COUNT_NFLEX: c_int = 11;
const COUNT_NBVH: c_int = 12;
const COUNT_NBVHSTATIC: c_int = 13;
const COUNT_NBVHDYNAMIC: c_int = 14;

/// A joint's type; it decides how many `qpos` and `qvel` entries the joint owns.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum JointType {
    /// Position (3) and orientation quaternion (4) in the world; 6 velocity dofs.
    Free,
    /// Orientation quaternion relative to the parent; 3 velocity dofs.
    Ball,
    /// Distance along the joint axis.
    Slide,
    /// Angle (rad) about the joint axis.
    Hinge,
}

impl JointType {
    const ALL: [JointType; 4] = [JointType::Free, JointType::Ball, JointType::Slide, JointType::Hinge];

    /// Entries of `qpos` the joint owns: 7, 4, 1, 1.
    pub const fn nq(self) -> usize {
        match self {
            JointType::Free => 7,
            JointType::Ball => 4,
            JointType::Slide | JointType::Hinge => 1,
        }
    }

    /// Entries of `qvel` (dofs) the joint owns: 6, 3, 1, 1.
    pub const fn nv(self) -> usize {
        match self {
            JointType::Free => 6,
            JointType::Ball => 3,
            JointType::Slide | JointType::Hinge => 1,
        }
    }
}

/// One contact from the last `mj_forward` (or the start of the last step).
#[derive(Clone, Debug, PartialEq)]
pub struct Contact {
    /// MuJoCo's `geom[0]`; the normal points from it to `geom2`.
    pub geom1: usize,
    /// MuJoCo's `geom[1]`.
    pub geom2: usize,
    /// Contact point in the world (midway between the surfaces).
    pub pos: [f64; 3],
    /// Contact frame, row-major: the normal (rows 0..3), then the two tangents.
    pub frame: [f64; 9],
    /// Signed distance between the surfaces; negative is penetration.
    pub dist: f64,
    /// Force (normal, tangent 1, tangent 2) then torque, in the contact frame (`mj_contactForce`).
    pub force: [f64; 6],
}

/// A body's velocity at the origin of its frame, in world coordinates.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Velocity {
    /// m/s.
    pub linear: [f64; 3],
    /// rad/s.
    pub angular: [f64; 3],
}

/// Where a ray met a geom.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RayHit {
    /// x in origin + x·dir, in units of |dir|.
    pub dist: f64,
    pub geom: usize,
    /// Unit surface normal at the hit, pointing out of the geom whichever side the ray came from
    /// (MuJoCo 4.0's `normal` output).
    pub normal: [f64; 3],
}

/// The geom types [`Model::set_geom_size`] resizes, in the shim's vg_solid_types order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Solid {
    Sphere,
    Capsule,
    Ellipsoid,
    Cylinder,
    Box,
}

impl Solid {
    const ALL: [Solid; 5] = [Solid::Sphere, Solid::Capsule, Solid::Ellipsoid, Solid::Cylinder, Solid::Box];

    /// How many of the 3 size entries the type uses (MJCF geom size: radius; radius and
    /// half-length; three radii or half-sizes).
    fn used(self) -> usize {
        match self {
            Solid::Sphere => 1,
            Solid::Capsule | Solid::Cylinder => 2,
            Solid::Ellipsoid | Solid::Box => 3,
        }
    }

    /// The compiler's bounding-sphere radius (`geom_rbound`) and geom-frame bounding box
    /// half-sizes (`geom_aabb`, centred on the geom) for a size. The unit test
    /// `geom_resize_matches_a_fresh_compile` holds both to MuJoCo's own compile.
    fn bounds(self, s: [f64; 3]) -> (f64, [f64; 3]) {
        match self {
            Solid::Sphere => (s[0], [s[0]; 3]),
            Solid::Capsule => (s[0] + s[1], [s[0], s[0], s[0] + s[1]]),
            Solid::Ellipsoid => (s[0].max(s[1]).max(s[2]), s),
            Solid::Cylinder => ((s[0] * s[0] + s[1] * s[1]).sqrt(), [s[0], s[0], s[1]]),
            Solid::Box => ((s[0] * s[0] + s[1] * s[1] + s[2] * s[2]).sqrt(), s),
        }
    }
}

/// Rotation matrix (row-major) of a unit quaternion (w, x, y, z), as mju_quat2Mat.
fn quat_mat(q: [f64; 4]) -> [[f64; 3]; 3] {
    let [w, x, y, z] = q;
    [
        [w * w + x * x - y * y - z * z, 2.0 * (x * y - w * z), 2.0 * (x * z + w * y)],
        [2.0 * (x * y + w * z), w * w - x * x + y * y - z * z, 2.0 * (y * z - w * x)],
        [2.0 * (x * z - w * y), 2.0 * (y * z + w * x), w * w - x * x - y * y + z * z],
    ]
}

/// (centre, half-size) of the union of two boxes given as (centre, half-size).
fn union_box(a: [f64; 6], b: [f64; 6]) -> [f64; 6] {
    let mut out = [0.0; 6];
    for k in 0..3 {
        let lo = (a[k] - a[k + 3]).min(b[k] - b[k + 3]);
        let hi = (a[k] + a[k + 3]).max(b[k] + b[k + 3]);
        out[k] = 0.5 * (lo + hi);
        out[k + 3] = 0.5 * (hi - lo);
    }
    out
}

// The shim's array fields, in the order of its VG_NUM_FIELDS / VG_INT_FIELDS tables (checked
// against vg_num_name / vg_int_name by the unit test below).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Num {
    Qpos,
    Qvel,
    Ctrl,
    ActuatorForce,
    Xpos,
    Xquat,
    Xmat,
    SiteXpos,
    SiteXmat,
    GeomXpos,
    GeomXmat,
    SubtreeCom,
    Cvel,
    MocapPos,
    MocapQuat,
    XfrcApplied,
    QfrcApplied,
    Sensordata,
    BodyMass,
    DofDamping,
    DofFrictionloss,
    GeomSize,
    GeomAabb,
    GeomRbound,
    GeomPos,
    GeomQuat,
    BodyIpos,
    BodyIquat,
    BvhAabb,
}

#[cfg(test)]
const NUM_NAMES: [&str; 29] = [
    "qpos",
    "qvel",
    "ctrl",
    "actuator_force",
    "xpos",
    "xquat",
    "xmat",
    "site_xpos",
    "site_xmat",
    "geom_xpos",
    "geom_xmat",
    "subtree_com",
    "cvel",
    "mocap_pos",
    "mocap_quat",
    "xfrc_applied",
    "qfrc_applied",
    "sensordata",
    "body_mass",
    "dof_damping",
    "dof_frictionloss",
    "geom_size",
    "geom_aabb",
    "geom_rbound",
    "geom_pos",
    "geom_quat",
    "body_ipos",
    "body_iquat",
    "bvh_aabb",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Int {
    BodyParentid,
    BodyMocapid,
    GeomBodyid,
    JntType,
    JntQposadr,
    JntDofadr,
    SensorAdr,
    SensorDim,
    ActuatorCtrladr,
    ActuatorCtrlnum,
    ActuatorOutadr,
    ActuatorOutnum,
    GeomType,
    BodyBvhadr,
    BodyBvhnum,
    BvhChild,
    BvhNodeid,
}

#[cfg(test)]
const INT_NAMES: [&str; 17] = [
    "body_parentid",
    "body_mocapid",
    "geom_bodyid",
    "jnt_type",
    "jnt_qposadr",
    "jnt_dofadr",
    "sensor_adr",
    "sensor_dim",
    "actuator_ctrladr",
    "actuator_ctrlnum",
    "actuator_outadr",
    "actuator_outnum",
    "geom_type",
    "body_bvhadr",
    "body_bvhnum",
    "bvh_child",
    "bvh_nodeid",
];

/// The model's VFS file name; asset names must differ from it.
const VFS_NAME: &CStr = c"vigil-model.xml";
const ERR_LEN: usize = 1024;

/// One load at a time in this process: serialising the parser costs nothing next to compiling a
/// model, and nothing here relies on MuJoCo's parser being reentrant.
static LOAD_LOCK: Mutex<()> = Mutex::new(());

/// MuJoCo's log levels in the shim's codes (vg_log_handler in shim.c).
const LOG_DEBUG: c_int = 0;
const LOG_INFO: c_int = 1;
const LOG_WARNING: c_int = 2;
const LOG_ERROR: c_int = 3;

/// The log handler is installed once per process, before the first load.
static LOG_HANDLER: Once = Once::new();

fn install_log_handler() {
    // SAFETY: mujoco_log is a valid extern "C" function for the whole process; vg_set_log stores
    // it and makes MuJoCo's handler call it.
    LOG_HANDLER.call_once(|| unsafe { ffi::vg_set_log(mujoco_log) });
}

/// One log message as printed: "MuJoCo warning: <subject>", then MuJoCo's body on the next lines
/// when it gives one.
fn log_text(level: c_int, subject: &str, body: Option<&str>) -> String {
    let kind = match level {
        LOG_ERROR => "error",
        LOG_WARNING => "warning",
        LOG_INFO => "info",
        LOG_DEBUG => "debug",
        _ => "message",
    };
    match body.map(str::trim_end).filter(|b| !b.is_empty()) {
        Some(b) => format!("MuJoCo {kind}: {}\n{b}", subject.trim_end()),
        None => format!("MuJoCo {kind}: {}", subject.trim_end()),
    }
}

/// The text written for a MuJoCo error, which ends the process: the message, the thread that
/// raised it (a test harness names each test's thread after the test), and why the process ends.
fn error_text(text: &str, thread: Option<&str>) -> String {
    let on = thread.map(|t| format!(" (on thread '{t}')")).unwrap_or_default();
    format!("{text}{on}\nvigil-mujoco: a MuJoCo error ends the process (MuJoCo's error handlers must not return)\n")
}

/// MuJoCo's log handler, called by the shim's handler on the thread that raised the message.
///
/// A warning (or an enabled info or debug message) goes through `eprintln!`, so a test harness
/// captures it with the test that raised it; it never reaches the process's raw output.
///
/// An error must not return: MuJoCo's rule for error handlers (its own default handler calls
/// `exit`), since MuJoCo's code after `mju_error` assumes it never continues. A captured buffer
/// would end with the process unread, so the whole message, naming the thread, goes to the
/// process's stderr (fd 2) in one `write_all`, and the process exits with status 1, as MuJoCo's
/// default handler does.
///
/// Nothing may unwind out of this function: a panic crossing MuJoCo's C frames is undefined
/// behaviour (they are not "C-unwind"), so every call that can panic runs inside `catch_unwind`.
/// This is an `extern "C"` function, so a panic that still escaped would abort the process.
extern "C" fn mujoco_log(level: c_int, subject: *const c_char, body: *const c_char) {
    let text = {
        // SAFETY: MuJoCo passes its message's NUL-terminated subject (a char[1024]) and either
        // NULL or a NUL-terminated body; both live for this call.
        let subject = unsafe { CStr::from_ptr(subject) }.to_string_lossy();
        let body = (!body.is_null()).then(|| unsafe { CStr::from_ptr(body) }.to_string_lossy());
        log_text(level, &subject, body.as_deref())
    };
    if level == LOG_ERROR {
        let thread = std::panic::catch_unwind(|| std::thread::current().name().map(str::to_owned)).ok().flatten();
        let message = error_text(&text, thread.as_deref());
        let _ = std::io::Write::write_all(&mut std::io::stderr().lock(), message.as_bytes());
        std::process::exit(1);
    }
    // eprintln! panics if stderr cannot be written.
    let _ = std::panic::catch_unwind(|| eprintln!("{text}"));
}

fn check_version() -> Result<(), String> {
    let v = version();
    if v != MUJOCO_VERSION {
        return Err(format!("libmujoco reports version {v}; vigil-mujoco needs exactly {MUJOCO_VERSION}"));
    }
    // SAFETY: plain value getters.
    let (lib, header) = unsafe { (ffi::vg_version_number(), ffi::vg_header_version()) };
    if lib != header {
        return Err(format!(
            "libmujoco's version number {lib} differs from the headers the shim was compiled against ({header})"
        ));
    }
    Ok(())
}

fn to_usize(n: i64) -> usize {
    usize::try_from(n).expect("vigil-mujoco: MuJoCo reported a negative size")
}

fn finite(v: &[f64], what: &str) -> Result<(), String> {
    match v.iter().position(|x| !x.is_finite()) {
        Some(i) => Err(format!("{what}[{i}] is {}, not a finite number", v[i])),
        None => Ok(()),
    }
}

fn non_negative(v: f64, what: &str) -> Result<(), String> {
    if v.is_finite() && v >= 0.0 {
        Ok(())
    } else {
        Err(format!("{what} must be finite and >= 0, got {v}"))
    }
}

/// A ray direction MuJoCo accepts: finite and not (near) zero (mjMINVAL = 1e-15).
fn check_dir(dir: &[f64; 3], what: &str) -> Result<(), String> {
    finite(dir, what)?;
    let norm = dir.iter().map(|x| x * x).sum::<f64>().sqrt();
    if norm < 1e-15 {
        return Err(format!("{what} has length {norm}; a ray needs a nonzero direction"));
    }
    Ok(())
}

/// MuJoCo's ray result: distance -1 is no hit.
fn hit(dist: f64, geom: c_int, normal: [f64; 3]) -> Option<RayHit> {
    if dist < 0.0 {
        return None;
    }
    let geom = usize::try_from(geom).expect("vigil-mujoco: ray hit without a geom id (flex models are refused at load)");
    Some(RayHit { dist, geom, normal })
}

/// A loaded MuJoCo model with its simulation data. Dropping it frees both.
///
/// `Send` (it can move to another thread), not `Sync`: MuJoCo's mjData is not safe to share.
pub struct Model {
    h: NonNull<ffi::Handle>,
    /// MuJoCo's mjtJoint values in [`JointType::ALL`] order.
    joint_codes: [c_int; 4],
    /// MuJoCo's mjtGeom values in [`Solid::ALL`] order.
    solid_codes: [c_int; 5],
}

// SAFETY: the handle is owned by this Model alone; mjModel and mjData hold no thread-affine
// state, and the only global MuJoCo state the shim sets (the log handler) is set once, through
// LOG_HANDLER, before the first load. Model is deliberately not Sync.
unsafe impl Send for Model {}

impl Drop for Model {
    fn drop(&mut self) {
        // SAFETY: the handle came from vg_load and is freed exactly once, here.
        unsafe { ffi::vg_free(self.h.as_ptr()) }
    }
}

impl fmt::Debug for Model {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Model")
            .field("nbody", &self.nbody())
            .field("njnt", &self.njnt())
            .field("ngeom", &self.ngeom())
            .field("nu", &self.nu())
            .field("nmocap", &self.nmocap())
            .field("time", &self.time())
            .finish()
    }
}

impl Model {
    /// Compile an MJCF (or URDF) model from its text.
    pub fn from_xml(xml: &str) -> Result<Model, String> {
        Model::from_xml_with_assets(xml, &[])
    }

    /// Compile a model whose files (meshes, textures, included XML) are given in memory as
    /// (name, bytes); the XML refers to them by these names. MuJoCo's error text on failure.
    pub fn from_xml_with_assets(xml: &str, assets: &[(&str, &[u8])]) -> Result<Model, String> {
        check_version()?;
        install_log_handler();
        let xml_len = c_int::try_from(xml.len()).map_err(|_| format!("model XML is {} bytes, too large", xml.len()))?;
        let names = assets
            .iter()
            .map(|(n, _)| CString::new(*n).map_err(|_| format!("asset name {n:?} contains a NUL byte")))
            .collect::<Result<Vec<_>, _>>()?;
        let lens = assets
            .iter()
            .map(|(n, b)| c_int::try_from(b.len()).map_err(|_| format!("asset {n:?} is {} bytes, too large", b.len())))
            .collect::<Result<Vec<_>, _>>()?;
        let nasset = c_int::try_from(assets.len()).map_err(|_| "too many assets".to_string())?;
        let name_ptrs: Vec<*const c_char> = names.iter().map(|c| c.as_ptr()).collect();
        let buf_ptrs: Vec<*const c_void> = assets.iter().map(|(_, b)| b.as_ptr().cast()).collect();
        let mut err = vec![0 as c_char; ERR_LEN];
        let raw = {
            let _one_load = LOAD_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
            // SAFETY: every pointer is valid for the call: the XML for xml_len bytes, nasset
            // names (NUL-terminated), buffers and lengths, and an error buffer of ERR_LEN bytes.
            unsafe {
                ffi::vg_load(
                    VFS_NAME.as_ptr(),
                    xml.as_ptr().cast(),
                    xml_len,
                    nasset,
                    name_ptrs.as_ptr(),
                    buf_ptrs.as_ptr(),
                    lens.as_ptr(),
                    err.as_mut_ptr(),
                    ERR_LEN as c_int,
                )
            }
        };
        let Some(h) = NonNull::new(raw) else {
            // SAFETY: the shim leaves a NUL-terminated message within the ERR_LEN buffer.
            let msg = unsafe { CStr::from_ptr(err.as_ptr()) }.to_string_lossy().trim().to_string();
            return Err(if msg.is_empty() { "MuJoCo could not load the model".to_string() } else { msg });
        };
        let (mut joint_codes, mut solid_codes) = ([0 as c_int; 4], [0 as c_int; 5]);
        // SAFETY: write exactly 4 and 5 ints.
        unsafe {
            ffi::vg_joint_types(joint_codes.as_mut_ptr());
            ffi::vg_solid_types(solid_codes.as_mut_ptr());
        }
        let model = Model { h, joint_codes, solid_codes };
        let nflex = model.size(COUNT_NFLEX);
        if nflex > 0 {
            return Err(format!(
                "the model has {nflex} flex object(s); vigil-mujoco refuses flex models (their contacts and ray hits carry no geom id)"
            ));
        }
        Ok(model)
    }

    // ---- raw access (the only place slices are made) ------------------------------------------

    fn size(&self, what: c_int) -> usize {
        // SAFETY: reads one size from the model.
        to_usize(unsafe { ffi::vg_count(self.h.as_ptr(), what) })
    }

    fn num_raw(&self, f: Num) -> (*mut f64, usize, usize) {
        let (mut rows, mut cols) = (0i64, 0i64);
        // SAFETY: returns MuJoCo's array for field f and writes its shape.
        let p = unsafe { ffi::vg_num(self.h.as_ptr(), f as c_int, &mut rows, &mut cols) };
        let (rows, cols) = (to_usize(rows), to_usize(cols));
        assert!(rows == 0 || !p.is_null(), "vigil-mujoco: shim returned no array for {f:?}");
        (p, rows * cols, cols)
    }

    /// Field f as a slice, and its column count.
    fn nums(&self, f: Num) -> (&[f64], usize) {
        let (p, len, cols) = self.num_raw(f);
        if len == 0 {
            return (&[], cols);
        }
        // SAFETY: the shim returns MuJoCo's array for f with exactly len elements (the model's
        // own sizes), alive and in place as long as the handle; &self keeps the handle alive and
        // excludes every &mut use of it.
        (unsafe { std::slice::from_raw_parts(p, len) }, cols)
    }

    fn nums_mut(&mut self, f: Num) -> (&mut [f64], usize) {
        let (p, len, cols) = self.num_raw(f);
        if len == 0 {
            return (&mut [], cols);
        }
        // SAFETY: as in nums; &mut self makes this the only reference into the handle.
        (unsafe { std::slice::from_raw_parts_mut(p, len) }, cols)
    }

    fn ints(&self, f: Int) -> &[c_int] {
        let (mut rows, mut cols) = (0i64, 0i64);
        // SAFETY: returns MuJoCo's array for field f and writes its shape.
        let p = unsafe { ffi::vg_int(self.h.as_ptr(), f as c_int, &mut rows, &mut cols) };
        let len = to_usize(rows) * to_usize(cols);
        if len == 0 {
            return &[];
        }
        assert!(!p.is_null(), "vigil-mujoco: shim returned no array for {f:?}");
        // SAFETY: as in nums.
        unsafe { std::slice::from_raw_parts(p, len) }
    }

    fn int_at(&self, f: Int, i: usize) -> Option<c_int> {
        self.ints(f).get(i).copied()
    }

    /// An int field entry that is an index or address (None when negative, MuJoCo's "none").
    fn index_at(&self, f: Int, i: usize) -> Option<usize> {
        usize::try_from(self.int_at(f, i)?).ok()
    }

    /// Row i of an N-column field.
    fn row<const N: usize>(&self, f: Num, i: usize) -> Option<[f64; N]> {
        let (s, cols) = self.nums(f);
        assert_eq!(cols, N, "vigil-mujoco: field {f:?} has {cols} columns, not {N}");
        let start = i.checked_mul(N)?;
        s.get(start..start.checked_add(N)?)?.try_into().ok()
    }

    fn row_mut(&mut self, f: Num, i: usize, n: usize) -> Option<&mut [f64]> {
        let (s, cols) = self.nums_mut(f);
        assert_eq!(cols, n, "vigil-mujoco: field {f:?} has {cols} columns, not {n}");
        let start = i.checked_mul(n)?;
        s.get_mut(start..start.checked_add(n)?)
    }

    // ---- simulation ---------------------------------------------------------------------------

    /// Integration timestep (s), `mjOption.timestep`.
    pub fn timestep(&self) -> f64 {
        // SAFETY: reads one value.
        unsafe { ffi::vg_timestep(self.h.as_ptr()) }
    }

    /// Simulation time (s).
    pub fn time(&self) -> f64 {
        // SAFETY: reads one value.
        unsafe { ffi::vg_time(self.h.as_ptr()) }
    }

    /// One `mj_step`.
    pub fn step(&mut self) {
        // SAFETY: the handle is valid and exclusively borrowed.
        unsafe { ffi::vg_step(self.h.as_ptr()) }
    }

    /// `n` steps.
    pub fn step_n(&mut self, n: usize) {
        for _ in 0..n {
            self.step();
        }
    }

    /// `mj_forward`: positions, contacts, sensors and forces for the current state, no time step.
    pub fn forward(&mut self) {
        // SAFETY: the handle is valid and exclusively borrowed.
        unsafe { ffi::vg_forward(self.h.as_ptr()) }
    }

    /// `mj_resetData` (qpos0, zero velocities, controls and applied forces, time 0), then
    /// `mj_forward` so derived quantities describe the reset state.
    pub fn reset(&mut self) {
        // SAFETY: the handle is valid and exclusively borrowed.
        unsafe { ffi::vg_reset(self.h.as_ptr()) }
    }

    // ---- names and counts ---------------------------------------------------------------------

    /// The id of the named object, None if there is none.
    pub fn id(&self, kind: Obj, name: &str) -> Option<usize> {
        let c = CString::new(name).ok()?;
        // SAFETY: c is NUL-terminated and outlives the call.
        let id = unsafe { ffi::vg_name2id(self.h.as_ptr(), kind.code(), c.as_ptr()) };
        usize::try_from(id).ok()
    }

    /// The object's name; None if the id is out of range or the object is unnamed.
    pub fn name(&self, kind: Obj, id: usize) -> Option<String> {
        if id >= self.count(kind) {
            return None;
        }
        // SAFETY: id is in range (checked above).
        let p = unsafe { ffi::vg_id2name(self.h.as_ptr(), kind.code(), c_int::try_from(id).ok()?) };
        if p.is_null() {
            return None;
        }
        // SAFETY: a NUL-terminated name in the model's names buffer, alive for &self.
        Some(unsafe { CStr::from_ptr(p) }.to_string_lossy().into_owned())
    }

    /// Number of objects of a kind (bodies include the world body 0).
    pub fn count(&self, kind: Obj) -> usize {
        self.size(kind.code())
    }

    pub fn nbody(&self) -> usize {
        self.count(Obj::Body)
    }

    pub fn ngeom(&self) -> usize {
        self.count(Obj::Geom)
    }

    pub fn njnt(&self) -> usize {
        self.count(Obj::Joint)
    }

    /// Number of actuators. In MuJoCo 4.0 an actuator may own several controls and force
    /// outputs; [`Model::nu`] counts scalar controls.
    pub fn nactuator(&self) -> usize {
        self.count(Obj::Actuator)
    }

    /// Number of scalar controls (`dim(ctrl)`).
    pub fn nu(&self) -> usize {
        self.size(COUNT_NU)
    }

    /// Number of degrees of freedom (`dim(qvel)`).
    pub fn nv(&self) -> usize {
        self.size(COUNT_NV)
    }

    pub fn nmocap(&self) -> usize {
        self.size(COUNT_NMOCAP)
    }

    // ---- model structure ----------------------------------------------------------------------

    /// The body a geom belongs to.
    pub fn geom_body(&self, geom: usize) -> Option<usize> {
        self.index_at(Int::GeomBodyid, geom)
    }

    /// A body's parent (the world body 0 is its own parent).
    pub fn body_parent(&self, body: usize) -> Option<usize> {
        self.index_at(Int::BodyParentid, body)
    }

    /// A body's mass (kg).
    pub fn body_mass(&self, body: usize) -> Option<f64> {
        self.nums(Num::BodyMass).0.get(body).copied()
    }

    /// A geom's size parameters (MJCF `size`: a radius; radius and half-length; three radii or
    /// half-sizes; entries the type does not use are 0 from the compiler).
    pub fn geom_size(&self, geom: usize) -> Option<[f64; 3]> {
        self.row(Num::GeomSize, geom)
    }

    fn solid(&self, geom: usize) -> Option<Solid> {
        let code = self.int_at(Int::GeomType, geom)?;
        self.solid_codes.iter().position(|&c| c == code).map(|i| Solid::ALL[i])
    }

    /// Resize a sphere, capsule, ellipsoid, cylinder or box between steps (`geom_size`), and keep
    /// in step what MuJoCo's compiler derived from the size: the bounding sphere (`geom_rbound`),
    /// the geom's box (`geom_aabb`) and its body's bounding-volume tree (`bvh_aabb`, boxes in
    /// the body's inertial frame: the geom's leaf and every box above it), which collision
    /// culling and ray culling read. Each is needed: a grown geom loses its contacts with
    /// `geom_rbound` alone, and on a body with several geoms even with `geom_aabb` as well, until
    /// the body's tree is updated too (unit test `growing_without_every_bound_loses_contacts`).
    ///
    /// Mass and inertia are not recomputed (no `mj_setConst`), so this is for bodies whose mass
    /// does not follow the shape: mocap bodies (the simulator's people) or bodies with an
    /// explicit `<inertial>`. Entries the type does not use are stored as given; the used ones
    /// must be finite and > 0. The new shape shows from the next forward or step. Err for an
    /// out-of-range geom, another geom type (a plane, mesh, height field or SDF, whose size is
    /// not its collision shape), or a bad size.
    pub fn set_geom_size(&mut self, geom: usize, size: [f64; 3]) -> Result<(), String> {
        let n = self.ngeom();
        if geom >= n {
            return Err(format!("geom {geom} out of range (ngeom = {n})"));
        }
        let solid = self
            .solid(geom)
            .ok_or_else(|| format!("geom {geom} is not a sphere, capsule, ellipsoid, cylinder or box, so its size is not resizable here"))?;
        finite(&size, "size")?;
        if let Some(i) = (0..solid.used()).find(|&i| size[i] <= 0.0) {
            return Err(format!("geom {geom} ({solid:?}): size[{i}] must be > 0, got {}", size[i]));
        }
        if self.size(COUNT_NBVHDYNAMIC) != 0 || self.size(COUNT_NBVH) != self.size(COUNT_NBVHSTATIC) {
            return Err("the model has dynamic bounding volumes; set_geom_size updates only the compiled (static) tree".into());
        }
        let missing = |what: &str| format!("geom {geom}: no {what}");
        let body = self.geom_body(geom).ok_or_else(|| missing("body"))?;
        let adr = self.index_at(Int::BodyBvhadr, body).ok_or_else(|| missing("bounding-volume tree"))?;
        let num = self.index_at(Int::BodyBvhnum, body).ok_or_else(|| missing("bounding-volume tree"))?;
        let geom_code = c_int::try_from(geom).map_err(|_| missing("id"))?;
        let child = |node: usize, k: usize| -> Option<usize> {
            // Children are offsets from the body's root; -1 is none.
            let c = usize::try_from(*self.ints(Int::BvhChild).get(2 * node + k)?).ok()?;
            (c < num).then_some(adr + c)
        };
        let leaf = (adr..adr + num)
            .find(|&i| self.int_at(Int::BvhNodeid, i) == Some(geom_code))
            .ok_or_else(|| missing("leaf in its body's bounding-volume tree"))?;
        let children: Vec<Vec<usize>> = (adr..adr + num).map(|node| (0..2).filter_map(|k| child(node, k)).collect()).collect();
        let mut parent = vec![None; num];
        for (i, cs) in children.iter().enumerate() {
            for &c in cs {
                parent[c - adr] = Some(adr + i);
            }
        }

        // The geom's box in the body's inertial frame: R = Ri^T Rg, centre = Ri^T (pg - pi) + R cg,
        // half-size_k = sum_j |R_kj| h_j (the box around the rotated geom box, as the compiler makes it).
        let (rbound, half) = solid.bounds(size);
        let aabb = self.row::<6>(Num::GeomAabb, geom).ok_or_else(|| missing("aabb"))?;
        let (pg, qg) = (self.row::<3>(Num::GeomPos, geom), self.row::<4>(Num::GeomQuat, geom));
        let (pi, qi) = (self.row::<3>(Num::BodyIpos, body), self.row::<4>(Num::BodyIquat, body));
        let (pg, qg, pi, qi) = (pg.ok_or_else(|| missing("pos"))?, qg.ok_or_else(|| missing("quat"))?, pi.ok_or_else(|| missing("body frame"))?, qi.ok_or_else(|| missing("body frame"))?);
        let (ri, rg) = (quat_mat(qi), quat_mat(qg));
        let mut node_box = [0.0; 6];
        for k in 0..3 {
            let r: [f64; 3] = std::array::from_fn(|j| (0..3).map(|l| ri[l][k] * rg[l][j]).sum());
            node_box[k] = (0..3).map(|j| ri[j][k] * (pg[j] - pi[j]) + r[j] * aabb[j]).sum();
            node_box[k + 3] = (0..3).map(|j| r[j].abs() * half[j]).sum();
        }

        self.row_mut(Num::GeomSize, geom, 3).ok_or_else(|| missing("size"))?.copy_from_slice(&size);
        *self.nums_mut(Num::GeomRbound).0.get_mut(geom).ok_or_else(|| missing("rbound"))? = rbound;
        let geom_aabb = [aabb[0], aabb[1], aabb[2], half[0], half[1], half[2]];
        self.row_mut(Num::GeomAabb, geom, 6).ok_or_else(|| missing("aabb"))?.copy_from_slice(&geom_aabb);
        self.row_mut(Num::BvhAabb, leaf, 6).ok_or_else(|| missing("leaf box"))?.copy_from_slice(&node_box);
        // Every box above the leaf is the union of its children's (at most num levels: a tree).
        let mut node = leaf;
        for _ in 0..num {
            let Some(p) = parent[node - adr] else { break };
            let boxes: Vec<[f64; 6]> = children[p - adr].iter().filter_map(|&c| self.row::<6>(Num::BvhAabb, c)).collect();
            let merged = boxes.into_iter().reduce(union_box).ok_or_else(|| missing("child boxes"))?;
            self.row_mut(Num::BvhAabb, p, 6).ok_or_else(|| missing("node box"))?.copy_from_slice(&merged);
            node = p;
        }
        Ok(())
    }

    pub fn joint_type(&self, joint: usize) -> Option<JointType> {
        let code = self.int_at(Int::JntType, joint)?;
        let i = self.joint_codes.iter().position(|&c| c == code)?;
        Some(JointType::ALL[i])
    }

    /// The joint's type, qpos address and dof address.
    fn joint(&self, joint: usize) -> Option<(JointType, usize, usize)> {
        Some((self.joint_type(joint)?, self.index_at(Int::JntQposadr, joint)?, self.index_at(Int::JntDofadr, joint)?))
    }

    fn joint_err(&self, joint: usize) -> String {
        format!("joint {joint} out of range (njnt = {})", self.njnt())
    }

    /// Address of the joint's first dof in `qvel` (and in the dof arrays).
    pub fn joint_dof_adr(&self, joint: usize) -> Option<usize> {
        self.joint(joint).map(|(_, _, dof)| dof)
    }

    // ---- joint state --------------------------------------------------------------------------

    /// The joint's `qpos` entries (7, 4, 1 or 1 by type).
    pub fn qpos(&self, joint: usize) -> Option<Vec<f64>> {
        let (ty, adr, _) = self.joint(joint)?;
        self.nums(Num::Qpos).0.get(adr..adr + ty.nq()).map(<[f64]>::to_vec)
    }

    /// The joint's `qvel` entries (6, 3, 1 or 1 by type).
    pub fn qvel(&self, joint: usize) -> Option<Vec<f64>> {
        let (ty, _, adr) = self.joint(joint)?;
        self.nums(Num::Qvel).0.get(adr..adr + ty.nv()).map(<[f64]>::to_vec)
    }

    /// Set the joint's `qpos` entries; the length must match its type. Quaternions are stored as
    /// given (MuJoCo normalises them when it integrates).
    pub fn set_qpos(&mut self, joint: usize, v: &[f64]) -> Result<(), String> {
        let (ty, adr, _) = self.joint(joint).ok_or_else(|| self.joint_err(joint))?;
        self.set_joint_slice(Num::Qpos, joint, ty, adr, ty.nq(), v)
    }

    /// Set the joint's `qvel` entries; the length must match its type.
    pub fn set_qvel(&mut self, joint: usize, v: &[f64]) -> Result<(), String> {
        let (ty, _, adr) = self.joint(joint).ok_or_else(|| self.joint_err(joint))?;
        self.set_joint_slice(Num::Qvel, joint, ty, adr, ty.nv(), v)
    }

    fn set_joint_slice(&mut self, f: Num, joint: usize, ty: JointType, adr: usize, n: usize, v: &[f64]) -> Result<(), String> {
        if v.len() != n {
            return Err(format!("joint {joint} is {ty:?}: {f:?} takes {n} values, got {}", v.len()));
        }
        finite(v, "value")?;
        let s = self.nums_mut(f).0.get_mut(adr..adr + n).ok_or_else(|| format!("joint {joint}: {f:?} address out of range"))?;
        s.copy_from_slice(v);
        Ok(())
    }

    // ---- actuators ----------------------------------------------------------------------------

    /// (address, count) of an actuator's controls or force outputs.
    fn actuator_span(&self, actuator: usize, adr: Int, num: Int) -> Result<(usize, usize), String> {
        let n = self.nactuator();
        if actuator >= n {
            return Err(format!("actuator {actuator} out of range (nactuator = {n})"));
        }
        let a = self.index_at(adr, actuator).ok_or_else(|| format!("actuator {actuator} has no {adr:?}"))?;
        let k = self.index_at(num, actuator).ok_or_else(|| format!("actuator {actuator} has no {num:?}"))?;
        Ok((a, k))
    }

    /// The `ctrl` index of a single-control actuator.
    fn ctrl_index(&self, actuator: usize) -> Result<usize, String> {
        match self.actuator_span(actuator, Int::ActuatorCtrladr, Int::ActuatorCtrlnum)? {
            (a, 1) => Ok(a),
            (_, k) => Err(format!("actuator {actuator} has {k} controls; set_ctrl and ctrl address one-control actuators")),
        }
    }

    /// Set the control of a one-control actuator (MuJoCo clamps it to ctrlrange when limited).
    pub fn set_ctrl(&mut self, actuator: usize, v: f64) -> Result<(), String> {
        finite(&[v], "ctrl")?;
        let i = self.ctrl_index(actuator)?;
        let slot = self.nums_mut(Num::Ctrl).0.get_mut(i).ok_or_else(|| format!("actuator {actuator}: ctrl address out of range"))?;
        *slot = v;
        Ok(())
    }

    /// The control of a one-control actuator.
    pub fn ctrl(&self, actuator: usize) -> Option<f64> {
        let i = self.ctrl_index(actuator).ok()?;
        self.nums(Num::Ctrl).0.get(i).copied()
    }

    /// Disable (or re-enable) every actuator in `group` (0..=30): bit `group` of
    /// `mjOption.disableactuator`. A disabled actuator produces no force and its activation is
    /// not integrated; its `ctrl` stays as set. This is how a cut drive (the safety controller
    /// removing torque) is modelled. Takes effect at the next forward or step.
    pub fn set_actuator_group_disabled(&mut self, group: u32, disabled: bool) -> Result<(), String> {
        if group > MAX_ACTUATOR_GROUP {
            return Err(format!("actuator group {group} out of range (MuJoCo disables groups 0..={MAX_ACTUATOR_GROUP})"));
        }
        let bit: c_int = 1 << group;
        // SAFETY: reads and writes one int of the model's options; &mut self is exclusive.
        unsafe {
            let bits = ffi::vg_disableactuator(self.h.as_ptr());
            ffi::vg_set_disableactuator(self.h.as_ptr(), if disabled { bits | bit } else { bits & !bit });
        }
        Ok(())
    }

    /// Whether `group`'s actuators are disabled. Groups above 30 never are (MuJoCo's rule).
    pub fn actuator_group_disabled(&self, group: u32) -> bool {
        // SAFETY: reads one int of the model's options.
        let bits = unsafe { ffi::vg_disableactuator(self.h.as_ptr()) };
        group <= MAX_ACTUATOR_GROUP && (bits >> group) & 1 == 1
    }

    /// The force of a one-output actuator, in actuation space (`actuator_force`).
    pub fn actuator_force(&self, actuator: usize) -> Option<f64> {
        match self.actuator_span(actuator, Int::ActuatorOutadr, Int::ActuatorOutnum).ok()? {
            (a, 1) => self.nums(Num::ActuatorForce).0.get(a).copied(),
            _ => None,
        }
    }

    // ---- poses --------------------------------------------------------------------------------

    /// Body frame origin in the world.
    pub fn body_xpos(&self, body: usize) -> Option<[f64; 3]> {
        self.row(Num::Xpos, body)
    }

    /// Body frame orientation (w, x, y, z).
    pub fn body_xquat(&self, body: usize) -> Option<[f64; 4]> {
        self.row(Num::Xquat, body)
    }

    /// Body frame orientation as a row-major 3x3 matrix.
    pub fn body_xmat(&self, body: usize) -> Option<[f64; 9]> {
        self.row(Num::Xmat, body)
    }

    pub fn site_xpos(&self, site: usize) -> Option<[f64; 3]> {
        self.row(Num::SiteXpos, site)
    }

    pub fn site_xmat(&self, site: usize) -> Option<[f64; 9]> {
        self.row(Num::SiteXmat, site)
    }

    pub fn geom_xpos(&self, geom: usize) -> Option<[f64; 3]> {
        self.row(Num::GeomXpos, geom)
    }

    pub fn geom_xmat(&self, geom: usize) -> Option<[f64; 9]> {
        self.row(Num::GeomXmat, geom)
    }

    /// Centre of mass of the subtree rooted at the body.
    pub fn subtree_com(&self, body: usize) -> Option<[f64; 3]> {
        self.row(Num::SubtreeCom, body)
    }

    // ---- velocities ---------------------------------------------------------------------------

    /// MuJoCo's `cvel` (rot:lin), about the centre of mass of the body's kinematic tree, in
    /// world orientation. For the velocity of the body itself use [`Model::body_velocity`].
    pub fn body_cvel(&self, body: usize) -> Option<[f64; 6]> {
        self.row(Num::Cvel, body)
    }

    /// Linear and angular velocity of the body frame's origin, in world coordinates
    /// (`mj_objectVelocity` on the body frame, flg_local = 0). Like the poses, it is computed by
    /// forward (or at the start of a step), so call [`Model::forward`] after [`Model::set_qvel`].
    pub fn body_velocity(&self, body: usize) -> Option<Velocity> {
        if body >= self.nbody() {
            return None;
        }
        let mut res = [0.0f64; 6];
        // SAFETY: body is in range; res holds 6 values.
        unsafe { ffi::vg_body_velocity(self.h.as_ptr(), c_int::try_from(body).ok()?, res.as_mut_ptr()) };
        Some(Velocity { angular: [res[0], res[1], res[2]], linear: [res[3], res[4], res[5]] })
    }

    // ---- inputs -------------------------------------------------------------------------------

    /// Place a mocap body (pos, quaternion w x y z; MuJoCo normalises the quaternion). Err if the
    /// body is out of range or not a mocap body. Its pose shows after the next forward or step.
    pub fn set_mocap(&mut self, body: usize, pos: [f64; 3], quat: [f64; 4]) -> Result<(), String> {
        let n = self.nbody();
        let id = self.int_at(Int::BodyMocapid, body).ok_or_else(|| format!("body {body} out of range (nbody = {n})"))?;
        let m = usize::try_from(id).map_err(|_| format!("body {body} is not a mocap body"))?;
        finite(&pos, "pos")?;
        finite(&quat, "quat")?;
        if quat.iter().map(|x| x * x).sum::<f64>() < 1e-30 {
            return Err("mocap quaternion is zero".to_string());
        }
        self.row_mut(Num::MocapPos, m, 3).ok_or("mocap id out of range")?.copy_from_slice(&pos);
        self.row_mut(Num::MocapQuat, m, 4).ok_or("mocap id out of range")?.copy_from_slice(&quat);
        Ok(())
    }

    /// Force (3) then torque (3) applied to the body at its centre of mass, world frame,
    /// held until changed or cleared.
    pub fn set_xfrc_applied(&mut self, body: usize, wrench: [f64; 6]) -> Result<(), String> {
        finite(&wrench, "wrench")?;
        let n = self.nbody();
        self.row_mut(Num::XfrcApplied, body, 6)
            .ok_or_else(|| format!("body {body} out of range (nbody = {n})"))?
            .copy_from_slice(&wrench);
        Ok(())
    }

    /// Zero every body's applied wrench.
    pub fn clear_xfrc_applied(&mut self) {
        self.nums_mut(Num::XfrcApplied).0.fill(0.0);
    }

    /// Generalized force applied to one dof, held until changed.
    pub fn set_qfrc_applied(&mut self, dof: usize, v: f64) -> Result<(), String> {
        finite(&[v], "qfrc")?;
        let n = self.nv();
        *self.nums_mut(Num::QfrcApplied).0.get_mut(dof).ok_or_else(|| format!("dof {dof} out of range (nv = {n})"))? = v;
        Ok(())
    }

    /// Friction loss of every dof of the joint (a model parameter; allowed between steps).
    pub fn set_joint_frictionloss(&mut self, joint: usize, v: f64) -> Result<(), String> {
        non_negative(v, "frictionloss")?;
        let (ty, _, adr) = self.joint(joint).ok_or_else(|| self.joint_err(joint))?;
        self.nums_mut(Num::DofFrictionloss)
            .0
            .get_mut(adr..adr + ty.nv())
            .ok_or_else(|| format!("joint {joint}: dof address out of range"))?
            .fill(v);
        Ok(())
    }

    /// Linear damping of one dof (a model parameter; allowed between steps).
    pub fn set_dof_damping(&mut self, dof: usize, v: f64) -> Result<(), String> {
        non_negative(v, "damping")?;
        let n = self.nv();
        *self.nums_mut(Num::DofDamping).0.get_mut(dof).ok_or_else(|| format!("dof {dof} out of range (nv = {n})"))? = v;
        Ok(())
    }

    // ---- contacts, rays, sensors, state -------------------------------------------------------

    /// Every contact MuJoCo found, with its force from `mj_contactForce`.
    pub fn contacts(&self) -> Vec<Contact> {
        // SAFETY: reads one count.
        let n = unsafe { ffi::vg_ncon(self.h.as_ptr()) }.max(0);
        (0..n)
            .map(|i| {
                let (mut geom, mut pos, mut frame, mut dist, mut force) = ([0 as c_int; 2], [0.0; 3], [0.0; 9], 0.0, [0.0; 6]);
                // SAFETY: 0 <= i < ncon; every output has the size the shim writes.
                unsafe {
                    ffi::vg_contact(
                        self.h.as_ptr(),
                        i,
                        geom.as_mut_ptr(),
                        pos.as_mut_ptr(),
                        frame.as_mut_ptr(),
                        &mut dist,
                        force.as_mut_ptr(),
                    )
                };
                let g = |id: c_int| usize::try_from(id).expect("vigil-mujoco: contact without a geom (flex models are refused at load)");
                Contact { geom1: g(geom[0]), geom2: g(geom[1]), pos, frame, dist, force }
            })
            .collect()
    }

    fn exclude_code(&self, exclude_body: Option<usize>) -> Result<c_int, String> {
        match exclude_body {
            None => Ok(-1),
            Some(b) if b < self.nbody() => c_int::try_from(b).map_err(|_| format!("body {b} out of range")),
            Some(b) => Err(format!("exclude_body {b} out of range (nbody = {})", self.nbody())),
        }
    }

    /// Nearest visible geom hit by the ray origin + x·dir, x >= 0, with the surface normal there;
    /// None if no hit. x is in units of |dir|. `exclude_body` skips that body's geoms,
    /// `include_static` keeps geoms fixed to the world, `geomgroup` keeps only the groups marked
    /// true (None: all). Err for an out-of-range body or a non-finite or zero vector.
    pub fn ray(
        &self,
        origin: [f64; 3],
        dir: [f64; 3],
        exclude_body: Option<usize>,
        include_static: bool,
        geomgroup: Option<[bool; 6]>,
    ) -> Result<Option<RayHit>, String> {
        let ex = self.exclude_code(exclude_body)?;
        finite(&origin, "origin")?;
        check_dir(&dir, "dir")?;
        let group = geomgroup.map(|g| g.map(c_uchar::from));
        let gp = group.as_ref().map_or(std::ptr::null(), |g| g.as_ptr());
        let (mut geom, mut normal): (c_int, [f64; 3]) = (-1, [0.0; 3]);
        // SAFETY: origin, dir and normal hold 3 values, gp is null or 6 bytes, geom one int.
        let dist = unsafe {
            ffi::vg_ray(
                self.h.as_ptr(),
                origin.as_ptr(),
                dir.as_ptr(),
                gp,
                c_int::from(include_static),
                ex,
                &mut geom,
                normal.as_mut_ptr(),
            )
        };
        Ok(hit(dist, geom, normal))
    }

    /// [`Model::ray`] for many directions from one origin (`mj_multiRay`), one result per
    /// direction; geoms farther than `cutoff` (finite, > 0) are ignored.
    pub fn multi_ray(
        &mut self,
        origin: [f64; 3],
        dirs: &[[f64; 3]],
        exclude_body: Option<usize>,
        include_static: bool,
        geomgroup: Option<[bool; 6]>,
        cutoff: f64,
    ) -> Result<Vec<Option<RayHit>>, String> {
        let ex = self.exclude_code(exclude_body)?;
        finite(&origin, "origin")?;
        if !(cutoff.is_finite() && cutoff > 0.0) {
            return Err(format!("cutoff must be finite and > 0, got {cutoff}"));
        }
        for (i, d) in dirs.iter().enumerate() {
            check_dir(d, &format!("dirs[{i}]"))?;
        }
        let nray = c_int::try_from(dirs.len()).map_err(|_| format!("{} rays, too many", dirs.len()))?;
        if dirs.is_empty() {
            return Ok(Vec::new());
        }
        let group = geomgroup.map(|g| g.map(c_uchar::from));
        let gp = group.as_ref().map_or(std::ptr::null(), |g| g.as_ptr());
        let mut geom = vec![-1 as c_int; dirs.len()];
        let mut dist = vec![-1.0f64; dirs.len()];
        let mut normal = vec![[0.0f64; 3]; dirs.len()];
        // SAFETY: dirs and normal are nray contiguous [f64; 3]; geom and dist hold nray values;
        // gp is null or 6 bytes.
        unsafe {
            ffi::vg_multi_ray(
                self.h.as_ptr(),
                origin.as_ptr(),
                dirs.as_ptr().cast::<f64>(),
                gp,
                c_int::from(include_static),
                ex,
                geom.as_mut_ptr(),
                dist.as_mut_ptr(),
                normal.as_mut_ptr().cast::<f64>(),
                nray,
                cutoff,
            )
        };
        Ok(dist.iter().zip(&geom).zip(&normal).map(|((&d, &g), &n)| hit(d, g, n)).collect())
    }

    /// A sensor's values (`sensor_dim` of them).
    pub fn sensor(&self, id: usize) -> Option<Vec<f64>> {
        let adr = self.index_at(Int::SensorAdr, id)?;
        let dim = self.index_at(Int::SensorDim, id)?;
        self.nums(Num::Sensordata).0.get(adr..adr.checked_add(dim)?).map(<[f64]>::to_vec)
    }

    /// The full physics state (`mj_getState` with `mjSTATE_FULLPHYSICS`: time, qpos, qvel,
    /// actuator activations, history buffers, plastic and plugin state), for determinism checks.
    pub fn state(&self) -> Vec<f64> {
        // SAFETY: reads one size.
        let n = to_usize(unsafe { ffi::vg_state_size(self.h.as_ptr()) });
        let mut v = vec![0.0; n];
        if n > 0 {
            // SAFETY: v holds exactly mj_stateSize values.
            unsafe { ffi::vg_get_state(self.h.as_ptr(), v.as_mut_ptr()) };
        }
        v
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Proves a MuJoCo log message prints as "MuJoCo <level>: <subject>", with MuJoCo's body on
    /// the next lines only when it has one, and unknown levels named as a plain message.
    #[test]
    fn log_messages_print_level_subject_and_body() {
        assert_eq!(
            log_text(LOG_WARNING, "flex 'cloth' is not rigid", Some("Element name 'cloth', id 0\n\n")),
            "MuJoCo warning: flex 'cloth' is not rigid\nElement name 'cloth', id 0"
        );
        assert_eq!(log_text(LOG_ERROR, "stack overflow\n", None), "MuJoCo error: stack overflow");
        assert_eq!(log_text(LOG_INFO, "step", Some("  ")), "MuJoCo info: step");
        assert_eq!(log_text(LOG_DEBUG, "sleep", None), "MuJoCo debug: sleep");
        assert_eq!(log_text(-1, "x", None), "MuJoCo message: x");
        let ends = "vigil-mujoco: a MuJoCo error ends the process (MuJoCo's error handlers must not return)\n";
        assert_eq!(error_text("MuJoCo error: e", Some("tests::t")), format!("MuJoCo error: e (on thread 'tests::t')\n{ends}"));
        assert_eq!(error_text("MuJoCo error: e", None), format!("MuJoCo error: e\n{ends}"));
    }

    /// Proves the Rust copies of the shim's field tables match the shim's own X-macro order, so
    /// every `Num` / `Int` names the array it means (a mismatch would read the wrong field).
    #[test]
    fn shim_field_tables_match_rust_order() {
        // SAFETY: static table lookups.
        let name = |f: Option<*const c_char>| f.filter(|p| !p.is_null()).map(|p| unsafe { CStr::from_ptr(p) }.to_str().unwrap());
        assert_eq!(unsafe { ffi::vg_num_count() } as usize, NUM_NAMES.len());
        assert_eq!(unsafe { ffi::vg_int_count() } as usize, INT_NAMES.len());
        for (i, n) in NUM_NAMES.iter().enumerate() {
            assert_eq!(name(Some(unsafe { ffi::vg_num_name(i as c_int) })), Some(*n), "num field {i}");
        }
        for (i, n) in INT_NAMES.iter().enumerate() {
            assert_eq!(name(Some(unsafe { ffi::vg_int_name(i as c_int) })), Some(*n), "int field {i}");
        }
        assert_eq!(name(Some(unsafe { ffi::vg_num_name(NUM_NAMES.len() as c_int) })), None);
        // The Rust enums index the same tables.
        assert_eq!(Num::BvhAabb as usize, NUM_NAMES.len() - 1);
        assert_eq!(Num::Sensordata as usize, 17);
        assert_eq!(Int::BvhNodeid as usize, INT_NAMES.len() - 1);
        assert_eq!(Int::JntDofadr as usize, 5);
    }

    /// One scene with every geom size a parameter: a world box beside the plane, a free body with
    /// five rotated, offset geoms of every resizable type (one with a margin), a one-capsule free
    /// body and a mocap box. Every body has an explicit <inertial>, so the inertial frames that the
    /// bounding boxes are expressed in do not depend on the sizes.
    const RESIZED: [&str; 8] = ["post", "box", "sphere", "cylinder", "capsule", "ellipsoid", "lone", "torso"];

    fn resize_scene(s: &[[f64; 3]; 8]) -> Model {
        let f = |i: usize| format!("{} {} {}", s[i][0], s[i][1], s[i][2]);
        let xml = format!(
            r#"<mujoco><worldbody>
              <geom name="floor" type="plane" size="0 0 0.05"/>
              <geom name="post" type="box" pos="1 2 0.5" size="{}"/>
              <body name="cluster" pos="3 0 1"><freejoint/>
                <inertial pos="0.05 0.02 -0.01" quat="0.9 0.1 0.2 0.3" mass="2" diaginertia="0.1 0.2 0.3"/>
                <geom name="box" type="box" size="{}" pos="0.2 0 0" euler="0 0 30"/>
                <geom name="sphere" type="sphere" size="{}" pos="-0.4 0.1 0"/>
                <geom name="cylinder" type="cylinder" size="{}" pos="0 0.5 0.1" euler="40 0 0" margin="0.01"/>
                <geom name="capsule" type="capsule" size="{}" pos="0 -0.3 0" euler="10 20 30"/>
                <geom name="ellipsoid" type="ellipsoid" size="{}" pos="0.1 0.1 0.3" euler="5 0 15"/>
              </body>
              <body name="single" pos="0 0 1"><freejoint/>
                <inertial pos="0.3 0 0" mass="1" diaginertia="0.01 0.01 0.01"/>
                <geom name="lone" type="capsule" size="{}" pos="0.5 0 0" euler="0 90 0"/>
              </body>
              <body name="person" mocap="true" pos="5 0 1">
                <inertial pos="0 0 0" mass="70" diaginertia="10 10 2"/>
                <geom name="torso" type="box" size="{}" pos="0 0 0.2"/>
              </body>
            </worldbody></mujoco>"#,
            f(0),
            f(1),
            f(2),
            f(3),
            f(4),
            f(5),
            f(6),
            f(7)
        );
        Model::from_xml(&xml).unwrap_or_else(|e| panic!("{e}"))
    }

    fn assert_rel(what: &str, a: &[f64], b: &[f64]) {
        assert_eq!(a.len(), b.len(), "{what}: lengths");
        for (i, (x, y)) in a.iter().zip(b).enumerate() {
            assert!((x - y).abs() <= 1e-12 * x.abs().max(y.abs()).max(1.0), "{what}[{i}]: {x} vs {y}");
        }
    }

    /// A mocap "person" (a box of half-width s, with a head sphere above it when `head`) and a
    /// free ball 0.25 m from the box's centre, no gravity.
    fn grow_scene(s: f64, head: bool) -> Model {
        let head = if head { r#"<geom name="head" type="sphere" size="0.05" pos="0 0 0.4"/>"# } else { "" };
        Model::from_xml(&format!(
            r#"<mujoco><option gravity="0 0 0"/><worldbody>
              <body name="person" mocap="true" pos="0 0 1"><geom name="torso" type="box" size="{s} {s} {s}"/>{head}</body>
              <body name="ball" pos="0 0.25 1"><freejoint/><geom type="sphere" size="0.05"/></body>
            </worldbody></mujoco>"#
        ))
        .unwrap()
    }

    /// The model at 0.1 with the torso grown to 0.3 by writing only some of what set_geom_size
    /// writes: geom_size, then geom_rbound if `rbound`, then geom_aabb if `aabb`; its contact count.
    fn partly_grown_contacts(head: bool, rbound: bool, aabb: bool) -> usize {
        let mut m = grow_scene(0.1, head);
        let g = m.id(Obj::Geom, "torso").unwrap();
        let (r, half) = Solid::Box.bounds([0.3; 3]);
        m.row_mut(Num::GeomSize, g, 3).unwrap().copy_from_slice(&[0.3; 3]);
        if rbound {
            m.nums_mut(Num::GeomRbound).0[g] = r;
        }
        if aabb {
            m.row_mut(Num::GeomAabb, g, 6).unwrap()[3..].copy_from_slice(&half);
        }
        m.forward();
        m.contacts().len()
    }

    /// Proves every bound set_geom_size writes is needed in MuJoCo 4.0 (measured, not assumed):
    /// a mocap box grown from 0.1 to 0.3 half-width into a ball beside it loses the contact that
    /// a fresh compile at 0.3 has when only geom_size, or geom_size and geom_rbound, are written;
    /// on a one-geom body geom_aabb brings it back, and on a two-geom body (box and head) even
    /// size, rbound and aabb together still lose it, because the body's bounding-volume tree is
    /// stale. With set_geom_size both bodies have exactly the fresh compile's contacts.
    #[test]
    fn growing_without_every_bound_loses_contacts() {
        for head in [false, true] {
            let fresh = grow_scene(0.3, head);
            assert_eq!(fresh.contacts().len(), 1, "the 0.3 box touches the ball (head {head})");
            assert_eq!(partly_grown_contacts(head, false, false), 0, "size alone (head {head})");
            assert_eq!(partly_grown_contacts(head, true, false), 0, "size and rbound (head {head})");
            assert_eq!(partly_grown_contacts(head, true, true), if head { 0 } else { 1 }, "size, rbound, aabb (head {head})");
            let mut full = grow_scene(0.1, head);
            let g = full.id(Obj::Geom, "torso").unwrap();
            full.set_geom_size(g, [0.3; 3]).unwrap();
            full.forward();
            assert_eq!(full.contacts(), fresh.contacts(), "set_geom_size (head {head})");
        }
    }

    /// The bounding-volume box of geom g's leaf.
    fn leaf_box(m: &Model, g: usize) -> [f64; 6] {
        let leaf = (0..m.size(COUNT_NBVH)).find(|&i| m.int_at(Int::BvhNodeid, i) == Some(g as c_int)).unwrap();
        m.row::<6>(Num::BvhAabb, leaf).unwrap()
    }

    /// Proves: set_geom_size leaves the model's collision bounds as MuJoCo's compiler makes them
    /// at the new size. Against a fresh compile of the same scene with the new sizes: geom_size
    /// is bitwise equal; geom_rbound, geom_aabb, every geom's leaf box and every body's root box
    /// (the one the broadphase reads) are equal to 1e-12 relative. Every inner box of the resized
    /// trees is the union of its children. This holds for every resizable type, grown and shrunk,
    /// on a world geom, a five-geom body (rotated, offset, one with a margin), a one-geom body and
    /// a mocap body. The compiler's inner nodes are not compared one for one, because its split
    /// depends on the sizes: the two compiles order the leaves differently (checked here). First
    /// the test checks that both compiles share the inertial frames the boxes are expressed in.
    #[test]
    fn geom_resize_matches_a_fresh_compile() {
        let a = [[0.1, 0.2, 0.5], [0.1, 0.2, 0.3], [0.15, 0.0, 0.0], [0.05, 0.2, 0.0], [0.08, 0.25, 0.0], [0.1, 0.2, 0.3], [0.1, 0.3, 0.0], [0.1, 0.1, 0.1]];
        let b = [[0.3, 0.1, 0.7], [0.25, 0.1, 0.4], [0.05, 0.0, 0.0], [0.2, 0.05, 0.0], [0.2, 0.6, 0.0], [0.3, 0.1, 0.05], [0.2, 0.1, 0.0], [0.3, 0.3, 0.3]];
        let mut resized = resize_scene(&a);
        let fresh = resize_scene(&b);
        assert_rel("body_ipos", resized.nums(Num::BodyIpos).0, fresh.nums(Num::BodyIpos).0);
        assert_rel("body_iquat", resized.nums(Num::BodyIquat).0, fresh.nums(Num::BodyIquat).0);
        assert_eq!(resized.ints(Int::BodyBvhadr), fresh.ints(Int::BodyBvhadr));
        assert_eq!(resized.ints(Int::BodyBvhnum), fresh.ints(Int::BodyBvhnum));
        assert_ne!(resized.ints(Int::BvhNodeid), fresh.ints(Int::BvhNodeid), "the split moves with the sizes");
        for (name, size) in RESIZED.iter().zip(b) {
            let g = resized.id(Obj::Geom, name).unwrap();
            resized.set_geom_size(g, size).unwrap();
        }
        assert_eq!(resized.nums(Num::GeomSize).0, fresh.nums(Num::GeomSize).0, "geom_size");
        assert_rel("geom_rbound", resized.nums(Num::GeomRbound).0, fresh.nums(Num::GeomRbound).0);
        assert_rel("geom_aabb", resized.nums(Num::GeomAabb).0, fresh.nums(Num::GeomAabb).0);
        for g in 0..resized.ngeom() {
            assert_rel(&format!("leaf box of geom {g}"), &leaf_box(&resized, g), &leaf_box(&fresh, g));
        }
        for body in 0..resized.nbody() {
            let root = resized.index_at(Int::BodyBvhadr, body).unwrap();
            assert_rel(
                &format!("root box of body {body}"),
                &resized.row::<6>(Num::BvhAabb, root).unwrap(),
                &fresh.row::<6>(Num::BvhAabb, root).unwrap(),
            );
            let num = resized.index_at(Int::BodyBvhnum, body).unwrap();
            for node in root..root + num {
                let kids: Vec<[f64; 6]> = (0..2)
                    .filter_map(|k| usize::try_from(resized.ints(Int::BvhChild)[2 * node + k]).ok())
                    .map(|c| resized.row::<6>(Num::BvhAabb, root + c).unwrap())
                    .collect();
                if let Some(union) = kids.into_iter().reduce(union_box) {
                    assert_rel(&format!("inner box {node}"), &resized.row::<6>(Num::BvhAabb, node).unwrap(), &union);
                }
            }
        }
    }
}
