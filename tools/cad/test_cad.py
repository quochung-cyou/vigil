"""Self-tests of the CAD pipeline (run: tools/cad/build_cad.sh --self-test)."""
from __future__ import annotations

import json
import math
import os
import tempfile
import unittest

from build123d import Box, Cylinder, Pos

from vigil_cad.mesh import Mesh, read_glb_json, write_glb
from vigil_cad.palette import PALETTE
from vigil_cad.parts import bbox_mm, part_pieces
from vigil_cad.printing import bed_from_export, check, overhang, profiles, segments_needed

PROFILES = profiles((370.0, 370.0, 340.0))  # the QIDI Max4 less its 10 mm edge margins, as the export gives it

ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
EXPORT = os.path.join(ROOT, "web/public/hardware/assembly.json")


def load_parts():
    with open(EXPORT) as fh:
        return [(d["id"], p) for d in json.load(fh)["devices"] for p in d["parts"]]


def feat(kind, fid, pos_mm, size_mm):
    return {"kind": kind, "id": fid, "posM": [v / 1000 for v in pos_mm], "sizeM": [v / 1000 for v in size_mm],
            "shape": None, "depthM": None, "tag": "Design", "source": "test"}


def board(features):
    return {"id": "pi5", "model": "Board", "shape": "Box", "sizeM": [0.085, 0.056, 0.017], "features": features, "dims": []}


class Builders(unittest.TestCase):
    def test_every_exported_part_builds_inside_its_envelope(self):
        for dev, p in load_parts():
            with self.subTest(part=f"{dev}/{p['id']}"):
                pieces = part_pieces(p)
                self.assertTrue(pieces)
                for key, _ in pieces:
                    self.assertIn(key, PALETTE)
                lo, hi = bbox_mm(pieces)
                env = [v * 1000 for v in p["sizeM"]]
                # Bodies stay in the envelope; features (connectors, lenses) may stand proud by a few mm.
                for i in range(3):
                    self.assertLessEqual(hi[i] - lo[i], env[i] + 12.0, f"axis {i}")

    def test_every_printed_part_fits_the_bed_it_is_exported_for(self):
        # vigil-hw splits a ring the bed cannot take (print.rs); every printed body the export
        # ships, in its printed orientation, then fits the bed the export names.
        from vigil_cad.parts import body_pieces

        with open(EXPORT) as fh:
            export = json.load(fh)
        bed = bed_from_export(export)
        for d in export["devices"]:
            for p in d["parts"]:
                sup = p["supply"]
                if not (sup["type"] == "made" and sup["process"]["type"] == "print"):
                    continue
                with self.subTest(part=f"{d['id']}/{p['id']}"):
                    lo, hi = bbox_mm(body_pieces(p))
                    w = sorted([hi[0] - lo[0], hi[1] - lo[1]])
                    self.assertLessEqual(w[1], bed[0] + 0.5, f"{w[1]:.1f} mm wide on a {bed[0]:.0f} mm bed")

    def test_a_round_board_is_a_disc(self):
        disc = board([]) | {"shape": "CylinderZ", "sizeM": [0.034, 0.034, 0.0016]}
        pcb = part_pieces(disc)[0][1]
        self.assertAlmostEqual(pcb.volume, math.pi * 17.0**2 * 1.6, delta=0.5)

    def test_board_holes_go_through_the_pcb(self):
        p = board([feat("Hole", "M2.5", [-39, 24.5, -7.7], [2.7, 2.7, 1.6])])
        pcb = part_pieces(p)[0][1]
        plain = part_pieces(board([]))[0][1]
        removed = plain.volume - pcb.volume
        self.assertAlmostEqual(removed, math.pi * 1.35**2 * 1.6, delta=0.05)

    def test_a_feature_turns_about_its_own_centre(self):
        from vigil_cad.parts import cut_features

        cube = {"id": "c", "features": []}

        def cut(rpy):
            f = feat("Cutout", "chamfer", [15, 15, 0], [20, 20, 30])  # off the corner, so a turn changes the cut
            f["rpyRad"] = rpy
            return cut_features(Box(40, 40, 20), cube | {"features": [f]}).volume

        plain = cut(None)
        self.assertAlmostEqual(plain, 40 * 40 * 20 - 15 * 15 * 20, delta=1.0)  # the tool's 15 × 15 overlap
        self.assertAlmostEqual(cut([0.0, 0.0, math.pi / 2]), plain, delta=1.0)  # a square tool a quarter turn on
        self.assertNotAlmostEqual(cut([0.0, 0.0, math.pi / 4]), plain, delta=1.0)  # a 45° chamfer cut is not
        self.assertAlmostEqual(cut([0.0, 0.0, 0.0]), plain, delta=1e-6)  # zero rpy = unrotated

    def test_a_segment_is_its_sweep_of_the_band_about_x(self):
        dims = [{"quantity": "wall", "valueMm": 4.0, "tag": "Design", "source": "test"}]
        band = {"id": "shell", "model": "Shell", "shape": "Band", "sizeM": [0.46, 0.46, 0.2], "features": [], "dims": dims}
        whole = part_pieces(band)[0][1]
        seg = part_pieces(band | {"sweepDeg": 60.0})[0][1]
        self.assertAlmostEqual(seg.volume, whole.volume / 6, delta=whole.volume * 1e-3)
        lo, hi = bbox_mm([("shell", seg)])
        self.assertGreater(lo[0], 0.0)  # centred on +x: no material behind the axis
        self.assertAlmostEqual(hi[1], -lo[1], delta=0.5)  # symmetric about the x axis

    def lapped(self, model="Shell", size=(0.46, 0.46, 0.19), sweep=90.0, overlap=4.5):
        dims = [{"quantity": "wall", "valueMm": 4.0, "tag": "Design", "source": "test"}]
        lap = {"overlapDeg": overlap, "depthFraction": 0.5, "side": "Inner", "wallM": 0.004, "tag": "Design", "source": "test"}
        return {"id": "shell_1", "model": model, "shape": "Band" if model == "Shell" else "CylinderZ", "sizeM": list(size),
                "features": [], "dims": dims, "sweepDeg": sweep, "joints": [lap | {"end": "Start"}, lap | {"end": "End"}]}

    def test_a_lap_tongue_and_its_rebate_are_complementary(self):
        from build123d import Rot

        for model, size in (("Shell", (0.46, 0.46, 0.19)),):
            with self.subTest(model=model):
                a = part_pieces(self.lapped(model, size))[0][1]
                plain = part_pieces(self.lapped(model, size) | {"joints": []})[0][1]
                # The tongue added at End equals the rebate removed at Start: the volume is the plain segment's.
                self.assertAlmostEqual(a.volume, plain.volume, delta=plain.volume * 2e-3)
                tongue = a - plain
                self.assertGreater(tongue.volume, plain.volume * 0.005)
                # The next segment (turned 90°) fills the rebate with no overlap and no gap.
                b = Rot(0, 0, 90) * a
                self.assertLess((a & b).volume, plain.volume * 1e-3)
                whole = part_pieces(self.lapped(model, size) | {"sweepDeg": None, "joints": []})[0][1]
                self.assertAlmostEqual((a + b).volume, whole.volume / 2, delta=whole.volume * 2e-3)

    def test_a_lapped_segment_fits_the_max4_bed(self):
        seg = part_pieces(self.lapped())[0][1]
        lo, hi = bbox_mm([("shell", seg)])
        size = sorted([hi[0] - lo[0], hi[1] - lo[1]])
        self.assertLessEqual(size[1], PROFILES["ASA"].bed_mm[0])
        self.assertLessEqual(hi[2] - lo[2], PROFILES["ASA"].bed_mm[2])

    def test_a_boss_stands_with_its_insert_hole(self):
        boss = feat("Boss", "lap_boss_1", [100, 0, 0], [9.1, 9.1, 5.5])
        hole = feat("Hole", "lap_insert_1", [100, 0, 1.0], [4.01, 4.01, 6.5]) | {"depthM": 0.0065}
        part = self.lapped() | {"features": [boss, hole]}
        seg = part_pieces(part)[0][1]
        plain = part_pieces(self.lapped())[0][1]
        added = seg.volume - plain.volume
        # The blind insert hole (z −2.25 … 4.25) runs 5.0 mm into the 5.5 mm boss (z −2.75 … 2.75).
        self.assertAlmostEqual(added, math.pi * 4.55**2 * 5.5 - math.pi * 2.005**2 * 5.0, delta=2.0)

    def test_missing_wall_on_a_printed_part_fails_loudly(self):
        shell = {"id": "shell", "model": "Shell", "shape": "Band", "sizeM": [0.46, 0.46, 0.3], "features": [], "dims": []}
        with self.assertRaises(ValueError):
            part_pieces(shell)


def formed(kind, fid, pos_mm, size_mm, form):
    return feat(kind, fid, pos_mm, size_mm) | {"form": form}


class Forms(unittest.TestCase):
    """Chips and connectors drawn in their export form (FeatureForm) inside their envelopes."""

    def pieces(self, f):
        from vigil_cad.parts import feature_pieces

        return feature_pieces(f, board([f]))

    def test_a_lidded_flip_chip_is_substrate_die_and_lid_up_to_its_height(self):
        p = self.pieces(formed("Chip", "soc", [0, 0, -5.0], [17.27, 17.19, 2.4], "LiddedFlipChip"))
        self.assertEqual([k for k, _ in p], ["substrate", "die", "lid"])
        box = {k: bbox_mm([(k, s)]) for k, s in p}
        self.assertAlmostEqual(box["substrate"][0][2], -6.2, delta=1e-6)  # the feature's bottom face
        self.assertAlmostEqual(box["lid"][1][2], -3.8, delta=1e-6)  # its top: the lid is the full height
        die_lo, die_hi = box["die"]
        lid_lo, lid_hi = box["lid"]
        for i in range(2):  # the die sits under the lid
            self.assertGreater(die_lo[i], lid_lo[i])
            self.assertLess(die_hi[i], lid_hi[i])

    def test_a_jack_opens_on_the_board_edge_its_mate_points_out_of(self):
        # Pi 5 drawing positions: the USB-C on the lower edge (−y), a USB stack over the right edge (+x),
        # their mating axes as the export sets them.
        usbc = self.pieces(formed("Connector", "usbc", [11.2 - 42.5, 3.65 - 28, 0], [9.0, 7.3, 3.2], "UsbC") | {"mate": [0.0, -1.0, 0.0]})
        stack = self.pieces(formed("Connector", "usb1", [85 - 8.75 + 3 - 42.5, 47 - 28, 0], [17.5, 13.2, 15.6], "UsbStack") | {"mate": [1.0, 0.0, 0.0]})
        openings = [bbox_mm([(k, s)]) for k, s in usbc if k == "header"]
        self.assertEqual(len(openings), 1)
        self.assertAlmostEqual(openings[0][0][1], -28.0, delta=0.4)  # at the board's lower edge
        ports = [bbox_mm([(k, s)]) for k, s in stack if k == "header"]
        self.assertEqual(len(ports), 2)
        for lo, hi in ports:
            self.assertAlmostEqual(hi[0], 45.5 + 0.05, delta=1e-6)  # in the overhanging face, just proud

    def test_a_pin_header_has_its_pins_at_the_pitch(self):
        p = self.pieces(formed("Header", "gpio", [-10, 24.5, 0], [50.8, 5.08, 8.5], "PinHeader"))
        self.assertEqual(sum(1 for k, _ in p if k == "gold"), 40)

    def test_a_turned_jack_fails_loudly(self):
        f = formed("Connector", "usbc", [0, -24, 0], [9.0, 7.3, 3.2], "UsbC") | {"mate": [0.0, -1.0, 0.0], "rpyRad": [0.0, 0.0, 0.3]}
        with self.assertRaisesRegex(ValueError, "turned jack"):
            self.pieces(f)

    def test_a_jack_without_a_board_edge_mate_fails_loudly(self):
        # No second rule in the CAD: a jack the export gives no mating axis, or one off the board's
        # x and y, is refused, naming the part and the feature.
        jack = formed("Connector", "usbc", [11.2 - 42.5, 3.65 - 28, 0], [9.0, 7.3, 3.2], "UsbC")
        with self.assertRaisesRegex(ValueError, r"pi5\.usbc: a jack without a mating axis"):
            self.pieces(jack)
        for m in ([0.0, 0.0, 1.0], [0.6, -0.8, 0.0]):
            with self.subTest(mate=m), self.assertRaisesRegex(ValueError, r"pi5\.usbc: mating axis .* not along the board's x or y"):
                self.pieces(jack | {"mate": m})

    def test_a_chip_on_an_edge_standing_board_turns_with_its_feature(self):
        # The receiver's radio stands on the board's front: thickness along the part's x.
        f = formed("Chip", "cc1312r", [3.0, 0, 0], [7.0, 7.0, 1.0], "Qfn") | {"rpyRad": [0.0, math.pi / 2, 0.0]}
        lo, hi = bbox_mm(self.pieces(f))
        self.assertAlmostEqual(hi[0] - lo[0], 1.0 + 0.06, delta=0.05)  # the package and its pin-1 dot
        self.assertAlmostEqual(hi[2] - lo[2], 7.0 + 2 * 7.0 * 0.06 * 0.3, delta=0.05)


class Glb(unittest.TestCase):
    def test_nodes_are_parts_in_metres(self):
        m = Mesh()
        m.add(Box(100, 20, 10), 0.1, 0.3)
        with tempfile.TemporaryDirectory() as tmp:
            path = os.path.join(tmp, "t.glb")
            chip = Mesh()
            chip.add(Box(10, 10, 1), 0.1, 0.3)
            info = write_glb(path, "dev", [("part_a", {"aluminium": m}, [("soc", {"chip": chip})])])
            js = read_glb_json(path)
        names = [n["name"] for n in js["nodes"]]
        self.assertEqual(names, ["part_a.soc", "part_a", "dev"])
        self.assertEqual(js["nodes"][1]["children"], [0])
        body = js["meshes"][js["nodes"][1]["mesh"]]
        acc = js["accessors"][body["primitives"][0]["attributes"]["POSITION"]]
        self.assertAlmostEqual(acc["max"][0], 0.05, places=6)
        self.assertAlmostEqual(acc["max"][2], 0.005, places=6)
        self.assertEqual(info["triangles"], 24)
        self.assertEqual(sorted(x["name"] for x in js["materials"]), ["aluminium", "chip"])

    def test_normals_point_out(self):
        m = Mesh()
        m.add(Box(10, 10, 10), 0.1, 0.3)
        for t in range(m.triangles):
            i = m.idx[3 * t]
            p = [m.pos[3 * i + k] for k in range(3)]
            n = [m.nrm[3 * i + k] for k in range(3)]
            self.assertGreater(sum(p[k] * n[k] for k in range(3)), 0)


class StepFiles(unittest.TestCase):
    def test_a_part_s_step_does_not_depend_on_what_was_exported_before(self):
        from build123d import Compound

        from vigil_cad.stepfile import write_step

        def write(path):
            a = Box(10, 10, 10)
            a.label = "x"
            b = Cylinder(3, 20)
            b.label = "y"
            write_step(Compound(children=[a, b], label="p"), path)
            with open(path, "rb") as fh:
                return fh.read()

        with tempfile.TemporaryDirectory() as tmp:
            first = write(os.path.join(tmp, "a.step"))
            write(os.path.join(tmp, "other.step"))  # moves OpenCASCADE's process-wide counter on
            again = write(os.path.join(tmp, "b.step"))
        self.assertEqual(first, again)
        self.assertIn(b"NEXT_ASSEMBLY_USAGE_OCCURRENCE('1'", first)

    def test_a_step_without_parameter_curves_reads_back_whole(self):
        from build123d import Compound, import_step

        from vigil_cad.stepfile import write_step

        a = Box(10, 10, 10)
        a.label = "x"
        b = Pos(20, 0, 0) * Cylinder(3, 20)
        b.label = "y"
        with tempfile.TemporaryDirectory() as tmp:
            path = os.path.join(tmp, "p.step")
            write_step(Compound(children=[a, b], label="p"), path)
            with open(path, "rb") as fh:
                text = fh.read()
            back = import_step(path)
        self.assertNotIn(b"PCURVE", text)
        self.assertAlmostEqual(back.volume, 1000 + math.pi * 9 * 20, delta=0.01)


class Printing(unittest.TestCase):
    def tris(self, shape):
        m = Mesh()
        m.add(shape, 0.05, 0.1)
        return list(m.triangles_mm())

    def test_a_cube_prints_without_supports(self):
        res = check({"model": "Enclosure"}, self.tris(Box(40, 40, 40)), 2.0, PROFILES["ASA"])
        self.assertTrue(res["ok"])
        self.assertFalse(res["supports"])
        self.assertEqual(res["overhangMm2"], 0.0)

    def test_a_ceiling_overhang_is_found(self):
        tee = Box(60, 60, 5) + Pos(0, 0, -17.5) * Box(10, 10, 30)
        over, _ = overhang(self.tris(tee), 45.0)
        self.assertAlmostEqual(over, 60 * 60 - 10 * 10, delta=5.0)

    def test_a_big_ring_needs_segments(self):
        ring = Cylinder(230, 50) - Cylinder(226, 51)
        res = check({"model": "Shell"}, self.tris(ring), 4.0, PROFILES["ASA"])
        self.assertFalse(res["fitsBed"])
        # chord ≤ 370 mm on r = 230 mm: arcs of ≤ 107°, so 4 segments.
        self.assertEqual(res["segments"], 4)
        self.assertEqual(segments_needed("Shell", (460, 460, 50), (250, 250, 250)), 6)

    def test_the_bed_comes_from_the_export_or_nothing(self):
        bed = bed_from_export({"printBedM": [0.39, 0.39, 0.34], "printBedMarginM": 0.01})
        self.assertEqual(tuple(round(v, 6) for v in bed), (370.0, 370.0, 340.0))
        with self.assertRaises(ValueError):
            bed_from_export({"devices": []})
        with open(EXPORT) as fh:
            self.assertEqual(len(bed_from_export(json.load(fh))), 3)

    def test_a_thin_wall_fails(self):
        res = check({"model": "Enclosure"}, self.tris(Box(40, 40, 40)), 0.8, PROFILES["ASA"])
        self.assertFalse(res["wallOk"])
        self.assertFalse(res["ok"])


if __name__ == "__main__":
    unittest.main()
