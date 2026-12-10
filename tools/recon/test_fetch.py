"""Self-tests of fetch.py (run: python -I -m unittest discover -s tools/recon -p 'test_*.py')."""

from __future__ import annotations

import hashlib
import io
import json
import tarfile
import tempfile
import unittest
import zipfile
from pathlib import Path

import fetch


class Response(io.BytesIO):
    """A urlopen answer: body, status, headers; honours a Range request if asked to."""

    def __init__(self, body: bytes, status: int = 200, ctype: str = "application/octet-stream"):
        super().__init__(body)
        self.status = status
        self.headers = {"Content-Length": str(len(body)), "Content-Type": ctype}

    def __enter__(self):
        return self

    def __exit__(self, *a):
        self.close()


def server(body: bytes, ranges: bool = True, ctype: str = "application/octet-stream", calls: list | None = None):
    def opener(req, timeout=None):
        rng = req.get_header("Range")
        if calls is not None:
            calls.append(rng)
        if rng and ranges:
            first, _, last = rng.split("=")[1].partition("-")
            start, end = int(first), (int(last) + 1 if last else len(body))
            r = Response(body[start:end], 206, ctype)
            r.headers["Content-Range"] = f"bytes {start}-{min(end, len(body)) - 1}/{len(body)}"
            return r
        return Response(body, 200, ctype)

    return opener


def dataset(files, multipart=()):
    return fetch.Dataset("t", "test", "page", "licence", tuple(files), tuple(multipart))


def tar_bytes(members: dict[str, bytes], extra=None) -> bytes:
    buf = io.BytesIO()
    with tarfile.open(fileobj=buf, mode="w:gz") as t:
        for name, data in members.items():
            info = tarfile.TarInfo(name)
            info.size = len(data)
            t.addfile(info, io.BytesIO(data))
        if extra:
            extra(t)
    return buf.getvalue()


class Download(unittest.TestCase):
    def test_records_size_and_sha256_and_skips_when_complete(self):
        body = b"x" * 3_000_001
        with tempfile.TemporaryDirectory() as tmp:
            data = Path(tmp)
            ds = dataset([fetch.File("http://h/a.bin", "a.bin", len(body))])
            calls: list = []
            fetch.download(data, ds, server(body, calls=calls))
            rec = json.loads((data / "t" / "FETCH.json").read_text())
            self.assertEqual(rec["files"]["a.bin"]["bytes"], len(body))
            self.assertEqual(rec["files"]["a.bin"]["sha256"], hashlib.sha256(body).hexdigest())
            self.assertEqual(rec["licence"], "licence")
            fetch.download(data, ds, server(body, calls=calls))
            self.assertEqual(len(calls), 1, "a complete file is not fetched again")
            self.assertEqual(fetch.verify(data, ds), [])
            self.assertNotIn("note", rec)

    def test_a_datasets_note_goes_into_its_record(self):
        with tempfile.TemporaryDirectory() as tmp:
            data = Path(tmp)
            ds = fetch.Dataset("t", "test", "page", "licence", (fetch.File("http://h/a.bin", "a.bin"),), note="HTTP only, no published checksum")
            fetch.download(data, ds, server(b"abc"))
            self.assertEqual(json.loads((data / "t" / "FETCH.json").read_text())["note"], "HTTP only, no published checksum")

    def test_resumes_a_partial_file_with_range(self):
        body = bytes(range(256)) * 1000
        with tempfile.TemporaryDirectory() as tmp:
            data = Path(tmp)
            d = data / "t"
            d.mkdir()
            (d / "FETCH.json").write_text(json.dumps({"files": {}}))
            (d / "a.bin.part").write_bytes(body[:1000])
            calls: list = []
            fetch.download(data, dataset([fetch.File("http://h/a.bin", "a.bin")]), server(body, calls=calls))
            self.assertEqual(calls, ["bytes=1000-"])
            self.assertEqual((d / "a.bin").read_bytes(), body)

    def test_restarts_when_the_server_ignores_range(self):
        body = b"abcdef" * 1000
        with tempfile.TemporaryDirectory() as tmp:
            data = Path(tmp)
            d = data / "t"
            d.mkdir()
            (d / "FETCH.json").write_text(json.dumps({"files": {}}))
            (d / "a.bin.part").write_bytes(b"zzz")
            fetch.download(data, dataset([fetch.File("http://h/a.bin", "a.bin")]), server(body, ranges=False))
            self.assertEqual((d / "a.bin").read_bytes(), body)

    def test_refuses_a_wrong_size_and_an_html_page(self):
        with tempfile.TemporaryDirectory() as tmp:
            data = Path(tmp)
            with self.assertRaises(RuntimeError):
                fetch.download(data, dataset([fetch.File("http://h/a.bin", "a.bin", 10)]), server(b"12345"))
            with self.assertRaises(RuntimeError):
                fetch.download(data, dataset([fetch.File("http://h/b.zip", "b.zip")]), server(b"<html>", ctype="text/html"))

    def test_refuses_a_non_empty_directory_it_did_not_create(self):
        with tempfile.TemporaryDirectory() as tmp:
            data = Path(tmp)
            (data / "t").mkdir()
            (data / "t" / "other").write_text("someone else's")
            with self.assertRaises(SystemExit):
                fetch.download(data, dataset([fetch.File("http://h/a.bin", "a.bin")]), server(b"1"))

    def test_verify_finds_a_changed_file(self):
        with tempfile.TemporaryDirectory() as tmp:
            data = Path(tmp)
            ds = dataset([fetch.File("http://h/a.bin", "a.bin")])
            fetch.download(data, ds, server(b"original"))
            (data / "t" / "a.bin").write_bytes(b"0riginal")
            self.assertEqual(fetch.verify(data, ds), ["a.bin: differs from FETCH.json"])


class Probe(unittest.TestCase):

    def zip_bytes(self) -> bytes:
        buf = io.BytesIO()
        with zipfile.ZipFile(buf, "w") as z:
            z.writestr("a.txt", b"x" * 10000)
        return buf.getvalue()

    def test_a_ranged_zip_is_ok_with_its_total_size(self):
        body = self.zip_bytes()
        calls = []
        p = fetch.probe_file(fetch.File("http://h/a.zip", "a.zip"), server(body, calls=calls))
        self.assertEqual(calls, [f"bytes=0-{fetch.PROBE_BYTES - 1}"])
        self.assertEqual((p["status"], p["serves"], p["totalBytes"], p["ok"]), (206, "zip", len(body), True))

    def test_a_server_ignoring_range_still_gives_the_size(self):
        body = self.zip_bytes()
        p = fetch.probe_file(fetch.File("http://h/a.zip", "a.zip"), server(body, ranges=False))
        self.assertEqual((p["status"], p["serves"], p["totalBytes"], p["ok"]), (200, "zip", len(body), True))

    def test_an_html_page_is_not_the_file_whatever_its_content_type(self):
        page = b"<!DOCTYPE html><html><body>Sign in</body></html>"
        for ctype in ("text/html; charset=utf-8", "application/octet-stream"):
            p = fetch.probe_file(fetch.File("http://h/a.zip", "a.zip"), server(page, ctype=ctype))
            self.assertEqual((p["serves"], p["ok"]), ("an HTML page", False), ctype)

    def test_wrong_bytes_for_the_name_are_not_ok(self):
        p = fetch.probe_file(fetch.File("http://h/a.zip", "a.zip"), server(b"\x1f\x8b" + b"0" * 100))
        self.assertEqual((p["serves"], p["ok"]), ("gzip", False))
        p = fetch.probe_file(fetch.File("http://h/a.clf", "a.clf"), server(b"FLASER 180 ..."))
        self.assertEqual((p["serves"], p["ok"]), ("other bytes", True))


class Extract(unittest.TestCase):
    def fetched(self, data: Path, name: str, body: bytes, multipart=()):
        files = [fetch.File(f"http://h/{name}", name, extract=not multipart)]
        ds = dataset(files, multipart)
        fetch.download(data, ds, server(body))
        return ds

    def test_tar_and_zip_unpack_into_their_own_directory(self):
        with tempfile.TemporaryDirectory() as tmp:
            data = Path(tmp)
            ds = self.fetched(data, "a.tar.gz", tar_bytes({"seq/depth/1.png": b"png", "seq/gt.txt": b"0 0 0"}))
            fetch.extract(data, ds)
            self.assertEqual((data / "t" / "extracted" / "a" / "seq" / "gt.txt").read_bytes(), b"0 0 0")
            buf = io.BytesIO()
            with zipfile.ZipFile(buf, "w") as z:
                z.writestr("room0/traj.txt", "1 0 0 0")
            data2 = Path(tmp) / "second"
            ds = self.fetched(data2, "b.zip", buf.getvalue())
            fetch.extract(data2, ds)
            self.assertEqual((data2 / "t" / "extracted" / "b" / "room0" / "traj.txt").read_text(), "1 0 0 0")

    def test_refuses_members_outside_the_directory_and_links(self):
        cases = {
            "parent": tar_bytes({"../evil.txt": b"x"}),
            "absolute": tar_bytes({"/tmp/evil.txt": b"x"}),
            "symlink": tar_bytes({}, lambda t: t.addfile(self.link("seq/l", "/etc/passwd"))),
        }
        for label, body in cases.items():
            with self.subTest(label), tempfile.TemporaryDirectory() as tmp:
                data = Path(tmp)
                ds = self.fetched(data, "a.tar.gz", body)
                with self.assertRaises(fetch.Unsafe):
                    fetch.extract(data, ds)
                self.assertFalse((Path(tmp).parent / "evil.txt").exists())
        with tempfile.TemporaryDirectory() as tmp:
            buf = io.BytesIO()
            with zipfile.ZipFile(buf, "w") as z:
                z.writestr("../evil.txt", "x")
            data = Path(tmp)
            ds = self.fetched(data, "b.zip", buf.getvalue())
            with self.assertRaises(fetch.Unsafe):
                fetch.extract(data, ds)

    @staticmethod
    def link(name: str, target: str) -> tarfile.TarInfo:
        info = tarfile.TarInfo(name)
        info.type = tarfile.SYMTYPE
        info.linkname = target
        return info

    def test_parts_concatenate_into_one_archive(self):
        body = tar_bytes({"apartment_0/mesh.ply": b"ply" * 5000, "room_0/mesh.ply": b"p"})
        third = len(body) // 3
        parts = [body[:third], body[third : 2 * third], body[2 * third :]]
        with tempfile.TemporaryDirectory() as tmp:
            data = Path(tmp)
            names = tuple(f"x.tar.gz.parta{c}" for c in "abc")
            ds = dataset([fetch.File(f"http://h/{n}", n) for n in names], (("x.tar.gz", names),))
            for n, p in zip(names, parts):
                fetch.download(data, dataset([fetch.File(f"http://h/{n}", n)]), server(p))
            fetch.extract(data, ds)
            self.assertEqual((data / "t" / "extracted" / "x" / "apartment_0" / "mesh.ply").read_bytes(), b"ply" * 5000)

    def test_prune_removes_only_verified_extracted_archives_and_records_them(self):
        with tempfile.TemporaryDirectory() as tmp:
            data = Path(tmp)
            body = tar_bytes({"seq/a.png": b"x" * 10, "seq/b.txt": b"yy"})
            ds = self.fetched(data, "a.tar.gz", body)
            d = data / "t"
            # Not extracted yet: kept.
            self.assertEqual(fetch.prune_archives(data, ds), [])
            self.assertTrue((d / "a.tar.gz").exists())
            fetch.extract(data, ds)
            pruned = fetch.prune_archives(data, ds)
            self.assertEqual(pruned, ["a.tar.gz"])
            self.assertFalse((d / "a.tar.gz").exists())
            self.assertTrue((d / "extracted" / "a" / "seq" / "a.png").exists(), "extracted data is never touched")
            rec = json.loads((d / "FETCH.json").read_text())
            self.assertEqual(rec["pruned"]["a.tar.gz"]["sha256"], hashlib.sha256(body).hexdigest())
            self.assertEqual(rec["pruned"]["a.tar.gz"]["url"], "http://h/a.tar.gz")
            self.assertEqual(fetch.verify(data, ds), [], "a pruned archive is not missing")
            # Re-downloading restores it and clears the record.
            fetch.download(data, ds, server(body))
            self.assertTrue((d / "a.tar.gz").exists())
            self.assertNotIn("a.tar.gz", json.loads((d / "FETCH.json").read_text())["pruned"])

    def test_prune_keeps_an_archive_whose_contents_are_incomplete_or_changed(self):
        with tempfile.TemporaryDirectory() as tmp:
            data = Path(tmp)
            ds = self.fetched(data, "a.tar.gz", tar_bytes({"seq/a.png": b"x" * 10}))
            fetch.extract(data, ds)
            d = data / "t"
            (d / "extracted" / "a" / "seq" / "a.png").write_bytes(b"short")
            self.assertEqual(fetch.prune_archives(data, ds), [])
            self.assertTrue((d / "a.tar.gz").exists())
            (d / "extracted" / "a" / "seq" / "a.png").write_bytes(b"x" * 10)
            (d / "a.tar.gz").write_bytes(b"tampered")
            self.assertEqual(fetch.prune_archives(data, ds), [], "bytes no longer match FETCH.json")
            self.assertTrue((d / "a.tar.gz").exists())

    def test_prune_takes_a_multipart_set_whole(self):
        body = tar_bytes({"room_0/mesh.ply": b"p" * 3000})
        third = len(body) // 3
        parts = [body[:third], body[third : 2 * third], body[2 * third :]]
        with tempfile.TemporaryDirectory() as tmp:
            data = Path(tmp)
            names = tuple(f"x.tar.gz.parta{c}" for c in "abc")
            ds = dataset([fetch.File(f"http://h/{n}", n) for n in names], (("x.tar.gz", names),))
            for n, p in zip(names, parts):
                fetch.download(data, dataset([fetch.File(f"http://h/{n}", n)]), server(p))
            fetch.extract(data, ds)
            self.assertEqual(sorted(fetch.prune_archives(data, ds)), sorted(names))
            self.assertTrue((data / "t" / "extracted" / "x" / "room_0" / "mesh.ply").exists())

    def test_every_dataset_names_its_licence_and_page(self):
        for ds in fetch.DATASETS.values():
            self.assertTrue(ds.licence and ds.page.startswith("http"), ds.key)
            self.assertEqual(len({f.name for f in ds.files}), len(ds.files), ds.key)


if __name__ == "__main__":
    unittest.main()
