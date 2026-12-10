"""The ratchet: known open audit findings may fail; anything else blocks.

open.json (docs/audit/<date>/open.json):

  {"ledger": "docs/audit/2026-11-12/LEDGER.md",
   "open": {"A-22": {"owner": "DAY", "checks": ["provenance"],
                     "allow": ["recordings/day.json"],      # optional: only these keys
                     "why": "day.json has no manifest"}}}

A finding is *known* when its id is open and its key is allowed (no allow list = any key).
Only new failures block: NEW findings, findings of a closed id, new keys of an open id.
A known instance that no longer fails is *resolved*: reported, never blocking, and dropped
from open.json by `prune` (tools/gate.sh --prune-open), so fix patches need not edit
open.json. Once dropped, that instance must keep passing.
"""
from __future__ import annotations

import re
from dataclasses import dataclass, field
from pathlib import Path

from findings import Finding, load_json

LEDGER_ID = re.compile(r"^\| ([A-Z]-\d+)\b", re.M)
ROUTED_ID = re.compile(r"\b([A-Z]{1,4}-\d{2})\b")


def ledger_ids(ledger: Path) -> set[str]:
    """The ledger's ids, plus ids raised since and routed in ROUTING.md beside it (N-01, DUP-01 ...)."""
    ids = set(LEDGER_ID.findall(ledger.read_text()))
    routing = ledger.with_name("ROUTING.md")
    if routing.is_file():
        ids |= set(ROUTED_ID.findall(routing.read_text()))
    return ids


@dataclass
class Verdict:
    known: list[Finding] = field(default_factory=list)
    blocking: list[tuple[Finding, str]] = field(default_factory=list)
    closable: list[str] = field(default_factory=list)
    stale_keys: list[tuple[str, str]] = field(default_factory=list)
    config_errors: list[str] = field(default_factory=list)

    @property
    def ok(self) -> bool:
        return not self.blocking and not self.config_errors


def load_open(path: Path, root: Path, known_checks: set[str]) -> tuple[dict, list[str]]:
    doc = load_json(path)
    errors = []
    ledger = root / doc.get("ledger", "")
    ids = ledger_ids(ledger) if ledger.is_file() else set()
    if not ids:
        errors.append(f"{path}: ledger {doc.get('ledger')!r} not found or has no ids")
    for fid, entry in doc.get("open", {}).items():
        if ids and fid not in ids:
            errors.append(f"{path}: {fid} is not a ledger id")
        for c in entry.get("checks", []):
            if c not in known_checks:
                errors.append(f"{path}: {fid} names unknown check {c!r}")
        if not entry.get("owner") or not entry.get("why"):
            errors.append(f"{path}: {fid} needs an owner and a why")
    return doc.get("open", {}), errors


def judge(findings: list[Finding], open_entries: dict, ran: set[str], config_errors: list[str]) -> Verdict:
    v = Verdict(config_errors=list(config_errors))
    failing_keys: dict[str, set[str]] = {}
    for f in findings:
        entry = open_entries.get(f.id)
        failing_keys.setdefault(f.id, set()).add(f.key)
        if entry is None:
            v.blocking.append((f, "new finding" if f.id == "NEW" else f"{f.id} is not open"))
        elif "allow" in entry and f.key not in entry["allow"]:
            v.blocking.append((f, f"{f.id} is open, but this instance is new"))
        elif f.check not in entry.get("checks", []):
            v.blocking.append((f, f"{f.id} is open, but not for check {f.check}"))
        else:
            v.known.append(f)
    for fid, entry in sorted(open_entries.items()):
        checks = set(entry.get("checks", []))
        if checks and checks <= ran and fid not in failing_keys:
            v.closable.append(fid)
        for k in entry.get("allow", []):
            if checks <= ran and k not in failing_keys.get(fid, set()):
                v.stale_keys.append((fid, k))
    return v


def prune(doc: dict, v: Verdict) -> tuple[dict, int]:
    """open.json without the resolved instances (and ids with none left). Returns (doc, removed)."""
    stale = {}
    for fid, key in v.stale_keys:
        stale.setdefault(fid, set()).add(key)
    out = {k: dict(e) for k, e in doc.get("open", {}).items() if k not in v.closable}
    removed = len(doc.get("open", {})) - len(out)
    for fid, keys in stale.items():
        if fid in out and "allow" in out[fid]:
            before = len(out[fid]["allow"])
            out[fid]["allow"] = [k for k in out[fid]["allow"] if k not in keys]
            removed += before - len(out[fid]["allow"])
            if not out[fid]["allow"]:
                del out[fid]
    return {**doc, "open": out}, removed


RANGE = re.compile(r"\b([A-Z])-(\d+) to \1-(\d+)\b")
ID = re.compile(r"\b([A-Z]-\d+)\b")


def routing_owners(routing: Path) -> dict[str, str]:
    """Ledger id -> owner, from ROUTING.md's table (| owner | what | findings |; "E-03 to E-11" ranges)."""
    owners: dict[str, str] = {}
    for line in routing.read_text().splitlines():
        cells = [c.strip() for c in line.strip().strip("|").split("|")]
        if len(cells) < 3 or cells[0] in ("owner", "id", "") or set(cells[0]) <= set("-: "):
            continue
        if re.fullmatch(r"[A-Z]{1,4}-\d{2}", cells[0]):
            # "Findings raised after the audit": | id | what | evidence | owner |
            owners.setdefault(cells[0], cells[-1])
            continue
        ids = cells[2]
        for m in RANGE.finditer(ids):
            for k in range(int(m.group(2)), int(m.group(3)) + 1):
                owners.setdefault(f"{m.group(1)}-{k:02d}", cells[0])
        for i in ID.findall(RANGE.sub("", ids)):
            owners.setdefault(i, cells[0])
    return owners


def ledger_fixes(ledger: Path) -> dict[str, str]:
    """Ledger id -> its "fix" column (the last cell of the findings table)."""
    fixes = {}
    for line in ledger.read_text().splitlines():
        m = LEDGER_ID.match(line)
        if m:
            cells = [c.strip() for c in line.strip().strip("|").split("|")]
            fixes[m.group(1)] = cells[-1]
    return fixes


def suggest(findings: list[Finding], owners: dict[str, str] | None = None,
            fixes: dict[str, str] | None = None) -> dict:
    """An open.json "open" map for the given findings: checks and keys, owner and why when known."""
    out: dict[str, dict] = {}
    for f in sorted(findings, key=lambda x: (x.id, x.check, x.key)):
        e = out.setdefault(f.id, {"owner": (owners or {}).get(f.id, "?"), "checks": [], "allow": [],
                                  "why": (fixes or {}).get(f.id, f.message)})
        if f.check not in e["checks"]:
            e["checks"].append(f.check)
        if f.key not in e["allow"]:
            e["allow"].append(f.key)
    return out


def merge_ids(doc: dict, suggested: dict, ids: list[str]) -> dict:
    """open.json `doc` with the entries of `ids` replaced by `suggested`'s (dropped when an id has
    no findings any more); every other entry is kept as it is. For landing a new check: its ids'
    current instances become known without re-deciding anyone else's."""
    before = doc.get("open", {})
    open_ = {}
    for k, v in before.items():
        if k not in ids:
            open_[k] = v
        elif k in suggested:
            open_[k] = suggested[k]
    open_.update({i: suggested[i] for i in ids if i in suggested and i not in open_})
    if list(before) == sorted(before):
        open_ = dict(sorted(open_.items()))
    return {**doc, "open": open_}
