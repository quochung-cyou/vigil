"""RV.5's landing check: a row's patch adds or changes no image, video, frame or array file.

Reads a patch (`git diff --binary` output, or a plain unified diff) and lists
every file it touches: added (A), modified (M), deleted (D) or renamed (R). It
fails (exit 1) when an added, modified or renamed file
- is binary in the patch (a "GIT binary patch" section, or "Binary files ...
  differ"), or
- has an image, video or frame-array suffix (IMAGE_SUFFIXES), whatever its
  content, or
- adds an image inside text: a data URI of an image ("data:" then "image/...",
  in any case), a base64 run of at least 256 characters on one line, or base64
  wrapped into 4 or more consecutive added lines of at least 60 characters each
  (EMBEDDED, WRAPPED_LINE, WRAPPED_RUN), or
- has no path it can read (an empty path fails, whatever caused it).
RV's rows carry code, text and pins only, so neither may appear. A deleted
file is listed and not failed. The path comes from the section's ---/+++ lines
when it has them, else from its "Binary files" line, else from its
`diff --git` line; names git quotes (C-style, e.g. non-ASCII as octal
escapes) are unquoted. Hunk bodies are skipped by their line counts, so a
content line that looks like a header is never read as one.

    python -I patch_check.py PATCH
"""

import re
import sys
from pathlib import Path, PurePosixPath

IMAGE_SUFFIXES = {
    ".png", ".jpg", ".jpeg", ".gif", ".bmp", ".tif", ".tiff", ".webp", ".ppm", ".pgm", ".pnm", ".exr", ".heic", ".svg", ".ico",
    ".mp4", ".avi", ".mov", ".mkv", ".webm", ".m4v",
    ".npz", ".npy", ".u8", ".u16", ".f32",
}
HUNK = re.compile(r"@@ -\d+(?:,(\d+))? \+\d+(?:,(\d+))? @@")
# An image inside text: a data URI, or a base64 run of at least 256 characters [D: far past a sha256 (64 hex)].
EMBEDDED = re.compile(r"(?i:data:image[/])|[A-Za-z0-9+/]{256,}={0,2}")
# Base64 wrapped into lines (MIME and PEM wrap at 64-76): WRAPPED_RUN consecutive added lines, each nothing but
# base64 of at least 60 characters [D: below the 64-76 of a wrapped line]. A line of exactly 40 or 64 hex digits
# (a sha1 or a sha256) is a column of hashes, not an image, and does not count [D]; longer hex-only lines count.
WRAPPED_LINE = re.compile(r"[A-Za-z0-9+/]{60,}={0,2}")
HEX_LINE = re.compile(r"[0-9a-f]{40}|[0-9a-f]{64}")  # used with fullmatch: the whole line
WRAPPED_RUN = 4
ESCAPES = {"a": 7, "b": 8, "t": 9, "n": 10, "v": 11, "f": 12, "r": 13, '"': 34, "\\": 92}


def unquote(s: str) -> str:
    """git's quoting of a path ("..." with C escapes, bytes as octal, UTF-8) undone; unquoted text kept."""
    if not (len(s) >= 2 and s[0] == s[-1] == '"'):
        return s
    out, i, body = bytearray(), 0, s[1:-1]
    while i < len(body):
        c = body[i]
        if c == "\\" and i + 1 < len(body):
            n, oct3 = body[i + 1], body[i + 1 : i + 4]
            if len(oct3) == 3 and all(ch in "01234567" for ch in oct3):
                out.append(int(oct3, 8))
                i += 4
                continue
            out.append(ESCAPES.get(n, ord(n)))
            i += 2
            continue
        out.extend(c.encode("utf-8"))
        i += 1
    return out.decode("utf-8", errors="replace")


def tokens(s: str) -> list[str]:
    """Split a header's rest into its path tokens: quoted names whole, else by spaces."""
    out, i = [], 0
    while i < len(s):
        if s[i] == " ":
            i += 1
            continue
        if s[i] == '"':
            j = i + 1
            while j < len(s) and not (s[j] == '"' and s[j - 1] != "\\"):
                j += 1
            out.append(s[i : j + 1])
            i = j + 1
        else:
            j = s.find(" ", i)
            j = len(s) if j < 0 else j
            out.append(s[i:j])
            i = j
    return out


def _path(p: str) -> str | None:
    p = unquote(p.split("\t")[0].strip())
    if p == "/dev/null":
        return None
    return p[2:] if p[:2] in ("a/", "b/") else p


def _git_paths(rest: str) -> tuple[str | None, str | None]:
    """The two paths of a `diff --git a/X b/Y` line (X == Y unless renamed); '' where unreadable."""
    if '"' in rest:
        t = tokens(rest)
        return (_path(t[0]) or "", _path(t[1]) or "") if len(t) == 2 else ("", "")
    n = (len(rest) - 5) // 2
    if rest.startswith("a/") and rest[2 + n :] == " b/" + rest[2 : 2 + n]:
        return rest[2 : 2 + n], rest[2 : 2 + n]
    a, _, b = rest.partition(" b/")
    return _path(a) or "", b


def _binary_paths(line: str) -> tuple[str | None, str | None] | None:
    """The paths of a `Binary files A and B differ` line."""
    m = re.fullmatch(r'Binary files (".*?(?<!\\)"|\S+) and (".*?(?<!\\)"|\S+) differ', line)
    return (_path(m.group(1)), _path(m.group(2))) if m else None


def files(text: str) -> list[dict]:
    """One entry per file section: its path, status (A, M, D, R) and whether the patch holds it as binary."""
    out: list[dict] = []
    cur: dict | None = None
    lines = text.splitlines()
    i = 0
    while i < len(lines):
        line = lines[i]
        m = HUNK.match(line)
        if m and cur is not None:
            old, new = int(m.group(1) or 1), int(m.group(2) or 1)
            i += 1
            run = 0  # consecutive added lines of wrapped base64
            while i < len(lines) and (old > 0 or new > 0):
                c = lines[i][:1]
                if c == "+":
                    body = lines[i][1:].strip()
                    run = run + 1 if WRAPPED_LINE.fullmatch(body) and not HEX_LINE.fullmatch(body) else 0
                    if EMBEDDED.search(lines[i]) or run >= WRAPPED_RUN:
                        cur["embedded"] = True
                    new -= 1
                else:
                    run = 0
                    if c == " " or lines[i] == "":
                        old, new = old - 1, new - 1
                    elif c == "-":
                        old -= 1
                i += 1
            continue
        if line.startswith("diff --git "):
            a, b = _git_paths(line[len("diff --git ") :])
            cur = {"a": a, "b": b, "status": "M", "binary": False, "git": True, "headers": False}
            out.append(cur)
        elif line.startswith("--- ") and i + 1 < len(lines) and lines[i + 1].startswith("+++ "):
            a, b = _path(line[4:]), _path(lines[i + 1][4:])
            if cur is None or not cur["git"] or cur["headers"]:
                cur = {"a": a, "b": b, "status": "M", "binary": False, "git": False, "headers": True}
                out.append(cur)
            cur["headers"] = True
            cur["a"], cur["b"] = a, b  # the ---/+++ names are the path, over the diff --git line's
            if a is None:
                cur["status"] = "A"
            elif b is None:
                cur["status"] = "D"
            i += 2
            continue
        elif cur is not None and line.startswith("new file mode"):
            cur["status"] = "A"
        elif cur is not None and line.startswith("deleted file mode"):
            cur["status"] = "D"
        elif cur is not None and line.startswith("rename to "):
            cur["status"], cur["b"] = "R", unquote(line[len("rename to ") :])
        elif cur is not None and line == "GIT binary patch":
            cur["binary"] = True
        elif cur is not None and line.startswith("Binary files ") and line.endswith(" differ"):
            cur["binary"] = True
            bp = _binary_paths(line)
            if bp is None:
                cur["a"] = cur["b"] = ""
            elif not cur["headers"]:
                cur["a"], cur["b"] = bp
        i += 1
    for f in out:
        f["path"] = f["a"] if f["status"] == "D" else f["b"]
        f["image"] = PurePosixPath(f["path"] or "").suffix.lower() in IMAGE_SUFFIXES
        f["no_path"] = not f["path"]
        f["embedded"] = f.get("embedded", False)
        f["fails"] = f["no_path"] or (f["status"] != "D" and (f["binary"] or f["image"] or f["embedded"]))
    return out


def main(argv: list[str]) -> int:
    if len(argv) != 1:
        print(__doc__)
        return 2
    fs = files(Path(argv[0]).read_text(errors="replace"))
    for f in fs:
        tags = ", ".join(t for t, on in (("binary", f["binary"]), ("image suffix", f["image"]), ("no path", f["no_path"]), ("embedded image", f["embedded"])) if on)
        print(f"{f['status']} {f['path']}" + (f"  [{tags}]" if tags else ""))
    bad = [f for f in fs if f["fails"]]
    if bad or not fs:
        why = "no file section found" if not fs else f"{len(bad)} of {len(fs)} files are binary, have an image, video or frame suffix, add an image inside text, or have no path"
        print(f"patch_check: FAIL, {why}")
        return 1
    print(f"patch_check: pass, {len(fs)} files, no image, video, frame or binary file added or changed")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
