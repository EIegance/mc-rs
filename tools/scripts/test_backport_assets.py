"""Unit tests of backport_assets.py (a fake jar, a fake asset index, no network):  python -I tools/scripts/test_backport_assets.py"""
import hashlib
import json
import sys
import tempfile
import unittest
import zipfile
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import backport_assets as ba  # noqa: E402


def sha1(b):
    return hashlib.sha1(b).hexdigest()


class FakeSources(ba.Sources):
    """Jars, an index and bedrock files in memory/temp; counts what was fetched."""

    def __init__(self, tmp, objects, bedrock):
        super().__init__(cache=tmp / "cache", minecraft_dir=None, net=NoNet(), log=lambda *_: None)
        self.tmp = tmp
        self.objs = objects  # hash -> bytes
        self.bedrock = bedrock  # (tag, path) -> bytes
        self.jars = {}
        self.fetched = []

    def add_jar(self, version, files):
        p = self.tmp / f"{version}.jar"
        with zipfile.ZipFile(p, "w") as z:
            for name, data in files.items():
                z.writestr(name, data)
        self.jars[version] = p

    def jar_path(self, version):
        self.fetched.append(("jar", version))
        return self.jars[version]

    def index_objects(self, version):
        return {name: {"hash": sha1(data), "size": len(data)} for name, data in self.index_files.items()}

    def object_bytes(self, h):
        self.fetched.append(("object", h))
        return self.objs[h]

    def bedrock_bytes(self, tag, path):
        self.fetched.append(("bedrock", tag))
        return self.bedrock[(tag, path)]


class NoNet:
    def get(self, url):
        raise AssertionError(f"the test touched the network: {url}")


def tsv(*rows):
    return "# test\n" + "\n".join("\t".join(r) for r in rows) + "\n"


PNG = b"\x89PNG fake glass"
OGG = b"OggS fake chest"
BED = b"\x89PNG fake stonecutter"


def make_world(tmp):
    s = FakeSources(tmp, {sha1(OGG): OGG}, {("v9", "resource_pack/textures/blocks/stonecutter_top.png"): BED})
    s.add_jar("1.12.2", {"assets/minecraft/textures/blocks/glass_red.png": PNG, "assets/minecraft/textures/blocks/other.png": b"NOT NEEDED"})
    s.index_files = {"minecraft/sounds/block/enderchest/open.ogg": OGG}
    manifest = tsv(
        ("textures/blocks/bp_glass_red.png", "jar", "1.12.2", "assets/minecraft/textures/blocks/glass_red.png", "-", "tint:red:glass", "bp_stained_glass"),
        ("sound/bp/enderchest/open.ogg", "index", "1.21.7", "minecraft/sounds/block/enderchest/open.ogg", "-", "sound:random.chestopen", "bp_ender_chest_sound"),
        ("textures/blocks/bp_stonecutter_top.png", "bedrock", "v9", "resource_pack/textures/blocks/stonecutter_top.png", "-", "sprite:stone", "bp_stonecutter"),
    )
    return s, manifest


class Manifest(unittest.TestCase):
    def test_the_committed_manifest_parses_and_is_pinned(self):
        entries = ba.load_manifest()
        self.assertGreaterEqual(len(entries), 70)
        self.assertEqual(len({e.dest for e in entries}), len(entries))
        self.assertTrue(all(e.sha1 and len(e.sha1) == 40 for e in entries if e.source != "user"), "run backport_assets.py --pin")
        self.assertTrue(all(not e.sha1 and e.version == "user" for e in entries if e.source == "user"), "the user's own files are never pinned")
        self.assertGreaterEqual(sum(e.source == "user" for e in entries), 34)
        self.assertTrue({"1.12.2", "1.21.7"} <= {e.version for e in entries})
        self.assertTrue(all(ba.safe_rel(e.dest) and ba.safe_rel(e.path) for e in entries))

    def test_bad_rows_are_refused(self):
        good = ("a/b.png", "jar", "1.12.2", "x/y.png", "-", "none", "bp_x")
        self.assertEqual(len(ba.parse_manifest(tsv(good))), 1)
        for i, bad in [(0, "../b.png"), (0, "/b.png"), (0, "a\\b.png"), (0, "c:/b.png"), (1, "zip"), (3, "../y.png"), (4, "XYZ"), (4, "abc"), (5, ""), (6, "")]:
            row = list(good)
            row[i] = bad
            with self.subTest(column=i, value=bad):
                with self.assertRaises(ba.ToolError):
                    ba.parse_manifest(tsv(tuple(row)))
        with self.assertRaises(ba.ToolError):
            ba.parse_manifest(tsv(good, good))
        with self.assertRaises(ba.ToolError):
            ba.parse_manifest(tsv(good[:6]))


SIG = bytes([0x89]) + b"PNG" + bytes([13, 10, 26, 10])


def make_png(width, height, pixel, ctype=6):
    """An 8 bit PNG whose pixel (x, y) is pixel(x, y) (a tuple of the colour type's channels), filter 0."""
    import struct
    import zlib

    def chunk(kind, body):
        return struct.pack(">I", len(body)) + kind + body + struct.pack(">I", zlib.crc32(kind + body) & 0xFFFFFFFF)

    raw = b"".join(b"\x00" + b"".join(bytes(pixel(x, y)) for x in range(width)) for y in range(height))
    return SIG + chunk(b"IHDR", struct.pack(">IIBBBBB", width, height, 8, ctype, 0, 0, 0)) + chunk(b"IDAT", zlib.compress(raw)) + chunk(b"IEND", b"")


class FaceMaps(unittest.TestCase):
    """VOX WP-B: `x.tl.png` is one 16x16 face of the user's 32x32 face map `x.png`."""

    def test_a_face_is_cut_from_the_map_and_a_missing_face_is_refused(self):
        import struct
        import zlib
        # the top-left face is red, top-right green, bottom-left blue, bottom-right white
        colours = {(0, 0): (255, 0, 0, 255), (1, 0): (0, 255, 0, 255), (0, 1): (0, 0, 255, 255), (1, 1): (255, 255, 255, 255)}
        big = make_png(32, 32, lambda x, y: colours[(x // 16, y // 16)])
        for q, want in (("tl", (255, 0, 0, 255)), ("tr", (0, 255, 0, 255)), ("bl", (0, 0, 255, 255)), ("br", (255, 255, 255, 255))):
            png = ba.png_quarter(big, q)
            self.assertEqual(struct.unpack(">II", png[16:24]), (16, 16))
            idat = png[png.index(b"IDAT") + 4:png.index(b"IEND") - 8]
            raw = zlib.decompress(idat)
            self.assertEqual(len(raw), 16 * (1 + 16 * 4))
            self.assertEqual(tuple(raw[1:5]), want, q)
            self.assertEqual(tuple(raw[-4:]), want, q)
        # a palette-less RGB map and a 32x16 map (the composter has two faces)
        rgb = make_png(32, 16, lambda x, y: (x, y, 7), ctype=2)
        self.assertEqual(struct.unpack(">II", ba.png_quarter(rgb, "tr")[16:24]), (16, 16))
        with self.assertRaises(ValueError):
            ba.png_quarter(rgb, "bl")
        with self.assertRaises(ValueError):
            ba.png_quarter(b"nope", "tl")

    def test_a_face_row_is_cut_while_copying_and_the_whole_file_row_still_works(self):
        with tempfile.TemporaryDirectory() as d:
            tmp = Path(d)
            (tmp / "textures" / "butcher").mkdir(parents=True)
            (tmp / "textures" / "butcher" / "block.png").write_bytes(make_png(32, 32, lambda x, y: (x, y, 0, 255)))
            rows = [("textures/blocks/vox_top.png", "user", "user", "butcher/block.tl.png", "-", "sprite:planks_oak", "bp_vox_blocks"),
                    ("textures/blocks/vox_side.png", "user", "user", "butcher/block.br.png", "-", "sprite:planks_oak", "bp_vox_blocks")]
            man = tmp / "assets.tsv"
            man.write_text(tsv(*rows), encoding="utf-8")
            entries = ba.load_manifest(man)
            s = FakeSources(tmp, {}, {})
            s.user_dir = tmp / "textures"
            self.assertTrue(all(s.have(e) for e in entries))
            copied, _, problems, _ = ba.extract(entries, s, tmp / "out")
            self.assertEqual((len(copied), problems), (2, []))
            self.assertNotEqual((tmp / "out" / rows[0][0]).read_bytes(), (tmp / "out" / rows[1][0]).read_bytes())
            copied, there, _, _ = ba.extract(entries, s, tmp / "out")
            self.assertEqual((len(copied), len(there)), (0, 2), "a cut face is current while the map is unchanged")
            s.close()


class UserTextures(unittest.TestCase):
    """`user` rows: the user's own files from vendor-private/textures/, copied unpinned and re-copied when they change."""

    def test_a_user_file_is_copied_recopied_when_edited_and_never_pinned(self):
        with tempfile.TemporaryDirectory() as d:
            tmp = Path(d)
            (tmp / "textures" / "Stained Glass").mkdir(parents=True)
            src = tmp / "textures" / "Stained Glass" / "red_stained_glass.png"
            src.write_bytes(PNG)
            row = ("textures/blocks/bp_glass_red.png", "user", "user", "Stained Glass/red_stained_glass.png", "-", "tint:red:glass", "bp_stained_glass")
            man = tmp / "assets.tsv"
            man.write_text(tsv(row), encoding="utf-8")
            entries = ba.load_manifest(man)
            s = FakeSources(tmp, {}, {})
            s.user_dir = tmp / "textures"
            out = tmp / "out"
            self.assertEqual([e.source for e in entries], ["user"])
            self.assertEqual(ba.versions_of(entries), ["your textures in vendor-private/textures"])
            copied, there, problems, hashes = ba.extract(entries, s, out)
            self.assertEqual((len(copied), len(there), problems), (1, 0, []))
            self.assertEqual((out / row[0]).read_bytes(), PNG)
            copied, there, _, _ = ba.extract(entries, s, out)
            self.assertEqual((len(copied), len(there)), (0, 1))
            src.write_bytes(PNG + b"edited")
            copied, there, _, hashes = ba.extract(entries, s, out)
            self.assertEqual((len(copied), len(there)), (1, 0))
            self.assertEqual((out / row[0]).read_bytes(), PNG + b"edited")
            self.assertEqual(ba.pin_manifest(man, entries, hashes), 0, "a user row is never pinned")
            self.assertEqual(ba.write_extracted(entries, out)[0]["version"], "user")
            src.unlink()
            _, there, problems, _ = ba.extract(entries, s, out)
            self.assertEqual((len(there), problems), (1, []), "a source that went away keeps the copy")
            (out / row[0]).unlink()
            _, _, problems, _ = ba.extract(entries, s, out)
            self.assertEqual(len(problems), 1)
            s.close()


class Network(unittest.TestCase):
    def test_only_mojang_hosts_over_https(self):
        net = ba.Net(log=lambda *_: None)
        for url in ["https://example.com/a.jar", "http://piston-meta.mojang.com/x", "https://evil.piston-meta.mojang.com.example.org/x", "file:///c:/x", "https://github.com/Mojang/bedrock-samples/archive/x.zip"]:
            with self.subTest(url=url):
                with self.assertRaises(ba.ToolError):
                    net.get(url)


class Extraction(unittest.TestCase):
    def setUp(self):
        self._tmp = tempfile.TemporaryDirectory()
        self.tmp = Path(self._tmp.name)
        self.src, text = make_world(self.tmp)
        self.manifest = self.tmp / "assets.tsv"
        self.manifest.write_text(text, encoding="utf-8")
        self.out = self.tmp / "vendor-private" / "backports"
        self.entries = ba.load_manifest(self.manifest)

    def tearDown(self):
        self.src.close()
        self._tmp.cleanup()

    def test_it_copies_exactly_the_manifests_files(self):
        copied, there, problems, hashes = ba.extract(self.entries, self.src, self.out)
        self.assertEqual((len(copied), len(there), problems), (3, 0, []))
        self.assertEqual((self.out / "textures/blocks/bp_glass_red.png").read_bytes(), PNG)
        self.assertEqual((self.out / "sound/bp/enderchest/open.ogg").read_bytes(), OGG)
        self.assertEqual((self.out / "textures/blocks/bp_stonecutter_top.png").read_bytes(), BED)
        found = sorted(p.relative_to(self.out).as_posix() for p in self.out.rglob("*") if p.is_file())
        self.assertEqual(found, ["sound/bp/enderchest/open.ogg", "textures/blocks/bp_glass_red.png", "textures/blocks/bp_stonecutter_top.png"], "nothing else (not 'other.png')")
        self.assertEqual(hashes["textures/blocks/bp_glass_red.png"], sha1(PNG))

    def test_a_second_run_copies_nothing(self):
        ba.extract(self.entries, self.src, self.out)
        self.src.fetched.clear()
        copied, there, problems, _ = ba.extract(self.entries, self.src, self.out)
        self.assertEqual((copied, len(there), problems), ([], 3, []))
        self.assertEqual(self.src.fetched, [])

    def test_pinning_writes_the_sha1_and_a_pinned_manifest_checks_it(self):
        _, _, _, hashes = ba.extract(self.entries, self.src, self.out)
        self.assertEqual(ba.pin_manifest(self.manifest, self.entries, hashes), 3)
        pinned = ba.load_manifest(self.manifest)
        self.assertEqual([e.sha1 for e in pinned], [sha1(PNG), sha1(OGG), sha1(BED)])
        self.assertEqual(ba.pin_manifest(self.manifest, pinned, hashes), 0, "an existing pin is never changed")
        self.assertIn("# test", self.manifest.read_text(encoding="utf-8"), "comments survive")
        self.assertTrue(all(state == "ok" for _, state, _ in ba.scan(pinned, self.out)))

    def test_a_source_that_differs_from_the_pin_is_refused_and_nothing_is_written(self):
        entries = [e._replace(sha1="0" * 40) for e in self.entries]
        copied, there, problems, hashes = ba.extract(entries, self.src, self.out)
        self.assertEqual((copied, there, hashes), ([], [], {}))
        self.assertEqual(len(problems), 3)
        self.assertTrue(all("MISMATCH" in p for p in problems), problems)
        self.assertFalse(self.out.exists() and any(self.out.rglob("*.png")))

    def test_a_file_missing_from_the_source_is_a_problem_not_a_crash(self):
        entries = self.entries + [ba.Entry("textures/blocks/nope.png", "jar", "1.12.2", "assets/minecraft/textures/blocks/nope.png", "", "none", "bp_x", 99)]
        copied, _, problems, _ = ba.extract(entries, self.src, self.out)
        self.assertEqual(len(copied), 3)
        self.assertEqual(len(problems), 1)
        self.assertIn("not in the 1.12.2 client jar", problems[0])

    def test_an_edited_file_is_replaced_when_pinned_and_flagged_by_check(self):
        _, _, _, hashes = ba.extract(self.entries, self.src, self.out)
        ba.pin_manifest(self.manifest, self.entries, hashes)
        pinned = ba.load_manifest(self.manifest)
        (self.out / "textures/blocks/bp_glass_red.png").write_bytes(b"tampered")
        self.assertEqual([s for _, s, _ in ba.scan(pinned, self.out)], ["mismatch", "ok", "ok"])
        copied, _, problems, _ = ba.extract(pinned, self.src, self.out)
        self.assertEqual((len(copied), problems), (1, []))
        self.assertEqual((self.out / "textures/blocks/bp_glass_red.png").read_bytes(), PNG)

    def test_extracted_json_lists_only_files_that_are_there_and_right(self):
        ba.extract(self.entries, self.src, self.out)
        files = ba.write_extracted(self.entries, self.out)
        self.assertEqual([f["dest"] for f in files], sorted(e.dest for e in self.entries))
        self.assertEqual(json.loads((self.out / "extracted.json").read_text())["format"], 1)
        (self.out / "sound/bp/enderchest/open.ogg").unlink()
        self.assertEqual(len(ba.write_extracted(self.entries, self.out)), 2)

    def test_the_package_gets_the_listed_files_and_nothing_else(self):
        ba.extract(self.entries, self.src, self.out)
        ba.write_extracted(self.entries, self.out)
        (self.out / "stray.txt").write_text("not listed")
        (self.out / "textures" / "blocks" / "stray.png").write_bytes(b"not listed either")
        files, warnings = ba.packaged_files(self.out)
        self.assertEqual(warnings, [])
        arcs = sorted(a for _, a in files)
        self.assertEqual(arcs, sorted(["vendor-private/backports/" + e.dest for e in self.entries] + ["vendor-private/backports/extracted.json"]))
        # a file changed after extraction is left out with a warning; a listed file that vanished too
        (self.out / "textures/blocks/bp_glass_red.png").write_bytes(b"changed")
        (self.out / "sound/bp/enderchest/open.ogg").unlink()
        files, warnings = ba.packaged_files(self.out)
        self.assertEqual(len(warnings), 2)
        self.assertEqual(len(files), 2)  # the stonecutter texture and extracted.json
        # no extracted.json: nothing is packed
        (self.out / "extracted.json").unlink()
        self.assertEqual(ba.packaged_files(self.out)[0], [])

    def test_a_listed_path_that_escapes_the_folder_is_never_packed(self):
        self.out.mkdir(parents=True)
        (self.tmp / "secret.txt").write_text("x")
        (self.out / "extracted.json").write_text(json.dumps({"format": 1, "files": [{"dest": "../../secret.txt", "sha1": sha1(b"x"), "version": "v"}]}))
        files, warnings = ba.packaged_files(self.out)
        self.assertEqual(len(files), 1)
        self.assertEqual(len(warnings), 1)

    def test_a_jar_entry_that_is_too_big_is_refused(self):
        self.src.add_jar("big", {"assets/minecraft/big.png": b"x" * (ba.MAX_FILE + 1)})
        e = ba.Entry("textures/blocks/big.png", "jar", "big", "assets/minecraft/big.png", "", "none", "bp_x", 1)
        with self.assertRaises(ba.ToolError):
            ba.Sources.jar_entry(self.src, "big", e.path)


class CommandLine(unittest.TestCase):
    def setUp(self):
        self._tmp = tempfile.TemporaryDirectory()
        self.tmp = Path(self._tmp.name)
        self.src, text = make_world(self.tmp)
        self.manifest = self.tmp / "assets.tsv"
        self.manifest.write_text(text, encoding="utf-8")
        self.out = self.tmp / "out"
        self.lines = []

    def tearDown(self):
        self.src.close()
        self._tmp.cleanup()

    def run_main(self, *args):
        return ba.main(["--manifest", str(self.manifest), "--out", str(self.out), "--no-local", *args], sources=self.src, log=self.lines.append)

    def test_dry_run_writes_and_fetches_nothing(self):
        self.assertEqual(self.run_main("--dry-run"), 0)
        self.assertFalse(self.out.exists())
        self.assertEqual(self.src.fetched, [])
        self.assertTrue(any("3 of 3 files to copy" in line for line in self.lines), self.lines)

    def test_check_reports_missing_files_and_the_versions_to_fetch(self):
        self.assertEqual(self.run_main("--check"), 1)
        self.assertTrue(any(line.startswith("MISSING") for line in self.lines))
        self.assertIn("backport assets: 0 of 3 found; needed: 1.12.2, 1.21.7, bedrock-samples v9", self.lines[-1])
        self.assertEqual(self.run_main("--pin"), 0)
        self.lines.clear()
        self.assertEqual(self.run_main("--check"), 0)
        self.assertEqual(self.lines, ["backport assets: 3 of 3 found"])

    def test_the_default_run_then_pin_leaves_a_pinned_manifest_and_an_extracted_list(self):
        self.assertEqual(self.run_main("--pin"), 0)
        self.assertTrue(all(e.sha1 for e in ba.load_manifest(self.manifest)))
        self.assertEqual(len(json.loads((self.out / "extracted.json").read_text())["files"]), 3)

    def test_only_one_setting_copies_only_its_files_but_extracted_json_lists_all_present(self):
        self.assertEqual(self.run_main("--only", "bp_stained_glass"), 0)
        self.assertEqual(sorted(p.name for p in self.out.rglob("*.png")), ["bp_glass_red.png"])
        self.assertEqual(len(json.loads((self.out / "extracted.json").read_text())["files"]), 1)
        self.assertEqual(self.run_main(), 0)
        self.assertEqual(len(json.loads((self.out / "extracted.json").read_text())["files"]), 3)

    def test_a_mismatch_exits_1_and_does_not_pin(self):
        text = self.manifest.read_text(encoding="utf-8").replace("\t-\ttint", "\t" + "1" * 40 + "\ttint", 1)
        self.manifest.write_text(text, encoding="utf-8")
        self.assertEqual(self.run_main("--pin"), 1)
        self.assertTrue(any("MISMATCH" in line for line in self.lines))
        self.assertTrue(any("not pinning" in line for line in self.lines))
        self.assertFalse((self.out / "textures/blocks/bp_glass_red.png").exists())


if __name__ == "__main__":
    unittest.main()
