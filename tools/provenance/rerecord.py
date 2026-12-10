#!/usr/bin/env python3
"""Re-record the paths on named lines of committed run outputs by the stamp rule (LEAK-01).

A committed copy of a past run's output can name the folders the run lived in. Where the run is not
rerun (a frozen registration's one run, a generator that never landed, an interactive run), this
tool rewrites the absolute path words on the lines a spec names, by the rule every recorded path
follows (stamp.recorded_path: vigil-provenance's recorded_path, the word rule of recorded_command,
held equal by stamp_vectors.json), with the run's folder (--root) as the root and the working
directory: a path inside the root by its root-relative path, a path outside it by its last
component. A line the spec does not name never changes; no edit is made by hand.

  python3 -I tools/provenance/rerecord.py --spec SPEC --root DIR [--tree DIR] [--dry-run] [--log FILE]
  python3 -I tools/provenance/rerecord.py --check      self-test (test_rerecord.py, also run by check.py --check)

The spec (JSON), its files relative to --tree (default: this file's tree):
  {"edits":  [{"file": F, "lines": [N, ...]}],
   "repins": [{"file": F, "line": N, "partner": G}]}
Lines are numbered from 1 at each newline, as grep -n and sed number them.

An absolute path word starts with one "/" (not "//": a URL's) at the start of the line, after
white space, after one of " ' ` ( [ { = : , ; | > or after a backslash escape \\n \\t \\r \\" (text
escaped in a JSON string), and runs over letters, digits and . _ ~ + @ % - /. A "/" after any
other character starts no path: km/h, m/s, 1/2, ~/x, </code>, ${X}/y, src/**/z. A word's trailing
"/" (dir/{a,b}) and a sentence's final dots after it stay as text after the rewritten path.

A repin's line holds exactly one 64-hex-digit sha256: it must be the sha256 of the partner's bytes
before this run (else the pin is stale), and becomes the sha256 of the partner's bytes after it
(the partner's own rewrites and repins included).

The run is all or nothing: every refusal is reported and no file is written when there is one.
Refused: a named line with no absolute path word, or out of range, or not UTF-8; a changed line
holding a path into a home folder or a hidden folder named by a word of the trace check's list,
or a rewritten one still holding an absolute path word; a stale pin, a pin line without exactly
one sha256, a partner this run leaves unchanged; a .json file that does not parse after the run,
or whose parsed value differs from the old one other than in strings (the same keys in the same
order, the same types, the same other values); a file that is not a regular file under --tree (a
symlink included); a spec of another shape.

Running a spec twice changes nothing: the second run refuses (a named line with no absolute path
word), so a spec is never applied twice silently. This is intended.

Neither the output nor the log holds an old line's text (it holds the paths this tool removes):
each changed line is shown by its number, the sha256 of its old bytes as in the file, newline
included (what `sed -n Np FILE | sha256sum` prints), and its new text; each file by its old and
new sha256. --dry-run writes no file of the tree (--log is still written, marked dryRun).
"""
from __future__ import annotations

import argparse
import hashlib
import json
import os
import re
import sys
import tempfile
from dataclasses import dataclass, field
from pathlib import Path, PurePosixPath

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))

import stamp  # noqa: E402
import trace_checks  # noqa: E402

TOOL = "tools/provenance/rerecord.py"
ABS_WORD = re.compile(r"""(?:^|(?<=[\s"'`(\[{=:,;|>])|(?<=\\[nrt"]))/(?=[\w.~+@%-])[\w.~+@%/-]*""")
"""An absolute path word (the module's text gives the rule)."""
HOME_ROOT = re.compile(r"(?<![\w.~-])/(?:home|Users)/")
"""A home folder's root: the trace check's MACHINE_PATH, with or without a name after it."""
HIDDEN = re.compile(r"(?<!\w)\.([A-Za-z]+(?:-[A-Za-z]+)*)")
"""A hidden folder or file name (a dot not after a letter or digit, so no file extension)."""
SHA256 = re.compile(r"(?<![0-9A-Fa-f])[0-9A-Fa-f]{64}(?![0-9A-Fa-f])")
SPEC_KEYS = {"edits", "repins"}
EDIT_KEYS = {"file", "lines"}
REPIN_KEYS = {"file", "line", "partner"}


def sha256(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def split_lines(data: bytes) -> list[bytes]:
    """`data` as its lines, each with its newline (the last one may have none); joined, `data`."""
    parts = data.split(b"\n")
    return [p + b"\n" for p in parts[:-1]] + ([parts[-1]] if parts[-1] else [])


def _split_word(word: str) -> tuple[str, str]:
    """(the path, the text kept after it): a sentence's final dots, then the path's trailing "/"."""
    core, tail = word, ""
    bare = core.rstrip(".")
    if bare != core and not bare.endswith("/"):
        core, tail = bare, core[len(bare):]
    bare = core.rstrip("/")
    return bare, core[len(bare):] + tail


def rewrite_line(text: str, root: Path) -> tuple[str, int]:
    """`text` with each absolute path word by the stamp rule (root and working directory `root`),
    and how many words there were."""
    n = 0

    def one(m: re.Match) -> str:
        nonlocal n
        n += 1
        path, tail = _split_word(m.group(0))
        return stamp.recorded_path(path, root=root, cwd=root) + tail

    return ABS_WORD.sub(one, text), n


def _hidden_listed(text: str, rules: trace_checks.Rules) -> bool:
    return any(trace_checks.cached_hash(f) in rules.words
               for m in HIDDEN.finditer(text) for f in trace_checks.forms(m.group(1)))


def line_problems(text: str, rules: trace_checks.Rules = trace_checks.RULES, rewritten: bool = True) -> list[str]:
    """What a changed line may not hold: a path into a home folder, a hidden folder named by a word
    of the trace check's list, and on a rewritten line any absolute path word."""
    out = []
    hint = "" if rewritten else "; name the line in edits too"
    if rewritten and ABS_WORD.search(text):
        out.append("still holds an absolute path word after the rewrite (the rule keeps a path ending in .. as given)")
    if HOME_ROOT.search(text) or trace_checks.has_machine_path(text):
        out.append("still holds a path into a home folder"
                   + (" (one this tool does not take for a path word, such as a URL's)" if rewritten else hint))
    if _hidden_listed(text, rules):
        out.append("still names a hidden folder named by a word of the trace check's list" + hint)
    return out


class _Object(list):
    """A JSON object as its (key, value) pairs, in order, duplicates kept."""


def _load_json(data: bytes):
    return json.loads(data, object_pairs_hook=_Object)


def _kind(v) -> str:
    return {_Object: "object", list: "array", str: "string", bool: "boolean", int: "number",
            float: "number", type(None): "null"}.get(type(v), type(v).__name__)


def _key(k: str, i: int) -> str:
    """A key as a location names it; by its position when it looks like a path (old text)."""
    return f"[key {i}]" if "/" in k or HOME_ROOT.search(k) else f"[{json.dumps(k)}]"


def json_difference(old, new, where: str = "$") -> str | None:
    """Where `new` differs from `old` other than in a string leaf (None: nowhere)."""
    if type(old) is not type(new):
        return f"{where}: a {_kind(old)} became a {_kind(new)}"
    if isinstance(old, _Object):
        if len(old) != len(new) or any(a != b for (a, _), (b, _) in zip(old, new)):
            return f"{where}: its keys changed"
        for i, ((k, a), (_, b)) in enumerate(zip(old, new)):
            if (d := json_difference(a, b, f"{where}{_key(k, i)}")) is not None:
                return d
        return None
    if isinstance(old, list):
        if len(old) != len(new):
            return f"{where}: its length changed"
        for i, (a, b) in enumerate(zip(old, new)):
            if (d := json_difference(a, b, f"{where}[{i}]")) is not None:
                return d
        return None
    if isinstance(old, str) or old == new or (old != old and new != new):
        return None
    return f"{where}: a {_kind(old)} changed"


@dataclass
class Text:
    """One file of the run: its bytes before, its lines now, and what changed on which line."""
    rel: str
    path: Path
    old: bytes
    lines: list[bytes]
    changed: dict[int, dict] = field(default_factory=dict)

    def new(self) -> bytes:
        return b"".join(self.lines)


@dataclass
class Run:
    files: dict[str, Text] = field(default_factory=dict)
    refusals: list[str] = field(default_factory=list)

    def changed(self) -> list[Text]:
        return [t for t in self.files.values() if t.changed]


def _rel_file(tree: Path, given, what: str, refusals: list[str]) -> tuple[str, Path] | None:
    """(the tree-relative path, the file) of a spec's file, or None, refused."""
    if not isinstance(given, str) or not given:
        refusals.append(f"spec: {what}: a file is a non-empty tree-relative path, not {json.dumps(given)}")
        return None
    if PurePosixPath(given).is_absolute():
        refusals.append(f"{what}: an absolute path, not a path relative to --tree")
        return None
    p = tree / given
    if p.is_symlink():
        refusals.append(f"{given}: a symlink; give the file it names")
        return None
    real = p.resolve()
    try:
        rel = real.relative_to(tree).as_posix()
    except ValueError:
        refusals.append(f"{given}: not under --tree")
        return None
    if not real.is_file():
        refusals.append(f"{given}: not a regular file under --tree")
        return None
    return rel, real


def _line_no(v) -> bool:
    return isinstance(v, int) and not isinstance(v, bool)


def _parse_spec(spec, refusals: list[str]) -> tuple[list[dict], list[dict]]:
    if not isinstance(spec, dict) or set(spec) - SPEC_KEYS or not set(spec) & SPEC_KEYS:
        refusals.append('spec: an object with "edits" and/or "repins", and no other key')
        return [], []
    edits, repins = spec.get("edits", []), spec.get("repins", [])
    if not isinstance(edits, list) or not isinstance(repins, list) or not (edits or repins):
        refusals.append('spec: "edits" and "repins" are lists, and at least one names something')
        return [], []
    good_edits, good_repins = [], []
    for i, e in enumerate(edits):
        if (not isinstance(e, dict) or set(e) != EDIT_KEYS or not isinstance(e["lines"], list) or not e["lines"]
                or not all(_line_no(n) for n in e["lines"])):
            refusals.append(f'spec: edits[{i}]: {{"file": F, "lines": [N, ...]}}, line numbers whole numbers')
        else:
            good_edits.append(e)
    for i, r in enumerate(repins):
        if (not isinstance(r, dict) or set(r) != REPIN_KEYS or not _line_no(r["line"])
                or not isinstance(r["partner"], str)):
            refusals.append(f'spec: repins[{i}]: {{"file": F, "line": N, "partner": G}}, N a whole number')
        else:
            good_repins.append(r)
    return good_edits, good_repins


def plan(spec, tree: Path, root: Path, rules: trace_checks.Rules = trace_checks.RULES) -> Run:
    """The run `spec` asks for, in memory: every file's new bytes, or the refusals."""
    run = Run()
    refused = run.refusals
    tree = tree.resolve()
    edits, repins = _parse_spec(spec, refused)

    def text(given, what: str) -> Text | None:
        got = _rel_file(tree, given, what, refused)
        if got is None:
            return None
        rel, real = got
        if rel not in run.files:
            data = real.read_bytes()
            run.files[rel] = Text(rel, real, data, split_lines(data))
        return run.files[rel]

    def line_of(t: Text, n: int) -> str | None:
        if not 1 <= n <= len(t.lines):
            refused.append(f"{t.rel}:{n}: out of range (the file has {len(t.lines)} lines)")
            return None
        try:
            return t.lines[n - 1].removesuffix(b"\n").decode("utf-8")
        except UnicodeDecodeError:
            refused.append(f"{t.rel}:{n}: not UTF-8 text")
            return None

    def put(t: Text, n: int, new: str) -> None:
        end = b"\n" if t.lines[n - 1].endswith(b"\n") else b""
        t.lines[n - 1] = new.encode("utf-8") + end

    edited: set[str] = set()
    for e in edits:
        t = text(e["file"], "edits")
        if t is None:
            continue
        if t.rel in edited:
            refused.append(f"{t.rel}: named in two edits; give all its lines in one")
            continue
        edited.add(t.rel)
        if len(set(e["lines"])) != len(e["lines"]):
            refused.append(f"{t.rel}: a line named twice")
        for n in sorted(set(e["lines"])):
            old = line_of(t, n)
            if old is None:
                continue
            new, words = rewrite_line(old, root)
            if words == 0:
                refused.append(f"{t.rel}:{n}: no absolute path word (has this spec run already?)")
                continue
            t.changed[n] = {"line": n, "oldSha256": sha256(t.lines[n - 1]), "words": words}
            put(t, n, new)

    pins: dict[str, list[tuple[int, Text]]] = {}
    seen: set[tuple[str, int]] = set()
    for r in repins:
        t, partner = text(r["file"], "repins"), text(r["partner"], "repins' partner")
        if t is None or partner is None:
            continue
        n = r["line"]
        if (t.rel, n) in seen:
            refused.append(f"{t.rel}:{n}: repinned twice")
            continue
        seen.add((t.rel, n))
        now = line_of(t, n)
        if now is None:
            continue
        found = SHA256.findall(now)
        if len(found) != 1:
            refused.append(f"{t.rel}:{n}: a pin line holds exactly one sha256 (64 hex digits), this one {len(found)}")
            continue
        if found[0] != sha256(partner.old):
            refused.append(f"{t.rel}:{n}: stale pin: it is not the sha256 of {partner.rel} before this run")
            continue
        pins.setdefault(t.rel, []).append((n, partner))

    state: dict[str, str] = {}

    def settle(rel: str, path: tuple[str, ...]) -> bool:
        """Repin `rel`'s lines once its partners are final; False on a cycle. Fresh pins in a cycle
        would need a sha256 fixed point, so one of them is refused as stale first; the guard only
        keeps the walk finite."""
        if state.get(rel) == "done":
            return True
        if rel in path:
            refused.append(f"{rel}: repins in a cycle ({' -> '.join(path[path.index(rel):] + (rel,))})")
            return False
        t = run.files[rel]
        ok = True
        for n, partner in pins.get(rel, []):
            if not settle(partner.rel, path + (rel,)):
                ok = False
                continue
            after = sha256(partner.new())
            if after == sha256(partner.old):
                refused.append(f"{t.rel}:{n}: its partner {partner.rel} does not change in this run")
                continue
            if n not in t.changed:
                t.changed[n] = {"line": n, "oldSha256": sha256(t.lines[n - 1])}
            t.changed[n]["partner"] = partner.rel
            put(t, n, SHA256.sub(after, t.lines[n - 1].removesuffix(b"\n").decode("utf-8")))
        state[rel] = "done"
        return ok

    for rel in list(pins):
        settle(rel, ())

    for t in run.changed():
        for n in sorted(t.changed):
            now = t.lines[n - 1].decode("utf-8", errors="replace")
            for why in line_problems(now, rules, rewritten="words" in t.changed[n]):
                refused.append(f"{t.rel}:{n}: {why}")
        if PurePosixPath(t.rel).suffix.lower() == ".json":
            try:
                old = _load_json(t.old)
            except ValueError:
                refused.append(f"{t.rel}: not JSON before this run, so its structure cannot be compared")
                continue
            try:
                new = _load_json(t.new())
            except ValueError as e:
                refused.append(f"{t.rel}: does not parse after the rewrite ({type(e).__name__} at line "
                               f"{getattr(e, 'lineno', '?')}, column {getattr(e, 'colno', '?')})")
                continue
            if (d := json_difference(old, new)) is not None:
                refused.append(f"{t.rel}: its JSON changed other than in strings, at {d}")
    return run


def report(run: Run, dry_run: bool) -> list[str]:
    """What changed (or would), by file and line; no old text."""
    out = []
    for t in run.changed():
        out.append(f"{t.rel}  sha256 {sha256(t.old)} -> {sha256(t.new())}")
        for n in sorted(t.changed):
            c = t.changed[n]
            how = ", ".join(([f"{c['words']} path word{'s' if c['words'] != 1 else ''}"] if "words" in c else [])
                            + ([f"pin of {c['partner']}"] if "partner" in c else []))
            new = t.lines[n - 1].removesuffix(b"\n").decode("utf-8")
            out.append(f"  line {n}  old line sha256 {c['oldSha256']}  ({how})")
            out.append(f"    + {new}")
    lines = sum(len(t.changed) for t in run.changed())
    files = len(run.changed())
    out.append(f"{'dry run: ' if dry_run else ''}{lines} line(s) in {files} file(s) "
               + ("would change; no file of the tree written" if dry_run else "changed"))
    return out


def log_record(run: Run, spec_bytes: bytes, dry_run: bool) -> dict:
    files = []
    for t in run.changed():
        lines = []
        for n in sorted(t.changed):
            c = dict(t.changed[n])
            c["new"] = t.lines[n - 1].removesuffix(b"\n").decode("utf-8")
            lines.append(c)
        files.append({"file": t.rel, "oldSha256": sha256(t.old), "newSha256": sha256(t.new()), "lines": lines})
    return {"tool": TOOL, "rule": "stamp.recorded_path, root and working directory the run's folder (--root)",
            "dryRun": dry_run, "specSha256": sha256(spec_bytes), "files": files}


def _write_all(items: list[tuple[Path, bytes]]) -> None:
    """Each (path, bytes): every file to a temporary file next to it first, then each moved into place."""
    temps: list[tuple[str, Path]] = []
    try:
        for path, data in items:
            fd, tmp = tempfile.mkstemp(dir=path.parent, prefix=f".{path.name}.", suffix=".rerecord")
            temps.append((tmp, path))
            with os.fdopen(fd, "wb") as f:
                f.write(data)
            os.chmod(tmp, path.stat().st_mode & 0o7777 if path.exists() else 0o644)
    except BaseException:
        for tmp, _ in temps:
            Path(tmp).unlink(missing_ok=True)
        raise
    for tmp, path in temps:
        os.replace(tmp, path)


def self_test() -> int:
    import unittest

    import test_rerecord

    suite = unittest.defaultTestLoader.loadTestsFromModule(test_rerecord)
    return 0 if unittest.TextTestRunner(verbosity=1).run(suite).wasSuccessful() else 1


def main(argv: list[str] | None = None, rules: trace_checks.Rules = trace_checks.RULES) -> int:
    argv = sys.argv[1:] if argv is None else argv
    if argv == ["--check"]:
        return self_test()
    ap = argparse.ArgumentParser(prog="rerecord.py", description=__doc__,
                                 formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--spec", type=Path, required=True, help="the spec: the lines to rewrite and the pins to renew")
    ap.add_argument("--root", type=Path, required=True,
                    help="the folder the runs lived in, as an absolute path: the rule's root and working directory")
    ap.add_argument("--tree", type=Path, default=stamp.TREE_ROOT,
                    help="the checkout whose files the spec names (default: this file's tree)")
    ap.add_argument("--dry-run", action="store_true", help="print what would change; write no file of the tree")
    ap.add_argument("--log", type=Path, help="write a JSON log of the run (sha256s, line numbers, new text)")
    a = ap.parse_args(argv)
    if not a.root.is_absolute():
        ap.error("--root: an absolute path (the folder the runs lived in)")
    if not a.tree.is_dir():
        ap.error("--tree: not a directory")
    try:
        spec_bytes = a.spec.read_bytes()
        spec = json.loads(spec_bytes)
    except (OSError, ValueError) as e:
        print(f"rerecord: refused: the spec does not load ({type(e).__name__})", file=sys.stderr)
        return 1
    run = plan(spec, a.tree, a.root, rules)
    if a.log is not None and any(t.path == a.log.resolve() for t in run.files.values()):
        run.refusals.append("--log names a file of the spec")
    if run.refusals:
        for r in run.refusals:
            print(f"rerecord: refused: {r}", file=sys.stderr)
        print(f"rerecord: {len(run.refusals)} refusal(s); no file written", file=sys.stderr)
        return 1
    print("\n".join(report(run, a.dry_run)))
    writes = [] if a.dry_run else [(t.path, t.new()) for t in run.changed()]
    if a.log is not None:
        record = log_record(run, spec_bytes, a.dry_run)
        writes.append((a.log.resolve(), (json.dumps(record, indent=1, ensure_ascii=False) + "\n").encode("utf-8")))
    _write_all(writes)
    return 0


if __name__ == "__main__":
    sys.exit(main())
