//! Rounding of the wing's overview frames: positions to the millimetre and
//! angles to the milliradian, so the JSON stays small (eight apartments, two
//! staff, eight robots at 2 Hz). The apartments' own recordings keep full
//! precision.

use vigil_contract::*;

pub fn r3(x: f32) -> f32 {
    (x * 1000.0).round() / 1000.0
}

pub fn r3p(p: [f32; 2]) -> [f32; 2] {
    [r3(p[0]), r3(p[1])]
}

/// One overview frame, rounded.
pub fn round_frame(mut f: WingFrame) -> WingFrame {
    f.t = r3(f.t);
    for p in &mut f.people {
        p.position = r3p(p.position);
        p.yaw_rad = r3(p.yaw_rad);
        p.support_height_m = r3(p.support_height_m);
    }
    for r in &mut f.robots {
        r.position = r3p(r.position);
        r.yaw_rad = r3(r.yaw_rad);
        r.linear_speed_m_s = r3(r.linear_speed_m_s);
        r.neck_m = r3(r.neck_m);
        r.battery_pct = (r.battery_pct * 10.0).round() / 10.0;
    }
    for o in &mut f.objects {
        o.position = r3p(o.position);
        o.yaw_rad = r3(o.yaw_rad);
    }
    // A door's angle too (open, π/2, is written 1.571).
    for d in &mut f.doors {
        d.open_rad = r3(d.open_rad);
    }
    f
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rounding_is_to_the_millimetre() {
        assert_eq!(r3(1.23456), 1.235);
        assert_eq!(r3p([0.0004, -2.0006]), [0.0, -2.001]);
    }
}
