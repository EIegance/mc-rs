"""P18d: what the sneak key changes besides the eye while WALKING, frame by frame, the original client against the port (GPU job: run on the PC).

    python -I tools/scripts/check_sneak_walk_live.py [--recapture] [--no-build] [--fps N]

The original: the scene `tools/screens/scenes/sim_live_sneakwalk.txt` (live game loop, partial tick not pinned) double-tap sprints from live
tick 10, holds forward + sneak from 34 to 63, walks on to 93, stops; `LIVEBOB` per frame: the FOV multiplier
`lastFov + (movementFovMultiplier - lastFov) * partial`, the walk distance / last walk distance, bob / lastBob, tilt / lastTilt, sprinting.
The port: `mc-client --open new:7:cheats --do @script` with `MC_TRACE_CAM=1`: `[bob]` per frame and `[cam] tick` per tick (the same keys).
The sneak edge (first tick with the key down) aligns the two; the checked values are the state of each tick (identical in all frames of a
tick, so compared at the vanilla frame's tick) and the FOV multiplier (linear in the partial tick inside a tick, evaluated at the vanilla's).
From them the view-bobbing transform of `GameRenderer.applyViewBobbing` is computed for both and compared too.
"""
import math
import re
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import check_crouch_live as cc  # noqa: E402

SCENE = "sim_live_sneakwalk"
# the scene's key script: f 10-11, none 12-13, f 14-33, f+s 34-63, f 64-93, none after (live ticks)
V_SNEAK_ON, V_SNEAK_OFF = 34, 64
STEPS = ["wait:300", "look:YAW,10", "keys:f,2", "keys:,2", "keys:f,20", "keys:fs,30", "keys:f,30", "keys:,40", "quit"]
NUM = r"(-?[\d.]+(?:[eE][-+]?\d+)?)"


def vanilla_bob(log):
    out = []
    for line in log.read_text(encoding="utf-8", errors="replace").splitlines():
        if line.startswith("LIVEBOB"):
            d = dict(kv.split("=") for kv in line.split()[1:])
            out.append(dict(tick=int(d["tick"]), partial=float(d["partial"]), fov=float(d["fovMult"]), wd=float(d["wd"]), lwd=float(d["lwd"]),
                            bob=float(d["bob"]), lbob=float(d["lbob"]), tilt=float(d["tilt"]), ltilt=float(d["ltilt"]), sprint=d["sprint"] == "true"))
    return out


def port_bob(log):
    frames, ticks = [], {}
    ys = port_bob.ys = {}
    for line in log.read_text(encoding="utf-8", errors="replace").splitlines():
        if line.startswith("[bob]"):
            d = dict(kv.split("=") for kv in line.split()[1:])
            frames.append(dict(tick=int(d["age"]), partial=float(d["partial"]), fov=float(d["fovMult"]), wd=float(d["wd"]), lwd=float(d["lwd"]),
                               bob=float(d["bob"]), lbob=float(d["lbob"]), tilt=float(d["tilt"]), ltilt=float(d["ltilt"]), sprint=d["sprint"] == "true"))
        m = re.match(r"\[cam\] tick ms=(\d+) age=(\d+) y=(\S+) off=\S+ sneak=(\w+) fwd=(\w+) x=(\S+) z=(\S+)", line)
        if m:
            ticks[int(m.group(2))] = (m.group(4) == "true", m.group(5) == "true")
            ys[int(m.group(2))] = (float(m.group(6)), float(m.group(7)), float(m.group(3)))
    return frames, ticks


def bobbing(f):
    """GameRenderer.applyViewBobbing: (translate x, translate y, rotate z, rotate x of the swing, rotate x of the tilt)."""
    var4 = -(f["wd"] + (f["wd"] - f["lwd"]) * f["partial"])
    var5 = f["lbob"] + (f["bob"] - f["lbob"]) * f["partial"]
    var6 = f["ltilt"] + (f["tilt"] - f["ltilt"]) * f["partial"]
    pi = math.pi
    return (math.sin(var4 * pi) * var5 * 0.5, -abs(math.cos(var4 * pi) * var5), math.sin(var4 * pi) * var5 * 3.0,
            abs(math.cos(var4 * pi - 0.2) * var5) * 5.0, var6)


def main():
    import argparse
    ap = argparse.ArgumentParser()
    ap.add_argument("--recapture", action="store_true")
    ap.add_argument("--no-build", action="store_true")
    ap.add_argument("--fps", type=int, default=60)
    ap.add_argument("--yaw", type=int, default=90, help="the port world is not flat: a direction without a wall for ~25 blocks")
    a = ap.parse_args()
    vf = vanilla_bob(cc.vanilla_log(a.recapture, SCENE))
    plog = cc.run_port(a.fps, not a.no_build, [x.replace("YAW", str(a.yaw)) for x in STEPS], cc.ROOT / "run" / "sneakwalk-live")
    pf, ticks = port_bob(plog)
    if not vf or not pf:
        raise SystemExit(f"no frames: vanilla {len(vf)}, port {len(pf)} ({plog})")
    ages = sorted(ticks)
    runs, prev = [], None
    for t in ages:
        if prev is None or ticks[t] != prev[0] or t != prev[2] + 1:
            prev = [ticks[t], t, t]
            runs.append(prev)
        prev[2] = t
    print("port keys per tick (sneak, forward): " + ", ".join(f"{'s' if k[0] else '-'}{'f' if k[1] else '-'} {a0}..{a1}" for k, a0, a1 in runs[:14]))
    print("port y every 20th tick: " + " ".join(f"{t}:{y[0]:.1f},{y[1]:.1f},{y[2]:.2f}" for t, y in sorted(port_bob.ys.items()) if t % 20 == 0 and t > 300))
    p_on = next(t for t in ages if ticks[t][0])
    p_off = next(t for t in ages if t > p_on and not ticks[t][0])
    print(f"vanilla: {len(vf)} frames; port: {len(pf)} frames; port sneak ticks {p_on}..{p_off - 1} (vanilla {V_SNEAK_ON}..{V_SNEAK_OFF - 1})")
    if p_off - p_on != V_SNEAK_OFF - V_SNEAK_ON:
        raise SystemExit("the port's sneak lasted a different number of ticks")
    by_tick = {}
    for f in pf:
        by_tick.setdefault(f["tick"], []).append(f)
    problems, worst, rows = [], {}, []
    for v in vf:
        pt = p_on + (v["tick"] - V_SNEAK_ON)
        same = by_tick.get(pt)
        if not same or v["tick"] < 12 or v["tick"] > 138:
            continue
        p0, p1 = same[0], same[-1]
        # the raw state of the tick
        for k in ("wd", "lwd", "bob", "lbob", "tilt", "ltilt"):
            d = abs(p0[k] - v[k])
            tol = 2e-6 + 1e-6 * abs(v[k])
            worst[k] = max(worst.get(k, 0.0), d)
            if d > tol:
                problems.append(f"{k} at vanilla tick {v['tick']}: vanilla {v[k]} port {p0[k]}")
        if p0["sprint"] != v["sprint"]:
            problems.append(f"sprint at vanilla tick {v['tick']}: vanilla {v['sprint']} port {p0['sprint']}")
        # the FOV multiplier at the vanilla's partial tick
        fov = p0["fov"] + (p1["fov"] - p0["fov"]) * ((v["partial"] - p0["partial"]) / (p1["partial"] - p0["partial"])) if p1["partial"] > p0["partial"] else p0["fov"]
        d = abs(fov - v["fov"])
        worst["fov"] = max(worst.get("fov", 0.0), d)
        if d > 2e-5:
            problems.append(f"fov multiplier at vanilla tick {v['tick']} partial {v['partial']:.3f}: vanilla {v['fov']:.6f} port {fov:.6f}")
        # the bobbing transform from the port's raw state at the vanilla's partial tick
        pm = dict(p0, partial=v["partial"])
        tv, tp = bobbing(v), bobbing(pm)
        d = max(abs(x - y) for x, y in zip(tv, tp))
        worst["transform"] = max(worst.get("transform", 0.0), d)
        rows.append((v["tick"] + v["partial"], v["fov"], fov, tv, tp, v["sprint"]))
    print("--- the FOV multiplier and the view-bobbing transform (translate x, y; roll; pitch swing), vanilla | port, every ~12th frame")
    for x, vfov, pfov, tv, tp, sp in rows[:: max(1, len(rows) // 24)]:
        print(f"  t={x:7.2f} sprint={int(sp)} fov {vfov:.5f} | {pfov:.5f}   tx {tv[0]:+.5f} | {tp[0]:+.5f}   ty {tv[1]:+.5f} | {tp[1]:+.5f}   roll {tv[2]:+.4f} | {tp[2]:+.4f}   swing {tv[3]:.4f} | {tp[3]:.4f}")
    print("max |diff| over %d vanilla frames: " % len(rows) + "  ".join(f"{k} {v:.1e}" for k, v in sorted(worst.items())))
    if not rows:
        problems.append("no frames compared")
    if problems:
        print("FAIL (%d): " % len(problems) + "; ".join(problems[:8]))
        sys.exit(1)
    print("sneak while walking: the FOV and the view-bobbing curves are identical (sprint, sneak, walk, stop)")


if __name__ == "__main__":
    main()
