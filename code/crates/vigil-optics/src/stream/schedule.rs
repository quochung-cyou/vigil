//! When stream frames are taken, and at which sensor binning.

use crate::camera::NATIVE_SIZE_PX;

/// Frame times t_i = t0 + i/fps for every i with t_i ≤ t_end (the recording's
/// last frame), so the stream covers the recording and never runs past it.
/// Computed from the index (no accumulated rounding).
pub fn frame_times(t0: f64, t_end: f64, fps: f64) -> Vec<f64> {
    if fps.is_nan() || fps <= 0.0 || t_end < t0 {
        return Vec::new();
    }
    // t_end is the recording's last frame, the World's f32 tick, and the grid
    // is the exact decimal. A grid time within the cross-clock slack of t_end
    // is that frame (107999.9 s is 107999.8984375 s in f32).
    let n = ((t_end + vigil_core::tick::cross_clock_slack_s(t_end) - t0) * fps).floor() as usize + 1;
    (0..n).map(|i| t0 + i as f64 / fps).collect()
}

/// Binning factor b for an output width: the native 4608 × 2592 readout
/// summed in b × b blocks, which must tile it exactly and give even
/// dimensions (H.264 4:2:0). Returns (b, width, height).
pub fn binning_for_width(width: u32) -> Result<(u32, u32, u32), String> {
    let [nw, nh] = NATIVE_SIZE_PX;
    if width == 0 || nw % width != 0 {
        return Err(format!(
            "--width {width}: must divide the native width {nw} (e.g. 1152, 768, 576, 512)"
        ));
    }
    let b = nw / width;
    if nh % b != 0 {
        return Err(format!(
            "--width {width}: binning {b} does not divide the native height {nh}"
        ));
    }
    let h = nh / b;
    if !width.is_multiple_of(2) || !h.is_multiple_of(2) {
        return Err(format!(
            "--width {width}: {width} x {h} is not even (H.264 4:2:0 needs even sizes)"
        ));
    }
    Ok((b, width, h))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn covers_the_recording_and_never_runs_past_it() {
        // The night episode: 10 Hz frames from 0.0 to 419.9 s.
        let t = frame_times(0.0, 419.9, 5.0);
        assert_eq!(t.len(), 2100);
        assert_eq!(t[0], 0.0);
        assert!((t[t.len() - 1] - 419.8).abs() < 1e-9);
        assert!(t.iter().all(|&x| x <= 419.9));
        // Spacing exactly 1/fps, from the index.
        assert!(t.windows(2).all(|w| (w[1] - w[0] - 0.2).abs() < 1e-9));
        assert!((t[1234] - 246.8).abs() < 1e-9);
    }

    #[test]
    fn keeps_a_frame_on_the_last_recorded_time() {
        let t = frame_times(0.0, 10.0, 5.0);
        assert_eq!(t.len(), 51);
        assert_eq!(*t.last().unwrap(), 10.0);
    }

    #[test]
    fn empty_for_bad_input() {
        assert!(frame_times(0.0, 10.0, 0.0).is_empty());
        assert!(frame_times(5.0, 1.0, 5.0).is_empty());
        assert!(frame_times(0.0, 10.0, f64::NAN).is_empty());
    }

    #[test]
    fn binning_tiles_the_native_readout() {
        assert_eq!(binning_for_width(1152).unwrap(), (4, 1152, 648));
        assert_eq!(binning_for_width(576).unwrap(), (8, 576, 324));
        assert_eq!(binning_for_width(768).unwrap(), (6, 768, 432));
        assert!(binning_for_width(640).is_err());
        assert!(binning_for_width(0).is_err());
    }
}
