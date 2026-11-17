"""Vanilla-export check: a world mc_serve creates and saves loads in the ORIGINAL 1.6.4 server, which re-saves it at once;
every chunk must come back identical except LastUpdate (the original's clock moved) - and, in chunks with entities or
pending block ticks, what the one tick the original runs before it handles "stop" changes (Entities, TileTicks,
Sections).

mc_serve runs with MC_CHUNK_CODEC=zlib (zstd-wire.md): region chunks are zlib (type 2), the only kind the original 1.6.4 server and
this script read. The game's default (zstd, region type 5) is not vanilla-readable by design (hard rule 3); this check is
"vanilla export = zlib mode".

Run: cargo build --release -p mc-server && python -I tools/scripts/check_world_export.py [--seed N] [--exe PATH]
--exe: the mc_serve to test (default: this checkout's target/release; verify.py --export passes its snapshot's build).
Needs vendor-private/1.6.4/server.jar (tools/scripts/setup_reference.py fetch). Works in a gitignored run/ folder.
"""
import argparse
import os
import shutil
import socket
import struct
import subprocess
import sys
import time
import zlib
import gzip
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import bgproc  # noqa: E402

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "tools" / "scripts"))
import setup_reference as s  # noqa: E402

def nbt(b, i, t):
    if t==1: return struct.unpack('>b',b[i:i+1])[0], i+1
    if t==2: return struct.unpack('>h',b[i:i+2])[0], i+2
    if t==3: return struct.unpack('>i',b[i:i+4])[0], i+4
    if t==4: return struct.unpack('>q',b[i:i+8])[0], i+8
    if t==5: return struct.unpack('>f',b[i:i+4])[0], i+4
    if t==6: return struct.unpack('>d',b[i:i+8])[0], i+8
    if t==7:
        n=struct.unpack('>i',b[i:i+4])[0]; return bytes(b[i+4:i+4+n]), i+4+n
    if t==8:
        n=struct.unpack('>H',b[i:i+2])[0]; return b[i+2:i+2+n].decode('utf8','replace'), i+2+n
    if t==9:
        et=b[i]; n=struct.unpack('>i',b[i+1:i+5])[0]; i+=5; out=[]
        for _ in range(n):
            v,i=nbt(b,i,et); out.append(v)
        return out,i
    if t==10:
        d={}
        while True:
            tt=b[i]; i+=1
            if tt==0: return d,i
            n=struct.unpack('>H',b[i:i+2])[0]; k=b[i+2:i+2+n].decode('utf8'); i+=2+n
            v,i=nbt(b,i,tt); d[k]=v
    if t==11:
        n=struct.unpack('>i',b[i:i+4])[0]; return list(struct.unpack('>%di'%n,b[i+4:i+4+4*n])), i+4+4*n
    raise Exception(t)
def chunks(path):
    b=open(path,'rb').read(); out={}
    for idx in range(1024):
        loc=struct.unpack('>I',b[idx*4:idx*4+4])[0]
        if loc==0: continue
        off=(loc>>8)*4096; n=struct.unpack('>i',b[off:off+4])[0]; typ=b[off+4]
        raw=b[off+5:off+4+n]
        data=zlib.decompress(raw) if typ==2 else gzip.decompress(raw)
        root,_=nbt(data,3+struct.unpack('>H',data[1:3])[0],10)
        out[(idx&31, idx>>5)]=root['Level']
    return out


def stop_after(cmd, marker, cwd=None, extra_wait=0.0, env=None):
    """Runs cmd, types "stop" once a line containing marker appears; returns the output."""
    p = bgproc.popen_game(cmd, cwd=cwd, stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, env=env)
    out = []
    for line in p.stdout:
        out.append(line)
        if marker in line:
            time.sleep(extra_wait)
            p.stdin.write("stop\n")
            p.stdin.flush()
    p.wait(timeout=600)
    return "".join(out)


def free_ports(n):
    """n different ports nothing listens on (agents' servers on the shared VM may hold any fixed one): the sockets stay open
    together until all are chosen, so no port comes twice."""
    socks = [socket.socket() for _ in range(n)]
    try:
        for s in socks:
            s.bind(("127.0.0.1", 0))
        return [s.getsockname()[1] for s in socks]
    finally:
        for s in socks:
            s.close()


def free_port():
    """A port nothing listens on."""
    return free_ports(1)[0]


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--seed", type=int, default=3)
    ap.add_argument("--exe", help="the mc_serve binary to test (default: target/release/mc_serve of this checkout)")
    a = ap.parse_args()
    work = ROOT / "run" / "export-check"
    shutil.rmtree(work, ignore_errors=True)
    (work / "orig").mkdir(parents=True)
    exe = Path(a.exe) if a.exe else ROOT / "target" / "release" / ("mc_serve.exe" if os.name == "nt" else "mc_serve")
    if not exe.exists():
        sys.exit(f"{exe} is not built (cargo build --release -p mc-server)")
    out = stop_after([str(exe), "--world", str(work / "ours"), "--seed", str(a.seed), "--port", str(free_port())], "Done.",
                     env={**os.environ, "MC_CHUNK_CODEC": "zlib"})
    assert "Stopping the server" in out, out
    shutil.copytree(work / "ours", work / "orig" / "world")
    (work / "orig" / "server.properties").write_text(f"online-mode=false\nserver-port={free_port()}\nlevel-name=world\n")
    java = s.JDK8 / "bin" / ("java.exe" if os.name == "nt" else "java")
    jar = ROOT / "vendor-private" / "1.6.4" / "server.jar"
    log = stop_after([str(java), "-Xmx1G", "-cp", str(jar), "net.minecraft.server.MinecraftServer", "nogui"], "Done (", cwd=work / "orig")
    harmless = ("SocketException", "ops.txt", "white-list.txt")
    bad = [l for l in log.splitlines() if ("SEVERE" in l or "Exception" in l) and not any(h in l for h in harmless)]
    ok = True
    if bad:
        print("original server problems:", *bad[:10], sep="\n  ")
        ok = False
    for f in sorted((work / "ours" / "region").glob("*.mca")):
        mine, theirs = chunks(f), chunks(work / "orig" / "world" / "region" / f.name)
        diff, ticked = {}, {}
        for k in sorted(set(mine) | set(theirs)):
            la, lb = mine.get(k), theirs.get(k)
            if la is None or lb is None:
                diff["(missing)"] = diff.get("(missing)", 0) + 1
                continue
            active = bool(la.get("Entities")) or bool(la.get("TileTicks"))
            for x in set(la) | set(lb):
                if x == "LastUpdate" or la.get(x) == lb.get(x):
                    continue
                if active and x in ("Entities", "TileTicks", "Sections"):
                    ticked[x] = ticked.get(x, 0) + 1
                    continue
                diff[x] = diff.get(x, 0) + 1
        print(f"{f.name}: {len(mine)} chunks; changed by the original's tick: {ticked or 'none'}; other differences: {diff or 'none'}")
        ok = ok and not diff
    print("OK: the original loads and re-saves our world unchanged" if ok else "FAILED")
    sys.exit(0 if ok else 1)


if __name__ == "__main__":
    main()
