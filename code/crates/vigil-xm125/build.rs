// libxm125 (code/qnx-drivers/xm125, Apache-2.0, published on its own) and the
// emulator core, compiled with the target's C compiler: cc on Linux; on QNX the
// SDP's qcc, which code/tools/qnx/build.sh sets as CC_<target> with
// CFLAGS_<target>=-Vgcc_nto<arch>. src/xm125_rs.c is the scalar-only surface
// the Rust side calls, so no C struct layout is mirrored in Rust.
fn main() {
    let lib = "../../qnx-drivers/xm125";
    let files = [
        "src/xm125_proto.c",
        "src/xm125_json.c",
        "src/xm125_client.c",
        "src/xm125_serial.c",
        "emu/xm125_emu.c",
    ];
    let mut b = cc::Build::new();
    b.std("gnu11").include(format!("{lib}/include")).warnings(true).file("src/xm125_rs.c");
    for f in files {
        b.file(format!("{lib}/{f}"));
        println!("cargo:rerun-if-changed={lib}/{f}");
    }
    println!("cargo:rerun-if-changed={lib}/include/xm125.h");
    println!("cargo:rerun-if-changed={lib}/include/xm125_serial.h");
    println!("cargo:rerun-if-changed={lib}/emu/xm125_emu.h");
    println!("cargo:rerun-if-changed={lib}/src/xm125_json.h");
    println!("cargo:rerun-if-changed=src/xm125_rs.c");
    b.compile("xm125");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("qnx") {
        println!("cargo:rustc-link-lib=m");
    }
}
