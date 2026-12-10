// Builds the C shim against MuJoCo 4.0.0's own headers and links the pinned libmujoco.
//
// MUJOCO_DIR is the MuJoCo pip wheel's package directory: it holds libmujoco.so.4.0.0 and
// include/mujoco/*.h. Default: the wheel pinned for this repository,
// $HOME/tools/venvs/mujoco/lib/python3.14/site-packages/mujoco. A missing header or library
// stops the build here, with the path that was searched; there is no build without MuJoCo.
use std::path::PathBuf;

const LIB: &str = "libmujoco.so.4.0.0";
const WHEEL: &str = "tools/venvs/mujoco/lib/python3.14/site-packages/mujoco";

fn main() {
    println!("cargo:rerun-if-env-changed=MUJOCO_DIR");
    println!("cargo:rerun-if-changed=src/shim.c");
    let dir = match std::env::var_os("MUJOCO_DIR") {
        Some(d) => PathBuf::from(d),
        None => {
            let home = std::env::var_os("HOME")
                .expect("vigil-mujoco: neither MUJOCO_DIR nor HOME is set, so the MuJoCo 4.0.0 wheel cannot be found");
            PathBuf::from(home).join(WHEEL)
        }
    };
    let header = dir.join("include/mujoco/mujoco.h");
    let lib = dir.join(LIB);
    if !header.is_file() {
        panic!(
            "vigil-mujoco: MuJoCo 4.0.0 header not found at {} (set MUJOCO_DIR to the mujoco 4.0.0 wheel's package directory)",
            header.display()
        );
    }
    if !lib.is_file() {
        panic!(
            "vigil-mujoco: {LIB} not found at {} (set MUJOCO_DIR to the mujoco 4.0.0 wheel's package directory)",
            lib.display()
        );
    }
    println!("cargo:rerun-if-changed={}", header.display());
    println!("cargo:rerun-if-changed={}", lib.display());

    cc::Build::new()
        .file("src/shim.c")
        .include(dir.join("include"))
        .warnings(true)
        .extra_warnings(true)
        .warnings_into_errors(true)
        .compile("vigil_mujoco_shim");

    let d = dir.display();
    println!("cargo:rustc-link-search=native={d}");
    // The wheel ships only the versioned file (no libmujoco.so symlink), so link it by name.
    println!("cargo:rustc-link-lib=dylib:+verbatim={LIB}");
    // This package's tests and binaries find the library without LD_LIBRARY_PATH.
    println!("cargo:rustc-link-arg=-Wl,-rpath,{d}");
    // Dependents read this as DEP_MUJOCO_LIB_DIR and add the same rpath to their own binaries.
    println!("cargo:lib_dir={d}");
}
