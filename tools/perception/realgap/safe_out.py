"""Where frames, and images made from them, may be written (RV.5): checked before a tool writes.

Real frames (CAUCAFall, UR Fall) and everything made from them (prepared sets,
subsets, change masks, network outputs, probes, contact sheets) are written in
two places only, both ignored by git:
- perception/real/   the prepared real sets (.gitignore line "perception/real/");
- code/target-*/     the work folders (.gitignore line "code/target-*/"),
                     REALVIDEO's being code/target-realvideo/.
The CAUCAFall download sits outside the repository and is only read.

`check(path)` returns the path resolved, or stops the tool (SystemExit, before
anything is written) when the path
- is not inside a git repository (no `.git` in it or above it);
- is not below that repository's perception/real/ or code/target-*/ (a file or
  folder inside one, not the folder itself);
- is not ignored by that repository's own .gitignore. git decides: `git -C
  <repository root> -c core.excludesFile=/dev/null check-ignore -v -- <path>`,
  run as a plain subprocess with every GIT_* variable removed from its
  environment, so a later "!" line or a tracked file counts. The pattern git
  reports must come from the root .gitignore: a match only in
  .git/info/exclude, a global excludes file or a nested .gitignore refuses.
  Only when git is absent does the text rule stand in: the repository's
  .gitignore must hold the place's line. A git error, or git answering for
  another repository than the one found (a broken .git), refuses;
- lies inside the tool's own tree but not below the tree's perception/real/ or
  code/target-*/ with the tree's .gitignore holding the line. An export tree
  under code/target-*/ is ignored as a whole by the repository around it, but
  its docs/ and web/ are what a patch from it carries.
Symlinks in the part of the path that exists are followed first.

Every tool here that writes frames or images (sheet.py, probes.py, fg.py,
infer.py, battery.py, `split.py subset`, caucafall_files.py's test rows) calls
it on its output first.
"""

import fnmatch
import os
import shutil
import subprocess
from pathlib import Path

TREE = Path(__file__).resolve().parents[3]
# (path prefix, the .gitignore line that ignores it)
RULES = ((("perception", "real"), "perception/real/"), (("code", "target-*"), "code/target-*/"))
WHERE = "frames and images made from them are written only below perception/real/ or code/target-*/ (RV.5)"
GIT = shutil.which("git")
GIT_ENV_DROP = ("GIT_DIR", "GIT_WORK_TREE", "GIT_INDEX_FILE")  # among every GIT_* variable, all dropped


def repo_of(p: Path) -> Path | None:
    """The nearest directory at or above p holding a .git entry (a folder, or a worktree's file)."""
    for q in (p, *p.parents):
        if (q / ".git").exists():
            return q
    return None


def ignore_lines(root: Path) -> set[str]:
    f = root / ".gitignore"
    if not f.is_file():
        return set()
    return {s.strip() for s in f.read_text().splitlines() if s.strip() and not s.lstrip().startswith("#")}


def place(rel: tuple[str, ...]) -> str | None:
    """The .gitignore line of the named place `rel` lies below, or None if it lies in neither."""
    for prefix, line in RULES:
        if len(rel) > len(prefix) and all(fnmatch.fnmatchcase(r, p) for r, p in zip(rel, prefix)):
            return line
    return None


def verdict(rel: tuple[str, ...] | None, ignored: set[str]) -> str | None:
    """The text rule: None if a path at `rel` (parts below its repository; None: no repository) may hold frames, else why not."""
    if rel is None:
        return "not inside a git repository"
    line = place(rel)
    if line is None:
        return "not below perception/real/ or code/target-*/"
    return None if line in ignored else f".gitignore has no line {line!r}"


def git_env() -> dict:
    """The environment without any GIT_* variable (GIT_DIR, GIT_CONFIG_PARAMETERS, GIT_CEILING_DIRECTORIES, ...)."""
    return {k: v for k, v in os.environ.items() if not k.startswith("GIT_")}


def git_ignored(root: Path, rel: str) -> bool:
    """git's answer for `rel` below `root`; SystemExit on a git error, or if git's repository there is not `root`
    (a broken .git makes git answer for a repository further up)."""
    top = subprocess.run([GIT, "-C", str(root), "rev-parse", "--show-toplevel"], env=git_env(), stdin=subprocess.DEVNULL, capture_output=True, text=True)
    if top.returncode != 0 or Path(top.stdout.strip()).resolve() != root.resolve():
        raise SystemExit(f"refused: git check-ignore failed in {root} (git's repository there is {top.stdout.strip() or top.stderr.strip()!r}); {WHERE}")
    r = subprocess.run([GIT, "-C", str(root), "-c", "core.excludesFile=/dev/null", "check-ignore", "-v", "--", rel], env=git_env(), stdin=subprocess.DEVNULL, capture_output=True, text=True)
    if r.returncode == 1:
        return False
    if r.returncode != 0:
        raise SystemExit(f"refused: git check-ignore failed in {root} ({r.returncode}: {r.stderr.strip()}); {WHERE}")
    source, _, rest = r.stdout.strip().partition(":")
    pattern = rest.partition(":")[2].partition("\t")[0]
    return source == ".gitignore" and not pattern.startswith("!")


def check(path, tree: Path = TREE) -> Path:
    p = Path(path).resolve()
    root = repo_of(p)
    rel = p.relative_to(root).parts if root else None
    why = verdict(rel, ignore_lines(root) if root else set())
    if root is not None and place(rel) is not None and GIT is not None:
        why = None if git_ignored(root, "/".join(rel)) else "not ignored by the root .gitignore (git check-ignore -v)"
    tree = tree.resolve()
    if why is None and (p == tree or tree in p.parents):
        inner = verdict(p.relative_to(tree).parts, ignore_lines(tree))
        why = None if inner is None else f"inside the tool's own tree {tree}: {inner}"
    if why is not None:
        raise SystemExit(f"refused: {path}: {why}; {WHERE}")
    return p
