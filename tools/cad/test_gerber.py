"""Self-tests of tools/cad/gerber_outline.py (run: tools/cad/build_cad.sh --self-test)."""
from __future__ import annotations

import unittest

from gerber_outline import GerberError, board_edge, layer_extents

HEAD = "%FSLAX25Y25*%\n%MOMM*%\n%ADD10C,0.10000*%\nD10*\n"


def outline(body: str, other: str = "") -> str:
    return HEAD + "G04 Layer:  DRAWING FORMAT/TITLE_BLOCK*\nX0Y0D02*\nX99900000Y99900000D01*\n" + (
        "G04 Layer:  BOARD GEOMETRY/OUTLINE*\n" + body + other
    )


class Outline(unittest.TestCase):
    def test_only_the_named_layer_counts(self):
        # A 50 × 20 mm rectangle at (10, 5); the title block's far corner is ignored.
        g = outline("X1000000Y500000D02*\nX6000000Y500000D01*\nY2500000D01*\nX1000000D01*\nY500000D01*\n")
        e = layer_extents(g, "BOARD GEOMETRY/OUTLINE")
        self.assertEqual(e["x"], [10.0, 60.0])
        self.assertEqual(e["y"], [5.0, 25.0])

    def test_an_arc_counts_with_its_bulge(self):
        # A half circle of radius 10 about (20, 0) from (10, 0) to (30, 0), counter-clockwise: through (20, -10).
        g = outline("G75*\nX1000000Y0D02*\nG03X3000000Y0I1000000J0D01*\n")
        e = layer_extents(g, "BOARD GEOMETRY/OUTLINE")
        self.assertAlmostEqual(e["y"][0], -10.0, places=9)
        self.assertAlmostEqual(e["y"][1], 0.0, places=9)

    def test_inches_are_read_as_inches(self):
        g = HEAD.replace("%MOMM*%", "%MOIN*%") + "G04 Layer: BOARD GEOMETRY/OUTLINE*\nX0Y0D02*\nX100000Y0D01*\n"
        self.assertAlmostEqual(layer_extents(g, "BOARD GEOMETRY/OUTLINE")["x"][1], 25.4, places=9)

    def test_format_and_units_in_one_block_as_allegro_writes_them(self):
        g = "%FSLAX25Y25*MOMM*%\nG04 Layer: BOARD GEOMETRY/OUTLINE*\nX0Y0D02*\nX5850000Y0D01*\n"
        self.assertAlmostEqual(layer_extents(g, "BOARD GEOMETRY/OUTLINE")["x"][1], 58.5, places=9)

    def test_the_board_edge_is_the_largest_closed_loop_not_the_lettering(self):
        edge = "X1000000Y500000D02*\nX6000000Y500000D01*\nY2500000D01*\nX1000000D01*\nY500000D01*\n"
        # A title box bigger in x but open, and a small closed letter: neither is the edge.
        other = "X0Y0D02*\nX9000000Y0D01*\nY300000D01*\nX6100000Y100000D02*\nX6200000D01*\nY200000D01*\nX6100000Y100000D01*\n"
        e = board_edge(outline(edge, other), "BOARD GEOMETRY/OUTLINE")
        self.assertEqual((e["x"], e["y"]), ([10.0, 60.0], [5.0, 25.0]))
        self.assertTrue(e["closed"])

    def test_a_missing_layer_fails_loudly(self):
        with self.assertRaises(GerberError):
            layer_extents(outline("X0Y0D02*\nX100D01*\n"), "BOARD GEOMETRY/ROUTE")


if __name__ == "__main__":
    unittest.main()
