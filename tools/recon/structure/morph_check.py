"""Implementation check of the held morphological room step (evaluation only) against
ipa_room_segmentation's compiled morphological segmentation, on ipa's 40
evaluation maps (code/crates/vigil-mapping-lab/src/morphological.rs reimplements
R. Bormann et al., ICRA 2016 §III-A from the paper; this compares the two on
the same pixels). A check of the implementation, not tuning: nothing here
feeds back into a parameter.

  python -I morph_check.py run     --bin BIN --decoded DIR --out DIR [--area cells|contour] [--connectivity 8|4]
                                   [--method morphological|voronoi] [--lib DIR]
      vigil_recon_morph on every decoded map: OUT/labels/<map>.pgm, OUT/json/<map>.json
  python -I morph_check.py compare --decoded DIR --ours DIR --ipa DIR --official JSONL --out JSON [--lib DIR]
      per map: label agreement with ipa's output, precision/recall against the
      ground truth beside ipa's own values, and the verdict at the tolerance below

Inputs: the decoded maps and ground truths (ipa/decoded, as ipa reads them),
ipa's morphological outputs (ipa/seg/morphological/<map>.pgm, from the
package's own action server with its evaluation's settings), and ipa's own
computePrecisionRecall on them (s1/official/morphological.jsonl). The scorer
is RECON-STRUCTURE's port of computePrecisionRecall (ipa_rooms.py; its
agreement with ipa's C++ is 3e-16), imported from this directory, or from
`--lib` until those tools land beside this one.

Tolerance, stated before any comparison was run [D]:
- label agreement >= 0.95 on every map: the two label images matched one to
  one (the Hungarian assignment maximising shared pixels, scipy
  linear_sum_assignment), agreement = matched shared pixels / pixels that
  either labels. The paper leaves the erosion element, connectivity, region
  size and the wavefront's tie-breaks open (morphological.rs [D] 1-6); a
  faithful reading differs from ipa's only where those choices do, at
  segment boundaries and at a region whose size sits at a threshold;
- |precision| and |recall| (ipa's pooled-pixel "macro" reading, the S1
  gate's primary) each within 0.02 of ipa's own value on every map;
- the means over the 40 maps within 0.01 of ipa's.
A map outside the tolerance is reported with its reason; parameters are not
changed to make it match. ipa's label values are taken as they are (every
non-zero value a segment), as its own evaluation scores them.
"""
from __future__ import annotations

import argparse
import hashlib
import json
import subprocess
import sys
import time
from pathlib import Path

HERE = Path(__file__).resolve().parent

AGREEMENT_MIN = 0.95
PR_TOL = 0.02
MEAN_TOL = 0.01


def load_lib(lib: str | None):
    """ipa_maps, ipa_rooms and pnm: from `lib` if given, else from this directory."""
    sys.path.insert(0, str(HERE))
    if lib:
        sys.path.insert(0, str(Path(lib).resolve()))
    import ipa_maps  # noqa: E402
    import ipa_rooms  # noqa: E402
    import pnm  # noqa: E402

    return ipa_maps, ipa_rooms, pnm


def agreement(a, b) -> dict:
    """One-to-one label agreement of two label images (0 = no label)."""
    import numpy as np
    from scipy.optimize import linear_sum_assignment

    a = np.asarray(a).ravel().astype(np.int64)
    b = np.asarray(b).ravel().astype(np.int64)
    if a.shape != b.shape:
        raise ValueError(f"label images {a.shape} and {b.shape} differ in size")
    either = (a != 0) | (b != 0)
    la, ia = np.unique(a[a != 0], return_inverse=True)
    lb, ib = np.unique(b[b != 0], return_inverse=True)
    both = (a != 0) & (b != 0)
    shared = np.zeros((len(la), len(lb)), dtype=np.int64)
    if both.any():
        pa = np.searchsorted(la, a[both])
        pb = np.searchsorted(lb, b[both])
        np.add.at(shared, (pa, pb), 1)
    matched = 0
    if shared.size:
        r, c = linear_sum_assignment(shared, maximize=True)
        matched = int(shared[r, c].sum())
    n = int(either.sum())
    return {"agreement": matched / n if n else 1.0, "labels_a": len(la), "labels_b": len(lb), "pixels": n}


def sha256(path: Path) -> str:
    return hashlib.sha256(Path(path).read_bytes()).hexdigest()


def cmd_run(args) -> int:
    ipa_maps, _, _ = load_lib(args.lib)
    decoded, out = Path(args.decoded), Path(args.out)
    (out / "labels").mkdir(parents=True, exist_ok=True)
    (out / "json").mkdir(parents=True, exist_ok=True)
    runs = {}
    for name in ipa_maps.MAPS:
        cmd = [args.bin, "--map", str(decoded / f"{name}.pgm"), "--res", str(ipa_maps.MAP_RESOLUTION_M),
               "--free-min", str(ipa_maps.FREE_MIN), "--labels", str(out / "labels" / f"{name}.pgm"),
               "--json", str(out / "json" / f"{name}.json"), "--area", args.area, "--connectivity", args.connectivity,
               "--method", args.method]
        t0 = time.monotonic()
        r = subprocess.run(cmd, capture_output=True, text=True)
        runs[name] = {"cmd": cmd, "status": r.returncode, "wall_s": time.monotonic() - t0,
                      "stdout": r.stdout.strip(), "stderr": r.stderr.strip()}
        print(r.stdout.strip() or r.stderr.strip(), flush=True)
        if r.returncode != 0:
            raise SystemExit(f"{name}: {r.stderr.strip()}")
    (out / "runs.json").write_text(json.dumps({"bin_sha256": sha256(Path(args.bin)), "runs": runs}, indent=1))
    return 0


def verdict(row: dict) -> list[str]:
    """Why a map is outside the tolerance (empty: within it)."""
    why = []
    if row["agreement"] < AGREEMENT_MIN:
        why.append(f"agreement {row['agreement']:.3f} < {AGREEMENT_MIN}")
    for k in ("precision_macro", "recall_macro"):
        d = row["ours"][k] - row["official"][k]
        if not abs(d) <= PR_TOL:
            why.append(f"{k} {row['ours'][k]:.3f} vs ipa {row['official'][k]:.3f} ({d:+.3f})")
    return why


def cmd_compare(args) -> int:
    ipa_maps, ipa_rooms, pnm = load_lib(args.lib)
    decoded, ours, ipa = Path(args.decoded), Path(args.ours), Path(args.ipa)
    official = {}
    for line in Path(args.official).read_text().splitlines():
        row = json.loads(line)
        official[row["map"]] = row["official"]
    rows = {}
    for name in ipa_maps.MAPS:
        gt = ipa_rooms.gt_room_ids(pnm.read(decoded / f"{ipa_maps.plan_of(name)}_gt.pgm"))
        mine, theirs = pnm.read(ours / "labels" / f"{name}.pgm"), pnm.read(ipa / f"{name}.pgm")
        row = {
            **agreement(mine, theirs),
            "ours": ipa_rooms.score_map(gt, mine),
            "ipa_port": ipa_rooms.score_map(gt, theirs),
            "official": official[name],
            "files": {"ours": str(ours / "labels" / f"{name}.pgm"), "ipa": str(ipa / f"{name}.pgm")},
        }
        row["outside"] = verdict(row)
        rows[name] = row
        flag = "ok " if not row["outside"] else "OUT"
        print(f"{flag} {name:28s} agree {row['agreement']:.3f}  P {row['ours']['precision_macro']:.3f}/{row['official']['precision_macro']:.3f}"
              f"  R {row['ours']['recall_macro']:.3f}/{row['official']['recall_macro']:.3f}  segs {row['labels_a']}/{row['labels_b']}"
              + (f"  {'; '.join(row['outside'])}" if row["outside"] else ""), flush=True)
    means = {}
    for k in ("precision_macro", "recall_macro"):
        o = sum(rows[n]["ours"][k] for n in ipa_maps.MAPS) / len(ipa_maps.MAPS)
        i = sum(rows[n]["official"][k] for n in ipa_maps.MAPS) / len(ipa_maps.MAPS)
        means[k] = {"ours": o, "ipa": i, "diff": o - i, "within": abs(o - i) <= MEAN_TOL}
    means["agreement"] = sum(rows[n]["agreement"] for n in ipa_maps.MAPS) / len(ipa_maps.MAPS)
    outside = [n for n in ipa_maps.MAPS if rows[n]["outside"]]
    summary = {
        "tolerance": {"agreement_min": AGREEMENT_MIN, "pr_tol": PR_TOL, "mean_tol": MEAN_TOL},
        "maps": len(ipa_maps.MAPS), "within": len(ipa_maps.MAPS) - len(outside), "outside": outside,
        "means": means, "pass": not outside and all(means[k]["within"] for k in ("precision_macro", "recall_macro")),
    }
    Path(args.out).write_text(json.dumps({"summary": summary, "rows": rows}, indent=1))
    print(json.dumps(summary, indent=1))
    return 0


def main(argv=None) -> int:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = ap.add_subparsers(dest="cmd", required=True)
    r = sub.add_parser("run")
    r.add_argument("--bin", required=True)
    r.add_argument("--decoded", required=True)
    r.add_argument("--out", required=True)
    r.add_argument("--lib", default=None, help="directory of ipa_maps.py, ipa_rooms.py and pnm.py")
    r.add_argument("--area", default="cells", choices=["cells", "contour"], help="[D] 4 reading (the recorded check: cells)")
    r.add_argument("--connectivity", default="8", choices=["8", "4"], help="[D] 2 reading (the recorded check: 8)")
    r.add_argument("--method", default="morphological", choices=["morphological", "voronoi"], help="the step checked (Amendment 9: voronoi, against ipa's compiled Voronoi)")
    c = sub.add_parser("compare")
    c.add_argument("--decoded", required=True)
    c.add_argument("--ours", required=True, help="the run's OUT directory")
    c.add_argument("--ipa", required=True, help="ipa's label images, <map>.pgm")
    c.add_argument("--official", required=True, help="ipa's computePrecisionRecall per map (JSONL)")
    c.add_argument("--out", required=True)
    c.add_argument("--lib", default=None)
    a = ap.parse_args(argv)
    return {"run": cmd_run, "compare": cmd_compare}[a.cmd](a)


if __name__ == "__main__":
    sys.exit(main())
