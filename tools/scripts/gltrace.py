"""The GL call trace (slice S0 / VK2, docs/decisions/pending/s0-gl-trace.md): record the GL calls the Rust client makes for the
scenes of the screenshot oracle, and compare two recordings call by call.

    python -I tools/scripts/gltrace.py record --exe <mc-client> --out <dir> [--all | SCENE ...]
    python -I tools/scripts/gltrace.py diff [--strict] <dirA> <dirB> [SCENE ...]
    python -I tools/scripts/gltrace.py stats <dir> [SCENE ...]

`record` needs a client built with the cargo feature `gl-trace` (`cargo build --release -p client --features gl-trace`, or
`record --build`), prepares each scene as screens.py's `render_rust` does (the oracle capture's world, the scene's options) and
runs it with MC_GL_TRACE=<dir>/<scene>.gltrace; the file is gzipped afterwards. A scene the client cannot render is reported
and skipped. Without SCENE the default set (every subsystem, DEFAULT_SCENES) is recorded; `--all` records every scene.

`diff` prints per scene `identical` or the first differing call of the first differing frame with 10 calls of context, and ends
with `GLTRACE OK n/n` (exit 0) or `GLTRACE FAILED k of n: <names>` (exit 1). It refuses recordings of different drivers (the
vendor, renderer, version and extensions are in each file's header). GL names (textures, lists, framebuffers, queries) are
renumbered by first appearance here, not when recording, so allocation noise cannot fail a diff. The scenes wait for a wall-clock
time, so two runs of one build draw the same frames a different number of times in a row: consecutive identical frames are
compared as one, and the display lists are compared by content (the terrain is meshed on a wall-clock budget, so its progress
differs between runs; `canonical`). `--strict`: frame for frame, lists by name.

`stats` prints the calls per frame: the total (mean and the last frame, the one of the screenshot) per scene, and the calls per
function per frame summed over the scenes' last frames.

File format: crates/render-gl/src/trace.rs.
"""
import gzip
import hashlib
import json
import os
import struct
import subprocess
import sys
from collections import Counter
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))

MAGIC = b"GLTRACE1\n"
SUFFIXES = (".gltrace.gz", ".gltrace")
CONTEXT = 10
# The screenshot is taken at a wall-clock-dependent point of a deterministic progression (the visible terrain lists of the `rain`
# scene shrink by about 50 a frame at the end, one run stops a frame or two before the other; a transitional state of 4 frames
# of `hud_hotbar` is drawn in some runs and skipped in others): the sequences of distinct frames must agree, and may differ by
# this many distinct frames in all.
TAIL_SLACK = 4
# a run of this many repeats or fewer may be absent from the other trace (see `align`)
SHORT_RUN = 6

# the scene set of the brief: every subsystem
DEFAULT_SCENES = (
    "hud_hotbar inv_items_atlas inv_creative_tab ench_gui_15 book_gui_tip sign_edit chest_open explore forest plains night "
    "sunset rain water view_water nv_day blind_10 occl_open occl_zoo ents_hostile ents_passive ents_glint ents_horses "
    "ents_players ents_names ents_paintings ents_end ents_nether carts_pose ride_f5_horse hand_sword hand_bow_pull2 hand_eat "
    "skull_walls part_explode part_potion crack_cake outline_stairs portal_overlay tnt_cave"
).split()

# GL names that the decoder renumbers: argument index -> class, and the classes of the words after the return value
NAME_ARGS = {
    "BindTexture": {1: "tex"}, "CallList": {0: "list"}, "NewList": {0: "list"}, "BindFramebufferEXT": {1: "fbo"},
    "BindRenderbufferEXT": {1: "rbo"}, "FramebufferRenderbufferEXT": {3: "rbo"}, "BeginQuery": {1: "query"},
    "GetQueryObjectiv": {0: "query"}, "GetQueryObjectui64v": {0: "query"}, "QueryCounter": {0: "query"},
}
GEN_POST = {"GenTextures": "tex", "GenQueries": "query", "GenFramebuffersEXT": "fbo", "GenRenderbuffersEXT": "rbo"}
USE_POST = {"DeleteTextures": "tex", "CallLists": "list"}
FREE_POST = {"DeleteTextures"}
HASH_POST = {"ReadPixels", "GetString"}
FLOAT_POST = {"GetFloatv", "GetLightfv", "GetMaterialfv"}

# Scenes whose picture depends on the wall clock (the enchantment glint scrolls with Minecraft.getTime % 3000, as in the original;
# the scene file masks that box): the texture coordinates are left out of the comparison, so the glint's u offset cannot fail it.
VOLATILE_SCENES = {"book_gui_tip": ("TexCoord2f", "TexCoord2d", "MultiTexCoord2f")}

# a few enum names for the printout (everything else is hex)
ENUMS = {
    0x0DE1: "TEXTURE_2D", 0x0BE2: "BLEND", 0x0B50: "LIGHTING", 0x0BC0: "ALPHA_TEST", 0x0B44: "CULL_FACE", 0x0B71: "DEPTH_TEST",
    0x0B60: "FOG", 0x0BA1: "NORMALIZE", 0x803A: "RESCALE_NORMAL", 0x0B57: "COLOR_MATERIAL", 0x1700: "MODELVIEW", 0x1701: "PROJECTION",
    0x1702: "TEXTURE", 0x0000: "ZERO/POINTS", 0x0001: "ONE/LINES", 0x0004: "TRIANGLES", 0x0005: "TRIANGLE_STRIP", 0x0007: "QUADS",
    0x0302: "SRC_ALPHA", 0x0303: "ONE_MINUS_SRC_ALPHA", 0x0207: "ALWAYS", 0x0203: "LEQUAL", 0x0201: "LESS", 0x0202: "EQUAL",
    0x84C0: "TEXTURE0", 0x84C1: "TEXTURE1", 0x1406: "FLOAT", 0x1401: "UNSIGNED_BYTE", 0x1400: "BYTE", 0x1402: "SHORT",
    0x1405: "UNSIGNED_INT", 0x8074: "VERTEX_ARRAY", 0x8075: "NORMAL_ARRAY", 0x8076: "COLOR_ARRAY", 0x8078: "TEXTURE_COORD_ARRAY",
    0x1908: "RGBA", 0x1907: "RGB", 0x80E1: "BGRA", 0x2600: "NEAREST", 0x2601: "LINEAR", 0x2800: "TEXTURE_MAG_FILTER",
    0x2801: "TEXTURE_MIN_FILTER", 0x2802: "TEXTURE_WRAP_S", 0x2803: "TEXTURE_WRAP_T", 0x2901: "REPEAT", 0x1D00: "FLAT", 0x1D01: "SMOOTH",
    0x4000: "COLOR_BUFFER_BIT", 0x0100: "DEPTH_BUFFER_BIT", 0x1101: "DONT_CARE", 0x1300: "COMPILE", 0x1301: "COMPILE_AND_EXECUTE",
    0x0405: "BACK", 0x0404: "FRONT", 0x0B03: "CURRENT_TEXTURE_COORDS", 0x0BA6: "MODELVIEW_MATRIX", 0x0BA7: "PROJECTION_MATRIX",
}


# ---------------------------------------------------------------- reading a trace file
class TraceError(Exception):
    pass


class Trace:
    """meta: header key -> text; funcs: [(name, kinds)] (function id = index + 1); records: [(function id, [words])], id 0 = frame mark."""

    def __init__(self, meta, funcs, records):
        self.meta, self.funcs, self.records = meta, funcs, records


def _varint(buf, pos):
    shift = 0
    v = 0
    while True:
        b = buf[pos]
        pos += 1
        v |= (b & 0x7F) << shift
        if b < 0x80:
            return v, pos
        shift += 7


def parse(data):
    """Parses the bytes of a trace file (not gzipped)."""
    if not data.startswith(MAGIC):
        raise TraceError("not a GL trace (bad magic)")
    pos = len(MAGIC)
    try:
        def text():
            nonlocal pos
            n, pos = _varint(data, pos)
            s = data[pos:pos + n].decode("utf-8", "replace")
            pos += n
            return s

        meta = {}
        n, pos = _varint(data, pos)
        for _ in range(n):
            k = text()
            meta[k] = text()
        n, pos = _varint(data, pos)
        funcs = []
        for _ in range(n):
            name = text()
            funcs.append((name, text()))
        records = []
        end = len(data)
        while pos < end:
            fid, pos = _varint(data, pos)
            nw, pos = _varint(data, pos)
            words = []
            for _ in range(nw):
                v = 0
                shift = 0
                while True:
                    b = data[pos]
                    pos += 1
                    v |= (b & 0x7F) << shift
                    if b < 0x80:
                        break
                    shift += 7
                words.append(v)
            if fid > len(funcs):
                raise TraceError(f"record {len(records)}: function id {fid} is not in the table")
            records.append((fid, words))
    except IndexError:
        raise TraceError("truncated trace (the recording ended inside a record)") from None
    return Trace(meta, funcs, records)


def find_file(d, name):
    for suf in SUFFIXES:
        p = Path(d) / (name + suf)
        if p.exists():
            return p
    return None


def load(path):
    path = Path(path)
    data = path.read_bytes()
    if data[:2] == b"\x1f\x8b":
        data = gzip.decompress(data)
    return parse(data)


# ---------------------------------------------------------------- decoding: renumbering and frames
class Namer:
    """Renumbers GL names by first appearance (generation counts as an appearance; a deleted name is forgotten so a reused one is new)."""

    def __init__(self):
        self.maps = {}
        self.next = {}

    def fresh(self, cls, v):
        if v == 0:
            return 0
        n = self.next.get(cls, 0) + 1
        self.next[cls] = n
        self.maps.setdefault(cls, {})[v] = n
        return n

    def use(self, cls, v):
        if v == 0:
            return 0
        m = self.maps.setdefault(cls, {})
        return m[v] if v in m else self.fresh(cls, v)

    def free(self, cls, v):
        self.maps.get(cls, {}).pop(v, None)


def signed32(v):
    return v - (1 << 32) if v & 0x80000000 else v


def decode(trace):
    """The calls as tuples `(name, args, ret, post)` with renumbered GL names, split into frames (a frame mark ends a frame; the
    records after the last mark, the screenshot's frame, are a frame too)."""
    nm = Namer()
    frames, cur = [], []
    funcs = trace.funcs
    _remember_kinds(trace)
    for fid, words in trace.records:
        if fid == 0:
            frames.append(cur)
            cur = []
            continue
        name, kinds = funcs[fid - 1]
        np_ = kinds.index(">")
        args = list(words[:np_])
        rest = words[np_:]
        ret = None
        if kinds[-1] != "v" and kinds[-1] != "p":
            ret, rest = (rest[0] if rest else None), rest[1:]
        post = list(rest)
        for i, cls in NAME_ARGS.get(name, {}).items():
            if i < len(args):
                args[i] = nm.use(cls, args[i])
        if name in GEN_POST:
            post = [nm.fresh(GEN_POST[name], v) for v in post]
        elif name in USE_POST:
            cls = USE_POST[name]
            mapped = [nm.use(cls, v) for v in post]
            if name in FREE_POST:
                for v in post:
                    nm.free(cls, v)
            post = mapped
        elif name == "GenLists":
            n = signed32(args[0]) if args else 0
            if ret:
                first = nm.fresh("list", ret)
                for i in range(1, n):
                    nm.fresh("list", ret + i)
                ret = first
        elif name == "DeleteLists" and len(args) == 2:
            first, n = args[0], signed32(args[1])
            for i in range(1, n):
                nm.use("list", first + i)
            args[0] = nm.use("list", first)
            for i in range(n):
                nm.free("list", first + i)
        cur_call = (name, tuple(args), ret, tuple(post))
        cur.append(cur_call)
    if cur:
        frames.append(cur)
    return frames


# ---------------------------------------------------------------- printing
def _f32(bits):
    return struct.unpack("<f", struct.pack("<I", bits & 0xFFFFFFFF))[0]


def _f64(bits):
    return struct.unpack("<d", struct.pack("<Q", bits & 0xFFFFFFFFFFFFFFFF))[0]


def _arg_text(name, idx, kind, v):
    cls = NAME_ARGS.get(name, {}).get(idx)
    if cls:
        return f"{cls}#{v}"
    if kind == "f":
        return f"{_f32(v):.9g}"
    if kind == "d":
        return f"{_f64(v):.17g}"
    if kind == "e":
        return ENUMS.get(v, f"0x{v:04x}")
    if kind == "i":
        return str(signed32(v))
    if kind == "p":
        return f"ptr:{v:x}" if v else "ptr:0"
    if kind == "B":
        return str(v - 256 if v >= 128 else v)
    if kind == "s":
        return str(v - 65536 if v >= 32768 else v)
    return str(v)


def fmt_call(call):
    """`Name(args) = ret [post words]`; floats are shown as numbers (a trailing `(0x...)` is not needed: the compare is on the bits)."""
    name, args, ret, post = call
    kinds = _KINDS.get(name, "")
    parts = [v if v == "~" else _arg_text(name, i, kinds[i] if i < len(kinds) else "u", v) for i, v in enumerate(args)]
    s = f"{name}({', '.join(parts)})"
    if ret is not None:
        k = kinds[-1] if kinds else "u"
        s += f" = {ret:#x}" if k == "e" else f" = {ret}"
    if post:
        if name in HASH_POST:
            body = ", ".join(f"{v:#x}" for v in post)
        elif name in GEN_POST or name in USE_POST:
            body = ", ".join(f"#{v}" for v in post[:12]) + (f", ... ({len(post)} names)" if len(post) > 12 else "")
        else:
            shown = [f"{_f32(v):.9g}" if name in FLOAT_POST else str(v) for v in post[:20]]
            body = ", ".join(shown) + (f", ... ({len(post)} words)" if len(post) > 20 else "")
        s += f" [{body}]"
    return s


_KINDS = {}


def _remember_kinds(trace):
    for name, kinds in trace.funcs:
        _KINDS[name] = kinds


# ---------------------------------------------------------------- diff
DRIVER_KEYS = ("vendor", "renderer", "version", "extensions")


def driver_mismatch(ma, mb):
    return [k for k in DRIVER_KEYS if ma.get(k) != mb.get(k)]


def first_difference(fa, fb):
    """(frame index, call index) of the first difference between two lists of frames, or None when identical."""
    for i in range(min(len(fa), len(fb))):
        a, b = fa[i], fb[i]
        if a == b:
            continue
        for j in range(min(len(a), len(b))):
            if a[j] != b[j]:
                return i, j
        return i, min(len(a), len(b))
    if len(fa) != len(fb):
        return min(len(fa), len(fb)), 0
    return None


COMPILE = 0x1300


def _content_hash(calls):
    return hashlib.md5(repr(calls).encode()).hexdigest()[:12]


def canonical(frames):
    """The frames as the pictures they draw, independent of how far the meshing had come: the display lists are named by the hash
    of their content, the compile spans (`NewList` .. `EndList`) and the list bookkeeping (`GenLists`, `DeleteLists`) are cut out,
    a `CallList(s)` becomes the sequence of content hashes it runs, and an empty or undefined list (a no-op) is dropped.

    The terrain is meshed on a wall-clock budget, so which sections have a list yet, and how many empty ones are called, differs
    between two runs of one build; what the lists contain and what is drawn does not."""
    content = {}
    out_frames = []
    span = None
    empty = _content_hash(())
    for frame in frames:
        out = []
        for c in frame:
            name = c[0]
            if span is not None:
                if name == "EndList":
                    content[span[0]] = _content_hash(tuple(span[1]))
                    span = None
                else:
                    span[1].append(c)
                    if span[2]:
                        out.append(c)
                continue
            if name == "NewList":
                span = (c[1][0], [], c[1][1] != COMPILE)
            elif name == "GenLists":
                pass
            elif name == "DeleteLists":
                for i in range(signed32(c[1][1])):
                    content.pop(c[1][0] + i, None)
            elif name == "CallList":
                h = content.get(c[1][0], empty)
                if h != empty:
                    out.append(("CallList", (), None, (h,)))
            elif name == "CallLists":
                hs = tuple(h for h in (content.get(i, empty) for i in c[3]) if h != empty)
                out.append(("CallLists", (), None, hs))
            else:
                out.append(c)
        out_frames.append(out)
    return out_frames


def neutralize(frames, names):
    """The calls named in `names` without their arguments (`~`)."""
    return [[(c[0], ("~",), None, ()) if c[0] in names else c for c in f] for f in frames]


def collapse(frames):
    """Consecutive identical frames as one: (the distinct frames in order, the index of the first frame of each run, the run lengths).

    The scenes wait for a wall-clock time (the game's tick count), so two runs of one build draw the same frames but a different
    number of times in a row (the S0 determinism run: the signatures of the frames are equal, only the repeats differ)."""
    out, first, runs = [], [], []
    for i, f in enumerate(frames):
        if out and out[-1] == f:
            runs[-1] += 1
        else:
            out.append(f)
            first.append(i)
            runs.append(1)
    return out, first, runs


def _same_shape(a, b):
    """The same calls with the read-back's hash left out."""
    strip = lambda cs: [(c[0], c[1], c[2], ()) for c in cs]  # noqa: E731
    return strip(a) == strip(b)


def split_screenshot(frames):
    """The frames with the screenshot read-back cut off the last one: (frames, the cut calls). The read-back is the last
    `ReadPixels` of the trace and the `PixelStorei` before it. Without it the last frame is a frame like the others, so a run
    that took the screenshot at once and one that drew the same frame once more first still compare equal."""
    if frames and frames[-1] and frames[-1][-1][0] == "ReadPixels":
        last = frames[-1]
        n = 2 if len(last) >= 2 and last[-2][0] == "PixelStorei" else 1
        return frames[:-1] + [last[:-n]], last[-n:]
    return frames, []


def align(ca, ra, cb, rb):
    """Whether two sequences of distinct frames (with the repeat count of each) are the same progression.

    Equal frame for frame, except that the longer one may have up to TAIL_SLACK more distinct frames in all: runs of at most
    SHORT_RUN repeats that the other did not draw (a transitional state the wall clock skipped) and frames after the shorter
    one's end (it stopped earlier). A frame that is in both but different never matches.
    Returns None when they match, else `(a_is_longer, i, j)`: the first frame that has no counterpart (index in the longer,
    index in the shorter), and `skipped`/`tail` of a match as a second value."""
    a_longer = len(ca) >= len(cb)
    if not a_longer:
        ca, ra, cb, rb = cb, rb, ca, ra
    i = j = skipped = 0
    while i < len(ca) and j < len(cb):
        if ca[i] == cb[j]:
            i += 1
            j += 1
        elif ra[i] <= SHORT_RUN and len(ca) - i > len(cb) - j and skipped < TAIL_SLACK:
            i += 1
            skipped += 1
        else:
            return (a_longer, i, j), None
    tail = len(ca) - i
    if j < len(cb) or skipped + tail > TAIL_SLACK:
        return (a_longer, i, j), None
    return None, (skipped, tail)


def diff_traces(name, ta, tb, strict=False):
    """(ok, text lines) for one scene. The frames are compared as `align` does (`strict`: frame for frame, the lists by name, so
    the number of repeats and the meshing progress count too)."""
    bad = driver_mismatch(ta.meta, tb.meta)
    if bad:
        return False, [f"{name}: refusing to compare recordings of different drivers ({', '.join(bad)} differ: "
                       f"{ta.meta.get(bad[0])!r} vs {tb.meta.get(bad[0])!r})"]
    fa, fb = decode(ta), decode(tb)
    shot_a, shot_b = [], []
    if not strict:
        fa, fb = canonical(fa), canonical(fb)
        if name in VOLATILE_SCENES:
            fa, fb = neutralize(fa, VOLATILE_SCENES[name]), neutralize(fb, VOLATILE_SCENES[name])
        fa, shot_a = split_screenshot(fa)
        fb, shot_b = split_screenshot(fb)
    calls = sum(len(f) for f in fa) + len(shot_a)
    if strict:
        ca, ia, ra = fa, list(range(len(fa))), [1] * len(fa)
        cb, ib, rb = fb, list(range(len(fb))), [1] * len(fb)
        at = first_difference(ca, cb)
        info = None if at else (0, 0)
        miss = None
        if at is not None:
            i, j = at
            miss = (True, i, i)
            fi_a, fi_b = (ia[i] if i < len(ia) else len(fa)), (ib[i] if i < len(ib) else len(fb))
            xa, xb = (ca[i] if i < len(ca) else []), (cb[i] if i < len(cb) else [])
    else:
        ca, ia, ra = collapse(fa)
        cb, ib, rb = collapse(fb)
        miss, info = align(ca, ra, cb, rb)
        if miss is not None:
            a_longer, i, j = miss
            ci, cj = (ca, cb) if a_longer else (cb, ca)
            li, lj = (ia, ib) if a_longer else (ib, ia)
            xl = ci[i] if i < len(ci) else []
            xs = cj[j] if j < len(cj) else []
            fl = li[i] if i < len(li) else len(fa if a_longer else fb)
            fs = lj[j] if j < len(lj) else len(fb if a_longer else fa)
            xa, xb, fi_a, fi_b = (xl, xs, fl, fs) if a_longer else (xs, xl, fs, fl)
            at = first_difference([xa], [xb])
            j = at[1] if at else 0
    if miss is None:
        skipped, tail = info
        stopped = skipped or tail
        if not tail and shot_a != shot_b and not (not strict and name in VOLATILE_SCENES and _same_shape(shot_a, shot_b)):
            # the frames match; the screenshot read-back (the hash of the pixels) does not
            return False, [f"{name}: DIFFERENT screenshot read-back (the frames before it are identical)",
                           *(f"    A {fmt_call(c)}" for c in shot_a), *(f"    B {fmt_call(c)}" for c in shot_b)]
        note = f"{len(fa)} frames, {calls} calls"
        if not strict and ra != rb:
            note += f"; {len(ca)} distinct runs, the number of repeats differs: A {len(fa)} frames, B {len(fb)}"
        if stopped:
            note += (f"; the progressions differ by {skipped} transitional run(s) and {tail} frame(s) at the end "
                     f"(A {len(ca)} distinct frames, B {len(cb)})")
        if not strict and name in VOLATILE_SCENES:
            note += f"; the arguments of {', '.join(VOLATILE_SCENES[name])} and the pixels are not compared (wall-clock glint)"
        return True, [f"{name}: identical ({note})"]
    if strict:
        j = at[1]
    out = [f"{name}: DIFFERENT at frame {fi_a} (A) / {fi_b} (B), call {j} (A has {len(fa)} frames, B {len(fb)}; "
           f"that frame: A {len(xa) if xa else '-'} calls, B {len(xb) if xb else '-'} calls)"]
    for k in range(max(0, j - CONTEXT), j):
        out.append(f"    {k:6d}   {fmt_call(xa[k]) if k < len(xa) else fmt_call(xb[k])}")
    out.append(f"    {j:6d} A {fmt_call(xa[j]) if j < len(xa) else '(frame ends)'}")
    out.append(f"    {j:6d} B {fmt_call(xb[j]) if j < len(xb) else '(frame ends)'}")
    for k in range(j + 1, min(j + 4, max(len(xa), len(xb)))):
        out.append(f"    {k:6d} A {fmt_call(xa[k]) if k < len(xa) else '-'}")
        out.append(f"    {k:6d} B {fmt_call(xb[k]) if k < len(xb) else '-'}")
    return False, out


def summary(results):
    """The final line and the exit code: `GLTRACE OK n/n` / `GLTRACE FAILED k of n: names`."""
    bad = [n for n, ok in results if not ok]
    if not results:
        return "GLTRACE FAILED 0 of 0: no scenes", 1
    if not bad:
        return f"GLTRACE OK {len(results)}/{len(results)}", 0
    return f"GLTRACE FAILED {len(bad)} of {len(results)}: {', '.join(bad)}", 1


def scenes_in(d):
    out = set()
    for p in Path(d).iterdir():
        for suf in SUFFIXES:
            if p.name.endswith(suf):
                out.add(p.name[: -len(suf)])
    return sorted(out)


def cmd_diff(argv):
    if len(argv) < 2:
        print(__doc__)
        return 2
    strict = "--strict" in argv
    argv = [a for a in argv if a != "--strict"]
    da, db, names = Path(argv[0]), Path(argv[1]), argv[2:]
    names = names or scenes_in(da)
    results = []
    for n in names:
        pa, pb = find_file(da, n), find_file(db, n)
        if pa is None or pb is None:
            print(f"{n}: no recording in {'A' if pa is None else 'B'}")
            results.append((n, False))
            continue
        try:
            ok, lines = diff_traces(n, load(pa), load(pb), strict)
        except TraceError as e:
            ok, lines = False, [f"{n}: {e}"]
        print("\n".join(lines), flush=True)
        results.append((n, ok))
    line, rc = summary(results)
    print(line, flush=True)
    return rc


# ---------------------------------------------------------------- stats
def frame_counts(frames):
    return [len(f) for f in frames]


def cmd_stats(argv):
    if not argv:
        print(__doc__)
        return 2
    d, names = Path(argv[0]), argv[1:]
    names = names or scenes_in(d)
    total_last = Counter()
    rows = []
    for n in names:
        p = find_file(d, n)
        if p is None:
            print(f"{n}: no recording")
            continue
        t = load(p)
        frames = decode(t)
        counts = frame_counts(frames)
        last = frames[-1] if frames else []
        for c in last:
            total_last[c[0]] += 1
        rows.append((n, len(frames), sum(counts) / max(1, len(counts)), counts[-1] if counts else 0, max(counts) if counts else 0))
    print(f"{'scene':<22} {'frames':>6} {'calls/frame (mean)':>19} {'last frame':>11} {'max frame':>10}")
    for n, nf, mean, last, mx in rows:
        print(f"{n:<22} {nf:>6} {mean:>19.0f} {last:>11} {mx:>10}")
    if rows:
        print(f"\ncalls per function in the last (screenshot) frame, mean over {len(rows)} scenes:")
        for name, c in total_last.most_common(40):
            print(f"  {name:<28} {c / len(rows):>10.1f}")
        print(f"  {'(all functions)':<28} {sum(total_last.values()) / len(rows):>10.1f}")
    return 0


# ---------------------------------------------------------------- record
def build_client(features="gl-trace", extra=()):
    import setup_reference as s
    import testpar
    env = testpar.cargo_env()
    subprocess.run([testpar.cargo_exe(env), "build", "--release", "-p", "client", "--features", features, *extra], cwd=s.ROOT, env=env, check=True)
    return s.ROOT / "target" / "release" / ("mc-client.exe" if os.name == "nt" else "mc-client")


def gzip_file(path):
    gz = Path(str(path) + ".gz")
    with open(path, "rb") as f, gzip.open(gz, "wb", compresslevel=6) as g:
        while True:
            chunk = f.read(1 << 22)
            if not chunk:
                break
            g.write(chunk)
    Path(path).unlink()
    return gz


def cmd_record(argv):
    import screens
    exe, out, names, allscenes, build = None, None, [], False, False
    it = iter(argv)
    for a in it:
        if a == "--exe":
            exe = Path(next(it))
        elif a == "--out":
            out = Path(next(it))
        elif a == "--all":
            allscenes = True
        elif a == "--build":
            build = True
        else:
            names.append(a)
    if build:
        exe = build_client()
    if exe is None or out is None:
        print(__doc__)
        return 2
    if allscenes:
        names = sorted(p.stem for p in screens.SCENES.glob("*.txt") if "simlive=" not in p.read_text(encoding="utf-8"))
    names = names or list(DEFAULT_SCENES)
    out.mkdir(parents=True, exist_ok=True)
    done, skipped = [], []
    for n in names:
        if not (screens.SCENES / f"{n}.txt").exists():
            print(f"{n}: no such scene, skipped")
            skipped.append(n)
            continue
        for suf in SUFFIXES:
            (out / (n + suf)).unlink(missing_ok=True)
        path = out / f"{n}.gltrace"
        os.environ["MC_GL_TRACE"] = str(path)
        try:
            screens.render_rust(n, exe)
        except SystemExit as e:
            print(f"{n}: the client cannot render it ({e}), skipped")
            skipped.append(n)
            continue
        finally:
            os.environ.pop("MC_GL_TRACE", None)
        if not path.exists() or path.stat().st_size == 0:
            print(f"{n}: no trace written (is the client built with --features gl-trace?), skipped")
            skipped.append(n)
            continue
        size = path.stat().st_size
        gz = gzip_file(path)
        t = load(gz)
        nf = sum(1 for fid, _ in t.records if fid == 0) + 1
        print(f"{n}: {len(t.records)} records, {nf} frames, {size / 1e6:.1f} MB ({gz.stat().st_size / 1e6:.1f} MB gz)", flush=True)
        done.append(n)
    (out / "record.json").write_text(json.dumps({"exe": str(exe), "scenes": done, "skipped": skipped}, indent=1), encoding="utf-8")
    print(f"recorded {len(done)} scenes into {out}" + (f"; skipped: {', '.join(skipped)}" if skipped else ""))
    return 0 if done else 1


def main(argv):
    if not argv or argv[0] not in ("record", "diff", "stats"):
        print(__doc__)
        return 2
    return {"record": cmd_record, "diff": cmd_diff, "stats": cmd_stats}[argv[0]](argv[1:])


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
