"""Unit tests of height_audit.py (WG-D1):  python -I tools/scripts/test_height_audit.py"""
import io
import os
import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import height_audit as H  # noqa: E402


def sites_of(src, path="crates/mc-core/src/world/x.rs", allow=()):
    return H.scan_text(path, src, allow)


def lines_of(src, **kw):
    return [s.line for s in sites_of(src, **kw)]


def patterns_of(src, **kw):
    return {p for s in sites_of(src, **kw) for p in s.patterns}


class Blanking(unittest.TestCase):
    def test_comments_and_strings_are_blanked_but_layout_is_kept(self):
        src = 'let a = 1; // y < 256\nlet s = "y >= 256"; /* y >= 255 */ let b = 2;\n/// doc y < 256\n'
        out = H.blank_source(src)
        self.assertEqual(len(out), len(src))
        self.assertEqual(out.count("\n"), src.count("\n"))
        self.assertNotIn("256", out)
        self.assertNotIn("255", out)

    def test_raw_strings_nested_block_comments_and_lifetimes(self):
        src = "let r = r#\"y >= 256 \" quote\"#; /* a /* y < 255 */ still */ fn f<'a>(x: &'a str, c: char) { let q = '\"'; let n = y >= 256; }\n"
        out = H.blank_source(src)
        self.assertEqual(out.count("256"), 1)  # only the code one
        self.assertNotIn("255", out)
        self.assertIn("'a", out)  # a lifetime is not a char literal

    def test_a_site_in_a_comment_or_string_is_not_found(self):
        self.assertEqual(lines_of('// if y >= 256 { }\nlet m = "y < 0 || y >= 256";\n'), [])


class Patterns(unittest.TestCase):
    def test_world_height_bounds_are_found(self):
        for code in ["if y >= 256 { return 0; }", "if y < 0 || y >= 256 {", "let y = y.clamp(0, 255);", "let v = light(x, (y + 1).min(255), z);",
                     "if !(0..256).contains(&y) {", "for y in (0..256).rev() {", "let top = y & 255;"]:
            self.assertTrue(patterns_of(code + "\n"), code)

    def test_section_arithmetic_is_found(self):
        self.assertIn("section-shift", patterns_of("let s = &c.sections[(y >> 4) as usize];\n"))
        self.assertIn("section-array", patterns_of("pub sections: [Option<Box<Section>>; 16],\n"))
        self.assertIn("section-loop", patterns_of("for sy in 0..16 {\n"))

    def test_renderer_grid_sites(self):
        self.assertIn("grid", patterns_of("let n = (self.count_x * 16 * self.count_z) as usize;\n"))
        self.assertIn("grid", patterns_of("let idx = (sz * 16 + sy as i32) * count + sx;\n"))
        self.assertIn("grid", patterns_of("const SECTIONS: [[i32; 3]; 3] = [[8, 16, 8], [4, 8, 4], [2, 4, 2]];\n"))
        self.assertEqual(patterns_of("let o = [sx * 16, sy * 16, sz * 16];\n"), set())  # section to block coordinates: fine for any sy

    def test_protocol_and_storage_sites(self):
        self.assertIn("packet-mask", patterns_of("let m = primary_bit_map;\n"))
        self.assertIn("packet-mask", patterns_of("chunk_packet(&server, 0, 0, true, 65535);\n"))
        self.assertIn("y-narrow", patterns_of("w.byte(self.y as i8);\n"))
        self.assertIn("y-narrow", patterns_of("pub struct P { pub y: u8, }\n"))
        self.assertIn("heightmap", patterns_of("pub height_map: Vec<u8>,\n"))
        self.assertIn("y-tuple", patterns_of("let (x, z, y) = (p >> 12 & 15, p >> 8 & 15, p & 255);\n"))
        self.assertIn("void-y", patterns_of("if e.y < -64.0 {\n"))
        self.assertIn("y-random", patterns_of("let py = rnd.next_int_bounded(128);\n"))
        self.assertIn("idx-stride", patterns_of("idx += 128;\n"))
        self.assertIn("y-arg", patterns_of("let top = top.min(256);\n"))
        self.assertIn("height-const", patterns_of("pub const WORLD_HEIGHT: i32 = 256;\n"))

    def test_unrelated_literals_are_not_found(self):
        for code in ["let c = (rgb >> 16 & 0xFF) as f32 / 255.0;", "let id = 256;", "x_scale: 128,", "let w = 256; let h = 256;",
                     "Texture::blank(256, 256);", "if nx < 0 || ny < 0 || nx >= w || ny >= h {", "let i = (y << 4 | z) << 4 | x;",
                     "let ly = y & 15;", "let n = vy < 0.0;", "let id: u8 = 255;", "render(0, 0, 256, 256)", "for y in 0..16 { }",
                     "const MAX_DEPTH: u8 = 4;", "const SECTION_SLACK: f32 = 0.01;", "let d = lightmap % 65536;", "if dy < 0 {"]:
            self.assertEqual(patterns_of(code + "\n"), set(), code)

    def test_item_id_loops_are_not_found_but_a_y_loop_is(self):
        self.assertEqual(patterns_of("for id in 1..256 {\n"), set())
        self.assertIn("range-top", patterns_of("for y in (1..=256).rev() {\n"))

    def test_the_literal_must_be_next_to_the_y(self):
        self.assertEqual(patterns_of("spawn(y, x, 255);\n"), set())  # colour-ish argument after a comma
        self.assertIn("y-top", patterns_of("if y == 255 && ok {\n"))
        self.assertIn("y-top", patterns_of("let r = 255 - y;\n"))

    def test_x_and_y_compared_together_are_pixels_not_a_world_test(self):
        self.assertEqual(patterns_of("if x < 0 || y < 0 || x >= w || y >= h {\n"), set())
        self.assertIn("y-low", patterns_of("if y < 0 || x < 0 || z < 0 {\n"))

    def test_the_second_number_of_a_size_pair_is_not_a_height_argument(self):
        self.assertEqual(patterns_of("let img = Image::new(256, 256);\n"), set())


class Categories(unittest.TestCase):
    def test_path_rules(self):
        cases = {
            "crates/mc-core/src/chunk.rs": "storage / chunk format",
            "crates/mc-core/src/world.rs": "world accessors",
            "crates/mc-core/src/relight.rs": "lighting",
            "crates/mc-core/src/overworld.rs": "generation",
            "crates/mc-core/src/world/pistons.rs": "game logic",
            "crates/mc-server/src/interact.rs": "game logic",
            "crates/mc-net/src/packets.rs": "network protocol",
            "crates/client/src/net_client/chunks.rs": "network protocol",
            "crates/client/src/render_world.rs": "client renderer (GL + Vulkan)",
            "crates/render-vk/src/terrain/octree.rs": "client renderer (GL + Vulkan)",
            "crates/client/src/game.rs": "client game logic",
            "crates/mc-core/tests/x.rs": "tools / tests",
            "crates/world-studio/src/map.rs": "apps (launcher, manager, studio)",
        }
        for path, cat in cases.items():
            self.assertEqual(H.category_of(path, ["y-top"], False), cat, path)

    def test_test_code_inside_a_source_file_is_a_test_site(self):
        src = "fn f(y: i32) -> bool { y >= 256 }\n#[cfg(test)]\nmod tests {\n    fn t(y: i32) -> bool { y >= 255 }\n}\nfn g(y: i32) -> bool { y < 256 }\n"
        cats = [(s.line, s.category) for s in sites_of(src)]
        self.assertEqual(cats, [(1, "game logic"), (4, "tools / tests"), (6, "game logic")])

    def test_the_packet_mask_is_a_protocol_site_wherever_it_is(self):
        s = sites_of("let m = primary_bit_map;\n", path="crates/mc-core/src/world.rs")[0]
        self.assertEqual(s.category, "network protocol")

    def test_every_category_is_a_known_name(self):
        for _, cat in H.CATEGORY_RULES:
            self.assertIn(cat, H.CATEGORIES)

    def test_every_pattern_has_a_suggestion(self):
        for pid in H.PATTERN_IDS:
            self.assertTrue(H.SUGGEST[pid])
        self.assertEqual(len(set(H.PATTERN_IDS)), len(H.PATTERN_IDS))


class Allowlist(unittest.TestCase):
    def rules(self, text):
        with tempfile.TemporaryDirectory() as d:
            root = Path(d)
            (root / H.ALLOW).parent.mkdir(parents=True)
            (root / H.ALLOW).write_text(text, encoding="utf-8")
            return H.load_allow(root)

    def test_a_rule_hides_exactly_the_lines_it_names(self):
        rules = self.rules("# c\ncrates/mc-core/**    | y-top | foo\\(|bar | reviewed: colour\n")
        src = "let a = foo(y >= 256);\nlet b = bar(y >= 256);\nlet c = baz(y >= 256);\n"
        self.assertEqual(lines_of(src, allow=rules), [3])
        self.assertEqual(lines_of(src, path="crates/client/src/x.rs", allow=rules), [1, 2, 3])  # another path: not hidden

    def test_a_rule_for_another_pattern_hides_nothing(self):
        rules = self.rules("crates/**  | heightmap | . | x\n")
        self.assertEqual(lines_of("if y >= 256 { }\n", allow=rules), [1])

    def test_a_malformed_rule_is_an_error(self):
        with self.assertRaises(SystemExit):
            self.rules("crates/** | y-top\n")


class Keys(unittest.TestCase):
    def test_keys_do_not_depend_on_line_numbers(self):
        a = sites_of("if y >= 256 { }\n")
        b = sites_of("// moved\n\n\nif y >= 256 { }\n")
        self.assertEqual([s.key for s in a], [s.key for s in b])
        self.assertNotEqual(a[0].line, b[0].line)

    def test_equal_snippets_get_distinct_keys(self):
        ss = sites_of("if y >= 256 { }\nif y >= 256 { }\n")
        self.assertEqual(len({s.key for s in ss}), 2)

    def test_the_key_depends_on_the_file(self):
        a = sites_of("if y >= 256 { }\n", path="crates/mc-core/src/a.rs")[0]
        b = sites_of("if y >= 256 { }\n", path="crates/mc-core/src/b.rs")[0]
        self.assertNotEqual(a.key, b.key)


class CheckMode(unittest.TestCase):
    def make_repo(self, files):
        d = tempfile.TemporaryDirectory()
        root = Path(d.name)
        for rel, text in files.items():
            p = root / rel
            p.parent.mkdir(parents=True, exist_ok=True)
            p.write_text(text, encoding="utf-8")
        self.addCleanup(d.cleanup)
        return root

    def run_check(self, root):
        out = io.StringIO()
        rc = H.check(root, out)
        return rc, out.getvalue()

    def generate(self, root):
        (root / H.DOC).parent.mkdir(parents=True, exist_ok=True)
        (root / H.DOC).write_text(H.render(H.scan_repo(root)), encoding="utf-8")

    def test_a_clean_repo_passes_after_generation(self):
        root = self.make_repo({"crates/mc-core/src/a.rs": "fn f(y: i32) -> bool { y >= 256 }\n"})
        self.generate(root)
        rc, out = self.run_check(root)
        self.assertEqual(rc, 0, out)
        self.assertIn("OK, 1 sites", out)

    def test_a_new_site_fails_and_is_named(self):
        root = self.make_repo({"crates/mc-core/src/a.rs": "fn f(y: i32) -> bool { y >= 256 }\n"})
        self.generate(root)
        (root / "crates/mc-core/src/a.rs").write_text("fn f(y: i32) -> bool { y >= 256 }\nfn g(y: i32) -> bool { y < 255 }\n", encoding="utf-8")
        rc, out = self.run_check(root)
        self.assertEqual(rc, 1)
        self.assertIn("a.rs:2", out)
        self.assertIn("1 new height site", out)

    def test_moving_code_does_not_fail(self):
        root = self.make_repo({"crates/mc-core/src/a.rs": "fn f(y: i32) -> bool { y >= 256 }\n"})
        self.generate(root)
        (root / "crates/mc-core/src/a.rs").write_text("// a new comment\n\n\nfn f(y: i32) -> bool { y >= 256 }\n", encoding="utf-8")
        self.assertEqual(self.run_check(root)[0], 0)

    def test_a_fixed_site_is_reported_but_does_not_fail(self):
        root = self.make_repo({"crates/mc-core/src/a.rs": "fn f(y: i32) -> bool { y >= 256 }\n"})
        self.generate(root)
        (root / "crates/mc-core/src/a.rs").write_text("fn f(y: i32, top: i32) -> bool { y >= top }\n", encoding="utf-8")
        rc, out = self.run_check(root)
        self.assertEqual(rc, 0)
        self.assertIn("no longer found", out)

    def test_only_the_crates_directory_is_scanned(self):
        root = self.make_repo({"other/x.rs": "fn f(y: i32) -> bool { y >= 256 }\n"})
        # outside crates/: not scanned
        self.generate(root)
        self.assertEqual(self.run_check(root)[0], 0)

    def test_the_checklist_is_required(self):
        root = self.make_repo({"crates/mc-core/src/a.rs": "fn f() {}\n"})
        rc, out = self.run_check(root)
        self.assertEqual(rc, 1)
        self.assertIn("missing", out)

    def test_an_allowlisted_new_site_passes(self):
        root = self.make_repo({"crates/mc-core/src/a.rs": "fn f(y: i32) -> bool { y >= 256 }\n"})
        self.generate(root)
        (root / "crates/mc-core/src/a.rs").write_text("fn f(y: i32) -> bool { y >= 256 }\nfn g(y: i32) -> u8 { img(y >= 255) }\n", encoding="utf-8")
        (root / H.ALLOW).write_text("crates/** | y-top | img\\( | pixel test\n", encoding="utf-8")
        self.assertEqual(self.run_check(root)[0], 0)

    def test_the_report_has_summaries_and_one_row_per_site(self):
        root = self.make_repo({
            "crates/mc-core/src/chunk.rs": "pub sections: [Option<Box<Section>>; 16],\n",
            "crates/mc-core/src/world/pistons.rs": "if y >= 256 { }\nif y < 0 { }\n",
        })
        text = H.render(H.scan_repo(root))
        self.assertIn("**3 sites in 2 files.**", text)
        self.assertIn("## Summary by category", text)
        self.assertIn("## Summary by crate", text)
        self.assertIn("| mc-core | 3 |", text)
        self.assertEqual(sum(1 for ln in text.splitlines() if H.KEY_ROW.match(ln)), 3)
        self.assertEqual(len(H.read_listed(self.make_repo({H.DOC: text}))), 3)

    def test_the_status_notes_are_copied_and_do_not_disturb_the_site_rows(self):
        root = self.make_repo({"crates/mc-core/src/world/pistons.rs": "if y >= 256 { }\n"})
        plain = H.render(H.scan_repo(root))
        self.assertNotIn("## Status by slice", plain)
        text = H.render(H.scan_repo(root), "**WG-D2 - done**\n- a note\n")
        self.assertIn("## Status by slice\n\n**WG-D2 - done**\n- a note\n\n## Summary by category", text)
        self.assertEqual(len(H.read_listed(self.make_repo({H.DOC: text}))), 1)


@unittest.skipUnless(os.environ.get("HEIGHT_AUDIT_REAL"), "set HEIGHT_AUDIT_REAL=1 (about 15 s): the repo-wide --check")
class RealRepo(unittest.TestCase):
    def test_the_committed_checklist_matches_the_tree(self):
        """The same as `height_audit.py --check`: a new height site must be fixed, allowlisted or added to the checklist."""
        out = io.StringIO()
        rc = H.check(H.ROOT, out)
        self.assertEqual(rc, 0, out.getvalue())


if __name__ == "__main__":
    unittest.main()
