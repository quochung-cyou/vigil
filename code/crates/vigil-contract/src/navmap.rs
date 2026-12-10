//! The robot's planning map, run-length encoded for the website.

use crate::P2;
use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// The occupancy grid the on-robot Navigator (vigil-robot) plans on: walls
/// and fixed furniture inflated by the robot's planning radius, so a free
/// cell is a free position for the robot centre.
///
/// `occupancy` format (run-length encoding):
/// - decimal run lengths separated by commas, alternating free and occupied,
///   starting with free (the first run is 0 when cell 0 is occupied);
/// - cells are row-major from the cell at `origin`: index = y·w + x, with x
///   east and y north;
/// - the runs sum to w·h.
///
/// Example: `"3,2,1"` is free, free, free, occupied, occupied, free.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct NavMap {
    /// South-west corner of cell (0, 0), metres.
    pub origin: P2,
    /// Cell size, metres.
    pub res: f32,
    pub w: u32,
    pub h: u32,
    pub occupancy: String,
}

impl NavMap {
    /// Encode `w·h` cells (row-major, `true` = occupied).
    pub fn encode(
        origin: P2,
        res: f32,
        w: u32,
        h: u32,
        occupied: impl IntoIterator<Item = bool>,
    ) -> Self {
        let mut runs: Vec<u32> = vec![0];
        let mut current = false;
        for cell in occupied {
            if cell != current {
                runs.push(0);
                current = cell;
            }
            *runs.last_mut().expect("runs starts non-empty") += 1;
        }
        let occupancy = runs
            .iter()
            .map(u32::to_string)
            .collect::<Vec<_>>()
            .join(",");
        NavMap {
            origin,
            res,
            w,
            h,
            occupancy,
        }
    }

    /// Decode to `w·h` cells (row-major, `true` = occupied).
    pub fn decode(&self) -> Result<Vec<bool>, String> {
        let n = self.w as usize * self.h as usize;
        let mut cells = Vec::with_capacity(n);
        for (i, run) in self.occupancy.split(',').enumerate() {
            let len: usize = run
                .trim()
                .parse()
                .map_err(|e| format!("run {i} {run:?}: {e}"))?;
            cells.extend(std::iter::repeat_n(i % 2 == 1, len));
        }
        if cells.len() != n {
            return Err(format!("runs cover {} cells, grid has {n}", cells.len()));
        }
        Ok(cells)
    }

    /// Cell (x, y) is occupied, from decoded cells.
    pub fn occupied_in(&self, cells: &[bool], x: u32, y: u32) -> bool {
        cells[(y * self.w + x) as usize]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn documented_example_decodes() {
        let m = NavMap {
            origin: [0.0, 0.0],
            res: 0.1,
            w: 3,
            h: 2,
            occupancy: "3,2,1".into(),
        };
        assert_eq!(
            m.decode().unwrap(),
            vec![false, false, false, true, true, false]
        );
        assert!(m.occupied_in(&m.decode().unwrap(), 0, 1));
    }

    #[test]
    fn encode_then_decode_round_trips() {
        let (w, h) = (7u32, 5u32);
        let cells: Vec<bool> = (0..w * h).map(|i| (i * 7 + i / 3) % 5 < 2).collect();
        let m = NavMap::encode([-0.3, -0.3], 0.04, w, h, cells.iter().copied());
        assert_eq!(m.decode().unwrap(), cells);
        // Starting occupied gives a leading zero-length free run.
        let m = NavMap::encode([0.0, 0.0], 1.0, 2, 1, [true, true]);
        assert_eq!(m.occupancy, "0,2");
        assert_eq!(m.decode().unwrap(), vec![true, true]);
    }

    #[test]
    fn wrong_cell_count_is_an_error() {
        let m = NavMap {
            origin: [0.0, 0.0],
            res: 0.1,
            w: 2,
            h: 2,
            occupancy: "1,2".into(),
        };
        assert!(m.decode().is_err());
    }
}
