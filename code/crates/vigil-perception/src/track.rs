//! Frame-to-frame tracking of detected people: greedy nearest-centroid
//! association inside a gate, tracks confirmed after a few hits and dropped
//! after a few misses. Identities (resident or staff) are decided by the
//! perceiver from what each track did.

/// Largest centroid jump between consecutive frames at 5 Hz, input pixels [D]
/// (a walking person moves < 0.3 m per frame, ~25 px at room distance).
pub const GATE_PX: f32 = 48.0;
/// Largest floor-plan jump between consecutive frames when both positions are
/// known, m. Off by default: on the validation episodes a 0.6 m gate broke
/// tracks (17/20 falls, 27/40 bed exits found) and 0.9 m still cost a fall
/// against no gate (docs/results/perception_validation_round1.md).
pub const GATE_M: f32 = f32::INFINITY;
/// Hits before a track counts as a person (filters one-frame artefacts).
pub const CONFIRM_HITS: u32 = 2;
/// Misses before a track is dropped (2 s at 5 Hz).
pub const MAX_MISSES: u32 = 10;

#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "sim-checkpoint", derive(serde::Serialize, serde::Deserialize))]
pub struct Track {
    pub id: u32,
    pub centroid_px: [f32; 2],
    pub position: Option<[f32; 2]>,
    pub hits: u32,
    pub misses: u32,
    pub first_t: f32,
    pub last_t: f32,
    /// Where the track was first placed on the floor: its first detection
    /// with a floor position (`IdentityConfig`'s return rule).
    pub first_position: Option<[f32; 2]>,
}

impl Track {
    pub fn confirmed(&self) -> bool {
        self.hits >= CONFIRM_HITS
    }
}

#[derive(Clone, Debug)]
#[cfg_attr(feature = "sim-checkpoint", derive(serde::Serialize, serde::Deserialize))]
pub struct Tracker {
    pub tracks: Vec<Track>,
    next_id: u32,
    /// Association gates: image pixels, and floor metres (infinite = off).
    pub gate_px: f32,
    pub gate_m: f32,
}

impl Default for Tracker {
    fn default() -> Self {
        Tracker::new(GATE_PX, GATE_M)
    }
}

/// A track that was dropped this frame (last state of it).
pub type Lost = Track;

impl Tracker {
    pub fn new(gate_px: f32, gate_m: f32) -> Self {
        Tracker {
            tracks: Vec::new(),
            next_id: 0,
            gate_px,
            gate_m,
        }
    }

    /// Associate this frame's detections (centroid, position) with tracks.
    /// Returns the track id of each detection and the tracks dropped now.
    pub fn update(
        &mut self,
        t: f32,
        dets: &[([f32; 2], Option<[f32; 2]>)],
    ) -> (Vec<u32>, Vec<Lost>) {
        let mut pairs: Vec<(f32, usize, usize)> = Vec::new();
        for (ti, tr) in self.tracks.iter().enumerate() {
            for (di, (c, pos)) in dets.iter().enumerate() {
                let d = ((tr.centroid_px[0] - c[0]).powi(2) + (tr.centroid_px[1] - c[1]).powi(2))
                    .sqrt();
                let floor_ok = match (tr.position, pos) {
                    (Some(a), Some(b)) => {
                        ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2)).sqrt() <= self.gate_m
                    }
                    _ => true,
                };
                if d <= self.gate_px && floor_ok {
                    pairs.push((d, ti, di));
                }
            }
        }
        pairs.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut track_used = vec![false; self.tracks.len()];
        let mut det_track: Vec<Option<u32>> = vec![None; dets.len()];
        for (_, ti, di) in pairs {
            if track_used[ti] || det_track[di].is_some() {
                continue;
            }
            track_used[ti] = true;
            let tr = &mut self.tracks[ti];
            tr.centroid_px = dets[di].0;
            tr.position = dets[di].1.or(tr.position);
            tr.first_position = tr.first_position.or(dets[di].1);
            tr.hits += 1;
            tr.misses = 0;
            tr.last_t = t;
            det_track[di] = Some(tr.id);
        }
        for (ti, used) in track_used.iter().enumerate() {
            if !used {
                self.tracks[ti].misses += 1;
            }
        }
        let ids = det_track
            .iter()
            .enumerate()
            .map(|(di, id)| {
                id.unwrap_or_else(|| {
                    let id = self.next_id;
                    self.next_id += 1;
                    self.tracks.push(Track {
                        id,
                        centroid_px: dets[di].0,
                        position: dets[di].1,
                        hits: 1,
                        misses: 0,
                        first_t: t,
                        last_t: t,
                        first_position: dets[di].1,
                    });
                    id
                })
            })
            .collect();
        let (lost, kept): (Vec<Track>, Vec<Track>) =
            self.tracks.drain(..).partition(|tr| tr.misses > MAX_MISSES);
        self.tracks = kept;
        (ids, lost)
    }

    pub fn get(&self, id: u32) -> Option<&Track> {
        self.tracks.iter().find(|t| t.id == id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn follows_a_moving_person_and_drops_after_misses() {
        let mut tr = Tracker::default();
        let (a, _) = tr.update(0.0, &[([100.0, 100.0], None)]);
        let (b, _) = tr.update(0.2, &[([120.0, 104.0], None)]);
        assert_eq!(a, b);
        assert!(tr.get(a[0]).unwrap().confirmed());
        let mut lost = Vec::new();
        for i in 0..=MAX_MISSES {
            lost = tr.update(0.4 + i as f32 * 0.2, &[]).1;
        }
        assert_eq!(lost.len(), 1);
        assert_eq!(lost[0].id, a[0]);
        assert!(tr.tracks.is_empty());
    }

    /// A track keeps where it was first placed on the floor while it moves:
    /// its first detection's position, or, if that had none, its first
    /// detection with one.
    #[test]
    fn a_track_remembers_where_it_was_first_placed() {
        let mut tr = Tracker::default();
        let (a, _) = tr.update(0.0, &[([100.0, 100.0], Some([1.0, 1.0]))]);
        tr.update(0.2, &[([110.0, 102.0], Some([1.3, 1.0]))]);
        let t = tr.get(a[0]).unwrap();
        assert_eq!((t.first_position, t.position), (Some([1.0, 1.0]), Some([1.3, 1.0])));
        let (b, _) = tr.update(0.4, &[([110.0, 102.0], Some([1.3, 1.0])), ([250.0, 60.0], None)]);
        assert_eq!(tr.get(b[1]).unwrap().first_position, None);
        tr.update(0.6, &[([112.0, 103.0], Some([1.4, 1.0])), ([252.0, 61.0], Some([4.0, 2.0]))]);
        tr.update(0.8, &[([114.0, 104.0], Some([1.5, 1.0])), ([254.0, 62.0], Some([4.2, 2.0]))]);
        assert_eq!(tr.get(b[1]).unwrap().first_position, Some([4.0, 2.0]), "its first placed detection");
        assert_eq!(tr.get(a[0]).unwrap().first_position, Some([1.0, 1.0]));
    }

    #[test]
    fn two_people_keep_their_ids() {
        let mut tr = Tracker::default();
        let (a, _) = tr.update(0.0, &[([50.0, 50.0], None), ([200.0, 80.0], None)]);
        let (b, _) = tr.update(0.2, &[([205.0, 82.0], None), ([55.0, 52.0], None)]);
        assert_eq!(a[0], b[1]);
        assert_eq!(a[1], b[0]);
    }

    #[test]
    fn a_detection_near_in_the_image_but_far_on_the_floor_is_someone_else() {
        let mut tr = Tracker::new(GATE_PX, 0.6);
        let (a, _) = tr.update(0.0, &[([100.0, 100.0], Some([1.0, 1.0]))]);
        let (b, _) = tr.update(0.2, &[([110.0, 104.0], Some([2.5, 1.0]))]);
        assert_ne!(a, b);
    }

    #[test]
    fn a_jump_beyond_the_gate_is_a_new_track() {
        let mut tr = Tracker::default();
        let (a, _) = tr.update(0.0, &[([10.0, 10.0], None)]);
        let (b, _) = tr.update(0.2, &[([300.0, 150.0], None)]);
        assert_ne!(a, b);
    }
}
