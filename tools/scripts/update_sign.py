#!/usr/bin/env python3
"""
update_sign.py - the signing side of SRV-UPDATE (docs/extensions/server-updates.md): the ed25519 key pair of the owner and the
signed client update bundles (`.mcu`) the packagers write next to the zips, and (RM-4) the signed Linux server bundle (`.mcl`, platform
linux-x86_64: `mc_serve` + `mc-agent`) and the agent's one install file (the agent ELF + the .mcl + a 16-byte trailer).

  python -I tools/scripts/update_sign.py keygen            # once, on the owner's PC: makes the key pair, prints the public key
  python -I tools/scripts/update_sign.py pubkey            # prints the public key of the key on this PC
  python -I tools/scripts/update_sign.py bundle --out X.mcu --version 0.7.0 --commit abcd1234 FILE...   # signs a bundle of files
  python -I tools/scripts/update_sign.py verify X.mcu [--pubkey HEX]  # checks a bundle the way the game does
  python -I tools/scripts/update_sign.py selftest          # the RFC 8032 test vectors + a bundle round trip

The private key (a 32-byte seed in hex) lives at %APPDATA%\\mc-rs\\update-signing.key (~/.config/mc-rs/ off Windows), NEVER in the
repo; `keygen` refuses to overwrite it. The public key goes to crates/mc-update/update_pubkey.txt (committed, baked into every build
by `include_str!`); `keygen` writes it there when that file is empty. A build without a public key refuses every update.

A bundle is a zip: `manifest.json` (version, commit, compat, the files with size and sha256), `manifest.sig` (the 64-byte ed25519
signature over the exact bytes of manifest.json) and `files/<name>`. It holds ONLY our own binaries (mc-client.exe, mc-launcher.exe,
mc-world-studio.exe and the VC runtime DLLs they ship); `build_bundle` refuses any other name, so no Mojang file can get in.

The ed25519 code below is the RFC 8032 section 6 reference implementation (pure Python, slow but this signs a few hundred bytes).
"""
import argparse
import hashlib
import json
import os
import re
import shutil
import struct
import sys
import time
import zipfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
PUBKEY_FILE = ROOT / "crates" / "mc-update" / "update_pubkey.txt"
LIB_RS = ROOT / "crates" / "mc-update" / "src" / "lib.rs"
FORMAT = 1
# The names a bundle may hold: our binaries and the runtime DLLs they ship (checked again by the game before it extracts anything).
ALLOWED_NAMES = re.compile(r"^(mc-client\.exe|mc-launcher\.exe|mc-world-studio\.exe|vcruntime140\.dll|vcruntime140_1\.dll|msvcp140\.dll)$")
# RM-4: the server build of the remote Linux agent is a bundle of platform linux-x86_64 (`.mcl`) holding exactly these two files (mirror of
# mc_update::bundle::valid_linux_name). A Windows manifest has no `platform` field (its bytes stay what they were).
PLATFORM_WINDOWS = "windows"
PLATFORM_LINUX = "linux-x86_64"
LINUX_NAMES = re.compile(r"^(mc_serve|mc-agent)$")
NAMES = {PLATFORM_WINDOWS: ALLOWED_NAMES, PLATFORM_LINUX: LINUX_NAMES}
# The one-file installer of the agent: the ELF, the .mcl, then u64 LE (offset of the .mcl) and this magic (mc_update::bundle::AGENT_MAGIC).
AGENT_MAGIC = b"MCRSAGT1"

# ---- ed25519 (RFC 8032, section 6) ----
_p = 2**255 - 19
_q = 2**252 + 27742317777372353535851937790883648493


def _sha512(s):
    return hashlib.sha512(s).digest()


def _inv(x):
    return pow(x, _p - 2, _p)


_d = -121665 * _inv(121666) % _p
_sqrt_m1 = pow(2, (_p - 1) // 4, _p)


def _add(P, Q):
    A, B = (P[1] - P[0]) * (Q[1] - Q[0]) % _p, (P[1] + P[0]) * (Q[1] + Q[0]) % _p
    C, D = 2 * P[3] * Q[3] * _d % _p, 2 * P[2] * Q[2] % _p
    E, F, G, H = B - A, D - C, D + C, B + A
    return (E * F % _p, G * H % _p, F * G % _p, E * H % _p)


def _mul(s, P):
    Q = (0, 1, 1, 0)
    while s > 0:
        if s & 1:
            Q = _add(Q, P)
        P = _add(P, P)
        s >>= 1
    return Q


def _equal(P, Q):
    if (P[0] * Q[2] - Q[0] * P[2]) % _p != 0:
        return False
    return (P[1] * Q[2] - Q[1] * P[2]) % _p == 0


def _recover_x(y, sign):
    if y >= _p:
        return None
    x2 = (y * y - 1) * _inv(_d * y * y + 1) % _p
    if x2 == 0:
        return None if sign else 0
    x = pow(x2, (_p + 3) // 8, _p)
    if (x * x - x2) % _p != 0:
        x = x * _sqrt_m1 % _p
    if (x * x - x2) % _p != 0:
        return None
    if (x & 1) != sign:
        x = _p - x
    return x


_gy = 4 * _inv(5) % _p
_gx = _recover_x(_gy, 0)
_G = (_gx, _gy, 1, _gx * _gy % _p)


def _compress(P):
    zinv = _inv(P[2])
    x, y = P[0] * zinv % _p, P[1] * zinv % _p
    return int.to_bytes(y | ((x & 1) << 255), 32, "little")


def _decompress(s):
    if len(s) != 32:
        return None
    y = int.from_bytes(s, "little")
    sign = y >> 255
    y &= (1 << 255) - 1
    x = _recover_x(y, sign)
    if x is None:
        return None
    return (x, y, 1, x * y % _p)


def _expand(seed):
    h = _sha512(seed)
    a = int.from_bytes(h[:32], "little")
    a &= (1 << 254) - 8
    a |= 1 << 254
    return a, h[32:]


def public_key(seed):
    a, _ = _expand(seed)
    return _compress(_mul(a, _G))


def sign(seed, msg):
    a, prefix = _expand(seed)
    A = _compress(_mul(a, _G))
    r = int.from_bytes(_sha512(prefix + msg), "little") % _q
    Rs = _compress(_mul(r, _G))
    h = int.from_bytes(_sha512(Rs + A + msg), "little") % _q
    s = (r + h * a) % _q
    return Rs + int.to_bytes(s, 32, "little")


def verify(public, msg, sig):
    if len(public) != 32 or len(sig) != 64:
        return False
    A = _decompress(public)
    Rs = sig[:32]
    R = _decompress(Rs)
    if A is None or R is None:
        return False
    s = int.from_bytes(sig[32:], "little")
    if s >= _q:
        return False
    h = int.from_bytes(_sha512(Rs + public + msg), "little") % _q
    return _equal(_mul(s, _G), _add(R, _mul(h, A)))


# ---- the key ----
def key_path():
    if os.name == "nt":
        base = Path(os.environ.get("APPDATA") or Path.home() / "AppData" / "Roaming")
    else:
        base = Path(os.environ.get("XDG_CONFIG_HOME") or Path.home() / ".config")
    return base / "mc-rs" / "update-signing.key"


def load_seed(path=None):
    """The private seed (32 bytes) or None when this PC has no key."""
    p = Path(path) if path else key_path()
    if not p.is_file():
        return None
    text = p.read_text(encoding="ascii").strip()
    seed = bytes.fromhex(text)
    if len(seed) != 32:
        raise SystemExit(f"{p}: not a 32-byte hex seed")
    return seed


def keygen(path=None):
    p = Path(path) if path else key_path()
    if p.exists():
        raise SystemExit(f"REFUSED: {p} exists already (a new key would make every build already out unable to take updates). "
                         "Delete it by hand only if you really want a new key pair.")
    p.parent.mkdir(parents=True, exist_ok=True)
    seed = os.urandom(32)
    with open(p, "x", encoding="ascii") as f:
        f.write(seed.hex() + "\n")
    try:
        os.chmod(p, 0o600)
    except OSError:
        pass
    return public_key(seed)


# ---- the bundle ----
def read_compat(lib_rs=LIB_RS):
    """The compat number of this source tree: `pub const COMPAT: u32 = N;` in crates/mc-update/src/lib.rs."""
    m = re.search(r"pub const COMPAT: u32 = (\d+);", Path(lib_rs).read_text(encoding="utf-8"))
    if not m:
        raise SystemExit(f"{lib_rs}: no `pub const COMPAT: u32 = N;`")
    return int(m.group(1))


def build_bundle(out, files, version, commit, compat, seed, platform=PLATFORM_WINDOWS):
    """Writes the signed bundle `out` of `files` ({name: Path}); returns `out`. `platform` linux-x86_64 writes a `.mcl`."""
    if platform not in NAMES:
        raise SystemExit(f"REFUSED: unknown platform {platform!r}")
    for name in files:
        if not NAMES[platform].match(name):
            raise SystemExit(f"REFUSED: {name!r} may not go in a {platform} update bundle (only our own binaries)")
    entries = []
    blobs = {}
    for name in sorted(files):
        data = Path(files[name]).read_bytes()
        blobs[name] = data
        entries.append({"name": name, "size": len(data), "sha256": hashlib.sha256(data).hexdigest()})
    fields = {"format": FORMAT, "version": version, "commit": commit, "compat": compat, "files": entries}
    if platform != PLATFORM_WINDOWS:
        fields["platform"] = platform
    manifest = json.dumps(fields, indent=1, sort_keys=True).encode("utf-8")
    sig = sign(seed, manifest)
    out = Path(out)
    out.parent.mkdir(parents=True, exist_ok=True)
    tmp = out.with_name(out.name + ".tmp")
    with zipfile.ZipFile(tmp, "w", zipfile.ZIP_DEFLATED, compresslevel=9) as z:
        z.writestr("manifest.json", manifest)
        z.writestr("manifest.sig", sig)
        for name, data in blobs.items():
            z.writestr("files/" + name, data)
    os.replace(tmp, out)
    return out


def verify_bundle(path, public, platform=PLATFORM_WINDOWS):
    """(manifest dict, None) when the bundle's signature and every file hash are right and it is a bundle of `platform`, else (None, why)."""
    try:
        with zipfile.ZipFile(path) as z:
            manifest = z.read("manifest.json")
            sig = z.read("manifest.sig")
            if not verify(public, manifest, sig):
                return None, "the signature does not match"
            m = json.loads(manifest)
            if m.get("platform", PLATFORM_WINDOWS) != platform:
                return None, f"a {m.get('platform', PLATFORM_WINDOWS)} bundle, not a {platform} one"
            for e in m["files"]:
                if not NAMES[platform].match(e["name"]):
                    return None, f"{e['name']!r} is not an allowed name"
                data = z.read("files/" + e["name"])
                if len(data) != e["size"] or hashlib.sha256(data).hexdigest() != e["sha256"]:
                    return None, f"{e['name']} does not match its hash"
            return m, None
    except (KeyError, zipfile.BadZipFile, ValueError) as e:
        return None, f"unreadable: {e}"


def in_zip_name(version):
    """Where the packagers put the signed bundle inside the zip (under the zip's top folder): a server finds it next to its exe."""
    return f"updates/client-{version}.mcu"


def banner(label, text):
    bar = "*" * 100
    print(f"{bar}\n[{label}] {text}\n{bar}", file=sys.stderr, flush=True)


def package_bundle(out_dir, version, commit8, files, label="update", key_file=None, pubkey_file=None):
    """The packagers' entry: out_dir/update-<version>-<commit8>.mcu from `files` ({name: Path}).
    Returns (path, problem): `path` is None when no bundle was written; `problem` is a text (also printed loudly) when this build will NOT be
    able to update players (no signing key on this PC, or the committed public key is not this key's), None when all is well or the bundle
    was skipped on purpose (not a Windows build)."""
    bad = [n for n in files if not ALLOWED_NAMES.match(n)]
    if bad:
        print(f"[{label}] no .mcu bundle: {bad} are not Windows binaries of ours (the update bundle is for the Windows builds)")
        return None, None
    seed = load_seed(key_file)
    if seed is None:
        problem = (f"NO UPDATE BUNDLE: there is no update signing key on this PC ({key_file or key_path()}), so this build cannot update players and a "
                   "server running it cannot offer an update. Make the key once: python -I tools/scripts/update_sign.py keygen (commit the public "
                   "key it writes, then build again). The zip was written without a bundle.")
        banner(label, problem)
        return None, problem
    pk = Path(pubkey_file) if pubkey_file else PUBKEY_FILE
    pub = pk.read_text(encoding="ascii").strip() if pk.is_file() else ""
    problem = None
    if pub != public_key(seed).hex():
        problem = (f"WRONG PUBLIC KEY: {pk} is not the public key of this PC's signing key, so builds do not accept this bundle. Put the output of "
                   "`python -I tools/scripts/update_sign.py pubkey` into that file, commit it and build again.")
        banner(label, problem)
    out = Path(out_dir) / f"update-{version}-{commit8}.mcu"
    compat = read_compat()
    build_bundle(out, files, version, commit8, compat, seed)
    print(f"[{label}] {out} ({out.stat().st_size // (1 << 20)} MB, compat {compat}); the zip carries it as {in_zip_name(version)}: a server run from that install offers it by itself")
    return out, problem


def write_agent_file(out, agent, mcl):
    """The one install file of the Linux agent: the ELF `agent`, then the `.mcl` bytes, then u64 LE (offset of the .mcl) + AGENT_MAGIC.
    Returns `out`. The agent finds its bundle by that trailer (mc_update::bundle::appended_bundle) and checks the signature itself."""
    elf = Path(agent).read_bytes()
    tail = Path(mcl).read_bytes()
    out = Path(out)
    out.parent.mkdir(parents=True, exist_ok=True)
    tmp = out.with_name(out.name + ".tmp")
    tmp.write_bytes(elf + tail + struct.pack("<Q", len(elf)) + AGENT_MAGIC)
    os.replace(tmp, out)
    return out


def read_agent_file(path):
    """The `.mcl` bytes appended to a one-file installer (or running agent), or None when it carries none."""
    data = Path(path).read_bytes()
    if len(data) < 16 or data[-8:] != AGENT_MAGIC:
        return None
    (offset,) = struct.unpack("<Q", data[-16:-8])
    end = len(data) - 16
    return data[offset:end] if 0 < offset < end else None


def linux_file_names(version, commit8):
    """(.mcl name, one-file name) in dist/."""
    return f"server-linux-{version}-{commit8}.mcl", f"mc-agent-{version}"


def package_linux(out_dir, version, commit8, files, label="linux", key_file=None, pubkey_file=None):
    """The packagers' entry for the Linux build: out_dir/server-linux-<version>-<commit8>.mcl from `files` ({"mc_serve": Path, "mc-agent": Path})
    and, when the agent binary is among them, the one file out_dir/mc-agent-<version> (the agent ELF + that .mcl + the trailer).
    Returns (mcl, one_file, problem): like [package_bundle], no signing key on this PC -> (None, None, the loud warning), the committed public key
    not this key's -> written anyway, with the problem text. The agent binary is optional only until the mc-agent crate exists (RM-2): without
    it the .mcl holds `mc_serve` alone and there is no one-file (a clearly printed note)."""
    seed = load_seed(key_file)
    if seed is None:
        problem = (f"NO LINUX BUNDLE: there is no update signing key on this PC ({key_file or key_path()}), so there is no signed Linux server build and "
                   "no mc-agent install file. Make the key once: python -I tools/scripts/update_sign.py keygen (commit the public key it writes, then "
                   "build again).")
        banner(label, problem)
        return None, None, problem
    pk = Path(pubkey_file) if pubkey_file else PUBKEY_FILE
    pub = pk.read_text(encoding="ascii").strip() if pk.is_file() else ""
    problem = None
    if pub != public_key(seed).hex():
        problem = (f"WRONG PUBLIC KEY: {pk} is not the public key of this PC's signing key, so an agent does not accept this Linux bundle. Put the output of "
                   "`python -I tools/scripts/update_sign.py pubkey` into that file, commit it and build again.")
        banner(label, problem)
    mcl_name, one_name = linux_file_names(version, commit8)
    mcl = build_bundle(Path(out_dir) / mcl_name, files, version, commit8, read_compat(), seed, PLATFORM_LINUX)
    print(f"[{label}] {mcl} ({mcl.stat().st_size // (1 << 20)} MB, compat {read_compat()}, {sorted(files)})")
    one = None
    if "mc-agent" in files:
        one = write_agent_file(Path(out_dir) / one_name, files["mc-agent"], mcl)
        print(f"[{label}] {one} ({one.stat().st_size // (1 << 20)} MB): the one install file (curl it onto the VPS, chmod +x, sudo ./{one_name} install)")
    else:
        print(f"[{label}] NOTE: no mc-agent binary yet (crates/mc-agent is RM-2): only the signed server build {mcl.name} was written, no one-file")
    return mcl, one, problem


# ---- the suite (INST-1: docs/extensions/installer/PLAN.md) ----
SUITE_FORMAT = 1
SUITE_NAME = "Minecraft 1.6.4 RS"
# Top-level folders of the portable zip that are NOT part of the installed suite: the user's data (the installer's data\\ folder, the portable
# layout's run\\ game\\ servers\\) and the server-offered .mcu bundles (the host serves the files themselves). Mirrors mc-update's suite::valid_path.
SUITE_SKIP_TOP = ("data", "run", "game", "servers", "updates", ".staging")
SUITE_RESERVED = ("suite-installed.json", "suite-installed.sig")


def suite_wants_update_bundle(rel):
    """`updates/<name>.mcu` (one level): the signed client update an installed server announces in-game (update audit 2026-11-16, finding 9). The rest
    of `updates/` (a host's own bundles, anything else) stays out of the suite."""
    parts = rel.split("/")
    return len(parts) == 2 and parts[0].lower() == "updates" and parts[1].lower().endswith(".mcu") and len(parts[1]) > 4


def suite_valid_path(p):
    """Mirror of `mc_update::suite::valid_path`: a path a suite manifest may list."""
    if not p or len(p) > 260 or "\\" in p or ":" in p or p.startswith("/") or any(ord(c) < 32 for c in p):
        return False
    comps = p.split("/")
    for c in comps:
        if c in ("", ".", "..") or c.endswith(".") or c.endswith(" ") or len(c) > 120:
            return False
    # (the same names as the Rust list: the install record, its signature, the setup's install-info.json and its uninstall.exe; installer audit 2026-11-22, finding 10)
    return comps[0].lower() not in ("data", ".staging", "install-info.json", "uninstall.exe") + SUITE_RESERVED


def suite_members(zip_path, top="MC-RS/"):
    """[(relative path, ZipInfo)] of the files of the zip that belong to the installed suite, sorted."""
    out = []
    with zipfile.ZipFile(zip_path) as z:
        for info in z.infolist():
            if info.is_dir() or not info.filename.startswith(top):
                continue
            rel = info.filename[len(top):]
            first = rel.split("/")[0].lower()
            if (first in SUITE_SKIP_TOP and not suite_wants_update_bundle(rel)) or first in SUITE_RESERVED:
                continue
            if not suite_valid_path(rel):
                raise SystemExit(f"REFUSED: {rel!r} may not go in the suite manifest")
            out.append((rel, info))
    out.sort(key=lambda t: t[0])
    lc = [r.lower() for r, _ in out]
    if len(set(lc)) != len(lc):
        raise SystemExit("REFUSED: the zip has two files whose names differ only in case")
    return out


SEQUENCE_FILE = "suite-sequence.txt"


def next_sequence(state_dir, now=None):
    """The manifest `sequence` of the next suite build: it only ever grows (update audit 2026-11-11, finding 4: an installed build refuses an older
    signed manifest). max(unix time, last + 1), remembered in `state_dir/suite-sequence.txt` next to the signing key (not secret). If the file
    cannot be written the time alone is returned (still growing unless the clock goes back)."""
    now = int(time.time() if now is None else now)
    p = Path(state_dir) / SEQUENCE_FILE
    try:
        last = int(p.read_text(encoding="ascii").strip())
    except (OSError, ValueError):
        last = 0
    seq = max(now, last + 1)
    try:
        p.parent.mkdir(parents=True, exist_ok=True)
        p.write_text(f"{seq}\n", encoding="ascii")
    except OSError:
        pass
    return seq


def build_suite(out_dir, zip_path, version, commit, compat, seed, notes="", top="MC-RS/", created=None, sequence=None, setup_sha256=""):
    """Writes `out_dir/{manifest.json, manifest.sig, files/<sha256>}` for every suite file of the zip (the layout the Server Manager serves);
    returns (out_dir, manifest dict). The manifest is signed with `seed` (the owner's key; this function never prints or stores it)."""
    out_dir = Path(out_dir)
    tmp = out_dir.with_name(out_dir.name + ".tmp")
    if tmp.exists():
        shutil.rmtree(tmp)
    (tmp / "files").mkdir(parents=True)
    entries = []
    with zipfile.ZipFile(zip_path) as z:
        for rel, info in suite_members(zip_path, top):
            data = z.read(info)
            h = hashlib.sha256(data).hexdigest()
            blob = tmp / "files" / h
            if not blob.exists():
                blob.write_bytes(data)
            entries.append({"path": rel, "size": len(data), "sha256": h})
    if not entries:
        raise SystemExit("REFUSED: the zip holds no suite files")
    fields = {
        "format": SUITE_FORMAT, "name": SUITE_NAME, "version": version, "commit": commit, "compat": compat,
        "created": created or time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()),
        "sequence": int(time.time()) if sequence is None else int(sequence),
        "files": entries, "notes": notes,
    }
    if setup_sha256:
        fields["setup_sha256"] = setup_sha256  # the web setup (/setup.exe): signed, so the host serves only a setup this manifest names
    manifest = json.dumps(fields, indent=1, sort_keys=True).encode("utf-8")
    (tmp / "manifest.json").write_bytes(manifest)
    (tmp / "manifest.sig").write_bytes(sign(seed, manifest))
    if out_dir.exists():
        shutil.rmtree(out_dir)
    os.replace(tmp, out_dir)
    return out_dir, json.loads(manifest)


def verify_suite(dir_, public):
    """(manifest dict, None) when the folder's signature and every blob are right, else (None, why)."""
    try:
        d = Path(dir_)
        manifest = (d / "manifest.json").read_bytes()
        if not verify(public, manifest, (d / "manifest.sig").read_bytes()):
            return None, "the signature does not match"
        m = json.loads(manifest)
        for e in m["files"]:
            if not suite_valid_path(e["path"]):
                return None, f"{e['path']!r} is not an allowed path"
            data = (d / "files" / e["sha256"]).read_bytes()
            if len(data) != e["size"] or hashlib.sha256(data).hexdigest() != e["sha256"]:
                return None, f"{e['path']} does not match its hash"
        return m, None
    except (KeyError, OSError, ValueError) as e:
        return None, f"unreadable: {e}"


def suite_dir_name(version, commit8):
    return f"suite-{version}-{commit8}"


def package_suite(out_dir, zip_path, version, commit8, notes="", label="suite", key_file=None, pubkey_file=None, setup_exe=None):
    """The packagers' entry: out_dir/suite-<version>-<commit8>/ from the finished zip. Returns (path, problem) like [package_bundle]: no key on this
    PC -> (None, the same warning the .mcu path prints); the committed public key not this key's -> written anyway, with the problem text."""
    seed = load_seed(key_file)
    if seed is None:
        problem = (f"NO SUITE MANIFEST: there is no update signing key on this PC ({key_file or key_path()}), so this build cannot be published to the "
                   "Server Manager. Make the key once: python -I tools/scripts/update_sign.py keygen (commit the public key it writes, then build "
                   "again). The zip was written without the suite folder.")
        banner(label, problem)
        return None, problem
    pk = Path(pubkey_file) if pubkey_file else PUBKEY_FILE
    pub = pk.read_text(encoding="ascii").strip() if pk.is_file() else ""
    problem = None
    if pub != public_key(seed).hex():
        problem = (f"WRONG PUBLIC KEY: {pk} is not the public key of this PC's signing key, so builds do not accept this suite. Put the output of "
                   "`python -I tools/scripts/update_sign.py pubkey` into that file, commit it and build again.")
        banner(label, problem)
    setup_sha = hashlib.sha256(Path(setup_exe).read_bytes()).hexdigest() if setup_exe and Path(setup_exe).is_file() else ""
    seq = next_sequence(Path(key_file).parent if key_file else key_path().parent)
    out, m = build_suite(Path(out_dir) / suite_dir_name(version, commit8), zip_path, version, commit8, read_compat(), seed, notes,
                         sequence=seq, setup_sha256=setup_sha)
    total = sum(e["size"] for e in m["files"])
    print(f"[{label}] {out} ({len(m['files'])} files, {total // (1 << 20)} MB, compat {m['compat']}): manifest.json + manifest.sig + files/<sha256>")
    return out, problem


# ---- command line ----
_VECTORS = [
    ("9d61b19deffd5a60ba844af492ec2cc44449c5697b326919703bac031cae7f60", "d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a", "",
     "e5564300c360ac729086e2cc806e828a84877f1eb8e5d974d873e065224901555fb8821590a33bacc61e39701cf9b46bd25bf5f0595bbe24655141438e7a100b"),
    ("4ccd089b28ff96da9db6c346ec114e0f5b8a319f35aba624da8cf6ed4fb8a6fb", "3d4017c3e843895a92b70aa74d1b7ebc9c982ccf2ec4968cc0cd55f12af4660c", "72",
     "92a009a9f0d4cab8720e820b5f642540a2b27b5416503f8fb3762223ebdb69da085ac1e43e15996e458f3613d0f11d8c387b2eaeb4302aeeb00d291612bb0c00"),
]


def selftest():
    import tempfile
    for seed, pub, msg, sig in _VECTORS:
        seed, pub, msg, sig = (bytes.fromhex(x) for x in (seed, pub, msg, sig))
        assert public_key(seed) == pub, "public key"
        assert sign(seed, msg) == sig, "signature"
        assert verify(pub, msg, sig), "verify"
        assert not verify(pub, msg + b"x", sig), "tampered message"
    with tempfile.TemporaryDirectory() as d:
        f = Path(d) / "mc-client.exe"
        f.write_bytes(b"MZ client")
        seed = bytes(range(32))
        out = build_bundle(Path(d) / "u.mcu", {"mc-client.exe": f}, "0.7.0", "abcd1234", 3, seed)
        m, why = verify_bundle(out, public_key(seed))
        assert m and m["compat"] == 3, why
        assert verify_bundle(out, public_key(bytes(32)))[0] is None
        try:
            build_bundle(Path(d) / "bad.mcu", {"client.jar": f}, "0", "0", 1, seed)
            raise AssertionError("a jar got into a bundle")
        except SystemExit:
            pass
    with tempfile.TemporaryDirectory() as d:
        d = Path(d)
        serve, agent = d / "mc_serve", d / "mc-agent"
        serve.write_bytes(b"\x7fELF serve")
        agent.write_bytes(b"\x7fELF agent")
        seed = bytes(range(32))
        mcl = build_bundle(d / "s.mcl", {"mc_serve": serve, "mc-agent": agent}, "0.7.0", "abcd1234", 3, seed, PLATFORM_LINUX)
        assert verify_bundle(mcl, public_key(seed), PLATFORM_LINUX)[0], "linux bundle"
        assert verify_bundle(mcl, public_key(seed))[0] is None, "a Windows reader refuses a linux bundle"
        one = write_agent_file(d / "one", agent, mcl)
        assert read_agent_file(one) == mcl.read_bytes() and read_agent_file(agent) is None
        try:
            build_bundle(d / "bad.mcl", {"mc-client.exe": serve}, "0", "0", 1, seed, PLATFORM_LINUX)
            raise AssertionError("a Windows name got into a linux bundle")
        except SystemExit:
            pass
    print("selftest OK")


def main(argv):
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = ap.add_subparsers(dest="cmd", required=True)
    sub.add_parser("keygen")
    sub.add_parser("pubkey")
    sub.add_parser("selftest")
    b = sub.add_parser("bundle")
    b.add_argument("--out", required=True)
    b.add_argument("--version", required=True)
    b.add_argument("--commit", required=True)
    b.add_argument("--compat", type=int)
    b.add_argument("--platform", default=PLATFORM_WINDOWS, choices=sorted(NAMES))
    b.add_argument("files", nargs="+")
    v = sub.add_parser("verify")
    v.add_argument("bundle")
    v.add_argument("--pubkey")
    v.add_argument("--platform", default=PLATFORM_WINDOWS, choices=sorted(NAMES))
    af = sub.add_parser("agent-file", help="write the one install file: the agent ELF + a .mcl + the trailer")
    af.add_argument("--out", required=True)
    af.add_argument("--agent", required=True)
    af.add_argument("--mcl", required=True)
    a = ap.parse_args(argv)
    if a.cmd == "keygen":
        pub = keygen().hex()
        print(f"private key: {key_path()} (keep it; never commit it)")
        print(f"public key:  {pub}")
        if not PUBKEY_FILE.is_file() or not PUBKEY_FILE.read_text(encoding="ascii").strip():
            PUBKEY_FILE.write_text(pub + "\n", encoding="ascii")
            print(f"written to {PUBKEY_FILE.relative_to(ROOT)}: commit that file, then build (builds before it refuse every update)")
        else:
            print(f"{PUBKEY_FILE.relative_to(ROOT)} already holds a key: replace its content with the line above if that is what you want")
    elif a.cmd == "pubkey":
        seed = load_seed()
        if seed is None:
            raise SystemExit("no key on this PC: python -I tools/scripts/update_sign.py keygen")
        print(public_key(seed).hex())
    elif a.cmd == "selftest":
        selftest()
    elif a.cmd == "bundle":
        seed = load_seed()
        if seed is None:
            raise SystemExit("no key on this PC: python -I tools/scripts/update_sign.py keygen")
        files = {Path(f).name: Path(f) for f in a.files}
        out = build_bundle(a.out, files, a.version, a.commit, a.compat if a.compat is not None else read_compat(), seed, a.platform)
        print(out)
    elif a.cmd == "agent-file":
        print(write_agent_file(a.out, a.agent, a.mcl))
    elif a.cmd == "verify":
        pub = bytes.fromhex(a.pubkey) if a.pubkey else bytes.fromhex(PUBKEY_FILE.read_text(encoding="ascii").strip())
        m, why = verify_bundle(a.bundle, pub, a.platform)
        if m is None:
            raise SystemExit(f"BAD: {why}")
        print(f"OK: v{m['version']} ({m['commit']}), compat {m['compat']}, {len(m['files'])} files")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
