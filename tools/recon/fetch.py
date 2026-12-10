"""Download the public reconstruction datasets of the onboarding-map evaluation.

The datasets, their licences and what each is used for are fixed in
docs/results/recon_eval_preregistration.md. Each dataset goes into its own
directory under DATA (default code/target-recon/data), which must be new or
empty the first time; a re-run resumes partial files and skips complete ones.
The downloads are untrusted data: this tool only writes bytes, hashes them and
unpacks archives, refusing any member that would land outside its directory
or is not a plain file or directory. Nothing from a download is executed.

    python -I tools/recon/fetch.py list
    python -I tools/recon/fetch.py probe DATASET...      # what each URL serves now (4 KB, nothing written)
    python -I tools/recon/fetch.py download DATASET...   # e.g. tum icl redwood freiburg
    python -I tools/recon/fetch.py extract DATASET...
    python -I tools/recon/fetch.py verify DATASET...     # sha256 of every file against FETCH.json
    python -I tools/recon/fetch.py prune-archives DATASET...  # delete archives whose contents are verified extracted
    python -I tools/recon/fetch.py check               # self-tests (pruning on synthetic archives included)

FETCH.json in each dataset directory records, per file: the URL, its bytes,
sha256 and the UTC time it completed, plus the dataset's licence and source
page. Standard library only, so it runs under `python -I` anywhere.
"""

from __future__ import annotations

import argparse
import csv
import datetime
import hashlib
import json
import os
import shutil
import sys
import tarfile
import urllib.parse
import urllib.request
import zipfile
from dataclasses import dataclass, field
from pathlib import Path
from typing import Callable

ROOT = Path(__file__).resolve().parents[2]
DEFAULT_DATA = ROOT / "code" / "target-recon" / "data"
CHUNK = 1 << 20
USER_AGENT = "vigil-recon-eval/1 (research download; urllib)"


@dataclass(frozen=True)
class File:
    url: str
    name: str
    # Expected bytes (the server's Content-Length when this was written), or None.
    size: int | None = None
    extract: bool = False


@dataclass(frozen=True)
class Dataset:
    key: str
    title: str
    page: str
    licence: str
    files: tuple[File, ...]
    # Archives split into parts that concatenate into one archive: (archive name, part names).
    multipart: tuple[tuple[str, tuple[str, ...]], ...] = field(default_factory=tuple)
    # Files listed by another dataset's download (or by the --ids file): (data dir) -> files.
    listing: Callable[[Path], tuple[File, ...]] | None = None
    # Anything the record should say about where the bytes came from (e.g. no published checksum).
    note: str = ""


# The video ids a listing takes from `--ids FILE` (one id per line), if given.
IDS: list[str] | None = None


def files_of(ds: Dataset, data: Path) -> tuple[File, ...]:
    return ds.files + (ds.listing(data) if ds.listing else ())


TUM = "https://cvg.cit.tum.de/rgbd/dataset/freiburg2/"
ICL = "http://www.doc.ic.ac.uk/~ahanda/"
FREIBURG = "http://ais.informatik.uni-freiburg.de/slamevaluation/datasets/"
REPLICA = "https://github.com/facebookresearch/Replica-Dataset/releases/download/v1.0/"


def gdrive(file_id: str, resource_key: str | None = None) -> str:
    """The direct download URL of a Google Drive file the dataset's page links to."""
    q = {"id": file_id, "export": "download", "confirm": "t"}
    if resource_key:
        q["resourcekey"] = resource_key
    return "https://drive.usercontent.google.com/download?" + urllib.parse.urlencode(q)


REPLICA_PARTS = tuple(f"replica_v1_0.tar.gz.parta{c}" for c in "abcdefghijklmnopq")

# ARKitScenes: the host and asset names of the official download_data.py
# (github.com/apple/ARKitScenes), read, not run.
ARKIT = "https://docs-assets.developer.apple.com/ml-research/datasets/arkitscenes/v1"
ARKIT_LICENCE = (
    "Apple licence (the repository's LICENSE, which its README names for 'using the dataset'): 'a personal, "
    "non-commercial, non-exclusive license ... for non-commercial purposes only' (internal diagnostic only)"
)
# download_data.py: scans whose 3DOD annotation and mesh are missing.
ARKIT_MISSING = {
    "47334522", "47334523", "42897421", "45261582", "47333152", "47333155", "48458535", "48018733", "47429677", "48458541", "42897848", "47895482",
    "47333960", "47430089", "42899148", "42897612", "42899153", "42446164", "48018149", "47332198", "47334515", "45663223", "45663226", "45663227",
}


def arkit_validation_ids(data: Path) -> list[str]:
    """The Validation-fold video ids of the downloaded 3DOD scan list."""
    meta = data / "arkitscenes-meta" / "metadata.csv"
    if not meta.exists():
        raise SystemExit("download arkitscenes-meta first")
    with open(meta, newline="") as f:
        rows = list(csv.DictReader(f))
    return sorted(r["video_id"] for r in rows if r["fold"] == "Validation" and r["video_id"] not in ARKIT_MISSING)

DATASETS: dict[str, Dataset] = {
    d.key: d
    for d in [
        Dataset(
            "tum",
            "TUM RGB-D benchmark, Robot SLAM sequences (J. Sturm et al., IROS 2012)",
            "https://cvg.cit.tum.de/data/datasets/rgbd-dataset/download",
            "CC BY 4.0 (data), BSD-2-Clause (code): 'Unless stated otherwise, all data in the TUM RGB-D "
            "benchmark is licensed under a Creative Commons 4.0 Attribution License (CC BY 4.0)'",
            tuple(
                File(TUM + f"rgbd_dataset_freiburg2_{s}.tgz", f"rgbd_dataset_freiburg2_{s}.tgz", extract=True)
                for s in ["pioneer_360", "pioneer_slam", "pioneer_slam2", "pioneer_slam3"]
            ),
        ),
        Dataset(
            "icl",
            "ICL-NUIM living room, with noise (A. Handa et al., ICRA 2014)",
            "https://www.doc.ic.ac.uk/~ahanda/VaFRIC/iclnuim.html",
            "CC BY 3.0: 'The data is released under Creative Commons 3.0 (CC BY 3.0)'",
            tuple(
                [
                    File(ICL + f"living_room_traj{k}n_frei_png.tar.gz", f"living_room_traj{k}n_frei_png.tar.gz", s, True)
                    for k, s in [(0, 940525575), (1, 612790800), (2, 561673980), (3, 757097212)]
                ]
                + [File(ICL + f"VaFRIC/livingRoom{k}.gt.freiburg", f"livingRoom{k}.gt.freiburg") for k in range(4)]
                # The POV-Ray-frame poses of the noisy sequences (the mesh's frame).
                + [File(ICL + f"VaFRIC/livingRoom{k}n.gt.sim", f"livingRoom{k}n.gt.sim") for k in range(4)]
                + [File(ICL + "VaFRIC/living_room_obj_mtl.tar.gz", "living_room_obj_mtl.tar.gz", 7408671, True)]
            ),
        ),
        Dataset(
            "replica-renders",
            "Replica renders of iMAP (E. Sucar et al., ICCV 2021), hosted by NICE-SLAM (Z. Zhu et al., CVPR 2022)",
            "https://github.com/cvg/nice-slam",
            "no data licence stated; the Replica Dataset Research Terms are taken to apply (internal use only)",
            (
                File("https://cvg-data.inf.ethz.ch/nice-slam/data/Replica.zip", "Replica.zip", 12442855671, True),
                File("https://cvg-data.inf.ethz.ch/nice-slam/cull_replica_mesh.zip", "cull_replica_mesh.zip", 151258846, True),
            ),
        ),
        Dataset(
            "replica",
            "Replica Dataset v1.0 (J. Straub et al., arXiv:1906.05797, 2019)",
            "https://github.com/facebookresearch/Replica-Dataset",
            "Replica Dataset Research Terms: 'only in connection with a research or educational purpose that is "
            "non-commercial or not-for-profit in nature' (internal use only)",
            tuple(File(REPLICA + p, p) for p in REPLICA_PARTS),
            multipart=(("replica_v1_0.tar.gz", REPLICA_PARTS),),
        ),
        Dataset(
            "redwood",
            "Redwood Indoor LiDAR-RGBD, Apartment and Bedroom (J. Park, Q.-Y. Zhou, V. Koltun, ICCV 2017)",
            "http://redwood-data.org/indoor_lidar_rgbd/download.html",
            "public domain: 'The entire dataset, including both RGB-D scans and reconstructed models, is in the "
            "public domain. Any part of the dataset can be used for any purpose with proper attribution.'",
            (
                File(gdrive("1TqoIE1Q1M30q8FBQ_dMcZj9JR6G0ztI5"), "apartment_rgbd.zip", extract=True),
                File(gdrive("0B-ePgl6HF260a3MtSWJIY1pBSG8", "0-nksfQmjgI7t4WEUmLaUQgA"), "apartment_lidar_resampled.zip", extract=True),
                File(gdrive("1gS0vZNmlkDDS48EcqvSnltikqwkw7lOw"), "apartment_poses.zip", extract=True),
                File(gdrive("1SN318pHOQn7ioSABJLY6SQ1O7gVMDvB2"), "bedroom_rgbd.zip", extract=True),
                File(gdrive("0B-ePgl6HF260N0tCdzA2Zm5JdTQ", "0-JMwfqI8eYnmH0Dzyg20Lew"), "bedroom_lidar_resampled.zip", extract=True),
                File(gdrive("14hdnAxJ_KZ5TK3Xv_LtMUcJlcMPY2uFW"), "bedroom_poses.zip", extract=True),
            ),
        ),
        Dataset(
            "freiburg",
            "Freiburg SLAM benchmark logs and relations (R. Kuemmerle et al., Autonomous Robots 27(4), 2009)",
            "http://ais.informatik.uni-freiburg.de/slamevaluation/datasets.php",
            "logs: 'available under the Creative Commons Attribution License' (CC BY 1.0); relations: CC BY 3.0",
            tuple(
                File(FREIBURG + f"{n}.{ext}", f"{n}.{ext}") for n in ["aces", "intel", "mit-csail", "fr079"] for ext in ["clf", "relations"]
            ),
        ),
        Dataset(
            "freiburg-heldout",
            "Freiburg SLAM benchmark, the two logs with relations beyond the four of T1 (Amendment 11): MIT Killian Court, "
            "Freiburg University Hospital (outdoor; its 2-D robot-laser log)",
            "http://ais.informatik.uni-freiburg.de/slamevaluation/datasets.php",
            "mit-killian log: 'available under the Creative Commons Attribution License' (CC BY 1.0); the outdoor dataset "
            "and all relations: 'available under the Creative Commons Attribution License' (CC BY 3.0)",
            (
                File(FREIBURG + "mit-killian.clf", "mit-killian.clf", 43236629),
                File(FREIBURG + "mit-killian.relations", "mit-killian.relations", 426269),
                File(FREIBURG + "fr-clinic_robotlaser.clf", "fr-clinic_robotlaser.clf", 9653586),
                File(FREIBURG + "fr-clinic.relations", "fr-clinic.relations", 260314),
                File(FREIBURG + "fr-clinic-global.relations", "fr-clinic-global.relations", 23183),
            ),
            note="served over HTTP only, with no published checksum: the sha256 is the one recorded at this download, "
            "fetched once (the sizes above are the server's Content-Length on 2026-11-15)",
        ),
        Dataset(
            "arkitscenes-meta",
            "ARKitScenes 3DOD scan list (G. Baruch et al., NeurIPS 2021 Datasets and Benchmarks)",
            "https://github.com/apple/ARKitScenes/blob/main/DATA.md",
            ARKIT_LICENCE,
            (File(ARKIT + "/threedod/metadata.csv", "metadata.csv"),),
        ),
        Dataset(
            "arkitscenes-annotations",
            "ARKitScenes 3DOD box annotations of every Validation-fold scan",
            "https://github.com/apple/ARKitScenes/blob/main/DATA.md",
            ARKIT_LICENCE,
            (),
            listing=lambda data: tuple(
                File(ARKIT + f"/raw/Validation/{v}/{v}_3dod_annotation.json", f"{v}_3dod_annotation.json") for v in arkit_validation_ids(data)
            ),
        ),
        Dataset(
            "arkitscenes",
            "ARKitScenes 3DOD scans (low-resolution RGB, depth, poses, intrinsics), the ids of --ids",
            "https://github.com/apple/ARKitScenes/blob/main/DATA.md",
            ARKIT_LICENCE,
            (),
            listing=lambda data: tuple(File(ARKIT + f"/threedod/Validation/{v}.zip", f"{v}.zip", extract=True) for v in (IDS or [])),
        ),
        Dataset(
            "cubicasa5k",
            "CubiCasa5K floor plans (A. Kalervo et al., SCIA 2019), Zenodo 10.5281/zenodo.2613548",
            "https://zenodo.org/records/2613548",
            "Zenodo record: 'cc-by-nc-sa-4.0'; the repository's LICENSE: 'CubiCasa5K is licensed under a Creative "
            "Commons Attribution-NonCommercial 4.0 International License' (internal diagnostic only)",
            (File("https://zenodo.org/api/records/2613548/files/cubicasa5k.zip/content", "cubicasa5k.zip", 5469495706, True),),
        ),
    ]
}


def sha256_file(path: Path) -> str:
    h = hashlib.sha256()
    with open(path, "rb") as f:
        while chunk := f.read(CHUNK):
            h.update(chunk)
    return h.hexdigest()


def record_path(d: Path) -> Path:
    return d / "FETCH.json"


def load_record(d: Path, ds: Dataset) -> dict:
    p = record_path(d)
    if p.exists():
        return json.loads(p.read_text())
    rec = {"dataset": ds.key, "title": ds.title, "page": ds.page, "licence": ds.licence, "files": {}}
    if ds.note:
        rec["note"] = ds.note
    return rec


def save_record(d: Path, rec: dict) -> None:
    tmp = record_path(d).with_suffix(".json.part")
    tmp.write_text(json.dumps(rec, indent=1, sort_keys=True) + "\n")
    tmp.replace(record_path(d))


def dataset_dir(data: Path, ds: Dataset, create: bool) -> Path:
    d = data / ds.key
    if create:
        if d.exists() and any(d.iterdir()) and not record_path(d).exists():
            raise SystemExit(f"{d} exists, is not empty and holds no FETCH.json: refusing to write into it")
        d.mkdir(parents=True, exist_ok=True)
    return d


def download_file(f: File, out: Path, opener=urllib.request.urlopen) -> None:
    """Download `f` to `out`, resuming `out`.part when the server honours Range."""
    part = out.with_name(out.name + ".part")
    have = part.stat().st_size if part.exists() else 0
    req = urllib.request.Request(f.url, headers={"User-Agent": USER_AGENT})
    if have:
        req.add_header("Range", f"bytes={have}-")
    with opener(req, timeout=600) as r:
        status = getattr(r, "status", 200)
        ctype = r.headers.get("Content-Type", "") if hasattr(r, "headers") else ""
        if "text/html" in ctype and not f.name.endswith((".html", ".htm")):
            raise RuntimeError(f"{f.url} answered an HTML page, not the file (a sign-in or confirmation page?)")
        if have and status != 206:
            have = 0  # the server ignored the range: start again
        total = None
        length = r.headers.get("Content-Length") if hasattr(r, "headers") else None
        if length is not None:
            total = have + int(length)
        if f.size is not None and total is not None and total != f.size:
            raise RuntimeError(f"{f.url}: the server offers {total} bytes, expected {f.size}")
        with open(part, "ab" if have else "wb") as w:
            while chunk := r.read(CHUNK):
                w.write(chunk)
    got = part.stat().st_size
    if total is not None and got != total:
        raise RuntimeError(f"{f.url}: received {got} of {total} bytes; run again to resume")
    if f.size is not None and got != f.size:
        raise RuntimeError(f"{f.url}: {got} bytes, expected {f.size}")
    part.replace(out)


PROBE_BYTES = 4096
MAGIC = ((b"PK\x03\x04", "zip"), (b"\x1f\x8b", "gzip"), (b"BZh", "bzip2"))
EXPECTED = {".zip": "zip", ".tgz": "gzip", ".gz": "gzip", ".bz2": "bzip2"}


def probe_file(f: File, opener=urllib.request.urlopen) -> dict:
    """What `f`'s URL serves now, from its first PROBE_BYTES bytes (one Range
    request; nothing is written): the HTTP status, the content type, the file's
    total size if the server states it, and whether the bytes begin as the
    archive the name says (`ok`) or as an HTML page."""
    req = urllib.request.Request(f.url, headers={"User-Agent": USER_AGENT, "Range": f"bytes=0-{PROBE_BYTES - 1}"})
    out = {"name": f.name, "url": f.url}
    try:
        with opener(req, timeout=120) as r:
            status = getattr(r, "status", 200)
            headers = r.headers if hasattr(r, "headers") else {}
            head = r.read(PROBE_BYTES)
    except (OSError, ValueError) as e:  # urllib's HTTPError and URLError are OSErrors
        return dict(out, status=getattr(e, "code", None), serves=f"error: {e}", ok=False)
    ctype = headers.get("Content-Type", "")
    total = None
    content_range = headers.get("Content-Range", "")
    if status == 206 and content_range.rsplit("/", 1)[-1].isdigit():
        total = int(content_range.rsplit("/", 1)[-1])
    elif status == 200 and str(headers.get("Content-Length", "")).isdigit():
        total = int(headers["Content-Length"])
    start = head.lstrip()[:15].lower()
    if "text/html" in ctype or start.startswith((b"<!doctype html", b"<html")):
        serves = "an HTML page"
    else:
        serves = next((kind for magic, kind in MAGIC if head.startswith(magic)), "other bytes")
    want = EXPECTED.get(Path(f.name).suffix)
    return dict(out, status=status, contentType=ctype, totalBytes=total, serves=serves, ok=(serves == want) if want else serves != "an HTML page")


def download(data: Path, ds: Dataset, opener=urllib.request.urlopen) -> None:
    d = dataset_dir(data, ds, create=True)
    rec = load_record(d, ds)
    for f in files_of(ds, data):
        out = d / f.name
        done = rec["files"].get(f.name)
        if done and out.exists() and out.stat().st_size == done["bytes"]:
            print(f"{ds.key}/{f.name}: complete", flush=True)
            continue
        print(f"{ds.key}/{f.name}: downloading {f.url}", flush=True)
        download_file(f, out, opener)
        rec["files"][f.name] = {
            "url": f.url,
            "bytes": out.stat().st_size,
            "sha256": sha256_file(out),
            "completed": datetime.datetime.now(datetime.timezone.utc).isoformat(timespec="seconds"),
        }
        rec.get("pruned", {}).pop(f.name, None)  # restored
        save_record(d, rec)
        print(f"{ds.key}/{f.name}: {rec['files'][f.name]['bytes']} bytes, sha256 {rec['files'][f.name]['sha256']}", flush=True)


def verify(data: Path, ds: Dataset) -> list[str]:
    d = dataset_dir(data, ds, create=False)
    rec = load_record(d, ds)
    bad = []
    for f in files_of(ds, data):
        r = rec["files"].get(f.name)
        p = d / f.name
        if r is not None and not p.exists() and f.name in rec.get("pruned", {}):
            continue  # pruned after a verified extraction: re-download to restore it
        if r is None or not p.exists():
            bad.append(f"{f.name}: missing")
        elif p.stat().st_size != r["bytes"] or sha256_file(p) != r["sha256"]:
            bad.append(f"{f.name}: differs from FETCH.json")
    return bad


class Unsafe(Exception):
    pass


def safe_member_path(dest: Path, name: str) -> Path:
    """Where an archive member may go: inside `dest`, by a relative path without '..'."""
    if not name or name.startswith(("/", "\\")) or "\\" in name:
        raise Unsafe(f"member path {name!r} is absolute or uses backslashes")
    parts = Path(name).parts
    if any(p == ".." for p in parts) or (parts and ":" in parts[0]):
        raise Unsafe(f"member path {name!r} leaves the directory")
    target = (dest / name).resolve()
    if dest.resolve() not in target.parents and target != dest.resolve():
        raise Unsafe(f"member path {name!r} resolves outside {dest}")
    return target


def extract_tar(fileobj_or_path, dest: Path, stream: bool = False) -> int:
    """Unpack a (gzip) tar: plain files and directories only, every path checked."""
    n = 0
    mode = "r|*" if stream else "r:*"
    kw = {"fileobj": fileobj_or_path} if stream else {"name": str(fileobj_or_path)}
    with tarfile.open(mode=mode, **kw) as t:
        for m in t:
            target = safe_member_path(dest, m.name)
            if m.isdir():
                target.mkdir(parents=True, exist_ok=True)
                continue
            if not m.isreg():
                raise Unsafe(f"member {m.name!r} is not a plain file (type {m.type!r})")
            target.parent.mkdir(parents=True, exist_ok=True)
            src = t.extractfile(m)
            with open(target, "wb") as w:
                shutil.copyfileobj(src, w, CHUNK)
            n += 1
    return n


def extract_zip(path: Path, dest: Path) -> int:
    n = 0
    with zipfile.ZipFile(path) as z:
        for info in z.infolist():
            target = safe_member_path(dest, info.filename)
            mode = (info.external_attr >> 16) & 0o170000
            if mode == 0o120000:
                raise Unsafe(f"member {info.filename!r} is a symbolic link")
            if info.is_dir():
                target.mkdir(parents=True, exist_ok=True)
                continue
            target.parent.mkdir(parents=True, exist_ok=True)
            with z.open(info) as src, open(target, "wb") as w:
                shutil.copyfileobj(src, w, CHUNK)
            n += 1
    return n


class Concat:
    """Read-only stream over files in order (an archive split into parts)."""

    def __init__(self, paths: list[Path]):
        self.paths = list(paths)
        self.cur = None

    def read(self, size: int = -1) -> bytes:
        out = bytearray()
        while size < 0 or len(out) < size:
            if self.cur is None:
                if not self.paths:
                    break
                self.cur = open(self.paths.pop(0), "rb")
            chunk = self.cur.read(-1 if size < 0 else size - len(out))
            if not chunk:
                self.cur.close()
                self.cur = None
                continue
            out += chunk
        return bytes(out)


def archive_dest(d: Path, name: str) -> Path:
    stem = name
    for suffix in (".tar.gz", ".tgz", ".zip", ".tar"):
        if stem.endswith(suffix):
            stem = stem[: -len(suffix)]
            break
    return d / "extracted" / stem


def extract(data: Path, ds: Dataset) -> None:
    d = dataset_dir(data, ds, create=False)
    bad = verify(data, ds)
    if bad:
        raise SystemExit(f"{ds.key}: not downloaded completely: {'; '.join(bad)}")
    rec = load_record(d, ds)
    rec.setdefault("extracted", {})
    jobs: list[tuple[str, object]] = [(f.name, d / f.name) for f in files_of(ds, data) if f.extract]
    jobs += [(name, [d / p for p in parts]) for name, parts in ds.multipart]
    for name, src in jobs:
        if name in rec["extracted"]:
            print(f"{ds.key}/{name}: extracted already", flush=True)
            continue
        dest = archive_dest(d, name)
        tmp = dest.with_name(dest.name + ".part")
        if tmp.exists():
            raise SystemExit(f"{tmp} is left from an interrupted extraction: move it aside, then run again")
        tmp.mkdir(parents=True)
        if isinstance(src, list):
            n = extract_tar(Concat(src), tmp, stream=True)
        elif name.endswith(".zip"):
            n = extract_zip(src, tmp)
        else:
            n = extract_tar(src, tmp)
        tmp.rename(dest)
        rec["extracted"][name] = {"files": n, "to": str(dest.relative_to(d))}
        save_record(d, rec)
        print(f"{ds.key}/{name}: {n} files into {dest}", flush=True)


def members_extracted(src, dest: Path, stream: bool = False, is_zip: bool = False) -> tuple[bool, str]:
    """Is every plain-file member of the archive present under `dest` with its size?"""
    if is_zip:
        with zipfile.ZipFile(src) as z:
            items = [(i.filename, i.file_size) for i in z.infolist() if not i.is_dir()]
    else:
        mode = "r|*" if stream else "r:*"
        kw = {"fileobj": src} if stream else {"name": str(src)}
        with tarfile.open(mode=mode, **kw) as t:
            items = [(m.name, m.size) for m in t if m.isreg()]
    for name, size in items:
        p = safe_member_path(dest, name)
        if not p.is_file() or p.stat().st_size != size:
            return False, f"{name} is not extracted at its size"
    return True, f"{len(items)} members present"


def prune_archives(data: Path, ds: Dataset) -> list[str]:
    """Delete the archives whose contents are verified on disk, keeping how to get them back.

    An archive goes only if (1) it is one this dataset extracts (an `extract` file or a
    multipart set), (2) FETCH.json records its extraction, (3) its bytes on disk still have
    the sha256 FETCH.json recorded, and (4) every plain-file member of it exists under its
    extraction directory with the member's size. Each pruned file's name, URL, bytes and
    sha256 go into FETCH.json under "pruned", so `download` restores and `verify` checks it
    again. Nothing else is touched: no extracted data, no file FETCH.json does not list."""
    d = dataset_dir(data, ds, create=False)
    rec = load_record(d, ds)
    extracted = rec.get("extracted", {})
    urls = {f.name: f.url for f in files_of(ds, data)}
    groups: list[tuple[str, list[str], bool]] = [(f.name, [f.name], False) for f in files_of(ds, data) if f.extract]
    groups += [(name, list(parts), True) for name, parts in ds.multipart]
    pruned = []
    for name, files, multipart in groups:
        if name not in extracted:
            print(f"{ds.key}/{name}: not extracted, kept", flush=True)
            continue
        present = [f for f in files if (d / f).exists()]
        if not present:
            continue
        if len(present) != len(files):
            print(f"{ds.key}/{name}: some parts already gone, kept", flush=True)
            continue
        bad = [f for f in files if f not in rec["files"] or sha256_file(d / f) != rec["files"][f]["sha256"]]
        if bad:
            print(f"{ds.key}/{name}: {bad[0]} differs from FETCH.json, kept", flush=True)
            continue
        dest = d / extracted[name]["to"]
        src = Concat([d / f for f in files]) if multipart else d / files[0]
        ok, why = members_extracted(src, dest, stream=multipart, is_zip=name.endswith(".zip"))
        if not ok:
            print(f"{ds.key}/{name}: {why}, kept", flush=True)
            continue
        rec.setdefault("pruned", {})
        when = datetime.datetime.now(datetime.timezone.utc).isoformat(timespec="seconds")
        for f in files:
            r = rec["files"][f]
            rec["pruned"][f] = {"url": urls.get(f, r.get("url")), "bytes": r["bytes"], "sha256": r["sha256"], "pruned": when, "extractedAs": name}
        save_record(d, rec)
        for f in files:
            os.remove(d / f)
            pruned.append(f)
        print(f"{ds.key}/{name}: pruned {len(files)} file(s), {why}", flush=True)
    return pruned


def main(argv: list[str]) -> int:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--data", type=Path, default=DEFAULT_DATA, help="directory holding one directory per dataset")
    ap.add_argument("--ids", type=Path, help="video ids, one per line, for the datasets that take them (arkitscenes)")
    ap.add_argument("command", choices=["list", "probe", "download", "extract", "verify", "prune-archives", "check"])
    ap.add_argument("datasets", nargs="*")
    a = ap.parse_args(argv)
    global IDS
    if a.ids is not None:
        IDS = [s.strip() for s in a.ids.read_text().split() if s.strip()]
    if a.command == "check":
        # The self-tests, pruning on synthetic archives included (test_fetch.py beside this file).
        import unittest

        sys.path.insert(0, str(Path(__file__).resolve().parent))
        suite = unittest.defaultTestLoader.loadTestsFromName("test_fetch")
        return 0 if unittest.TextTestRunner(verbosity=1).run(suite).wasSuccessful() else 1
    if a.command == "list":
        for ds in DATASETS.values():
            known = [f.size for f in ds.files if f.size is not None]
            size = f"{sum(known) / 1e9:.2f} GB known" if known else "size not known in advance"
            n = f"{len(ds.files):3} files" if not ds.listing else "listed"
            print(f"{ds.key:24} {n}, {size}: {ds.title}\n{'':25}{ds.licence}")
        return 0
    unknown = [k for k in a.datasets if k not in DATASETS]
    if unknown or not a.datasets:
        ap.error(f"name datasets from: {', '.join(DATASETS)}" + (f" (unknown: {', '.join(unknown)})" if unknown else ""))
    status = 0
    for k in a.datasets:
        ds = DATASETS[k]
        if a.command == "probe":
            for f in files_of(ds, a.data):
                p = probe_file(f)
                print(json.dumps(p), flush=True)
                status |= not p["ok"]
        elif a.command == "download":
            download(a.data, ds)
        elif a.command == "prune-archives":
            prune_archives(a.data, ds)
        elif a.command == "extract":
            extract(a.data, ds)
        else:
            bad = verify(a.data, ds)
            print(f"{k}: " + ("ok" if not bad else "; ".join(bad)))
            status |= bool(bad)
    return status


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
