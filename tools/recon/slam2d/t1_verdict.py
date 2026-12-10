"""Gate T1's table and verdict from the scores run_t1.py wrote.

The rule, as pre-registered (docs/results/recon_eval_preregistration.md, T1): "Pass if on
every log our translational mean error is at most 1.5 times Cartographer's and at most
slam_toolbox's [D]."

    python -I t1_verdict.py --run RUN --names aces,intel,mit-csail,fr079 [--out t1.json] [--markdown t1.md]
                            [--scores-dir scores-global] [--label held-out]
"""

from __future__ import annotations

import argparse
import json
import os
import sys

SYSTEMS = ("product", "cartographer", "slam_toolbox")
CARTOGRAPHER_FACTOR = 1.5


def verdict(means: dict[str, float]) -> dict:
    """One log's verdict from the translational mean error (m) of each system."""
    p, c, s = means["product"], means["cartographer"], means["slam_toolbox"]
    vs_c, vs_s = p <= CARTOGRAPHER_FACTOR * c, p <= s
    return {"product_vs_1.5x_cartographer": vs_c, "product_vs_slam_toolbox": vs_s, "pass": vs_c and vs_s,
            "ratio_to_cartographer": p / c if c > 0 else None, "ratio_to_slam_toolbox": p / s if s > 0 else None}


# Rows beside the gated three, never deciding anything: the log's odometry scored the same way,
# and the two ungated sensitivity runs (run_t1.py variants).
EXTRA = ("odometry", "cartographer-odom", "product-instant", "product-c1")
RUN_JSON = {"product": ("product", "{n}.json"), "cartographer": ("cartographer", "{n}.cartographer.json"),
            "slam_toolbox": ("slam_toolbox", "{n}.slam_toolbox.json"), "cartographer-odom": ("cartographer-odom", "{n}.cartographer.json"),
            "product-instant": ("product-instant", "{n}.json"), "product-c1": ("product-c1", "{n}.json")}


def runtime(system: str, r: dict) -> dict:
    """(CPU s, wall s) as each run records them: the product's thread CPU (it is single-threaded),
    Cartographer's container cgroup CPU, slam_toolbox's node process CPU."""
    if system.startswith("product"):
        return {"cpu_s": r["runtime"].get("thread_cpu_s"), "wall_s": r["runtime"]["with_finish_wall_s"]}
    if system.startswith("cartographer"):
        return {"cpu_s": r.get("container_cpu_s"), "wall_s": r.get("wall_s")}
    return {"cpu_s": r.get("node_cpu_s"), "wall_s": r.get("play_wall_s")}


def run_facts(system: str, r: dict) -> dict:
    """What each run says about its own input, as recorded, unadjusted: the product's laser
    messages, the scans it processed, the difference, and whether its map's observed cells
    reach the grid's edge (a map too small for the log); slam_toolbox's scans in the graph and
    the scans Karto refused for their beam count (slam_toolbox_offline.sh)."""
    if system.startswith("product"):
        lasers = r["log"]["counts"].get(r["log"]["laser_tag"])
        return {"laser_messages": lasers, "scans_processed": r["scans"], "scans_dropped": None if lasers is None else lasers - r["scans"],
                "touches_edge": (r.get("occupancy_bounds") or {}).get("touches_edge"), "map_half_extent_m": r["config"]["map_half_extent_m"],
                "scan_timing": (r.get("input") or {}).get("scan_timing")}
    if system == "slam_toolbox":
        return {"scans_in_graph": r.get("scans_in_graph"), "beam_count_rejections": r.get("beam_count_rejections")}
    return {}


def facts_cell(f: dict) -> str:
    if "scans_dropped" in f:
        return f"{f['scans_dropped']} dropped of {f['laser_messages']}; edge {'yes' if f['touches_edge'] else 'no'}"
    if "scans_in_graph" in f:
        rej = f.get("beam_count_rejections")
        return f"{f['scans_in_graph']} in graph; {'?' if rej is None else rej} beam-count refusals"
    return ""


def load(run: str, name: str, system: str, scores_dir: str = "scores") -> dict | None:
    """One system's row on one log; None when it has no score (e.g. a run that did not finish).
    `scores_dir`: the directory under RUN holding the scores (run_t1.py score --scores-dir)."""
    path = os.path.join(run, scores_dir, f"{name}.{system}.json")
    if not os.path.exists(path):
        return None
    with open(path) as f:
        score = json.load(f)
    row = {"system": system, "relations": score["relations"], "scored": score["scored"], "endpoints": score["endpoints"]}
    for k in ("translational_m", "rotational_deg", "translational_sq_m2", "rotational_sq_deg2"):
        row[k] = {"mean": score[k]["mean"], "std": score[k]["std"]}
    gaps = score.get("by_time_gap", {})
    row["by_time_gap_trans_mean_m"] = {k: gaps[k]["translational_m"].get("mean") for k in ("short", "long") if k in gaps}
    if system in RUN_JSON:
        d, f = RUN_JSON[system]
        rp = os.path.join(run, d, f.format(n=name))
        if os.path.exists(rp):
            with open(rp) as fh:
                r = json.load(fh)
            row["runtime"] = runtime(system, r)
            row["run_facts"] = run_facts(system, r)
    return row


def table(run: str, names: list[str], scores_dir: str = "scores", label: str | None = None, baselines_run: str | None = None,
          ungated: bool = False) -> dict:
    """Every log's rows and verdict. `baselines_run`: read every row but the product's runs
    (product, product-*) from that run instead (the seen logs' re-run of the port beside T1's own
    baseline runs, which are not repeated)."""
    logs = []
    for name in names:
        src = lambda s: run if baselines_run is None or s.startswith("product") else baselines_run  # noqa: E731
        rows = {s: load(src(s), name, s, scores_dir) for s in (*SYSTEMS, *EXTRA)}
        if any(rows[s] is None for s in SYSTEMS):
            # A system with no trajectory cannot meet the rule; a missing product fails the log.
            v = {"pass": False, "missing": [s for s in SYSTEMS if rows[s] is None]}
        else:
            v = verdict({s: rows[s]["translational_m"]["mean"] for s in SYSTEMS})
        logs.append({"log": name, "rows": rows, "verdict": v})
    t = {"rule": "pass if on every log the product's translational mean error <= 1.5 x Cartographer's and <= slam_toolbox's",
         "label": label, "scores_dir": scores_dir, "run": run, "baselines_run": baselines_run, "logs": logs,
         "pass": all(l["verdict"]["pass"] for l in logs)}
    return ungate(t) if ungated else t


def ungate(t: dict) -> dict:
    """A table that decides nothing (another relations file of a log, e.g. fr-clinic's global
    one): the rule's outcome kept only as "would_pass", never as "pass", and said so."""
    for l in t["logs"]:
        l["verdict"]["would_pass"] = l["verdict"].pop("pass")
    t["would_pass"] = t.pop("pass")
    t["ungated"] = "rule applied for reference only (ungated, decides nothing)"
    return t


def markdown(t: dict) -> str:
    ungated = "ungated" in t
    head =f"{t['label']} (scores: {t.get('scores_dir', 'scores')})" if t.get("label") else None
    if head and t.get("baselines_run"):
        head += f"; every row but the product's from {t['baselines_run']}"
    out = ([head, ""] if head else []) + [
           "| log | system | trans. error m (mean ± std) | rot. error deg (mean ± std) | trans.² m² | rot.² deg² | relations | "
           "trans. m, gap < 2 s / ≥ 2 s | CPU s | wall s | scans, map edge | T1 |",
           "|---|---|---|---|---|---|---|---|---|---|---|---|"]
    fmt = lambda v, p=0: "" if v is None else f"{v:.{p}f}"  # noqa: E731
    for l in t["logs"]:
        for s in (*SYSTEMS, *EXTRA):
            r = l["rows"][s]
            label = s if s in SYSTEMS else f"{s} (ungated)"
            # An ungated table marks no row: it decides nothing.
            mark = ("pass" if l["verdict"]["pass"] else "FAIL") if s == "product" and not ungated else ""
            if r is None:
                if s in SYSTEMS:
                    out.append(f"| {l['log']} | {label} | no trajectory | | | | | | | | | {mark} |")
                continue
            tm, rm = r["translational_m"], r["rotational_deg"]
            rt = r.get("runtime", {})
            g = r.get("by_time_gap_trans_mean_m", {})
            out.append(f"| {l['log']} | {label} | {tm['mean']:.4f} ± {tm['std']:.4f} | {rm['mean']:.3f} ± {rm['std']:.3f} | "
                       f"{r['translational_sq_m2']['mean']:.5f} | {r['rotational_sq_deg2']['mean']:.3f} | {r['scored']} | "
                       f"{fmt(g.get('short'), 3)} / {fmt(g.get('long'), 3)} | {fmt(rt.get('cpu_s'))} | {fmt(rt.get('wall_s'))} | "
                       f"{facts_cell(r.get('run_facts', {}))} | {mark} |")
    if ungated:
        out.append(f"\nT1 {t['ungated']}: would {'pass' if t['would_pass'] else 'fail'} ({t['rule']})")
    else:
        out.append(f"\nT1: {'PASS' if t['pass'] else 'FAIL'} ({t['rule']})")
    return "\n".join(out) + "\n"


def main(argv=None) -> int:
    ap = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    ap.add_argument("--run", required=True)
    ap.add_argument("--names", required=True)
    ap.add_argument("--scores-dir", default="scores", help="the directory under RUN holding the scores")
    ap.add_argument("--label", help="a heading for the table, e.g. 'held-out' or 'seen (decides nothing)'")
    ap.add_argument("--baselines-run", help="read every row but the product's runs from this run")
    ap.add_argument("--ungated", action="store_true", help="a table that decides nothing: no row mark, the rule's outcome as 'would pass/fail'")
    ap.add_argument("--out")
    ap.add_argument("--markdown")
    a = ap.parse_args(argv)
    t = table(a.run, a.names.split(","), a.scores_dir, a.label, a.baselines_run, a.ungated)
    md = markdown(t)
    print(md)
    if a.out:
        with open(a.out, "w") as f:
            json.dump(t, f, indent=1)
    if a.markdown:
        with open(a.markdown, "w") as f:
            f.write(md)
    return 0


if __name__ == "__main__":
    sys.exit(main())
