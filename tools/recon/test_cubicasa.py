"""Self-tests of cubicasa.py on a hand-made plan (run: python -I -m unittest discover -s tools/recon -p 'test_*.py')."""

from __future__ import annotations

import unittest

import numpy as np

try:
    import PIL  # noqa: F401

    import cubicasa
except ImportError:
    cubicasa = None

# Two 4 m x 3 m rooms side by side (100 units per metre), a 0.15 m wall between
# them with a 0.9 m door, an outer wall round both, and an outdoor balcony.
PLAN = b"""<?xml version="1.0"?>
<svg xmlns="http://www.w3.org/2000/svg" width="1000" height="500">
 <g class="Model"><g class="Floor"><g id="Floor-1" transform="matrix(1,0,0,1,10,10)" class="Floorplan Floor-1">
  <g class="Space Bedroom"><polygon points="0,0 400,0 400,300 0,300"/>
   <g class="SpaceDimensionsLabel"><g class="TextLabel DimensionMeasureLabel"><text>13'1" x 9'10"</text><text>4.00 m x 3.00 m</text></g></g></g>
  <g class="Space Bath"><polygon points="415,0 815,0 815,300 415,300"/>
   <g class="TextLabel DimensionMeasureLabel"><text>13'1" x 9'10"</text></g></g>
  <g class="Space Outdoor"><polygon points="0,320 815,320 815,420 0,420"/>
   <g class="TextLabel DimensionMeasureLabel"><text>8.15 m x 1.00 m</text></g></g>
  <g class="Wall"><polygon points="400,0 415,0 415,300 400,300"/>
   <g class="Door Swing Beside"><polygon points="400,100 415,100 415,190 400,190"/></g></g>
  <g class="Wall External"><polygon points="-15,-15 830,-15 830,0 -15,0"/></g>
  <g class="Wall External"><polygon points="-15,300 830,300 830,315 -15,315"/></g>
  <g class="Wall External"><polygon points="-15,-15 0,-15 0,315 -15,315"/></g>
  <g class="Wall External"><polygon points="815,-15 830,-15 830,315 815,315"/></g>
 </g></g></g>
</svg>"""


@unittest.skipIf(cubicasa is None, "pillow not installed")
class Plan(unittest.TestCase):
    def test_reads_spaces_walls_doors_and_scale(self):
        plan = cubicasa.read_plan(PLAN)
        self.assertEqual(sorted(s["type"] for s in plan["spaces"]), ["Bath", "Bedroom", "Outdoor"])
        self.assertEqual((len(plan["walls"]), len(plan["doors"])), (5, 1))
        # The floor group's transform moves every polygon by (10, 10).
        bed = next(s for s in plan["spaces"] if s["type"] == "Bedroom")
        np.testing.assert_allclose(bed["poly"].min(0), [10, 10])
        # Metric label 4.00 x 3.00 on 400 x 300 units; the bath's feet-and-inches 13'1" = 3.9878 m.
        self.assertAlmostEqual(cubicasa.scale_m_per_unit(plan["spaces"]), 0.01, delta=0.0002)

    def test_room_area_is_the_polygon_area_in_square_metres(self):
        plan = cubicasa.read_plan(PLAN)
        bed = next(s for s in plan["spaces"] if s["type"] == "Bedroom")
        self.assertAlmostEqual(cubicasa.polygon_area(bed["poly"]) * 0.01**2, 12.0, places=6)
        L = np.array([[0, 0], [4, 0], [4, 2], [2, 2], [2, 4], [0, 4]], float)
        self.assertAlmostEqual(cubicasa.polygon_area(L), 12.0)

    def test_rasterises_rooms_apart_with_the_door_open(self):
        plan = cubicasa.read_plan(PLAN)
        occ, gt = cubicasa.rasterise(plan, 0.01)
        m = cubicasa.MARGIN_PX
        # 0.05 m per pixel at 0.01 m per unit: 0.2 px per unit, from the plan's lowest corner
        # (the outer wall at -15, moved by the floor's +10) plus the margin; (row, column).
        px = lambda x, y: (int((y + 5) * 0.2) + m, int((x + 5) * 0.2) + m)
        from scipy import ndimage

        lab, n = ndimage.label(gt > 250, structure=np.ones((3, 3), bool))
        self.assertEqual(n, 2, "two rooms; the outdoor balcony is not a room")
        self.assertEqual(occ[px(200 + 10, 150 + 10)], 255)  # bedroom floor
        self.assertEqual(occ[px(407 + 10, 145 + 10)], 255)  # the door is an opening
        self.assertEqual(occ[px(407 + 10, 40 + 10)], 0)  # the wall beside it
        self.assertEqual(occ[px(400 + 10, 370 + 10)], 128)  # the balcony: unknown


@unittest.skipIf(cubicasa is None, "pillow not installed")
class Draw(unittest.TestCase):
    IDS = [f"/high_quality/{i}/" for i in range(400)]

    def test_without_exclusion_it_is_the_plain_seeded_sample(self):
        import random

        self.assertEqual(cubicasa.draw(self.IDS, 20261115, 100), sorted(random.Random(20261115).sample(sorted(self.IDS), 100)))

    def test_a_fresh_sample_is_disjoint_from_the_excluded_one(self):
        first = cubicasa.draw(self.IDS, 20261115, 100)
        fresh = cubicasa.draw(self.IDS, 20261117, 100, exclude=first)
        self.assertEqual(len(fresh), 100)
        self.assertFalse(set(fresh) & set(first))

    def test_excluding_an_id_outside_the_split_is_an_error(self):
        with self.assertRaises(SystemExit):
            cubicasa.draw(self.IDS, 1, 10, exclude=["/colorful/1/"])


if __name__ == "__main__":
    unittest.main()
