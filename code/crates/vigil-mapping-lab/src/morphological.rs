//! EVALUATION ONLY, NOT SHIPPED. This is the held room step of RECON-IMPL's
//! structure patch (code/target-recon/patches/impl-02.patch, held by the
//! engineering review on 2026-11-15): on the furnished simulated apartments (night
//! and wing-1 to wing-7, each run's stored replay re-extracted in its own
//! plan frame) it found 4 of 24 true doors where today's step finds 23, and
//! merged the living room into another room on 8 of 8 sites; the results row
//! is docs/results/recon_eval.md, S1 rooms, sim apartments. The product's
//! room step stays vigil_mapping::structure's. It is kept here, outside the
//! product crates, so the recorded evaluation reproduces from committed code:
//! the 40-map check against ipa's compiled segmentation (morph_check.py), the
//! area-limit grid of Amendment 6, Voronoi runs 0 and 1 (voronoi.rs uses its
//! wavefront) and the fresh-sample rows.
//!
//! Room segmentation of a grid map: the morphological segmentation of
//! R. Bormann, F. Jordan, W. Li, J. Hampp and M. Hägele, "Room Segmentation:
//! Survey, Implementation, and Analysis", IEEE ICRA 2016, pp. 1019–1026,
//! doi:10.1109/ICRA.2016.7487234, §III-A. Reimplemented from the paper's text
//! (the authors' version in Fraunhofer's repository,
//! https://publica.fraunhofer.de/handle/publica/392376, file N-399711.pdf),
//! not from any code.
//!
//! §III-A, the whole procedure:
//!
//! > The algorithm works on a grid map M1 whose pixels are initially labeled
//! > accessible at mapped accessible areas and inaccessible at walls and outer
//! > areas. [...] The walls of M1 are grown iteratively by one pixel with the
//! > morphological erosion operator. Then a connected component analysis
//! > verifies whether previously connected accessible areas have become
//! > separated by the erosion [...]. If a separated region has a certain size
//! > between a lower and higher threshold, which represent the desired segment
//! > size dependent on the number of erosion steps, all its cells become
//! > labeled as an individual room r_i in a second map M2 [...], which is a
//! > copy of the original map M1, and are set inaccessible in map M1. This
//! > procedure repeats with the erosion until all accessible cells have been
//! > removed from map M1. Following, the labeled areas in M2 become extended
//! > into the accessible unlabeled space with wavefront propagation until all
//! > accessible cells have been labeled.
//!
//! The two thresholds are its only parameters (`MorphologicalConfig`).
//!
//! What the paper leaves open, decided here [D]:
//! 1. The erosion's structuring element is the 3 × 3 square: a cell stays
//!    accessible only if all eight of its neighbours are ("grown ... by one
//!    pixel" in every direction, the diagonals included; it is also the
//!    default element of OpenCV's `erode`, docs.opencv.org: "if
//!    element=Mat(), a 3 x 3 rectangular structuring element is used").
//!    Cells beyond the grid are inaccessible (the paper's "outer areas").
//! 2. Connected components are 8-connected. No document names 4 or 8 (the
//!    paper: "a connected component analysis"), so Amendment 8 of
//!    docs/results/recon_eval_preregistration.md (commit 0ae5536) broke the
//!    tie by agreement with ipa's compiled output on its 40 maps: 8-connected
//!    agrees on 26 maps within the check's tolerance, mean agreement 0.9422;
//!    4-connected on 25, 0.9396 (tools/recon/structure/morph_check.py
//!    compare outputs, sha256
//!    7ac6bc17c845f10bbf0081bd5efead7bd2afdd05ae51c5181d34774ccd3ebafc and
//!    d7f082b5dc552920d0799a887ab683f344148f47d39eb69d9f8573f447e9eb99). So
//!    Amendment 6's limits, chosen on the 8-connected step, stand. It is also the
//!    neighbourhood of the erosion's element and the product's convention for
//!    floor regions (vigil_mapping::structure::components(.., true)).
//!    `MorphologicalConfig::eight_connected`.
//! 3. After each erosion every connected component is tested, not only one
//!    that split off in that step. ipa_room_segmentation's own description
//!    states the test so (its readme and wiki.ros.org/ipa_room_segmentation,
//!    the paper's reference [32]: "After each step, the algorithm searches for
//!    separate regions that have an area in the defined range. If it finds
//!    one, this region is saved and drawn black such that it doesn't need to
//!    be looked at any further."), and a region that never splits (a map of
//!    one room) would otherwise never be labeled. The first test follows the
//!    first erosion (the paper's order).
//! 4. A region's size is its cell count times the cell area, taken on the
//!    eroded region (ipa's parameter file: "the room area after
//!    eroding/shrinking"); both limits are inclusive. The documents define
//!    the quantity as the region's area over its cells (the paper: "a
//!    certain size ... all its cells become labeled"; ipa's readme: "separate
//!    regions that have an area"), so Amendment 8 keeps it; the contour
//!    polygon's area (the yaml's "contours", `RegionArea::Contour`) is a
//!    reported reading only. `MorphologicalConfig::area`.
//! 5. The wavefront is breadth-first from every labeled cell at once, over
//!    the accessible cells of the original map, 8-connected (the erosion's
//!    element, so it grows a region back as the erosion shrank it). A cell
//!    two wavefronts reach in the same step goes to the one queued first:
//!    labeled cells are queued in raster order (row by row from cell 0) and
//!    neighbours visited row by row. Accessible cells no wavefront reaches
//!    (a region below the lower limit with no room around it) stay unlabeled.
//! 6. Rooms are numbered in the raster order of their first cell.

use vigil_mapping::structure::components;
use std::collections::VecDeque;

/// How a region's size is read, [D] 4: the documents' two readings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RegionArea {
    /// Its cell count × the cell area: the paper's region is a set of cells
    /// ("If a separated region has a certain size ... all its cells become
    /// labeled"), and ipa's readme tests "regions that have an area".
    Cells,
    /// Its outer contour's polygon area, through the centres of its boundary
    /// cells, holes inside included, as a contour's area is read (OpenCV's
    /// `contourArea` of an outer contour); by Pick's theorem on the cell
    /// lattice, filled cells − boundary cells / 2 − 1 (exact for regions
    /// without one-cell-wide parts). ipa's parameter file calls the regions
    /// "contours".
    Contour,
}

/// The morphological segmentation's settings: the two thresholds, m² of the
/// eroded region (the region's area at the erosion step that tests it; the
/// paper gives no values), and the readings of [D] 2 and [D] 4.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MorphologicalConfig {
    pub room_area_lower_m2: f64,
    pub room_area_upper_m2: f64,
    /// [D] 4.
    pub area: RegionArea,
    /// [D] 2: connected components 8-connected (else 4-connected).
    pub eight_connected: bool,
}

impl MorphologicalConfig {
    /// ipa_room_segmentation's documented defaults
    /// (github.com/ipa320/ipa_coverage_planning at commit
    /// 986c18384ed884dadd3bc857cd0c47c13b7d4716,
    /// ipa_room_segmentation/ros/launch/room_segmentation_action_server_params.yaml:
    /// "#morphological segmentation: 47.0 - 0.8 (means the room area after
    /// eroding/shrinking s.t. too small/big contours are not treated as
    /// rooms)", `room_area_factor_upper_limit_morphological: 47.0`,
    /// `room_area_factor_lower_limit_morphological: 0.8`; its
    /// cfg/RoomSegmentation.cfg declares the same), set for ipa's office and
    /// lab maps of 100–1000 m². The 40-map correctness check against ipa's
    /// compiled segmentation runs at these, exactly.
    pub const IPA_DEFAULTS: MorphologicalConfig =
        MorphologicalConfig { room_area_lower_m2: 0.8, room_area_upper_m2: 47.0, area: RegionArea::Cells, eight_connected: true };
}

impl Default for MorphologicalConfig {
    /// The held step's limits (impl-02), frozen for homes by Amendment 6 of
    /// docs/results/recon_eval_preregistration.md (commit dc5786b): at ipa's
    /// defaults a home whose whole floor erodes to under 47 m² is one room.
    /// Chosen once, on 300 CubiCasa5K train-split plans at 0.04 m, by the
    /// amendment's objective (the mean of ipa's pooled precision and recall
    /// over the plans) on its 21-point grid (upper 4, 6, 8, 12, 16, 24, 47 ×
    /// lower 0.2, 0.4, 0.8 m², eroded): upper 6 m², lower 0.2 m², objective
    /// 0.8713 (precision 0.8322, recall 0.9105); next 8 / 0.2 at 0.8707,
    /// ipa's 47 / 0.8 at 0.6996 (tools/recon/structure/room_limits_grid.py,
    /// output sha256 4b85af165704bfb4719171b2cfc7c52ee72ff76e172d34e81b9af6cc9af721ea).
    fn default() -> Self {
        MorphologicalConfig { room_area_lower_m2: 0.2, room_area_upper_m2: 6.0, ..MorphologicalConfig::IPA_DEFAULTS }
    }
}

/// One room as the erosion found it.
#[derive(Clone, Debug, PartialEq)]
pub struct FoundRoom {
    /// The erosion step that separated it (1: after the first erosion).
    pub step: usize,
    /// Its cells in M2 when it was labeled (the eroded region).
    pub seed_cells: usize,
    /// Its cells after the wavefront.
    pub cells: usize,
    /// Its first cell in raster order, (x, y).
    pub first: (usize, usize),
}

#[derive(Clone, Debug)]
pub struct Segmentation {
    /// Per cell (row-major, `y * w + x`): its room, or None (inaccessible, or
    /// accessible but reached by no wavefront).
    pub labels: Vec<Option<usize>>,
    /// The rooms by index.
    pub rooms: Vec<FoundRoom>,
    /// Erosion steps until M1 had no accessible cell left.
    pub steps: usize,
}

/// One erosion by the 3 × 3 square: a cell stays accessible when it and its
/// eight neighbours are; cells beyond the grid count as inaccessible. The
/// square is separable: a row pass (left, centre, right), then a column pass.
pub fn erode(m: &[bool], w: usize, h: usize) -> Vec<bool> {
    let mut row = vec![false; w * h];
    for y in 0..h {
        for x in 1..w.saturating_sub(1) {
            let i = y * w + x;
            row[i] = m[i - 1] && m[i] && m[i + 1];
        }
    }
    let mut out = vec![false; w * h];
    for y in 1..h.saturating_sub(1) {
        for x in 0..w {
            let i = y * w + x;
            out[i] = row[i - w] && row[i] && row[i + w];
        }
    }
    out
}

/// Breadth-first wavefront from every labeled cell at once over the `open`
/// cells, 8-connected; ties go to the cell queued first ([D] 5 above).
pub fn wavefront(seed: &[Option<usize>], open: &[bool], w: usize, h: usize) -> Vec<Option<usize>> {
    let mut label = seed.to_vec();
    let mut queue: VecDeque<usize> = (0..w * h).filter(|&i| label[i].is_some()).collect();
    while let Some(i) = queue.pop_front() {
        let (x, y) = (i % w, i / w);
        for ny in y.saturating_sub(1)..=(y + 1).min(h - 1) {
            for nx in x.saturating_sub(1)..=(x + 1).min(w - 1) {
                let j = ny * w + nx;
                if open[j] && label[j].is_none() {
                    label[j] = label[i];
                    queue.push_back(j);
                }
            }
        }
    }
    label
}

/// Each region's outer-contour area in cells (`RegionArea::Contour`):
/// filled cells (its own and those of the holes it encloses) − boundary cells
/// / 2 − 1, the boundary cells those with a side on the outside (Pick's
/// theorem on the polygon through their centres). The outside and the holes
/// are connected the other way round from the regions (a region 8-connected,
/// the background 4-connected, and back).
fn contour_cells(m: &[bool], regions: &[Vec<(usize, usize)>], w: usize, h: usize, eight: bool) -> Vec<f64> {
    let mut of = vec![usize::MAX; w * h];
    for (r, region) in regions.iter().enumerate() {
        for &(x, y) in region {
            of[y * w + x] = r;
        }
    }
    let background: Vec<bool> = m.iter().map(|&a| !a).collect();
    // The outside: background reached from the grid's border.
    let mut outside = vec![false; w * h];
    let mut holes = Vec::new();
    for comp in components(&background, w, h, !eight) {
        if comp.iter().any(|&(x, y)| x == 0 || y == 0 || x + 1 == w || y + 1 == h) {
            for &(x, y) in &comp {
                outside[y * w + x] = true;
            }
        } else {
            holes.push(comp);
        }
    }
    let mut filled: Vec<f64> = regions.iter().map(|r| r.len() as f64).collect();
    for hole in &holes {
        // The region round a hole: the one beside any of its cells.
        let beside = hole.iter().find_map(|&(x, y)| {
            [(x.wrapping_sub(1), y), (x + 1, y), (x, y.wrapping_sub(1)), (x, y + 1)]
                .into_iter()
                .filter(|&(a, b)| a < w && b < h)
                .map(|(a, b)| of[b * w + a])
                .find(|&r| r != usize::MAX)
        });
        if let Some(r) = beside {
            filled[r] += hole.len() as f64;
        }
    }
    regions
        .iter()
        .enumerate()
        .map(|(r, region)| {
            let boundary = region
                .iter()
                .filter(|&&(x, y)| {
                    x == 0 || y == 0 || x + 1 == w || y + 1 == h || [(x - 1, y), (x + 1, y), (x, y - 1), (x, y + 1)].iter().any(|&(a, b)| outside[b * w + a])
                })
                .count() as f64;
            (filled[r] - boundary / 2.0 - 1.0).max(0.0)
        })
        .collect()
}

/// The morphological segmentation of the `accessible` cells of a `w` × `h`
/// grid (row-major) whose cells are `cell_m2` square metres each.
pub fn segment(accessible: &[bool], w: usize, h: usize, cell_m2: f64, cfg: &MorphologicalConfig) -> Segmentation {
    assert_eq!(accessible.len(), w * h, "the accessible mask must have w × h cells");
    assert!(cell_m2 > 0.0, "the cell area must be positive");
    // M1: what is still accessible; M2: the labeled regions, by order found.
    let mut m1 = accessible.to_vec();
    let mut m2: Vec<Option<usize>> = vec![None; w * h];
    let mut found: Vec<(usize, usize)> = Vec::new(); // (step, cells)
    let mut steps = 0;
    while m1.contains(&true) {
        m1 = erode(&m1, w, h);
        steps += 1;
        let regions = components(&m1, w, h, cfg.eight_connected);
        let contour = (cfg.area == RegionArea::Contour).then(|| contour_cells(&m1, &regions, w, h, cfg.eight_connected));
        for (r, region) in regions.into_iter().enumerate() {
            let area = contour.as_ref().map_or(region.len() as f64, |c| c[r]) * cell_m2;
            if area >= cfg.room_area_lower_m2 && area <= cfg.room_area_upper_m2 {
                for &(x, y) in &region {
                    m2[y * w + x] = Some(found.len());
                    m1[y * w + x] = false;
                }
                found.push((steps, region.len()));
            }
        }
    }
    let grown = wavefront(&m2, accessible, w, h);
    // Number the rooms by their first cell in raster order.
    let mut remap: Vec<Option<usize>> = vec![None; found.len()];
    let mut rooms: Vec<FoundRoom> = Vec::new();
    let mut labels: Vec<Option<usize>> = vec![None; w * h];
    for (i, l) in grown.iter().enumerate() {
        let Some(k) = *l else { continue };
        let r = *remap[k].get_or_insert_with(|| {
            rooms.push(FoundRoom { step: found[k].0, seed_cells: found[k].1, cells: 0, first: (i % w, i / w) });
            rooms.len() - 1
        });
        rooms[r].cells += 1;
        labels[i] = Some(r);
    }
    Segmentation { labels, rooms, steps }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A grid at `res` m per cell: accessible where `open` holds at the cell centre.
    fn grid(w: usize, h: usize, res: f64, open: impl Fn(f64, f64) -> bool) -> Vec<bool> {
        (0..w * h).map(|i| open(((i % w) as f64 + 0.5) * res, ((i / w) as f64 + 0.5) * res)).collect()
    }

    fn label_at(s: &Segmentation, w: usize, res: f64, x: f64, y: f64) -> Option<usize> {
        s.labels[(y / res) as usize * w + (x / res) as usize]
    }

    #[test]
    fn erosion_is_the_three_by_three_square_and_the_grid_edge_is_a_wall() {
        // A 5 × 5 block erodes to its 3 × 3 core; a block against the grid edge loses that edge too.
        let (w, h) = (9, 9);
        let mut m = vec![false; w * h];
        for y in 2..7 {
            for x in 2..7 {
                m[y * w + x] = true;
            }
        }
        let e = erode(&m, w, h);
        let kept: Vec<(usize, usize)> = (0..w * h).filter(|&i| e[i]).map(|i| (i % w, i / w)).collect();
        let core: Vec<(usize, usize)> = (3..6).flat_map(|y| (3..6).map(move |x| (x, y))).collect();
        assert_eq!(kept, core);
        // A single missing diagonal neighbour removes a cell (the square, not the cross).
        let mut m = vec![true; w * h];
        m[3 * w + 3] = false;
        let e = erode(&m, w, h);
        assert!(!e[4 * w + 4] && !e[2 * w + 2] && e[5 * w + 5]);
        // Everything on the grid's border goes in one step.
        assert!((0..w).all(|x| !e[x] && !e[(h - 1) * w + x]) && (0..h).all(|y| !e[y * w] && !e[y * w + w - 1]));
    }

    /// Two 8.3 m × 6 m rooms side by side behind a 0.2 m wall with a 0.8 m
    /// door, at 0.1 m per cell: after the 3rd erosion the two are still one
    /// region of 83 m², above the upper limit; the 4th closes the door (8
    /// cells wide), and each room is found on its own (75 × 52 cells, 39 m²).
    fn two_rooms() -> (usize, usize, f64, Vec<bool>) {
        let (w, h, res) = (170, 64, 0.1);
        let open = grid(w, h, res, |x, y| {
            let inside = (0.1..16.9).contains(&x) && (0.1..6.1).contains(&y);
            let wall = (8.4..8.6).contains(&x) && !(2.6..3.4).contains(&y);
            inside && !wall
        });
        (w, h, res, open)
    }

    #[test]
    fn two_rooms_behind_a_door_are_two_rooms_that_meet_in_the_door() {
        let (w, h, res, open) = two_rooms();
        let s = segment(&open, w, h, res * res, &MorphologicalConfig::IPA_DEFAULTS);
        assert_eq!(s.rooms.len(), 2, "{:?}", s.rooms);
        let (a, b) = (label_at(&s, w, res, 4.0, 3.0), label_at(&s, w, res, 13.0, 3.0));
        assert_eq!((a, b), (Some(0), Some(1)));
        // Found when the door had closed: after the 4th erosion, each 75 × 52 cells.
        for r in &s.rooms {
            assert_eq!((r.step, r.seed_cells), (4, 75 * 52), "{r:?}");
        }
        // The wavefront labels every accessible cell, the door's included, and nothing else.
        for i in 0..w * h {
            assert_eq!(s.labels[i].is_some(), open[i], "cell {i}");
        }
        assert_eq!(s.rooms.iter().map(|r| r.cells).sum::<usize>(), open.iter().filter(|&&o| o).count());
        // The rooms meet in the door: its cells left of the wall's centre are the left room's.
        assert_eq!(label_at(&s, w, res, 8.45, 3.0), a);
        assert_eq!(label_at(&s, w, res, 8.55, 3.0), b);
    }

    #[test]
    fn rooms_together_below_the_upper_limit_are_one_room() {
        // Two 4.1 m × 3 m rooms with the same door: 22 m² together after the first erosion, in range.
        let (w, h, res) = (86, 33, 0.1);
        let open = grid(w, h, res, |x, y| {
            let inside = (0.1..8.5).contains(&x) && (0.1..3.1).contains(&y);
            inside && !((4.2..4.4).contains(&x) && !(1.2..2.0).contains(&y))
        });
        let s = segment(&open, w, h, res * res, &MorphologicalConfig::IPA_DEFAULTS);
        assert_eq!(s.rooms.len(), 1, "{:?}", s.rooms);
        assert_eq!(s.rooms[0].step, 1);
    }

    #[test]
    fn a_hall_above_the_upper_limit_is_found_when_eroded_below_it() {
        // A 10 m × 10 m hall (100 × 100 cells): (100 − 2k)² · 0.01 m² ≤ 47 first at k = 16.
        let (w, h, res) = (102, 102, 0.1);
        let open = grid(w, h, res, |x, y| (0.1..10.1).contains(&x) && (0.1..10.1).contains(&y));
        let s = segment(&open, w, h, res * res, &MorphologicalConfig::IPA_DEFAULTS);
        assert_eq!(s.rooms.len(), 1);
        assert_eq!((s.rooms[0].step, s.rooms[0].seed_cells), (16, 68 * 68));
        assert_eq!(s.rooms[0].cells, 100 * 100);
        // The erosion went on until M1 was empty: nothing was left after step 16.
        assert_eq!(s.steps, 16);
    }

    #[test]
    fn a_region_below_the_lower_limit_stays_unlabeled() {
        // A 4 m × 4 m room and, cut off from it, a 0.6 m × 0.6 m closet (0.16 m² once eroded).
        let (w, h, res) = (60, 42, 0.1);
        let open = grid(w, h, res, |x, y| {
            let room = (0.1..4.1).contains(&x) && (0.1..4.1).contains(&y);
            let closet = (5.0..5.6).contains(&x) && (0.1..0.7).contains(&y);
            room || closet
        });
        let s = segment(&open, w, h, res * res, &MorphologicalConfig::IPA_DEFAULTS);
        assert_eq!(s.rooms.len(), 1);
        assert_eq!(label_at(&s, w, res, 2.0, 2.0), Some(0));
        assert_eq!(label_at(&s, w, res, 5.3, 0.4), None);
        // ipa's documented defaults.
        let c = MorphologicalConfig::IPA_DEFAULTS;
        assert_eq!((c.room_area_lower_m2, c.room_area_upper_m2), (0.8, 47.0));
        // The held step's, frozen by Amendment 6 (dc5786b).
        let p = MorphologicalConfig::default();
        assert_eq!((p.room_area_lower_m2, p.room_area_upper_m2), (0.2, 6.0));
    }

    #[test]
    fn at_the_home_limits_a_small_flat_is_its_rooms() {
        // A 4.1 m × 3 m room and a 2.1 m × 3 m one behind a 0.8 m door (0.1 m
        // cells): one room at ipa's limits (in range after the first erosion),
        // two at the held step's (the pair is above 6 m² until the door closes).
        let (w, h, res) = (66, 33, 0.1);
        let open = grid(w, h, res, |x, y| {
            let inside = (0.1..6.5).contains(&x) && (0.1..3.1).contains(&y);
            inside && !((4.2..4.4).contains(&x) && !(1.2..2.0).contains(&y))
        });
        assert_eq!(segment(&open, w, h, res * res, &MorphologicalConfig::IPA_DEFAULTS).rooms.len(), 1);
        let s = segment(&open, w, h, res * res, &MorphologicalConfig::default());
        assert_eq!(s.rooms.len(), 2, "{:?}", s.rooms);
    }

    #[test]
    fn an_empty_map_has_no_rooms() {
        let s = segment(&[false; 12], 4, 3, 0.0025, &MorphologicalConfig::IPA_DEFAULTS);
        assert!(s.rooms.is_empty() && s.labels.iter().all(|l| l.is_none()) && s.steps == 0);
    }

    #[test]
    fn a_contour_area_is_the_polygon_through_the_boundary_centres_holes_included() {
        // A 5 × 4 block: its centres' polygon is 4 × 3 cells. With a 1 × 1
        // hole the contour's area stays 12; with a second block apart, each has its own.
        let (w, h) = (14, 7);
        let mut m = vec![false; w * h];
        for y in 1..5 {
            for x in 1..6 {
                m[y * w + x] = true;
            }
        }
        for y in 2..4 {
            for x in 9..12 {
                m[y * w + x] = true;
            }
        }
        let regions = components(&m, w, h, true);
        assert_eq!(contour_cells(&m, &regions, w, h, true), vec![12.0, 2.0]);
        m[2 * w + 3] = false;
        let regions = components(&m, w, h, true);
        assert_eq!(contour_cells(&m, &regions, w, h, true), vec![12.0, 2.0]);
        // The readings change only what they name: the two-room case is the
        // same rooms at 4-connectivity and at the contour area.
        let (w, h, res, open) = two_rooms();
        for cfg in [
            MorphologicalConfig { eight_connected: false, ..MorphologicalConfig::IPA_DEFAULTS },
            MorphologicalConfig { area: RegionArea::Contour, ..MorphologicalConfig::IPA_DEFAULTS },
        ] {
            assert_eq!(segment(&open, w, h, res * res, &cfg).rooms.len(), 2, "{cfg:?}");
        }
    }
}
