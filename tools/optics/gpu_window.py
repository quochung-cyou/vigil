#!/usr/bin/env python3
"""Run the GPU-Chrome camera check (web/tools/camera_check.mjs) only in the shared GPU's idle windows.

  tools/optics/gpu_window.py --web DIR --apartments apt-1,apt-3 [--out DIR] [--poll-s 60]
        [--max-hours 12] [--idle-util 5] [--idle-polls 2] [--grace-s 120] [--run-timeout-s 900]
        [--port 4431] [--node node]
  tools/optics/gpu_window.py --check        self-test (no GPU, no browser)

This machine's H100 is shared with other sessions' compute jobs. GPU Chrome's WebGL context can't get
its time slice beside a saturating compute job. The driver tears its channel down (Xid 109 CTX SWITCH
TIMEOUT) and every page fails with "Error creating WebGL context": 6 faults in two runs on 2026-11-13.
wgpu compute with short dispatches shares the GPU fine.

So this tool waits for an idle window: no process on the GPU (nvidia-smi pmon) and utilisation at or
below --idle-util % on --idle-polls polls in a row, --poll-s apart. In each window it runs one
apartment's `node tools/camera_check.mjs --apartment A --gl gpu-vulkan --check` from --web, a built
site. It waits for the GPU to be idle again before the next apartment.
- An Xid on a process of our own run stops everything. It is recorded, not retried.
- If another process takes the GPU mid-run, the run may finish within --grace-s. Past that, our own
  run is stopped (abandoned) and the apartment waits for the next window.
- Other sessions' processes are never paused, signalled or reniced.

It writes <out>/<apartment>[-n].log per run and <out>/summary.json. For each apartment the summary
holds the idle window, the boot's Xid count before and after, the new Xid lines, the exit and status,
and drift samples/p50/p95/max/limit at every speed camera_check played. The final stdout line is a
one-line verdict.
"""
from __future__ import annotations

import argparse
import datetime as dt
import json
import os
import re
import signal
import subprocess
import sys
import time
import unittest
from pathlib import Path

XID_RE = re.compile(r"Xid \(PCI:[^)]*\): (\d+), pid=(\d+), name=([^,]+)")
DRIFT_RE = re.compile(
    r"drift at (\d+)× in clip (\S+): (\d+) samples over ([\d.]+) s of recording, "
    r"p50 ([\d.]+|NaN) s, p95 ([\d.]+|NaN) s, max ([\d.]+|NaN) s \(limit ([\d.]+) s\)"
)


def utc_now() -> str:
    return dt.datetime.now(dt.timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ")


def parse_pmon(text: str) -> list[tuple[int, str]]:
    """(pid, C/G type) of every process `nvidia-smi pmon -c 1 -s u` lists; [] when the GPU has none."""
    out = []
    for line in text.splitlines():
        f = line.split()
        if not f or f[0].startswith("#") or len(f) < 3 or f[1] == "-":
            continue
        out.append((int(f[1]), f[2]))
    return out


def parse_xid(line: str) -> tuple[int, int, str] | None:
    """(xid, pid, process name) of a kernel Xid line, else None."""
    m = XID_RE.search(line)
    return (int(m.group(1)), int(m.group(2)), m.group(3).strip()) if m else None


def parse_drift(text: str) -> dict[str, dict]:
    """camera_check's drift lines by speed: samples, advanced_s, p50, p95, max, limit (s)."""
    num = lambda s: None if s == "NaN" else float(s)  # noqa: E731
    out = {}
    for m in DRIFT_RE.finditer(text):
        out[f"{m.group(1)}x"] = {
            "clip": m.group(2),
            "samples": int(m.group(3)),
            "advanced_s": float(m.group(4)),
            "p50_s": num(m.group(5)),
            "p95_s": num(m.group(6)),
            "max_s": num(m.group(7)),
            "limit_s": float(m.group(8)),
        }
    return out


def is_idle(procs: list[tuple[int, str]], util: int | None, mine: set[int], idle_util: int) -> bool:
    """No process but ours on the GPU, and utilisation at most idle_util %."""
    return util is not None and util <= idle_util and all(p in mine for p, _ in procs)


def should_abandon(other_since: float | None, now: float, grace_s: float) -> bool:
    """Another process has held the GPU for longer than the grace while our run goes on."""
    return other_since is not None and now - other_since > grace_s


def descendants(root: int) -> set[int]:
    """root and every live process below it (from /proc)."""
    parent: dict[int, int] = {}
    for d in Path("/proc").iterdir():
        if not d.name.isdigit():
            continue
        try:
            stat = (d / "stat").read_text()
        except OSError:
            continue
        # pid (comm) state ppid ...; comm may hold spaces or parentheses.
        parent[int(d.name)] = int(stat[stat.rindex(")") + 2 :].split()[1])
    out, frontier = {root}, [root]
    while frontier:
        p = frontier.pop()
        for c, pp in parent.items():
            if pp == p and c not in out:
                out.add(c)
                frontier.append(c)
    return out


def gpu_state() -> tuple[list[tuple[int, str]], int | None]:
    pm = subprocess.run(["nvidia-smi", "pmon", "-c", "1", "-s", "u"], capture_output=True, text=True, timeout=60)
    q = subprocess.run(
        ["nvidia-smi", "--query-gpu=utilization.gpu", "--format=csv,noheader,nounits"],
        capture_output=True, text=True, timeout=60,
    )
    try:
        util = int(q.stdout.split()[0])
    except (IndexError, ValueError):
        util = None
    return parse_pmon(pm.stdout), util


def gpu_apps() -> dict[int, tuple[str, int]]:
    """pid → (process path, MiB) of the GPU's compute processes."""
    r = subprocess.run(["nvidia-smi", "--query-compute-apps=pid,process_name,used_memory", "--format=csv,noheader,nounits"],
                       capture_output=True, text=True, timeout=60)
    out = {}
    for line in r.stdout.splitlines():
        parts = [p.strip() for p in line.split(",")]
        if len(parts) == 3 and parts[0].isdigit():
            out[int(parts[0])] = (parts[1], int(parts[2]) if parts[2].isdigit() else -1)
    return out


def process_label(path: str) -> str:
    """A process's short name: its project directory, e.g. ~/baselines/uni3c/.venv/bin/python → baselines/uni3c."""
    p = path.split("/.venv/")[0] if "/.venv/" in path else path
    home = str(Path.home()) + "/"
    return p[len(home):] if p.startswith(home) else p


def occupancy_line(at: str, util: int | None, procs: list[tuple[int, str]], apps: dict[int, tuple[str, int]]) -> str:
    """One poll: UTC time, utilisation %, and pid:type:label:MiB for every process on the GPU."""
    items = [f"{pid}:{typ}:{process_label(apps.get(pid, ('?', -1))[0])}:{apps.get(pid, ('?', -1))[1]}" for pid, typ in procs]
    return f"{at}\t{'' if util is None else util}\t{';'.join(items)}"


def occupancy_summary(lines: list[str], idle_util: int = 5) -> dict:
    """What held the GPU over a watch: per process label, the polls it was present in, first and last
    seen and peak MiB; and the polls that met the idle rule, with the longest idle run."""
    per: dict[str, dict] = {}
    polls = idle = run = longest = 0
    first = last = None
    for line in lines:
        cols = line.rstrip("\n").split("\t")
        if len(cols) < 3 or not cols[0]:
            continue
        at, util, items = cols[0], (int(cols[1]) if cols[1] else None), [i for i in cols[2].split(";") if i]
        polls += 1
        first, last = first or at, at
        for it in items:
            _, _, label, mem = it.split(":", 3)
            p = per.setdefault(label, {"polls": 0, "first": at, "last": at, "peak_mib": -1})
            p["polls"] += 1
            p["last"] = at
            p["peak_mib"] = max(p["peak_mib"], int(mem))
        if not items and util is not None and util <= idle_util:
            idle += 1
            run += 1
            longest = max(longest, run)
        else:
            run = 0
    return {"polls": polls, "first": first, "last": last, "idle_polls": idle, "longest_idle_run": longest, "processes": per}


def journal_xids(*since: str) -> list[str]:
    """Kernel Xid lines of this boot (about 10 s on this machine), or since a UTC time (milliseconds)."""
    window = ["--since", f"{since[0]} UTC"] if since else ["-b"]
    r = subprocess.run(["journalctl", "-k", *window, "--no-pager", "-o", "short-iso", "--grep", "Xid"],
                       capture_output=True, text=True, timeout=120)
    return [l for l in r.stdout.splitlines() if "Xid" in l]


def stop_tree(session: int, pids: set[int]) -> None:
    """Stop our own run: its session (started with start_new_session) and every process seen below it.
    Never anyone else's: the pids come from our subprocess tree."""
    for sig in (signal.SIGTERM, signal.SIGKILL):
        try:
            os.killpg(session, sig)
        except ProcessLookupError:
            pass
        for p in pids:
            try:
                os.kill(p, sig)
            except ProcessLookupError:
                pass
        time.sleep(5)


SMOKE_LABEL = "SwiftShader smoke, not the GPU drift check"
SHOT_RE = re.compile(r"t=([\d.]+): .*?video (none|[\d.]+)(?: s)?(?: \(([\d.]+) frames from t\))?\s*$")
GROSS_S = 1.0  # a smoke judges only order-of-magnitude failures: seconds, not frames


def camera_cmd(args, apartment: str, gl: str, port: int, timeout_ms: int, shots: Path) -> list[str]:
    return [args.node, "tools/camera_check.mjs", "--apartment", apartment, "--gl", gl, "--check",
            "--timeout", str(timeout_ms), "--port", str(port), "--out", str(shots)]


def parse_shots(text: str) -> list[dict]:
    """camera_check's paused-shot lines: t, the panel's video time (None: no video), frames from t."""
    out = []
    for line in text.splitlines():
        m = SHOT_RE.search(line.strip())
        if m and "drift at" not in line:
            out.append({"t": float(m.group(1)), "video_s": None if m.group(2) == "none" else float(m.group(2)),
                        "frames_off": None if m.group(3) is None else float(m.group(3))})
    return out


MIN_CLOCK_RATE = 0.5  # below half of real time the page, not the sync, sets the drift


def clock_rate(speed_key: str, d: dict, sample_s: float) -> float:
    """How fast the page's playback clock ran against real time while sampling. The site's clock steps once
    per rendered frame, at most MAX_REAL_STEP_S (0.25 s, clock.ts) at a time. A page drawing under about
    4 fps therefore runs the clock slower than real time, while its <video> keeps playing at real time."""
    return d["advanced_s"] / (float(speed_key.rstrip("x")) * sample_s)


def smoke_judgement(drift: dict[str, dict], shots: list[dict], fps: float, not_ready: int, sample_s: float = 20) -> str:
    """A software renderer can show honestly that the video plays, the panel follows it and there is no
    gross desync.
    - 'gross desync': a paused-panel offset of GROSS_S or more, or a p95 playing drift of GROSS_S or
      more at a speed whose clock kept at least MIN_CLOCK_RATE of real time.
    - 'inconclusive': a page never came up, a speed got no samples, or the renderer starved the clock
      (playing drift then measures the frame rate, not the sync)."""
    gross = [f"t={s['t']}" for s in shots if s["frames_off"] is not None and s["frames_off"] / fps >= GROSS_S]
    rates = {k: clock_rate(k, d, sample_s) for k, d in drift.items()}
    gross += [k for k, d in drift.items()
              if d["p95_s"] is not None and d["p95_s"] >= GROSS_S and rates[k] >= MIN_CLOCK_RATE]
    if gross:
        return "gross desync: " + ", ".join(gross)
    notes = []
    if not_ready:
        notes.append(f"{not_ready} page(s) never ready")
    silent = [k for k, d in drift.items() if not d["samples"] or d["advanced_s"] < 1]
    if silent:
        notes.append(f"no samples at {silent}")
    starved = [f"{k} clock at {rates[k]:.2f}x real time" for k in drift if k not in silent and rates[k] < MIN_CLOCK_RATE]
    if starved:
        notes.append("renderer starved the clock (" + ", ".join(starved) + "), so playing drift is not measurable")
    if not drift:
        notes.append("no drift lines")
    paused = f"paused panels on their frame ({len(shots)} shots, max {max((s['frames_off'] or 0) for s in shots):.2f} frames off)" if shots else ""
    if notes:
        return "inconclusive: " + "; ".join(notes) + (f"; {paused}" if paused else "")
    return "plays and follows, no gross desync" + (f"; {paused}" if paused else "")


MEASURED_RATE = 0.9  # engineering review, 2026-11-14: only a clock at 0.9x real time or faster measures drift
MIN_MEASURED_SAMPLES = 20  # camera_check's MIN_SAMPLES


def measured_drift(drift: dict[str, dict], sample_s: float = 20, min_rate: float = MEASURED_RATE) -> dict[str, dict]:
    """Per speed: the clock rate reached, whether that measures drift (rate >= min_rate), and if so whether
    the drift passes camera_check's own limit (p95 <= limit, at least MIN_MEASURED_SAMPLES in the clip)."""
    out = {}
    for k, d in drift.items():
        rate = clock_rate(k, d, sample_s)
        measured = rate >= min_rate
        ok = measured and d["p95_s"] is not None and d["p95_s"] <= d["limit_s"] and d["samples"] >= MIN_MEASURED_SAMPLES
        out[k] = {"clock_rate": round(rate, 3), "measured": measured, "pass": ok if measured else None,
                  "samples": d["samples"], "p50_s": d["p50_s"], "p95_s": d["p95_s"], "max_s": d["max_s"], "limit_s": d["limit_s"]}
    return out


HEADER_RE = re.compile(r"camera_check of (\S+) on (\S+) \((.*)\) at (\d+x\d+);")


def run_label(text: str) -> str:
    """'measured under SwiftShader (CPU WebGL) at WxH, not on a GPU', or the GPU's own name, from camera_check's header."""
    m = HEADER_RE.search(text)
    if not m:
        return "unlabelled (no camera_check header)"
    if "SwiftShader" in m.group(3):
        return f"measured under SwiftShader (CPU WebGL) at {m.group(4)}, not on a GPU"
    return f"measured on {m.group(3)} at {m.group(4)}"


class Smoke:
    """The SwiftShader smoke run of one apartment at a time, beside the GPU-idle watch."""

    def __init__(self, args, out: Path):
        self.args, self.out = args, out
        self.proc = None
        self.rec: dict = {}
        self.mine: set[int] = set()
        self.fh = None

    def running(self) -> bool:
        return self.proc is not None and self.proc.poll() is None

    def start(self, apartment: str, attempt: int) -> None:
        log = self.out / (f"smoke-{apartment}.log" if attempt == 1 else f"smoke-{apartment}-{attempt}.log")
        self.fh = open(log, "w")
        self.fh.write(f"# {SMOKE_LABEL}\n")
        self.fh.flush()
        cmd = camera_cmd(self.args, apartment, self.args.smoke_gl, self.args.smoke_port, self.args.smoke_timeout_ms,
                         self.out / "smoke-shots")
        self.proc = subprocess.Popen(cmd, cwd=self.args.web, stdout=self.fh, stderr=subprocess.STDOUT, start_new_session=True)
        self.mine = {self.proc.pid}
        self.rec = {"label": SMOKE_LABEL, "apartment": apartment, "attempt": attempt, "log": str(log),
                    "start": utc_now(), "t0": time.monotonic()}

    def track(self) -> set[int]:
        if self.running():
            self.mine |= descendants(self.proc.pid)
        return self.mine

    def finish(self, status: str | None = None) -> dict:
        """Stop (status given: 'yielded' or 'timeout') or collect a finished run, and judge it."""
        if status is not None and self.running():
            stop_tree(self.proc.pid, self.track())
        self.proc.wait(timeout=60)
        self.fh.close()
        text = Path(self.rec["log"]).read_text(errors="replace")
        drift, shots = parse_drift(text), parse_shots(text)
        not_ready = text.count("never reported ready")
        rec = dict(self.rec)
        rec.update({"end": utc_now(), "seconds": round(time.monotonic() - rec.pop("t0"), 1), "exit": self.proc.returncode,
                    "status": status or ("pass" if self.proc.returncode == 0 else "fail"), "drift": drift, "shots": shots,
                    "not_ready": not_ready})
        rec["judgement"] = "yielded to the GPU check" if status == "yielded" else smoke_judgement(drift, shots, self.args.fps, not_ready, self.args.sample_s)
        self.proc, self.mine = None, set()
        return rec


def run_one(args, apartment: str, attempt: int, out: Path) -> dict:
    log = out / (f"{apartment}.log" if attempt == 1 else f"{apartment}-{attempt}.log")
    cmd = camera_cmd(args, apartment, "gpu-vulkan", args.port, 120000, out / "shots")
    xid_before = journal_xids()
    since = dt.datetime.now(dt.timezone.utc).strftime("%Y-%m-%d %H:%M:%S")
    rec = {"apartment": apartment, "attempt": attempt, "log": str(log), "start": utc_now(), "xid_before": len(xid_before)}
    t0 = time.monotonic()
    with open(log, "w") as fh:
        proc = subprocess.Popen(cmd, cwd=args.web, stdout=fh, stderr=subprocess.STDOUT, start_new_session=True)
        mine: set[int] = {proc.pid}
        other_since = None
        status = None
        while proc.poll() is None:
            time.sleep(2)
            mine |= descendants(proc.pid)
            if any((x := parse_xid(l)) and x[1] in mine for l in journal_xids(since)):
                status = "xid"
                stop_tree(proc.pid, mine | descendants(proc.pid))
                break
            procs, _ = gpu_state()
            others = [p for p, _ in procs if p not in mine]
            if not others:
                other_since = None  # a process that came and went is no reason to abandon
            elif other_since is None:
                other_since = time.monotonic()
                rec.setdefault("other_process", []).append({"pids": others, "at": utc_now()})
            if should_abandon(other_since, time.monotonic(), args.grace_s):
                status = "abandoned"
                stop_tree(proc.pid, mine | descendants(proc.pid))
                break
            if time.monotonic() - t0 > args.run_timeout_s:
                status = "timeout"
                stop_tree(proc.pid, mine | descendants(proc.pid))
                break
        proc.wait(timeout=60)
    xid_after = journal_xids()
    new = xid_after[len(xid_before):]
    rec.update({
        "end": utc_now(),
        "seconds": round(time.monotonic() - t0, 1),
        "exit": proc.returncode,
        "xid_after": len(xid_after),
        "new_xid": new,
        "our_xid": [l for l in new if (x := parse_xid(l)) and x[1] in mine],
    })
    text = log.read_text(errors="replace")
    rec["drift"] = parse_drift(text)
    if status is None:
        status = "xid" if rec["our_xid"] else ("pass" if proc.returncode == 0 else "fail")
    rec["status"] = status
    rec["fail_lines"] = [l.strip() for l in text.split("FAIL:", 1)[1].splitlines() if l.strip()][:20] if "FAIL:" in text else []
    return rec


def watch(args) -> int:
    out = Path(args.out)
    out.mkdir(parents=True, exist_ok=True)
    todo = [a for a in args.apartments.split(",") if a]
    summary = {"started": utc_now(), "web": str(Path(args.web).resolve()), "rules": {
        "poll_s": args.poll_s, "max_hours": args.max_hours, "idle_util": args.idle_util,
        "idle_polls": args.idle_polls, "grace_s": args.grace_s, "run_timeout_s": args.run_timeout_s}, "runs": []}
    deadline = time.monotonic() + args.max_hours * 3600
    attempts: dict[str, int] = {}
    idle_run, idle_since = 0, None
    verdict = None
    smoke = Smoke(args, out) if args.smoke_gl else None
    smoke_todo = [a for a in (args.smoke_apartments or args.apartments).split(",") if a] if smoke else []
    smoke_attempts: dict[str, int] = {}
    summary["smoke"] = []

    def smoke_done(rec: dict) -> None:
        summary["smoke"].append(rec)
        (out / "summary.json").write_text(json.dumps(summary, indent=1) + "\n")
        print(f"{utc_now()} [{SMOKE_LABEL}] {rec['apartment']}: {rec['judgement']} ({rec['status']}, {rec['seconds']} s)", flush=True)

    occupancy = open(out / "occupancy.tsv", "a")
    while todo and time.monotonic() < deadline:
        procs, util = gpu_state()
        occupancy.write(occupancy_line(utc_now(), util, procs, gpu_apps()) + "\n")
        occupancy.flush()
        # Our own smoke Chrome may hold a GPU context; it is not another session's process.
        if is_idle(procs, util, smoke.track() if smoke else set(), args.idle_util):
            idle_run += 1
            idle_since = idle_since or utc_now()
        else:
            idle_run, idle_since = 0, None
        if smoke and not smoke.running() and smoke.proc is not None:
            smoke_done(smoke.finish())
            smoke_todo.pop(0)
        if smoke and smoke.running() and time.monotonic() - smoke.rec["t0"] > args.smoke_run_timeout_s:
            smoke_done(smoke.finish("timeout"))
            smoke_todo.pop(0)
        if idle_run >= args.idle_polls:
            if smoke and smoke.running():
                # The window is the GPU check's: the smoke would take the CPU it needs.
                smoke_done(smoke.finish("yielded"))
            a = todo[0]
            attempts[a] = attempts.get(a, 0) + 1
            print(f"{utc_now()} idle since {idle_since} (util {util} %): {a} attempt {attempts[a]}", flush=True)
            rec = run_one(args, a, attempts[a], out)
            rec["idle_since"] = idle_since
            summary["runs"].append(rec)
            (out / "summary.json").write_text(json.dumps(summary, indent=1) + "\n")
            print(f"{utc_now()} {a}: {rec['status']} in {rec['seconds']} s, Xid {rec['xid_before']} -> {rec['xid_after']}", flush=True)
            idle_run, idle_since = 0, None
            if rec["status"] == "xid":
                verdict = f"STOPPED: Xid on our process in {a}: {rec['our_xid'][0].strip()}"
                break
            if rec["status"] in ("pass", "fail", "timeout"):
                todo.pop(0)
            continue
        if smoke and not smoke.running() and smoke_todo:
            s = smoke_todo[0]
            smoke_attempts[s] = smoke_attempts.get(s, 0) + 1
            print(f"{utc_now()} [{SMOKE_LABEL}] {s} attempt {smoke_attempts[s]}", flush=True)
            smoke.start(s, smoke_attempts[s])
        time.sleep(args.poll_s)
    if smoke and smoke.running():
        smoke_done(smoke.finish("yielded" if not todo else "timeout"))
    if verdict is None:
        done = {r["apartment"]: r["status"] for r in summary["runs"] if r["status"] in ("pass", "fail", "timeout")}
        if todo:
            verdict = f"OUT OF TIME after {args.max_hours} h: done {done}, waiting {todo}"
        else:
            verdict = "PASS: every apartment" if all(s == "pass" for s in done.values()) else f"DONE with failures: {done}"
    occupancy.close()
    summary["occupancy"] = occupancy_summary((out / "occupancy.tsv").read_text().splitlines(), args.idle_util)
    summary["finished"] = utc_now()
    summary["verdict"] = verdict
    (out / "summary.json").write_text(json.dumps(summary, indent=1) + "\n")
    print(verdict, flush=True)
    return 0 if verdict.startswith("PASS") else 1


class Tests(unittest.TestCase):
    def test_pmon(self):
        empty = "# gpu         pid   type     sm    mem\n# Idx           #    C/G      %      %\n    0          -     -      -      -\n"
        self.assertEqual(parse_pmon(empty), [])
        busy = "# gpu pid type sm\n# Idx # C/G %\n    0    4109376     C     99     39      -\n    0    77     G      1     0      -\n"
        self.assertEqual(parse_pmon(busy), [(4109376, "C"), (77, "G")])

    def test_xid(self):
        line = ("2026-11-13T13:54:20+0000 ip kernel: NVRM: Xid (PCI:0000:33:00): 109, pid=4084985, name=chrome, "
                "channel 0x00000011, errorString CTX SWITCH TIMEOUT, Info 0x18")
        self.assertEqual(parse_xid(line), (109, 4084985, "chrome"))
        self.assertIsNone(parse_xid("kernel: usb 1-1: new device"))

    def test_drift(self):
        text = ("  drift at 1× in clip episode-apt-1-1p1: 190 samples over 19.0 s of recording, p50 0.040 s, p95 0.090 s, max 0.120 s (limit 0.300 s)\n"
                "  drift at 16× in clip episode-apt-1-1p1: 34 samples over 52.3 s of recording, p50 0.120 s, p95 0.310 s, max 0.400 s (limit 0.583 s)\n"
                "  drift at 4× in clip x: 0 samples over 0.0 s of recording, p50 NaN s, p95 NaN s, max NaN s (limit 0.300 s)\n")
        d = parse_drift(text)
        self.assertEqual(sorted(d), ["16x", "1x", "4x"])
        self.assertEqual(d["16x"]["samples"], 34)
        self.assertAlmostEqual(d["16x"]["p95_s"], 0.31)
        self.assertAlmostEqual(d["16x"]["limit_s"], 0.583)
        self.assertIsNone(d["4x"]["p50_s"])

    def test_shots(self):
        text = ("  t=93.6: /x/camera_93.6.png  [Ceiling camera · apt-1] clip episode-apt-1-1p1, video 35.050 s (0.00 frames from t)\n"
                "  t=150: /x/camera_150.png  [no caption] no clip, video none s\n"
                "  t=187: panel video is 3.00 frames off in clip x\n")
        self.assertEqual(parse_shots(text), [{"t": 93.6, "video_s": 35.05, "frames_off": 0.0},
                                             {"t": 150.0, "video_s": None, "frames_off": None}])

    def test_smoke_judgement(self):
        # Clocks near real time: 19 of 20 s at 1x, 300 of 320 s at 16x.
        ok = {"1x": {"samples": 190, "advanced_s": 19.0, "p95_s": 0.4}, "16x": {"samples": 25, "advanced_s": 300.0, "p95_s": 0.9}}
        shots = [{"t": 93.6, "video_s": 35.05, "frames_off": 2.0}]
        self.assertTrue(smoke_judgement(ok, shots, 10, 0).startswith("plays and follows, no gross desync"))
        late = dict(ok, **{"4x": {"samples": 30, "advanced_s": 76.0, "p95_s": 1.5}})
        self.assertEqual(smoke_judgement(late, shots, 10, 0), "gross desync: 4x")
        self.assertIn("gross desync: t=93.6", smoke_judgement(ok, [{"t": 93.6, "video_s": 1.0, "frames_off": 12.0}], 10, 0))
        self.assertIn("inconclusive", smoke_judgement(ok, shots, 10, 1))
        silent = dict(ok, **{"4x": {"samples": 0, "advanced_s": 0.0, "p95_s": None}})
        self.assertIn("no samples at ['4x']", smoke_judgement(silent, shots, 10, 0))

    def test_a_starved_clock_is_not_a_desync(self):
        # apt-1's SwiftShader smoke, 2026-11-13: the clock ran at 0.10x, 0.09x and 0.08x of real time, while
        # the video played on; the paused panels were exact.
        starved = {"1x": {"samples": 198, "advanced_s": 2.0, "p95_s": 5.211},
                   "4x": {"samples": 189, "advanced_s": 7.0, "p95_s": 61.0},
                   "16x": {"samples": 142, "advanced_s": 24.3, "p95_s": 60.6}}
        shots = [{"t": 93.6, "video_s": 35.15, "frames_off": 0.0}, {"t": 171.7, "video_s": 11.15, "frames_off": 0.0}]
        j = smoke_judgement(starved, shots, 10, 0)
        self.assertTrue(j.startswith("inconclusive: renderer starved the clock"), j)
        self.assertIn("1x clock at 0.10x real time", j)
        self.assertIn("max 0.00 frames off", j)
        self.assertAlmostEqual(clock_rate("16x", starved["16x"], 20), 24.3 / 320)

    def test_measured_drift(self):
        drift = {"1x": {"samples": 190, "advanced_s": 19.2, "p50_s": 0.05, "p95_s": 0.2, "max_s": 0.3, "limit_s": 0.3},
                 "4x": {"samples": 150, "advanced_s": 70.0, "p50_s": 0.1, "p95_s": 0.35, "max_s": 0.5, "limit_s": 0.3},
                 "16x": {"samples": 40, "advanced_s": 100.0, "p50_s": 2.0, "p95_s": 9.0, "max_s": 12.0, "limit_s": 0.583}}
        m = measured_drift(drift)
        self.assertEqual((m["1x"]["measured"], m["1x"]["pass"]), (True, True))     # 0.96x real time, within limit
        self.assertEqual((m["4x"]["measured"], m["4x"]["pass"]), (False, None))    # 0.875x: not measured
        self.assertEqual((m["16x"]["measured"], m["16x"]["pass"]), (False, None))  # 0.31x: not measured
        fail = dict(drift, **{"1x": dict(drift["1x"], p95_s=0.4)})
        self.assertEqual(measured_drift(fail)["1x"]["pass"], False)
        few = dict(drift, **{"1x": dict(drift["1x"], samples=10)})
        self.assertEqual(measured_drift(few)["1x"]["pass"], False)
        sw = "camera_check of apt-1 on swiftshader (ANGLE (Google, Vulkan 1.3.0 (SwiftShader Device (Subzero) (0x0000C0DE)), SwiftShader driver)) at 480x300; stream: 3 IR clips"
        self.assertEqual(run_label(sw), "measured under SwiftShader (CPU WebGL) at 480x300, not on a GPU")
        self.assertIn("NVIDIA", run_label(sw.replace("Google, Vulkan 1.3.0 (SwiftShader Device (Subzero) (0x0000C0DE)), SwiftShader driver", "NVIDIA, Vulkan 1.4.329 (NVIDIA H100), NVIDIA")))
        self.assertTrue(run_label("no header").startswith("unlabelled"))

    def test_occupancy(self):
        self.assertEqual(process_label(str(Path.home()) + "/baselines/uni3c/.venv/bin/python"), "baselines/uni3c")
        self.assertEqual(process_label("/usr/bin/chrome"), "/usr/bin/chrome")
        apps = {7: (str(Path.home()) + "/NumericBench/.venv/bin/python", 3384)}
        self.assertEqual(occupancy_line("T1", 0, [(7, "C")], apps), "T1\t0\t7:C:NumericBench:3384")
        self.assertEqual(occupancy_line("T2", None, [], {}), "T2\t\t")
        lines = ["T1\t100\t7:C:NumericBench:3384;9:C:baselines/uni3c:47122", "T2\t0\t", "T3\t3\t", "T4\t0\t7:C:NumericBench:3400"]
        s = occupancy_summary(lines)
        self.assertEqual((s["polls"], s["idle_polls"], s["longest_idle_run"]), (4, 2, 2))
        self.assertEqual(s["processes"]["NumericBench"], {"polls": 2, "first": "T1", "last": "T4", "peak_mib": 3400})
        self.assertEqual(s["processes"]["baselines/uni3c"]["polls"], 1)

    def test_idle(self):
        self.assertTrue(is_idle([], 0, set(), 5))
        self.assertTrue(is_idle([], 5, set(), 5))
        self.assertFalse(is_idle([], 6, set(), 5))
        self.assertFalse(is_idle([(9, "C")], 0, set(), 5))
        self.assertTrue(is_idle([(9, "G")], 2, {9}, 5))
        self.assertFalse(is_idle([], None, set(), 5))

    def test_abandon(self):
        self.assertFalse(should_abandon(None, 1000.0, 120))
        self.assertFalse(should_abandon(900.0, 1000.0, 120))
        self.assertTrue(should_abandon(870.0, 1000.0, 120))

    def test_descendants_of_this_process(self):
        child = subprocess.Popen([sys.executable, "-c", "import time; time.sleep(5)"])
        try:
            self.assertIn(child.pid, descendants(os.getpid()))
        finally:
            child.kill()
            child.wait()


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    ap.add_argument("--check", action="store_true", help="self-test")
    ap.add_argument("--web", help="a built site's web/ directory (its dist/ is what camera_check serves)")
    ap.add_argument("--apartments", default="apt-1,apt-3,apt-4,apt-5,apt-6")
    ap.add_argument("--out", default="gpu-window")
    ap.add_argument("--poll-s", type=float, default=60)
    ap.add_argument("--max-hours", type=float, default=12)
    ap.add_argument("--idle-util", type=int, default=5)
    ap.add_argument("--idle-polls", type=int, default=2)
    ap.add_argument("--grace-s", type=float, default=120)
    ap.add_argument("--run-timeout-s", type=float, default=900)
    ap.add_argument("--port", type=int, default=4431)
    ap.add_argument("--node", default="node")
    ap.add_argument("--smoke-gl", help="while waiting, run a labelled smoke of each apartment with this GL "
                    "(swiftshader); it yields to the GPU check the moment a window opens and replaces nothing")
    ap.add_argument("--smoke-port", type=int, default=4432)
    ap.add_argument("--smoke-timeout-ms", type=int, default=600000, help="camera_check's per-page timeout for the smoke")
    ap.add_argument("--smoke-run-timeout-s", type=float, default=5400)
    ap.add_argument("--fps", type=float, default=10, help="the stream's frame rate, to judge paused offsets in seconds")
    ap.add_argument("--sample-s", type=float, default=20, help="camera_check's --seconds of playing samples (its default)")
    ap.add_argument("--smoke-apartments", help="the smoke's apartments, if not --apartments")
    ap.add_argument("--judge-smoke", nargs="+", metavar="LOG", help="judge existing smoke logs and print one line each")
    ap.add_argument("--occupancy-report", metavar="TSV", help="summarise a watch's occupancy.tsv: what held the GPU, and when")
    ap.add_argument("--judge-measured", nargs="+", metavar="LOG",
                    help="per speed: clock rate, measured (>= 0.9x real time) or not, and pass, for camera_check logs")
    args = ap.parse_args()
    if args.check:
        suite = unittest.defaultTestLoader.loadTestsFromTestCase(Tests)
        ok = unittest.TextTestRunner(verbosity=1).run(suite).wasSuccessful()
        print("check: OK" if ok else "check: FAILED")
        return 0 if ok else 1
    if args.judge_measured:
        for log in args.judge_measured:
            text = Path(log).read_text(errors="replace")
            m = HEADER_RE.search(text)
            res = measured_drift(parse_drift(text), args.sample_s)
            print(json.dumps({"apartment": m.group(1) if m else None, "label": run_label(text), "log": log,
                              "paused_shots": parse_shots(text), "speeds": res}, indent=1))
        return 0
    if args.occupancy_report:
        print(json.dumps(occupancy_summary(Path(args.occupancy_report).read_text().splitlines(), args.idle_util), indent=1))
        return 0
    if args.judge_smoke:
        for log in args.judge_smoke:
            text = Path(log).read_text(errors="replace")
            drift, shots = parse_drift(text), parse_shots(text)
            verdict = smoke_judgement(drift, shots, args.fps, text.count("never reported ready"), args.sample_s)
            rates = ", ".join(f"{k} clock {clock_rate(k, d, args.sample_s):.2f}x" for k, d in drift.items())
            print(f"[{SMOKE_LABEL}] {log}: {verdict} ({rates})")
        return 0
    if not args.web:
        ap.error("--web is required")
    return watch(args)


if __name__ == "__main__":
    sys.exit(main())
