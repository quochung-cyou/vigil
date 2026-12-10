// camd talks to QNX Video Capture (vcapture/capture.h, libcapture.so.1) through
// a C shim compiled by qcc against the SDP's own header, so no property code
// or struct layout is guessed on the Rust side. Only this crate links
// libcapture, so the other node binaries do not depend on it. Which driver
// answers is the image's choice: every libcapture-*.so driver in the SDP has
// the soname libcapture.so.1 (libcapture-simulated.so in the QEMU image,
// libcapture-usb-uvc.so for a UVC camera on the Pi 5). Requires the QNX SDP
// environment; code/tools/qnx/build.sh sets CC_<target>=qcc.
fn main() {
    println!("cargo::rustc-check-cfg=cfg(vigil_qnx)");
    println!("cargo:rerun-if-changed=src/qnx/capture_shim.c");
    let target_os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    if target_os == "nto" || target_os == "qnx" {
        println!("cargo:rustc-cfg=vigil_qnx");
        cc::Build::new().file("src/qnx/capture_shim.c").warnings(true).compile("vigil_capture_shim");
        println!("cargo:rustc-link-lib=dylib=capture");
    }
}
