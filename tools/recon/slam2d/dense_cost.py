"""Projected CPU time and memory of the old product binary (the dense back-end, T1's) on logs it
has not run on, from its measured cost on the logs it has. A projection, not a run.

    python -I dense_cost.py --calibration aces=T1/product/aces.json ... --fit intel \\
        --project mit-killian=PORT_RUN/product/mit-killian.json --project fr-clinic=... --out proj.json [--markdown proj.md]
    python -I test_dense_cost.py                                                (self-test)

The old back-end (graph.rs before the port): every accepted loop closure re-optimises the
whole graph with up to 6 Gauss-Newton iterations, each a dense (3n)^2 normal matrix built anew
and factorised by a dense Cholesky, O((3n)^3), n = the keyframes then; finish() runs up to 30
such iterations over all N keyframes. So, per run:

    process CPU ~ f * scans + kappa * sum over closures of (3 n_k)^3      (n_k: from_kf + 1)
    finish CPU  ~ phi * (3 N)^3

kappa and phi are fitted on the --fit log (the engineering review's basis: intel, the costliest), f
by least squares over every calibration log given kappa; the other logs are predicted with the
fitted constants and their errors reported, as the model's check. A log not run has no
closures to sum, so the sum is C * tau * (3N)^3 with C = rho * N closures; rho (closures per
keyframe) and tau (sum (3 n_k)^3 / (C (3N)^3): how late they fall) span what the calibration
logs measured, and N is the keyframe count the port made on that log (the same keyframe rule:
on aces 1069 old, 1077 port). Peak memory: the dense normal matrix, 8 (3N)^2 bytes (allocated
per iteration), plus the occupancy grid at the run's extent, 8 bytes a cell (logodds f32 and
first_seen_s f32), twice while a rebuild holds the new grid beside the old.
"""

from __future__ import annotations

import argparse
import json
import statistics
import sys

GB = 1e9


def facts(run: dict) -> dict:
    lc = run["loop_closures"]
    N = run["keyframes"]
    rt = run["runtime"]
    s3 = sum((3 * (c["from_kf"] + 1)) ** 3 for c in lc)
    return {"scans": run["scans"], "keyframes": N, "closures": len(lc), "sum_d3": float(s3), "final_d3": float((3 * N) ** 3),
            "process_s": rt["process_wall_s"], "finish_s": rt["with_finish_wall_s"] - rt["process_wall_s"], "cpu_s": rt["thread_cpu_s"],
            "log_duration_s": rt["log_duration_s"], "rho": len(lc) / N, "tau": s3 / (len(lc) * (3 * N) ** 3) if lc else None}


def fit(cal: dict[str, dict], on: str) -> dict:
    """kappa and phi from the fit log, f by least squares over all logs. The model passes exactly
    through the fit log: kappa = (process_fit - f scans_fit) / sum_fit, so for every log
    process_i - process_fit sum_i / sum_fit = f (scans_i - scans_fit sum_i / sum_fit), a
    one-parameter least squares in f (f >= 0)."""
    c = cal[on]
    a = [l["scans"] - c["scans"] * l["sum_d3"] / c["sum_d3"] for l in cal.values()]
    b = [l["process_s"] - c["process_s"] * l["sum_d3"] / c["sum_d3"] for l in cal.values()]
    f = max(0.0, sum(x * y for x, y in zip(a, b)) / sum(x * x for x in a))
    kappa = (c["process_s"] - f * c["scans"]) / c["sum_d3"]
    phi = c["finish_s"] / c["final_d3"]
    check = {n: {"process_measured_s": l["process_s"], "process_predicted_s": f * l["scans"] + kappa * l["sum_d3"],
                 "finish_measured_s": l["finish_s"], "finish_predicted_s": phi * l["final_d3"]} for n, l in cal.items()}
    return {"fit_on": on, "f_s_per_scan": f, "kappa_s_per_d3": kappa, "phi_s_per_d3": phi, "check": check}


def project(model: dict, cal: dict[str, dict], N: int, scans: int, half_extent_m: float, res_m: float = 0.04) -> dict:
    rhos = sorted(l["rho"] for l in cal.values())
    taus = sorted(l["tau"] for l in cal.values() if l["tau"] is not None)
    d3 = float((3 * N) ** 3)
    fit_log = cal[model["fit_on"]]

    def cpu(rho, tau):
        C = rho * N
        return {"rho": rho, "tau": tau, "closures": C, "cpu_s": model["f_s_per_scan"] * scans + model["kappa_s_per_d3"] * C * tau * d3 + model["phi_s_per_d3"] * d3}

    cells = (2 * half_extent_m / res_m) ** 2
    return {"keyframes": N, "scans": scans, "dense_dim": 3 * N,
            "cases": {"low (fewest, earliest closures)": cpu(rhos[0], taus[0]),
                      "central (median rho, median tau)": cpu(statistics.median(rhos), statistics.median(taus)),
                      f"as on {model['fit_on']}": cpu(fit_log["rho"], fit_log["tau"]),
                      "high (most, latest closures)": cpu(rhos[-1], taus[-1])},
            "one_full_closure_optimise_s": model["kappa_s_per_d3"] * d3, "finish_s": model["phi_s_per_d3"] * d3,
            "memory": {"dense_normal_matrix_gb": 8 * (3 * N) ** 2 / GB, "occupancy_grid_gb": 8 * cells / GB,
                       "peak_gb": (8 * (3 * N) ** 2 + 2 * 8 * cells) / GB, "half_extent_m": half_extent_m}}


def markdown(out: dict) -> str:
    m = out["model"]
    lines = [f"Fit on {m['fit_on']}: f = {m['f_s_per_scan']:.4f} s/scan, kappa = {m['kappa_s_per_d3']:.4e} s per (3n)^3 per closure, "
             f"phi = {m['phi_s_per_d3']:.4e} s per (3N)^3 at finish", "",
             "| calibration log | process s measured / predicted | finish s measured / predicted | closures / keyframe (rho) | tau |", "|---|---|---|---|---|"]
    for n, c in m["check"].items():
        l = out["calibration"][n]
        tau = "" if l["tau"] is None else f"{l['tau']:.3f}"
        lines.append(f"| {n} | {c['process_measured_s']:.0f} / {c['process_predicted_s']:.0f} | {c['finish_measured_s']:.0f} / {c['finish_predicted_s']:.0f} | "
                     f"{l['rho']:.4f} | {tau} |")
    lines += ["", "| log | keyframes N | case | closures | CPU h | peak memory GB |", "|---|---|---|---|---|---|"]
    for n, p in out["projections"].items():
        for case, c in p["cases"].items():
            lines.append(f"| {n} | {p['keyframes']} | {case} | {c['closures']:.0f} | {c['cpu_s'] / 3600:.1f} | {p['memory']['peak_gb']:.2f} |")
    for case in next(iter(out["projections"].values()))["cases"]:
        lines.append(f"| both | | {case} | | {sum(p['cases'][case]['cpu_s'] for p in out['projections'].values()) / 3600:.1f} | |")
    return "\n".join(lines) + "\n"


def main(argv=None) -> int:
    ap = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    ap.add_argument("--calibration", action="append", required=True, help="NAME=RUN_JSON of the old binary")
    ap.add_argument("--fit", required=True, help="the calibration log the constants are fitted on")
    ap.add_argument("--project", action="append", required=True, help="NAME=RUN_JSON of the port on that log (keyframes, scans, extent)")
    ap.add_argument("--out", required=True)
    ap.add_argument("--markdown")
    a = ap.parse_args(argv)
    cal, src = {}, {}
    for s in a.calibration:
        n, _, p = s.partition("=")
        with open(p) as f:
            cal[n] = facts(json.load(f))
        src[n] = p
    model = fit(cal, a.fit)
    proj = {}
    for s in a.project:
        n, _, p = s.partition("=")
        with open(p) as f:
            r = json.load(f)
        proj[n] = {"port_run": p, **project(model, cal, r["keyframes"], r["scans"], r["config"]["map_half_extent_m"], r["config"]["map_res_m"])}
    out = {"what": "projection of the old dense back-end's CPU and memory; not a run", "calibration_runs": src, "calibration": cal, "model": model, "projections": proj}
    with open(a.out, "w") as f:
        json.dump(out, f, indent=1)
    md = markdown(out)
    if a.markdown:
        with open(a.markdown, "w") as f:
            f.write(md)
    print(md)
    return 0


if __name__ == "__main__":
    sys.exit(main())
