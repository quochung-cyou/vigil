//! The room node's camera process (camd): frames from QNX Video Capture into
//! the room-node runtime's feed (vigil-nodes sources.rs).
//!
//! camd is driver-independent. It links libcapture.so.1, and the image decides
//! which driver that is: every libcapture-*.so driver in QNX SDP 8.0 carries
//! that soname. The QEMU image installs libcapture-simulated.so, which runs the
//! real capture path on QNX but shows the driver's test frames, not our scene.
//! The supported route for the Pi 5 is libcapture-usb-uvc.so with a UVC camera
//! module. This SDP has no driver for the Pi 5's RP1 CSI-2 receiver or for the
//! IMX708 of the Camera Module 3 (docs/QNX.md, "Room-node runtime").
//! Its command line ([`cli`]) builds on every target.

pub mod cli;

use vigil_perception::spec::{CAMERA_H, CAMERA_W};

/// Box-average an 8-bit luminance image of `w` × `h` down (or nearest-sample
/// up) to the perception model's CAMERA_W × CAMERA_H.
pub fn to_camera_size(luma: &[u8], w: usize, h: usize) -> Vec<u8> {
    assert_eq!(luma.len(), w * h, "luminance is {} bytes for {w}×{h}", luma.len());
    let mut out = vec![0u8; CAMERA_W * CAMERA_H];
    for oy in 0..CAMERA_H {
        let (y0, y1) = (oy * h / CAMERA_H, ((oy + 1) * h / CAMERA_H).max(oy * h / CAMERA_H + 1));
        for ox in 0..CAMERA_W {
            let (x0, x1) = (ox * w / CAMERA_W, ((ox + 1) * w / CAMERA_W).max(ox * w / CAMERA_W + 1));
            let (mut sum, mut n) = (0u32, 0u32);
            for y in y0..y1.min(h) {
                for x in x0..x1.min(w) {
                    sum += luma[y * w + x] as u32;
                    n += 1;
                }
            }
            out[oy * CAMERA_W + ox] = ((sum + n / 2) / n.max(1)) as u8;
        }
    }
    out
}

#[cfg(vigil_qnx)]
mod capture {
    use super::to_camera_size;
    use std::ffi::{c_char, c_int, c_void, CStr};
    use std::io;
    use vigil_nodes::sources::{CameraFrame, CameraSource};

    extern "C" {
        fn vc_open(device: i32, source: i32, width: i32, height: i32, nbuffers: i32, out: *mut *mut c_void) -> c_int;
        fn vc_device_info(h: *mut c_void) -> *const c_char;
        fn vc_next(h: *mut c_void, timeout_ns: u64, luma: *mut u8) -> c_int;
        fn vc_close(h: *mut c_void);
    }

    /// Which capture call failed (vc_open's negative step numbers).
    fn step(code: c_int) -> &'static str {
        match code {
            -1 => "allocating the context",
            -2 => "capture_create_context",
            -3 => "selecting CAPTURE_PROPERTY_DEVICE",
            -4 => "selecting CAPTURE_PROPERTY_SRC_INDEX",
            -5 => "setting the YUY2 destination format and size",
            -6 => "creating the driver's frame buffers",
            _ => "enabling capture",
        }
    }

    pub struct CaptureCamera {
        handle: *mut c_void,
        width: usize,
        height: usize,
        luma: Vec<u8>,
        timeout_ns: u64,
    }

    impl CaptureCamera {
        /// Open capture device `device` (the SDP's sample program uses 1),
        /// input `source`, delivering `width` × `height` frames.
        pub fn open(device: i32, source: i32, width: usize, height: usize, nbuffers: i32, timeout_ns: u64) -> io::Result<Self> {
            let mut handle = std::ptr::null_mut();
            let rc = unsafe { vc_open(device, source, width as i32, height as i32, nbuffers, &mut handle) };
            if rc != 0 {
                let os = io::Error::last_os_error();
                return Err(io::Error::new(os.kind(), format!("QNX Video Capture: {} failed: {os}", step(rc))));
            }
            Ok(CaptureCamera { handle, width, height, luma: vec![0; width * height], timeout_ns })
        }

        /// The driver's description of the device (CAPTURE_PROPERTY_DEVICE_INFO).
        pub fn device_info(&self) -> String {
            unsafe { CStr::from_ptr(vc_device_info(self.handle)) }.to_string_lossy().into_owned()
        }
    }

    /// Seconds since local midnight now (the care rules' night window).
    fn clock_s() -> f32 {
        let now = unsafe { libc::time(std::ptr::null_mut()) };
        let mut tm: libc::tm = unsafe { std::mem::zeroed() };
        unsafe { libc::localtime_r(&now, &mut tm) };
        (tm.tm_hour * 3600 + tm.tm_min * 60 + tm.tm_sec) as f32
    }

    impl CameraSource for CaptureCamera {
        fn next_frame(&mut self) -> io::Result<Option<CameraFrame>> {
            if unsafe { vc_next(self.handle, self.timeout_ns, self.luma.as_mut_ptr()) } != 0 {
                let os = io::Error::last_os_error();
                return Err(io::Error::new(os.kind(), format!("QNX Video Capture: capture_get_frame: {os}")));
            }
            let pixels = to_camera_size(&self.luma, self.width, self.height);
            // The device's frame time (sources.rs): CLOCK_MONOTONIC as MonoS, unchanged by a camd restart.
            let t = vigil_nodes::sources::device_clock_s();
            Ok(Some(CameraFrame { t, clock_s: clock_s(), pixels }))
        }
    }

    impl Drop for CaptureCamera {
        fn drop(&mut self) {
            unsafe { vc_close(self.handle) }
        }
    }
}

#[cfg(vigil_qnx)]
pub use capture::CaptureCamera;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_uniform_image_stays_uniform_at_every_size() {
        for (w, h) in [(CAMERA_W, CAMERA_H), (640, 360), (1280, 720), (160, 90), (333, 211)] {
            let out = to_camera_size(&vec![137u8; w * h], w, h);
            assert_eq!(out.len(), CAMERA_W * CAMERA_H);
            assert!(out.iter().all(|&p| p == 137), "{w}×{h}");
        }
    }

    #[test]
    fn halving_averages_each_2x2_block() {
        let (w, h) = (CAMERA_W * 2, CAMERA_H * 2);
        // Columns alternate 0 and 200: every 2×2 block averages to 100.
        let luma: Vec<u8> = (0..w * h).map(|i| if i % 2 == 0 { 0 } else { 200 }).collect();
        assert!(to_camera_size(&luma, w, h).iter().all(|&p| p == 100));
    }

    #[test]
    fn the_same_size_is_copied_unchanged() {
        let luma: Vec<u8> = (0..CAMERA_W * CAMERA_H).map(|i| (i * 7 % 251) as u8).collect();
        assert_eq!(to_camera_size(&luma, CAMERA_W, CAMERA_H), luma);
    }
}
