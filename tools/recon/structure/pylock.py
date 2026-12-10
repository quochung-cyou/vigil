"""A pip installation report as a hash-pinned requirements lock.

  python -I pylock.py REPORT.json > LOCK.txt

pip's `install --report` (pip.pypa.io/en/stable/reference/installation-report/)
lists every distribution it installed with "metadata" (name, version) and
"download_info" (url, and for archives "archive_info": {"hashes": {"sha256": ...}}).
The lock is one `name==version --hash=sha256:...` line per downloaded archive,
installable with `pip install --require-hashes -r LOCK.txt`. An archive the
index served without a hash is fetched again from its URL and hashed. A
distribution installed from a local directory (detectron2's pinned clone) has
no archive and is listed as a comment with its path; setup_detectron.sh
installs it.
"""
from __future__ import annotations

import json
import sys
from pathlib import Path


def fetch_sha256(url: str) -> str:
    """The sha256 of an archive the index served without a hash fragment (the PyTorch index's
    jinja2 wheel): the bytes fetched from the same URL."""
    import hashlib
    import urllib.request

    with urllib.request.urlopen(url, timeout=120) as r:
        return hashlib.sha256(r.read()).hexdigest()


def lock_lines(report: dict, fetch=fetch_sha256) -> list[str]:
    lines, local = [], []
    for item in sorted(report["install"], key=lambda i: i["metadata"]["name"].lower()):
        name, version = item["metadata"]["name"], item["metadata"]["version"]
        info = item.get("download_info", {})
        sha = info.get("archive_info", {}).get("hashes", {}).get("sha256")
        if sha is None and "archive_info" in info and info.get("url", "").startswith(("https://", "file://")):
            sha = fetch(info["url"])
        if sha is None:
            local.append(f"# {name}=={version} from {info.get('url', '?')} (no archive hash)")
            continue
        lines.append(f"{name}=={version} --hash=sha256:{sha}")
    return lines + local


def main(argv: list[str]) -> int:
    if len(argv) != 1:
        print(__doc__, file=sys.stderr)
        return 2
    print("\n".join(lock_lines(json.loads(Path(argv[0]).read_text()))))
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
