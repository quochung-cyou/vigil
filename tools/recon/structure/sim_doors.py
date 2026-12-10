"""Doors and rooms per simulated site, for one structure step on one set of
mapping runs (the engineering review's follow-up to the C1 proxy finding: is the
living room merged into the bedroom, and which doors are found, missed or
false, with full LiDAR data and the run's own plan rotation).

  python -I sim_doors.py rebuild --bin VIGIL_MAP_REBUILD --runs DIR --out DIR
      per site S in DIR (each RUNS/S holding mapping_S_sitemap.json): VIGIL_MAP_REBUILD
      --dir RUNS/S --name mapping_S --site S --run-frame --out OUT/S.json (the run's
      stored replay re-extracted by that binary's structure step in the run's plan
      frame), its score to OUT/S.score.json and its notes (stderr) to OUT/S.notes;
      then the table below over OUT
  python -I sim_doors.py table --scores DIR [--notes DIR] [--name FILE] [--out JSON]
      per site: each true door found or missed (the scorer's own matching, nearest
      detected door within 0.40 m), detected doors no true door matched (detected
      less found: the scorer matches each true door to its nearest, so this is a
      lower bound when two true doors share one), each true room's best IoU (merged
      or missed below 0.5), and the step's notes on the rooms and wall thickness
  python -I sim_doors.py --self-test

`--scores DIR` holds either a run's per-site directories (DIR/S/structure.json,
the run's own scoring: today's step on the before runs, the held step on the
after runs) or a rebuild's DIR/S.score.json (`--name` picks the file in the
first layout, default structure.json).
"""
from __future__ import annotations

import argparse
import hashlib
import json
import subprocess
import sys
from pathlib import Path

MERGED_IOU = 0.5
NOTE_PREFIXES = ("wall thickness:", "rooms:", "room ", "walls:", "plan frame rotation")


def summarise(score: dict, notes: list[str]) -> dict:
    doors = score.get("doors", [])
    found = [d["id"] for d in doors if d["found"]]
    out = {
        "doorsFound": [{"id": d["id"], "closedDetected": d["closedDetected"], "centreErrorM": d["centreErrorM"]} for d in doors if d["found"]],
        "doorsMissed": [d["id"] for d in doors if not d["found"]],
        "doorsDetected": score.get("doorsDetected", 0),
        "falseDoorsAtLeast": max(0, score.get("doorsDetected", 0) - len(found)),
        "roomsTrue": score.get("roomsTrue"),
        "roomsDetected": score.get("roomsDetected"),
        "roomIou": {k: round(v, 3) for k, v in score.get("roomIou", [])},
        "roomsBelow": [k for k, v in score.get("roomIou", []) if v < MERGED_IOU],
        "notes": [n for n in notes if n.startswith(NOTE_PREFIXES) and " outline:" not in n],
    }
    return out


def read_site(scores: Path, notes_dir: Path | None, site: str, name: str) -> dict:
    flat = scores / f"{site}.score.json"
    score = json.loads((flat if flat.exists() else scores / site / name).read_text())
    notes: list[str] = []
    if notes_dir is not None and (notes_dir / f"{site}.notes").exists():
        notes = (notes_dir / f"{site}.notes").read_text().splitlines()
    return summarise(score, notes)


def sites_in(scores: Path, name: str) -> list[str]:
    flat = sorted(p.name[: -len(".score.json")] for p in scores.glob("*.score.json"))
    return flat or sorted(p.name for p in scores.iterdir() if (p / name).exists())


def line(site: str, r: dict) -> str:
    fd = ", ".join(f"{d['id']}{' (closed)' if d['closedDetected'] else ''}" for d in r["doorsFound"]) or "none"
    iou = ", ".join(f"{k} {v:.2f}" for k, v in r["roomIou"].items())
    return (f"{site}: doors found [{fd}]; missed {r['doorsMissed'] or 'none'}; {r['doorsDetected']} detected, "
            f"at least {r['falseDoorsAtLeast']} false; rooms {r['roomsDetected']} of {r['roomsTrue']} ({iou}); "
            f"below {MERGED_IOU}: {r['roomsBelow'] or 'none'}")


def cmd_table(a) -> int:
    scores = Path(a.scores)
    notes = Path(a.notes) if a.notes else (scores if any(scores.glob("*.notes")) else None)
    rows = {s: read_site(scores, notes, s, a.name) for s in sites_in(scores, a.name)}
    for s, r in rows.items():
        print(line(s, r))
        for n in r["notes"]:
            print(f"    {n}")
    if a.out:
        Path(a.out).write_text(json.dumps({"scores": str(scores), "mergedIou": MERGED_IOU, "sites": rows}, indent=1))
    return 0


def cmd_rebuild(a) -> int:
    runs, out = Path(a.runs), Path(a.out)
    out.mkdir(parents=True, exist_ok=False)
    sites = sorted(p.name for p in runs.iterdir() if (p / f"mapping_{p.name}_sitemap.json").exists())
    rec = {"bin": a.bin, "binSha256": hashlib.sha256(Path(a.bin).read_bytes()).hexdigest(), "runs": str(runs), "sites": {}}
    for s in sites:
        cmd = [a.bin, "--dir", str(runs / s), "--name", f"mapping_{s}", "--site", s, "--run-frame", "--out", str(out / f"{s}.json")]
        with open(out / f"{s}.score.json", "w") as so, open(out / f"{s}.notes", "w") as se:
            r = subprocess.run(["nice", "-n", "19", *cmd], stdout=so, stderr=se, cwd="/")
        rec["sites"][s] = {"cmd": cmd, "status": r.returncode}
        if r.returncode != 0:
            raise SystemExit(f"{s}: exit {r.returncode} (see {out / (s + '.notes')})")
    (out / "rebuild.json").write_text(json.dumps(rec, indent=1))
    return cmd_table(argparse.Namespace(scores=str(out), notes=str(out), name="structure.json", out=str(out / "table.json")))


def self_test() -> int:
    score = {
        "doors": [
            {"id": "door-living", "found": False, "closedDetected": False, "centreErrorM": None},
            {"id": "door-bath", "found": True, "closedDetected": False, "centreErrorM": 0.03},
            {"id": "door-entry", "found": True, "closedDetected": True, "centreErrorM": 0.08},
        ],
        "doorsDetected": 4,
        "roomsTrue": 3,
        "roomsDetected": 2,
        "roomIou": [["bedroom", 0.57], ["bathroom", 0.81], ["living", 0.25]],
    }
    notes = ["wall thickness: 0.68 m of straight wall measured", "room 0 outline: 1000 sides", "room 0: found after erosion 10 at 4.99 m²",
             "between rooms 0 and 1: a 0.80 m door", "furniture: x"]
    r = summarise(score, notes)
    assert r["doorsMissed"] == ["door-living"] and [d["id"] for d in r["doorsFound"]] == ["door-bath", "door-entry"], r
    assert r["falseDoorsAtLeast"] == 2 and r["roomsBelow"] == ["living"], r
    assert r["notes"] == ["wall thickness: 0.68 m of straight wall measured", "room 0: found after erosion 10 at 4.99 m²"], r["notes"]
    assert "at least 2 false" in line("night", r) and "below 0.5: ['living']" in line("night", r)
    print("sim_doors self-test ok")
    return 0


def main(argv=None) -> int:
    argv = sys.argv[1:] if argv is None else argv
    if argv == ["--self-test"]:
        return self_test()
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = ap.add_subparsers(dest="cmd", required=True)
    rb = sub.add_parser("rebuild")
    rb.add_argument("--bin", required=True)
    rb.add_argument("--runs", required=True)
    rb.add_argument("--out", required=True, help="a new directory")
    t = sub.add_parser("table")
    t.add_argument("--scores", required=True)
    t.add_argument("--notes", default=None)
    t.add_argument("--name", default="structure.json")
    t.add_argument("--out", default=None)
    a = ap.parse_args(argv)
    return {"rebuild": cmd_rebuild, "table": cmd_table}[a.cmd](a)


if __name__ == "__main__":
    sys.exit(main())
