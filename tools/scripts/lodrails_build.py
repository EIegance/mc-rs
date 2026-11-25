"""LOD-SHAPES-2: builds fence / wall / nether-fence structures on a stone platform high over a bench world (lodpt18b_gen.py's), so the LOD rig has rails to look at (a
village has only lone posts). One scripted client session runs /fill and /setblock, quits (the save is written) and the region files go back to the bench world.

    MC_SEAM_DIR=... MC_CI_DIR=... python -I tools/scripts/pc_gate.py run -- python -I tools/scripts/lodrails_build.py --exe mc-client.exe [--at 150 190]

The platform is x 0..50, z 0..40 from --at at y 99; on it (offsets from --at): a 9 x 9 pen of oak fence with a gate, a cobblestone wall line, a nether fence line ending at a stone
block, an L of fence and a lone post, a fence line along x across three chunk borders, a fence beside a slab (no rail).
"""
import argparse
import gzip
import os
import shutil
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import lod_seam_shots as ss  # noqa: E402

cb, pb = ss.cb, ss.pb


def steps(ax, az):
    def fill(x0, z0, x1, z1, block, y=100):
        return f"say:/fill {ax + x0} {y} {az + z0} {ax + x1} {y} {az + z1} {block}"

    s = ["wait:200", f"say:/tp Bench {ax + 25} 110 {az - 10}", "wait:200"]
    s.append(f"say:/fill {ax} 99 {az} {ax + 50} 99 {az + 40} 1")
    s.append("wait:20")
    s += [fill(3, 3, 11, 3, 85), fill(3, 11, 11, 11, 85), fill(3, 3, 3, 11, 85), fill(11, 3, 11, 11, 85), f"say:/setblock {ax + 7} 100 {az + 11} 107"]
    s += [fill(16, 3, 16, 13, 139), fill(19, 3, 19, 12, 113), f"say:/setblock {ax + 19} 100 {az + 13} 1"]
    s += [fill(23, 3, 23, 8, 85), fill(23, 8, 30, 8, 85), f"say:/setblock {ax + 27} 100 {az + 11} 85"]
    s += [fill(0, 20, 50, 20, 85), f"say:/setblock {ax + 40} 100 {az + 3} 44", f"say:/setblock {ax + 41} 100 {az + 3} 85", fill(42, 3, 48, 3, 85, 100)]
    # (one chat line every few ticks: faster ones are kicked as spam)
    out = []
    for step in s:
        out.append(step)
        if step.startswith("say:"):
            out.append("wait:12")
    return out + ["wait:100", "quit"]


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--exe", required=True)
    ap.add_argument("--at", nargs=2, type=int, default=[150, 190])
    ap.add_argument("--view", type=int, default=12)
    a = ap.parse_args()
    g = ss.WORK / "game-rails"
    pb.write_options(g, {"viewDistance": "0"})
    ss.fresh_world(g)
    # (the chat commands need the world's cheats: level.dat's allowCommands byte)
    lvl = g / "saves" / "bench" / "level.dat"
    raw = bytearray(gzip.decompress(lvl.read_bytes()))
    i = raw.find(bytes([1, 0, 13]) + b"allowCommands")
    if i < 0:
        raise SystemExit("no allowCommands in level.dat")
    raw[i + 3 + 13] = 1
    lvl.write_bytes(gzip.compress(bytes(raw)))
    script = ss.WORK / "rails-script.txt"
    script.write_text("\n".join(steps(*a.at)), encoding="utf-8")
    log = ss.WORK / "rails-build.log"
    cmd = cb.client_cmd(a.exe, g) + ["--do", "@" + str(script), "--open", "play:bench"]
    cb.run_client(cmd, dict(os.environ, MC_NO_FOCUS="1", MC_SCRIPT_DEAD_OK="1", MC_INTEGRATED_VIEW=str(a.view), MC_BG_FPS="60"), log, g, 900)
    save = g / "saves" / "bench"
    for f in (save / "region").glob("*.mca"):
        shutil.copy2(f, cb.WORLD / "region" / f.name)
    print("done; region files copied back", log)


main()
