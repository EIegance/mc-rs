"""LOD-SERVER-CACHE probe: what the LOD costs a client when the server builds it (`lod-server-cache=true`) and when the client builds its own from
the chunks it is sent, on an explored world, flying over terrain the client has not seen.

    python -I tools/scripts/lod_server_probe.py prep [--root CHECKOUT]          (explores 81 x 81 chunks, once; reuses far_ring_probe's world if present)
    python -I tools/scripts/lod_server_probe.py run TAG --rd 16 --mode off|client|server [--lod-distance 40] [--shot PNG]
    python -I tools/scripts/lod_server_probe.py report TAG [TAG ...]

Modes (the server always has `max-lod-render-distance` = lod distance, view-distance 10, the far ring on):
  off     client `lod` off                                  (the cost of seeing RD chunks the vanilla way)
  client  client `lod` on, server `lod-server-cache` off    (the client builds LOD from the chunks it is sent)
  server  client `lod` on, server `lod-server-cache` true   (the server's sections fill the client's cache)
The client's CPU is read per thread from Windows (GetThreadTimes, thread names from SetThreadDescription) once a second; `report` prints the totals
per thread group for the run after the join, the client's own LOD counters (MC_LOD_LOG) and the server's `[lod-server]` line. Needs the PC's
target/cross build (mc-client.exe + mc_serve.exe) of CHECKOUT. Windows only; no focus (bgproc).
"""
import argparse
import ctypes
import ctypes.wintypes as wt
import json
import os
import re
import shutil
import subprocess
import sys
import threading
import time
import zlib
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import bgproc  # noqa: E402

WORK = Path(os.environ.get("MC_LODSRV_DIR", "D:/mc-offload/scratch/lod-server-cache"))
PORT = 25778


def exes(a):
    root = Path(a.root) if a.root else HERE.parents[1]
    for sub in ("target/cross/dist", "target/release", "target/cross/release"):
        c = root / sub / "mc-client.exe"
        if c.exists():
            return c, root / sub / "mc_serve.exe", root / "vendor-private" / "1.6.4" / "client.jar"
    raise SystemExit("no mc-client.exe under target/")


def start_server(a, files, lod_max, cache, view=10):
    client, server, jar = exes(a)
    props = f"online-mode=false\nserver-ip=127.0.0.1\nserver-port={PORT}\nlevel-name=world\nview-distance={view}\nmax-lod-render-distance={lod_max}\n"
    props += f"lod-server-cache={'true' if cache else 'false'}\n"
    (files / "server.properties").write_text(props)
    (files / "ops.txt").write_text("Bench\n")
    out = open(files / "server.out", "w", encoding="utf-8")
    env = dict(os.environ, MC_TICKSTAT="2")
    p = bgproc.popen_game([str(server), "--world", str(files / "world"), "--files", str(files), "--host", "127.0.0.1", "--port", str(PORT), "--view", str(view),
                          "--op", "Bench", "--jar", str(jar)], cwd=files, stdout=out, stderr=subprocess.STDOUT, stdin=subprocess.PIPE, env=env)
    return p, out


def stop_server(p, out):
    try:
        p.stdin.write(b"stop\n")
        p.stdin.flush()
        p.wait(timeout=60)
    except Exception:
        p.kill()
        p.wait()
    out.close()


# ---- per-thread CPU of a process (Windows) ----
k32 = ctypes.WinDLL("kernel32", use_last_error=True)
TH32CS_SNAPTHREAD = 4
THREAD_QUERY_LIMITED = 0x0800


class THREADENTRY32(ctypes.Structure):
    _fields_ = [("dwSize", wt.DWORD), ("cntUsage", wt.DWORD), ("th32ThreadID", wt.DWORD), ("th32OwnerProcessID", wt.DWORD), ("tpBasePri", wt.LONG),
                ("tpDeltaPri", wt.LONG), ("dwFlags", wt.DWORD)]


class FILETIME(ctypes.Structure):
    _fields_ = [("lo", wt.DWORD), ("hi", wt.DWORD)]

    def secs(self):
        return ((self.hi << 32) | self.lo) / 1e7


k32.OpenThread.restype = wt.HANDLE
k32.CreateToolhelp32Snapshot.restype = wt.HANDLE
k32.GetThreadDescription.argtypes = [wt.HANDLE, ctypes.POINTER(ctypes.c_wchar_p)]


def thread_cpu(pid):
    """{tid: (name, cpu seconds)} of the process."""
    out = {}
    snap = k32.CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0)
    e = THREADENTRY32()
    e.dwSize = ctypes.sizeof(e)
    ok = k32.Thread32First(snap, ctypes.byref(e))
    while ok:
        if e.th32OwnerProcessID == pid:
            h = k32.OpenThread(THREAD_QUERY_LIMITED, False, e.th32ThreadID)
            if h:
                c, x, kt, ut = FILETIME(), FILETIME(), FILETIME(), FILETIME()
                if k32.GetThreadTimes(h, ctypes.byref(c), ctypes.byref(x), ctypes.byref(kt), ctypes.byref(ut)):
                    name = ctypes.c_wchar_p()
                    if k32.GetThreadDescription(h, ctypes.byref(name)) == 0 and name.value:
                        n = name.value
                    else:
                        n = ""
                    out[e.th32ThreadID] = (n, kt.secs() + ut.secs())
                k32.CloseHandle(h)
        ok = k32.Thread32Next(snap, ctypes.byref(e))
    k32.CloseHandle(snap)
    return out


def group(name, tid, main_tid):
    if tid == main_tid:
        return "main"
    for p in ("lod-live", "lod-import", "lod-mesh", "lod-plan", "lod-"):
        if name.startswith(p):
            return p.rstrip("-") if p != "lod-" else "lod-other"
    for p in ("mesh", "chunk", "far", "decode", "render", "emu", "audio"):
        if name.lower().startswith(p):
            return p
    return name.split("-")[0] if name else "unnamed"


class Poller(threading.Thread):
    def __init__(self, pid):
        super().__init__(daemon=True)
        self.pid, self.samples, self.stop = pid, [], False

    def run(self):
        t0 = time.time()
        while not self.stop:
            try:
                s = thread_cpu(self.pid)
                if s:
                    self.samples.append((time.time() - t0, s))
            except Exception:
                pass
            time.sleep(1.0)


def start_client(a, game, script, tag, rd, lod):
    client, server, jar = exes(a)
    game.mkdir(parents=True, exist_ok=True)
    opts = {"music": "0.0", "sound": "0.0", "pauseOnLostFocus": "false", "difficulty": "1", "fpsLimit": "0"}
    (game / "options.txt").write_text("".join(f"{k}:{v}\n" for k, v in opts.items()), encoding="utf-8")
    sc = game.parent / f"script-{tag}.txt"
    sc.write_text(script)
    cmd = [str(client), "--jar", str(jar), "--gameDir", str(game), "--username", "Bench", "--no-tips", "--width", "854", "--height", "480", "--do", "@" + str(sc),
           "--connect", f"127.0.0.1:{PORT}"]
    env = dict(os.environ, MC_NO_FOCUS="1", MC_AUTO_RESPAWN="1", MC_SCRIPT_DEAD_OK="1", MC_GFX_RENDERER="vulkan", MC_GFX_RENDER_DISTANCE=str(rd), MC_LOD_LOG="1",
               MC_OPT_LOD="on" if lod else "off", MC_OPT_LOD_DISTANCE=str(getattr(a, "lod_distance", 40)), MC_OPT_LOD_CACHE_MB="1024")
    lf = open(game.parent / f"{tag}.client.out", "w", encoding="utf-8")
    return bgproc.popen_background(cmd, cwd=game, env=env, stdout=lf, stderr=subprocess.STDOUT), lf


def prep(a):
    src = Path("U:/mcwt/far-ring-probe/world0")
    WORK.mkdir(parents=True, exist_ok=True)
    dst = WORK / "world0"
    if dst.exists():
        print("prep: world0 exists")
        return
    if src.exists():
        shutil.copytree(src, dst)
        print("prep: copied the far ring probe's world")
        return
    files = WORK / "files-prep"
    if files.exists():
        shutil.rmtree(files)
    files.mkdir(parents=True)
    (files / "world").mkdir()
    steps = ["wait:100", "say:/gamerule doDaylightCycle false", "say:/gamerule doMobSpawning false", "say:/gamemode 1", "wait:2"]
    for gx in (-30, -10, 10, 30):
        for gz in (-30, -10, 10, 30):
            steps += [f"say:/tp Bench {gx * 16 + 8.5} 120 {gz * 16 + 8.5}", f"wait:{a.settle}"]
    steps += ["say:/tp Bench 8.5 120 8.5", f"wait:{a.settle}", "quit"]
    p, out = start_server(a, files, 0, False)
    time.sleep(25)
    cp, lf = start_client(a, WORK / "game-prep", "|".join(steps), "prep", 8, False)
    try:
        cp.wait(timeout=1800)
    finally:
        if cp.poll() is None:
            cp.kill()
            cp.wait()
        lf.close()
        stop_server(p, out)
    shutil.copytree(files / "world", dst)
    print("prep: world0 saved")


def run(a):
    files = WORK / f"files-{a.tag}"
    if files.exists():
        shutil.rmtree(files)
    files.mkdir(parents=True)
    shutil.copytree(WORK / "world0", files / "world")
    game = WORK / f"game-{a.tag}"
    if game.exists():
        shutil.rmtree(game)
    lod = a.mode != "off"
    # fly east at y 200 over terrain the client has not seen: a hop of 3 chunks every 1.5 s (30 ticks)
    steps = ["wait:100", "say:/gamemode 1", "say:/tp Bench -480.5 200.5 8.5", "look:270,15", f"wait:{a.fill}"]
    if a.shot:
        steps += [f"shot:{a.shot}", "wait:20"]
    for i in range(a.hops):
        steps += [f"say:/tp Bench {-480.5 + (i + 1) * 48} 200.5 8.5", "wait:30"]
    if a.shot2:
        steps += ["wait:100", f"shot:{a.shot2}", "wait:20"]
    steps += ["quit"]
    p, out = start_server(a, files, a.lod_distance, a.mode == "server")
    time.sleep(25)
    cp, lf = start_client(a, game, "|".join(steps), a.tag, a.rd, lod)
    poll = Poller(cp.pid)
    poll.start()
    t0 = time.time()
    try:
        cp.wait(timeout=a.timeout)
    finally:
        poll.stop = True
        if cp.poll() is None:
            cp.kill()
            cp.wait()
        lf.close()
        stop_server(p, out)
    shutil.copyfile(files / "server.out", WORK / f"{a.tag}.server.out")
    main_tid = min(poll.samples[-1][1]) if poll.samples else 0
    json.dump({"samples": [(t, {str(k): v for k, v in s.items()}) for t, s in poll.samples], "main_tid": main_tid}, open(WORK / f"{a.tag}.cpu.json", "w"))
    print(f"{a.tag}: run in {time.time() - t0:.0f} s, {len(poll.samples)} cpu samples")


def png_rgb(path):
    d = Path(path).read_bytes()
    pos, idat, w, h, ct = 8, b"", 0, 0, 2
    while pos < len(d):
        n = int.from_bytes(d[pos:pos + 4], "big")
        typ = d[pos + 4:pos + 8]
        body = d[pos + 8:pos + 8 + n]
        if typ == b"IHDR":
            w, h, depth, ct = int.from_bytes(body[:4], "big"), int.from_bytes(body[4:8], "big"), body[8], body[9]
            assert depth == 8 and ct in (2, 6) and body[12] == 0
        elif typ == b"IDAT":
            idat += body
        pos += 12 + n
    bpp = 3 if ct == 2 else 4
    raw = zlib.decompress(idat)
    stride = w * bpp
    rows, prev = [], bytearray(stride)
    for y in range(h):
        f = raw[y * (stride + 1)]
        cur = bytearray(raw[y * (stride + 1) + 1:(y + 1) * (stride + 1)])
        for i in range(stride):
            a_ = cur[i - bpp] if i >= bpp else 0
            b_ = prev[i]
            c_ = prev[i - bpp] if i >= bpp else 0
            if f == 1:
                cur[i] = (cur[i] + a_) & 255
            elif f == 2:
                cur[i] = (cur[i] + b_) & 255
            elif f == 3:
                cur[i] = (cur[i] + ((a_ + b_) >> 1)) & 255
            elif f == 4:
                pa, pb, pc = abs(b_ - c_), abs(a_ - c_), abs(a_ + b_ - 2 * c_)
                cur[i] = (cur[i] + (a_ if pa <= pb and pa <= pc else b_ if pb <= pc else c_)) & 255
        rows.append(cur)
        prev = cur
    return w, h, bpp, rows


def diff_pct(p1, p2, thresh=24):
    w, h, bpp, r1 = png_rgb(p1)
    _, _, _, r2 = png_rgb(p2)
    bad = 0
    for y in range(h):
        a_, b_ = r1[y], r2[y]
        for x in range(0, w * bpp, bpp):
            if abs(a_[x] - b_[x]) + abs(a_[x + 1] - b_[x + 1]) + abs(a_[x + 2] - b_[x + 2]) > thresh:
                bad += 1
    return 100.0 * bad / (w * h)


def report(a):
    for tag in a.tags:
        j = json.load(open(WORK / f"{tag}.cpu.json"))
        main_tid = str(j["main_tid"])
        samples = j["samples"]
        if len(samples) < 2:
            print(tag, "no samples")
            continue
        first, last = samples[0][1], samples[-1][1]
        tot, wall = {}, samples[-1][0] - samples[0][0]
        for tid, (name, cpu) in last.items():
            base = first.get(tid, (name, 0.0))[1]
            g = group(name, int(tid), int(main_tid))
            tot[g] = tot.get(g, 0.0) + (cpu - base)
        parts = ", ".join(f"{k} {v:.1f}" for k, v in sorted(tot.items(), key=lambda kv: -kv[1]) if v >= 0.05)
        print(f"{tag}: wall {wall:.0f} s, process CPU {sum(tot.values()):.1f} s: {parts}")
        co = (WORK / f"{tag}.client.out")
        lines = [l for l in co.read_text(errors="replace").splitlines() if l.startswith("[lod]")]
        for l in lines[-3:]:
            print("   ", l[:400])
        so = WORK / f"{tag}.server.out"
        if so.exists():
            sl = [l for l in so.read_text(errors="replace").splitlines() if l.startswith("[lod-server]")]
            if sl:
                print("    server:", sl[-1][:500])
            ts = [l for l in so.read_text(errors="replace").splitlines() if "[tickstat]" in l and not l.startswith("[tickstat] slow") and "1 players" in l]
            if ts:
                print("    server tick:", ts[len(ts) // 2][:160])
    if a.diff:
        print(f"picture difference {a.diff[0]} vs {a.diff[1]}: {diff_pct(a.diff[0], a.diff[1]):.2f} % of the pixels differ")


def main():
    ap = argparse.ArgumentParser()
    sub = ap.add_subparsers(dest="cmd", required=True)
    s = sub.add_parser("prep")
    s.add_argument("--root")
    s.add_argument("--settle", type=int, default=400)
    s = sub.add_parser("run")
    s.add_argument("tag")
    s.add_argument("--root")
    s.add_argument("--rd", type=int, default=16)
    s.add_argument("--mode", choices=("off", "client", "server"), default="server")
    s.add_argument("--lod-distance", type=int, default=40)
    s.add_argument("--fill", type=int, default=600)
    s.add_argument("--hops", type=int, default=18)
    s.add_argument("--timeout", type=int, default=900)
    s.add_argument("--shot")
    s.add_argument("--shot2")
    r = sub.add_parser("report")
    r.add_argument("tags", nargs="*")
    r.add_argument("--diff", nargs=2)
    a = ap.parse_args()
    {"prep": prep, "run": run, "report": report}[a.cmd](a)


if __name__ == "__main__":
    main()
