"""gen_packets.py: Rust packet codecs from the decompiled 1.6.4 packet classes (simple statement shapes only).

Packets whose read/write/getSize use anything else are listed as MANUAL and written by hand. Output:
crates/mc-net/src/packets_gen.rs (pub struct per packet + impl Packet) and the manual list on stdout.
"""
import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
SRC = ROOT / "reference/src/server/net/minecraft/network/packet"

TYPES = {"int": "i32", "byte": "i8", "short": "i16", "long": "i64", "float": "f32", "double": "f64", "boolean": "bool",
         "String": "JString", "byte[]": "Vec<u8>", "int[]": "Vec<i32>", "ItemStack": "Option<ItemStack>"}
TYPES["ItemStack"] = "Option<NetItem>"
DEFAULT = {"i32": "0", "i8": "0", "i16": "0", "i64": "0", "f32": "0.0", "f64": "0.0", "bool": "false",
           "JString": "JString::default()", "Vec<u8>": "Vec::new()", "Vec<i32>": "Vec::new()", "Option<NetItem>": "None"}
READ = {"readInt": ("int", "i32"), "readByte": ("byte", "i8"), "readShort": ("short", "i16"), "readLong": ("long", "i64"),
        "readFloat": ("float", "f32"), "readDouble": ("double", "f64"), "readBoolean": ("boolean", "bool"),
        "readUnsignedByte": ("ubyte", "i32")}
WRITE = {"writeInt": ("int", "i32"), "writeByte": ("byte", "i8"), "writeShort": ("short", "i16"), "writeLong": ("long", "i64"),
         "writeFloat": ("float", "f32"), "writeDouble": ("double", "f64"), "writeBoolean": ("boolean", "bool")}

registry = {}
for m in re.finditer(r"register\((\d+), (true|false), (true|false), ([\w.]+)\.class\)", (SRC / "Packet.java").read_text(encoding="utf-8")):
    registry[m.group(4)] = int(m.group(1))


def rname(key):
    outer, _, inner = key.partition(".")
    return outer[:-6] + inner


class Cls:
    pass


def parse_file(path):
    s = path.read_text(encoding="utf-8")
    classes = {}
    # top-level and nested classes by brace matching
    for m in re.finditer(r"public (?:static )?(?:abstract )?class (\w+)(?: extends (\w+))?(?: implements [\w, ]+)? \{", s):
        name, ext = m.group(1), m.group(2)
        i = m.end()
        depth = 1
        j = i
        while depth and j < len(s):
            if s[j] == "{":
                depth += 1
            elif s[j] == "}":
                depth -= 1
            j += 1
        c = Cls()
        c.name, c.ext, c.body = name, ext, s[i:j - 1]
        classes[name] = c
    return classes


def own_body(c, classes):
    """The class body without its nested classes."""
    b = c.body
    for n, o in classes.items():
        if o is not c and o.body in b:
            b = b.replace(o.body, "")
    return b


def method(body, name):
    m = re.search(r"public (?:void|int|boolean) " + name + r"\([^)]*\)(?: throws IOException)? \{", body)
    if not m:
        return None
    i, depth, j = m.end(), 1, m.end()
    while depth:
        if body[j] == "{":
            depth += 1
        elif body[j] == "}":
            depth -= 1
        j += 1
    return body[i:j - 1]


def fields_of(body):
    out = []
    for m in re.finditer(r"^    (?:public|private|protected) (?!static|class|enum)([\w<>\[\]., ]+?) (\w+)(?: = ([^;]+))?;", body, re.M):
        out.append((m.group(1), m.group(2), m.group(3)))
    return out


class Manual(Exception):
    pass


def tr_read(stmt, ftypes, parent=None):
    m = re.fullmatch(r"this\.(\w+) = input\.(\w+)\(\);", stmt)
    if m and m.group(2) in READ:
        f, (rm, rt) = m.group(1), READ[m.group(2)]
        ft = ftypes[f]
        return "self.%s = r.%s()?%s;" % (f, rm, "" if rt == ft else " as " + ft)
    m = re.fullmatch(r"this\.(\w+) = input\.readByte\(\) & (\d+);", stmt)
    if m:
        return "self.%s = (r.byte()? as i32) & %s;" % (m.group(1), m.group(2)) if ftypes[m.group(1)] == "i32" else None
    m = re.fullmatch(r"this\.(\w+) = input\.read(Byte|Short)\(\) & (\d+|'\uffff');", stmt)
    if m and ftypes[m.group(1)] == "i32":
        mask = "0xffff" if m.group(3).startswith("'") else m.group(3)
        return "self.%s = (r.%s()? as i32) & %s;" % (m.group(1), m.group(2).lower(), mask)
    m = re.fullmatch(r"this\.(\w+) = input\.readByte\(\) != 0;", stmt)
    if m and ftypes[m.group(1)] == "bool":
        return "self.%s = r.byte()? != 0;" % m.group(1)
    m = re.fullmatch(r"this\.(\w+) = readString\(input, (\d+)\);", stmt)
    if m:
        return "self.%s = r.string(%s)?;" % (m.group(1), m.group(2))
    m = re.fullmatch(r"this\.(\w+) = readItem\(input\);", stmt)
    if m:
        return "self.%s = r.item()?;" % m.group(1)
    m = re.fullmatch(r"this\.(\w+) = readData\(input\);", stmt)
    if m:
        return "self.%s = r.data()?;" % m.group(1)
    m = re.fullmatch(r"this\.(\w+) = input\.readUnsignedByte\(\) != 0;", stmt)
    if m and ftypes[m.group(1)] == "bool":
        return "self.%s = r.ubyte()? != 0;" % m.group(1)
    if stmt == "super.read(input);" and parent is not None:
        return "\n        ".join(parent)
    raise Manual(stmt)


def tr_write(stmt, ftypes, parent=None):
    m = re.fullmatch(r"output\.(\w+)\(this\.(\w+)\);", stmt)
    if m and m.group(1) in WRITE:
        f, (wm, wt) = m.group(2), WRITE[m.group(1)]
        ft = ftypes[f]
        if wm in ("byte", "short") and ft not in ("i8", "i16"):
            return "w.%s(self.%s as %s);" % (wm, f, wt)
        if wm == "byte" and ft == "i16":
            return "w.byte(self.%s as i8);" % f
        if wm == "short" and ft == "i8":
            return "w.short(self.%s as i16);" % f
        return "w.%s(self.%s);" % (wm, f)
    m = re.fullmatch(r"output\.write(Byte|Short)\(this\.(\w+) & (\d+)\);", stmt)
    if m:
        return "w.%s((self.%s & %s) as %s);" % (m.group(1).lower(), m.group(2), m.group(3), "i8" if m.group(1) == "Byte" else "i16")
    m = re.fullmatch(r"output\.writeByte\(this\.(\w+) \? 1 : 0\);", stmt)
    if m:
        return "w.byte(self.%s as i8);" % m.group(1)
    m = re.fullmatch(r"output\.write\(this\.(\w+)\);", stmt)
    if m:
        return "w.byte(self.%s as i8);" % m.group(1) if ftypes[m.group(1)] != "i8" else "w.byte(self.%s);" % m.group(1)
    m = re.fullmatch(r"output\.writeByte\(this\.(\w+) & 0xFF\);", stmt)
    if m:
        return "w.byte((self.%s & 0xFF) as i8);" % m.group(1)
    m = re.fullmatch(r"writeString\(this\.(\w+), output\);", stmt)
    if m:
        return "w.string(&self.%s)?;" % m.group(1)
    m = re.fullmatch(r"writeItem\(this\.(\w+), output\);", stmt)
    if m:
        return "w.item(&self.%s)?;" % m.group(1)
    m = re.fullmatch(r"writeData\(output, this\.(\w+)\);", stmt)
    if m:
        return "w.data(&self.%s)?;" % m.group(1)
    m = re.fullmatch(r"output\.write\(this\.(\w+) \? 1 : 0\);", stmt)
    if m:
        return "w.byte(self.%s as i8);" % m.group(1)
    if stmt == "super.write(output);" and parent is not None:
        return "\n        ".join(parent)
    raise Manual(stmt)


def lines(body):
    return [l.strip() for l in body.strip().split("\n") if l.strip()]


def translate_class(c, classes):
    body = own_body(c, classes)
    flds = fields_of(body)
    inherited = []
    sup = classes.get(c.ext) if c.ext else None
    parent = None
    if sup is not None:
        parent = translate_class(sup, classes)
        inherited = parent["allf"]
    allf = inherited + flds
    ftypes = {}
    for t, n, d in allf:
        if t not in TYPES:
            raise Manual("field type " + t)
        ftypes[n] = TYPES[t]
    rd, wr, sz = method(body, "read"), method(body, "write"), method(body, "getSize")
    if rd is None or wr is None or sz is None:
        raise Manual("missing method")
    rs = [tr_read(l, ftypes, parent["reads"] if parent else None) for l in lines(rd)]
    ws = [tr_write(l, ftypes, parent["writes"] if parent else None) for l in lines(wr)]
    if any(r is None for r in rs):
        raise Manual("read")
    szs = lines(sz)
    if len(szs) != 1 or not re.fullmatch(r"return [\d\w .*+()]+;", szs[0]):
        raise Manual("size " + " ".join(szs))
    sexpr = re.sub(r"this\.(\w+)\.length\(\)", r"(self.\1.len() as i32)", szs[0][7:-1].strip())
    if "this." in sexpr or "." in sexpr.replace("(self.", "").replace(".len()", ""):
        raise Manual("size " + szs[0])
    ctor = re.search(r"public " + c.name + r"\(\) \{(.*?)\n\s*\}", body, re.S)
    inits = list(parent["inits"]) if parent else []
    if ctor:
        for l in lines(ctor.group(1)):
            m = re.fullmatch(r"this\.(\w+) = (true|false|[\d.]+);", l)
            if not m:
                raise Manual("ctor " + l)
            inits.append((m.group(1), m.group(2)))
    return dict(allf=allf, name=c.name, fields=[(n, ftypes[n]) for t, n, d in allf], reads=rs, writes=ws, size=sexpr,
                inits=inits, field_inits={n: d for t, n, d in allf if d})


out = ["// Generated by tools/scripts/gen_packets.py from the decompiled 1.6.4 packet classes (simple shapes only).",
       "#![allow(non_snake_case, unused_parens, clippy::all)]", "use crate::*;", ""]
manual = []
done = []
names = {}
for path in sorted(SRC.glob("*Packet.java")):
    classes = parse_file(path)
    for cname, c in classes.items():
        key = path.stem + ("." + cname if cname != path.stem else "")
        if key not in registry:
            continue
        try:
            t = translate_class(c, classes)
        except Manual as e:
            manual.append((registry[key], key, str(e)))
            continue
        done.append(registry[key])
        n = rname(key)
        names[registry[key]] = n
        out.append("#[derive(Clone, Debug)]\npub struct %s {" % n)
        for f, ty in t["fields"]:
            out.append("    pub %s: %s," % (f, ty))
        out.append("}")
        out.append("impl Default for %s {\n    fn default() -> Self {\n        Self {" % n)
        for f, ty in t["fields"]:
            v = DEFAULT[ty]
            fi = t["field_inits"].get(f)
            if fi in ("true", "false") or (fi and fi.replace(".", "").replace("-", "").isdigit()):
                v = fi
            for k, val in t["inits"]:
                if k == f:
                    v = val
            out.append("            %s: %s," % (f, v))
        out.append("        }\n    }\n}")
        out.append("impl Packet for %s {\n    fn id(&self) -> u8 {\n        %d\n    }" % (n, registry[key]))
        out.append("    fn read(&mut self, r: &mut In) -> Result<(), NetError> {")
        out += ["        " + x for x in t["reads"]]
        out.append("        Ok(())\n    }")
        out.append("    fn write(&self, w: &mut Out) -> Result<(), NetError> {")
        out += ["        " + x for x in t["writes"]]
        out.append("        Ok(())\n    }")
        out.append("    fn size(&self) -> Result<i32, NetError> {\n        Ok(%s)\n    }" % t["size"])
        out.append("    fn dump(&self) -> String {\n        let mut s = String::new();")
        for f, ty in t["fields"]:
            out.append('        s.push_str("%s="); s.push_str(&self.%s.dump()); s.push(\';\');' % (f, f))
        out.append("        s\n    }\n}\n")
text = "\n".join(out)
text = re.sub(r"\bpub type:", "pub r#type:", text)
text = re.sub(r"^(\s+)type: ", r"\1r#type: ", text, flags=re.M)
text = text.replace("self.type", "self.r#type")
(ROOT / "crates/mc-net/src/packets_gen.rs").write_text(text, encoding="utf-8", newline="\n")
print("generated", len(done), "packets; manual:", len(manual))
import json
(ROOT / "crates/mc-net/gen_names.json").write_text(json.dumps({"generated": {str(k): v for k, v in names.items()}, "registry": {str(v): rname(k) for k, v in registry.items()}}, indent=1))
for m in sorted(manual):
    print("  ", m)
