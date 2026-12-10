"""Self-tests of the trace check (LEAK-01, run by `check.py --check`). They use words of their own:
the real list is hashed, and these files must pass the real check too."""
from __future__ import annotations

import gzip
import hashlib
import json
import os
import re
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

import git_env
import trace_checks as t
from findings import sha256_content

HERE = Path(__file__).resolve().parent
RULES = t.Rules(words=frozenset({t.word_hash("glorp"), t.word_hash("quuxbar")}),
                worker=t.word_hash("wrkr"), session=t.word_hash("rgg"))
HOME, USERS = "/" + "home", "/" + "Users"
"""Machine paths are made from these, so this file names none itself."""


def rules_of(text: str, worker_ok: bool = False) -> dict[str, list[int]]:
    return t.text_rules(text, RULES, worker_ok)


def write(root: Path, rel: str, data: str | bytes) -> Path:
    p = root / rel
    p.parent.mkdir(parents=True, exist_ok=True)
    p.write_bytes(data if isinstance(data, bytes) else data.encode())
    return p


class Words(unittest.TestCase):
    def test_every_form_of_a_hashed_word_is_found_and_no_other_word(self):
        for text in ["Glorp", "glorps", "a GlorpTool here", "GLORP_M = 3", "glo-rp", "x_glorp_y", "the glorp's tree",
                     "path/.glorp/x", "quux-bar", "QuuxBar", "two\nlines glorp"]:
            self.assertEqual(set(rules_of(text)), {"word"}, text)
        self.assertEqual(rules_of("one\nglorp\nthree glorp"), {"word": [2, 3]})
        for text in ["glorpy", "glo rp", "aglorp", "Glorpy", "quux bar", ""]:
            self.assertEqual(rules_of(text), {}, text)

    def test_a_machine_path_is_one_into_a_home_folder(self):
        for text in [f"{HOME}/someone/x", f"see {USERS}/a.b/c", f"({HOME}/x-y/z)"]:
            self.assertEqual(rules_of(text), {"path": [1]}, text)
        for text in ["https://h.org/home/x/", "/home/<user>/", "~/home/x/", "/home", "/homes/a/b"]:
            self.assertEqual(rules_of(text), {}, text)

    def test_the_worker_word_only_in_the_sense_of_an_automated_worker(self):
        for text in ["the wrkr builds it", "per-wrkr folders", "wrkrs keep their trees", "an wrkr's tree",
                     "--owner wrkr", "x\nWrkr"]:
            self.assertIn("worker", rules_of(text), text)
        for text in ["user-wrkr", "USER_WRKR = 1", "an AI wrkr", "the LLM wrkr", "Fleet wrkr", "staff wrkrs",
                     "/blog/wrkr-smith", "ureq::WrkrBuilder::new()", "ssh-wrkr"]:
            self.assertEqual(rules_of(text), {}, text)
        self.assertEqual(rules_of("the wrkr builds it", worker_ok=True), {}, "a file where it is a library's type")

    def test_the_session_word_only_on_a_line_of_a_tool_s_session(self):
        for text in ["nor the rgg reaps it", "the rgg's background task", "SIGSTOP and the rgg"]:
            self.assertEqual(rules_of(text), {"session": [1]}, text)
        for text in ["the rgg router", "the test rgg's verdict, the radar session", "the rgg drawing",
                     "the rgg\nreaps nothing on its own line"]:
            self.assertEqual(rules_of(text), {}, text)


class Files(unittest.TestCase):
    def setUp(self):
        git_env.own_repo(self)
        self.d = Path(tempfile.mkdtemp(prefix="trace-test."))

    def test_binary_gzip_and_symlink_files(self):
        bin_path = write(self.d, "a.bin", b"\0\1glorp " + HOME.encode() + b"/someone/x/")
        self.assertEqual(t.file_rules(bin_path, "a.bin", RULES), {"path": [0]}, "a binary file: its bytes, the path only")
        self.assertEqual(t.file_rules(write(self.d, "b.bin", b"\0glorp"), "b.bin", RULES), {})
        gz = write(self.d, "c.json.gz", gzip.compress(b'{"a": 1,\n"b": "glorp"}', mtime=0))
        self.assertEqual(t.file_rules(gz, "c.json.gz", RULES), {"word": [2]}, "a gzip file by its content")
        os.symlink(f"{HOME}/someone/x", self.d / "link")
        self.assertEqual(t.file_rules(self.d / "link", "link", RULES), {"path": [1]}, "a symlink by the path it names")
        self.assertEqual(t.file_rules(write(self.d, "client.rs", "the wrkr\n"), "code/crates/vigil-uplink/src/client.rs", RULES), {},
                         "WORKER_FILES")

    def test_a_checkout_s_tracked_and_untracked_files_not_its_ignored_ones(self):
        write(self.d, ".gitignore", "*.log\ncode/target-*/\n")
        write(self.d, "a.txt", "glorp\n")
        write(self.d, "dir/b.md", f"x\n{HOME}/someone/y\n")
        subprocess.run(["git", "-C", str(self.d), "init", "-q"], check=True)
        subprocess.run(["git", "-C", str(self.d), "add", "-A"], check=True)
        write(self.d, "new.txt", "an wrkr's notes\n")  # untracked, not ignored: a patch's new file
        write(self.d, "c.log", "glorp\n")
        write(self.d, "code/target-x/d.txt", "glorp\n")
        self.assertEqual(t.tree_files(self.d), [".gitignore", "a.txt", "dir/b.md", "new.txt"])
        found = t.check_trace(self.d, RULES)
        self.assertEqual([(f.id, f.check, f.key) for f in found],
                         [("LEAK-01", "trace", "a.txt:word"), ("LEAK-01", "trace", "dir/b.md:path"),
                          ("LEAK-01", "trace", "new.txt:worker")])
        self.assertEqual(found[1].message, "an absolute path into a home folder, line 2")
        self.assertFalse(any("glorp" in f.key + f.message or "wrkr" in f.key + f.message for f in found),
                         "a finding never names the word")

    def test_without_git_the_build_and_local_only_folders_are_not_read(self):
        for rel in ("code/target-x/a.txt", "code/target/b.txt", "web/node_modules/c.txt", "x/__pycache__/d.txt",
                    "perception/data/e.txt", ".git/f.txt"):
            write(self.d, rel, "glorp\n")
        write(self.d, "docs/g.md", "glorp\n")
        write(self.d, "code/targets.md", "glorp\n")
        self.assertEqual(t.tree_files(self.d), ["code/targets.md", "docs/g.md"])

    def frozen_file(self, text: str) -> Path:
        """docs/a.md with `text`, pinned in FROZEN as it is now."""
        a = write(self.d, "docs/a.md", text)
        write(self.d, t.FROZEN, json.dumps({"files": {"docs/a.md": {"sha256": sha256_content(a), "record": "x"}}}))
        return a

    def found(self) -> list[tuple[str, str]]:
        return [(f.key, f.message) for f in t.check_trace(self.d, RULES)]

    def assert_prefix_changed(self, word_lines: str):
        (key, message), word = self.found()
        self.assertEqual(key, "docs/a.md:frozen")
        self.assertTrue(message.startswith("frozen prefix changed: "), message)
        self.assertEqual(word, ("docs/a.md:word", f"a word of the hashed list, {word_lines}"), "the whole file is read")

    def test_an_unchanged_frozen_record_is_not_read(self):
        self.frozen_file("one glorp\ntwo\n")
        self.assertEqual(self.found(), [])

    def test_clean_text_appended_to_a_frozen_record_passes_and_is_read(self):
        a = self.frozen_file("one glorp\ntwo\n")
        a.write_bytes(b"one glorp\ntwo\nthree, a dated amendment\n")
        self.assertEqual(self.found(), [])
        data = a.read_bytes()
        self.assertEqual(t.frozen_end(data, t.frozen(self.d)["docs/a.md"]), len(b"one glorp\ntwo\n"), "read from the first appended byte")

    def test_a_word_appended_to_a_frozen_record_blocks_at_its_line_in_the_whole_file(self):
        a = self.frozen_file("one glorp\ntwo\n")
        a.write_bytes(b"one glorp\ntwo\nthree\nfour glorp\n")
        self.assertEqual(self.found(), [("docs/a.md:word", "a word of the hashed list, line 4")])

    def test_a_changed_frozen_byte_is_a_changed_prefix_and_the_whole_file_is_read(self):
        a = self.frozen_file("one glorp\ntwo\n")
        a.write_bytes(b"one glorp\ntwO\nthree\n")
        self.assert_prefix_changed("line 1")

    def test_a_frozen_record_shorter_than_its_pin_is_a_changed_prefix(self):
        a = self.frozen_file("one glorp\ntwo\n")
        a.write_bytes(b"one glorp\n")
        self.assert_prefix_changed("line 1")

    def test_text_joined_to_a_last_frozen_line_without_a_newline_is_a_changed_prefix(self):
        a = self.frozen_file("one glorp\ntwo")
        self.assertEqual(self.found(), [], "the end of the file is a line boundary")
        a.write_bytes(b"one glorp\ntwo, joined\n")
        self.assert_prefix_changed("line 1")

    def test_the_real_video_plan_with_amendment_c1_appended_passes(self):
        """The real case: the plan as frozen in this tree, with Amendment C1's 62 lines as its
        commit appends them (testdata/realvideo_plan_c1_lines.txt: the patch's added lines, the
        same bytes as its blob 8f5eb34d after the plan's line 1398), under the real rules."""
        plan = "docs/results/perception_realvideo_preregistration.md"
        repo = HERE.parents[1]
        pin = t.frozen(repo)[plan]
        real = (repo / plan).read_bytes()
        end = t.frozen_end(real, pin)
        self.assertIsNotNone(end, "the plan's frozen prefix holds in this tree")
        kept, amendment = real[:end], (HERE / "testdata" / "realvideo_plan_c1_lines.txt").read_bytes()
        self.assertEqual(len(amendment.splitlines()), 62)
        self.assertNotEqual(t.content_rules(kept, plan), {}, "the frozen text alone has findings: the pin is what passes it")
        write(self.d, t.FROZEN, json.dumps({"files": {plan: {"sha256": pin, "record": "pre-registration"}}}))
        write(self.d, plan, kept + amendment)
        self.assertEqual(t.frozen_end(kept + amendment, pin), len(kept))
        self.assertEqual(t.check_trace(self.d), [])

    def test_lines_are_shown_up_to_a_limit(self):
        self.assertEqual(t.shown([3]), "line 3")
        self.assertEqual(t.shown(list(range(1, 11))), "lines 1, 2, 3, 4, 5, 6, 7, 8 and 2 more")
        self.assertEqual(t.shown([0]), "in its bytes")


class KeptLines(unittest.TestCase):
    """KEPT_LINES, with a table of the test's own: its pin is computed here from the test's text."""
    LINE = "the glorp line"
    KEY = "docs/k.md"

    def setUp(self):
        git_env.own_repo(self)
        self.d = Path(tempfile.mkdtemp(prefix="trace-kept."))

    def found(self, files: dict[str, str], line: str = LINE) -> list[tuple[str, str]]:
        """check_trace on a tree of `files`, with `line` kept in docs/k.md."""
        for rel, text in files.items():
            write(self.d, rel, text)
        kept = {self.KEY: {t.line_hash(line): "a test's kept line"}}
        return [(f.key, f.message) for f in t.check_trace(self.d, RULES, kept)]

    def test_the_pin_is_the_sha256_of_the_line_s_utf8_text_without_its_ending(self):
        self.assertEqual(t.line_hash(self.LINE), hashlib.sha256(self.LINE.encode("utf-8")).hexdigest())
        self.assertEqual(t.line_hash("the glorp caf\u00e9"), hashlib.sha256(b"the glorp caf\xc3\xa9").hexdigest())
        self.assertEqual(rules_of(self.LINE), {"word": [1]}, "without the table the line is a finding")

    def test_a_kept_line_has_no_word_finding(self):
        for text in ["one\nthe glorp line\nthree\n", "one\r\nthe glorp line\r\nthree\r\n", "one\nthe glorp line"]:
            self.assertEqual(self.found({self.KEY: text}), [], repr(text))
        self.assertEqual(t.text_rules("one\r\nthe glorp line\r\n", RULES, kept={t.line_hash(self.LINE)}), {},
                         "a \\r before the \\n is the line's ending, not its text")

    def test_one_byte_changed_is_a_finding(self):
        for line in ["the glorp linE", "the glorp line.", "the glorp lin", "the Glorp line", " the glorp line"]:
            self.assertEqual(self.found({self.KEY: f"one\n{line}\n"}),
                             [(f"{self.KEY}:word", "a word of the hashed list, line 2")], line)

    def test_the_word_on_another_line_of_the_file_is_a_finding(self):
        self.assertEqual(self.found({self.KEY: "the glorp line\ntwo\na glorp again\n"}),
                         [(f"{self.KEY}:word", "a word of the hashed list, line 3")])
        self.assertEqual(self.found({self.KEY: "the glorp line\ntwo\nthe glorp line\n"}),
                         [(f"{self.KEY}:word", "a word of the hashed list, line 3")], "a copy of the kept line")

    def test_the_kept_line_in_another_file_is_a_finding(self):
        self.assertEqual(self.found({self.KEY: "the glorp line\n", "docs/other.md": "the glorp line\n",
                                     "docs/sub/k.md": "the glorp line\n"}),
                         [("docs/other.md:word", "a word of the hashed list, line 1"),
                          ("docs/sub/k.md:word", "a word of the hashed list, line 1")])

    def test_on_a_kept_line_the_path_worker_and_session_rules_still_apply(self):
        for line, rule in [(f"the glorp line at {HOME}/someone/x", "path"), ("the glorp line the wrkr builds", "worker"),
                           ("the glorp line the rgg reaps", "session")]:
            self.assertEqual(self.found({self.KEY: f"one\n{line}\n"}, line),
                             [(f"{self.KEY}:{rule}", f"{t.WHAT[rule]}, line 2")], rule)


class Messages(unittest.TestCase):
    def test_each_line_a_rule_finds(self):
        msg = f"Title\n\nBody glorp\nfrom {HOME}/someone/tree\nper-wrkr build\n"
        self.assertEqual(t.message_problems(msg, RULES), ["line 4: an absolute path into a home folder",
                                                          "line 3: a word of the hashed list",
                                                          "line 5: the hashed word for a worker, in that sense"])
        self.assertEqual(t.message_problems("Title\n\nA user-wrkr string and a wiring rgg\n", RULES), [])

    def test_the_command_line_reads_a_file_or_stdin_and_fails_on_a_finding(self):
        run = lambda text, *a: subprocess.run([sys.executable, "-I", str(HERE / "trace_checks.py"), "--message", *a],
                                              input=text, capture_output=True, text=True)
        self.assertEqual(run("A clean title\n\nIts body.\n", "-").returncode, 0)
        r = run(f"Title\n\nmade in {HOME}/someone/tree\n", "-")
        self.assertEqual(r.returncode, 1)
        self.assertIn("commit message line 3: an absolute path into a home folder", r.stderr)
        f = Path(tempfile.mkdtemp(prefix="trace-msg.")) / "m.txt"
        f.write_text(f"Title\n\n{USERS}/x/y\n")
        self.assertEqual(run("", str(f)).returncode, 1)


class RealLists(unittest.TestCase):
    def test_the_lists_are_salted_sha256_only(self):
        hexes = list(t.WORDS) + [t.WORKER, t.SESSION]
        self.assertEqual(len(t.WORDS), 6)
        self.assertTrue(all(re.fullmatch(r"[0-9a-f]{64}", h) for h in hexes), hexes)
        self.assertEqual(len(set(hexes)), 8)

    def test_the_kept_lines_are_sha256_pins_with_a_plain_why(self):
        self.assertEqual({k: len(v) for k, v in t.KEPT_LINES.items()}, {"docs/PLAN.md": 1})
        for path, lines in t.KEPT_LINES.items():
            for h, why in lines.items():
                self.assertRegex(h, r"^[0-9a-f]{64}$", path)
                self.assertTrue(why, path)
                self.assertEqual(t.text_rules(why), {}, f"{path}: the why names no word")

    def test_the_plan_s_kept_line_is_the_one_line_the_word_rule_finds_in_it(self):
        """The real entry against the tree's docs/PLAN.md, under the real rules: its pin is the text
        of exactly one line (line 723 when pinned: a supplier's product by the supplier's own name),
        and that line is the one line the word rule finds in the plan without the table."""
        plan = "docs/PLAN.md"
        (pin,) = t.KEPT_LINES[plan]
        data = (HERE.parents[1] / plan).read_bytes()
        lines = data.decode("utf-8", errors="replace").splitlines()
        at = [n for n, line in enumerate(lines, 1) if t.line_hash(line) == pin]
        self.assertEqual(len(at), 1, "the pin is the text of exactly one line of the plan")
        self.assertEqual(t.content_rules(data, plan, kept={}).get("word"), at,
                         "without the table, the word rule finds that line and no other")
        self.assertNotIn("word", t.content_rules(data, plan), "with it, the plan has no word finding")

    def test_the_check_s_own_files_pass_it(self):
        for name in ("trace_checks.py", "test_trace_checks.py"):
            self.assertEqual(t.text_rules((HERE / name).read_text()), {}, name)

    def test_the_frozen_records_file_parses(self):
        p = HERE.parents[1] / t.FROZEN
        if not p.is_file():
            self.skipTest("no frozen records file in this tree")
        files = json.loads(p.read_text())["files"]
        self.assertTrue(files)
        for path, e in files.items():
            self.assertRegex(e["sha256"], r"^[0-9a-f]{64}$", path)
            self.assertTrue(e["record"], path)
        self.assertEqual(t.text_rules(p.read_text()), {}, "it names no word itself")


if __name__ == "__main__":
    unittest.main()
