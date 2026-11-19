"""World Studio regeneration bench (ST-REGEN, docs/extensions/worldgen/PRESETS-2.md 6.4): time to the first preview and the time after an edit.

    python -I tools/scripts/studio_bench.py [--root CHECKOUT] [--quick] [--out FILE]
    python -I tools/scripts/studio_bench.py --table FILE            (only print the table of a result file)

Runs `CHECKOUT/target/release/mc-world-studio.exe --regen-bench FILE` headless (no window; through bgproc.py like every test process) and prints
before / after side by side. "Before" is `Gen3d::set_legacy` (every terrain edit remakes the whole area, one core fewer), "after" is the dirty-region
scheduler on every core. Sizes are the preview area's side in chunks (12, 16, 24, 32). The far field rows compare the old 2D-map pass (full
`build_terrain` per chunk) with the density-corner tiles for 1, 2 and 3 clipmap levels.

Needs a `package_personal.py --no-bump --fast` build of CHECKOUT (the PC builds only that way; the checkout lives under U:/mcwt/).
"""
import argparse
import subprocess
import sys
import time
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import bgproc  # noqa: E402


def parse(path):
    rows = []
    for ln in Path(path).read_text(encoding="utf-8").splitlines():
        parts = ln.split()
        if not parts or "=" not in parts[0] and parts[0] not in ("gen", "far", "tile"):
            continue
        kv = {k: v for k, _, v in (p.partition("=") for p in parts[1:]) if v != ""}
        rows.append((parts[0], kv))
    return rows


def table(path):
    rows = parse(path)
    head = [ln for ln in Path(path).read_text(encoding="utf-8").splitlines() if ln.startswith("host")]
    print("\n".join(head))
    for kind, kv in rows:
        if kind == "tile":
            print(f"far tile, one thread: map pass {kv['map_pass_ms_per_chunk']} ms/chunk -> corner tile {kv['corner_tile_ms_per_chunk']} ms/chunk (coarse level: {kv['coarse_tile_ms_per_chunk']})")
    gen = {(kv["what"], kv["mode"], int(kv["n"])): kv for kind, kv in rows if kind == "gen"}
    whats = sorted({k[0] for k in gen}, key=lambda w: ["cold", "edit_biome_small", "edit_biome_big", "edit_carver", "edit_decoration"].index(w) if w in ("cold", "edit_biome_small", "edit_biome_big", "edit_carver", "edit_decoration") else 9)
    sizes = sorted({k[2] for k in gen})
    print(f"\n{'case':22} {'n':>3}   first ms (b/a)     terrain+caves ms (b/a)   decorated ms (b/a)   stage-1 chunks (b/a)")
    for w in whats:
        for n in sizes:
            b, a = gen.get((w, "before", n)), gen.get((w, "after", n))
            if not a:
                continue
            f = lambda k: f"{b[k] if b else '-':>6} / {a[k]:>6}"
            print(f"{w:22} {n:>3}   {f('first_ms'):18} {f('raw_ms'):24} {f('full_ms'):20} {f('stage1_chunks')}")
    print()
    for kind, kv in rows:
        if kind == "far":
            print(f"far field, {kv['levels']} level(s), {kv['map_pass_chunks']} chunks in the rectangle: map pass {kv['map_pass_ms']} ms -> corner tiles {kv['corner_tiles']} chunks {kv['corner_tiles_ms']} ms")


def main(argv):
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--root", help="the checkout whose target/release/mc-world-studio.exe is run (default: this one)")
    ap.add_argument("--quick", action="store_true", help="sizes 12 and 16, one run each")
    ap.add_argument("--out", help="result file (default: <root>/target/regen-bench.txt)")
    ap.add_argument("--table", help="print the table of an existing result file and exit")
    a = ap.parse_args(argv)
    if a.table:
        table(a.table)
        return 0
    root = Path(a.root) if a.root else HERE.parents[1]
    exe = root / "target" / "release" / "mc-world-studio.exe"
    if not exe.exists():
        print(f"studio_bench: {exe} not found (python -I tools/scripts/package_personal.py --no-bump --fast in that checkout first)")
        return 2
    out = Path(a.out) if a.out else root / "target" / "regen-bench.txt"
    out.parent.mkdir(parents=True, exist_ok=True)
    if out.exists():
        out.unlink()
    cmd = [str(exe), "--regen-bench", str(out)] + (["--quick"] if a.quick else [])
    t = time.time()
    p = bgproc.popen_background(cmd, cwd=str(root), stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    try:
        while p.poll() is None:
            if time.time() - t > 3600:
                p.kill()
                print("studio_bench: timed out")
                return 1
            time.sleep(2)
    finally:
        if p.poll() is None:
            p.kill()
    if not out.exists() or "done" not in out.read_text(encoding="utf-8"):
        print("studio_bench: the bench did not finish; partial result:", out)
        return 1
    table(out)
    print(f"\nresult file: {out}  ({time.time() - t:.0f} s)")
    return 0


if __name__ == "__main__":
    import bgproc  # noqa: E402
    bgproc.mark_bench()  # a benchmark: exclusive PC game session (pc_gate.py)
    sys.exit(main(sys.argv[1:]))
