"""Self-test of patch_check.py, RV.5's landing check, on patches written here (git's and diff -u's formats)."""

import unittest

import patch_check as pc

TEXT_ONLY = """diff --git a/tools/perception/realgap/x.py b/tools/perception/realgap/x.py
new file mode 100644
index 0000000..1111111
--- /dev/null
+++ b/tools/perception/realgap/x.py
@@ -0,0 +1,3 @@
+print(1)
+--- a/fake.png
++++ b/fake.png
diff --git a/docs/results/a.md b/docs/results/a.md
index 2222222..3333333 100644
--- a/docs/results/a.md
+++ b/docs/results/a.md
@@ -1,2 +1,2 @@
 keep
--- a line starting with two dashes
+++ a line starting with two pluses
"""

BINARY_PNG = """diff --git a/web/public/frame.png b/web/public/frame.png
new file mode 100644
index 0000000..4444444
GIT binary patch
literal 12
TcmeAS@N?(olHy`uVBq!ia0vp^

literal 0
HcmV?d00001

"""

TEXT_NAMED_PNG = """--- /dev/null
+++ b/docs/sheet.png
@@ -0,0 +1 @@
+not really an image
"""

BINARY_DIFFER = """diff --git a/perception/real/x.u8 b/perception/real/x.u8
index 5555555..6666666 100644
Binary files a/perception/real/x.u8 and b/perception/real/x.u8 differ
"""

DELETED_IMAGE = """diff --git a/docs/old.png b/docs/old.png
deleted file mode 100644
index 7777777..0000000
Binary files a/docs/old.png and /dev/null differ
"""


QUOTED_SVG = r'''diff --git "a/docs/caf\303\251.svg" "b/docs/caf\303\251.svg"
index 1111111..2222222 100644
--- "a/docs/caf\303\251.svg"
+++ "b/docs/caf\303\251.svg"
@@ -1 +1 @@
-<svg/>
+<svg></svg>
'''

QUOTED_BINARY = r'''diff --git "a/web/public/\303\251t\303\251.png" "b/web/public/\303\251t\303\251.png"
new file mode 100644
index 0000000..4444444
Binary files /dev/null and "b/web/public/\303\251t\303\251.png" differ
'''

UNREADABLE = """diff --git weird-header
index 0000000..4444444
"""


def new_md(line: str) -> str:
    return f"diff --git a/docs/x.md b/docs/x.md\nnew file mode 100644\nindex 0000000..1111111\n--- /dev/null\n+++ b/docs/x.md\n@@ -0,0 +1,2 @@\n+# A note\n+{line}\n"


class Embedded(unittest.TestCase):
    """An image inside a text file fails: a data URI of an image, or a long base64 run (built here, so this file holds neither)."""

    def test_a_data_uri_image_fails(self):
        (f,) = pc.files(new_md("![x](" + "data:" + "image/png;base64,iVBORw0KGgo=)"))
        self.assertTrue(f["embedded"] and f["fails"])

    def test_a_long_base64_run_fails_and_a_sha256_does_not(self):
        (f,) = pc.files(new_md("blob " + "QUJD" * 70))
        self.assertTrue(f["embedded"] and f["fails"])
        (g,) = pc.files(new_md("sha256 " + "0123456789abcdef" * 4 + " and plain prose, with spaces"))
        self.assertFalse(g["embedded"] or g["fails"])

    def test_a_data_uri_in_any_case_fails(self):
        (f,) = pc.files(new_md("<img src=" + "DATA:" + "Image/png;base64,iVBORw0KGgo=>"))
        self.assertTrue(f["embedded"] and f["fails"])

    def test_line_wrapped_base64_fails_from_four_lines(self):
        wrapped = ("QUJDRA" * 13)[:76]  # a 76-character line of base64, as MIME wraps it

        def md(lines: list[str]) -> str:
            body = "".join(f"+{x}\n" for x in lines)
            return f"diff --git a/docs/x.md b/docs/x.md\nnew file mode 100644\nindex 0000000..1111111\n--- /dev/null\n+++ b/docs/x.md\n@@ -0,0 +1,{len(lines)} @@\n{body}"

        (f,) = pc.files(md(["Some text"] + [wrapped] * 4))
        self.assertTrue(f["embedded"] and f["fails"])
        (g,) = pc.files(md([wrapped] * 3 + ["prose between"] + [wrapped] * 3))
        self.assertFalse(g["embedded"] or g["fails"])
        (h,) = pc.files(md(["0123456789abcdef" * 4] * 6))  # a column of sha256s is not an image
        self.assertFalse(h["embedded"] or h["fails"])

    def test_only_sha1_and_sha256_lines_are_exempt(self):
        def md(lines: list[str]) -> str:
            body = "".join(f"+{x}\n" for x in lines)
            return f"diff --git a/docs/x.md b/docs/x.md\nnew file mode 100644\nindex 0000000..1111111\n--- /dev/null\n+++ b/docs/x.md\n@@ -0,0 +1,{len(lines)} @@\n{body}"

        (f,) = pc.files(md([("0123456789abcdef" * 13)[:200]] * 4))  # 200 hex characters a line: counts
        self.assertTrue(f["embedded"] and f["fails"])
        (g,) = pc.files(md(["0123456789abcdef" * 4] * 4 + ["0123456789" * 4] * 4))  # sha256s, then sha1s
        self.assertFalse(g["embedded"] or g["fails"])
        self.assertIsNotNone(pc.HEX_LINE.fullmatch("a" * 64))
        self.assertIsNone(pc.HEX_LINE.fullmatch("a" * 65))

    def test_a_removed_line_is_not_read(self):
        text = "diff --git a/docs/x.md b/docs/x.md\nindex 1111111..2222222 100644\n--- a/docs/x.md\n+++ b/docs/x.md\n@@ -1 +1 @@\n-" + "QUJD" * 70 + "\n+text\n"
        (f,) = pc.files(text)
        self.assertFalse(f["fails"])


class Quoted(unittest.TestCase):
    def test_a_quoted_non_ascii_name_is_read_and_fails_on_its_suffix(self):
        (f,) = pc.files(QUOTED_SVG)
        self.assertEqual((f["status"], f["path"], f["image"], f["fails"]), ("M", "docs/café.svg", True, True))

    def test_a_quoted_binary_name_is_read(self):
        (f,) = pc.files(QUOTED_BINARY)
        self.assertEqual((f["status"], f["path"], f["binary"], f["fails"]), ("A", "web/public/été.png", True, True))

    def test_an_empty_path_fails(self):
        (f,) = pc.files(UNREADABLE)
        self.assertTrue(f["no_path"] and f["fails"])

    def test_gits_own_quoting(self):
        import os
        import shutil
        import subprocess
        import tempfile
        from pathlib import Path

        work, git = os.environ.get("REALGAP_WORK"), shutil.which("git")
        if not work or not git:
            self.skipTest("REALGAP_WORK not set, or git absent")
        env = {k: v for k, v in os.environ.items() if k not in ("GIT_DIR", "GIT_WORK_TREE", "GIT_INDEX_FILE")}
        with tempfile.TemporaryDirectory(dir=work) as d:
            for side, body in (("old", "<svg/>\n"), ("new", "<svg></svg>\n")):
                (Path(d) / side).mkdir()
                (Path(d) / side / "café.svg").write_text(body)
            r = subprocess.run([git, "-c", "core.quotePath=true", "diff", "--no-index", "--binary", "old", "new"], cwd=d, env=env, capture_output=True, text=True)
            self.assertEqual(r.returncode, 1, r.stderr)  # 1: the trees differ
            self.assertIn('"a/old/caf\\303\\251.svg"', r.stdout)
            (f,) = pc.files(r.stdout)
            self.assertEqual((f["path"], f["fails"]), ("new/café.svg", True))


class PatchCheck(unittest.TestCase):
    def test_text_only_passes_and_hunk_lines_are_not_headers(self):
        fs = pc.files(TEXT_ONLY)
        self.assertEqual([(f["status"], f["path"]) for f in fs], [("A", "tools/perception/realgap/x.py"), ("M", "docs/results/a.md")])
        self.assertFalse(any(f["fails"] for f in fs))

    def test_a_binary_image_fails(self):
        (f,) = pc.files(BINARY_PNG)
        self.assertEqual((f["status"], f["path"], f["binary"], f["image"], f["fails"]), ("A", "web/public/frame.png", True, True, True))

    def test_an_image_suffix_fails_whatever_the_content(self):
        (f,) = pc.files(TEXT_NAMED_PNG)
        self.assertEqual((f["status"], f["path"], f["binary"], f["fails"]), ("A", "docs/sheet.png", False, True))

    def test_binary_files_differ_fails(self):
        (f,) = pc.files(BINARY_DIFFER)
        self.assertTrue(f["binary"] and f["image"] and f["fails"])

    def test_a_deleted_image_is_listed_not_failed(self):
        (f,) = pc.files(DELETED_IMAGE)
        self.assertEqual((f["status"], f["path"], f["fails"]), ("D", "docs/old.png", False))

    def test_several_sections(self):
        fs = pc.files(TEXT_ONLY + BINARY_PNG + DELETED_IMAGE)
        self.assertEqual([f["fails"] for f in fs], [False, False, True, False])


if __name__ == "__main__":
    unittest.main()
