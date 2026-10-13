"""Regenerates crates/client/src/block_renderer/generated.rs from reference BlockRenderer.java with java2rs.py
(typed Java -> Rust translation of fire, redstone wire, tripwire, wall, fence gate, cocoa, piston head).

    python -I tools/blockrender/gen_special.py
"""
import re
import sys
sys.path.insert(0, str(__import__("pathlib").Path(__file__).resolve().parent))
import java2rs as conv2

SRC = open(conv2.J, encoding="utf-8").read().split("\n")


def find(pat, start=0):
    for i in range(start, len(SRC)):
        if re.search(pat, SRC[i]):
            return i
    raise SystemExit("not found: " + pat)


def seg(a_pat, b_pat, after=0, incl_b=False):
    a = find(a_pat, after)
    b = find(b_pat, a + 1)
    return SRC[a:b + (1 if incl_b else 0)], b


def mkctx(**env):
    ctx = conv2.default_ctx()
    ctx.env.update(env)
    ctx.calls["RedstoneWireBlock.shouldConnectTo"] = ("self.wire_connects_to", "b", ["i", "i", "i", "i"])
    ctx.calls["TripwireBlock.shouldConnectTo"] = ("self.tripwire_connects_to", "b", ["i", "i", "i", "i", "i"])
    ctx.calls["block.shouldConnectTo"] = ("self.wall_connects_to", "b", ["i", "i", "i"])
    ctx.calls["FenceGateBlock.isOpen"] = ("fence_gate_is_open", "b", ["i"])
    ctx.calls["HorizontalFacingBlock.getFacing"] = ("h_facing", "i", ["i"])
    ctx.fields["Block.COBBLESTONE_WALL.id"] = ("139", "i")
    ctx.fields["Block.REDSTONE_WIRE.id"] = ("55", "i")
    return ctx


def tr(lines, ctx, tess=("var5",)):
    out = conv2.translate(lines, ctx, list(tess))
    return [l for l in out if not l.startswith("TODO(statement): return")]


def fmt(out, base=2):
    res, depth = [], 0
    for l in out:
        if l.startswith("}"):
            depth -= 1
        res.append("    " * (depth + base) + l)
        if l.endswith("{"):
            depth += 1
    return res


def check(out, name):
    bad = [l for l in out if l.startswith("TODO")]
    if bad:
        print(name, "TODO lines:")
        print("\n".join(bad[:10]))
        raise SystemExit(1)


methods = []

# ---- fire
a = find(r"double var9 = var8.getUMin\(\);", find(r"public boolean tesselateFire"))
b = find(r"^        return true;", a)
ctx = mkctx(var6="S", var7="S", var8="S")
out = tr(SRC[a:b], ctx)
check(out, "fire")
methods.append("""    pub(super) fn tesselate_fire(&mut self, id: i32, x: i32, mut y: i32, z: i32) -> bool {
        let var6 = self.atlas.sprite("fire_layer_0");
        let var7 = self.atlas.sprite("fire_layer_1");
        let mut var8 = var6;
        if let Some(f) = self.forced_sprite {
            var8 = f;
        }
        self.tess.color_f3(1.0, 1.0, 1.0);
        let l = self.light_color(x, y, z);
        self.tess.brightness(l);
""" + "\n".join(fmt(out)) + """
        true
    }
""")

# ---- redstone wire
a = find(r"var5.brightness\(block.getLightColor\(this.world, x, y, z\)\);", find(r"public boolean tesselateRedstoneWire"))
b = find(r"^        return true;", a)
ctx = mkctx(var6="i", var7="S", var8="S", var9="S", var10="S")
out = tr(SRC[a:b], ctx)
check(out, "redstone")
methods.append("""    pub(super) fn tesselate_redstone_wire(&mut self, id: i32, x: i32, y: i32, z: i32) -> bool {
        let var6 = self.world.get_metadata(x, y, z);
        let var7 = self.atlas.sprite("redstone_dust_cross");
        let var8 = self.atlas.sprite("redstone_dust_line");
        let var9 = self.atlas.sprite("redstone_dust_cross_overlay");
        let var10 = self.atlas.sprite("redstone_dust_line_overlay");
""" + "\n".join(fmt(out)) + """
        true
    }
""")

# ---- tripwire
a = find(r"double var11 = var6.getUMin\(\);", find(r"public boolean tesselateTripwire\(Block"))
b = find(r"^        return true;", a)
ctx = mkctx(var6="S", var7="i", var8="b", var9="b", var10="f")
out = tr(SRC[a:b], ctx)
check(out, "tripwire")
methods.append("""    pub(super) fn tesselate_tripwire(&mut self, id: i32, x: i32, y: i32, z: i32) -> bool {
        let mut var6 = self.sprite(id, 0, 0);
        let var7 = self.world.get_metadata(x, y, z);
        let var8 = (var7 & 4) == 4;
        let var9 = (var7 & 2) == 2;
        if let Some(f) = self.forced_sprite {
            var6 = f;
        }
        let l = self.light_color(x, y, z);
        self.tess.brightness(l);
        let var10 = self.block_brightness(id, x, y, z) * 0.75;
        self.tess.color_f3(var10, var10, var10);
""" + "\n".join(fmt(out)) + """
        true
    }
""")

# ---- wall
a = find(r"boolean var5 = block.shouldConnectTo", find(r"public boolean tesselateWall"))
b = find(r"^        return true;", a)
ctx = mkctx()
out = tr(SRC[a:b], ctx)
check(out, "wall")
methods.append("""    pub(super) fn tesselate_wall(&mut self, id: i32, x: i32, y: i32, z: i32) -> bool {
""" + "\n".join(fmt(out)) + """
        true
    }
""")

# ---- fence gate
a = find(r"boolean var5 = true;", find(r"public boolean tesselateFenceGate"))
b = find(r"^        return var5;", a)
ctx = mkctx()
out = tr(SRC[a:b], ctx)
check(out, "fence gate")
methods.append("""    pub(super) fn tesselate_fence_gate(&mut self, id: i32, x: i32, y: i32, z: i32) -> bool {
""" + "\n".join(fmt(out)) + """
        var5
    }
""")

# ---- cocoa
m0 = find(r"private boolean tesselateCocoa")
a = find(r"int var10 = 4 \+ var8 \* 2;", m0)
sw1 = find(r"switch \(var7\) \{", a)
ctx = mkctx(var6="i", var7="i", var8="i", var9="S")
part1 = tr(SRC[a:sw1], ctx)
check(part1, "cocoa1")
# first switch cases (var10 int, var28 / var30 doubles declared in part1)
sw1_end = find(r"^        \}$", sw1)
case_src = SRC[sw1 + 1:sw1_end]
cases = []
cur = None
for l in case_src:
    s = l.strip()
    m = re.fullmatch(r"case (\d+):", s)
    if m:
        cur = (int(m.group(1)), [])
        cases.append(cur)
    elif s == "break;":
        continue
    elif s:
        cur[1].append(s)
sw_out = []
for n, body in cases:
    t = tr(body, ctx)
    check(t, "cocoa switch1")
    sw_out.append(f"{n} => {{")
    sw_out += t
    sw_out.append("}")
sw_out.append("_ => {}")
part1b = ["match var7 {"] + sw_out + ["}"]
a2 = find(r"double var32 = x \+ var28 / 16.0;", sw1_end)
sw2 = find(r"switch \(var7\) \{", a2)
part2 = tr(SRC[a2:sw2], ctx)
check(part2, "cocoa2")
sw2_end = find(r"^        \}$", sw2)
case_src = SRC[sw2 + 1:sw2_end]
cases, cur = [], None
for l in case_src:
    s = l.strip()
    m = re.fullmatch(r"case (\d+):", s)
    if m:
        cur = (int(m.group(1)), [])
        cases.append(cur)
    elif s == "break;":
        continue
    elif s:
        cur[1].append(s)
sw_out = []
for n, body in cases:
    # a `double varNN = x;` declared inside a case is local to it
    t = tr(body, ctx)
    check(t, "cocoa switch2")
    sw_out.append(f"{n} => {{")
    sw_out += t
    sw_out.append("}")
sw_out.append("_ => {}")
part2b = ["match var7 {"] + sw_out + ["}"]
b = find(r"^        return true;", sw2_end)
part3 = tr(SRC[sw2_end + 1:b], ctx)
check(part3, "cocoa3")
methods.append("""    pub(super) fn tesselate_cocoa(&mut self, id: i32, x: i32, y: i32, z: i32) -> bool {
        let l = self.light_color(x, y, z);
        self.tess.brightness(l);
        self.tess.color_f3(1.0, 1.0, 1.0);
        let var6 = self.world.get_metadata(x, y, z);
        let var7 = var6 & 3;
        let var8 = (var6 & 12) >> 2;
        let var9 = self.atlas.sprite(&format!("cocoa_stage_{}", var8.min(2)));
""" + "\n".join(fmt(part1 + part1b + part2 + part2b + part3)) + """
        true
    }
""")

# ---- piston head
m0 = find(r"private boolean tesselatePistonHead")
sw = find(r"switch \(var7\) \{", m0)
sw_end = find(r"^        \}$", sw)
ctx = mkctx(var6="i", var7="i", var8="f", var9="f", var10="f", var11="f", var12="f", var13="d")
case_src = SRC[sw + 1:sw_end]
cases, cur = [], None
for l in case_src:
    s = l.strip()
    m = re.fullmatch(r"case (\d+):", s)
    if m:
        cur = (int(m.group(1)), [])
        cases.append(cur)
    elif s == "break;":
        continue
    elif s:
        cur[1].append(s)
sw_out = ["match var7 {"]
for n, body in cases:
    t = tr(body, ctx)
    check(t, "piston head")
    sw_out.append(f"{n} => {{")
    sw_out += t
    sw_out.append("}")
sw_out += ["_ => {}", "}"]
methods.append("""    pub(super) fn tesselate_piston_head(&mut self, id: i32, x: i32, y: i32, z: i32, is_short: bool) -> bool {
        let var6 = self.world.get_metadata(x, y, z);
        let var7 = var6 & 7;
        let var8 = 0.25f32;
        let var9 = 0.375f32;
        let var10 = 0.625f32;
        let var11 = self.block_brightness(id, x, y, z);
        let var12 = if is_short { 1.0f32 } else { 0.5f32 };
        let var13 = if is_short { 16.0f64 } else { 8.0f64 };
""" + "\n".join(fmt(sw_out)) + """
        self.reset_rotations();
        self.prepare(0.0, 0.0, 0.0, 1.0, 1.0, 1.0);
        true
    }
""")

text = """//! GENERATED by a typed Java-to-Rust translation of `BlockRenderer.java` (fire, redstone wire, tripwire, walls,
//! fence gates, cocoa, the piston head): every `as` cast follows Java's numeric promotion. Edited only by hand-fixing
//! the translator's output; do not reformat.
#![allow(unused_parens, unused_assignments, unused_mut, unused_variables, clippy::all)]

use super::*;

/// `FenceGateBlock.isOpen(metadata)`.
fn fence_gate_is_open(metadata: i32) -> bool {
    (metadata & 4) != 0
}

/// `HorizontalFacingBlock.getFacing(metadata)`.
fn h_facing(metadata: i32) -> i32 {
    metadata & 3
}

impl<'a, V: BlockView> BlockRenderer<'a, V> {
""" + "\n".join(methods) + "}\n"
open(str(__import__("pathlib").Path(__file__).resolve().parents[2] / "crates" / "client" / "src" / "block_renderer" / "generated.rs"), "w", encoding="utf-8").write(text)
print("ok", len(text.split("\n")), "lines")
