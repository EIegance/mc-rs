#!/usr/bin/env python3
"""
backport_assets.py - fetches the modern Mojang files the backports need (BP-0, docs/extensions/backports/ASSETS.md).

The committed manifest crates/mc-backports/assets.tsv lists every file: where it goes under vendor-private/backports/ (`dest`,
already in 1.6.4's layout), where it comes from (`source`: `jar` = a path inside the client jar of a Mojang version, `index` = a
sound object of that version's asset index, `bedrock` = a file of Mojang's bedrock-samples repository at a tag, `user` = one of the user's own textures under
vendor-private/textures/, never pinned and re-copied when the user's file changes; a path `x.tl.png` / `.tr.png` / `.bl.png` / `.br.png` is the
top-left, top-right, bottom-left or bottom-right 16x16 face of the user's 32x32 face map `x.png`, cut out when it is copied), the sha1 of the
source file (`-` until `--pin`), the vanilla fallback the game uses when the file is absent, and the setting that needs it.

The tool downloads the version jars and asset indexes itself, from Mojang's own servers only (the piston-meta version manifest ->
the version json -> downloads.client.url + sha1; sounds through assetIndex -> resources.download.minecraft.net), checks every sha1,
keeps the jars under vendor-private/mc-jars/ (never committed) and copies out ONLY the manifest's files into
vendor-private/backports/, with extracted.json listing what is there. package_personal.py ships exactly the files extracted.json
lists. Nothing else is read from a jar; nothing is written outside vendor-private/ except the sha1 column with --pin.

    python -I tools/scripts/backport_assets.py              fetch what is missing, copy the manifest's files
    python -I tools/scripts/backport_assets.py --dry-run    say what would be fetched and copied; no network, no writes
    python -I tools/scripts/backport_assets.py --check      report missing / mismatched files (and the versions that are needed)
    python -I tools/scripts/backport_assets.py --pin        also write the sha1 of each copied file into the manifest
    python -I tools/scripts/backport_assets.py --find 1.21.7 witch    list jar paths and sound names containing "witch"

Stdlib only.
"""
import argparse
import hashlib
import json
import os
import struct
import sys
import time
import urllib.parse
import urllib.request
import zipfile
import zlib
from pathlib import Path
from typing import NamedTuple

ROOT = Path(__file__).resolve().parents[2]
MANIFEST = ROOT / "crates" / "mc-backports" / "assets.tsv"
OUT_DIR = ROOT / "vendor-private" / "backports"
CACHE_DIR = ROOT / "vendor-private" / "mc-jars"

VERSION_MANIFEST_URL = "https://piston-meta.mojang.com/mc/game/version_manifest_v2.json"
OBJECTS_URL = "https://resources.download.minecraft.net/{hh}/{hash}"
BEDROCK_RAW_URL = "https://raw.githubusercontent.com/Mojang/bedrock-samples/{tag}/{path}"
# the only hosts the tool talks to (Mojang's official servers, and Mojang's own bedrock-samples repository on GitHub)
ALLOWED_HOSTS = {"piston-meta.mojang.com", "piston-data.mojang.com", "launcher.mojang.com", "resources.download.minecraft.net", "raw.githubusercontent.com"}
SOURCES = ("jar", "index", "bedrock", "user")
USER_DIR = ROOT / "vendor-private" / "textures"
MAX_FILE = 8 << 20
EXTRACTED = "extracted.json"
COLUMNS = ["dest", "source", "version", "path", "sha1", "fallback", "setting"]


class Entry(NamedTuple):
    dest: str
    source: str
    version: str
    path: str
    sha1: str  # "" when not pinned yet
    fallback: str
    setting: str
    line: int  # 1-based line of the manifest


class ToolError(Exception):
    pass


# ---- the user's face maps ------------------------------------------------------------------------------------------------------

FACE_QUARTERS = {"tl": (0, 0), "tr": (16, 0), "bl": (0, 16), "br": (16, 16)}


def png_quarter(data, which):
    """The 16x16 face `which` (tl, tr, bl, br) of a PNG (8 bit, not interlaced, any colour type) as an RGBA PNG. A map that is 32 wide and 16 tall has
    only the top faces."""
    x0, y0 = FACE_QUARTERS[which]
    if data[:8] != b"\x89PNG\r\n\x1a\n":
        raise ValueError("not a PNG")
    width = height = depth = ctype = interlace = None
    palette, trns, idat = b"", b"", []
    pos = 8
    while pos + 8 <= len(data):
        n, kind = struct.unpack(">I4s", data[pos:pos + 8])
        body = data[pos + 8:pos + 8 + n]
        pos += 12 + n
        if kind == b"IHDR":
            width, height, depth, ctype, _, _, interlace = struct.unpack(">IIBBBBB", body)
        elif kind == b"PLTE":
            palette = body
        elif kind == b"tRNS":
            trns = body
        elif kind == b"IDAT":
            idat.append(body)
    if width is None or depth != 8 or interlace != 0 or ctype not in (0, 2, 3, 4, 6):
        raise ValueError("only 8 bit, non-interlaced PNGs are cut")
    if x0 + 16 > width or y0 + 16 > height:
        raise ValueError(f"the {which} face is outside this {width}x{height} image")
    bpp = {0: 1, 2: 3, 3: 1, 4: 2, 6: 4}[ctype]
    raw = zlib.decompress(b"".join(idat))
    stride = width * bpp
    rows, prev = [], bytearray(stride)
    for y in range(height):
        ft = raw[y * (stride + 1)]
        cur = bytearray(raw[y * (stride + 1) + 1:(y + 1) * (stride + 1)])
        for i in range(stride):
            a = cur[i - bpp] if i >= bpp else 0
            b = prev[i]
            c = prev[i - bpp] if i >= bpp else 0
            if ft == 1:
                cur[i] = (cur[i] + a) & 255
            elif ft == 2:
                cur[i] = (cur[i] + b) & 255
            elif ft == 3:
                cur[i] = (cur[i] + (a + b) // 2) & 255
            elif ft == 4:
                p = a + b - c
                pa, pb, pc = abs(p - a), abs(p - b), abs(p - c)
                pred = a if pa <= pb and pa <= pc else (b if pb <= pc else c)
                cur[i] = (cur[i] + pred) & 255
            elif ft != 0:
                raise ValueError("bad PNG filter")
        rows.append(cur)
        prev = cur
    out = bytearray()
    for y in range(y0, y0 + 16):
        out.append(0)
        for x in range(x0, x0 + 16):
            px = rows[y][x * bpp:(x + 1) * bpp]
            if ctype == 6:
                rgba = bytes(px)
            elif ctype == 2:
                rgba = bytes(px) + b"\xff"
            elif ctype == 0:
                rgba = bytes([px[0]] * 3) + b"\xff"
            elif ctype == 4:
                rgba = bytes([px[0]] * 3) + bytes([px[1]])
            else:
                i = px[0]
                rgba = palette[i * 3:i * 3 + 3] + bytes([trns[i] if i < len(trns) else 255])
            out += rgba

    def chunk(kind, body):
        return struct.pack(">I", len(body)) + kind + body + struct.pack(">I", zlib.crc32(kind + body) & 0xFFFFFFFF)

    ihdr = struct.pack(">IIBBBBB", 16, 16, 8, 6, 0, 0, 0)
    return b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", ihdr) + chunk(b"IDAT", zlib.compress(bytes(out), 9)) + chunk(b"IEND", b"")


# ---- the manifest ----------------------------------------------------------------------------------------------------------

def safe_rel(path):
    """True for a plain relative path with forward slashes and no `..`, empty or hidden-drive parts."""
    if not path or path.startswith("/") or "\\" in path or ":" in path:
        return False
    return all(part not in ("", ".", "..") for part in path.split("/"))


def parse_manifest(text):
    """The entries of assets.tsv: seven tab-separated columns per line, `#` lines and blank lines skipped. Raises ToolError on a bad row."""
    entries, seen = [], set()
    for n, raw in enumerate(text.splitlines(), 1):
        line = raw.rstrip("\r\n")
        if not line.strip() or line.lstrip().startswith("#"):
            continue
        cols = line.split("\t")
        if len(cols) != len(COLUMNS):
            raise ToolError(f"assets.tsv line {n}: {len(cols)} columns, want {len(COLUMNS)} ({' '.join(COLUMNS)})")
        dest, source, version, path, sha1, fallback, setting = cols
        if not safe_rel(dest):
            raise ToolError(f"assets.tsv line {n}: unsafe dest {dest!r}")
        if dest in seen:
            raise ToolError(f"assets.tsv line {n}: dest {dest!r} twice")
        seen.add(dest)
        if source not in SOURCES:
            raise ToolError(f"assets.tsv line {n}: source {source!r} is not one of {SOURCES}")
        if not version or not safe_rel(version.replace("-", "_")):
            raise ToolError(f"assets.tsv line {n}: bad version {version!r}")
        if not safe_rel(path):
            raise ToolError(f"assets.tsv line {n}: unsafe path {path!r}")
        if sha1 == "-":
            sha1 = ""
        elif len(sha1) != 40 or any(c not in "0123456789abcdef" for c in sha1):
            raise ToolError(f"assets.tsv line {n}: sha1 {sha1!r} is not 40 lower-case hex digits or -")
        if not fallback or not setting:
            raise ToolError(f"assets.tsv line {n}: fallback and setting must not be empty (use `none`)")
        entries.append(Entry(dest, source, version, path, sha1, fallback, setting, n))
    return entries


def load_manifest(path=None):
    return parse_manifest(Path(path or MANIFEST).read_text(encoding="utf-8"))


def sha1_hex(data):
    return hashlib.sha1(data).hexdigest()


def sha1_file(path):
    h = hashlib.sha1()
    with open(path, "rb") as f:
        for chunk in iter(lambda: f.read(1 << 20), b""):
            h.update(chunk)
    return h.hexdigest()


def versions_of(entries):
    """The Mojang versions (jar and index sources) and bedrock tags the entries need, in manifest order."""
    out = []
    for e in entries:
        key = ("bedrock-samples " if e.source == "bedrock" else "") + (f"your textures in {USER_DIR.relative_to(ROOT).as_posix()}" if e.source == "user" else e.version)
        if key not in out:
            out.append(key)
    return out


# ---- the network (Mojang only) ---------------------------------------------------------------------------------------------

class Net:
    def __init__(self, log=print):
        self.log = log

    def get(self, url):
        u = urllib.parse.urlparse(url)
        if u.scheme != "https" or u.hostname not in ALLOWED_HOSTS:
            raise ToolError(f"refusing to fetch {url}: only https on {sorted(ALLOWED_HOSTS)}")
        last = None
        for attempt in range(3):
            try:
                req = urllib.request.Request(url, headers={"User-Agent": "mc-rust-backport-assets"})
                with urllib.request.urlopen(req, timeout=60) as r:
                    return r.read()
            except Exception as e:  # noqa: BLE001 - retried, then reported
                last = e
                time.sleep(1 + attempt)
        raise ToolError(f"download of {url} failed: {last}")


def write_atomic(path, data):
    path = Path(path)
    path.parent.mkdir(parents=True, exist_ok=True)
    tmp = path.with_name(path.name + ".tmp")
    tmp.write_bytes(data)
    os.replace(tmp, path)


# ---- the sources -------------------------------------------------------------------------------------------------------------

class Sources:
    """Gives the bytes of a manifest file. The jars, version jsons and indexes are kept in `cache`; a copy the official launcher left
    in `minecraft_dir` is used when its sha1 is right; otherwise the tool downloads it. A test replaces `jar_path`, `index_objects`,
    `object_bytes` and `bedrock_bytes`."""

    def __init__(self, cache=CACHE_DIR, minecraft_dir=None, net=None, log=print, user_dir=None):
        self.cache = Path(cache)
        self.user_dir = Path(user_dir or USER_DIR)
        self.mc = Path(minecraft_dir) if minecraft_dir else None
        self.net = net or Net(log)
        self.log = log
        self._info = {}
        self._zips = {}
        self._indexes = {}

    # -- version json
    def version_info(self, version):
        if version in self._info:
            return self._info[version]
        cached = self.cache / version / f"{version}.json"
        if cached.is_file():
            info = json.loads(cached.read_text(encoding="utf-8"))
        else:
            listing = json.loads(self.net.get(VERSION_MANIFEST_URL))
            row = next((v for v in listing["versions"] if v["id"] == version), None)
            if row is None:
                raise ToolError(f"version {version} is not in Mojang's version manifest")
            data = self.net.get(row["url"])
            if row.get("sha1") and sha1_hex(data) != row["sha1"]:
                raise ToolError(f"version json of {version}: sha1 mismatch")
            write_atomic(cached, data)
            info = json.loads(data)
        self._info[version] = info
        return info

    # -- the jar
    def jar_path(self, version):
        cached = self.cache / version / f"{version}.jar"
        info = self.version_info(version)["downloads"]["client"]
        if cached.is_file() and sha1_file(cached) == info["sha1"]:
            return cached
        if self.mc:
            local = self.mc / "versions" / version / f"{version}.jar"
            if local.is_file() and sha1_file(local) == info["sha1"]:
                self.log(f"  using {local}")
                return local
        self.log(f"  downloading the {version} client jar ({info.get('size', 0) >> 20} MB) ...")
        data = self.net.get(info["url"])
        if sha1_hex(data) != info["sha1"]:
            raise ToolError(f"{version} client jar: sha1 mismatch")
        write_atomic(cached, data)
        return cached

    def jar_entry(self, version, path):
        jar = self.jar_path(version)
        z = self._zips.get(jar)
        if z is None:
            z = self._zips[jar] = zipfile.ZipFile(jar)
        try:
            info = z.getinfo(path)
        except KeyError:
            raise ToolError(f"{path} is not in the {version} client jar") from None
        if info.file_size > MAX_FILE:
            raise ToolError(f"{path} in the {version} jar is {info.file_size} bytes (limit {MAX_FILE})")
        return z.read(info)

    def close(self):
        for z in self._zips.values():
            z.close()
        self._zips.clear()

    def jar_names(self, version):
        jar = self.jar_path(version)
        with zipfile.ZipFile(jar) as z:
            return z.namelist()

    # -- the asset index (sounds)
    def index_objects(self, version):
        if version in self._indexes:
            return self._indexes[version]
        ref = self.version_info(version)["assetIndex"]
        cached = self.cache / version / "assets-index.json"
        data = None
        if cached.is_file() and sha1_file(cached) == ref["sha1"]:
            data = cached.read_bytes()
        elif self.mc:
            local = self.mc / "assets" / "indexes" / f"{ref['id']}.json"
            if local.is_file() and sha1_file(local) == ref["sha1"]:
                data = local.read_bytes()
        if data is None:
            data = self.net.get(ref["url"])
            if sha1_hex(data) != ref["sha1"]:
                raise ToolError(f"asset index {ref['id']}: sha1 mismatch")
            write_atomic(cached, data)
        objects = json.loads(data)["objects"]
        self._indexes[version] = objects
        return objects

    def object_bytes(self, h):
        cached = self.cache / "objects" / h[:2] / h
        if cached.is_file() and sha1_file(cached) == h:
            return cached.read_bytes()
        if self.mc:
            local = self.mc / "assets" / "objects" / h[:2] / h
            if local.is_file() and sha1_file(local) == h:
                return local.read_bytes()
        data = self.net.get(OBJECTS_URL.format(hh=h[:2], hash=h))
        if sha1_hex(data) != h:
            raise ToolError(f"sound object {h}: sha1 mismatch")
        write_atomic(cached, data)
        return data

    def index_entry(self, version, path):
        objects = self.index_objects(version)
        row = objects.get(path)
        if row is None:
            raise ToolError(f"{path} is not in the {version} asset index")
        if row.get("size", 0) > MAX_FILE:
            raise ToolError(f"{path} is {row['size']} bytes (limit {MAX_FILE})")
        return self.object_bytes(row["hash"])

    # -- bedrock-samples
    def bedrock_bytes(self, tag, path):
        cached = self.cache / "bedrock-samples" / tag / path
        if cached.is_file():
            return cached.read_bytes()
        data = self.net.get(BEDROCK_RAW_URL.format(tag=urllib.parse.quote(tag), path=urllib.parse.quote(path)))
        if len(data) > MAX_FILE:
            raise ToolError(f"{path} at {tag} is {len(data)} bytes (limit {MAX_FILE})")
        write_atomic(cached, data)
        return data

    def user_file(self, path):
        """(file, quarter): the user's file of a manifest path, and the face (`tl` ...) to cut from it when the path is `x.tl.png` of a map `x.png`."""
        f = self.user_dir / path
        if not f.is_file() and path.endswith(".png"):
            stem, _, quarter = path[:-4].rpartition(".")
            if quarter in FACE_QUARTERS:
                return self.user_dir / (stem + ".png"), quarter
        return f, None

    def user_bytes(self, path):
        f, quarter = self.user_file(path)
        if not f.is_file():
            raise ToolError(f"{f} is missing (your own texture; copy it into {self.user_dir})")
        data = f.read_bytes()
        if len(data) > MAX_FILE:
            raise ToolError(f"{f} is {len(data)} bytes (limit {MAX_FILE})")
        if quarter:
            try:
                data = png_quarter(data, quarter)
            except (ValueError, zlib.error, struct.error) as err:
                raise ToolError(f"{f}: {err}") from err
        return data

    def fetch(self, e):
        if e.source == "user":
            return self.user_bytes(e.path)
        if e.source == "jar":
            return self.jar_entry(e.version, e.path)
        if e.source == "index":
            return self.index_entry(e.version, e.path)
        return self.bedrock_bytes(e.version, e.path)

    def have(self, e):
        """Whether the source of an entry is already on this PC (no network, no hashing): for --dry-run."""
        if e.source == "user":
            return self.user_file(e.path)[0].is_file()
        if e.source == "bedrock":
            return (self.cache / "bedrock-samples" / e.version / e.path).is_file()
        jar = self.cache / e.version / f"{e.version}.jar"
        local = self.mc / "versions" / e.version / f"{e.version}.jar" if self.mc else None
        if e.source == "jar":
            return jar.is_file() or bool(local and local.is_file())
        return (self.cache / e.version / "assets-index.json").is_file()


# ---- the work ------------------------------------------------------------------------------------------------------------------

def scan(entries, out):
    """Per entry: ('ok'|'unpinned'|'missing'|'mismatch', sha1 of the file or ''). A file is ok when it exists and matches the pin."""
    out = Path(out)
    rows = []
    for e in entries:
        f = out / e.dest
        if not f.is_file():
            rows.append((e, "missing", ""))
            continue
        got = sha1_file(f)
        if e.sha1 and got != e.sha1:
            rows.append((e, "mismatch", got))
        else:
            rows.append((e, "ok" if e.sha1 else "unpinned", got))
    return rows


def write_extracted(entries, out):
    """extracted.json: the files that are there and right (the pin matches, or there is no pin yet). package_personal.py ships exactly these."""
    files = [{"dest": e.dest, "sha1": got, "version": e.version} for e, state, got in scan(entries, out) if state in ("ok", "unpinned")]
    files.sort(key=lambda f: f["dest"])
    write_atomic(Path(out) / EXTRACTED, (json.dumps({"format": 1, "files": files}, indent=1) + "\n").encode())
    return files


def extract(entries, sources, out, log=print):
    """Copies each manifest file into `out`. Returns (copied, already_there, problems, hashes) - the hashes of everything now in place."""
    out = Path(out)
    copied, there, problems, hashes = [], [], [], {}
    for e in entries:
        f = out / e.dest
        if f.is_file() and e.source == "user" and not e.sha1:
            # the user edits these: the copy is current only while it is the source file's bytes (a missing source keeps the old copy)
            try:
                if sha1_hex(sources.user_bytes(e.path)) != sha1_file(f):
                    f = None
            except ToolError:
                pass
        if f is not None and f.is_file() and (not e.sha1 or sha1_file(f) == e.sha1):
            there.append(e)
            hashes[e.dest] = sha1_file(f)
            continue
        f = out / e.dest
        try:
            data = sources.fetch(e)
        except ToolError as err:
            problems.append(f"{e.dest}: {err}")
            continue
        got = sha1_hex(data)
        if e.sha1 and got != e.sha1:
            problems.append(f"{e.dest}: MISMATCH - {e.source} {e.version} {e.path} has sha1 {got}, the manifest pins {e.sha1}; nothing written")
            continue
        write_atomic(f, data)
        copied.append(e)
        hashes[e.dest] = got
    return copied, there, problems, hashes


def pin_manifest(path, entries, hashes):
    """Writes the sha1 of every unpinned entry we have a hash for into the manifest's sha1 column; never changes an existing pin."""
    path = Path(path)
    lines = path.read_text(encoding="utf-8").splitlines(keepends=True)
    changed = 0
    for e in entries:
        h = hashes.get(e.dest)
        if e.sha1 or not h or e.source == "user":
            continue
        raw = lines[e.line - 1]
        eol = raw[len(raw.rstrip("\r\n")):]
        cols = raw.rstrip("\r\n").split("\t")
        cols[4] = h
        lines[e.line - 1] = "\t".join(cols) + eol
        changed += 1
    if changed:
        path.write_text("".join(lines), encoding="utf-8", newline="")
    return changed


def packaged_files(out=OUT_DIR):
    """What a personal package ships: exactly the files extracted.json lists, each present with the recorded sha1, plus extracted.json.
    Returns (list of (file path, archive path under the package root), list of warnings). Nothing else in the folder is ever included."""
    out = Path(out)
    marker = out / EXTRACTED
    if not marker.is_file():
        return [], [f"{marker} is missing: run tools/scripts/backport_assets.py"]
    files, warnings = [], []
    for row in json.loads(marker.read_text(encoding="utf-8")).get("files", []):
        dest = row.get("dest", "")
        if not safe_rel(dest):
            warnings.append(f"unsafe dest {dest!r} skipped")
            continue
        f = out / dest
        if not f.is_file():
            warnings.append(f"{dest} is listed but missing")
        elif sha1_file(f) != row.get("sha1"):
            warnings.append(f"{dest} changed since it was extracted; skipped")
        else:
            files.append((f, f"vendor-private/backports/{dest}"))
    files.append((marker, f"vendor-private/backports/{EXTRACTED}"))
    return files, warnings


# ---- the command line ----------------------------------------------------------------------------------------------------------

def default_minecraft_dir():
    appdata = os.environ.get("APPDATA")
    d = Path(appdata) / ".minecraft" if appdata else Path.home() / ".minecraft"
    return d if d.is_dir() else None


def main(argv=None, sources=None, log=print):
    ap = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    ap.add_argument("--dry-run", action="store_true", help="say what would be fetched and copied; no network, no writes")
    ap.add_argument("--check", action="store_true", help="report missing / mismatched files and the versions that are needed")
    ap.add_argument("--pin", action="store_true", help="write the sha1 of each copied file into the manifest (new pins only)")
    ap.add_argument("--find", nargs=2, metavar=("VERSION", "TEXT"), help="list jar paths and sound names of a version that contain TEXT")
    ap.add_argument("--only", metavar="SETTING", help="only the files a setting needs (bp_stained_glass)")
    ap.add_argument("--manifest", default=str(MANIFEST))
    ap.add_argument("--out", default=str(OUT_DIR))
    ap.add_argument("--cache", default=str(CACHE_DIR))
    ap.add_argument("--minecraft-dir", help="a .minecraft folder to reuse jars from (default: %%APPDATA%%\\.minecraft)")
    ap.add_argument("--no-local", action="store_true", help="never reuse a .minecraft folder; download everything")
    a = ap.parse_args(argv)
    try:
        entries = all_entries = load_manifest(a.manifest)
        if a.only:
            entries = [e for e in entries if e.setting == a.only]
        mc = None if a.no_local else (Path(a.minecraft_dir) if a.minecraft_dir else default_minecraft_dir())
        src = sources or Sources(a.cache, mc, log=log)
        if a.find:
            version, text = a.find
            t = text.lower()
            for n in src.jar_names(version):
                if t in n.lower():
                    log(f"jar    {n}")
            for n in sorted(src.index_objects(version)):
                if t in n.lower():
                    log(f"index  {n}")
            return 0
        if a.check:
            rows = scan(entries, a.out)
            bad = [(e, s) for e, s, _ in rows if s in ("missing", "mismatch")]
            for e, s in bad:
                log(f"{s.upper():9} {e.dest}  <- {e.source} {e.version} {e.path}")
            need = versions_of([e for e, _ in bad])
            ok = len(rows) - len(bad)
            log(f"backport assets: {ok} of {len(rows)} found" + (f"; needed: {', '.join(need)}" if need else ""))
            return 1 if bad else 0
        if a.dry_run:
            rows = scan(entries, a.out)
            todo = [e for e, s, _ in rows if s in ("missing", "mismatch")]
            for e in todo:
                log(f"would copy {e.dest}  <- {e.source} {e.version} {e.path}  ({'on this PC' if src.have(e) else 'needs a download'})")
            for key in versions_of([e for e in todo if not src.have(e)]):
                log(f"would download: {key}")
            log(f"dry run: {len(todo)} of {len(rows)} files to copy, {len(rows) - len(todo)} already in place; nothing written")
            return 0
        copied, there, problems, hashes = extract(entries, src, a.out, log)
        for e in copied:
            log(f"copied {e.dest}")
        for p in problems:
            log(f"PROBLEM {p}")
        files = write_extracted(all_entries, a.out) if Path(a.out).is_dir() else []
        size = sum((Path(a.out) / f["dest"]).stat().st_size for f in files)
        log(f"backport assets: {len(copied)} copied, {len(there)} already there, {len(problems)} problems; {len(files)} files, {size // 1024} KB in {a.out}")
        if a.pin:
            if problems:
                log("not pinning: fix the problems first")
            else:
                log(f"pinned {pin_manifest(a.manifest, entries, hashes)} sha1 values in {a.manifest}")
        return 1 if problems else 0
    except ToolError as err:
        log(f"ERROR {err}")
        return 2
    finally:
        if "src" in locals():
            src.close()


if __name__ == "__main__":
    sys.exit(main())
