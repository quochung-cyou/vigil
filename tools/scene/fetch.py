#!/usr/bin/env python3
"""Download every external input of the scene assets and verify it.

Inputs (all official sources, listed in tools/scene/sources.json):
- Poly Haven models (CC0, https://polyhaven.com/license) through the
  official API (https://api.polyhaven.com/files/<id>): the glTF at the
  chosen resolution, its .bin and textures, and the asset info (authors,
  dimensions).
- NASA JPL ECOSTRESS spectral library files
  (https://speclib.jpl.nasa.gov/ecospeclibdata/<file>).
- ITU-R P.2040-4 (09/2025), the official PDF from itu.int.
- Manufacturer documents (product dimensions), from the manufacturer's site.

Everything lands in $SCENE_CACHE (default ~/.cache/vigil-scene), one
directory per source, and is checked against tools/scene/SHA256SUMS. A file
whose hash differs is an error; a file not yet in SHA256SUMS is an error too
unless --pin is given, which records it (review the diff of SHA256SUMS).
Poly Haven also publishes an md5 per file; it is checked on download.

    python3 tools/scene/fetch.py            fetch what is missing, verify all
    python3 tools/scene/fetch.py --pin      also record hashes of new files
    python3 tools/scene/fetch.py --check    verify the cache only (no network)
"""

from __future__ import annotations

import argparse
import hashlib
import json
import os
import sys
import urllib.request
from pathlib import Path

HERE = Path(__file__).resolve().parent
SOURCES = HERE / "sources.json"
SUMS = HERE / "SHA256SUMS"
USER_AGENT = "vigil-scene-fetch/1 (+https://github.com; asset pipeline)"


def cache_dir() -> Path:
    return Path(os.environ.get("SCENE_CACHE", Path.home() / ".cache" / "vigil-scene"))


def sha256(path: Path) -> str:
    h = hashlib.sha256()
    with path.open("rb") as f:
        for chunk in iter(lambda: f.read(1 << 20), b""):
            h.update(chunk)
    return h.hexdigest()


def md5(path: Path) -> str:
    h = hashlib.md5()
    with path.open("rb") as f:
        for chunk in iter(lambda: f.read(1 << 20), b""):
            h.update(chunk)
    return h.hexdigest()


def get(url: str, dest: Path) -> None:
    dest.parent.mkdir(parents=True, exist_ok=True)
    req = urllib.request.Request(url, headers={"User-Agent": USER_AGENT})
    tmp = dest.with_suffix(dest.suffix + ".part")
    with urllib.request.urlopen(req, timeout=120) as r, tmp.open("wb") as f:
        while chunk := r.read(1 << 20):
            f.write(chunk)
    tmp.replace(dest)


def get_json(url: str) -> dict:
    req = urllib.request.Request(url, headers={"User-Agent": USER_AGENT})
    with urllib.request.urlopen(req, timeout=60) as r:
        return json.load(r)


def read_sums() -> dict[str, str]:
    sums = {}
    if SUMS.exists():
        for line in SUMS.read_text().splitlines():
            if line.strip() and not line.startswith("#"):
                digest, name = line.split(None, 1)
                sums[name.strip()] = digest
    return sums


def write_sums(sums: dict[str, str]) -> None:
    lines = ["# sha256 of every external scene input, relative to $SCENE_CACHE (tools/scene/fetch.py)"]
    lines += [f"{d}  {n}" for n, d in sorted(sums.items())]
    SUMS.write_text("\n".join(lines) + "\n")


def planned(sources: dict, offline: bool, cache: Path) -> list[tuple[str, str, str | None, bool]]:
    """(relative path, url, md5 or None, pinned) of every input file. API
    responses (info.json, files.json) are kept but not pinned: they carry
    live counters; the content they point to is pinned."""
    files = []
    for a in sources["assets"]:
        src = a["source"]
        if src["type"] != "polyhaven":
            continue
        pid, res = src["id"], src["resolution"]
        base = f"polyhaven/{pid}"
        info_path = cache / base / "info.json"
        files_path = cache / base / "files.json"
        if not offline:
            for p, url in ((info_path, f"https://api.polyhaven.com/info/{pid}"), (files_path, f"https://api.polyhaven.com/files/{pid}")):
                if not p.exists():
                    p.parent.mkdir(parents=True, exist_ok=True)
                    p.write_text(json.dumps(get_json(url), indent=1, sort_keys=True) + "\n")
        files.append((f"{base}/info.json", f"https://api.polyhaven.com/info/{pid}", None, False))
        files.append((f"{base}/files.json", f"https://api.polyhaven.com/files/{pid}", None, False))
        if not files_path.exists():
            raise SystemExit(f"missing {files_path}: run without --check first")
        gl = json.loads(files_path.read_text())["gltf"][res]["gltf"]
        files.append((f"{base}/{res}/{pid}_{res}.gltf", gl["url"], gl["md5"], True))
        for rel, inc in gl.get("include", {}).items():
            files.append((f"{base}/{res}/{rel}", inc["url"], inc["md5"], True))
    for t in sources.get("textures", []):
        pid, res = t["id"], t["resolution"]
        base = f"polyhaven-textures/{pid}"
        files_path = cache / base / "files.json"
        info_path = cache / base / "info.json"
        if not offline:
            for p, url in ((info_path, f"https://api.polyhaven.com/info/{pid}"), (files_path, f"https://api.polyhaven.com/files/{pid}")):
                if not p.exists():
                    p.parent.mkdir(parents=True, exist_ok=True)
                    p.write_text(json.dumps(get_json(url), indent=1, sort_keys=True) + "\n")
        files.append((f"{base}/info.json", f"https://api.polyhaven.com/info/{pid}", None, False))
        files.append((f"{base}/files.json", f"https://api.polyhaven.com/files/{pid}", None, False))
        if not files_path.exists():
            raise SystemExit(f"missing {files_path}: run without --check first")
        fj = json.loads(files_path.read_text())
        for m in t["maps"]:
            entry = fj[m][res]["jpg"]
            files.append((f"{base}/{res}/{pid}_{m}_{res}.jpg", entry["url"], entry["md5"], True))
    for s in sources["spectra"]:
        files.append((f"ecostress/{s['file']}", f"https://speclib.jpl.nasa.gov/ecospeclibdata/{s['file']}", None, True))
    for d in sources["documents"]:
        files.append((d["path"], d["url"], None, True))
    return files


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--pin", action="store_true", help="record the hashes of files not yet in SHA256SUMS")
    ap.add_argument("--check", action="store_true", help="verify the cache only, no network")
    a = ap.parse_args()
    sources = json.loads(SOURCES.read_text())
    cache = cache_dir()
    sums = read_sums()
    problems, fetched, pinned = [], 0, 0
    for rel, url, want_md5, pin in planned(sources, a.check, cache):
        p = cache / rel
        if not p.exists():
            if a.check:
                problems.append(f"{rel}: missing (run tools/scene/fetch.py)")
                continue
            get(url, p)
            fetched += 1
            if want_md5 and md5(p) != want_md5:
                problems.append(f"{rel}: md5 {md5(p)} but Poly Haven publishes {want_md5}")
                continue
        if not pin:
            continue
        digest = sha256(p)
        if rel not in sums:
            if a.pin:
                sums[rel] = digest
                pinned += 1
            else:
                problems.append(f"{rel}: not in SHA256SUMS (review, then fetch.py --pin)")
        elif sums[rel] != digest:
            problems.append(f"{rel}: sha256 {digest}, SHA256SUMS says {sums[rel]}")
    if pinned:
        write_sums(sums)
    for p in problems:
        print(f"fetch: {p}", file=sys.stderr)
    print(f"fetch: {fetched} downloaded, {pinned} pinned, {len(problems)} problems, cache {cache}")
    return 1 if problems else 0


if __name__ == "__main__":
    sys.exit(main())
