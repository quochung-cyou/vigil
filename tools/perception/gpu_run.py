"""Run one training job on the shared GPU, supervised, under the user's GPU rule:
alongside their jobs, after a VRAM check, one process, bounded waits, never
touching another process, and one resume after a GPU fault.

    python3 tools/perception/gpu_run.py run --out RUN --tree TREE --peak-gib P [--gpu 0]
        [--headroom-gib 4] [--min-free-gib 2] [--epoch-timeout-s S] [--poll-s 60] [--resumes 1]
        [--provenance BASE_SHA+PATCH_SHA256] [--wait-s 0 --wait-poll-s 600] -- CMD...
    python3 tools/perception/gpu_run.py --check      self-test (no GPU needed)

Start it detached, so neither a stop of the shell that launched it nor the
end of the session that started it reaps it:
    setsid nohup python3 tools/perception/gpu_run.py run ... > RUN/supervisor.log 2>&1 < /dev/null &

What it does:
- Before launch: records the GPU's free VRAM and every compute process's VRAM
  (nvidia-smi, read only), and TREE's commit (no tracked file may differ from
  it), in RUN/launch.json. It refuses unless peak + headroom < free. With
  --wait-s S it reads the free VRAM again every --wait-poll-s for at most S
  seconds before it refuses (a bounded wait; each reading is in
  RUN/launch.json). An export tree, which is no checkout, is named by
  --provenance instead (its base commit and its patch's sha256, as
  "BASE_SHA+PATCH_SHA256"); TREE's git state is then not read.
- Launches CMD in its own session, output to RUN/train.log.
- Every poll: the GPU's free VRAM. Below --min-free-gib it creates RUN/STOP
  (train.py stops after that epoch's checkpoints) and does not resume.
- A fault: an epoch line ("epoch N") overdue by --epoch-timeout-s, or CMD
  ending non-zero. It records the kernel's Xid lines since launch (journalctl
  -k) in RUN/incidents.jsonl, stops its own process group (SIGTERM, SIGKILL
  after 30 s), and resumes CMD once (train.py resumes from last.pt). A second
  fault stops and reports.
- RUN/status.json holds the outcome: done, refused, stopped-vram, failed.
"""

import argparse
import json
import os
import re
import signal
import subprocess
import sys
import time
from pathlib import Path

EPOCH = re.compile(r"^epoch\s+(\d+)\b", re.M)
SMI = os.environ.get("GPU_RUN_SMI", "nvidia-smi")


def now() -> str:
    return time.strftime("%Y-%m-%dT%H:%M:%S%z")


def smi(args: list[str]) -> str:
    return subprocess.run([SMI, *args], capture_output=True, text=True, timeout=60, check=True).stdout


def free_mib(gpu: int) -> int:
    """The GPU's free memory, MiB."""
    out = smi(["--query-gpu=index,memory.free", "--format=csv,noheader,nounits"])
    for line in out.strip().splitlines():
        i, free = (x.strip() for x in line.split(","))
        if int(i) == gpu:
            return int(free)
    raise SystemExit(f"nvidia-smi lists no GPU {gpu}")


def compute_apps() -> list[dict]:
    out = smi(["--query-compute-apps=pid,used_memory", "--format=csv,noheader,nounits"])
    apps = []
    for line in out.strip().splitlines():
        if line.strip():
            pid, used = (x.strip() for x in line.split(","))
            apps.append({"pid": int(pid), "usedMiB": int(used)})
    return apps


def fits(peak_gib: float, headroom_gib: float, free: int) -> bool:
    return (peak_gib + headroom_gib) * 1024 < free


def last_epoch(log: str) -> int | None:
    m = EPOCH.findall(log)
    return int(m[-1]) if m else None


def tree_commit(tree: Path) -> tuple[str, list[str]]:
    sha = subprocess.run(["git", "rev-parse", "HEAD"], cwd=tree, capture_output=True, text=True, check=True).stdout.strip()
    dirty = subprocess.run(["git", "status", "--porcelain", "--untracked-files=no"], cwd=tree, capture_output=True, text=True, check=True).stdout.split("\n")
    return sha, [d for d in dirty if d.strip()]


def xid_since(t0: float) -> str:
    try:
        r = subprocess.run(["journalctl", "-k", "--no-pager", "--since", f"@{int(t0)}"], capture_output=True, text=True, timeout=60)
        return "\n".join(l for l in r.stdout.splitlines() if "xid" in l.lower()) or "(no Xid lines)"
    except (OSError, subprocess.TimeoutExpired) as e:
        return f"(journalctl failed: {e})"


def stop_group(p: subprocess.Popen) -> None:
    """SIGTERM the job's own process group, SIGKILL after 30 s: nothing else is touched."""
    try:
        os.killpg(p.pid, signal.SIGTERM)
        p.wait(timeout=30)
    except subprocess.TimeoutExpired:
        os.killpg(p.pid, signal.SIGKILL)
        p.wait(timeout=30)
    except ProcessLookupError:
        pass


def write(path: Path, obj) -> None:
    path.write_text(json.dumps(obj, indent=1) + "\n")


PROVENANCE = re.compile(r"^[0-9a-f]{40}\+[0-9a-f]{64}$")


def run(a) -> int:
    out = a.out
    out.mkdir(parents=True, exist_ok=True)
    status = out / "status.json"
    provenance = getattr(a, "provenance", None)
    wait_s, wait_poll_s = getattr(a, "wait_s", 0.0), getattr(a, "wait_poll_s", 600.0)
    if provenance is not None:
        if not PROVENANCE.match(provenance):
            write(status, {"outcome": "refused", "why": f"--provenance {provenance} is not BASE_SHA+PATCH_SHA256"})
            return 2
        sha, dirty = provenance, []
    else:
        sha, dirty = tree_commit(a.tree)
    free = free_mib(a.gpu)
    readings = [{"at": now(), "freeMiB": free}]
    launch = {"at": now(), "commit": sha, "dirtyTracked": dirty, "gpu": a.gpu, "freeMiB": free, "computeApps": compute_apps(),
              "peakGiB": a.peak_gib, "headroomGiB": a.headroom_gib, "cmd": a.cmd, "waitS": wait_s, "readings": readings}
    if provenance is not None:
        launch["provenance"] = "an export tree: " + provenance
    write(out / "launch.json", launch)
    if dirty:
        write(status, {"outcome": "refused", "why": f"tracked files differ from {sha}: {dirty}"})
        return 2
    waited_from = time.time()
    while not fits(a.peak_gib, a.headroom_gib, free) and time.time() - waited_from + wait_poll_s <= wait_s:
        time.sleep(wait_poll_s)
        free = free_mib(a.gpu)
        readings.append({"at": now(), "freeMiB": free})
        launch.update(freeMiB=free, computeApps=compute_apps())
        write(out / "launch.json", launch)
    if not fits(a.peak_gib, a.headroom_gib, free):
        write(status, {"outcome": "refused", "why": f"peak {a.peak_gib} + headroom {a.headroom_gib} GiB not below free {free} MiB",
                       "waitedS": round(time.time() - waited_from, 1), "readings": len(readings)})
        return 2
    resumes = a.resumes
    while True:
        t0 = time.time()
        with open(out / "train.log", "a") as log:
            log.write(f"\n# gpu_run: start {now()} (resumes left {resumes})\n")
            log.flush()
            p = subprocess.Popen(a.cmd, stdout=log, stderr=subprocess.STDOUT, start_new_session=True)
        seen, seen_t, fault, vram_stop = last_epoch((out / "train.log").read_text()), time.time(), None, False
        while p.poll() is None:
            time.sleep(a.poll_s)
            e = last_epoch((out / "train.log").read_text(errors="replace"))
            if e != seen:
                seen, seen_t = e, time.time()
            try:
                f = free_mib(a.gpu)
            except (subprocess.SubprocessError, OSError, SystemExit) as err:
                f = None
                with open(out / "incidents.jsonl", "a") as inc:
                    inc.write(json.dumps({"at": now(), "kind": "nvidia-smi failed", "error": str(err)}) + "\n")
            if f is not None and f < a.min_free_gib * 1024 and not vram_stop:
                (out / "STOP").write_text(f"free VRAM {f} MiB below {a.min_free_gib} GiB at {now()}\n")
                vram_stop = True
                with open(out / "incidents.jsonl", "a") as inc:
                    inc.write(json.dumps({"at": now(), "kind": "vram floor", "freeMiB": f, "apps": compute_apps()}) + "\n")
            if a.epoch_timeout_s and time.time() - seen_t > a.epoch_timeout_s:
                fault = f"no new epoch line for {time.time() - seen_t:.0f} s"
                stop_group(p)
                break
        code = p.wait()
        if vram_stop:
            write(status, {"outcome": "stopped-vram", "code": code, "at": now(), "lastEpoch": last_epoch((out / "train.log").read_text(errors="replace"))})
            return 3
        if fault is None and code == 0:
            write(status, {"outcome": "done", "at": now(), "lastEpoch": last_epoch((out / "train.log").read_text(errors="replace"))})
            return 0
        fault = fault or f"exit code {code}"
        with open(out / "incidents.jsonl", "a") as inc:
            inc.write(json.dumps({"at": now(), "kind": "fault", "fault": fault, "pid": p.pid, "since": t0, "xid": xid_since(t0)}) + "\n")
        if resumes <= 0:
            write(status, {"outcome": "failed", "fault": fault, "at": now()})
            return 4
        resumes -= 1


def main(argv=None) -> int:
    argv = sys.argv[1:] if argv is None else argv
    if argv == ["--check"]:
        import unittest

        sys.path.insert(0, str(Path(__file__).resolve().parent))
        suite = unittest.defaultTestLoader.loadTestsFromName("test_gpu_run")
        return 0 if unittest.TextTestRunner(verbosity=1).run(suite).wasSuccessful() else 1
    cmd = []
    if "--" in argv:
        k = argv.index("--")
        argv, cmd = argv[:k], argv[k + 1:]
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("what", choices=["run"])
    ap.add_argument("--out", type=Path, required=True)
    ap.add_argument("--tree", type=Path, required=True)
    ap.add_argument("--peak-gib", type=float, required=True)
    ap.add_argument("--gpu", type=int, default=0)
    ap.add_argument("--headroom-gib", type=float, default=4.0)
    ap.add_argument("--min-free-gib", type=float, default=2.0)
    ap.add_argument("--epoch-timeout-s", type=float, default=0.0)
    ap.add_argument("--poll-s", type=float, default=60.0)
    ap.add_argument("--resumes", type=int, default=1)
    ap.add_argument("--provenance", default=None, help="an export tree's BASE_SHA+PATCH_SHA256, in place of TREE's commit")
    ap.add_argument("--wait-s", type=float, default=0.0, help="wait at most this long for the VRAM to fit before refusing")
    ap.add_argument("--wait-poll-s", type=float, default=600.0, help="read the free VRAM this often while waiting")
    a = ap.parse_args(argv)
    if not cmd:
        ap.error("the command goes after --")
    a.cmd = cmd
    return run(a)


if __name__ == "__main__":
    sys.exit(main())
