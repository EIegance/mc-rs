"""j2r: translate method bodies of the decompiled 1.6.4 sources (reference/, read-only) into Rust for the port.

A porting aid, not a general Java compiler: it handles the subset the structure-piece classes use (locals, if/else,
for/while with continue, switch without fall-through, ternaries, casts, int/float/double promotion, Block/Item
constants, StructurePiece helper calls) and emits `todo!()` with the Java text for anything else, so nothing is
silently wrong. Output is reviewed and then verified by the oracle tests like any hand port.

Usage (library): translate_method(java_source, class_name, method_name, ctx) -> Rust statements.
"""
import re
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
REF = ROOT / "reference" / "src" / "server" / "net" / "minecraft"


def _ids():
    blocks, items = {}, {}
    for m in re.finditer(r"public static final \w+ (\w+) = (?:\(\w+\))?new \w+\((\d+)", (REF / "block" / "Block.java").read_text(encoding="utf-8")):
        blocks[m.group(1)] = int(m.group(2))
    for m in re.finditer(r"public static (?:final )?\w+ (\w+) = (?:\(\w+\))?new \w+\((\d+)", (REF / "item" / "Item.java").read_text(encoding="utf-8")):
        items[m.group(1)] = int(m.group(2)) + 256
    # items assigned in the static initializer (GOLDEN_APPLE, ...)
    for m in re.finditer(r"^\s+([A-Z][A-Z0-9_]*) = (?:\(\w+\))?new \w+\((\d+)", (REF / "item" / "Item.java").read_text(encoding="utf-8"), re.M):
        items.setdefault(m.group(1), int(m.group(2)) + 256)
    return blocks, items


BLOCKS, ITEMS = _ids()

TOKEN = re.compile(r"""
    (?P<ws>\s+|//[^\n]*|/\*.*?\*/)
  | (?P<num>\d+\.\d*(?:[eE][+-]?\d+)?[FfDd]?|\d+[eE][+-]?\d+[FfDd]?|0x[0-9a-fA-F]+L?|\d+[LlFfDd]?)
  | (?P<str>"(?:\\.|[^"\\])*")
  | (?P<chr>'(?:\\.|[^'\\])')
  | (?P<id>[A-Za-z_$][\w$]*)
  | (?P<op>>>>=|<<=|>>=|>>>|\+\+|--|&&|\|\||==|!=|<=|>=|\+=|-=|\*=|/=|%=|&=|\|=|\^=|<<|>>|->|[-+*/%<>=!&|^~?:;,.(){}\[\]])
""", re.S | re.X)


class Tok:
    def __init__(self, kind, text):
        self.kind, self.text = kind, text

    def __repr__(self):
        return self.text


def tokenize(src):
    out, i = [], 0
    while i < len(src):
        m = TOKEN.match(src, i)
        if not m:
            raise ValueError(f"cannot tokenize at {src[i:i+30]!r}")
        i = m.end()
        if m.lastgroup != "ws":
            out.append(Tok(m.lastgroup, m.group()))
    return out


class Untranslatable(Exception):
    pass


def snake(name):
    s = re.sub(r"(?<=[a-z0-9])([A-Z])", r"_\1", name)
    return s.lower()


# Java binary operator precedence (higher binds tighter)
PREC = {"||": 1, "&&": 2, "|": 3, "^": 4, "&": 5, "==": 6, "!=": 6, "<": 7, ">": 7, "<=": 7, ">=": 7,
        "<<": 8, ">>": 8, ">>>": 8, "+": 9, "-": 9, "*": 10, "/": 10, "%": 10}
NUMERIC_RANK = {"i32": 1, "i64": 2, "f32": 3, "f64": 4}


class Expr:
    def __init__(self, code, ty, prec=100):
        self.code, self.ty, self.prec = code, ty, prec

    def wrap(self, p):
        return self.code if self.prec >= p else f"({self.code})"

    def as_ty(self, ty):
        if self.ty == ty or ty is None or self.ty is None:
            return self.code
        return f"{self.wrap(11)} as {ty}"


class Ctx:
    """Translation context: the Rust names of Java variables/fields/methods and their types."""

    def __init__(self, fields=None, methods=None, consts=None, base="self.base", locals_=None, plain=False):
        # plain: emit + - * on ints as plain operators (for code whose ints cannot overflow, e.g. structure
        # coordinates); otherwise Java's wrapping semantics
        self.fields = fields or {}      # java field -> (rust expr, type)
        self.methods = methods or {}    # java method -> (rust template with {args}, return type, arg types)
        self.consts = consts or {}      # Class.NAME or NAME -> (rust, type)
        self.base = base
        self.scopes = [dict(locals_ or {})]
        self.label = 0
        self.plain = plain

    def var(self, name):
        for s in reversed(self.scopes):
            if name in s:
                return s[name]
        return None


class Parser:
    def __init__(self, toks, ctx):
        self.t, self.i, self.ctx = toks, 0, ctx

    def peek(self, k=0):
        return self.t[self.i + k] if self.i + k < len(self.t) else Tok("eof", "")

    def take(self, text=None):
        tok = self.peek()
        if text is not None and tok.text != text:
            raise Untranslatable(f"expected {text!r}, got {tok.text!r}")
        self.i += 1
        return tok

    # ---------------- expressions
    def expr(self):
        return self.assignment()

    def assignment(self):
        lhs = self.ternary()
        tok = self.peek()
        if tok.text in ("=", "+=", "-=", "*=", "/=", "%=", "|=", "&=", "^=", "<<=", ">>="):
            self.take()
            rhs = self.assignment()
            if tok.text == "=":
                return Expr(f"{lhs.code} = {rhs.as_ty(lhs.ty)}", lhs.ty, 0)
            op = tok.text[:-1]
            if lhs.ty in ("i32", "i64") and rhs.ty in ("f32", "f64"):
                # Java compound assignment narrows: x += 0.5 is x = (int)(x + 0.5)
                return Expr(f"{lhs.code} = ({lhs.code} as {rhs.ty} {op} {rhs.wrap(10)}) as {lhs.ty}", lhs.ty, 0)
            if op in ("+", "-", "*") and lhs.ty in ("i32", "i64") and not self.ctx.plain:
                fn = {"+": "wrapping_add", "-": "wrapping_sub", "*": "wrapping_mul"}[op]
                return Expr(f"{lhs.code} = {lhs.code}.{fn}({rhs.as_ty(lhs.ty)})", lhs.ty, 0)
            return Expr(f"{lhs.code} {tok.text} {rhs.as_ty(lhs.ty)}", lhs.ty, 0)
        return lhs

    def ternary(self):
        cond = self.binary(1)
        if self.peek().text == "?":
            self.take()
            a = self.assignment()
            self.take(":")
            b = self.assignment()
            ty = self.promote(a.ty, b.ty) if a.ty in NUMERIC_RANK and b.ty in NUMERIC_RANK else a.ty
            return Expr(f"if {cond.code} {{ {a.as_ty(ty)} }} else {{ {b.as_ty(ty)} }}", ty, 0)
        return cond

    @staticmethod
    def promote(a, b):
        if a not in NUMERIC_RANK or b not in NUMERIC_RANK:
            return a or b
        return a if NUMERIC_RANK[a] >= NUMERIC_RANK[b] else b

    def binary(self, minp):
        lhs = self.unary()
        while True:
            op = self.peek().text
            p = PREC.get(op)
            if p is None or p < minp or self.peek().kind != "op":
                return lhs
            self.take()
            rhs = self.binary(p + 1)
            lhs = self.combine(op, lhs, rhs, p)

    def combine(self, op, a, b, p):
        if op in ("&&", "||"):
            return Expr(f"{a.wrap(p)} {op} {b.wrap(p + 1)}", "bool", p)
        if op in ("==", "!=", "<", ">", "<=", ">="):
            ty = self.promote(a.ty, b.ty)
            if a.ty == "bool" or b.ty == "bool" or a.ty is None or b.ty is None:
                return Expr(f"{a.wrap(p + 1)} {op} {b.wrap(p + 1)}", "bool", p)
            return Expr(f"{self.cast(a, ty, p + 1)} {op} {self.cast(b, ty, p + 1)}", "bool", p)
        if op in ("&", "|", "^") and (a.ty == "bool" or b.ty == "bool"):
            return Expr(f"{a.wrap(p)} {op} {b.wrap(p + 1)}", "bool", p)
        if op in ("<<", ">>", ">>>"):
            if op == ">>>":
                ty = a.ty or "i32"
                ut = "u32" if ty == "i32" else "u64"
                return Expr(f"(({a.wrap(11)} as {ut}) >> {b.wrap(11)}) as {ty}", ty, p)
            return Expr(f"{a.wrap(p)} {op} {b.wrap(p + 1)}", a.ty, p)
        ty = self.promote(a.ty, b.ty)
        ca, cb = self.cast(a, ty, p), self.cast(b, ty, p + 1)
        if ty in ("i32", "i64") and op in ("+", "-", "*") and not self.ctx.plain:
            fn = {"+": "wrapping_add", "-": "wrapping_sub", "*": "wrapping_mul"}[op]
            return Expr(f"{self.cast(a, ty, 11)}.{fn}({b.as_ty(ty)})", ty, 11)
        return Expr(f"{ca} {op} {cb}", ty, p)

    @staticmethod
    def cast(e, ty, p):
        if e.ty == ty or ty is None or e.ty is None or ty == "bool":
            return e.wrap(p)
        return f"({e.wrap(11)} as {ty})"

    def unary(self):
        tok = self.peek()
        if tok.text == "!":
            self.take()
            e = self.unary()
            return Expr(f"!{e.wrap(12)}", "bool", 12)
        if tok.text == "-":
            self.take()
            e = self.unary()
            if e.ty in ("i32", "i64") and re.fullmatch(r"\d+", e.code):
                return Expr(f"-{e.code}", e.ty, 12)
            if e.ty in ("i32", "i64") and not self.ctx.plain:
                return Expr(f"{e.wrap(11)}.wrapping_neg()", e.ty, 11)
            return Expr(f"-{e.wrap(12)}", e.ty, 12)
        if tok.text == "~":
            self.take()
            e = self.unary()
            return Expr(f"!{e.wrap(12)}", e.ty, 12)
        if tok.text in ("++", "--"):
            raise Untranslatable("prefix increment in an expression")
        if tok.text == "(" and self.is_cast():
            self.take()
            jt = self.take().text
            self.take(")")
            e = self.unary()
            rt = {"int": "i32", "float": "f32", "double": "f64", "long": "i64", "byte": "i8", "short": "i16", "char": "u16"}.get(jt)
            if rt is None:
                # reference casts are no-ops here
                return e
            if rt in ("i8", "i16", "u16"):
                return Expr(f"({e.wrap(11)} as {rt} as i32)", "i32", 100)
            return Expr(f"{e.wrap(11)} as {rt}", rt, 11)
        return self.postfix()

    def is_cast(self):
        a, b = self.peek(1), self.peek(2)
        return b.text == ")" and a.kind == "id" and (a.text in ("int", "float", "double", "long", "byte", "short", "char") or (a.text[0].isupper() and self.peek(3).kind in ("id", "num") or self.peek(3).text == "("))

    def args(self):
        self.take("(")
        out = []
        while self.peek().text != ")":
            out.append(self.expr())
            if self.peek().text == ",":
                self.take()
        self.take(")")
        return out

    def postfix(self):
        e = self.primary()
        while True:
            tok = self.peek()
            if tok.text == "[":
                self.take()
                idx = self.expr()
                self.take("]")
                ety = {"[bool]": "bool", "[i32]": "i32"}.get(e.ty, None)
                e = Expr(f"{e.wrap(100)}[{idx.as_ty('i32')} as usize]", ety, 100)
            elif tok.text in ("++", "--"):
                self.take()
                op = "+=" if tok.text == "++" else "-="
                e = Expr(f"{e.code} {op} 1", e.ty, 0)
            else:
                return e

    def primary(self):
        tok = self.take()
        c = self.ctx
        if tok.kind == "num":
            t = tok.text
            if t.endswith(("F", "f")):
                v = t[:-1]
                return Expr(f"{v if '.' in v or 'e' in v.lower() else v + '.0'}f32", "f32")
            if t.endswith(("D", "d")):
                v = t[:-1]
                return Expr(f"{v if '.' in v or 'e' in v.lower() else v + '.0'}f64", "f64")
            if t.endswith(("L", "l")):
                return Expr(f"{t[:-1]}i64", "i64")
            if "." in t or "e" in t.lower():
                return Expr(f"{t}f64", "f64")
            return Expr(t, "i32")
        if tok.kind == "str":
            return Expr(tok.text, "str")
        if tok.text == "(":
            e = self.expr()
            self.take(")")
            return Expr(f"({e.code})", e.ty, 100)
        if tok.text in ("true", "false"):
            return Expr(tok.text, "bool")
        if tok.text == "null":
            return Expr("None", None)
        if tok.kind != "id":
            raise Untranslatable(f"unexpected {tok.text!r}")
        name = tok.text
        # Block.X.id / Item.X.id
        if name in ("Block", "Item") and self.peek().text == "." and self.peek(2).text == "." and self.peek(3).text == "id":
            self.take()
            const = self.take().text
            self.take(".")
            self.take()
            table = BLOCKS if name == "Block" else ITEMS
            if const not in table:
                raise Untranslatable(f"unknown {name}.{const}")
            return Expr(str(table[const]), "i32")
        if name == "this" and self.peek().text == ".":
            self.take()
            member = self.take().text
            if self.peek().text == "(":
                return self.call(member, self.args())
            return self.field(member)
        # static Class.member / qualified constants
        if self.peek().text == "." and name[0].isupper():
            key = name
            while self.peek().text == "." and self.peek(1).kind == "id":
                self.take()
                key += "." + self.take().text
            if self.peek().text == "(":
                return self.call(key, self.args())
            if key in c.consts:
                code, ty = c.consts[key]
                return Expr(code, ty)
            raise Untranslatable(f"unknown constant {key}")
        if self.peek().text == "(":
            return self.call(name, self.args())
        v = c.var(name)
        if v is not None:
            e = Expr(v[0], v[1])
        elif name in c.fields:
            e = Expr(*c.fields[name])
        elif name in c.consts:
            e = Expr(*c.consts[name])
        else:
            raise Untranslatable(f"unknown name {name}")
        # instance member access on a local (e.g. bounds.minX, var.x)
        while self.peek().text == "." and self.peek(1).kind == "id":
            self.take()
            member = self.take().text
            if self.peek().text == "(":
                return self.method_on(e, member, self.args())
            e = self.member(e, member)
        return e

    def field(self, member):
        c = self.ctx
        if member == "bounds":
            e = Expr(f"{c.base}.bounds", "box")
        elif member in c.fields:
            e = Expr(*c.fields[member])
        else:
            raise Untranslatable(f"unknown field this.{member}")
        while self.peek().text == "." and self.peek(1).kind == "id":
            self.take()
            m = self.take().text
            if self.peek().text == "(":
                return self.method_on(e, m, self.args())
            e = self.member(e, m)
        return e

    def member(self, e, m):
        if e.ty == "box":
            return Expr(f"{e.code}.{snake(m)}", "i32")
        if m == "length":
            return Expr(f"({e.code}.len() as i32)", "i32", 100)
        raise Untranslatable(f"member {m} of {e.code} ({e.ty})")

    def method_on(self, e, m, args):
        a = ", ".join(x.as_ty("i32") if x.ty == "i32" else x.code for x in args)
        if e.code == "world":
            table = {"getBlock": ("world.get_block({a})", "i32"), "getBlockMetadata": ("world.get_block_metadata({a})", "i32"),
                     "isAir": ("world.is_air({a})", "bool"), "setBlockWithMetadata": ("world.set_block_with_metadata({a})", "bool"),
                     "getHeight": ("world.get_height({a})", "i32"), "getSurfaceHeight": ("world.get_surface_height({a})", "i32")}
            if m in table:
                code, ty = table[m]
                return Expr(code.format(a=a), ty)
            if m == "getMaterial":
                raise Untranslatable("getMaterial (needs a predicate)")
        if e.code == "random":
            table = {"nextInt": ("random.next_int_bounded({a})", "i32"), "nextFloat": ("random.next_float()", "f32"),
                     "nextBoolean": ("random.next_boolean()", "bool"), "nextDouble": ("random.next_double()", "f64")}
            if m in table:
                code, ty = table[m]
                return Expr(code.format(a=a), ty)
        if e.ty == "box":
            table = {"contains": ("{e}.contains({a})", "bool"), "getSpanX": ("{e}.span_x()", "i32"), "getSpanY": ("{e}.span_y()", "i32"),
                     "getSpanZ": ("{e}.span_z()", "i32"), "getCenterX": ("{e}.center_x()", "i32"), "getCenterZ": ("{e}.center_z()", "i32")}
            if m in table:
                code, ty = table[m]
                return Expr(code.format(e=e.code, a=a), ty)
        raise Untranslatable(f"method {e.code}.{m}")

    def call(self, name, args):
        c = self.ctx
        key = f"{name}/{len(args)}"
        if key in c.methods or name in c.methods:
            template, ty, argtys = c.methods[key if key in c.methods else name]
            conv = []
            for k, x in enumerate(args):
                want = argtys[k] if k < len(argtys) else None
                conv.append(x.as_ty(want) if want else x.code)
            return Expr(template.format(*conv, base=c.base), ty, 100)
        if name in ("Math.max", "Math.min"):
            ty = self.promote(args[0].ty, args[1].ty)
            fn = "max" if name.endswith("max") else "min"
            return Expr(f"({args[0].as_ty(ty)}).{fn}({args[1].as_ty(ty)})", ty, 100)
        if name == "Math.abs":
            return Expr(f"({args[0].code}).abs()", args[0].ty, 100)
        raise Untranslatable(f"call {name}")

    # ---------------- statements
    def block(self, indent):
        self.take("{")
        out = []
        self.ctx.scopes.append({})
        while self.peek().text != "}":
            out.extend(self.statement(indent))
        self.take("}")
        self.ctx.scopes.pop()
        return out

    def body(self, indent):
        if self.peek().text == "{":
            return self.block(indent)
        self.ctx.scopes.append({})
        out = self.statement(indent)
        self.ctx.scopes.pop()
        return out

    def statement(self, ind):
        pad = "    " * ind
        tok = self.peek()
        start = self.i
        try:
            return self._statement(ind, pad, tok)
        except Untranslatable as e:
            # skip to the end of this statement and leave a todo with the Java text
            self.i = start
            depth = 0
            while True:
                t = self.take()
                if t.kind == "eof":
                    break
                if t.text == "{":
                    depth += 1
                elif t.text == "}":
                    depth -= 1
                    if depth == 0:
                        break
                elif t.text == ";" and depth == 0:
                    break
            java = " ".join(x.text for x in self.t[start:self.i])
            return [f"{pad}todo!(\"j2r: {str(e)}\"); // {java[:200]}"]

    def _statement(self, ind, pad, tok):
        jtypes = {"int": "i32", "float": "f32", "double": "f64", "boolean": "bool", "long": "i64", "byte": "i32", "short": "i32"}
        if tok.text in jtypes and self.peek(1).kind == "id":
            self.take()
            ty = jtypes[tok.text]
            out = []
            while True:
                name = self.take().text
                if self.peek().text == "=":
                    self.take()
                    e = self.expr()
                    out.append(f"{pad}let mut {name}: {ty} = {e.as_ty(ty)};")
                else:
                    out.append(f"{pad}let mut {name}: {ty};")
                self.ctx.scopes[-1][name] = (name, ty)
                if self.peek().text == ",":
                    self.take()
                    continue
                break
            self.take(";")
            return out
        if tok.text == "if":
            self.take()
            self.take("(")
            cond = self.expr()
            self.take(")")
            out = [f"{pad}if {cond.code} {{"] + self.body(ind + 1)
            while self.peek().text == "else":
                self.take()
                if self.peek().text == "if":
                    self.take()
                    self.take("(")
                    cond = self.expr()
                    self.take(")")
                    out += [f"{pad}}} else if {cond.code} {{"] + self.body(ind + 1)
                else:
                    out += [f"{pad}}} else {{"] + self.body(ind + 1)
                    break
            return out + [f"{pad}}}"]
        if tok.text == "for":
            simple = self.simple_for(ind, pad)
            if simple is not None:
                return simple
            self.take()
            self.take("(")
            self.ctx.scopes.append({})
            init = [] if self.peek().text == ";" else self._statement(ind + 1, pad + "    ", self.peek())
            if not init:
                self.take(";")
            cond = self.expr() if self.peek().text != ";" else Expr("true", "bool")
            self.take(";")
            updates = []
            while self.peek().text != ")":
                updates.append(self.expr().code + ";")
                if self.peek().text == ",":
                    self.take()
            self.take(")")
            self.ctx.label += 1
            label = f"'c{self.ctx.label}"
            body = self.body(ind + 3)
            self.ctx.scopes.pop()
            body = [b.replace("continue; // j2r:loop", f"break {label};") for b in body]
            out = [f"{pad}{{"] + init + [f"{pad}    while {cond.code} {{", f"{pad}        {label}: {{"] + body
            out += [f"{pad}        }}"] + [f"{pad}        {u}" for u in updates] + [f"{pad}    }}", f"{pad}}}"]
            return self.fix_continue(out, label)
        if tok.text == "while":
            self.take()
            self.take("(")
            cond = self.expr()
            self.take(")")
            return [f"{pad}while {cond.code} {{"] + self.body(ind + 1) + [f"{pad}}}"]
        if tok.text == "return":
            self.take()
            if self.peek().text == ";":
                self.take()
                return [f"{pad}return;"]
            e = self.expr()
            self.take(";")
            return [f"{pad}return {e.code};"]
        if tok.text == "continue":
            self.take()
            self.take(";")
            return [f"{pad}continue; // j2r:loop"]
        if tok.text == "break":
            self.take()
            self.take(";")
            return [f"{pad}break;"]
        if tok.text == "{":
            return [f"{pad}{{"] + self.block(ind + 1) + [f"{pad}}}"]
        if tok.text == "switch":
            return self.switch(ind, pad)
        e = self.expr()
        self.take(";")
        code = e.code
        return [f"{pad}{code};"]

    def switch(self, ind, pad):
        """`switch` on ints or enum constants as a `match`: case groups, fall-through into the following group's
        statements until a break/return, `default` as the last arm."""
        self.take()
        self.take("(")
        sel = self.expr()
        self.take(")")
        self.take("{")
        groups = []  # (labels, statements tokens start/end, ends with break)
        while self.peek().text != "}":
            labels = []
            while self.peek().text in ("case", "default"):
                if self.take().text == "default":
                    labels.append("_")
                else:
                    neg = ""
                    if self.peek().text == "-":
                        self.take()
                        neg = "-"
                    t = self.take()
                    if t.kind == "num":
                        labels.append(neg + t.text)
                    else:
                        key = t.text
                        c = self.ctx.consts
                        hit = [v for k, v in c.items() if k == key or k.endswith("." + key)]
                        if not hit:
                            raise Untranslatable(f"case {key}")
                        labels.append(hit[0][0])
                self.take(":")
            start = self.i
            while self.peek().text not in ("case", "default", "}"):
                self.i = self.matching_end(self.i)
            groups.append((labels, start, self.i))
        self.take("}")
        end = self.i

        def stmts(k):
            """The statements run from group k on: its own, then the next group's while there is no break."""
            out = []
            while k < len(groups):
                _, a, b = groups[k]
                self.i = a
                broke = False
                self.ctx.scopes.append({})
                while self.i < b:
                    if self.peek().text == "break" and self.peek(1).text == ";":
                        self.i += 2
                        broke = True
                        break
                    out.extend(self.statement(ind + 2))
                    if out and out[-1].strip().startswith("return"):
                        broke = True
                        break
                self.ctx.scopes.pop()
                if broke:
                    break
                k += 1
            return out

        arms = []
        default_arm = None
        for k, (labels, _, _) in enumerate(groups):
            body = stmts(k)
            if "_" in labels:
                default_arm = body
            else:
                arms.append((" | ".join(labels), body))
        self.i = end
        out = [f"{pad}match {sel.code} {{"]
        for pat, body in arms:
            out += [f"{pad}    {pat} => {{"] + body + [f"{pad}    }}"]
        out += [f"{pad}    _ => {{"] + (default_arm or []) + [f"{pad}    }}"]
        return out + [f"{pad}}}"]

    def simple_for(self, ind, pad):
        """`for (int v = A; v <op> B; v++ / v-- / v += k)` with A, B plain and v not assigned in the body, as a Rust
        range loop (B is evaluated once: the callers' bounds are loop-invariant)."""
        t, i = self.t, self.i
        if not (t[i + 1].text == "(" and t[i + 2].text == "int" and t[i + 3].kind == "id" and t[i + 4].text == "="):
            return None
        v = t[i + 3].text
        # find the ; ; ) structure at depth 0
        j, depth, semis = i + 5, 0, []
        while True:
            x = t[j].text
            if x == "(":
                depth += 1
            elif x == ")":
                if depth == 0:
                    break
                depth -= 1
            elif x == ";" and depth == 0:
                semis.append(j)
            j += 1
        if len(semis) != 2:
            return None
        cond = t[semis[0] + 1:semis[1]]
        upd = [x.text for x in t[semis[1] + 1:j]]
        if not cond or cond[0].text != v or cond[1].text not in ("<", "<=", ">", ">="):
            return None
        if upd == [v, "++"]:
            step = 1
        elif upd == [v, "--"]:
            step = -1
        elif len(upd) == 3 and upd[0] == v and upd[1] in ("+=", "-=") and upd[2].isdigit():
            step = int(upd[2]) * (1 if upd[1] == "+=" else -1)
        else:
            return None
        # body must not assign v
        body_end = self.matching_end(j + 1)
        body = t[j + 1:body_end]
        for k, x in enumerate(body):
            if x.text == v and k + 1 < len(body) and body[k + 1].text in ("=", "+=", "-=", "++", "--"):
                return None
            if x.text in ("++", "--") and k + 1 < len(body) and body[k + 1].text == v:
                return None
        op = cond[1].text
        if (step > 0) != (op in ("<", "<=")):
            return None
        # parse A and B
        self.i = i + 5
        a = self.expr()
        assert self.i == semis[0]
        self.i = semis[0] + 3
        b = self.expr()
        assert self.i == semis[1], (self.i, semis)
        self.i = j + 1
        self.ctx.scopes.append({v: (v, "i32")})
        inner = self.body(ind + 1)
        self.ctx.scopes.pop()
        ac, bc = a.as_ty("i32"), b.as_ty("i32")
        if step > 0:
            rng = f"{ac}..={bc}" if op == "<=" else f"{ac}..{bc}"
            if step != 1:
                rng = f"({rng}).step_by({step})"
        else:
            # v from A down to B (exclusive for >)
            lo = bc if op == ">=" else f"{b.wrap(9)} + 1"
            rng = f"({lo}..={ac}).rev()"
            if step != -1:
                rng = f"{rng}.step_by({-step})"
        inner = [x.replace("continue; // j2r:loop", "continue;") for x in inner]
        return [f"{pad}for {v} in {rng} {{"] + inner + [f"{pad}}}"]

    def matching_end(self, k):
        """Index just past the statement starting at token k."""
        t = self.t
        if t[k].text == "{":
            depth = 0
            while True:
                if t[k].text == "{":
                    depth += 1
                elif t[k].text == "}":
                    depth -= 1
                    if depth == 0:
                        return k + 1
                k += 1
        depth = 0
        while True:
            if t[k].text in ("(", "{"):
                depth += 1
            elif t[k].text in (")", "}"):
                depth -= 1
            elif t[k].text == ";" and depth == 0:
                return k + 1
            k += 1

    @staticmethod
    def fix_continue(lines, label):
        return lines


def method_body(src, cls, method, nth=0):
    """The source text of the body of `method` inside nested class `cls` (by brace matching)."""
    ci = src.index(f"class {cls} ")
    pat = re.compile(r"(public|private|protected)?\s*(static\s+)?[\w<>\[\].]+\s+" + re.escape(method) + r"\s*\(")
    pos, k = ci, -1
    while True:
        m = pat.search(src, pos)
        if not m:
            raise KeyError(method)
        k += 1
        if k == nth:
            break
        pos = m.end()
    b = src.index("{", m.end())
    depth, i = 0, b
    while True:
        if src[i] == "{":
            depth += 1
        elif src[i] == "}":
            depth -= 1
            if depth == 0:
                return src[b:i + 1]
        i += 1


def translate_block(java_block, ctx, indent=2):
    p = Parser(tokenize(java_block), ctx)
    lines = p.block(indent)
    return "\n".join(lines)


if __name__ == "__main__":
    import sys
    print(f"{len(BLOCKS)} blocks, {len(ITEMS)} items")
    print(BLOCKS.get("STONE_BRICKS"), ITEMS.get("ENDER_PEARL"), ITEMS.get("RECORD_13"))
