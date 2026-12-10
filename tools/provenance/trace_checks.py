"""The trace check (LEAK-01): no file of the tree names the machine, or the tools, a change was made
with. tools/commit_patch.sh runs the same rules on a landing's commit message (a commit it makes
with commit-tree runs no hook).

- trace:  every file of the tree, as text (a gzip file by its content; a symlink by the path it
          names; a file with a NUL byte in its first 8 KiB is binary, and only rule 2 is looked for
          in its bytes), for
          (1) word: a word of the hashed list (WORDS). Every form a word takes in the text (FORMS:
              split at anything but a letter and at a change of case, also joined across hyphens,
              lower-cased, and each also without a final "s") is hashed with SALT and looked up, so
              the list names no word in plain text;
          (2) path: an absolute path into a home folder (MACHINE_PATH);
          (3) worker: a hashed word (WORKER) fine in its usual senses, a finding only in the sense of
              an automated worker: unless the word before it or after it gives one of its senses
              (WORKER_BEFORE, WORKER_AFTER), or the file is one where it names a library's type
              (WORKER_FILES);
          (4) session: a hashed word (SESSION) fine in its usual senses (a wiring or a test rig), a
              finding only in the sense of a tool's session: on a line that also has one of the
              session's words (SESSION_CUES).
          A kept line (KEPT_LINES: path -> {line hash: why}) is one line of one file where a word of
          the list stays, such as a supplier's product named by the supplier's own name. It is
          pinned by the unsalted sha256 of its text (line_hash): the line as the rules read it (the
          file's content decoded as UTF-8, a byte that is not UTF-8 as U+FFFD, and split by
          str.splitlines, so without its line ending, such as "\\n", "\\r\\n" or a lone "\\r"),
          encoded as UTF-8 again; for a UTF-8 file, the line's bytes without its "\\n" and without a
          "\\r" before it. So the table names no word in plain text. On a kept line only rule 1 is
          not looked for; rules 2 to 4 still are. Each pin keeps one line, the first with its text;
          an edit to the line, the word on another line of the file (a copy of the line too), or the
          same line in another file is a finding as before.
          A finding's key is `<path>:<rule>`; its message gives the lines, never the word. The files
          are git's tracked and untracked, not ignored, files when the tree is a checkout's top
          folder, else every file outside the build and local-only folders (SKIP_TOP, LOCAL_ONLY).
          A frozen record (FROZEN: the pre-registrations, rulings and records a test hashes keep
          their bytes; a frozen pre-registration takes a dated amendment by appending) is pinned by
          the sha256 of its whole content when it was pinned. A record's bytes up to the first line
          boundary (just after a newline, or the end of the file) where their sha256 is the pin are
          not read; the rest of the file, such as a dated amendment appended, is read like any
          other, its lines numbered in the whole file; a file with no such boundary is read whole
          and blocks as frozen prefix changed (`<path>:frozen`: a kept byte edited, the file cut
          short, or text joined to its last kept line).

    python3 tools/provenance/trace_checks.py --message FILE    a commit message (FILE - is stdin):
                                                                exit 1, naming each line a rule finds
"""
from __future__ import annotations

import argparse
import hashlib
import os
import re
import subprocess
import sys
from collections.abc import Collection, Mapping
from dataclasses import dataclass
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))

from docs_checks import LOCAL_ONLY  # noqa: E402
from findings import Finding, content_bytes, load_json  # noqa: E402
from git_env import REDIRECTS  # noqa: E402

ID = "LEAK-01"
CHECK = "trace"
SALT = "vigil-trace-1:"
WORDS = frozenset({
    "47fc397562b9312c1f1f27dc86d98685ca8c83c4fa9c448a03f5cc6e2ab46345",
    "a67c1f6616661df6e69a35580b70f653449f1643013d02beeaeb86a911f856aa",
    "931d4fd493c06f397a92deb7ae64acc4b5b5308a6d702a68deacd09da286809d",
    "3793472d01cbbc43bee77f7c269aaf905fb6b588aa5fc1cbb88775198c3a46f0",
    "a035b40480b0a2011d75fc089b3c1657e3ed74e69bf6b5375ef9c0fb6d72d971",
    "a10cb109e89dbed0aeca87182c8f74cfb2ad5267447ed3da72260931040c566a",
})
"""sha256(SALT + word) of each word no file or commit message may have, in any form (FORMS)."""
WORKER = "c16a676d859bc94f637bc966e46c0f18a442ad460b46fed7d8f115e0b7eca944"
WORKER_BEFORE = frozenset({"user", "fleet", "llm", "ai", "staff", "ssh", "ureq"})
"""The words before WORKER that give its senses: an HTTP client's (user), the product's and the
simulated staff's, an SSH key holder's, a library's type."""
WORKER_AFTER = frozenset({"smith", "builder"})
"""The words after it that do: the fleet software's name in Teton's pages, a library's builder."""
WORKER_FILES = {"code/crates/vigil-uplink/src/client.rs": "ureq's HTTP connection pool, its type and the field holding it"}
KEPT_LINES = {
    "docs/PLAN.md": {
        "1e33fe86ea19428711de2292fbd61334a381e7d8b5423f4ef0dae4b6ccaae9fa":
            "a supplier's product, Inovonics' EN6040-T, by the supplier's own name for it (line 723 when pinned)",
    },
}
"""path -> {line_hash of a line: why}: the lines where rule 1 (word) is not looked for (the module's
text); the why says in plain words why the word stays there, and names no word of the list."""
SESSION = "158e6a37d48092673ff120456fa127fe669b7d15e62feed47491ab7e64e0f0f0"
SESSION_CUES = frozenset({"reap", "reaps", "reaped", "reaping", "sigstop", "transcript", "transcripts", "prompt",
                          "prompts", "sandbox", "permission", "permissions", "background", "wrapper"})
"""Words of a tool's session; SESSION on a line with one of them is in that sense."""
MACHINE_PATH = re.compile(r"(?<![\w.~-])/(?:home|Users)/[A-Za-z0-9._-]+/")
MACHINE_PATH_BYTES = re.compile(MACHINE_PATH.pattern.encode())
FROZEN = "docs/audit/trace_frozen.json"
SKIP_TOP = (".git", "code/target", "code/target-", "web/node_modules", "web/dist", "web/.deploy", "web/screenshots")
"""Without git: folders not read (with LOCAL_ONLY), each a path prefix; and every __pycache__."""
COMPOUND = re.compile(r"[A-Za-z]+(?:-[A-Za-z]+)*")
CAMEL = re.compile(r"[A-Z]+(?![a-z])|[A-Z]?[a-z]+")
BINARY_PROBE = 8192
LINES_SHOWN = 8


@dataclass(frozen=True)
class Rules:
    """The hashed words and the two senses' words (the tests give their own)."""
    words: frozenset = WORDS
    worker: str = WORKER
    session: str = SESSION


RULES = Rules()


def word_hash(word: str) -> str:
    return hashlib.sha256((SALT + word).encode()).hexdigest()


def line_hash(line: str) -> str:
    """A kept line's pin (KEPT_LINES): the unsalted sha256 of one line of text_rules' str.splitlines
    (so with no line ending, nor a "\\r" before a "\\n"), encoded as UTF-8."""
    return hashlib.sha256(line.encode()).hexdigest()


_HASHES: dict[str, str] = {}


def cached_hash(word: str) -> str:
    h = _HASHES.get(word)
    if h is None:
        h = _HASHES[word] = word_hash(word)
    return h


def parts(compound: str) -> list[str]:
    """The words of a hyphenated compound, each split at a change of case, lower-cased, in order."""
    return [w.lower() for p in compound.split("-") for w in CAMEL.findall(p)]


def forms(compound: str) -> set[str]:
    """Every form the rules look up for one compound (FORMS in the module's text)."""
    out = {p.lower() for p in compound.split("-")} | set(parts(compound))
    if "-" in compound:
        out.add(compound.replace("-", "").lower())
    return out | {w[:-1] for w in out if len(w) > 3 and w.endswith("s")}


def is_word(form: str, h: str) -> bool:
    return cached_hash(form) == h or (len(form) > 3 and form.endswith("s") and cached_hash(form[:-1]) == h)


@dataclass(frozen=True)
class Compound:
    """What the rules need of one compound: whether a form of it is a hashed word, its words in
    order, and whether one of them is the worker's or the session's word."""
    word: bool
    parts: tuple
    sense: bool


_COMPOUNDS: dict[Rules, dict[str, Compound]] = {}


def compound(c: str, rules: Rules, cache: dict) -> Compound:
    got = cache.get(c)
    if got is None:
        ps = tuple(parts(c))
        got = cache[c] = Compound(word=any(cached_hash(f) in rules.words for f in forms(c)), parts=ps,
                                  sense=any(is_word(w, rules.worker) or is_word(w, rules.session) for w in ps))
    return got


def has_machine_path(text: str) -> bool:
    return ("/home/" in text or "/Users/" in text) and MACHINE_PATH.search(text) is not None


def line_rules(line: str, rules: Rules, worker_ok: bool, cache: dict) -> set[str]:
    """The rules one line of text fails (word, path, worker, session)."""
    out = {"path"} if has_machine_path(line) else set()
    found = [compound(c, rules, cache) for c in COMPOUND.findall(line)]
    if any(c.word for c in found):
        out.add("word")
    if not any(c.sense for c in found):
        return out
    seq = [w for c in found for w in c.parts]
    for i, w in enumerate(seq):
        if not worker_ok and is_word(w, rules.worker):
            before = seq[i - 1] if i else ""
            after = seq[i + 1] if i + 1 < len(seq) else ""
            if before not in WORKER_BEFORE and after not in WORKER_AFTER:
                out.add("worker")
        if is_word(w, rules.session) and SESSION_CUES & set(seq):
            out.add("session")
    return out


def text_rules(text: str, rules: Rules = RULES, worker_ok: bool = False,
               kept: Collection[str] = frozenset()) -> dict[str, list[int]]:
    """rule -> the lines (1-based) that fail it. Each line_hash in `kept` (the file's KEPT_LINES)
    keeps the first line rule 1 finds with that text: rule 1 is not looked for there, and a copy of
    it on a later line is a finding. Text with no machine path, and no compound a rule looks at, is
    not read line by line."""
    cache = _COMPOUNDS.setdefault(rules, {})
    if not (has_machine_path(text)
            or any(x.word or x.sense for x in (compound(c, rules, cache) for c in set(COMPOUND.findall(text))))):
        return {}
    out: dict[str, list[int]] = {}
    left = set(kept)
    for n, line in enumerate(text.splitlines(), 1):
        got = line_rules(line, rules, worker_ok, cache)
        if "word" in got and left and (h := line_hash(line)) in left:
            left.discard(h)
            got.discard("word")
        for r in got:
            out.setdefault(r, []).append(n)
    return out


def content_rules(data: bytes, rel_path: str, rules: Rules = RULES, start: int = 0,
                  kept: Mapping[str, Mapping[str, str]] = KEPT_LINES) -> dict[str, list[int]]:
    """rule -> lines for a file's content from byte `start` (the first byte of a line), each line
    numbered in the whole file, with `kept`'s lines for `rel_path`; binary (a NUL byte in the first
    8 KiB of the whole): rule 2 in those bytes, line 0."""
    tail = data[start:]
    if b"\0" in data[:BINARY_PROBE]:
        return {"path": [0]} if MACHINE_PATH_BYTES.search(tail) else {}
    before = data[:start].count(b"\n")
    got = text_rules(tail.decode("utf-8", errors="replace"), rules, worker_ok=rel_path in WORKER_FILES,
                     kept=kept.get(rel_path, frozenset()))
    return {r: [n + before for n in lines] for r, lines in got.items()}


def file_rules(path: Path, rel_path: str, rules: Rules = RULES,
               kept: Mapping[str, Mapping[str, str]] = KEPT_LINES) -> dict[str, list[int]]:
    """rule -> lines for one file (a symlink by its target, with no kept line; binary: rule 2 in its
    bytes, line 0)."""
    if path.is_symlink():
        return text_rules(os.readlink(path), rules)
    return content_rules(content_bytes(path), rel_path, rules, kept=kept)


def git(root: Path, *args: str) -> subprocess.CompletedProcess:
    env = {k: v for k, v in os.environ.items() if k not in REDIRECTS}
    return subprocess.run(["git", "-c", "core.fsmonitor=false", "-C", str(root), *args],
                          capture_output=True, text=True, env=env)


def skipped(rel_path: str) -> bool:
    return ("__pycache__" in rel_path.split("/")
            or any(rel_path == p or rel_path.startswith(p if p.endswith("-") else p + "/") for p in SKIP_TOP)
            or any(rel_path == p or rel_path.startswith(p + "/") for p in LOCAL_ONLY))


def tree_files(root: Path) -> list[str]:
    """The tree's files, tree-relative: git's tracked and untracked, not ignored, files when `root` is
    a checkout's top folder, else every file outside the skipped folders."""
    top = git(root, "rev-parse", "--show-toplevel")
    if top.returncode == 0 and Path(top.stdout.strip()).resolve() == root.resolve():
        ls = git(root, "ls-files", "-z", "--cached", "--others", "--exclude-standard")
        if ls.returncode != 0:
            raise RuntimeError(f"git ls-files failed in {root}: {ls.stderr.strip()}")
        names = sorted({n for n in ls.stdout.split("\0") if n})
        return [n for n in names if (root / n).is_symlink() or (root / n).is_file()]
    out = []
    for d, dirs, files in os.walk(root):
        here = Path(d).relative_to(root).as_posix()
        here = "" if here == "." else here + "/"
        dirs[:] = sorted(x for x in dirs if not skipped(here + x))
        out += [here + f for f in sorted(files) if not skipped(here + f)]
    return out


def frozen(root: Path) -> dict[str, str]:
    """FROZEN's records: path -> the sha256 of the content it keeps (its whole content when pinned)."""
    p = root / FROZEN
    return {k: v["sha256"] for k, v in load_json(p).get("files", {}).items()} if p.is_file() else {}


def frozen_end(data: bytes, sha256: str) -> int | None:
    """Where a frozen record's kept bytes end in `data`: the first line boundary (just after a
    newline, or the end of the file) where the bytes before it have the pinned sha256, so a pin
    always ends at a line boundary. None when there is none: the frozen prefix changed (a kept
    byte edited, the file cut short, or text joined to its last kept line)."""
    h, at = hashlib.sha256(), 0
    while True:
        nl = data.find(b"\n", at)
        end = len(data) if nl < 0 else nl + 1
        h.update(data[at:end])
        if h.hexdigest() == sha256:
            return end
        if end == len(data):
            return None
        at = end


def shown(lines: list[int]) -> str:
    if lines == [0]:
        return "in its bytes"
    head = ", ".join(map(str, lines[:LINES_SHOWN]))
    return f"line{'s' if len(lines) > 1 else ''} {head}" + (f" and {len(lines) - LINES_SHOWN} more" if len(lines) > LINES_SHOWN else "")


WHAT = {
    "word": "a word of the hashed list",
    "path": "an absolute path into a home folder",
    "worker": "the hashed word for a worker, in that sense",
    "session": "the hashed word for a tool's session, in that sense",
}


def check_trace(root: Path, rules: Rules = RULES,
                kept: Mapping[str, Mapping[str, str]] = KEPT_LINES) -> list[Finding]:
    keep = frozen(root)
    found = []
    for name in tree_files(root):
        path = root / name
        if name in keep and not path.is_symlink():
            data = content_bytes(path)
            start = frozen_end(data, keep[name])
            if start is None:
                found.append(Finding(ID, CHECK, f"{name}:frozen",
                                     f"frozen prefix changed: no line boundary has the bytes before it with the sha256 {FROZEN} "
                                     "pins (a kept byte edited, the file cut short, or text joined to its last kept line); "
                                     "the whole file is read"))
                start = 0
            elif start == len(data):
                continue
            got = content_rules(data, name, rules, start, kept)
        else:
            got = file_rules(path, name, rules, kept)
        for rule, lines in sorted(got.items()):
            found.append(Finding(ID, CHECK, f"{name}:{rule}", f"{WHAT[rule]}, {shown(lines)}"))
    return found


def message_problems(text: str, rules: Rules = RULES) -> list[str]:
    """Each line of a commit message a rule finds, as `line N: what`."""
    return [f"line {n}: {WHAT[r]}" for r, lines in sorted(text_rules(text, rules).items()) for n in lines]


CHECKS = {CHECK: check_trace}


def main(argv: list[str] | None = None) -> int:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--message", required=True, help="a commit message file, or - for stdin")
    a = ap.parse_args(argv)
    text = sys.stdin.read() if a.message == "-" else Path(a.message).read_text(errors="replace")
    problems = message_problems(text)
    for p in problems:
        print(f"commit message {p} ({ID}, tools/provenance/trace_checks.py)", file=sys.stderr)
    return 1 if problems else 0


if __name__ == "__main__":
    sys.exit(main())
