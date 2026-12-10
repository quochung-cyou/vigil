"""Real-time factor of product runs on CARMEN logs: the run's CPU seconds over the log's span.

    python -I realtime_factor.py --entry LABEL=CLF,RUN_JSON,STEP_JSON [--entry ...] --out rtf.json [--markdown rtf.md]
    python -I test_realtime_factor.py                                 (self-test, no dataset)

Basis, per entry:
- the log's span: the first and the last laser message's ipc timestamp (FLASER, ROBOTLASER1,
  RAWLASER1-4: the third field from a CARMEN line's end, "ipc_timestamp ipc_hostname
  logger_timestamp"), read from the .clf itself; the run report's own log_duration_s
  (the same span, as vigil_slam_log measured it) beside it as a check;
- CPU s: the run report's runtime.thread_cpu_s (vigil_slam_log's own thread CPU clock; the
  step records carry wall time, not CPU), and the step record that ran it (path, sha256,
  wall seconds, exit status, either field naming: run_t1.py's exit_status/wall_seconds or
  T1's earlier exit_code/wall_s).
RTF = CPU s / span s: below 1 is faster than real time.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import os
import sys

LASER_TAGS = ("FLASER", "ROBOTLASER1", "ROBOTLASER2", "RAWLASER1", "RAWLASER2", "RAWLASER3", "RAWLASER4")


def sha256(path: str) -> str:
    h = hashlib.sha256()
    with open(path, "rb") as f:
        for chunk in iter(lambda: f.read(1 << 20), b""):
            h.update(chunk)
    return h.hexdigest()


def clf_span(clf: str) -> dict:
    """First and last laser ipc timestamp of a CARMEN log, and how many laser messages."""
    first = last = None
    n = 0
    with open(clf, errors="replace") as f:
        for line in f:
            tok = line.split()
            if not tok or tok[0] not in LASER_TAGS or len(tok) < 4:
                continue
            t = float(tok[-3])
            first = t if first is None else first
            last = t
            n += 1
    if n == 0:
        raise ValueError(f"{clf}: no laser message")
    return {"first_laser_ipc_timestamp": first, "last_laser_ipc_timestamp": last, "span_s": last - first, "laser_messages": n}


def scan_timing(report: dict) -> str:
    """The run's scan reading: the port's report names it (input.scan_timing); T1's binary
    marked its instantaneous diagnostic only by the padding (input.pad, --diagnostic-instant-scans)."""
    inp = report.get("input") or {}
    if "scan_timing" in inp:
        return inp["scan_timing"]
    return "instant" if "pad" in inp else "c1"


def entry(label: str, clf: str, run_json: str, step_json: str) -> dict:
    span = clf_span(clf)
    with open(run_json) as f:
        r = json.load(f)
    with open(step_json) as f:
        s = json.load(f)
    cpu = r["runtime"]["thread_cpu_s"]
    return {"label": label, "clf": os.path.abspath(clf), "clf_sha256": sha256(clf), **span,
            "report_log_duration_s": r["runtime"].get("log_duration_s"),
            "run_report": os.path.abspath(run_json), "run_report_sha256": sha256(run_json),
            "scan_timing": scan_timing(r), "map_half_extent_m": r["config"]["map_half_extent_m"],
            "keyframes": r.get("keyframes"), "loop_closures": len(r.get("loop_closures", [])),
            "cpu_s": cpu, "run_wall_s": r["runtime"].get("with_finish_wall_s"),
            "step_record": os.path.abspath(step_json), "step_record_sha256": sha256(step_json),
            "step_wall_s": s.get("wall_seconds", s.get("wall_s")), "step_exit": s.get("exit_status", s.get("exit_code")),
            "slam_log_bin_sha256": (s.get("slam_log_bin") or {}).get("sha256"),
            "rtf_cpu": cpu / span["span_s"]}


def markdown(rows: list[dict]) -> str:
    out = ["| run | log span s (first → last laser ipc timestamp) | laser msgs | CPU s | RTF (CPU / span) | wall s | keyframes | closures | binary | scan timing | half-extent m |",
           "|---|---|---|---|---|---|---|---|---|---|---|"]
    for e in rows:
        out.append(f"| {e['label']} | {e['span_s']:.3f} ({e['first_laser_ipc_timestamp']:.6f} → {e['last_laser_ipc_timestamp']:.6f}) | {e['laser_messages']} | "
                   f"{e['cpu_s']:.1f} | {e['rtf_cpu']:.3f} | {e['run_wall_s']:.1f} | {e['keyframes']} | {e['loop_closures']} | {(e['slam_log_bin_sha256'] or '?')[:8]} | "
                   f"{e['scan_timing']} | {e['map_half_extent_m']:g} |")
    return "\n".join(out) + "\n"


def main(argv=None) -> int:
    ap = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    ap.add_argument("--entry", action="append", required=True, help="LABEL=CLF,RUN_JSON,STEP_JSON")
    ap.add_argument("--out", required=True)
    ap.add_argument("--markdown")
    a = ap.parse_args(argv)
    rows = []
    for e in a.entry:
        label, sep, rest = e.partition("=")
        parts = rest.split(",")
        if not sep or len(parts) != 3:
            ap.error(f"--entry {e!r}: LABEL=CLF,RUN_JSON,STEP_JSON")
        rows.append(entry(label, *parts))
    with open(a.out, "w") as f:
        json.dump({"what": "real-time factor = the run's CPU s (run report runtime.thread_cpu_s) / the log's span (first to last laser ipc timestamp in the .clf)",
                   "runs": rows}, f, indent=1)
    md = markdown(rows)
    if a.markdown:
        with open(a.markdown, "w") as f:
            f.write(md)
    print(md)
    return 0


if __name__ == "__main__":
    sys.exit(main())
