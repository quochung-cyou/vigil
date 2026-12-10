"""report.py: the results page's readers, on small fixture files built here (no other mocking).

    python -I tools/recon/test_report.py
"""

from __future__ import annotations

import hashlib
import json
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))

import report  # noqa: E402

sys.path.append(str(Path(__file__).resolve().parents[1] / "provenance"))  # git_env: a test repository's git (#205)
import git_env  # noqa: E402


def write(path: Path, obj) -> Path:
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(obj if isinstance(obj, str) else json.dumps(obj))
    return path


def rec(acc, comp, F, empty=False) -> dict:
    out = {"accuracyCm": acc, "completionCm": comp, "fscore5cm": F}
    return {**out, "empty": True} if empty else out


def metrics(d: Path, ours: dict, o3d: dict, six: dict | None = None) -> None:
    recs = {str(d / "ours_mesh_3cm.ply"): ours, str(d / "o3d_mesh.ply"): o3d, str(d / "ours_mesh_6cm.ply"): six or ours}
    write(d / "metrics.json", {"reconstructions": {k: {"observedGroundTruth": v} for k, v in recs.items()}, "open3d": "0.20.0"})


class Fixture:
    """A temporary repository root holding an evaluation root, code/target-recon."""

    def __init__(self, t: str):
        self.base = Path(t)
        self.target = self.base / "code" / "target-recon"

    def inputs(self) -> report.Inputs:
        return report.Inputs(self.target, self.base)


class Formatting(unittest.TestCase):
    def test_old_and_new_side_by_side_with_one_reason_for_both(self):
        self.assertEqual(report.pair("1", "2"), "1 → 2")
        self.assertEqual(report.pair("1", "1"), "1 (both)")
        self.assertEqual(report.pair("not run (data unavailable)", "not run (data unavailable)"), "not run (data unavailable)")
        rs, reasons = {"old": None, "new": {"v": "3"}}, {"old": "not run (queue stopped by ruling)", "new": "not run yet"}
        self.assertEqual(report.side(rs, reasons, lambda r: r["v"]), "not run → 3")
        self.assertEqual(report.side(rs, reasons, lambda r: r["v"], short=False), "not run (queue stopped by ruling) → 3")

    def test_inputs_are_named_under_the_checkout_or_code_target_recon_and_nothing_else(self):
        with tempfile.TemporaryDirectory() as t:
            target = Path(t) / "eval"
            checkout = target / "wt"  # a checkout inside the evaluation root, as the page's own run uses
            other = Path(t) / "elsewhere"
            for d in (target / "runs", checkout / "docs", other):
                d.mkdir(parents=True)
            inp = report.Inputs(target, checkout)
            self.assertEqual(inp.name(target / "runs" / "a.json"), "code/target-recon/runs/a.json")
            self.assertEqual(inp.name(checkout / "docs" / "p.md"), "docs/p.md")
            with self.assertRaises(ValueError):
                inp.name(other / "x.json")
            write(target / "runs" / "a.json", {"v": 1})
            inp.json("runs/a.json")
            self.assertEqual(list(inp.files), ["code/target-recon/runs/a.json"])

    def test_the_lr_kt1_note_states_every_run_and_where_the_loss_and_c1_s_change_came(self):
        with tempfile.TemporaryDirectory() as t:
            target = Path(t) / "eval"
            spec = {"old": (9.96, 0.465, 8615, 56873, b"old", 2.7), "new": (75.77, 0.162, 8615, 5303, b"t1", 2.7),
                    "r1": (75.42, 0.163, 8615, 5548, b"same", 2.7), "r2": (89.0169, 0.146, 9811, 5548, b"same", 2.833)}
            bands = {"0.0-0.5": {"completionCm": 52.7}}
            rep = report.Report(report.Inputs(target, target))
            rep.runs, rep.geo = list(report.RUNS), {}
            for (k, d, _), (comp, F, n, tri, mesh, top) in zip(report.RUNS, spec.values()):
                row = target / d / "recon" / "icl" / "lr_kt1" / "gt" / "keyframes"
                write(row / "ours_run.json", {"framesUsed": 8, "framesTotal": 965, "meshMinWeight": 3.0, "meshTriangles3cm": tri,
                                              "boundsM": [0, 0, -0.15, 1, 1, top]})
                (row / "ours_mesh_3cm.ply").write_bytes(mesh)
                rep.geo[k] = {report.Report.LRKT1: {"metrics": str(row / "metrics.json"), "g1Pass": "not evaluable (Open3D made no surface)",
                                                    "ours": {"completionCm": comp, "fscore5cm": F, "groundTruthPoints": n, "bands": bands}}}
            write(target / report.Report.LRKT1_DIAG, {"missed": {"heightHistogram": {"edgesM": [1.8, 1.9, 2.0, 2.7, 2.8], "counts": [5, 5, 9, 1196]},
                                                                  "normals": {"downFacing": 1295}},
                                                       "notMissed": {"heightHistogram": {"edgesM": [1.8, 1.9, 2.0, 2.7, 2.8], "counts": [3, 1, 0, 0]}}})
            note = "\n".join(rep.lr_kt1_note())
        self.assertIn("79efba0 9.96 cm / 0.465 → b4ca7d5 (tsdf-01) 75.77 cm / 0.162 → aa52141a (tsdf-02) 75.42 cm / 0.163 → "
                      "9230d11d (C1) 89.02 cm / 0.146", note)
        self.assertIn("Finding: the loss came with b4ca7d5 (tsdf-01)", note)
        self.assertIn("C1's 3 cm mesh is byte-identical to tsdf-02's; every band's metrics are bit-identical", note)
        self.assertIn("1196 ground-truth points above 2.7 m", note)
        self.assertIn("1196 of them missed and 0 within the threshold", note)
        self.assertIn("Readings, not measured: the points above 2.7 m are the room's ceiling", note)
        self.assertTrue(any(line.startswith("**Frame-count weighting and sparse keyframes**") for line in rep.limits))

    def test_every_run_in_order_and_all_when_they_agree(self):
        self.assertEqual(report.pair("1", "2", "2", "3"), "1 → 2 → 2 → 3")
        self.assertEqual(report.pair("1", "1", "1", "1"), "1 (all)")
        self.assertEqual(report.pair("not run", "not run", "not run"), "not run")

    def test_the_volume_is_tsdf_new_s_ceil_per_axis_at_12_bytes_a_voxel(self):
        n, mb = report.volume_layers({"boundsM": [0.0, 0.0, -0.15, 3.0, 1.5, 2.7], "voxelM": 0.03})
        self.assertEqual(n, [100, 50, 95])
        self.assertAlmostEqual(mb, 100 * 50 * 95 * 12 / 1e6)
        # Round 2's lr_kt0 keyframe row: 95 → 101 layers (its z top 2.8627 m).
        self.assertEqual(report.volume_layers({"boundsM": [-3.43678, -3.64331, -0.15, 1.32321, 0.31669, 2.862691878946563], "voxelM": 0.03})[0][2], 101)

    def test_counts_name_every_scene_that_is_not_a_pass_and_never_say_all(self):
        self.assertEqual(report.counts([("a", "pass"), ("b", "not evaluable (Open3D made no surface)"), ("c", "not run yet")]),
                         ("incomplete", "1 of 3 pass, 1 not evaluable (b), 1 not run (c)"))
        self.assertEqual(report.counts([("a", "pass"), ("b", "FAIL (F)")]), ("FAIL", "1 of 2 pass, 1 FAIL (b)"))
        verdict, text = report.counts([("a", "pass"), ("b", "pass")])
        self.assertEqual((verdict, text), ("pass", "2 of 2 pass"))
        self.assertNotIn("all", text)

    def test_small_formatters(self):
        self.assertEqual(report.and_list(["a"]), "a")
        self.assertEqual(report.and_list(["a", "b", "c"]), "a, b and c")
        self.assertEqual((report.zero(0.0), report.zero(0.47556)), ("0", "0.476"))
        self.assertEqual(report.span([0.4, float("nan"), 0.2]), "0.20–0.40")
        self.assertEqual(report.row(verdict="FAIL (recall) → pass")["verdict"], "**FAIL** (recall) → pass")
        self.assertEqual(report.row(data="ICL-NUIM")["release"], "public")
        self.assertEqual(report.row(data="Replica")["release"], "internal")
        self.assertEqual(report.threshold_label(1.0), "Open3D, threshold 1: cubes need weight > 1, i.e. at least 2 frames")
        self.assertTrue(report.threshold_label(2.5).endswith("at least 3 frames; added after the threshold-semantics finding"))


class InputsAndCheck(unittest.TestCase):
    def test_each_file_read_is_listed_once_with_its_sha256_relative_to_the_base(self):
        with tempfile.TemporaryDirectory() as t:
            f = Fixture(t)
            p = write(f.target / "runs" / "a.json", {"x": 1})
            inp = f.inputs()
            self.assertEqual(inp.json("runs/a.json"), {"x": 1})
            inp.json(p)
            self.assertIsNone(inp.maybe("runs/missing.json"))
            self.assertEqual(inp.files, {"code/target-recon/runs/a.json": hashlib.sha256(p.read_bytes()).hexdigest()})

    def test_check_exits_1_when_the_page_differs_and_writes_otherwise(self):
        with tempfile.TemporaryDirectory() as t:
            out = Path(t) / "page.md"
            self.assertEqual(report.check_or_write(out, "a\n", check=True), 1)
            self.assertEqual(report.check_or_write(out, "a\n", check=False), 0)
            self.assertEqual(report.check_or_write(out, "a\n", check=True), 0)
            self.assertEqual(report.check_or_write(out, "b\n", check=True), 1)
            self.assertEqual(out.read_text(), "a\n")


class Geometry(unittest.TestCase):
    """G1 through run.py's own verdict_rows, old and new runs side by side."""

    def build(self, f: Fixture) -> report.Report:
        old, new = f.target / "runs" / "recon" / "icl", f.target / "runs-g1rerun" / "recon" / "icl"
        metrics(old / "lr_kt0" / "gt" / "keyframes", rec(21.64, 6.12, 0.395), rec(5.79, 17.07, 0.468))
        metrics(new / "lr_kt0" / "gt" / "keyframes", rec(4.89, 13.59, 0.495), rec(5.82, 17.07, 0.468))
        write(new / "lr_kt0" / "gt" / "keyframes" / "metrics_o3d_w1.json",
              {"reconstructions": {"o3d_w1_mesh.ply": {"observedGroundTruth": rec(5.98, 10.98, 0.520)}}})
        empty = rec(float("nan"), float("inf"), 0.0, empty=True)
        metrics(old / "lr_kt1" / "gt" / "keyframes", rec(15.26, 9.96, 0.465), empty)
        metrics(new / "lr_kt1" / "gt" / "keyframes", rec(4.43, 75.77, 0.162), empty)
        write(f.target / "logs" / "fetch-download.log", "tum/x.tgz: 1 bytes, sha256 0\nredwood/apartment_rgbd.zip: downloading https://h/d\n"
              "Traceback (most recent call last):\nRuntimeError: https://h/d answered an HTML page, not the file\n")
        rep = report.Report(f.inputs())
        rep.amendment_12 = "Amendment 12, abc"
        rep.geometry()
        return rep

    def test_verdicts_counts_and_the_kt1_sentence(self):
        with tempfile.TemporaryDirectory() as t:
            rep = self.build(Fixture(t))
        kt0 = next(r for r in rep.rows if r["scene"] == "lr_kt0" and r["system"] == "ours, 3 cm mesh" and r["tier"] == "G1 (keyframes)")
        self.assertEqual(kt0["verdict"], "**FAIL** (F, accuracy) → pass")
        self.assertEqual(kt0["value"], "21.64 / 6.12 / 0.395 → 4.89 / 13.59 / 0.495")
        w1 = next(r for r in rep.rows if r["scene"] == "lr_kt0" and r["system"].startswith("Open3D, threshold 1"))
        self.assertEqual(w1["value"], "not run → 5.98 / 10.98 / 0.520")
        gates = "\n".join(rep.gates)
        self.assertIn("keyframes: 0 of 14 pass, 1 **FAIL** (lr_kt0), 1 not evaluable (lr_kt1), 12 not run", gates.replace("Keyframes", "keyframes"))
        self.assertIn("keyframes: 1 of 14 pass, 1 not evaluable (lr_kt1), 12 not run", gates.replace("Keyframes", "keyframes"))
        self.assertIn("**lr_kt1 at the keyframes** (every run): not evaluable for G1 (Open3D made no surface at threshold 3). The product's "
                      "own row, completion / F by run: 79efba0 9.96 cm / 0.465 → b4ca7d5 (tsdf-01) 75.77 cm / 0.162.", gates)
        self.assertIn("redwood/apartment_rgbd.zip, the first Redwood file, answered an HTML page, not the file", rep.redwood)
        redwood = [r for r in rep.rows if r["data"] == "Redwood"]
        self.assertTrue(redwood and all(r["verdict"] == "not run (data unavailable; see Data handling)" for r in redwood))


class Rooms(unittest.TestCase):
    def test_the_gate_is_ipa_rooms_own_on_the_pooled_reading(self):
        with tempfile.TemporaryDirectory() as t:
            f = Fixture(t)
            one = lambda p, r: {"precision_macro": p, "recall_macro": r, "precision_micro": p, "recall_micro": r}  # noqa: E731
            write(f.target / "runs" / "structure" / "x" / "scores.json",
                  {"maps": ["a", "b"], "sets": {"ours": {"a": one(0.9, 0.6), "b": one(0.9, 0.6)},
                                               "morphological": {"a": one(0.5, 0.9), "b": one(0.5, 0.9)}}})
            rep = report.Report(f.inputs())
            rep.room_gates, rep.sim_truth = {}, ""
            rep.room_rows("runs/structure/x/scores.json", "CubiCasa5K", "S1 rooms",
                          (("ours", "the step", "gate"), ("morphological", "ipa morphological, defaults", "reference")))
        ours, ref = rep.rows
        self.assertEqual((ours["bar"], ours["verdict"]), ("pooled ≥ 0.400 / 0.800 (ipa morphological − 0.10)", "**FAIL** (recall)"))
        self.assertEqual((ref["verdict"], ref["release"]), ("reference", "internal"))

    def test_the_sim_truth_is_byte_identical_only_if_every_scored_sha256_matches(self):
        with tempfile.TemporaryDirectory() as t:
            f = Fixture(t)
            write(f.target / "runs" / "structure" / "sim-before" / "scores.json", {"inputs": {"s1": {"gt_sha256": "aa"}, "s2": {"gt_sha256": "bb"}}})
            gt = {"binSha256": "cc" * 32, "codeState": {"head": "1807515c01", "clean": True},
                  "sites": {"s1": {"gt_segmentation.pgm": "aa"}, "s2": {"gt_segmentation.pgm": "bb"}}}
            write(f.target / report.SIM_TRUTH_DIR / "gt.json", gt)
            self.assertEqual(report.Report(f.inputs()).sim_truth_state(), "truth byte-identical to its regeneration at 1807515")
            gt["sites"]["s2"]["gt_segmentation.pgm"] = "dd"
            write(f.target / report.SIM_TRUTH_DIR / "gt.json", gt)
            rep = report.Report(f.inputs())
            self.assertEqual(rep.sim_truth_state(), "truth differs from its regeneration (Data handling)")
            self.assertIn("byte-identical to the one scored on only 1 of 2 sites", rep.sim_truth_long)

    @staticmethod
    def entry(depth, tried, limit, separate=1, other=0):
        return {"depth": depth, "widthsTried": tried, "separatedFromWidthOn": limit, "smallestSeparated": limit,
                "outcomes": {"separate": separate, "merged": 3, "unlabelled": other, "other": 0, "error": 0}}

    def test_a_room_separates_only_where_both_bracketing_depths_separate_it(self):
        ix = {("c", 0.8, 1.0): self.entry(1.0, [0.9, 2.6], 1.4), ("c", 0.8, 1.5): self.entry(1.5, [0.9, 2.6], 1.2),
              ("c", 0.9, 1.0): self.entry(1.0, [1.0, 2.6], None, 0), ("c", 0.9, 1.5): self.entry(1.5, [1.0, 2.6], None, 0)}
        out = lambda door, w, d: report.Report.adm_outcome(ix, "c", door, w, d, [1.0, 1.5])  # noqa: E731
        self.assertEqual([out(0.8, 1.45, 1.2), out(0.8, 1.3, 1.2), out(0.8, 1.0, 1.2), out(0.8, 1.3, 1.5)],
                         ["separates", "between", "merges", "separates"])
        self.assertEqual([out(0.8, 0.85, 1.2), out(0.8, 1.5, 0.9), out(0.9, 0.95, 1.2), out(0.9, 2.0, 1.2)],
                         ["not swept", "not swept", "not swept", "merges"])

    def test_merges_is_refused_where_the_sweep_did_not_merge(self):
        narrower = {**self.entry(1.0, [0.9, 2.6], 1.4), "smallestSeparated": 1.0}
        unlabelled = self.entry(1.0, [0.9, 2.6], 1.4, other=1)
        for e in (narrower, unlabelled):
            with self.assertRaises(ValueError):
                report.Report.adm_outcome({("c", 0.8, 1.0): e}, "c", 0.8, 1.2, 1.0, [1.0])


class SlamAndObjects(unittest.TestCase):
    @staticmethod
    def t1_row(mean: float) -> dict:
        return {"translational_m": {"mean": mean, "std": 0.1}, "rotational_deg": {"mean": 1.0, "std": 0.5}, "scored": 10}

    def test_t1_reads_the_files_verdict_and_names_logs_not_run_yet(self):
        with tempfile.TemporaryDirectory() as t:
            f = Fixture(t)
            doc = {"pass": False, "logs": [{"log": "b", "verdict": {"pass": False, "missing": ["slam_toolbox"]},
                                            "rows": {"product": {**self.t1_row(4.0), "run_facts": {"scans_dropped": 0, "touches_edge": True}},
                                                     "cartographer": self.t1_row(2.0), "slam_toolbox": None, "odometry": None}}]}
            write(f.target / "runs" / "t1.json", doc)
            rep = report.Report(f.inputs())
            rep.t1_set("runs/t1.json", "T1", "s", ("a", "b"), "ours")
        self.assertEqual([r["verdict"] for r in rep.rows if r["scene"] == "a"], ["not run yet"] * 3)
        product = next(r for r in rep.rows if r["scene"] == "b" and r["system"] == "ours")
        self.assertEqual(product["verdict"], "**FAIL** (slam_toolbox missing)")
        self.assertIn("0 scans dropped, map edge touched", product["value"])
        self.assertEqual(next(r for r in rep.rows if r["scene"] == "b" and r["system"].startswith("slam_toolbox"))["value"], "no trajectory")
        self.assertFalse(any(r["system"] == "the log's odometry (ungated)" for r in rep.rows))

    def test_the_four_caveats_keep_their_wording_with_numbers_from_the_files(self):
        def block(kind, gt, ap, p, ap5, triggers, ours=0.0):
            return {"gt": gt, "baseline_ap": ap, "ours_ap": ours, "triggers": triggers}, {"@0.25": {"ap": ap, "precision": p}, "@0.5": {"ap": ap5}}
        rep = report.Report(None)
        t, s, p = block("Toilet", 5, 0.47556, 0.1538, 0.18, True), block("Sink", 13, 0.2547, 0.1786, 0.01538, True), block("Plant", 5, 0.1631, 0.1154, 0.0, True)
        rep.triggers = [("Plant", "replica_vs_maskrcnn_native.json", "", *p), ("Toilet", "arkit10_vs_maskrcnn_800.json", "", *t),
                        ("Sink", "arkit10_vs_maskrcnn_800.json", "", *s)]
        rep.det = {"arkit10_vs_maskrcnn_native.json": {"compare": {"Toilet": {"baseline_ap": 0.0667, "triggers": False},
                                                                   "Sink": {"baseline_ap": 0.1154, "triggers": False}}}}
        lines = rep.detector_rule_lines()
        self.assertIn("it triggers on **Toilet** (800 px, 0.476 against 0), **Sink** (800 px, 0.255) and **Plant** (Replica native, 0.163).", lines[0])
        self.assertEqual(lines[1:5], [
            "  1. the triggering rows rest on 5 toilets, 13 sinks and 5 plants; one true positive moves AP a lot;",
            "  2. the baseline's precision at IoU 0.25 is at most 0.18 in every triggering row;",
            "  3. AP at 0.5 is small: Toilet 0.18, Sink 0.015, Plant 0;",
            "  4. on the same 10 scans at native resolution the baseline gives Toilet 0.067 and Sink 0.115, so the trigger comes from the 800 px input."])


class Rulings(unittest.TestCase):
    def test_g1_never_reads_passes_while_redwood_is_missing(self):
        run = [("a", "pass"), ("b", "pass"), ("a", "pass"), ("Redwood apartment", "not run (data unavailable)")]
        self.assertEqual(report.g1_verdict(run), "passes on the 2 scenes run; Redwood not run")
        self.assertEqual(report.g1_verdict(run + [("c", "not evaluable (x)")]), "incomplete")
        self.assertEqual(report.g1_verdict(run + [("c", "FAIL (F)")]), "FAIL")
        self.assertEqual(report.g1_verdict([("a", "pass")]), "pass")

    def test_a_named_not_evaluable_row_does_not_stop_passes_and_is_named(self):
        # The engineering review's ruling of 2026-11-16 on round 2: lr_kt1 at the keyframes (Open3D made no surface) is named, not a stop.
        run = [("a", "pass"), ("a", "not evaluable (Open3D made no surface)"), ("b", "pass"), ("Redwood apartment", "not run (data unavailable)")]
        self.assertEqual(report.g1_verdict(run, ("a at the keyframes",)),
                         "passes on the 2 scenes run, at every frame and at the keyframes (a at the keyframes not evaluable: Open3D made no "
                         "surface, as in every round; Redwood not run)")
        self.assertEqual(report.g1_verdict(run), "incomplete")
        self.assertEqual(report.g1_verdict(run + [("b", "FAIL (F)")], ("a at the keyframes",)), "FAIL")

    def test_a_held_out_log_failing_the_cartographer_clause_fails_whatever_slam_toolbox_reads(self):
        t1 = SlamAndObjects.t1_row
        doc = {"rule": "pass if on every log the product's translational mean error <= 1.5 x Cartographer's and <= slam_toolbox's",
               "pass": False, "logs": [{"log": "fr-clinic", "verdict": {"pass": False, "missing": ["slam_toolbox"]},
                                        "rows": {"product": t1(3.964), "cartographer": t1(2.1952), "slam_toolbox": None}}]}
        self.assertEqual(report.Report(None).heldout_gate(doc, ("mit-killian", "fr-clinic")),
                         "FAIL: fr-clinic: FAIL on the Cartographer clause (3.964 m against 3.293 m), whatever slam_toolbox reads; "
                         "mit-killian not run yet.")
        doc["logs"][0]["rows"]["product"] = t1(3.0)
        self.assertEqual(report.Report(None).heldout_gate(doc, ("fr-clinic",)), "running: fr-clinic: no verdict yet (missing: slam_toolbox).")

    def test_tsdf01_is_not_called_better_if_any_row_run_at_both_commits_is_worse(self):
        ok, bad = {"g1Pass": True}, {"g1Pass": False, "g1Checks": {"F": False, "accuracy": True, "completion": True}}
        rep = report.Report(None)
        rep.geo = {"old": {("icl", "a", "gt", "keyframes"): bad, ("icl", "b", "gt", "all"): ok},
                   "new": {("icl", "a", "gt", "keyframes"): ok, ("icl", "b", "gt", "all"): ok, ("icl", "c", "gt", "all"): bad}}
        self.assertEqual(rep.both_commits(), (2, 1))
        rep.geo["new"][("icl", "b", "gt", "all")] = bad
        with self.assertRaises(ValueError):
            rep.both_commits()


class TsdfSim(unittest.TestCase):
    def build(self, f: Fixture, after_items: dict) -> report.Report:
        phases = (("before", 0.75, 0.17, False, {"bed": -0.30, "lamp": -0.10}), ("after", 0.68, 0.20, True, after_items))
        for ph, kind, height, holds, items in phases:
            stats = [["furnitureKindAccuracy", {"mean": kind}], ["furnitureHeightErrorM", {"mean": height}], ["tsdfWallRmsM", {"mean": 0.074}]]
            write(f.target / "tsdf-work" / "runs" / f"{ph}-scores.json", {"structureFile": "structure.json", "summary": {"stats": stats},
                                                                         "sites": [{"site": "night", "commit": "unknown"}]})
            write(f.target / "tsdf-work" / "runs" / ph / "night" / "structure.json",
                  {"quality": {"ceiling": {"boundHolds": holds}}, "furniture": [{"trueId": k, "heightErrorM": v} for k, v in items.items()]})
        write(f.target / "tsdf-work" / "bin" / "SHA256SUMS", "aa  tsdf-work/bin/vigil_map_run-before\nbb  tsdf-work/bin/vigil_map_run-after\n")
        return report.Report(f.inputs())

    def test_items_are_paired_by_site_and_true_item_and_counted_lower(self):
        with tempfile.TemporaryDirectory() as t:
            rep = self.build(Fixture(t), {"bed": -0.32, "lamp": -0.10})
            rep.sim_tsdf()
        self.assertEqual(rep.sim_ceiling, "the lower bound holds on 1 of 1 sites, against 0 of 1")
        self.assertEqual(rep.sim_furniture, "kind accuracy 0.750 → 0.680, height error 17.0 → 20.0 cm, and 1 of 2 items lower")
        self.assertEqual(rep.sim_tsdf_bins, {"before": "aa", "after": "bb"})

    def test_the_generator_fails_if_the_items_differ_before_and_after(self):
        with tempfile.TemporaryDirectory() as t:
            rep = self.build(Fixture(t), {"bed": -0.32})
            with self.assertRaises(ValueError):
                rep.sim_tsdf()

    def test_timing_ranges_come_from_the_log_lines(self):
        line = "tsdf integrate: {}, 5 passes: {} ms CPU per frame (1.0 ms wall)"
        apt, wall = "24 frames 424x240 into 1x1x1 voxels", "a wall filling the view at 2.9 m, 8 frames"
        with tempfile.TemporaryDirectory() as t:
            f = Fixture(t)
            write(f.target / "tsdf-work" / "logs" / "timing3.log", f"before3 run 1: {line.format(apt, '40.0')}\nafter3 run 1: {line.format(apt, '37.5')}\n")
            write(f.target / "tsdf-work" / "logs" / "timing4.log",
                  f"before4 run 1:\n{line.format(wall, '54.0')}\nafter4 run 1:\n{line.format(wall, '65.0')}\ntiming-done\n")
            timing = report.Report(f.inputs()).tsdf_timing()
        self.assertEqual(timing, {"24 frames 424x240": {"before": [40.0], "after": [37.5]},
                                  "a wall filling the view at 2.9 m": {"before": [54.0], "after": [65.0]}})


class Provenance(unittest.TestCase):
    def test_a_growing_log_is_listed_by_the_lines_used_and_the_doors_truth_is_compared_without_its_commit(self):
        with tempfile.TemporaryDirectory() as t:
            f = Fixture(t)
            write(f.target / "logs" / "load.log", "a\nb\n")
            inp = f.inputs()
            inp.lines_used("logs/load.log", ["b"], "the window")
            self.assertEqual(inp.files, {"code/target-recon/logs/load.log (1 lines: the window)": hashlib.sha256(b"b\n").hexdigest()})
            write(f.target / "runs" / "structure" / "sim-before" / "scores.json", {"inputs": {"s1": {"gt_sha256": "aa"}}})
            write(f.target / report.SIM_TRUTH_DIR / "gt.json", {"binSha256": "cc", "codeState": {"head": "1807515c01", "clean": True},
                                                               "sites": {"s1": {"gt_segmentation.pgm": "aa"}}})
            write(f.target / report.SIM_TRUTH_BEFORE / "s1" / "truth.json", {"commit": "old", "doors": [1]})
            write(f.target / report.SIM_TRUTH_DIR / "s1" / "truth.json", {"commit": "new", "doors": [1]})
            rep = report.Report(f.inputs())
            rep.sim_truth_state()
            self.assertIn("1 of 1 sites' truth.json", rep.sim_truth_long)
            write(f.target / report.SIM_TRUTH_DIR / "s1" / "truth.json", {"commit": "new", "doors": [2]})
            rep.sim_truth_state()
            self.assertIn("0 of 1 sites' truth.json", rep.sim_truth_long)

    def test_the_page_is_written_only_from_a_tree_clean_apart_from_the_page(self):
        git_env.own_repo(self)  # neither its git nor report.py's on the repository inherits a GIT_DIR (#205)
        with tempfile.TemporaryDirectory() as t:
            root = Path(t)
            git = lambda *a: subprocess.run(["git", "-C", str(root), *a], check=True, capture_output=True)  # noqa: E731
            git("init", "-q")
            write(root / "a.txt", "a")
            git("add", "a.txt")
            git("-c", "user.email=t@t", "-c", "user.name=t", "commit", "-q", "-m", "a")
            page = root / report.PAGE
            write(page, "page")
            state = report.tree_state(root)
            self.assertTrue(state["clean_but_page"])
            report.refuse_dirty(page, False, state, root)
            write(root / "b.txt", "b")
            state = report.tree_state(root)
            self.assertFalse(state["clean_but_page"])
            self.assertEqual(report.header_commit(state), state["head"] + " (with uncommitted changes)")
            with self.assertRaises(SystemExit):
                report.refuse_dirty(page, False, state, root)
            report.refuse_dirty(page, True, state, root)
            report.refuse_dirty(root / "scratch.md", False, state, root)

    def test_the_recorded_command_holds_no_absolute_path_for_an_absolute_target_inside_the_tree(self):
        target = report.CHECKOUT / report.EVAL_ROOT
        self.assertTrue(target.is_absolute())
        got = report.recorded_command(target, Path(report.PAGE), cwd=report.CHECKOUT)
        self.assertEqual(got, f"python -I tools/recon/report.py --target {report.EVAL_ROOT} --out {report.PAGE}")
        self.assertFalse(any(w.startswith("/") or str(report.CHECKOUT) in w for w in got.split()), got)


class SimCompare(unittest.TestCase):
    @staticmethod
    def table(rooms_right: int, iou: float, wall: float) -> dict:
        stats = [["roomIouMean", {"mean": iou, "min": iou - 0.1, "max": iou, "n": 2}], ["tsdfWallRmsM", {"mean": wall, "n": 2}],
                 ["zoneIouApartmentExit", {"mean": 0.5, "min": 0.5, "max": 0.5, "n": 1}], ["registrationPositionErrorM", {"mean": 0.03, "n": 2}]]
        return {"structureFile": "structure.json", "sites": [{"site": "a", "commit": "unknown"}, {"site": "b", "commit": "unknown"}],
                "summary": {"sites": 2, "roomsCountCorrect": rooms_right, "interiorDoorsFound": 4, "interiorDoors": 4, "entryDoorsFound": 1,
                            "stats": stats}}

    def test_each_figure_reads_its_mean_and_spread_and_its_n_when_short(self):
        t = self.table(2, 0.9, 0.07)
        self.assertEqual(report.Report.sim_figure(t, ("count", "roomsCountCorrect", "sites")), "2 of 2")
        self.assertEqual(report.Report.sim_figure(t, ("stat", "roomIouMean", 1, 3)), "0.900 (0.800–0.900)")
        self.assertEqual(report.Report.sim_figure(t, ("stat", "zoneIouApartmentExit", 1, 3)), "0.500, n 1")
        self.assertEqual(report.Report.sim_figure(t, ("stat", "placeErrorM.waitPoint", 100, 1)), "-")

    def test_columns_1_and_2_are_compared_on_the_structure_figures_and_the_rest_is_named(self):
        rep = report.Report(None)
        two = self.table(2, 0.9, 0.06)
        two["summary"]["stats"] = [s for s in two["summary"]["stats"] if s[0] != "registrationPositionErrorM"]
        rep.sim_columns_equal({"1": self.table(2, 0.9, 0.07), "2": two})
        self.assertTrue(rep.sim_equal_line.startswith("Columns (1) and (2) are equal on every structure figure in those rows"))
        self.assertIn("they differ only on tsdfWallRmsM (mean 0.07000 against 0.06000)", rep.sim_equal_line)
        self.assertIn("(2) reports no registrationPositionErrorM", rep.sim_equal_line)
        rep.sim_columns_equal({"1": self.table(2, 0.9, 0.07), "2": self.table(1, 0.9, 0.07)})
        self.assertIn("NOT equal", rep.sim_equal_line)

    def test_a_rebuild_agrees_only_on_the_same_doors_and_rooms(self):
        site = {"doorsFound": [{"id": "d1", "centreErrorM": 0.040}], "doorsMissed": ["d2"], "falseDoorsAtLeast": 0, "roomsTrue": 3,
                "roomsDetected": 3, "roomsBelow": [], "roomIou": {"bed": 0.9}}
        near = {**site, "doorsFound": [{"id": "d1", "centreErrorM": 0.041}], "roomIou": {"bed": 0.901}, "notes": ["x"]}
        self.assertEqual(report.Report.rebuild_agrees({"sites": {"s": site}}, {"sites": {"s": near}}),
                         "agrees on every door found or missed, false door and merged room (its door centre errors within 1.0 mm and "
                         "room IoUs within 0.001 of the runs')")
        self.assertTrue(report.Report.rebuild_agrees({"sites": {"s": site}}, {"sites": {"s": {**near, "doorsMissed": []}}}).startswith("DIFFERS"))

    def test_the_generator_fails_unless_the_after_maps_equal_the_before_maps(self):
        with tempfile.TemporaryDirectory() as t:
            f = Fixture(t)
            for _, _, p in report.Report.SIM_TABLES:
                write(f.target / p, self.table(2, 0.9, 0.07))
            for site, after in (("a", "same"), ("b", "moved")):
                write(f.target / "runs" / "impl" / "sim-before" / site / "map.pgm", "same")
                write(f.target / "runs" / "impl" / "sim-after" / site / "map.pgm", after)
            rep = report.Report(f.inputs())
            rep.sim_truth = ""
            with self.assertRaises(ValueError):
                rep.sim_doors()

    def test_clean_reproduction_records_are_cited_and_the_first_check_named_without_reading_outputs(self):
        with tempfile.TemporaryDirectory() as t:
            f = Fixture(t)
            check = f.target / "runs-548727f-check"
            for rel, clean in (("room0", False), ("clean-x/room0", True)):
                (check / rel).mkdir(parents=True)
                write(check / rel / "ours_run.json", {"commit": "output, not a record"})
                write(check / f"{rel}.json", {"row": str(f.target / "runs" / "recon" / "room0"), "binarySha256": "bb", "identical": True,
                                              "files": {"m.ply": {"same": True}},
                                              "step": {"code": {"head": "c0ffee" if clean else "d8979de", "uncommitted": not clean, "clean": clean}}})
            write(check / "build.log", "   Compiling vigil-mapping v0.1.0 (/x/wt-548727f/code/crates/vigil-mapping)\n")
            rep = report.Report(f.inputs())
            rep.old_bin = "cc" * 32
            rows, line = rep.repro_548727f()
            names = list(rep.inp.files)
        self.assertEqual(rows, {"runs/recon/room0"})
        self.assertIn("(runs-548727f-check/clean-x, reproduce.py, from a clean checkout)", line)
        self.assertIn("reproduce.py ran from c0ffee, clean.", line)
        self.assertIn("The first check (runs-548727f-check; reproduce.py ran from d8979de with uncommitted changes, the draft tool)", line)
        self.assertIn("build.log compiles from wt-548727f", line)
        self.assertFalse(any(n.endswith("ours_run.json") for n in names))

    def test_a_row_recorded_under_another_evaluation_root_is_named_by_its_part_under_the_root(self):
        # reproduce.py records its row as an absolute path into the evaluation root it ran in; the page reads that root copied
        # elsewhere (here the fixture's code/target-recon), so the row is named by its part after the evaluation folder.
        elsewhere = Path("/srv/vigil") / report.EVAL_ROOT / "runs" / "recon" / "room0"
        with tempfile.TemporaryDirectory() as t:
            f = Fixture(t)
            check = f.target / "runs-548727f-check"
            (check / "clean-x" / "room0").mkdir(parents=True)
            write(check / "clean-x" / "room0.json", {"row": str(elsewhere), "binarySha256": "bb", "identical": True,
                                                    "files": {"m.ply": {"same": True}}, "step": {"code": {"head": "c0ffee", "clean": True}}})
            write(check / "build.log", "")
            rep = report.Report(f.inputs())
            rep.old_bin = "cc" * 32
            rows, line = rep.repro_548727f()
            self.assertEqual(rows, {"runs/recon/room0"})
            self.assertIn("(runs-548727f-check/clean-x, reproduce.py, from a clean checkout): runs/recon/room0: identical (1 of 1 outputs)", line)
            self.assertNotIn("/srv", line)
            for bad in ("/srv/vigil/runs/recon/room0", f"/srv/{report.EVAL_ROOT}/a/{report.EVAL_ROOT}/room0"):  # the folder never, twice
                with self.assertRaises(ValueError):
                    f.inputs().rel(bad)


if __name__ == "__main__":
    unittest.main()
