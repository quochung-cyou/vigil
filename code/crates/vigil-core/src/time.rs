use serde::{Deserialize, Serialize};

/// Time stamp in nanoseconds since the start of a run.
///
/// The simulator and the product share this clock. In the simulator it is
/// simulated time; on hardware it is CLOCK_MONOTONIC.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
pub struct Nanos(pub i64);

impl Nanos {
    pub const ZERO: Nanos = Nanos(0);

    pub fn from_secs_f64(s: f64) -> Self {
        Nanos((s * 1e9).round() as i64)
    }

    pub fn as_secs_f64(self) -> f64 {
        self.0 as f64 * 1e-9
    }
}

impl core::ops::Add for Nanos {
    type Output = Nanos;
    fn add(self, rhs: Nanos) -> Nanos {
        Nanos(self.0 + rhs.0)
    }
}

impl core::ops::Sub for Nanos {
    type Output = Nanos;
    fn sub(self, rhs: Nanos) -> Nanos {
        Nanos(self.0 - rhs.0)
    }
}

/// A time on the node's monotonic clock, in seconds (since boot on a device; simulated
/// time in the simulator). f64: about 2 ns of resolution at 100 days of uptime, and a
/// JSON and TypeScript number exactly. Durations stay plain seconds.
///
/// Built two ways only: `new` from f64 seconds, and `from_f32` from an f32 time (the
/// World's clock, or a node clock not yet in f64). The field is private, so no other
/// widening exists and the same f32 is the same MonoS wherever it is stamped.
#[derive(Clone, Copy, Debug, Default, PartialEq, PartialOrd, Serialize, Deserialize)]
#[serde(transparent)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export, type = "number"))]
pub struct MonoS(f64);

impl MonoS {
    pub const fn new(secs: f64) -> Self {
        MonoS(secs)
    }

    /// An f32 time as the decimal it prints as: 12.3 is 12.3, not 12.300000190734863
    /// (the f32's binary value). So records keep the f32's text, and `.secs() as f32`
    /// reads back the same f32, bit for bit. The one way an f32 becomes a node time.
    pub fn from_f32(t: f32) -> Self {
        MonoS(t.to_string().parse().expect("an f32 prints as a decimal an f64 reads"))
    }

    pub const fn secs(self) -> f64 {
        self.0
    }
}

/// Seconds from `rhs` to `self`.
impl core::ops::Sub for MonoS {
    type Output = f64;
    fn sub(self, rhs: MonoS) -> f64 {
        self.0 - rhs.0
    }
}

/// The time `rhs` seconds later.
impl core::ops::Add<f64> for MonoS {
    type Output = MonoS;
    fn add(self, rhs: f64) -> MonoS {
        MonoS(self.0 + rhs)
    }
}

/// The time `rhs` seconds earlier.
impl core::ops::Sub<f64> for MonoS {
    type Output = MonoS;
    fn sub(self, rhs: f64) -> MonoS {
        MonoS(self.0 - rhs)
    }
}

/// Seconds, formatted as an f64 (`{:.1}` and the like apply).
impl core::fmt::Display for MonoS {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        core::fmt::Display::fmt(&self.0, f)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seconds_round_trip() {
        let t = Nanos::from_secs_f64(12.345_678_9);
        assert_eq!(t.0, 12_345_678_900);
        assert!((t.as_secs_f64() - 12.345_678_9).abs() < 1e-12);
    }

    #[test]
    fn a_node_time_keeps_milliseconds_after_100_days_and_is_a_plain_json_number() {
        let boot = MonoS::new(100.0 * 86_400.0);
        let later = boot + 0.001;
        assert!((later - boot - 0.001).abs() < 1e-6);
        assert!(((later - 0.001) - boot).abs() < 1e-6);
        assert!(later > boot);
        assert_eq!(format!("{:.3}", MonoS::new(1.5)), "1.500");
        assert_eq!(serde_json::to_string(&MonoS::new(12.5)).unwrap(), "12.5");
        assert_eq!(serde_json::from_str::<MonoS>("0.1").unwrap(), MonoS::new(0.1));
    }

    #[test]
    fn an_f32_time_is_the_decimal_it_prints_as_and_reads_back_to_the_same_f32() {
        // A day of 0.1 s steps, each `k as f32 * dt` as the simulated home steps them.
        let dt = 0.1f32;
        for k in 0..(24 * 3600 * 10) {
            let t = k as f32 * dt;
            let n = MonoS::from_f32(t);
            assert_eq!((n.secs() as f32).to_bits(), t.to_bits(), "{t} read back as {}", n.secs() as f32);
            assert_eq!(n.secs().to_string(), t.to_string(), "the record keeps the f32's text");
        }
        assert_eq!(serde_json::to_string(&MonoS::from_f32(12.3)).unwrap(), "12.3");
        assert_eq!(MonoS::from_f32(12.3), MonoS::new(12.3));
    }

    /// The one conversion is held mechanically: no crate widens an f32 time any other way.
    /// A line that widens an integer (a loop counter) says so: "an integer, not an f32 time".
    #[test]
    fn no_crate_widens_an_f32_time_but_through_from_f32() {
        let crates = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
        let mut found = Vec::new();
        let mut dirs = vec![crates];
        while let Some(d) = dirs.pop() {
            for e in std::fs::read_dir(&d).unwrap().flatten() {
                let p = e.path();
                if p.is_dir() {
                    dirs.push(p);
                } else if p.extension().is_some_and(|x| x == "rs") && !p.ends_with("vigil-core/src/time.rs") {
                    let text = std::fs::read_to_string(&p).unwrap();
                    for (i, line) in text.lines().enumerate() {
                        if line.contains("MonoS::new(") && line.contains(" as f64)") && !line.contains("an integer, not an f32 time") {
                            found.push(format!("{}:{}", p.display(), i + 1));
                        }
                    }
                }
            }
        }
        assert!(found.is_empty(), "an f32 time widened past MonoS::from_f32: {found:?}");
    }
}
