"""World-height audit (slice WG-D1, docs/extensions/worldgen/PLAN.md section 3).

Scans every crate for code that assumes the vanilla column (y 0..255, 16 sections, a u8 heightmap, y as a byte in packets ...)
and writes a categorised checklist, docs/extensions/worldgen/HEIGHT_SITES.md, that the later D slices work through.

    python -I tools/scripts/height_audit.py              rewrite HEIGHT_SITES.md
    python -I tools/scripts/height_audit.py --check      exit 1 when a site exists that is not in the checklist (and is not allowlisted)
    python -I tools/scripts/height_audit.py --list       print the sites to stdout (no file written)
    python -I tools/scripts/height_audit.py --unreviewed print the sites of --check (new ones) with their context, to review

How a site is found: comments and string literals are blanked, then each code line is matched against the PATTERNS below. A line is
one site (the patterns that hit it are listed). Most patterns need a "y-like" identifier on the line (`y`, `by`, `min_y`, `y_pos`,
`*height*`, ...) next to the literal, so item ids, colours and texture sizes do not match. What the patterns cannot know is listed in
the allowlist (docs/extensions/worldgen/HEIGHT_ALLOW.txt): reviewed false positives, one rule per line, `path-glob | pattern | regex |
reason`. A site is identified by (file, normalised snippet, n-th occurrence of that snippet in the file), not by its line number, so
unrelated edits do not make --check fail. A removed site is only reported (it was fixed: regenerate the file).
"""
import argparse
import fnmatch
import functools
import hashlib
import re
import sys
from collections import Counter, OrderedDict, defaultdict
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
DOC = "docs/extensions/worldgen/HEIGHT_SITES.md"
ALLOW = "docs/extensions/worldgen/HEIGHT_ALLOW.txt"
STATUS = "docs/extensions/worldgen/HEIGHT_STATUS.md"
SCAN_DIRS = ["crates"]
SCAN_EXT = (".rs", ".wgsl")

# ---------------------------------------------------------------------------------------------------------------- source cleaning


def blank_source(text):
    """The text with comments and string / char literal contents replaced by spaces (newlines and layout kept), so a regex on a line only
    sees code. Handles //, nested /* */, "..." with escapes, r#"..."#, and tells '\\'' / 'a' char literals from lifetimes."""
    out = []
    i, n = 0, len(text)
    while i < n:
        c = text[i]
        two = text[i:i + 2]
        if two == "//":
            j = text.find("\n", i)
            j = n if j < 0 else j
            out.append(" " * (j - i))
            i = j
        elif two == "/*":
            depth, j = 1, i + 2
            while j < n and depth:
                if text.startswith("/*", j):
                    depth += 1
                    j += 2
                elif text.startswith("*/", j):
                    depth -= 1
                    j += 2
                else:
                    j += 1
            out.append("".join(ch if ch == "\n" else " " for ch in text[i:j]))
            i = j
        elif c == "r" and re.match(r'r#*"', text[i:i + 12]) and (i == 0 or not (text[i - 1].isalnum() or text[i - 1] == "_")):
            m = re.match(r'r(#*)"', text[i:])
            close = '"' + m.group(1)
            j = text.find(close, i + m.end())
            j = n if j < 0 else j + len(close)
            out.append("".join(ch if ch == "\n" else " " for ch in text[i:j]))
            i = j
        elif c == '"':
            j = i + 1
            while j < n and text[j] != '"':
                j += 2 if text[j] == "\\" else 1
            j = min(j + 1, n)
            out.append('"' + "".join(ch if ch == "\n" else " " for ch in text[i + 1:j - 1]) + '"')
            i = j
        elif c == "'":
            m = re.match(r"'(?:\\.[^']*|[^\\'])'", text[i:i + 12])
            if m:
                out.append("'" + " " * (m.end() - 2) + "'")
                i += m.end()
            else:
                out.append(c)
                i += 1
        else:
            out.append(c)
            i += 1
    return "".join(out)


def test_ranges(code_lines):
    """Line indices (0-based) inside a `#[cfg(test)]` item (brace matched on blanked code)."""
    inside = set()
    n = len(code_lines)
    i = 0
    while i < n:
        if re.search(r"#\[cfg\(test\)\]", code_lines[i]):
            depth, started, j = 0, False, i
            while j < n:
                for ch in code_lines[j]:
                    if ch == "{":
                        depth += 1
                        started = True
                    elif ch == "}":
                        depth -= 1
                if started and depth <= 0:
                    break
                if not started and code_lines[j].rstrip().endswith(";") and j > i:
                    break
                j += 1
            inside.update(range(i, min(j, n - 1) + 1))
            i = j + 1
        else:
            i += 1
    return inside


# ---------------------------------------------------------------------------------------------------------------- patterns

IDENT = re.compile(r"[A-Za-z_][A-Za-z0-9_]*")
_Y_EXCL = re.compile(r"(?:^|_)(?:motion|vel|velocity|speed|scale|scaled|delta|tex|texture|uv|pixel|px|screen|mouse|cursor|scroll|gui|button|btn|font|"
                     r"text|glyph|pitch|window|win|img|image|viewport|fb|swap|surface|rect|panel|atlas|sprite|monitor|display|canvas|line|"
                     r"mc|bar|icon|label|row|col|column_gui|tooltip|menu|slot|margin|pad|padding|title|logo|fov|ndc|clip|src|dst|"
                     r"cell|mip|glyph)(?:_|$)")
_Y_HEIGHT = re.compile(r"height")
_Y_NAMES = re.compile(r"^(?:y\d?|[a-ce-uw-z]y\d?|y_[a-z0-9_]+|[a-z0-9_]+_y\d?|ypos|ytop|ybot|ymin|ymax)$")
_Y_BAD_EXACT = {"dy", "vy", "key", "any", "copy", "body", "array", "only", "else_y", "pay", "say", "ready", "empty", "entry", "carry",
                "category", "party", "supply", "apply", "reply", "try", "Y"}
_Y_EXTRA = {"top_block", "hmax", "hmin", "highest", "ceiling", "dim_height"}


@functools.lru_cache(maxsize=None)
def is_y_ident(tok):
    """True for an identifier that names a world y coordinate or a column height."""
    if tok in _Y_BAD_EXACT or _Y_EXCL.search(tok):
        return False
    if _Y_NAMES.match(tok) and not tok.startswith("dy"):
        return True
    if tok in _Y_EXTRA:
        return True
    low = tok.lower()
    if _Y_HEIGHT.search(low):
        return True
    return False


@functools.lru_cache(maxsize=4096)
def y_idents(line):
    return tuple(t for t in IDENT.findall(line) if is_y_ident(t))


def has_y(line):
    return bool(y_idents(line))


SECTION_ID = re.compile(r"\b(?:\w*section\w*|\w*_sect\w*|sect\w*|sy\d?|sec_y|\w*_sy|slab\w*)\b", re.I)
LIT_TOP = re.compile(r"(?<![\w.])(?:256|255|0xFF|0xff)(?![\w.])(?!\s*\.\s*0)")
LIT_BYTE = re.compile(r"(?<![\w.])(?:128|127)(?![\w.])")
LIT_VOID = re.compile(r"(?<![\w.])-\s*64(?:\.0+)?(?:f32|f64)?(?![\w.])")


def _ok_lit(line, rx):
    return rx.search(line) is not None


_TAIL_CUT = re.compile(r";|\{|\}|\|\||&&|(?<![|])\|(?![|])")
_LIT_TOP_S = r"(?:256|255|0xFF|0xff)"
_LIT_BYTE_S = r"(?:128|127)"


def near_lit(line, lit_s):
    """True when a literal (regex source `lit_s`) is arithmetically next to a y-like identifier: `y >= 256`, `(y + 1).min(255)`,
    `y.clamp(0, 255)`, `y & 255`, `255 - y`, `127 < y`."""
    tail_rx = re.compile(r"(?<![\w.])" + lit_s + r"(?![\w.])(?!\s*\.\s*\d)(?!\s*[*/]\s*\d)")
    head_rx = re.compile(r"(?<![\w.])" + lit_s + r"\s*(?:<=|>=|<|>|==|!=|-|\+|\^|&)\s*\(?\s*$")
    for m in IDENT.finditer(line):
        if not is_y_ident(m.group()):
            continue
        tail = _TAIL_CUT.split(line[m.end():m.end() + 44])[0]
        if "," in tail and "clamp(" not in tail:
            tail = tail.split(",")[0]
        if tail_rx.search(tail):
            return True
        if head_rx.search(line[max(0, m.start() - 16):m.start()]):
            return True
    return False


_IMAGE_DIMS = re.compile(r"\b(?:width|w)\b\s*(?:==|<|>|<=|>=|\*|as)|\.width\b|\bimg\b|\bimage\b|\btexture\b|\bpixels?\b")


def pat_y_top(line):
    return near_lit(line, _LIT_TOP_S) and not _IMAGE_DIMS.search(line)


def pat_y_128(line):
    return near_lit(line, _LIT_BYTE_S) and not _IMAGE_DIMS.search(line)


def pat_void(line):
    if not LIT_VOID.search(line):
        return False
    return any("height" not in t.lower() for t in y_idents(line)) or re.search(r"void|below|fall|out_of", line, re.I) is not None


# lower bound: y < 0, y < 1, y <= 0, y >= 0, y > 0 (a y-like identifier on the left, comparing against 0 or 1)
_LOW = re.compile(r"\b([A-Za-z_]\w*)(?:\s+as\s+\w+)?\s*(<=|>=|<|>)\s*[01]\b(?!\.|\s*\.\.|\w)|(?<![\w.])[01]\s*(<=|>=|<|>)\s*([A-Za-z_]\w*)\b")


_XCMP = re.compile(r"\b(?:x\d?|nx|px|u|w|h|width|col)\s*(?:<=|<|>=|>)\s*[\w(]")


def pat_y_low(line):
    if _XCMP.search(line) and not re.search(r"\bz\d?\s*(?:<=|<|>=|>)", line):
        return False  # x and y compared together: 2D pixel / screen coordinates (a world test also bounds z)
    for m in _LOW.finditer(line):
        tok = m.group(1) or m.group(4)
        if tok and is_y_ident(tok) and "height" not in tok.lower():
            return True
    return False


RANGE_TOP = re.compile(r"(?<![\w.])0\s*\.\.=?\s*(?:256|255)\b(?!\s*[*/]|\.)|(?<![\w.])parse_int_range\([^)]*,\s*0\s*,\s*256\s*\)|\b(?:y|\w+_y)\s*\.\.\s*256\b")


_RANGE_ANY = re.compile(r"(?<![\w.])-?\d+\s*\.\.=?\s*(?:256|255)\b(?!\s*[*/]|\.)")


def pat_range_top(line):
    if RANGE_TOP.search(line):
        return True
    return bool(_RANGE_ANY.search(line)) and has_y(line)  # `(1..=256).rev()` over a y; `1..256` over item ids is not a site


Y_SHIFT = re.compile(r"(\w+)\s*(?:as\s+\w+\s*)?\)?\s*>>\s*4\b")
Y_SHIFT_LEFT = re.compile(r"(\w+)\)?\s*<<\s*4\b")


def pat_section_shift(line):
    if ">>" not in line and "<<" not in line and "&" not in line:
        return False
    # `y >> 4` turns a world y into a section index (the result indexes the 16-array); `sy << 4` is the way back. A plain `y << 4` /
    # `y & 15` is a section-local index (fine for any signed y) and is not listed.
    for m in Y_SHIFT.finditer(line):
        if is_y_ident(m.group(1)) or SECTION_ID.fullmatch(m.group(1)):
            return True
    for m in Y_SHIFT_LEFT.finditer(line):
        if SECTION_ID.fullmatch(m.group(1)):
            return True
    return False


SECTION_ARRAY = re.compile(r";\s*(?:16|SECTIONS?|NUM_SECTIONS|SECTION_COUNT)\s*\]")
SECTION_TYPE = re.compile(r"Section|section|sect_|\bsecs?\b|slab|Option<Box<")


def pat_section_array(line):
    if SECTION_ARRAY.search(line) and SECTION_TYPE.search(line):
        return True
    return bool(re.search(r"\[\s*Option<Box<\w*Section\w*>>\s*;", line))


_LOOP16 = re.compile(r"\bfor\s+(?:\(?\s*)?(\w+)\b[^{]*\bin\s+(?:\(?\s*)?(?:0|-?\d+)\s*\.\.=?\s*(16|15|8|32)\b")
_SEC_VAR = re.compile(r"^(?:sy\d?|sec\w*|section\w*|s_?y|slot\w*|ys|y\d?|\w+_y|y_\w+|sect\w*)$", re.I)


def pat_section_loop(line):
    m = _LOOP16.search(line)
    if m and m.group(2) in ("16", "15") and (re.match(r"^(?:sy\d?|sec\w*|section\w*|ys|sect\w*)$", m.group(1), re.I) or SECTION_ID.search(line)):
        return True
    # section-count literals: sections.len() == 16, 0..16 next to a section identifier, .min(15), `16 * 16 * 16`
    if SECTION_ID.search(line) and re.search(r"(?<![\w.])(?:0\s*\.\.=?\s*(?:16|15)|\.min\(\s*15\s*\)|\.max\(\s*15\s*\)|[<>]=?\s*16|==\s*16)\b", line):
        return True
    return False


_CONST = re.compile(r"\b(?:const|static)\s+([A-Z][A-Z0-9_]*)\b")
HEIGHT_NAMES = re.compile(r"\b\w*(?:world_height|max_build_height|build_limit|build_height|max_world_y|min_world_y|world_top|world_bottom|chunk_height|column_height)\w*\b")


_CONST_NAME = re.compile(r"^(?:Y|\w*HEIGHT\w*|MAX_Y|MIN_Y|\w*SECTIONS|SECTION_COUNT|\w*BUILD_(?:LIMIT|HEIGHT)\w*|WORLD_\w*|(?:\w*_)?Y_RANGE|\w*SEA_LEVEL)$")
_CONST_BAD = re.compile(r"TEX|WIN|SCREEN|FONT|LINE|IMG|IMAGE|ATLAS|SLACK|SCALE|UNITS|PANEL|BUTTON|ROW|GUI|BACKGROUND|SHEET|SEARCH")


def pat_height_const(line):
    m = _CONST.search(line)
    if m and _CONST_NAME.match(m.group(1)) and not _CONST_BAD.search(m.group(1)) and re.search(r"=\s*[-\d(\[]", line):
        return True
    return bool(HEIGHT_NAMES.search(line)) and not re.search(r"\bmax_height_(?:unused)", line)


MASK = re.compile(r"\b(?:primary_?bit_?map|add_?bit_?map|section_?mask|chunk_?mask|sections?_?bits|bit_?map|y_?mask|data_?mask|\w*primary_?mask)\b", re.I)


def pat_packet_mask(line):
    if MASK.search(line):
        return True
    return bool(re.search(r"\b(?:0xFFFF|65535|0xffff)\b", line) and re.search(r"mask|section|chunk|bitmap", line, re.I))


HM = re.compile(r"\b\w*height_?map\w*|precipitation_height\w*|\w*_height_array\w*|\bheights?\b", re.I)
HM_TYPE = re.compile(r"\bu8\b|\bi8\b|\bi16\b|\bu16\b|\[\s*[^\];]+;\s*256\s*\]|Vec<|height_?map|HeightMap|Heightmap|get_byte_array|get_int_array|put_int_array|put_byte_array|vec!\[|256")


def pat_heightmap(line):
    if re.search(r"height_?map|HeightMap|precipitation_height|\bheights\b", line, re.I):
        # declarations / (de)serialisation / the 256-column arrays; plain reads `chunk.height_map[i]` are sites too but only when they
        # narrow or index with a literal, which the other patterns catch
        return bool(re.search(r"\bu8\b|\bi8\b|\bu16\b|\bi16\b|;\s*256\s*\]|Vec<|vec!\[|get_byte_array|get_int_array|put_int_array|put_byte_array|"
                              r"\bfn\s+\w*height_?map|\bpub\s+\w*height_?map|\bpub(?:\(crate\))?\s+\w*precipitation|as\s+u8|as\s+i8|HeightMap\b", line, re.I))
    return False


VOLUME = re.compile(r"(?<![\w.%/])(?<![%/]\s)(?:65536|32768|98304|0x10000|0x8000)(?![\w.])|\b16\s*\*\s*16\s*\*\s*(?:16|256|128|\w*height\w*|\w*sections?\w*)\b|"
                    r"\b(?:256|128)\s*\*\s*16\s*\*\s*16\b|\b(?:\w*height\w*|\w*sections?\w*)\s*\*\s*16\s*\*\s*16\b|\b16\s*\*\s*\w*sections?\w*\b|"
                    r"\b\w*sections?\w*\s*\*\s*16\b|\b\w*sections?\w*\s*\*\s*(?:4096|2048)\b|(?<![\w.])(?:4096|2048)\s*\*\s*\w*sections?\w*|\bw\s*\*\s*d\s*\*\s*256\b")
VOLUME_CTX = re.compile(r"chunk|section|light|nibble|block|column|height|sky|data|layer|volume", re.I)


def pat_volume(line):
    return bool(VOLUME.search(line)) and (bool(VOLUME_CTX.search(line)) or "w * d * 256" in line)


NARROW_CAST = re.compile(r"\b(\w+)\s*\)?\s+as\s+(?:u8|i8|u16|i16)\b")
NARROW_FIELD = re.compile(r"\b(y\d?|\w+_y\d?|y_\w+)\s*:\s*(?:u8|i8|u16|i16)\b")
NARROW_IO = re.compile(r"\b(?:read|write|get|put)_?(?:u8|i8|byte|ubyte|short|ushort)\w*\s*\([^)]*\b(y\d?|\w+_y\d?)\b")


def pat_y_narrow(line):
    for m in NARROW_CAST.finditer(line):
        if is_y_ident(m.group(1)) and "height" not in m.group(1).lower():
            return True
    if NARROW_FIELD.search(line):
        return True
    return bool(NARROW_IO.search(line))


_Y_RND = re.compile(r"\b(\w+)\s*=[^=]*\b(?:next_int|nextint|next_u32|random_int|rand_int|rand_range|gen_range|nextInt)\w*\s*\(\s*(256|128|127|255|64|120)\b")
_Y_RND2 = re.compile(r"\b(?:next_int|nextint|next|rand_int)\w*\s*\(\s*(?:256|128|120)\s*\)")
_Y_RND3 = re.compile(r"\bnext_int_bounded\(\s*(?:256|128)\s*\)")


def pat_y_random(line):
    m = _Y_RND.search(line)
    if m and (is_y_ident(m.group(1)) or re.search(r"\by\b", line)):
        return True
    return bool(_Y_RND2.search(line) and has_y(line)) or bool(_Y_RND3.search(line))


LIGHT = re.compile(r"sky_?light|block_?light|nibble|light_?arr|light_?data|skylight", re.I)
LIGHT_SIZE = re.compile(r"(?<![\w.])(?:2048|4096|256|128|15)(?![\w.])|;\s*16\s*\]|\*\s*16\b|>>\s*4\b")


def pat_light(line):
    # light storage sized or indexed by the vanilla column
    # a light store with one entry per section (16) or per column cell; the 2048 / 4096 of ONE section are not a height assumption
    return bool(LIGHT.search(line)) and bool(re.search(r"(?<![\w.])(?:65536|32768)(?![\w.])|;\s*16\s*\]|\bn?sections?\b.*\b16\b", line))


_GRID_COUNT = re.compile(r"\bcount_[xz]\b")
_GRID_COLUMN = re.compile(r"\*\s*16\s*\+\s*(?:sy|y)\b(?!\s*\*)|\b16\s*\*\s*\w*count|\w*count\w*\s*\*\s*16\b")
_GRID_VK = re.compile(r"\b(?:type\s+RegionKey|fn\s+region_of)\b|\[UNKNOWN;\s*\d+\]|\bconst\s+CELLS\b|\bconst\s+SECTIONS\b")


def pat_grid(line):
    """Renderer section grids: the slot grid is `count_x * 16 * count_z` (16 section rows per column), the Vulkan regions are 8 x 16 x 8
    with the octree levels sized to it."""
    if _GRID_COUNT.search(line) and re.search(r"(?<![\w.])16(?![\w.])", line):
        return True
    if _GRID_COLUMN.search(line) and re.search(r"slot|section|sy\b|count", line, re.I):
        return True
    if _GRID_VK.search(line):
        return True
    return bool(re.search(r"\[\s*\d+\s*,\s*16\s*,\s*\d+\s*\]", line))


# a line none of whose characters could satisfy a pattern is skipped before the (many) regexes run
GATE = re.compile(r"\d|>>|<<|height|section|sect|mask|bit_?map|limit|world_(?:top|bottom)|SECTIONS|precip|slab", re.I)

_TUPLE = re.compile(r"\blet\s*\(([^)]*)\)\s*=\s*(.*)$")


def pat_y_tuple(line):
    """`let (x, z, y) = (p >> 12 & 15, p >> 8 & 15, p & 255)`: a y unpacked from a field of 8 bits."""
    m = _TUPLE.search(line)
    if not m or not any(is_y_ident(t) for t in IDENT.findall(m.group(1))):
        return False
    return bool(re.search(r"&\s*(?:255|0xFF|0xff|127)\b", m.group(2)))


_ARG = re.compile(r"(?<=[,(])\s*(?:256|128)\s*(?=[,)])")
_CAP = re.compile(r"\blet\s+(?:mut\s+)?top\b[^;]*\.min\(\s*255\s*\)|\.min\(\s*256\s*\)|(?:map_or|unwrap_or|unwrap_or_else|get_or)\(\s*(?:\|\|\s*)?256\b|^\s*(?:return\s+)?(?:256|128)\s*[;,]?\s*$|\{\s*(?:256|128)\s*\}|=>\s*(?:256|128)\s*,")


def pat_y_arg(line):
    """A height literal handed over as an argument (`block_entities_in(w, x0, 0, z0, x1, 256, z1)`), returned (`fn dimension_height`) or
    used as a cap (`.min(256)`, `map_or(256, ..)`)."""
    if _CAP.search(line):
        return True
    if _ARG.search(line) and (has_y(line) or re.search(r"\*\s*16|\bworld\b", line)) and not re.search(r"gl::|Texture|blank|Viewport|Size|rgb|color", line, re.I):
        # skip lines whose only 256 / 128 is the second of two (width, height) pairs
        return not re.search(r"(?:256|128)\s*,\s*(?:256|128)\s*\)", line)
    return False


_IDX = re.compile(r"\b(?:idx|index)\b[^;]*?(?:[-+*]=?)\s*(?:128|256)\b(?![\w.])")


def pat_idx_stride(line):
    """Generator arrays are indexed `(x * 16 + z) * 128 + y` / `idx += 128`: the column length is baked into the stride."""
    return bool(_IDX.search(line)) and "{" not in line.split("=")[0]


PATTERNS = [
    # id, matcher, short description, suggested change
    ("range-top", pat_range_top, "0..256 / 0..=255 range", "iterate bounds.min_y..bounds.max_y (world / dimension bounds), not 0..256"),
    ("y-top", pat_y_top, "y compared / clamped / masked with 255, 256", "replace the literal by the bounds accessor (bounds.max_y / max_build_y, contains_y(y)); `& 255` -> section-local or i32 y"),
    ("y-byte", pat_y_128, "y with 127 / 128 (nether height, signed byte)", "per-dimension bounds (nether top = bounds.max_y), not the literal; byte y -> i32"),
    ("y-low", pat_y_low, "y < 0 / y < 1 / y >= 0 lower-bound test", "replace by bounds.min_y (negative y becomes legal: `y < bounds.min_y`)"),
    ("void-y", pat_void, "void / fall-out threshold -64", "use bounds.min_y - 64 (void kill threshold relative to the world bottom)"),
    ("section-shift", pat_section_shift, "y >> 4 / sy << 4 section index conversion", "shift is fine, but the result is a signed section index: look up by section_index(y) - bounds.min_section; never as usize of a negative"),
    ("section-array", pat_section_array, "[Section; 16] array", "sparse core band + Chunk.ext bands (PLAN 3): index through a band accessor, not a fixed 16 array"),
    ("section-loop", pat_section_loop, "loop / bound over 16 sections", "loop over bounds.min_section..bounds.max_section (or the loaded bands), not 0..16"),
    ("height-const", pat_height_const, "height / build-limit / section-count constant", "read the per-world bounds (WorldBounds) instead of a constant; keep the constant only as the vanilla default"),
    ("packet-mask", pat_packet_mask, "u16 section bit mask (packets 0x33 / 0x38)", "protocol v2: ChunkColumnV2 with signed section list; keep the u16 mask only for the vanilla-bound path"),
    ("heightmap", pat_heightmap, "heightmap stored as u8 / 256 column arrays", "u16 (or i16 with min_y offset) heightmap covering the whole range (PLAN 3, column record)"),
    ("volume", pat_volume, "column / section volume literal (65536, 16*16*256, 16 * sections)", "derive sizes from bounds (sections * 4096), not a literal"),
    ("light-array", pat_light, "light array sized for 16 sections", "per-section light store keyed by signed section index; sky light 15 above the top band"),
    ("y-narrow", pat_y_narrow, "y narrowed to u8 / i8 / u16 / i16", "i32 y (BlockChangeV2 / DigV2 ...) on the extended path; check the cast cannot wrap for negative or > 255 y"),
    ("y-arg", pat_y_arg, "height literal passed, returned or used as a cap", "take the height from the world / dimension bounds (parameter or accessor)"),
    ("y-tuple", pat_y_tuple, "y unpacked with `& 255` / `& 127` from a packed field", "wider packed y (protocol v2 / i32 y) or index relative to the band"),
    ("idx-stride", pat_idx_stride, "generator index stride `* 128` / `idx += 128`", "stride from the column height of the generator (core band 128 / 256 stays the vanilla loop)"),
    ("y-random", pat_y_random, "random y drawn from a literal range", "draw from the band range (core band keeps the vanilla draw: no extra Random draw when off)"),
    ("grid", pat_grid, "renderer section grid / slot rows / region cells baked at 16 sections tall", "grid height from bounds (sparse slots), not 16"),
]
PATTERN_IDS = [p[0] for p in PATTERNS]
SUGGEST = {p[0]: p[3] for p in PATTERNS}
DESCR = {p[0]: p[2] for p in PATTERNS}

# ---------------------------------------------------------------------------------------------------------------- categories

CATEGORIES = [
    "storage / chunk format",
    "world accessors",
    "lighting",
    "generation",
    "game logic",
    "network protocol",
    "client renderer (GL + Vulkan)",
    "client game logic",
    "tools / tests",
    "apps (launcher, manager, studio)",
]
UNCLASSIFIED = "unclassified"

TEST_PATH = re.compile(r"(^|/)(tests|examples|benches)/|(^|/)[\w]*_tests?\.rs$|(^|/)tests?\.rs$|(^|/)mesh_bench|^crates/mc-golden/|^crates/mc-jvm/|"
                       r"(^|/)bin/|(^|/)bench\w*\.rs$|_audit\.rs$|(^|/)perf\d*_\w*tests?\.rs$")

# (path regex, category); first match wins. Paths are repo relative with forward slashes.
CATEGORY_RULES = [
    (TEST_PATH.pattern, "tools / tests"),
    (r"^crates/(launcher|server-manager|world-studio)/", "apps (launcher, manager, studio)"),
    (r"^crates/mc-worldgen-config/", "generation"),
    (r"^crates/render-(gl|vk)/", "client renderer (GL + Vulkan)"),
    (r"^crates/mc-net/", "network protocol"),
    (r"^crates/mc-server/src/(data|netio|handler|ext_net|ench_net|menu_net|skin_share|tracker|query|lan)\.rs", "network protocol"),
    (r"^crates/client/src/net_client/", "network protocol"),
    (r"^crates/mc-core/src/(relight|client_light|world/light_engine|world/relight_ext)", "lighting"),
    (r"^crates/client/src/(client_light|light_overlay|dyn_lights|game/light_overlay)", "lighting"),
    (r"^crates/mc-core/src/(chunk|anvil|region|nbt|compression|world/anvil|world/storage|world/chunk_cache|world/chunk_lookup|level|pending_ticks|blend|memstat|pos_hash|perf/(chunk|storage|region))", "storage / chunk format"),
    (r"^crates/mc-server/src/(chunk_map|worldgen_admin)", "storage / chunk format"),
    (r"^crates/mc-core/src/(overworld|nether|end|flat|populate|feature|tree|structure|noise|biome|gen_|decorator|village|worldgen_ext|perf/terrain)", "generation"),
    (r"^crates/mc-core/src/(world|block)\.rs$|^crates/mc-core/src/world/(mod|ray_shapes|prefetch|vec3_pool|block_entities|rules)\.rs$", "world accessors"),
    (r"^crates/client/src/(render_world|section_graph|occlusion|region_cull|mesh_|level_slice|block_renderer|terrain_sink|frustum|fog_cull|leaf_cull|chunk_fade|depth_fog|sky|sky_render|clouds|clouds_far|particles|entity_cull|biome_blend|ctm|block_render|atlas|map_render|taau|lens)", "client renderer (GL + Vulkan)"),
    (r"^crates/client/", "client game logic"),
    (r"^crates/mc-server/", "game logic"),
    (r"^crates/mc-core/", "game logic"),
    (r"^crates/mc-settings/", "game logic"),
]
CATEGORY_RULES = [(re.compile(rx), cat) for rx, cat in CATEGORY_RULES]
PATTERN_CATEGORY = {"packet-mask": "network protocol"}


def category_of(path, pattern_ids, in_test):
    if in_test or TEST_PATH.search(path):
        return "tools / tests"
    for pid in pattern_ids:
        if pid in PATTERN_CATEGORY:
            return PATTERN_CATEGORY[pid]
    for rx, cat in CATEGORY_RULES:
        if rx.search(path):
            return cat
    return UNCLASSIFIED


def crate_of(path):
    parts = path.split("/")
    return parts[1] if len(parts) > 1 and parts[0] == "crates" else parts[0]


# ---------------------------------------------------------------------------------------------------------------- scanning


class Site:
    __slots__ = ("path", "line", "snippet", "patterns", "category", "key", "norm", "occ")

    def __init__(self, path, line, snippet, patterns, category, norm):
        self.path, self.line, self.snippet, self.patterns, self.category, self.norm = path, line, snippet, patterns, category, norm
        self.key = ""
        self.occ = 0

    @property
    def suggestion(self):
        return suggestion_for(self)


def suggestion_for(site):
    pid = site.patterns[0]
    base = SUGGEST[pid]
    if site.category == "network protocol" and pid in ("y-top", "y-narrow", "y-low", "y-byte"):
        return "protocol v2 carries i32 / i16 y (BlockChangeV2, DigV2, MultiBlockChangeV2); vanilla path keeps the byte"
    if site.category == "lighting" and pid in ("y-top", "range-top", "y-low", "section-loop", "section-shift"):
        return "light over the band range: column height from the u16 heightmap, sky light 15 above the top band, 0 below bedrock"
    if site.category == "generation" and pid in ("y-top", "range-top", "y-byte", "y-low", "section-loop"):
        return "generator range from bounds (density grid min_y..max_y, per-column air early-out); core band stays the vanilla loop"
    if site.category == "client renderer (GL + Vulkan)" and pid in ("section-loop", "section-array", "grid", "y-top", "range-top"):
        return "section grid from bounds.min_section..max_section (sparse slots); occlusion / cull / octree levels sized to it"
    if site.category == "storage / chunk format" and pid in ("section-array", "section-loop", "heightmap", "y-top", "range-top"):
        return "core band array unchanged, Chunk.ext for other bands; heightmap u16 over the range (format v2, MCRS.Heights)"
    if site.category == "world accessors" and pid in ("y-top", "range-top", "y-low", "y-byte"):
        return "get / set block: y in 0..256 -> core array, else ext band or air; bounds check via world bounds"
    if site.category == "game logic" and pid in ("y-top", "y-low", "y-byte", "void-y"):
        return base
    return base


def load_allow(root):
    rules = []
    p = root / ALLOW
    if not p.exists():
        return rules
    for n, raw in enumerate(p.read_text(encoding="utf-8").splitlines(), 1):
        s = raw.strip()
        if not s or s.startswith("#"):
            continue
        parts = [x.strip() for x in s.split("|")]
        if len(parts) < 4:
            raise SystemExit(f"{ALLOW}:{n}: expected `path-glob | pattern | regex | reason`")
        glob, pat, rx, reason = parts[0], parts[1], "|".join(parts[2:-1]), parts[-1]
        rules.append((glob, pat, re.compile(rx), reason))
    return rules


def allowed(rules, path, patterns, code):
    for glob, pat, rx, _ in rules:
        if not fnmatch.fnmatchcase(path, glob):
            continue
        if pat != "*" and pat not in patterns:
            continue
        if rx.search(code):
            return True
    return False


def iter_files(root):
    for d in SCAN_DIRS:
        base = root / d
        if not base.is_dir():
            continue
        for p in sorted(base.rglob("*")):
            if p.is_file() and p.suffix in SCAN_EXT and "target" not in p.relative_to(base).parts:
                yield p


def scan_text(path, text, allow_rules=()):
    """Sites of one file's text. `path` is the repo-relative posix path."""
    blanked = blank_source(text)
    lines = blanked.split("\n")
    raw_lines = text.split("\n")
    in_test = test_ranges(lines) if path.endswith(".rs") else set()
    sites, occ = [], Counter()
    for i, code in enumerate(lines):
        if not code.strip():
            continue
        if not GATE.search(code):
            continue
        hits = [pid for pid, fn, _, _ in PATTERNS if fn(code)]
        if not hits:
            continue
        if allowed(allow_rules, path, hits, code):
            continue
        norm = re.sub(r"\s+", " ", code.strip())
        snippet = re.sub(r"\s+", " ", raw_lines[i].strip()) if i < len(raw_lines) else norm
        s = Site(path, i + 1, snippet, hits, category_of(path, hits, i in in_test), norm)
        occ[norm] += 1
        s.occ = occ[norm]
        s.key = hashlib.sha1(f"{path}|{norm}|{s.occ}".encode()).hexdigest()[:8]
        sites.append(s)
    return sites


def scan_repo(root, allow_rules=None):
    if allow_rules is None:
        allow_rules = load_allow(root)
    sites = []
    for p in iter_files(root):
        rel = p.relative_to(root).as_posix()
        try:
            text = p.read_text(encoding="utf-8")
        except UnicodeDecodeError:
            continue
        sites.extend(scan_text(rel, text, allow_rules))
    return sites


# ---------------------------------------------------------------------------------------------------------------- report


def md_cell(s, limit=120):
    s = s.replace("|", "\\|").replace("`", "'")
    return s if len(s) <= limit else s[:limit - 3] + "..."


def render(sites, status=""):
    by_cat = defaultdict(list)
    for s in sites:
        by_cat[s.category].append(s)
    cats = [c for c in CATEGORIES + [UNCLASSIFIED] if by_cat.get(c)]
    crates = Counter(crate_of(s.path) for s in sites)
    files = len({s.path for s in sites})
    out = []
    w = out.append
    w("# Height sites - every 0..255 assumption (WG-D1)")
    w("")
    w("Generated by `python -I tools/scripts/height_audit.py` (do not edit by hand; reviewed false positives go to `HEIGHT_ALLOW.txt`).")
    w("Plan: `PLAN.md` section 3 (bands, sparse storage, bounds -128..512). `--check` fails when a site is not listed here.")
    w("")
    w(f"**{len(sites)} sites in {files} files.**")
    w("")
    if status.strip():
        # the hand-written progress notes of the D slices (HEIGHT_STATUS.md), verbatim: which sites were converted, which are left and for whom
        w("## Status by slice")
        w("")
        out.extend(status.rstrip("\n").split("\n"))
        w("")
    w("## Summary by category")
    w("")
    w("| category | sites | files |")
    w("|---|---:|---:|")
    for c in cats:
        w(f"| {c} | {len(by_cat[c])} | {len({s.path for s in by_cat[c]})} |")
    w("")
    w("## Summary by crate")
    w("")
    w("| crate | sites |")
    w("|---|---:|")
    for c, n in sorted(crates.items(), key=lambda kv: (-kv[1], kv[0])):
        w(f"| {c} | {n} |")
    w("")
    w("## Category x crate")
    w("")
    cr = sorted(crates)
    w("| category | " + " | ".join(cr) + " |")
    w("|---|" + "---:|" * len(cr))
    for c in cats:
        cnt = Counter(crate_of(s.path) for s in by_cat[c])
        w(f"| {c} | " + " | ".join(str(cnt.get(x, "")) for x in cr) + " |")
    w("")
    w("## Patterns")
    w("")
    pc = Counter(pid for s in sites for pid in s.patterns)
    w("| pattern | what it finds | sites | the usual change |")
    w("|---|---|---:|---|")
    for pid, _, descr, sug in PATTERNS:
        w(f"| `{pid}` | {descr} | {pc.get(pid, 0)} | {sug} |")
    w("")
    w("A row is one source line; `pattern` lists every pattern that matched it (the first decides the suggested change). The last column is the")
    w("site key `--check` uses (stable under line moves). Sites in `#[cfg(test)]` code are listed under tools / tests.")
    w("")
    for c in cats:
        cs = by_cat[c]
        w(f"## {c} ({len(cs)})")
        w("")
        byfile = OrderedDict()
        for s in sorted(cs, key=lambda s: (s.path, s.line)):
            byfile.setdefault(s.path, []).append(s)
        for path, ss in byfile.items():
            w(f"### {path} ({len(ss)})")
            w("")
            w("| line | snippet | pattern | suggested change | key |")
            w("|---:|---|---|---|---|")
            for s in ss:
                w(f"| {s.line} | `{md_cell(s.snippet)}` | {','.join(s.patterns)} | {md_cell(s.suggestion, 160)} | {s.key} |")
            w("")
    return "\n".join(out) + "\n"


KEY_ROW = re.compile(r"^\| \d+ \| .* \| ([0-9a-f]{8}) \|$")
FILE_HDR = re.compile(r"^### (\S+) \(\d+\)$")


def read_listed(root):
    """{(path, key)} listed in the checklist file."""
    p = root / DOC
    listed = set()
    if not p.exists():
        return listed
    path = None
    for line in p.read_text(encoding="utf-8").splitlines():
        m = FILE_HDR.match(line)
        if m:
            path = m.group(1)
            continue
        m = KEY_ROW.match(line)
        if m and path:
            listed.add((path, m.group(1)))
    return listed


def check(root, out=sys.stdout):
    """0 when every current site is listed in the checklist, else 1 (prints the new ones). Unclassified sites also fail."""
    sites = scan_repo(root)
    listed = read_listed(root)
    current = {(s.path, s.key) for s in sites}
    new = [s for s in sites if (s.path, s.key) not in listed]
    gone = sorted(listed - current)
    bad = [s for s in sites if s.category == UNCLASSIFIED]
    if not (root / DOC).exists():
        print(f"height_audit: {DOC} is missing; run the script without --check", file=out)
        return 1
    if gone:
        print(f"height_audit: {len(gone)} listed site(s) no longer found (fixed or moved): regenerate {DOC} to drop them", file=out)
    if bad:
        print(f"height_audit: {len(bad)} site(s) in no category; add a path rule to CATEGORY_RULES:", file=out)
        for s in bad[:20]:
            print(f"  {s.path}:{s.line}: {s.snippet}", file=out)
    if new:
        print(f"height_audit: {len(new)} new height site(s) not in {DOC}. Fix them, add a reviewed allowlist rule to {ALLOW}, "
              f"or regenerate the checklist (python -I tools/scripts/height_audit.py):", file=out)
        for s in new[:50]:
            print(f"  {s.path}:{s.line}: [{','.join(s.patterns)}] {s.snippet}", file=out)
        if len(new) > 50:
            print(f"  ... and {len(new) - 50} more", file=out)
    if new or bad:
        return 1
    print(f"height_audit: OK, {len(sites)} sites, all listed", file=out)
    return 0


def main(argv=None):
    ap = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    ap.add_argument("--check", action="store_true", help="fail when a site is not in the checklist")
    ap.add_argument("--list", action="store_true", help="print the sites, write nothing")
    ap.add_argument("--root", default=str(ROOT), help="repo root (tests)")
    a = ap.parse_args(argv)
    root = Path(a.root)
    if a.check:
        return check(root)
    sites = scan_repo(root)
    if a.list:
        for s in sorted(sites, key=lambda s: (s.category, s.path, s.line)):
            print(f"{s.category} | {s.path}:{s.line} | {','.join(s.patterns)} | {s.snippet}")
        return 0
    p = root / DOC
    p.parent.mkdir(parents=True, exist_ok=True)
    status_path = root / STATUS
    status = status_path.read_text(encoding="utf-8").replace("\r\n", "\n") if status_path.is_file() else ""
    p.write_text(render(sites, status), encoding="utf-8", newline="\n")
    cnt = Counter(s.category for s in sites)
    print(f"{len(sites)} sites -> {DOC}")
    for c, n in sorted(cnt.items(), key=lambda kv: -kv[1]):
        print(f"  {n:5d}  {c}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
