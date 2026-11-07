"""GP-2's picture gate: `MC_GFX_DIFF=be_cheap_culling:N:seed[:radius[:vertical]]` on screenshot scenes.

    python -I tools/scripts/be_cheap_diff.py [--exe EXE] [--key be_cheap_culling|ent_cheap_culling] [--n 200] [--seed 7] [--radius R] [--vradius V] [--settle]
                                             [--jitter BLOCKS] [--check] SCENE...

`--key ent_cheap_culling` (GP-2b) is the same gate for the mobs' proofs (the capped budget, the verdicts kept for the exact box): every camera of a scene with
mobs must draw the same frame with and without them; `--jitter BLOCKS` (`MC_GFX_DIFF_JITTER`) moves about half of the scene's mobs by up to that many blocks
before every camera, after a frame that kept the verdicts of their old boxes, so the pair is drawn with a kept table that holds boxes the mobs have left.

For each scene the Rust client loads the scene's world as screens.py does (`render_rust`), draws N random cameras round the scene's camera once with every block
entity's full line-of-sight proof and once with `be_cheap_culling` (the proofs capped at `occlusion::BE_BUDGET` probes, their answers kept per eye), compares the two
frames byte for byte and exits (crates/client/src/main.rs `gfx_diff`). A hidden block entity that the small budget draws after all is invisible, so every camera must be
identical. `--settle`: every compared frame is the second of its kind at that eye, which reads the kept verdicts (the memo's hits); `--check` (`MC_BE_MEMO_CHECK=1`):
every kept verdict is proven again and a difference panics. Vulkan renderer only; needs a GPU (on a Linux VM `xvfb-run -a`, lavapipe).
Ends with `BE CHEAP DIFF OK n/n` or `... FAILED ...`.
"""
import argparse
import os
import re
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import screens  # noqa: E402
import setup_reference as s  # noqa: E402


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--exe", default=str(s.ROOT / "target" / "release" / ("mc-client.exe" if os.name == "nt" else "mc-client")))
    ap.add_argument("--n", type=int, default=200)
    ap.add_argument("--seed", type=int, default=7)
    ap.add_argument("--radius", type=float, default=None)
    ap.add_argument("--vradius", type=float, default=None)
    ap.add_argument("--key", default="be_cheap_culling", choices=["be_cheap_culling", "ent_cheap_culling"])
    ap.add_argument("--jitter", type=float, default=None)
    ap.add_argument("--settle", action="store_true")
    ap.add_argument("--check", action="store_true")
    ap.add_argument("scenes", nargs="+")
    a = ap.parse_args()
    spec = f"{a.key}:{a.n}:{a.seed}"
    if a.radius is not None:
        spec += f":{a.radius}"
        if a.vradius is not None:
            spec += f":{a.vradius}"
    os.environ["MC_GFX_DIFF"] = spec
    os.environ["MC_GFX_RENDERER"] = "vulkan"
    os.environ["MC_NO_FOCUS"] = "1"
    os.environ["MC_GFX_SECTION_GRAPH"] = "on"
    if a.settle:
        os.environ["MC_GFX_DIFF_SETTLE"] = "1"
    if a.jitter is not None:
        os.environ["MC_GFX_DIFF_JITTER"] = str(a.jitter)
    if a.check:
        os.environ["MC_BE_MEMO_CHECK"] = "1"
    bad, total = [], [0, 0]
    for name in a.scenes:
        try:
            screens.render_rust(name, Path(a.exe))
        except SystemExit:
            pass  # (the client exits after the diff without a screenshot)
        log = (screens.RUN / name / "rust.log").read_text(encoding="utf-8", errors="replace")
        m = re.findall(rf"^\[gfx-diff\] {a.key} (\d+) cameras: (\d+) identical, (\d+) differ; (\d+) of (\d+) (?:block )?entity verdicts read from the memo$", log, re.M)
        if not m:
            print(f"{name:16} NO RESULT (see {screens.RUN / name / 'rust.log'})")
            print(log[-2000:])
            bad.append(name)
            continue
        n, same, differ, hits, tested = (int(v) for v in m[-1])
        total[0] += hits
        total[1] += tested
        ok = differ == 0 and same == n
        print(f"{name:16} {n} cameras: {same} identical, {differ} differ; {hits} of {tested} verdicts from the memo  {'ok' if ok else 'FAILED'}", flush=True)
        if not ok:
            for line in log.splitlines():
                if line.startswith("[gfx-diff] camera"):
                    print("   ", line)
            bad.append(name)
    print(f"{total[0]} of {total[1]} verdicts read from the memo over all scenes")
    if bad:
        print(f"{'ENT' if a.key == 'ent_cheap_culling' else 'BE'} CHEAP DIFF FAILED {len(bad)} of {len(a.scenes)}: {', '.join(bad)}")
        return 1
    print(f"{'ENT' if a.key == 'ent_cheap_culling' else 'BE'} CHEAP DIFF OK {len(a.scenes)}/{len(a.scenes)}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
