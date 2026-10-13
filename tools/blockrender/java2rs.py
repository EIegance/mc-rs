"""A typed mini Java -> Rust translator for BlockRenderer tesselator bodies.

Expressions follow Java's numeric promotion (int < float < double), so every `as` cast Rust needs is derived, not
guessed. Unknown statements / calls come out as `TODO ...` lines for a hand fix. Usage as a module:

    body = translate(lines, env, tess_names)   # -> list of Rust lines
"""
import re

from pathlib import Path

J = str(Path(__file__).resolve().parents[2] / "reference" / "src" / "client" / "net" / "minecraft" / "client" / "render" / "block" / "BlockRenderer.java")

TOK = re.compile(r"\s*(?:(\d+\.\d*(?:[eE][-+]?\d+)?[fFdD]?|\.\d+[fFdD]?|\d+[fFdDlL]?)|([A-Za-z_]\w*)|(<<|>>|<=|>=|==|!=|&&|\|\||\+\+|--|[-+*/%<>=!&|^?:().,\[\]]))")


class Err(Exception):
    pass


def tokenize(s):
    pos, out = 0, []
    s = s.strip()
    while pos < len(s):
        m = TOK.match(s, pos)
        if not m:
            raise Err("bad token at: " + s[pos:])
        pos = m.end()
        if m.group(1) is not None:
            out.append(("num", m.group(1)))
        elif m.group(2) is not None:
            out.append(("id", m.group(2)))
        else:
            out.append(("op", m.group(3)))
    return out


RANK = {"i": 0, "f": 1, "d": 2}
RT = {"i": "i32", "f": "f32", "d": "f64", "b": "bool"}


def cast(code, frm, to):
    if frm == to:
        return code
    if frm == "b" or to == "b":
        raise Err(f"cast {frm}->{to}: {code}")
    return f"({code} as {RT[to]})"


def promote(a, b):
    if a not in RANK or b not in RANK:
        raise Err(f"promote {a},{b}")
    return a if RANK[a] >= RANK[b] else b


class Ctx:
    def __init__(self, env, calls, fields):
        self.env = env          # local name -> type
        self.calls = calls      # dotted prefix -> (rust fn, return type, [arg types or None])
        self.fields = fields    # dotted name -> (rust code, type)


class P:
    def __init__(self, toks, ctx):
        self.t, self.i, self.ctx = toks, 0, ctx

    def peek(self, k=0):
        return self.t[self.i + k] if self.i + k < len(self.t) else (None, None)

    def eat(self, v=None):
        tok = self.t[self.i]
        if v is not None and tok[1] != v:
            raise Err(f"expected {v} got {tok}")
        self.i += 1
        return tok

    # precedence climbing
    BIN = [["||"], ["&&"], ["|"], ["^"], ["&"], ["==", "!="], ["<", ">", "<=", ">="], ["<<", ">>"], ["+", "-"], ["*", "/", "%"]]

    def expr(self):
        c, t = self.binary(0)
        if self.peek()[1] == "?":
            self.eat("?")
            a, ta = self.expr()
            self.eat(":")
            b, tb = self.expr()
            if ta != tb:
                rt = promote(ta, tb)
                a, b = cast(a, ta, rt), cast(b, tb, rt)
                ta = rt
            return f"(if {c} {{ {a} }} else {{ {b} }})", ta
        return c, t

    def binary(self, lvl):
        if lvl == len(self.BIN):
            return self.unary()
        a, ta = self.binary(lvl + 1)
        while self.peek()[0] == "op" and self.peek()[1] in self.BIN[lvl]:
            op = self.eat()[1]
            b, tb = self.binary(lvl + 1)
            if op in ("&&", "||"):
                a, ta = f"({a} {op} {b})", "b"
            elif op in ("<<", ">>"):
                a, ta = f"({a} {op} {b})", ta
            elif op in ("&", "|", "^"):
                if ta == "b" and tb == "b":
                    a, ta = f"({a} {op} {b})", "b"
                else:
                    a, ta = f"({a} {op} {b})", "i"
            elif op in ("==", "!=", "<", ">", "<=", ">="):
                if ta == "b":
                    a, ta = f"({a} {op} {b})", "b"
                else:
                    rt = promote(ta, tb)
                    a, ta = f"({cast(a, ta, rt)} {op} {cast(b, tb, rt)})", "b"
            else:
                rt = promote(ta, tb)
                a, ta = f"({cast(a, ta, rt)} {op} {cast(b, tb, rt)})", rt
        return a, ta

    def unary(self):
        tok = self.peek()
        if tok == ("op", "-"):
            self.eat()
            c, t = self.unary()
            return f"(-{c})", t
        if tok == ("op", "!"):
            self.eat()
            c, t = self.unary()
            return f"(!{c})", "b"
        if tok == ("op", "("):
            # cast?
            n = self.peek(1)
            if n[0] == "id" and n[1] in ("float", "double", "int") and self.peek(2) == ("op", ")"):
                self.eat()
                ty = self.eat()[1]
                self.eat(")")
                c, t = self.unary()
                to = {"float": "f", "double": "d", "int": "i"}[ty]
                if t == "b":
                    raise Err("bool cast")
                return cast(c, t, to), to
        return self.postfix()

    def postfix(self):
        c, t = self.primary()
        return c, t

    def primary(self):
        tok = self.eat()
        if tok[0] == "num":
            s = tok[1]
            if s[-1] in "fF":
                return s[:-1] + ("f32" if "." in s[:-1] else ".0f32"), "f"
            if s[-1] in "dD":
                return s[:-1] + ("" if "." in s[:-1] else ".0"), "d"
            if "." in s or "e" in s.lower():
                return s, "d"
            return s, "i"
        if tok[1] == "(":
            c, t = self.expr()
            self.eat(")")
            return f"({c})", t
        if tok[0] == "id":
            name = tok[1]
            if name in ("true", "false"):
                return name, "b"
            # dotted chain
            chain = name
            while self.peek() == ("op", ".") and self.peek(1)[0] == "id":
                self.eat()
                chain += "." + self.eat()[1]
            if self.peek() == ("op", "("):
                self.eat()
                args = []
                if self.peek() != ("op", ")"):
                    while True:
                        args.append(self.expr())
                        if self.peek() == ("op", ","):
                            self.eat()
                            continue
                        break
                self.eat(")")
                return self.call(chain, args)
            return self.ident(chain)
        raise Err(f"unexpected {tok}")

    def ident(self, chain):
        if chain in self.ctx.env:
            return chain, self.ctx.env[chain]
        if chain in self.ctx.fields:
            return self.ctx.fields[chain]
        base = chain.split(".")[0]
        raise Err("unknown identifier " + chain)

    def call(self, chain, args):
        # exact then by method name on a known receiver type
        if chain in self.ctx.calls:
            fn, rt, ats = self.ctx.calls[chain]
            return self.emit_call(fn, rt, ats, args, None)
        parts = chain.split(".")
        recv, meth = ".".join(parts[:-1]), parts[-1]
        if recv in self.ctx.env or recv in self.ctx.fields:
            key = "*." + meth
            if key in self.ctx.calls:
                fn, rt, ats = self.ctx.calls[key]
                rc = recv if recv in self.ctx.env else self.ctx.fields[recv][0]
                return self.emit_call(fn, rt, ats, args, rc)
        raise Err(f"unknown call {chain}({len(args)})")

    def emit_call(self, fn, rt, ats, args, recv):
        out = []
        for i, (c, t) in enumerate(args):
            want = ats[i] if ats and i < len(ats) else None
            out.append(cast(c, t, want) if want else c)
        if recv is not None:
            return f"{recv}.{fn}({', '.join(out)})", rt
        return f"{fn}({', '.join(out)})", rt


def parse_expr(s, ctx):
    p = P(tokenize(s), ctx)
    c, t = p.expr()
    if p.i != len(p.t):
        raise Err("trailing tokens in: " + s)
    return c, t


DECL = re.compile(r"^(float|double|int|boolean)\s+(\w+)\s*=\s*(.*);$")
ASSIGN = re.compile(r"^(\w+)\s*(\+=|-=|\*=|/=|=)\s*(.*);$")
INCR = re.compile(r"^(\w+)(\+\+|--);$")
JT = {"float": "f", "double": "d", "int": "i", "boolean": "b"}


def join_lines(lines):
    out, cur = [], ""
    for l in lines:
        t = l.strip()
        if not t:
            continue
        cur = (cur + " " + t) if cur else t
        if cur.endswith((";", "{", "}", ":")):
            out.append(cur)
            cur = ""
    if cur:
        out.append(cur)
    return out


def translate(lines, ctx, tess):
    """lines: stripped Java statements. tess: names of Tesselator variables."""
    lines = join_lines(lines)
    # pass 1: find names assigned after their declaration (need `mut`)
    assigned = set()
    seen = set()
    for l in lines:
        s = l.strip()
        m = DECL.match(s)
        if m:
            seen.add(m.group(2))
            continue
        m = ASSIGN.match(s)
        if m and m.group(1) in seen:
            assigned.add(m.group(1))
        m = INCR.match(s)
        if m:
            assigned.add(m.group(1))
    out = []
    for l in lines:
        s = l.strip()
        if not s:
            continue
        try:
            out.append(stmt(s, ctx, tess, assigned))
        except Err as e:
            out.append(f"TODO({e}): {s}")
    return fix_switch(out)


def pre(s):
    s = s.replace("block.getLightColor(this.world, ", "LC(")
    s = s.replace("block.shouldRenderFace(this.world, ", "SRF(block.id, ")
    s = s.replace("this.world.getHeight()", "256")
    s = s.replace("(this.world, ", "(")
    return s


FACE = {"Bottom": "bottom", "Top": "top", "North": "north", "South": "south", "West": "west", "East": "east"}
FIELDS = {"renderFaceAlways": "render_face_always", "topFaceRotation": "top_face_rotation", "bottomFaceRotation": "bottom_face_rotation",
          "northFaceRotation": "north_face_rotation", "southFaceRotation": "south_face_rotation", "westFaceRotation": "west_face_rotation",
          "eastFaceRotation": "east_face_rotation", "renderFlipped": "render_flipped"}


def stmt(s, ctx, tess, assigned):
    s = pre(s)
    m = re.fullmatch(r"switch \((.*)\) \{", s)
    if m:
        c, t = parse_expr(m.group(1), ctx)
        return f"match {c} {{"
    m = re.fullmatch(r"case (-?\d+):", s)
    if m:
        return f"@CASE {m.group(1)}"
    if s == "default:":
        return "@CASE _"
    if s == "break;":
        return "@BREAK"
    m = re.fullmatch(r"this\.(\w+) = (true|false|\d+);", s)
    if m and m.group(1) in FIELDS:
        return f"self.{FIELDS[m.group(1)]} = {m.group(2)};"
    if s == "this.clearForcedSprite();":
        return "self.forced_sprite = None;"
    m = re.fullmatch(r"this\.setForcedSprite\((\w+)\);", s)
    if m:
        return f"self.forced_sprite = Some({m.group(1)});"
    m = re.fullmatch(r"this\.tesselateBlock\(block, (.*)\);", s)
    if m:
        a = [parse_expr(x, ctx) for x in split_args(m.group(1))]
        return f"self.tesselate_block(id, {', '.join(cast(c, t, 'i') for c, t in a)});"
    m = re.fullmatch(r"this\.prepare\((.*)\);", s)
    if m:
        a = [parse_expr(x, ctx) for x in split_args(m.group(1))]
        assert len(a) == 6, s
        return f"self.prepare({', '.join(cast(c, t, 'd') for c, t in a)});"
    m = re.fullmatch(r"this\.tesselate(Bottom|Top|North|South|West|East)Face\(block, (.*)\);", s)
    if m:
        args = split_args(m.group(2))
        a = [parse_expr(x, ctx) for x in args[:3]]
        return f"self.tesselate_{FACE[m.group(1)]}_face({', '.join(cast(c, t, 'd') for c, t in a)}, {args[3]});"
    m = re.fullmatch(r"this\.tesselateTorch\(block, (.*)\);", s)
    if m:
        a = [parse_expr(x, ctx) for x in split_args(m.group(1))]
        return f"self.tesselate_torch(id, {', '.join(cast(c, t, 'd') for c, t in a[:6])}, {cast(a[6][0], a[6][1], 'i')});"
    m = re.fullmatch(r"this\.(tesselatePiston(?:SideX|SideY|SideZ))\((.*)\);", s)
    if m:
        a = [parse_expr(x, ctx) for x in split_args(m.group(2))]
        nm = {"tesselatePistonSideX": "piston_side_x", "tesselatePistonSideY": "piston_side_y", "tesselatePistonSideZ": "piston_side_z"}[m.group(1)]
        ty = ["d"] * 6 + ["f", "d"]
        return f"self.{nm}({', '.join(cast(c, t, w) for (c, t), w in zip(a, ty))});"
    m = re.fullmatch(r"block\.updateShape\(x, y, z\);", s)
    if m:
        return "self.update_block_shape(id, x, y, z);"
    m = DECL.match(s)
    if m:
        ty, name, e = m.groups()
        c, t = parse_expr(e, ctx)
        want = JT[ty]
        if want != "b":
            c = cast(c, t, want)
        ctx.env[name] = want
        return f"let mut {name}: {RT[want]} = {c};"
    m = INCR.match(s)
    if m:
        n, op = m.groups()
        return f"{n} {'+=' if op == '++' else '-='} 1;"
    m = ASSIGN.match(s)
    if m and m.group(1) in ctx.env:
        n, op, e = m.groups()
        c, t = parse_expr(e, ctx)
        T = ctx.env[n]
        if T == "S":
            return f"{n} = {c};"
        if op == "=":
            return f"{n} = {cast(c, t, T) if T != 'b' else c};"
        bop = op[0]
        rt = promote(T, t)
        return f"{n} = {cast(f'({cast(n, T, rt)} {bop} {cast(c, t, rt)})', rt, T)};"
    m = re.fullmatch(r"if \((.*)\) \{", s)
    if m:
        c, t = parse_expr(m.group(1), ctx)
        return f"if {c} {{"
    m = re.fullmatch(r"\} else if \((.*)\) \{", s)
    if m:
        c, t = parse_expr(m.group(1), ctx)
        return f"}} else if {c} {{"
    if s in ("} else {", "}"):
        return s
    # tesselator calls
    for tn in tess:
        m = re.fullmatch(re.escape(tn) + r"\.(\w+)\((.*)\);", s)
        if m:
            meth, a = m.groups()
            args = split_args(a)
            ca = [parse_expr(x, ctx) for x in args]
            if meth == "vertex":
                return f"self.tess.vertex_uv({', '.join(cast(c, t, 'd') for c, t in ca)});"
            if meth == "color":
                return f"self.tess.color_f3({', '.join(cast(c, t, 'f') for c, t in ca)});"
            if meth == "brightness":
                return f"self.tess.brightness({cast(ca[0][0], ca[0][1], 'i')});"
            raise Err("tesselator method " + meth)
    m = re.fullmatch(r"this\.(tesselate\w+)\((.*)\);", s)
    if m:
        raise Err("call " + m.group(1))
    raise Err("statement")


def split_args(s):
    out, depth, cur = [], 0, ""
    for ch in s:
        if ch == "(":
            depth += 1
        elif ch == ")":
            depth -= 1
        if ch == "," and depth == 0:
            out.append(cur.strip())
            cur = ""
        else:
            cur += ch
    if cur.strip():
        out.append(cur.strip())
    return out


def fix_switch(out):
    res, stack = [], []   # stack of "open case" flags per switch
    for l in out:
        if l.startswith("match ") and l.endswith("{"):
            stack.append(False)
            res.append(l)
        elif l.startswith("@CASE"):
            if stack[-1]:
                res.append("}")
            res.append(l.split(" ", 1)[1] + " => {")
            stack[-1] = True
        elif l == "@BREAK":
            continue
        elif l == "}" and stack and stack[-1] is not None and _closes_switch(res, stack):
            res.append("}")
            res.append("_ => {}" if not any(r.startswith("_ =>") for r in res[-200:]) else "")
            res.append("}")
            stack.pop()
        else:
            res.append(l)
    return [r for r in res if r != ""]


def _closes_switch(res, stack):
    # a bare "}" closes the switch when the innermost block opened is the match (tracked by brace counting)
    depth = 0
    for r in reversed(res):
        if r.endswith("{"):
            if depth == 0:
                return r.startswith("match ") or r.endswith("=> {")
            depth -= 1
        elif r == "}" or r.startswith("} else"):
            depth += 1 if r == "}" else 0
    return False


def java_lines(a, b):
    return open(J, encoding="utf-8").read().split("\n")[a - 1:b]


def default_ctx():
    calls = {
        "this.world.getBlock": ("self.world.get_block", "i", ["i", "i", "i"]),
        "this.world.getBlockMetadata": ("self.world.get_metadata", "i", ["i", "i", "i"]),
        "this.world.isSolidBlock": ("self.is_solid_block", "b", ["i", "i", "i"]),
        "this.world.isAir": ("self.is_air_at", "b", ["i", "i", "i"]),
        "this.world.hasSolidTop": ("self.has_solid_top", "b", ["i", "i", "i"]),
        "block.getLightColor": (None, "i", None),
        "*.getUMin": ("u_min", "f", []),
        "*.getUMax": ("u_max", "f", []),
        "*.getVMin": ("v_min", "f", []),
        "*.getVMax": ("v_max", "f", []),
        "*.getU": ("get_u", "f", ["d"]),
        "*.getV": ("get_v", "f", ["d"]),
        "Math.sin": ("mc_jvm::strict_trig::sin", "d", ["d"]),
        "Math.cos": ("mc_jvm::strict_trig::cos", "d", ["d"]),
        "Math.max": ("std::cmp::max", "i", ["i", "i"]),
        "LC": ("self.light_color", "i", ["i", "i", "i"]),
        "SRF": ("self.should_render_face", "b", ["i", "i", "i", "i", "i"]),
        "Block.FIRE.isFlammable": ("self.fire_flammable_at", "b", ["i", "i", "i"]),
    }
    fields = {
        "this.minX": ("self.min_x", "d"), "this.maxX": ("self.max_x", "d"),
        "this.minY": ("self.min_y", "d"), "this.maxY": ("self.max_y", "d"),
        "this.minZ": ("self.min_z", "d"), "this.maxZ": ("self.max_z", "d"),
        "Math.PI": ("std::f64::consts::PI", "d"),
        "block.id": ("id", "i"),
    }
    env = {"x": "i", "y": "i", "z": "i"}
    return Ctx(env, calls, fields)
