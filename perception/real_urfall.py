"""The UR Fall Detection Dataset's ceiling camera, as a real-world test.

Official page: http://fenix.ur.edu.pl/~mkepski/ds/uf.html (University of
Rzeszow). Licence: CC BY-NC-SA 4.0, non-commercial academic use. Cite:
B. Kwolek, M. Kepski, "Human fall detection on embedded platform using depth
maps and wireless accelerometer", Computer Methods and Programs in
Biomedicine 117(3), 2014, 489-501.

    python perception/real_urfall.py download   # 30 fall sequences, camera 1 (ceiling) RGB + labels
    python perception/real_urfall.py prepare    # -> perception/real/urfall/prepared/{frames.u8, index.jsonl}
    python perception/real_urfall.py download-adl  # 40 ADL sequences, camera 0 (side view) RGB + labels
    python perception/real_urfall.py prepare-adl   # -> perception/real/urfall/prepared-adl/ (false alarms only)

Only the fall sequences have the ceiling-mounted camera (camera 1); the
dataset's per-frame posture labels (-1 not lying, 0 falling, 1 lying on the
ground) are given for camera 0. Frame i of camera 1 takes the label of
frame i of camera 0. The dataset page says the two cameras "are recorded
independently, so they are not strictly synchronized" and that its own
alignment is "based on nearest timestamp value"; its per-sequence
synchronisation file (fall-NN-data.csv: frame, ms since start,
accelerometer) gives one timeline, and both cameras have the same frame
count (fall-01: 160 each), but camera 1 has no timestamps of its own. So
pairing by frame number is the only alignment the dataset allows, and its
offset near the fall onset is unknown (audit E-29); excluding the
transitional '0' frames reduces, not removes, its effect. Frames are
converted to our camera's format: grey, the central 16:9 band of the 4:3
Kinect image, 320 x 180.
"""

import argparse
import hashlib
import io
import json
import sys
import urllib.request
import zipfile
from pathlib import Path

import numpy as np
from PIL import Image

BASE = "https://fenix.ur.edu.pl/~mkepski/ds/data/"
ROOT = Path(__file__).resolve().parent / "real" / "urfall"
RAW, PREP = ROOT / "raw", ROOT / "prepared"
SEQUENCES = [f"fall-{i:02d}" for i in range(1, 31)]
CAMERA_W, CAMERA_H = 320, 180


def fetch(name: str) -> Path:
    RAW.mkdir(parents=True, exist_ok=True)
    out = RAW / name
    if out.exists() and out.stat().st_size > 0:
        return out
    with urllib.request.urlopen(BASE + name, timeout=300) as r, open(out.with_suffix(".part"), "wb") as f:
        while chunk := r.read(1 << 20):
            f.write(chunk)
    out.with_suffix(".part").rename(out)
    return out


def download():
    sums = {}
    for name in ["urfall-cam0-falls.csv"] + [f"{s}-cam1-rgb.zip" for s in SEQUENCES]:
        p = fetch(name)
        sums[name] = hashlib.sha256(p.read_bytes()).hexdigest()
        print(f"{name}: {p.stat().st_size / 1e6:.1f} MB", flush=True)
    (RAW / "SHA256SUMS.json").write_text(json.dumps(sums, indent=1) + "\n")


def to_camera(png: bytes) -> np.ndarray:
    img = Image.open(io.BytesIO(png)).convert("L")
    w, h = img.size  # 640 x 480
    band = round(w * 9 / 16)
    top = (h - band) // 2
    img = img.crop((0, top, w, top + band)).resize((CAMERA_W, CAMERA_H), Image.BILINEAR)
    return np.asarray(img, dtype=np.uint8)


def prepare():
    labels = {}
    for line in (RAW / "urfall-cam0-falls.csv").read_text().splitlines():
        seq, frame, label = line.split(",")[:3]
        labels[(seq, int(frame))] = int(label)
    PREP.mkdir(parents=True, exist_ok=True)
    n = 0
    with open(PREP / "frames.u8", "wb") as frames, open(PREP / "index.jsonl", "w") as index:
        for seq in SEQUENCES:
            with zipfile.ZipFile(RAW / f"{seq}-cam1-rgb.zip") as z:
                names = sorted(x for x in z.namelist() if x.endswith(".png"))
                for name in names:
                    k = int(name.rsplit("-", 1)[1].split(".")[0])
                    if (seq, k) not in labels:
                        continue
                    frames.write(to_camera(z.read(name)).tobytes())
                    index.write(json.dumps({"sequence": seq, "frame": k, "label": labels[(seq, k)]}) + "\n")
                    n += 1
            print(f"{seq}: {len(names)} frames", flush=True)
    (PREP / "README.json").write_text(
        json.dumps(
            {
                "source": "http://fenix.ur.edu.pl/~mkepski/ds/uf.html",
                "licence": "CC BY-NC-SA 4.0 (non-commercial academic)",
                "camera": "camera 1 (ceiling-mounted Kinect), RGB converted to grey, central 16:9 band, 320x180",
                "labels": "camera 0 per-frame labels by frame index: -1 not lying, 0 falling, 1 lying on the ground",
                "frames": n,
            },
            indent=1,
        )
        + "\n"
    )
    print(f"prepared {n} frames")


# The 40 ADL sequences, which the dataset records with camera 0 only ("parallel to
# the floor", a side view): the real-data gate scores their false fall alarms
# (docs/results/perception_realdata_preregistration.md, section 5), reported
# apart from the ceiling camera's falls.
ADLS = [f"adl-{i:02d}" for i in range(1, 41)]
PREP_ADL = ROOT / "prepared-adl"


def download_adl():
    sums = json.loads((RAW / "SHA256SUMS.json").read_text()) if (RAW / "SHA256SUMS.json").exists() else {}
    for name in ["urfall-cam0-adls.csv"] + [f"{s}-cam0-rgb.zip" for s in ADLS]:
        p = fetch(name)
        sums[name] = hashlib.sha256(p.read_bytes()).hexdigest()
        print(f"{name}: {p.stat().st_size / 1e6:.1f} MB", flush=True)
    (RAW / "SHA256SUMS.json").write_text(json.dumps(sums, indent=1) + "\n")


def prepare_adl():
    labels = {}
    for line in (RAW / "urfall-cam0-adls.csv").read_text().splitlines():
        seq, frame, label = line.split(",")[:3]
        labels[(seq, int(frame))] = int(label)
    PREP_ADL.mkdir(parents=True, exist_ok=True)
    n = 0
    with open(PREP_ADL / "frames.u8", "wb") as frames, open(PREP_ADL / "index.jsonl", "w") as index:
        for seq in ADLS:
            with zipfile.ZipFile(RAW / f"{seq}-cam0-rgb.zip") as z:
                names = sorted(x for x in z.namelist() if x.endswith(".png"))
                for name in names:
                    k = int(name.rsplit("-", 1)[1].split(".")[0])
                    if (seq, k) not in labels:
                        continue
                    frames.write(to_camera(z.read(name)).tobytes())
                    index.write(json.dumps({"sequence": seq, "frame": k, "label": labels[(seq, k)]}) + "\n")
                    n += 1
            print(f"{seq}: {len(names)} frames", flush=True)
    (PREP_ADL / "README.json").write_text(
        json.dumps(
            {
                "source": "http://fenix.ur.edu.pl/~mkepski/ds/uf.html",
                "licence": "CC BY-NC-SA 4.0 (non-commercial academic)",
                "camera": "camera 0 (parallel to the floor, a side view), RGB converted to grey, central 16:9 band, 320x180",
                "labels": "camera 0 per-frame labels: -1 not lying, 0 falling, 1 lying on the ground",
                "frames": n,
            },
            indent=1,
        )
        + "\n"
    )
    print(f"prepared {n} ADL frames")


if __name__ == "__main__":
    ap = argparse.ArgumentParser()
    ap.add_argument("step", choices=["download", "prepare", "download-adl", "prepare-adl"])
    a = ap.parse_args()
    {"download": download, "prepare": prepare, "download-adl": download_adl, "prepare-adl": prepare_adl}[a.step]()
    sys.exit(0)
