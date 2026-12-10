"""The O1 detector baseline over many scans, in Amendment 5's scope (docs/results/
recon_eval_preregistration.md, Amendments 3 and 5): per scan, maskrcnn_detect.py in
venv-detectron, then maskrcnn_boxes.py here; resumable (a scan with boxes.json is skipped, a scan
cut short resumes at its first frame without masks).

  python -I maskrcnn_run.py --det-python VENV/bin/python --config CONFIG.yaml --weights MODEL.pkl \
      --scale native|800 --every 3 --scans-file SCANS.txt \
      --manifest-template ".../{scan}/manifest.json" --frames-template ".../{scan}/gt/keyframes/frames_used.json" \
      --out-root DIR

Writes DIR/<scan>/{masks/, detect.json, boxes.json} and DIR/run.json (one row per scan: status,
seconds). 2 threads, nice 19 come from the caller's environment and --threads.
"""
from __future__ import annotations

import argparse
import json
import subprocess
import sys
import time
from pathlib import Path

HERE = Path(__file__).resolve().parent


def commands(args, scan: str) -> tuple[list[str], list[str], Path]:
    man = args.manifest_template.format(scan=scan)
    used = args.frames_template.format(scan=scan)
    out = Path(args.out_root) / scan
    det = [args.det_python, "-I", str(HERE / "maskrcnn_detect.py"), "detect", "--manifest", man, "--frames-used", used,
           "--config", args.config, "--weights", args.weights, "--out", str(out), "--scale", args.scale,
           "--every", str(args.every), "--threads", str(args.threads), "--resume"]
    box = [sys.executable, "-I", str(HERE / "maskrcnn_boxes.py"), "--manifest", man, "--frames-used", used,
           "--masks", str(out / "masks"), "--out", str(out / "boxes.json"), "--every", str(args.every)]
    return det, box, out


def main(argv=None) -> int:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--det-python", required=True)
    ap.add_argument("--config", required=True)
    ap.add_argument("--weights", required=True)
    ap.add_argument("--scale", choices=("native", "800"), required=True)
    ap.add_argument("--every", type=int, default=3)
    ap.add_argument("--threads", type=int, default=2)
    ap.add_argument("--scans-file", required=True)
    ap.add_argument("--manifest-template", required=True)
    ap.add_argument("--frames-template", required=True)
    ap.add_argument("--out-root", required=True)
    a = ap.parse_args(argv)
    root = Path(a.out_root)
    root.mkdir(parents=True, exist_ok=True)
    log = root / "run.json"
    rows = json.loads(log.read_text()) if log.exists() else {}
    for scan in [s.strip() for s in Path(a.scans_file).read_text().split() if s.strip()]:
        det, box, out = commands(a, scan)
        if (out / "boxes.json").exists():
            continue
        if not Path(a.frames_template.format(scan=scan)).exists():
            rows[scan] = {"status": "no frames_used.json yet"}
            log.write_text(json.dumps(rows, indent=1))
            continue
        t0 = time.monotonic()
        r1 = subprocess.run(det, capture_output=True, text=True)
        r2 = subprocess.run(box, capture_output=True, text=True) if r1.returncode == 0 else None
        ok = r1.returncode == 0 and r2 is not None and r2.returncode == 0
        rows[scan] = {"status": "ok" if ok else "failed", "seconds": time.monotonic() - t0, "detect_cmd": det, "boxes_cmd": box,
                      "stderr": (r1.stderr[-2000:] if r1.returncode else (r2.stderr[-2000:] if r2 is not None and r2.returncode else ""))}
        log.write_text(json.dumps(rows, indent=1))
        print(f"{scan}: {rows[scan]['status']} in {rows[scan]['seconds']:.0f} s", flush=True)
    return 0


if __name__ == "__main__":
    sys.exit(main())
