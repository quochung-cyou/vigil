"""R1 on ARKitScenes (Amendment 1 of docs/results/recon_eval_preregistration.md): room kinds.
Internal, non-commercial diagnostic.

  python -I score_r1.py --gt DIR --sitemap TEMPLATE --out OUT.json [--label NAME]

DIR is gt_arkit.py's output (<scan>/gt.json); TEMPLATE the product's site map per scan, with
{scan} in it (handheld: runs/recon/arkitscenes/{scan}/gt/keyframes/ours_sitemap.json; robot rig:
runs/rig/arkitscenes/{scan}/robot/run/ours_sitemap.json).

- a scan is a bathroom if its annotation holds a toilet or a bathtub box [D, Amendment 1];
- the product calls a scan a bathroom if any room of its site map has kind Bathroom;
- pass: at least 70 % of the bathroom scans called a bathroom, at most 10 % of the others;
- reported beside it: the hard negatives (a sink, no toilet or bathtub) on their own;
- a scan left out by the ground truth (pose check over 2 cm, no manifest) is named and not
  scored; a scan without a product site map is named and not scored;
- per scan, what the bathroom rule reads from the map (its rooms' areas and kinds, its doors),
  and their summary ("structure"): maps by room count, maps with a room of 2-6 m² (the rule's
  small room, sitemap.rs kinds_of_rooms), maps with a door, the published room kinds (per room).
"""
from __future__ import annotations

import argparse
import json
import sys
from pathlib import Path

TPR_MIN = 0.70
FPR_MAX = 0.10


SMALL_ROOM_M2 = (2.0, 6.0)  # sitemap.rs kinds_of_rooms: "A bathroom is small [D: en-suite care bathrooms 2–6 m²]"


def called_bathroom(sitemap: dict) -> bool:
    return any(r.get("kind") == "Bathroom" for r in sitemap.get("rooms", []))


def map_structure(sitemap: dict) -> dict:
    """What the site map holds that the bathroom rule reads: its rooms (area, kind) and doors."""
    rooms = sitemap.get("rooms", [])
    return {"rooms": len(rooms), "room_areas_m2": [r.get("areaM2") for r in rooms],
            "room_kinds": [r.get("kind") for r in rooms], "doors": len(sitemap.get("doors", []))}


def structure_summary(rows: list[dict]) -> dict:
    """Over the scored maps: maps by room count, maps with a room of 2-6 m² (inclusive), maps with
    a door, and the kinds the rooms were published with (None as "none"), counted per room."""
    by_count = {"0": 0, "1": 0, "2": 0, "more": 0}
    kinds: dict[str, int] = {}
    for r in rows:
        by_count[str(r["rooms"]) if r["rooms"] <= 2 else "more"] += 1
        for k in r["room_kinds"]:
            kinds[k or "none"] = kinds.get(k or "none", 0) + 1
    lo, hi = SMALL_ROOM_M2
    return {"maps": len(rows), "maps_by_room_count": by_count,
            "maps_with_a_room_2_6_m2": sum(any(a is not None and lo <= a <= hi for a in r["room_areas_m2"]) for r in rows),
            "maps_with_a_door": sum(r["doors"] > 0 for r in rows), "published_room_kinds": dict(sorted(kinds.items()))}


def score(rows: list[dict]) -> dict:
    pos = [r for r in rows if r["bathroom"]]
    neg = [r for r in rows if not r["bathroom"]]
    hard = [r for r in neg if r["has_sink"]]
    rate = lambda xs: (sum(r["called"] for r in xs) / len(xs)) if xs else None  # noqa: E731
    tpr, fpr = rate(pos), rate(neg)
    return {"bathroom_scans": len(pos), "other_scans": len(neg), "called_of_bathrooms": tpr, "called_of_others": fpr,
            "called_of_hard_negatives": rate(hard), "hard_negatives": len(hard),
            "pass": None if tpr is None or fpr is None else bool(tpr >= TPR_MIN and fpr <= FPR_MAX)}


def main(argv=None) -> int:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--gt", required=True)
    ap.add_argument("--sitemap", required=True, help="path template with {scan}")
    ap.add_argument("--label", default="")
    ap.add_argument("--note", action="append", default=[], metavar="KEY=VALUE", help="provenance recorded in the output (the binary and its sha256 ...)")
    ap.add_argument("--out", required=True)
    a = ap.parse_args(argv)
    rows, left_out, no_run = [], {}, []
    for g in sorted(Path(a.gt).glob("*/gt.json"), key=lambda p: int(p.parent.name) if p.parent.name.isdigit() else p.parent.name):
        gt = json.loads(g.read_text())
        scan = gt["scene"]
        if gt.get("left_out"):
            left_out[scan] = gt["left_out"]
            continue
        sm = Path(a.sitemap.format(scan=scan))
        if not sm.exists():
            no_run.append(scan)
            continue
        sitemap = json.loads(sm.read_text())
        rows.append({"scan": scan, "bathroom": gt["bathroom"], "has_sink": "sink" in gt["classes_found"],
                     "called": called_bathroom(sitemap), **map_structure(sitemap)})
    out = {"label": a.label, "internal": True, "provenance": dict(n.split("=", 1) for n in a.note), "rule": "bathroom: a toilet or bathtub box; called: any room of kind Bathroom",
           **score(rows), "structure": structure_summary(rows), "left_out": left_out, "no_product_run": no_run, "scans": rows}
    Path(a.out).write_text(json.dumps(out, indent=1))
    print(json.dumps({k: v for k, v in out.items() if k not in ("scans",)}, indent=1))
    return 0


if __name__ == "__main__":
    sys.exit(main())
