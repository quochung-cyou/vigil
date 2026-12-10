"""One finding of a gate check: which audit ledger id it belongs to, a stable key, and what is wrong.

Every check is a function `(root: Path) -> list[Finding]`. The id is a ledger id
(docs/audit/<date>/LEDGER.md) when the problem is a known class from the audit,
or NEW when nothing in the ledger covers it (always blocking). The key is stable
across runs (a path, a path plus a field), so the ratchet can allow exactly the
known instances of an open finding and block any new one.
"""
from __future__ import annotations

import gzip
import hashlib
import json
from dataclasses import asdict, dataclass
from pathlib import Path

NEW = "NEW"
GZIP_MAGIC = b"\x1f\x8b"


@dataclass(frozen=True)
class Finding:
    id: str
    check: str
    key: str
    message: str

    def line(self) -> str:
        return f"FAIL {self.id} {self.check}: {self.key}: {self.message}"

    def to_json(self) -> str:
        return json.dumps(asdict(self), ensure_ascii=False, sort_keys=True)

    @staticmethod
    def from_json(text: str) -> "Finding":
        return Finding(**json.loads(text))


def sha256_file(path: Path) -> str:
    h = hashlib.sha256()
    with path.open("rb") as f:
        for chunk in iter(lambda: f.read(1 << 20), b""):
            h.update(chunk)
    return h.hexdigest()


def content_bytes(path: Path) -> bytes:
    """A file's content: the JSON inside a gzip file (told by its magic bytes, as vigil-wing's
    read_json_bytes does), else the bytes as stored. The site serves recordings gzipped, and
    every sha256 vigil-wing records is of the content, however it is stored."""
    data = path.read_bytes()
    return gzip.decompress(data) if data[:2] == GZIP_MAGIC else data


def sha256_content(path: Path) -> str:
    """sha256 of `content_bytes` (a manifest `files` record's `sha256`)."""
    return hashlib.sha256(content_bytes(path)).hexdigest()


def load_json(path: Path):
    """Plain or gzip JSON."""
    return json.loads(content_bytes(path).decode("utf-8"))


def read_text(path: Path) -> str:
    """Plain or gzip text, undecodable bytes replaced (for phrase and name searches)."""
    return content_bytes(path).decode("utf-8", errors="replace")


def rel(root: Path, path: Path) -> str:
    return path.relative_to(root).as_posix()
