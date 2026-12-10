#!/usr/bin/env python3
"""Fetch the public clinical radar vital-signs dataset used to validate the
breathing-rate stage on real people (vigil-vitals-lab vigil_breathing_real).

Dataset: Schellenberger S, Shi K, et al. "A dataset of clinically recorded
radar vital signs with synchronised reference sensor signals." Sci Data
2020;7:291 (PMID 32901032). figshare article 12186516
(10.6084/m9.figshare.12186516.v2), licence CC BY 4.0.

  tools/vitals/fetch_radar_dataset.py --to code/target-vitals/out/real
  tools/vitals/fetch_radar_dataset.py --to DIR --scenarios all
  tools/vitals/fetch_radar_dataset.py --check

Downloads every file of version 2 of the record from the figshare API
(api.figshare.com): the three subject archives and additional_data.xlsx (the
subjects' table). Verifies each against figshare's md5 and writes
<to>/download/SHA256SUMS. Extracts the Resting and Apnea recordings
(--scenarios resting-apnea, the default) or every recording (--scenarios all:
also Valsalva, TiltUp, TiltDown) into <to>/extract and writes
<to>/extract/SHA256SUMS. Downloads go to <to>/download (kept: re-runs skip
verified files). Nothing from the archives is executed: members are extracted
as data, only *.mat names, never outside <to>/extract.
"""

import argparse
import hashlib
import json
import sys
import urllib.request
import zipfile
from pathlib import Path

ARTICLE = 12186516
VERSION = 2
API = f"https://api.figshare.com/v2/articles/{ARTICLE}/versions/{VERSION}"
SCENARIOS = {
    "resting-apnea": ("_Resting.mat", "_Apnea.mat"),
    "all": ("_Resting.mat", "_Apnea.mat", "_Valsalva.mat", "_TiltUp.mat", "_TiltDown.mat"),
}


def md5_file(path: Path) -> str:
    h = hashlib.md5()
    with open(path, "rb") as f:
        for block in iter(lambda: f.read(1 << 20), b""):
            h.update(block)
    return h.hexdigest()


def sha256_file(path: Path) -> str:
    h = hashlib.sha256()
    with open(path, "rb") as f:
        for block in iter(lambda: f.read(1 << 20), b""):
            h.update(block)
    return h.hexdigest()


def wanted(name: str, keep: tuple = SCENARIOS["resting-apnea"]) -> bool:
    return name.endswith(keep) and "/" in name and not name.startswith("__MACOSX")


def safe_member(name: str) -> bool:
    p = Path(name)
    return not p.is_absolute() and ".." not in p.parts


def record_files(meta: dict) -> list:
    """Every file of the record whose name is a plain file name (no path)."""
    return [f for f in meta["files"] if f["name"] == Path(f["name"]).name and f["name"] not in ("", ".", "..")]


def archives(meta: dict) -> list:
    return [f for f in record_files(meta) if f["name"].endswith(".zip")]


def fetch(to: Path, keep: tuple) -> int:
    dl = to / "download"
    ex = to / "extract"
    dl.mkdir(parents=True, exist_ok=True)
    ex.mkdir(parents=True, exist_ok=True)
    with urllib.request.urlopen(API, timeout=60) as r:
        meta = json.load(r)
    print(f"{meta['title']} ({meta['doi']}), licence {meta['license']['name']}")
    for f in record_files(meta):
        target = dl / f["name"]
        if target.exists() and md5_file(target) == f["computed_md5"]:
            print(f"ok      {f['name']} (already downloaded)")
        else:
            print(f"fetch   {f['name']} ({f['size'] / 1e9:.2f} GB)")
            urllib.request.urlretrieve(f["download_url"], target)
            got = md5_file(target)
            if got != f["computed_md5"]:
                print(f"ERROR: md5 {got} != figshare {f['computed_md5']} for {f['name']}", file=sys.stderr)
                return 1
            print(f"ok      {f['name']} md5 {got}")
    names = sorted(f["name"] for f in record_files(meta))
    (dl / "SHA256SUMS").write_text("".join(f"{sha256_file(dl / n)}  {n}\n" for n in names))
    for f in archives(meta):
        with zipfile.ZipFile(dl / f["name"]) as z:
            for m in z.namelist():
                if wanted(m, keep) and safe_member(m):
                    out = ex / m
                    if not out.exists():
                        z.extract(m, ex)
    sums = sorted(p for p in ex.rglob("*.mat"))
    lines = [f"{sha256_file(p)}  {p.relative_to(ex)}" for p in sums]
    (ex / "SHA256SUMS").write_text("\n".join(lines) + "\n")
    print(f"extracted {len(sums)} recordings into {ex}")
    return 0


def check() -> int:
    assert wanted("GDN0001/GDN0001_1_Resting.mat")
    assert wanted("GDN0004/GDN0004_3_Apnea.mat")
    assert not wanted("GDN0001/GDN0001_2_Valsalva.mat")
    assert not wanted("__MACOSX/GDN0001/._GDN0001_1_Resting.mat")
    every = SCENARIOS["all"]
    for n in ("GDN0001/GDN0001_2_Valsalva.mat", "GDN0001/GDN0001_3_TiltUp.mat", "GDN0001/GDN0001_4_TiltDown.mat", "GDN0001/GDN0001_1_Resting.mat"):
        assert wanted(n, every), n
    assert not wanted("__MACOSX/GDN0001/._GDN0001_2_Valsalva.mat", every)
    assert not wanted("GDN0001_1_Resting.mat", every)
    assert safe_member("GDN0001/a.mat") and not safe_member("../x.mat") and not safe_member("/etc/x.mat")
    meta = {"files": [{"name": "a.zip"}, {"name": "additional_data.xlsx"}, {"name": "../b.zip"}]}
    assert [f["name"] for f in archives(meta)] == ["a.zip"]
    assert [f["name"] for f in record_files(meta)] == ["a.zip", "additional_data.xlsx"]
    assert API.endswith("/articles/12186516/versions/2")
    print("check: OK")
    return 0


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--to", type=Path, default=Path("code/target-vitals/out/real"))
    ap.add_argument("--scenarios", choices=sorted(SCENARIOS), default="resting-apnea")
    ap.add_argument("--check", action="store_true")
    a = ap.parse_args()
    return check() if a.check else fetch(a.to, SCENARIOS[a.scenarios])


if __name__ == "__main__":
    sys.exit(main())
