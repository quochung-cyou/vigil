#!/usr/bin/env python3
"""Self-cleaning scratch: a lease on every build folder, and a gc that deletes a leased folder
only when its lease is over and nothing uses it (#258). Python 3 stdlib only.

  python3 -I tools/scratch.py lease new --owner NAME --purpose TEXT [--ttl HOURS] [--id ID]
        [--exist-ok] [--permanent]        makes <root>/<owner>/<id>/ and its lease; prints the path
  python3 -I tools/scratch.py lease renew ID [--ttl HOURS]
  python3 -I tools/scratch.py lease release ID [--retire-slot]
  python3 -I tools/scratch.py lease show ID [--field NAME]          prints the path (or one field)
  python3 -I tools/scratch.py lease mark ID (--broken TEXT | --fixed)  a verify slot's broken mark
  python3 -I tools/scratch.py with --owner NAME --purpose TEXT [--ttl HOURS] [--keep DIR] -- CMD...
        runs CMD with SCRATCH=<a new lease's path> (and KEEP=DIR), then releases the lease and
        deletes it (under gc's lock), on any exit of CMD and on SIGTERM, SIGINT or SIGHUP (forwarded
        to CMD first); its exit status is CMD's, whatever the cleanup does
  python3 -I tools/scratch.py gc [--free-below GB] [--max-seconds S] [--dry-run]
  python3 -I tools/scratch.py status [--no-size]
  python3 -I tools/scratch.py adopt (--list FILE | --discover) --owner legacy --purpose TEXT --released
        [--min-age-hours 6] [--dry-run]   registers existing rule K units as released leases
  python3 -I tools/scratch.py in-use [--skip-tree PID] PATH...   exit 1 (and who) if a process uses a path
  python3 -I tools/scratch.py exchange A B     two folders side by side under the root swap places at once
  python3 -I tools/scratch.py --check                               self-test, in a temporary dir; hermetic
        (#270): the caller's VIGIL_ROOT, VIGIL_SCRATCH_ROOT and git's redirects are dropped first

ROOT, the repository: $VIGIL_ROOT, else --repo DIR, else the checkout this file is in, cut at its
first /code/target- (so a copy inside a HEAD export or a verify slot under code/target-*/ finds the
repository it sits in); refused unless `git -C ROOT rev-parse --show-toplevel` is ROOT. The
scratch root: --root DIR, else $VIGIL_SCRATCH_ROOT, else ROOT/code/target-scratch. Every command
says both on stderr ("scratch: ROOT ... (from ...)"). ID is <owner>/<id> or the lease's path. A
lease lasts --ttl hours (default 24, at most 168) from its creation or last renew. Owner "verify"
is tools/verify_slot.sh's: --permanent (no end), id slot-N, released only with --retire-slot.
--exist-ok gives back an existing active lease; an expired one is renewed (and said); a released
or deleting one is refused. For a slot, a folder without its record, or a record whose folder is
gone, is made whole again (and said).

gc deletes a folder only when every one of these holds, and says why for every one it keeps:
  (a) it has a lease record made by this tool (<root>/.leases/<owner>/<id>.json);
  (b) the lease is released, or expired;
  (c) nothing uses it: no /proc/*/cwd, root, exe, fd or maps of any process this user can read
      resolves inside it, nor its CARGO_TARGET_DIR (/proc/*/environ, from its cwd), no lock in
      /proc/locks is on a file inside it, on its lease's hold file, or on a folder around it or a
      file directly in one, up to its <repo>/code/target-<name> folder (an adopted one) or the
      scratch root (a lease), a non-blocking flock on each lock file in it (lock, *.lock, *.lck,
      .cargo-lock: a verify slot's lock and run.lock) and on the hold file succeeds, no *.pid file
      in it (a gated run's NAME.pid) names a live process, no mount point is inside it, every
      folder in it is writable, and, when docker answers without sudo, no running container's
      mount source is inside it or around it;
  (d) it is the folder the record was made for (same device and inode), its path is real (no
      symlink in any part: none is ever followed, inside or out), and it is inside the area: for
      a lease, exactly <root>/<owner>/<id>; for an adopted folder, inside <repo>/code/target-*/
      and not in or around the root, still the rule K unit it was adopted as. It is never the
      root, nor a registered worktree's own top folder (but one adopted as that worktree), nor
      holds a locked worktree (but one gc itself locked while the folder is in the trash), nor a
      registered path git cannot see there (its path through a symlink, so the folder git finds
      is another; its .git missing, or not a regular file naming the registration whose gitdir
      names that path back: a plain folder made where a worktree was), nor one whose
      HEAD, or a commit its HEAD's log or ORIG_HEAD names,
      is on no ref (a ref: a branch, tag or remote-tracking ref; not refs/stash), nor one whose
      changes git status may not show (its top folder for git, `rev-parse --show-toplevel`, is
      another; an assume-unchanged or skip-worktree entry, `git ls-files -v`), nor one with changes
      (`git status --porcelain`, ignored files aside; git always runs with core.fsmonitor=false,
      core.untrackedCache=false and no hooks) unless they exist elsewhere, byte for byte: no unmerged path, no index version
      the working tree changed again, and its diff from HEAD (`git diff --binary HEAD`, and with
      untracked files `git diff --no-index /dev/null F` for each, both with --no-renames) has the
      patch-id (`git patch-id --stable`) of a commit C on a ref whose first parent is that HEAD
      (the landing rule) and the worktree is C's tree exactly, ignored files aside (`git diff
      --name-status C` shows only the untracked files, each as D; each one's blob, `git
      hash-object --no-filters`, and mode, a symlink's 120000 and the executable bit too, are
      C's), or of a frozen patch (mode 444, *.patch under <repo>/code/target-*/out/, not inside the
      root nor a folder a lease record names or adopt lists) with the same diff file by file (a
      patch-id alone ignores whitespace and line numbers); changes over 256 MiB in all (old blobs
      and files as they are) are not diffed: the folder stays. Nor does it hold a git checkout that is
      not a registered worktree of ROOT, unless deleting it loses nothing: its .git its own folder,
      git status seeing all of it (as above), no change and no untracked file, no worktree of its
      own, and every commit its HEAD, refs, HEAD's log and ORIG_HEAD name one ROOT has (`git
      cat-file -e <sha>^{commit}`) on a ref; or unless it is cache:
      strictly inside a folder whose CACHEDIR.TAG (a regular file) starts with the signature
      "Signature: 8a477f597d28d172789f06886806bc55", its .git its own folder, no registered
      worktree's top on the way up to that folder nor at it (gc.log names the tag). A registered
      worktree is never cache, and the rest of (c), (d) and (e) holds for the whole folder;
  (e) an adopted folder is quiet: nothing in it (mtime or ctime of every entry) changed in the
      last 6 hours (or the --min-age-hours it was adopted with, when more). For whatever (c)
      cannot see (processes of other users, or of this user but not dumpable, both counted; a
      root process using a lease's folder and no docker mount, an accepted limit), the quiet time
      (adopted folders) and the lease (every other) are the guards.
That judgement only picks the folders. Under the registry lock gc reads the record again (a lease
renewed meanwhile stays; its path, device and inode as they were), looks at /proc and docker
afresh, checks the folder's device and inode, renames it into <root>/.trash/ with renameat2
RENAME_NOREPLACE (never over anything; where there is none, nothing moves: no check-then-rename)
and checks the device and inode there, then judges it again in full there ((c), (d) and (e), with
a fresh look at /proc, docker, the worktrees and the commits and frozen patches; docker and the
worktree list name the path it had), deletes it entry by entry, and logs one line (time, action,
path, size in bytes, owner, purpose, reason, and where the changes of its worktrees are) to
<root>/gc.log. When the second judgement fails, the folder is put back (the record as it was),
never unless the record's trash path is a real folder directly in <root>/.trash and its path in
its area; when it cannot be put back, it stays in the trash as "held-in-trash", said loudly, in
gc.log and in status, and the next gc judges it in full again. A folder whose deletion began is
never put back half deleted: a later gc finishes it (judged again on (c) and its identity, not on
what its deletion changed). No record's trouble stops gc: a record or folder gone meanwhile is
done (logged), an error is said, and gc goes on. Before the move, gc locks (`git worktree lock`,
TRASH_LOCK) each registered worktree inside the folder: while the record is in the trash (being
deleted, or held there) no prune drops its registration. Once a record ends (deleted, or put back)
gc unlocks them and prunes at once, and once more at its end: `git -C <repo> worktree prune`, the
registrations under records in the trash locked again first, and a prunable one that holds what
nothing else keeps (a commit on no ref its HEAD, HEAD's log or ORIG_HEAD names; a per-worktree
ref; a merge, cherry-pick, revert, rebase or bisect in progress) locked around the prune
(AROUND_LOCK, naming gc's pid and start time; gc never prunes it, a person does), so no deleted
worktree stays registered past its record's end. Every prune holds the repository's
prune lock (scratch-prune.lock in git's common dir, one for every scratch root), and there is none
while a path is registered twice. --free-below GB deletes, oldest lease first, only
while the root's filesystem has less than GB free (GB = 10^9 bytes). --max-seconds S stops at the
first record boundary after S seconds, or inside a deletion between two of its top entries (it
stays "deleting"; the next gc resumes it); SIGTERM, SIGINT or SIGHUP stop it at the next record
boundary. gc's own lock makes a second gc at the same time skip. status shows each lease gc keeps
for a logged reason (a worktree, a checkout) with its age and that reason. <root>/bin is
tools/verify_slot.sh's launcher copy, no lease (gc lists nothing of it).

Rule K: the tool deletes only what can be rebuilt or is in git. An adopted folder is one of three
units (UNITS), and nothing else is ever deleted whole: (1a) a cache folder, whose CACHEDIR.TAG has
the signature and whose top holds only what cargo makes (CARGO_LAYOUT; a folder per target triple
the repository builds, CARGO_TRIPLES, holding only its profiles, TRIPLE_LAYOUT; in tmp/ only the
names the repository's tests make there, TMP_NAMES, which the self-test checks against every
CARGO_TARGET_TMPDIR in the code: a tagged folder with logs, patches, a handover or another test's
output beside cargo's is a plain folder, looked into); all of it goes, its checkouts too, as above;
(1b) a registered worktree, by the landing rule; (1c) a git checkout that is not one, as above.
(2) In a worktree or checkout, an ignored file goes only inside a cache folder or as a build output
(BUILD_OUTPUTS, each with the command that makes it again); any other keeps it and is named. (3) A
plain folder, or one holding plain files beside units, stays: adopt refuses it ("holds files that
are neither cache nor in git: <first>, N files, size") and judges its units one by one. (5) Never a
unit: the NEVER folders (D30's read paths, the landing's tree) and what is in or around them,
nor a folder holding a frozen file (a regular file with no write bit, outside a .git folder). (6)
Nor one holding a path a git-tracked file under docs/ cites at HEAD (any code/target-... string:
the docs' evidence, such as a provenance binary). A lease's folder is the tool's own scratch,
deleted whole: (1), (3) and (6) do not apply to it, (2) and (5) do.

adopt refuses a path outside <repo>/code/target-*, in or around the root, through a symlink, a
registered worktree's own top folder (unless it is the unit), one holding a worktree or checkout
gc would refuse, one with a live user (c), one inside or around another listed or leased path, one
whose device or inode changed during its walk, and one with anything written (mtime or ctime) in
the last --min-age-hours. --list FILE judges the reviewed folders in FILE: each a unit, or a plain
folder refused whole with its units judged one by one. --discover (rule K (4)) walks every folder
under <repo>/code/target-*/, never through a symlink nor into another filesystem, outer units
first (a unit inside one that goes is "within" it; inside one that stays, judged on its own), and
leaves out the root, the folders records name, the NEVER folders and a .git that is not ROOT's; a
cron round will run `adopt --discover` then `gc`, so no one keeps a list. Its record keeps the unit and
where the changes of each worktree it holds are (a commit, or a frozen patch's path and sha256);
gc proves both again at the deletion. --dry-run prints what it would adopt, the total size, every
proof, every refusal and skip (with the size that stays), and each plain folder kept. Each folder a
run (not --dry-run) refuses or skips for a reason of its own goes to
<root>/.leases/adopt-refused.json with its reason (and out of it once adopted; --discover writes
it anew): status lists it ("NOT ADOPTED") while it is there and has no record.
"""

from __future__ import annotations

import argparse
import contextlib
import ctypes
import errno
import fcntl
import hashlib
import io
import json
import os
import re
import secrets
import shutil
import signal
import stat
import subprocess
import sys
import tempfile
import time
from dataclasses import dataclass, field
from pathlib import Path
from typing import Callable

HERE = Path(__file__).resolve().parent
TOOL = "vigil-scratch/1"
OWNER_RE = re.compile(r"^[a-z0-9][a-z0-9_-]{0,39}$")
ID_RE = re.compile(r"^[A-Za-z0-9][A-Za-z0-9._-]{0,99}$")
PERMANENT_OWNER = "verify"  # tools/verify_slot.sh's slots, the only permanent leases
SLOT_ID_RE = re.compile(r"^slot-[1-9][0-9]{0,2}$")
TTL_DEFAULT, TTL_MAX = 24.0, 168.0
ADOPT_QUIET_HOURS = 6.0   # (e): the least quiet time of an adopted folder, at adopt and at gc
WITH_GC_WAIT = 120.0      # seconds `with` waits for a running gc before leaving its lease to a later one
LOOK_MAX_AGE = 60.0       # seconds gc uses one look at /proc for its first judgements
PRUNE_WAIT = 30.0         # seconds a prune waits for the repository's prune lock before it is skipped (said)
PRUNE_LOCK = "scratch-prune.lock"   # that lock, a file in git's common dir: one for every scratch root
RESERVED = {"bin": "tools/verify_slot.sh's launcher copy (<root>/bin/, refreshed from HEAD by each run)"}
"""Folders at the root's top that are no owner's: never a lease, never listed as one without a record."""
STATES = ("active", "released", "deleting", "held-in-trash")
IN_TRASH = ("deleting", "held-in-trash")
LOCK_NAMES = re.compile(r"^(lock|\.lock|\.cargo-lock|.*\.lock|.*\.lck)$")
GB = 10**9
REDIRECTS = ("GIT_DIR", "GIT_WORK_TREE", "GIT_INDEX_FILE", "GIT_COMMON_DIR", "GIT_OBJECT_DIRECTORY")
"""tools/provenance/git_env.py's REDIRECTS (the self-test holds them equal): no git this tool runs
goes to another repository, work tree or index than the one its -C names."""

# The self-test's seams: module state that only Python code importing this file can change (no
# flag, variable or file reaches it), as here in every real run. Where /proc is, the docker
# command, pids a look leaves out (a process this user cannot read), whether rename uses
# renameat2, and the hooks each step of a deletion or adopt calls.
PROC = "/proc"
DOCKER = ["docker"]
LOOK_SKIP: set[int] = set()
RENAMEAT2 = True
HOOKS: dict[str, Callable] = {}
CLOCK: Callable[[], float] = time.time        # the wall clock every age and record time is read from
MONO: Callable[[], float] = time.monotonic    # the clock of --max-seconds and of a look's age


def clock() -> float:
    return CLOCK()


def mono() -> float:
    return MONO()


def hook(name: str, *args) -> None:
    f = HOOKS.get(name)
    if f is not None:
        f(*args)


class Refused(Exception):
    """A command that cannot be done as asked (exit 2)."""


def derive_root(checkout: str) -> str:
    """The repository a checkout sits in: the checkout cut at its first /code/target- (a HEAD export
    or a verify slot under code/target-*/), else the checkout itself."""
    return checkout.split("/code/target-", 1)[0]


def choose_root(flag: str | None) -> tuple[str, str]:
    """(ROOT, where it came from): $VIGIL_ROOT, else --repo, else derive_root of this file's checkout.
    Refused unless it is a git checkout's own top folder."""
    if os.environ.get("VIGIL_ROOT"):
        root, source = os.environ["VIGIL_ROOT"], "VIGIL_ROOT"
    elif flag:
        root, source = flag, "--repo"
    else:
        root, source = derive_root(str(HERE.parent)), f"this file's path, {HERE / Path(__file__).name}"
    root = os.path.realpath(root)
    r = subprocess.run(["git", "-C", root, "rev-parse", "--show-toplevel"], env=git_env(), capture_output=True, text=True)
    top = os.path.realpath(r.stdout.strip()) if r.returncode == 0 and r.stdout.strip() else None
    if top != root:
        raise Refused(f"ROOT {root} (from {source}) is not a git checkout's top folder "
                      f"(git rev-parse --show-toplevel: {top or r.stderr.strip() or 'nothing'})")
    return root, source


def git_env() -> dict[str, str]:
    return {k: v for k, v in os.environ.items() if k not in REDIRECTS}


def inside(path: str, top: str) -> bool:
    return path == top or path.startswith(top.rstrip("/") + "/")


def fmt_gb(n: int) -> str:
    return f"{n / GB:.1f} GB"


def fmt_age(seconds: float) -> str:
    seconds = max(0.0, seconds)
    if seconds < 60:
        return f"{seconds:.0f} s"
    return f"{seconds / 60:.0f} min" if seconds < 3600 else f"{seconds / 3600:.1f} h"


def utc(t: float) -> str:
    return time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime(t))


class NoAtomicRename(OSError):
    """renameat2 is not there, or this filesystem does not take its flag: nothing was moved."""


def renameat2(src: str, dst: str, flag: int) -> None:
    """renameat2(2) with RENAME_NOREPLACE (1: never over anything at `dst`) or RENAME_EXCHANGE (2: the
    two swap places at once). There is no check-then-rename stand-in: where the kernel, libc or
    filesystem has no such rename, NoAtomicRename and nothing moved. An OSError (EEXIST, ENOTEMPTY,
    ENOENT...) when it fails."""
    fn = None
    if RENAMEAT2:
        with contextlib.suppress(OSError, AttributeError):
            fn = ctypes.CDLL(None, use_errno=True).renameat2
    if fn is None:
        raise NoAtomicRename(errno.ENOSYS, "no renameat2 here: nothing moved (an atomic rename is needed)", src, None, dst)
    if fn(-100, os.fsencode(src), -100, os.fsencode(dst), flag) == 0:   # AT_FDCWD
        return
    e = ctypes.get_errno()
    if e in (errno.EINVAL, errno.ENOSYS):
        raise NoAtomicRename(e, f"this filesystem has no atomic rename ({'RENAME_NOREPLACE' if flag == 1 else 'RENAME_EXCHANGE'}): "
                                "nothing moved", src, None, dst)
    raise OSError(e, os.strerror(e), src, None, dst)


def rename_noreplace(src: str, dst: str) -> None:
    renameat2(src, dst, 1)


def cmd_exchange(ctx: "Ctx", a: str, b: str) -> int:
    """Two folders under the scratch root, side by side, swap places at once (RENAME_EXCHANGE):
    tools/verify_slot.sh builds bin/ and a slot's head/ anew next to themselves and swaps them in, so
    neither is ever missing nor removed first."""
    for p in (a, b):
        if not os.path.isabs(p) or os.path.normpath(p) != p:
            raise Refused(f"exchange: {p} is not an absolute, normal path")
        why = path_problem(p)
        if why:
            raise Refused(f"exchange: {p}: {why}")
        if p == ctx.root or not inside(p, ctx.root) or inside(p, ctx.registry) or inside(p, ctx.trash):
            raise Refused(f"exchange: {p} is not a folder under the scratch root {ctx.root} (nor its .leases or .trash)")
    if a == b or os.path.dirname(a) != os.path.dirname(b):
        raise Refused(f"exchange: {a} and {b} are not two folders side by side")
    try:
        renameat2(a, b, 2)
    except OSError as e:
        raise Refused(f"exchange: {e}") from None
    print(f"exchanged {a} and {b}")
    return 0


# ---- the registry ------------------------------------------------------------------------------

@dataclass
class Ctx:
    root: str   # real path; may not exist yet
    repo: str   # real path of a git checkout

    @property
    def registry(self) -> str:
        return os.path.join(self.root, ".leases")

    @property
    def trash(self) -> str:
        return os.path.join(self.root, ".trash")

    @property
    def gc_log(self) -> str:
        return os.path.join(self.root, "gc.log")

    @property
    def adopt_refused(self) -> str:
        return os.path.join(self.registry, "adopt-refused.json")

    def record_file(self, owner: str, lid: str) -> str:
        return os.path.join(self.registry, owner, lid + ".json")

    def hold_file(self, owner: str, lid: str) -> str:
        return os.path.join(self.registry, owner, lid + ".hold")

    def native_path(self, owner: str, lid: str) -> str:
        return os.path.join(self.root, owner, lid)


def make_ctx(root: str | None, repo: str | None) -> Ctx:
    """ROOT (choose_root) and the scratch root: --root, else $VIGIL_SCRATCH_ROOT, else
    ROOT/code/target-scratch. Both are said on stderr, so every run's log names them."""
    repo_p, source = choose_root(repo)
    root_p = os.path.realpath(root or os.environ.get("VIGIL_SCRATCH_ROOT") or os.path.join(repo_p, "code", "target-scratch"))
    if inside(repo_p, root_p):
        raise Refused(f"the scratch root {root_p} is the repository or around it")
    print(f"scratch: ROOT {repo_p} (from {source}); scratch root {root_p}", file=sys.stderr)
    return Ctx(root=root_p, repo=repo_p)


@contextlib.contextmanager
def registry_lock(ctx: Ctx):
    os.makedirs(ctx.registry, exist_ok=True)
    with open(os.path.join(ctx.registry, ".lock"), "a") as f:
        fcntl.flock(f, fcntl.LOCK_EX)
        try:
            yield
        finally:
            fcntl.flock(f, fcntl.LOCK_UN)


def gc_lock(ctx: Ctx, wait: float):
    """gc's own lock (.leases/.gc.lock), tried for up to `wait` seconds: yields whether it is held."""
    os.makedirs(ctx.registry, exist_ok=True)
    return try_flock(os.path.join(ctx.registry, ".gc.lock"), wait)


@contextlib.contextmanager
def try_flock(path: str, wait: float):
    """An exclusive flock on the file at `path` (made when missing; never through a symlink, and
    no child process inherits it), tried for up to `wait` seconds: yields whether it is held.
    Refused when the file cannot be opened."""
    try:
        fd = os.open(path, os.O_RDONLY | os.O_CREAT | os.O_NOFOLLOW | os.O_CLOEXEC, 0o666)
    except OSError as e:
        raise Refused(f"cannot open {path}: {e.strerror}") from None
    try:
        end = time.monotonic() + wait
        while True:
            try:
                fcntl.flock(fd, fcntl.LOCK_EX | fcntl.LOCK_NB)
                break
            except BlockingIOError:
                if time.monotonic() >= end:
                    yield False
                    return
                time.sleep(0.2)
        try:
            yield True
        finally:
            fcntl.flock(fd, fcntl.LOCK_UN)
    finally:
        os.close(fd)


def clean(rec: dict) -> dict:
    return {k: v for k, v in rec.items() if not k.startswith("_")}


def write_record(ctx: Ctx, rec: dict) -> None:
    path = ctx.record_file(rec["owner"], rec["id"])
    os.makedirs(os.path.dirname(path), exist_ok=True)
    tmp = f"{path}.tmp{os.getpid()}"
    with open(tmp, "w") as f:
        json.dump(clean(rec), f, indent=1, sort_keys=True)
        f.write("\n")
    os.replace(tmp, path)


def drop_record(ctx: Ctx, rec: dict) -> None:
    for p in (ctx.record_file(rec["owner"], rec["id"]), ctx.hold_file(rec["owner"], rec["id"])):
        with contextlib.suppress(FileNotFoundError):
            os.unlink(p)


def read_record(path: str) -> dict:
    rec = json.loads(Path(path).read_text())
    if not isinstance(rec, dict):
        raise ValueError("not an object")
    return rec


def load_records(ctx: Ctx) -> list[dict]:
    """Every record file under the registry, read as it is (a malformed one is kept as a stub that
    gc refuses: it never deletes on a record it cannot read)."""
    out = []
    if not os.path.isdir(ctx.registry):
        return out
    for owner in sorted(os.listdir(ctx.registry)):
        d = os.path.join(ctx.registry, owner)
        if not os.path.isdir(d) or os.path.islink(d):
            continue
        for name in sorted(os.listdir(d)):
            if not name.endswith(".json"):
                continue
            f = os.path.join(d, name)
            try:
                rec = read_record(f)
            except FileNotFoundError:
                continue
            except (OSError, ValueError) as e:
                rec = {"owner": owner, "id": name[:-5], "bad": f"unreadable record {f}: {e}"}
            rec["_file"] = f
            out.append(rec)
    return out


def record_problem(ctx: Ctx, rec: dict) -> str | None:
    """Why `rec` is not a record this tool made, or None."""
    if "bad" in rec:
        return rec["bad"]
    if rec.get("tool") != TOOL:
        return f"not a record of {TOOL}"
    owner, lid = rec.get("owner"), rec.get("id")
    if not (isinstance(owner, str) and OWNER_RE.match(owner) and isinstance(lid, str) and ID_RE.match(lid)):
        return "malformed owner or id"
    if rec.get("_file") and rec["_file"] != ctx.record_file(owner, lid):
        return "record file name does not match its owner and id"
    if rec.get("kind") not in ("lease", "adopted") or rec.get("state") not in STATES:
        return "malformed kind or state"
    if not (isinstance(rec.get("path"), str) and os.path.isabs(rec["path"])):
        return "malformed path"
    if not (isinstance(rec.get("dev"), int) and isinstance(rec.get("ino"), int)):
        return "no device and inode"
    if rec["state"] in IN_TRASH and not (isinstance(rec.get("trash"), str) and os.path.isabs(rec["trash"])):
        return "in the trash without a trash path"
    return None


def find_record(ctx: Ctx, ident: str) -> dict:
    recs = [r for r in load_records(ctx) if "bad" not in r]
    if "/" in ident and not ident.startswith((".", "/")) and ident.count("/") == 1:
        owner, lid = ident.split("/")
        for r in recs:
            if r.get("owner") == owner and r.get("id") == lid:
                return r
    p = os.path.realpath(ident)
    for r in recs:
        if r.get("path") == p:
            return r
    raise Refused(f"no lease {ident} under {ctx.root}")


def lease_state(rec: dict, now: float) -> tuple[str, str]:
    """(state word, its reason when the lease is over): active, permanent, expired, released,
    deleting, held-in-trash."""
    if rec["state"] in IN_TRASH:
        return rec["state"], rec.get("deleting_reason") or rec["state"]
    if rec["state"] == "released":
        return "released", "released"
    if rec.get("expires") is None:
        return "permanent", ""
    if rec["expires"] <= now:
        return "expired", "expired"
    return "active", ""


def since_of(rec: dict) -> float:
    """When the lease ended, for gc's order (oldest first); in the trash, when it moved there."""
    if rec.get("state") in IN_TRASH:
        return float(rec.get("moved") or 0.0)
    if rec.get("state") == "released":
        return float(rec.get("released") or 0.0)
    return float(rec.get("expires") or float("inf")) if rec.get("expires") is not None else float("inf")


def quiet_hours(rec: dict) -> float | None:
    """(e): the quiet time gc holds an adopted folder to, in hours (None for a lease)."""
    if rec.get("kind") != "adopted":
        return None
    q = rec.get("quiet_hours")
    return max(ADOPT_QUIET_HOURS, float(q) if isinstance(q, (int, float)) else 0.0)


# ---- who uses a folder --------------------------------------------------------------------------

@dataclass
class Procs:
    """One look at /proc: every path a readable process uses, the locks the kernel holds, the
    mounts, the processes it could not read (this user's that are not dumpable; other users'), and
    docker's running containers' mount sources (None: docker answered, its mounts unreadable)."""
    uses: list[tuple[int, str, str, str]] = field(default_factory=list)   # pid, comm, how, path
    locks: dict[tuple[int, int, int], list[int]] = field(default_factory=dict)
    mounts: list[str] = field(default_factory=list)
    unreadable_own: int = 0
    unreadable_other: int = 0
    docker: list[str] | None = field(default_factory=list)
    docker_note: str = ""
    at: float = 0.0
    around: dict[str, str | None] = field(default_factory=dict)   # around_problem's answer per folder, for this look

    def users(self, top: str) -> list[tuple[int, str, str, str]]:
        return [u for u in self.uses if inside(u[3], top)]

    def mounts_in(self, top: str) -> list[str]:
        return [m for m in self.mounts if inside(m, top)]

    def note(self) -> str:
        """The summary's tail: what this look could not see."""
        return (f"; not readable: {self.unreadable_own} process(es) of this user (not dumpable), "
                f"{self.unreadable_other} of other users; {self.docker_note}")


def _unescape(s: str) -> str:
    return re.sub(r"\\([0-7]{3})", lambda m: chr(int(m.group(1), 8)), s)


def docker_mounts() -> tuple[list[str] | None, str]:
    """Running containers' mount sources, when docker answers without sudo: ([], why) when it does
    not or none runs, None when it answers but their mounts cannot be read. Read-only: ps, inspect."""
    try:
        r = subprocess.run(DOCKER + ["ps", "-q", "--no-trunc"], capture_output=True, text=True, timeout=30,
                           stdin=subprocess.DEVNULL)
    except FileNotFoundError:
        return [], "docker: not installed"
    except (OSError, subprocess.TimeoutExpired) as e:
        return [], f"docker: not answering ({e})"
    if r.returncode != 0:
        return [], f"docker: not answering without sudo ({(r.stderr.strip().splitlines() or ['exit ' + str(r.returncode)])[0][:120]})"
    ids = r.stdout.split()
    if not ids:
        return [], "docker: no running container"
    try:
        r = subprocess.run(DOCKER + ["inspect", "--format", "{{json .Mounts}}", *ids], capture_output=True, text=True,
                           timeout=60, stdin=subprocess.DEVNULL)
    except (OSError, subprocess.TimeoutExpired) as e:
        return None, f"docker: {len(ids)} running container(s) whose mounts could not be read ({e}): every folder refused"
    if r.returncode != 0:
        return None, (f"docker: {len(ids)} running container(s) whose mounts could not be read "
                      f"({r.stderr.strip()[:120]}): every folder refused")
    sources: list[str] = []
    for line in r.stdout.splitlines():
        try:
            mounts = json.loads(line) or []
        except ValueError:
            return None, f"docker: unreadable inspect output {line[:80]!r}: every folder refused"
        for m in mounts:
            src = m.get("Source") if isinstance(m, dict) else None
            if isinstance(src, str) and src.startswith("/"):
                sources.append(os.path.normpath(src))
                with contextlib.suppress(OSError):
                    sources.append(os.path.realpath(src))
    return sorted(set(sources)), f"docker: {len(ids)} running container(s), {len(set(sources))} mount source(s)"


def look(skip: set[int] | None = None, docker: bool = True) -> Procs:
    skip = (skip or set()) | LOOK_SKIP | {os.getpid()}
    p = Procs(at=mono())
    me = os.getuid()
    for name in os.listdir(PROC):
        if not name.isdigit() or int(name) in skip:
            continue
        base = f"{PROC}/{name}"
        try:
            comm = Path(f"{base}/comm").read_text().strip()
        except OSError:
            continue
        found: list[tuple[str, str]] = []
        denied = False
        for how in ("cwd", "root", "exe"):
            try:
                found.append((how, os.readlink(f"{base}/{how}")))
            except PermissionError:
                denied = True
            except OSError:
                pass
        try:
            for fd in os.listdir(f"{base}/fd"):
                with contextlib.suppress(OSError):
                    found.append(("fd", os.readlink(f"{base}/fd/{fd}")))
        except PermissionError:
            denied = True
        except OSError:
            pass
        try:
            with open(f"{base}/maps") as f:
                for line in f:
                    parts = line.rstrip("\n").split(None, 5)
                    if len(parts) == 6 and parts[5].startswith("/"):
                        found.append(("map", parts[5]))
        except PermissionError:
            denied = True
        except OSError:
            pass
        try:   # the cargo target folder it builds into (relative: from its cwd)
            env = Path(f"{base}/environ").read_bytes()
        except PermissionError:
            denied = True
            env = b""
        except OSError:
            env = b""
        for kv in env.split(b"\0"):
            if kv.startswith(b"CARGO_TARGET_DIR=") and len(kv) > len(b"CARGO_TARGET_DIR="):
                v = os.fsdecode(kv[len(b"CARGO_TARGET_DIR="):])
                cwd = next((p for h, p in found if h == "cwd"), "")
                if v.startswith("/") or cwd:
                    found.append(("CARGO_TARGET_DIR", os.path.normpath(os.path.join(cwd, v))))
        if denied:
            uid = None
            with contextlib.suppress(OSError, ValueError, IndexError):
                uid = int(re.search(r"^Uid:\s+(\d+)", Path(f"{base}/status").read_text(), re.M).group(1))
            if uid == me:
                p.unreadable_own += 1
            else:
                p.unreadable_other += 1
        for how, path in found:
            if path.endswith(" (deleted)"):
                path = path[: -len(" (deleted)")]
            if path.startswith("/") and path != "/":
                p.uses.append((int(name), comm, how, path))
    with contextlib.suppress(OSError), open(f"{PROC}/locks") as f:
        for line in f:
            parts = line.split()
            if len(parts) > 1 and parts[1] == "->":   # a waiter: it uses the file too
                parts = parts[:1] + parts[2:]
            try:
                maj, mi, ino = parts[5].split(":")
                p.locks.setdefault((int(maj, 16), int(mi, 16), int(ino)), []).append(int(parts[4]))
            except (IndexError, ValueError):
                continue
    with contextlib.suppress(OSError), open(f"{PROC}/self/mountinfo") as f:
        p.mounts = [_unescape(line.split()[4]) for line in f if len(line.split()) > 4]
    if docker:
        p.docker, p.docker_note = docker_mounts()
    else:
        p.docker_note = "docker: not asked"
    return p


@dataclass
class Walk:
    size: int = 0
    newest: float = 0.0          # (e): the newest mtime or ctime of any entry
    newest_path: str = ""
    dev: int = 0
    ino: int = 0
    held: list[tuple[str, list[int]]] = field(default_factory=list)   # files a kernel lock is on
    lockfiles: list[str] = field(default_factory=list)
    pidfiles: list[str] = field(default_factory=list)
    gitdirs: list[str] = field(default_factory=list)   # folders with a .git in them
    unwritable: list[str] = field(default_factory=list)
    unreadable: list[str] = field(default_factory=list)
    mounts: list[str] = field(default_factory=list)
    frozen: list[str] = field(default_factory=list)    # rule K (5): files with no write bit, outside .git folders


def lock_key(st: os.stat_result) -> tuple[int, int, int]:
    return (os.major(st.st_dev), os.minor(st.st_dev), st.st_ino)


def frozen_file(st: os.stat_result) -> bool:
    """A frozen plan or patch: a regular file with no write bit at all (chmod 444, a-w, 400, 555)."""
    return stat.S_ISREG(st.st_mode) and not st.st_mode & 0o222


def walk(top: str, locks: dict, top_ctime: float | None = None, prune: frozenset[str] = frozenset()) -> Walk:
    """Size (allocated bytes, each inode once), the newest mtime or ctime, and what would stop a
    deletion, of everything under `top`, never following a symlink nor crossing into another
    filesystem. `top_ctime`: the top folder's ctime before gc's own rename changed it. `prune`:
    folders left out (adopt's dry run sizes a refused unit without the units inside it)."""
    w = Walk()
    st0 = os.lstat(top)
    seen: set[int] = set()
    w.dev, w.ino = st0.st_dev, st0.st_ino
    w.size = st0.st_blocks * 512
    w.newest, w.newest_path = max(st0.st_mtime, st0.st_ctime if top_ctime is None else top_ctime), top
    if lock_key(st0) in locks:
        w.held.append((top, locks[lock_key(st0)]))
    stack = [top]
    in_git: set[str] = set()   # .git folders: a repository's own objects are read-only, never a frozen file
    while stack:
        d = stack.pop()
        if not os.access(d, os.R_OK | os.W_OK | os.X_OK):
            w.unwritable.append(d)
        try:
            it = os.scandir(d)
        except OSError:
            w.unreadable.append(d)
            continue
        with it:
            for e in it:
                try:
                    st = e.stat(follow_symlinks=False)
                except OSError:
                    w.unreadable.append(e.path)
                    continue
                if lock_key(st) in locks:
                    w.held.append((e.path, locks[lock_key(st)]))
                if st.st_dev != st0.st_dev:
                    w.mounts.append(e.path)
                    continue
                t = max(st.st_mtime, st.st_ctime)
                if t > w.newest:
                    w.newest, w.newest_path = t, e.path
                if e.name == ".git":
                    w.gitdirs.append(d)
                if stat.S_ISDIR(st.st_mode):
                    if e.path in prune:
                        continue
                    w.size += st.st_blocks * 512
                    stack.append(e.path)
                    if e.name == ".git" or d in in_git:
                        in_git.add(e.path)
                    continue
                if st.st_nlink > 1:
                    if st.st_ino in seen:
                        continue
                    seen.add(st.st_ino)
                if d not in in_git and frozen_file(st):
                    w.frozen.append(e.path)
                w.size += st.st_blocks * 512
                if stat.S_ISREG(st.st_mode) and LOCK_NAMES.match(e.name):
                    w.lockfiles.append(e.path)
                if stat.S_ISREG(st.st_mode) and e.name.endswith(".pid") and st.st_size <= 64:
                    w.pidfiles.append(e.path)
    return w


def live_pid(pidfile: str) -> tuple[int, str] | None:
    """(pid, comm) of the live, non-zombie process a pid file names (a gated run's NAME.pid), or None."""
    try:
        pid = int(Path(pidfile).read_text().split()[0])
        if pid <= 0:
            return None
        status = Path(f"{PROC}/{pid}/status").read_text()
    except (OSError, ValueError, IndexError):
        return None
    if re.search(r"^State:\s+Z", status, re.M):
        return None
    try:
        return pid, Path(f"{PROC}/{pid}/comm").read_text().strip()
    except OSError:
        return pid, "?"


def flock_free(path: str) -> bool:
    """A non-blocking exclusive flock on `path` succeeds (then is let go at once). A file that is
    gone, or not a regular file, holds no lock."""
    try:
        fd = os.open(path, os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK)
    except OSError:
        return True
    try:
        if not stat.S_ISREG(os.fstat(fd).st_mode):
            return True
        fcntl.flock(fd, fcntl.LOCK_EX | fcntl.LOCK_NB)
        fcntl.flock(fd, fcntl.LOCK_UN)
        return True
    except BlockingIOError:
        return False
    finally:
        os.close(fd)


@dataclass
class Tree:
    """One registration of `git worktree list --porcelain`, and its folder in the repository's
    worktrees/ (`admin`: the one whose gitdir file names this path; "" when none or several do)."""
    path: str
    head: str = ""
    branch: str = ""
    locked: bool = False
    lock_reason: str = ""
    prunable: bool = False
    admin: str = ""


def c_unquote(s: str) -> str:
    """A string git wrote C-quoted ("..." with backslash escapes, as a lock reason in `worktree list
    --porcelain`), as it was; any other as it is."""
    if len(s) < 2 or not (s.startswith('"') and s.endswith('"')):
        return s
    out, i, body = bytearray(), 0, s[1:-1].encode(errors="surrogateescape")
    simple = {ord(k): v for k, v in (("a", 7), ("b", 8), ("f", 12), ("n", 10), ("r", 13), ("t", 9), ("v", 11), ('"', 34), ("\\", 92))}
    while i < len(body):
        c = body[i]
        if c == 92 and i + 1 < len(body):
            n = body[i + 1]
            if n in simple:
                out.append(simple[n])
                i += 2
                continue
            if re.fullmatch(rb"[0-7]{3}", body[i + 1:i + 4]):
                out.append(int(body[i + 1:i + 4], 8) & 0xFF)
                i += 4
                continue
        out.append(c)
        i += 1
    return out.decode(errors="surrogateescape")


def common_dir(ctx: Ctx) -> str:
    """The repository's own git folder (`git rev-parse --git-common-dir`), where worktrees/ is."""
    r = git_bytes(ctx.repo, "rev-parse", "--path-format=absolute", "--git-common-dir")
    if r.returncode != 0:
        raise Refused(f"git rev-parse --git-common-dir failed in {ctx.repo}: {git_text(r)}")
    return os.path.normpath(os.fsdecode(r.stdout.strip()))


def admin_dirs(ctx: Ctx) -> dict[str, str]:
    """{a worktree's path: its folder in <common dir>/worktrees, whose gitdir file names <path>/.git}.
    A path two of them name maps to "" (git could take either)."""
    base = os.path.join(common_dir(ctx), "worktrees")
    out: dict[str, str] = {}
    try:
        names = sorted(os.listdir(base))
    except FileNotFoundError:
        return out
    for n in names:
        d = os.path.join(base, n)
        try:
            text = Path(d, "gitdir").read_bytes()[:65536]
        except OSError:
            continue
        g = os.fsdecode(text.rstrip(b"\r\n"))
        g = os.path.normpath(g if os.path.isabs(g) else os.path.join(d, g))
        if os.path.basename(g) != ".git":
            continue
        p = os.path.dirname(g)
        out[p] = "" if p in out else d
    return out


def worktrees(ctx: Ctx) -> list[Tree]:
    r = subprocess.run(["git", "-C", ctx.repo, "worktree", "list", "--porcelain"], env=git_env(),
                       capture_output=True, text=True)
    if r.returncode != 0:
        raise Refused(f"git worktree list failed in {ctx.repo}: {r.stderr.strip()}")
    out: list[Tree] = []
    for line in r.stdout.splitlines():
        if line.startswith("worktree "):
            out.append(Tree(os.path.normpath(line[len("worktree "):])))
        elif not out:
            continue
        elif line.startswith("HEAD "):
            out[-1].head = line[5:].strip()
        elif line.startswith("branch "):
            out[-1].branch = line[7:].strip()
        elif line == "locked" or line.startswith("locked "):
            out[-1].locked = True
            out[-1].lock_reason = c_unquote(line[len("locked "):]) if line.startswith("locked ") else ""
        elif line == "prunable" or line.startswith("prunable "):
            out[-1].prunable = True
    admin = admin_dirs(ctx)
    for tr in out:
        tr.admin = admin.get(tr.path, "")
    return out


# Locks gc puts on worktree registrations (`git worktree lock --reason`), so that no `git worktree
# prune` (gc's own, or anyone's) drops one while gc may still need it.
TRASH_LOCK = "scratch.py gc: in the trash at "
"""+ the trash path: a registration inside a folder a record has in the trash (deleting, or held
there), locked before the move and until its record ends: a prune would drop its HEAD, index and
HEAD's log while the folder may still go back. gc unlocks it once the trash path is gone and no
record has it (deleted, or put back) and prunes it at once."""
AROUND_LOCK = "scratch.py gc: locked around a prune that would drop what only it holds, by "
"""+ "pid N (start S)", the process that locked it (around_lock): a prunable registration that
holds what nothing else keeps (prune_loss: a commit on no ref, a per-worktree ref, a merge, rebase
or bisect in progress), locked only while that process's prune runs, unlocked after it. A prune
releases one left behind (a gc that stopped in its prune) only once that process is gone
(around_left)."""
AROUND_RE = re.compile(re.escape(AROUND_LOCK) + r"pid ([1-9][0-9]*) \(start ([0-9]+)\)")


def trash_lock(trash: str) -> str:
    return TRASH_LOCK + trash


def proc_start(pid: int) -> str | None:
    """A process's start time (/proc/PID/stat field 22, clock ticks after boot), or None when it is
    gone (or a zombie)."""
    try:
        f = Path(f"{PROC}/{pid}/stat").read_text().rsplit(")", 1)[1].split()
    except (OSError, IndexError):
        return None
    return None if len(f) < 20 or f[0] == "Z" else f[19]


def around_lock() -> str | None:
    """This process's AROUND_LOCK reason: its pid and start time; None when its start time cannot
    be read (no lock is then taken, so no prune runs)."""
    start = proc_start(os.getpid())
    return None if start is None else f"{AROUND_LOCK}pid {os.getpid()} (start {start})"


def around_left(reason: str) -> bool | None:
    """Of an AROUND_LOCK reason: True when the process it names is gone (no process has that pid
    with that start time), False while it runs, None for any other reason."""
    m = AROUND_RE.fullmatch(reason)
    return None if m is None else proc_start(int(m.group(1))) != m.group(2)


def wt_lock(ctx: Ctx, path: str, reason: str) -> str | None:
    """`git worktree lock --reason` on the registration of `path` (its folder may be gone): None, or
    why it failed."""
    r = subprocess.run(["git", "-C", ctx.repo, "worktree", "lock", "--reason", reason, path], env=git_env(),
                       capture_output=True, text=True)
    return None if r.returncode == 0 else (r.stderr.strip() or f"exit {r.returncode}")


def wt_unlock(ctx: Ctx, path: str) -> str | None:
    r = subprocess.run(["git", "-C", ctx.repo, "worktree", "unlock", path], env=git_env(), capture_output=True, text=True)
    return None if r.returncode == 0 else (r.stderr.strip() or f"exit {r.returncode}")


REF_KINDS = ("refs/heads", "refs/tags", "refs/remotes")
"""What "on a ref" means here: a branch, a tag or a remote-tracking ref contains the commit. Not
refs/stash (any session pops or drops it) nor another worktree's HEAD (gc may delete that worktree)."""


def on_ref(ctx: Ctx, sha: str) -> bool:
    """A commit a branch, tag or remote-tracking ref contains (`git for-each-ref --contains`); an
    unborn HEAD has none to lose. False when git cannot tell (a missing object): never a reason to delete."""
    if not re.fullmatch(r"[0-9a-f]{40}([0-9a-f]{24})?", sha or ""):
        return False
    if set(sha) == {"0"}:
        return True
    r = subprocess.run(["git", "-C", ctx.repo, "for-each-ref", "--count=1", "--contains", sha, "--format=%(refname)", *REF_KINDS],
                       env=git_env(), capture_output=True, text=True)
    return r.returncode == 0 and bool(r.stdout.strip())


# ---- changes that exist elsewhere ---------------------------------------------------------------

DIFF_OPTS = ("--binary", "--no-color", "--no-ext-diff", "--no-textconv", "--src-prefix=a/", "--dst-prefix=b/")
"""How every diff here is made, the same on both sides of a comparison: with a binary file's content
(as `git diff --binary`, which makes the frozen patches), never through a driver or a textconv."""
UNMERGED = {"DD", "AU", "UD", "UA", "DU", "AA", "UU"}
PATCH_MAX = 256 * 2**20   # bytes: a frozen patch file larger than this is not read, nor a worktree's larger changes diffed
_PATCH_IDS: dict[str, list[str]] = {}   # a patch file's sha256 -> its patch-ids (the content decides them)
_HUNK = re.compile(rb"^@@ -(\d+)(?:,(\d+))? \+(\d+)(?:,(\d+))? @@")
_FILE_HEADER = re.compile(rb"^(old mode |new mode |deleted file mode |new file mode |similarity index |dissimilarity index |"
                          rb"rename from |rename to |copy from |copy to |--- |\+\+\+ |Binary files )")


GIT_SAFE = ("--no-optional-locks", "-c", "core.fsmonitor=false", "-c", "core.untrackedCache=false",
            "-c", "core.hooksPath=/dev/null")
"""How git runs in a checkout gc judges: no optional locks; neither that repository's fsmonitor, nor
its untracked cache (each status here collects ignored files, with which git leaves the cache
unused: this keeps it so), nor a hook of its config."""


def git_bytes(cwd: str, *args: str, data: bytes | None = None) -> subprocess.CompletedProcess:
    """git in `cwd` (bytes out), as GIT_SAFE."""
    return subprocess.run(["git", *GIT_SAFE, "-C", cwd, *args], input=data, env=git_env(), capture_output=True)


def hidden_problem(loc: str, label: str) -> str | None:
    """What `git status` does not show in the checkout at `loc` (a registered worktree or a nested
    checkout): (5c) git's top folder there is another one (core.worktree, a .git pointing
    elsewhere), or (5b) an index entry git status skips (`git ls-files -v`: assume-unchanged, a
    lower-case tag; skip-worktree, S): a change in it would not be seen."""
    r = git_bytes(loc, "rev-parse", "--show-toplevel")
    top = r.stdout.decode(errors="replace").strip()
    if r.returncode != 0 or os.path.realpath(top) != os.path.realpath(loc):
        return f"{label}: git's top folder there is {top or '(none: ' + git_text(r) + ')'}, not the folder itself"
    r = git_bytes(loc, "ls-files", "-v", "-z")
    if r.returncode != 0:
        return f"{label}: git ls-files -v fails ({git_text(r)})"
    for e in r.stdout.split(b"\0"):
        if e[:1].islower() or e[:1] == b"S":
            how = "skip-worktree" if e[:1] in b"Ss" else "assume-unchanged"
            return f"{label}: git status does not look at {show(e[2:])} ({how}), so a change in it would not be seen"
    return None


def reflog_commits(gitdir: str) -> list[tuple[str, str]]:
    """(sha, where) of every commit the HEAD log and ORIG_HEAD of the git folder `gitdir` name."""
    out = []
    with contextlib.suppress(OSError):
        for line in Path(gitdir, "logs", "HEAD").read_text(errors="replace").splitlines():
            for sha in line.split()[:2]:
                if re.fullmatch(r"[0-9a-f]{40}([0-9a-f]{24})?", sha) and set(sha) != {"0"}:
                    out.append((sha, "logs/HEAD"))
    with contextlib.suppress(OSError):
        sha = Path(gitdir, "ORIG_HEAD").read_text(errors="replace").strip()
        if re.fullmatch(r"[0-9a-f]{40}([0-9a-f]{24})?", sha):
            out.append((sha, "ORIG_HEAD"))
    return list(dict.fromkeys(out))


def git_text(r: subprocess.CompletedProcess) -> str:
    return (r.stderr or b"").decode(errors="replace").strip()[:160]


def patch_ids(ctx: Ctx, diff: bytes) -> list[str]:
    """`git patch-id --stable` of a diff: one id per patch in it."""
    r = git_bytes(ctx.repo, "patch-id", "--stable", data=diff)
    if r.returncode != 0:
        raise Refused(f"git patch-id failed: {git_text(r)}")
    return [line.split()[0] for line in r.stdout.decode().splitlines() if line.strip()]


def diff_files(data: bytes) -> dict[bytes, list[bytes]] | None:
    """A git diff's content, file by file: each `diff --git` section's lines byte for byte, less its
    `index` line and the text after a hunk header's second @@ (they say how the diff was made, not
    what it changes); the order of the files is not part of it, nor what comes before the first
    section (a commit message) or after a section's last hunk (a signature). Unlike a patch-id it
    keeps whitespace and line numbers. None when a hunk is cut short or a file comes twice."""
    lines = data.split(b"\n")
    files: dict[bytes, list[bytes]] = {}
    cur: list[bytes] | None = None
    i, n = 0, len(lines)
    while i < n:
        line = lines[i]
        i += 1
        if line.startswith(b"diff --git "):
            if line in files:
                return None
            cur = files[line] = []
            while i < n and (lines[i].startswith(b"index ") or _FILE_HEADER.match(lines[i])):
                if not lines[i].startswith(b"index "):
                    cur.append(lines[i])
                i += 1
            continue
        if cur is None:
            continue
        m = _HUNK.match(line)
        if m:
            old = 1 if m[2] is None else int(m[2])
            new = 1 if m[4] is None else int(m[4])
            cur.append(m[0])
            while old > 0 or new > 0:
                if i >= n:
                    return None
                body = lines[i]
                i += 1
                c = body[:1]
                if c in (b" ", b""):
                    old, new = old - 1, new - 1
                elif c == b"-":
                    old -= 1
                elif c == b"+":
                    new -= 1
                elif c != b"\\":
                    return None
                if old < 0 or new < 0:
                    return None
                cur.append(body)
            while i < n and lines[i].startswith(b"\\"):
                cur.append(lines[i])
                i += 1
            continue
        if line == b"GIT binary patch":
            cur.append(line)
            while i < n and re.match(rb"^(literal|delta) \d+$", lines[i]):
                while i < n and lines[i] != b"":
                    cur.append(lines[i])
                    i += 1
                if i >= n:
                    return None
                cur.append(b"")
                i += 1
            continue
        cur = None   # anything else ends the section
    return files or None


def read_frozen(path: str) -> bytes | None:
    """A frozen patch file's bytes: a regular file (no symlink in its path), mode 444, at most
    PATCH_MAX bytes; else None."""
    try:
        st = os.lstat(path)
    except OSError:
        return None
    if not stat.S_ISREG(st.st_mode) or stat.S_IMODE(st.st_mode) != 0o444 or st.st_size > PATCH_MAX \
            or os.path.realpath(path) != path:
        return None
    try:
        fd = os.open(path, os.O_RDONLY | os.O_NOFOLLOW)
    except OSError:
        return None
    with os.fdopen(fd, "rb") as f:
        if stat.S_IMODE(os.fstat(f.fileno()).st_mode) != 0o444:
            return None
        return f.read(PATCH_MAX + 1)


def status_entries(out: bytes) -> list[tuple[str, bytes]]:
    """`git status --porcelain -z`'s entries, (XY, path relative to the worktree's top); a rename's
    or copy's source path is skipped."""
    parts, entries, i = out.split(b"\0"), [], 0
    while i < len(parts):
        e = parts[i]
        i += 1
        if len(e) < 4:
            continue
        xy = e[:2].decode(errors="replace")
        entries.append((xy, e[3:]))
        if "R" in xy or "C" in xy:
            i += 1
    return entries


def show(p: bytes) -> str:
    return p.decode(errors="replace")


def untracked_blobs(loc: str, paths: list[bytes]) -> tuple[dict[bytes, tuple[str, str]] | None, str]:
    """({path: (mode, blob id)}, "") of the untracked files at `loc` as git would store them (`git
    hash-object --no-filters`): a regular file 100644, 100755 with its owner's executable bit; a
    symlink 120000, its target the blob (never followed). (None, why) for anything else (a folder, a
    special file), and for a file that changed while it was read."""
    base, out, regular, before = os.fsencode(loc), {}, [], {}
    for p in paths:
        f = os.path.join(base, p)
        try:
            st = os.lstat(f)
        except OSError as e:
            return None, f"an untracked file it cannot read ({show(p)}: {e.strerror})"
        before[p] = (st.st_dev, st.st_ino, st.st_mode, st.st_size, st.st_mtime_ns, st.st_ctime_ns)
        if stat.S_ISLNK(st.st_mode):
            r = git_bytes(loc, "hash-object", "--no-filters", "--stdin", data=os.readlink(f))
            if r.returncode != 0:
                return None, f"git hash-object fails ({git_text(r)})"
            out[p] = ("120000", r.stdout.decode().strip())
        elif not stat.S_ISREG(st.st_mode):
            kind = "folder (a checkout of its own?)" if stat.S_ISDIR(st.st_mode) else "special file"
            return None, f"an untracked {kind}, which no commit holds ({show(p)})"
        elif b"\n" in p:
            return None, f"an untracked file whose name holds a newline ({show(p)!r})"
        else:
            regular.append(p)
            out[p] = ("100755" if st.st_mode & stat.S_IXUSR else "100644", "")
    if regular:
        r = git_bytes(loc, "hash-object", "--no-filters", "--stdin-paths", data=b"\n".join(regular) + b"\n")
        ids = r.stdout.decode().split()
        if r.returncode != 0 or len(ids) != len(regular):
            return None, f"git hash-object fails ({git_text(r)})"
        for p, oid in zip(regular, ids):
            out[p] = (out[p][0], oid)
    for p in paths:
        try:
            st = os.lstat(os.path.join(base, p))
        except OSError:
            st = None
        if st is None or (st.st_dev, st.st_ino, st.st_mode, st.st_size, st.st_mtime_ns, st.st_ctime_ns) != before[p]:
            return None, f"an untracked file changed while it was read ({show(p)})"
    return out, ""


def new_file_diffs(loc: str, paths: list[bytes]) -> tuple[bytes | None, str]:
    """The diff that adds each untracked file at `loc` as it is (`git diff --no-index /dev/null
    PATH`, made as every diff here: DIFF_OPTS), one after the other."""
    out = []
    for p in sorted(paths):
        r = git_bytes(loc, "diff", "--no-index", *DIFF_OPTS, "--", "/dev/null", p)
        if r.returncode not in (0, 1) or not r.stdout.startswith(b"diff --git "):
            return None, f"git diff --no-index fails on {show(p)} ({git_text(r)})"
        out.append(r.stdout if r.stdout.endswith(b"\n") else r.stdout + b"\n")
    return b"".join(out), ""


class Sources:
    """Where the changes of a dirty worktree, and the commits of a nested checkout, may be found;
    looked up when first needed, once per gc or adopt and anew for each deletion's judgement in the
    trash: the commits on a branch, tag or remote ref (by their first parent), and the frozen
    patches, mode 444 *.patch under <repo>/code/target-*/out/, none inside a folder that may go (the
    scratch root, a folder a lease record names or adopt lists)."""

    def __init__(self, ctx: Ctx, exclude: list[str]):
        self.ctx = ctx
        self.exclude = sorted({ctx.root, *(p for p in exclude if p)})
        self._parents: dict[str, list[str]] | None = None
        self._reachable: set[str] = set()
        self._patches: dict[str, list[tuple[str, str]]] | None = None
        self._trees: dict[str, dict[bytes, tuple[str, str]] | None] = {}
        self._cited: dict[str, tuple[str, str]] | None = None

    def cited(self, path: str) -> tuple[str, str] | None:
        """Rule K (6): (a path cited in a git-tracked file under docs/ at HEAD, that file) when the
        folder at `path` is that path or holds it: any `code/target-...` string (CITED), read as a
        path from <repo> (a sentence's full stop or a trailing - dropped). None when it holds none."""
        if self._cited is None:
            r = subprocess.run(["git", "--no-optional-locks", "-C", self.ctx.repo, "grep", "-I", "-o", "-E", CITED.pattern,
                                "HEAD", "--", "docs"], env=git_env(), capture_output=True)
            if r.returncode not in (0, 1):
                raise Refused(f"git grep of HEAD's docs/ failed in {self.ctx.repo}: {git_text(r)}")
            self._cited = {}
            code = os.path.join(self.ctx.repo, "code")
            for line in r.stdout.decode(errors="replace").splitlines():
                i = line.find(":code/target-")
                if not line.startswith("HEAD:") or i < 0:
                    continue
                p = os.path.normpath(os.path.join(self.ctx.repo, line[i + 1:].rstrip(".-")))
                if not inside(p, code) or p[len(code) + 1:].split("/")[0] in ("", "target-", "target"):
                    continue
                a = p
                while a != code:
                    self._cited.setdefault(a, (p, line[5:i]))
                    a = os.path.dirname(a)
        return self._cited.get(path)

    def excluded(self, path: str) -> bool:
        return any(inside(path, e) for e in self.exclude)

    def children(self, x: str) -> list[str]:
        """The commits on a ref whose first parent is `x` (`git rev-list --parents` of the refs)."""
        if self._parents is None:
            r = git_bytes(self.ctx.repo, "rev-list", "--parents", "--branches", "--tags", "--remotes")   # REF_KINDS
            if r.returncode != 0:
                raise Refused(f"git rev-list failed in {self.ctx.repo}: {git_text(r)}")
            self._parents = {}
            for line in r.stdout.decode().splitlines():
                parts = line.split()
                if parts:
                    self._reachable.add(parts[0])
                if len(parts) > 1:
                    self._parents.setdefault(parts[1], []).append(parts[0])
        return self._parents.get(x, [])

    def reachable(self, sha: str) -> bool:
        self.children("")
        return sha in self._reachable

    def patches(self, pid: str) -> list[tuple[str, str]]:
        """(path, sha256) of the frozen patches whose one patch-id is `pid`."""
        if self._patches is None:
            self._patches = {}
            code = os.path.join(self.ctx.repo, "code")
            with contextlib.suppress(OSError):
                for name in sorted(os.listdir(code)):
                    out = os.path.join(code, name, "out")
                    if not name.startswith("target-") or self.excluded(out) or path_problem(out):
                        continue
                    for d, dirs, files in os.walk(out):
                        dirs[:] = sorted(x for x in dirs if not self.excluded(os.path.join(d, x)))
                        for fn in sorted(files):
                            f = os.path.join(d, fn)
                            data = read_frozen(f) if fn.endswith(".patch") and not self.excluded(f) else None
                            if data is None:
                                continue
                            sha = hashlib.sha256(data).hexdigest()
                            if sha not in _PATCH_IDS:
                                _PATCH_IDS[sha] = patch_ids(self.ctx, data)
                            if len(_PATCH_IDS[sha]) == 1:
                                self._patches.setdefault(_PATCH_IDS[sha][0], []).append((f, sha))
        return self._patches.get(pid, [])

    def tree(self, c: str) -> dict[bytes, tuple[str, str]] | None:
        """{path: (mode, object id)} of every entry of commit `c`'s tree (`git ls-tree -r`)."""
        if c not in self._trees:
            r = git_bytes(self.ctx.repo, "ls-tree", "-r", "-z", "--full-tree", c)
            entries: dict[bytes, tuple[str, str]] | None = {} if r.returncode == 0 else None
            for e in r.stdout.split(b"\0") if entries is not None else []:
                if b"\t" in e:
                    meta, p = e.split(b"\t", 1)
                    mode, _, oid = meta.decode().split(" ")
                    entries[p] = (mode, oid)
            self._trees[c] = entries
        return self._trees[c]

    def same_as(self, loc: str, c: str, files: dict[bytes, tuple[str, str]]) -> bool:
        """The worktree at `loc` is commit `c`'s tree exactly, ignored files aside: `git diff C` shows
        no path but the untracked files (`files`, each {path: (mode, blob id)}), each as missing
        from the index (D), so none of them is outside C and every path C has is in the index or
        one of them; and each one's mode and blob are C's."""
        r = git_bytes(loc, "diff", "--no-renames", "--no-ext-diff", "--no-textconv", "--name-status", "-z", c, "--")
        if r.returncode != 0:
            return False
        parts = r.stdout.split(b"\0")
        if parts and parts[-1] == b"":
            parts.pop()
        pairs = list(zip(parts[0::2], parts[1::2]))
        if len(parts) % 2 or any(s != b"D" or p not in files for s, p in pairs) or {p for _, p in pairs} != set(files):
            return False
        tree = self.tree(c) if files else {}
        return tree is not None and all(tree.get(p, ("", ""))[0] == mode for p, (mode, _) in files.items()) \
            and all(tree.get(p, ("", ""))[1] == oid for p, (_, oid) in files.items())

    def too_big(self, loc: str, x: str, untracked: list[bytes]) -> str | None:
        """Why the changes of the worktree at `loc` are too big to diff here (a binary diff holds a
        file whole, both its versions): the old blobs (git diff --raw x, git cat-file) and the files
        as they are, untracked ones too, over PATCH_MAX bytes in all. None when they are not."""
        r = git_bytes(loc, "diff", "--raw", "-z", "--no-renames", "--no-abbrev", x, "--")
        if r.returncode != 0:
            return f"git diff --raw fails ({git_text(r)})"
        parts = r.stdout.split(b"\0")
        old, paths = [], list(untracked)
        for meta, p in zip(parts[0::2], parts[1::2]):
            f = meta.decode().split()
            if len(f) >= 3 and set(f[2]) != {"0"}:
                old.append(f[2])
            paths.append(p)
        total = 0
        if old:
            c = git_bytes(self.ctx.repo, "cat-file", "--batch-check=%(objectsize)", data="".join(s + "\n" for s in old).encode())
            sizes = c.stdout.decode().split()
            if c.returncode != 0 or len(sizes) != len(old) or not all(s.isdigit() for s in sizes):
                return f"git cat-file cannot size its old blobs ({git_text(c)})"
            total = sum(map(int, sizes))
        for p in paths:
            with contextlib.suppress(OSError):
                st = os.lstat(os.path.join(os.fsencode(loc), p))
                total += st.st_size if stat.S_ISREG(st.st_mode) else 0
        if total > PATCH_MAX:
            return f"its changes are {total} bytes in all, over the {PATCH_MAX} this tool diffs: not diffed"
        return None

    def find(self, loc: str, x: str, label: str, untracked: list[bytes] = ()) -> tuple[dict | None, str]:
        """(proof, "") when the changes of the worktree at `loc` (HEAD `x`; `untracked`, its untracked
        files) exist elsewhere byte for byte: its diff from x (`git diff --binary x`, and with
        untracked files the diff that adds each, both made with --no-renames) has the patch-id of a
        commit C on a ref whose first parent is x, and the worktree is C (same_as); or of a frozen
        patch with the same diff, file by file (whitespace and line numbers too: a patch-id ignores
        them). Else (None, why). Changes over PATCH_MAX bytes in all are not diffed (refused)."""
        big = self.too_big(loc, x, untracked)
        if big:
            return None, big
        opts = (*DIFF_OPTS, "--no-renames") if untracked else DIFF_OPTS
        r = git_bytes(loc, "diff", *opts, x, "--")
        if r.returncode != 0:
            return None, f"git diff fails ({git_text(r)})"
        d = r.stdout
        files: dict[bytes, tuple[str, str]] = {}
        if untracked:
            files, why = untracked_blobs(loc, list(untracked))
            if files is None:
                return None, why
            new, why = new_file_diffs(loc, list(untracked))
            if new is None:
                return None, why
            d += new
        if not d.strip():
            return None, "git status shows changes that git diff does not"
        ids = patch_ids(self.ctx, d)
        if len(ids) != 1:
            return None, f"its diff has {len(ids)} patch-ids"
        pid = ids[0]
        near = ""
        for c in self.children(x):
            cd = git_bytes(self.ctx.repo, "diff", *opts, x, c, "--")
            if cd.returncode != 0 or patch_ids(self.ctx, cd.stdout) != [pid]:
                continue
            if self.same_as(loc, c, files):
                return {"worktree": label, "head": x, "patch_id": pid, "commit": c}, ""
            near = near or (f"commit {c[:12]} on a ref has its patch-id ({pid[:12]}) but not its content "
                            "(a patch-id ignores whitespace and line numbers)")
        mine = diff_files(d)
        for f, sha in self.patches(pid):
            data = read_frozen(f)
            if data is None or hashlib.sha256(data).hexdigest() != sha:
                continue
            if mine is not None and diff_files(data) == mine:
                return {"worktree": label, "head": x, "patch_id": pid, "patch": f, "sha256": sha}, ""
            near = near or f"the frozen patch {f} has its patch-id ({pid[:12]}) but not its diff, file by file"
        return None, near or (f"its diff (patch-id {pid[:12]}) is in no commit on a branch, tag or remote ref whose "
                              f"first parent is its HEAD {x[:12]}, nor in a frozen patch")

    def nested(self, d: str, label: str) -> tuple[str | None, dict | None]:
        """A git checkout at `d` that is not a registered worktree: (None, proof) when deleting it loses
        nothing: its .git is its own folder; it has no change and no untracked file (ignored files
        aside) and no worktree of its own; its HEAD and every ref name a commit the repository has
        (git cat-file -e <sha>^{commit}), on a branch, tag or remote ref there. Else (why, None)."""
        pre = f"it holds a git checkout that is not a registered worktree of the repository: {label}"
        g = os.path.join(d, ".git")
        try:
            st = os.lstat(g)
        except OSError as e:
            return f"{pre}: its .git cannot be read ({e.strerror})", None
        if not stat.S_ISDIR(st.st_mode):
            return f"{pre}: its .git is not a folder (a worktree or submodule of another repository)", None
        r = git_bytes(d, "rev-parse", "--absolute-git-dir")
        if r.returncode != 0 or os.path.realpath(r.stdout.decode().strip()) != os.path.realpath(g):
            return f"{pre}: git does not take {g} as its repository ({git_text(r) or r.stdout.decode().strip()})", None
        hidden = hidden_problem(d, pre)
        if hidden:
            return hidden, None
        r = git_bytes(d, "status", "--porcelain", "-z", "--untracked-files=normal", "--ignored=matching")
        if r.returncode != 0:
            return f"{pre}: its git status fails ({git_text(r)})", None
        entries = status_entries(r.stdout)
        changed = [f"{xy} {show(p)}" for xy, p in entries if xy != "!!"]
        if changed:
            return f"{pre}: it has changes ({len(changed)} path(s), e.g. {changed[0].strip()})", None
        kept, outputs = ignored_problem(d, [p for xy, p in entries if xy == "!!"])
        if kept:
            return f"{pre}: an ignored file that is neither a build output nor in a cache folder: {kept}", None
        r = git_bytes(d, "worktree", "list", "--porcelain")
        others = [line[9:] for line in r.stdout.decode(errors="replace").splitlines() if line.startswith("worktree ")][1:]
        if r.returncode != 0 or others:
            return f"{pre}: it has worktree(s) of its own ({others[0] if others else git_text(r)})", None
        r = git_bytes(d, "for-each-ref", "--format=%(objectname) %(refname)")
        if r.returncode != 0:
            return f"{pre}: git for-each-ref fails ({git_text(r)})", None
        names = [tuple(line.split(" ", 1)) for line in r.stdout.decode(errors="replace").splitlines() if " " in line]
        h = git_bytes(d, "rev-parse", "--verify", "-q", "HEAD")
        if h.returncode == 0:
            names.append((h.stdout.decode().strip(), "HEAD"))
        elif h.stdout.strip() or git_bytes(d, "symbolic-ref", "-q", "HEAD").returncode != 0:
            return f"{pre}: its HEAD cannot be read", None
        shas = sorted({s for s, _ in names})
        if shas:
            r = git_bytes(self.ctx.repo, "cat-file", "--batch-check=%(objectname) %(objecttype)",
                          data="".join(f"{s}^{{commit}}\n" for s in shas).encode())
            got = r.stdout.decode().splitlines()
            if r.returncode != 0 or len(got) != len(shas):
                return f"{pre}: git cat-file fails in the repository ({git_text(r)})", None
            for s, line in zip(shas, got):
                ref = next(n for x, n in names if x == s)
                if not line.endswith(" commit"):
                    return f"{pre}: its {ref} names {s[:12]}, a commit the repository does not have", None
                if not self.reachable(line.split()[0]):
                    return f"{pre}: its {ref} names {s[:12]}, on no branch, tag or remote ref of the repository", None
        for sha, where in reflog_commits(g):   # (5a) what its HEAD's log and ORIG_HEAD name goes with it
            if not self.reachable(sha):
                return f"{pre}: its {where} names {sha[:12]}, on no branch, tag or remote ref of the repository", None
        return None, {"checkout": label, "commits": len(shas), **({"outputs": outputs} if outputs else {})}


def proof_text(p: dict) -> str:
    outputs = f"its ignored files only build outputs or cache ({', '.join(p['outputs'])})" if p.get("outputs") else ""
    if "commit" in p:
        return f"worktree {p['worktree']}: its diff landed as {p['commit']}"
    if "patch" in p:
        return f"worktree {p['worktree']}: its diff saved as {p['patch']} (sha256 {p['sha256']})"
    if "cache" in p:
        return f"checkout {p['checkout']}: cache, under the cache directory tag {p['cache']}, not judged as a checkout"
    if "commits" in p:
        return f"checkout {p['checkout']}: clean, its {p['commits']} commit(s) on the repository's refs" + (f"; {outputs}" if outputs else "")
    return f"worktree {p['worktree']}: {outputs}"


# ---- the checks ---------------------------------------------------------------------------------

def area_problem(ctx: Ctx, rec: dict) -> str | None:
    """(d)'s area: a lease's folder is exactly <root>/<owner>/<id>; an adopted one is inside
    <repo>/code/target-*/, never in or around the root. Never the root itself."""
    path = rec["path"]
    if path == ctx.root:
        return "it is the root itself"
    if inside(ctx.root, path):
        return "it holds the root"
    if rec["kind"] == "lease":
        if path != ctx.native_path(rec["owner"], rec["id"]):
            return f"outside the root: a lease's folder is {ctx.native_path(rec['owner'], rec['id'])}"
        return None
    return adopt_area_problem(ctx, path)


def adopt_area_problem(ctx: Ctx, path: str) -> str | None:
    code = os.path.join(ctx.repo, "code") + "/"
    if not path.startswith(code) or not path[len(code):].startswith("target-"):
        return f"outside {ctx.repo}/code/target-*"
    if inside(path, ctx.root) or inside(ctx.root, path):
        return f"in or around the scratch root {ctx.root}"
    return never_problem(ctx, path)


def path_problem(path: str) -> str | None:
    """(d): the path is real (no symlink in any part of it) and a folder."""
    try:
        st = os.lstat(path)
    except FileNotFoundError:
        return "gone"
    except NotADirectoryError:
        return "a part of its path is not a folder"
    if stat.S_ISLNK(st.st_mode):
        return "it is a symlink (never followed)"
    if os.path.realpath(path) != path:
        return f"its path goes through a symlink (to {os.path.realpath(path)})"
    if not stat.S_ISDIR(st.st_mode):
        return "not a folder"
    return None


def located(trees: list[Tree], path: str, moved_from: str | None) -> list[tuple[Tree, str]]:
    """The registered worktrees inside the folder at `path`, each with where it is now: registered
    where the folder was (`moved_from`, before gc moved it to the trash) or where it is."""
    out = []
    for tr in trees:
        if moved_from and inside(tr.path, moved_from):
            out.append((tr, path + tr.path[len(moved_from):]))
        elif inside(tr.path, path):
            out.append((tr, tr.path))
    return out


def registration_problem(tr: Tree, loc: str) -> str | None:
    """Why git cannot see the registered worktree `tr` in the folder at `loc` (its path, or where gc
    moved it), or None: `loc` must be a real path (not a symlink, nor through one: else the folder
    git finds there is another, which a deletion here would not reach and whose registration the
    prune after it would drop), and its .git a regular file (opened never following a symlink nor
    waiting on a pipe, then judged by fstat) whose "gitdir: X" names the registration (`tr.admin`)
    whose gitdir file names tr.path/.git back. Else what is there is no worktree, whatever a
    registration says: a plain folder made where one was, a clone, a worktree of another
    registration, or nothing at all."""
    real = os.path.realpath(loc)
    if os.path.islink(loc) or real != os.path.normpath(loc):
        return f"it holds a worktree {tr.path} registered, but git cannot see it here: its path goes through a symlink (to {real})"
    g = os.path.join(loc, ".git")
    why = None
    try:
        fd = os.open(g, os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK)
    except FileNotFoundError:
        why = f"no .git in {loc}" if os.path.lexists(loc) else f"nothing is at {loc}"
    except OSError as e:
        why = ("its .git is a symlink or special file, not a gitdir file" if e.errno == errno.ELOOP
               else f"its .git cannot be read ({e.strerror})")
    else:
        try:   # fstat first: a folder is never read (Python's file objects refuse one)
            mode = os.fstat(fd).st_mode
            if not stat.S_ISREG(mode):
                why = f"its .git is a {'folder' if stat.S_ISDIR(mode) else 'symlink or special file'}, not a gitdir file"
            else:
                try:
                    text = os.read(fd, 65537)
                except OSError as e:
                    text, why = b"", f"its .git cannot be read ({e.strerror})"
        finally:
            os.close(fd)
        if why is None:
            m = re.fullmatch(rb"gitdir: ([^\n]+?)\r?\n?", text)
            if not m:
                why = "its .git is not a gitdir file"
            else:
                named = os.fsdecode(m.group(1))
                named = os.path.normpath(named if os.path.isabs(named) else os.path.join(loc, named))
                if not tr.admin:
                    why = f"its .git names {named}, and no one registration names {tr.path} back"
                elif os.path.realpath(named) != os.path.realpath(tr.admin):
                    why = f"its .git names {named}, not its registration {tr.admin}"
    return f"it holds a worktree {tr.path} registered, but git cannot see it: {why}" if why else None


def worktree_problem(ctx: Ctx, path: str, trees: list[Tree], moved_from: str | None = None,
                     sources: Sources | None = None, top: bool = False) -> tuple[str | None, int, bool, list[dict]]:
    """(a reason the folder at `path` must stay, the number of registered worktrees inside it, whether
    the reason goes to gc.log, the proofs that their changes exist elsewhere). A worktree inside may
    go when it is unlocked (in the trash, `moved_from`: or locked by gc for that trash path,
    TRASH_LOCK), git can see it (registration_problem), its HEAD is on a ref, its ignored files are build outputs or cache (rule
    K (2), ignored_problem), and it is clean or (with `sources`) its changes are a commit's or a
    frozen patch's, byte for byte, its untracked files with them (Sources.find): no unmerged path,
    no index version the working tree changed again (MM: the index version is in no diff). `top`:
    the folder is itself a registered worktree (a worktree unit) and is judged so; else a
    registered worktree's own top folder stays."""
    n, proofs, own = 0, [], False
    for tr, loc in located(trees, path, moved_from):
        if tr.path in (moved_from, path):
            if not top:
                return "it is a registered worktree's own top folder (git worktree remove it)", 0, False, []
            own = True
        if tr.locked and not (moved_from and tr.lock_reason == trash_lock(path)):
            return f"it holds a locked worktree {tr.path}", 0, True, []
        seen = registration_problem(tr, loc)
        if seen:
            return seen, 0, True, []
        hidden = hidden_problem(loc, f"it holds a worktree {tr.path}")
        if hidden:
            return hidden, 0, True, []
        r = git_bytes(loc, "status", "--porcelain", "-z", "--untracked-files=all", "--ignored=matching")
        if r.returncode != 0:
            return f"it holds a worktree {tr.path} whose git status fails ({git_text(r)})", 0, True, []
        entries = status_entries(r.stdout)
        ignored = [p for xy, p in entries if xy == "!!"]
        entries = [(xy, p) for xy, p in entries if xy != "!!"]
        changed = [f"{xy} {show(p)}" for xy, p in entries]
        untracked = [p for xy, p in entries if xy == "??"]
        eg = f"it holds a worktree {tr.path} with uncommitted changes ({len(changed)} path(s), e.g. {changed[0].strip()})" if changed else ""
        unmerged = [line for line in changed if line[:2] in UNMERGED]
        if unmerged:
            return f"{eg}: an unmerged path ({unmerged[0][3:]})", 0, True, []
        restaged = [line for line in changed if line[0] not in " ?!" and line[1] != " "]
        if restaged:
            return f"{eg}: its index holds a version the working tree changed again ({restaged[0].strip()})", 0, True, []
        if not tr.branch and not on_ref(ctx, tr.head):
            return (f"it holds a worktree {tr.path} whose HEAD {tr.head[:12] or '?'} is on no ref "
                    "(removing it would drop the only reference to that commit)"), 0, True, []
        gd = git_bytes(loc, "rev-parse", "--absolute-git-dir")   # (5a) its HEAD's log and ORIG_HEAD go with its registration
        if gd.returncode != 0:
            return f"it holds a worktree {tr.path} whose git folder cannot be found ({git_text(gd)})", 0, True, []
        for sha, where in reflog_commits(gd.stdout.decode().strip()):
            if not (sources.reachable(sha) if sources else on_ref(ctx, sha)):
                return (f"it holds a worktree {tr.path} whose {where} names {sha[:12]}, a commit on no branch, tag or "
                        "remote ref (removing it would drop the only reference to that commit)"), 0, True, []
        kept, outputs = ignored_problem(loc, ignored)
        if kept:
            return (f"it holds a worktree {tr.path} with an ignored file that is neither a build output nor in a "
                    f"cache folder: {kept}"), 0, True, []
        if changed:
            if sources is None:
                return eg, 0, True, []
            proof, why = sources.find(loc, tr.head, tr.path, untracked)
            if proof is None:
                return f"{eg}: {why}", 0, True, []
            proofs.append(proof)
        if outputs:
            proofs.append({"worktree": tr.path, "outputs": outputs})
        n += 1
    if top and not own:
        return "it is no longer a registered worktree of the repository", 0, True, []
    return None, n, False, proofs


def gitdir_problem(w: Walk, path: str, trees: list[Tree], sources: Sources,
                   moved_from: str | None = None) -> tuple[str | None, list[dict]]:
    """A git checkout inside the folder that is not a registered worktree of ROOT stays, unless
    deleting it loses nothing (Sources.nested) or it is cache (cache_tag): (reason, []) or (None,
    its proofs)."""
    known = {loc for _, loc in located(trees, path, moved_from)}
    proofs = []

    def named(p: str) -> str:
        return moved_from + p[len(path):] if moved_from and inside(p, path) else p
    for d in w.gitdirs:
        if d in known:
            continue
        tag = cache_tag(d, path, known)
        if tag:
            proofs.append({"checkout": named(d), "cache": named(tag)})
            continue
        why, proof = sources.nested(d, named(d))
        if why:
            return why, []
        proofs.append(proof)
    return None, proofs


CACHEDIR_SIGNATURE = b"Signature: 8a477f597d28d172789f06886806bc55"
"""The first 43 bytes of a cache directory's CACHEDIR.TAG (https://bford.info/cachedir/; cargo writes
one in each target folder): what is under it can be made again."""


CARGO_LAYOUT = frozenset({"CACHEDIR.TAG", ".rustc_info.json", ".rustdoc_fingerprint.json", ".future-incompat-report.json",
                          "debug", "release", "doc", "package", "tmp"})
"""What cargo makes at the top of a target folder (its files, its profiles, `doc`, `package`, the
tests' `tmp`, a folder per target triple the repository builds): a folder with the tag that holds
anything else at its top (a task's out/, logs, patches or worktrees next to its
CARGO_TARGET_DIR's builds) is no cache folder, and is looked into as a plain one."""
CARGO_TRIPLES = ("x86_64-pc-qnx", "aarch64-unknown-qnx")
"""The target triples the repository builds, each a folder of its own at a target folder's top:
code/tools/qnx/build.sh's two (`--target x86_64-pc-qnx|aarch64-unknown-qnx`, as docs/devices/EDGE.md
and tools/provenance/feature_firewall.py use them). code/.cargo/config.toml names none and there is
no rust-toolchain file: every other build is the host's, in the profile folders."""
CARGO_TRIPLE = re.compile("^(" + "|".join(map(re.escape, CARGO_TRIPLES)) + ")$")
TRIPLE_LAYOUT = frozenset({"CACHEDIR.TAG", "debug", "release"})
"""What a triple's folder holds: its profiles' folders (dev and test build into debug, release and
bench into release; code/Cargo.toml has no other profile) and the tag cargo writes there too."""
TMP_NAMES = (
    "vigil-cloud-tests",                 # code/crates/vigil-cloud/tests/cloud.rs
    "vigil-sitelink-",                   # code/crates/vigil-sitelink/tests/site.rs
    "vigil-uplink-",                     # code/crates/vigil-uplink/tests/protocol.rs
    "vigil-wing-commissioning-",         # code/crates/vigil-wing/tests/commissioning.rs
    "vigil-wing-run-provenance-",        # code/crates/vigil-wing/tests/run_provenance.rs
    "vigil-wing-site-frame-",            # code/crates/vigil-wing/tests/site_frame.rs
    "vigil-wing-site-manifest-bytes-",   # code/crates/vigil-wing/tests/site_manifest_bytes.rs
    "vigil-world-run-inputs-",           # code/crates/vigil-world/tests/run_inputs.rs
    "vigil-world-place-bounds-cli-",     # code/crates/vigil-world/tests/place_bounds_cli.rs (and its -table-)
    "reproducible-outputs-",             # code/crates/vigil-wing/tests/common/mod.rs scratch("reproducible-outputs")
    "checkpoint-resume-",                # code/crates/vigil-wing/tests/common/mod.rs scratch(&format!("checkpoint-resume-{name}"))
    "run-diff-check-",                   # code/crates/vigil-wing/tests/run_diff.rs scratch("run-diff-check")
    "run-diff-bin-",                     # code/crates/vigil-wing/tests/run_diff.rs scratch("run-diff-bin")
)
"""Rule K (1a): what may be at the top of a target folder's tmp/ (cargo's CARGO_TARGET_TMPDIR): a
name one of the repository's own tests makes there (tmp_name_ok: an entry ending in "-" is the
start of the names a test makes with format!, any other the one whole name a test makes). Anything
else (a task's output, or a test that is only in some worktree) makes the folder plain, so it
stays. The self-test reads every CARGO_TARGET_TMPDIR in the checkout's tracked code
(tmp_names_made) and fails when a name it makes is not here as such."""


def tmp_name_ok(name: str) -> bool:
    """A name at tmp/'s top one of the repository's tests makes (TMP_NAMES)."""
    return any(name.startswith(n) if n.endswith("-") else name == n for n in TMP_NAMES)


def tag_problem(d: str) -> str | None:
    """Why the folder `d` is no cache folder (rule K (1a)): its CACHEDIR.TAG is missing, not a
    regular file (never followed) or without the signature ("no tag"), or it holds what cargo does
    not make: at its top (CARGO_LAYOUT, CARGO_TRIPLES), in a triple's folder (TRIPLE_LAYOUT) or at
    tmp/'s top (TMP_NAMES): that entry's path from `d`. None when it is one."""
    try:
        fd = os.open(os.path.join(d, "CACHEDIR.TAG"), os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK)
    except OSError:
        return "no tag"
    try:   # fstat first: a folder is never read (Python's file objects refuse one)
        if not (stat.S_ISREG(os.fstat(fd).st_mode) and os.read(fd, len(CACHEDIR_SIGNATURE)) == CACHEDIR_SIGNATURE):
            return "no tag"
    finally:
        os.close(fd)
    try:
        names = sorted(os.listdir(d))
    except OSError as e:
        return f"(not readable: {e.strerror})"
    for n in names:
        triple = bool(CARGO_TRIPLE.match(n))
        if n not in CARGO_LAYOUT and not triple:
            return n
        if n != "tmp" and not triple:
            continue
        try:   # tmp/ and a triple's folder are looked into: a real folder, never through a symlink
            if not stat.S_ISDIR(os.lstat(os.path.join(d, n)).st_mode):
                return n
            inner = sorted(os.listdir(os.path.join(d, n)))
        except OSError as e:
            return f"(not readable: {n}: {e.strerror})"
        bad = next((x for x in inner if not tmp_name_ok(x)), None) if n == "tmp" else \
            next((x for x in inner if x not in TRIPLE_LAYOUT), None)
        if bad is not None:
            return f"{n}/{bad}"
    return None


def beside_text(extra: str) -> str:
    """What a tag_problem entry is: for tmp/'s, a name no test of the repository makes there."""
    if extra.startswith("tmp/"):
        return f"{extra}, which cargo does not make and no test of the repository makes there (TMP_NAMES)"
    return f"{extra}, which cargo does not make"


_TMP_JOIN = re.compile(r'CARGO_TARGET_TMPDIR"?\)+\s*\.join\(\s*(?:&?format!\(\s*)?"([^"]*)"')
_TMP_VAR = re.compile(r"^\{([A-Za-z_][A-Za-z0-9_]*)\}([^{]*)")


def tmp_names_made(top: str) -> tuple[list[tuple[str, str, bool]], list[str]]:
    """The names the tests in the checkout at `top` make at tmp/'s top: every CARGO_TARGET_TMPDIR in
    its tracked (and untracked, not ignored) *.rs files, outside comments, joined with a literal
    (`.join("name")`, or `.join(format!("name-{}", ..))`: the literal before its first {}). One that
    starts with a helper's argument (`format!("{what}-{}", ..)` in `fn helper(what: ..)`) names what
    each call of that helper passes (`helper("name")`, or `helper(&format!("name-{x}"))`: its
    literal start), in the file, or, for a helper in a tests' common/ folder, in the crate's tests
    that have no helper of that name of their own. A use or a call it cannot read (a name from a
    variable, a call split over lines) is listed, never skipped: the self-test fails on it. So is
    finding none at all (#268): git grep sees no file of a folder git ignores (a copy of the tree
    under the ignored code/target-*/), and fails outside any checkout.
    ([(the name, or its start, where, whether it is the whole name)], [the uses it cannot read])."""
    r = git_bytes(top, "grep", "-n", "-I", "--untracked", "-e", "CARGO_TARGET_TMPDIR", "--", "*.rs")
    if r.returncode not in (0, 1):
        return [], [f"git grep fails in {top}: {git_text(r)}"]
    if not r.stdout.strip():
        return [], [f"not a git checkout, or an ignored folder: git grep finds no CARGO_TARGET_TMPDIR in {top}"]
    names, unread = [], []
    texts: dict[str, list[str]] = {}

    def lines_of(rel: str) -> list[str]:
        if rel not in texts:
            try:
                texts[rel] = Path(top, rel).read_text(errors="replace").splitlines()
            except OSError:
                texts[rel] = []
        return texts[rel]
    for line in r.stdout.decode(errors="replace").splitlines():
        rel, no, text = line.split(":", 2)
        where = f"{rel}:{no}"
        if text.strip().startswith(("//", "/*", "*")):
            continue
        m = _TMP_JOIN.search(text)
        if not m:
            unread.append(f"{where}: no .join(\"name\") or .join(format!(\"name..\")) after it")
            continue
        lit = m.group(1).split("/")[0]
        v = _TMP_VAR.match(lit)
        if not v:
            if lit.split("{")[0]:
                names.append((lit.split("{")[0], where, "{" not in lit))
            else:
                unread.append(f"{where}: its name starts with no literal ({lit!r})")
            continue
        var, rest = v.group(1), v.group(2)
        own = lines_of(rel)[: int(no)]
        fn = next((f.group(1) for f in (re.search(rf"\bfn\s+([A-Za-z_][A-Za-z0-9_]*)\s*\(\s*{var}\s*:", x)
                                        for x in reversed(own)) if f), None)
        if fn is None:
            unread.append(f"{where}: {{{var}}} is no argument of the function it is in")
            continue
        tests = os.path.dirname(rel)
        if os.path.basename(tests) == "common":
            tests = os.path.dirname(tests)
            ls = git_bytes(top, "ls-files", "--cached", "--others", "--exclude-standard", "-z", "--", tests)
            callers = [os.fsdecode(p) for p in ls.stdout.split(b"\0") if p.endswith(b".rs")]
            callers = [c for c in callers if c == rel or not any(re.search(rf"\bfn\s+{fn}\s*\(", x) for x in lines_of(c))]
        else:
            callers = [rel]
        calls = 0
        for c in sorted(callers):
            for i, x in enumerate(lines_of(c)):
                if x.strip().startswith(("//", "/*", "*")):
                    continue
                for m2 in re.finditer(rf"\b{fn}\(", x):
                    if re.search(r"\bfn\s+$", x[: m2.start()]):
                        continue   # the helper's own definition
                    calls += 1
                    a = re.match(r'\s*&?(?:format!\(\s*)?"([^"]*)"', x[m2.end():])
                    if a and a.group(1).split("{")[0]:
                        arg = a.group(1)
                        names.append((arg.split("{")[0] + ("" if "{" in arg else rest), f"{c}:{i + 1}", "{" not in arg and v.end() == len(lit)))
                    else:
                        unread.append(f"{c}:{i + 1}: a call of {fn}() whose name starts with no literal (for {where})")
        if not calls:
            unread.append(f"{where}: no call of {fn}() found")
    return names, unread


def tagged(d: str) -> bool:
    """`d` is a cache folder (rule K (1a)): its CACHEDIR.TAG is a regular file starting with the
    signature, and it holds at its top only what cargo makes (tag_problem)."""
    return tag_problem(d) is None


def cache_tag(d: str, path: str, known: set[str]) -> str | None:
    """The CACHEDIR.TAG that makes the non-registered checkout at `d` cache: in the nearest folder
    strictly above d, up to the top `path`, whose CACHEDIR.TAG is a regular file starting with the
    signature, with no registered worktree's top (`known`) on the way up to it, nor at it. Only a
    checkout whose .git is its own folder; never d's own tag. None when there is none."""
    try:
        if not stat.S_ISDIR(os.lstat(os.path.join(d, ".git")).st_mode):
            return None
    except OSError:
        return None
    a = d
    while a != path:
        a = os.path.dirname(a)
        if a in known or not inside(a, path):
            return None
        if tagged(a):
            return os.path.join(a, "CACHEDIR.TAG")
    return None


# ---- rule K: the tool deletes only what can be rebuilt or is in git -------------------------------

UNITS = ("cache", "worktree", "checkout")
"""What an adopted record may be, and the only folders adopt takes and gc deletes whole: (a) a cache
folder (its CACHEDIR.TAG has the signature: everything in it goes, its checkouts too, decision 2's
limits kept); (b) a registered worktree of the repository whose changes are a commit's or a frozen
patch's (the patch-id rule); (c) a git checkout that is not one, clean, its commits on the
repository's refs. Any other folder (a plain one, or one holding plain files beside units) is never
deleted whole: adopt refuses it and may take its units one by one. A lease's folder is the tool's
own scratch, deleted whole once released or expired; rules (2) and (5) hold in it too."""
UNIT_TEXT = {"cache": "cache: a folder whose CACHEDIR.TAG has the signature", "worktree": "a registered worktree",
             "checkout": "a git checkout that is not a registered worktree"}

BUILD_OUTPUTS = (
    ("web/node_modules", "npm ci, in web/ (a verify's tree has a link to its own node_modules view instead)"),
    ("web/dist", "npm run build, in web/ (tsc -b && vite build)"),
    ("web/.deploy/site", "tools/deploy_web.sh: its staging (the build rsync'd, vercel link)"),
    ("web/.deploy/head", "tools/deploy_web.sh: its git archive of HEAD"),
    ("web/.deploy/shadow", "tools/deploy_web.sh: its shadow build"),
    ("*.tsbuildinfo", "npm run build or npm run typecheck, in web/ (tsc -b)"),
    ("__pycache__", "python3, at the module's next import (its bytecode)"),
)
"""Rule K (2): the ignored files a worktree or checkout may lose with it, each with the command that
makes it again: a path from the checkout's top (it and what is under it), *.NAME (a file of that
name's end anywhere), or a folder name anywhere. Any other ignored file, outside a cache folder,
keeps the checkout and is named. Of web/.deploy only what tools/deploy_web.sh makes again: its
last-deploy.log is a deploy's record, and other builds are kept there (points-dist, ...)."""

NEVER = (
    ("code/target-phasec/r5/ca", "D30's approved read path (phase C r5's, read in place)"),
    ("code/target-phasec/wt-46dc78bc", "D30's approved read path (phase C's worktree, read in place)"),
    ("code/target-coord/tree", "the landing's own checkout"),
)
"""Rule K (5): never a unit, even if one looks like one: these folders (from <repo>) and everything
in them; never a folder holding one. Discovery does not go in, adopt and gc refuse them."""
CITED = re.compile(r"code/target-[A-Za-z0-9._+@=~/-]+")
"""Rule K (6): a path the docs cite (docs/results/perception_v2.md cites a provenance binary in a cargo
folder, code/target-phasec/target-wts-46dc78bc/release/vigil_perception_eval): a unit holding one
is never deleted (Sources.cited)."""
FROZEN_TEXT = "a frozen file (no write bit, a frozen plan or patch)"
"""Rule K (5): a regular file with no write bit (frozen_file) is a frozen plan or patch: a folder
holding one, outside a repository's own .git folder (git's objects are read-only), is never deleted."""


def build_output(rel: str) -> str | None:
    """The BUILD_OUTPUTS entry the path `rel` (from a checkout's top; a folder ends in "/") is, or is
    under; None when none."""
    parts = rel.rstrip("/").split("/")
    for pat, _ in BUILD_OUTPUTS:
        if pat.startswith("*."):
            if not rel.endswith("/") and parts[-1].endswith(pat[1:]):
                return pat
        elif "/" not in pat:
            if pat in parts:
                return pat
        elif rel.rstrip("/") == pat or rel.startswith(pat + "/"):
            return pat
    return None


def ignored_problem(loc: str, ignored: list[bytes]) -> tuple[str | None, list[str]]:
    """Rule K (2) for the checkout at `loc`, its ignored entries (`git status --ignored=matching`, a
    folder that matches a pattern as one entry ending in "/"): each a build output (BUILD_OUTPUTS) or
    in a cache folder (tagged; folders under an ignored one are looked into, never through a
    symlink). (None, what it has of them) or (the first other ignored path, from its top, [])."""
    used: set[str] = set()
    for p in sorted(ignored):
        rel = os.fsdecode(p)
        hit = build_output(rel)
        if hit:
            used.add(hit)
            continue
        if not rel.endswith("/"):
            return rel, []
        stack = [os.path.join(loc, rel.rstrip("/"))]
        while stack:
            d = stack.pop()
            extra = tag_problem(d)
            if extra is None:
                used.add(f"cache {os.path.relpath(d, loc)}/")
                continue
            # A folder with the tag and more than cargo makes is no cache folder: say why with its file.
            beside = (f" ({os.path.relpath(d, loc)}/ has a CACHEDIR.TAG, but also {beside_text(extra)})"
                      if extra != "no tag" and not extra.startswith("(") else "")
            try:
                with os.scandir(d) as it:
                    entries = sorted(it, key=lambda e: e.name)
            except OSError as e:
                return f"{os.path.relpath(d, loc)}/ (not readable: {e.strerror})", []
            sub = []
            for e in entries:
                is_dir = e.is_dir(follow_symlinks=False)
                r = os.path.relpath(e.path, loc) + ("/" if is_dir else "")
                hit = build_output(r)
                if hit:
                    used.add(hit)
                elif is_dir:
                    sub.append(e.path)
                else:
                    return r + beside, []
            stack.extend(reversed(sub))
    return None, sorted(used)


def never_problem(ctx: Ctx, path: str) -> str | None:
    """Rule K (5): `path` is, is in, or holds a NEVER folder."""
    for rel, why in NEVER:
        p = os.path.join(ctx.repo, rel)
        if inside(path, p):
            return f"never a unit: {p} is {why}"
        if inside(p, path):
            return f"never a unit: it holds {p}, {why}"
    return None


def unit_kind(path: str, regs: set[str]) -> tuple[str | None, str]:
    """(the rule K unit the folder at `path` is, "") or (None, why it is no unit and not looked
    into: a .git that is neither a folder nor a registered worktree's), or (None, "") for a plain
    folder. A registered worktree is never cache, nor is a checkout that holds the tag itself."""
    if path in regs:
        return "worktree", ""
    try:
        st = os.lstat(os.path.join(path, ".git"))
    except FileNotFoundError:
        st = None
    except OSError as e:
        return None, f"its .git cannot be read ({e.strerror})"
    if st is not None:
        if stat.S_ISDIR(st.st_mode):
            return "checkout", ""
        return None, ("its .git is not a folder and no registered worktree of the repository is here (a worktree "
                      "or submodule of another repository): not this repository's to judge")
    return ("cache", "") if tagged(path) else (None, "")


@dataclass
class Found:
    """What discovery found under the folders it walked."""
    units: list[list] = field(default_factory=list)      # [path, kind, the unit it is in (index) or None, a frozen file in it]
    skipped: list[tuple[str, str, bool]] = field(default_factory=list)   # (path, why, whether status lists it)
    beside: dict[str, list] = field(default_factory=dict)   # walked top -> [files, bytes, first] outside every unit
    impure: list[tuple[str, str]] = field(default_factory=list)   # (a folder with the tag that is no cache folder, what else it holds)


def discover(ctx: Ctx, tops: list[str], trees: list[Tree], recorded: dict[str, str]) -> Found:
    """Rule K (4): the units under each of `tops`, outer ones first, never following a symlink nor
    crossing into another filesystem: a cache folder is not looked into (it goes whole or stays); a
    worktree or checkout is (its units are judged on their own when it stays), not its .git folder.
    Left out, and not looked into: the scratch root, a record's folder (`recorded`), a NEVER folder
    and a .git that is not this repository's. Each frozen file it sees marks every unit it is in.
    The files outside every unit are counted per top: they always stay."""
    regs = {tr.path for tr in trees}
    found = Found()
    seen: set[tuple[int, int]] = set()
    for top in tops:
        tally = found.beside.setdefault(top, [0, 0, ""])
        stack: list[tuple[str, int | None]] = [(top, None)]
        while stack:
            d, parent = stack.pop()
            if inside(d, ctx.root):
                found.skipped.append((d, "the scratch root: its leases are gc's own", False))
                continue
            if d in recorded:
                found.skipped.append((d, f"a record of this tool already ({recorded[d]})", False))
                continue
            never = never_problem(ctx, d)
            if never and not never.startswith("never a unit: it holds "):
                found.skipped.append((d, never, False))
                continue
            kind, why = unit_kind(d, regs)
            if why:
                found.skipped.append((d, why, True))
                continue
            if not kind:
                extra = tag_problem(d)
                if extra != "no tag":
                    found.impure.append((d, extra))
            if kind:
                found.units.append([d, kind, parent, ""])
                if kind == "cache":
                    continue
                parent = len(found.units) - 1
            try:
                dev = os.lstat(d).st_dev
                with os.scandir(d) as it:
                    entries = sorted(it, key=lambda e: e.name)
            except OSError as e:
                found.skipped.append((d, f"not readable ({e.strerror})", True))
                continue
            sub = []
            for e in entries:
                try:
                    st = e.stat(follow_symlinks=False)
                except OSError:
                    continue
                if stat.S_ISDIR(st.st_mode):
                    if kind == "checkout" and e.name == ".git":
                        continue
                    if st.st_dev != dev:
                        found.skipped.append((e.path, "another filesystem is mounted here", True))
                    else:
                        sub.append(e.path)
                    continue
                if frozen_file(st):
                    u = parent
                    while u is not None:
                        found.units[u][3] = found.units[u][3] or e.path
                        u = found.units[u][2]
                if parent is None and (st.st_nlink == 1 or (st.st_dev, st.st_ino) not in seen):
                    seen.add((st.st_dev, st.st_ino))
                    tally[0] += 1
                    tally[1] += st.st_blocks * 512
                    tally[2] = tally[2] or e.path
            stack.extend((s, parent) for s in reversed(sub))
    return found


def cited_problem(sources: Sources, path: str) -> str | None:
    """Rule K (6): a unit that holds a path HEAD's docs cite stays."""
    hit = sources.cited(path)
    return f"never a unit: it holds {hit[0]}, cited in {hit[1]} at HEAD (the docs' evidence)" if hit else None


def users_problem(path: str, procs: Procs, moved_from: str | None = None) -> str | None:
    """A live process's cwd, root, exe, open file, mapping or CARGO_TARGET_DIR inside the folder, or
    a mount point. In the trash, a CARGO_TARGET_DIR still names the path the folder had."""
    users = procs.users(path) + ([u for u in procs.users(moved_from) if u[2] == "CARGO_TARGET_DIR"] if moved_from else [])
    if users:
        pid, comm, how, p = users[0]
        more = f" (and {len(users) - 1} more)" if len(users) > 1 else ""
        return f"in use: pid {pid} ({comm}) {how} {p}{more}"
    mounts = procs.mounts_in(path)
    if mounts:
        return f"a mount point is inside it: {mounts[0]}"
    return None


def around_problem(ctx: Ctx, path: str, procs: Procs) -> str | None:
    """The folder at `path` (where it was adopted or leased) stays while a kernel lock (/proc/locks:
    flock, POSIX and OFD locks) is held on a folder around it, or on a file directly in one: up to
    its <repo>/code/target-<name> folder for an adopted unit (a verify's lock beside its build/ and
    tree/, a run's lock in the export around them), up to the scratch root for a lease (a verify
    slot's: verify_slot.sh's .bin.lock there). Only the kernel's table: gc takes no lock of its own
    on a file outside the folder (a verify's `flock -n` must never find it busy), and its own
    (.leases/) are in no folder around a lease."""
    code = os.path.join(ctx.repo, "code")
    if inside(path, ctx.root) and path != ctx.root:
        top = ctx.root
    elif inside(path, code) and path != code:
        top = os.path.join(code, path[len(code) + 1:].split("/")[0])
    else:
        return None
    a = path
    while a != top:
        a = os.path.dirname(a)
        if a not in procs.around:
            hit = None
            try:
                st = os.lstat(a)
                if lock_key(st) in procs.locks:
                    hit = f"{a} (pid {', '.join(map(str, procs.locks[lock_key(st)]))})"
                with os.scandir(a) as it:
                    for e in sorted(it, key=lambda e: e.name):
                        if hit:
                            break
                        est = e.stat(follow_symlinks=False)
                        if not stat.S_ISDIR(est.st_mode) and lock_key(est) in procs.locks:
                            hit = f"{e.path} (pid {', '.join(map(str, procs.locks[lock_key(est)]))})"
            except OSError as e:
                hit = f"{a}: not readable ({e.strerror}), so its locks cannot be seen"
            procs.around[a] = hit
        if procs.around[a]:
            return f"a lock is held around it: {procs.around[a]}"
    return None


def docker_problem(path: str, procs: Procs, moved_from: str | None = None) -> str | None:
    """A running container's mount source inside the folder or around it. Docker says a source as it
    was given (the path before gc moved the folder to the trash): both paths count."""
    if procs.docker is None:
        return procs.docker_note
    for src in procs.docker:
        for p in dict.fromkeys(x for x in (moved_from, path) if x):
            if inside(src, p):
                return f"a running container's mount source is inside it: {src}"
            if inside(p, src):
                return f"it is under a running container's mount source {src}"
    return None


def walk_problem(w: Walk, hold: str | None, procs: Procs) -> str | None:
    if w.held:
        f, pids = w.held[0]
        return f"a lock is held on {f} (pid {', '.join(map(str, pids))})"
    for f in w.lockfiles:
        if not flock_free(f):
            return f"lock held: {f} (flock)"
    for f in w.pidfiles:
        live = live_pid(f)
        if live:
            return f"its pid file {f} names a live process: pid {live[0]} ({live[1]})"
    if hold:
        with contextlib.suppress(OSError):
            pids = procs.locks.get(lock_key(os.lstat(hold)))
            if pids:
                return f"its lease is held by pid {', '.join(map(str, pids))}"
        if not flock_free(hold):
            return "its lease is held (flock on its hold file)"
    if w.frozen:
        return f"it holds {FROZEN_TEXT}: {w.frozen[0]}: never deleted"
    if w.mounts:
        return f"another filesystem is inside it: {w.mounts[0]}"
    if w.unreadable:
        return f"{len(w.unreadable)} entr(y/ies) not readable, e.g. {w.unreadable[0]}"
    if w.unwritable:
        return f"{len(w.unwritable)} folder(s) not writable, e.g. {w.unwritable[0]}"
    return None


@dataclass
class Verdict:
    rec: dict
    action: str          # delete, keep, held (the quiet time), refuse, gone
    reason: str
    size: int = 0
    since: float = 0.0   # when the lease ended (gc's order)
    log: bool = False    # the refusal goes to gc.log
    proof: str = ""      # where the changes of its worktrees and checkouts exist (gc.log, the dry-run)
    proofs: list = field(default_factory=list)


def full_check(ctx: Ctx, rec: dict, path: str, now: float, procs: Procs, trees: list[Tree], sources: Sources,
               moved_from: str | None = None, top_ctime: float | None = None) -> Verdict:
    """(c), (d) and (e) on the folder at `path` (the record's own, or its trash path): ok is "delete".
    A folder gc began to delete (rm_started: judged in full before, half deleted since) is judged on
    what can still stop its deletion, (c) and its identity, not on what the deletion itself changed
    (its worktrees, its checkouts, its mtimes)."""
    resuming = bool(rec.get("rm_started")) and moved_from is not None
    p = path_problem(path)
    if p == "gone":
        return Verdict(rec, "gone", "already gone")
    if p:
        return Verdict(rec, "refuse", p)
    st = os.lstat(path)
    if (st.st_dev, st.st_ino) != (rec["dev"], rec["ino"]):
        return Verdict(rec, "refuse", "not the folder the record was made for (its device or inode changed)")
    unit = rec.get("unit") if rec.get("kind") == "adopted" else None
    if rec.get("kind") == "adopted" and not resuming:   # rule K (1): still the unit it was adopted as
        if unit not in UNITS:
            return Verdict(rec, "refuse", "adopted as no rule K unit (cache, worktree or checkout): kept", log=True)
        extra = tag_problem(path) if unit == "cache" else None
        if extra:
            return Verdict(rec, "refuse", "no longer a cache folder: " + ("its CACHEDIR.TAG is gone or without the signature"
                           if extra == "no tag" else f"it holds {beside_text(extra)}"), log=True)
        if unit == "checkout" and unit_kind(path, set())[0] != "checkout":
            return Verdict(rec, "refuse", "no longer a git checkout: its .git folder is gone", log=True)
        cited = cited_problem(sources, rec["path"])
        if cited:
            return Verdict(rec, "refuse", cited, log=True)
    wt, _, logit, proofs = (None, 0, False, []) if resuming else worktree_problem(ctx, path, trees, moved_from, sources,
                                                                                  top=unit == "worktree")
    if wt:
        return Verdict(rec, "refuse", wt, log=logit)
    u = users_problem(path, procs, moved_from) or around_problem(ctx, rec["path"], procs) or docker_problem(path, procs, moved_from)
    if u:
        return Verdict(rec, "refuse", u)
    w = walk(path, procs.locks, top_ctime)
    problem = walk_problem(w, ctx.hold_file(rec["owner"], rec["id"]), procs)
    if problem is None and not resuming:
        problem, nested = gitdir_problem(w, path, trees, sources, moved_from)
        proofs = proofs + nested
    if problem:
        return Verdict(rec, "refuse", problem, w.size, log=problem.startswith("it holds a git checkout"))
    if (w.dev, w.ino) != (rec["dev"], rec["ino"]):
        return Verdict(rec, "refuse", "not the folder the record was made for (its device or inode changed during the walk)")
    q = None if resuming else quiet_hours(rec)
    if q is not None and now - w.newest < q * 3600:
        return Verdict(rec, "held", f"written {fmt_age(now - w.newest)} ago ({w.newest_path}), under its "
                                    f"quiet time of {q:g} h: kept for a later gc", w.size)
    return Verdict(rec, "delete", lease_state(rec, now)[1], w.size, since_of(rec),
                   proof="; ".join(proof_text(x) for x in proofs), proofs=proofs)


def trash_problem(ctx: Ctx, rec: dict) -> str | None:
    """Whether a record's two places are this tool's to move a folder between: its trash path a real
    folder directly in <root>/.trash (no symlink in any part of either), its path in its area with a
    real parent. gc judges, and puts back, nothing else."""
    t = rec.get("trash")
    if not isinstance(t, str) or not os.path.isabs(t) or os.path.normpath(t) != t:
        return f"its trash path {t!r} is not an absolute, normal path"
    if t == ctx.trash or os.path.dirname(t) != ctx.trash:
        return f"its trash path {t} is not directly in {ctx.trash}"
    for p in (ctx.trash, t):
        why = path_problem(p)
        if why:
            return f"its trash path: {p}: {why}"
    area = area_problem(ctx, rec)
    if area:
        return area
    parent = path_problem(os.path.dirname(rec["path"]))
    if parent:
        return f"the folder its path {rec['path']} is in: {parent}"
    return None


def judge(ctx: Ctx, rec: dict, now: float, procs: Procs, trees: list[Tree], sources: Sources) -> Verdict:
    """Whether gc may delete `rec`'s folder now: (a) to (e), in that order."""
    bad = record_problem(ctx, rec)
    if bad:
        return Verdict(rec, "refuse", f"no lease record made by this tool: {bad}")
    state, _ = lease_state(rec, now)
    if state == "active":
        return Verdict(rec, "keep", f"active, not expired (expires in {fmt_age(rec['expires'] - now)})")
    if state == "permanent":
        return Verdict(rec, "keep", "permanent, not released")
    area = area_problem(ctx, rec)
    if area:
        return Verdict(rec, "refuse", area)
    if state in IN_TRASH:
        bad = trash_problem(ctx, rec)
        if bad and bad.endswith(": gone") and os.path.dirname(rec["trash"]) == ctx.trash:
            return Verdict(rec, "gone", "already gone")
        if bad:
            return Verdict(rec, "refuse", bad, log=True)
        return full_check(ctx, rec, rec["trash"], now, procs, trees, sources, moved_from=rec["path"], top_ctime=rec.get("top_ctime"))
    return full_check(ctx, rec, rec["path"], now, procs, trees, sources)


def rmtree(path: str, deadline: float | None = None) -> tuple[list[str], bool]:
    """Delete the folder at `path`: its top entries one by one, with a time check between them, then
    itself; never through a symlink. (errors, done); not done when `deadline` (mono()) passed first."""
    if not shutil.rmtree.avoids_symlink_attacks:
        raise Refused("this platform's shutil.rmtree can follow symlinks: nothing is deleted")
    errors: list[str] = []

    def onexc(func, p, exc):
        errors.append(f"{p}: {exc}")
    for name in sorted(os.listdir(path)):
        if deadline is not None and mono() > deadline:
            return errors, False
        hook("rmtree_entry", path, name)
        p = os.path.join(path, name)
        try:
            st = os.lstat(p)
        except FileNotFoundError:
            continue
        if stat.S_ISDIR(st.st_mode):
            if sys.version_info >= (3, 12):
                shutil.rmtree(p, onexc=onexc)
            else:
                shutil.rmtree(p, onerror=lambda f, q, ei: errors.append(f"{q}: {ei[1]}"))
        else:
            try:
                os.unlink(p)
            except OSError as e:
                errors.append(f"{p}: {e}")
    if not errors:
        try:
            os.rmdir(path)
        except OSError as e:
            errors.append(f"{path}: {e}")
    return errors, True


def log_gc(ctx: Ctx, action: str, rec: dict, size: int | None, reason: str) -> None:
    """One line of <root>/gc.log: time, action, path, size in bytes (- unknown), owner, purpose, reason."""
    fields = [utc(clock()), action, str(rec.get("path", "?")), "-" if size is None else str(size),
              str(rec.get("owner", "?")), str(rec.get("purpose", "")), reason]
    os.makedirs(ctx.root, exist_ok=True)
    with open(ctx.gc_log, "a") as f:
        f.write("\t".join(re.sub(r"[\t\n]", " ", x) for x in fields) + "\n")


def note_refusal(ctx: Ctx, rec: dict, reason: str) -> None:
    """A refusal that goes to gc.log, once per reason (the record remembers the last one logged)."""
    with registry_lock(ctx):
        try:
            current = read_record(rec["_file"])
        except (OSError, ValueError):
            return
        current["refused_at"] = clock()
        if current.get("refusal_logged") == reason:
            write_record(ctx, current)
            return
        current["refusal_logged"] = reason
        write_record(ctx, current)
    log_gc(ctx, "refused", rec, None, reason)


SAME = ("state", "expires", "released", "trash", "path", "dev", "ino")


def put_back(ctx: Ctx, rec: dict, why: str, size: int) -> tuple[str, str]:
    """A folder in the trash that may not be deleted (`why`): renamed back where it was (never over
    anything), its record as it was before the move; when it cannot be, it stays in the trash,
    held-in-trash, said loudly. ("kept" | "held-in-trash", text). Nothing moves unless the record (as
    it is now) passes trash_problem: else refused, logged, the record as it is. A folder gc began to
    delete (rm_started) is never put back half deleted: it stays in the trash, and a later gc,
    judging it again in full, finishes it."""
    refused = ""
    with registry_lock(ctx):
        try:
            current = read_record(rec["_file"])
        except FileNotFoundError:
            return "kept", why + "; its record vanished meanwhile (the folder stays in the trash, unnamed)"
        if current.get("trash") != rec.get("trash") or current.get("path") != rec.get("path"):
            return "kept", f"{why}; its record changed meanwhile: not put back"
        if current.get("rm_started"):
            return "kept", (f"{why}; it is half deleted: kept in the trash at {current['trash']}, never put back "
                            "(a later gc judges it again in full and finishes it)")
        refused = trash_problem(ctx, current) or ""
        if not refused:
            try:
                hook("before_put_back", rec)
                rename_noreplace(current["trash"], current["path"])
            except OSError as e:
                first = current.get("state") != "held-in-trash"
                current.update(state="held-in-trash", held_reason=why,
                               put_back_error=f"{e.strerror or e} ({errno.errorcode.get(e.errno, e.errno)})")
                write_record(ctx, current)
                rec.update(current)
                text = (f"{why}; could not be put back to {rec['path']}: {current['put_back_error']}: "
                        f"HELD IN THE TRASH at {rec['trash']} (status shows it; the next gc judges it again in full)")
                if first:
                    log_gc(ctx, "held-in-trash", rec, size, text)
                print(f"scratch: HELD IN TRASH: {rec['trash']} (from {rec['path']}): {text}", file=sys.stderr)
                return "held-in-trash", text
            restored = {k: v for k, v in current.items()
                        if k not in ("trash", "deleting_reason", "top_ctime", "moved", "held_reason", "put_back_error", "before_state")}
            restored["state"] = current.get("before_state") or "released"
            write_record(ctx, restored)
    if refused:
        note_refusal(ctx, rec, refused)   # judge() refuses it for the same reason: one gc.log line
        return "kept", f"{why}; not put back: {refused} (nothing moved; the record as it is)"
    log_gc(ctx, "put-back", rec, size, why)
    return "kept", why + " (put back where it was)" + release_trees(ctx, rec)


def fresh_sources(ctx: Ctx) -> Sources:
    recs = load_records(ctx)
    return Sources(ctx, [r.get("path") for r in recs] + [r.get("trash") for r in recs])


def delete(ctx: Ctx, v: Verdict, deadline: float | None = None) -> tuple[str, str, int]:
    """Delete a folder gc judged deletable (that judgement only picked it): under the registry lock,
    read its record again, look at /proc and docker afresh, check its device and inode, rename it
    into the trash and check them there; then judge it again in full in the trash (a fresh look at
    /proc, docker, the worktrees and the sources), and delete it, or put it back. (outcome, text,
    size); outcome is deleted, kept, refused, gone or held-in-trash. A record or folder gone meanwhile
    is "gone". Past `deadline` (mono()) the deletion stops between two top entries: the record stays
    "deleting" and a later gc resumes it."""
    rec = v.rec
    hook("before_delete", rec)
    with registry_lock(ctx):
        try:
            current = read_record(rec["_file"])
        except FileNotFoundError:
            log_gc(ctx, "gone", rec, None, "its record vanished during gc (another gc, or a with's cleanup, took it)")
            return "gone", "its record vanished during gc (another gc, or a with's cleanup, took it)", 0
        if any(current.get(k) != rec.get(k) for k in SAME):
            return "kept", "its lease changed during gc (renewed?): kept", 0
        if rec["state"] not in IN_TRASH:
            src = rec["path"]
            hook("before_rename", rec)
            pre = look()
            u = users_problem(src, pre) or around_problem(ctx, src, pre) or docker_problem(src, pre)
            if u:
                return "refused", f"{u} (seen just before the move to the trash: not moved)", 0
            try:
                st = os.lstat(src)
            except FileNotFoundError:
                drop_record(ctx, rec)
                log_gc(ctx, "gone", rec, None, "its folder vanished during gc; record dropped")
                return "gone", "its folder vanished during gc; record dropped", 0
            if (st.st_dev, st.st_ino) != (rec["dev"], rec["ino"]) or not stat.S_ISDIR(st.st_mode):
                return "refused", "its folder was replaced before the move to the trash (device or inode changed)", 0
            os.makedirs(ctx.trash, exist_ok=True)
            dst = os.path.join(ctx.trash, f"{rec['owner']}.{rec['id']}.{int(clock())}.{secrets.token_hex(3)}")
            locked, why = lock_inside(ctx, src, dst)   # its worktrees keep their registrations while it is there
            if why:
                return "refused", f"{why} (seen just before the move to the trash: not moved)", 0
            hook("at_rename", rec, dst)
            try:
                rename_noreplace(src, dst)
            except FileNotFoundError:
                unlock_all(ctx, locked)
                drop_record(ctx, rec)
                log_gc(ctx, "gone", rec, None, "its folder vanished during gc; record dropped")
                return "gone", "its folder vanished during gc; record dropped", 0
            except NoAtomicRename as e:
                unlock_all(ctx, locked)
                return "refused", f"not deleted: {e.strerror}", 0
            except OSError as e:
                unlock_all(ctx, locked)
                return "refused", f"could not move it into the trash: {e}", 0
            hook("after_rename", rec, dst)
            try:
                st2 = os.lstat(dst)
            except FileNotFoundError:
                unlock_all(ctx, locked)
                drop_record(ctx, rec)
                log_gc(ctx, "gone", rec, None, "it vanished from the trash as it moved there; record dropped")
                return "gone", "it vanished from the trash as it moved there; record dropped", 0
            if (st2.st_dev, st2.st_ino) != (rec["dev"], rec["ino"]):
                try:
                    rename_noreplace(dst, src)
                    unlock_all(ctx, locked)
                    return "refused", "what reached the trash was not the folder the record was made for: put back", 0
                except OSError as e:
                    current.update(state="held-in-trash", trash=dst, before_state=current["state"], moved=clock(),
                                   top_ctime=st.st_ctime, held_reason="not the folder the record was made for, in the trash",
                                   put_back_error=str(e))
                    write_record(ctx, current)
                    rec.update(current)
                    log_gc(ctx, "held-in-trash", rec, None, f"not the folder the record was made for reached the trash; could not be put back: {e}")
                    return "held-in-trash", f"not the folder the record was made for reached the trash, and could not be put back ({e}): HELD IN THE TRASH at {dst}", 0
            current.update(state="deleting", trash=dst, before_state=current["state"], deleting_reason=v.reason,
                           top_ctime=st.st_ctime, moved=clock())
            write_record(ctx, current)
            current["_file"] = rec["_file"]
            rec.clear()
            rec.update(current)
    hook("after_move", rec)
    again = full_check(ctx, rec, rec["trash"], clock(), look(), worktrees(ctx), fresh_sources(ctx), moved_from=rec["path"],
                       top_ctime=rec.get("top_ctime"))
    if again.action == "gone":
        with registry_lock(ctx):
            drop_record(ctx, rec)
        log_gc(ctx, "gone", rec, None, "it vanished from the trash; record dropped")
        return "gone", "it vanished from the trash; record dropped" + release_trees(ctx, rec), 0
    if again.action != "delete":
        if again.log:
            note_refusal(ctx, rec, again.reason)
        outcome, text = put_back(ctx, rec, again.reason + " (seen in the trash)", again.size)
        return outcome, text, again.size
    with registry_lock(ctx):
        try:
            current = read_record(rec["_file"])
        except FileNotFoundError:
            return "kept", f"its record vanished before the deletion (the folder stays in the trash at {rec['trash']}, unnamed)", 0
        if not current.get("rm_started"):
            current["rm_started"] = clock()
            write_record(ctx, current)
        rec["rm_started"] = current["rm_started"]
    errors, done = rmtree(rec["trash"], deadline)
    if not done:
        return "kept", (f"--max-seconds passed during its deletion: stopped between two of its entries ({rec['trash']} "
                        "stays deleting; the next gc resumes it, never puts it back)"), again.size
    if errors:
        return "kept", (f"{len(errors)} entr(y/ies) could not be deleted, e.g. {errors[0]} (left in {rec['trash']}, "
                        "deleting; the next gc resumes it, never puts it back)"), again.size
    reason = (rec.get("deleting_reason") or v.reason) + (f"; {again.proof}" if again.proof else "")
    log_gc(ctx, "deleted", rec, again.size, reason)
    with registry_lock(ctx):
        drop_record(ctx, rec)
    return "deleted", reason + release_trees(ctx, rec), again.size   # its worktrees' registrations end with it


def lock_inside(ctx: Ctx, src: str, dst: str) -> tuple[list[str], str | None]:
    """Before the folder at `src` moves to the trash at `dst`: each registered worktree inside it
    locked (TRASH_LOCK naming `dst`), so that no prune drops its registration while it is there.
    (the paths locked, None) or ([], why not: a lock of someone's own, or one that failed; what it
    locked is unlocked again)."""
    done: list[str] = []
    try:
        trees = worktrees(ctx)
    except Refused as e:
        return [], str(e)
    for tr in trees:
        if not inside(tr.path, src):
            continue
        why = f"it holds a locked worktree {tr.path}" if tr.locked else None
        err = None if why else wt_lock(ctx, tr.path, trash_lock(dst))
        if why or err:
            unlock_all(ctx, done)
            return [], why or f"its worktree {tr.path} could not be locked ({err})"
        done.append(tr.path)
    return done, None


def unlock_all(ctx: Ctx, paths: list[str]) -> list[str]:
    """`git worktree unlock` on each of `paths`: the errors (a lock left is released by the next prune)."""
    return [f"{p}: {e}" for p in paths for e in [wt_unlock(ctx, p)] if e]


def release_trees(ctx: Ctx, rec: dict) -> str:
    """Once `rec`'s record has ended (its folder deleted, put back, or gone from the trash): when a
    registration still has its TRASH_LOCK, the prune at once (which unlocks it, and prunes it when
    its folder is gone). The prune's line, or ""."""
    t = rec.get("trash")
    try:
        mine = isinstance(t, str) and any(tr.locked and tr.lock_reason == trash_lock(t) for tr in worktrees(ctx))
    except Refused as e:
        return f"; {e}"
    return f"; its worktrees: {prune(ctx, False)}" if mine else ""


def prune(ctx: Ctx, dry_run: bool) -> str:
    """`git worktree prune`, such that no deleted worktree stays registered past its record's end and
    nothing that only a registration holds is dropped with it. First, each registration inside a
    folder a record has in the trash (deleting, or held there; a malformed record holds nothing) is
    locked again where it is not (TRASH_LOCK: the folder may still go back, and a prune would drop
    its HEAD, its index and its HEAD's log); a TRASH_LOCK whose trash path is gone and that no
    record has in the trash (its record ended: deleted, or put back) is unlocked; an AROUND_LOCK
    left by a gc that stopped in its prune is unlocked once its process is gone; and each prunable
    registration that holds what nothing else keeps (prune_loss: its HEAD, or a commit its HEAD's
    log or ORIG_HEAD names, on no ref; a loose ref in its admin dir's refs/, at any depth; a merge,
    cherry-pick, revert, rebase or bisect in progress: MERGE_HEAD, CHERRY_PICK_HEAD, REVERT_HEAD,
    rebase-merge/, rebase-apply/, BISECT_LOG or any BISECT_* file, by existence alone; not
    AUTO_MERGE, which names a tree and stays after finished operations too) is locked around the
    prune (AROUND_LOCK, naming this process; none when its start time cannot be read, and then no
    prune runs) and unlocked after it, judged on
    the registrations as they are once the locks above are let go (git lists a locked one as never
    prunable); the line names each, with what was found. So gc never prunes one; no lock stays
    between prunes, and a person lets it go by removing what it holds, or the registration. When
    one of those locks fails there is no prune, nor while a path is registered twice (two admin
    dirs in worktrees/ name it, admin_dirs: git could prune either). What a prune still drops with
    a registration it removes: its index, and its config.worktree (it holds no commit). Every prune
    holds the repository's prune lock (PRUNE_LOCK in git's common dir, for up to PRUNE_WAIT seconds,
    else skipped and said; one that cannot be opened, a symlink say, is skipped and said too), so no
    two of this tool's prunes overlap, whatever their scratch roots.
    A `git worktree prune` someone runs by hand is outside the tool: between two of gc's prunes it
    drops such a registration, and what it holds. A dry run changes nothing (and takes no lock),
    and counts what the prune would remove."""
    if dry_run:
        return _prune(ctx, True)
    with contextlib.ExitStack() as stack:
        try:
            lock = os.path.join(common_dir(ctx), PRUNE_LOCK)
            mine = stack.enter_context(try_flock(lock, PRUNE_WAIT))
        except Refused as e:   # no common dir, or a lock file that cannot be opened (a symlink, say)
            return f"git worktree prune skipped: {e}"
        if not mine:
            return f"git worktree prune skipped: another prune holds {lock} (waited {PRUNE_WAIT:g} s; the next gc prunes)"
        return _prune(ctx, False)


ADMIN_HELD = ("MERGE_HEAD", "CHERRY_PICK_HEAD", "REVERT_HEAD", "rebase-merge", "rebase-apply")
"""What in a registration's admin dir (its folder in worktrees/) a merge, cherry-pick, revert or
rebase in progress keeps; with any BISECT_* file (BISECT_LOG, a bisect's) and any loose ref under refs/
(admin_holds). Not AUTO_MERGE: git leaves it after finished operations too, and it names a tree; an
operation that leaves a commit only in the admin dir also leaves one of these."""


def admin_holds(admin: str) -> str | None:
    """What the admin dir `admin` holds that a prune would drop and nothing else keeps, by existence
    alone (nothing is parsed): a loose ref under refs/ at any depth (refs/worktree/*, refs/bisect/*),
    an ADMIN_HELD name or any BISECT_* file. Its path from `admin`, or None. (config.worktree holds
    no commit: it does not count.)"""
    for d, dirs, files in os.walk(os.path.join(admin, "refs")):
        if files:
            return os.path.relpath(os.path.join(d, min(files)), admin)
        dirs.sort()
    with contextlib.suppress(OSError):
        return next((n for n in sorted(os.listdir(admin)) if n in ADMIN_HELD or n.startswith("BISECT_")), None)
    return None


def prune_loss(ctx: Ctx, tr: Tree, known: dict[str, bool]) -> str | None:
    """What a prune of the registration `tr` would drop that nothing else keeps: its HEAD on no ref,
    what its admin dir holds (admin_holds), or a commit its HEAD's log or ORIG_HEAD there names on
    no ref (reflog_commits); also when no one admin dir names it (none of that can be read). None
    when nothing. `known`: on_ref's answers so far."""
    def kept(sha: str) -> bool:
        if sha not in known:
            known[sha] = on_ref(ctx, sha)
        return known[sha]
    if not tr.branch and not kept(tr.head):
        return f"its HEAD {tr.head[:12] or '?'} is on no ref"
    if not tr.admin:
        return "no one admin dir in worktrees/ names it, so what it holds cannot be read"
    held = admin_holds(tr.admin)
    if held:
        return f"its admin dir holds {held}"
    for sha, where in reflog_commits(tr.admin):
        if not kept(sha):
            return f"its {where} names {sha[:12]}, a commit on no ref"
    return None


def _prune(ctx: Ctx, dry_run: bool) -> str:
    recs = load_records(ctx) if os.path.isdir(ctx.registry) else []
    held = {r["trash"]: r["path"] for r in recs if r.get("state") in IN_TRASH and record_problem(ctx, r) is None}
    try:
        trees = worktrees(ctx)
        twice = sorted(p for p, d in admin_dirs(ctx).items() if not d)
    except Refused as e:
        return f"git worktree prune skipped: {e}"
    if twice:
        return (f"git worktree prune skipped: {twice[0]} is registered twice (two admin dirs in worktrees/ name it; "
                f"{len(twice)} such path(s)): git could prune either, so nothing is locked, unlocked or pruned")
    kept: list[Tree] = []      # inside a folder a record has in the trash
    freed: list[Tree] = []     # TRASH_LOCKs whose record ended
    unlocked: list[Tree] = []  # those, and AROUND_LOCKs left
    around: list[Tree] = []    # locked around the prune
    losses: list[str] = []     # what each of those holds (prune_loss)
    failed: list[str] = []     # a lock that failed: no prune
    notes: list[str] = []      # an unlock that failed: that registration stays as it is
    for tr in trees:
        under = next((t for t, p in held.items() if inside(tr.path, p)), None)
        if under is not None:
            kept.append(tr)
            if not tr.locked and not dry_run:
                err = wt_lock(ctx, tr.path, trash_lock(under))
                if err:
                    failed.append(f"{tr.path} (in the trash at {under}): {err}")
            tr.locked = True
            continue
        left = around_left(tr.lock_reason) if tr.locked else None
        if left is False:
            notes.append(f"{tr.path} stays locked: the process that locked it around a prune "
                         f"({tr.lock_reason[len(AROUND_LOCK):]}) still runs")
        if tr.locked and (left or (tr.lock_reason.startswith(TRASH_LOCK)
                          and tr.lock_reason[len(TRASH_LOCK):] not in held
                          and not os.path.lexists(tr.lock_reason[len(TRASH_LOCK):]))):
            err = None if dry_run else wt_unlock(ctx, tr.path)
            if err:
                notes.append(f"{tr.path} stays locked: {err}")
                continue
            unlocked.append(tr)
            if not left:
                freed.append(tr)
    if unlocked and not dry_run and not failed:   # as they are now: what git can prune of them
        try:
            now = {x.path: x for x in worktrees(ctx)}
        except Refused as e:
            return f"git worktree prune skipped: {e}"
        trees = [now.get(x.path, x) for x in trees]
        unlocked = [now.get(x.path, x) for x in unlocked]
    for x in unlocked:   # (a dry run: as they would be, a registration whose .git is gone prunable)
        x.locked, x.prunable = False, x.prunable or not os.path.lexists(os.path.join(x.path, ".git"))
    known: dict[str, bool] = {}
    for tr in trees:
        loss = prune_loss(ctx, tr, known) if not failed and tr.prunable and not tr.locked else None
        if loss:
            err = None
            if not dry_run:
                reason = around_lock()
                err = (wt_lock(ctx, tr.path, reason) if reason else
                       f"this process's start time cannot be read ({PROC}/{os.getpid()}/stat), so no lock can name it")
            if err:
                failed.append(f"{tr.path} ({loss}): {err}")
            else:
                around.append(tr)
                losses.append(f"{tr.path}: {loss}")
    r = None
    if not failed:
        cmd = ["git", "-C", ctx.repo, "worktree", "prune", "--verbose"] + (["--dry-run"] if dry_run else [])
        r = subprocess.run(cmd, env=git_env(), capture_output=True, text=True)
    if not dry_run:
        notes += [f"{e} (its lock around the prune stays; the next gc releases it)" for e in unlock_all(ctx, [x.path for x in around])]
    tail = ""
    if kept:
        tail += f"; {len(kept)} inside a folder in the trash kept, locked (e.g. {kept[0].path})"
    if freed:
        tail += f"; {len(freed)} whose record ended {'would be ' if dry_run else ''}unlocked first (e.g. {freed[0].path})"
    if around:
        tail += (f"; {len(around)} prunable kept, locked around the prune (it would drop what only they hold; a person "
                 f"removes that, or the registration): {'; '.join(losses)}")
    tail += "".join(f"; {x}" for x in notes)
    if failed:
        return f"git worktree prune skipped: a lock failed: {failed[0]}{tail}"
    if r.returncode != 0:
        return f"git worktree prune failed: {r.stderr.strip()}{tail}"
    lines = [line for line in (r.stdout + r.stderr).splitlines() if line.strip()]
    if dry_run:   # what git lists, but what the prune locks first; and what it unlocks first, when gone
        spared = {os.path.basename(x.admin) for x in kept + around if x.admin}
        lines = [x for x in lines if (m := re.match(r"Removing worktrees/([^:]+): ", x)) is None or m.group(1) not in spared]
        lines += [x.path for x in unlocked if x.prunable and x not in around]
    n = len(lines)
    return f"git worktree prune{' --dry-run' if dry_run else ''}: {n} stale registration(s) {'to remove' if dry_run else 'removed'}{tail}"


def cmd_gc(ctx: Ctx, free_below: float | None, dry_run: bool, max_seconds: float | None = None) -> int:
    if not os.path.isdir(ctx.root):
        print(f"gc: no scratch root at {ctx.root}: nothing to do")
        print(prune(ctx, dry_run))
        return 0
    stop: list[int] = []
    old = {}
    for s in (signal.SIGTERM, signal.SIGINT, signal.SIGHUP):
        with contextlib.suppress(ValueError):
            old[s] = signal.signal(s, lambda signum, _f: stop.append(signum))
    try:
        return _gc(ctx, free_below, dry_run, max_seconds, stop)
    finally:
        for s, h in old.items():
            signal.signal(s, h)


def _gc(ctx: Ctx, free_below: float | None, dry_run: bool, max_seconds: float | None, stop: list[int]) -> int:
    say = print
    with contextlib.ExitStack() as stack:
        if not dry_run and not stack.enter_context(gc_lock(ctx, 0)):
            say("gc: another gc is running: skipped")
            return 0
        t0 = mono()
        deadline = None if max_seconds is None else t0 + max_seconds
        procs = look()
        trees = worktrees(ctx)
        recs = load_records(ctx)
        sources = fresh_sources(ctx)
        freed = deleted = kept = errors = 0
        refused: list[tuple[str, str]] = []
        held: list[tuple[str, str]] = []
        stopped = ""
        for i, rec in enumerate(sorted(recs, key=since_of)):
            if stop or (deadline is not None and mono() > deadline):
                stopped = (f"stopped at a record boundary ({'signal ' + str(stop[0]) if stop else f'--max-seconds {max_seconds:g}'}): "
                           f"{len(recs) - i} record(s) not looked at")
                break
            where = rec.get("path", rec.get("_file", "?"))
            try:
                if mono() - procs.at > LOOK_MAX_AGE:   # this look only picks candidates: delete() looks again
                    procs, trees, sources = look(), worktrees(ctx), fresh_sources(ctx)
                now = clock()
                v = judge(ctx, rec, now, procs, trees, sources)
                in_trash = rec.get("state") in IN_TRASH and record_problem(ctx, rec) is None
                if in_trash:
                    where = f"{rec['trash']} (in the trash, from {rec['path']}; {rec['state']})"
                if v.action == "keep":
                    kept += 1
                    continue
                if v.action in ("refuse", "held"):
                    if not dry_run and v.log:
                        note_refusal(ctx, rec, v.reason)
                    if in_trash and not dry_run:
                        outcome, text = put_back(ctx, rec, v.reason, v.size)
                        (held if outcome == "held-in-trash" else refused).append((where, text))
                        continue
                    (held if v.action == "held" else refused).append((where, v.reason))
                    continue
                if v.action == "gone":
                    if not dry_run and record_problem(ctx, rec) is None:
                        with registry_lock(ctx):
                            drop_record(ctx, rec)
                        log_gc(ctx, "gone", rec, None, "already gone; record dropped")
                    say(f"gone     {where}: already deleted; {'its record would be dropped' if dry_run else 'record dropped'}")
                    continue
                if free_below is not None:
                    free = shutil.disk_usage(ctx.root).free
                    if free >= free_below * GB:
                        kept += 1
                        say(f"kept     {where}: {fmt_gb(free)} free, not below {free_below:g} GB")
                        continue
                if dry_run:
                    say(f"would delete {where} ({fmt_gb(v.size)}, {rec['owner']}, {v.reason}{'; ' + v.proof if v.proof else ''})")
                    freed += v.size
                    deleted += 1
                    continue
                outcome, text, size = delete(ctx, v, deadline)
            except Exception as e:  # one record's trouble never stops gc (nor the prune)
                errors += 1
                refused.append((where, f"error: {type(e).__name__}: {e} (gc goes on)"))
                continue
            if outcome == "deleted":
                say(f"deleted  {where} ({fmt_gb(size)}, {rec['owner']}, {text})")
                freed += size
                deleted += 1
            elif outcome == "gone":
                say(f"gone     {where}: {text}")
            elif outcome == "held-in-trash":
                held.append((where, text))
            else:
                refused.append((where, text))
        # Folders under the root that no lease record names: never deleted, always shown.
        recs = load_records(ctx)
        named = {r.get("path") for r in recs} | {r.get("trash") for r in recs}
        for owner in sorted(os.listdir(ctx.root)):
            od = os.path.join(ctx.root, owner)
            if owner.startswith(".") or owner in RESERVED or not os.path.isdir(od) or os.path.islink(od):
                continue
            for lid in sorted(os.listdir(od)):
                p = os.path.join(od, lid)
                if p not in named:
                    refused.append((p, "no lease record: never deleted"))
        if os.path.isdir(ctx.trash):
            for t in sorted(os.listdir(ctx.trash)):
                if os.path.join(ctx.trash, t) not in named:
                    refused.append((os.path.join(ctx.trash, t), "in the trash with no lease record: never deleted"))
        for where, why in held:
            say(f"{'HELD IN TRASH' if 'HELD IN THE TRASH' in why or '(in the trash' in where else 'held    '} {where}: {why}")
        for where, why in refused:
            say(f"refused  {where}: {why}")
        verb = "would delete" if dry_run else "deleted"
        say(f"gc: {verb} {deleted} folder(s), {'would free' if dry_run else 'freed'} {fmt_gb(freed)}; kept {kept}; "
            f"held {len(held)}; refused {len(refused)}" + (f"; {errors} error(s)" if errors else "") + procs.note())
        if stopped:
            say(f"gc: {stopped}")
        say(prune(ctx, dry_run))
    if stop:
        return 128 + stop[0]
    return 1 if errors else 0


# ---- leases -------------------------------------------------------------------------------------

def check_purpose(purpose: str) -> str:
    if not purpose or len(purpose) > 200 or any(ord(c) < 32 for c in purpose):
        raise Refused("--purpose must be one line of 1 to 200 characters")
    return purpose


def check_ttl(ttl: float | None) -> float:
    ttl = TTL_DEFAULT if ttl is None else ttl
    if not 0 < ttl <= TTL_MAX:
        raise Refused(f"--ttl must be more than 0 and at most {TTL_MAX:g} hours")
    return ttl


def new_lease(ctx: Ctx, owner: str, purpose: str, ttl: float | None, lid: str | None = None,
              exist_ok: bool = False, permanent: bool = False, keep: str | None = None) -> dict:
    if not OWNER_RE.match(owner):
        raise Refused(f"--owner {owner!r}: lowercase letters, digits, - and _ (at most 40)")
    if owner in RESERVED:
        raise Refused(f"--owner {owner!r} is the name of {RESERVED[owner]}")
    if permanent != (owner == PERMANENT_OWNER):
        raise Refused(f"--permanent is for owner {PERMANENT_OWNER!r} (tools/verify_slot.sh's slots), and that owner's leases are all permanent")
    if permanent and (ttl is not None or not (lid and SLOT_ID_RE.match(lid))):
        raise Refused("a verify slot takes --id slot-N and no --ttl")
    purpose = check_purpose(purpose)
    hours = None if permanent else check_ttl(ttl)
    lid = lid or f"{time.strftime('%Y%m%d-%H%M%S')}-{secrets.token_hex(2)}"
    if not ID_RE.match(lid):
        raise Refused(f"--id {lid!r}: letters, digits, ., - and _ (at most 100)")
    with registry_lock(ctx):
        rf = ctx.record_file(owner, lid)
        path = ctx.native_path(owner, lid)
        for d in (ctx.root, os.path.join(ctx.root, owner)):
            os.makedirs(d, exist_ok=True)
            if path_problem(d):
                raise Refused(f"{d}: {path_problem(d)}")
        if os.path.exists(rf):
            try:
                rec = read_record(rf)
            except (OSError, ValueError) as e:
                raise Refused(f"lease {owner}/{lid} has an unreadable record ({e})") from None
            rec["_file"] = rf
            state = rec.get("state")
            if not exist_ok or record_problem(ctx, rec):
                raise Refused(f"lease {owner}/{lid} exists ({state}{': ' + record_problem(ctx, rec) if record_problem(ctx, rec) else ''})")
            if state in IN_TRASH or state != "active":
                raise Refused(f"lease {owner}/{lid} is {state}: not taken again"
                              + (" (a retired slot: gc deletes it, then it is made anew)" if permanent and state == "released" else ""))
            p = path_problem(path)
            if permanent and p == "gone":
                os.mkdir(path)
                st = os.lstat(path)
                rec.update(dev=st.st_dev, ino=st.st_ino)
                write_record(ctx, rec)
                print(f"scratch: slot {owner}/{lid}'s folder was gone: made again", file=sys.stderr)
                return rec
            if p or (os.lstat(path).st_dev, os.lstat(path).st_ino) != (rec.get("dev"), rec.get("ino")):
                raise Refused(f"lease {owner}/{lid}: its folder {path} is not the one it was made for ({p or 'device or inode changed'})")
            now = clock()
            if rec.get("expires") is not None and rec["expires"] <= now:
                h = check_ttl(ttl if ttl is not None else rec.get("ttl_hours"))
                ago = now - rec["expires"]
                rec.update(expires=now + h * 3600, ttl_hours=h)
                write_record(ctx, rec)
                print(f"scratch: lease {owner}/{lid} had expired {fmt_age(ago)} ago: renewed for {h:g} h (--exist-ok)", file=sys.stderr)
            return rec
        if os.path.lexists(path):
            p = path_problem(path)
            if not (exist_ok and permanent and p is None):
                raise Refused(f"{path} exists without a lease: not taken")
            st = os.lstat(path)
            print(f"scratch: slot {owner}/{lid}'s folder had no record: its record made again", file=sys.stderr)
        else:
            os.mkdir(path)
            st = os.lstat(path)
        now = clock()
        rec = {"tool": TOOL, "kind": "lease", "owner": owner, "id": lid, "path": path, "purpose": purpose,
               "created": now, "ttl_hours": hours, "expires": None if permanent else now + hours * 3600,
               "state": "active", "released": None, "keep": keep, "dev": st.st_dev, "ino": st.st_ino,
               "creator_pid": os.getpid()}
        write_record(ctx, rec)
        Path(ctx.hold_file(owner, lid)).touch()
        rec["_file"] = rf
        return rec


def renew(ctx: Ctx, ident: str, ttl: float | None) -> dict:
    with registry_lock(ctx):
        rec = find_record(ctx, ident)
        if rec["state"] != "active" or rec.get("expires") is None:
            raise Refused(f"lease {rec['owner']}/{rec['id']} is {lease_state(rec, clock())[0]}: not renewed")
        hours = check_ttl(ttl if ttl is not None else rec.get("ttl_hours"))
        rec.update(expires=clock() + hours * 3600, ttl_hours=hours)
        write_record(ctx, rec)
        return rec


def release(ctx: Ctx, ident: str, retire_slot: bool = False) -> dict:
    with registry_lock(ctx):
        rec = find_record(ctx, ident)
        if rec["owner"] == PERMANENT_OWNER and not retire_slot:
            raise Refused(f"{rec['owner']}/{rec['id']} is a verify slot: give --retire-slot to retire it (gc then deletes it)")
        if rec["state"] == "active":
            rec.update(state="released", released=clock())
            write_record(ctx, rec)
        return rec


def mark(ctx: Ctx, ident: str, broken: str | None) -> dict:
    with registry_lock(ctx):
        rec = find_record(ctx, ident)
        rec.update(broken=broken, broken_at=clock() if broken else None)
        write_record(ctx, rec)
        return rec


def cmd_with(ctx: Ctx, owner: str, purpose: str, ttl: float | None, keep: str | None, cmd: list[str]) -> int:
    if not cmd:
        raise Refused("give the command after --")
    if keep:
        keep = os.path.realpath(keep)
        os.makedirs(keep, exist_ok=True)
    rec = new_lease(ctx, owner, purpose, ttl, keep=keep)
    hold = open(ctx.hold_file(owner, rec["id"]), "a")
    fcntl.flock(hold, fcntl.LOCK_EX)
    print(f"scratch: {rec['path']} (lease {owner}/{rec['id']})", file=sys.stderr)
    env = {**os.environ, "SCRATCH": rec["path"]} | ({"KEEP": keep} if keep else {})
    got: list[int] = []
    child = None

    def forward(signum, _frame):
        got.append(signum)
        if child is not None and child.poll() is None:
            child.send_signal(signum)
    old = {s: signal.signal(s, forward) for s in (signal.SIGTERM, signal.SIGINT, signal.SIGHUP)}
    rc = 127
    during_run: list[int] = []
    try:
        # The hold file's lock goes to CMD too: while any process of the run lives, gc keeps the lease.
        child = subprocess.Popen(cmd, env=env, pass_fds=(hold.fileno(),))
        if got:
            child.send_signal(got[0])
        rc = child.wait()
    except OSError as e:
        print(f"scratch: could not run {cmd[0]}: {e}", file=sys.stderr)
        rc = 127
    finally:
        # The handlers stay until the cleanup ends: a signal now is noted, never a cleanup cut short.
        during_run = list(got)
        hold.close()
        try:
            print(f"scratch: {with_cleanup(ctx, owner, rec['id'])}", file=sys.stderr)
        except Exception as e:  # the cleanup never changes CMD's exit status
            print(f"scratch: cleanup of lease {owner}/{rec['id']} failed: {type(e).__name__}: {e} "
                  "(the exit status is the command's; a later gc judges the lease)", file=sys.stderr)
        if len(got) > len(during_run):
            print(f"scratch: signal {got[len(during_run)]} during the cleanup: the cleanup went on to its end", file=sys.stderr)
        for s, h in old.items():
            signal.signal(s, h)
    if rc < 0:
        return 128 - rc
    if during_run and rc == 0:
        return 128 + during_run[0]
    return rc


def with_cleanup(ctx: Ctx, owner: str, lid: str) -> str:
    """`with`'s end: release the lease, then, under gc's lock (so no gc deletes it at the same time),
    judge and delete it."""
    ident = f"{owner}/{lid}"
    release(ctx, ident)
    with gc_lock(ctx, WITH_GC_WAIT) as got:
        if not got:
            return f"released {ident}; a gc ran longer than {WITH_GC_WAIT:g} s: left for a later gc"
        try:
            rec = find_record(ctx, ident)
        except Refused:
            return f"released {ident}; its record is gone (a gc took it)"
        v = judge(ctx, rec, clock(), look(), worktrees(ctx), fresh_sources(ctx))
        if v.action != "delete":
            return f"released {ident}; kept for a later gc: {v.reason}"
        outcome, text, size = delete(ctx, v)
        if outcome == "deleted":
            return f"released {ident}; deleted ({fmt_gb(size)})"
        return f"released {ident}; {outcome}: {text}"


# ---- status, adopt and in-use -------------------------------------------------------------------

def cmd_status(ctx: Ctx, sizes: bool) -> int:
    recs = load_records(ctx)
    if not recs and not os.path.isdir(ctx.root):
        print(f"status: no scratch root at {ctx.root}")
        return 0
    now = clock()
    procs = look(docker=False)
    rows = [("OWNER", "ID", "PURPOSE", "STATE", "AGE", "SIZE", "HOLDER")]
    named = set()
    loud = []
    for r in recs:
        bad = record_problem(ctx, r)
        if bad:
            rows.append((r.get("owner", "?"), r.get("id", "?"), bad[:40], "bad record", "-", "-", "-"))
            continue
        state, _ = lease_state(r, now)
        path = r["trash"] if state in IN_TRASH else r["path"]
        named.add(path)
        size, holders = "-", set()
        if os.path.isdir(path) and not os.path.islink(path):
            w = walk(path, procs.locks) if sizes else None
            size = fmt_gb(w.size) if w else "-"
            holders |= {pid for _, pids in (w.held if w else []) for pid in pids}
            holders |= {u[0] for u in procs.users(path)}
        elif state not in IN_TRASH:
            state = "missing"
        with contextlib.suppress(OSError):
            holders |= set(procs.locks.get(lock_key(os.lstat(ctx.hold_file(r["owner"], r["id"]))), []))
        if state == "active":
            state = f"active ({fmt_age(r['expires'] - now)} left)"
        elif state in ("released", "expired"):
            since = r["released"] if state == "released" else r["expires"]
            state = f"{state} {fmt_age(now - since)} ago"
        elif state == "held-in-trash":
            state = "HELD IN TRASH"
            loud.append(f"HELD IN TRASH: {r['trash']} (from {r['path']}): {r.get('held_reason', '?')}; "
                        f"put back failed: {r.get('put_back_error', '?')}")
        if r.get("broken"):
            state += " BROKEN"
            loud.append(f"BROKEN: {r['owner']}/{r['id']}: {r['broken']}")
        if r.get("kind") == "adopted":
            state += f" (adopted {r.get('unit', 'as no unit')})"
        if r.get("refusal_logged") and r.get("state") != "active":
            state += " KEPT BY GC"
            loud.append(f"KEPT BY GC: {r['owner']}/{r['id']} ({r['path']}), {state.split(' KEPT')[0]}, made "
                        f"{fmt_age(now - r['created'])} ago; gc refused it {fmt_age(now - r.get('refused_at', now))} ago: {r['refusal_logged']}")
        rows.append((r["owner"], r["id"], r.get("purpose", "")[:40], state, fmt_age(now - r["created"]), size,
                     ",".join(map(str, sorted(holders))) or "-"))
    if os.path.isdir(ctx.root):
        for owner in sorted(os.listdir(ctx.root)):
            od = os.path.join(ctx.root, owner)
            if owner.startswith(".") or owner in RESERVED or not os.path.isdir(od) or os.path.islink(od):
                continue
            for lid in sorted(os.listdir(od)):
                if os.path.join(od, lid) not in named:
                    rows.append((owner, lid, "-", "no lease record", "-", "-", "-"))
    leased = {r.get("path") for r in recs}
    for path, v in sorted(read_refused(ctx).items()):
        if path not in leased and os.path.lexists(path):
            loud.append(f"NOT ADOPTED: {path}: adopt refused it {fmt_age(now - float(v.get('at', now)))} ago: {v.get('why', '?')}")
    widths = [max(len(str(row[i])) for row in rows) for i in range(len(rows[0]))]
    for row in rows:
        print("  ".join(str(c).ljust(w) for c, w in zip(row, widths)).rstrip())
    for line in loud:
        print(line)
    return 0


def read_refused(ctx: Ctx) -> dict:
    """{path: {"why", "at"}} of the folders adopt refused last time each was listed (no dry run)."""
    try:
        kept = json.loads(Path(ctx.adopt_refused).read_text())
    except (OSError, ValueError):
        return {}
    return {p: v for p, v in kept.items() if isinstance(v, dict)} if isinstance(kept, dict) else {}


def adopt_id(path: str) -> str:
    parts = [re.sub(r"[^A-Za-z0-9._-]", "_", p) for p in path.rstrip("/").split("/")[-2:]]
    return f"{'.'.join(parts)}-{hashlib.sha256(path.encode()).hexdigest()[:8]}"[-100:].lstrip("._-")


def adopt_unit(ctx: Ctx, path: str, kind: str, trees: list[Tree], sources: Sources, procs: Procs, leased: dict,
               taken: list[str], now: float, min_age: float) -> tuple[str | None, Walk | None, int, list[dict]]:
    """adopt's judgement of one rule K unit: (why it is refused, or None; its walk; the registered
    worktrees in it; the proofs that what it holds exists elsewhere)."""
    nwt, proofs, w = 0, [], None
    why = adopt_area_problem(ctx, path) or path_problem(path) or cited_problem(sources, path)
    if why is None and path in leased:
        why = f"already leased as {leased[path]['owner']}/{leased[path]['id']}"
    if why is None:
        other = next((o for o in list(leased) + taken if o != path and (inside(o, path) or inside(path, o))), None)
        if other:
            why = f"overlaps {other}, a record or a unit adopted in this run"
    if why is None:
        why, nwt, _, proofs = worktree_problem(ctx, path, trees, sources=sources, top=kind == "worktree")
    why = why or users_problem(path, procs) or around_problem(ctx, path, procs) or docker_problem(path, procs)
    if why is None:
        try:
            st_a = os.lstat(path)
            w = walk(path, procs.locks)
            hook("adopt_walked", path)
            st_b = os.lstat(path)
        except FileNotFoundError:
            why = "gone during its walk"
        else:
            if len({(st_a.st_dev, st_a.st_ino), (w.dev, w.ino), (st_b.st_dev, st_b.st_ino)}) != 1 or not stat.S_ISDIR(st_b.st_mode):
                why = "its device or inode changed during its walk (replaced?)"
        if why is None:
            why = walk_problem(w, None, procs)
        if why is None:
            why, nested = gitdir_problem(w, path, trees, sources)
            proofs = proofs + nested
        if why is None and unit_kind(path, {tr.path for tr in trees})[0] != kind:
            why = f"no longer {UNIT_TEXT[kind]}"
        if why is None and now - w.newest < min_age * 3600:
            why = f"written {fmt_age(now - w.newest)} ago ({w.newest_path}; mtime or ctime), under {min_age:g} h"
    return why, w, nwt, proofs


def cmd_adopt(ctx: Ctx, listfile: str | None, every: bool, owner: str, purpose: str, released: bool, min_age: float,
              dry_run: bool) -> int:
    if not released:
        raise Refused("adopt registers released leases only: give --released")
    if not OWNER_RE.match(owner) or owner == PERMANENT_OWNER:
        raise Refused(f"--owner {owner!r} cannot adopt")
    if min_age < 0:
        raise Refused("--min-age-hours must be 0 or more")
    if bool(listfile) == every:
        raise Refused("adopt takes --list FILE or --discover, one of them")
    purpose = check_purpose(purpose)
    now = clock()
    procs = look()
    trees = worktrees(ctx)
    records = load_records(ctx)
    leased = {r["path"]: r for r in records if record_problem(ctx, r) is None}
    recorded = {p: f"{r.get('owner')}/{r.get('id')}" for r in records for p in (r.get("path"), r.get("trash")) if isinstance(p, str)}
    refused: list[tuple[str, str, int | None]] = []   # (path, why, size in a dry run): status lists them
    tops: list[str] = []
    listed: list[str] = []
    if every:   # rule K (4): every folder under <repo>/code/target-*/, no hand list
        code = os.path.join(ctx.repo, "code")
        with contextlib.suppress(OSError):
            for name in sorted(os.listdir(code)):
                p = os.path.join(code, name)
                if name.startswith("target-") and os.path.isdir(p) and not os.path.islink(p):
                    tops.append(p)
    else:
        listed = [line.strip() for line in Path(listfile).read_text().splitlines() if line.strip() and not line.startswith("#")]
        for i, path in enumerate(listed):
            why = None if os.path.isabs(path) and os.path.normpath(path) == path else "not an absolute, normal path"
            why = why or adopt_area_problem(ctx, path) or path_problem(path)
            if why is None and path in leased:
                why = f"already leased as {leased[path]['owner']}/{leased[path]['id']}"
            if why is None:
                other = next((o for o in list(leased) + listed[:i] if o != path and (inside(o, path) or inside(path, o))), None)
                if other:
                    why = f"overlaps {other}, also listed or leased"
            if why:
                refused.append((path, why, None))
            else:
                tops.append(path)
    found = discover(ctx, tops, trees, recorded)
    # A frozen patch in a listed folder, a unit, or a folder a record names may go with it: it proves nothing.
    sources = Sources(ctx, listed + [u[0] for u in found.units] + [r.get("path") for r in records] + [r.get("trash") for r in records])

    def size(path: str) -> int | None:   # a dry run's: what stays, without the units inside it
        inner = frozenset(u[0] for u in found.units if u[0] != path and inside(u[0], path))
        try:
            return walk(path, procs.locks, prune=inner).size
        except OSError:
            return None
    adopted: list[tuple[str, str, Walk, int, list[dict]]] = []
    taken: list[str] = []
    within: list[tuple[str, str]] = []
    for path, kind, _parent, frozen in found.units:
        whole = next((a for a in taken if inside(path, a)), None)
        if whole:
            within.append((path, whole))
            continue
        w = None
        if frozen:
            why = f"never a unit: it holds {FROZEN_TEXT}: {frozen}"
        else:
            try:
                why, w, nwt, proofs = adopt_unit(ctx, path, kind, trees, sources, procs, leased, taken, now, min_age)
            except Exception as e:  # noqa: BLE001  one unit's trouble refuses it, never the others
                why = f"error: {type(e).__name__}: {e}"
        if why:
            refused.append((path, why, size(path) if dry_run else None))
        else:
            adopted.append((path, kind, w, nwt, proofs))
            taken.append(path)
    units = {u[0] for u in found.units}
    skipped = [(p, why, say, size(p) if dry_run and say or dry_run and why.startswith("never a unit") else None)
               for p, why, say in found.skipped]
    kept_files, kept_bytes, plain = 0, 0, []
    for top, (n, b, first) in found.beside.items():
        kept_files, kept_bytes = kept_files + n, kept_bytes + b
        if top in units or any(p == top for p, _, _, _ in skipped):
            continue
        text = (f"holds files that are neither cache nor in git: {first}, {n} files, {fmt_gb(b)} ({b} bytes)" if n
                else "not a unit (no cache directory tag, not a checkout)")
        if listed:   # rule K (3): a listed folder that is no unit is refused whole; its units are judged one by one
            refused.append((top, f"{text}; its units are judged one by one", None))
        elif n:
            plain.append((top, text))
    total = sum(w.size for _, _, w, _, _ in adopted)
    verb = "would adopt" if dry_run else "adopted"
    for path, kind, w, nwt, proofs in adopted:
        print(f"{verb}  {fmt_gb(w.size):>10}  {path}  ({UNIT_TEXT[kind]})"
              + (f"  (holds {nwt} registered worktree(s), on a ref, clean or with their changes elsewhere: gc deletes "
                 "them, then prunes)" if nwt > (kind == "worktree") else "")
              + "".join(f"; {proof_text(p)}" for p in proofs))
        if not dry_run:
            with registry_lock(ctx):
                write_record(ctx, {"tool": TOOL, "kind": "adopted", "unit": kind, "owner": owner, "id": adopt_id(path),
                                   "path": path, "purpose": purpose, "created": now, "ttl_hours": None,
                                   "expires": None, "state": "released", "released": now, "keep": None,
                                   "quiet_hours": max(min_age, ADOPT_QUIET_HOURS),
                                   "dev": w.dev, "ino": w.ino, "creator_pid": os.getpid(),
                                   **({"proofs": proofs} if proofs else {})})
    for path, whole in within:
        print(f"within   {path}: inside {whole}, which goes whole")
    for path, why, sz in refused:
        print(f"refused  {path}: {why}" + (f" [{fmt_gb(sz)}]" if sz is not None else ""))
    for path, why, _, sz in skipped:
        print(f"skipped  {path}: {why}" + (f" [{fmt_gb(sz)}]" if sz is not None else ""))
    for path, extra in found.impure:
        print(f"plain    {path}: its CACHEDIR.TAG has the signature, but it holds {beside_text(extra)}: "
              "no cache folder; looked into for units")
    for top, text in plain:
        print(f"kept     {top}: {text}")
    if not dry_run:   # status lists each folder adopt refused, while it is there and has no record
        with registry_lock(ctx):
            kept = {} if every else read_refused(ctx)   # --discover: what this run refused, no older word
            for path, _, _, _, _ in adopted:
                kept.pop(path, None)
            kept.update({path: {"why": why, "at": now} for path, why, _ in refused})
            kept.update({path: {"why": why, "at": now} for path, why, say, _ in skipped if say})
            tmp = f"{ctx.adopt_refused}.tmp{os.getpid()}"
            Path(tmp).write_text(json.dumps(kept, indent=1, sort_keys=True) + "\n")
            os.replace(tmp, ctx.adopt_refused)
    sized = (lambda rows: f" ({fmt_gb(sum(r[-1] or 0 for r in rows))})") if dry_run else (lambda rows: "")
    print(f"adopt: {verb} {len(adopted)} of {len(found.units)} unit(s), {fmt_gb(total)}; refused {len(refused)}{sized(refused)}; "
          f"skipped {len(skipped)}{sized(skipped)}; beside the units {kept_files} file(s), {fmt_gb(kept_bytes)}, kept"
          + procs.note())
    return 0


def descendants(pid: int) -> set[int]:
    """`pid` and every process below it (by /proc/*/stat's ppid)."""
    kids: dict[int, list[int]] = {}
    for name in os.listdir(PROC):
        if not name.isdigit():
            continue
        try:
            ppid = int(Path(f"{PROC}/{name}/stat").read_text().rsplit(")", 1)[1].split()[1])
        except (OSError, ValueError, IndexError):
            continue
        kids.setdefault(ppid, []).append(int(name))
    out: set[int] = set()
    todo = [pid]
    while todo:
        p = todo.pop()
        if p not in out:
            out.add(p)
            todo.extend(kids.get(p, []))
    return out


def cmd_in_use(paths: list[str], skip_tree: int | None = None) -> int:
    """Exit 1, naming them, if a process this user can read uses a path (cwd, root, exe, fd, maps) or a
    mount is inside one; else 0. --skip-tree PID leaves out PID and its descendants (the caller's own:
    tools/verify_slot.sh asks before it removes a stale index.lock, and its script may be in a slot)."""
    procs = look(skip=descendants(skip_tree) if skip_tree else None, docker=False)
    busy = 0
    for p in paths:
        why = users_problem(os.path.realpath(p) if os.path.lexists(p) else os.path.abspath(p), procs)
        if why:
            busy += 1
            print(f"{p}: {why}")
    if not busy:
        print(f"in-use: none of {len(paths)} path(s) in use" + procs.note())
    return 1 if busy else 0


# ---- the self-test ------------------------------------------------------------------------------

class CheckFailed(Exception):
    pass


class CheckStopped(Exception):
    """A run of the self-test that --stop pass-POINT ended at POINT, passed."""


def self_check(stop: str | None = None) -> int:
    """Every refusal and every deletion, on fixtures in a temporary dir under $TMPDIR (never a real
    folder): its own repository, scratch root, processes and docker. Hermetic (#270): what steers
    it in the caller's environment (VIGIL_ROOT, which wins over --repo, VIGIL_SCRATCH_ROOT, git's
    redirects) is dropped first. `stop`: --stop pass-POINT, given only to its run of itself."""
    for name in REDIRECTS + ("VIGIL_ROOT", "VIGIL_SCRATCH_ROOT"):
        os.environ.pop(name, None)
    sys.path.insert(0, str(HERE / "provenance"))
    import git_env as shared  # noqa: E402  tools/provenance/git_env.py: one list of variables
    if tuple(shared.REDIRECTS) != REDIRECTS:
        print(f"check: REDIRECTS {REDIRECTS} are not tools/provenance/git_env.py's {shared.REDIRECTS}")
        return 1
    t = Path(tempfile.mkdtemp(prefix="scratch-check-"))
    kids: list[subprocess.Popen] = []
    ok, note = False, ""
    try:
        _check_body(t, kids, stop)
        ok = True
    except CheckStopped as e:
        ok, note = True, f" (to ({e}), as --stop asks)"
    except CheckFailed as e:
        print(f"check: FAILED: {e}\n  fixtures kept in {t}")
    finally:
        for k in kids:
            with contextlib.suppress(OSError):
                if k.poll() is None and os.getpgid(k.pid) == k.pid:
                    os.killpg(k.pid, signal.SIGKILL)   # a fixture in a session of its own: its children too
            with contextlib.suppress(OSError):
                k.kill()
            with contextlib.suppress(Exception):
                k.wait(5)
        if ok:
            for d, _, _ in os.walk(t):
                with contextlib.suppress(OSError):
                    os.chmod(d, 0o755)
            shutil.rmtree(t)
    if ok:
        print(f"check: OK{note}")
    return 0 if ok else 1


# Fixture processes of the self-test (children it starts and kills).
_MMAP_USER = ("import ctypes, os, sys, time\nlibc = ctypes.CDLL(None, use_errno=True)\nlibc.mmap.restype = ctypes.c_void_p\n"
              "libc.mmap.argtypes = [ctypes.c_void_p, ctypes.c_size_t, ctypes.c_int, ctypes.c_int, ctypes.c_int, ctypes.c_long]\n"
              "fd = os.open(sys.argv[1], os.O_RDONLY)\np = libc.mmap(None, 4096, 1, 1, fd, 0)\nos.close(fd)\n"
              "print('mapped' if p not in (None, ctypes.c_void_p(-1).value) else 'failed', flush=True)\ntime.sleep(120)\n")
"""(Python's own mmap keeps a dup of the fd: libc's, so only the map is left.)"""
_POSIX_LOCKER = ("import fcntl, sys, time\nf = open(sys.argv[1], 'r+')\nfcntl.lockf(f, fcntl.LOCK_EX)\n"
                 "print('locked', flush=True)\ntime.sleep(120)\n")
_NOT_DUMPABLE = ("import ctypes, time\nctypes.CDLL(None).prctl(4, 0, 0, 0, 0)\nprint('ready', flush=True)\ntime.sleep(120)\n")
_FLOCKER = ("import ctypes, fcntl, sys, time\nf = open(sys.argv[1], 'a')\nfcntl.flock(f, fcntl.LOCK_EX)\n"
            "if sys.argv[2] == 'undumpable':\n    ctypes.CDLL(None).prctl(4, 0, 0, 0, 0)\n"
            "print('locked', flush=True)\ntime.sleep(120)\n")
"""A flock holder; "undumpable": PR_SET_DUMPABLE 0, so its /proc/PID/fd cannot be read."""
_STUB_DOCKER = """#!/bin/sh
# The self-test's docker: ps and inspect answer from files in its own fixtures dir.
d="$(dirname "$0")"
case "$1" in
  ps) [ -f "$d/docker-down" ] && { echo "Cannot connect to the Docker daemon" >&2; exit 1; }; cat "$d/docker-ps" 2>/dev/null ;;
  inspect) [ -f "$d/docker-fail" ] && { echo "inspect failed" >&2; exit 1; }; cat "$d/docker-inspect" ;;
  *) exit 2 ;;
esac
"""


def _check_body(t: Path, kids: list, stop: str | None = None) -> None:
    g = globals()

    def expect(cond, what):
        if not cond:
            raise CheckFailed(what)

    def stop_here(point):
        if stop == f"pass-{point}":
            raise CheckStopped(point)

    stub = t / "bin"
    stub.mkdir()
    (stub / "docker").write_text(_STUB_DOCKER)
    os.chmod(stub / "docker", 0o755)
    (stub / "docker-ps").write_text("")
    base_env = {**os.environ, "PATH": f"{stub}:{os.environ.get('PATH', '/usr/bin:/bin')}"}

    def run(*args, ok=True, env=None):
        r = subprocess.run([sys.executable, "-I", str(Path(__file__).resolve()), "--root", str(root), "--repo", str(repo), *args],
                           capture_output=True, text=True, env=env or base_env)
        if ok is not None:
            expect((r.returncode == 0) == ok, f"scratch.py {' '.join(args)} exited {r.returncode}: {r.stdout}{r.stderr}")
        return r

    @contextlib.contextmanager
    def seams(**kw):
        """The module's seams for one in-process call (HOOKS, PROC, DOCKER, LOOK_SKIP, RENAMEAT2, CLOCK, PRUNE_WAIT,
        MONO); docker is always the self-test's own. The quiet time stays the real 6 h: CLOCK says when
        "now" is (write + 1 s, then write + 6 h + 1 s), so no test waits for it nor races it."""
        names = ("HOOKS", "ADOPT_QUIET_HOURS", "PROC", "DOCKER", "LOOK_SKIP", "RENAMEAT2", "CLOCK", "MONO", "PATCH_MAX", "PRUNE_WAIT")
        saved = {k: g[k] for k in names}
        g.update(DOCKER=[str(stub / "docker")])
        g.update({k: v for k, v in kw.items()})
        try:
            yield
        finally:
            g.update(saved)

    def inproc(*args, **kw):
        """main() in this process with the seams set: (exit, stdout, stderr). An exception out of main
        (a gc that stopped) is exit 99, its traceback on stderr, for the assertion that follows."""
        out, err = io.StringIO(), io.StringIO()
        with seams(**kw), contextlib.redirect_stdout(out), contextlib.redirect_stderr(err):
            try:
                rc = main(["--root", str(root), "--repo", str(repo), *args])
            except Exception:  # noqa: BLE001
                import traceback
                traceback.print_exc()
                rc = 99
        return rc, out.getvalue(), err.getvalue()

    def git(*args, cwd=None):
        r = subprocess.run(["git", "-C", str(cwd or repo), "-c", "user.name=scratch", "-c", "user.email=scratch@localhost", *args],
                           capture_output=True, text=True, env=git_env())
        expect(r.returncode == 0, f"git {' '.join(args)}: {r.stderr}")
        return r.stdout

    def wait_for(cond, what, seconds=10.0):
        end = time.time() + seconds
        while time.time() < end:
            if cond():
                return
            time.sleep(0.05)
        raise CheckFailed(f"timed out waiting for {what}")

    def flock_held(f):   # a fixture's flock, seen apart from flock_free (the code under test)
        with open(f) as h:
            try:
                fcntl.flock(h, fcntl.LOCK_EX | fcntl.LOCK_NB)
            except BlockingIOError:
                return True
            fcntl.flock(h, fcntl.LOCK_UN)
            return False

    def edit(owner, lid, **changes):
        f = Path(ctx.record_file(owner, lid))
        rec = json.loads(f.read_text())
        rec.update(changes)
        f.write_text(json.dumps(rec))

    def record(path):
        return next((x for x in load_records(ctx) if x.get("path") == path), None)

    def new(owner, purpose, *extra):
        return run("lease", "new", "--owner", owner, "--purpose", purpose, *extra).stdout.strip()

    def released(owner, purpose):
        p = new(owner, purpose)
        run("lease", "release", p)
        return p

    def kid(*args, **kw):
        k = subprocess.Popen(*args, **kw)
        kids.append(k)
        return k

    def ready(k, word):
        expect(k.stdout.readline().strip() == word, f"fixture process {k.args} did not start")

    def gclines(out):
        return dict(line.split(": ", 1) for line in out.splitlines() if line.startswith(("refused  ", "held     ", "HELD IN TRASH ")) and ": " in line)

    def logs():
        return [line.split("\t") for line in Path(ctx.gc_log).read_text().splitlines()] if os.path.exists(ctx.gc_log) else []

    SIX = ADOPT_QUIET_HOURS * 3600   # the quiet time, in s; in-process runs reach it through CLOCK
    repo = t / "repo"
    root = repo / "code" / "target-scratch"
    (repo / "code").mkdir(parents=True)
    git("init", "-q")
    (repo / "README").write_text("scratch self-test\n")
    git("add", "README")
    git("commit", "-q", "-m", "base")
    git("tag", "base")
    with seams(), contextlib.redirect_stderr(io.StringIO()):
        ctx = make_ctx(str(root), str(repo))
    outside = t / "outside"
    outside.mkdir()
    (outside / "canary").write_text("must survive\n")

    # ROOT: cut at the first /code/target-, or the checkout itself; an override that is not a git
    # checkout's top folder is refused; $VIGIL_ROOT wins over --repo; the choice is said.
    expect(derive_root("/x/code/target-a/l1/code/target-verify/tree") == "/x", "derive_root: the first /code/target-")
    expect(derive_root("/srv/u/wt") == "/srv/u/wt", "derive_root: a path without /code/target-")
    for bad in (repo / "code", outside):
        r = run("status", ok=False, env={**base_env, "VIGIL_ROOT": str(bad)})
        expect(r.returncode == 2 and f"ROOT {bad} (from VIGIL_ROOT) is not a git checkout's top folder" in r.stderr,
               f"a wrong VIGIL_ROOT {bad} was taken: {r.stderr}")
    r = run("status", "--no-size", env={**base_env, "VIGIL_ROOT": str(repo)})
    expect(f"scratch: ROOT {repo} (from VIGIL_ROOT); scratch root {root}" in r.stderr, f"the chosen ROOT is not said: {r.stderr}")
    r = subprocess.run([sys.executable, "-I", str(Path(__file__).resolve()), "--root", str(root), "--repo", str(outside), "status"],
                       capture_output=True, text=True, env={**base_env, "VIGIL_ROOT": str(repo)})
    expect(r.returncode == 0, f"VIGIL_ROOT did not win over --repo: {r.stderr}")
    r = subprocess.run([sys.executable, "-I", str(Path(__file__).resolve()), "--root", str(root), "--repo", str(repo / "code"), "status"],
                       capture_output=True, text=True, env=base_env)
    expect(r.returncode == 2 and "(from --repo) is not a git checkout's top folder" in r.stderr, f"a wrong --repo was taken: {r.stderr}")

    # Leases: new prints the path, made under <root>/<owner>/<id>; renew, release, show.
    p_rel = new("tester", "released one")
    expect(os.path.isdir(p_rel) and p_rel.startswith(str(root) + "/tester/"), f"lease new made {p_rel}")
    Path(p_rel, "build.bin").write_bytes(b"x" * 100_000)
    lid_rel = os.path.basename(p_rel)
    expect(run("lease", "show", f"tester/{lid_rel}").stdout.strip() == p_rel, "lease show by id")
    expect(run("lease", "show", p_rel).stdout.strip() == p_rel, "lease show by path")
    expect(run("lease", "show", p_rel, "--field", "purpose").stdout.strip() == "released one", "lease show --field")
    run("lease", "renew", p_rel, "--ttl", "2")
    run("lease", "release", p_rel)
    expect(run("lease", "renew", p_rel, ok=False).returncode == 2, "a released lease was renewed")
    run("lease", "new", "--owner", "tester", "--purpose", "x", "--permanent", ok=False)
    run("lease", "new", "--owner", "Bad/Owner", "--purpose", "x", ok=False)
    run("lease", "new", "--owner", "tester", "--purpose", "x", "--ttl", "500", ok=False)
    # [#270 hermetic] The self-test is hermetic: run again here under a caller's environment that
    # would steer its runs elsewhere, were any of it passed on (VIGIL_ROOT, which wins over --repo,
    # at a folder that is no checkout's top, so each lease command above would be refused;
    # VIGIL_SCRATCH_ROOT, git's redirects and EXPECT_HEAD there or wrong too), it passes up to here
    # (--stop pass-leases) within 300 s, its fixtures removed, and nothing is made where it points.
    stop_here("leases")
    herm = t / "hermetic-check"
    herm.mkdir()
    hostile = {"VIGIL_ROOT": str(outside), "VIGIL_SCRATCH_ROOT": str(outside / "scratch"), "EXPECT_HEAD": "0" * 40,
               **{n: str(outside / "nowhere") for n in REDIRECTS}, "TMPDIR": str(herm)}
    try:
        r = subprocess.run([sys.executable, "-I", str(Path(__file__).resolve()), "--check", "--stop", "pass-leases"],
                           capture_output=True, text=True, env={**base_env, **hostile}, timeout=300)
    except subprocess.TimeoutExpired:
        raise CheckFailed("[#270 hermetic] the self-test under a caller's VIGIL_ROOT, VIGIL_SCRATCH_ROOT, git redirects "
                          "and EXPECT_HEAD did not end within 300 s") from None
    expect(r.returncode == 0 and r.stdout.strip().splitlines()[-1:] == ["check: OK (to (leases), as --stop asks)"]
           and not os.listdir(herm) and sorted(os.listdir(outside)) == ["canary"],
           f"[#270 hermetic] the self-test under a caller's VIGIL_ROOT, VIGIL_SCRATCH_ROOT, git redirects and EXPECT_HEAD "
           f"(exit {r.returncode}) did not pass, left its fixtures, or made something where they point "
           f"({sorted(os.listdir(outside))}): {r.stdout[-300:]} {r.stderr[-300:]}")
    # Verify slots: owner verify only, permanent, slot-N; released only with --retire-slot; marked broken.
    slot = new("verify", "a slot", "--id", "slot-1", "--permanent")
    expect(new("verify", "a slot", "--id", "slot-1", "--permanent", "--exist-ok") == slot, "--exist-ok on an active slot")
    run("lease", "new", "--owner", "verify", "--id", "slot-1", "--permanent", "--purpose", "a slot", ok=False)
    run("lease", "new", "--owner", "verify", "--purpose", "not a slot", ok=False)
    run("lease", "new", "--owner", "verify", "--id", "other", "--permanent", "--purpose", "x", ok=False)
    r = run("lease", "release", "verify/slot-1", ok=False)
    expect("--retire-slot" in r.stderr and record(slot)["state"] == "active", f"a verify slot was released without --retire-slot: {r.stderr}")
    run("lease", "mark", "verify/slot-1", "--broken", "refresh failed: test")
    expect(run("lease", "show", "verify/slot-1", "--field", "broken").stdout.strip() == "refresh failed: test", "lease mark --broken")
    expect("BROKEN" in run("status", "--no-size").stdout, "status does not show a broken slot")
    run("lease", "mark", "verify/slot-1", "--fixed")
    expect(run("lease", "show", "verify/slot-1", "--field", "broken").stdout.strip() == "", "lease mark --fixed")
    # A slot's record gone: --exist-ok makes it again for the folder there; a slot's folder gone: made again.
    slot2 = new("verify", "slot two", "--id", "slot-2", "--permanent")
    ino2 = os.lstat(slot2).st_ino
    os.unlink(ctx.record_file("verify", "slot-2"))
    r = run("lease", "new", "--owner", "verify", "--id", "slot-2", "--permanent", "--exist-ok", "--purpose", "slot two")
    expect(r.stdout.strip() == slot2 and record(slot2)["ino"] == ino2 and "record made again" in r.stderr,
           f"a slot without its record was not made whole: {r.stderr}")
    os.rmdir(slot2)
    r = run("lease", "new", "--owner", "verify", "--id", "slot-2", "--permanent", "--exist-ok", "--purpose", "slot two")
    expect(os.path.isdir(slot2) and record(slot2)["ino"] == os.lstat(slot2).st_ino and "made again" in r.stderr,
           f"a slot whose folder was gone was not made again: {r.stderr}")
    r = run("lease", "new", "--owner", "tester", "--id", "by-hand-x", "--purpose", "x")
    os.unlink(ctx.record_file("tester", "by-hand-x"))
    expect(run("lease", "new", "--owner", "tester", "--id", "by-hand-x", "--exist-ok", "--purpose", "x", ok=False).returncode == 2,
           "a folder without a lease was taken by a lease that is not a slot")
    # [M3 exist-ok] --exist-ok on an expired lease renews it (and says so); on a deleting one it refuses.
    p_xok = new("tester", "exist-ok expired", "--id", "xok")
    edit("tester", "xok", expires=time.time() - 120)
    r = run("lease", "new", "--owner", "tester", "--id", "xok", "--exist-ok", "--purpose", "exist-ok expired")
    expect(r.stdout.strip() == p_xok and record(p_xok)["expires"] > time.time() + 3600 and "renewed" in r.stderr,
           f"[M3 exist-ok] --exist-ok on an expired lease did not renew it: {record(p_xok)} {r.stderr}")
    p_xdel = new("tester", "exist-ok deleting", "--id", "xdel")
    edit("tester", "xdel", state="deleting", trash=str(Path(ctx.trash, "tester.xdel.0")))
    r = run("lease", "new", "--owner", "tester", "--id", "xdel", "--exist-ok", "--purpose", "x", ok=False)
    expect(r.returncode == 2 and "deleting" in r.stderr, f"[M3 exist-ok] --exist-ok took a deleting lease: {r.stderr}")
    edit("tester", "xdel", state="active", trash=None)
    run("lease", "release", p_xdel)

    p_exp = new("tester", "expired one")
    edit("tester", os.path.basename(p_exp), expires=time.time() - 60)
    p_active = new("tester", "active one")
    # (c) in use: a live process's cwd inside it.
    p_cwd = new("tester", "cwd user")
    Path(p_cwd, "sub").mkdir()
    sleeper = kid(["sleep", "120"], cwd=os.path.join(p_cwd, "sub"))
    run("lease", "release", p_cwd)
    # (c) a file inside it open (fd 0), its cwd elsewhere.
    p_fd = released("tester", "fd user")
    Path(p_fd, "input").write_text("x")
    with open(os.path.join(p_fd, "input")) as f:
        fd_user = kid(["sleep", "120"], cwd=str(t), stdin=f)
    # (c) a file inside it mapped (its fd closed), its cwd and exe elsewhere.
    p_map = released("tester", "mmap user")
    Path(p_map, "mapped.bin").write_bytes(b"m" * 8192)
    map_user = kid([sys.executable, "-I", "-c", _MMAP_USER, os.path.join(p_map, "mapped.bin")], cwd=str(t),
                   stdout=subprocess.PIPE, text=True)
    ready(map_user, "mapped")
    # (c) its program inside it (a copy of sleep), its cwd elsewhere.
    p_exe = released("tester", "exe user")
    shutil.copy2(shutil.which("sleep"), os.path.join(p_exe, "sleep-copy"))
    exe_user = kid([os.path.join(p_exe, "sleep-copy"), "120"], cwd=str(t))
    wait_for(lambda: inside(os.readlink(f"/proc/{exe_user.pid}/exe"), p_exe), "the exe user")
    # (c) a lock held on a file inside it (util-linux flock, a process of its own).
    p_lock = new("tester", "lock held")
    lockf = os.path.join(p_lock, "lock")
    Path(lockf).touch()
    holder = kid(["flock", lockf, "sleep", "120"], cwd=str(t), start_new_session=True)   # its sleep holds the lock too
    wait_for(lambda: flock_held(lockf), "the flock holder")
    run("lease", "release", p_lock)
    # (c) a gated run's pid file naming a live process (its cwd elsewhere, no file open inside); a
    # pid file naming a process that has ended is no reason (the released lease above holds one).
    p_pid = new("tester", "live pid file")
    runner = kid(["sleep", "120"], cwd=str(t))
    Path(p_pid, "b45r1.pid").write_text(f"{runner.pid}\n")
    run("lease", "release", p_pid)
    ended = subprocess.Popen(["true"])
    ended.wait()
    Path(p_rel, "old.pid").write_text(f"{ended.pid}\n")
    # (d) symlink escape: the lease's folder swapped for a symlink to a folder outside.
    p_sym = released("tester", "swapped for a symlink")
    os.rmdir(p_sym)
    os.symlink(outside, p_sym)
    # (d) a symlink in a middle part of the path: the owner folder moved out and linked back.
    p_mid = released("midlink", "symlink in the middle")
    (t / "elsewhere").mkdir()
    os.rename(root / "midlink", t / "elsewhere" / "midlink")
    os.symlink(t / "elsewhere" / "midlink", root / "midlink")
    # A symlink inside a released lease, to outside: the lease goes, the target stays.
    p_link = new("tester", "holds a symlink out")
    os.symlink(outside, os.path.join(p_link, "out"))
    os.symlink(outside / "canary", os.path.join(p_link, "canary-link"))
    run("lease", "release", p_link)
    # (d) outside the root: a record whose path was edited to a folder elsewhere.
    p_far = released("tester", "record points outside")
    far = t / "far"
    far.mkdir()
    st = os.lstat(far)
    edit("tester", os.path.basename(p_far), path=str(far), dev=st.st_dev, ino=st.st_ino)
    # (d) the root itself, through a forged record.
    p_rootrec = released("tester", "record points at the root")
    st = os.lstat(root)
    edit("tester", os.path.basename(p_rootrec), path=str(root), dev=st.st_dev, ino=st.st_ino)
    # (d) the folder replaced by another of the same name.
    p_swap = released("tester", "replaced folder")
    os.rename(p_swap, str(t / "moved-away"))
    os.mkdir(p_swap)
    # (a) no lease record: a folder made by hand under the root, and one whose record is not this tool's.
    nolease = root / "tester" / "by-hand"
    nolease.mkdir()
    p_forged = released("tester", "forged record")
    edit("tester", os.path.basename(p_forged), tool="something-else/1")
    # A released lease holding a registered worktree, clean, its HEAD on a ref: deleted, then pruned.
    p_wt = new("tester", "holds a worktree")
    git("worktree", "add", "-q", "--detach", os.path.join(p_wt, "wt"), "HEAD")
    run("lease", "release", p_wt)
    # A released lease holding a locked worktree: refused.
    p_lwt = new("tester", "holds a locked worktree")
    git("worktree", "add", "-q", "--detach", os.path.join(p_lwt, "wt"), "HEAD")
    git("worktree", "lock", os.path.join(p_lwt, "wt"))
    run("lease", "release", p_lwt)
    # [wt] One holding a worktree with an uncommitted change (an untracked file counts), and one whose
    # detached HEAD is a commit on no ref: both refused, in gc.log. [K2 list] An ignored file counts
    # too, unless it is a build output (BUILD_OUTPUTS) or in a cache folder: one with cache.ignored
    # is refused, naming it; one with web/dist, __pycache__ and a web/node_modules link only goes.
    p_dirty = new("tester", "holds a dirty worktree")
    git("worktree", "add", "-q", "--detach", os.path.join(p_dirty, "wt"), "HEAD")
    Path(p_dirty, "wt", "new-file").write_text("not committed\n")
    run("lease", "release", p_dirty)
    p_ign = new("tester", "holds a worktree with an ignored file")
    git("worktree", "add", "-q", "--detach", os.path.join(p_ign, "wt"), "HEAD")
    exclude = Path(git("rev-parse", "--path-format=absolute", "--git-common-dir").strip(), "info", "exclude")
    exclude.parent.mkdir(exist_ok=True)
    exclude.write_text("*.ignored\nweb/dist/\n__pycache__/\nweb/node_modules\nresults/\n")
    Path(p_ign, "wt", "cache.ignored").write_text("ignored\n")
    run("lease", "release", p_ign)
    p_igo = new("tester", "holds a worktree with build outputs only")
    git("worktree", "add", "-q", "--detach", os.path.join(p_igo, "wt"), "HEAD")
    for f in ("web/dist/index.html", "web/dist/assets/a.js", "tools/__pycache__/x.cpython-312.pyc"):
        Path(p_igo, "wt", f).parent.mkdir(parents=True, exist_ok=True)
        Path(p_igo, "wt", f).write_text("built\n")
    os.symlink(outside, Path(p_igo, "wt", "web", "node_modules"))
    run("lease", "release", p_igo)
    p_orph = new("tester", "holds a worktree on no ref")
    git("worktree", "add", "-q", "--detach", os.path.join(p_orph, "wt"), "HEAD")
    Path(p_orph, "wt", "README").write_text("a commit on no ref\n")
    git("commit", "-q", "-am", "detached", cwd=os.path.join(p_orph, "wt"))
    orphan_sha = git("rev-parse", "HEAD", cwd=os.path.join(p_orph, "wt")).strip()
    run("lease", "release", p_orph)
    # A git checkout inside that is not a registered worktree of the repository, with a commit of its
    # own: refused (the nested checkouts that may go are below, [r3 nested]).
    p_git = new("tester", "holds another repository")
    git("init", "-q", os.path.join(p_git, "other"))
    Path(p_git, "other", "own").write_text("its own commit\n")
    git("add", "own", cwd=os.path.join(p_git, "other"))
    git("commit", "-q", "-m", "its own", cwd=os.path.join(p_git, "other"))
    run("lease", "release", p_git)
    # A folder inside it that cannot be written (so could not be emptied): refused.
    p_ro = new("tester", "read-only inside")
    Path(p_ro, "ro").mkdir()
    Path(p_ro, "ro", "f").write_text("x")
    os.chmod(os.path.join(p_ro, "ro"), 0o555)
    run("lease", "release", p_ro)
    # [K5 frozen] A frozen plan (mode 444) in a released lease: refused, never deleted.
    p_frz = new("tester", "holds a frozen plan")
    Path(p_frz, "plan.md").write_text("frozen\n")
    os.chmod(os.path.join(p_frz, "plan.md"), 0o444)
    run("lease", "release", p_frz)

    # status: one table, holder pids.
    s = run("status").stdout
    expect(f"{holder.pid}" in s.split(os.path.basename(p_lock), 1)[1].splitlines()[0], f"status shows the lock holder pid: {s}")
    expect("no lease record" in s and "permanent" in s and "released" in s and "expired" in s and "active" in s, f"status states: {s}")

    # The dry-run: says what it would delete, deletes and writes nothing.
    before = sorted(str(p) for p in root.rglob("*"))
    d = run("gc", "--dry-run").stdout
    expect(sorted(str(p) for p in root.rglob("*")) == before, "the dry-run changed the root")
    expect(not os.path.exists(ctx.gc_log), "the dry-run wrote gc.log")
    for p in (p_rel, p_exp, p_link, p_wt, p_igo):
        expect(f"would delete {p} " in d, f"{'[K2 list] ' if p == p_igo else ''}the dry-run does not name {p}: {d}")
    expect("prune --dry-run" in d, "the dry-run did not dry-run the prune")
    # --free-below 0: never below, nothing deleted.
    f0 = run("gc", "--free-below", "0").stdout
    expect(os.path.isdir(p_rel) and "not below 0 GB" in f0, f"--free-below 0 deleted: {f0}")

    g1 = run("gc").stdout
    lines = gclines(g1)

    def refused(p, words, out=None, tag=""):
        why = (gclines(out) if out else lines).get(f"refused  {p}", "")
        expect(words in why, f"{tag}{p} not refused for {words!r}: {why or out or g1}")
        expect(os.path.lexists(p), f"{tag}refused {p} was deleted")
    for p in (p_rel, p_exp, p_link, p_wt, p_igo):
        expect(not os.path.lexists(p) and f"deleted  {p} " in g1, f"{'[K2 list] ' if p == p_igo else ''}{p} not deleted: {g1}")
    expect((outside / "canary").exists() and "its ignored files only build outputs or cache (__pycache__, web/dist, "
           "web/node_modules)" in g1, f"[K2 list] the worktree with build outputs only went without its proof: {g1}")
    refused(p_ign, f"worktree {p_ign}/wt with an ignored file that is neither a build output nor in a cache folder: cache.ignored",
            tag="[K2 list] ")
    expect(Path(p_ign, "wt", "cache.ignored").exists(), "[K2 list] an ignored file outside the list was deleted")
    refused(p_frz, f"it holds a frozen file (no write bit, a frozen plan or patch): {p_frz}/plan.md", tag="[K5 frozen] ")
    expect(os.path.isdir(p_active) and os.path.isdir(slot), "an active or permanent lease was deleted")
    refused(p_cwd, f"in use: pid {sleeper.pid} (sleep) cwd")
    refused(p_fd, f"in use: pid {fd_user.pid} (sleep) fd {p_fd}/input")
    refused(p_map, f"in use: pid {map_user.pid} ")
    expect(f" map {p_map}/mapped.bin" in lines.get(f"refused  {p_map}", ""), f"the mmap user is not seen by its map: {lines.get(f'refused  {p_map}')}")
    refused(p_exe, f"in use: pid {exe_user.pid} (sleep-copy) exe {p_exe}/sleep-copy")
    refused(p_lock, "lock")
    refused(p_pid, f"names a live process: pid {runner.pid} (sleep)")
    refused(p_sym, "symlink")
    refused(p_mid, "its path goes through a symlink")
    expect(os.path.isdir(t / "elsewhere" / "midlink" / os.path.basename(p_mid)), "a folder behind a symlinked middle part was deleted")
    expect((outside / "canary").read_text() == "must survive\n", "a symlink was followed out")
    refused(str(far), "outside the root")
    refused(str(root), "the root itself")
    refused(p_swap, "inode changed")
    refused(str(nolease), "no lease record")
    refused(p_forged, "no lease record made by this tool")
    refused(p_lwt, "locked worktree")
    refused(p_dirty, f"worktree {p_dirty}/wt with uncommitted changes (1 path(s), e.g. ?? new-file)")
    refused(p_orph, f"worktree {p_orph}/wt whose HEAD {orphan_sha[:12]} is on no ref")
    refused(p_git, f"a git checkout that is not a registered worktree of the repository: {p_git}/other")
    refused(p_ro, "not writable")
    expect(str(Path(p_wt, "wt")) not in git("worktree", "list", "--porcelain"), "gc did not prune the deleted worktree")
    expect(str(Path(p_lwt, "wt")) in git("worktree", "list", "--porcelain"), "the locked worktree was pruned")
    expect(re.search(r"not readable: \d+ process\(es\) of this user \(not dumpable\), \d+ of other users; docker: no running container$",
                     next(x for x in g1.splitlines() if x.startswith("gc: ")), re.M), f"gc's summary: {g1}")
    # gc.log: one line per deletion (time, action, path, size, owner, purpose, reason), and the
    # worktree refusals, once each.
    log = logs()
    expect(all(len(f) == 7 for f in log), f"gc.log lines of 7 fields: {log}")
    by_path = {f[2]: f for f in log if f[1] == "deleted"}
    expect(set(by_path) == {p_rel, p_exp, p_link, p_wt, p_igo, p_xdel}, f"gc.log deletions: {log}")
    expect(by_path[p_rel][4:] == ["tester", "released one", "released"] and int(by_path[p_rel][3]) >= 100_000,
           f"gc.log line of the released lease: {by_path.get(p_rel)}")
    expect(by_path[p_exp][6] == "expired" and re.match(r"^\d{4}-\d\d-\d\dT\d\d:\d\d:\d\dZ$", by_path[p_exp][0]),
           f"gc.log line of the expired lease: {by_path.get(p_exp)}")
    wtlog = [f for f in log if f[1] == "refused"]
    expect({f[2] for f in wtlog} == {p_dirty, p_orph, p_git, p_lwt, p_ign} and f"{p_dirty}/wt" in next(f[6] for f in wtlog if f[2] == p_dirty)
           and f"{p_orph}/wt" in next(f[6] for f in wtlog if f[2] == p_orph), f"[wt] gc.log does not name the refused worktrees: {wtlog}")
    run("gc", "--dry-run")
    g1b = run("gc").stdout
    expect(len([f for f in logs() if f[1] == "refused"]) == len(wtlog), "a refusal went to gc.log twice")
    refused(p_dirty, "uncommitted changes", g1b)
    # Once its user is gone, the in-use lease goes at the next gc; a second gc at once is skipped.
    sleeper.kill()
    sleeper.wait()
    with open(os.path.join(ctx.registry, ".gc.lock"), "a") as busy:
        fcntl.flock(busy, fcntl.LOCK_EX)
        expect("another gc is running" in run("gc").stdout, "a second gc ran at the same time")
    run("gc")
    expect(not os.path.exists(p_cwd), "the lease freed by its user was not deleted")
    os.killpg(holder.pid, signal.SIGKILL)
    for k in (holder, fd_user, map_user, exe_user, runner):
        k.kill()
        k.wait()
    os.chmod(os.path.join(p_ro, "ro"), 0o755)

    # The prune never drops the only reference to a commit: a missing worktree registration whose
    # HEAD is on no ref (its HEAD's log gone: its HEAD alone names that commit) is locked around it
    # (AROUND_LOCK) and unlocked after; the rest is pruned (a stale one whose HEAD is on a ref).
    # [R6-1b prune] A lock left around a prune (a gc that stopped in it) is released by the next:
    # [R7-2 around] only once the process its reason names (pid and start time) is gone; that pid
    # with another start time is another process. With a ref on that commit, it prunes.
    loose = t / "loose-wt"
    git("worktree", "add", "-q", "--detach", str(loose), "HEAD")
    (loose / "README").write_text("only here\n")
    git("commit", "-q", "-am", "loose", cwd=loose)
    loose_sha = git("rev-parse", "HEAD", cwd=loose).strip()
    os.unlink(Path(git("rev-parse", "--absolute-git-dir", cwd=loose).strip(), "logs", "HEAD"))
    shutil.rmtree(loose)
    stale = t / "stale-wt"
    git("worktree", "add", "-q", "--detach", str(stale), "base")
    shutil.rmtree(stale)

    def unlocked(p):
        return any(x.path == str(p) and not x.locked for x in worktrees(ctx))
    g2 = run("gc").stdout
    lst = git("worktree", "list", "--porcelain")
    expect(f"1 prunable kept, locked around the prune (" in g2 and f"): {loose}: its HEAD {loose_sha[:12]} is on no ref" in g2
           and re.search(r"git worktree prune: [1-9][0-9]* stale registration\(s\) removed", g2)
           and f"worktree {loose}\n" in lst and f"worktree {stale}\n" not in lst and unlocked(loose),
           f"[wt] the prune dropped the only reference to a commit, or did not prune the rest, or left its lock: {g2} {lst}")
    me = f"pid {os.getpid()} (start {proc_start(os.getpid())})"
    expect(around_lock().endswith(f"pid {os.getpid()} (start {proc_start(os.getpid())})") and around_left(AROUND_LOCK + me) is False
           and around_left(AROUND_LOCK + f"pid {os.getpid()} (start 0)") and around_left(trash_lock("/x")) is None,
           f"[R7-2 around] the reason of a lock around a prune, or its reading: {around_lock()}")
    git("worktree", "lock", "--reason", AROUND_LOCK + me, str(loose))
    g2 = run("gc").stdout
    expect(not unlocked(loose) and f"{loose} stays locked: the process that locked it around a prune ({me}) still runs" in g2,
           f"[R7-2 around] a lock around a prune whose process still runs was released: {g2}")
    git("worktree", "unlock", str(loose))
    git("worktree", "lock", "--reason", AROUND_LOCK + f"pid {os.getpid()} (start 0)", str(loose))
    g2 = run("gc").stdout
    expect(unlocked(loose) and "kept, locked around the prune" in g2, f"[R6-1b prune] a lock left around a prune stayed: {g2}")
    git("tag", "loose-kept", loose_sha)
    g2 = run("gc").stdout
    expect("git worktree prune: " in g2 and str(loose) not in git("worktree", "list", "--porcelain"), f"the prune did not run: {g2}")

    # (c) a root inside it: a process's /proc/PID/root (a fake /proc; a chroot needs privileges here).
    p_root = released("tester", "root user")
    fake = t / "fakeproc" / "4242"
    (fake / "fd").mkdir(parents=True)
    (fake / "comm").write_text("fakeroot\n")
    (fake / "maps").write_text("")
    (fake / "status").write_text(f"Uid:\t{os.getuid()}\t{os.getuid()}\t{os.getuid()}\t{os.getuid()}\n")
    os.symlink("/", fake / "cwd")
    os.symlink(p_root, fake / "root")
    os.symlink("/usr/bin/true", fake / "exe")
    with seams(PROC=str(t / "fakeproc")):
        v = judge(ctx, record(p_root), time.time(), look(), worktrees(ctx), fresh_sources(ctx))
    expect(v.action == "refuse" and v.reason.startswith(f"in use: pid 4242 (fakeroot) root {p_root}"), f"a root user was not seen: {v}")
    # (c) a POSIX lock only /proc/locks shows (its holder not readable: left out of the look).
    p_posix = released("tester", "posix lock")
    Path(p_posix, "data.bin").write_text("d")
    locker = kid([sys.executable, "-I", "-c", _POSIX_LOCKER, os.path.join(p_posix, "data.bin")], cwd=str(t),
                 stdout=subprocess.PIPE, text=True)
    ready(locker, "locked")
    rc, out, _ = inproc("gc", LOOK_SKIP={locker.pid})
    refused(p_posix, f"a lock is held on {p_posix}/data.bin (pid {locker.pid})", out)
    locker.kill()
    locker.wait()
    # Processes not readable are counted: this user's not dumpable apart from other users'.
    nd = kid([sys.executable, "-I", "-c", _NOT_DUMPABLE], stdout=subprocess.PIPE, text=True)
    ready(nd, "ready")
    with seams():
        n_own = look().unreadable_own
    expect(n_own >= 1, f"a process of this user that is not dumpable was not counted ({n_own})")
    nd.kill()
    nd.wait()
    # docker: a running container's mount source inside a folder, or around it: refused; docker
    # that answers without its mounts: every folder refused; docker not answering: said.
    p_dock = released("tester", "docker mount inside")
    Path(p_dock, "data").mkdir()
    p_dock2 = released("dockown", "under a docker mount")
    (stub / "docker-ps").write_text("c0ffee\n")
    (stub / "docker-inspect").write_text(json.dumps([{"Type": "bind", "Source": f"{p_dock}/data"},
                                                     {"Type": "bind", "Source": str(root / "dockown")}]) + "\n")
    rc, out, _ = inproc("gc", "--dry-run")
    refused(p_dock, f"a running container's mount source is inside it: {p_dock}/data", out)
    refused(p_dock2, f"it is under a running container's mount source {root / 'dockown'}", out)
    expect("docker: 1 running container(s), 2 mount source(s)" in out, f"docker's line: {out}")
    (stub / "docker-fail").write_text("")
    rc, out, _ = inproc("gc", "--dry-run")
    expect(not re.search(r"^would delete ", out, re.M) and "could not be read" in out, f"docker's mounts unreadable, yet a folder would go: {out}")
    os.unlink(stub / "docker-fail")
    (stub / "docker-down").write_text("")
    rc, out, _ = inproc("gc", "--dry-run")
    expect(f"would delete {p_dock} " in out and "docker: not answering without sudo" in out, f"docker not answering: {out}")
    os.unlink(stub / "docker-down")
    (stub / "docker-ps").write_text("")

    # A deletion step by step (in this process, its hooks between the steps).
    # [M2 identity] The folder replaced between the judgement and the rename: refused, both stay.
    p_idb = released("step", "replaced before the rename")
    Path(p_idb, "f").write_text("orig")

    def swap_before(rec):
        if rec["path"] == p_idb:
            os.rename(p_idb, str(t / "idb-orig"))
            os.mkdir(p_idb)
            Path(p_idb, "g").write_text("impostor")
    rc, out, _ = inproc("gc", HOOKS={"before_rename": swap_before})
    refused(p_idb, "replaced before the move to the trash", out)
    expect(Path(t, "idb-orig", "f").read_text() == "orig" and Path(p_idb, "g").read_text() == "impostor",
           f"[M2 identity] a folder replaced before the rename was deleted: {out}")
    # [M2 identity] What reached the trash is not the folder (swapped there): put back, nothing deleted.
    p_ida = released("step", "replaced in the trash")
    Path(p_ida, "f").write_text("orig")

    def swap_after(rec, dst):
        if rec["path"] == p_ida:
            os.rename(dst, str(t / "ida-orig"))
            os.mkdir(dst)
            Path(dst, "g").write_text("impostor")
    rc, out, _ = inproc("gc", HOOKS={"after_rename": swap_after})
    refused(p_ida, "what reached the trash was not the folder the record was made for: put back", out)
    expect(Path(t, "ida-orig", "f").read_text() == "orig" and Path(p_ida, "g").read_text() == "impostor",
           f"[M2 identity] a folder swapped in the trash was deleted: {out}")
    # [M2 identity] In the trash, judged again in full: a pid file naming a live process (only the
    # walk sees it) and a user there: put back where it was, its record as before.
    for purpose, what in (("pid file in the trash", "pid"), ("user in the trash", "user")):
        p = released("step", purpose)
        Path(p, "f").write_text("x")
        late = kid(["sleep", "120"], cwd=str(t))

        def after_move(rec, p=p, what=what, late=late):
            if rec["path"] == p:
                if what == "pid":
                    Path(rec["trash"], "late.pid").write_text(f"{late.pid}\n")
                else:
                    kids.append(subprocess.Popen(["sleep", "120"], cwd=rec["trash"]))
        rc, out, _ = inproc("gc", HOOKS={"after_move": after_move})
        r = record(p)
        expect(os.path.isdir(p) and Path(p, "f").exists() and r and r["state"] == "released" and "trash" not in r
               and "(seen in the trash) (put back where it was)" in gclines(out).get(f"refused  {p}", ""),
               f"[M2 identity] a folder with a {what} found in the trash was not put back: {out} {r}")
        expect(any(f[1] == "put-back" and f[2] == p for f in logs()), f"no put-back line in gc.log for {p}")
        late.kill()
        late.wait()
        for k in kids[-1:]:
            if what == "user":
                k.kill()
                k.wait()
        Path(p, "late.pid").unlink(missing_ok=True)
    # [M4 put-back] It cannot be put back: a folder made at its place meanwhile (full, or empty: never
    # replaced): HELD IN TRASH, said, in gc.log and status; gc goes on with the other records and the
    # prune; the next gc judges it in full again and deletes it there.
    # (No plain rename(2) is left anywhere, so ENOTEMPTY cannot happen: [N4] with no renameat2, the
    # put-back fails as a whole, and nothing moves.)
    # [R5-4 prune] While it is held, the worktree of the full one and of the one with no atomic
    # rename, registered at the path it had (prunable now), keeps its registration until the folder
    # is judged: [R6-1b prune] gc locked it before the move (TRASH_LOCK, naming the trash path), the
    # prune runs and leaves it; once the folder is put back, it is unlocked; once it is deleted, it
    # is unlocked and pruned.
    for variant in ("full", "empty", "no atomic rename"):
        p_ne = released("hold", f"cannot be put back ({variant})")
        Path(p_ne, "f").write_text("x")
        if variant in ("full", "no atomic rename"):
            git("worktree", "add", "-q", "--detach", os.path.join(p_ne, "wt"), "HEAD")
        p_after = released("hold", f"deleted after it ({variant})")
        edit("hold", os.path.basename(p_after), released=time.time() + 60)   # later in gc's order
        users = []

        def block(rec, p_ne=p_ne, variant=variant, users=users):
            if rec["path"] == p_ne:
                users.append(kid(["sleep", "120"], cwd=rec["trash"]))
                wait_for(lambda: os.readlink(f"/proc/{users[0].pid}/cwd") == rec["trash"], "the user in the trash")
                if variant == "no atomic rename":
                    g["RENAMEAT2"] = False   # for its put-back (and back for the next record, below)
                else:
                    os.mkdir(p_ne)
                    if variant == "full":
                        Path(p_ne, "new").write_text("someone's")
        rc, out, err = inproc("gc", HOOKS={"after_move": block, "before_delete": lambda rec, p_after=p_after:
                                           rec["path"] == p_after and g.update(RENAMEAT2=True)})
        r = record(p_ne)
        expect(r and r["state"] == "held-in-trash" and os.path.isdir(r["trash"]) and Path(r["trash"], "f").exists()
               and f"HELD IN TRASH {p_ne}: " in out and "HELD IN TRASH" in err,
               f"[M4 put-back] a folder that could not be put back ({variant}) is not held in the trash: {out} {err} {r}")
        expect(variant != "no atomic rename" or ("ENOSYS" in r.get("put_back_error", "") and not os.path.exists(p_ne)),
               f"[N4 rename] the put-back without renameat2 did something else: {r}")
        expect(variant == "no atomic rename" or "EEXIST" in r.get("put_back_error", ""), f"[M4 put-back] not EEXIST: {r}")
        expect(variant != "empty" or os.listdir(p_ne) == [], "an empty folder at the place was replaced")
        expect(not os.path.exists(p_after) and f"deleted  {p_after} " in out,
               f"[M4 put-back] gc did not go on after a folder it could not put back ({variant}): {out}")
        expect("git worktree prune: " in out and (variant == "empty" or any(
               x.path == f"{p_ne}/wt" and x.locked and x.lock_reason == trash_lock(r["trash"]) for x in worktrees(ctx))),
               f"[R6-1b prune] the worktree of a folder held in the trash lost its registration or its lock ({variant}): {out}")
        expect(any(f[1] == "held-in-trash" and f[2] == p_ne for f in logs()), f"no held-in-trash line in gc.log: {logs()}")
        expect("HELD IN TRASH" in run("status", "--no-size").stdout, "status does not show the folder held in the trash")
        rc, out, _ = inproc("gc")
        if variant == "no atomic rename":   # renameat2 is back: the held folder, still in use, goes back
            expect(record(p_ne)["state"] == "released" and Path(p_ne, "f").exists(), f"[N4 rename] a held folder was not put back: {out}")
            # [R6-1b put back] its worktree is unlocked as it goes back (its record ended), not pruned.
            expect("(put back where it was); its worktrees: git worktree prune: " in out
                   and any(x.path == f"{p_ne}/wt" and not x.locked for x in worktrees(ctx)),
                   f"[R6-1b put back] the worktree of a folder put back was not unlocked at once: {out}")
        else:
            expect(record(p_ne)["state"] == "held-in-trash" and os.path.isdir(r["trash"]), f"a held folder with its user was deleted: {out}")
        users[0].kill()
        users[0].wait()
        rc, out, _ = inproc("gc")
        expect(record(p_ne) is None and not os.path.exists(r["trash"]) and (variant == "no atomic rename" or os.path.isdir(p_ne)),
               f"the next gc did not judge the held folder again and delete it in the trash: {out}")
        expect(variant == "empty" or f"worktree {p_ne}/wt\n" not in git("worktree", "list", "--porcelain"),
               f"[R5-4 prune] the held folder's worktree was not pruned once the folder went: {out}")
        if os.path.isdir(p_ne):
            shutil.rmtree(p_ne)
    # [N4 rename] No renameat2 RENAME_NOREPLACE (an old kernel, a filesystem without it): never a
    # check-then-rename, nothing deleted, said.
    p_nr = released("step", "no atomic rename")
    rc, out, _ = inproc("gc", RENAMEAT2=False)
    expect(os.path.isdir(p_nr) and record(p_nr)["state"] == "released"
           and not any(n.startswith(f"step.{os.path.basename(p_nr)}.") for n in os.listdir(ctx.trash))
           and "not deleted: no renameat2 here: nothing moved" in gclines(out).get(f"refused  {p_nr}", ""),
           f"[N4 rename] gc without an atomic rename moved or deleted: {out}")
    # Resuming a "deleting" record (a gc that stopped after the move): judged in full there, deleted.
    p_res = released("step", "a gc stopped after the move")
    os.makedirs(ctx.trash, exist_ok=True)
    trash_res = os.path.join(ctx.trash, "step.res.0.000000")
    os.rename(p_res, trash_res)
    edit("step", os.path.basename(p_res), state="deleting", trash=trash_res, before_state="released", moved=time.time(),
         top_ctime=time.time() - 10, deleting_reason="released")
    # A gc that stops before it (--max-seconds 0) leaves it in the trash; [R6-1b prune] the prune runs.
    rc, out, _ = inproc("gc", "--max-seconds", "0")
    expect(os.path.isdir(trash_res) and "git worktree prune: " in out, f"[R6-1b prune] gc left a record in the trash, or no prune: {out}")
    rc, out, _ = inproc("gc")
    expect(record(p_res) is None and not os.path.exists(trash_res) and f"deleted  {trash_res} (in the trash" in out,
           f"a deleting record was not resumed: {out}")
    # Renewed during gc: kept, still active.
    p_ren = new("step", "renewed during gc")
    edit("step", os.path.basename(p_ren), expires=time.time() - 30)
    rc, out, _ = inproc("gc", HOOKS={"before_delete": lambda rec: rec["path"] == p_ren and renew(ctx, p_ren, 1.0)})
    expect(os.path.isdir(p_ren) and record(p_ren)["expires"] > time.time() and "changed during gc (renewed?)" in out,
           f"a lease renewed during gc was deleted: {out}")
    # A record, or a folder, gone during gc: done, said, logged; gc goes on to the prune.
    p_vr = released("step", "record vanishes")
    p_vf = released("step", "folder vanishes")
    edit("step", os.path.basename(p_vf), released=time.time() + 60)

    def vanish(rec):
        if rec["path"] == p_vr:
            os.unlink(rec["_file"])
        if rec["path"] == p_vf:
            os.rmdir(p_vf)
    rc, out, _ = inproc("gc", HOOKS={"before_delete": vanish})
    expect(rc == 0 and f"gone     {p_vr}: its record vanished" in out and f"gone     {p_vf}: its folder vanished" in out
           and "git worktree prune: " in out and record(p_vf) is None, f"a record or folder gone during gc: {out}")
    expect({p_vr, p_vf} <= {f[2] for f in logs() if f[1] == "gone"}, "no gc.log line for what vanished")
    os.rmdir(p_vr)
    # An error in one record: said, counted, gc goes on (exit 1).
    p_err = released("step", "error")
    p_ok = released("step", "fine after the error")
    edit("step", os.path.basename(p_ok), released=time.time() + 60)

    def boom(rec):
        if rec["path"] == p_err:
            raise OSError(errno.EIO, "planted error")
    rc, out, err = inproc("gc", HOOKS={"before_delete": boom})
    expect(rc == 1 and "error: OSError" in gclines(out).get(f"refused  {p_err}", "") and not os.path.exists(p_ok)
           and "git worktree prune: " in out, f"[M4 gc goes on] an error in one record stopped gc: {rc} {out} {err[-300:]}")
    rc, out, _ = inproc("gc")
    # --max-seconds 0: stops at the first record boundary, said; the prune still runs.
    p_late = released("step", "after the time")
    rc, out, _ = inproc("gc", "--max-seconds", "0")
    expect(os.path.isdir(p_late) and "stopped at a record boundary (--max-seconds 0)" in out and "git worktree prune" in out,
           f"--max-seconds 0: {out}")
    # SIGTERM during a deletion: that record is finished, gc stops at the next boundary (exit 143).
    p_t2 = released("step", "after the signal")
    edit("step", os.path.basename(p_t2), released=time.time() + 60)
    sys.stdout.flush()   # what the test printed is in its log if this signal kills it (inproc's output is captured)
    rc, out, _ = inproc("gc", HOOKS={"before_delete": lambda rec: rec["path"] == p_late and os.kill(os.getpid(), signal.SIGTERM)})
    expect(rc == 143 and not os.path.exists(p_late) and os.path.isdir(p_t2) and "stopped at a record boundary (signal 15)" in out
           and "git worktree prune" in out, f"SIGTERM did not stop gc at the next record boundary: {rc} {out}")

    # with: SCRATCH and KEEP set, the exit code carried, the lease released and deleted on exit.
    keep = t / "keep"
    r = run("with", "--owner", "job", "--purpose", "with ok", "--keep", str(keep), "--",
            "sh", "-c", 'test -d "$SCRATCH" && echo "$SCRATCH" > "$KEEP/where" && touch "$SCRATCH/f" && exit 7', ok=None)
    expect((keep / "where").is_file(), f"with's command did not run with SCRATCH and KEEP: {r.returncode} {r.stderr}")
    where = (keep / "where").read_text().strip()
    expect(r.returncode == 7, f"with did not carry the exit code: {r.returncode} {r.stderr}")
    expect(where.startswith(str(root / "job")) and not os.path.exists(where), f"with left its lease {where}: {r.stderr}")
    expect(not [x for x in load_records(ctx) if x.get("path") == where], "with left its lease record")
    expect([f[1:3] for f in logs()][-1] == ["deleted", where], "with's deletion is not in gc.log")
    # with, on SIGTERM: forwarded to CMD, then the lease released and deleted.
    w = kid([sys.executable, "-I", str(Path(__file__).resolve()), "--root", str(root), "--repo", str(repo),
             "with", "--owner", "job", "--purpose", "with term", "--", "sleep", "60"],
            stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True, env=base_env)
    wait_for(lambda: any(x.get("purpose") == "with term" and x.get("state") == "active" for x in load_records(ctx)),
             "with's lease")
    termed = next(x for x in load_records(ctx) if x.get("purpose") == "with term")
    expect(flock_held(ctx.hold_file("job", termed["id"])), "with does not hold its lease")
    with seams():
        wait_for(lambda: any(u[1] == "sleep" for u in look(docker=False).uses if u[2] == "fd" and inside(u[3], ctx.registry)),
                 "with's command")
    w.send_signal(signal.SIGTERM)
    _, err = w.communicate(timeout=20)
    expect(w.returncode == 128 + signal.SIGTERM, f"with on SIGTERM exited {w.returncode}: {err}")
    expect(not os.path.exists(termed["path"]) and "deleted" in err, f"with left its lease after SIGTERM: {err}")
    # with: a process of the run left behind in the lease keeps it (released), until it is gone.
    r = run("with", "--owner", "job", "--purpose", "with straggler", "--", "sh", "-c",
            'cd "$SCRATCH" && sleep 60 > /dev/null 2>&1 & echo $!', ok=True)
    straggler = int(r.stdout.strip())
    left = next(x for x in load_records(ctx) if x.get("purpose") == "with straggler")
    expect(left["state"] == "released" and os.path.isdir(left["path"]) and "kept for a later gc" in r.stderr,
           f"with deleted a lease still in use: {r.stderr}")
    os.kill(straggler, signal.SIGKILL)

    def straggler_gone():
        try:
            return ("zombie" in Path(f"/proc/{straggler}/status").read_text().lower()
                    or not inside(os.readlink(f"/proc/{straggler}/cwd"), left["path"]))
        except (FileNotFoundError, ProcessLookupError):   # gone between the reads: it exited
            return True
    wait_for(straggler_gone, "the straggler to exit")
    run("gc")
    expect(not os.path.exists(left["path"]), "gc did not delete the lease its straggler left")
    # with racing gc: its cleanup waits for gc's lock (the lease stays while a gc holds it), then deletes.
    with open(os.path.join(ctx.registry, ".gc.lock"), "a") as busy:
        fcntl.flock(busy, fcntl.LOCK_EX)
        w = kid([sys.executable, "-I", str(Path(__file__).resolve()), "--root", str(root), "--repo", str(repo),
                 "with", "--owner", "job", "--purpose", "with races gc", "--", "true"],
                stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True, env=base_env)
        wait_for(lambda: any(x.get("purpose") == "with races gc" and x.get("state") == "released" for x in load_records(ctx)),
                 "with's release")
        time.sleep(0.5)
        raced = next(x for x in load_records(ctx) if x.get("purpose") == "with races gc")
        expect(os.path.isdir(raced["path"]) and w.poll() is None, "with deleted its lease while a gc held gc's lock")
    _, err = w.communicate(timeout=30)
    expect(w.returncode == 0 and not os.path.exists(raced["path"]) and "deleted" in err, f"with after gc's lock: {w.returncode} {err}")
    # with: a cleanup that fails (the command took its own record) is said; the exit status is CMD's.
    r = run("with", "--owner", "job", "--purpose", "with loses its record", "--", "sh", "-c",
            'rm -f "$(dirname "$(dirname "$SCRATCH")")/.leases/job/$(basename "$SCRATCH").json"; exit 5', ok=None)
    expect(r.returncode == 5 and "cleanup of lease job/" in r.stderr and "failed" in r.stderr, f"with's failed cleanup: {r.returncode} {r.stderr}")

    # adopt: the reviewed list, its refusals, then gc deletes what it adopted. Rule K: a listed folder
    # goes only as a unit (here cache folders and registered worktrees); a plain one is refused
    # whole and its units are judged one by one. (In this process: CLOCK says when "now" is.)
    tgt = repo / "code" / "target-old"

    def cachedir(p, f="tmp/vigil-uplink-f", text="old"):   # a cache folder: the tag with the signature, cargo's layout
        # (a name in tmp/ is one a test of the repository makes there: TMP_NAMES)
        Path(p, f).parent.mkdir(parents=True, exist_ok=True)
        Path(p, "CACHEDIR.TAG").write_bytes(CACHEDIR_SIGNATURE + b"\n# This file is a cache directory tag created by cargo.\n")
        Path(p, f).write_text(text)
        return Path(p)
    cachedir(tgt / "old", "debug/deep/f")
    (tgt / "old" / "debug" / "deep" / "f").write_bytes(b"y" * 50_000)
    cachedir(tgt / "inuse")
    git("worktree", "add", "-q", "--detach", str(tgt / "wt"), "HEAD")
    (tgt / "holder").mkdir()
    git("worktree", "add", "-q", "--detach", str(tgt / "holder" / "wt"), "HEAD")
    (tgt / "dirty").mkdir()
    git("worktree", "add", "-q", "--detach", str(tgt / "dirty" / "wt"), "HEAD")
    Path(tgt, "dirty", "wt", "README").write_text("changed\n")
    (tgt / "orphan").mkdir()
    git("worktree", "add", "-q", "--detach", str(tgt / "orphan" / "wt"), "HEAD")
    Path(tgt, "orphan", "wt", "README").write_text("on no ref\n")
    git("commit", "-q", "-am", "adopt orphan", cwd=tgt / "orphan" / "wt")
    for n in ("swapped", "rewritten", "again", "chmodded"):
        cachedir(tgt / n)
    (repo / "code" / "nottarget").mkdir()
    os.symlink(tgt / "old", tgt / "via-link")
    user = kid(["sleep", "120"], cwd=str(tgt / "inuse"))
    # [N5 clock] "now" for adopt and the first gc: 6 h and 0.1 s after the old fixtures were written;
    # what is written from here on (0.5 s or more later) is under the quiet time then.
    t_old = time.time()

    def at_old():
        return t_old + SIX + 0.1
    time.sleep(0.5)   # an order, not a race: a later write is only ever later
    cachedir(tgt / "fresh", text="new")
    # [M1 quiet] Written now with old mtimes (as git archive or cp -a leave them): only its ctime is new.
    cachedir(tgt / "archived", text="from an archive")
    old_t = time.time() - 7 * 3600
    for p in (tgt / "archived" / "tmp" / "vigil-uplink-f", tgt / "archived" / "tmp", tgt / "archived" / "CACHEDIR.TAG", tgt / "archived"):
        os.utime(p, (old_t, old_t))
    listing = t / "list.txt"
    entries = [tgt / "old", tgt / "fresh", tgt / "inuse", tgt / "wt", repo / "code" / "nottarget", outside,
               tgt / "via-link", tgt / "missing", root, root / "tester", tgt / "old" / "debug" / "deep", tgt / "holder",
               tgt / "dirty", tgt / "orphan", tgt / "swapped", tgt / "rewritten", tgt / "again", tgt / "archived",
               tgt / "chmodded"]
    listing.write_text("# reviewed\n" + "".join(f"{p}\n" for p in entries))
    base = ["adopt", "--list", str(listing), "--owner", "legacy", "--purpose", "class A test", "--released"]

    def swap_walked(path):   # [M2 identity] the folder replaced during adopt's walk
        if path == str(tgt / "swapped"):
            os.rename(path, str(t / "swapped-orig"))
            os.mkdir(path)
    rc, d, _ = inproc(*base, "--dry-run", HOOKS={"adopt_walked": swap_walked}, CLOCK=at_old)
    expect(not any(x.get("owner") == "legacy" for x in load_records(ctx)), "adopt --dry-run wrote a record")
    unit_line = "not a unit (no cache directory tag, not a checkout); its units are judged one by one"
    want = {tgt / "fresh": "written", tgt / "inuse": "in use",
            repo / "code" / "nottarget": "outside", outside: "outside", tgt / "via-link": "symlink",
            tgt / "missing": "gone", root: "scratch root", root / "tester": "scratch root", tgt / "old" / "debug" / "deep": "overlaps",
            tgt / "dirty" / "wt": "with uncommitted changes", tgt / "orphan" / "wt": "is on no ref",
            tgt / "holder": unit_line, tgt / "dirty": unit_line, tgt / "orphan": unit_line,
            tgt / "swapped": "its device or inode changed during its walk", tgt / "archived": "; mtime or ctime), under"}
    tags = {tgt / "swapped": "[M2 identity] ", tgt / "archived": "[M1 quiet] ", tgt / "holder": "[K3 plain] ",
            tgt / "dirty": "[K3 plain] ", tgt / "orphan": "[K3 plain] "}
    # The units first, then the plain folders, then the other refusals: a fault in rule K fails a [K] test.
    for p, unit, tag in ((tgt / "old", "cache", "[K1]"), (tgt / "wt", "worktree", "[K1]"),
                         (tgt / "holder" / "wt", "worktree", "[K3 one by one]")):
        expect(re.search(rf"^would adopt +[0-9.]+ GB  {re.escape(str(p))}  \({re.escape(UNIT_TEXT[unit])}\)", d, re.M),
               f"{tag} adopt dry-run does not take {p} as {unit}: {d}")
    for p, words in sorted(want.items(), key=lambda kv: kv[1] != unit_line):
        line = next((x for x in d.splitlines() if x.startswith(f"refused  {p}:")), "")
        expect(words in line, f"{tags.get(p, '')}adopt did not refuse {p} for {words!r}: {d}")
    expect(re.search(r"^adopt: would adopt 6 of 12 unit\(s\), [0-9.]+ GB; refused 16 \([0-9.]+ GB\); skipped 0 \(0.0 GB\); "
                     r"beside the units 0 file\(s\), 0.0 GB, kept; not readable: ", d, re.M), f"adopt summary: {d}")
    run("adopt", "--list", str(listing), "--owner", "legacy", "--purpose", "class A test", ok=False)   # no --released
    run("adopt", "--list", str(listing), "--discover", "--owner", "legacy", "--purpose", "x", "--released", ok=False)
    rc, d, _ = inproc(*base, CLOCK=at_old)
    adopted = {x["path"]: x for x in load_records(ctx) if x.get("owner") == "legacy"}
    st = os.lstat(tgt / "old")
    expect(set(adopted) == {str(tgt / n) for n in ("old", "wt", "holder/wt", "rewritten", "again", "chmodded")}
           and (adopted[str(tgt / "old")]["dev"], adopted[str(tgt / "old")]["ino"]) == (st.st_dev, st.st_ino)
           and adopted[str(tgt / "old")]["unit"] == "cache" and adopted[str(tgt / "wt")]["unit"] == "worktree"
           and adopted[str(tgt / "old")]["quiet_hours"] == ADOPT_QUIET_HOURS, f"adopt's records: {d} {adopted}")
    # [M1 quiet] An adopted folder written again before gc, or only chmodded (its ctime alone new):
    # held by the quiet time, not deleted; and one written while it is in the trash (after the
    # move): held, put back.
    (tgt / "rewritten" / "tmp" / "vigil-uplink-g").write_text("written after adopt")
    os.chmod(tgt / "chmodded" / "tmp" / "vigil-uplink-f", 0o600)

    def write_in_trash(rec):
        if rec["path"] == str(tgt / "again"):
            Path(rec["trash"], "tmp", "vigil-uplink-late").write_text("written in the trash")
    rc, g3, _ = inproc("gc", HOOKS={"after_move": write_in_trash}, CLOCK=at_old)
    expect(not (tgt / "old").exists() and not (tgt / "holder" / "wt").exists() and not (tgt / "wt").exists()
           and f"deleted  {tgt / 'old'} " in g3, f"adopted folder not deleted: {g3}")
    expect((tgt / "holder").is_dir(), f"[K3 plain] the plain folder that held a unit was deleted: {g3}")
    expect((tgt / "rewritten" / "tmp" / "vigil-uplink-g").exists() and "under its quiet time" in gclines(g3).get(f"held     {tgt / 'rewritten'}", ""),
           f"[M1 quiet] an adopted folder written after adopt was not held by the quiet time: {g3}")
    expect((tgt / "chmodded" / "tmp" / "vigil-uplink-f").exists()
           and f"({tgt / 'chmodded' / 'tmp' / 'vigil-uplink-f'}), under its quiet time" in gclines(g3).get(f"held     {tgt / 'chmodded'}", ""),
           f"[M1 quiet] an adopted folder whose ctime alone is new was not held by the quiet time: {g3}")
    expect((tgt / "again" / "tmp" / "vigil-uplink-late").exists() and record(str(tgt / "again"))["state"] == "released"
           and "under its quiet time" in gclines(g3).get(f"refused  {tgt / 'again'}", ""),
           f"[M1 quiet] an adopted folder written in the trash was not held and put back: {g3}")
    expect((tgt / "fresh").exists() and (tgt / "inuse").exists() and (tgt / "dirty" / "wt" / "README").exists()
           and (tgt / "orphan").exists(), "gc deleted a folder adopt refused")
    wl = git("worktree", "list", "--porcelain")
    expect(str(tgt / "holder" / "wt") not in wl and f"{tgt / 'wt'}\n" not in wl, "the adopted worktrees were not pruned")
    expect(any(f[2] == str(tgt / "old") and f[1] == "deleted" and f[4:] == ["legacy", "class A test", "released"] for f in logs()),
           "gc.log has no legacy line")
    t_last = time.time()
    rc, g4, _ = inproc("gc", CLOCK=lambda: t_last + SIX + 1)
    expect(not (tgt / "rewritten").exists() and not (tgt / "again").exists() and not (tgt / "chmodded").exists(),
           f"quiet adopted folders were not deleted: {g4}")
    user.kill()
    user.wait()

    # [flock alone] A lock only flock sees: its holder not dumpable (its /proc fd list unreadable)
    # and, as /proc/locks shows every lock, a look without /proc (an empty fake one): refused.
    p_nd = released("r3", "flock by a process gc cannot read")
    lockp = os.path.join(p_nd, "run.lock")
    Path(lockp).touch()
    ndl = kid([sys.executable, "-I", "-c", _FLOCKER, lockp, "undumpable"], cwd=str(t), stdout=subprocess.PIPE, text=True)
    ready(ndl, "locked")
    with seams():
        expect(not any(u[0] == ndl.pid for u in look(docker=False).uses), "the non-dumpable flock holder's fds were read")
    empty = t / "emptyproc"
    (empty / "self").mkdir(parents=True)
    (empty / "locks").write_text("")
    (empty / "self" / "mountinfo").write_text("")
    rc, out, _ = inproc("gc", PROC=str(empty))
    refused(p_nd, f"lock held: {lockp} (flock)", out)
    ndl.kill()
    ndl.wait()
    # [hold file] An expired lease held only by the flock on its hold file (no cwd, no file inside):
    # refused.
    p_hold = new("r3", "held by its hold file only")
    edit("r3", os.path.basename(p_hold), expires=time.time() - 60)
    hl = kid([sys.executable, "-I", "-c", _FLOCKER, ctx.hold_file("r3", os.path.basename(p_hold)), "dumpable"],
             cwd=str(t), stdout=subprocess.PIPE, text=True)
    ready(hl, "locked")
    rc, out, _ = inproc("gc")
    refused(p_hold, "its lease is held", out)
    hl.kill()
    hl.wait()
    # [fresh look] A user that comes after the judgement, just before the move: seen by the look
    # taken then, so never moved (no put-back).
    p_fl = released("r3", "a user just before the move")
    late_users = []

    def enter(rec):
        if rec["path"] == p_fl and not late_users:
            late_users.append(kid(["sleep", "120"], cwd=p_fl))
            wait_for(lambda: os.readlink(f"/proc/{late_users[0].pid}/cwd") == p_fl, "the late user")
    rc, out, _ = inproc("gc", HOOKS={"before_delete": enter})
    expect(os.path.isdir(p_fl) and "(seen just before the move to the trash: not moved)" in gclines(out).get(f"refused  {p_fl}", "")
           and not any(f[1] == "put-back" and f[2] == p_fl for f in logs()),
           f"[fresh look] a user that came just before the move was not seen by a fresh look: {out}")
    late_users[0].kill()
    late_users[0].wait()
    # [N1 docker] A container that mounts the folder after the judgement: docker names its source by
    # the path before the move, and the judgement in the trash sees it: put back.
    p_dk = released("r3", "a docker mount comes")

    def mount_now(rec):
        if rec["path"] == p_dk:
            (stub / "docker-ps").write_text("c0ffee\n")
            (stub / "docker-inspect").write_text(json.dumps([{"Type": "bind", "Source": f"{p_dk}/data"}]) + "\n")
    rc, out, _ = inproc("gc", HOOKS={"after_move": mount_now})
    r = record(p_dk)
    expect(os.path.isdir(p_dk) and r and r["state"] == "released"
           and f"a running container's mount source is inside it: {p_dk}/data (seen in the trash) (put back where it was)"
           in gclines(out).get(f"refused  {p_dk}", ""), f"[N1 docker] a mount on the folder's path, seen in the trash, did not put it back: {out}")
    (stub / "docker-ps").write_text("")
    # [SAME] The record's path, device or inode changed (each alone) between the judgement and the
    # move: kept, never moved.
    for fld in ("path", "dev", "ino"):
        p = released("same", f"its {fld} changed")
        was = record(p)[fld]

        def change(rec, p=p, fld=fld):
            if rec["path"] == p:
                cur = json.loads(Path(rec["_file"]).read_text())
                cur[fld] = cur[fld] + "-elsewhere" if fld == "path" else cur[fld] + 1
                Path(rec["_file"]).write_text(json.dumps(cur))
        rc, out, _ = inproc("gc", HOOKS={"before_delete": change})
        expect(os.path.isdir(p) and f"refused  {p}: its lease changed during gc (renewed?): kept" in out
               and not any(f[2] == p and f[1] in ("put-back", "deleted") for f in logs()),
               f"[SAME {fld}] a record whose {fld} changed during gc was moved: {out}")
        edit("same", os.path.basename(p), **{fld: was})
    # [N3 put-back] A record in the trash whose places are not this tool's: never moved, refused,
    # in gc.log, the record as it is: a trash path outside the trash, one through a symlink, and a
    # path outside its area.
    victim = t / "victim"
    victim.mkdir()
    (victim / "keep").write_text("must not move\n")
    os.makedirs(ctx.trash, exist_ok=True)
    linked = os.path.join(ctx.trash, "forge.link")
    os.symlink(victim, linked)
    real_t = os.path.join(ctx.trash, "forge.real")
    os.mkdir(real_t)
    (Path(real_t) / "f").write_text("in the trash\n")
    for name, trash, path, words in (("outside", str(victim), None, f"is not directly in {ctx.trash}"),
                                     ("symlink", linked, None, "it is a symlink"),
                                     ("area", real_t, str(outside / "dest"), "outside the root: a lease's folder is")):
        p = released("forge", f"forged: {name}")
        os.rmdir(p)
        edit("forge", os.path.basename(p), state="deleting", trash=trash, before_state="released", moved=time.time(),
             **({"path": path} if path else {}))
        rc, out, _ = inproc("gc")
        rr = next(x for x in load_records(ctx) if x.get("purpose") == f"forged: {name}")
        expect((victim / "keep").exists() and os.path.isdir(real_t) and not os.path.lexists(p) and not (outside / "dest").exists()
               and rr["state"] == "deleting" and any(f[1] == "refused" and words in f[6] for f in logs()),
               f"[N3 put-back] a forged record ({name}) moved a folder: {out} {rr}")
        os.unlink(rr["_file"])
    os.unlink(linked)
    shutil.rmtree(real_t)
    # [F14 max-seconds] --max-seconds inside a deletion: it stops between two top entries (the clock
    # moves 100 s while the first is deleted); the record stays deleting. [F4 half deleted] Judged
    # again with a user in the trash: kept there, never put back half deleted; once the user is
    # gone, the next gc finishes it.
    p_slow = released("r3", "a slow deletion")
    for n in ("a", "b", "c"):
        Path(p_slow, n).write_text(n)
    tick = [0.0]

    def slow(path, name):
        if name == "a":
            tick[0] += 100.0
    rc, out, _ = inproc("gc", "--max-seconds", "50", HOOKS={"rmtree_entry": slow}, MONO=lambda: tick[0])
    r = record(p_slow)
    expect(r and r["state"] == "deleting" and r.get("rm_started") and not os.path.exists(os.path.join(r["trash"], "a"))
           and os.path.exists(os.path.join(r["trash"], "b")) and "--max-seconds passed during its deletion" in out,
           f"[F14 max-seconds] --max-seconds was not honoured inside a deletion: {out} {r}")
    in_trash = kid(["sleep", "120"], cwd=r["trash"])
    wait_for(lambda: os.readlink(f"/proc/{in_trash.pid}/cwd") == r["trash"], "the user in the trash")
    rc, out, _ = inproc("gc")
    r2 = record(p_slow)
    expect(not os.path.lexists(p_slow) and r2 and r2["state"] == "deleting" and os.path.isdir(r["trash"])
           and "half deleted: kept in the trash" in out, f"[F4 half deleted] a half-deleted folder was put back: {out} {r2}")
    in_trash.kill()
    in_trash.wait()
    rc, out, _ = inproc("gc")
    expect(record(p_slow) is None and not os.path.exists(r["trash"]), f"[F4 half deleted] the next gc did not finish it: {out}")
    # [F4 resume] An adopted folder half deleted: its own deletion made its mtime new and took its
    # cache tag first, which is no reason to stop: the next gc finishes it (judged on users and
    # identity, not its quiet time nor its unit).
    half = repo / "code" / "target-half"
    for n in ("debug/a", "release/b"):
        cachedir(half, n)
    t_h = time.time()
    listing_h = t / "list-half.txt"
    listing_h.write_text(f"{half}\n")
    rc, d, _ = inproc("adopt", "--list", str(listing_h), "--owner", "legacy", "--purpose", "half", "--released",
                      CLOCK=lambda: t_h + SIX + 1)
    tick[0] = 0.0

    def slow_tag(path, name):
        if name == "CACHEDIR.TAG":
            tick[0] += 100.0
    rc, out, _ = inproc("gc", "--max-seconds", "50", HOOKS={"rmtree_entry": slow_tag}, MONO=lambda: tick[0], CLOCK=lambda: t_h + SIX + 1)
    r = record(str(half))
    expect(r and r["state"] == "deleting", f"[F4 resume] the adopted folder's deletion did not stop partway: {d} {out} {r}")
    os.utime(r["trash"], (t_h + SIX, t_h + SIX))   # its deletion changed it 1 s before the next gc's now
    rc, out, _ = inproc("gc", CLOCK=lambda: t_h + SIX + 1)
    expect(record(str(half)) is None and not os.path.exists(r["trash"]) and not half.exists(),
           f"[F4 resume] a half-deleted adopted folder was not finished: {out}")
    # [F7 with] A signal while `with` cleans up: the cleanup goes on to its end; the exit status is CMD's.
    # The marker, flushed first, is the log's last line if that signal kills the test itself.
    print("[F7 with] signalling itself", flush=True)
    rc, out, err = inproc("with", "--owner", "job", "--purpose", "signal in the cleanup", "--", "sh", "-c", "exit 3",
                          HOOKS={"before_delete": lambda rec: rec.get("purpose") == "signal in the cleanup"
                                 and os.kill(os.getpid(), signal.SIGTERM)})
    expect(rc == 3 and "during the cleanup: the cleanup went on to its end" in err
           and not any(x.get("purpose") == "signal in the cleanup" for x in load_records(ctx)),
           f"[F7 with] a signal during with's cleanup cut it short or changed the exit status: {rc} {err}")
    # [in-use skip] A launcher run from <root>/bin (tools/verify_slot.sh's copy) whose child is in a
    # slot: left out with --skip-tree; anyone else there is named. bin/ is no lease: gc lists nothing of
    # it, and no lease takes its name.
    bindir = root / "bin"
    bindir.mkdir()
    (bindir / "launcher.sh").write_text('#!/bin/sh\ncd "$1" && sleep 120\n')
    os.chmod(bindir / "launcher.sh", 0o755)
    p_slot = new("r3", "a slot")
    la = kid(["sh", str(bindir / "launcher.sh"), p_slot], start_new_session=True)
    wait_for(lambda: run("in-use", p_slot, ok=None).returncode == 1, "the launcher's child in the slot")
    r = run("in-use", "--skip-tree", str(la.pid), p_slot)
    other = kid(["sleep", "120"], cwd=p_slot)
    wait_for(lambda: os.readlink(f"/proc/{other.pid}/cwd") == p_slot, "the other user")
    r2 = run("in-use", "--skip-tree", str(la.pid), p_slot, ok=False)
    expect("none of 1 path(s) in use" in r.stdout and f"pid {other.pid} " in r2.stdout and f"pid {la.pid} " not in r2.stdout,
           f"[in-use skip] in-use's --skip-tree with a launcher from bin/: {r.stdout} / {r2.stdout}")
    os.killpg(la.pid, signal.SIGKILL)
    other.kill()
    other.wait()
    expect(run("lease", "new", "--owner", "bin", "--purpose", "x", ok=False).returncode == 2, "a lease took the name bin")
    expect(f"{bindir}" not in run("gc", "--dry-run").stdout, "gc lists bin/ as a folder without a lease record")
    # exchange: two folders side by side under the root swap places at once; anything else refused.
    p_ex = new("r3", "exchange")
    for n, s in (("head", "old"), ("head.new", "new")):
        os.mkdir(os.path.join(p_ex, n))
        Path(p_ex, n, "f").write_text(s)
    run("exchange", os.path.join(p_ex, "head.new"), os.path.join(p_ex, "head"))
    expect(Path(p_ex, "head", "f").read_text() == "new" and Path(p_ex, "head.new", "f").read_text() == "old", "exchange did not swap")
    os.symlink(os.path.join(p_ex, "head"), os.path.join(p_ex, "head.link"))
    for a, b in ((os.path.join(p_ex, "head.link"), os.path.join(p_ex, "head")), (os.path.join(p_ex, "head"), str(outside)),
                 (os.path.join(p_ex, "head"), p_slot)):
        expect(run("exchange", a, b, ok=False).returncode == 2, f"exchange took {a} and {b}")

    # [r3 landed] A worktree with changes goes only when they exist elsewhere, byte for byte: its
    # `git diff --binary HEAD` has the patch-id of a commit C on a ref whose first parent is its HEAD
    # X, and the worktree is C; or of a frozen patch (mode 444, under code/target-*/out/, not in a
    # folder that may go) with the same diff file by file. Never with an untracked file in neither,
    # an unmerged path, or an index version changed again.
    def bgit(*args, cwd=None, data=None):
        rr = subprocess.run(["git", "-C", str(cwd or repo), "-c", "user.name=scratch", "-c", "user.email=scratch@localhost", *args],
                            input=data, capture_output=True, env=git_env())
        expect(rr.returncode == 0, f"git {' '.join(args)}: {rr.stderr!r}")
        return rr.stdout
    blk = ["c1", "c2", "c3", "target", "c4", "c5", "c6"]
    lines0 = ["notes", "one", "two", "three", "four", "five", "six", "seven", *blk, "middle 1", "middle 2", *blk, "end"]
    data0, data_l = bytes(range(256)) * 4, bytes(reversed(range(256))) * 4

    def put(where, change=None, data=None):   # notes.txt with lines changed ({index: text}), data.bin
        lines = list(lines0)
        for i, s in (change or {}).items():
            lines[i] = s
        Path(where, "notes.txt").write_text("\n".join(lines) + "\n")
        Path(where, "data.bin").write_bytes(data0 if data is None else data)
    gen = t / "gen"
    git("worktree", "add", "-q", "--detach", str(gen), "HEAD")
    put(gen)
    git("add", "notes.txt", "data.bin", cwd=gen)
    git("commit", "-q", "-m", "X", cwd=gen)
    x = git("rev-parse", "HEAD", cwd=gen).strip()
    git("branch", "r3-x", x)
    put(gen, {2: "TWO"}, data_l)
    git("commit", "-q", "-am", "C: landed on X", cwd=gen)
    c_l = git("rev-parse", "HEAD", cwd=gen).strip()
    git("branch", "r3-landed", c_l)
    y = git("commit-tree", f"{x}^{{tree}}", "-p", x, "-m", "Y: X's tree, not X", cwd=gen).strip()
    git("checkout", "-q", "--detach", y, cwd=gen)
    put(gen, {3: "THREE"})
    git("commit", "-q", "-am", "E: on Y", cwd=gen)
    git("branch", "r3-elsewhere", git("rev-parse", "HEAD", cwd=gen).strip())
    git("checkout", "-q", "--detach", x, cwd=gen)
    pout = repo / "code" / "target-pf" / "out"
    pout.mkdir(parents=True)

    def frozen(name, change, mode=0o444, where=pout):
        put(gen, change)
        f = Path(where, name)
        f.write_bytes(bgit("diff", "--binary", cwd=gen))
        os.chmod(f, mode)
        git("checkout", "-q", "--", ".", cwd=gen)
        return str(f)
    p_f = frozen("f.patch", {4: "FOUR"})
    frozen("g.patch", {5: "FIVE"}, 0o644)
    p_pos = frozen("pos.patch", {11: "TARGET"})

    def dirty(purpose, change=None, data=None):
        p = new("r3", purpose)
        git("worktree", "add", "-q", "--detach", os.path.join(p, "wt"), x)
        if change is not None:
            put(os.path.join(p, "wt"), change, data)
        return p
    p_land = dirty("landed", {2: "TWO"}, data_l)
    p_byte = dirty("one byte off", {2: "TWo"}, data_l)
    p_ws = dirty("whitespace only", {2: "TWO "}, data_l)
    p_untr = dirty("an untracked file", {2: "TWO"}, data_l)
    Path(p_untr, "wt", "extra.txt").write_text("only here\n")
    p_mm = dirty("index changed again", {2: "TWO staged"}, data_l)
    git("add", "notes.txt", cwd=os.path.join(p_mm, "wt"))
    put(os.path.join(p_mm, "wt"), {2: "TWO"}, data_l)
    p_um = dirty("unmerged")
    blobs = [bgit("hash-object", "-w", "--stdin", data=s.encode(), cwd=os.path.join(p_um, "wt")).decode().strip()
             for s in ("base\n", "ours\n", "theirs\n")]
    bgit("update-index", "--index-info", cwd=os.path.join(p_um, "wt"),
         data=("0 " + "0" * 40 + "\tnotes.txt\n" + "".join(f"100644 {b} {i}\tnotes.txt\n" for i, b in enumerate(blobs, 1))).encode())
    p_fp = dirty("first parent not X", {3: "THREE"})
    p_pf = dirty("a frozen patch", {4: "FOUR"})
    p_pfw = dirty("a writable patch", {5: "FIVE"})
    p_pos2 = dirty("a patch-id twin elsewhere in the file", {20: "TARGET"})
    p_late = dirty("changed in the trash", {2: "TWO"}, data_l)
    p_stash = dirty("HEAD only on refs/stash")
    put(os.path.join(p_stash, "wt"), {6: "SIX"})
    git("commit", "-q", "-am", "only on refs/stash", cwd=os.path.join(p_stash, "wt"))
    stash_sha = git("rev-parse", "HEAD", cwd=os.path.join(p_stash, "wt")).strip()
    git("update-ref", "refs/stash", stash_sha)
    # [r3 nested] A git checkout that is not a registered worktree goes when deleting it loses
    # nothing: clean, its .git its own, no worktree of its own, every commit its HEAD and refs name
    # on the repository's refs.
    def nested(purpose):
        p = new("r3", purpose)
        git("clone", "-q", "--no-hardlinks", str(repo), os.path.join(p, "n"))
        return p, os.path.join(p, "n")
    p_nclean, _ = nested("a clean clone")
    p_nunk, n = nested("a clone with a commit of its own")
    Path(n, "own.txt").write_text("own\n")
    git("add", "own.txt", cwd=n)
    git("commit", "-q", "-m", "its own", cwd=n)
    p_ndirty, n = nested("a clone with a change")
    Path(n, "README").write_text("changed\n")
    p_nwt, n = nested("a clone with a worktree of its own")
    git("worktree", "add", "-q", "--detach", str(t / "nested-own-wt"), "HEAD", cwd=n)
    gone = git("commit-tree", f"{x}^{{tree}}", "-p", x, "-m", "soon on no ref").strip()
    git("branch", "r3-gone", gone)
    p_ngone, _ = nested("a clone naming a commit since on no ref")
    git("branch", "-D", "r3-gone")
    p_nfile = new("r3", "a .git file")
    os.mkdir(os.path.join(p_nfile, "sub"))
    Path(p_nfile, "sub", ".git").write_text("gitdir: /nonexistent\n")
    # [r3 untracked] Untracked files go with the rest when the worktree, ignored files aside, is C's
    # tree exactly: each one in C with its blob and mode (a symlink's target, the executable bit),
    # every path C has in the index or among them. C_add adds files (one in a new folder, a symlink,
    # an executable, a name with a space) on X.
    def add_files(where, **change):   # change: {name: text, or None for none}; "@link": the symlink's target
        target = change.pop("@link", "added.txt")
        files = {"added.txt": "added\nline two\n", "run.sh": "#!/bin/sh\necho hi\n", "a b.txt": "spaced\n",
                 "sub/deep.txt": "deep\n", **change}
        for name, s in files.items():
            if s is not None:
                Path(where, name).parent.mkdir(exist_ok=True)
                Path(where, name).write_text(s)
        os.chmod(Path(where, "run.sh"), 0o755)
        os.symlink(target, Path(where, "link"))
    put(gen, {8: "EIGHT"})
    add_files(gen)
    git("add", "-A", cwd=gen)
    git("commit", "-q", "-m", "C_add: adds files on X", cwd=gen)
    c_add = git("rev-parse", "HEAD", cwd=gen).strip()
    git("branch", "r3-added", c_add)
    git("checkout", "-q", "--detach", x, cwd=gen)
    put(gen, {9: "NINE"})   # a frozen patch that adds a text and a binary file
    Path(gen, "fresh.txt").write_text("fresh\n")
    Path(gen, "fresh.bin").write_bytes(data_l)
    git("add", "-A", cwd=gen)
    p_n = str(pout / "n.patch")
    Path(p_n).write_bytes(bgit("diff", "--binary", "--cached", cwd=gen))
    os.chmod(p_n, 0o444)
    git("reset", "-q", "--hard", cwd=gen)

    def untr(purpose, **change):
        p = dirty(purpose, {8: "EIGHT"})
        add_files(os.path.join(p, "wt"), **change)
        return p
    p_ua = untr("untracked files, C's exactly")
    p_ub = untr("an untracked file one byte off", **{"added.txt": "addeD\nline two\n"})
    p_ubw = untr("an untracked file one whitespace byte off", **{"added.txt": "added \nline two\n"})
    p_ulw = untr("a symlink's target one whitespace byte off", **{"@link": "added .txt"})
    p_umode = untr("an executable not executable")
    os.chmod(Path(p_umode, "wt", "run.sh"), 0o644)
    p_umiss = untr("a file of C missing", **{"sub/deep.txt": None})
    p_uextra = untr("an untracked file not in C", **{"extra.txt": "only here\n"})
    p_upath = untr("a name C has with a space, without it", **{"a b.txt": None, "ab.txt": "spaced\n"})
    p_upath2 = untr("that name staged without its space", **{"a b.txt": None, "ab.txt": "spaced\n"})
    git("add", "ab.txt", cwd=os.path.join(p_upath2, "wt"))   # a patch-id ignores the space in a path too
    p_upf = dirty("untracked files in a frozen patch", {9: "NINE"})
    Path(p_upf, "wt", "fresh.txt").write_text("fresh\n")
    Path(p_upf, "wt", "fresh.bin").write_bytes(data_l)
    src = fresh_sources(ctx)   # [M6b mode] the exact check alone, as a patch-id sees a mode too
    for p, want in ((p_ua, True), (p_umode, False)):
        loc = os.path.join(p, "wt")
        st = bgit("status", "--porcelain", "-z", "--untracked-files=all", cwd=loc)
        files, why = untracked_blobs(loc, [q for xy, q in status_entries(st) if xy == "??"])
        expect(files is not None and src.same_as(loc, c_add, files) == want and len(files) == 5,
               f"[M6b mode] the exact check on {p}: {files} {why}, not {want}")
    # [r3 size] Changes over PATCH_MAX bytes in all (old blobs and files as they are) are not diffed.
    loc = os.path.join(p_ua, "wt")
    st = bgit("status", "--porcelain", "-z", "--untracked-files=all", cwd=loc)
    untr_ua = [q for xy, q in status_entries(st) if xy == "??"]
    proof, why = src.find(loc, x, "ua", untr_ua)
    with seams(PATCH_MAX=200):
        proof2, why2 = src.find(loc, x, "ua", untr_ua)
    expect(proof and proof.get("commit") == c_add and proof2 is None and "over the 200 this tool diffs: not diffed" in why2,
           f"[r3 size] the diff limit: {proof} {why} / {proof2} {why2}")
    # [r3 cache] A checkout that is not a registered worktree, strictly inside a folder whose
    # CACHEDIR.TAG has the signature, is cache: never the tagged folder's own, never past a
    # registered worktree's top, never a registered worktree itself.
    def cache(purpose, sig=CACHEDIR_SIGNATURE, own=False):
        p = new("r3", purpose)
        b = os.path.join(p, "build")
        os.mkdir(b)
        Path(b, "CACHEDIR.TAG").write_bytes(sig + b"\n# This file is a cache directory tag created by cargo.\n")
        n = b if own else os.path.join(b, "tmp", "vigil-uplink-x", "checkout")
        os.makedirs(n, exist_ok=True)
        bgit("init", "-q", n)
        if not own:
            Path(n, "f.txt").write_text("f\n")
            bgit("add", "f.txt", cwd=n)
            bgit("commit", "-q", "-m", "a fixture's own", cwd=n)
            Path(n, "u.txt").write_text("untracked\n")
        return p
    p_cache = cache("a dirty checkout under a cargo target")
    p_cachebad = cache("under a wrong signature", sig=CACHEDIR_SIGNATURE[:-1] + b"6")
    p_cacheself = cache("the tagged folder a checkout itself", own=True)
    p_cachewt = new("r3", "a registered dirty worktree under a tag")
    os.makedirs(os.path.join(p_cachewt, "build", "tmp"))
    Path(p_cachewt, "build", "CACHEDIR.TAG").write_bytes(CACHEDIR_SIGNATURE + b"\n")
    git("worktree", "add", "-q", "--detach", os.path.join(p_cachewt, "build", "tmp", "vigil-uplink-wt"), x)
    Path(p_cachewt, "build", "tmp", "vigil-uplink-wt", "loose.txt").write_text("in no commit\n")
    p_cachex = cache("a checkout in a registered worktree under a tag")
    git("worktree", "add", "-q", "--detach", os.path.join(p_cachex, "build", "tmp", "vigil-uplink-wt2"), x)
    nx = os.path.join(p_cachex, "build", "tmp", "vigil-uplink-wt2", "web", "node_modules", "x", "checkout")   # a build output of wt2's
    os.makedirs(nx)
    bgit("init", "-q", nx)
    Path(nx, "u.txt").write_text("untracked\n")
    # [K1a cargo's layout] A folder with the tag that holds more than cargo makes (a task's out/
    # beside its CARGO_TARGET_DIR's builds) is no cache folder: a dirty checkout in it is judged.
    p_cachemix = cache("a tag beside an out/ folder")
    Path(p_cachemix, "build", "out").mkdir()
    Path(p_cachemix, "build", "out", "HANDOVER.md").write_text("a task's notes\n")
    p_cachefile = cache("a .git file under a tag")
    os.makedirs(os.path.join(p_cachefile, "build", "tmp", "vigil-uplink-y"))
    Path(p_cachefile, "build", "tmp", "vigil-uplink-y", ".git").write_text("gitdir: /nonexistent\n")
    r3 = [p_land, p_byte, p_ws, p_untr, p_mm, p_um, p_fp, p_pf, p_pfw, p_pos2, p_late, p_stash,
          p_nclean, p_nunk, p_ndirty, p_nwt, p_ngone, p_nfile, p_ua, p_ub, p_ubw, p_ulw, p_umode, p_umiss,
          p_uextra, p_upath, p_upath2, p_upf, p_cache, p_cachebad, p_cacheself, p_cachewt, p_cachex, p_cachefile, p_cachemix]
    for p in r3:
        run("lease", "release", p)
    edit("r3", os.path.basename(p_late), released=time.time() + 3600)   # last in gc's order: its own gc below

    def change_in_trash(rec):   # [moved_from] the worktree changed once in the trash (registered where it was)
        if rec["path"] == p_late:
            put(os.path.join(rec["trash"], "wt"), {2: "TWO!"}, data_l)
    rc, g5, _ = inproc("gc", HOOKS={"after_move": change_in_trash})
    lines5 = gclines(g5)

    def gone_with(p, words, tag):
        expect(not os.path.lexists(p) and any(f[1] == "deleted" and f[2] == p and words in f[6] for f in logs()),
               f"{tag} {p} was not deleted with {words!r} in gc.log: {lines5.get(f'refused  {p}', '')} {g5}")

    def kept_for(p, words, tag):
        why = lines5.get(f"refused  {p}", "")
        expect(os.path.isdir(p) and words in why, f"{tag} {p} not refused for {words!r}: {why or g5}")
    f_sha = hashlib.sha256(Path(p_f).read_bytes()).hexdigest()
    gone_with(p_land, f"its diff landed as {c_l}", "[r3 landed]")
    gone_with(p_pf, f"its diff saved as {p_f} (sha256 {f_sha})", "[r3 patch file]")
    gone_with(p_nclean, f"checkout {p_nclean}/n: clean", "[r3 nested]")
    kept_for(p_byte, f"is in no commit on a branch, tag or remote ref whose first parent is its HEAD {x[:12]}", "[M5a patch-id]")
    kept_for(p_ws, f"commit {c_l[:12]} on a ref has its patch-id", "[M5e exact]")
    kept_for(p_untr, f"is in no commit on a branch, tag or remote ref whose first parent is its HEAD {x[:12]}", "[M5c untracked]")
    n_sha = hashlib.sha256(Path(p_n).read_bytes()).hexdigest()
    gone_with(p_ua, f"its diff landed as {c_add}", "[r3 untracked]")
    gone_with(p_upf, f"its diff saved as {p_n} (sha256 {n_sha})", "[r3 untracked patch]")
    for p, tag in ((p_ub, "[r3 untracked byte]"), (p_umode, "[r3 untracked mode]"), (p_umiss, "[r3 untracked missing]"),
                   (p_uextra, "[r3 untracked extra]")):
        kept_for(p, f"is in no commit on a branch, tag or remote ref whose first parent is its HEAD {x[:12]}", tag)
    for p, tag in ((p_ubw, "[M6a blob]"), (p_ulw, "[M6a blob: a symlink's target]"), (p_upath, "[r3 untracked outside C]"),
                   (p_upath2, "[M6c only those paths]")):
        kept_for(p, f"commit {c_add[:12]} on a ref has its patch-id", tag)
    gone_with(p_cache, f"checkout {p_cache}/build/tmp/vigil-uplink-x/checkout: cache, under the cache directory tag {p_cache}/build/CACHEDIR.TAG",
              "[r3 cache]")
    kept_for(p_cachebad, f"{p_cachebad}/build/tmp/vigil-uplink-x/checkout: it has changes (1 path(s), e.g. ?? u.txt)", "[M7b signature]")
    kept_for(p_cacheself, f"{p_cacheself}/build: it has changes", "[M7d the tagged folder's own]")
    kept_for(p_cachewt, f"it holds a worktree {p_cachewt}/build/tmp/vigil-uplink-wt with uncommitted changes (1 path(s), e.g. ?? loose.txt)",
             "[M7a registered]")
    kept_for(p_cachex, f"{nx}: it has changes (1 path(s), e.g. ?? u.txt)", "[M7c past a worktree's top]")
    kept_for(p_cachefile, f"{p_cachefile}/build/tmp/vigil-uplink-y: its .git is not a folder", "[r3 cache .git file]")
    kept_for(p_cachemix, f"{p_cachemix}/build/tmp/vigil-uplink-x/checkout: it has changes (1 path(s), e.g. ?? u.txt)", "[K1a cargo's layout]")
    kept_for(p_mm, "its index holds a version the working tree changed again", "[r3 index]")
    kept_for(p_um, "an unmerged path (notes.txt)", "[r3 unmerged]")
    kept_for(p_fp, f"is in no commit on a branch, tag or remote ref whose first parent is its HEAD {x[:12]}", "[M5b first parent]")
    kept_for(p_pfw, "nor in a frozen patch", "[r3 writable patch]")
    kept_for(p_pos2, f"the frozen patch {p_pos} has its patch-id", "[M5e exact]")
    kept_for(p_stash, f"whose HEAD {stash_sha[:12]} is on no ref", "[r3 stash]")
    kept_for(p_nunk, "a commit the repository does not have", "[M5d cat-file]")
    kept_for(p_ngone, f"names {gone[:12]}, on no branch, tag or remote ref of the repository", "[r3 nested]")
    kept_for(p_ndirty, "it has changes (1 path(s), e.g. M README)", "[r3 nested]")
    kept_for(p_nwt, f"it has worktree(s) of its own ({t / 'nested-own-wt'})", "[r3 nested]")
    kept_for(p_nfile, "its .git is not a folder", "[r3 nested]")
    expect(os.path.isdir(p_late) and record(p_late)["state"] == "released"
           and "with uncommitted changes" in lines5.get(f"refused  {p_late}", "") and "(seen in the trash) (put back where it was)"
           in lines5.get(f"refused  {p_late}", ""), f"[moved_from] a worktree changed in the trash was not seen there: {g5}")
    s = run("status", "--no-size").stdout
    expect(f"KEPT BY GC: r3/{os.path.basename(p_byte)} ({p_byte}), released" in s and "gc refused it" in s
           and "with uncommitted changes" in s, f"[N2 status] status does not list a dirty lease gc keeps, with its age and reason: {s}")
    # adopt: a frozen patch inside a listed folder proves nothing; one outside does, and the record
    # says where the diff is. [K3 plain] Each listed folder here is plain: refused whole (one holds
    # the patch: its first file, how many and their size), its worktree judged as a unit.
    tpi = repo / "code" / "target-pfin"
    (tpi / "out").mkdir(parents=True)
    frozen("h.patch", {6: "SIX"}, where=tpi / "out")
    git("worktree", "add", "-q", "--detach", str(tpi / "wt"), x)
    put(tpi / "wt", {6: "SIX"})
    tpo = repo / "code" / "target-pfout"
    tpo.mkdir()
    git("worktree", "add", "-q", "--detach", str(tpo / "wt"), x)
    put(tpo / "wt", {4: "FOUR"})
    t_w = time.time()
    listing2 = t / "list-r3.txt"
    listing2.write_text(f"{tpi}\n{tpo}\n")
    rc, d, _ = inproc("adopt", "--list", str(listing2), "--owner", "legacy", "--purpose", "r3 adopt", "--released",
                      CLOCK=lambda: t_w + SIX + 1)
    line = next((z for z in d.splitlines() if z.startswith(f"refused  {tpi}/wt:")), "")
    expect("nor in a frozen patch" in line, f"[M5f patch inside] a frozen patch inside a listed folder was taken as proof: {d}")
    h_size = os.lstat(tpi / "out" / "h.patch").st_blocks * 512
    expect(f"refused  {tpi}: holds files that are neither cache nor in git: {tpi}/out/h.patch, 1 files, {fmt_gb(h_size)} "
           f"({h_size} bytes); its units are judged one by one" in d, f"[K3 plain] the listed plain folder's refusal: {d}")
    s = inproc("status", "--no-size", CLOCK=lambda: t_w + SIX + 61)[1]
    expect(f"NOT ADOPTED: {tpi}/wt: adopt refused it 1 min ago: " in s and "nor in a frozen patch" in s
           and f"NOT ADOPTED: {tpi}: adopt refused it 1 min ago: holds files that are neither cache nor in git" in s
           and f"NOT ADOPTED: {tpo}/wt" not in s, f"[r3 not adopted] status does not list the folders adopt refused, with their reasons: {s}")
    rec_o = record(str(tpo / "wt"))
    expect(rec_o and rec_o.get("unit") == "worktree"
           and rec_o.get("proofs") == [{"worktree": str(tpo / "wt"), "head": x, "patch_id": rec_o["proofs"][0]["patch_id"],
                                        "patch": p_f, "sha256": f_sha}], f"[r3 adopt] adopt's record of the proof: {d} {rec_o}")
    rc, out, _ = inproc("gc", CLOCK=lambda: t_w + SIX + 1)
    expect(not (tpo / "wt").exists() and tpo.is_dir()
           and any(f[1] == "deleted" and f[2] == str(tpo / "wt") and f"its diff saved as {p_f}" in f[6] for f in logs()),
           f"[r3 adopt] the adopted worktree whose diff is saved was not deleted: {out}")
    # At gc too: a frozen patch in a folder a record names (one written since: adopt takes no
    # folder holding a frozen file, so this record is the test's own) proves nothing: the worktree
    # whose diff it saved is refused.
    tpb = repo / "code" / "target-pfb"
    (tpb / "out").mkdir(parents=True)
    frozen("k.patch", {7: "SEVEN"}, where=tpb / "out")
    tpo2 = repo / "code" / "target-pfout2"
    tpo2.mkdir()
    git("worktree", "add", "-q", "--detach", str(tpo2 / "wt"), x)
    put(tpo2 / "wt", {7: "SEVEN"})
    t_w2 = time.time()
    listing2.write_text(f"{tpo2}\n")
    rc, d, _ = inproc("adopt", "--list", str(listing2), "--owner", "legacy", "--purpose", "r3 adopt later", "--released",
                      CLOCK=lambda: t_w2 + SIX + 1)
    r_b = record(str(tpo2 / "wt"))
    expect(r_b, f"[r3 adopt] {tpo2}/wt was not adopted: {d}")
    st = os.lstat(tpb)
    write_record(ctx, {**clean(r_b), "id": adopt_id(str(tpb)), "path": str(tpb), "unit": "cache", "dev": st.st_dev,
                       "ino": st.st_ino, "released": r_b["released"] + 1, "proofs": []})
    rc, out, _ = inproc("gc", CLOCK=lambda: t_w2 + SIX + 3)
    expect((tpo2 / "wt").exists() and "nor in a frozen patch" in gclines(out).get(f"refused  {tpo2}/wt", ""),
           f"[M5f patch inside] gc took a frozen patch in an adopted folder as proof: {out}")
    expect(tpb.is_dir() and "no longer a cache folder" in gclines(out).get(f"refused  {tpb}", ""),
           f"[K1 unit at gc] a record whose folder is no cache folder was not refused: {out}")

    # ---- rule K: the tool deletes only what can be rebuilt or is in git ---------------------------
    # A repository of its own, so that discovery (every folder under code/target-*/) sees these
    # fixtures alone: run(), inproc(), git() and record() follow `repo`, `root` and `ctx`.
    repo = t / "repo-k"
    root = repo / "code" / "target-scratch"
    (repo / "code").mkdir(parents=True)
    git("init", "-q")
    (repo / "README").write_text("rule K\n")
    (repo / ".gitignore").write_text("code/target/\ncode/target-*/\nweb/dist/\nweb/node_modules\nweb/.deploy/\n__pycache__/\n*.local\nresults/\n")
    git("add", "README", ".gitignore")
    git("commit", "-q", "-m", "base")
    xk = git("rev-parse", "HEAD").strip()
    with seams(), contextlib.redirect_stderr(io.StringIO()):
        ctx = make_ctx(str(root), str(repo))
    genk = t / "gen-k"
    git("worktree", "add", "-q", "--detach", str(genk), xk)
    Path(genk, "README").write_text("rule K, landed\n")
    git("commit", "-q", "-am", "C: landed on X", cwd=genk)
    ck = git("rev-parse", "HEAD", cwd=genk).strip()
    git("branch", "k-landed", ck)
    ctop = repo / "code"

    def wtree(p, landed=False):   # a registered worktree at X (its diff, with landed, is C's)
        git("worktree", "add", "-q", "--detach", str(p), xk)
        if landed:
            Path(p, "README").write_text("rule K, landed\n")
        return Path(p)

    def put_files(top, *names, mode=None):
        for n in names:
            Path(top, n).parent.mkdir(parents=True, exist_ok=True)
            Path(top, n).write_text(f"{n}\n")
            if mode:
                os.chmod(Path(top, n), mode)
    # [K1] A verify's folder: its build/ (a cache folder; a dirty checkout of a test in its tmp/, as
    # decision 2) and its tree/ (a registered worktree whose diff landed; web/dist, __pycache__ and
    # a web/node_modules link to the verify's node_modules view, all build outputs) go; its logs,
    # gate, steps, node_modules view, lock and a stray results.json stay byte for byte, and so does
    # the export around it (a plain folder).
    l1 = ctop / "target-tv" / "l1"
    tv = l1 / "code" / "target-verify"
    put_files(l1, "README.md", "tools/gate.sh")
    build = cachedir(tv / "build", "release/deps/libvigil.rlib", "rlib")
    put_files(build, ".rustc_info.json", "debug/vigil-gw", "tmp/vigil-uplink-run-1/out.txt")
    nk = build / "tmp" / "vigil-world-run-inputs-1-repo" / "checkout"
    nk.mkdir(parents=True)
    bgit("init", "-q", str(nk))
    Path(nk, "u.txt").write_text("a test's untracked file\n")
    tree = wtree(tv / "tree", landed=True)
    put_files(tree, "web/dist/index.html", "web/dist/assets/a.js", "tools/landing/__pycache__/x.cpython-312.pyc")
    put_files(tv, "web-shadow-6be43c16be35/node_modules/pkg/index.js", "logs/run1/cargo-test.log", "gate/summary.txt",
              "gate-baseline/b.txt", "gate-steps/s1.log", "head-steps/h1.log", "results.json")
    Path(tv, "lock").touch()
    os.symlink(tv / "web-shadow-6be43c16be35" / "node_modules", tree / "web" / "node_modules")

    def snapshot(top, but=()):   # every entry outside `but`: a file's sha256, a link's target, a folder
        out = {}
        for d, dirs, files in os.walk(top):
            dirs[:] = [x for x in dirs if os.path.join(d, x) not in but]
            for n in dirs + files:
                p = os.path.join(d, n)
                out[os.path.relpath(p, top)] = (os.readlink(p) if os.path.islink(p) else "dir" if os.path.isdir(p)
                                                else hashlib.sha256(Path(p).read_bytes()).hexdigest())
        return out
    kept_tv = snapshot(ctop / "target-tv", but=(str(build), str(tree)))
    # [K2] Worktrees and checkouts whose ignored files are build outputs or in a cache folder go;
    # one with another ignored file stays, naming it.
    ign = ctop / "target-ign"
    put_files(wtree(ign / "a"), "notes.local")
    put_files(wtree(ign / "b"), "web/dist/index.html", "web/.deploy/site/index.html", "tools/__pycache__/t.cpython-312.pyc")
    put_files(wtree(ign / "g"), "web/.deploy/site/index.html", "web/.deploy/last-deploy.log")
    put_files(cachedir(wtree(ign / "h") / "code" / "target", "release/x"), ".rustc_info.json", "probe/run.log")
    cachedir(wtree(ign / "c") / "code" / "target", "release/x")
    cachedir(wtree(ign / "d") / "results" / "build", "debug/x")
    put_files(ign / "d", "results/run.log")
    for n in ("e", "f"):
        git("clone", "-q", "--no-hardlinks", str(repo), str(ign / n))
    put_files(ign / "e", "web/dist/e.js")
    put_files(ign / "f", "notes.local")
    # [K4] What discovery leaves out: the landing's tree, D30's read paths (a cache folder, a
    # worktree), the scratch root with a lease in it, and a .git that is not this repository's.
    # [K5] Frozen files: a cache folder and a worktree, each holding one, are never units.
    wtree(ctop / "target-coord" / "tree")
    cachedir(ctop / "target-phasec" / "r5" / "ca", "release/x")
    wtree(ctop / "target-phasec" / "wt-46dc78bc")
    p_kl = released("tester", "a lease under the scratch root")
    put_files(ctop / "target-other" / "tree", "f.txt")
    Path(ctop, "target-other", "tree", ".git").write_text("gitdir: /nonexistent/worktrees/tree\n")
    cachedir(ctop / "target-frz" / "build", "tmp/vigil-uplink-x")
    put_files(ctop / "target-frz" / "build", "tmp/vigil-uplink-plan.md", mode=0o444)
    put_files(wtree(ctop / "target-frz" / "wt"), "results/plan.md", mode=0o444)
    put_files(ctop / "target-notes", "n.md")
    t_k = time.time()

    def at_k():
        return t_k + SIX + 300   # past the quiet time of all written before t_k, git status refreshes after it too
    base_k = ["adopt", "--discover", "--owner", "legacy", "--purpose", "rule K", "--released"]
    rc, d, _ = inproc(*base_k, "--dry-run", CLOCK=at_k)
    expect(rc == 0 and not any(x.get("owner") == "legacy" for x in load_records(ctx)), f"adopt --discover --dry-run wrote a record: {d}")

    def took(p, unit, out, tag):
        expect(re.search(rf"^would adopt +[0-9.]+ GB  {re.escape(str(p))}  \({re.escape(UNIT_TEXT[unit])}\)", out, re.M),
               f"{tag} adopt --discover does not take {p} as {unit}: {out}")

    def said(p, verb, words, out, tag):
        line = next((z for z in out.splitlines() if re.match(rf"{verb} +{re.escape(str(p))}: ", z)), "")
        expect(words in line, f"{tag} adopt --discover did not say {verb} {p} for {words!r}: {line or out}")
    took(build, "cache", d, "[K1a cache]")
    took(tree, "worktree", d, "[K1b worktree]")
    expect(f"its diff landed as {ck}" in d and "its ignored files only build outputs or cache (__pycache__, web/dist, web/node_modules)" in d,
           f"[K1b worktree] the tree's proofs: {d}")
    took(ign / "b", "worktree", d, "[K2 list]")
    took(ign / "c", "worktree", d, "[K2 cache]")
    took(ign / "e", "checkout", d, "[K1c checkout]")
    said(ign / "a", "refused", f"worktree {ign / 'a'} with an ignored file that is neither a build output nor in a cache folder: "
         "notes.local", d, "[K2 list]")
    said(ign / "d", "refused", "nor in a cache folder: results/run.log", d, "[K2 cache]")
    said(ign / "f", "refused", "an ignored file that is neither a build output nor in a cache folder: notes.local", d, "[K2 list]")
    said(ign / "g", "refused", "nor in a cache folder: web/.deploy/last-deploy.log", d, "[K2 list]")
    said(ign / "h", "refused", "nor in a cache folder: code/target/.rustc_info.json (code/target/ has a CACHEDIR.TAG, but also "
         "probe, which cargo does not make)", d, "[K1a cargo's layout]")
    expect("only build outputs or cache (__pycache__, web/.deploy/site, web/dist)" in d, f"[K2 list] ign/b's proof: {d}")
    said(ctop / "target-phasec" / "r5" / "ca", "skipped", "D30's approved read path", d, "[K5 read path]")
    said(ctop / "target-phasec" / "wt-46dc78bc", "skipped", "D30's approved read path", d, "[K5 read path]")
    said(ctop / "target-coord" / "tree", "skipped", "the landing's own checkout", d, "[K5 coord tree]")
    said(root, "skipped", "the scratch root", d, "[K4 discovery]")
    said(ctop / "target-other" / "tree", "skipped", "not this repository's to judge", d, "[K4 discovery]")
    said(ctop / "target-frz" / "build", "refused", f"it holds a frozen file (no write bit, a frozen plan or patch): "
         f"{ctop / 'target-frz' / 'build' / 'tmp' / 'vigil-uplink-plan.md'}", d, "[K5 frozen]")
    said(ctop / "target-frz" / "wt", "refused", f"never a unit: it holds a frozen file (no write bit, a frozen plan or patch): "
         f"{ctop / 'target-frz' / 'wt' / 'results' / 'plan.md'}", d, "[K5 frozen]")
    said(ctop / "target-tv", "kept", f"holds files that are neither cache nor in git: {l1 / 'README.md'}, 10 files, ", d, "[K3 plain]")
    said(ctop / "target-notes", "kept", f"holds files that are neither cache nor in git: {ctop / 'target-notes' / 'n.md'}, 1 files", d, "[K3 plain]")
    expect(not re.search(rf"^would adopt .*  ({re.escape(str(ctop))}/target-tv|{re.escape(str(l1))}|{re.escape(str(tv))})  ", d, re.M)
           and str(p_kl) not in d, f"[K3 plain] adopt --discover takes a plain folder, or a lease, whole: {d}")
    # A unit in a unit that goes is within it; one in a unit that stays is judged on its own: the
    # cache folder in d's ignored results/ goes, its run.log stays with d.
    took(ign / "d" / "results" / "build", "cache", d, "[K3 one by one]")
    expect(f"within   {ign / 'c' / 'code' / 'target'}: inside {ign / 'c'}, which goes whole" in d, f"[K3 one by one] within: {d}")
    expect(re.search(r"^adopt: would adopt 6 of 14 unit\(s\), [0-9.]+ GB; refused 7 \([0-9.]+ GB\); skipped 5 \([0-9.]+ GB\); "
                     r"beside the units 11 file\(s\), [0-9.]+ GB, kept", d, re.M), f"[K4 discovery] adopt --discover's summary: {d}")
    rc, d, _ = inproc(*base_k, CLOCK=at_k)
    adopted_k = {x["path"]: x["unit"] for x in load_records(ctx) if x.get("owner") == "legacy"}
    expect(adopted_k == {str(build): "cache", str(tree): "worktree", str(ign / "b"): "worktree", str(ign / "c"): "worktree",
                         str(ign / "d" / "results" / "build"): "cache", str(ign / "e"): "checkout"},
           f"[K1] adopt --discover's records: {adopted_k} {d}")
    rc, d2, _ = inproc(*base_k, "--dry-run", CLOCK=at_k)
    said(build, "skipped", "a record of this tool already (legacy/", d2, "[K4 discovery]")
    # [K1 unit at gc] A log written beside cargo's output after adopt (old mtimes, as cp -p leaves
    # them): the folder is no cache folder at gc, and stays.
    put_files(ign / "d" / "results" / "build", "run2.log")
    os.utime(ign / "d" / "results" / "build" / "run2.log", (t_k - 3600, t_k - 3600))
    rc, out, _ = inproc("gc", CLOCK=at_k)
    expect(not build.exists() and not tree.exists() and snapshot(ctop / "target-tv") == kept_tv,
           f"[K1] the verify's build/ and tree/ did not go, or what stays changed: {out}")
    expect(Path(ign, "d", "results", "build", "run2.log").exists() and "no longer a cache folder: it holds run2.log, which cargo "
           "does not make" in gclines(out).get(f"refused  {ign / 'd' / 'results' / 'build'}", ""),
           f"[K1 unit at gc] a cache folder with a log beside cargo's output since adopt was not refused for it: {out}")
    expect(not (ign / "b").exists() and not (ign / "c").exists() and not (ign / "e").exists()
           and Path(ign, "a", "notes.local").exists()
           and Path(ign, "d", "results", "run.log").exists() and Path(ign, "f", "notes.local").exists()
           and Path(ign, "g", "web", ".deploy", "last-deploy.log").exists(),
           f"[K2] gc and the ignored files: {out}")
    for p in (ctop / "target-coord" / "tree" / "README", ctop / "target-phasec" / "r5" / "ca" / "release" / "x",
              ctop / "target-phasec" / "wt-46dc78bc" / "README", ctop / "target-frz" / "build" / "tmp" / "vigil-uplink-plan.md",
              ctop / "target-frz" / "wt" / "results" / "plan.md", ctop / "target-other" / "tree" / "f.txt"):
        expect(p.exists(), f"[K4/K5] {p} was deleted: {out}")
    s = inproc("status", "--no-size", CLOCK=at_k)[1]
    expect(f"NOT ADOPTED: {ctop / 'target-other' / 'tree'}: " in s and "not this repository's to judge" in s
           and f"NOT ADOPTED: {ctop / 'target-coord' / 'tree'}" not in s, f"[K4 discovery] status after adopt --discover: {s}")

    # ---- r5 (review ae46ec16): what else stops a unit -----------------------------------------------
    # [R5-1 tmp names] TMP_NAMES holds every name this checkout's tests make in cargo's tmp/ (each
    # CARGO_TARGET_TMPDIR in its tracked code), and the reader finds them: a literal, a format!'s
    # start, and a helper's argument (in its file, and from a tests' common/ folder). [R6-4 tmp
    # names] Each as such: a whole name is matched whole (vigil-cloud-tests: not vigil-cloud-tests-x),
    # a format!'s start ends in "-" (its separator) and starts with an entry that ends in "-".
    made, unread = tmp_names_made(str(HERE.parent))
    expect(made, f"[R5-1 tmp names] {'; '.join(unread) or f'no name read in {HERE.parent}'}")
    missing = [(n, w) for n, w, whole in made if not tmp_name_ok(n) or (not whole and not n.endswith("-"))]
    expect(made and not unread and not missing,
           f"[R5-1 tmp names] the tests make names in tmp/ that TMP_NAMES does not have as such: {missing}; not read: {unread}")
    expect(("vigil-cloud-tests", True) in {(n, whole) for n, _, whole in made}
           and ("vigil-world-place-bounds-cli-", False) in {(n, whole) for n, _, whole in made}
           and tmp_name_ok("vigil-cloud-tests") and not tmp_name_ok("vigil-cloud-tests-x") and not tmp_name_ok("vigil-cloud-testsx")
           and tmp_name_ok("vigil-world-place-bounds-cli-41") and tmp_name_ok("vigil-world-place-bounds-cli-table-41")
           and not tmp_name_ok("vigil-world-place-bounds"), f"[R6-4 tmp names] a whole name matched as a start, or a start not: {made}")
    scan = t / "tmp-scan"
    bgit("init", "-q", str(scan))
    for rel, text in (("crates/a/tests/one.rs", 'let d = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("new-one-{}", 1));\n'
                                                '// env!("CARGO_TARGET_TMPDIR") in a comment\n'
                                                'let e = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("whole-one");\n'),
                      ("crates/a/tests/two.rs", 'fn scratch(what: &str) -> PathBuf {\n'
                                                '    PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("{what}-{}", 2))\n}\n'
                                                'fn t() { scratch("own-call"); }\n'),
                      ("crates/a/tests/common/mod.rs", 'pub fn dir(what: &str) -> PathBuf {\n'
                                                       '    PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("{what}-x"))\n}\n'),
                      ("crates/a/tests/three.rs", 'fn t() { common::dir("shared-call"); }\n'
                                                  'fn u(n: &str) { common::dir(&format!("fmt-call-{n}")); common::dir(n); }\n'),
                      ("crates/a/tests/four.rs", 'let d = std::env::var("CARGO_TARGET_TMPDIR").unwrap();\n')):
        put_files(scan, rel)
        Path(scan, rel).write_text(text)
    bgit("-C", str(scan), "add", ".")
    made, unread = tmp_names_made(str(scan))
    expect(sorted((n, whole) for n, _, whole in made) == [("fmt-call-", False), ("new-one-", False), ("own-call-", False),
                                                            ("shared-call-x", True), ("whole-one", True)] and len(unread) == 2
           and unread[0].startswith("crates/a/tests/three.rs:2: a call of dir() whose name starts with no literal")
           and unread[1].startswith("crates/a/tests/four.rs:1: "),
           f"[R5-1 tmp names] the reader of CARGO_TARGET_TMPDIR's names: {made} {unread}")
    # [#268 tmp names] A copy of the tree git grep sees no file of (an ignored folder, as an export
    # under the ignored code/target-*/; a folder in no checkout, git's search stopped above it by
    # GIT_CEILING_DIRECTORIES): the reader reads no name and says why, so the self-test fails closed
    # on it with the cause.
    ign, nogit = scan / "export", t / "tmp-scan-nogit"
    for top in (ign, nogit):
        put_files(top, "crates/a/tests/one.rs")
        Path(top, "crates/a/tests/one.rs").write_text('let e = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("whole-one");\n')
    (scan / ".gitignore").write_text("/export/\n")
    made_i, unread_i = tmp_names_made(str(ign))
    ceiling = os.environ.get("GIT_CEILING_DIRECTORIES")
    os.environ["GIT_CEILING_DIRECTORIES"] = str(t)
    try:
        made_n, unread_n = tmp_names_made(str(nogit))
    finally:
        if ceiling is None:
            os.environ.pop("GIT_CEILING_DIRECTORIES", None)
        else:
            os.environ["GIT_CEILING_DIRECTORIES"] = ceiling
    expect(made_i == [] and unread_i == [f"not a git checkout, or an ignored folder: git grep finds no CARGO_TARGET_TMPDIR in {ign}"]
           and made_n == [] and len(unread_n) == 1 and unread_n[0].startswith(f"git grep fails in {nogit}: ")
           and "not a git repository" in unread_n[0],
           f"[#268 tmp names] a tree git grep sees no file of was not refused with its cause: {made_i} {unread_i}; {made_n} {unread_n}")
    # A repository of its own again. Its docs cite one cache folder's binary (rule K (6)); tree/ is
    # tracked, so a worktree of it at code/target-coord holds the landing's tree (NEVER).
    repo = t / "repo-r5"
    root = repo / "code" / "target-scratch"
    (repo / "code").mkdir(parents=True)
    git("init", "-q")
    put_files(repo, "README", "tree/README", "docs/results/cite.md")
    Path(repo, "docs", "results", "cite.md").write_text("The run's binary is code/target-cite/build/release/vigil_x.\n")
    (repo / ".gitignore").write_text("code/target/\ncode/target-*/\n")
    git("add", "README", ".gitignore", "tree", "docs")
    git("commit", "-q", "-m", "base")
    x5 = git("rev-parse", "HEAD").strip()
    with seams(), contextlib.redirect_stderr(io.StringIO()):
        ctx = make_ctx(str(root), str(repo))
    c5 = repo / "code"

    def wtree5(p):
        git("worktree", "add", "-q", "--detach", str(p), x5)
        return Path(p)
    # [R5-1 tmp] A cache folder's tmp/ holds only what the tests make there: another name (a test only
    # some worktree has, as r2-replan's n13-c1-map) makes it plain.
    cachedir(c5 / "target-tmp" / "ok", "tmp/vigil-wing-run-provenance-7-export/checkout/x")
    cachedir(c5 / "target-tmp" / "tester", "tmp/n13-c1-map/map.bin")
    # [R5-3 triples] Only the triples the repository builds, each holding only its profiles.
    put_files(cachedir(c5 / "target-tri" / "ok", "release/x"), "x86_64-pc-qnx/CACHEDIR.TAG", "x86_64-pc-qnx/release/vigil-nodes")
    put_files(cachedir(c5 / "target-tri" / "other", "release/x"), "riscv64gc-unknown-linux-gnu/release/y")
    put_files(cachedir(c5 / "target-tri" / "inner", "release/x"), "aarch64-unknown-qnx/notes/n.md")
    # [R5 never holds] A unit that holds a NEVER folder: a clean worktree around the landing's tree.
    wtree5(c5 / "target-coord")
    # [R5-2 locks] A flock held on the lock beside a verify's build/ (by a process outside it), a
    # process whose cwd is inside a cache folder, and one whose CARGO_TARGET_DIR is one; the same
    # verify's build/ with its lock free goes.
    lk = c5 / "target-lk" / "l1" / "code" / "target-verify"
    free = c5 / "target-lk" / "l2" / "code" / "target-verify"
    for v in (lk, free):
        cachedir(v / "build", "release/x")
        Path(v, "lock").touch()
    cachedir(c5 / "target-lk" / "cwd", "release/x")
    cachedir(c5 / "target-lk" / "env", "release/x")
    h5 = kid([sys.executable, "-I", "-c", _FLOCKER, str(lk / "lock"), "dumpable"], cwd=str(t), stdout=subprocess.PIPE, text=True)
    ready(h5, "locked")
    s5 = kid(["sleep", "120"], cwd=str(c5 / "target-lk" / "cwd" / "release"))
    b5 = kid(["sleep", "120"], cwd=str(t), env={**os.environ, "CARGO_TARGET_DIR": str(c5 / "target-lk" / "env")})
    # [R5-5a reflog] What a worktree's HEAD log and ORIG_HEAD name goes with its registration: a
    # commit made and reset away, a lone commit in ORIG_HEAD; a clone's own HEAD log too.
    rl = c5 / "target-rl"
    a5 = wtree5(rl / "a")
    Path(a5, "README").write_text("work in progress\n")
    git("commit", "-q", "-am", "wip", cwd=a5)
    wip = git("rev-parse", "HEAD", cwd=a5).strip()
    git("reset", "-q", "--hard", x5, cwd=a5)
    b5w = wtree5(rl / "b")
    lone = git("commit-tree", "-m", "a lone commit", f"{x5}^{{tree}}", cwd=b5w).strip()
    Path(git("rev-parse", "--absolute-git-dir", cwd=b5w).strip(), "ORIG_HEAD").write_text(lone + "\n")
    git("clone", "-q", "--no-hardlinks", str(repo), str(rl / "c"))
    Path(rl, "c", "README").write_text("wip in a clone\n")
    git("commit", "-q", "-am", "wip", cwd=rl / "c")
    git("reset", "-q", "--hard", "HEAD~1", cwd=rl / "c")
    wtree5(rl / "ok")
    # [R5-5b ls-files] A change git status does not show: assume-unchanged, skip-worktree.
    hd = c5 / "target-hide"
    au = wtree5(hd / "au")
    Path(au, "README").write_text("a change git status does not show\n")
    git("update-index", "--assume-unchanged", "README", cwd=au)
    sk = wtree5(hd / "sk")
    git("update-index", "--skip-worktree", "README", cwd=sk)
    Path(sk, "README").write_text("another\n")
    # [R5-5c toplevel] A clone whose core.worktree is another, clean checkout: git status sees that
    # one, never this folder's own notes.txt. A clean clone with an fsmonitor hook goes, the hook
    # never run (git runs with core.fsmonitor=false and no hooks).
    twin = t / "top-twin"
    git("clone", "-q", "--no-hardlinks", str(repo), str(twin))
    co = c5 / "target-top" / "co"
    git("clone", "-q", "--no-hardlinks", str(repo), str(co))
    git("config", "core.worktree", str(twin), cwd=co)
    put_files(co, "notes.txt")
    fsm = c5 / "target-top" / "fsm"
    git("clone", "-q", "--no-hardlinks", str(repo), str(fsm))
    git("config", "core.fsmonitor", f"touch {t / 'fsmonitor-ran'}", cwd=fsm)
    # [R5-6 frozen] Any file with no write bit is frozen, not only mode 444.
    put_files(cachedir(c5 / "target-ro" / "x", "release/x"), "release/run.sh", mode=0o555)
    put_files(cachedir(c5 / "target-ro" / "k", "release/x"), "release/key", mode=0o400)
    # [R5-7 cited] HEAD's docs cite target-cite/build's binary: it stays; a doc not committed
    # protects nothing.
    cachedir(c5 / "target-cite" / "build", "release/vigil_x")
    cachedir(c5 / "target-cite" / "other", "release/y")
    cachedir(c5 / "target-cite" / "loose", "release/z")
    Path(repo, "docs", "results", "loose.md").write_text("code/target-cite/loose/release/z\n")
    t5 = time.time()

    def at5():
        return t5 + SIX + 300
    base5 = ["adopt", "--discover", "--owner", "legacy", "--purpose", "r5", "--released"]
    rc, d, _ = inproc(*base5, "--dry-run", CLOCK=at5)
    took(c5 / "target-tmp" / "ok", "cache", d, "[R5-1 tmp]")
    expect(f"plain    {c5 / 'target-tmp' / 'tester'}: its CACHEDIR.TAG has the signature, but it holds tmp/n13-c1-map, which "
           "cargo does not make and no test of the repository makes there (TMP_NAMES)" in d
           and not re.search(rf"^would adopt .*  {re.escape(str(c5 / 'target-tmp' / 'tester'))}  ", d, re.M),
           f"[R5-1 tmp] a cache folder with another name in its tmp/ was not plain: {d}")
    took(c5 / "target-tri" / "ok", "cache", d, "[R5-3 triples]")
    for n, extra in (("other", "riscv64gc-unknown-linux-gnu"), ("inner", "aarch64-unknown-qnx/notes")):
        expect(f"plain    {c5 / 'target-tri' / n}: its CACHEDIR.TAG has the signature, but it holds {extra}, which cargo "
               "does not make" in d, f"[R5-3 triples] target-tri/{n} was not plain: {d}")
    said(c5 / "target-coord", "refused", f"never a unit: it holds {c5 / 'target-coord' / 'tree'}, the landing's own checkout",
         d, "[R5 never holds]")
    said(lk / "build", "refused", f"a lock is held around it: {lk / 'lock'} (pid {h5.pid})", d, "[R5-2 locks]")
    took(free / "build", "cache", d, "[R5-2 locks]")
    said(c5 / "target-lk" / "cwd", "refused", f"in use: pid {s5.pid} (sleep) cwd {c5 / 'target-lk' / 'cwd' / 'release'}", d,
         "[R5-2 locks]")
    said(c5 / "target-lk" / "env", "refused", f"in use: pid {b5.pid} (sleep) CARGO_TARGET_DIR {c5 / 'target-lk' / 'env'}", d,
         "[R5-2 env]")
    said(rl / "a", "refused", f"whose logs/HEAD names {wip[:12]}, a commit on no branch, tag or remote ref", d, "[R5-5a reflog]")
    said(rl / "b", "refused", f"whose ORIG_HEAD names {lone[:12]}, a commit on no branch, tag or remote ref", d, "[R5-5a reflog]")
    said(rl / "c", "refused", "its logs/HEAD names ", d, "[R5-5a reflog]")
    took(rl / "ok", "worktree", d, "[R5-5a reflog]")
    said(au, "refused", "git status does not look at README (assume-unchanged)", d, "[R5-5b ls-files]")
    said(sk, "refused", "git status does not look at README (skip-worktree)", d, "[R5-5b ls-files]")
    said(co, "refused", f"git's top folder there is {twin}, not the folder itself", d, "[R5-5c toplevel]")
    took(fsm, "checkout", d, "[R5-5c fsmonitor]")
    expect(not (t / "fsmonitor-ran").exists(), f"[R5-5c fsmonitor] a checkout's fsmonitor hook ran: {d}")
    said(c5 / "target-ro" / "x", "refused", f"it holds {FROZEN_TEXT}: {c5 / 'target-ro' / 'x' / 'release' / 'run.sh'}", d,
         "[R5-6 frozen]")
    said(c5 / "target-ro" / "k", "refused", f"it holds {FROZEN_TEXT}: {c5 / 'target-ro' / 'k' / 'release' / 'key'}", d,
         "[R5-6 frozen]")
    said(c5 / "target-cite" / "build", "refused", f"never a unit: it holds {c5 / 'target-cite' / 'build' / 'release' / 'vigil_x'}, "
         "cited in docs/results/cite.md at HEAD", d, "[R5-7 cited]")
    took(c5 / "target-cite" / "other", "cache", d, "[R5-7 cited]")
    took(c5 / "target-cite" / "loose", "cache", d, "[R5-7 cited]")
    rc, d, _ = inproc(*base5, CLOCK=at5)
    adopted5 = {x["path"] for x in load_records(ctx) if x.get("owner") == "legacy"}
    goes = {c5 / "target-tmp" / "ok", c5 / "target-tri" / "ok", rl / "ok", fsm, c5 / "target-cite" / "loose"}
    expect(adopted5 == {str(p) for p in goes | {free / "build", c5 / "target-cite" / "other"}}, f"[R5] adopt's records: {adopted5} {d}")
    # At gc: a flock held beside the free build/ since adopt, one on the scratch root's .bin.lock (a
    # verify slot launcher's, around every lease) and a doc committed since that cites other/'s
    # binary: the three stay; the rest goes. Once the locks are let go, the two go too.
    h6 = kid([sys.executable, "-I", "-c", _FLOCKER, str(free / "lock"), "dumpable"], cwd=str(t), stdout=subprocess.PIPE, text=True)
    ready(h6, "locked")
    p_l5 = released("r5", "a lease while a launcher holds .bin.lock")
    Path(root, ".bin.lock").touch()
    h7 = kid([sys.executable, "-I", "-c", _FLOCKER, str(root / ".bin.lock"), "dumpable"], cwd=str(t), stdout=subprocess.PIPE,
             text=True)
    ready(h7, "locked")
    Path(repo, "docs", "results", "later.md").write_text("Since adopt: code/target-cite/other/release/y\n")
    git("add", "docs/results/later.md")
    git("commit", "-q", "-m", "a doc cites other")
    rc, out, _ = inproc("gc", CLOCK=at5)
    expect((free / "build").is_dir() and f"a lock is held around it: {free / 'lock'} (pid {h6.pid})"
           in gclines(out).get(f"refused  {free / 'build'}", ""), f"[R5-2 locks] gc took a build/ whose verify's lock is held: {out}")
    expect(os.path.isdir(p_l5) and f"a lock is held around it: {root / '.bin.lock'} (pid {h7.pid})"
           in gclines(out).get(f"refused  {p_l5}", ""), f"[R5-2 locks] gc took a lease while a lock in the scratch root was held: {out}")
    expect((c5 / "target-cite" / "other").is_dir() and "cited in docs/results/later.md at HEAD"
           in gclines(out).get(f"refused  {c5 / 'target-cite' / 'other'}", ""), f"[R5-7 cited] gc took a cited cache folder: {out}")
    expect(not any(p.exists() for p in goes), f"[R5] gc did not delete what may go: {out}")
    for k in (h6, h7):
        k.kill()
        k.wait()
    rc, out, _ = inproc("gc", CLOCK=at5)
    expect(not (free / "build").exists() and not os.path.exists(p_l5) and (c5 / "target-cite" / "other").is_dir(),
           f"[R5-2 locks] once the locks were let go, gc did not delete the two: {out}")

    # ---- r6 (review ae46ec16, second): a registration alone is no worktree; no prune drops one gc
    # may still need, and none stays registered past its record's end ------------------------------
    # [R6-4 untracked cache] git in a checkout gc judges runs with core.untrackedCache=false over
    # that checkout's own config, as with core.fsmonitor (git_bytes, which both status calls use).
    uc = t / "uc-clone"
    git("clone", "-q", "--no-hardlinks", str(repo), str(uc))
    git("config", "core.untrackedCache", "true", cwd=uc)
    git("config", "core.fsmonitor", "true", cwd=uc)
    expect([git_bytes(str(uc), "config", "--get", k).stdout.strip() for k in ("core.untrackedCache", "core.fsmonitor")]
           == [b"false", b"false"], "[R6-4 untracked cache] a checkout's own core.untrackedCache or core.fsmonitor reaches gc's git")

    def regs():
        return {x.path: x for x in worktrees(ctx)}
    # [R6-1b trash locks] Leases A, B and D, released in that order, each holding a registered
    # worktree (clean, its HEAD on a ref). A gc stopped by --max-seconds inside B's deletion (after
    # its first entry): A is deleted and its worktree pruned at once, before B moves; B's worktree,
    # locked before the move (TRASH_LOCK, naming B's trash path), keeps its registration through a
    # `git worktree prune` someone runs while B is in the trash, and through gc's own prune; D is
    # not looked at. Unlocked by hand (as a gc before r6 left one), the next gc, while B is kept in
    # the trash (a user in it), locks it again and deletes D, whose worktree it prunes at once.
    # Once B's user is gone, the next gc finishes B and prunes its worktree: none stays registered.
    pa, pb, pd = (new("r6", f"holds a worktree ({n})") for n in "ABD")
    for p in (pa, pb, pd):
        wtree5(Path(p, "wt"))
        run("lease", "release", p)
    Path(pb, "a").write_text("B's first entry\n")   # rmtree goes in name order: a, then wt
    now6 = time.time()
    for p, dt in ((pa, -30), (pb, -20), (pd, 60)):
        edit("r6", os.path.basename(p), released=now6 + dt)
    tick6, seen6 = [0.0], {}

    def slow_b(path, name):
        if os.path.basename(path).startswith(f"r6.{os.path.basename(pb)}.") and name == "a":
            tick6[0] += 100.0

    def at_b(rec):
        if rec["path"] == pb:
            seen6["a"] = f"{pa}/wt" in regs()
            git("worktree", "prune")   # someone's prune, while B is in the trash
            seen6["b"] = f"{pb}/wt" in regs()
    rc, out, _ = inproc("gc", "--max-seconds", "50", HOOKS={"rmtree_entry": slow_b, "after_move": at_b}, MONO=lambda: tick6[0])
    rb, w6 = record(pb), regs()
    expect(not os.path.exists(pa) and record(pa) is None and seen6 == {"a": False, "b": True},
           f"[R6-1b trash locks] A's worktree was not pruned at once, or B's was pruned in the trash: {seen6} {out}")
    expect(rb and rb["state"] == "deleting" and rb.get("rm_started") and os.path.isdir(os.path.join(rb["trash"], "wt"))
           and not os.path.exists(os.path.join(rb["trash"], "a")) and "--max-seconds passed during its deletion" in out
           and f"{pb}/wt" in w6 and w6[f"{pb}/wt"].locked and w6[f"{pb}/wt"].lock_reason == trash_lock(rb["trash"])
           and "git worktree prune: " in out and f"1 inside a folder in the trash kept, locked (e.g. {pb}/wt)" in out
           and os.path.isdir(pd) and record(pd)["state"] == "released",
           f"[R6-1b trash locks] after a gc stopped inside B's deletion: {out} {rb} {w6.get(f'{pb}/wt')}")
    git("worktree", "unlock", f"{pb}/wt")
    in_b = kid(["sleep", "120"], cwd=rb["trash"])
    wait_for(lambda: os.readlink(f"/proc/{in_b.pid}/cwd") == rb["trash"], "the user in B's trash")
    rc, out, _ = inproc("gc")
    w6 = regs()
    expect(not os.path.exists(pd) and record(pd) is None and f"{pd}/wt" not in w6 and record(pb)["state"] == "deleting"
           and os.path.isdir(rb["trash"]) and f"{pb}/wt" in w6 and w6[f"{pb}/wt"].locked
           and w6[f"{pb}/wt"].lock_reason == trash_lock(rb["trash"]) and "half deleted: kept in the trash" in out,
           f"[R6-1b trash locks] with B kept in the trash, D's worktree was not pruned, or B's not locked again: {out} {w6.get(f'{pb}/wt')}")
    in_b.kill()
    in_b.wait()
    rc, out, _ = inproc("gc")
    expect(record(pb) is None and not os.path.exists(rb["trash"]) and f"{pb}/wt" not in regs(),
           f"[R6-1b trash locks] B's worktree stayed registered after B was deleted: {out} {regs().get(f'{pb}/wt')}")
    # [R6-1a seen] A path registered as a worktree where git cannot see one: a plain folder made
    # where the worktree was (its .git gone with it), a .git naming another worktree's registration,
    # a clone made at the path, and a cache folder holding a registered path with nothing there:
    # each refused; the worktree whose registration the .git names goes. [R6-4 tmp names] A cache
    # folder whose tmp/ holds vigil-cloud-tests goes; one holding vigil-cloud-tests-other is plain.
    rg = c5 / "target-reg"
    gone = wtree5(rg / "gone")
    shutil.rmtree(gone)
    put_files(gone, "notes.txt")
    wa, wb = wtree5(rg / "a"), wtree5(rg / "b")
    Path(wa, ".git").write_bytes(Path(wb, ".git").read_bytes())
    cl = wtree5(rg / "clone")
    shutil.rmtree(cl)
    git("clone", "-q", "--no-hardlinks", str(repo), str(cl))
    cachedir(rg / "cache", "release/x")
    shutil.rmtree(wtree5(rg / "cache" / "wt"))
    later = wtree5(rg / "later")
    cachedir(c5 / "target-tmp6" / "cloud", "tmp/vigil-cloud-tests/x")
    cachedir(c5 / "target-tmp6" / "cloudx", "tmp/vigil-cloud-tests-other/x")
    # [R6-1b add] A worktree unit (a verify's tree/): once gc deletes it, its registration is gone
    # with it, and `git worktree add` at its path works again (verify_patch's refresh_tree).
    vt = wtree5(c5 / "target-vt" / "l1" / "tree")
    t6 = time.time()

    def at6():
        return t6 + SIX + 300
    base6 = ["adopt", "--discover", "--owner", "legacy", "--purpose", "r6", "--released"]
    rc, d, _ = inproc(*base6, "--dry-run", CLOCK=at6)
    seen_text = "registered, but git cannot see it: "
    said(gone, "refused", f"it holds a worktree {gone} {seen_text}no .git in {gone}", d, "[R6-1a seen]")
    said(wa, "refused", f"it holds a worktree {wa} {seen_text}its .git names {regs()[str(wb)].admin}, not its registration "
         f"{regs()[str(wa)].admin}", d, "[R6-1a seen]")
    said(cl, "refused", f"it holds a worktree {cl} {seen_text}its .git is a folder, not a gitdir file", d, "[R6-1a seen]")
    said(rg / "cache", "refused", f"it holds a worktree {rg / 'cache' / 'wt'} {seen_text}nothing is at {rg / 'cache' / 'wt'}", d,
         "[R6-1a seen]")
    took(wb, "worktree", d, "[R6-1a seen]")
    took(later, "worktree", d, "[R6-1a seen]")
    took(vt, "worktree", d, "[R6-1b add]")
    took(c5 / "target-tmp6" / "cloud", "cache", d, "[R6-4 tmp names]")
    expect(f"plain    {c5 / 'target-tmp6' / 'cloudx'}: its CACHEDIR.TAG has the signature, but it holds "
           "tmp/vigil-cloud-tests-other, which cargo does not make and no test of the repository makes there (TMP_NAMES)" in d,
           f"[R6-4 tmp names] a cache folder holding tmp/vigil-cloud-tests-other was not plain: {d}")
    rc, d, _ = inproc(*base6, CLOCK=at6)
    # At gc, later/'s .git is gone (its folder the same): a plain folder at a registered path, refused.
    # The worktree unit's own registration (the unit is the worktree, nothing inside it) is locked
    # before it moves, as a worktree inside a folder is: TRASH_LOCK, naming its trash path.
    os.unlink(later / ".git")
    vt_lock = {}

    def at_vt(rec):
        if rec["path"] == str(vt):
            x = regs().get(str(vt))
            vt_lock.update(lock=x.lock_reason if x and x.locked else None, want=trash_lock(rec["trash"]))
    rc, out, _ = inproc("gc", CLOCK=at6, HOOKS={"after_move": at_vt})
    expect(vt_lock and vt_lock["lock"] == vt_lock["want"],
           f"[R6-1b add] the worktree unit's own registration was not locked while it was in the trash: {vt_lock} {out}")
    expect(later.is_dir() and f"it holds a worktree {later} {seen_text}no .git in {later}" in gclines(out).get(f"refused  {later}", ""),
           f"[R6-1a seen] gc took a registered path with no .git: {out}")
    expect(not vt.exists() and not wb.exists() and str(vt) not in regs() and not (c5 / "target-tmp6" / "cloud").exists(),
           f"[R6-1b add] gc did not delete the worktree unit, or left its registration: {out} {regs().get(str(vt))}")
    r6a = subprocess.run(["git", "-C", str(repo), "worktree", "add", "-q", "--detach", str(vt), x5], capture_output=True, text=True,
                         env=git_env())
    expect(r6a.returncode == 0 and (vt / ".git").is_file(),
           f"[R6-1b add] git worktree add at a deleted worktree unit's path failed: {r6a.stderr} {out}")

    # [R7-1 symlink] A registered path through a symlink: the folder git finds there is another, which
    # a deletion here would not reach, and whose registration the prune after it would drop. adopt
    # refuses a cache folder whose release/sub/, holding a registered worktree, was moved away and a
    # symlink left in its place, and one holding a registered path that is a symlink to itself.
    # [R7-6 open] A registered worktree whose .git is a FIFO (opened without waiting on it: first the
    # call alone, bounded, 10 s, so a wait fails the check) or a symlink to its own gitdir file (never
    # followed) is refused; a folder whose CACHEDIR.TAG is a folder has no tag (fstat before any
    # read). [R7-7f ambiguous] So is a path two admin dirs name; [R7-4 twice] and while it is so, no
    # prune runs (a stale registration stays).
    through = "registered, but git cannot see it here: its path goes through a symlink"
    special = "its .git is a symlink or special file, not a gitdir file"
    sy = c5 / "target-sym"
    cachedir(sy / "cache", "release/x")
    sw = wtree5(sy / "cache" / "release" / "sub" / "wt")
    sw_admin = regs()[str(sw)].admin
    os.rename(sy / "cache" / "release" / "sub", t / "r7-away")
    os.symlink(t / "r7-away", sy / "cache" / "release" / "sub")
    cachedir(sy / "loop", "release/x")
    lw = wtree5(sy / "loop" / "release" / "lw")
    shutil.rmtree(lw)
    os.symlink("lw", lw)
    fifo = wtree5(c5 / "target-open" / "fifo")
    os.unlink(fifo / ".git")
    os.mkfifo(fifo / ".git")

    class Stuck(Exception):
        """A bounded call's alarm: no OSError (TimeoutError is one), so no `except OSError` in the
        code under test takes it for an error of its own and answers as if it had not waited."""

    def bounded(fn, *args):
        def stuck(_signum, _frame):
            raise Stuck(f"{fn.__name__} waited on a FIFO")
        old = signal.signal(signal.SIGALRM, stuck)
        signal.alarm(10)
        try:
            return fn(*args)
        except Stuck as e:
            return str(e)
        finally:
            signal.alarm(0)
            signal.signal(signal.SIGALRM, old)
    why7 = bounded(registration_problem, regs()[str(fifo)], str(fifo))
    expect(why7 == f"it holds a worktree {fifo} {seen_text}{special}",
           f"[R7-6 open] a .git that is a FIFO was waited on, or not judged special: {why7}")
    lk7 = wtree5(c5 / "target-open" / "link")
    (t / "r7-gitfile").write_bytes((lk7 / ".git").read_bytes())
    os.unlink(lk7 / ".git")
    os.symlink(t / "r7-gitfile", lk7 / ".git")
    tagdir = c5 / "target-tagdir" / "x"
    (tagdir / "CACHEDIR.TAG").mkdir(parents=True)
    put_files(tagdir, "release/x")
    dup = wtree5(c5 / "target-dup" / "wt")
    dup_admin = regs()[str(dup)].admin
    shutil.copytree(dup_admin, dup_admin + "-twin")
    t7 = time.time()

    def at7():
        return t7 + SIX + 300
    rc, d, _ = inproc("adopt", "--discover", "--owner", "legacy", "--purpose", "r7", "--released", "--dry-run", CLOCK=at7)
    expect(rc == 0 and f"  {tagdir}  (" not in d, f"[R7-6 open] a folder whose CACHEDIR.TAG is a folder broke adopt, or was taken: {d}")
    said(sy / "cache", "refused", f"it holds a worktree {sw} {through} (to {os.path.realpath(t / 'r7-away' / 'wt')})", d,
         "[R7-1 symlink]")
    said(sy / "loop", "refused", f"it holds a worktree {lw} {through} (to {os.path.realpath(lw)})", d, "[R7-1 symlink]")
    said(fifo, "refused", f"it holds a worktree {fifo} {seen_text}{special}", d, "[R7-6 open]")
    said(lk7, "refused", f"it holds a worktree {lk7} {seen_text}{special}", d, "[R7-6 open]")
    said(dup, "refused", f"it holds a worktree {dup} {seen_text}its .git names {dup_admin}, and no one registration names {dup} back",
         d, "[R7-7f ambiguous]")
    with seams():
        p7 = prune(ctx, False)
    expect(p7.startswith(f"git worktree prune skipped: {dup} is registered twice") and str(lw) in regs(),
           f"[R7-4 twice] a prune ran while a path was registered twice: {p7}")
    shutil.rmtree(dup_admin + "-twin")
    os.unlink(fifo / ".git")

    # [R7-1 symlink] At gc, in place: a lease holding a registered worktree whose sub/ was moved away
    # (a symlink left in its place) is refused; in the trash: one whose sub/ is swapped for a
    # symlink once it is there is put back. [R7-7a seen in trash] So is one whose worktree's .git is
    # removed, or swapped for another registration's, while its folder is in the trash. [R7-7c own
    # lock] And one whose worktree someone locks while it is there: their lock stays. [R7-7d lock
    # first] gc locks a worktree before its folder moves: it is locked at the rename, and a prune
    # someone runs right after the rename (before the record is written) keeps its registration.
    pin, ptr, pgr, pgs, plk, pord = (Path(new("r7", f"r7 {n}")) for n in ("in place", "in trash", "git gone", "git swapped",
                                                                           "locked", "order"))
    for p in (pin, ptr, pgr, pgs, plk, pord):
        wtree5(p / "sub" / "wt" if p in (pin, ptr) else p / "wt")
        run("lease", "release", str(p))
    os.rename(pin / "sub", t / "r7-away-g")
    os.symlink(t / "r7-away-g", pin / "sub")
    sw_git = (t / "r7-away" / "wt" / ".git").read_bytes()
    seen7 = {}

    def at_move7(rec):
        tr7 = rec["trash"]
        if rec["path"] == str(ptr):
            os.rename(os.path.join(tr7, "sub"), os.path.join(tr7, "sub.real"))
            os.symlink("sub.real", os.path.join(tr7, "sub"))
        elif rec["path"] == str(pgr):
            os.unlink(os.path.join(tr7, "wt", ".git"))
        elif rec["path"] == str(pgs):
            Path(tr7, "wt", ".git").write_bytes(sw_git)
        elif rec["path"] == str(plk):
            git("worktree", "unlock", f"{plk}/wt")
            git("worktree", "lock", "--reason", "someone's own", f"{plk}/wt")

    def at_rename7(rec, dst):
        if rec["path"] == str(pord):
            x = regs().get(f"{pord}/wt")
            seen7["locked"] = bool(x and x.locked and x.lock_reason == trash_lock(dst))

    def after_rename7(rec, dst):
        if rec["path"] == str(pord):
            git("worktree", "prune")   # someone's prune, after the rename and before the record is written
            seen7["kept"] = f"{pord}/wt" in regs()
    rc, out, _ = inproc("gc", HOOKS={"after_move": at_move7, "at_rename": at_rename7, "after_rename": after_rename7})
    g7, w7 = gclines(out), regs()
    expect(pin.is_dir() and f"{pin}/sub/wt" in w7 and f"it holds a worktree {pin}/sub/wt {through} (to "
           f"{os.path.realpath(t / 'r7-away-g' / 'wt')})" in g7.get(f"refused  {pin}", ""),
           f"[R7-1 symlink] gc took a lease holding a registered path through a symlink: {out}")
    expect(ptr.is_dir() and all(x in g7.get(f"refused  {ptr}", "") for x in (through, "(seen in the trash)", "(put back where it was)")),
           f"[R7-1 symlink] a lease whose registered path went through a symlink in the trash was not put back: {out}")
    expect(pgr.is_dir() and f"it holds a worktree {pgr}/wt {seen_text}no .git in " in g7.get(f"refused  {pgr}", "")
           and pgs.is_dir() and f"it holds a worktree {pgs}/wt {seen_text}its .git names {sw_admin}, not its registration "
           in g7.get(f"refused  {pgs}", ""),
           f"[R7-7a seen in trash] a worktree whose .git was removed or swapped in the trash was not refused there: {out}")
    expect(plk.is_dir() and f"it holds a locked worktree {plk}/wt (seen in the trash)" in g7.get(f"refused  {plk}", "")
           and getattr(w7.get(f"{plk}/wt"), "lock_reason", None) == "someone's own",
           f"[R7-7c own lock] a worktree someone locked while its folder was in the trash was taken, or lost that lock: {out}")
    expect(seen7 == {"locked": True, "kept": True} and not pord.exists() and f"{pord}/wt" not in w7,
           f"[R7-7d lock first] a worktree was not locked before its folder moved, or lost its registration to a prune "
           f"run right after the rename: {seen7} {out}")
    git("worktree", "unlock", f"{plk}/wt")

    # [R7-4 malformed] A malformed record in the trash holds nothing: the TRASH_LOCK naming its trash
    # path (gone) is let go, and its registration pruned. [R7-7b lexists] A TRASH_LOCK whose trash
    # folder is there, though no record names it, stays.
    mw = wtree5(t / "r7-mal" / "wt")
    mt = os.path.join(ctx.trash, "r7.mal.1.abcdef")
    git("worktree", "lock", "--reason", trash_lock(mt), str(mw))
    shutil.rmtree(t / "r7-mal")
    Path(ctx.record_file("r7", "mal")).write_text(json.dumps({
        "tool": "another-tool/1", "owner": "r7", "id": "mal", "kind": "lease", "state": "deleting", "path": str(t / "r7-mal"),
        "trash": mt, "dev": 1, "ino": 1}))
    ow = wtree5(t / "r7-orphan" / "wt")
    ot = os.path.join(ctx.trash, "r7.orphan.1.abcdef")
    os.makedirs(ot)
    git("worktree", "lock", "--reason", trash_lock(ot), str(ow))
    shutil.rmtree(t / "r7-orphan")
    with seams():
        p7 = prune(ctx, False)
    w7 = regs()
    expect(str(mw) not in w7, f"[R7-4 malformed] a malformed record in the trash kept a registration: {p7}")
    expect(str(ow) in w7 and w7[str(ow)].locked and w7[str(ow)].lock_reason == trash_lock(ot),
           f"[R7-7b lexists] a TRASH_LOCK whose trash folder is there was let go: {p7}")

    # [R7-3 holds] What only a prunable registration holds keeps it: locked around the prune,
    # unlocked after, each named in the prune's line. A commit only its HEAD's log names (made and
    # reset away), one only its ORIG_HEAD names, a registration no admin dir names (its gitdir file
    # not <path>/.git), and, by existence alone, in its admin dir: a loose ref under refs/ (at
    # depth), MERGE_HEAD, CHERRY_PICK_HEAD, REVERT_HEAD, rebase-merge/, rebase-apply/, BISECT_LOG,
    # another BISECT_* file. A config.worktree alone keeps nothing: it is pruned. [R8-A1 auto]
    # Neither does an AUTO_MERGE alone (a tree's sha, as git leaves it after a finished merge).
    keep7 = {}
    a7 = wtree5(t / "r7-k" / "log")
    Path(a7, "README").write_text("wip\n")
    git("commit", "-q", "-am", "wip r7", cwd=a7)
    wip7 = git("rev-parse", "HEAD", cwd=a7).strip()
    git("reset", "-q", "--hard", x5, cwd=a7)
    keep7[str(a7)] = f"its logs/HEAD names {wip7[:12]}, a commit on no ref"
    b7 = wtree5(t / "r7-k" / "orig")
    lone7 = git("commit-tree", "-m", "a lone commit, r7", f"{x5}^{{tree}}", cwd=b7).strip()
    Path(regs()[str(b7)].admin, "ORIG_HEAD").write_text(lone7 + "\n")
    keep7[str(b7)] = f"its ORIG_HEAD names {lone7[:12]}, a commit on no ref"
    for name, rel in (("ref", "refs/bisect/bad"), ("ref-deep", "refs/worktree/a/b"), ("merge", "MERGE_HEAD"),
                      ("pick", "CHERRY_PICK_HEAD"), ("revert", "REVERT_HEAD"),
                      ("rebase-m", "rebase-merge/head-name"), ("rebase-a", "rebase-apply/next"), ("bisect", "BISECT_LOG"),
                      ("bisect-x", "BISECT_TERMS")):
        kw7 = wtree5(t / "r7-k" / name)
        Path(regs()[str(kw7)].admin, rel).parent.mkdir(parents=True, exist_ok=True)
        Path(regs()[str(kw7)].admin, rel).write_text(x5 + "\n")
        keep7[str(kw7)] = f"its admin dir holds {rel.split('/')[0] if rel.startswith('rebase') else rel}"
    cw = wtree5(t / "r7-k" / "config")
    Path(regs()[str(cw)].admin, "config.worktree").write_text("[core]\n\tsparseCheckout = false\n")
    aw = wtree5(t / "r7-k" / "auto")
    Path(regs()[str(aw)].admin, "AUTO_MERGE").write_text(git("rev-parse", f"{x5}^{{tree}}").strip() + "\n")
    nw = wtree5(t / "r7-k" / "noadmin")
    Path(regs()[str(nw)].admin, "gitdir").write_text(f"{t / 'r7-k' / 'nowhere' / 'notgit'}\n")
    keep7[str(t / "r7-k" / "nowhere" / "notgit")] = "no one admin dir in worktrees/ names it, so what it holds cannot be read"
    shutil.rmtree(t / "r7-k")
    with seams():
        p7 = prune(ctx, False)
    w7 = regs()
    missing7 = [p for p, why in keep7.items() if p not in w7 or w7[p].locked or f"{p}: {why}" not in p7]
    expect(not missing7 and str(cw) not in w7 and "prunable kept, locked around the prune" in p7,
           f"[R7-3 holds] a prune dropped, or left locked, or did not name, a registration holding what nothing else keeps "
           f"({missing7}), or kept one holding only a config.worktree: {p7}")
    expect(str(aw) not in w7, f"[R8-A1 auto] a prune kept a registration holding only an AUTO_MERGE (a tree): {p7}")

    # [R7-7e lock fails] When a lock the prune needs fails, no prune follows (a stale registration
    # stays): the lock around it (a registration whose HEAD is on no ref, its admin dir read-only),
    # and the lock again of one in a folder held in the trash, unlocked by hand (the same). Once
    # both can be locked, the prune runs.
    fw = wtree5(t / "r7-fail" / "wt")
    Path(fw, "README").write_text("only here\n")
    git("commit", "-q", "-am", "r7 fail", cwd=fw)
    fw_admin = regs()[str(fw)].admin
    shutil.rmtree(t / "r7-fail")
    st7 = wtree5(t / "r7-stale" / "wt")
    shutil.rmtree(t / "r7-stale")
    os.chmod(fw_admin, 0o555)
    with seams():
        p7 = prune(ctx, False)
    os.chmod(fw_admin, 0o755)
    expect(p7.startswith(f"git worktree prune skipped: a lock failed: {fw} (its HEAD ") and str(st7) in regs(),
           f"[R7-7e lock fails] a prune ran though its lock around a registration failed: {p7}")
    hp = Path(new("r7", "held in the trash, its worktree unlocked by hand"))
    hw = wtree5(hp / "wt")
    run("lease", "release", str(hp))
    ht = os.path.join(ctx.trash, f"r7.{hp.name}.1.abcdef")
    os.rename(hp, ht)
    edit("r7", hp.name, state="held-in-trash", trash=ht)
    hw_admin = regs()[str(hw)].admin
    os.chmod(hw_admin, 0o555)
    with seams():
        p7 = prune(ctx, False)
    os.chmod(hw_admin, 0o755)
    expect(p7.startswith(f"git worktree prune skipped: a lock failed: {hw} (in the trash at {ht})") and str(st7) in regs(),
           f"[R7-7e lock fails] a prune ran though the lock again of a registration in the trash failed: {p7}")
    with seams():
        p7 = prune(ctx, False)
    w7 = regs()
    expect(str(st7) not in w7 and str(fw) in w7 and not w7[str(fw)].locked
           and getattr(w7.get(str(hw)), "lock_reason", None) == trash_lock(ht),
           f"[R7-7e lock fails] once its locks could be taken, the prune did not run as it should: {p7}")

    # [R7-2 lock] Every prune holds the repository's prune lock: while another process holds it,
    # gc's prune is skipped and said, and so is the one of a gc with no scratch root; once it is
    # free, the prune runs.
    plock = os.path.join(common_dir(ctx), PRUNE_LOCK)
    s7 = wtree5(t / "r7-s" / "wt")
    shutil.rmtree(t / "r7-s")
    h7 = kid([sys.executable, "-I", "-c", _FLOCKER, plock, "dumpable"], cwd=str(t), stdout=subprocess.PIPE, text=True)
    ready(h7, "locked")
    skip7 = f"git worktree prune skipped: another prune holds {plock} (waited 0.3 s; the next gc prunes)"
    rc, out, _ = inproc("gc", PRUNE_WAIT=0.3)
    expect(skip7 in out and str(s7) in regs(), f"[R7-2 lock] gc pruned while another process held the prune lock: {out}")
    o7 = io.StringIO()
    with seams(PRUNE_WAIT=0.3), contextlib.redirect_stdout(o7), contextlib.redirect_stderr(io.StringIO()):
        cmd_gc(Ctx(root=str(t / "r7-no-root"), repo=ctx.repo), None, False)
    expect(o7.getvalue() == f"gc: no scratch root at {t / 'r7-no-root'}: nothing to do\n{skip7}\n" and str(s7) in regs(),
           f"[R7-2 lock] a gc with no scratch root pruned while another process held the prune lock: {o7.getvalue()}")
    h7.kill()
    h7.wait()
    with seams():
        p7 = prune(ctx, False)
    expect(str(s7) not in regs(), f"[R7-2 lock] once the prune lock was free, the prune did not run: {p7}")

    # [R8-A3 open] A prune lock that cannot be opened (here a symlink, never followed) skips the
    # prune, said; nothing is made where it points. [R8-A5 start] When this process's start time
    # cannot be read, no lock around a prune can name it: it is not taken, and no prune runs.
    s8 = wtree5(t / "r8-s" / "wt")
    shutil.rmtree(t / "r8-s")
    os.unlink(plock)
    os.symlink(t / "r8-elsewhere", plock)
    with seams():
        p8 = prune(ctx, False)
    expect(p8.startswith(f"git worktree prune skipped: cannot open {plock}: ") and str(s8) in regs()
           and not os.path.lexists(t / "r8-elsewhere"),
           f"[R8-A3 open] a prune ran though its lock file could not be opened, or followed its symlink: {p8}")
    os.unlink(plock)
    n8 = wtree5(t / "r8-n" / "wt")
    Path(n8, "README").write_text("only here, r8\n")
    git("commit", "-q", "-am", "r8 no ref", cwd=n8)
    shutil.rmtree(t / "r8-n")
    with seams(PROC=str(t / "r8-noproc")):
        p8 = prune(ctx, False)
    w8 = regs()
    expect(p8.startswith("git worktree prune skipped: a lock failed: ") and "this process's start time cannot be read" in p8
           and str(s8) in w8 and str(n8) in w8 and not w8[str(n8)].locked
           and not any(x.locked and x.lock_reason.startswith(AROUND_LOCK) for x in w8.values()),
           f"[R8-A5 start] a prune ran, or a lock was taken, though this process's start time could not be read: {p8}")
    with seams():
        p8 = prune(ctx, False)
    expect(str(s8) not in regs() and str(n8) in regs(), f"[R8-A5 start] with its start time read, the prune did not run: {p8}")

    # [R8-N2 gc lock] gc's own lock opens the same way: a .leases/.gc.lock that is a symlink is
    # refused (gc says so and exits 2), and nothing is made where it points.
    glock = os.path.join(ctx.registry, ".gc.lock")
    with contextlib.suppress(FileNotFoundError):
        os.unlink(glock)
    os.symlink(t / "r8-gc-elsewhere", glock)
    rc, out, err = inproc("gc")
    os.unlink(glock)
    expect(rc == 2 and f"scratch: cannot open {glock}: " in err and not os.path.lexists(t / "r8-gc-elsewhere"),
           f"[R8-N2 gc lock] gc ran though its own lock file was a symlink, or followed it ({rc}): {out}{err}")

    # [R8-A4 tag] A CACHEDIR.TAG that is a symlink to a signed tag is no tag (never followed), nor is
    # a FIFO (opened without waiting on it; the call is bounded, 10 s, so a wait fails the check).
    tg = t / "r8-tag"
    for name in ("signed", "link", "fifo"):
        (tg / name).mkdir(parents=True)
    (tg / "signed" / "CACHEDIR.TAG").write_bytes(CACHEDIR_SIGNATURE + b"\n")
    os.symlink(tg / "signed" / "CACHEDIR.TAG", tg / "link" / "CACHEDIR.TAG")
    os.mkfifo(tg / "fifo" / "CACHEDIR.TAG")
    tags8 = [bounded(tag_problem, str(tg / name)) for name in ("signed", "link", "fifo")]
    expect(tags8 == [None, "no tag", "no tag"],
           f"[R8-A4 tag] a signed tag through a symlink, or a FIFO, was taken as a tag, or a signed tag was not: {tags8}")

    # [R7-7f unquote] A lock reason git writes C-quoted (a tab, a quote, a backslash, a newline, bytes
    # over 0x7f) is read back as it was; an unquoted one as it is.
    expect(c_unquote('"a\\tb\\"c\\\\d\\303\\251\\n"') == 'a\tb"c\\d\u00e9\n' and c_unquote("plain") == "plain"
           and c_unquote('"') == '"', "[R7-7f unquote] c_unquote")
    qw = wtree5(t / "r7-q" / "wt")
    qr = 'tab\there "quoted" back\\slash \u00e9 line\nnext'
    git("worktree", "lock", "--reason", qr, str(qw))
    expect(regs()[str(qw)].lock_reason == qr, f"[R7-7f unquote] a lock reason git quotes was not read back as it was: "
           f"{regs()[str(qw)].lock_reason!r}")
    git("worktree", "unlock", str(qw))


def main(argv: list[str]) -> int:
    ap = argparse.ArgumentParser(prog="scratch.py", description=__doc__.split("\n\n", 1)[0])
    ap.add_argument("--root", help="the scratch root (default <repo>/code/target-scratch)")
    ap.add_argument("--repo", help="the repository checkout (default: the one this file sits in)")
    ap.add_argument("--check", action="store_true", help="self-test in a temporary dir")
    ap.add_argument("--stop", metavar="pass-POINT", help="with --check: end it at POINT, passed (its run of itself)")
    sub = ap.add_subparsers(dest="cmd")
    lease = sub.add_parser("lease").add_subparsers(dest="lease_cmd", required=True)
    ln = lease.add_parser("new")
    ln.add_argument("--owner", required=True)
    ln.add_argument("--purpose", required=True)
    ln.add_argument("--ttl", type=float)
    ln.add_argument("--id")
    ln.add_argument("--exist-ok", action="store_true")
    ln.add_argument("--permanent", action="store_true")
    lr = lease.add_parser("renew")
    lr.add_argument("ident")
    lr.add_argument("--ttl", type=float)
    lre = lease.add_parser("release")
    lre.add_argument("ident")
    lre.add_argument("--retire-slot", action="store_true")
    ls = lease.add_parser("show")
    ls.add_argument("ident")
    ls.add_argument("--field")
    lm = lease.add_parser("mark")
    lm.add_argument("ident")
    mg = lm.add_mutually_exclusive_group(required=True)
    mg.add_argument("--broken", metavar="TEXT")
    mg.add_argument("--fixed", action="store_true")
    w = sub.add_parser("with")
    w.add_argument("--owner", required=True)
    w.add_argument("--purpose", required=True)
    w.add_argument("--ttl", type=float)
    w.add_argument("--keep")
    w.add_argument("command", nargs=argparse.REMAINDER)
    g = sub.add_parser("gc")
    g.add_argument("--free-below", type=float, metavar="GB")
    g.add_argument("--max-seconds", type=float, metavar="S")
    g.add_argument("--dry-run", action="store_true")
    sub.add_parser("status").add_argument("--no-size", action="store_true")
    a = sub.add_parser("adopt")
    which = a.add_mutually_exclusive_group(required=True)
    which.add_argument("--list", metavar="FILE")
    which.add_argument("--discover", action="store_true", help="every unit under <repo>/code/target-*/ (rule K (4))")
    a.add_argument("--owner", required=True)
    a.add_argument("--purpose", required=True)
    a.add_argument("--released", action="store_true")
    a.add_argument("--min-age-hours", type=float, default=ADOPT_QUIET_HOURS)
    a.add_argument("--dry-run", action="store_true")
    iu = sub.add_parser("in-use")
    iu.add_argument("--skip-tree", type=int, metavar="PID")
    iu.add_argument("paths", nargs="+")
    ex = sub.add_parser("exchange")
    ex.add_argument("a")
    ex.add_argument("b")
    args = ap.parse_args(argv)
    if args.stop and not args.check:
        ap.error("--stop is for --check")
    if args.check:
        return self_check(args.stop)
    if not args.cmd:
        ap.print_help()
        return 2
    try:
        if args.cmd == "in-use":
            return cmd_in_use(args.paths, args.skip_tree)
        ctx = make_ctx(args.root, args.repo)
        if args.cmd == "lease":
            if args.lease_cmd == "new":
                rec = new_lease(ctx, args.owner, args.purpose, args.ttl, args.id, args.exist_ok, args.permanent)
            elif args.lease_cmd == "renew":
                rec = renew(ctx, args.ident, args.ttl)
            elif args.lease_cmd == "release":
                rec = release(ctx, args.ident, args.retire_slot)
            elif args.lease_cmd == "mark":
                rec = mark(ctx, args.ident, None if args.fixed else args.broken)
            else:
                rec = find_record(ctx, args.ident)
                if args.field:
                    val = rec.get(args.field)
                    print("" if val is None else val)
                    return 0
            print(rec["path"])
            return 0
        if args.cmd == "with":
            cmd = args.command[1:] if args.command[:1] == ["--"] else args.command
            return cmd_with(ctx, args.owner, args.purpose, args.ttl, args.keep, cmd)
        if args.cmd == "gc":
            return cmd_gc(ctx, args.free_below, args.dry_run, args.max_seconds)
        if args.cmd == "status":
            return cmd_status(ctx, not args.no_size)
        if args.cmd == "exchange":
            return cmd_exchange(ctx, args.a, args.b)
        return cmd_adopt(ctx, args.list, args.discover, args.owner, args.purpose, args.released, args.min_age_hours, args.dry_run)
    except Refused as e:
        print(f"scratch: {e}", file=sys.stderr)
        return 2


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
