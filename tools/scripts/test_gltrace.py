"""Unit tests of gltrace.py (the trace decoder, the renumbering, the diff verdicts):  python -I tools/scripts/test_gltrace.py"""
import contextlib
import gzip
import io
import struct
import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import gltrace as gt  # noqa: E402

FUNCS = [
    ("BindTexture", "eu>v"), ("Color4f", "ffff>v"), ("GenTextures", "ip>v"), ("DeleteTextures", "ip>v"),
    ("GenLists", "i>u"), ("CallList", "u>v"), ("CallLists", "iep>v"), ("DeleteLists", "ui>v"), ("NewList", "ue>v"),
    ("GetFloatv", "ep>v"), ("IsEnabled", "e>b"), ("TexImage2D", "eiiiiieep>v"), ("PixelStorei", "ei>v"), ("ReadPixels", "iiiieep>v"),
    ("EndList", ">v"), ("TexCoord2f", "ff>v"),
]
ID = {name: i + 1 for i, (name, _) in enumerate(FUNCS)}
META = {"vendor": "V", "renderer": "R", "version": "4.5", "extensions": "00 1"}


def varint(v):
    out = bytearray()
    while True:
        b = v & 0x7F
        v >>= 7
        if not v:
            out.append(b)
            return bytes(out)
        out.append(b | 0x80)


def string(s):
    b = s.encode()
    return varint(len(b)) + b


def f32(x):
    return struct.unpack("<I", struct.pack("<f", x))[0]


def trace_bytes(records, meta=META, funcs=FUNCS):
    """records: (name, words) or None for a frame mark."""
    out = bytearray(gt.MAGIC)
    out += varint(len(meta))
    for k, v in meta.items():
        out += string(k) + string(v)
    out += varint(len(funcs))
    for n, k in funcs:
        out += string(n) + string(k)
    for r in records:
        if r is None:
            out += varint(0) + varint(0)
        else:
            name, words = r
            out += varint(ID[name]) + varint(len(words)) + b"".join(varint(w) for w in words)
    return bytes(out)


def trace(records, meta=META):
    return gt.parse(trace_bytes(records, meta))


class Parse(unittest.TestCase):
    def test_roundtrip(self):
        t = trace([("Color4f", [f32(1), f32(0.5), 0, 0xFFFFFFFF]), None, ("BindTexture", [0xDE1, 7])])
        self.assertEqual(t.meta, META)
        self.assertEqual(t.funcs, FUNCS)
        self.assertEqual(t.records, [(ID["Color4f"], [f32(1), f32(0.5), 0, 0xFFFFFFFF]), (0, []), (ID["BindTexture"], [0xDE1, 7])])

    def test_big_words_use_all_64_bits(self):
        t = trace([("Color4f", [2 ** 64 - 1, 0, 0, 0])])
        self.assertEqual(t.records[0][1][0], 2 ** 64 - 1)

    def test_bad_magic(self):
        with self.assertRaises(gt.TraceError):
            gt.parse(b"NOPE" + b"\0" * 20)

    def test_truncated_record(self):
        data = trace_bytes([("Color4f", [1, 2, 3, 4])])
        with self.assertRaises(gt.TraceError):
            gt.parse(data[:-1])

    def test_unknown_function_id(self):
        data = trace_bytes([]) + varint(99) + varint(0)
        with self.assertRaises(gt.TraceError):
            gt.parse(data)

    def test_load_reads_gzip_and_plain(self):
        with tempfile.TemporaryDirectory() as d:
            data = trace_bytes([("BindTexture", [1, 2])])
            (Path(d) / "a.gltrace").write_bytes(data)
            (Path(d) / "b.gltrace.gz").write_bytes(gzip.compress(data))
            self.assertEqual(gt.load(Path(d) / "a.gltrace").records, gt.load(Path(d) / "b.gltrace.gz").records)
            self.assertEqual(gt.scenes_in(d), ["a", "b"])
            self.assertEqual(gt.find_file(d, "b").name, "b.gltrace.gz")
            self.assertIsNone(gt.find_file(d, "c"))


class Decode(unittest.TestCase):
    def test_frames_split_at_marks_and_the_tail_is_a_frame(self):
        fr = gt.decode(trace([("Color4f", [0, 0, 0, 0]), None, ("Color4f", [1, 0, 0, 0]), ("Color4f", [2, 0, 0, 0]), None, ("Color4f", [3, 0, 0, 0])]))
        self.assertEqual([len(f) for f in fr], [1, 2, 1])

    def test_no_empty_tail_frame_after_the_last_mark(self):
        fr = gt.decode(trace([("Color4f", [0, 0, 0, 0]), None]))
        self.assertEqual(len(fr), 1)

    def test_texture_names_are_renumbered_by_first_appearance(self):
        a = gt.decode(trace([("GenTextures", [2, 0, 100, 101]), ("BindTexture", [0xDE1, 101]), ("BindTexture", [0xDE1, 100])]))
        b = gt.decode(trace([("GenTextures", [2, 0, 5, 9]), ("BindTexture", [0xDE1, 9]), ("BindTexture", [0xDE1, 5])]))
        self.assertEqual(a, b)
        self.assertEqual(a[0][1][1], (0xDE1, 2))
        self.assertEqual(a[0][2][1], (0xDE1, 1))

    def test_zero_is_never_renumbered(self):
        fr = gt.decode(trace([("BindTexture", [0xDE1, 0]), ("BindTexture", [0xDE1, 55])]))
        self.assertEqual([c[1][1] for c in fr[0]], [0, 1])

    def test_different_bindings_stay_different(self):
        a = gt.decode(trace([("GenTextures", [2, 0, 1, 2]), ("BindTexture", [0xDE1, 1])]))
        b = gt.decode(trace([("GenTextures", [2, 0, 1, 2]), ("BindTexture", [0xDE1, 2])]))
        self.assertNotEqual(a, b)

    def test_a_deleted_name_that_is_reused_is_a_new_object(self):
        fr = gt.decode(trace([("GenTextures", [1, 0, 7]), ("BindTexture", [0xDE1, 7]), ("DeleteTextures", [1, 0, 7]),
                              ("GenTextures", [1, 0, 7]), ("BindTexture", [0xDE1, 7])]))
        self.assertEqual(fr[0][1][1][1], 1)
        self.assertEqual(fr[0][4][1][1], 2)

    def test_list_ranges_follow_gen_lists(self):
        recs = [("GenLists", [3, 40]), ("NewList", [41, 0x1300]), ("CallList", [42]), ("CallLists", [2, 0x1405, 0, 42, 40]),
                ("DeleteLists", [40, 3])]
        a = gt.decode(trace(recs))[0]
        b = gt.decode(trace([("GenLists", [3, 900]), ("NewList", [901, 0x1300]), ("CallList", [902]),
                             ("CallLists", [2, 0x1405, 0, 902, 900]), ("DeleteLists", [900, 3])]))[0]
        self.assertEqual(a, b)
        self.assertEqual(a[0][2], 1)
        self.assertEqual(a[1][1][0], 2)
        self.assertEqual(a[3][3], (3, 1))

    def test_return_value_and_post_words_split(self):
        c = gt.decode(trace([("IsEnabled", [0xDE1, 1]), ("GetFloatv", [0xBA6, 0, 5, 6])]))[0]
        self.assertEqual(c[0], ("IsEnabled", (0xDE1,), 1, ()))
        self.assertEqual(c[1], ("GetFloatv", (0xBA6, 0), None, (5, 6)))


class Printing(unittest.TestCase):
    def test_floats_enums_and_names(self):
        fr = gt.decode(trace([("Color4f", [f32(1.0), f32(0.5), f32(0.25), f32(1.0)]), ("GenTextures", [1, 0, 33]), ("BindTexture", [0xDE1, 33])]))[0]
        self.assertEqual(gt.fmt_call(fr[0]), "Color4f(1, 0.5, 0.25, 1)")
        self.assertEqual(gt.fmt_call(fr[1]), "GenTextures(1, ptr:0) [#1]")
        self.assertEqual(gt.fmt_call(fr[2]), "BindTexture(TEXTURE_2D, tex#1)")

    def test_float_out_values_and_returns(self):
        fr = gt.decode(trace([("GetFloatv", [0xBA6, 0, f32(2.5)]), ("IsEnabled", [0xDE1, 0])]))[0]
        self.assertEqual(gt.fmt_call(fr[0]), "GetFloatv(MODELVIEW_MATRIX, ptr:0) [2.5]")
        self.assertEqual(gt.fmt_call(fr[1]), "IsEnabled(TEXTURE_2D) = 0")

    def test_negative_ints(self):
        fr = gt.decode(trace([("TexImage2D", [0xDE1, 0, 0x1908, 16, 0xFFFFFFFF, 0, 0x1908, 0x1401, 0])]))[0]
        self.assertIn("-1", gt.fmt_call(fr[0]))


class Diff(unittest.TestCase):
    def two(self, ra, rb, ma=META, mb=META):
        return gt.diff_traces("s", trace(ra, ma), trace(rb, mb))

    def test_identical(self):
        recs = [("Color4f", [1, 2, 3, 4]), None, ("BindTexture", [0xDE1, 3])]
        ok, lines = self.two(recs, recs)
        self.assertTrue(ok)
        self.assertEqual(lines, ["s: identical (2 frames, 2 calls)"])

    def test_one_argument_differs_names_the_call_with_context(self):
        base = [("Color4f", [i, 0, 0, 0]) for i in range(30)]
        a = base + [("Color4f", [f32(1.0), 0, 0, 0])]
        b = base + [("Color4f", [f32(0.5), 0, 0, 0])]
        ok, lines = self.two(a, b)
        self.assertFalse(ok)
        self.assertIn("DIFFERENT at frame 0 (A) / 0 (B), call 30", lines[0])
        self.assertEqual(len([ln for ln in lines if ln.startswith("    ") and " A " not in ln and " B " not in ln]), 10)
        self.assertTrue(any(" A Color4f(1, 0, 0, 0)" in ln for ln in lines))
        self.assertTrue(any(" B Color4f(0.5, 0, 0, 0)" in ln for ln in lines))

    def test_a_missing_call_at_the_end_of_a_frame(self):
        ok, lines = self.two([("Color4f", [1, 0, 0, 0]), ("Color4f", [2, 0, 0, 0])], [("Color4f", [1, 0, 0, 0])])
        self.assertFalse(ok)
        self.assertTrue(any("B (frame ends)" in ln for ln in lines))

    def frames(self, n):
        """n distinct frames."""
        out = []
        for i in range(n):
            out += [("Color4f", [i, 0, 0, 0]), None]
        return out

    def test_a_run_that_stops_a_frame_earlier_is_the_same_progression(self):
        ok, lines = self.two(self.frames(3), self.frames(4))
        self.assertTrue(ok)
        self.assertIn("0 transitional run(s) and 1 frame(s) at the end", lines[0])
        self.assertTrue(self.two(self.frames(4), self.frames(3))[0])

    def seq(self, spec):
        """spec: [(value, repeats)] -> records of those frames."""
        out = []
        for v, n in spec:
            for _ in range(n):
                out += [("Color4f", [v, 0, 0, 0]), None]
        return out

    def test_a_short_transitional_run_that_one_run_skipped_is_fine(self):
        a = self.seq([(1, 1), (2, 4), (3, 20), (4, 1)])
        b = self.seq([(1, 1), (3, 30), (4, 1)])
        ok, lines = self.two(a, b)
        self.assertTrue(ok)
        self.assertIn("1 transitional run(s) and 0 frame(s) at the end", lines[0])
        self.assertTrue(self.two(b, a)[0])

    def test_a_long_run_cannot_be_skipped(self):
        a = self.seq([(1, 1), (2, gt.SHORT_RUN + 1), (3, 20)])
        b = self.seq([(1, 1), (3, 30)])
        self.assertFalse(self.two(a, b)[0])

    def test_a_replaced_frame_is_not_a_skipped_one(self):
        a = self.seq([(1, 1), (2, 1), (3, 5)])
        b = self.seq([(1, 1), (9, 1), (3, 5)])
        self.assertFalse(self.two(a, b)[0])
        # even when the other run also has an extra frame somewhere else
        c = self.seq([(1, 1), (9, 1), (3, 5), (4, 1)])
        self.assertFalse(self.two(a, c)[0])

    def test_too_many_skipped_runs_differ(self):
        a = self.seq([(i, 1) for i in range(1, 12)])
        b = self.seq([(1, 1), (11, 1)])
        self.assertFalse(self.two(a, b)[0])
        c = self.seq([(1, 1)] + [(i, 1) for i in range(2, 2 + gt.TAIL_SLACK)] + [(99, 1)])
        d = self.seq([(1, 1), (99, 1)])
        self.assertTrue(self.two(c, d)[0])
        e = self.seq([(1, 1)] + [(i, 1) for i in range(2, 3 + gt.TAIL_SLACK)] + [(99, 1)])
        self.assertFalse(self.two(e, d)[0])

    def test_skips_and_the_tail_share_the_slack(self):
        a = self.seq([(1, 1), (2, 1), (3, 1), (4, 1), (5, 1), (6, 1)])
        b = self.seq([(1, 1), (3, 1), (4, 1)])
        # 1 skipped + 2 at the end = 3: fine; 1 + 3 = 4 fine; 1 + 4 is not
        self.assertTrue(self.two(a, b)[0])
        a2 = self.seq([(1, 1), (2, 1), (3, 1), (4, 1), (5, 1), (6, 1), (7, 1)])
        self.assertTrue(self.two(a2, b)[0])
        a3 = self.seq([(1, 1), (2, 1), (3, 1), (4, 1), (5, 1), (6, 1), (7, 1), (8, 1)])
        self.assertFalse(self.two(a3, b)[0])

    def test_the_screenshot_is_compared_when_only_a_transitional_run_differs(self):
        a = self.seq([(1, 1), (2, 3), (3, 5)])
        b = self.seq([(1, 1), (3, 5)])
        ok, _ = self.two([*a, *self.shot(1)], [*b, *self.shot(2)])
        self.assertFalse(ok)

    def test_a_run_that_stops_far_earlier_differs(self):
        ok, lines = self.two(self.frames(3), self.frames(3 + gt.TAIL_SLACK + 1))
        self.assertFalse(ok)
        self.assertIn("frame 3", lines[0])

    def test_a_different_frame_inside_the_common_part_differs_whatever_the_lengths(self):
        a = self.frames(5)
        b = self.frames(6)
        b[2 * 2] = ("Color4f", [99, 0, 0, 0])
        self.assertFalse(self.two(a, b)[0])

    def test_equal_length_runs_still_compare_the_screenshot(self):
        f = ("Color4f", [1, 0, 0, 0])
        ok, _ = self.two([*self.frames(2), f, *self.shot(5)], [*self.frames(2), f, *self.shot(6)])
        self.assertFalse(ok)

    def test_a_volatile_scene_ignores_the_read_back_hash_only(self):
        f = ("Color4f", [1, 0, 0, 0])
        ok, lines = gt.diff_traces("book_gui_tip", trace([f, *self.shot(5)]), trace([f, *self.shot(6)]))
        self.assertTrue(ok)
        self.assertIn("pixels are not compared", lines[0])
        ok, _ = gt.diff_traces("book_gui_tip", trace([f, *self.shot(5)]), trace([f]))
        self.assertFalse(ok)

    def test_repeats_of_an_identical_frame_are_collapsed(self):
        f = ("Color4f", [1, 0, 0, 0])
        g = ("Color4f", [2, 0, 0, 0])
        ok, lines = self.two([f, None, f, None, g], [f, None, f, None, f, None, f, None, g])
        self.assertTrue(ok)
        self.assertIn("the number of repeats differs: A 3 frames, B 5", lines[0])

    def test_strict_counts_the_repeats(self):
        f = ("Color4f", [1, 0, 0, 0])
        ok, _ = gt.diff_traces("s", trace([f, None, f]), trace([f, None, f, None, f]), strict=True)
        self.assertFalse(ok)

    def shot(self, h):
        return [("PixelStorei", [0xD05, 1]), ("ReadPixels", [0, 0, 8, 8, 0x1907, 0x1401, 0, h])]

    def test_the_screenshot_may_follow_the_steady_frame_at_once_or_after_a_repeat(self):
        f = ("Color4f", [1, 0, 0, 0])
        g = ("Color4f", [2, 0, 0, 0])
        ok, _ = self.two([g, None, f, *self.shot(5)], [g, None, f, None, f, None, f, *self.shot(5)])
        self.assertTrue(ok)

    def test_a_different_screenshot_hash_fails_with_identical_frames(self):
        f = ("Color4f", [1, 0, 0, 0])
        ok, lines = self.two([f, *self.shot(5)], [f, *self.shot(6)])
        self.assertFalse(ok)
        self.assertIn("screenshot read-back", lines[0])
        self.assertTrue(any("ReadPixels" in ln for ln in lines))

    def test_a_missing_screenshot_fails(self):
        f = ("Color4f", [1, 0, 0, 0])
        ok, _ = self.two([f, *self.shot(5)], [f])
        self.assertFalse(ok)

    def test_collapse(self):
        self.assertEqual(gt.collapse([[1], [1], [2], [1], [1], [1]]), ([[1], [2], [1]], [0, 2, 3], [2, 1, 3]))
        self.assertEqual(gt.collapse([]), ([], [], []))

    def test_a_call_moved_across_a_frame_mark_differs(self):
        ok, _ = self.two([("Color4f", [1, 0, 0, 0]), None, ("Color4f", [2, 0, 0, 0])], [None, ("Color4f", [1, 0, 0, 0]), ("Color4f", [2, 0, 0, 0])])
        self.assertFalse(ok)

    def test_different_drivers_are_refused_even_when_the_calls_match(self):
        recs = [("Color4f", [1, 2, 3, 4])]
        ok, lines = self.two(recs, recs, mb={**META, "renderer": "other"})
        self.assertFalse(ok)
        self.assertIn("different drivers", lines[0])
        self.assertIn("renderer", lines[0])

    def test_allocation_noise_alone_does_not_fail(self):
        ok, _ = self.two([("GenTextures", [1, 0, 3]), ("BindTexture", [0xDE1, 3])], [("GenTextures", [1, 0, 17]), ("BindTexture", [0xDE1, 17])])
        self.assertTrue(ok)

    def test_first_difference_helper(self):
        self.assertIsNone(gt.first_difference([[1, 2]], [[1, 2]]))
        self.assertEqual(gt.first_difference([[1, 2], [3]], [[1, 2], [4]]), (1, 0))
        self.assertEqual(gt.first_difference([[1, 2]], [[1, 2], []]), (1, 0))


class Lists(unittest.TestCase):
    """The terrain is meshed on a wall-clock budget: lists are compared by content, not by name or by how many exist yet."""

    def two(self, ra, rb, name="s"):
        return gt.diff_traces(name, trace(ra), trace(rb))

    def define(self, base, mode, *colors):
        return [("NewList", [base, mode]), *[("Color4f", [c, 0, 0, 0]) for c in colors], ("EndList", [])]

    def test_same_content_under_other_names_and_other_order_is_identical(self):
        a = [("GenLists", [2, 10]), *self.define(10, 0x1300, 1), *self.define(11, 0x1300, 2), ("CallLists", [2, 0x1405, 0, 10, 11])]
        b = [("GenLists", [2, 500]), *self.define(501, 0x1300, 2), *self.define(500, 0x1300, 1), ("CallLists", [2, 0x1405, 0, 500, 501])]
        ok, _ = self.two(a, b)
        self.assertTrue(ok)

    def test_different_content_in_a_called_list_differs(self):
        a = [("GenLists", [1, 10]), *self.define(10, 0x1300, 1), ("CallList", [10])]
        b = [("GenLists", [1, 10]), *self.define(10, 0x1300, 2), ("CallList", [10])]
        ok, _ = self.two(a, b)
        self.assertFalse(ok)

    def test_a_different_order_of_the_called_lists_differs(self):
        a = [("GenLists", [2, 10]), *self.define(10, 0x1300, 1), *self.define(11, 0x1300, 2), ("CallLists", [2, 0x1405, 0, 10, 11])]
        b = [("GenLists", [2, 10]), *self.define(10, 0x1300, 1), *self.define(11, 0x1300, 2), ("CallLists", [2, 0x1405, 0, 11, 10])]
        ok, _ = self.two(a, b)
        self.assertFalse(ok)

    def test_empty_and_unmade_lists_are_no_ops(self):
        a = [("GenLists", [3, 10]), *self.define(10, 0x1300, 1), ("CallLists", [3, 0x1405, 0, 10, 11, 12])]
        b = [("GenLists", [3, 10]), *self.define(10, 0x1300, 1), *self.define(11, 0x1300), ("CallLists", [2, 0x1405, 0, 10, 11])]
        ok, _ = self.two(a, b)
        self.assertTrue(ok)

    def test_the_compile_spans_themselves_are_not_compared(self):
        # a list compiled once or twice (the same content), and an uncalled one: no difference in what is drawn
        a = [("GenLists", [1, 10]), *self.define(10, 0x1300, 1), ("CallList", [10])]
        b = [("GenLists", [2, 10]), *self.define(11, 0x1300, 9, 9), *self.define(10, 0x1300, 1), *self.define(10, 0x1300, 1), ("CallList", [10])]
        ok, _ = self.two(a, b)
        self.assertTrue(ok)

    def test_a_list_compiled_and_executed_draws_in_place(self):
        a = [("GenLists", [1, 10]), *self.define(10, 0x1301, 1)]
        b = [("GenLists", [1, 10]), *self.define(10, 0x1301, 2)]
        ok, _ = self.two(a, b)
        self.assertFalse(ok)

    def test_a_redefined_list_calls_its_new_content(self):
        a = [("GenLists", [1, 10]), *self.define(10, 0x1300, 1), *self.define(10, 0x1300, 2), ("CallList", [10])]
        b = [("GenLists", [1, 10]), *self.define(10, 0x1300, 2), ("CallList", [10])]
        ok, _ = self.two(a, b)
        self.assertTrue(ok)

    def test_strict_compares_the_streams_as_they_are(self):
        a = [("GenLists", [1, 10]), *self.define(10, 0x1300, 1), ("CallList", [10])]
        b = [("GenLists", [2, 10]), *self.define(11, 0x1300, 9), *self.define(10, 0x1300, 1), ("CallList", [10])]
        ok, _ = gt.diff_traces("s", trace(a), trace(b), strict=True)
        self.assertFalse(ok)

    def test_volatile_scene_ignores_texture_coordinates_only(self):
        a = [("TexCoord2f", [f32(0.5), f32(0.5)]), ("Color4f", [1, 0, 0, 0])]
        b = [("TexCoord2f", [f32(0.6), f32(0.5)]), ("Color4f", [1, 0, 0, 0])]
        self.assertFalse(self.two(a, b)[0])
        ok, lines = self.two(a, b, "book_gui_tip")
        self.assertTrue(ok)
        self.assertIn("not compared", lines[0])
        c = [("TexCoord2f", [f32(0.5), f32(0.5)]), ("Color4f", [2, 0, 0, 0])]
        self.assertFalse(self.two(a, c, "book_gui_tip")[0])


class Verdict(unittest.TestCase):
    def test_summary_lines(self):
        self.assertEqual(gt.summary([("a", True), ("b", True)]), ("GLTRACE OK 2/2", 0))
        self.assertEqual(gt.summary([("a", True), ("b", False), ("c", False)]), ("GLTRACE FAILED 2 of 3: b, c", 1))
        self.assertEqual(gt.summary([]), ("GLTRACE FAILED 0 of 0: no scenes", 1))

    def write(self, d, name, recs, meta=META):
        (Path(d) / f"{name}.gltrace.gz").write_bytes(gzip.compress(trace_bytes(recs, meta)))

    def run_cmd(self, fn, args):
        buf = io.StringIO()
        with contextlib.redirect_stdout(buf):
            rc = fn(args)
        return rc, buf.getvalue()

    def test_cmd_diff_exit_codes_and_last_line(self):
        with tempfile.TemporaryDirectory() as ta, tempfile.TemporaryDirectory() as tb:
            for d in (ta, tb):
                self.write(d, "one", [("Color4f", [1, 2, 3, 4])])
            self.write(ta, "two", [("Color4f", [1, 2, 3, 4])])
            self.write(tb, "two", [("Color4f", [9, 2, 3, 4])])
            rc, out = self.run_cmd(gt.cmd_diff, [ta, tb])
            self.assertEqual(rc, 1)
            self.assertEqual(out.strip().splitlines()[-1], "GLTRACE FAILED 1 of 2: two")
            rc, out = self.run_cmd(gt.cmd_diff, [ta, tb, "one"])
            self.assertEqual((rc, out.strip().splitlines()[-1]), (0, "GLTRACE OK 1/1"))

    def test_a_scene_missing_on_one_side_fails(self):
        with tempfile.TemporaryDirectory() as ta, tempfile.TemporaryDirectory() as tb:
            self.write(ta, "only_a", [("Color4f", [1, 2, 3, 4])])
            rc, out = self.run_cmd(gt.cmd_diff, [ta, tb])
            self.assertEqual(rc, 1)
            self.assertIn("no recording in B", out)

    def test_a_corrupt_file_fails_that_scene_only(self):
        with tempfile.TemporaryDirectory() as ta, tempfile.TemporaryDirectory() as tb:
            for d in (ta, tb):
                self.write(d, "good", [("Color4f", [1, 2, 3, 4])])
            self.write(ta, "bad", [("Color4f", [1, 2, 3, 4])])
            (Path(tb) / "bad.gltrace").write_bytes(b"garbage")
            rc, out = self.run_cmd(gt.cmd_diff, [ta, tb])
            self.assertEqual((rc, out.strip().splitlines()[-1]), (1, "GLTRACE FAILED 1 of 2: bad"))

    def test_stats(self):
        with tempfile.TemporaryDirectory() as d:
            self.write(d, "s1", [("Color4f", [1, 2, 3, 4]), None, ("Color4f", [1, 2, 3, 4]), ("BindTexture", [0xDE1, 1])])
            rc, out = self.run_cmd(gt.cmd_stats, [d])
            self.assertEqual(rc, 0)
            self.assertIn("s1", out)
            self.assertIn("Color4f", out)
            self.assertIn("BindTexture", out)


class Scenes(unittest.TestCase):
    def test_default_scene_set_exists_and_is_unique(self):
        import screens
        self.assertEqual(len(gt.DEFAULT_SCENES), len(set(gt.DEFAULT_SCENES)))
        for n in gt.DEFAULT_SCENES:
            self.assertTrue((screens.SCENES / f"{n}.txt").exists(), n)


if __name__ == "__main__":
    unittest.main()
