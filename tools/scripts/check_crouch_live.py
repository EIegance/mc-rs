"""P18c: the crouch camera in LIVE play, frame by frame, the original client against the port (GPU job: run it on the PC).

    python -I tools/scripts/check_crouch_live.py [--recapture] [--no-build] [--fps N]

1. The original client's live frames: the scene `tools/screens/scenes/sim_live_sneak.txt` ticks the real game loop (its own timer, the
   partial tick not pinned) with the sneak key down for live ticks 10-29 and logs one `LIVEFRAME` line per frame (tick, partial tick,
   the player's lastY / y and the eye `lastY + (y - lastY) * partial` that `GameRenderer.transformCamera` draws). The capture is
   `screens.py oracle sim_live_sneak` (kept in the golden dir; `--recapture` redoes it).
2. The port's live frames: `mc-client --open new:7:cheats --do @script` (a real window, the integrated server, the real game loop) with
   `MC_TRACE_CAM=1`: one `[cam] frame` line per drawn frame (tick, partial tick, the camera's eye) and one `[cam] tick` line per tick.
   The script stands, presses the sneak key (`sneak:on`), lets it go (`sneak:off`).
3. The two curves, each edge aligned on its first tick (the tick the key goes down / up): the eye relative to the standing eye as a
   function of (ticks after the edge + partial tick), and the pace of the ticks (ms per tick). Fails when a frame differs by more than 1e-4
   or a tick pace is off 50 ms by more than 10 %.

Everything started is killed in `finally`; every run has a hard timeout.
"""
import argparse
import os
import re
import shutil
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
SCENE = "sim_live_sneak"
WORK = ROOT / "run" / "crouch-live"
EXE = ROOT / "target" / "release" / ("mc-client.exe" if os.name == "nt" else "mc-client")
JAR = ROOT / "vendor-private" / "1.6.4" / "client.jar"
# the scene's key script: down at live tick 10, up at 30 (simkeys=10:s;30:)
V_ON, V_OFF = 10, 30
STEPS = ["wait:300", "sneak:on", "wait:20", "sneak:off", "wait:30", "quit"]


def vanilla_log(recapture, scene=SCENE):
    for base in ("golden-overlay", "golden"):
        log = ROOT / "oracle" / base / "screens" / scene / "client.log"
        if log.exists() and not recapture:
            return log
    subprocess.run([sys.executable, "-I", str(ROOT / "tools" / "scripts" / "screens.py"), "oracle", scene], cwd=ROOT, check=True, timeout=900)
    for base in ("golden-overlay", "golden"):
        log = ROOT / "oracle" / base / "screens" / scene / "client.log"
        if log.exists():
            return log
    raise SystemExit(f"{scene}: no client.log after the capture")


def vanilla_frames(log):
    frames = []
    for line in log.read_text(encoding="utf-8", errors="replace").splitlines():
        if line.startswith("LIVEFRAME"):
            d = dict(kv.split("=") for kv in line.split()[1:])
            frames.append((int(d["tick"]), float(d["partial"]), float(d["eye"]), int(d["ms"])))
    return frames


def run_port(fps, build, steps=None, work=None):
    work = work or WORK
    steps = steps or STEPS
    if build:
        sys.path.insert(0, str(ROOT / "tools" / "scripts"))
        import bgproc  # noqa: E402
        import testpar
        env = testpar.cargo_env()
        subprocess.run([testpar.cargo_exe(env), "build", "--release", "-p", "client"], cwd=ROOT, env=env, check=True)
    if not EXE.exists() or not JAR.exists():
        raise SystemExit(f"missing {EXE} or {JAR}")
    shutil.rmtree(work, ignore_errors=True)
    game = work / "game"
    game.mkdir(parents=True)
    (game / "options.txt").write_text("pauseOnLostFocus:false\ndifficulty:0\n")
    script = work / "script.txt"
    script.write_text("\n".join(steps))
    log = work / "port.log"
    cmd = [str(EXE), "--jar", str(JAR), "--gameDir", str(game), "--username", "Cam", "--no-tips", "--do", "@" + str(script), "--open", "new:7:cheats"]
    env = dict(os.environ, MC_NO_FOCUS="1", MC_TRACE_CAM="1", MC_SCRIPT_DEAD_OK="1", MC_BG_FPS=str(fps))
    with open(log, "w") as f:
        p = bgproc.popen_background(cmd, stdout=f, stderr=subprocess.STDOUT, env=env, cwd=ROOT)
        try:
            p.wait(timeout=240)
        except subprocess.TimeoutExpired:
            print("[crouch] the port client timed out")
        finally:
            if p.poll() is None:
                p.kill()
                p.wait()
    return log


def port_frames(log):
    frames, ticks = [], {}
    for line in log.read_text(encoding="utf-8", errors="replace").splitlines():
        m = re.match(r"\[cam\] frame ms=(\d+) age=(\d+) partial=([\d.]+) eye=([\d.]+)", line)
        if m:
            frames.append((int(m.group(2)), float(m.group(3)), float(m.group(4)), int(m.group(1))))
        m = re.match(r"\[cam\] tick ms=(\d+) age=(\d+) y=([\d.]+) off=([\d.]+) sneak=(\w+)", line)
        if m:
            ticks[int(m.group(2))] = (m.group(5) == "true", int(m.group(1)))
    return frames, ticks


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--recapture", action="store_true")
    ap.add_argument("--no-build", action="store_true")
    ap.add_argument("--fps", type=int, default=60, help="the port's frame cap (MC_BG_FPS; the window is unfocused in a scripted run)")
    a = ap.parse_args()
    vlog = vanilla_log(a.recapture)
    vf = vanilla_frames(vlog)
    plog = run_port(a.fps, not a.no_build)
    pf, ticks = port_frames(plog)
    if not vf or not pf:
        raise SystemExit(f"no frames: vanilla {len(vf)}, port {len(pf)} ({plog})")
    ages = sorted(ticks)
    p_on = next(t for t in ages if ticks[t][0])
    p_off = next(t for t in ages if t > p_on and not ticks[t][0])
    v_stand = next(e for t, p, e, ms in vf if t == V_ON - 3)
    p_stand = next(e for t, p, e, ms in pf if t == p_on - 3)
    problems = []
    print(f"vanilla: {len(vf)} frames (about {len(vf) / max(1, vf[-1][0] - vf[0][0]):.1f} per tick); port: {len(pf)} frames (about {len(pf) / max(1, pf[-1][0] - pf[0][0]):.1f} per tick)")
    for name, vt, pt in (("sneak down", V_ON, p_on), ("sneak up", V_OFF, p_off)):
        worst, rows = 0.0, []
        for t, p, e, ms in vf:
            if not vt - 1 <= t <= vt + 7:
                continue
            # the port's frames of the same tick: the eye is linear in the partial tick within one tick
            same = [(pp, ee) for a_, pp, ee, _ in pf if a_ == pt + (t - vt)]
            if len(same) < 2:
                continue
            (p0, e0), (p1, e1) = same[0], same[-1]
            r = (e0 + (e1 - e0) * ((p - p0) / (p1 - p0)) if p1 > p0 else e0) - p_stand
            v = e - v_stand
            worst = max(worst, abs(r - v))
            rows.append((t - vt + p, v, r))
        print(f"--- {name} (ticks after the edge tick + partial tick; eye relative to the standing eye)")
        for x, v, r in rows[:: max(1, len(rows) // 12)]:
            print(f"  x={x:6.3f}  vanilla {v:+.5f}  port {r:+.5f}  diff {abs(v - r):.1e}")
        print(f"  max |diff| {worst:.2e} over {len(rows)} vanilla frames")
        if not rows or worst > 1e-4:
            problems.append(f"{name}: max diff {worst:.2e} over {len(rows)} frames")
    # the pace of the ticks around the edges (vanilla: from the frame log's ms at each tick's first frame)
    def pace(frames, a0, a1):
        first = {}
        for t, p, e, ms in frames:
            first.setdefault(t, ms)
        ts = [t for t in range(a0, a1 + 1) if t in first]
        return (first[ts[-1]] - first[ts[0]]) / max(1, ts[-1] - ts[0]) if len(ts) > 1 else float("nan")
    vp, pp_ = pace(vf, V_ON - 3, V_OFF + 7), pace(pf, p_on - 3, p_off + 7)
    print(f"tick pace around the edges: vanilla {vp:.1f} ms, port {pp_:.1f} ms (20 ticks a second: 50)")
    for who, v in (("vanilla", vp), ("port", pp_)):
        if not 45.0 <= v <= 55.0:
            problems.append(f"{who}: ticks {v:.1f} ms apart")
    if problems:
        print("FAIL: " + "; ".join(problems))
        sys.exit(1)
    print("crouch camera: the live curves are identical (both edges)")


if __name__ == "__main__":
    main()
