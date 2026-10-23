"""SOD-8: the animation differential of the lazy animated-sprite uploads (crates/client/src/anim_lazy.rs).

    python -I tools/scripts/anim_check.py [--exe EXE] [--renderers vulkan,gl] [--frames 200] [--rounds N] [SCENE ...]

For every scene and renderer the client runs the scene with the animation live (`MC_ANIM_RUN=<frames>:<file>`: the sprites tick once per frame as in a
game, each frame's pixels are hashed), once with `MC_LAZY_ANIMATION=0` (vanilla's upload of every changed frame) and once with `=1` (a frame is written
when a draw samples the sprite). The two hash lists must be identical, frame by frame; the lazy run must have changed pictures at all (several distinct
hashes: the animation moved) and a scene lists the bytes the two runs uploaded and the time of a frame (median, tick included).

Exit 0 when every scene is identical (`ANIM OK`), else 1 (`ANIM FAILED ...`). The scenes are tools/screens/scenes/*.txt, rendered from the saved world of
their golden capture (the oracle capture must exist: the scenes anim_* are Rust-only and use the world of anim_blocks7).
"""
import argparse
import os
import re
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import screens  # noqa: E402
import setup_reference as s  # noqa: E402

DEFAULT_SCENES = [
    "anim_blocks7",       # water, lava, fire, a portal in the terrain
    "anim_away",          # the same world seen from the other way: no animated sprite in view
    "view_water",         # under water: the overlay, the translucent layer
    "view_fire",          # the burning player's flames
    "portal_full",        # the portal overlay and the swirl
    "portal_overlay",
    "hud_anim_a3",        # animated blocks in the hotbar
    "part_break",         # block particles
    "part_mine",
    "anim_mix",           # a burning zombie, clocks and compasses on the ground
    "anim_hud",           # a hotbar with the clock, the compass and animated blocks
    "anim_hand_clock",    # the clock in the hand
    "anim_hand_portal",   # a portal block in the hand
    "anim_blockparts",    # block particles beside animated blocks
    "ents_items",         # dropped items
]

# [anim-run] lazy=true 200 frames: uploads 123 bytes / 4 copies (6 bytes and 0.02 copies per frame; gl 1, terrain 2, ctx 3 bytes); frame with tick (main thread): 4.321 ms median, calls only 1.234 ms median
LINE = re.compile(r"\[anim-run\] lazy=(\w+) (\d+) frames: uploads (\d+) bytes / (\d+) copies .*?frame with tick \(main thread\): ([\d.]+) ms median, calls only ([\d.]+) ms median")


def run(exe, scene, renderer, lazy, frames, tag, dump=False):
    out = screens.RUN / scene / f"anim_{tag}.txt"
    out.parent.mkdir(parents=True, exist_ok=True)
    if out.exists():
        out.unlink()
    saved = {k: os.environ.get(k) for k in ("MC_ANIM_RUN", "MC_LAZY_ANIMATION", "MC_GFX_RENDERER", "MC_ANIM_DUMP")}
    os.environ.update({"MC_ANIM_RUN": f"{frames}:{out}", "MC_LAZY_ANIMATION": "1" if lazy else "0", "MC_GFX_RENDERER": renderer})
    if dump:
        frames_dir = out.parent / f"anim_{tag}_frames"
        frames_dir.mkdir(exist_ok=True)
        os.environ["MC_ANIM_DUMP"] = str(frames_dir)
    try:
        try:
            screens.render_rust(scene, exe)
        except SystemExit:
            pass  # (the run exits before the screenshot is taken)
    finally:
        for k, v in saved.items():
            if v is None:
                os.environ.pop(k, None)
            else:
                os.environ[k] = v
    log = (screens.RUN / scene / "rust.log").read_text(encoding="utf-8", errors="replace")
    (screens.RUN / scene / f"anim_{tag}.log").write_text(log, encoding="utf-8")
    if not out.exists():
        raise SystemExit(f"{scene} {renderer} lazy={lazy}: no hash file; log tail:\n{log[-2000:]}")
    stats = None
    for line in log.splitlines():
        m = LINE.search(line)
        if m:
            stats = {"bytes": int(m.group(3)), "copies": int(m.group(4)), "ms": float(m.group(5)), "calls": float(m.group(6))}
    return out.read_text(encoding="utf-8").splitlines(), stats


def main(argv):
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--exe", default=None)
    ap.add_argument("--renderers", default="vulkan,gl")
    ap.add_argument("--frames", type=int, default=200)
    ap.add_argument("--rounds", type=int, default=1, help="timing rounds (each alternates a lazy and an eager run); the identity check uses the first")
    ap.add_argument("--dump", action="store_true", help="also keep every frame as run/screens/<scene>/anim_<renderer>_<eager|lazy>_frames/frame_NNN.png")
    ap.add_argument("--selftest", action="store_true", help="run the eager side twice instead (the noise of the scene itself)")
    ap.add_argument("--sweep", type=int, default=0, metavar="K", help="every K-th scene of tools/screens/scenes that has a world (instead of the default list)")
    ap.add_argument("scenes", nargs="*")
    a = ap.parse_args(argv)
    exe = Path(a.exe) if a.exe else s.ROOT / "target" / "release" / ("mc-client.exe" if os.name == "nt" else "mc-client")
    scenes = a.scenes or DEFAULT_SCENES
    if a.sweep and not a.scenes:
        skip = ("menu=", "probe=", "simlive=", "outlinedump", "respacks=", "optgui=", "rustgui=", "ingui=", "flatgui=", "respackselect=")
        eligible = []
        for p in sorted(screens.SCENES.glob("*.txt")):
            text = p.read_text(encoding="utf-8")
            if re.search(r"^world=", text, re.M) and not any(re.search("^" + re.escape(k), text, re.M) for k in skip):
                eligible.append(p.stem)
        scenes = eligible[::a.sweep]
        print(f"sweep: {len(scenes)} of {len(eligible)} scenes")
    bad, errors = [], []
    print(f"{'scene':18} {'renderer':8} {'frames':>6} {'identical':>9} {'distinct':>8} | {'eager B/frame':>13} {'lazy B/frame':>12} | {'eager ms':>8} {'lazy ms':>8}  (calls only: eager / lazy)")
    for scene in scenes:
        for renderer in a.renderers.split(","):
            eager_runs, lazy_runs = [], []
            first = None
            try:
                for r in range(a.rounds):
                    eager, es = run(exe, scene, renderer, False, a.frames, f"{renderer}_eager", a.dump)
                    lazy, ls = run(exe, scene, renderer, a.selftest is False, a.frames, f"{renderer}_lazy", a.dump)
                    eager_runs.append(es)
                    lazy_runs.append(ls)
                    if first is None:
                        first = (eager, lazy)
            except (RuntimeError, SystemExit) as e:
                print(f"{scene:18} {renderer:8} ERROR {str(e)[:300]!r}", flush=True)
                errors.append(f"{scene}/{renderer}")
                continue
            eager, lazy = first
            same = eager == lazy and len(eager) == a.frames
            distinct = len({l.split()[1] for l in lazy})
            if not same:
                bad.append(f"{scene}/{renderer}")
                diffs = [i for i, (x, y) in enumerate(zip(eager, lazy)) if x != y]
                print(f"  {scene} {renderer}: {len(diffs)} frames differ, the first {diffs[:8]}; {len(eager)} / {len(lazy)} lines")
            med = lambda xs, k: sorted(x[k] for x in xs if x)[len([x for x in xs if x]) // 2] if any(xs) else float("nan")
            fr = float(a.frames)
            print(f"{scene:18} {renderer:8} {a.frames:6} {'yes' if same else 'NO':>9} {distinct:8} | {med(eager_runs, 'bytes') / fr:13.0f} {med(lazy_runs, 'bytes') / fr:12.0f} | "
                  f"{med(eager_runs, 'ms'):8.3f} {med(lazy_runs, 'ms'):8.3f}  ({med(eager_runs, 'calls'):.3f} / {med(lazy_runs, 'calls'):.3f})", flush=True)
    if errors:
        print(f"ANIM ERRORS {len(errors)} (scene could not run): {', '.join(errors)}")
    if bad:
        print(f"ANIM FAILED {len(bad)}: {', '.join(bad)}")
        return 1
    print("ANIM OK")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
