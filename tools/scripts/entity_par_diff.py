"""GP-3 C8's picture gate: `MC_GFX_DIFF=entity_parallel:N:seed[:radius[:vertical]]` on screenshot scenes (copy of entity_skip_diff.py).

    python -I tools/scripts/entity_par_diff.py [--exe EXE] [--n 300] [--seed 7] [--radius R] [--vradius V] [--graph-only] SCENE...

For each scene the Rust client loads the scene's world as screens.py does (`render_rust`), draws N random cameras round the scene's camera once with
every entity drawn by the frame's thread and once with the plain mobs' commands made by worker threads, compares the two frames byte for byte and exits
(crates/client/src/main.rs `gfx_diff`). Both hiding rules run as the build has them (C1 and the section graph; `--graph-only` switches C1 off).
On a Linux VM run it under `xvfb-run -a` (lavapipe draws). Ends with `ENTITY PAR DIFF OK n/n` or `... FAILED ...`; a scene passes when every
camera is identical (`--need-jobs`: and something was skipped).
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
    ap.add_argument("--n", type=int, default=300)
    ap.add_argument("--seed", type=int, default=7)
    ap.add_argument("--radius", type=float, default=None)
    ap.add_argument("--vradius", type=float, default=None)
    ap.add_argument("--graph-only", action="store_true")
    ap.add_argument("--need-jobs", action="store_true")
    ap.add_argument("scenes", nargs="+")
    a = ap.parse_args()
    spec = f"entity_parallel:{a.n}:{a.seed}"
    if a.radius is not None:
        spec += f":{a.radius}"
        if a.vradius is not None:
            spec += f":{a.vradius}"
    os.environ["MC_GFX_DIFF"] = spec
    os.environ["MC_GFX_RENDERER"] = "vulkan"
    os.environ["MC_NO_FOCUS"] = "1"
    os.environ["MC_ENTITY_PAR_MIN"] = "0"
    os.environ["MC_ENTITY_PAR_WAIT"] = "1"
    os.environ.setdefault("MC_ENTITY_PAR_DEBUG", "1")
    os.environ.setdefault("MC_EMU_THREAD", "1")
    os.environ["MC_GFX_SECTION_GRAPH"] = "on"
    if a.graph_only:
        os.environ["MC_OCCLUSION_CULLING"] = "off"
    bad, total = [], [0, 0]
    for name in a.scenes:
        try:
            screens.render_rust(name, Path(a.exe))
        except SystemExit:
            pass  # (the client exits after the diff without a screenshot)
        try:
            log = (screens.RUN / name / "rust.log").read_text(encoding="utf-8", errors="replace")
        except FileNotFoundError:
            print(f"{name:16} NO LOG (the scene's world is not built here?)")
            bad.append(name)
            continue
        m = re.findall(r"^\[gfx-diff\] entity_parallel (\d+) cameras: (\d+) identical, (\d+) differ; (\d+) of (\d+) entity jobs queued from a worker\'s recording$", log, re.M)
        if not m:
            print(f"{name:16} NO RESULT (see {screens.RUN / name / 'rust.log'})")
            print(log[-2000:])
            bad.append(name)
            continue
        n, same, differ, skipped, tested = (int(v) for v in m[-1])
        for line in [l for l in log.splitlines() if l.startswith('[entity_parallel]')][:12]:
            print('   ', line)
        total[0] += skipped
        total[1] += tested
        ok = differ == 0 and same == n and (skipped > 0 or not a.need_jobs)
        print(f"{name:16} {n} cameras: {same} identical, {differ} differ; {skipped} of {tested} jobs queued  {'ok' if ok else 'FAILED'}", flush=True)
        if not ok:
            for line in log.splitlines():
                if line.startswith("[gfx-diff] camera"):
                    print("   ", line)
            bad.append(name)
    print(f"skipped {total[0]} of {total[1]} judged over all scenes")
    if bad:
        print(f"ENTITY PAR DIFF FAILED {len(bad)} of {len(a.scenes)}: {', '.join(bad)}")
        return 1
    print(f"ENTITY PAR DIFF OK {len(a.scenes)}/{len(a.scenes)}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
