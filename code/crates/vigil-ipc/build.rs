// QNX native message passing is used when targeting QNX: `target_os = "nto"`
// (QNX 7.x targets, e.g. x86_64-pc-nto-qnx710) or `"qnx"` (QNX 8.0 targets,
// x86_64-pc-qnx / aarch64-unknown-qnx). Both set the `vigil_qnx` cfg and build
// the C shim, compiled by qcc against the real QNX headers, so no QNX struct
// layout is guessed on the Rust side. Requires the QNX SDP environment
// (source ~/qnx800/qnxsdp-env.sh); code/tools/qnx/build.sh sets
// CC_<target>=qcc and CFLAGS_<target>=-Vgcc_ntox86_64 (or _ntoaarch64le).
fn main() {
    println!("cargo::rustc-check-cfg=cfg(vigil_qnx)");
    println!("cargo:rerun-if-changed=src/qnx/vigil_qnx_ipc.c");
    let target_os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    if target_os == "nto" || target_os == "qnx" {
        println!("cargo:rustc-cfg=vigil_qnx");
        cc::Build::new()
            .file("src/qnx/vigil_qnx_ipc.c")
            .warnings(true)
            .compile("vigil_qnx_ipc");
    }
}
