"""The host facts a recon run record carries beside its numbers
(docs/results/recon_eval_preregistration.md section 5: "the commit, ... the
command line, the CPU and its load"), in one place for every recon tool.

    run_recorded(cmd, record, cwd)   run cmd (raising on a non-zero exit, after
                                     the record is written) and write record:
                                     the command, the checkout's commit and
                                     whether it had uncommitted changes or any
                                     untracked file (code_state), the sha256
                                     of the program and scripts it runs, the
                                     CPU, the load averages at start and end,
                                     the wall time and the exit status
"""

from __future__ import annotations

import hashlib
import json
import os
import platform
import shutil
import subprocess
import time
from pathlib import Path


def cpu_model() -> str:
    try:
        for line in Path("/proc/cpuinfo").read_text().splitlines():
            if line.startswith("model name"):
                return line.split(":", 1)[1].strip()
    except OSError:
        pass
    return platform.processor()


def code_state(checkout: Path) -> dict:
    """The checkout's commit; whether tracked files differ from it ("uncommitted");
    whether `git status --porcelain` is empty, untracked files included ("clean").
    Only for the root of a git work tree: in a tree nested inside another
    repository, git answers for the enclosing work tree (ledger N-29), so there
    the state is unknown, not guessed."""
    def g(*args):
        return subprocess.run(["git", "-C", str(checkout), *args], capture_output=True, text=True)

    top = g("rev-parse", "--show-toplevel")
    if top.returncode != 0 or Path(top.stdout.strip()).resolve() != Path(checkout).resolve():
        return {"head": "", "uncommitted": None, "clean": None, "note": "not the root of a git work tree"}
    head, tracked, full = g("rev-parse", "HEAD"), g("status", "--porcelain", "--untracked-files=no"), g("status", "--porcelain")
    return {"head": head.stdout.strip() if head.returncode == 0 else "",
            "uncommitted": bool(tracked.stdout.strip()) if tracked.returncode == 0 else None,
            "clean": (not full.stdout.strip()) if full.returncode == 0 else None}


def host() -> dict:
    return {"cpu": cpu_model(), "logical_cpus": os.cpu_count()}


def file_sha256(path: Path) -> str:
    h = hashlib.sha256()
    with open(path, "rb") as f:
        while chunk := f.read(1 << 20):
            h.update(chunk)
    return h.hexdigest()


def programs(cmd: list[str]) -> dict:
    """The sha256 of what the command runs: the program (cmd[0], found on PATH
    if it is a bare name) and, for an interpreter, each script argument (a .py
    file), so a record names the exact binary and code, not only their paths."""
    out = {}
    exe = shutil.which(cmd[0]) or cmd[0]
    if Path(exe).is_file():
        out[cmd[0]] = file_sha256(Path(exe))
    for a in cmd[1:]:
        if a.endswith(".py") and Path(a).is_file():
            out[a] = file_sha256(Path(a))
    return out


def run_recorded(cmd: list, record: Path, cwd: Path) -> None:
    cmd = [str(c) for c in cmd]
    rec = {"command": cmd, "cwd": str(cwd), "code": code_state(cwd), "programs_sha256": programs(cmd), "host": host(),
           "load_average_1_5_15_start": list(os.getloadavg()), "start_unix": time.time()}
    t0 = time.monotonic()
    p = subprocess.run(cmd, cwd=cwd)
    rec.update({"exit_status": p.returncode, "wall_seconds": time.monotonic() - t0, "load_average_1_5_15_end": list(os.getloadavg())})
    record.parent.mkdir(parents=True, exist_ok=True)
    record.write_text(json.dumps(rec, indent=1) + "\n")
    if p.returncode != 0:
        raise subprocess.CalledProcessError(p.returncode, cmd)
