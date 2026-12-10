//! Timelines: contiguous runs of one activity, in seconds after local midnight.
//!
//! The behaviour model builds timelines at 1 s resolution with [`Builder`],
//! which only appends at a cursor, so a finished timeline has no gaps and no
//! overlaps by construction. The night episode is spliced in at its own
//! 0.1 s frame resolution with [`splice`].

use vigil_contract::StateSpan;
use vigil_core::state::PersonState;

/// Length of the simulated day, seconds.
pub const DAY_S: u32 = 86_400;

/// Seconds after midnight for a wall-clock time.
pub const fn hm(h: u32, m: u32) -> u32 {
    h * 3600 + m * 60
}

/// "HH:MM:SS" (with tenths if not whole) for seconds after midnight.
pub fn clock(t_s: f64) -> String {
    let ds = (t_s.max(0.0) * 10.0).round() as u64;
    let (s, tenths) = (ds / 10, ds % 10);
    let base = format!("{:02}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60);
    if tenths == 0 {
        base
    } else {
        format!("{base}.{tenths}")
    }
}

/// Rooms of the apartment, named by the layout's room ids.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Room {
    Bedroom,
    Bathroom,
    Living,
}

impl Room {
    /// The room id in `vigil_world::apartment::build()`'s layout.
    pub fn id(self) -> &'static str {
        match self {
            Room::Bedroom => "bedroom",
            Room::Bathroom => "bathroom",
            Room::Living => "living",
        }
    }

    pub fn from_id(id: &str) -> Option<Room> {
        [Room::Bedroom, Room::Bathroom, Room::Living]
            .into_iter()
            .find(|r| r.id() == id)
    }
}

/// What a person is doing: state, room and whether they are asleep.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Act {
    pub state: PersonState,
    pub room: Room,
    pub asleep: bool,
}

impl Act {
    pub const fn awake(state: PersonState, room: Room) -> Act {
        Act {
            state,
            room,
            asleep: false,
        }
    }

    pub const fn asleep(state: PersonState, room: Room) -> Act {
        Act {
            state,
            room,
            asleep: true,
        }
    }
}

/// One run of an activity over [start_s, end_s), seconds after midnight.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Span {
    pub start_s: f64,
    pub end_s: f64,
    pub act: Act,
}

impl Span {
    pub fn duration_s(&self) -> f64 {
        self.end_s - self.start_s
    }
}

/// Appends activities at a cursor (whole seconds), clipped to the day.
pub struct Builder {
    now: u32,
    spans: Vec<Span>,
}

impl Default for Builder {
    fn default() -> Self {
        Builder::new()
    }
}

impl Builder {
    /// A timeline starting at 00:00:00.
    pub fn new() -> Builder {
        Builder {
            now: 0,
            spans: Vec::new(),
        }
    }

    /// The cursor, seconds after midnight.
    pub fn now(&self) -> u32 {
        self.now
    }

    /// The activity at the cursor's left (the last one appended).
    pub fn last(&self) -> Option<Act> {
        self.spans.last().map(|s| s.act)
    }

    /// Hold `act` for `dur_s` seconds (clipped at midnight; nothing if zero).
    pub fn hold(&mut self, act: Act, dur_s: u32) {
        let end = (self.now + dur_s).min(DAY_S);
        if end > self.now {
            self.spans.push(Span {
                start_s: self.now as f64,
                end_s: end as f64,
                act,
            });
            self.now = end;
        }
    }

    /// Hold `act` until `until_s`; nothing if that time has already passed.
    pub fn hold_until(&mut self, act: Act, until_s: u32) {
        self.hold(act, until_s.saturating_sub(self.now));
    }

    /// The finished timeline with equal neighbours merged. Panics unless the
    /// cursor reached midnight: a day timeline must cover [0, 86400).
    pub fn finish(self) -> Vec<Span> {
        assert_eq!(self.now, DAY_S, "timeline must end at 24:00");
        compress(self.spans)
    }
}

/// Merge neighbouring spans with the same activity.
pub fn compress(spans: Vec<Span>) -> Vec<Span> {
    let mut out: Vec<Span> = Vec::with_capacity(spans.len());
    for s in spans {
        match out.last_mut() {
            Some(prev) if prev.act == s.act && prev.end_s == s.start_s => prev.end_s = s.end_s,
            _ => out.push(s),
        }
    }
    out
}

/// The span containing time `t_s` (spans must be contiguous and sorted).
pub fn at(spans: &[Span], t_s: f64) -> &Span {
    let i = spans.partition_point(|s| s.end_s <= t_s);
    &spans[i.min(spans.len() - 1)]
}

/// Replace the window covered by `inner` (contiguous, sorted) inside `outer`.
/// Spans of `outer` that straddle the window edges are cut at the edges.
pub fn splice(outer: &[Span], inner: &[Span]) -> Vec<Span> {
    let (w0, w1) = match (inner.first(), inner.last()) {
        (Some(a), Some(b)) => (a.start_s, b.end_s),
        _ => return outer.to_vec(),
    };
    let mut out = Vec::with_capacity(outer.len() + inner.len());
    for s in outer.iter().filter(|s| s.start_s < w0) {
        out.push(Span {
            end_s: s.end_s.min(w0),
            ..*s
        });
    }
    out.extend_from_slice(inner);
    for s in outer.iter().filter(|s| s.end_s > w1) {
        out.push(Span {
            start_s: s.start_s.max(w1),
            ..*s
        });
    }
    compress(out)
}

/// Why a list of [start, end) intervals does not tile [start_s, end_s) exactly.
pub fn coverage_error(
    intervals: impl IntoIterator<Item = (f64, f64)>,
    start_s: f64,
    end_s: f64,
) -> Option<String> {
    let mut cursor = start_s;
    let mut n = 0;
    for (i, (a, b)) in intervals.into_iter().enumerate() {
        n += 1;
        if a != cursor {
            return Some(format!(
                "span {i} starts at {a} s, expected {cursor} s (gap or overlap)"
            ));
        }
        if b <= a {
            return Some(format!("span {i} [{a}, {b}) is empty or reversed"));
        }
        cursor = b;
    }
    if n == 0 {
        return Some("no spans".into());
    }
    (cursor != end_s).then(|| format!("last span ends at {cursor} s, expected {end_s} s"))
}

/// Contract spans for the website.
pub fn to_contract(spans: &[Span]) -> Vec<StateSpan> {
    spans
        .iter()
        .map(|s| StateSpan {
            start_s: s.start_s as f32,
            end_s: s.end_s as f32,
            state: s.act.state,
            asleep: s.act.asleep,
            room: s.act.room.id().into(),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use PersonState as S;

    const BED: Act = Act::asleep(S::LyingInBed, Room::Bedroom);
    const EDGE: Act = Act::awake(S::SittingOnBedEdge, Room::Bedroom);

    #[test]
    fn builder_is_contiguous_and_skips_passed_anchors() {
        let mut b = Builder::new();
        b.hold(BED, 100);
        b.hold_until(EDGE, 50); // already passed: nothing
        b.hold(EDGE, 0); // empty: nothing
        b.hold(EDGE, 30);
        b.hold_until(BED, DAY_S);
        let s = b.finish();
        assert_eq!(s.len(), 3);
        assert!(coverage_error(s.iter().map(|s| (s.start_s, s.end_s)), 0.0, 86_400.0).is_none());
        assert_eq!(at(&s, 110.0).act, EDGE);
        assert_eq!(at(&s, 130.0).act, BED);
    }

    #[test]
    fn splice_cuts_and_merges_at_the_edges() {
        let mut b = Builder::new();
        b.hold_until(BED, DAY_S);
        let outer = b.finish();
        let inner = vec![
            Span {
                start_s: 100.0,
                end_s: 150.5,
                act: BED,
            },
            Span {
                start_s: 150.5,
                end_s: 200.0,
                act: EDGE,
            },
        ];
        let s = splice(&outer, &inner);
        assert_eq!(
            s.len(),
            3,
            "the first inner span merges with the outer bed span"
        );
        assert_eq!((s[0].start_s, s[0].end_s), (0.0, 150.5));
        assert_eq!((s[1].start_s, s[1].end_s, s[1].act), (150.5, 200.0, EDGE));
        assert_eq!((s[2].start_s, s[2].end_s), (200.0, 86_400.0));
    }

    #[test]
    fn coverage_error_finds_gaps_and_overlaps() {
        let ok = [(0.0, 10.0), (10.0, 20.0)];
        assert!(coverage_error(ok, 0.0, 20.0).is_none());
        assert!(coverage_error([(0.0, 10.0), (11.0, 20.0)], 0.0, 20.0).is_some());
        assert!(coverage_error([(0.0, 10.0), (9.0, 20.0)], 0.0, 20.0).is_some());
        assert!(coverage_error([(0.0, 10.0)], 0.0, 20.0).is_some());
    }

    #[test]
    fn clock_formats_tenths() {
        assert_eq!(clock(7937.0), "02:12:17");
        assert_eq!(clock(7937.3), "02:12:17.3");
        assert_eq!(clock(7941.96), "02:12:22", "tenths never print as 10");
    }
}
