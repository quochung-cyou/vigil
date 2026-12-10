"""The gap battery: one model through every diagnosis of this directory, one summary table.

For a model M (an ONNX file with the spec interface):
1. real: M on the development side's 5 Hz steps (split.py subset), against
   fg.py's change masks (attrib.py);
2. sim: M on a sample of a rendered split, against its labels (the reference);
3. photometric probes on the rendered sample (probes.py photo), each scored as 2;
4. photometric and layout probes on the real steps, each scored as 1;
5. the floor-plane probe (probes.py reproject): the real lying frames carried
   into the product's view, scored as 1.
Every step's outputs go to OUT/<name>/; existing outputs are reused, never
overwritten, so a stopped battery resumes. The summary (OUT/summary.md and
.json) has one row per arm: false people per step, the real person's cells
marked person, the frame rule's outcomes, and the frame F1 of "on the floor".

    python -I battery.py --model M.onnx --dev DIR --dev-fg F.npz --sim SIMDIR --out OUT [--c1 C1.json] [--threads 2] [--sim-sample 200] [--only a,b] [--dry-run]
Run it at nice 19, idle class; with --threads 2 it uses at most two cores.
OUT must lie below perception/real/ or code/target-*/ (safe_out.py, RV.5): it
holds probed real frames. On CAUCAFall's development set it refuses to start
without `--c1` (Amendment C1's complete, valid file, c1.py `for_set`), and
gives it to every attrib.py run.
"""

import argparse
import json
import subprocess
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
PY = sys.executable

import c1 as c1mod  # noqa: E402
import safe_out  # noqa: E402

SIM_PROBES = {
    "sim-blur1": "blur:1.0",
    "sim-blur1.5": "blur:1.5",
    "sim-tone-real": "tone:{dev}",
    "sim-texture0.5": "texture:0.5",
    "sim-texture1": "texture:1.0",
    "sim-jpeg30": "jpeg:30",
    "sim-all": "texture:1.0,blur:1.5,tone:{dev}",
    "sim-vflip": "vflip",
}
REAL_PROBES = {
    "real-tone-sim": "tone:{sim}",
    "real-sharpen2": "sharpen:2.0",
    "real-tone-sharpen": "tone:{sim},sharpen:2.0",
    "real-vflip": "vflip",
    "real-rot180": "rot180",
}


def arms(a) -> list[dict]:
    """Every arm: its name, the set it scores, the masks or labels it scores against, and how the set is made."""
    out = [{"name": "real", "set": a.dev, "fg": a.dev_fg, "make": None, "steps": 6}]
    out.append({"name": "sim", "set": a.sim, "fg": None, "make": None, "sample": a.sim_sample})
    for name, t in SIM_PROBES.items():
        d = a.out / name / "set"
        out.append({"name": name, "set": d, "fg": None, "make": ["photo", "--src", str(a.sim), "--transforms", t.format(dev=a.dev, sim=a.sim), "--out", str(d), "--sample", str(a.sim_sample), "--seed", str(a.seed)]})
    for name, t in REAL_PROBES.items():
        d = a.out / name / "set"
        out.append({"name": name, "set": d, "fg": d / "fg.npz", "make": ["photo", "--src", str(a.dev), "--fg", str(a.dev_fg), "--transforms", t.format(dev=a.dev, sim=a.sim), "--out", str(d), "--steps", "6", "--seed", str(a.seed)]})
    for name, extra in (("real-reprojected", []), ("real-reprojected-floor", ["--whole-floor"]), ("real-reprojected-empty", ["--empty"])):
        d = a.out / name / "set"
        out.append({"name": name, "set": d, "fg": d / "fg.npz", "make": ["reproject", "--real", str(a.dev), "--fg", str(a.dev_fg), "--base", str(a.sim), "--out", str(d)] + extra})
    return out


def commands(a, arm: dict) -> list[list[str]]:
    """The commands of one arm, skipping outputs that exist."""
    o = a.out / arm["name"]
    cmds = []
    if arm["make"] and not Path(arm["set"]).exists():
        cmds.append([PY, "-I", str(HERE / "probes.py")] + arm["make"])
    inf = o / "infer.npz"
    if not inf.exists():
        c = [PY, "-I", str(HERE / "infer.py"), "--model", str(a.model), "--set", str(arm["set"]), "--out", str(inf), "--threads", str(a.threads)]
        if arm["name"] == "real":
            c += ["--steps", "6"]
        elif arm["name"] == "sim":
            c += ["--sample", str(a.sim_sample), "--seed", str(a.seed)]
        else:
            c += ["--all"]
        cmds.append(c)
    if not (o / "attrib.json").exists():
        c = [PY, "-I", str(HERE / "attrib.py"), "--infer", str(inf), "--set", str(arm["set"]), "--out-json", str(o / "attrib.json"), "--out-md", str(o / "attrib.md")]
        c += ["--fg", str(arm["fg"])] if arm["fg"] else ["--sim"]
        if getattr(a, "c1", None):
            c += ["--c1", str(a.c1)]
        cmds.append(c)
    return cmds


def f1(oc: dict) -> float | None:
    tp = oc.get("TP", 0) + oc.get("TP only by a false person", 0)
    fp = oc.get("FP, false person", 0) + oc.get("FP, real person's posture", 0)
    fn = oc.get("FN, real person not marked", 0) + oc.get("FN, real person's posture", 0)
    d = 2 * tp + fp + fn
    return 2 * tp / d if d else None


def summary_rows(a, names: list[str]) -> list[dict]:
    rows = []
    for n in names:
        p = a.out / n / "attrib.json"
        if not p.exists():
            continue
        r = json.loads(p.read_text())
        s = list(r["pooled"].values())[0]["all"]
        lying = list(r["pooled"].values())[0]["lying"]
        oc = s.get("outcomes", {})
        rows.append(
            {
                "arm": n,
                "steps": s["steps"],
                "empty_steps": s["empty_steps"],
                "false_people_per_step": s["false_people_per_step"],
                "false_people_per_empty_step": s["false_people_per_empty_step"],
                "found_share_mean": s["found_share_mean"],
                "lying_real_posture": lying.get("real_posture", {}),
                "outcomes": oc,
                "frame_f1": f1(oc),
                "model_sha256": r.get("model_sha256"),
            }
        )
    return rows


def markdown(rows: list[dict]) -> str:
    f = lambda x: "–" if x is None else f"{x:.2f}"
    lines = ["| arm | steps (empty) | false people per step (per empty step) | real person's cells marked person | frame F1 | TP / TP by a false person / FP by false people / FP by posture / FN unmarked / FN posture / TN | lying: real person's posture |", "|---|---|---|---|---|---|---|"]
    for r in rows:
        oc = r["outcomes"]
        o = " / ".join(str(oc.get(k, 0)) for k in ("TP", "TP only by a false person", "FP, false person", "FP, real person's posture", "FN, real person not marked", "FN, real person's posture", "TN"))
        lp = ", ".join(f"{k} {v}" for k, v in sorted(r["lying_real_posture"].items(), key=lambda kv: -kv[1])[:3])
        lines.append(f"| {r['arm']} | {r['steps']} ({r['empty_steps']}) | {f(r['false_people_per_step'])} ({f(r['false_people_per_empty_step'])}) | {f(r['found_share_mean'])} | {f(r['frame_f1'])} | {o} | {lp} |")
    return "\n".join(lines) + "\n"


def main(argv: list[str]) -> int:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--model", type=Path, required=True)
    ap.add_argument("--dev", type=Path, required=True)
    ap.add_argument("--dev-fg", type=Path, required=True)
    ap.add_argument("--sim", type=Path, required=True)
    ap.add_argument("--out", type=Path, required=True)
    ap.add_argument("--threads", type=int, default=2)
    ap.add_argument("--sim-sample", type=int, default=200)
    ap.add_argument("--seed", type=int, default=1)
    ap.add_argument("--only", default="")
    ap.add_argument("--dry-run", action="store_true")
    ap.add_argument("--c1", type=Path, help="Amendment C1's file (RV.11): required on CAUCAFall's development set")
    a = ap.parse_args(argv)
    safe_out.check(a.out)
    c1mod.for_set(a.c1, a.dev)
    if a.c1:
        a.c1 = a.c1.resolve()
    for k in ("model", "dev", "dev_fg", "sim", "out"):
        setattr(a, k, getattr(a, k).resolve())
    want = set(a.only.split(",")) if a.only else None
    all_arms = arms(a)
    for arm in all_arms:
        if want and arm["name"] not in want:
            continue
        (a.out / arm["name"]).mkdir(parents=True, exist_ok=True)
        for c in commands(a, arm):
            print("+", " ".join(c), flush=True)
            if not a.dry_run:
                subprocess.run(c, check=True, cwd=str(HERE))
    rows = summary_rows(a, [x["name"] for x in all_arms])
    if not a.dry_run:
        (a.out / "summary.json").write_text(json.dumps(rows, indent=1) + "\n")
        (a.out / "summary.md").write_text(markdown(rows))
    print(markdown(rows))
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
