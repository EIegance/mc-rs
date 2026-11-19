"""PERF-GEN: the client's steady-state frame, by place and render distance (standing and looking round in loaded terrain).

    python -I tools/scripts/gen_bench.py [--exe EXE] [--places plains,forest,village,mountain,cave] [--views 12,16,32] [--rounds 1]
                                         [--env KEY=VAL ...] [--label L] [--json OUT] [--gpupass]

Each run is `perf_bench.py run rust` in a world copied from a screens scene's capture (same worlds as occlusion_bench.py), the camera standing
still after the warm-up and turning (spin). Printed per place and view: the medians over the measured frames of wall ms, main-thread CPU ms
(`cpu_total`), the render thread's CPU (`emu_worker_cpu`) and busy ms (`#emu_worker_us`), the GPU ms of the frame (`#gpu_us`), and the main
thread's biggest spans. `--gpupass` adds `MC_GPU_PASS=1` (GPU ms per lap, `#g_*`). Without `--json` the numbers are only printed.

PERF-GEN-3 additions:
  --fly N [--speed S]   measure N ticks of flight (S blocks per tick, 0.28 = sprinting; the camera moves every frame, chunks stream in) instead of the spin
  places nether (the plains world with the player in dimension -1; the Nether is generated on demand), rain (plains, level.dat raining), snow (the taiga of
        leaves_spruce, raining: snow), fx (build_world.py `fxfield`: fire on netherrack, torches, nether portals, burn-out torch clocks, powered dust, lava)
  --scenes a,b [--wait N]   screens scenes (crowds, item piles, particles) through walk_bench.one, medians of --rounds runs
  --env MC_PROFILE=DIR [MC_PROFILE_RT=1] [MC_PROFILE_US=500] [MC_PROFILE_FROM=<bench tick> | MC_PROFILE_FROM_FRAME=<frame>]
        the sampling profile (client feature `perf-probe`; the pdb must lie next to the exe as mc_client.pdb): DIR/profile.txt is the main thread,
        DIR/rt/profile.txt the render thread (`emu-worker`); the _FROM variables leave the warm-up out
"""
import argparse
import gzip
import json
import shutil
import struct
import statistics
import subprocess
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import graph_bench as gb  # noqa: E402
import occlusion_bench as ob  # noqa: E402
import perf_bench as pb  # noqa: E402

# place -> (seed, scene whose capture holds the world, x, y, z of the eye)
PLACES = {
    "plains": (13, "plains", 156.5, 71.0, 300.5),
    "forest": (13, "forest", 60.5, 75.0, 136.5),
    "village": (60, "sg_village", 179.5, 71.62, 0.5),
    "mountain": (25, "sg_mountain", -248.5, 97.62, 275.5),
    "cave": (5, "sg_cave", -8.5, 22.62, -200.5),
    # the Nether: the plains world with the player file of "Bench" in dimension -1 at x y z (Nether coordinates; the Nether is generated on demand)
    "nether": (113, "plains", 20.5, 70.0, 37.5),
    # rain on the plains world (level.dat raining=1) and snow in the taiga of leaves_spruce (PERF-RAIN's scene)
    "rain": (213, "plains", 156.5, 71.0, 300.5),
    "snow": (214, "leaves_spruce", 584.5, 95.0, 572.5),
    # the Rust-only synthetic field of tools/screens/build_world.py (fire, torches, portals, redstone clocks / dust, lava)
    "fx": (215, "@fxfield", 30.5, 8.0, 30.5),
}
NETHER_PLACES = {"nether"}
WEATHER_PLACES = {"rain", "snow"}


def _nbt_walk(b, i, t, edit):
    """Walks the payload of tag type t at b[i:] and returns the index after it; `edit(name_path, t, i, b)` may rewrite bytes in place (same length)."""
    if t == 1:
        return i + 1
    if t == 2:
        return i + 2
    if t in (3, 5):
        return i + 4
    if t in (4, 6):
        return i + 8
    if t == 7:
        return i + 4 + struct.unpack_from(">i", b, i)[0]
    if t == 8:
        return i + 2 + struct.unpack_from(">H", b, i)[0]
    if t == 9:
        et, n = b[i], struct.unpack_from(">i", b, i + 1)[0]
        i += 5
        for _ in range(n):
            i = _nbt_walk(b, i, et, edit)
        return i
    if t == 10:
        while b[i] != 0:
            ct = b[i]
            nl = struct.unpack_from(">H", b, i + 1)[0]
            name = b[i + 3:i + 3 + nl].decode()
            i += 3 + nl
            edit(name, ct, i, b)
            i = _nbt_walk(b, i, ct, edit)
        return i + 1
    if t == 11:
        return i + 4 + 4 * struct.unpack_from(">i", b, i)[0]
    raise ValueError(t)


def nether_player(src_dat, dst_dat, x, y, z):
    """Copies a player file with `Dimension` -1 and `Pos` x y z (same-length edits of the gzip'd NBT)."""
    b = bytearray(gzip.decompress(Path(src_dat).read_bytes()))

    def edit(name, t, i, b):
        if name == "Dimension" and t == 3:
            struct.pack_into(">i", b, i, -1)
        elif name == "Pos" and t == 9:
            for k, v in enumerate((x, y, z)):
                struct.pack_into(">d", b, i + 5 + 8 * k, v)

    assert b[0] == 10
    nl = struct.unpack_from(">H", b, 1)[0]
    _nbt_walk(b, 3 + nl, 10, edit)
    Path(dst_dat).parent.mkdir(parents=True, exist_ok=True)
    Path(dst_dat).write_bytes(gzip.compress(bytes(b)))


def set_raining(level_dat):
    """level.dat with raining = 1 and a long rainTime (same-length edits)."""
    b = bytearray(gzip.decompress(Path(level_dat).read_bytes()))

    def edit(name, t, i, b):
        if name == "raining" and t == 1:
            b[i] = 1
        elif name == "rainTime" and t == 3:
            struct.pack_into(">i", b, i, 100000000)

    nl = struct.unpack_from(">H", b, 1)[0]
    _nbt_walk(b, 3 + nl, 10, edit)
    Path(level_dat).write_bytes(gzip.compress(bytes(b)))


def make_world(seed, scene, *_pos):
    """The world of a place: a screens scene's capture, `@name` = a synthetic world of build_world.py; the weather places are rainy copies."""
    d = pb.world_dir(seed)
    if (d / "level.dat").exists():
        return
    if scene.startswith("@"):
        d.parent.mkdir(parents=True, exist_ok=True)
        subprocess.run([sys.executable, "-I", str(HERE.parent / "screens" / "build_world.py"), scene[1:], str(d)], check=True)
        return
    ob.make_world(seed, scene)


def make_nether_world(seed, scene, x, y, z):
    d = pb.world_dir(seed)
    if (d / "level.dat").exists():
        return
    ob.make_world(seed, scene)
    nether_player(d / "level.dat", d / "level.dat", x, y, z)  # (a single-player world takes its player from level.dat's Player tag)
    players = d / "players"
    if players.exists():
        shutil.rmtree(players)


def medians(tag, warm, spin, fly=0):
    """{column: median} over the frames of the measured phase of a frame log (steady frames only: cpu_total at least half the 90th percentile)."""
    lines = (pb.RESULTS / f"{tag}.frames").read_text(encoding="utf-8").splitlines()
    ni = next(i for i, l in enumerate(lines) if l.startswith("names "))
    names = ["(wall)"] + lines[ni].split()[1:]
    ib = names.index("#bt")
    rows = []
    for l in lines[ni + 1:]:
        p = l.split()
        if len(p) < 3 or not p[0].isdigit():
            continue
        v = [float(x) for x in p[1:]]
        v += [0.0] * (len(names) - len(v))
        if (warm + spin <= v[ib] < warm + spin + fly) if fly else (warm <= v[ib] < warm + spin):
            rows.append(v)
    if not rows:
        return None
    k = names.index("cpu_total")
    p90 = sorted(r[k] for r in rows)[int(len(rows) * 0.9)]
    steady = [r for r in rows if r[k] >= p90 * 0.5] or rows
    out = {n: statistics.median(r[i] for r in steady) for i, n in enumerate(names)}
    for i, n in enumerate(names):
        if n in ("ticks", "#ticks"):
            out[n + "~sum"] = sum(r[i] for r in rows)
    out["(frames)"] = len(rows)
    out["(wall mean)"] = statistics.fmean(r[0] for r in rows)
    out["(wall p99)"] = sorted(r[0] for r in rows)[int((len(rows) - 1) * 0.99)]
    return out


def scene_runs(a):
    """The scenes' steady frames (walk_bench.parse_log: medians after the first third of the run) at 1280x720."""
    import tempfile
    import walk_bench as wb
    import os
    exe = Path(a.exe)
    scenes = a.scenes.split(",")
    os.environ.update(dict(kv.split("=", 1) for kv in a.env))
    out = {}
    with tempfile.TemporaryDirectory() as tmp:
        wb.sized_scenes(["1280x720"], scenes, tmp)
        if a.wait:
            for sc in scenes:
                with open(Path(tmp) / "1280x720" / f"{sc}.txt", "a", encoding="utf-8") as f:
                    f.write(f"wait={a.wait}" + chr(10))
        wb.screens.SCENES = Path(tmp) / "1280x720"
        print(f"{'scene':14} {'wall':>7} {'cpu main':>8} {'rt cpu':>7} {'rt busy':>7} {'gpu':>6}   top main-thread spans (ms)")
        for sc in scenes:
            rows = [wb.one(sc, exe, "on", False)[0] for _ in range(a.rounds)]
            med = lambda k: statistics.median(r.get(k, 0.0) for r in rows)  # noqa: E731
            spans = sorted(((med(n), n) for n in rows[0] if not n.startswith(("#", "(")) and n not in ("cpu_total", "emu_worker_cpu") and not n.startswith("l_")), reverse=True)
            print(f"{sc:14} {med('(wall per frame)'):7.3f} {med('cpu_total'):8.3f} {med('emu_worker_cpu'):7.3f} {med('#emu_worker_us') / 1000:7.3f} {med('#gpu_us') / 1000:6.3f}   "
                  + ", ".join(f"{n} {v:.3f}" for v, n in spans[:a.top]), flush=True)
            out[sc] = {n: med(n) for n in rows[0]}
    if a.json:
        Path(a.json).write_text(json.dumps(out, indent=1), encoding="utf-8")


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--exe", default=str(pb.s.ROOT / "target" / "release" / "mc-client.exe"))
    ap.add_argument("--places", default="plains,forest,village,mountain,cave")
    ap.add_argument("--views", default="12,16,32")
    ap.add_argument("--rounds", type=int, default=1)
    ap.add_argument("--warm", type=int, default=0)
    ap.add_argument("--spin", type=int, default=500)
    ap.add_argument("--fly", type=int, default=0, help="measure the flight phase instead (--spin 0): ticks of flight at --speed blocks per tick (walking 0.215)")
    ap.add_argument("--speed", type=float, default=0.28)
    ap.add_argument("--env", action="append", default=[])
    ap.add_argument("--label", default="run")
    ap.add_argument("--json", default="")
    ap.add_argument("--gpupass", action="store_true")
    ap.add_argument("--top", type=int, default=8)
    ap.add_argument("--wait", type=int, default=0, help="scenes: override the scene's wait (ticks before the capture); a longer run gives more steady frames")
    ap.add_argument("--scenes", default="", help="screens scenes run through walk_bench.one (entity crowds, items, the Nether): --rounds runs each, median")
    a = ap.parse_args()
    if a.scenes:
        return scene_runs(a)
    results = {}
    for place in a.places.split(","):
        if place in NETHER_PLACES:
            make_nether_world(*PLACES[place][:2], *PLACES[place][2:])
        else:
            make_world(*PLACES[place][:2])
            if place in WEATHER_PLACES:
                set_raining(pb.world_dir(PLACES[place][0]) / "level.dat")
    for rnd in range(a.rounds):
        for place in a.places.split(","):
            seed, _, x, y, z = PLACES[place]
            for view in map(int, a.views.split(",")):
                warm = a.warm or {12: 1500, 16: 2000}.get(view, 3500)
                tag = f"gen-{a.label}-{place}-{view}-{rnd}"
                cmd = [sys.executable, "-I", str(HERE / "perf_bench.py"), "run", "rust", "--exe", a.exe, "--tag", tag, "--seed", str(seed), "--view", str(min(view, 32)),
                       "--render", "0", "--x", str(x), "--y", str(y), "--z", str(z), "--warm", str(warm), "--spin", str(a.spin), "--fly", str(a.fly), "--speed", str(a.speed), "--timeout", "1500",
                       "--env", "MC_GFX_RENDERER=vulkan", "--env", f"MC_GFX_RENDER_DISTANCE={view}", "--env", "MC_GPU_TIMER=1", "--env", "MC_GFX_FPS_LIMIT=unlimited"]
                if a.gpupass:
                    cmd += ["--env", "MC_GPU_PASS=1"]
                for kv in a.env:
                    cmd += ["--env", kv]
                if gb.wait_idle(0):
                    print(f"{tag}: another client still runs, measured anyway", flush=True)
                r = subprocess.run(cmd, capture_output=True, text=True)
                m = medians(tag, warm, a.spin, a.fly) if (pb.RESULTS / f"{tag}.frames").exists() else None
                if m is None:
                    print(f"{tag}: no result\n{r.stdout[-1500:]}{r.stderr[-1500:]}", flush=True)
                    continue
                results.setdefault(f"{place}/{view}", []).append(m)
                print(f"{tag}: wall {m['(wall)']:.3f} cpu {m['cpu_total']:.3f} rt {m.get('emu_worker_cpu', 0):.3f} gpu {m.get('#gpu_us', 0) / 1000:.3f} ms ({m['(frames)']:.0f} frames)", flush=True)
    print()
    print(f"{'place/view':14} {'wall':>7} {'fps':>6} {'cpu main':>8} {'rt cpu':>7} {'rt busy':>7} {'gpu':>6}   top main-thread spans (ms)")
    summary = {}
    for key, ms in sorted(results.items()):
        med = lambda k: statistics.median(m.get(k, 0.0) for m in ms)  # noqa: E731
        spans = sorted(((med(n), n) for n in ms[0] if not n.startswith(("#", "(")) and n not in ("cpu_total", "emu_worker_cpu") and not n.startswith("l_")), reverse=True)
        top = ", ".join(f"{n} {v:.3f}" for v, n in spans[:a.top])
        wall = med("(wall mean)")
        print(f"{key:14} {wall:7.3f} {1000 / wall:6.0f} {med('cpu_total'):8.3f} {med('emu_worker_cpu'):7.3f} {med('#emu_worker_us') / 1000:7.3f} {med('#gpu_us') / 1000:6.3f}   {top}")
        summary[key] = {n: med(n) for n in ms[0]}
        if a.gpupass:
            g = sorted(((med(n), n) for n in ms[0] if n.startswith("#g_")), reverse=True)
            print("    gpu laps (us): " + ", ".join(f"{n[3:]} {v:.0f}" for v, n in g[:10]))
    if a.json:
        Path(a.json).write_text(json.dumps(summary, indent=1), encoding="utf-8")


if __name__ == "__main__":
    import bgproc  # noqa: E402
    bgproc.mark_bench()  # a benchmark: exclusive PC game session (pc_gate.py)
    main()
