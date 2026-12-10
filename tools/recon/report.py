"""Writes docs/results/recon_eval.md, the results page of the recon evaluation
(docs/results/recon_eval_preregistration.md, Amendments 1 to 12, the erratum to
Amendment 11 and Amendment 12's four addenda), from the evaluation's own output files.

    python -I tools/recon/report.py --target code/target-recon --out docs/results/recon_eval.md [--check]

Run from the repository root: the page names its inputs relative to it. --target is the
evaluation root or a copy of it (a tree's code/target-recon): a path a record holds is named and
read by its part under the evaluation root, wherever the record was written (Inputs.rel). --check
compares instead of writing: exit 1 if the page on disk differs from what the inputs give.
Writing docs/results/recon_eval.md itself is refused from a tree with uncommitted changes
(the page apart); scratch output and --check are not refused. logs/load.log grows every 5
minutes, so only its lines inside the windows of runs with no step record of their own are
read, and the Inputs list names those lines by their sha256, not the whole file.

Every number on the page is read from a file, and each file read is listed under the
page's Inputs with its sha256. Verdicts are read through the tools that made them:
run.py's verdict_rows (G1, G2), ipa_rooms.py's means and gate (rooms), and the T1, O1,
check and selection files' own verdict blocks. Hand-written prose is limited to fixed
rulings and method facts; where a sentence quotes numbers, they are filled from files.

Rows still running (the G1 re-run's every-frame rows, the held-out T1 logs, the
ARKitScenes robot-rig rows, the 548727f reproduction check) read "not run yet",
"running" or "pending" until their files exist, and are filled from them on the next run.

The page has one central table (one row per scene and system, with its gate's verdict);
the side tables are only the two the method limits need (the small-room sweep and the
Approved Document M sizes). Rows from data approved as an internal, non-commercial
diagnostic only are marked internal; only TUM RGB-D, ICL-NUIM, Redwood and the Freiburg
logs may be public.
"""

from __future__ import annotations

import argparse
import datetime
import hashlib
import json
import math
import re
import subprocess
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
CHECKOUT = HERE.parents[1]  # this repository checkout: its code/crates hold the product constants the page quotes
PAGE = "docs/results/recon_eval.md"
EVAL_ROOT = "code/target-recon"  # the evaluation root's place in this repository: the page names its files under it
sys.path.insert(0, str(HERE))
sys.path.append(str(HERE / "structure"))
sys.path.append(str(HERE.parent / "provenance"))  # stamp: the recorded command (tools/provenance/stamp.py)

import geometry  # noqa: E402  (Open3D loads only when fusing; the page reads the bands' top)
import host  # noqa: E402
import ipa_rooms  # noqa: E402
import run  # noqa: E402
import score_objects  # noqa: E402
import score_r1  # noqa: E402
import score_structure  # noqa: E402
import stamp  # noqa: E402

COLUMNS = ("tier", "data", "scene", "system", "setting", "measure", "value", "bar", "verdict", "release")
PUBLIC = ("ICL-NUIM", "TUM RGB-D", "Redwood", "Freiburg logs")  # pre-registration section 5
DATA = {"icl": "ICL-NUIM", "replica-renders": "Replica", "tum": "TUM RGB-D", "redwood": "Redwood"}
SCENES = {"icl": ("lr_kt0", "lr_kt1", "lr_kt2", "lr_kt3"),
          "replica-renders": ("room0", "room1", "room2", "office0", "office1", "office2", "office3", "office4"),
          "redwood": ("apartment", "bedroom")}
G2_DATA = ("icl", "replica-renders")
# The G1/G2 runs, in order: the Phase-1 product, the re-run after tsdf-01, and Amendment 12's two counted
# re-runs, round 1 (tsdf-02) and round 2 (C1). provenance() checks each label against what the run's own files record.
RUNS = (("old", "runs", "79efba0"), ("new", "runs-g1rerun", "b4ca7d5 (tsdf-01)"),
        ("r1", "runs-a12fix", "aa52141a (tsdf-02)"), ("r2", "runs-a12fix/round2", "9230d11d (C1)"))
ROUNDS = {"r1": ("runs-a12fix", "aa52141a"), "r2": ("runs-a12fix/round2", "9230d11d")}  # Amendment 12's counted re-runs
LABEL = {k: c for k, _, c in RUNS}
VARIANTS = (("keyframes", "keyframes"), ("all", "every frame"))
PLANT_MAX_SIDE_M = 0.50  # the plant prior's upper side, classify.rs:44 (pre-registration section 1)
G1_LOG_RERUN = "runs-g1rerun"
SIM_TRUTH_DIR = "runs/impl/sim-before-gt-1807515"  # RECON-EVAL: the sim truth after the clean regeneration
SIM_TRUTH_BEFORE = "runs/impl/sim-before"  # the truth the sim rows were scored with, before the regeneration
HELDOUT = "runs/slam2d/heldout-20261115"  # RECON-EVAL: Amendment 11's held-out run
SEEN_RERUN = "runs/slam2d/port-seen-*/t1_verdict.json"  # the port's seen-log re-runs (RECON-SLAM2D's port-seen-20261116)
UNIFORM = "runs/slam2d/heldout-uniform-20261116"  # the uniform-beam adapter re-runs on fr-clinic (ungated)
CARTO_REPEATS = "runs/slam2d/heldout-cartographer-repeats-20261116"  # Cartographer re-run three times on fr-clinic
CONVENTION = f"{HELDOUT}/convention-check-20261116"  # the held-out logs scored in Cartographer's convention (ungated)
RTF = "runs/slam2d/realtime-factors.json"  # each run's CPU s over its log span
DENSE = "runs/slam2d/old-dense-projection.json"  # the old dense back-end's projected cost on the held-out logs
EXTENT_CHECK = "runs/slam2d/**/compare-*342.88*.json"  # the erratum's extent comparison on fr-clinic, when it exists
AMENDMENT_12 = "ac112655"  # the commit of Amendment 12 (G1's pre-registered fix), RECON-EVAL
# Fixed rulings, worded from the pre-registration (the page never quotes a record's own rule text):
AMENDMENT_7_RULE = "the highest train objective wins; the frozen morphological is kept if within 0.01 of the best (Amendment 7)"
AMENDMENT_1_EXCLUSION = "pose check over 2 cm median (Amendment 1)"
ARKIT_ROBOT = {"O1": "runs/objects/o1/arkit_rig_robot_[0-9]*.json", "R1": "runs/objects/o1/arkit_r1_rig_robot.json",
               "S1": "runs/structure/arkit-rig-one-room/one_room.json"}  # the files RECON-EVAL's robot-rig scoring wrote


# ---------------------------------------------------------------- inputs and formatting

class Inputs:
    """Every file the page reads, with its sha256, in the order first read. Paths are relative to
    the evaluation root TARGET unless absolute. The page names a file relative to BASE (the checkout) when it is inside
    it, else as EVAL_ROOT/<path> under the evaluation root; any other path is refused, so the page carries no
    machine-specific path."""

    def __init__(self, target: Path, base: Path):
        self.target, self.base, self.files = Path(target).resolve(), Path(base).resolve(), {}

    def path(self, p) -> Path:
        return self.target / p

    def exists(self, p) -> bool:
        return self.path(p).is_file()

    def name(self, path) -> str:
        a = Path(path).resolve()
        if a.is_relative_to(self.base):
            return str(a.relative_to(self.base))
        if a.is_relative_to(self.target):
            return f"{EVAL_ROOT}/{a.relative_to(self.target)}"
        raise ValueError(f"{a} is neither inside the checkout nor under the evaluation root: the page names no other path")

    def _record(self, path: Path, digest: str) -> None:
        self.files.setdefault(self.name(path), digest)

    def bytes(self, p) -> bytes:
        data = self.path(p).read_bytes()
        self._record(self.path(p), hashlib.sha256(data).hexdigest())
        return data

    def json(self, p):
        return json.loads(self.bytes(p))

    def text(self, p) -> str:
        return self.bytes(p).decode()

    def maybe(self, p):
        """The JSON at p, or None while it does not exist (a row still running)."""
        return self.json(p) if self.exists(p) else None

    def sha(self, p) -> str:
        """A large file's sha256 (a binary), streamed, and recorded like any other input."""
        h = hashlib.sha256()
        with open(self.path(p), "rb") as f:
            while chunk := f.read(1 << 20):
                h.update(chunk)
        self._record(self.path(p), h.hexdigest())
        return h.hexdigest()

    def glob(self, pattern: str) -> list[Path]:
        return sorted(self.target.glob(pattern))

    def rel(self, p) -> str:
        """`p` by its part under the evaluation root: a path under TARGET (a glob's) as it resolves there; a path a record
        holds that lies elsewhere (reproduce.py's rows, the RGB-D SLAM summary's trajectories, the T1 step records' binary
        and the room scores' files name the root they ran in, e.g. ROOT/code/target-recon/runs/...) by its part after the
        evaluation folder (EVAL_ROOT's components, which it must hold exactly once), wherever that root is now. So with the
        evaluation root copied to another place, such as a tree's code/target-recon, the page names a recorded path, and
        reads it (from TARGET), as it does from the root itself."""
        a = Path(p).resolve()
        if a.is_relative_to(self.target):
            return str(a.relative_to(self.target))
        parts, folder = Path(p).parts, Path(EVAL_ROOT).parts
        at = [i for i in range(len(parts) - len(folder) + 1) if parts[i:i + len(folder)] == folder]
        if len(at) != 1:
            raise ValueError(f"{p} is not under the evaluation root {self.target}, and names the evaluation folder {EVAL_ROOT} "
                             f"{len(at)} times, not once")
        return str(Path(*parts[at[0] + len(folder):]))

    def mtime(self, p) -> str:
        """A file's modification time (UTC), a file fact the page labels as such; the content is not read."""
        return iso(self.path(p).stat().st_mtime)

    def lines_used(self, p, lines: list[str], what: str) -> None:
        """List only the lines of a growing log the page used, by the sha256 of those lines, not the whole file's."""
        name = self.name(self.path(p))
        self.files.setdefault(f"{name} ({len(lines)} lines: {what})", hashlib.sha256("".join(f"{x}\n" for x in lines).encode()).hexdigest())

    def constant(self, rel: str, name: str) -> float:
        """A product constant read from the generator's own checkout (code/crates/...), e.g. tsdf.rs's MAX_WEIGHT."""
        m = re.search(rf"const {name}: f\d+ = ([0-9.]+);", self.text(CHECKOUT / rel))
        if not m:
            raise ValueError(f"{rel} defines no {name}")
        return float(m.group(1))


def iso(t: float) -> str:
    return datetime.datetime.fromtimestamp(t, datetime.timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ")


def bad(x) -> bool:
    return x is None or (isinstance(x, float) and not math.isfinite(x))


def f2(x) -> str:
    return "-" if bad(x) else f"{x:.2f}"


def f3(x) -> str:
    return "-" if bad(x) else f"{x:.3f}"


def pct(x) -> str:
    return "-" if bad(x) else f"{100 * x:.0f} %"


def span(vals, fmt=f2) -> str:
    """min–max of the finite values."""
    vals = [v for v in vals if not bad(v)]
    return "-" if not vals else fmt(min(vals)) if min(vals) == max(vals) else f"{fmt(min(vals))}–{fmt(max(vals))}"


def bold_fail(s: str) -> str:
    return re.sub(r"\bFAIL\b", "**FAIL**", s)


def row(**kw) -> dict:
    kw.setdefault("release", "public" if kw.get("data") in PUBLIC else "internal")
    out = {c: str(kw.get(c, "")) for c in COLUMNS}
    out["verdict"] = bold_fail(out["verdict"])
    return out


def pair(*vals: str) -> str:
    """The runs' values in order, "a → b → c"; one value with "(both)" or "(all)" when they all agree, a shared reason once."""
    if len(set(vals)) == 1:
        a = vals[0]
        return a if a.startswith("not run") else f"{a} ({'both' if len(vals) == 2 else 'all'})"
    return " → ".join(vals)


def side(rs: dict, reasons: dict, fn, short: bool = True) -> str:
    """fn of each run's row, in RUNS order; where a run has no row (or fn gives None), its reason in the
    verdict cell (short=False) and only "not run" / "not run yet" in the other cells."""
    vals = []
    for k, r in rs.items():
        v = fn(r) if r else None
        why = reasons[k] if not short else "not run yet" if reasons[k].startswith("not run yet") else "not run"
        vals.append(why if v is None else v)
    return pair(*vals)


def word(v) -> str:
    return "pass" if v is True else "FAIL" if v is False else "-" if v is None else str(v)


def and_list(items: list[str]) -> str:
    """"a", "a and b", "a, b and c"."""
    items = list(items)
    return items[0] if len(items) == 1 else ", ".join(items[:-1]) + " and " + items[-1]


def zero(x) -> str:
    """0 as "0" (the approved sentences' form), any other AP to 3 decimals."""
    return "0" if x == 0 else f3(x)


# ---------------------------------------------------------------- G1 and G2 (TSDF fusion)

def g1_status(r) -> str | None:
    """pass, FAIL (the failing checks) or run.py's not-evaluable reason; None: no verdict."""
    if not r or "g1Pass" not in r:
        return None
    v = r["g1Pass"]
    if isinstance(v, bool):
        return "pass" if v else "FAIL (" + ", ".join(k for k, ok in r["g1Checks"].items() if not ok) + ")"
    return v


def g2_status(r) -> str | None:
    g = (r or {}).get("g2")
    return None if not g else word(g["pass"]) if isinstance(g["pass"], bool) else g["pass"]


def rec_value(m) -> str | None:
    if not m:
        return None
    return "no surface" if m.get("empty") else f"{f2(m['accuracyCm'])} / {f2(m['completionCm'])} / {f3(m['fscore5cm'])}"


def g1_bar(r) -> str | None:
    b = r.get("open3d")
    if not b or not r.get("ours"):
        return None
    if b.get("empty"):
        return "none (Open3D made no surface)"
    return (f"F ≥ {f3(b['fscore5cm'] - run.G1_F_MARGIN)}; acc ≤ {f2(b['accuracyCm'] + run.G1_CM_MARGIN)}; "
            f"comp ≤ {f2(b['completionCm'] + run.G1_CM_MARGIN)}")


BANDS_TOP_M = geometry.BANDS_TOP_M
VOXEL_BYTES = 12  # tsdf.rs: d, w and first_seen_s, one f32 each per voxel (the third addendum)


def volume_layers(run_json: dict) -> tuple[list[int], float]:
    """The TSDF volume of a row's ours_run.json: Tsdf::new's n = ceil((max − min) / voxel) per axis, from boundsM
    ([x0, y0, z0, x1, y1, z1]) and voxelM; and its memory in MB (10⁶ bytes)."""
    b, v = run_json["boundsM"], run_json["voxelM"]
    n = [math.ceil((b[i + 3] - b[i]) / v) for i in range(3)]
    return n, n[0] * n[1] * n[2] * VOXEL_BYTES / 1e6


def volume(inp, r) -> str | None:
    p = Path(r["metrics"]).parent / "ours_run.json"
    if not inp.exists(p):
        return None
    n, mb = volume_layers(inp.json(p))
    return f"{n[2]}, {mb:.1f}"


W_FILE = re.compile(r"metrics_o3d_w([0-9.]+)\.json$")


def o3d_thresholds(inp: Inputs, r) -> dict:
    """Open3D's ungated meshes at other weight thresholds, beside the row's metrics.json."""
    out = {}
    for p in sorted(Path(r["metrics"]).parent.glob("metrics_o3d_w*.json")) if r else ():
        m = W_FILE.search(p.name)
        if m:
            out[float(m.group(1))] = next(iter(inp.json(p)["reconstructions"].values()))["observedGroundTruth"]
    return out


def threshold_label(t: float) -> str:
    # Open3D's ExtractTriangleMesh skips a cube whose weight is <= the threshold (VoxelBlockGridImpl.h).
    label = f"Open3D, threshold {t:g}: cubes need weight > {t:g}, i.e. at least {math.floor(t) + 1} frames"
    return label if t == 1 else label + "; added after the threshold-semantics finding"


def g2_drop(who: str):
    """The row's F drop (run.py's dropOurs or dropOpen3d) with that system's F under RTAB-Map poses."""
    key = "ours" if who == "Ours" else "open3d"

    def fn(r):
        g = r.get("g2")
        if not g:
            return None
        F = f"F {f3(r[key]['fscore5cm'])}" if r.get(key) else "F -"
        return f"{g['drop' + who]:+.3f} ({F})" if "drop" + who in g else F
    return fn


def g2_bar(r) -> str | None:
    g = r.get("g2")
    return None if not g else f"≤ {g['dropOpen3d'] + run.G2_DROP_MARGIN:+.3f}" if "dropOpen3d" in g else "none (Open3D made no surface)"


def g2_rows(ds: str, seq: str, rs: dict, reasons: dict, labels: list[str]) -> list[dict]:
    base = dict(tier="G2", data=DATA[ds], scene=seq, measure="F@5cm drop from ground-truth poses (F under RTAB-Map poses)",
                setting=f"RTAB-Map poses (Horn-aligned), keyframes; {' → '.join(labels)}")
    return [row(**base, system="ours, 3 cm mesh", value=side(rs, reasons, g2_drop("Ours")), bar=side(rs, reasons, g2_bar),
                verdict=side(rs, reasons, g2_status, short=False)),
            row(**base, system="Open3D VoxelBlockGrid, threshold 3", value=side(rs, reasons, g2_drop("Open3d")), verdict="reference")]


def g1_verdict(results: list, unevaluable: tuple = ()) -> str:
    """G1 over every scene and both variants: FAIL if any row fails; "passes on the N scenes run; Redwood not run" when every
    row run passes and only Redwood is missing (Amendment 12's reading: never "passes" while Redwood's rows are missing);
    otherwise incomplete; pass only when every scene passes.

    A row not evaluable because Open3D made no surface stops neither reading when it is named in `unevaluable` (its
    "scene at the variant" labels): the engineering review's ruling of 2026-11-16 on round 2, read from Amendment 12, as every
    earlier verdict treated lr_kt1 at the keyframes. Those rows are then named in the verdict."""
    named = [(n, s) for n, s in results if not (s.startswith("not evaluable") and unevaluable)]
    verdict, _ = counts(named)
    rest = [(n, s) for n, s in named if not n.startswith("Redwood")]
    note = f"{and_list(list(unevaluable))} not evaluable: Open3D made no surface, as in every round; " if unevaluable else ""
    if verdict == "pass" and unevaluable:
        return f"passes on the {len({n for n, _ in results})} scenes, at every frame and at the keyframes ({note[:-2]})"
    if verdict != "incomplete":
        return verdict
    if all(s == "pass" for _, s in rest) and all(s.startswith("not run") for n, s in named if n.startswith("Redwood")):
        n = len({n for n, _ in rest})
        return (f"passes on the {n} scenes run, at every frame and at the keyframes ({note}Redwood not run)" if unevaluable
                else f"passes on the {n} scenes run; Redwood not run")
    return "incomplete"


def cartographer_clause(doc: dict, log: dict) -> tuple[bool, float, float] | None:
    """(holds, product's mean, the bar) for T1's first clause on one log: the verdict's own boolean where t1_verdict.py wrote one;
    where it could not (a missing system), the product's and Cartographer's rows against the factor in the file's own rule
    ("<= 1.5 x Cartographer's"). None without both rows."""
    rows, factor = log["rows"], re.search(r"<= ([0-9.]+) x Cartographer", doc.get("rule", ""))
    if not (rows.get("product") and rows.get("cartographer") and factor):
        return None
    p, bar = rows["product"]["translational_m"]["mean"], float(factor.group(1)) * rows["cartographer"]["translational_m"]["mean"]
    return log["verdict"].get("product_vs_1.5x_cartographer", p <= bar), p, bar


def scene_name(ds: str, seq: str) -> str:
    return f"Redwood {seq}" if ds == "redwood" else seq


def counts(results: list) -> tuple[str, str]:
    """(verdict, "a of n pass, b FAIL (names), c not evaluable (names), d not run (names)"):
    FAIL if any scene fails, incomplete while any is not evaluable or not run; never "all pass"."""
    groups = {"FAIL": [], "not evaluable": [], "not run": []}
    n_pass = 0
    for name, s in results:
        if s == "pass":
            n_pass += 1
        else:
            groups["FAIL" if s.startswith("FAIL") else "not evaluable" if s.startswith("not evaluable") else "not run"].append(name)
    text = ", ".join([f"{n_pass} of {len(results)} pass"] + [f"{len(v)} {k} ({', '.join(v)})" for k, v in groups.items() if v])
    return ("FAIL" if groups["FAIL"] else "incomplete" if n_pass < len(results) else "pass"), text


class Report:
    def __init__(self, inp: Inputs):
        self.inp = inp
        self.rows: list[dict] = []
        self.gates: list[str] = []
        self.answers: list[str] = []
        self.limits: list[str] = []
        self.findings: list[str] = []
        self.handling: list[str] = []
        self.prov: list[str] = []
        self.g1_verdicts: dict[str, str] = {}

    # ------------------------------------------------------------ data availability

    def redwood_reason(self) -> str:
        """Why Redwood is not run: the probe's answer for each file, or the download's error."""
        probe = "logs/redwood-probe.log"
        if self.inp.exists(probe):
            text = self.inp.text(probe).splitlines()
            recs = [json.loads(line) for line in text if line.startswith("{")]
            when = next((line.strip() for line in text if re.fullmatch(r"\d{4}-\d\d-\d\dT\d\d:\d\d:\d\dZ", line.strip())), None)
            return ("; ".join(f"{r['name']} serves {r.get('serves')} (HTTP {r.get('status')})" for r in recs)
                    + f" ({probe}" + (f", probed at {when}, after the host pause" if when else "") + ")")
        lines = self.inp.text("logs/fetch-download.log").splitlines()
        first = next(i for i, line in enumerate(lines) if line.startswith("redwood/"))
        name = lines[first].split(":", 1)[0]
        err = next(line for line in lines[first:] if line.startswith("RuntimeError:"))
        answer = re.sub(r"\s*\([^()]*\?\)\s*$", "", err.split(" answered ", 1)[1])  # the error's own guess in brackets is left out
        return f"{name}, the first Redwood file, answered {answer}; the download stopped there (logs/fetch-download.log)"

    # ------------------------------------------------------------ G1, G2

    def missing(self, k: str, ds: str, variant: str) -> str:
        if ds == "redwood":
            return "not run (data unavailable; see Data handling)"
        if k == "old" and variant == "all" and ds == "icl" and self.old_icl_failed:
            return "not run (queue stopped by ruling; see Gates)"
        return "not run yet" if k == "new" else "not run"

    def geometry(self) -> None:
        inp = self.inp
        # The runs whose directory exists (the first two always; Amendment 12's rounds once they ran), in RUNS order.
        self.runs = [x for i, x in enumerate(RUNS) if i < 2 or inp.path(f"{x[1]}/recon").is_dir()]
        self.geo = {k: {(r["dataset"], r["sequence"], r["poses"], r["frames"]): r for r in run.verdict_rows(inp.path(d), inp.json)}
                    for k, d, _ in self.runs}
        self.redwood = self.redwood_reason()
        self.old_icl_failed = any((g1_status(self.geo["old"].get(("icl", s, "gt", "keyframes"))) or "").startswith("FAIL")
                                  for s in SCENES["icl"])
        self.g1 = {(k, v): [] for k, *_ in self.runs for v, _ in VARIANTS}
        self.g2 = {k: [] for k, *_ in self.runs}
        for variant, label in VARIANTS:
            for ds, scenes in SCENES.items():
                for seq in scenes:
                    rs = {k: self.geo[k].get((ds, seq, "gt", variant)) for k, *_ in self.runs}
                    reasons = {k: self.missing(k, ds, variant) for k in rs}
                    for k, r in rs.items():
                        self.g1[(k, variant)].append((scene_name(ds, seq), g1_status(r) or reasons[k]))
                    self.rows += self.g1_rows(ds, seq, label, rs, reasons)
        for ds in G2_DATA:
            for seq in SCENES[ds]:
                rs = {k: self.geo[k].get((ds, seq, "rtabmap", "keyframes")) for k, *_ in self.runs}
                reasons = {k: self.missing(k, ds, "keyframes") for k in rs}
                for k, r in rs.items():
                    self.g2[k].append((seq, g2_status(r) or reasons[k]))
                self.rows += g2_rows(ds, seq, rs, reasons, [LABEL[k] for k in rs])
        self.geometry_gates()

    def g1_rows(self, ds, seq, label, rs, reasons) -> list[dict]:
        base = dict(tier=f"G1 ({label})", data=DATA[ds], scene=seq, measure="acc / comp (cm) / F@5cm",
                    setting=f"ground-truth poses, {label}; {' → '.join(LABEL[k] for k, *_ in self.runs)}")
        if not any(rs.values()):
            return [row(**base, system="ours, 3 cm mesh", verdict=pair(*reasons.values()))]
        out = [row(**base, system="ours, 3 cm mesh", value=side(rs, reasons, lambda r: rec_value(r["ours"])),
                   bar=side(rs, reasons, g1_bar), verdict=side(rs, reasons, g1_status, short=False))]
        for key, system, role in (("open3d", "Open3D VoxelBlockGrid, threshold 3", "reference"),
                                  ("ours6cm", "ours, published 6 cm mesh", "ungated")):
            out.append(row(**base, system=system, value=side(rs, reasons, lambda r, key=key: rec_value(r.get(key))), verdict=role))
        extra = {k: o3d_thresholds(self.inp, r) for k, r in rs.items()}
        for t in sorted(set().union(*extra.values())):
            vals = [rec_value(extra[k].get(t)) or ("not run" if rs[k] else reasons[k]) for k in rs]
            out.append(row(**base, system=threshold_label(t), value=pair(*vals), verdict="ungated"))
        # Amendment 12's third addendum: under C1 the crop follows boundsM, so the scored points grow above 2.7 m; the same
        # metrics below the bands' top (geometry.py's belowBandsTop, from 670f47b5) are reported beside the counted values.
        for key, system in (("ours", "ours, 3 cm mesh, scored points below the bands' top"), ("open3d", "Open3D, threshold 3, scored points below the bands' top")):
            if any(r and (r.get(key) or {}).get("belowBandsTop") for r in rs.values()):
                fn = lambda r, key=key: rec_value((r.get(key) or {}).get("belowBandsTop")) or "not reported"  # noqa: E731
                out.append(row(**{**base, "measure": f"acc / comp (cm) / F@5cm, z < {BANDS_TOP_M:g} m"}, system=system, value=side(rs, reasons, fn),
                               verdict="ungated"))
        out.append(row(**{**base, "measure": "layers (n_z), memory (MB, 12 bytes per voxel)"}, system="ours, TSDF volume",
                       value=side(rs, reasons, lambda r: volume(self.inp, r)), verdict="ungated"))
        return out

    def geometry_gates(self) -> None:
        for k, *_ in self.runs:
            parts = [f"{label}: {counts(self.g1[(k, variant)])[1]}" for variant, label in VARIANTS]
            unevaluable = tuple(f"{n} at the {label}" for variant, label in VARIANTS for n, s in self.g1[(k, variant)] if s.startswith("not evaluable"))
            v = g1_verdict([s for variant, _ in VARIANTS for s in self.g1[(k, variant)]], unevaluable)
            self.g1_verdicts[k] = v
            text = "; ".join(parts)
            self.gates.append(bold_fail(f"- **G1** (fusion, ground-truth poses; every scene, both variants) at {LABEL[k]}: {v}. "
                                        f"{text[0].upper()}{text[1:]}.{self.g1_status_line(k, v)}"))
        self.gates += self.lr_kt1_note()
        both = [s for s in SCENES["icl"] + SCENES["replica-renders"]
                if all(self.geo[k].get((d, s, "gt", "all")) for k, *_ in self.runs for d in DATA if s in SCENES.get(d, ()))]
        have = {k: [s for (d, s, p, f) in self.geo[k] if p == "gt" and f == "all"] for k, *_ in self.runs}
        ruling = (f" ICL-NUIM kt0–kt3 every frame at {LABEL['old']}: not run, because the old product's G1 verdict was already FAIL at "
                  "the keyframes on ICL (queue stopped by ruling)." if self.old_icl_failed else "")
        runs_have = "; ".join(f"at {LABEL[k]} for {', '.join(have[k]) or 'none'}" for k, *_ in self.runs)
        self.gates.append(bold_fail(f"  - Every-frame rows: {runs_have}; at every commit for {', '.join(both) or 'none yet'}.{ruling}"))
        for k, *_ in self.runs:
            v, text = counts(self.g2[k])
            fails = [f"on {DATA[ds]} {seq}, ours drops {f3(r['g2']['dropOurs'])} in F against a bar of "
                     f"{f3(r['g2']['dropOpen3d'] + run.G2_DROP_MARGIN)} (Open3D's drop {f3(r['g2']['dropOpen3d'])} plus {run.G2_DROP_MARGIN:g})"
                     for (ds, seq, p, f), r in sorted(self.geo[k].items()) if p == "rtabmap" and r.get("g2", {}).get("pass") is False]
            under = " Reported under its own rule (Amendment 12): it does not decide which integrator is kept." if k in ROUNDS else ""
            self.gates.append(bold_fail(f"- **G2** (fusion with RTAB-Map poses; our F drop ≤ Open3D's + {run.G2_DROP_MARGIN}) at {LABEL[k]}: {v}. {text}"
                                        + (f"; {'; '.join(fails)}" if fails and k in ROUNDS else "") + f".{under}"))
        self.round2_readings()

    LRKT1 = ("icl", "lr_kt1", "gt", "keyframes")
    LRKT1_DIAG = "runs-lrkt1-diag/missed-lr_kt1-keyframes-c1.json"  # missed_points.py on C1's row (RECON-EVAL's diagnosis)

    def lr_kt1_note(self) -> list[str]:
        """lr_kt1 at the keyframes, where G1 is not evaluable: the product's own row by run, each from its files; where the loss came
        (the mesh's triangle count by run); what C1 changed (its mesh against round 1's, the bands, the points its taller volume adds
        to the scored set, from the diagnosis file); measured facts and readings labelled apart."""
        rows = [(k, r) for k, *_ in self.runs if (r := self.geo[k].get(self.LRKT1))]
        if not rows or not str(g1_status(rows[-1][1])).startswith("not evaluable"):
            return []
        chain = " → ".join(f"{LABEL[k]} {f2(r['ours']['completionCm'])} cm / {f3(r['ours']['fscore5cm'])}" for k, r in rows)
        out = [f"- **lr_kt1 at the keyframes** (every run): not evaluable for G1 (Open3D made no surface at threshold 3). The product's own row, "
               f"completion / F by run: {chain}."]
        meta = {k: self.inp.maybe(str(Path(r["metrics"]).parent / "ours_run.json")) for k, r in rows}
        if not all(meta.values()):
            return out  # the run records are needed for the rest
        frames = sorted({(m["framesUsed"], m["framesTotal"]) for m in meta.values()})
        w = sorted({m["meshMinWeight"] for m in meta.values()})
        tris = " → ".join(f"{meta[k]['meshTriangles3cm']}" for k, _ in rows)
        out[0] = (out[0][:-1] + ". Every run fused the same "
                  + (f"{frames[0][0]} of {frames[0][1]} frames" if len(frames) == 1 else "frames (" + ", ".join(f'{a} of {b}' for a, b in frames) + ")")
                  + f", with MESH_MIN_WEIGHT {', '.join(f'{x:g}' for x in w)}; its 3 cm mesh's triangles by run: {tris}.")
        g = dict(rows)
        if "old" in g and "new" in g:
            out.append(f"  - Finding: the loss came with {LABEL['new']}: from the same frames its mesh has "
                       f"{meta['new']['meshTriangles3cm']} triangles against the old integrator's {meta['old']['meshTriangles3cm']}.")
        if "r1" in g and "r2" in g:
            m1, m2 = (Path(g[k]["metrics"]).parent / "ours_mesh_3cm.ply" for k in ("r1", "r2"))
            same_mesh = self.inp.sha(m1) == self.inp.sha(m2)
            o1, o2 = g["r1"]["ours"], g["r2"]["ours"]
            same_bands = o1["bands"] == o2["bands"]
            added = o2["groundTruthPoints"] - o1["groundTruthPoints"]
            top = meta["r2"]["boundsM"][5]
            parts = [f"C1's 3 cm mesh is {'byte-identical to' if same_mesh else 'NOT identical to'} tsdf-02's",
                     f"every band's metrics are {'bit-identical' if same_bands else 'NOT identical'}"]
            if added > 0:
                mean = (o2["completionCm"] * o2["groundTruthPoints"] - o1["completionCm"] * o1["groundTruthPoints"]) / added
                parts.append(f"C1's whole change is the {added} ground-truth points above {BANDS_TOP_M:g} m that the crop now scores, because it "
                             f"follows boundsM ({f3(top)} m): their mean distance to the mesh is {mean:.1f} cm (from the two rows' completion "
                             "and point counts)")
            diag = self.inp.maybe(self.LRKT1_DIAG)
            if diag:
                missed, kept = diag["missed"]["heightHistogram"], diag["notMissed"]["heightHistogram"]
                edges = missed["edgesM"]
                above = [i for i in range(len(missed["counts"])) if edges[i] >= BANDS_TOP_M - 1e-9]
                n_above, kept_above = sum(missed["counts"][i] for i in above), sum(kept["counts"][i] for i in above)
                reach = max((i for i, c in enumerate(kept["counts"]) if c), default=None)
                parts.append(f"the diagnosis ({self.LRKT1_DIAG}) finds {n_above} of them missed and {kept_above} within the "
                             f"threshold" + (f", and no point at or above {edges[reach + 1]:g} m within it (the mesh reaches about "
                                             f"{edges[reach]:g} m)" if reach is not None else ""))
                down = diag["missed"]["normals"]["downFacing"]
            out.append("  - Findings: " + "; ".join(parts) + ".")
            readings = []
            if diag:
                readings.append(f"the points above {BANDS_TOP_M:g} m are the room's ceiling ({down} of the missed points face down; the tool "
                                "does not split the normals by height)")
            readings.append(f"the loss is the frame-count weight against MESH_MIN_WEIGHT {w[0]:g} with only {frames[0][0]} keyframes: since "
                            "tsdf-01 a frame adds weight 1 to each voxel it updates however many rays cross it, and a cube meshes only if "
                            f"all eight corners were fused from at least {w[0]:g} frames (mesh.rs); per-voxel weights are not saved")
            out.append("  - Readings, not measured: " + "; ".join(readings) + ".")
            self.limits.append(f"**Frame-count weighting and sparse keyframes** (an open item; a reading). With frame-count weighting, a surface "
                               f"fused from fewer than MESH_MIN_WEIGHT ({w[0]:g}) frames does not mesh in ours (a cube needs all eight corners "
                               f"fused from at least {w[0]:g} frames, mesh.rs), and in Open3D from fewer than its threshold + 1. This is a "
                               "reading for sparse keyframe fusion; its effect on the product's own fusion rate is not measured.")
        return out

    def g1_status_line(self, k: str, v: str) -> str:
        """What each G1 verdict meant for the product, as decided: the fixed rulings, with the failing scenes and bands from the files."""
        if k == "new" and v == "FAIL":
            return f" The product then kept tsdf-01 pending the pre-registered fix ({self.amendment_12})."
        if k == "r1" and v == "FAIL":
            short = []
            order = {(ds, s): i for i, (ds, s) in enumerate((ds, s) for ds, scenes in SCENES.items() for s in scenes)}
            for (ds, seq, p, f), r in sorted(self.geo["r1"].items(), key=lambda kv: (order.get(kv[0][:2], 99), kv[0][3])):
                if p == "gt" and r.get("g1Pass") is False:
                    gap = {b: r["ours"]["bands"][b]["completionCm"] - r["open3d"]["bands"][b]["completionCm"] for b in r["ours"]["bands"]}
                    short.append((DATA[ds], seq, f, max(gap, key=gap.get)))
            bands, data = sorted({b for *_, b in short}), sorted({d for d, *_ in short})
            where = (f"{data[0]} {and_list([s for _, s, *_ in short])} fall short on completion between {' and '.join(bands[0].split('-'))} m"
                     if len(bands) == 1 and len(data) == 1 else and_list([f"{d} {s} ({f}, {b} m)" for d, s, f, b in short]))
            icl = [g1_status(r) for (ds, seq, p, f), r in self.geo["r1"].items() if ds == "icl" and p == "gt"]
            icl_note = "; ICL now passes" if icl and all(s == "pass" or s.startswith("not evaluable") for s in icl) else ""
            return (f" Round 1 of 2 ({where}{icl_note}); the product kept tsdf-02 pending the pre-registered round 2 (the engineering "
                    "review's decision of 2026-11-16).")
        if k == "r2" and v.startswith("passes"):
            return (" Round 2 of 2: C1 is kept, by the engineering review's ruling of 2026-11-16 read from Amendment 12 (its keep rule is G1's: "
                    "\"the 12 scenes run\" are G1's). These scenes are seen data for the integrator. Amendment 12's cap is reached; there is no "
                    "round 3.")
        return ""

    def round2_readings(self) -> None:
        """Amendment 12's fourth addendum, beside round 2's verdict, ungated: G2 below the bands' top, each G2 fail's per-row volume z
        extents (a likely cause, a reading), the volume and fusion-time costs against round 1, and the 9 sim sites at C1 against tsdf-02."""
        g = self.geo.get("r2")
        if not g:
            return
        bt = lambda r, key: (r.get(key) or {}).get("belowBandsTop")  # noqa: E731
        res = []
        for (ds, seq, p, f), e in sorted(g.items()):
            ref = g.get((ds, seq, "gt", "keyframes"))
            if p != "rtabmap" or not ref or not all(bt(x, key) for x in (e, ref) for key in ("ours", "open3d")):
                continue
            if any((x.get("open3d") or {}).get("empty") for x in (e, ref)):
                continue
            d_o, d_b = (bt(ref, key)["fscore5cm"] - bt(e, key)["fscore5cm"] for key in ("ours", "open3d"))
            res.append((seq, d_o, d_b, d_o <= d_b + run.G2_DROP_MARGIN))
        failed = [seq for (ds, seq, p, f), r in g.items() if p == "rtabmap" and r.get("g2", {}).get("pass") is False]
        detail = "; ".join(f"{s}: ours drops {do:.3f}, against {db + run.G2_DROP_MARGIN:.4f} (Open3D's {db:.4f} + {run.G2_DROP_MARGIN:g})"
                           for s, do, db, _ in res if s in failed)
        lines = [f"  - Below the bands' top (z < {BANDS_TOP_M:g} m; reported, ungated): {sum(ok for *_, ok in res)} of {len(res)} evaluable G2 "
                 f"scenes meet G2's rule" + (f"; {detail}" if detail else "") + "."]
        for seq in sorted(failed):
            z = {p: self.inp.json(Path(g[(ds, seq, p, 'keyframes')]["metrics"]).parent / "ours_run.json")["boundsM"]
                 for ds in G2_DATA if (ds, seq, "rtabmap", "keyframes") in g for p in ("gt", "rtabmap")}
            lines.append(f"  - A likely cause of {seq}'s G2 fail, a reading and not a finding: each row is cropped to its own boundsM; its "
                         f"RTAB-Map volume runs from {f2(z['rtabmap'][2])} to {f3(z['rtabmap'][5])} m, its ground-truth-pose row from "
                         f"{f2(z['gt'][2])} to {f3(z['gt'][5])} m (ours_run.json).")
        growth, times = [], []
        for key, r in g.items():
            r1 = self.geo["r1"].get(key)
            if not r1:
                continue
            a, b = (self.inp.json(Path(x["metrics"]).parent / "ours_run.json") for x in (r1, r))
            growth.append((volume_layers(b)[1] / volume_layers(a)[1] - 1, key, volume_layers(a)[1], volume_layers(b)[1]))
            times.append(b["secondsFuseAndStructure"] / a["secondsFuseAndStructure"])
        big = max(growth, key=lambda x: x[3])
        lines.append(f"  - Product costs at {LABEL['r2']} against {LABEL['r1']} (each row's ours_run.json; reported, ungated): the volume grows by "
                     f"{span([100 * x[0] for x in growth], lambda v: f'{v:.1f}')} % ({len(growth)} rows; x and y unchanged, the rows below give "
                     f"each); the largest is {big[1][1]} with {'RTAB-Map' if big[1][2] == 'rtabmap' else 'ground-truth'} poses, "
                     f"{big[2]:.1f} → {big[3]:.1f} MB. Fusion and structure time (secondsFuseAndStructure) is "
                     f"{span(times)} times round 1's, not controlled: the rows shared the host with other work.")
        lines.append(f"  - {self.sims_c1()}")
        lines.append(f"  - {self.open3d_twice()}")
        self.gates += lines

    def open3d_twice(self) -> str:
        """Open3D fused twice at C1 on the same inputs: the candidate diagnostic's rows (runs-a12fix/round2-diag) against the counted
        rows, our mesh's and Open3D's bytes, Open3D's PLY counts, and its metrics."""
        out, acc, f = [], [], []
        for p in sorted(self.inp.glob("runs-a12fix/round2-diag/recon/*/*/gt/all/o3d_mesh.ply")):
            a, b = p.parent, Path(str(p.parent).replace("round2-diag", "round2"))
            if not self.inp.exists(b / "o3d_mesh.ply"):
                continue
            same_ours = self.inp.sha(a / "ours_mesh_3cm.ply") == self.inp.sha(b / "ours_mesh_3cm.ply")
            same_o3d = self.inp.sha(a / "o3d_mesh.ply") == self.inp.sha(b / "o3d_mesh.ply")
            heads = [re.findall(rb"element (vertex|face) (\d+)", self.inp.bytes(x / "o3d_mesh.ply").split(b"end_header", 1)[0]) for x in (a, b)]
            m = [next(r["observedGroundTruth"] for k, r in self.inp.json(x / "metrics.json")["reconstructions"].items() if Path(k).name == "o3d_mesh.ply")
                 for x in (a, b)]
            acc.append(abs(m[0]["accuracyCm"] - m[1]["accuracyCm"]))
            f.append(abs(m[0]["fscore5cm"] - m[1]["fscore5cm"]))
            out.append(f"{p.parts[-4]}: ours {'identical' if same_ours else 'DIFFERS'}, Open3D {'identical' if same_o3d else 'differs'}"
                       f"{' with the same vertex and face counts' if heads[0] == heads[1] else ''}, completion "
                       f"{'identical' if m[0]['completionCm'] == m[1]['completionCm'] else 'differs'}")
        if not out:
            return "Open3D fused twice at C1: not compared yet."
        return (f"Open3D's re-fusion is not byte-reproducible (a finding, reported): fused twice at {LABEL['r2']} with the same frames, "
                f"bounds, tools and command (runs-a12fix/round2-diag and the counted rows): {'; '.join(out)}; Open3D's accuracy differs by up to "
                f"{max(acc):.4f} cm and its F by up to {max(f):.1e}. A reading, not tested further: the same surface in a different triangle "
                "order (completion does not depend on it; accuracy and F sample points by area in triangle order, geometry.py, seed 0). The "
                "built-in byte check would have stopped a row with unchanged bounds for this alone; it applied to no row.")

    def sims_c1(self) -> str:
        """The 9 sim sites at C1 against tsdf-02's, file by file: identical, or the manifests' difference outside provenance."""
        a, b = "runs-tsdf02-sims", "runs-c1check/sims-9230d11d"
        sites = sorted(p.name for p in self.inp.glob(f"{b}/*") if p.is_dir() and p.name != "steps")
        same, prov_only, other = 0, 0, []
        for s in sites:
            for p in sorted(self.inp.glob(f"{b}/{s}/*")):
                q = f"{a}/{s}/{p.name}"
                if self.inp.sha(p) == self.inp.sha(q):
                    same += 1
                elif p.name.startswith("mapping_") and p.suffix == ".json" and \
                        {**self.inp.json(p), "provenance": None} == {**self.inp.json(q), "provenance": None}:
                    prov_only += 1
                else:
                    other.append(f"{s}/{p.name}")
        return (f"The robot's maps: the {len(sites)} sim sites at {LABEL['r2']} ({b}) against {LABEL['r1']} ({a}): {same} of "
                f"{same + prov_only + len(other)} files byte-identical, {prov_only} run manifests equal once their provenance is removed"
                + (f", and {len(other)} differing ({', '.join(other)})" if other else "") + ".")

    # ------------------------------------------------------------ RGB-D SLAM (reported with G2)

    def rgbd_slam(self) -> None:
        names = {"rtabmap": "RTAB-Map", "orbslam3": "ORB-SLAM3"}
        self.slam_runs, excluded = [], []
        for r in self.inp.json("runs/rgbdslam/summary.json"):
            self.slam_runs.append(self.inp.json(f"runs/rgbdslam/{r['system']}/{r['dataset']}/{r['sequence']}/raw/run.json"))
            base = dict(tier="G2, reported: RGB-D SLAM", data=DATA[r["dataset"]], scene=r["sequence"], system=names[r["system"]],
                        setting=f"RGB-D, {r['poses']} frames with a pose")
            if r["status"] != "scored":
                excluded.append(f"{r['sequence']} ({names[r['system']]}, no pose for {pct(r['missing_share'])} of the frames)")
                self.rows.append(row(**base, measure="ATE RMSE", bar=f"left out above {pct(run.G2_MAX_MISSING)} of frames without a pose",
                                     verdict=f"excluded: no pose for {pct(r['missing_share'])} of the frames"))
                continue
            self.rows.append(row(**base, measure=f"ATE RMSE (cm); RPE trans RMSE (cm), rot RMSE (°), Δ {r['rpe_delta']}",
                                 value=f"{100 * r['ate_rmse_m']:.2f}; {100 * r['rpe_trans_rmse_m']:.2f}, {r['rpe_rot_rmse_deg']:.2f}",
                                 verdict="reported"))
        self.gates.append(f"- RGB-D SLAM (reported with G2, not a gate): left out by G2's rule: {'; '.join(excluded) or 'none'}.")

    # ------------------------------------------------------------ T1 (2-D LiDAR SLAM)

    T1_LABELS = {"product-instant": "ours, instantaneous scan reading (ungated)",
                 "product-c1": "ours, C1 de-skew reading (ungated)", "cartographer": "Cartographer, pr2.lua (laser only)",
                 "cartographer-odom": "Cartographer, pr2.lua with use_odometry (ungated)",
                 "slam_toolbox": "slam_toolbox, mapper_params_offline.yaml", "odometry": "the log's odometry (ungated)"}
    GATED_T1 = ("product", "cartographer", "slam_toolbox")
    SEEN_PRODUCT = "ours, scans as logged with the C1 de-skew (pre-registered)"
    HELD_PRODUCT = "ours, instantaneous scan reading (Amendment 11's adapter)"

    def t1_set(self, path: str, tier: str, setting: str, logs: tuple, product: str, ungated: bool = False):
        labels = {**self.T1_LABELS, "product": product}
        doc = self.inp.maybe(path)
        present = [log["log"] for log in doc["logs"]] if doc else []
        self.rows += [row(tier=tier, data="Freiburg logs", scene=log, system=labels[s], setting=setting, verdict="not run yet")
                      for log in logs if log not in present for s in self.GATED_T1]
        if doc is None:
            return None
        for log in doc["logs"]:
            v = log["verdict"]
            for s, r in log["rows"].items():
                if r is None and s not in self.GATED_T1:
                    continue
                base = dict(tier=tier, data="Freiburg logs", scene=log["log"], system=labels.get(s, s), setting=setting,
                            measure="relation error: trans. mean ± std (m); rot. mean (°); relations")
                if r is None:
                    self.rows.append(row(**base, value="no trajectory", verdict="FAIL (no trajectory)" if s == "product" and not ungated else ""))
                    continue
                t, ro = r["translational_m"], r["rotational_deg"]
                value = f"{t['mean']:.3f} ± {t['std']:.3f}; {ro['mean']:.2f}; {r['scored']}"
                facts = r.get("run_facts") or {}
                if "scans_dropped" in facts:
                    value += f"; {facts['scans_dropped']} scans dropped, map edge {'touched' if facts['touches_edge'] else 'not touched'}"
                if s != "product":
                    verdict = "ungated" if ungated or s not in self.GATED_T1 else "reference"
                    if s == "slam_toolbox" and facts.get("beam_count_rejections"):
                        verdict += "; " + self.karto_label(path, log, facts)
                    self.rows.append(row(**base, value=value, verdict=verdict))
                    continue
                if "ratio_to_cartographer" in v:
                    value += f"; × {f3(v['ratio_to_cartographer'])} Cartographer's, × {f2(v['ratio_to_slam_toolbox'])} slam_toolbox's"
                if ungated:
                    self.rows.append(row(**base, value=value, verdict="ungated"))
                    continue
                failed = [c for c, key in (("vs 1.5 × Cartographer", "product_vs_1.5x_cartographer"), ("vs slam_toolbox", "product_vs_slam_toolbox"))
                          if v.get(key) is False]
                clause = cartographer_clause(doc, log)
                if "product_vs_1.5x_cartographer" not in v and clause and not clause[0]:
                    failed.append(f"on the Cartographer clause: {f3(clause[1])} m against {f3(clause[2])} m")
                failed += [f"{and_list(v['missing'])} missing"] if v.get("missing") else []
                verdict = "pass" if v["pass"] else f"FAIL ({'; '.join(failed)})"
                self.rows.append(row(**base, value=value, bar="≤ 1.5 × Cartographer's and ≤ slam_toolbox's", verdict=verdict))
        return doc

    def karto_label(self, path: str, log: dict, facts: dict) -> str:
        """The label for a slam_toolbox row whose Karto core refused scans for their beam count (Karto builds one
        laser from the first scan, lib/karto_sdk/src/Karto.cpp:209–217); counts from the run's facts and the run's manifest."""
        manifest = self.inp.maybe(str(Path(path).parent / "manifest.json")) or {"logs": {}}
        beams = manifest["logs"].get(log["log"], {}).get("laser_beam_counts", {})
        n = (log["rows"].get("product") or {}).get("run_facts", {}).get("laser_messages")
        mix = and_list([b for b in sorted(beams)]) + " beams" if len(beams) > 1 else "beam counts"
        return (f"slam_toolbox (Karto) refuses scans whose beam count differs from the first, and this log mixes {mix}: "
                f"{facts['beam_count_rejections']} of {n if n is not None else '?'} refused; not a fair measure of slam_toolbox on this log")

    def t1(self) -> None:
        seen_logs = ("aces", "intel", "mit-csail", "fr079")
        held_logs = ("mit-killian", "fr-clinic")
        seen = self.t1_set("runs/slam2d/t1-20261114/t1_verdict.json", "T1 (seen logs)", "the pre-registered T1 run", seen_logs, self.SEEN_PRODUCT)
        held = self.t1_set(f"{HELDOUT}/t1_verdict.json", "T1 held-out (Amendment 11)", "frozen port binary; map extent 300 m (erratum)",
                           held_logs, self.HELD_PRODUCT)
        for g in self.inp.glob(f"{HELDOUT}/t1_verdict*global*.json"):
            self.t1_set(self.inp.rel(g), "T1 held-out, fr-clinic global relations (ungated)", "aerial-image relations (§8.4.1)", ("fr-clinic",),
                        self.HELD_PRODUCT, ungated=True)
        if self.inp.exists(f"{UNIFORM}/t1_verdict.json"):
            self.t1_set(f"{UNIFORM}/t1_verdict.json", "T1 held-out, uniform-beam adapter (ungated)",
                        "carmen_uniform_beams.py: one beam count for every method, an adapter we add, not a fix (the converter is faithful)",
                        ("fr-clinic",), self.HELD_PRODUCT, ungated=True)
        self.seen_reruns = [self.t1_set(self.inp.rel(p), "T1 seen-log re-run of the port (seen; they decide nothing)", "frozen port binary",
                                        seen_logs, self.HELD_PRODUCT, ungated=True) for p in self.inp.glob(SEEN_RERUN)]
        passed = [log["log"] for log in seen["logs"] if log["verdict"]["pass"]]
        failed = [log["log"] for log in seen["logs"] if not log["verdict"]["pass"]]
        self.gates.append(bold_fail(f"- **T1** (2-D LiDAR SLAM, Freiburg; seen logs): {word(seen['pass'])}: {len(passed)} of "
                                    f"{len(seen['logs'])} logs pass ({', '.join(passed)}); FAIL on {', '.join(failed) or 'none'}."))
        self.gates.append(bold_fail(f"- **T1 held-out** (Amendment 11: {', '.join(held_logs)}): {self.heldout_gate(held, held_logs)}"))
        self.t1_findings(seen, held)

    def heldout_gate(self, held: dict | None, logs: tuple) -> str:
        """Each held-out log's verdict as t1_verdict.json gives it; a log that fails T1's first clause fails whatever slam_toolbox
        reads (the rule is a conjunction), and T1 fails if any log does."""
        if held is None:
            return "not run yet."
        parts, any_fail = [], False
        for log in held["logs"]:
            v, clause = log["verdict"], cartographer_clause(held, log)
            if clause and not clause[0]:
                any_fail = True
                parts.append(f"{log['log']}: FAIL on the Cartographer clause ({f3(clause[1])} m against {f3(clause[2])} m)"
                             + (", whatever slam_toolbox reads" if "slam_toolbox" in v.get("missing", []) else ""))
            elif v.get("missing"):
                parts.append(f"{log['log']}: no verdict yet (missing: {', '.join(v['missing'])})")
            else:
                any_fail |= not v["pass"]
                parts.append(f"{log['log']}: {word(v['pass'])}")
        absent = [n for n in logs if n not in {log["log"] for log in held["logs"]}]
        parts += [f"{and_list(absent)} not run yet"] if absent else []
        verdict = "FAIL" if any_fail else "running" if absent or any("no verdict" in p for p in parts) else word(held["pass"])
        return f"{verdict}: {'; '.join(parts)}."

    def t1_findings(self, seen: dict, held: dict | None) -> None:
        logs = {log["log"]: log for log in seen["logs"]}
        mean = lambda log, s: logs[log]["rows"][s]["translational_m"]["mean"]  # noqa: E731
        never = all(log["verdict"].get("product_vs_1.5x_cartographer") for log in seen["logs"])
        binds = [log["log"] for log in (held or {}).get("logs", []) if (c := cartographer_clause(held, log)) and not c[0]]
        gap_s = re.search(r"gap < ([0-9.]+) s", self.inp.text("runs/slam2d/t1-20261114/t1_table.md")).group(1)
        gaps = "; ".join(f"{n} {f3(logs[n]['rows']['product']['by_time_gap_trans_mean_m']['short'])} / "
                         f"{f3(logs[n]['rows']['product']['by_time_gap_trans_mean_m']['long'])} m"
                         for n in logs if not logs[n]["verdict"]["pass"])
        instant = "; ".join(f"{n} {f3(mean(n, 'product'))} → {f3(mean(n, 'product-instant'))} m" for n in logs if logs[n]["rows"].get("product-instant"))
        intel = self.inp.json("runs/slam2d/t1-20261114/product/intel.json")["runtime"]
        rt = intel["thread_cpu_s"] / intel["log_duration_s"]
        carto = ", ".join(f"{n} {f2(mean(n, 'cartographer'))}" for n in logs)
        stb = ", ".join(f"{n} {f3(mean(n, 'slam_toolbox'))}" for n in logs)
        self.t1_lines = [
            "**2-D LiDAR SLAM (T1).**",
            f"- On the seen logs the 1.5 × Cartographer clause {'never binds' if never else 'binds on some log'}: laser-only pr2.lua diverges "
            f"(Cartographer's mean translational error {carto} m, against slam_toolbox's {stb} m), so slam_toolbox decides every seen log"
            + (f"; on {and_list(binds)} (held out) it binds." if binds else "."),
            "- Causes located:",
            f"  1. loop closure: locally fine, globally wrong (the product's error on relations under {gap_s} s / at least {gap_s} s apart: {gaps});",
            f"  2. de-skew mismatch on SICK data, an input mismatch (the C1 de-skew is right for the C1): the instantaneous reading, ungated, "
            f"moves the product's mean error {instant};",
            f"  3. a dense 3n × 3n back-end: {intel['thread_cpu_s']:.0f} CPU s for a {intel['log_duration_s']:.0f} s log on intel, "
            f"{rt:.1f} × slower than real time.",
            "- Decision: port a sparse back-end (faer) and the branch-and-bound loop-closure search of Hess et al. 2016, after regen-2. "
            "The held-out test is Amendment 11's (mit-killian, fr-clinic, the instantaneous adapter), with its erratum (map extent 300 m); "
            "two held-out logs are weak evidence and do not replace testing on the C1.",
            *self.heldout_findings(held),
            *self.port_lines(held),
            "- The port's seen-log re-runs (seen; they decide nothing): " + ("in the table." if self.seen_reruns else "not run yet."),
        ]

    def port_lines(self, held: dict | None) -> list[str]:
        """The port after its held-out test: the landing decision and its reason (real-time factors), the old binary's projected
        cost on the held-out logs, the Cartographer repeats, the scoring-convention check and the seen intel regression, each from
        its own file; "waits" lines until a file exists."""
        if not held or any(v for log in held["logs"] for v in [log["verdict"].get("missing")] if v):
            return ["- The port's landing decision waits for both held-out logs."]
        out = []
        failed = [log["log"] for log in held["logs"] if not log["verdict"]["pass"]]
        if self.inp.exists(RTF):
            runs = self.inp.json(RTF)["runs"]
            port = [r["rtf_cpu"] for r in runs if r["label"].startswith("seen ") and ", port, instant" in r["label"]]
            old = [r["rtf_cpu"] for r in runs if r["label"].startswith("seen ") and "old binary (T1), C1 (T1's gated run)" in r["label"]]
            held_rtf = "; ".join(f"{r['label'].split(',')[0].removeprefix('held-out ')} {r['rtf_cpu']:.3f}" for r in runs
                                 if r["label"].startswith("held-out ") and "(gated)" in r["label"])
            out += [
                f"- **The port lands** after regen-2, labelled \"fails T1's held-out test; landed by the engineering review's decision\" "
                f"({and_list(failed)} fail), for real-time speed: on the seen logs its real-time factor (CPU s over the log's span, its "
                f"gated instant timing) is {span(port)}, against the old binary's {span(old)} (T1's gated runs); on the held-out logs "
                f"{held_rtf} ({RTF}).",
                "  - Real-time factors measured on this desktop host; the robot's own compute (the QNX target) is not measured, and the "
                "fourth QNX run (#158) is where it gets measured.",
            ]
        if self.inp.exists(DENSE):
            d = self.inp.json(DENSE)
            total = lambda case: sum(p["cases"][case]["cpu_s"] for p in d["projections"].values()) / 3600  # noqa: E731
            cases = list(next(iter(d["projections"].values()))["cases"])
            peak = {n: p["memory"]["peak_gb"] for n, p in d["projections"].items()}
            top = max(peak, key=peak.get)
            fit = ", ".join(f"{n} {c['process_measured_s']:.0f} against {c['process_predicted_s']:.0f}" for n, c in d["model"]["check"].items()
                            if n != d["model"]["fit_on"])
            rest = "; ".join(f"{n} {g:.1f} GB" for n, g in peak.items() if n != top)
            out.append(f"- **The old binary on the held-out logs:** not run: projected {total(cases[1]):.0f} h CPU (range {total(cases[0]):.0f}–"
                       f"{total(cases[-1]):.0f} h) / {peak[top]:.1f} GB peak ({top}; {rest}). Basis {DENSE}: its cost model, fit on "
                       f"{d['model']['fit_on']}, gives the seen logs' processing time as measured against predicted, in CPU s: {fit}.")
        if self.inp.path(CARTO_REPEATS).is_dir():
            rec = self.inp.json(f"{HELDOUT}/scores/fr-clinic.cartographer.json")["translational_m"]["mean"]
            reps = [self.inp.json(p)["translational_m"]["mean"] for p in sorted(self.inp.glob(f"{CARTO_REPEATS}/r*/scores/fr-clinic.cartographer.json"))]
            vals = [rec] + reps
            same = len({self.inp.sha(p) for p in [f"{HELDOUT}/cartographer/fr-clinic.tum",
                                                  *(self.inp.rel(q) for q in sorted(self.inp.glob(f"{CARTO_REPEATS}/r*/cartographer/fr-clinic.tum")))]}) == 1
            port = next(log for log in held["logs"] if log["log"] == "fr-clinic")["rows"]["product"]["translational_m"]["mean"]
            holds = all(port > 1.5 * v for v in vals)
            out.append(f"- **Cartographer on fr-clinic, run {len(vals)} times** (the recorded run and {len(reps)} repeats, {CARTO_REPEATS}): "
                       f"{', '.join(f3(v) for v in vals)} m, min {f3(min(vals))}, max {f3(max(vals))}, spread {f3(max(vals) - min(vals))}; "
                       f"1.5 × each against the port's {f3(port)} m: " + ", ".join(f3(1.5 * v) for v in vals) + ". "
                       + (f"The verdict held across {len(vals)} runs" if holds else "The fr-clinic verdict is sensitive to Cartographer's "
                          "run-to-run variation") + (", and this Cartographer setup (offline node, pr2.lua, one CPU) gave byte-identical "
                                                     "trajectories on repeat." if same else "."))
        if self.inp.path(CONVENTION).is_dir():
            conv = {(n, s): self.inp.json(f"{CONVENTION}/{n}.{s}.json")["translational_m"]["mean"]
                    for n in ("fr-clinic", "mit-killian") for s in ("product", "cartographer", "slam_toolbox")
                    if self.inp.exists(f"{CONVENTION}/{n}.{s}.json")}
            gated = next(log for log in held["logs"] if log["log"] == "fr-clinic")["rows"]["cartographer"]["translational_m"]["mean"]
            clauses = []
            for n in ("fr-clinic", "mit-killian"):
                if all((n, s) in conv for s in ("product", "cartographer", "slam_toolbox")):
                    p, c, s = conv[(n, "product")], conv[(n, "cartographer")], conv[(n, "slam_toolbox")]
                    fails = [x for x, ok in (("the Cartographer clause", p <= 1.5 * c), ("the slam_toolbox clause", p <= s)) if not ok]
                    clauses.append(f"{n} {f3(p)} m against 1.5 × {f3(c)} = {f3(1.5 * c)} and slam_toolbox's {f3(s)}: "
                                   + (f"fails {and_list(fails)}" if fails else "passes"))
            out.append(f"- **The scoring convention** (ungated, {CONVENTION}): the gated {f3(gated)} m is relations.py's pre-registered score, "
                       "Kümmerle et al.'s error δ*⁻¹ ⊕ δ, with each relation's poses taken as the nearest pose within 0.1 s or else "
                       f"odometry-corrected (metricEvaluator's lookup); the crosscheck's {f3(conv[('fr-clinic', 'cartographer')])} m uses "
                       "Cartographer's own convention, δ ⊕ δ*⁻¹, with poses linearly interpolated between trajectory nodes, as "
                       "compute_relations_metrics does; the two scores differ in how the error is composed and which pose each relation's "
                       f"timestamps map to, not in the trajectory. In Cartographer's convention: {'; '.join(clauses)}.")
        seen = next((d for d in self.seen_reruns if d), None)
        if seen:
            new = next(log for log in seen["logs"] if log["log"] == "intel")["rows"]
            old = next(log for log in self.inp.json("runs/slam2d/t1-20261114/t1_verdict.json")["logs"] if log["log"] == "intel")["rows"]
            if new.get("product-c1") and old.get("product"):
                n, o = new["product-c1"], old["product"]
                worse = n["translational_m"]["mean"] > o["translational_m"]["mean"]
                out.append(f"- **On seen intel the port is {'worse than' if worse else 'not worse than'} the old binary** (seen; decides nothing): "
                           f"its C1 reading {f3(n['translational_m']['mean'])} m against the old binary's {f3(o['translational_m']['mean'])} m "
                           f"(T1's gated run, C1), with the error in the long gaps ({f3(n['by_time_gap_trans_mean_m']['long'])} against "
                           f"{f3(o['by_time_gap_trans_mean_m']['long'])} m; short {f3(n['by_time_gap_trans_mean_m']['short'])} against "
                           f"{f3(o['by_time_gap_trans_mean_m']['short'])} m). Its instant reading, the port's gated timing, is "
                           f"{f3(new['product']['translational_m']['mean'])} m. The next round's long-gap candidate is designed from seen logs "
                           "only, and pre-registered first.")
        return out

    def heldout_findings(self, held: dict | None) -> list[str]:
        """Each held-out log the port has run: what its own files record (product report, manifest, scores), ungated readings beside."""
        out, labels = [], {**self.T1_LABELS, "product": "ours"}
        manifest = self.inp.maybe(f"{HELDOUT}/manifest.json") or {"logs": {}}
        glob_doc = next((self.inp.json(p) for p in self.inp.glob(f"{HELDOUT}/t1_verdict*global*.json")), None)
        for log in (held or {}).get("logs", []):
            name, rows = log["log"], log["rows"]
            p = rows["product"]
            rep = self.inp.json(f"{HELDOUT}/product/{name}.json")
            gaps, facts = p["by_time_gap_trans_mean_m"], p.get("run_facts") or {}
            others = {s: r["translational_m"]["mean"] for s, r in rows.items() if r and s != "odometry"}
            odo = rows.get("odometry")
            reach = max(abs(float(v)) for line in self.inp.text(f"{HELDOUT}/product/{rep['trajectory']['file']}").splitlines()
                        if line.strip() and not line.startswith("#") for v in line.split()[1:3])
            beams = manifest["logs"].get(name, {}).get("laser_beam_counts", {})
            extent = [self.inp.json(c) for c in self.inp.glob(EXTENT_CHECK) if name in c.name or name in str(c.parent)]
            c1 = rows.get("product-c1")
            g = next((x for x in (glob_doc or {}).get("logs", []) if x["log"] == name), None)
            attempts = [self.inp.json(a) for a in self.inp.glob(f"{HELDOUT}/attempts/*.json")]
            stb_steps = [s["exit"] for s in manifest["logs"].get(name, {}).get("steps", []) if s["step"] == "slam_toolbox"]
            out += [
                f"- **{name}** (held out), from {HELDOUT}:",
                f"  - locally fine: {f3(gaps['short'])} m on short gaps; globally wrong: {gaps['long']:.1f} m on long gaps, "
                f"{len(rep['loop_closures'])} closures accepted, {rep['odometry_fallbacks']} odometry fallbacks;",
            ]
            if odo:
                o = odo["translational_m"]["mean"]
                beat = all(o < m for m in others.values())
                out.append(f"  - the log's odometry at {f3(o)} m {'beats' if beat else 'does not beat'} every SLAM system with a trajectory on "
                           f"this log ({', '.join(f'{labels.get(s, s)} {f3(m)}' for s, m in others.items())});")
            out.append(f"  - touches_edge is {str(facts.get('touches_edge')).lower()} at {facts.get('map_half_extent_m'):g} m, with the "
                       f"trajectory reaching {reach:.1f} m (its largest |x| or |y|); the extent comparison, ungated per the erratum: "
                       + ("; ".join(f"{'identical' if e.get('identical') else 'NOT identical'} at {f2(e['a']['map_half_extent_m'])} m against "
                                    f"{f2(e['b']['map_half_extent_m'])} m" for e in extent) if extent else "pending until its file exists") + ";")
            if c1:
                out.append(f"  - the C1 de-skew reading: {c1['translational_m']['mean']:.2f} m, ungated;")
            if "laser_messages" in facts:
                taken = (f"all {facts['scans_processed']} scans taken" if facts["scans_processed"] == facts["laser_messages"]
                         else f"{facts['scans_processed']} of {facts['laser_messages']} scans taken")
                out.append(f"  - {taken}, unadjusted ({', '.join(f'{n} of {b} beams' for b, n in beams.items())});")
            if g:
                out.append(f"  - the global relations, ungated: ours {f3(g['rows']['product']['translational_m']['mean'])} m "
                           f"({g['rows']['product']['scored']} relations);")
            if not rows.get("slam_toolbox") or attempts:
                rec = "; ".join(", ".join(f"{k} {v}" for k, v in a.items() if isinstance(v, (str, int, float, bool))) for a in attempts)
                out.append("  - slam_toolbox: its first attempt received no data because of a start-up fault in its run script "
                           "(slam_toolbox_offline.sh), not in slam_toolbox, since fixed (RECON-SLAM2D); "
                           "its rerun is accepted as its first real run, and the broken attempt is kept and disclosed beside it: "
                           + (rec if attempts else f"its attempt record (attempts/) is not written yet; the manifest records the "
                              f"slam_toolbox step with exit {', '.join(map(str, stb_steps))}") + ".")
            if name == "fr-clinic":
                out.append("  - fr-clinic is outdoor and unlike the homes the product maps. A failure there is reported as it falls, with that said.")
        return out

    # ------------------------------------------------------------ S1 rooms

    ROOM_SETS = (
        ("runs/structure/s1/scores.json", "ipa maps", "S1 rooms (ipa's 40 maps)",
         (("ours", "old step, room labels", "gate"), ("ours_rectangles", "old step, published rectangles", "ungated"),
          ("morphological", "ipa morphological, defaults", "reference"), ("distance", "ipa distance", "ungated"),
          ("voronoi", "ipa Voronoi", "ungated"))),
        ("runs/structure/s1-newstep/scores.json", "ipa maps", "S1 rooms (ipa's 40 maps)",
         (("new", "held step (frozen morphological); Amendment 4: a correctness check, not the test", "ungated"),)),
        ("runs/structure/cubicasa/scores.json", "CubiCasa5K", "S1 rooms, Amendment 4 (first 100 test plans)",
         (("old", "old step", "gate"), ("ours_rectangles", "old step, published rectangles", "ungated"),
          ("morphological", "ipa morphological, defaults", "reference"), ("distance", "ipa distance", "ungated"),
          ("voronoi", "ipa Voronoi", "ungated"))),
        ("runs/structure/cubicasa-newstep/scores.json", "CubiCasa5K", "S1 rooms, Amendment 4 (first 100 test plans)",
         (("new", "held step (frozen morphological)", "gate"), ("new_ipa_defaults", "held step at ipa's default limits", "ungated"))),
        ("runs/structure/cubicasa-fresh/scores_all.json", "CubiCasa5K", "S1 rooms, Amendment 9 (fresh 100 test plans)",
         (("morph_largest", "held step, Amendment 9's origin", "gate"), ("morph_s1", "held step, S1's origin", "ungated"),
          ("old_largest", "old step, Amendment 9's origin", "ungated"), ("old_s1", "old step, S1's origin", "ungated"),
          ("morphological", "ipa morphological, defaults", "reference"), ("distance", "ipa distance", "ungated"),
          ("voronoi", "ipa Voronoi", "ungated"))),
        ("runs/structure/sim-before/scores.json", "wing sim apartments", "S1 rooms, Amendment 4 (sim apartments, furnished)",
         (("today", "today's step", "gate"), ("held", "held step (frozen morphological)", "gate"),
          ("morphological", "ipa morphological, defaults", "reference"), ("distance", "ipa distance", "ungated"),
          ("voronoi", "ipa Voronoi", "ungated"))),
    )

    def room_rows(self, path: str, data: str, tier: str, sets: tuple, note: str = "") -> None:
        """One scores file's rows: each set's means and, for a gated set, ipa_rooms.gate's verdict (pooled reading)."""
        scores = self.inp.json(path)
        names = scores["maps"]
        for s, label, role in sets:
            m = ipa_rooms.means(scores["sets"][s], names)
            value = f"pooled {f3(m['precision_macro'])} / {f3(m['recall_macro'])}; per-room {f3(m['precision_micro'])} / {f3(m['recall_micro'])}"
            value += (f"; {len(m['nan_maps'])} maps with no segment" if m["nan_maps"] else "") + (f" ({note})" if note else "")
            setting = path.split("/")[-2] + (f"; {self.sim_truth}" if data.startswith("wing") else "")
            kw = dict(tier=tier, data=data, scene=f"{len(names)} maps", system=label, setting=setting,
                      measure="precision / recall (ipa's computePrecisionRecall)", value=value)
            if role != "gate":
                self.rows.append(row(**kw, verdict=role))
                continue
            g = ipa_rooms.gate(scores, s)["primary (ipa *_macro)"]
            miss = [w for w, ok in (("precision", g["precision_ok"]), ("recall", g["recall_ok"])) if not ok]
            verdict = "pass" if g["pass"] else f"FAIL ({', '.join(miss)})"
            self.room_gates[(path, s)] = (g, verdict)
            self.rows.append(row(**kw, bar=f"pooled ≥ {f3(g['bar'][0])} / {f3(g['bar'][1])} (ipa morphological − 0.10)", verdict=verdict))

    def rooms(self) -> None:
        self.room_gates = {}
        cap = self.sim_cap()
        for path, data, tier, sets in self.ROOM_SETS:
            self.room_rows(path, data, tier, sets, cap if data.startswith("wing") else "")
        self.selection()
        self.sim_doors()
        self.room_checks()
        self.room_gates_lines()

    def room_gates_lines(self) -> None:
        for (path, s), (g, verdict) in self.room_gates.items():
            label = next(lab for p, _, _, sets in self.ROOM_SETS if p == path for k, lab, _ in sets if k == s)
            tier = next(t for p, _, t, _ in self.ROOM_SETS if p == path)
            self.gates.append(bold_fail(f"- **{tier}**, {label}: {verdict}, pooled {f3(g[s][0])} / {f3(g[s][1])} against "
                                        f"{f3(g['bar'][0])} / {f3(g['bar'][1])}."))

    def sim_cap(self) -> str:
        """Free-pixel scoring's recall cap on the sim set: the share of true room pixels that are free in the map."""
        maps = self.inp.json("runs/structure/sim-before/gt_check.json")["maps"]
        cap = sum(1 - m["white_not_free_share"] for m in maps.values()) / len(maps)
        return f"recall capped near {f3(cap)}: about {100 * cap:.0f} % of true room pixels are free floor"

    def selection(self) -> None:
        sel = self.inp.json("runs/structure/cubicasa-train/selection.json")
        for s, m in sel["methods"].items():
            self.rows.append(row(tier="S1 rooms, Amendment 7 (method choice on train plans)", data="CubiCasa5K", scene=f"{sel['plans']} train plans",
                                 system=f"ipa {s}", measure="objective: (pooled precision + pooled recall) / 2",
                                 value=f"{f3(m['objective'])} ({f3(m['precision'])} / {f3(m['recall'])})", bar=AMENDMENT_7_RULE,
                                 verdict="chosen" if s == sel["decision"] else "best objective" if s == sel["best"] else ""))

    # The full-sim comparison of the two room steps (RECON-IMPL; the engineering review's ruling): three columns over the same 9 sites.
    SIM_TABLES = (("1", "today's step's runs, published scorer", "runs/impl/sim-tables/1-before-published-scorer.json"),
                  ("2", "the same stored maps, fixed scorer", "runs/impl/sim-tables/2-before-fixed-scorer.json"),
                  ("3", "the held step's own runs, fixed scorer", "runs/impl/sim-tables/3-after-fixed-scorer.json"))
    # Each measure: its label and its figures, ("count", found key, of key) or ("stat", key, scale, digits).
    SIM_MEASURES = (
        ("room count right (sites)", (("count", "roomsCountCorrect", "sites"),)),
        ("room IoU", (("stat", "roomIouMean", 1, 3),)),
        ("interior doors (found of true)", (("count", "interiorDoorsFound", "interiorDoors"),)),
        ("entry door, closed (found of true; one per site)", (("count", "entryDoorsFound", "sites"),)),
        ("door centre error (cm)", (("stat", "doorCentreErrorM", 100, 1),)),
        ("wall RMSE / max (cm)", (("stat", "wallRmseM", 100, 1), ("stat", "wallMaxM", 100, 1))),
        ("wall RMS on lined faces (cm)", (("stat", "wallRmsLinedM", 100, 1),)),
        ("thickness error (cm)", (("stat", "thicknessErrorM", 100, 1),)),
        ("furniture P / R", (("stat", "furniturePrecision", 1, 3), ("stat", "furnitureRecall", 1, 3))),
        ("zones IoU: bed exit / bath door / apt exit", (("stat", "zoneIouBedExit", 1, 3), ("stat", "zoneIouBathroomDoor", 1, 3),
                                                        ("stat", "zoneIouApartmentExit", 1, 3))),
        ("care places error (cm): standing at bed / aid bedside / wait point",
         (("stat", "placeErrorM.standingAtBed", 100, 1), ("stat", "placeErrorM.aidBedside", 100, 1), ("stat", "placeErrorM.waitPoint", 100, 1))),
        ("free IoU / coverage / ATE (cm)", (("stat", "freeIou", 1, 3), ("stat", "floorCoverage", 1, 3), ("stat", "ateRmseM", 100, 1))),
    )
    # The doors of each column's own runs (sim_doors.py), and the rebuilds on the before maps that must agree with them per site.
    SIM_DOOR_TABLES = {"1": "runs/impl/sim-tables/before-runs-doors.json", "3": "runs/impl/sim-tables/after-runs-doors.json"}
    SIM_REBUILDS = {"1": "runs/impl/today-rebuild-on-before-9/table.json", "3": "runs/impl/held-rebuild-on-before-9/table.json"}

    @staticmethod
    def sim_figure(doc: dict, fig: tuple) -> str:
        summary, stats = doc["summary"], dict(doc["summary"]["stats"])
        if fig[0] == "count":
            return f"{summary[fig[1]]} of {summary[fig[2]]}"
        s = stats.get(fig[1])
        if not s:
            return "-"
        fmt = lambda x: f"{fig[2] * x:.{fig[3]}f}"  # noqa: E731
        spread = f" ({fmt(s['min'])}–{fmt(s['max'])})" if "min" in s and s["min"] != s["max"] else ""
        return fmt(s["mean"]) + spread + (f", n {s['n']}" if s.get("n", summary["sites"]) != summary["sites"] else "")

    @staticmethod
    def rebuild_agrees(runs: dict, rebuilt: dict) -> str:
        """Whether a rebuild on the before maps gives the runs' own outcomes per site (each door found or missed, false doors, rooms
        detected and below IoU 0.5), and how far its door centre errors and room IoUs are from the runs' own."""
        keys = ("falseDoorsAtLeast", "roomsTrue", "roomsDetected", "roomsBelow", "doorsMissed")
        same, centre, iou = True, 0.0, 0.0
        for site, a in runs["sites"].items():
            b = rebuilt["sites"][site]
            ids = lambda s: sorted(d["id"] for d in s["doorsFound"])  # noqa: E731
            same &= all(a[k] == b[k] for k in keys) and ids(a) == ids(b)
            err = {d["id"]: d["centreErrorM"] for d in b["doorsFound"]}
            centre = max([centre] + [abs(d["centreErrorM"] - err[d["id"]]) for d in a["doorsFound"] if d["id"] in err])
            iou = max([iou] + [abs(v - b["roomIou"].get(r, v)) for r, v in a["roomIou"].items()])
        return (f"{'agrees on' if same else 'DIFFERS on'} every door found or missed, false door and merged room"
                + (f" (its door centre errors within {1000 * centre:.1f} mm and room IoUs within {iou:.3f} of the runs')" if same else ""))

    @staticmethod
    def door_summary(t: dict) -> dict:
        sites = t["sites"].values()
        found = sum(len(s["doorsFound"]) for s in sites)
        return {"found": found, "true": found + sum(len(s["doorsMissed"]) for s in sites), "false": sum(s["falseDoorsAtLeast"] for s in sites),
                "below": sum(len(s["roomsBelow"]) for s in sites), "rooms": sum(s["roomsTrue"] for s in sites),
                "living": sum(any(r.split("/")[-1] == "living" for r in s["roomsBelow"]) for s in sites), "sites": len(t["sites"])}

    def sim_doors(self) -> None:
        """The full-sim comparison: one row per measure, the three columns side by side; the doors of each step's own runs folded in.
        Fails if the held step's runs' maps are not byte-identical to the before runs' on every site."""
        tables = self.sim_tables = {k: self.inp.json(p) for k, _, p in self.SIM_TABLES}
        sites = [s["site"] for s in tables["1"]["sites"]]
        differ = [s for s in sites if self.inp.sha(f"runs/impl/sim-before/{s}/map.pgm") != self.inp.sha(f"runs/impl/sim-after/{s}/map.pgm")]
        if differ or any([s["site"] for s in t["sites"]] != sites for t in tables.values()):
            raise ValueError(f"the after maps are not byte-identical to the before maps (or the sites differ): {differ}")
        self.sim_maps_same = len(sites)
        cols = "; ".join(f"({k}) {label}" for k, label, _ in self.SIM_TABLES)
        base = dict(tier="S1 full-sim comparison of the two room steps (sim apartments, furnished; full LiDAR data)", data="wing sim apartments",
                    scene=f"{len(sites)} sites", system="today's step (1, 2) and the held step (3)", setting=f"{cols}; {self.sim_truth}",
                    verdict="reported")
        for label, figs in self.SIM_MEASURES:
            value = "; ".join(f"({k}) " + " / ".join(self.sim_figure(tables[k], f) for f in figs) for k, *_ in self.SIM_TABLES)
            self.rows.append(row(**base, measure=label + (" (mean, min–max over the sites)" if any(f[0] == "stat" for f in figs) else ""), value=value))
        doors = {k: self.door_summary(self.inp.json(p)) for k, p in self.SIM_DOOR_TABLES.items()}
        agree = {k: self.rebuild_agrees(self.inp.json(self.SIM_DOOR_TABLES[k]), self.inp.json(p)) for k, p in self.SIM_REBUILDS.items()}
        d = lambda k: (f"{doors[k]['found']} of {doors[k]['true']}; {doors[k]['false']}; {doors[k]['below']} of {doors[k]['rooms']}; "  # noqa: E731
                       f"{doors[k]['living']} of {doors[k]['sites']}") if k in doors else "-"
        merged = self.inp.json(self.SIM_DOOR_TABLES["1"])["mergedIou"]
        self.rows.append(row(**{**base, "setting": base["setting"] + "; " + "; ".join(
            f"the rebuild on the before maps ({self.SIM_REBUILDS[k].split('/')[2]}) against ({k}): {text}" for k, text in agree.items())},
            measure=f"doors found / true, entry included; false doors (at least); true rooms below IoU {merged}; living room merged (sim_doors.py)",
            value="; ".join(f"({k}) {d(k)}" for k, *_ in self.SIM_TABLES)))
        self.sim_door_counts = {"today's step": tuple(doors["1"][x] for x in ("found", "true", "living", "sites")),
                                "held step (frozen morphological)": tuple(doors["3"][x] for x in ("found", "true", "living", "sites"))}
        self.sim_columns_equal(tables)

    def sim_compare_provenance(self) -> None:
        """The comparison's binaries and run records, in fixed wording; every hash read from SHA256SUMS and cross-checked
        against the run records that name it (the generator fails on a disagreement)."""
        inp, tables = self.inp, self.sim_tables
        sums = {d: dict(reversed(line.split()) for line in inp.text(f"runs/impl/{d}/SHA256SUMS").splitlines() if line.strip())
                for d in ("bin-before", "bin-final")}
        part2, after = inp.json("runs/impl/sim-before/runs-part2.json"), inp.json("runs/impl/sim-after/runs.json")
        rescore = inp.json("runs/impl/sim-before/rescore-rescore-final.json.json")
        rebuild = {k: inp.json(Path(p).parent / "rebuild.json") for k, p in self.SIM_REBUILDS.items()}
        checks = (("sim-before/runs-part2.json", part2["bin_sha256"], sums["bin-before"]["vigil_map_run"]),
                  ("sim-after/runs.json", after["bin_sha256"], sums["bin-final"]["vigil_map_run"]),
                  ("sim-before/rescore-rescore-final.json.json", rescore["bin_sha256"], sums["bin-final"]["vigil_map_rebuild"]),
                  ("today-rebuild-on-before-9/rebuild.json", rebuild["1"]["binSha256"], sums["bin-before"]["vigil_map_rebuild"]),
                  ("held-rebuild-on-before-9/rebuild.json", rebuild["3"]["binSha256"], sums["bin-final"]["vigil_map_rebuild"]))
        bad = [n for n, a, b in checks if a != b]
        part1 = re.findall(r"^(\S+): exit (\d+)", inp.text("runs/impl/sim-before/runs-part1.log"), re.M)
        statuses = [int(x) for _, x in part1] + [r["status"] for d in (part2, after, rescore) for r in d["runs"].values()]
        sites = [s["site"] for s in tables["1"]["sites"]]
        covered = sorted({s for s, _ in part1} | set(part2["runs"])) == sorted(sites) and sorted(after["runs"]) == sorted(sites)
        if bad or any(statuses) or not covered:
            raise ValueError(f"the sim comparison's records disagree: hashes {bad}, exit statuses {statuses}, sites covered {covered}")
        if 'cwd="/"' not in inp.text(CHECKOUT / "tools/recon/structure/sim_sites.py"):
            raise ValueError("sim_sites.py no longer runs its binaries from cwd /")
        commits = sorted({s["commit"] for t in tables.values() for s in t["sites"]})
        source = re.search(r"Built from commit (\w+) \(([^)]*)\)", inp.text("runs/impl/bin-before/SOURCE.txt"))
        log = "runs/impl/logs/build-final.log"
        text = inp.text(log)
        compiled = re.findall(r"Compiling \S+ \S+ \(([^)]*)\)", text)
        finished = re.search(r"Finished .* in ([0-9.]+s)", text)
        named = sorted({re.sub(r"/src/.*", "", p) for p in re.findall(r"--> (\S+?):\d", text)})
        impl = inp.sha("patches/impl-01.patch")
        h = lambda d, name: sums[d][name]  # noqa: E731
        self.prov.append(
            f"- **The full-sim comparison of the two room steps** (runs/impl/sim-tables). Commit \"{', '.join(commits)}\": sim_sites.py runs each "
            "binary from cwd \"/\"; cited by binary sha256, the same N-29 case as RECON-TSDF's sims; the regen-2 sims will carry clean "
            f"provenance. bin-before (runs/impl/bin-before/; SOURCE.txt: built from commit {source.group(1)}, {source.group(2)}): vigil_map_run "
            f"{h('bin-before', 'vigil_map_run')}, vigil_map_rebuild {h('bin-before', 'vigil_map_rebuild')}, vigil_map_scores "
            f"{h('bin-before', 'vigil_map_scores')}. bin-final (runs/impl/bin-final/, no SOURCE.txt; sim-after/runs.json's source reads "
            f"\"{after['source']}\"): vigil_map_run {h('bin-final', 'vigil_map_run')} (sim-after/runs.json), vigil_map_rebuild "
            f"{h('bin-final', 'vigil_map_rebuild')} (`--stored`, for column 2), vigil_map_scores {h('bin-final', 'vigil_map_scores')}. "
            f"runs/impl/logs/build-final.log (written {inp.mtime(log)}, file time) "
            + (f"compiles from {', '.join(sorted(set(compiled)))}" if compiled else "names no crate it compiles")
            + (f" (finished in {finished.group(1)})" if finished else "") + f"; the paths it names are {', '.join(named) or 'none'}. Its tree was "
            f"later exported as patches/impl-01.patch, sha256 {impl}: RECON-IMPL's statement, as is \"only two doc comments and one unit test "
            "changed between the build and the export\". The run records: sim-before/runs-part1.log (sites "
            f"{', '.join(s for s, _ in part1)}; it names no binary), sim-before/runs-part2.json (sites {', '.join(part2['runs'])}), "
            f"sim-after/runs.json ({len(after['runs'])} sites), sim-before/rescore-rescore-final.json.json ({len(rescore['runs'])} sites); every "
            f"exit status 0, and every hash above matches the run records that name it. The held step's runs' map.pgm are byte-identical to "
            f"the before runs' on all {self.sim_maps_same} sites.")

    def sim_columns_equal(self, tables: dict) -> None:
        """Whether columns 1 and 2 agree on every figure both report (summary counts and stats), from the files."""
        one, two = tables["1"]["summary"], tables["2"]["summary"]
        s1, s2 = dict(one["stats"]), dict(two["stats"])
        val = lambda summary, stats, k: stats.get(k, summary.get(k))  # noqa: E731
        structure = sorted({k for label, figs in self.SIM_MEASURES if not label.startswith("free IoU") for f in figs
                            for k in (f[1:3] if f[0] == "count" else f[1:2]) if k in s1 or k in one})
        s_diff = [k for k in structure if val(one, s1, k) != val(two, s2, k)]
        common = [k for k in s1 if s1[k] and s2.get(k)] + [k for k in one if k != "stats" and k in two]
        others = [k for k in common if k not in structure and val(one, s1, k) != val(two, s2, k)]
        missing = [k for k in s1 if s1[k] and not s2.get(k)]
        other = lambda k: f"{k} (mean {s1[k]['mean']:.5f} against {s2[k]['mean']:.5f})" if k in s1 else k  # noqa: E731
        self.sim_equal_line = (f"Columns (1) and (2) are {'equal' if not s_diff else 'NOT equal'} on every structure figure in those rows "
                               f"({len(structure) - len(s_diff)} of {len(structure)}" + (f"; they differ on {', '.join(s_diff)}" if s_diff else "") + ")"
                               + (f"; of the other figures both tables report, they differ only on {', '.join(other(k) for k in others)}" if others
                                  else "; they agree on every other figure both tables report")
                               + (f"; (2) reports no {', '.join(missing)}" if missing else "") + ".")

    CHECKS = (("runs/impl/morph_check/compare.json", "held step against ipa's compiled morphological (Amendment 8's recorded verdict)"),
              ("runs/impl/morph_readings/o_8conn_cells/compare.json", "reading: 8-connected, cell area (as built)"),
              ("runs/impl/morph_readings/i_4conn_cells/compare.json", "reading: 4-connected, cell area"),
              ("runs/impl/morph_readings/ii_8conn_contour/compare.json", "reading: 8-connected, contour area"),
              ("runs/impl/morph_readings/iii_4conn_contour/compare.json", "reading: 4-connected, contour area"),
              ("runs/impl/voronoi_check/compare.json", "Voronoi reimplementation against ipa's compiled Voronoi, run 0 (recorded verdict)"),
              ("runs/impl/voronoi_check_run1/compare.json", "Voronoi, run 1"),
              ("runs/impl/voronoi_check_run2/compare.json", "Voronoi, run 2"))

    def room_checks(self) -> None:
        self.checks = {}
        for path, label in self.CHECKS:
            doc = self.inp.maybe(path)
            if doc is None:
                ran = [p for p, _ in self.CHECKS if "voronoi" in p and p != path and self.checks.get(p)]
                if "run2" in path and ran and not self.checks[ran[-1]]["pass"]:
                    self.rows.append(row(tier="S1 room-step checks (ipa's 40 maps)", data="ipa maps", scene="40 maps", system=label,
                                         verdict="not spent: the ruling (Amendment 10's cap) stops the candidate when counted run 1 fails"))
                continue
            s = self.checks[path] = doc["summary"]
            t, mp, mr = s["tolerance"], s["means"]["precision_macro"], s["means"]["recall_macro"]
            self.rows.append(row(tier="S1 room-step checks (ipa's 40 maps)", data="ipa maps", scene=f"{s['maps']} maps", system=label,
                                 measure="maps within tolerance; mean label agreement; mean pooled P, R (ours / ipa)",
                                 value=f"{s['within']} of {s['maps']}; {f3(s['means']['agreement'])}; "
                                       f"{f3(mp['ours'])} / {f3(mp['ipa'])}, {f3(mr['ours'])} / {f3(mr['ipa'])}",
                                 bar=f"agreement ≥ {t['agreement_min']} and P, R within {t['pr_tol']} on every map; means within {t['mean_tol']}",
                                 verdict=word(s["pass"])))

    # ------------------------------------------------------------ S1 walls, doors, ceiling (Replica)

    S1_SETS = (("replica_handheld_keyframes.json", "handheld, keyframes"), ("replica_robot_rig_rendered.json", "robot rig, rendered"),
               ("replica_person_rig_rendered.json", "person rig, rendered"))

    def walls(self) -> None:
        bar = (f"wall RMSE ≤ {100 * score_structure.WALL_RMSE_MAX_M:.0f} cm; door recall ≥ {score_structure.DOOR_RECALL_MIN}; "
               f"ceiling ± {100 * score_structure.CEILING_TOL_M:.0f} cm, a bound never above")
        for fname, setting in self.S1_SETS:
            doc = self.inp.json(f"runs/structure/s1-replica/sets/{fname}")
            base = dict(tier="S1 walls, doors, ceiling", data="Replica", system="ours", setting=setting)
            for sc in doc["scenes"]:
                w, d, c = sc["walls"], sc["doors"], sc["ceiling"]
                ceiling = f"measured {f2(c['measured_m'])} m" if c["published"] == "measured" else f"at least {f2(c['lower_bound_m'])} m"
                wall = f"{f2(100 * w['rmse_m'])} cm" if w.get("rmse_m") is not None else "no wall faces"
                self.rows.append(row(**base, scene=sc["scene"], measure="wall RMSE; doors found / observed; ceiling against the truth",
                                     value=f"{wall}; {d['found']} / {d['observed']}; {ceiling} against {f2(c['true_m'])} m", verdict="see the set's row"))
            sv = doc["set_verdicts"]
            ws, ds, cs = sv["walls"], sv["doors"], sv["ceiling"]
            self.rows.append(row(**base, scene=f"{len(sv['scenes'])} scenes", measure="wall RMSE; door recall; ceiling", bar=bar,
                                 value=f"{f2(100 * ws['rmse_m'])} cm; {f3(ds['recall'])} ({ds['found']} of {ds['observed']}); {cs['scenes_checked']} checked",
                                 verdict=f"walls {word(ws['pass'])}, doors {word(ds['pass'])}, ceiling {word(cs['pass'])}"))
            self.gates.append(bold_fail(f"- **S1 walls, doors, ceiling** (Replica, {setting}): walls {word(ws['pass'])} "
                                        f"({f2(100 * ws['rmse_m'])} cm), doors {word(ds['pass'])} ({ds['found']} of {ds['observed']}), "
                                        f"ceiling {word(cs['pass'])} ({cs['scenes_checked']} scenes)."))

    # ------------------------------------------------------------ O1, R1, A2.2, the detector

    O1_SETS = (("runs/objects/o1/replica_handheld.json", "Replica", "handheld, keyframes"),
               ("runs/objects/o1/replica_robot.json", "Replica", "robot rig, rendered (A2.1)"),
               ("runs/objects/o1/replica_person.json", "Replica", "person rig, rendered"),
               ("runs/objects/o1/arkit_handheld_523.json", "ARKitScenes", "handheld, keyframes"))

    def o1_rows(self, path: str, data: str, setting: str) -> dict:
        doc = self.inp.json(path)
        ours = doc["ours"]
        failed = [kind for kind, g in ours["gate"].items() if g.get("gated") and g.get("pass") is False]
        for kind, k in ours["kinds"].items():
            if not k["gt"] and not k["detections"]:
                continue
            g = ours["gate"].get(kind, {})
            a, b = k["@0.25"], k["@0.5"]
            if g.get("gated"):
                bar, v = f"recall ≥ {g['need_recall']}, precision ≥ {g['need_precision']}", word(g["pass"])
            else:
                bar, v = "", g.get("why", "ungated (not a gated kind)")
            self.rows.append(row(tier="O1 objects", data=data, scene=f"{len(ours['scenes'])} scans", system="ours (size priors)",
                                 setting=f"{setting}; {kind}", measure="true / published; recall, precision, AP @ IoU 0.25 (AP @ 0.5)",
                                 value=f"{k['gt']} / {k['detections']}; {f3(a['recall'])}, {f3(a['precision'])}, {f3(a['ap'])} ({f3(b['ap'])})",
                                 bar=bar, verdict=v))
        gated = [kind for kind, g in ours["gate"].items() if g.get("gated")]
        self.gates.append(bold_fail(f"- **O1** ({data}, {setting}, {len(ours['scenes'])} scans): "
                                    + (f"FAIL on {', '.join(failed)}" if failed else "pass" if gated else "no kind gated (fewer than "
                                       f"{score_objects.MIN_GATED} true instances of each gated kind)")
                                    + (f" (gated: {', '.join(gated)})." if gated else ".")))
        return doc

    def objects(self) -> None:
        self.o1 = {path: self.o1_rows(path, data, setting) for path, data, setting in self.O1_SETS}
        self.r1()
        self.a2_2()
        self.detector()

    def r1(self) -> None:
        r1 = self.inp.json("runs/objects/o1/arkit_r1_handheld.json")
        self.r1_rooms = self.inp.json("runs/objects/o1/arkit_r1_handheld_rooms.json")
        scans = r1["scans"]
        called = lambda f: sum(1 for s in scans if f(s) and s["called"])  # noqa: E731
        self.r1_counts = (called(lambda s: s["bathroom"]), r1["bathroom_scans"])
        self.rows.append(row(tier="R1 room kinds", data="ARKitScenes", scene=f"{len(scans)} scans", system="ours (room kinds)",
                             setting="handheld, keyframes; a bathroom is a scan with a toilet or bathtub box",
                             measure="bathroom scans called a bathroom; other scans called one (hard negatives)",
                             value=f"{self.r1_counts[0]} of {r1['bathroom_scans']}; {called(lambda s: not s['bathroom'])} of {r1['other_scans']} "
                                   f"({called(lambda s: not s['bathroom'] and s['has_sink'])} of {r1['hard_negatives']})",
                             bar=f"≥ {pct(score_r1.TPR_MIN)} of bathroom scans, ≤ {pct(score_r1.FPR_MAX)} of the others", verdict=word(r1["pass"])))
        self.gates.append(bold_fail(f"- **R1** (ARKitScenes, handheld): {word(r1['pass'])}: {self.r1_counts[0]} of {r1['bathroom_scans']} "
                                    f"bathroom scans called a bathroom."))

    def a2_2(self) -> None:
        self.a22 = self.inp.json("runs/objects/a2_2/classify_truth_evalframe.json")["results"]
        for block, res in self.a22.items():
            named = "; ".join(f"{cls} {pct(n['share'])} of {n['boxes']}" for cls, n in res["named_correctly"].items() if n["boxes"])
            self.rows.append(row(tier="A2.2 size priors on true boxes", data="ARKitScenes" if block.split(": ")[-1].startswith("arkit") else "Replica",
                                 scene=f"{res['boxes']} boxes", system="ours (classify::classify)", setting=block,
                                 measure="true boxes the priors name correctly", value=named, verdict="reported"))

    DETECTOR = (("replica_vs_maskrcnn_native.json", "Replica", "native resolution, every 3rd keyframe (primary)", "rule"),
                ("arkit40_vs_maskrcnn_native.json", "ARKitScenes", "native resolution, every 3rd keyframe (primary)", "rule"),
                ("arkit10_vs_maskrcnn_800.json", "ARKitScenes", "800 px, every 3rd keyframe (scale check)", "rule"),
                ("arkit10_vs_maskrcnn_native.json", "ARKitScenes", "native resolution, the same 10 scans", "check"),
                ("pooled_vs_maskrcnn_native.json", "Replica + ARKitScenes", "pooled, native resolution", "reading not used"))

    def detector(self) -> None:
        self.triggers, self.det = [], {}
        for fname, data, setting, role in self.DETECTOR:
            doc = self.det[fname] = self.inp.json(f"runs/objects/o1/{fname}")
            for kind in score_objects.COMPARED:
                c, b = doc["compare"][kind], doc["baseline"]["kinds"][kind]
                if not c["gt"]:
                    continue
                a = b["@0.25"]
                if role == "rule" and c["triggers"]:
                    self.triggers.append((kind, fname, setting, c, b))
                verdict = role if role == "reading not used" else ("triggers" if c["triggers"] else "does not trigger") + (" (check)" if role == "check" else "")
                self.rows.append(row(tier="O1 detector comparison", data=data, scene=f"{len(doc['baseline']['scenes'])} scans",
                                     system="Mask R-CNN R50-FPN 3x (COCO) against ours", setting=f"{setting}; {kind}",
                                     measure="baseline AP @ 0.25 (precision, recall; AP @ 0.5; boxes) against ours",
                                     value=f"{f3(a['ap'])} ({f2(a['precision'])}, {f2(a['recall'])}; {f3(b['@0.5']['ap'])}; {b['detections']}) "
                                           f"against {f3(c['ours_ap'])}; {c['gt']} true",
                                     bar=f"triggers if the baseline's AP exceeds ours by {score_objects.AP_MARGIN} or more", verdict=verdict))

    # ------------------------------------------------------------ the sensor gap, the ARKitScenes robot rig

    def gap(self) -> None:
        for seq in SCENES["replica-renders"]:
            for rig in ("robot", "person"):
                d = f"runs/rig/replica-renders/{seq}/{rig}/run"
                base = dict(tier="Sensor gap (a measurement, not a gate)", data="Replica", scene=seq, system="ours")
                if not self.inp.exists(f"{d}/gap.json"):
                    self.rows.append(row(**base, setting=f"{rig} rig", verdict="not run yet"))
                    continue
                g = next(iter(self.inp.json(f"{d}/gap.json")["reconstructions"].values()))
                o = self.inp.json(f"{d}/ours_run.json")
                ceiling = f"measured {f2(o['ceilingHeightM'])} m" if o.get("ceilingHeightM") is not None else f"bounded: at least {f2(o['ceilingLowerBoundM'])} m"
                bands = ", ".join(f3(v) for v in g["bands"].values())
                self.rows.append(row(**base, setting=f"{rig} rig, {o['framesUsed']} frames",
                                     measure=f"completion < 5 cm within 3 m: all; by band {', '.join(g['bands'])} m; ceiling",
                                     value=f"{f3(g['completionRatio5cm'])}; {bands}; {ceiling}", verdict="measured"))

    def arkit_robot(self) -> None:
        self.arkit_robot_docs = {}
        for what, pattern in ARKIT_ROBOT.items():
            found = self.inp.glob(pattern)
            if not found:
                self.rows.append(row(tier=f"{what}, ARKitScenes robot rig (A2.1)", data="ARKitScenes", scene="Validation scans",
                                     system="ours", setting="robot rig, rendered from each scan's ARKit mesh", verdict="running (scored files to come from RECON-STRUCTURE's check (e) and RECON-EVAL's O1/R1 robot-rig scoring)"))
                continue
            if what == "O1":
                self.arkit_robot_docs[what] = [self.o1_rows(self.inp.rel(p), "ARKitScenes", "robot rig, rendered (A2.1)") for p in found]
                continue
            self.arkit_robot_docs[what] = docs = [self.inp.json(p) for p in found]
            for p, doc in zip(found, docs):
                # R1 files carry score_r1's own verdict; any other scored file is shown by its label and pass flag.
                self.rows.append(row(tier=f"{what}, ARKitScenes robot rig (A2.1)", data="ARKitScenes", scene=self.inp.rel(p), system="ours",
                                     setting="robot rig, rendered", value=doc.get("label", ""),
                                     verdict=word(doc["pass"]) if "pass" in doc else "reported (no gate in the file)"))

    # ------------------------------------------------------------ answers

    def answer_lines(self) -> None:
        arkit = self.o1["runs/objects/o1/arkit_handheld_523.json"]["ours"]
        k = arkit["kinds"]
        named = self.a22["arkitscenes, room None"]["named_correctly"]
        sinks = "no sinks" if not named["sink"]["share"] else f"{pct(named['sink']['share'])} of sinks"
        n_called, n_bath = self.r1_counts
        st = self.r1_rooms["structure"]
        lo, hi = score_r1.SMALL_ROOM_M2
        top = self.a22["UNGATED top above floor: arkitscenes, room None"]["named_correctly"]["sink"]
        det = self.trigger_kinds()
        ours = and_list(sorted({zero(c["ours_ap"]) for c, _ in det.values()}))
        aps = and_list([f3(b["@0.25"]["ap"]) for _, b in det.values()])
        gts = and_list([str(c["gt"]) for c, _ in det.values()])
        pmax = max(b["@0.25"]["precision"] for _, b in det.values())
        plant = self.o1["runs/objects/o1/replica_handheld.json"]["ours"]
        pk, pg = plant["kinds"]["Plant"], plant["gate"]["Plant"]
        truth = [i for sc in SCENES["replica-renders"] for i in self.inp.json(f"runs/structure/replica/{sc}/gt/gt.json")["instances"] if i["kind"] == "Plant"]
        wide = [i for i in truth if max(i["box"]["size"]) > PLANT_MAX_SIDE_M]
        lowest = min(i["box"]["z"][0] for i in truth)
        lidar = self.inp.json("runs/rig/rig.json")["lidar_height_m"]
        standing = sum(i["box"]["z"][0] <= lidar for i in truth)  # a box that reaches down to the C1's plane
        floor = "none" if not standing else str(standing)
        wide_txt = f"{len(wide)} of the {len(truth)} are" if wide else f"none of the {len(truth)} is"
        self.answers += [
            f"- On ARKitScenes, {len(arkit['scenes'])} real homes scanned handheld, the onboarding map (Phase-1 product, handheld iPad depth "
            f"through the product's depth band) found {k['Toilet']['@0.25']['tp']} of {k['Toilet']['gt']} toilets and "
            f"{k['Sink']['@0.25']['tp']} of {k['Sink']['gt']} sinks at IoU 0.25, and called {'none' if not n_called else n_called} of "
            f"{n_bath} bathroom scans a bathroom. Given the true boxes, its size priors name {100 * named['toilet']['share']:.0f} % of "
            f"toilets and {sinks}. The robot-rig rows, which feed it the robot's own LiDAR, follow."
            + (" (They are still running: no scored file yet.)" if not self.arkit_robot_docs else ""),
            f"- {st['maps_by_room_count']['0']} of {st['maps']} maps have no room, and {st['maps_with_a_room_2_6_m2']} a room of "
            f"{lo:g}–{hi:g} m².",
            f"- A sink's box is the basin alone: median {f2(named['sink']['size_p10_p50_p90_m']['height'][1])} m tall. Read from the floor "
            f"to the basin's top instead (ungated), the median is {f2(top['size_p10_p50_p90_m']['height'][1])} m and the priors name "
            f"{pct(top['share'])} of {top['boxes']} sinks.",
            f"- On the pre-registered comparison, an appearance detector (Mask R-CNN, COCO weights) finds toilets, sinks and plants that the "
            f"map does not (AP at IoU 0.25: {aps} against {ours}), on only {gts} true instances and at precision "
            f"≤ {f2(pmax)}. Using one would mean the robot's colour camera stream in residents' homes, which is the user's privacy "
            f"decision. Until then the product relies on installer labelling at commissioning.",
            f"- Plants (ungated; Replica's indoor-plant, handheld): the map found {pk['@0.25']['tp']} of {pk['gt']} (recall "
            f"{f2(pg['recall'])}; precision {f2(pg['precision'])} over its {pk['detections']} plant boxes). The size prior misses a plant "
            f"wider than {PLANT_MAX_SIDE_M} m (classify.rs:44), and {wide_txt} (widest {f2(max(max(i['box']['size']) for i in truth))} m). "
            f"It also misses foliage the C1's {f2(lidar)} m plane does not cut, and {floor} of the {len(truth)} "
            f"{'stands' if standing <= 1 else 'stand'} on the floor (the lowest box starts {f2(lowest)} m up). Plant stays ungated.",
        ]

    def trigger_kinds(self) -> dict:
        """Each triggering kind's (compare, baseline) block, in score_objects' order (Toilet, Sink, Plant)."""
        kinds = {kind: (c, b) for kind, _, _, c, b in self.triggers}
        return {k: kinds[k] for k in score_objects.COMPARED if k in kinds}

    def detector_rule_lines(self) -> list[str]:
        if not self.triggers:
            return [f"- **O1's consequence rule** (the baseline's AP at 0.25 exceeding ours by {score_objects.AP_MARGIN} or more on Toilet, "
                    "Sink or Plant, on either reading): does not trigger; the product keeps its size priors, with these numbers as their evidence."]
        where = {kind: "Replica native" if f.startswith("replica") else "800 px" if "800" in f else "native" for kind, f, *_ in self.triggers}
        kinds = self.trigger_kinds()
        trig = and_list([f"**{k}** ({where[k]}, {f3(c['baseline_ap'])}" + (f" against {zero(c['ours_ap'])})" if i == 0 else ")")
                         for i, (k, (c, _)) in enumerate(kinds.items())])
        plural = {"Toilet": "toilets", "Sink": "sinks", "Plant": "plants"}
        same = self.det["arkit10_vs_maskrcnn_native.json"]["compare"]
        at800 = [k for k in kinds if where[k] == "800 px"]
        tail = "so the trigger comes from the 800 px input" if not any(same[k]["triggers"] for k in at800) else "and it triggers there too"
        rest = and_list([str(c["gt"]) + " " + plural[k] for k, (c, _) in kinds.items()])
        pmax = f2(max(b["@0.25"]["precision"] for *_, b in self.triggers))
        ap5 = ", ".join(k + " " + format(b["@0.5"]["ap"], ".2g") for k, (_, b) in kinds.items())
        native = and_list([k + " " + f3(same[k]["baseline_ap"]) for k in at800])
        return [
            f"- **O1's consequence rule** (the baseline's AP at 0.25 exceeding ours by {score_objects.AP_MARGIN} or more on Toilet, Sink or "
            f"Plant, on either reading): it triggers on {trig}. Beside it:",
            f"  1. the triggering rows rest on {rest}; one true positive moves AP a lot;",
            f"  2. the baseline's precision at IoU 0.25 is at most {pmax} in every triggering row;",
            f"  3. AP at 0.5 is small: {ap5};",
            f"  4. on the same 10 scans at native resolution the baseline gives {native}, {tail}.",
            "- Detectron2 zoo weights are CC BY-SA 3.0 (share-alike's effect on shipping derived weights to be checked); Ultralytics YOLO is "
            "excluded (AGPL-3.0).",
        ]

    # ------------------------------------------------------------ tsdf-01 on the sim sites (beside G1's gain)

    SIM_TSDF = (("furnitureKindAccuracy", "kind accuracy", f3, 1), ("furnitureHeightErrorM", "furniture height error (cm)", lambda x: f"{x:.1f}", 100),
                ("tsdfWallRmsM", "TSDF wall RMS (cm)", lambda x: f"{x:.1f}", 100))
    TIMING = (("tsdf-work/logs/timing3.log", "tsdf-work/logs/timing4.log"))
    TIMING_LINE = re.compile(r"tsdf integrate: (.+?), 5 passes: ([0-9.]+) ms CPU per frame")

    def tsdf_timing(self) -> dict:
        """{case: {"before"|"after": [ms CPU per frame, ...]}} from the timing logs' "ms CPU per frame" lines (thread CPU time);
        each line's phase is its own "beforeN"/"afterN" prefix or the header line above it."""
        out: dict = {}
        for path in self.TIMING:
            phase = None
            for line in self.inp.text(path).splitlines():
                head = re.match(r"(before|after)\d* run \d+:", line)
                phase = head.group(1) if head else phase
                m = self.TIMING_LINE.search(line)
                if m:
                    case = m.group(1).split(" into ")[0].split(", ")[0]
                    out.setdefault(case, {}).setdefault(phase, []).append(float(m.group(2)))
        return out

    def sim_tsdf(self) -> None:
        """tsdf-01 before → after on the sim sites (tsdf-work): the summary means, each site's ceiling bound, and per item the
        published height (the sites' structureFile), paired by site and true item. The engineering review's ruling of 2026-11-15
        (tsdf-01 stays: the ceiling gain beside the furniture cost) is checked against these files."""
        docs = {ph: self.inp.json(f"tsdf-work/runs/{ph}-scores.json") for ph in ("before", "after")}
        stats = {ph: dict(d["summary"]["stats"]) for ph, d in docs.items()}
        structure = {ph: {s["site"]: self.inp.json(f"tsdf-work/runs/{ph}/{s['site']}/{d['structureFile']}") for s in d["sites"]}
                     for ph, d in docs.items()}
        holds = {ph: [st["quality"]["ceiling"]["boundHolds"] for st in sites.values()] for ph, sites in structure.items()}
        pairs = []
        for site, st in structure["before"].items():
            before = {f["trueId"]: f for f in st["furniture"]}
            after = {f["trueId"]: f for f in structure["after"][site]["furniture"]}
            if set(before) != set(after):
                raise ValueError(f"tsdf-work {site}: the furniture items differ before and after tsdf-01")
            pairs += [(before[k]["heightErrorM"], after[k]["heightErrorM"]) for k in before
                      if before[k].get("heightErrorM") is not None and after[k].get("heightErrorM") is not None]
        lower, higher = sum(a < b for b, a in pairs), sum(a > b for b, a in pairs)
        mean = {ph: {key: scale * stats[ph][key]["mean"] for key, _, _, scale in self.SIM_TSDF} for ph in docs}
        if not (sum(holds["after"]) > sum(holds["before"]) and mean["after"]["furnitureKindAccuracy"] < mean["before"]["furnitureKindAccuracy"]
                and mean["after"]["furnitureHeightErrorM"] > mean["before"]["furnitureHeightErrorM"] and lower > higher):
            raise ValueError("tsdf-work: the files contradict the ruling's ceiling gain and furniture cost")
        sums = dict(reversed(line.split()) for line in self.inp.text("tsdf-work/bin/SHA256SUMS").splitlines() if line.strip())
        self.sim_tsdf_bins = {ph: sums[f"tsdf-work/bin/vigil_map_run-{ph}"] for ph in docs}
        self.sim_tsdf_commits = sorted({s["commit"] for d in docs.values() for s in d["sites"]})
        fmt = {key: (label, f) for key, label, f, _ in self.SIM_TSDF}
        self.sim_ceiling = f"the lower bound holds on {sum(holds['after'])} of {len(holds['after'])} sites, against {sum(holds['before'])} of {len(holds['before'])}"
        self.sim_furniture = (f"kind accuracy {fmt['furnitureKindAccuracy'][1](mean['before']['furnitureKindAccuracy'])} → "
                              f"{fmt['furnitureKindAccuracy'][1](mean['after']['furnitureKindAccuracy'])}, height error "
                              f"{fmt['furnitureHeightErrorM'][1](mean['before']['furnitureHeightErrorM'])} → "
                              f"{fmt['furnitureHeightErrorM'][1](mean['after']['furnitureHeightErrorM'])} cm, and {lower} of {len(pairs)} items lower")
        wall = f"TSDF wall RMS {fmt['tsdfWallRmsM'][1](mean['before']['tsdfWallRmsM'])} → {fmt['tsdfWallRmsM'][1](mean['after']['tsdfWallRmsM'])} cm"
        self.rows.append(row(tier="TSDF on the sim sites (tsdf-01's cost)", data="wing sim apartments", scene=f"{len(holds['after'])} sites",
                             system="ours (vigil_map_run)", setting="before → after tsdf-01, means over the sites; items paired by site and true item",
                             measure="ceiling lower bound holds; kind accuracy, furniture height error, items whose published height is lower; "
                                     "TSDF wall RMS",
                             value=f"{self.sim_ceiling}; {self.sim_furniture}; {wall}",
                             verdict="tsdf-01 stays (engineering review's ruling, 2026-11-15)"))

    SIM_ROUNDS = (("before", "tsdf-work/runs/before-scores.json", "tsdf-work/runs/before"),
                  ("tsdf-01", "tsdf-work/runs/after-scores.json", "tsdf-work/runs/after"),
                  ("tsdf-02", "runs-tsdf02-sims/scores.json", "runs-tsdf02-sims"),
                  ("C1", "runs-c1check/sims-9230d11d/scores.json", "runs-c1check/sims-9230d11d"))

    def sim_rounds(self) -> None:
        """The sim sites through Amendment 12 (reported, ungated; the third addendum's product costs): before → tsdf-01 → tsdf-02 → C1,
        the summary means, each site's ceiling bound, and every item whose height is scored in some phases and not in others."""
        have = [(ph, s, d) for ph, s, d in self.SIM_ROUNDS if self.inp.exists(s)]
        docs = {ph: self.inp.json(s) for ph, s, _ in have}
        structure = {ph: {x["site"]: self.inp.json(f"{d}/{x['site']}/{docs[ph]['structureFile']}") for x in docs[ph]["sites"]} for ph, _, d in have}
        holds = {ph: sum(st["quality"]["ceiling"]["boundHolds"] for st in sites.values()) for ph, sites in structure.items()}
        mean = {ph: {key: scale * dict(docs[ph]["summary"]["stats"])[key]["mean"] for key, _, _, scale in self.SIM_TSDF} for ph in docs}
        chain = lambda f: " → ".join(f(ph) for ph in docs)  # noqa: E731
        fmt = {key: f for key, _, f, _ in self.SIM_TSDF}
        unpaired = []
        sites = sorted(set.intersection(*(set(s) for s in structure.values())))
        for site in sites:
            items = [{f["trueId"]: f for f in structure[ph][site]["furniture"]} for ph in docs]
            for tid in sorted(set().union(*items)):
                hs = [it.get(tid, {}).get("heightErrorM") for it in items]
                if any(h is None for h in hs) and any(h is not None for h in hs):
                    unpaired.append(f"{site} {tid}: " + " → ".join(
                        "absent" if tid not in it else f"{it[tid].get('detectedKind')}, "
                        + ("no height" if it[tid].get("heightErrorM") is None else f"{it[tid]['heightErrorM']:+.3f} m") for it in items))
        n = len(next(iter(structure.values())))
        self.rows.append(row(tier="TSDF on the sim sites (Amendment 12's product costs)", data="wing sim apartments", scene=f"{n} sites",
                             system="ours (vigil_map_run)", setting=" → ".join(docs) + ", means over the sites",
                             measure="ceiling lower bound holds; kind accuracy; furniture height error (cm); TSDF wall RMS (cm)",
                             value=f"{chain(lambda ph: str(holds[ph]))} of {n}; {chain(lambda ph: fmt['furnitureKindAccuracy'](mean[ph]['furnitureKindAccuracy']))}; "
                                   f"{chain(lambda ph: fmt['furnitureHeightErrorM'](mean[ph]['furnitureHeightErrorM']))}; "
                                   f"{chain(lambda ph: fmt['tsdfWallRmsM'](mean[ph]['tsdfWallRmsM']))}"
                                   + (f"; items scored in some phases only: {'; '.join(unpaired)}" if unpaired else ""),
                             verdict="ungated (reported beside G1)"))

    # ------------------------------------------------------------ method limits

    SWEEPS = (("runs/structure/small-rooms/v2-new-step/sweep.json", "held step"), ("runs/structure/small-rooms/v2-old-step/sweep.json", "old step"))

    def method_limits(self) -> None:
        sweeps = [(self.inp.json(p), label) for p, label in self.SWEEPS]
        index = [{(s["neighbour"], s["door"], s["depth"]): s for s in doc["summary"].values()} for doc, _ in sweeps]
        keys = list(index[0])
        neighbours, doors, depths = (list(dict.fromkeys(k[i] for k in keys)) for i in range(3))
        widths = sorted({w for s in sweeps[0][0]["summary"].values() for w in s["widthsTried"]})
        sep = ", ".join(f"the {label} separates {sum(p['outcome'] == 'separate' for p in doc['plans'])} of {len(doc['plans'])}" for doc, label in sweeps)
        cell = lambda s: "never" if s["separatedFromWidthOn"] is None else f"{s['separatedFromWidthOn']:.1f}"  # noqa: E731
        self.limits += [
            f"**The small-room sweep** (synthetic two-room plans at {sweeps[0][0]['resM']} m; {sep}). Per neighbour, door and depth: the "
            f"narrowest width (m) from which every wider room separates, {' / '.join(label for _, label in sweeps)} ('never': no width up "
            f"to {widths[-1]} m).",
            "",
            "| neighbour | depth m | " + " | ".join(f"door {d:.2f} m" for d in doors) + " |",
            "|---|---|" + "---|" * len(doors),
            *(f"| {nb} | {dp:.1f} | " + " | ".join(" / ".join(cell(ix[(nb, dr, dp)]) for ix in index) for dr in doors) + " |"
              for nb in neighbours for dp in sorted(depths)),
            "",
        ]
        self.adm(sweeps, index, neighbours, doors, sorted(depths))
        self.living_room()

    ADM_OUTCOMES = ("separates", "between", "merges", "not swept")

    @staticmethod
    def adm_outcome(ix: dict, nb: str, door: float, width: float, depth: float, depths: list) -> str:
        """Against the limit (the narrowest width from which every wider room separates) of the swept plans that bracket the
        room's depth: separates at both, between (at one), merges at both; not swept where a bracketing plan never tried that
        width (a door too wide for it) or the room is shallower than every swept depth. "merges" is checked against the sweep:
        the plan merged every room up to that width (no narrower one separated, none unlabelled), or this raises."""
        lo = [d for d in depths if d <= depth + 1e-9]
        if not lo:
            return "not swept"
        entries = [ix[(nb, door, d)] for d in {lo[-1]} | set([d for d in depths if d >= depth - 1e-9][:1])]
        if any(not e["widthsTried"][0] - 1e-9 <= width <= e["widthsTried"][-1] + 1e-9 for e in entries):
            return "not swept"
        ok = [e["separatedFromWidthOn"] is not None and width + 1e-9 >= e["separatedFromWidthOn"] for e in entries]
        for e, sep in zip(entries, ok):
            other = sum(n for k, n in e["outcomes"].items() if k not in ("separate", "merged"))
            if not sep and (other or (e["smallestSeparated"] is not None and e["smallestSeparated"] <= width + 1e-9)):
                raise ValueError(f"the sweep does not show a {width} m room merging ({nb}, door {door}, depth {e['depth']})")
        return "separates" if all(ok) else "merges" if not any(ok) else "between"

    def adm(self, sweeps, index, neighbours, doors, depths) -> None:
        ref = self.inp.json("runs/references/uk_adm_wc_sizes.json")
        n_cases = len(neighbours) * len(doors)
        lines = ["| room (Approved Document M) | width × length mm | door in the | sweep width × depth m | "
                 + " | ".join(f"{label}: {' / '.join(self.ADM_OUTCOMES)}, of {n_cases}" for _, label in sweeps) + " |",
                 "|---|---|---|---|" + "---|" * len(sweeps)]
        separates = {label: [] for _, label in sweeps}
        outcomes = {}
        for room in ref["rooms"]:
            short, long_ = sorted((room["widthMm"] / 1000, room["lengthMm"] / 1000))
            for wall, (w, d) in (("short wall", (short, long_)), ("long wall", (long_, short))):
                cells = []
                for (_, label), ix in zip(sweeps, index):
                    out = outcomes[(room["room"], wall, label)] = [self.adm_outcome(ix, nb, dr, w, d, depths) for nb in neighbours for dr in doors]
                    cells.append(" / ".join(str(out.count(o)) for o in self.ADM_OUTCOMES))
                    if out.count("separates") == len(out):
                        separates[label].append(f"{room['where']} ({wall})")
                lines.append(f"| {room['room']}, {room['where']} | {room['widthMm']} × {room['lengthMm']} | {wall} | {w:.2f} × {d:.2f} | "
                             + " | ".join(cells) + " |")
        self.limits += [
            f"**Approved Document M rooms against the sweep** (runs/references/uk_adm_wc_sizes.json: {len(ref['rooms'])} WC sizes). Each room is "
            "mapped to the sweep plans with the same width (along the door's wall), depth and door side; the reference records no door side, "
            "so both are shown. A room separates where it is at least as wide as the narrowest width from which every wider room separates, "
            "and merges where it is narrower (the sweep merged every room up to that width); a room between two swept depths separates only "
            f"where both bracketing depths separate it (between: one of them). Counted over the {len(neighbours)} neighbours × {len(doors)} "
            "door widths.",
            "",
            *lines,
            "",
            *(f"- The {label} separates beside every neighbour at every door: {', '.join(v) or 'none'}." for label, v in separates.items()),
            self.adm_today(ref, sweeps, outcomes, n_cases),
            "",
        ]

    def adm_today(self, ref: dict, sweeps: list, outcomes: dict, n_cases: int) -> str:
        """The fixed sentence on today's step (the sweep's old step) and the M4(1) frontal-access WC; raises if the sweep
        does not show it merging in every door-on-short-wall case."""
        doc, label = next((doc, label) for doc, label in sweeps if label == "old step")
        room = next(r for r in ref["rooms"] if "frontal access" in r["room"])
        out = outcomes[(room["room"], "short wall", label)]
        if out.count("merges") != n_cases:
            raise ValueError(f"the sweep does not show the {room['room']} merging in every door-on-short-wall case")
        category = re.search(r"\((M4\(\d\))\)", room["where"]).group(1)
        commit = re.search(r"\((\w+)\)", doc["step"])
        return (f"- On today's step (the sweep's old step{', ' + commit.group(1) if commit else ''}), which the product keeps, the {category} "
                f"frontal-access WC ({room['widthMm']} × "
                f"{room['lengthMm']} mm) merges with its neighbour in all {n_cases} door-on-short-wall cases, so installer room confirmation "
                "(#156) is not optional for accessible bathrooms.")

    def living_room(self) -> None:
        proxy = self.inp.json("runs/impl/carehome-c1/held/held.json")["fixtures"]
        found = sum("living" in f["found"] for f in proxy.values())
        held = self.sim_door_counts["held step (frozen morphological)"]
        today = self.sim_door_counts["today's step"]
        self.limits.append(f"**The living-room merge on the night site.** On the C1 proxy runs (runs/impl/carehome-c1/held/held.json) the held "
                           f"step found the living-room door in {found} of {len(proxy)} runs; with full LiDAR data it merged the living room on "
                           f"{held[2]} of {held[3]} sites (today's step: {today[2]} of {today[3]}; the doors and rooms rows above).")

    # ------------------------------------------------------------ findings and decisions

    RANK = {"FAIL": 0, "not evaluable": 1, "pass": 2}

    @classmethod
    def rank(cls, status: str) -> int:
        return next(v for k, v in cls.RANK.items() if status.startswith(k))

    def both_commits(self) -> tuple[int, int]:
        """(rows run at both commits, rows where tsdf-01's G1/G2 verdict is better); raises if any is worse (the ruling's comparison)."""
        pairs = []
        for key in self.geo["new"]:
            status = g1_status if key[2] == "gt" else g2_status
            a, b = status(self.geo["old"].get(key)), status(self.geo["new"].get(key))
            if a and b:
                pairs.append((f"{key[1]} {key[2]}/{key[3]}", a, b))
        worse = [n for n, a, b in pairs if self.rank(b) < self.rank(a)]
        better = sum(self.rank(b) > self.rank(a) for _, a, b in pairs)
        if worse or not better:
            raise ValueError(f"the files contradict 'tsdf-01 is the better by G1's and G2's verdicts': worse on {worse}")
        return len(pairs), better

    def every_frame_failures(self) -> list[str]:
        """tsdf-01's failing every-frame rows, per dataset: each failing check with its value against the bar."""
        out = []
        for ds, scenes in SCENES.items():
            parts = []
            for seq in scenes:
                r = self.geo["new"].get((ds, seq, "gt", "all"))
                if not r or r.get("g1Pass") is not False:
                    continue
                o, b, c = r["ours"], r["open3d"], r["g1Checks"]
                checks = {"accuracy": f"accuracy {f2(o['accuracyCm'])} against ≤ {f2(b['accuracyCm'] + run.G1_CM_MARGIN)} cm",
                          "completion": f"completion {f2(o['completionCm'])} against ≤ {f2(b['completionCm'] + run.G1_CM_MARGIN)} cm",
                          "F": f"F {f3(o['fscore5cm'])} against ≥ {f3(b['fscore5cm'] - run.G1_F_MARGIN)}"}
                parts.append(f"{seq} ({', '.join(t for k, t in checks.items() if not c[k])})")
            if parts:
                old_ran = any(self.geo["old"].get((ds, s, "gt", "all")) for s in scenes)
                ruling = "" if old_ran else "; the old integrator's rows there were not run, so tsdf-01 stands alone against the bar"
                out.append(f"At every frame on {DATA[ds]}, tsdf-01 fails G1 on {and_list(parts)}{ruling}")
        return out

    def geometry_findings(self) -> None:
        rep = SCENES["replica-renders"]
        kf = {k: [self.geo[k].get(("replica-renders", s, "gt", "keyframes")) for s in rep] for k, *_ in self.runs}
        get = lambda k, key: [r["ours"][key] for r in kf[k] if r]  # noqa: E731
        passed = sum(1 for r in kf["new"] if r and r.get("g1Pass") is True)
        verdict = {(k, v): counts(self.g1[(k, v)]) for k, *_ in self.runs for v, _ in VARIANTS}
        if not (verdict[("old", "keyframes")][0] == "FAIL" and verdict[("new", "keyframes")][0] != "FAIL" and verdict[("new", "all")][0] == "FAIL"):
            raise ValueError("the files contradict the ruling: the old integrator fails at the keyframes, tsdf-01 passes there and fails at every frame")
        n_both, n_better = self.both_commits()
        kt = {k: self.geo[k].get(("icl", seq, "gt", "keyframes")) for k, *_ in self.runs for seq in ("lr_kt2",)}
        k1 = {k: self.geo[k][("icl", "lr_kt1", "gt", "keyframes")]["ours"] for k, *_ in self.runs}
        mesh_min = self.inp.constant("code/crates/vigil-mapping-lab/src/run.rs", "MESH_MIN_WEIGHT")
        surface_min = self.inp.constant("code/crates/vigil-mapping/src/sitemap.rs", "SURFACE_MIN_WEIGHT")
        for log in ("tsdf-work/logs/build-release-before.log", "tsdf-work/logs/build-release-after2.log"):
            if "/wt-tsdf/code/crates/vigil-mapping)" not in self.inp.text(log):
                raise ValueError(f"{log} does not compile vigil-mapping from wt-tsdf")
        self.findings += [
            "**TSDF fusion (G1, G2).**",
            f"- G1 by integrator. The old one fails at the keyframes ({verdict[('old', 'keyframes')][1]}). tsdf-01 passes at "
            f"the keyframes ({verdict[('new', 'keyframes')][1]}) and fails at every frame ({verdict[('new', 'all')][1]}). "
            + " ".join(f"At {LABEL[k]}: at the keyframes {verdict[(k, 'keyframes')][1]}; at every frame {verdict[(k, 'all')][1]}."
                       for k in ROUNDS if (k, "all") in verdict and self.geo.get(k)),
            *(f"- {line}." for line in self.every_frame_failures()),
            f"- The pre-registered consequence (the product keeps its integrator only on a pass): " + (
                f"after the two rounds of {self.amendment_12} the product's integrator is {LABEL['r2']}, which "
                f"{self.g1_verdicts.get('r2', '')} and is kept (the engineering review's ruling of 2026-11-16). tsdf-01 and then tsdf-02 were each "
                "kept pending the next pre-registered step." if str(self.g1_verdicts.get("r2", "")).startswith("passes") else
                f"the product's integrator **fails G1, kept pending the pre-registered fix** ({self.amendment_12})."),
            f"- Of the two failing integrators, tsdf-01 is the better by G1's and G2's verdicts on every row run at both commits ({n_both} rows: "
            f"{n_better} better, {n_both - n_better} the same verdict). The absolute costs stay visible: on Replica at the keyframes, under the "
            f"unchanged mesh rule (MESH_MIN_WEIGHT = {mesh_min:g}, recorded in the pre-registration section 1 since 3b4475a), F "
            f"{span(get('old', 'fscore5cm'), f3)} → {span(get('new', 'fscore5cm'), f3)} and completion {span(get('old', 'completionCm'))} → "
            f"{span(get('new', 'completionCm'))} cm, next to the accuracy gain ({span(get('old', 'accuracyCm'))} → {span(get('new', 'accuracyCm'))} "
            f"cm; G1 passes on its relative rule on {passed} of {len(rep)} Replica scenes); lr_kt2's keyframe F "
            f"{f3(kt['old']['ours']['fscore5cm'])} → {f3(kt['new']['ours']['fscore5cm'])}; lr_kt1's own row (completion "
            f"{f2(k1['old']['completionCm'])} → {f2(k1['new']['completionCm'])} cm, F {f3(k1['old']['fscore5cm'])} → {f3(k1['new']['fscore5cm'])}).",
            "- tsdf-01 also changed the published 6 cm mesh's block weight to the maximum of its 8 voxels (it was their mean); the 6 cm rows, "
            "ungated, show both.",
            "- **The sim sites (the engineering review's ruling of 2026-11-15).**",
            f"  - (a) tsdf-01 stays (since superseded under Amendment 12: tsdf-02 at aa52141a, then C1 at 9230d11d; their sim costs are "
            f"under Gates); since Amendment 12 ({AMENDMENT_12}) it fails G1 and is kept pending the pre-registered fix. Together: "
            f"G1's gain (at the keyframes {verdict[('old', 'keyframes')][1].split(',')[0]} at "
            f"{LABEL['old']}, {verdict[('new', 'keyframes')][1].split(',')[0]} at {LABEL['new']}), the ceiling gain ({self.sim_ceiling}) and the "
            f"furniture cost ({self.sim_furniture}). Cause: SURFACE_MIN_WEIGHT = {surface_min:g} now really counts frames, so tops seen by 1–2 "
            "frames don't pass.",
            "  - (b) A sitemap.rs fix only after regen-2, pre-registered before any run with its rule and bar written first. It is tested on the "
            "sims and, independently, on ARKitScenes' robot-rig rows, because the sims are now seen data.",
            "  - (c) Rejected: changing SURFACE_MIN_WEIGHT or MESH_MIN_WEIGHT on these results would tune a pre-registered constant on seen data.",
            f"  - Provenance: these sim outputs record their commit as \"{', '.join(self.sim_tsdf_commits)}\" (they ran outside git); they are "
            f"cited by binary sha256 (tsdf-work/bin/SHA256SUMS: vigil_map_run before {self.sim_tsdf_bins['before']}, after "
            f"{self.sim_tsdf_bins['after']}). The mapping crates equal b4ca7d5 (RECON-TSDF's statement, accepted by the engineering review; SHA256SUMS "
            "names no commit; tsdf-work/logs/build-release-before.log and build-release-after2.log compile from wt-tsdf).",
            "",
        ]

    def room_findings(self) -> None:
        cubicasa = []
        for name, key in (("first 100 test plans", ("runs/structure/cubicasa-newstep/scores.json", "new")),
                          ("fresh 100", ("runs/structure/cubicasa-fresh/scores_all.json", "morph_largest"))):
            g, verdict = self.room_gates[key]
            cubicasa.append(f"{name} {verdict} (pooled {f3(g[key[1]][0])} / {f3(g[key[1]][1])} against {f3(g['bar'][0])} / {f3(g['bar'][1])})")
        sim =self.inp.json("runs/structure/sim-before/scores.json")
        segs = [r["segments"] for r in sim["sets"]["morphological"].values()]
        runs = self.inp.json("runs/structure/sim-before/today_dock/runs.json")["runs"]
        res = float(next(iter(runs.values()))["cmd"][next(iter(runs.values()))["cmd"].index("--res") + 1])
        free = sum(r["reach"]["free_px"] for r in runs.values()) / len(runs) * res * res
        upper = self.inp.json("runs/structure/sim-before/ipa/seg/runs.json")["_settings"]["configs"]["morphological"]["room_area_factor_upper_limit_morphological"]
        held, today = self.sim_door_counts["held step (frozen morphological)"], self.sim_door_counts["today's step"]
        vor = {p: s for p, s in self.checks.items() if "voronoi" in p}
        morph = self.checks["runs/impl/morph_check/compare.json"]
        readings = {lab: self.checks[p]["within"] for p, lab in self.CHECKS if "morph_readings" in p}
        trace = self.inp.json("runs/impl/voronoi_check_run1/json/office_e.json")["trace"]
        crit = re.search(r"critical points (\d+) \((\d+) with both obstacle points on one side", " ".join(trace))
        self.findings += [
            "**Rooms (S1).**",
            "- The product keeps today's room and door step; that is the engineering review's decision, not a pre-registered verdict (the rule does "
            "not choose between two passing steps), on the furnished-sim regression; installer confirmation of rooms and doors at commissioning.",
            f"- Both CubiCasa verdicts of the held step stand side by side; neither replaces the other: {'; '.join(cubicasa)}.",
            f"- The sim set's bar (ipa morphological at its defaults − 0.10) is passed by a single segment per apartment: ipa morphological "
            f"returns {span(segs, str)} segment{'s' if max(segs) > 1 else ''} on each of the {len(segs)} apartments, because the free floor "
            f"of about {free:.1f} m² is under its {upper:g} m² limit. On homes the gate is a floor, not a selector: a limitation of Amendment "
            f"4's same-map rule. Every sim {self.sim_cap().replace('recall capped', 'recall is capped', 1)}.",
            f"- Doors and rooms on the furnished sims, full LiDAR data: the held step finds {held[0]} of {held[1]} doors and merges the living "
            f"room on {held[2]} of {held[3]} sites; today's step finds {today[0]} of {today[1]} and merges {today[2]} of {today[3]} (the "
            f"full-sim comparison's rows). {self.sim_equal_line}",
            f"- Voronoi (Amendments 9 and 10): the reimplementation's correctness check against ipa's compiled Voronoi on ipa's 40 maps: "
            + "; ".join(f"run {i}: {s['within']} of {s['maps']}" + (" within tolerance" if i == 0 else "") for i, s in enumerate(vor.values()))
            + (". The Voronoi candidate stopped under Amendment 10's cap; run 2 was not spent." if len(vor) == 2 and not any(s["pass"] for s in vor.values()) else ".")
            + " The paper's open points: R1, one pruning pass; R2, the fixed 2-cell GVG split defeats its stated purpose on stair-stepped walls "
            f"(office_e, {crit.group(2)} of {crit.group(1)} critical points on one wall).",
            f"- The morphological step's own 40-map check failed: {morph['within']} of {morph['maps']} maps within tolerance (Amendment 8). "
            f"Readings within tolerance: {'; '.join(lab.split(': ', 1)[1] + ' ' + str(n) for lab, n in readings.items())}; "
            "8-connectivity kept.",
            "",
        ]

    N39 = (("b7433b5d", "runs-n39-landed/sims"), ("d9b8e702 plus the uncommitted N-39 diff (fca3b721…)", "runs-n39/sims"),
           ("tsdf-02, aa52141a", "runs-tsdf02-sims"))

    def sim_files_against(self, a: str, b: str) -> tuple[int, int, list[str]]:
        """(product files byte-identical, run manifests equal once provenance is removed, other differing files) of a's sites against b's."""
        same, prov, other = 0, 0, []
        for site in sorted(p.name for p in self.inp.path(a).iterdir() if p.is_dir() and p.name != "steps"):
            for p in sorted(self.inp.glob(f"{a}/{site}/*")):
                q = f"{b}/{site}/{p.name}"
                if self.inp.sha(p) == self.inp.sha(q):
                    same += 1
                elif p.name.startswith("mapping_") and p.suffix == ".json" and \
                        {**self.inp.json(p), "provenance": None} == {**self.inp.json(q), "provenance": None}:
                    prov += 1
                else:
                    other.append(f"{site}/{p.name}")
        return same, prov, other

    def n39_findings(self) -> list[str]:
        """N-39's fix (ledger, closed): the 9 sim sites at its landed commit against the pre-landing run and tsdf-02, the items whose
        height is not measured, the reading on why nothing moved, and the open gap."""
        (label, landed), *refs = self.N39
        if not self.inp.exists(f"{landed}/scores.json"):
            return ["- **N-39** (the item's visible height by depth along the optical axis, ledger N-39): its sim re-run at the landed commit "
                    "is not run yet."]
        cmp_, changed = [], False
        for rlabel, ref in refs:
            same, prov, other = self.sim_files_against(landed, ref)
            changed |= bool(other)
            cmp_.append(f"against {rlabel} ({ref}): {same} product files byte-identical, {prov} run manifests equal once their provenance "
                        f"is removed" + (f", and {len(other)} differing ({', '.join(other)})" if other else ""))
        unmeasured, total = [], 0
        classify = self.inp.text(CHECKOUT / "code/crates/vigil-mapping/src/classify.rs")
        for site in sorted(p.name for p in self.inp.path(landed).iterdir() if p.is_dir() and p.name != "steps"):
            items = self.inp.json(f"{landed}/{site}/sitemap.json")["furniture"]
            total += len(items)
            for f in items:
                if f["heightMeasured"]:
                    continue
                kind = f["item"]["kind"]
                m = re.search(rf"p\({kind}, \([^)]*\), \([^)]*\), \(([0-9.]+), ([0-9.]+)\)", classify)
                mid = (float(m.group(1)) + float(m.group(2))) / 2 if m else None
                unmeasured.append((site, kind, f["item"]["sizeM"][2], mid))
        voxel = self.inp.constant("code/crates/vigil-mapping/src/tsdf.rs", "VOXEL_M")
        k = re.search(r"const CENSOR_MARGIN_M: f64 = ([0-9.]+) \* crate::tsdf::VOXEL_M;", self.inp.text(CHECKOUT / "code/crates/vigil-mapping/src/sitemap.rs"))
        margin = float(k.group(1)) * voxel if k else None
        typical = all(mid is not None and abs(h - mid) < 1e-6 for *_, h, mid in unmeasured)
        items = and_list([f"{site}'s {kind} ({h:.2f} m)" for site, kind, h, _ in unmeasured]) if unmeasured else "none"
        self.limits.append(
            "**Per-item margins of the visible height are not measured** (an open gap; no instrumentation now, the engineering review's ruling). "
            f"The {len(unmeasured)} items whose height is not measured, {items}, "
            + ("each publish their kind's typical height, the midpoint of its classify.rs prior; both \"no height\" and \"at least h\" "
               "(h up to that midpoint) give that, so neither the site map nor the score can tell which." if typical and unmeasured else
               "are listed with their published heights."))
        margin_cm = f"{100 * margin:.0f} cm" if margin else "the censor margin"
        return [
            f"- **N-39** (ledger, closed at {label}): an item's visible height is what each fused image fuses over it, by depth along the "
            f"optical axis. The 9 sim sites at {label} ({landed}): {'; '.join(cmp_)}. {len(unmeasured)} of {total} items' heights are not "
            f"measured ({items}). "
            + ("The fix changed no sim output: a finding. A reading, not a measurement: every item has some view whose old and new "
               f"visible heights both clear its top by {margin_cm}." if not changed else
               "Some sim outputs differ (named above); each is a finding."),
        ]

    def findings_all(self) -> None:
        self.geometry_findings()
        self.findings += self.n39_findings()
        excluded = [r for r in self.rows if r["tier"].startswith("G2, reported") and r["verdict"].startswith("excluded")]
        self.findings += [
            "**RGB-D SLAM (reported with G2).** No decision rests on it; "
            f"{len(excluded)} sequence runs are left out by G2's pose-coverage rule (Gates).",
            "",
        ]
        self.findings += self.t1_lines + [""]
        self.findings += ["**Objects and room kinds (O1, R1).**", *self.detector_rule_lines(),
                          "- Until then the product relies on installer labelling at commissioning.", ""]
        self.room_findings()

    # ------------------------------------------------------------ data handling

    def sim_truth_state(self) -> str:
        """The sim apartments' room truth: regenerated from a clean checkout (SIM_TRUTH_DIR/gt.json, RECON-EVAL), and whether
        each site's gt_segmentation.pgm is byte for byte the one the scores read (their inputs' gt_sha256)."""
        gt = self.inp.maybe(f"{SIM_TRUTH_DIR}/gt.json")
        if gt is None:
            self.sim_truth_long = "the truth is from an uncommitted tree (its clean regeneration has no gt.json yet)"
            return "truth from an uncommitted tree"
        scored = self.inp.json("runs/structure/sim-before/scores.json")["inputs"]
        same = [s for s, v in scored.items() if gt["sites"].get(s, {}).get("gt_segmentation.pgm") == v["gt_sha256"]]
        cs = gt["codeState"]
        all_same = len(same) == len(scored)
        doors = []
        for site in scored:
            old, new = (self.inp.maybe(f"{d}/{site}/truth.json") for d in (SIM_TRUTH_BEFORE, SIM_TRUTH_DIR))
            if old is None or new is None:
                continue
            commits = (old.pop("commit", None), new.pop("commit", None))
            doors.append((site, old == new, commits))
        olds = sorted({c[0] for *_, c in doors if c[0]})
        door_text = (f"The doors' truth: {sum(ok for _, ok, _ in doors)} of {len(doors)} sites' truth.json ({SIM_TRUTH_BEFORE} against "
                     f"{SIM_TRUTH_DIR}) are identical with the commit field removed (parsed, the key dropped, compared); the earlier ones record "
                     f"commit {', '.join(olds) or '-'}." if doors else "The doors' truth: no pair of truth.json files to compare.")
        self.sim_truth_long = (f"regenerated at {cs['head']} from a {'clean' if cs.get('clean') else 'NOT clean'} checkout "
                               f"({SIM_TRUTH_DIR}/gt.json; vigil_map_truth sha256 {gt['binSha256']}); each site's gt_segmentation.pgm is "
                               + (f"byte-identical to the one scored, on all {len(scored)} sites (the scores' own gt_sha256). " if all_same else
                                  f"byte-identical to the one scored on only {len(same)} of {len(scored)} sites. ") + door_text)
        return f"truth byte-identical to its regeneration at {cs['head'][:7]}" if all_same else "truth differs from its regeneration (Data handling)"

    def tsdf_method_note(self) -> str:
        """The fixed list of tsdf-01's method notes, MAX_WEIGHT read from tsdf.rs and the timing from the timing logs."""
        timing = self.tsdf_timing()
        wall = next(k for k in timing if k.startswith("a wall"))
        apt = next(k for k in timing if k != wall)
        frames, w, h = re.match(r"(\d+) frames (\d+)x(\d+)", apt).groups()
        ms = lambda case, ph: span(timing[case][ph], lambda v: f"{v:.1f}")  # noqa: E731
        mean = lambda case, ph: sum(timing[case][ph]) / len(timing[case][ph])  # noqa: E731
        max_w = self.inp.constant("code/crates/vigil-mapping/src/tsdf.rs", "MAX_WEIGHT")
        return (f"- **tsdf-01's method**: weights are frames; MAX_WEIGHT is {max_w:g} frames (tsdf.rs), so moved "
                "furniture adapts more slowly; the 6 cm block weight is the maximum of its voxels (it was their mean); stride 0 is now treated "
                "as 1 (before, it looped forever). The timing, read from tsdf-work/logs/timing3.log and timing4.log (their \"ms CPU per frame\" "
                f"lines, thread CPU time): {frames} simulated D435 {w}×{h} frames in the night apartment, new {ms(apt, 'after')} against old "
                f"{ms(apt, 'before')} ms per frame; worst case, {wall}, new {ms(wall, 'after')} against old {ms(wall, 'before')} ms, about "
                f"{100 * (mean(wall, 'after') / mean(wall, 'before') - 1):.0f} % more (the ratio of the runs' means).")

    PAUSE_GAP_MIN = 60  # a load.log gap this long or longer is a pause of the host's sampler, not a missed sample (every 5 min)

    def pause_facts(self) -> list[str]:
        """The host pause as the files show it: logs/load.log's gaps of PAUSE_GAP_MIN or more (its two bounding lines are inputs), the
        step records whose window spans a gap (G1 re-run, Amendment 12, T1), and steps of one queue that overlap after it. The
        host's operator paused the evaluation's processes at about 14:00Z on 2026-11-15 to give the host to other work;
        deterministic batches are affected only in their timing fields."""
        lines = [line for line in self.inp.path("logs/load.log").read_text().splitlines() if line.strip()]
        unix = lambda s: datetime.datetime.strptime(s, "%Y-%m-%dT%H:%M:%SZ").replace(tzinfo=datetime.timezone.utc).timestamp()  # noqa: E731
        gaps = [(a, b) for a, b in zip(lines, lines[1:]) if unix(b.split()[0]) - unix(a.split()[0]) >= 60 * self.PAUSE_GAP_MIN]
        if not gaps:
            return []
        self.inp.lines_used("logs/load.log", [x for g in gaps for x in g], "the lines bounding each gap")
        out = []
        for a, b in gaps:
            t0, t1 = unix(a.split()[0]), unix(b.split()[0])
            spans, steps = [], []
            for p in self.inp.glob("runs-g1rerun/recon/*/*/*/*/steps/*.json"):
                s = self.inp.json(p)
                start, end = s["start_unix"], s["start_unix"] + s["wall_seconds"]
                steps.append((start, end, p.parts[-6], p.parts[-5], p.parts[-3], p.stem, s["exit_status"]))
                if start < t0 and end > t1:
                    spans.append(f"{p.parts[-5]} {p.parts[-3]} {p.stem} ({iso(start)} → {iso(end)}, exit {s['exit_status']})")
            after = sorted(x for x in steps if t1 <= x[0] < t1 + 3600 and x[5] == "product")
            overlap = [f"{x[3]} {x[4]} (from {iso(x[0])})" for x in after
                       if any(o[0] < x[0] < o[1] and o[3] != x[3] and o[5] == "product" for o in steps)]
            out.append(f"- **The host pause.** logs/load.log has no sample from {a.split()[0]} to {b.split()[0]} "
                       f"({(t1 - t0) / 60:.0f} min): the host's operator paused the evaluation's processes at about 14:00Z to give the host "
                       "to other work. " + (f"The G1 re-run's step records spanning it: {'; '.join(spans)}. " if spans else "")
                       + (f"After the resume, {and_list(overlap)} started while a product step of the same queue was still running, so the two "
                          "ran at the same time. " if overlap else "")
                       + "These are deterministic batches: only their timing fields are affected.")
        return out

    def data_handling(self) -> None:
        inp = self.inp
        self.handling += self.pause_facts()
        self.handling.append("- **The slam2d tools' self-tests** need the environment tools/recon/requirements.lock pins (code/target-recon/venv), "
                             "and are run there.")
        icl = {seq: inp.json(f"runs/recon/icl/{seq}/manifest.json")["poseCheckMedianM"] for seq in SCENES["icl"]}
        version = inp.json(next(iter(self.geo["new"].values()))["metrics"])["open3d"]
        excl: dict[str, list] = {}
        for p in inp.glob("runs/recon/arkitscenes/*/gt/keyframes/excluded.json"):
            e = inp.json(p)
            # A file's own reason is a fact; one with only a rule is Amendment 1's pose-check exclusion, worded from the
            # pre-registration, not quoted from the file.
            excl.setdefault(e.get("reason") or AMENDMENT_1_EXCLUSION, []).append((p.parents[2].name, e.get("poseCheckMedianM")))
        gt = inp.json("runs/objects/arkit-gt-final/summary.json")
        n_ex = sum(len(v) for v in excl.values())
        bath = sum(inp.json(f"runs/objects/arkit-gt-final/{scan}/gt.json")["bathroom"] for v in excl.values() for scan, _ in v)
        reasons = "; ".join(f"{len(v)} \"{reason}\"" + (f" (pose check {', '.join(f2(100 * m) for _, m in v)} cm)" if v[0][1] is not None else "")
                            for reason, v in sorted(excl.items(), key=lambda kv: -len(kv[1])))
        ext = {e: inp.json(f"runs/slam2d/port-extent/{e}/product/aces.json") for e in ("e300", "e36.4", "e44.4")}
        cmp_ = [inp.json(f"runs/slam2d/port-extent/compare-300-vs-{x}.json") for x in ("36.4", "44.4")]
        edge = ", ".join(f"{f2(r['config']['map_half_extent_m'])} m {'true' if r['occupancy_bounds']['touches_edge'] else 'false'}" for r in ext.values())
        moved = inp.text("runs/structure/cubicasa-origin-check/names_origin_moved.txt").split()
        first = inp.json("runs/structure/cubicasa/scores.json")["sets"]
        fresh = inp.json("runs/structure/cubicasa-fresh/morph_largest-region/runs.json")["runs"]
        fmoved = sum(1 for r in fresh.values() if r["reach"]["s1_origin"] != r["reach"]["amended_origin"])
        seen = ", ".join(n + ": old step recall " + f3(first["old"][n]["recall_macro"]) for n in moved)
        self.handling += [
            "- **Open3D's mesh readers drop quads.** Its PLY and OBJ readers keep triangles only, and the Replica meshes are quads, so a ground "
            "truth read through Open3D lost faces (pose checks came out metres off). Every mesh is read by tools/recon/meshio.py, which fans "
            "each face into triangles; Open3D is used only for its TSDF and ray casting.",
            "- **ICL-NUIM's frames.** The living-room poses are in POV-Ray's left-handed world: the camera's y axis is flipped and the world's "
            "y reflected before use (manifest.py). Image k matches block k−1 of the .gt.sim poses, which is gt.freiburg's stamp k (found by "
            "the RGB-D SLAM work). After both, the median pose check (the rendered ground truth against each depth image) is "
            + ", ".join(f"{seq} {f2(100 * v)} cm" for seq, v in icl.items()) + "; reported, not corrected.",
            f"- **Open3D's strict threshold.** Open3D's ExtractTriangleMesh skips a cube when its weight is ≤ the threshold "
            f"(VoxelBlockGridImpl.h, v{version}), so the pre-registered threshold 3 means at least 4 frames. On ICL-NUIM kt1 at the keyframes "
            "it makes no surface, so G1 and G2 for it read not evaluable rather than pass or fail.",
            self.tsdf_method_note(),
            "- **The rig runs use every rendered frame** (`--frames all`): the renders are already one frame per keyframe (0.25 m of travel, 45° "
            "of turn of the base); the product's camera-axis keyframe rule would otherwise drop the tilted camera's 44° turns.",
            f"- **ARKitScenes scans left out ({n_ex} of {gt['scans']}):** {reasons}. Each is named in its run directory's excluded.json. Bathroom "
            f"scans are {bath} of the {n_ex} left out ({pct(bath / n_ex)}) against {gt['bathroom_scans']} of {gt['scans']} overall "
            f"({pct(gt['bathroom_scans'] / gt['scans'])}).",
            f"- **Redwood** Apartment and Bedroom: not run (data unavailable): {self.redwood}.",
            f"- **The map extent (erratum to Amendment 11).** map_half_extent_m is 300 m on both held-out logs, checked on aces (a seen log) with "
            f"the frozen port binary: the trajectory is {'byte-identical' if all(c['trajectory_identical'] for c in cmp_) else 'NOT identical'} "
            f"at {', '.join(f2(c['a']['map_half_extent_m']) + ' m against ' + f2(c['b']['map_half_extent_m']) + ' m' for c in cmp_)} "
            f"(sha256 {cmp_[0]['a']['tum_sha256']}), with the same {cmp_[0]['loop_closures'][0]} loop closures and closure edges; touches_edge: {edge}.",
            f"- **CubiCasa5K's origin (Amendment 9).** On the fresh sample the origin is the free pixel nearest the image centre within the "
            f"largest 4-connected free region. The rule came from two seen plans whose S1 origin lies in a doorless enclosed space "
            f"({seen}, ipa morphological {and_list(sorted({f3(first['morphological'][n]['recall_macro']) for n in moved}))}). On the fresh sample it "
            f"moved the origin on {fmoved} of {len(fresh)} plans.",
            "- **The masking dropped.** The rule's first implementation set the free pixels outside that region to unknown, which changed labels "
            "on plans whose origin did not move; it was dropped for the product binary's exact `--origin` flag, and the masked variant is kept "
            "only as a labelled diagnostic (ipa_rooms.py --origin-rule largest-region-masked).",
            f"- **The sim apartments' room truth:** {self.sim_truth_long}",
        ]

    # ------------------------------------------------------------ provenance

    # Product runs with no step record of their own, by the file times of their ours_run.json: the load windows read from logs/load.log.
    NO_RECORD = (("G1/G2 at 79efba0", ("runs/recon/icl/*/*/*/ours_run.json", "runs/recon/replica-renders/*/*/*/ours_run.json")),
                 ("ARKitScenes handheld runs", ("runs/recon/arkitscenes/*/gt/keyframes/ours_run.json",)),
                 ("Replica rig runs", ("runs/rig/replica-renders/*/*/run/ours_run.json",)))

    def load_windows(self) -> str:
        """1-min load over each window of runs without a step record. Only the lines inside the windows are used, and only their sha256 is
        listed under Inputs (the log grows every 5 min; its later lines are not inputs of this page)."""
        lines = [line for line in self.inp.path("logs/load.log").read_text().splitlines() if line.strip()]
        used, parts = [], []
        for label, patterns in self.NO_RECORD:
            times = [p.stat().st_mtime for pat in patterns for p in self.inp.glob(pat)]
            lo, hi = iso(min(times)), iso(max(times))
            inside = [line for line in lines if lo <= line.split()[0] <= hi]
            used += inside
            load = span([float(line.split()[1]) for line in inside], lambda v: f"{v:.0f}")
            parts.append(f"{label} ({lo} to {hi}, file times): " + (f"1-min load {load} over {len(inside)} samples" if inside else "no load.log line"))
        self.inp.lines_used("logs/load.log", [line for line in lines if line in set(used)], "the lines inside these windows")
        return "; ".join(parts)

    def old_rows(self) -> None:
        """The old G1/G2 rows: their recorded commit stamps, grouped, with the file times that order them (file facts, labelled as such)."""
        inp = self.inp
        groups: dict[str, list] = {}
        for key, r in self.geo["old"].items():
            path = Path(r["metrics"]).parent / "ours_run.json"
            o = inp.json(path)
            diff = ", ".join(ci[1] for ci in o.get("codeInputs", []))
            groups.setdefault((o["commit"], diff), []).append((inp.mtime(path), f"{key[1]} {key[2]}/{key[3]}", inp.rel(path.parent)))
        if not any(c.startswith(LABEL["old"]) for c, _ in groups):
            raise ValueError(f"the old rows record commit {sorted(groups)}, not {LABEL['old']}")
        binary = "build-head/release/vigil_recon_eval"
        if inp.exists(binary):
            old_bin = self.old_bin = inp.sha(binary)
            bin_time = inp.mtime(binary)
            stamped = [t for (c, d), v in groups.items() if d for t, *_ in v]
            if any(t <= bin_time for t in stamped):
                raise ValueError("an old row stamped 79efba0+diff was written before the old binary")
            bin_fact = (f"File facts, from file modification times: {binary} was last written at {bin_time}, sha256 {old_bin} now; every row "
                        "stamped with a diff was written after it.")
        else:
            # The build-cache clean-up of 2026-11-17 (the user's) removed it; the O1 file records its sha256.
            o1 = inp.json("runs/objects/o1/arkit_r1_handheld.json")["provenance"]
            if o1["bin"] != binary:
                raise ValueError(f"the O1 record names {o1['bin']}, not {binary}")
            old_bin, bin_time = self.old_bin, _ = o1["bin_sha256"], None
            bin_fact = (f"{binary} was deleted in the build-cache clean-up of 2026-11-17, so its write time cannot be read and the "
                        f"rows-after-binary check is not made; the sha256 {old_bin} is the O1 record's (runs/objects/o1/arkit_r1_handheld.json).")
        reproduced, repro_line = self.repro_548727f()

        def unstamped(t: str, name: str, rel: str) -> str:
            how = "reproduced byte-identical at 548727f" if rel in reproduced else "not reproduced"
            when = "" if bin_time is None else f", {'before' if t < bin_time else 'after'} it"
            return f"{name} (written {t}{when}; {how})"
        lines = [f"\"{c}\" + uncommitted diff sha256 {d}: {len(v)} rows, written {min(v)[0]} to {max(v)[0]}" if d else
                 f"\"{c}\": {', '.join(unstamped(*x) for x in sorted(v))}" for (c, d), v in sorted(groups.items(), key=lambda kv: min(kv[1]))]
        self.prov += [
            f"- **G1/G2 at {LABEL['old']}** (runs/recon). Their ours_run.json records: {'; '.join(lines)}. No step records (they predate host.py's), "
            f"so no binary is recorded per row. {bin_fact} The stamp is the sha256 of "
            "`git diff HEAD --binary` over the whole checkout at run time (vigil-mapping-lab src/provenance.rs at 79efba0, `code_state`), so it "
            "changes with any tracked file, the Python tools included; the diffs themselves were not kept.",
            repro_line,
        ]

    def repro_548727f(self) -> tuple[set, str]:
        """The 548727f byte-identity check, from reproduce.py's records (those from a clean checkout preferred when they exist):
        (the rows reproduced, relative to the evaluation root; the page's line)."""
        inp = self.inp
        # reproduce.py writes --record X.json beside its --out directory X/: only those are records (the outputs inside X/ are not read).
        records = [p for p in inp.glob("runs-548727f-check/**/*.json") if (p.parent / p.stem).is_dir()]
        repro = [(p, d) for p in records if "identical" in (d := inp.json(p)) and "step" in d]
        clean = [(p, d) for p, d in repro if d["step"]["code"].get("clean") is True]
        first = [(p, d) for p, d in repro if (p, d) not in clean]
        if not repro:
            start = inp.text("runs-548727f-check/build-start.txt").split()[0] if inp.exists("runs-548727f-check/build-start.txt") else "not started"
            return set(), f"  - The 548727f byte-identity check: pending (its build started {start})."
        cited = clean or repro
        rows = lambda rs: "; ".join(f"{inp.rel(d['row'])}: {'identical' if d['identical'] else 'DIFFERS'} "  # noqa: E731
                                    f"({sum(f['same'] for f in d['files'].values())} of {len(d['files'])} outputs)" for _, d in rs)
        heads = lambda rs: ", ".join(sorted({d["step"]["code"]["head"] + (" with uncommitted changes" if d["step"]["code"].get("uncommitted")  # noqa: E731
                                                                          else ", clean" if d["step"]["code"].get("clean") else "") for _, d in rs}))
        where = lambda rs: ", ".join(sorted({str(Path(inp.rel(p)).parent) for p, _ in rs}))  # noqa: E731
        built = [inp.text(f"runs-548727f-check/build-{x}.txt").split()[0] for x in ("start", "end") if inp.exists(f"runs-548727f-check/build-{x}.txt")]
        from_tree = re.search(r"Compiling vigil-mapping v\S+ \((\S+?)/code/crates/vigil-mapping\)", inp.text("runs-548727f-check/build.log"))
        state = [p.name for p in inp.glob("runs-548727f-check/*") if "porcelain" in p.name or p.name == "build-record.json"]
        earlier = (f" The first check ({where(first)}; reproduce.py ran from {heads(first)}, the draft tool): {rows(first)}." if clean and first else "")
        return {inp.rel(d["row"]) for _, d in cited if d["identical"]}, (
            f"  - The 548727f byte-identity check ({where(cited)}, reproduce.py{', from a clean checkout' if clean else ''}): {rows(cited)}; "
            f"reproduce.py ran from {heads(cited)}" + ("" if clean else " (the draft tool)") + ". Binary build-548727f/release/vigil_recon_eval "
            f"sha256 {', '.join(sorted({d['binarySha256'] for _, d in repro}))}"
            + ("" if inp.exists("build-548727f/release/vigil_recon_eval") else
               " (the binary was deleted in the build-cache clean-up of 2026-11-17; the sha is the reproduce.py records')")
            + f", built {' → '.join(built)}; build.log compiles from "
            f"{Path(from_tree.group(1)).name if from_tree else 'an unnamed checkout'}; "
            + ("no record of that checkout's state from before or after the build exists" if not state else f"its state: {', '.join(state)}")
            + f".{earlier} Every old-code row made by binary {self.old_bin[:8]}… (the O1 and R1 files name it) is tied to 548727f by the "
            "byte-identity of these rows; rows the check did not reproduce are named above with their own stamps.")

    def provenance(self) -> None:
        inp = self.inp
        rec = inp.json(f"{G1_LOG_RERUN}/build-record.json")
        if LABEL["new"].split()[0] not in rec.get("note", ""):
            raise ValueError(f"build-record.json does not name {LABEL['new']}")
        steps = [inp.json(p) for p in inp.glob(f"{G1_LOG_RERUN}/recon/*/*/*/*/steps/*.json")]
        prod = sorted({sha for s in steps for prog, sha in s.get("programs_sha256", {}).items() if prog.endswith("vigil_recon_eval")})
        load = [x for s in steps for x in (s["load_average_1_5_15_start"][0], s["load_average_1_5_15_end"][0])]
        cpus = sorted({(s["host"]["cpu"], s["host"]["logical_cpus"]) for s in steps} | {(r["host"]["cpu"], r["host"]["logical_cpus"]) for r in self.slam_runs})
        self.prov.append(f"- **Host:** {'; '.join(f'{c}, {n} vCPUs' for c, n in cpus)} (the step records). Runs without a record of their own, "
                         f"from logs/load.log over their windows: {self.load_windows()}.")
        self.old_rows()
        self.prov += [
            f"- **G1/G2 at {LABEL['new']}** ({G1_LOG_RERUN}): build-record.json: commit {rec['commit']}, clean before {rec['clean_before']} and "
            f"after {rec['clean_after']}, binary sha256 {rec['binary_sha256']}; \"{rec['note']}\". Step records ({len(steps)}): code.head "
            f"{', '.join(sorted({s['code']['head'] for s in steps}))}, clean {all(s['code'].get('clean') for s in steps)}; the product step's "
            f"binary sha256 {', '.join(prod)}; 1-min load {span(load, lambda v: f'{v:.0f}')}.",
        ]
        self.rounds_provenance()
        self.prov_tools()
        self.sim_compare_provenance()

    def rounds_provenance(self) -> None:
        """Amendment 12's counted re-runs: each row's step records (code head, clean, the product binary), the chain's status lines
        (exits, the bounds check) and the run's own notes, counted from the files; the records' text is not quoted."""
        for k, (d, commit) in ROUNDS.items():
            steps = [self.inp.json(p) for p in self.inp.glob(f"{d}/recon/*/*/*/*/steps/*.json")]
            if not steps:
                continue
            prod = sorted({sha for s in steps for prog, sha in s.get("programs_sha256", {}).items() if prog.endswith("vigil_recon_eval")})
            heads = sorted({s["code"]["head"] for s in steps})
            if not all(h.startswith(commit) for h in heads):
                raise ValueError(f"{d}: step records name {heads}, not {commit}")
            load = [x for s in steps for x in (s["load_average_1_5_15_start"][0], s["load_average_1_5_15_end"][0])]
            status = self.inp.text(f"{d}/chain.status").splitlines()
            # Round 1's chain wrote "product exit N ..." and "score exit N ..."; round 2's, run.py's whole row as "exit N ...".
            exits = [line.split()[2] if line.startswith("product exit ") else line.split()[1]
                     for line in status if line.startswith(("exit ", "product exit "))]
            marks = {"BOUNDS-CHANGED": "boundsM changed (Open3D re-fused)", "BOUNDS-UNCHANGED O3D-IDENTICAL": "boundsM unchanged, Open3D byte-identical",
                     "OPEN3D-INPUTS-IDENTICAL": "frames and boundsM as recorded (Open3D's recorded meshes staged)", "STOPPED": "stopped",
                     "G2-MANIFEST-IDENTICAL": "G2 manifests identical to the previous run's"}
            checks = "; ".join(f"{sum(m in line for line in status)} {what}" for m, what in marks.items()
                               if any(m in line for line in status) or m == "STOPPED")
            notes = []
            if self.inp.exists(f"{d}/attempt-1-staging-fault/what-happened.txt"):
                notes.append(f"an earlier launch produced no outputs and is not counted ({d}/attempt-1-staging-fault/)")
            if self.inp.exists(f"{d}/disk-at-start.log"):
                mib = [int(m) for m in re.findall(r"free (\d+)M", self.inp.text(f"{d}/disk-at-start.log"))]
                notes.append(f"its last rows started at {span(mib, lambda v: f'{v:,}')} MiB free ({d}/disk-at-start.log), below the engineering review's "
                             f"later per-row disk condition, which the running chain's fixed gate could not apply; the run record's dated "
                             f"deviation names each row, and only that start condition deviated")
            self.prov.append(
                f"- **G1/G2 at {LABEL[k]}** ({d}; {d}/run-record.txt): {len(exits)} rows, exit {', '.join(sorted(set(exits)))} "
                f"({exits.count('0')} with 0); the chain's checks (chain.status): {checks}. Step records ({len(steps)}): code.head "
                f"{', '.join(heads)}, clean {all(s['code'].get('clean') for s in steps)}; the product step's binary sha256 {', '.join(prod)}; "
                f"1-min load {span(load, lambda v: f'{v:.0f}')}" + (f"; {'; '.join(notes)}" if notes else "") + ".")

    def prov_tools(self) -> None:
        inp = self.inp
        scored = next(r for r in inp.json("runs/rgbdslam/summary.json") if r["status"] == "scored")
        evo = inp.json(Path(inp.rel(scored["aligned"])).parent / "metrics.json")["tools"]
        imgs = sorted({r["image"]["ref"] for r in self.slam_runs})
        sload = [x for r in self.slam_runs for x in (r["host"]["load_average_1_5_15_start"][0], r["host"]["load_average_1_5_15_end"][0])]
        t1_paths = inp.glob("runs/slam2d/t1-20261114/steps/*.json")
        t1 = [inp.json(p) for p in t1_paths]
        t1_load = [x for s in t1 for k in ("loadavg_before", "loadavg_after") if s.get(k) for x in s[k][:1]]
        t1_imgs = sorted({s["image"] if "@sha256:" in s["image"] else f"{s['image']} ({s['image_id']})" for s in t1 if s.get("image")})
        t1_code = sorted({f"{s['code']['head'][:7]}{' with uncommitted changes' if s['code'].get('uncommitted') else ''}" for s in t1 if s.get("code")})
        no_code = [p.stem for p, s in zip(t1_paths, t1) if not s.get("code")]
        t1_code.append(f"{len(no_code)} of {len(t1)} without a code record ({', '.join(no_code)})")
        bins = {(s["slam_log_bin"]["path"], s["slam_log_bin"]["sha256"]) for s in t1 if s.get("slam_log_bin")}
        digest = next(line.split()[1] for line in inp.text("runs/slam2d/pull_ros_humble.log").splitlines() if line.startswith("Digest:"))
        sha_file = "runs/slam2d/t1-20261114/vigil_slam_log.sha256"
        slam_bin, slam_path = inp.text(sha_file).split()[:2]
        named = [p.stem for p, s in zip(t1_paths, t1) if slam_bin in json.dumps(s)]
        first_product = iso(min(s["start_unix"] for s in t1 if s.get("slam_log_bin")))
        written = inp.mtime(sha_file)
        frozen = {line.split()[1]: line.split()[0] for p in inp.glob("runs/slam2d/bin/vigil_slam_log-*.sha256")
                  for line in inp.text(p).splitlines() if line.strip()}
        same_copy = [name for name, sha in frozen.items() if any(sha == b for _, b in bins)]
        rel = inp.rel  # the binaries' recorded paths, by their part under the evaluation root
        step_paths = {p for p, _ in bins}
        same_path = step_paths == {slam_path}
        inference = (written < first_product and same_path and not named)
        t1_bin_line = (f"t1-20261114/vigil_slam_log.sha256 was written at {written} (file time), "
                       f"{'before' if written < first_product else 'after'} the first product step ({first_product}); it holds {slam_bin} for "
                       f"{rel(slam_path)}, " + (f"the path the product step records name, with {', '.join(b for _, b in sorted(bins))}" if same_path else
                                                f"while the product step records name {'; '.join(f'{rel(p)} with {b}' for p, b in sorted(bins))}")
                       + f"; {'no step record names ' + slam_bin[:8] + '…' if not named else 'step records ' + ', '.join(named) + ' name it'}"
                       + ("; an inference from the file times, not a recorded fact: the file holds a hash of that path from before the steps ran"
                          if inference else "")
                       + (f". runs/slam2d/bin/{'.sha256, '.join(same_copy)}.sha256 records the steps' sha256 for its copy" if same_copy else ""))
        held = inp.maybe(f"{HELDOUT}/manifest.json")
        ipa = {k: inp.text(f"runs/structure/ipa/provenance/{k}.txt").strip() for k in ("base-image", "image-id", "ipa-commit")}
        rooms = []
        for path, _, _, sets in self.ROOM_SETS:
            scores = inp.json(path)
            for s, label, _ in sets:
                f = next((v["file"] for v in scores["sets"][s].values() if v and "file" in v), None)
                runs_json = Path(inp.rel(f)).parent.parent / "runs.json" if f and s not in ipa_rooms.REFERENCE_SETS else None
                if runs_json and inp.exists(runs_json) and "bin_sha256" in (d := inp.json(runs_json)):
                    rooms.append(f"{path.split('/')[2]} {s} {d['bin_sha256']}")
        prov = [d.get("provenance") or {} for d in list(self.o1.values()) + list(self.det.values())]
        o1_bins = sorted({p["bin_sha256"] for p in prov if "bin_sha256" in p})
        det = sorted({f"detectron2 {p['detectron2']}, weights sha256 {p['maskrcnn_weights_sha256']}" for p in prov if "detectron2" in p})
        self.prov += [
            f"- **RGB-D SLAM:** images {', '.join(imgs)}; evo {evo['evo']} (Python {evo['python']}); 1-min load {span(sload, lambda v: f'{v:.0f}')} "
            "(each sequence's raw/run.json).",
            f"- **T1 (seen logs):** {t1_bin_line}. Images {', '.join(t1_imgs)}, the baselines' built on ros:humble {digest}; step records at "
            f"{', '.join(t1_code)}; 1-min load {span(t1_load, lambda v: f'{v:.0f}')}.",
            "- **T1 held-out:** " + ("not run yet." if held is None else f"frozen port binary sha256 {held['slam_log_bin']['sha256']}, "
                                     f"pre-registration commit {held['preregistration_commit']} ({HELDOUT}/manifest.json)."),
            f"- **Rooms:** ipa_room_segmentation {ipa['ipa-commit']} in {ipa['base-image']} (image {ipa['image-id']}); the product's room "
            f"binaries (runs.json): {'; '.join(rooms) or 'none recorded'}.",
            f"- **Objects:** product binary sha256 {', '.join(o1_bins)}; the baseline {', '.join(det)}.",
            f"- **Open3D** {inp.json(next(iter(self.geo['new'].values()))['metrics'])['open3d']} (each metrics.json).",
        ]

    # ------------------------------------------------------------ the pre-registration, and Amendment 12's diagnostic

    def prereg(self) -> None:
        """The amendments and errata the rules include, read from this checkout's pre-registration; Amendment 12 cited by its commit."""
        text = self.inp.text(CHECKOUT / "docs/results" / "recon_eval_preregistration.md")
        self.amendments = [int(n) for n in re.findall(r"^## Amendment (\d+):", text, re.M)]
        self.errata = re.findall(r"^### Erratum to Amendment (\d+)", text, re.M)
        if 12 not in self.amendments:
            raise ValueError("the pre-registration holds no Amendment 12")
        self.amendment_12 = f"Amendment 12, {AMENDMENT_12}" if AMENDMENT_12 else "Amendment 12"

    A12 = (("V0", "no switch"), ("V1", "D1 removed alone (Open3D's in-front write)"), ("V2", "D2 removed alone (no weight cap)"))

    def a12_diagnostic(self) -> None:
        """Amendment 12's diagnostic at every frame, runs-a12diag/{V0,V1,V2}/recon/<dataset>/<sequence>/gt/all (lr_kt0, and the
        addendum's reported Replica runs on room1, office2 and office3): ungated rows, the 3 cm mesh's G1 metrics and its 0.5–1.5 m
        and 1.5–2.7 m band accuracy and completion; "not run yet" until a variant's metrics.json exists. Each row's scene is read
        from its own path."""
        for v, what in self.A12:
            found = sorted(self.inp.glob(f"runs-a12diag/{v}/recon/*/*/gt/all/metrics.json"))
            if not found:
                self.rows.append(row(tier="G1 diagnostic (Amendment 12)", data="ICL-NUIM", scene="lr_kt0", system=f"ours, {v}: {what}",
                                     verdict="not run yet"))
            for p in found:
                ds, seq = p.parts[-5], p.parts[-4]
                rec = next(r["observedGroundTruth"] for k, r in self.inp.json(p)["reconstructions"].items() if Path(k).name == "ours_mesh_3cm.ply")
                bands = "; ".join(f"{b} m: acc {f2(rec['bands'][b]['accuracyCm'])}, comp {f2(rec['bands'][b]['completionCm'])}"
                                  for b in ("0.5-1.5", "1.5-2.7"))
                self.rows.append(row(tier="G1 diagnostic (Amendment 12)", data=DATA[ds], scene=seq, system=f"ours, {v}: {what}",
                                     setting="every frame, ground-truth poses; seen data, diagnostic (Amendment 12)",
                                     measure="acc / comp (cm) / F@5cm; by band (cm)", value=f"{rec_value(rec)}; {bands}",
                                     verdict="ungated (seen data, diagnostic)"))

    # ------------------------------------------------------------ the page

    def build(self) -> None:
        self.prereg()
        self.sim_truth = self.sim_truth_state()
        self.geometry()
        self.a12_diagnostic()
        self.sim_tsdf()
        self.sim_rounds()
        self.rgbd_slam()
        self.t1()
        self.rooms()
        self.walls()
        self.objects()
        self.gates.append("- **O1's consequence rule:** " + ("triggers on " + and_list(list(self.trigger_kinds())) if self.triggers else "does not trigger")
                          + "; its four caveats are under Findings and decisions.")
        self.gap()
        self.arkit_robot()
        self.answer_lines()
        self.method_limits()
        self.findings_all()
        self.data_handling()
        self.provenance()


DATA_USE = ("**Data use.** Replica, the ipa maps, CubiCasa5K, ARKitScenes and the wing's simulated apartments were approved as an "
            "internal, non-commercial diagnostic only, never a product claim: their rows are marked internal and are never published. Only "
            "rows from TUM RGB-D, ICL-NUIM, Redwood and the Freiburg logs may be marked public.")


def table(rows: list[dict]) -> list[str]:
    out = ["| " + " | ".join(COLUMNS) + " |", "|" + "---|" * len(COLUMNS)]
    out += ["| " + " | ".join(r[c].replace("|", "\\|") for c in COLUMNS) + " |" for r in rows]
    return out


def tree_state(root: Path) -> dict:
    """host.code_state of this checkout, and whether it is clean apart from the page itself (`git status --porcelain`, untracked
    files included): the page is an output, not a code change."""
    state = host.code_state(root)
    if state.get("clean") is None:
        return {**state, "clean_but_page": None, "dirty": []}
    porcelain = subprocess.run(["git", "-C", str(root), "status", "--porcelain", "--untracked-files=all"], capture_output=True, text=True,
                               check=True).stdout
    dirty = [line for line in porcelain.splitlines() if line[3:].strip() != PAGE]
    return {**state, "clean_but_page": not dirty, "dirty": dirty}


def header_commit(code: dict) -> str:
    if code.get("clean_but_page") is None:
        return f"{code.get('head') or 'unknown'} (code state unknown: {code.get('note', 'no answer from git')})"
    return code["head"] + ("" if code["clean_but_page"] else " (with uncommitted changes)")


def page(inp: Inputs, command: str, code: dict) -> str:
    rep = Report(inp)
    rep.build()
    lines = [
        "# Onboarding map on public reconstruction datasets: results", "",
        f"Generated by `{command}` at commit {header_commit(code)} from the files listed under Inputs; every number comes from them. The "
        f"rules are those of [the pre-registration](recon_eval_preregistration.md), its Amendments {min(rep.amendments)} to {max(rep.amendments)}"
        + "".join(f" and the erratum to Amendment {n}" for n in rep.errata) + ".", "",
        DATA_USE, "",
        "## Gates", "", *rep.gates, "",
        "## Central table", "", *table(rep.rows), "",
        "## Answers", "", *rep.answers, "",
        "## Method limits", "", *rep.limits, "",
        "## Findings and decisions", "", *rep.findings,
        "## Data handling", "", *rep.handling, "",
        "## Provenance", "", *rep.prov, "",
        "## Inputs", "", *[f"- `{name}` sha256 `{sha}`" for name, sha in inp.files.items()], "",
    ]
    return "\n".join(lines)


def check_or_write(out: Path, text: str, check: bool) -> int:
    """--check: exit 1 if the page on disk differs from TEXT; otherwise write it."""
    if check:
        same = out.is_file() and out.read_text() == text
        print(f"{out}: {'up to date' if same else 'differs from its inputs'}")
        return 0 if same else 1
    out.write_text(text)
    print(f"{out}: {len(text.splitlines())} lines")
    return 0


def main(argv=None) -> int:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--target", type=Path, required=True, help="the evaluation root (code/target-recon)")
    ap.add_argument("--out", type=Path, required=True)
    ap.add_argument("--check", action="store_true", help="compare with the page on disk instead of writing; exit 1 if it differs")
    a = ap.parse_args(argv)
    code = tree_state(CHECKOUT)
    refuse_dirty(a.out, a.check, code)
    text = page(Inputs(a.target, Path.cwd()), recorded_command(a.target, a.out), code)
    return check_or_write(a.out, text, a.check)


def recorded_command(target: Path, out: Path, cwd: Path | None = None) -> str:
    """The command the page names, without --check (so --check compares the text a write gives), through
    tools/provenance/stamp.py's recorded_command: a path inside the tree by its tree-relative path, one outside it by its
    last component, so the page carries no machine-specific path. `cwd`: where relative paths start (default: the working
    directory)."""
    return stamp.recorded_command(["python", "-I", str(HERE / "report.py"), "--target", str(target), "--out", str(out)], cwd=cwd)


def refuse_dirty(out: Path, check: bool, code: dict, root: Path = CHECKOUT) -> None:
    """The results page itself is written only from a committed tree; scratch output and --check are not refused."""
    if not check and Path(out).resolve() == (root / PAGE).resolve() and not code.get("clean_but_page"):
        raise SystemExit(f"refusing to write {PAGE} from a tree with uncommitted changes: {'; '.join(code.get('dirty') or ['code state unknown'])}")


if __name__ == "__main__":
    sys.exit(main())
