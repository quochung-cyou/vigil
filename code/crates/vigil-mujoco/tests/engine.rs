//! vigil-mujoco against the real MuJoCo 4.0.0 library: each test states what it proves.

use vigil_mujoco::{JointType, Model, Obj, RayHit, MAX_ACTUATOR_GROUP, MUJOCO_VERSION};

fn load(xml: &str) -> Model {
    Model::from_xml(xml).unwrap_or_else(|e| panic!("model did not load: {e}"))
}

fn id(m: &Model, kind: Obj, name: &str) -> usize {
    m.id(kind, name).unwrap_or_else(|| panic!("no {kind:?} named {name}"))
}

fn assert_close(what: &str, got: f64, want: f64, tol: f64) {
    assert!((got - want).abs() <= tol, "{what}: got {got}, want {want} (tolerance {tol})");
}

fn assert_close3(what: &str, got: [f64; 3], want: [f64; 3], tol: f64) {
    for i in 0..3 {
        assert_close(&format!("{what}[{i}]"), got[i], want[i], tol);
    }
}

// ---- 1. version and load errors --------------------------------------------------------------

/// Proves: the linked libmujoco is 4.0.0 (from_xml checks this before every load), and a model
/// MuJoCo rejects comes back as Err carrying MuJoCo's own message, for a schema error, an XML
/// syntax error and a missing file, rather than a crash or a generic string.
#[test]
fn version_is_4_0_0_and_bad_xml_is_err_with_mujoco_message() {
    assert_eq!(vigil_mujoco::version(), "4.0.0");
    assert_eq!(MUJOCO_VERSION, "4.0.0");

    let schema = Model::from_xml("<mujoco><worldbody><bogus/></worldbody></mujoco>").unwrap_err();
    eprintln!("schema error: {schema}");
    assert!(schema.contains("unrecognized") && schema.contains("bogus"), "{schema}");

    let syntax = Model::from_xml("<mujoco><worldbody>").unwrap_err();
    eprintln!("syntax error: {syntax}");
    assert!(syntax.contains("XML"), "{syntax}");

    let missing = Model::from_xml(
        r#"<mujoco><asset><mesh name="m" file="vigil-absent.obj"/></asset>
           <worldbody><geom type="mesh" mesh="m"/></worldbody></mujoco>"#,
    )
    .unwrap_err();
    eprintln!("missing-file error: {missing}");
    assert!(missing.contains("vigil-absent.obj"), "{missing}");
}

/// Proves: a model MuJoCo compiles but this wrapper cannot represent, one with a flex (here a 3x3
/// cloth grid), is refused at load with the reason, instead of later contacts or ray hits
/// without a geom id.
#[test]
fn flex_models_are_refused_at_load() {
    let err = Model::from_xml(
        r#"<mujoco><worldbody>
             <flexcomp name="cloth" type="grid" count="3 3 1" spacing="0.1 0.1 0.1" dim="2" pos="0 0 1"/>
           </worldbody></mujoco>"#,
    )
    .unwrap_err();
    eprintln!("flex model: {err}");
    assert!(err.contains("refuses flex"), "{err}");
}

/// Runs this test binary's flex_models_are_refused_at_load alone in a child process, with the
/// given extra arguments, and returns its raw stdout and stderr.
fn run_flex_test_in_child(extra: &[&str]) -> (String, String) {
    let exe = std::env::current_exe().expect("the test binary's own path");
    let out = std::process::Command::new(exe)
        .args(["--exact", "flex_models_are_refused_at_load", "--test-threads=1"])
        .args(extra)
        .env_remove("RUST_TEST_NOCAPTURE")
        .output()
        .expect("the test binary runs as a child");
    let (stdout, stderr) = (String::from_utf8_lossy(&out.stdout).into_owned(), String::from_utf8_lossy(&out.stderr).into_owned());
    assert!(out.status.success(), "the child's flex test failed:\n{stdout}{stderr}");
    assert!(stdout.contains("test flex_models_are_refused_at_load ... ok"), "the child did not run the flex test:\n{stdout}");
    (stdout, stderr)
}

/// Proves: MuJoCo's warnings reach Rust's output machinery, which a test harness captures with
/// the test that raised them, and never the process's raw stdout or stderr. Compiling the flex
/// model above makes MuJoCo warn "flex 'cloth' is not rigid ...". Run in a child with libtest's
/// capture on, that test's raw output carries no trace of the warning. Run with --show-output
/// (libtest then prints each passing test's captured output under "---- <test> stdout ----"),
/// the warning, as printed through this crate ("MuJoCo warning: ..."), is in that test's
/// captured section, so it is routed and captured, not dropped. MuJoCo's default handler wrote
/// it straight to stderr, where it once landed inside another test's verdict line
/// ("... WARNINGok", a landing verify's log the scorer refused).
#[test]
fn mujoco_warnings_go_through_rust_and_are_captured_per_test() {
    let (stdout, stderr) = run_flex_test_in_child(&[]);
    for (stream, text) in [("stdout", &stdout), ("stderr", &stderr)] {
        assert!(!text.contains("cloth"), "MuJoCo's flex warning reached the child's raw {stream}:\n{text}");
    }
    let (stdout, stderr) = run_flex_test_in_child(&["--show-output"]);
    assert!(!stderr.contains("cloth"), "MuJoCo's flex warning reached the child's raw stderr:\n{stderr}");
    let header = "---- flex_models_are_refused_at_load stdout ----";
    let (before, captured) = stdout
        .split_once(header)
        .unwrap_or_else(|| panic!("--show-output printed no captured section for the flex test:\n{stdout}"));
    assert!(!before.contains("cloth"), "the warning was printed outside the test's captured section:\n{stdout}");
    assert!(
        captured.contains("MuJoCo warning: flex 'cloth' is not rigid"),
        "the flex test's captured output lacks MuJoCo's warning:\n{stdout}"
    );
}

extern "C" {
    /// MuJoCo's own error function (mujoco.h; exported by libmujoco.so.4.0.0, which this crate's
    /// tests link). It calls the active log handler and does not return.
    fn mju_error(msg: *const std::ffi::c_char, ...);
}

const ERROR_CHILD: &str = "a_mujoco_error_raised_in_a_child";
const ERROR_TEXT: &str = "vigil-mujoco's error-path test";

/// Run only as a child process by the test below: it loads a model (so vigil-mujoco's log handler
/// is in place, as it is for every caller), then raises a real MuJoCo error.
#[test]
#[ignore = "raises a MuJoCo error, which ends its process: mujoco_errors_end_the_process_with_the_message_on_stderr runs it as a child"]
fn a_mujoco_error_raised_in_a_child() {
    let _m = load("<mujoco><worldbody><geom type=\"sphere\" size=\"0.1\"/></worldbody></mujoco>");
    let text = std::ffi::CString::new(ERROR_TEXT).unwrap();
    // SAFETY: a "%s" format with one NUL-terminated string argument, both alive for the call.
    unsafe { mju_error(c"%s".as_ptr(), text.as_ptr()) };
    unreachable!("MuJoCo's error handler returned");
}

/// Proves the error path: a MuJoCo error ends the process with status 1, and its whole text,
/// naming the test's thread (libtest names it after the test), is on the process's own stderr,
/// not in a captured buffer that ends with the process; the test's verdict is never printed, and
/// nothing panics. The error is raised in a child (this test binary, filtered to the ignored test
/// above), since it ends its process. MuJoCo's default handler printed "ERROR: <text>" without
/// the thread.
#[test]
fn mujoco_errors_end_the_process_with_the_message_on_stderr() {
    let exe = std::env::current_exe().expect("the test binary's own path");
    let out = std::process::Command::new(exe)
        .args(["--exact", ERROR_CHILD, "--ignored", "--test-threads=1"])
        .env_remove("RUST_TEST_NOCAPTURE")
        .output()
        .expect("the test binary runs as a child");
    let (stdout, stderr) = (String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    assert_eq!(out.status.code(), Some(1), "exit status\nstdout:\n{stdout}\nstderr:\n{stderr}");
    let want = format!(
        "MuJoCo error: {ERROR_TEXT} (on thread '{ERROR_CHILD}')\nvigil-mujoco: a MuJoCo error ends the process (MuJoCo's error handlers must not return)\n"
    );
    assert!(stderr.contains(&want), "the child's stderr lacks the error text:\n{stderr}");
    assert!(!stdout.contains(&format!("test {ERROR_CHILD} ... ok")), "the child's error test reported a verdict:\n{stdout}");
    assert!(!stdout.contains("FAILED"), "the child's test failed (panicked) instead of the process exiting:\n{stdout}");
}

/// Proves: from_xml_with_assets compiles a model whose mesh exists only in memory, and the mesh is
/// real geometry: a ray down at (0.1, 0.1) meets the tetrahedron's slanted face x + y + z = 1 at
/// z = 0.8, where the vertices put it (to 1e-6 m: MuJoCo stores mesh vertices as float32,
/// mjModel.mesh_vert, after moving them to the mesh's centre of mass). An asset that takes the
/// model's own VFS name, or a name with a NUL byte, is Err.
#[test]
fn mesh_asset_loads_from_memory() {
    let tet: &[u8] = b"v 0 0 0\nv 1 0 0\nv 0 1 0\nv 0 0 1\nf 1 3 2\nf 1 2 4\nf 1 4 3\nf 2 3 4\n";
    let xml = r#"<mujoco>
      <asset><mesh name="tet" file="tet.obj"/></asset>
      <worldbody><geom name="tet" type="mesh" mesh="tet"/></worldbody>
    </mujoco>"#;
    let m = Model::from_xml_with_assets(xml, &[("tet.obj", tet)]).unwrap_or_else(|e| panic!("{e}"));
    let g = id(&m, Obj::Geom, "tet");
    let hit = m.ray([0.1, 0.1, 2.0], [0.0, 0.0, -1.0], None, true, None).unwrap().expect("ray hits the mesh");
    assert_eq!(hit.geom, g);
    assert_close("distance to the slanted face", hit.dist, 1.2, 1e-6);
    let s = 1.0 / 3f64.sqrt();
    assert_close3("the slanted face's outward normal", hit.normal, [s, s, s], 1e-6);

    let clash = Model::from_xml_with_assets(xml, &[("tet.obj", tet), ("vigil-model.xml", tet)]).unwrap_err();
    assert!(clash.contains("vigil-model.xml"), "{clash}");
    assert!(Model::from_xml_with_assets(xml, &[("tet\0.obj", tet)]).is_err());
}

// ---- 2. free fall ----------------------------------------------------------------------------

/// Proves: a free body falls as MuJoCo's semi-implicit Euler integrator must make it fall. With
/// v[n+1] = v[n] - g h and z[n+1] = z[n] + h v[n+1], after N steps z = z0 - g h² N(N+1)/2, which
/// is the continuous z0 - g t²/2 minus g h t/2. At h = 2 ms and t = 0.5 s that integrator error is
/// g h t/2 = 4.905 mm. So the test holds z to the discrete closed form within 1e-9 m (rounding
/// only), and to the continuous law within g h t/2 + 1e-9 m. x, y and the orientation stay put.
#[test]
fn free_fall_matches_closed_form() {
    let mut m = load(
        r#"<mujoco>
          <option timestep="0.002" gravity="0 0 -9.81" integrator="Euler"/>
          <worldbody>
            <body name="ball" pos="0 0 10"><freejoint name="free"/><geom type="sphere" size="0.1" mass="1"/></body>
          </worldbody>
        </mujoco>"#,
    );
    let j = id(&m, Obj::Joint, "free");
    assert_eq!(m.joint_type(j), Some(JointType::Free));
    let (g, h, z0, n) = (9.81, m.timestep(), 10.0, 250usize);
    assert_eq!(h, 0.002);
    m.step_n(n);
    let t = n as f64 * h;
    assert_close("time", m.time(), t, 1e-12);
    let q = m.qpos(j).unwrap();
    let discrete = z0 - g * h * h * (n * (n + 1)) as f64 / 2.0;
    let continuous = z0 - g * t * t / 2.0;
    assert_close("z vs the discrete closed form", q[2], discrete, 1e-9);
    assert_close("z vs z0 - g t²/2", q[2], continuous, g * h * t / 2.0 + 1e-9);
    assert_eq!((q[0], q[1]), (0.0, 0.0));
    assert_eq!(&q[3..], &[1.0, 0.0, 0.0, 0.0]);
    let v = m.qvel(j).unwrap();
    assert_close("vz", v[2], -g * t, 1e-9);
}

// ---- 3. rays ---------------------------------------------------------------------------------

const RAY_SCENE: &str = r#"<mujoco>
  <worldbody>
    <geom name="floor" type="plane" size="0 0 0.05"/>
    <geom name="wall" type="box" pos="2 0 0.5" size="0.1 1 0.5"/>
    <body name="ball" pos="1 0 0.5">
      <joint name="lift" type="slide" axis="0 0 1"/>
      <geom name="ball" type="sphere" size="0.2" group="1"/>
    </body>
  </worldbody>
</mujoco>"#;

/// (distance, geom) of a hit, for comparisons that leave the normal aside.
fn dg(hit: Option<RayHit>) -> Option<(f64, usize)> {
    hit.map(|h| (h.dist, h.geom))
}

/// Proves: ray answers like mj_ray: straight down from (0, 0, 1) onto the plane z = 0 is exactly
/// 1.0 and names the plane; include_static = false drops the (static) plane; exclude_body and
/// geomgroup skip the ball; a ray into empty space is None.
#[test]
fn ray_down_onto_plane_is_one() {
    let m = load(RAY_SCENE);
    let (floor, ball_geom, ball) = (id(&m, Obj::Geom, "floor"), id(&m, Obj::Geom, "ball"), id(&m, Obj::Body, "ball"));
    let down = [0.0, 0.0, -1.0];
    assert_eq!(dg(m.ray([0.0, 0.0, 1.0], down, None, true, None).unwrap()), Some((1.0, floor)));
    assert_eq!(m.ray([0.0, 0.0, 1.0], down, None, false, None).unwrap(), None);
    assert_eq!(m.ray([0.0, 0.0, 1.0], [0.0, 0.0, 1.0], None, true, None).unwrap(), None);

    let (d, g) = dg(m.ray([1.0, 0.0, 1.0], down, None, true, None).unwrap()).unwrap();
    assert_eq!(g, ball_geom);
    assert_close("down onto the ball's top (z = 0.7)", d, 0.3, 1e-12);
    assert_eq!(dg(m.ray([1.0, 0.0, 1.0], down, Some(ball), true, None).unwrap()), Some((1.0, floor)));
    let group0 = Some([true, false, false, false, false, false]);
    assert_eq!(dg(m.ray([1.0, 0.0, 1.0], down, None, true, group0).unwrap()), Some((1.0, floor)));
}

/// Proves: ray returns MuJoCo's surface normal at the hit, the input a LiDAR model needs for the
/// cosine of incidence: a ray meeting the plane at 30° incidence gets the normal (0, 0, 1) and
/// |dir·normal| = cos 30° to 1e-9; on the sphere the normal is (hit - centre)/r, on the wall's
/// near face (-1, 0, 0), and from inside the ball it still points out of the geom (MuJoCo's rule).
#[test]
fn ray_normals_give_the_incidence_angle() {
    let m = load(RAY_SCENE);
    let incidence = 30f64.to_radians();
    let dir = [incidence.sin(), 0.0, -incidence.cos()];
    let hit = m.ray([-3.0, 0.0, 1.0], dir, None, true, None).unwrap().expect("the ray meets the floor");
    assert_eq!(hit.geom, id(&m, Obj::Geom, "floor"));
    assert_close3("floor normal", hit.normal, [0.0, 0.0, 1.0], 1e-12);
    let cos = (dir[0] * hit.normal[0] + dir[1] * hit.normal[1] + dir[2] * hit.normal[2]).abs();
    assert_close("|dir·normal|", cos, incidence.cos(), 1e-9);

    let to_ball = [1.0, 0.0, 0.3];
    let hit = m.ray([0.0, 0.0, 0.2], to_ball, None, true, None).unwrap().unwrap();
    assert_eq!(hit.geom, id(&m, Obj::Geom, "ball"));
    let p: [f64; 3] = std::array::from_fn(|k| [0.0, 0.0, 0.2][k] + hit.dist * to_ball[k]);
    let want: [f64; 3] = std::array::from_fn(|k| (p[k] - [1.0, 0.0, 0.5][k]) / 0.2);
    assert_close3("sphere normal", hit.normal, want, 1e-9);

    let hit = m.ray([0.0, 0.5, 0.5], [1.0, 0.0, 0.0], None, true, None).unwrap().unwrap();
    assert_eq!(hit.geom, id(&m, Obj::Geom, "wall"));
    assert_close3("wall's near face", hit.normal, [-1.0, 0.0, 0.0], 1e-12);
    let hit = m.ray([1.0, 0.0, 0.5], [0.0, 0.0, 1.0], None, true, None).unwrap().unwrap();
    assert_close3("from inside the ball, out of it", hit.normal, [0.0, 0.0, 1.0], 1e-12);
}

/// Proves: multi_ray (mj_multiRay) equals one ray (mj_ray) per direction exactly, bit for bit in
/// the distance and the normal and the same geom, over a 360-ray fan at 1° steps from (0, 0, 0.5),
/// tilted ±0.1 rad alternately so the fan holds every outcome: the wall, the ball, the floor and
/// no hit.
#[test]
fn multi_ray_fan_equals_single_rays_bitwise() {
    let mut m = load(RAY_SCENE);
    let names = ["floor", "wall", "ball"].map(|n| id(&m, Obj::Geom, n));
    let origin = [0.0, 0.0, 0.5];
    let dirs: Vec<[f64; 3]> = (0..360)
        .map(|i| {
            let (az, el) = ((i as f64).to_radians(), if i % 2 == 0 { -0.1f64 } else { 0.1 });
            [az.cos() * el.cos(), az.sin() * el.cos(), el.sin()]
        })
        .collect();
    let many = m.multi_ray(origin, &dirs, None, true, None, 1e10).unwrap();
    assert_eq!(many.len(), 360);
    let mut seen = [0usize; 4]; // floor, wall, ball, none
    let bits = |h: &Option<RayHit>| h.map(|h| (h.dist.to_bits(), h.geom, h.normal.map(f64::to_bits)));
    for (i, (dir, got)) in dirs.iter().zip(&many).enumerate() {
        let one = m.ray(origin, *dir, None, true, None).unwrap();
        assert_eq!(bits(got), bits(&one), "ray {i}: {got:?} vs {one:?}");
        seen[got.map_or(3, |h| names.iter().position(|&n| n == h.geom).unwrap())] += 1;
    }
    eprintln!("fan outcomes (floor, wall, ball, none): {seen:?}");
    assert!(seen.iter().all(|&k| k > 0), "the fan must hold every outcome: {seen:?}");
}

// ---- 4. contact forces -----------------------------------------------------------------------

/// Proves: contacts() reports MuJoCo's contacts with mj_contactForce's force in the contact
/// frame, normal first: for a 2 kg box at rest on a plane, the normal forces sum to m·g within
/// 0.5 %, every contact pairs the floor with the box, and each normal is vertical.
#[test]
fn resting_box_normal_forces_sum_to_weight() {
    let mut m = load(
        r#"<mujoco>
          <option timestep="0.002" gravity="0 0 -9.81"/>
          <worldbody>
            <geom name="floor" type="plane" size="0 0 0.05"/>
            <body name="box" pos="0 0 0.1"><freejoint/><geom name="box" type="box" size="0.1 0.1 0.1" mass="2"/></body>
          </worldbody>
        </mujoco>"#,
    );
    let (floor, boxg, body) = (id(&m, Obj::Geom, "floor"), id(&m, Obj::Geom, "box"), id(&m, Obj::Body, "box"));
    assert_close("box mass", m.body_mass(body).unwrap(), 2.0, 1e-12);
    m.step_n(1000);
    m.forward();
    let contacts = m.contacts();
    assert!(!contacts.is_empty(), "the box rests on the floor");
    let weight = 2.0 * 9.81;
    let normal: f64 = contacts.iter().map(|c| c.force[0]).sum();
    eprintln!("{} contacts, normal force sum {normal} N vs m g {weight} N", contacts.len());
    assert!((normal - weight).abs() <= 0.005 * weight, "normal force {normal} vs m g {weight}");
    for c in &contacts {
        let mut pair = [c.geom1, c.geom2];
        pair.sort();
        assert_eq!(pair, { let mut p = [floor, boxg]; p.sort(); p });
        assert_close("|normal z|", c.frame[2].abs(), 1.0, 1e-9);
        assert!(c.dist <= 0.0 + 1e-3, "contact distance {}", c.dist);
    }
}

// ---- 5. determinism --------------------------------------------------------------------------

const ARM: &str = r#"<mujoco>
  <option timestep="0.002"/>
  <worldbody>
    <geom name="floor" type="plane" size="0 0 0.05"/>
    <body name="arm" pos="0 0 0.5">
      <joint name="shoulder" type="hinge" axis="0 1 0" damping="0.1"/>
      <geom type="capsule" fromto="0 0 0 0.4 0 0" size="0.04"/>
      <body name="forearm" pos="0.4 0 0">
        <joint name="elbow" type="hinge" axis="0 1 0" damping="0.1"/>
        <geom type="capsule" fromto="0 0 0 0.4 0 0" size="0.04"/>
        <site name="tip" pos="0.4 0 0"/>
      </body>
    </body>
    <body name="crate" pos="0.6 0 0.1">
      <freejoint name="crate"/>
      <geom name="crate" type="box" size="0.08 0.08 0.08" mass="1"/>
    </body>
  </worldbody>
  <actuator>
    <motor name="shoulder" joint="shoulder" ctrlrange="-5 5" ctrllimited="true"/>
    <motor name="elbow" joint="elbow" ctrlrange="-5 5" ctrllimited="true"/>
  </actuator>
  <sensor>
    <jointpos name="elbow_pos" joint="elbow"/>
    <framepos name="tip_pos" objtype="site" objname="tip"/>
  </sensor>
</mujoco>"#;

/// The ARM scene under one fixed control schedule: returns the state after `steps` steps and the
/// largest contact count seen.
fn run_arm(m: &mut Model, steps: usize) -> (Vec<f64>, usize) {
    let mut most = 0;
    for k in 0..steps {
        let t = k as f64 * 0.002;
        m.set_ctrl(0, 3.0 * (std::f64::consts::PI * t).sin()).unwrap();
        m.set_ctrl(1, 2.0 * (2.0 * std::f64::consts::PI * t).cos()).unwrap();
        m.step();
        most = most.max(m.contacts().len());
    }
    (m.state(), most)
}

/// Proves: MuJoCo stepping through this wrapper is deterministic: two Models from the same XML,
/// one stepped on another thread (Model is Send), under the same control schedule for 2000 steps
/// (arm swinging into a crate and the floor, so contacts are in play), end in bitwise-equal
/// mjSTATE_FULLPHYSICS states; reset() returns to the initial state bitwise, and re-running from
/// it reproduces the same end state bitwise.
#[test]
fn same_xml_same_ctrl_gives_bitwise_equal_state() {
    let mut a = load(ARM);
    let initial = a.state();
    let b = std::thread::spawn(|| {
        let mut b = load(ARM);
        run_arm(&mut b, 2000).0
    });
    let (sa, most) = run_arm(&mut a, 2000);
    let sb = b.join().expect("the other thread's run");
    let bits = |s: &[f64]| s.iter().map(|x| x.to_bits()).collect::<Vec<_>>();
    assert_eq!(sa.len(), sb.len());
    assert_eq!(bits(&sa), bits(&sb), "states differ after 2000 steps");
    assert_ne!(bits(&sa), bits(&initial), "the run must move the system");
    assert!(most > 0, "the run must make contacts");
    assert_close("time is the first state entry", sa[0], 4.0, 1e-9);

    a.reset();
    assert_eq!(bits(&a.state()), bits(&initial), "reset returns to the initial state");
    assert_eq!(bits(&run_arm(&mut a, 2000).0), bits(&sa), "a re-run from reset reproduces the state");
}

// ---- 6. mocap --------------------------------------------------------------------------------

/// Proves: set_mocap places a mocap body exactly where it is set (position bitwise, orientation
/// to rounding) once forward runs, it stays there while the world steps, and set_mocap on a body
/// that is not mocap (a free body, the world body), out of range, or with NaN or a zero
/// quaternion is Err.
#[test]
fn mocap_body_moves_where_set_and_non_mocap_is_err() {
    let mut m = load(
        r#"<mujoco>
          <worldbody>
            <body name="target" mocap="true" pos="0 0 1"><geom type="sphere" size="0.05" contype="0" conaffinity="0"/></body>
            <body name="ball" pos="1 0 1"><freejoint/><geom type="sphere" size="0.1"/></body>
          </worldbody>
        </mujoco>"#,
    );
    let (target, ball) = (id(&m, Obj::Body, "target"), id(&m, Obj::Body, "ball"));
    assert_eq!(m.nmocap(), 1);
    assert_eq!(m.body_xpos(target), Some([0.0, 0.0, 1.0]));
    let (pos, half) = ([0.3, -0.2, 0.7], std::f64::consts::FRAC_PI_4);
    let quat = [half.cos(), 0.0, 0.0, half.sin()]; // 90° about z
    m.set_mocap(target, pos, quat).unwrap();
    m.forward();
    assert_eq!(m.body_xpos(target), Some(pos));
    let q = m.body_xquat(target).unwrap();
    for i in 0..4 {
        assert_close(&format!("xquat[{i}]"), q[i], quat[i], 1e-15);
    }
    let r = m.body_xmat(target).unwrap(); // x axis maps to y
    assert_close3("xmat column 0", [r[0], r[3], r[6]], [0.0, 1.0, 0.0], 1e-15);
    m.step_n(50);
    m.forward();
    assert_eq!(m.body_xpos(target), Some(pos));
    assert!(m.body_xpos(ball).unwrap()[2] < 1.0, "the free ball falls meanwhile");

    let err = m.set_mocap(ball, pos, quat).unwrap_err();
    assert!(err.contains("not a mocap"), "{err}");
    assert!(m.set_mocap(0, pos, quat).is_err());
    assert!(m.set_mocap(m.nbody(), pos, quat).is_err());
    assert!(m.set_mocap(target, [f64::NAN, 0.0, 0.0], quat).is_err());
    assert!(m.set_mocap(target, pos, [0.0; 4]).is_err());
}

/// A mocap box (a person's shape) of half-width `s` at (0, 0, 1), and a free ball beside it at
/// (0, 0.25, 1), radius 0.05, no gravity.
fn person(s: f64) -> Model {
    load(&format!(
        r#"<mujoco>
          <option gravity="0 0 0"/>
          <worldbody>
            <body name="person" mocap="true" pos="0 0 1"><geom name="torso" type="box" size="{s} {s} {s}"/></body>
            <body name="ball" pos="0 0.25 1"><freejoint/><geom name="ball" type="sphere" size="0.05"/></body>
          </worldbody>
        </mujoco>"#
    ))
}

/// Proves: set_geom_size reshapes a geom between steps for rays and contacts as a fresh compile
/// at the new size would. A mocap box resized from 0.1 to 0.3 half-width is hit by a ray along
/// -x from (2, 0, 1) at its new face, 1.7 instead of 1.9. multi_ray, which culls geoms by their
/// bounding sphere, agrees with single rays bitwise, including a ray that missed the small box.
/// The ball beside the box, untouched before the resize, then has the same contacts (geoms,
/// distance, point, to 1e-12) as in a model compiled with the 0.3 box.
#[test]
fn resized_box_is_hit_at_its_new_face() {
    let mut m = person(0.1);
    let torso = id(&m, Obj::Geom, "torso");
    assert_eq!(m.geom_size(torso), Some([0.1; 3]));
    let (origin, minus_x) = ([2.0, 0.0, 1.0], [-1.0, 0.0, 0.0]);
    let before = m.ray(origin, minus_x, None, true, None).unwrap().unwrap();
    assert_eq!(before.geom, torso);
    assert_close("ray to the 0.1 box", before.dist, 1.9, 1e-12);
    let grazing = [-1.0, -0.2 / 1.8, 0.0]; // aims at (0.2, -0.2, 1): beside the small box, inside the big one
    assert_eq!(m.ray(origin, grazing, None, true, None).unwrap(), None);
    assert!(m.contacts().is_empty(), "the ball is clear of the small box");

    m.set_geom_size(torso, [0.3; 3]).unwrap();
    m.forward();
    assert_eq!(m.geom_size(torso), Some([0.3; 3]));
    let after = m.ray(origin, minus_x, None, true, None).unwrap().unwrap();
    assert_eq!(after.geom, torso);
    assert_close("ray to the 0.3 box", after.dist, 1.7, 1e-12);
    assert_close3("its face normal", after.normal, [1.0, 0.0, 0.0], 1e-12);
    let dirs = [minus_x, grazing];
    let many = m.multi_ray(origin, &dirs, None, true, None, 1e10).unwrap();
    for (dir, got) in dirs.iter().zip(&many) {
        let one = m.ray(origin, *dir, None, true, None).unwrap();
        assert_eq!(got.map(|h| (h.dist.to_bits(), h.geom)), one.map(|h| (h.dist.to_bits(), h.geom)));
        assert_eq!(got.map(|h| h.geom), Some(torso), "multi_ray sees the grown box");
    }

    let fresh = person(0.3);
    let (got, want) = (m.contacts(), fresh.contacts());
    assert!(!want.is_empty(), "the 0.3 box overlaps the ball");
    assert_eq!(got.len(), want.len());
    for (a, b) in got.iter().zip(&want) {
        assert_eq!((a.geom1, a.geom2), (b.geom1, b.geom2));
        assert_close("contact distance", a.dist, b.dist, 1e-12);
        assert_close3("contact point", a.pos, b.pos, 1e-12);
    }
}

// ---- 7. bounds -------------------------------------------------------------------------------

/// Proves: every indexed accessor answers an out-of-range id (one past the end, and usize::MAX)
/// with None or Err, never a crash or a read past MuJoCo's arrays, and malformed inputs (wrong
/// lengths, NaN, a zero ray direction, a bad cutoff, a name with NUL, an out-of-range actuator
/// group, a resize of a plane or to a non-positive size) are Err before they reach MuJoCo and
/// change nothing. The model still steps normally afterwards.
#[test]
fn out_of_range_ids_are_none_or_err() {
    let mut m = load(ARM);
    let kinds = [Obj::Body, Obj::Joint, Obj::Geom, Obj::Site, Obj::Actuator, Obj::Sensor];
    for kind in kinds {
        let n = m.count(kind);
        assert!(n > 0, "the ARM scene has a {kind:?}");
        assert!(m.name(kind, n - 1).is_some(), "the last {kind:?} is named");
        for bad in [n, usize::MAX] {
            assert_eq!(m.name(kind, bad), None);
        }
    }
    let [nb, nj, ng, ns, na, nsen] = kinds.map(|k| m.count(k));
    let nv = m.nv();
    for i in [0usize, 1] {
        let bump = |n: usize| if i == 0 { n } else { usize::MAX };
        let (b, j, g, s, a, sen, dof) = (bump(nb), bump(nj), bump(ng), bump(ns), bump(na), bump(nsen), bump(nv));
        assert_eq!(m.geom_body(g), None);
        assert_eq!(m.geom_size(g), None);
        assert!(m.set_geom_size(g, [0.1; 3]).is_err());
        assert_eq!(m.geom_xpos(g), None);
        assert_eq!(m.geom_xmat(g), None);
        assert_eq!(m.body_parent(b), None);
        assert_eq!(m.body_mass(b), None);
        assert_eq!(m.body_xpos(b), None);
        assert_eq!(m.body_xquat(b), None);
        assert_eq!(m.body_xmat(b), None);
        assert_eq!(m.subtree_com(b), None);
        assert_eq!(m.body_cvel(b), None);
        assert_eq!(m.body_velocity(b), None);
        assert_eq!(m.site_xpos(s), None);
        assert_eq!(m.site_xmat(s), None);
        assert_eq!(m.joint_type(j), None);
        assert_eq!(m.joint_dof_adr(j), None);
        assert_eq!(m.qpos(j), None);
        assert_eq!(m.qvel(j), None);
        assert_eq!(m.ctrl(a), None);
        assert_eq!(m.actuator_force(a), None);
        assert_eq!(m.sensor(sen), None);
        assert!(m.set_qpos(j, &[0.0]).is_err());
        assert!(m.set_qvel(j, &[0.0]).is_err());
        assert!(m.set_ctrl(a, 0.0).is_err());
        assert!(m.set_mocap(b, [0.0; 3], [1.0, 0.0, 0.0, 0.0]).is_err());
        assert!(m.set_xfrc_applied(b, [0.0; 6]).is_err());
        assert!(m.set_qfrc_applied(dof, 0.0).is_err());
        assert!(m.set_dof_damping(dof, 0.0).is_err());
        assert!(m.set_joint_frictionloss(j, 0.0).is_err());
        assert!(m.ray([0.0; 3], [0.0, 0.0, -1.0], Some(b), true, None).is_err());
        assert!(m.multi_ray([0.0; 3], &[[0.0, 0.0, -1.0]], Some(b), true, None, 10.0).is_err());
    }
    assert_eq!(m.id(Obj::Body, "nope"), None);
    assert_eq!(m.id(Obj::Body, "ar\0m"), None);
    let (shoulder, crate_joint) = (id(&m, Obj::Joint, "shoulder"), id(&m, Obj::Joint, "crate"));
    assert!(m.set_qpos(shoulder, &[0.0, 0.0]).is_err(), "a hinge takes one value");
    assert!(m.set_qpos(crate_joint, &[0.0; 6]).is_err(), "a free joint takes seven");
    assert!(m.set_qvel(crate_joint, &[0.0; 7]).is_err(), "and six velocities");
    assert!(m.set_qpos(shoulder, &[f64::NAN]).is_err());
    assert!(m.set_ctrl(0, f64::INFINITY).is_err());
    assert!(m.set_qfrc_applied(0, f64::NAN).is_err());
    assert!(m.set_xfrc_applied(1, [f64::NAN; 6]).is_err());
    assert!(m.set_dof_damping(0, -1.0).is_err());
    assert!(m.set_joint_frictionloss(shoulder, f64::NAN).is_err());
    assert!(m.ray([0.0; 3], [0.0; 3], None, true, None).is_err(), "zero direction");
    assert!(m.ray([f64::NAN, 0.0, 0.0], [0.0, 0.0, -1.0], None, true, None).is_err());
    assert!(m.multi_ray([0.0; 3], &[[0.0, 0.0, -1.0], [0.0; 3]], None, true, None, 10.0).is_err());
    for cutoff in [0.0, -1.0, f64::NAN, f64::INFINITY] {
        assert!(m.multi_ray([0.0; 3], &[[0.0, 0.0, -1.0]], None, true, None, cutoff).is_err(), "cutoff {cutoff}");
    }
    assert_eq!(m.multi_ray([0.0; 3], &[], None, true, None, 10.0).unwrap(), Vec::new());
    let (floor, crate_geom) = (id(&m, Obj::Geom, "floor"), id(&m, Obj::Geom, "crate"));
    let err = m.set_geom_size(floor, [1.0; 3]).unwrap_err();
    assert!(err.contains("not a sphere"), "a plane's size is not its collision shape: {err}");
    assert!(m.set_geom_size(crate_geom, [0.1, 0.0, 0.1]).is_err(), "a box needs three positive half-sizes");
    assert!(m.set_geom_size(crate_geom, [0.1, -0.1, 0.1]).is_err());
    assert!(m.set_geom_size(crate_geom, [0.1, f64::NAN, 0.1]).is_err());
    assert_eq!(m.geom_size(crate_geom), Some([0.08; 3]), "a refused resize changes nothing");
    assert!(m.set_actuator_group_disabled(MAX_ACTUATOR_GROUP + 1, true).is_err());
    assert!(!m.actuator_group_disabled(MAX_ACTUATOR_GROUP + 1));
    assert!(!m.actuator_group_disabled(u32::MAX));

    m.step_n(100);
    assert!(m.state().iter().all(|x| x.is_finite()));
}

// ---- joints, velocities, actuators, sensors, applied forces ----------------------------------

/// Proves: qpos and qvel sizes follow the joint type (7/4/1/1 and 6/3/1/1), the joints' dof
/// slices tile qvel exactly (consecutive, summing to nv), and set_qpos / set_qvel write only
/// their own joint: distinct values written to every joint read back unchanged.
#[test]
fn joint_slices_follow_type_and_round_trip() {
    let mut m = load(
        r#"<mujoco>
          <option gravity="0 0 0"/>
          <worldbody>
            <body pos="0 0 1"><freejoint name="free"/><geom type="sphere" size="0.1"/></body>
            <body pos="1 0 1"><joint name="ball" type="ball"/><geom type="sphere" size="0.1"/></body>
            <body pos="2 0 1"><joint name="slide" type="slide" axis="1 0 0"/><geom type="sphere" size="0.1"/></body>
            <body pos="3 0 1"><joint name="hinge" type="hinge" axis="0 0 1"/><geom type="sphere" size="0.1"/></body>
          </worldbody>
        </mujoco>"#,
    );
    let want = [("free", JointType::Free, 7, 6), ("ball", JointType::Ball, 4, 3), ("slide", JointType::Slide, 1, 1), ("hinge", JointType::Hinge, 1, 1)];
    let mut dof = 0;
    for (k, (name, ty, nq, nv)) in want.iter().enumerate() {
        let j = id(&m, Obj::Joint, name);
        assert_eq!(m.joint_type(j), Some(*ty));
        assert_eq!((ty.nq(), ty.nv()), (*nq, *nv));
        assert_eq!(m.qpos(j).unwrap().len(), *nq);
        assert_eq!(m.qvel(j).unwrap().len(), *nv);
        assert_eq!(m.joint_dof_adr(j), Some(dof), "joint {name}'s dofs follow the previous joint's");
        dof += nv;
        let qp: Vec<f64> = (0..*nq).map(|i| (10 * k + i) as f64 + 0.5).collect();
        let qv: Vec<f64> = (0..*nv).map(|i| -((10 * k + i) as f64) - 0.25).collect();
        m.set_qpos(j, &qp).unwrap();
        m.set_qvel(j, &qv).unwrap();
    }
    assert_eq!(dof, m.nv());
    for (k, (name, _, nq, nv)) in want.iter().enumerate() {
        let j = id(&m, Obj::Joint, name);
        let qp: Vec<f64> = (0..*nq).map(|i| (10 * k + i) as f64 + 0.5).collect();
        let qv: Vec<f64> = (0..*nv).map(|i| -((10 * k + i) as f64) - 0.25).collect();
        assert_eq!(m.qpos(j).unwrap(), qp, "{name} qpos");
        assert_eq!(m.qvel(j).unwrap(), qv, "{name} qvel");
    }
}

/// Proves: body_velocity is the world-frame velocity of the body frame's origin, with MuJoCo's
/// (rot:lin) order mapped to angular and linear: a hinge spinning at w = 2 rad/s about z moves a
/// child body at r = (1, 0, 0) with linear w × r = (0, 2, 0) and angular (0, 0, 2); a slide
/// joint gives pure linear velocity along its axis. body_cvel's rotational part is the same
/// angular velocity.
#[test]
fn body_velocity_is_world_frame_at_body_origin() {
    let mut m = load(
        r#"<mujoco>
          <option gravity="0 0 0"/>
          <worldbody>
            <body name="rotor"><joint name="spin" type="hinge" axis="0 0 1"/><geom type="sphere" size="0.1"/>
              <body name="rim" pos="1 0 0"><geom type="sphere" size="0.05"/></body>
            </body>
            <body name="cart" pos="0 3 0"><joint name="rail" type="slide" axis="0 1 0"/><geom type="box" size="0.1 0.1 0.1"/></body>
          </worldbody>
        </mujoco>"#,
    );
    let (spin, rail) = (id(&m, Obj::Joint, "spin"), id(&m, Obj::Joint, "rail"));
    let (rim, cart, rotor) = (id(&m, Obj::Body, "rim"), id(&m, Obj::Body, "cart"), id(&m, Obj::Body, "rotor"));
    assert_eq!(m.body_parent(rim), Some(rotor));
    assert_eq!(m.body_parent(rotor), Some(0));
    m.set_qvel(spin, &[2.0]).unwrap();
    m.set_qvel(rail, &[0.3]).unwrap();
    m.forward();
    let v = m.body_velocity(rim).unwrap();
    assert_close3("rim linear", v.linear, [0.0, 2.0, 0.0], 1e-12);
    assert_close3("rim angular", v.angular, [0.0, 0.0, 2.0], 1e-12);
    let c = m.body_cvel(rim).unwrap();
    assert_close3("rim cvel rot", [c[0], c[1], c[2]], [0.0, 0.0, 2.0], 1e-12);
    let v = m.body_velocity(cart).unwrap();
    assert_close3("cart linear", v.linear, [0.0, 0.3, 0.0], 1e-12);
    assert_close3("cart angular", v.angular, [0.0; 3], 1e-12);
}

/// Proves: set_ctrl reaches MuJoCo's ctrl through the 4.0 actuator → control address and a motor
/// acts through its gear (actuator_force = ctrl = 1.5 in actuation space; the 1 kg slider then
/// accelerates at gear·ctrl = 3 m/s², so qvel = 3 t to rounding); sensors read their own slice of
/// sensordata (jointpos = the joint's qpos, framepos of a site = site_xpos); and applied forces
/// act: xfrc_applied of m·g upward holds a free 2 kg body still, clear_xfrc_applied lets it fall,
/// and qfrc_applied of 0.5 N on the slider's dof adds 0.5 m/s².
#[test]
fn ctrl_sensors_and_applied_forces_act() {
    let mut m = load(
        r#"<mujoco>
          <option timestep="0.002" gravity="0 0 -9.81" integrator="Euler"/>
          <worldbody>
            <body name="slider" pos="0 0 1">
              <joint name="slide" type="slide" axis="1 0 0"/>
              <geom type="box" size="0.1 0.1 0.1" mass="1" contype="0" conaffinity="0"/>
              <site name="mark" pos="0.1 0 0"/>
            </body>
            <body name="float" pos="2 0 1"><freejoint name="float"/><geom type="sphere" size="0.1" mass="2" contype="0" conaffinity="0"/></body>
          </worldbody>
          <actuator><motor name="push" joint="slide" gear="2"/></actuator>
          <sensor>
            <jointpos name="slide_pos" joint="slide"/>
            <framepos name="mark_pos" objtype="site" objname="mark"/>
          </sensor>
        </mujoco>"#,
    );
    let (push, slide, float) = (id(&m, Obj::Actuator, "push"), id(&m, Obj::Joint, "slide"), id(&m, Obj::Body, "float"));
    let (float_j, mark) = (id(&m, Obj::Joint, "float"), id(&m, Obj::Site, "mark"));
    assert_eq!((m.nactuator(), m.nu()), (1, 1));
    m.set_ctrl(push, 1.5).unwrap();
    assert_eq!(m.ctrl(push), Some(1.5));
    m.set_xfrc_applied(float, [0.0, 0.0, 2.0 * 9.81, 0.0, 0.0, 0.0]).unwrap();
    m.forward();
    assert_eq!(m.actuator_force(push), Some(1.5));
    m.step_n(100);
    let t = 100.0 * 0.002;
    assert_close("slider qvel = gear ctrl t", m.qvel(slide).unwrap()[0], 3.0 * t, 1e-9);
    assert_close("float holds still", m.qvel(float_j).unwrap()[2], 0.0, 1e-9);

    m.forward();
    let (pos, sp) = (m.qpos(slide).unwrap()[0], m.sensor(id(&m, Obj::Sensor, "slide_pos")).unwrap());
    assert_eq!(sp, vec![pos]);
    let fp = m.sensor(id(&m, Obj::Sensor, "mark_pos")).unwrap();
    assert_eq!(fp.as_slice(), m.site_xpos(mark).unwrap().as_slice());
    assert_close3("site follows the slider", m.site_xpos(mark).unwrap(), [pos + 0.1, 0.0, 1.0], 1e-12);

    m.clear_xfrc_applied();
    m.set_ctrl(push, 0.0).unwrap();
    let dof = m.joint_dof_adr(slide).unwrap();
    m.set_qfrc_applied(dof, 0.5).unwrap();
    let (v0, fz0) = (m.qvel(slide).unwrap()[0], m.qvel(float_j).unwrap()[2]);
    m.step_n(100);
    assert_close("slider gains 0.5 m/s² t", m.qvel(slide).unwrap()[0] - v0, 0.5 * t, 1e-9);
    assert_close("float falls once cleared", m.qvel(float_j).unwrap()[2] - fz0, -9.81 * t, 1e-9);
}

// ---- model parameter writes ------------------------------------------------------------------

/// Hinge wheel with I = 0.1 kg·m² about its axis, no gravity: the scene for the parameter tests.
fn wheel(damping: f64, actuator_group: Option<u32>) -> Model {
    let actuator = actuator_group
        .map(|g| format!(r#"<actuator><velocity name="drive" joint="axle" kv="1" group="{g}"/></actuator>"#))
        .unwrap_or_default();
    load(&format!(
        r#"<mujoco>
          <option timestep="0.002" gravity="0 0 0" integrator="Euler"/>
          <worldbody>
            <body name="wheel">
              <joint name="axle" type="hinge" axis="0 0 1" damping="{damping}"/>
              <inertial pos="0 0 0" mass="1" diaginertia="0.1 0.1 0.1"/>
              <geom type="cylinder" size="0.2 0.05" contype="0" conaffinity="0"/>
            </body>
          </worldbody>
          {actuator}
        </mujoco>"#
    ))
}

const WHEEL_I: f64 = 0.1;

/// Proves: set_dof_damping writes MuJoCo's dof damping between steps, and Euler treats it
/// implicitly as MuJoCo documents: (I + h b) a = -b v, so each step scales the velocity by
/// I / (I + h b). A wheel spun to 1 rad/s with damping written to 0.2 N·m·s holds that law over
/// 500 steps to 1e-12 relative; before the write (damping 0) it does not slow at all.
#[test]
fn dof_damping_write_sets_the_decay() {
    let mut m = wheel(0.0, None);
    let axle = id(&m, Obj::Joint, "axle");
    m.set_qvel(axle, &[1.0]).unwrap();
    m.step_n(10);
    assert_eq!(m.qvel(axle).unwrap(), vec![1.0], "no damping, no slowing");
    let (h, b) = (m.timestep(), 0.2);
    m.set_dof_damping(m.joint_dof_adr(axle).unwrap(), b).unwrap();
    m.step_n(500);
    let want = (WHEEL_I / (WHEEL_I + h * b)).powi(500);
    let got = m.qvel(axle).unwrap()[0];
    assert!(((got - want) / want).abs() < 1e-12, "v after 500 steps: {got} vs {want}");
}

/// Proves: set_actuator_group_disabled cuts a drive as mjOption.disableactuator does. A velocity
/// servo in group 1 (kv = 1, target 5 rad/s) spins the wheel up to its steady state
/// kv·5/(kv + b) with actuator_force > 0. With group 1 disabled, actuator_force is exactly 0 and
/// the wheel coasts on its dof damping alone, v[n+1] = v[n]·I/(I + h b), to 1e-12 relative over
/// 500 steps. Re-enabled, the servo drives it back to the steady state. Group 0 is never disabled.
#[test]
fn disabled_actuator_group_stops_the_drive() {
    let b = 0.2;
    let mut m = wheel(b, Some(1));
    let (axle, drive) = (id(&m, Obj::Joint, "axle"), id(&m, Obj::Actuator, "drive"));
    let h = m.timestep();
    let steady = 5.0 / (1.0 + b);
    m.set_ctrl(drive, 5.0).unwrap();
    m.step_n(1000);
    assert_close("driven to steady state", m.qvel(axle).unwrap()[0], steady, 1e-6);
    assert!(m.actuator_force(drive).unwrap() > 0.5);

    m.set_actuator_group_disabled(1, true).unwrap();
    assert!(m.actuator_group_disabled(1) && !m.actuator_group_disabled(0));
    m.forward();
    assert_eq!(m.actuator_force(drive), Some(0.0));
    let v0 = m.qvel(axle).unwrap()[0];
    for _ in 0..500 {
        m.step();
        assert_eq!(m.actuator_force(drive), Some(0.0));
    }
    let want = v0 * (WHEEL_I / (WHEEL_I + h * b)).powi(500);
    let got = m.qvel(axle).unwrap()[0];
    assert!(((got - want) / want).abs() < 1e-12, "coasting: {got} vs {want}");
    assert_eq!(m.ctrl(drive), Some(5.0), "the control stays as set");

    m.set_actuator_group_disabled(1, false).unwrap();
    assert!(!m.actuator_group_disabled(1));
    m.forward();
    assert!(m.actuator_force(drive).unwrap() > 0.5, "re-enabled, the servo pushes again");
    m.step_n(1000);
    assert_close("driven back to steady state", m.qvel(axle).unwrap()[0], steady, 1e-6);
}

/// Proves: set_joint_frictionloss writes the joint's dry friction between steps. With frictionloss
/// 2 N·m the wheel holds under 1.5 N·m applied on its dof (qfrc_applied), and turns under 2.5 N·m
/// with the net 0.5 N·m: θ = 0.5/(2 I) t² = 2.5 rad after 1 s, within 2 %. Without the write
/// (frictionloss 0) the same 1.5 N·m spins it at 15 rad/s after 1 s, so the hold comes from the
/// write. MuJoCo's friction loss is a soft constraint ("slow slippage", modeling.rst), so holding
/// means creeping at the documented rate, not zero: friction rows have no position residual, so
/// d = solimp[0] = 0.9 and b = 2/(solimp[1]·timeconst) = 2/(0.95·0.02); the regularizer is
/// R = (1-d)/d·A with A = 1/I (computation/index.rst); at rest the friction force τ balances
/// R⁻¹·b·v, so v = τ R/b = 0.01583 rad/s, which the test asserts to 1e-6 relative (about 1000
/// times slower than the free wheel).
#[test]
fn frictionloss_holds_below_and_slips_above() {
    let run = |frictionloss: Option<f64>, torque: f64| {
        let mut m = wheel(0.0, None);
        let axle = id(&m, Obj::Joint, "axle");
        if let Some(f) = frictionloss {
            m.set_joint_frictionloss(axle, f).unwrap();
        }
        m.set_qfrc_applied(m.joint_dof_adr(axle).unwrap(), torque).unwrap();
        m.step_n(500);
        assert_close("time", m.time(), 1.0, 1e-12);
        (m.qpos(axle).unwrap()[0], m.qvel(axle).unwrap()[0])
    };
    let t = 1.0;
    let (_, free_v) = run(None, 1.5);
    assert_close("free wheel under 1.5 N·m", free_v, 1.5 / WHEEL_I * t, 1e-9);
    let (held, held_v) = run(Some(2.0), 1.5);
    eprintln!("held under 1.5 N·m: angle {held} rad, velocity {held_v} rad/s after {t} s");
    let (d, b) = (0.9, 2.0 / (0.95 * 0.02));
    let creep = 1.5 * ((1.0 - d) / d / WHEEL_I) / b;
    assert!(((held_v - creep) / creep).abs() < 1e-6, "creep {held_v} rad/s vs MuJoCo's soft-friction rate {creep}");
    assert!(held.abs() < creep * t + 1e-3, "held angle {held} rad after {t} s");
    let (slip, _) = run(Some(2.0), 2.5);
    eprintln!("slipping under 2.5 N·m: angle {slip} rad after {t} s");
    let want = 0.5 / (2.0 * WHEEL_I) * t * t;
    assert!((slip - want).abs() <= 0.02 * want, "slip angle {slip} vs {want}");
}
