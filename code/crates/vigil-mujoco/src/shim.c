// vigil-mujoco's C shim, compiled against MuJoCo 4.0.0's own headers by build.rs.
//
// It owns the mjModel* and mjData* behind one opaque handle, so the Rust side never mirrors a
// MuJoCo struct layout. Arrays are handed out as (pointer, rows, cols), with rows and cols
// taken here from the model's own sizes; Rust bounds-checks every index against those. The
// field tables are X-macros, so each field's name and shape are written once, and Rust checks
// its own copy of the order against vg_num_name / vg_int_name (a unit test in lib.rs).

#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#include <mujoco/mujoco.h>

_Static_assert(sizeof(mjtNum) == sizeof(double), "vigil-mujoco needs MuJoCo built with double mjtNum");
_Static_assert(sizeof(int) == 4, "vigil-mujoco needs a 32-bit C int");
_Static_assert(mjNGROUP == 6, "vigil-mujoco's geomgroup is 6 groups");

typedef struct vg_handle {
  mjModel* m;
  mjData* d;
} vg_handle;

// ---- versions -----------------------------------------------------------------------------

const char* vg_version_string(void) { return mj_versionString(); }
int vg_version_number(void) { return mj_version(); }
int vg_header_version(void) { return mjVERSION_HEADER; }

// ---- object kinds and counts (codes are Rust's own: Obj and Count) --------------------------

static int obj_type(int kind) {
  switch (kind) {
    case 0: return mjOBJ_BODY;
    case 1: return mjOBJ_JOINT;
    case 2: return mjOBJ_GEOM;
    case 3: return mjOBJ_SITE;
    case 4: return mjOBJ_ACTUATOR;
    case 5: return mjOBJ_SENSOR;
    default: return -1;
  }
}

int64_t vg_count(const vg_handle* h, int what) {
  const mjModel* m = h->m;
  switch (what) {
    case 0: return m->nbody;
    case 1: return m->njnt;
    case 2: return m->ngeom;
    case 3: return m->nsite;
    case 4: return m->nactuator;
    case 5: return m->nsensor;
    case 6: return m->nu;
    case 7: return m->nq;
    case 8: return m->nv;
    case 9: return m->nmocap;
    case 10: return m->nout;
    case 11: return m->nflex;
    case 12: return m->nbvh;
    case 13: return m->nbvhstatic;
    case 14: return m->nbvhdynamic;
    default: return -1;
  }
}

// MuJoCo's joint type values, in Rust's JointType order (Free, Ball, Slide, Hinge).
void vg_joint_types(int out[4]) {
  out[0] = mjJNT_FREE;
  out[1] = mjJNT_BALL;
  out[2] = mjJNT_SLIDE;
  out[3] = mjJNT_HINGE;
}

// MuJoCo's geom type values for the solids set_geom_size resizes, in Rust's Solid order
// (Sphere, Capsule, Ellipsoid, Cylinder, Box).
void vg_solid_types(int out[5]) {
  out[0] = mjGEOM_SPHERE;
  out[1] = mjGEOM_CAPSULE;
  out[2] = mjGEOM_ELLIPSOID;
  out[3] = mjGEOM_CYLINDER;
  out[4] = mjGEOM_BOX;
}

// ---- array fields: X(name, pointer, rows, cols) ---------------------------------------------

#define VG_NUM_FIELDS(X)                       \
  X(qpos, d->qpos, m->nq, 1)                   \
  X(qvel, d->qvel, m->nv, 1)                   \
  X(ctrl, d->ctrl, m->nu, 1)                   \
  X(actuator_force, d->actuator_force, m->nout, 1) \
  X(xpos, d->xpos, m->nbody, 3)                \
  X(xquat, d->xquat, m->nbody, 4)              \
  X(xmat, d->xmat, m->nbody, 9)                \
  X(site_xpos, d->site_xpos, m->nsite, 3)      \
  X(site_xmat, d->site_xmat, m->nsite, 9)      \
  X(geom_xpos, d->geom_xpos, m->ngeom, 3)      \
  X(geom_xmat, d->geom_xmat, m->ngeom, 9)      \
  X(subtree_com, d->subtree_com, m->nbody, 3)  \
  X(cvel, d->cvel, m->nbody, 6)                \
  X(mocap_pos, d->mocap_pos, m->nmocap, 3)     \
  X(mocap_quat, d->mocap_quat, m->nmocap, 4)   \
  X(xfrc_applied, d->xfrc_applied, m->nbody, 6) \
  X(qfrc_applied, d->qfrc_applied, m->nv, 1)   \
  X(sensordata, d->sensordata, m->nsensordata, 1) \
  X(body_mass, m->body_mass, m->nbody, 1)      \
  X(dof_damping, m->dof_damping, m->nv, 1)     \
  X(dof_frictionloss, m->dof_frictionloss, m->nv, 1) \
  X(geom_size, m->geom_size, m->ngeom, 3)      \
  X(geom_aabb, m->geom_aabb, m->ngeom, 6)      \
  X(geom_rbound, m->geom_rbound, m->ngeom, 1)  \
  X(geom_pos, m->geom_pos, m->ngeom, 3)        \
  X(geom_quat, m->geom_quat, m->ngeom, 4)      \
  X(body_ipos, m->body_ipos, m->nbody, 3)      \
  X(body_iquat, m->body_iquat, m->nbody, 4)    \
  X(bvh_aabb, m->bvh_aabb, m->nbvhstatic, 6)

#define VG_INT_FIELDS(X)                                   \
  X(body_parentid, m->body_parentid, m->nbody, 1)          \
  X(body_mocapid, m->body_mocapid, m->nbody, 1)            \
  X(geom_bodyid, m->geom_bodyid, m->ngeom, 1)              \
  X(jnt_type, m->jnt_type, m->njnt, 1)                     \
  X(jnt_qposadr, m->jnt_qposadr, m->njnt, 1)               \
  X(jnt_dofadr, m->jnt_dofadr, m->njnt, 1)                 \
  X(sensor_adr, m->sensor_adr, m->nsensor, 1)              \
  X(sensor_dim, m->sensor_dim, m->nsensor, 1)              \
  X(actuator_ctrladr, m->actuator_ctrladr, m->nactuator, 1) \
  X(actuator_ctrlnum, m->actuator_ctrlnum, m->nactuator, 1) \
  X(actuator_outadr, m->actuator_outadr, m->nactuator, 1)  \
  X(actuator_outnum, m->actuator_outnum, m->nactuator, 1)  \
  X(geom_type, m->geom_type, m->ngeom, 1)                  \
  X(body_bvhadr, m->body_bvhadr, m->nbody, 1)              \
  X(body_bvhnum, m->body_bvhnum, m->nbody, 1)              \
  X(bvh_child, m->bvh_child, m->nbvh, 2)                   \
  X(bvh_nodeid, m->bvh_nodeid, m->nbvh, 1)

#define VG_ENUM(name, ptr, rows, cols) VG_NUM_##name,
enum { VG_NUM_FIELDS(VG_ENUM) VG_NUM_COUNT };
#undef VG_ENUM
#define VG_ENUM(name, ptr, rows, cols) VG_INT_##name,
enum { VG_INT_FIELDS(VG_ENUM) VG_INT_COUNT };
#undef VG_ENUM

#define VG_NAME(name, ptr, rows, cols) #name,
static const char* const NUM_NAMES[] = {VG_NUM_FIELDS(VG_NAME)};
static const char* const INT_NAMES[] = {VG_INT_FIELDS(VG_NAME)};
#undef VG_NAME

int vg_num_count(void) { return VG_NUM_COUNT; }
int vg_int_count(void) { return VG_INT_COUNT; }
const char* vg_num_name(int f) { return (f >= 0 && f < VG_NUM_COUNT) ? NUM_NAMES[f] : NULL; }
const char* vg_int_name(int f) { return (f >= 0 && f < VG_INT_COUNT) ? INT_NAMES[f] : NULL; }

#define VG_CASE(name, ptr, r, c) \
  case VG_NUM_##name:            \
    *rows = (r);                 \
    *cols = (c);                 \
    return (ptr);

mjtNum* vg_num(vg_handle* h, int f, int64_t* rows, int64_t* cols) {
  mjModel* m = h->m;
  mjData* d = h->d;
  switch (f) { VG_NUM_FIELDS(VG_CASE) }
  *rows = 0;
  *cols = 0;
  return NULL;
}
#undef VG_CASE

#define VG_CASE(name, ptr, r, c) \
  case VG_INT_##name:            \
    *rows = (r);                 \
    *cols = (c);                 \
    return (ptr);

int* vg_int(vg_handle* h, int f, int64_t* rows, int64_t* cols) {
  mjModel* m = h->m;
  switch (f) { VG_INT_FIELDS(VG_CASE) }
  *rows = 0;
  *cols = 0;
  return NULL;
}
#undef VG_CASE

// ---- log messages ---------------------------------------------------------------------------

// MuJoCo's log messages (warnings, errors, info) go to the Rust function vg_set_log installs.
// MuJoCo's default handler writes them straight to the process's stderr (and to MUJOCO_LOG.TXT),
// outside a Rust test harness's per-test capture, where a warning can land inside another
// test's verdict line. mju_setLogHandler is MuJoCo 4.0's replacement for mju_user_warning and
// mju_user_error; with a handler set, MuJoCo never calls those two.
typedef void (*vg_log_fn)(int level, const char* subject, const char* body);
static vg_log_fn vg_log = NULL;

// MuJoCo's own topic rule for info and debug messages (mju_isTopicEnabled in MuJoCo 4.0.0's
// engine_util_errmem.c, applied there by the default handler only): topic 0 always passes, topic
// N passes when bit N-1 of mjLogConfig.topics is set (default: none).
static int topic_enabled(int topic) {
  if (!topic) return 1;
  mjLogConfig cfg = mju_getLogConfig();
  return (cfg.topics & (1 << (topic - 1))) != 0;
}

// Levels in Rust's own codes: 0 debug, 1 info, 2 warning, 3 error, -1 a level this shim does not
// know. body is NULL when MuJoCo gives none. Info and debug messages of a disabled topic are
// dropped here, as MuJoCo's default handler drops them.
static void vg_log_handler(const mjLogMessage* msg) {
  if ((msg->level == mjLOG_INFO || msg->level == mjLOG_DEBUG) && !topic_enabled(msg->topic)) return;
  int level;
  switch (msg->level) {
    case mjLOG_DEBUG: level = 0; break;
    case mjLOG_INFO: level = 1; break;
    case mjLOG_WARNING: level = 2; break;
    case mjLOG_ERROR: level = 3; break;
    default: level = -1; break;
  }
  vg_log(level, msg->subject, msg->body);
}

// Install f as MuJoCo's log handler for the whole process. Rust calls it once, before the first
// load; f must not return for level 3 (MuJoCo's rule for error handlers).
void vg_set_log(vg_log_fn f) {
  vg_log = f;
  mju_setLogHandler(vg_log_handler);
}

// ---- loading --------------------------------------------------------------------------------

static void set_error(char* err, int err_sz, const char* msg) {
  if (err && err_sz > 0) {
    strncpy(err, msg, (size_t)err_sz - 1);
    err[err_sz - 1] = '\0';
  }
}

// Load the XML text (VFS file `name`) with its assets from memory, make the data and run
// mj_forward once, so every derived quantity describes qpos0 before the first step.
// NULL on failure, with the reason (MuJoCo's own text where it has one) in err.
vg_handle* vg_load(const char* name, const char* xml, int xml_len, int nasset, const char* const* asset_names,
                   const void* const* asset_bufs, const int* asset_lens, char* err, int err_sz) {
  // Rust has installed the log handler (vg_set_log) before this call, so MuJoCo's default handler,
  // with its console output and MUJOCO_LOG.TXT, never runs.
  mjVFS vfs;
  mj_defaultVFS(&vfs);
  int rc = mj_addBufferVFS(&vfs, name, xml, xml_len);
  if (rc != 0) {
    set_error(err, err_sz, rc == 2 ? "the model's VFS name is repeated" : "mj_addBufferVFS failed for the model XML");
    mj_deleteVFS(&vfs);
    return NULL;
  }
  for (int i = 0; i < nasset; i++) {
    rc = mj_addBufferVFS(&vfs, asset_names[i], asset_bufs[i], asset_lens[i]);
    if (rc != 0) {
      char msg[1100];
      snprintf(msg, sizeof msg, "asset '%s': %s", asset_names[i],
               rc == 2 ? "repeated name (or the model's own VFS name)" : "mj_addBufferVFS failed");
      set_error(err, err_sz, msg);
      mj_deleteVFS(&vfs);
      return NULL;
    }
  }
  mjModel* m = mj_loadXML(name, &vfs, err, err_sz);
  mj_deleteVFS(&vfs);
  if (!m) {
    if (err && err_sz > 0 && err[0] == '\0') set_error(err, err_sz, "mj_loadXML failed without a message");
    return NULL;
  }
  mjData* d = mj_makeData(m);
  if (!d) {
    mj_deleteModel(m);
    set_error(err, err_sz, "mj_makeData failed");
    return NULL;
  }
  vg_handle* h = (vg_handle*)malloc(sizeof(vg_handle));
  if (!h) {
    mj_deleteData(d);
    mj_deleteModel(m);
    set_error(err, err_sz, "out of memory for the handle");
    return NULL;
  }
  h->m = m;
  h->d = d;
  mj_forward(m, d);
  return h;
}

void vg_free(vg_handle* h) {
  if (!h) return;
  mj_deleteData(h->d);
  mj_deleteModel(h->m);
  free(h);
}

// ---- simulation -----------------------------------------------------------------------------

double vg_timestep(const vg_handle* h) { return h->m->opt.timestep; }
double vg_time(const vg_handle* h) { return h->d->time; }
void vg_step(vg_handle* h) { mj_step(h->m, h->d); }
void vg_forward(vg_handle* h) { mj_forward(h->m, h->d); }

// mjOption.disableactuator: bit g disables the actuators of group g (0..30, mjACTUATORDISABLED).
int vg_disableactuator(const vg_handle* h) { return h->m->opt.disableactuator; }
void vg_set_disableactuator(vg_handle* h, int bits) { h->m->opt.disableactuator = bits; }

// mj_resetData, then mj_forward so derived quantities describe the reset state.
void vg_reset(vg_handle* h) {
  mj_resetData(h->m, h->d);
  mj_forward(h->m, h->d);
}

// ---- names ----------------------------------------------------------------------------------

int vg_name2id(const vg_handle* h, int kind, const char* name) {
  int t = obj_type(kind);
  return t < 0 ? -1 : mj_name2id(h->m, t, name);
}

// Rust checks id against vg_count first; NULL when the object has no name.
const char* vg_id2name(const vg_handle* h, int kind, int id) {
  int t = obj_type(kind);
  return t < 0 ? NULL : mj_id2name(h->m, t, id);
}

// ---- velocities, contacts, state ------------------------------------------------------------

// 6D velocity (rot:lin) of the body frame's origin, world orientation (flg_local = 0).
void vg_body_velocity(const vg_handle* h, int body, double res[6]) {
  mj_objectVelocity(h->m, h->d, mjOBJ_XBODY, body, res, 0);
}

int vg_ncon(const vg_handle* h) { return h->d->ncon; }

// Contact i (Rust checks 0 <= i < vg_ncon): its geoms, point, frame (normal first), distance
// and the 6D force:torque in the contact frame from mj_contactForce.
void vg_contact(const vg_handle* h, int i, int geom[2], double pos[3], double frame[9], double* dist,
                double force[6]) {
  const mjContact* c = h->d->contact + i;
  geom[0] = c->geom[0];
  geom[1] = c->geom[1];
  memcpy(pos, c->pos, 3 * sizeof(double));
  memcpy(frame, c->frame, 9 * sizeof(double));
  *dist = c->dist;
  mj_contactForce(h->m, h->d, i, force);
}

int64_t vg_state_size(const vg_handle* h) { return mj_stateSize(h->m, mjSTATE_FULLPHYSICS); }
void vg_get_state(const vg_handle* h, double* out) { mj_getState(h->m, h->d, out, mjSTATE_FULLPHYSICS); }

// ---- rays, with the surface normal at the hit (MuJoCo 4.0's normal output) ------------------

double vg_ray(const vg_handle* h, const double pnt[3], const double vec[3], const unsigned char* geomgroup,
              int flg_static, int bodyexclude, int* geomid, double normal[3]) {
  return mj_ray(h->m, h->d, pnt, vec, geomgroup, flg_static != 0, bodyexclude, geomid, normal);
}

// normal holds 3 * nray values.
void vg_multi_ray(vg_handle* h, const double pnt[3], const double* vec, const unsigned char* geomgroup,
                  int flg_static, int bodyexclude, int* geomid, double* dist, double* normal, int nray,
                  double cutoff) {
  mj_multiRay(h->m, h->d, pnt, vec, geomgroup, flg_static != 0, bodyexclude, geomid, dist, normal, nray, cutoff);
}
