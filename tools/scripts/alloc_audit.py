"""The allocation audit of the client (slice VK-A, docs/decisions/pending/vk-a-alloc-audit.md): runs scenarios with a client built with the
cargo feature `alloc-count` and prints the allocations per frame of the render thread (crates/client/src/alloc_count.rs).

    cargo build --release -p client --features alloc-count
    python -I tools/scripts/alloc_audit.py EXE TAG [SCENARIO ...]     reports -> run/alloc/<TAG>-<scenario>.txt, one summary line each

Copy the executable and `mc_client.pdb` next to each other in their own directory first (the call sites are symbolized from the PDB, which a
later build overwrites). Scenarios (default: all): the bench path of `perf_bench.py` with the integrated server running - `stand` (the 300
ticks after the first 300), `spin` (look-around), `fly` - and screens.py scenes drawn for 1500 frames: `part_storm`, `ench_gui`,
`chest_open`, `inv_effects`, `f3` (the F3 lines), `ents_passive`, `ents_hostile`. The bench scenarios need the generated bench world
(`perf_bench.py gen`). The frames before the window are not counted (`MC_ALLOC_WARM` / `MC_ALLOC_BT`); `MC_ALLOC_OTHER=1` in the environment also
samples the call sites of the other threads (the integrated server, the mesh workers).
"""
import os
import re
import shutil
import subprocess
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import bgproc  # noqa: E402
import screens as sc  # noqa: E402
import setup_reference as s  # noqa: E402

ROOT = s.ROOT
OUT = ROOT / "run" / "alloc"
FRAMES, WARM = "1500", "200"

# name: ("bench", perf_bench args, MC_ALLOC_BT window) or ("scene", scene file name)
SCENARIOS = {
    "stand": ("bench", ["--warm", "600", "--spin", "0", "--fly", "0"], "300:600"),
    "spin": ("bench", ["--warm", "300", "--spin", "200", "--fly", "0"], "300:500"),
    "fly": ("bench", ["--warm", "300", "--spin", "0", "--fly", "400"], "300:700"),
    "part_storm": ("scene", "part_storm"),
    "ench_gui": ("scene", "ench_gui_0"),
    "chest_open": ("scene", "chest_open"),
    "inv_effects": ("scene", "inv_effects"),
    "f3": ("scene", "alloc_f3"),
    "ents_passive": ("scene", "ents_passive"),
    "ents_hostile": ("scene", "ents_hostile"),
}


def report_of(text):
    """The part of a client's stderr from the alloc-count report on."""
    i = text.find("[alloc-count] ", text.find("[alloc-count] on") + 20)
    return text[i:] if i >= 0 else text[-3000:]


def run_bench(exe, tag, args, window):
    t = f"alloc-{tag}"
    subprocess.run([sys.executable, "-I", str(ROOT / "tools/scripts/perf_bench.py"), "run", "rust", "--exe", exe, "--tag", t, *args,
                    "--env", "MC_ALLOC_COUNT=1", "--env", f"MC_ALLOC_BT={window}", "--env", "MC_ALLOC_TOP=30"], cwd=ROOT, capture_output=True, text=True)
    import perf_bench
    return report_of((perf_bench.RESULTS / f"{t}.log").read_text(encoding="utf-8", errors="replace"))


def run_scene(exe, scene):
    path, keys, opts = sc.load_scene(scene)
    gold = sc.gold_dir(scene)
    game = OUT / f"game-{scene}"
    if game.exists():
        shutil.rmtree(game)
    sc.write_options(game, opts)
    shutil.copytree(gold / "world", game / "saves" / keys.get("save", "scene"))
    shutil.copy(gold / "chunks.txt", game / "chunks.txt")
    if (gold / "particles.txt").exists():
        shutil.copy(gold / "particles.txt", game / "particles.txt")
    cmd = [exe, "--jar", str(s.GAME / "client.jar"), "--gameDir", str(game), "--scene", str(path), "--screenshot", str(game / "shot.png"),
           "--frames", FRAMES, "--width", keys.get("width", "854"), "--height", keys.get("height", "480")]
    env = {**os.environ, "MC_NO_FOCUS": "1", "MC_ALLOC_COUNT": "1", "MC_ALLOC_WARM": WARM, "MC_ALLOC_TOP": "30"}
    if "# offscreen" in (gold / "chunks.txt").read_text(encoding="utf-8"):
        env["MC_SCENE_FBO"] = "1"
    r = bgproc.run_background(cmd, cwd=game, env=env, timeout=600, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, errors="replace")
    shutil.rmtree(game, ignore_errors=True)
    return report_of(r.stdout)


def main():
    if len(sys.argv) < 3:
        raise SystemExit(__doc__)
    exe, tag, want = sys.argv[1], sys.argv[2], sys.argv[3:]
    OUT.mkdir(parents=True, exist_ok=True)
    for name in want or SCENARIOS:
        kind, a, *rest = SCENARIOS[name]
        body = run_bench(exe, f"{tag}-{name}", a, rest[0]) if kind == "bench" else run_scene(exe, a)
        (OUT / f"{tag}-{name}.txt").write_text(body, encoding="utf-8")
        m = re.search(r"allocs \(main\)\s+(\d+)\s+([\d.]+)\s+(\d+)\s+(\d+)\s+(\d+)", body)
        print(f"{name:13} allocs per frame (main thread) total {m[1]} mean {m[2]} median {m[3]} p90 {m[4]} max {m[5]}" if m else f"{name:13} no report")


if __name__ == "__main__":
    main()
