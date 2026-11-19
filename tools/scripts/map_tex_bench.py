"""CLIENT-PLAN-2 MAP-TEX / P-0: a wall of 48 maps in item frames, measured on the PC with the cross-built Windows client (focus-less, through bgproc),
A/B interleaved (MC_MAP_TEX=0 is vanilla's per-draw upload of one shared texture, MC_MAP_TEX=1 one texture per map, written when its colours change).

    python -I tools/scripts/map_tex_bench.py [--exe-dir DIR] [--out DIR] [--rounds 5] [--rd 12] [--measure 400] [--spots maps normal]
                                             [--a MC_MAP_TEX=0] [--b MC_MAP_TEX=1] [--shots]

A dedicated server (mc_serve.exe) on 127.0.0.1 with a flat world; one client session builds the wall (a stone wall at z = 10, 48 item frames (Direction 2, TileZ = the wall's z) with a filled
map each on its north face); then for each round and spot one session per side (alternating which goes first), each writing MC_FRAME_LOG with the
render thread's columns of P-0 (`#rt_*`). Prints the median over the rounds of each session's mean over the measured window. `--shots` also takes one
picture per side from the same camera (`shot:`) and compares the two PNGs byte for byte (the same pixels encode to the same bytes).
Nothing here builds: the executables come from `tools/scripts/cross_build.py` (target/cross/<profile>/). Big files go to --out (default
D:/mc-offload/scratch/<agent id>/maptex).
"""
import argparse
import hashlib
import os
import shutil
import statistics
import subprocess
import sys
import time
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import bgproc  # noqa: E402
import worktree  # noqa: E402
from farm_repro_sum import rows_of, window  # noqa: E402

ROOT = worktree.ROOT
PORT = 25598
WALL_X = range(190, 214)
FRAME_Y = (5, 6)
CAMERA = "201.5 6 -4.5"
LOOK_WALL = "201.5,5.5,9.5"
LOOK_AWAY = "201.5,5.5,-60.5"


def setup_steps():
    s = ["wait:100", f"say:/tp Bench {CAMERA}", "wait:300", "say:/gamerule doMobSpawning false", "say:/gamerule doDaylightCycle false", "say:/time set 6000",
         "say:/gamemode 1", "wait:10", "say:/fill 190 4 10 213 12 10 stone", "wait:20"]
    k = 0
    for y in FRAME_Y:
        for x in WALL_X:
            s.append("say:/summon item_frame %d %d 10 {TileX:%d,TileY:%d,TileZ:10,Direction:2b,Item:{id:358s,Damage:%ds}}" % (x, y, x, y, k))
            k += 1
    s += ["wait:200", "quit"]
    return "|".join(s)


def spot_steps(spot, measure, fill, shot=None):
    look = LOOK_WALL if spot == "maps" else LOOK_AWAY
    s = ["wait:60", f"say:/tp Bench {CAMERA}", "wait:40", f"lookat:{look}", f"wait:{fill}", f"lookat:{look}"]
    if shot:
        s += ["wait:20", f"shot:{shot}", "wait:20"]
    s += [f"wait:{measure}", "quit"]
    return "|".join(s)


def client(exe_dir, jar, out, name, steps, env_extra, rd, w=854, h=480):
    game = out / name / "game"
    game.mkdir(parents=True, exist_ok=True)
    frames = out / name / "frames.txt"
    env = bgproc.background_env()
    env.update({"MC_GFX_RENDERER": "vulkan", "MC_GFX_FPS_LIMIT": "unlimited", "MC_GFX_RENDER_DISTANCE": str(rd), "MC_GPU_TIMER": "1",
                "MC_FRAME_LOG": str(frames), "MC_FLIGHT_SAVE_AT_EXIT": "1", "MC_OPT_ITEM_MODEL_FIX": "off"})
    env.update(env_extra)
    cmd = [str(exe_dir / "mc-client.exe"), "--jar", str(jar), "--gameDir", str(game), "--username", "Bench", "--no-tips", "--width", str(w), "--height", str(h),
           "--connect", f"127.0.0.1:{PORT}", "--do", steps]
    with open(out / name / "client.log", "w", encoding="utf-8") as lf:
        p = bgproc.popen_background(cmd, cwd=str(game), env=env, stdout=lf, stderr=subprocess.STDOUT)
        try:
            p.wait(timeout=900)
        except Exception:
            p.kill()
            print(f"[maptex] {name}: timeout")
    return frames


def kv(s):
    k, _, v = s.partition("=")
    return {k: v}


def find_png(game_dir):
    pngs = sorted(Path(game_dir).rglob("*.png"), key=lambda p: p.stat().st_mtime)
    return pngs[-1] if pngs else None


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--exe-dir", default=str(ROOT / "target" / "cross" / "release"))
    ap.add_argument("--out", default=f"D:/mc-offload/scratch/{ROOT.name.replace('agent-', '')[:17]}/maptex")
    ap.add_argument("--rounds", type=int, default=5)
    ap.add_argument("--rd", type=int, default=12)
    ap.add_argument("--spots", nargs="*", default=["maps", "normal"])
    ap.add_argument("--a", default="MC_MAP_TEX=0")
    ap.add_argument("--b", default="MC_MAP_TEX=1")
    ap.add_argument("--measure", type=int, default=400)
    ap.add_argument("--fill", type=int, default=300)
    ap.add_argument("--skip-setup", action="store_true")
    ap.add_argument("--shots", action="store_true")
    a = ap.parse_args()
    exe_dir, out = Path(a.exe_dir), Path(a.out)
    jar = ROOT / "vendor-private" / "1.6.4" / "client.jar"
    files = out / "files"
    if not a.skip_setup:
        shutil.rmtree(out, ignore_errors=True)
    files.mkdir(parents=True, exist_ok=True)
    (files / "server.properties").write_text(
        f"level-name=world\nlevel-seed=4242\nlevel-type=FLAT\nserver-port={PORT}\nserver-ip=127.0.0.1\nonline-mode=false\nview-distance={a.rd}\ndifficulty=1\ngamemode=1\n"
        "allow-flight=true\nspawn-animals=false\nspawn-monsters=false\nspawn-npcs=false\ngenerate-structures=false\nwhite-list=false\nmax-players=4\nplayer-idle-timeout=0\n")
    (files / "ops.txt").write_text("Bench\n")
    srv_log = open(out / "server.log", "w", encoding="utf-8")
    srv = bgproc.popen_game([str(exe_dir / "mc_serve.exe"), "--host", "127.0.0.1", "--port", str(PORT), "--world", str(files / "world"), "--files", str(files), "--jar", str(jar)],
                           stdout=srv_log, stderr=subprocess.STDOUT, stdin=subprocess.DEVNULL, creationflags=getattr(subprocess, "CREATE_NO_WINDOW", 0))
    runs = {"a": [], "b": []}
    shots = {}
    try:
        time.sleep(8)
        if not a.skip_setup:
            client(exe_dir, jar, out, "setup", setup_steps(), {}, a.rd)
        for r in range(a.rounds):
            for spot in a.spots:
                order = [("a", a.a), ("b", a.b)] if (r + a.spots.index(spot)) % 2 == 0 else [("b", a.b), ("a", a.a)]
                for side, spec in order:
                    name = f"r{r}_{spot}_{side}"
                    shot = (out / name / "shot.png") if (a.shots and r == 0) else None
                    if shot:
                        shot.parent.mkdir(parents=True, exist_ok=True)
                    f = client(exe_dir, jar, out, name, spot_steps(spot, a.measure, a.fill, str(shot).replace("\\", "/") if shot else None), kv(spec), a.rd)
                    if shot and shot.exists():
                        shots[(spot, side)] = hashlib.sha256(shot.read_bytes()).hexdigest()[:16]
                    try:
                        win = window(rows_of(f), a.measure)
                    except Exception as e:  # noqa: BLE001
                        print(f"[maptex] {name}: no frames ({e})")
                        continue
                    if win:
                        keys = sorted({k for row in win for k in row})
                        runs[side].append((spot, r, {k: sum(row.get(k, 0.0) for row in win) / len(win) for k in keys} | {"n": len(win)}))
                    print(f"[maptex] {name}: {len(win)} frames")
    finally:
        srv.kill()
        srv_log.close()
    cols = ["n", "wall", "cpu_total", "entities", "#emu_worker_us", "#rt_ent_us", "#rt_idle_us", "#rt_breaks", "#rt_calls", "#rt_uploads_kb", "#rt_vkcmds", "#gpu_us", "#rt_fence_us"]
    lines = []
    for spot in a.spots:
        for side, spec in (("a", a.a), ("b", a.b)):
            rows = [m for s, _, m in runs[side] if s == spot]
            if not rows:
                continue
            med = {c: statistics.median(m.get(c, 0.0) for m in rows) for c in cols}
            lines.append(f"{spot:<7} {spec:<13} " + " ".join(f"{med[c]:>10.1f}" if c.startswith("#") else f"{med[c]:>10.3f}" for c in cols) + f"   (rounds {len(rows)})")
    hdr = f"{'spot':<7} {'run':<13} " + " ".join(f"{c[:10]:>10}" for c in cols)
    text = hdr + "\n" + "\n".join(lines)
    if shots:
        text += "\npicture (sha256 of the PNG): " + ", ".join(f"{s}/{side} {h}" for (s, side), h in sorted(shots.items()))
        for spot in a.spots:
            ha, hb = shots.get((spot, "a")), shots.get((spot, "b"))
            if ha and hb:
                text += f"\n  {spot}: {'IDENTICAL' if ha == hb else 'DIFFERENT'}"
    (out / "summary.txt").write_text(text + "\n", encoding="utf-8")
    print(text)


if __name__ == "__main__":
    import bgproc  # noqa: E402
    bgproc.mark_bench()  # a benchmark: exclusive PC game session (pc_gate.py)
    main()
