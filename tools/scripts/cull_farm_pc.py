"""CULL-ASYNC: cull_farm.sh's farm repro on the PC with the cross-built Windows client (focus-less, through bgproc), A/B interleaved.

    python -I tools/scripts/cull_farm_pc.py [--exe-dir DIR] [--out DIR] [--rounds 3] [--rd 16] [--spots hidden hidden_churn hidden_walk hidden_turn]
                                            [--a MC_CULL_ASYNC=1] [--b MC_CULL_ASYNC=0] [--measure 400] [--fill 500]

A dedicated server (mc_serve.exe) on 127.0.0.1 with a flat world; one client session builds the room (the same steps as cull_farm.sh); then for each round and
each spot one session with the A environment and one with the B environment (alternating which goes first), each writing MC_FRAME_LOG. Prints the median over
the rounds of the means over each session's measured window: main-thread `entities` ms, whole-frame `cpu_total` ms, `wall` ms, and the counters. Nothing here
builds: the executables come from `tools/scripts/cross_build.py` (target/cross/<profile>/). Big files go to --out (default D:/mc-offload/scratch/<agent id>/farm).
"""
import argparse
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
PORT = 25597


def setup_steps():
    s = ["wait:100", "say:/tp Bench 200.5 29 -20.5", "wait:300", "say:/gamerule doMobSpawning false", "say:/gamerule doDaylightCycle false", "say:/time set 18000",
         "say:/gamemode 1", "wait:10"]
    for z0 in (-40, -24, -8, 8, 24):
        s.append(f"say:/fill 160 4 {z0} 240 27 {z0 + 15} stone")
    s += ["say:/fill 160 4 40 240 27 40 stone", "say:/fill 192 18 16 207 25 31 air", "say:/fill 192 25 16 207 25 31 glowstone", "wait:20",
          "say:/fill 193 18 17 206 18 17 chest", "say:/fill 193 18 19 206 18 19 chest", "say:/fill 193 18 29 206 18 29 chest", "say:/fill 193 18 21 206 18 21 hopper",
          "say:/fill 199 18 24 200 24 25 stone"]
    for y in range(18, 25):
        for x in (199, 200):
            s.append("say:/summon item_frame {TileX:%d,TileY:%d,TileZ:24,Direction:2b,ItemRotation:0b,Item:{id:%ds}}" % (x, y, y % 2 + 1))
            s.append("say:/summon item_frame {TileX:%d,TileY:%d,TileZ:25,Direction:0b,ItemRotation:0b,Item:{id:%ds}}" % (x, y, 50 + y % 2))
    s += ["say:/fill 208 19 24 235 20 24 air", "say:/fill 235 19 24 235 27 24 air", "say:/fill 170 5 10 200 6 10 air", "say:/tp Bench 200.5 19 23.5", "wait:200"]
    for i in range(6):
        s.append(f"say:/summon minecart {172 + i * 5}.5 5 10.5")
    n = 0
    for kind, cnt in (("zombie", 30), ("skeleton", 20), ("creeper", 10)):
        for _ in range(cnt):
            x, z = 193 + n % 14, 22 + (n // 14) % 6
            s.append(f"say:/summon {kind} {x}.5 19 {z}.5 {{PersistenceRequired:1b}}")
            n += 1
    for i in range(1, 25):
        s.append("say:/summon item %d.5 19 %d.5 {Item:{id:%d,Count:1b,Damage:0s},Age:-32768s}" % (193 + i % 14, 26 + i // 14, 260 + i))
    s += ["wait:100", "quit"]
    return "|".join(s)


def spot_steps(spot, measure, fill):
    look = "200,21,24"
    s = ["wait:60", "say:/tp Bench 200.5 29 -20.5", "wait:40", f"lookat:{look}", f"wait:{fill}", f"lookat:{look}"]
    if spot == "hidden_churn":
        for _ in range(measure // 8):
            s += ["say:/setblock 203 24 20 glowstone", "say:/setblock 205 24 22 water", "wait:4", "say:/setblock 203 24 20 air", "say:/setblock 205 24 22 air", "wait:4"]
    elif spot == "hidden_turn":
        for _ in range(measure // 20):
            s += ["lookat:230,22,0", "wait:10", f"lookat:{look}", "wait:10"]
    elif spot == "hidden_walk":
        for _ in range(measure // 80):
            s += ["hold:32", "wait:40", "release:32", "hold:30", "wait:40", "release:30"]
    else:
        s.append(f"wait:{measure}")
    s.append("quit")
    return "|".join(s)


def client(exe_dir, jar, out, name, steps, env_extra, rd, w=426, h=240):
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
            print(f"[farm] {name}: timeout")
    return frames


def kv(s):
    k, _, v = s.partition("=")
    return {k: v}


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--exe-dir", default=str(ROOT / "target" / "cross" / "release"))
    ap.add_argument("--out", default=f"D:/mc-offload/scratch/{ROOT.name.replace('agent-', '')[:17]}/farm")
    ap.add_argument("--rounds", type=int, default=3)
    ap.add_argument("--rd", type=int, default=16)
    ap.add_argument("--spots", nargs="*", default=["hidden", "hidden_churn", "hidden_walk", "hidden_turn"])
    ap.add_argument("--a", default="MC_CULL_ASYNC=1")
    ap.add_argument("--b", default="MC_CULL_ASYNC=0")
    ap.add_argument("--measure", type=int, default=400)
    ap.add_argument("--fill", type=int, default=500)
    ap.add_argument("--skip-setup", action="store_true")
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
    try:
        time.sleep(8)
        if not a.skip_setup:
            client(exe_dir, jar, out, "setup", setup_steps(), {}, a.rd)
        runs = {"a": [], "b": []}
        for r in range(a.rounds):
            for spot in a.spots:
                order = [("a", a.a), ("b", a.b)] if (r + a.spots.index(spot)) % 2 == 0 else [("b", a.b), ("a", a.a)]
                for side, spec in order:
                    name = f"r{r}_{spot}_{side}"
                    f = client(exe_dir, jar, out, name, spot_steps(spot, a.measure, a.fill), kv(spec), a.rd)
                    try:
                        win = window(rows_of(f), a.measure)
                    except Exception as e:  # noqa: BLE001
                        print(f"[farm] {name}: no frames ({e})")
                        continue
                    if win:
                        keys = sorted({k for row in win for k in row})
                        runs[side].append((spot, r, {k: sum(row.get(k, 0.0) for row in win) / len(win) for k in keys} | {"n": len(win)}))
                    print(f"[farm] {name}: {len(win)} frames")
    finally:
        srv.kill()
        srv_log.close()
    cols = ["n", "wall", "cpu_total", "entities", "#ent_pending", "#be_pending", "#ent_proofs", "#be_proofs", "#cull_worker_proofs", "#ent_skipped", "#be_skipped"]
    lines = []
    for spot in a.spots:
        for side, spec in (("a", a.a), ("b", a.b)):
            rows = [m for s, _, m in runs[side] if s == spot]
            if not rows:
                continue
            med = {c: statistics.median(m.get(c, 0.0) for m in rows) for c in cols}
            lines.append(f"{spot:<13} {spec:<18} " + " ".join(f"{med[c]:>9.3f}" for c in cols) + f"   (rounds {len(rows)})")
    hdr = f"{'spot':<13} {'run':<18} " + " ".join(f"{c[:9]:>9}" for c in cols)
    text = hdr + "\n" + "\n".join(lines)
    (out / "summary.txt").write_text(text + "\n", encoding="utf-8")
    print(text)


if __name__ == "__main__":
    import bgproc  # noqa: E402
    bgproc.mark_bench()  # a benchmark: exclusive PC game session (pc_gate.py)
    main()
