#!/usr/bin/env python3
"""stress.py - the STANDARD stress-benchmark suite: fixed, seeded, scripted scenarios so every perf branch and every build is measured the same way.

    python -I tools/scripts/stress.py [--client | --server | --netio [--netio-bots 1,8,100]] [--compare REV] [--rounds N] [--scenarios a,b,...] [--list]
                                      [--exe PATH --label NAME] [--bench-world-from DIR] [--set-baseline] [--no-history] [--vm oracle]

No flag runs both halves. Without `--compare` the run is printed against the stored baseline (docs/perf/stress-baseline.json: the first
run of a kind becomes the baseline; `--set-baseline` replaces it); with `--compare REV` REV is built and measured too, interleaved with HEAD
(A = REV, B = HEAD), and the table compares the two. Every run appends one row to docs/perf/STRESS-HISTORY.md (date, commit, machine, numbers).

CLIENT scenarios (the PC, the GPU; nothing is compiled here): the Windows client is cross-built on the VM (`cross_build.py --only client`, cached
per commit in SCRATCH/exe) and played through `MC_BENCH_SPEC` (crates/client/src/bench.rs: a fixed camera path, the same ticks every run) with
`MC_FRAME_LOG` + `MC_GPU_TIMER` (the rig of gpu_gate.py). The scenario worlds are built ONCE by the server's perf probe on the VM (the
`remote.py perf --phases ... save --world-out` of the probe's own builders, seeded: `forest`, `hall --mobs 420 --hoppers`, `clocks`, `tntbuild`)
and cached in SCRATCH/worlds; the flyover, native-RD-80 (skipped on a client whose render-distance slider stops below 80) and LOD scenarios use the 4242 bench world of chunk_insert_bench.py (view 32 around the spawn).
Per scenario: fps (average, 1 % low = the mean of the slowest 1 % of frames), main-thread CPU ms per frame (`cpu_total`), render-thread work ms
(`rt_work`: the busy tags minus the fence wait, the image acquire and the present), the render thread's fence wait (`rt_fence`) and acquire + present (`rt_swap`),
GPU ms (`#gpu_us`), the LOD pass's GPU ms (`#gp_lod`) and CPU ms (`#rt_lod_us`: its draw call, inside the terrain tag), medians over the rounds, measured over the window of the path ticks in `CLIENT[...]`.

SERVER scenarios (the VM `oracle`, the only one with a PMU): `remote.py perf` with the probe phases `fly crowd busy` (8 simulated players spread
out, the busy survival world) and `hall --mobs 420 --hoppers 20` (a mob farm + hopper chains); per scenario the tick wall ms, the tick thread's
CPU ms (mean / p99) and its instructions per tick (the number to judge an A/B by: wall time follows the VM's load).

NET I/O (`--netio [--netio-bots 1,8,100] [--rounds N]`, NIO-5, the VM `oracle`): the fake-client bench of crates/mc-server/tests/netio_threaded.rs
(`bench_tick_thread_instructions_inline_vs_threaded`) at each bot count: the server (view 8, warm chunks) with the network transport inline (the tick thread reads,
decodes, encodes and writes) against threaded (`network-io-threads`), interleaved; the tick thread's user and kernel instructions (perf stat -t), the worst tick and
the 99th percentile tick (poll + tick + poll, ms). The table is printed and added to docs/perf/STRESS-HISTORY.md ("Net I/O"); no baseline.

Pure parts (the frame-log statistics, the report parsing, the history and the comparison table) are tested by test_stress.py.
"""
import argparse
import datetime
import json
import os
import platform
import re
import shutil
import statistics
import subprocess
import sys
import time
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
sys.path.insert(0, str(HERE))

SCRATCH = Path(os.environ.get("MC_STRESS_DIR", "D:/mc-offload/scratch/stress"))
HISTORY = ROOT / "docs" / "perf" / "STRESS-HISTORY.md"
BASELINE = ROOT / "docs" / "perf" / "stress-baseline.json"
REPORTS = Path(os.environ.get("MC_REPORTS_DIR", "U:/mcwt/reports"))
SETTLE = 40  # bench.rs: the ticks counted before the path's tick 0
WORLD_REV = 3  # bump when a probe builder changes: the cached scenario worlds are rebuilt
SERVER_VM = "oracle"

# ---- the scenarios --------------------------------------------------------------------------------------------------------------------------

# The probe recipes of the scenario worlds: (probe phases, probe args). `--busy N` is the ticks the probe plays the phase before it saves.
WORLDS = {
    "forest": (["forest", "save"], "--seed 4242 --busy 200"),
    "hall": (["hall", "save"], "--seed 4242 --open --mobs 420 --hoppers 20 --busy 120"),
    "clocks": (["clocks", "save"], "--seed 4242"),
    "tnt": (["tntbuild", "save"], "--seed 4242 --fuse 500"),
}


def cam_bench(m):
    return {"x": m["spawn"][0], "y": 100.0, "z": m["spawn"][2], "yaw": 0.0, "pitch": 0.0}


def cam_forest(m):  # in the canopy, at the west edge of the 96-block forest, flying east and back
    sx, sy, sz = m["spawn"]
    return {"x": sx - 40 + 0.5, "y": sy + 8.0, "z": sz + 0.5, "yaw": -90.0, "pitch": 5.0}


def cam_hall(m):  # above and south of the open 21 x 21 pen in the sky (perf_probe `hall --open`: by = spawn y + 90), looking down into it
    sx, sy, sz = m["spawn"]
    return {"x": sx + 0.5, "y": min(sy + 90, 200) + 12.0, "z": sz - 14.0, "yaw": 0.0, "pitch": 45.0}


def cam_clocks(m):  # south of the wall of 8 x 6 clocks, looking down on it
    sx, sy, sz = m["spawn"]
    return {"x": sx + 0.5, "y": sy + 28.0, "z": sz - 30.0, "yaw": 0.0, "pitch": 25.0}


def cam_tnt(m):  # 22 blocks west of the 9 x 9 x 9 cube, looking east
    cx, cy, cz = m["cube"]
    return {"x": cx - 22.0, "y": cy + 8.0, "z": cz + 0.5, "yaw": -90.0, "pitch": 10.0}


# window = [path.warm, path.warm + spin + fly + tail] in bench ticks (20 per second).
CLIENT = {
    "flyover32": {"title": "flyover, RD 32, mixed terrain (bench world 4242)", "world": "bench", "cam": cam_bench, "view": 32, "gfx": {},
                  "path": {"warm": 900, "spin": 0, "fly": 600, "tail": 0, "speed": 0.3, "flyyaw": -90, "back": 1}},
    "lodfly32": {"title": "flyover, RD 32 with the distant terrain out to 256 (a far LOD view with the camera moving)", "world": "bench", "cam": cam_bench, "view": 32,
                 "gfx": {"lod": "on", "lod_distance": "256"},
                 "path": {"warm": 1200, "spin": 0, "fly": 600, "tail": 0, "speed": 0.3, "flyyaw": -90, "back": 1}},
    "forest16": {"title": "dense jungle forest (natural jungle + 576 planted oaks, leaf decay), RD 16", "world": "forest", "cam": cam_forest, "view": 16, "gfx": {},
                 "path": {"warm": 400, "spin": 0, "fly": 500, "tail": 0, "speed": 0.35, "flyyaw": -90, "back": 1}},
    "mobs420": {"title": "420 creepers in an open pen + 20 hopper chains, RD 16", "world": "hall", "cam": cam_hall, "view": 16, "gfx": {}, "options": {"difficulty": "2"},
                "path": {"warm": 300, "spin": 0, "fly": 0, "tail": 600, "speed": 0, "flyyaw": -90, "back": 0}},
    "redstone": {"title": "48 redstone clocks + 96 pistons, RD 16", "world": "clocks", "cam": cam_clocks, "view": 16, "gfx": {},
                 "path": {"warm": 300, "spin": 0, "fly": 0, "tail": 600, "speed": 0, "flyyaw": 0, "back": 0}},
    "tnt": {"title": "TNT chain, 729 blocks, RD 16", "world": "tnt", "cam": cam_tnt, "view": 16, "gfx": {},
            "path": {"warm": 380, "spin": 0, "fly": 0, "tail": 700, "speed": 0, "flyyaw": -90, "back": 0}},
    # native render distance 80 (user 2026-11-13): skipped for a client whose render-distance slider stops below 80 (rd_max)
    "native80": {"title": "flyover, native RD 80 (bench world, ring beyond it generated on the fly)", "world": "bench", "cam": cam_bench, "view": 80, "gfx": {}, "min_rd": 80,
                 "path": {"warm": 1200, "spin": 0, "fly": 400, "tail": 0, "speed": 0.3, "flyyaw": -90, "back": 1}},
    # RD 80 + LOD (client CPU audit U:/mcwt/reports/client-rd80-cpu-audit.md), the world80 `rd_extreme_bench.py gen --view 80` made (MC_RDX_DIR/world80), Extended View Distance on, the
    # distant terrain on (default distance), the LOD ring off. These three are SINGLE PLAYER: the integrated server's view follows the render distance, so there is no far ring (see far80d).
    "far80": {"title": "RD 80 single player (server view = RD, no far ring: all columns real) + LOD, camera still", "world": "world80", "cam": cam_bench, "view": 80, "server_view": 20, "min_rd": 80,
              "ext": {"extended_view_distance": "on"}, "gfx": {"lod": "on"},
              "path": {"warm": 2400, "spin": 0, "fly": 0, "tail": 600, "speed": 0, "flyyaw": -90, "back": 0, "daytime": 6000, "clear": 1}},
    "farfly80": {"title": "RD 80 single player (no far ring) + LOD, flight at 0.3 blocks a tick (out and back)", "world": "world80", "cam": cam_bench, "view": 80, "server_view": 20, "min_rd": 80,
                 "ext": {"extended_view_distance": "on"}, "gfx": {"lod": "on"},
                 "path": {"warm": 2400, "spin": 0, "fly": 600, "tail": 0, "speed": 0.3, "flyyaw": -90, "back": 1, "daytime": 6000, "clear": 1}},
    "farfast80": {"title": "RD 80 single player (no far ring) + LOD, flight at 1 block a tick (out and back)", "world": "world80", "cam": cam_bench, "view": 80, "server_view": 20, "min_rd": 80,
                  "ext": {"extended_view_distance": "on"}, "gfx": {"lod": "on"},
                  "path": {"warm": 2400, "spin": 0, "fly": 600, "tail": 0, "speed": 1.0, "flyyaw": -90, "back": 1, "daytime": 6000, "clear": 1}},
    # the same two scenarios against a local DEDICATED server (127.0.0.1, view-distance 20, max-lod-render-distance 80): a real far ring. In single player the server view follows
    # the render distance (integrated_start::sp_view_distance), so far80 / farfast80 above hold all ~26 000 columns as real chunks and have no far ring at all.
    "far80d": {"title": "RD 80 against a dedicated server (view 20, far ring to 80) + LOD, camera still", "world": "world80", "cam": cam_bench, "view": 80, "dedicated": True, "min_rd": 80,
               "ext": {"extended_view_distance": "on"}, "gfx": {"lod": "on"},
               "path": {"warm": 2400, "spin": 0, "fly": 0, "tail": 600, "speed": 0, "flyyaw": -90, "back": 0, "daytime": 6000, "clear": 1}},
    "farfast80d": {"title": "RD 80 against a dedicated server (view 20, far ring to 80) + LOD, flight at 1 block a tick", "world": "world80", "cam": cam_bench, "view": 80, "dedicated": True,
                   "min_rd": 80, "ext": {"extended_view_distance": "on"}, "gfx": {"lod": "on"},
                   "path": {"warm": 2400, "spin": 0, "fly": 600, "tail": 0, "speed": 1.0, "flyyaw": -90, "back": 1, "daytime": 6000, "clear": 1}},
    "farwalk80d": {"title": "RD 80 against a dedicated server (view 20, far ring to 80) + LOD, walking pace (0.22 blocks a tick, out and back)", "world": "world80", "cam": cam_bench, "view": 80,
                   "dedicated": True, "min_rd": 80, "ext": {"extended_view_distance": "on"}, "gfx": {"lod": "on"},
                   "path": {"warm": 2400, "spin": 0, "fly": 600, "tail": 0, "speed": 0.22, "flyyaw": -90, "back": 1, "daytime": 6000, "clear": 1}},
    "lod256": {"title": "distant terrain at its maximum distance (256), RD 16, look-around", "world": "bench", "cam": cam_bench, "view": 16,
               "gfx": {"lod": "on", "lod_distance": "256"},
               "path": {"warm": 1200, "spin": 400, "fly": 0, "tail": 0, "speed": 0, "flyyaw": -90, "back": 0}},
    # (LK-6: the same view with the plant cards on: an A/B of the card cost on one build)
    "lod256plants": {"title": "lod256 with the distant plant cards on (LK-6)", "world": "bench", "cam": cam_bench, "view": 16,
                     "gfx": {"lod": "on", "lod_distance": "256", "lod_plants": "on"},
                     "path": {"warm": 1200, "spin": 400, "fly": 0, "tail": 0, "speed": 0, "flyyaw": -90, "back": 0}},
    # (the clipmap churn of LK-4: a window of level 0 moves every 16 blocks, the sections of the new ring stream in while it flies)
    "lodfly256": {"title": "distant terrain at 256, RD 16, flight at 1 block a tick (streaming sections, the tint clipmap's windows moving)", "world": "bench", "cam": cam_bench,
                  "view": 16, "gfx": {"lod": "on", "lod_distance": "256"},
                  "path": {"warm": 1200, "spin": 0, "fly": 600, "tail": 0, "speed": 1.0, "flyyaw": -90, "back": 1}},
}

# (probe args, the phase whose numbers are the scenario's) a row each; one `remote.py perf` call per group
SERVER = {
    "srv-survival8": {"title": "busy survival world, 8 simulated players (survey-busy scene without the TNT)", "group": "survival", "phase": "busy"},
    "srv-crowd8": {"title": "8 players flying through fresh terrain (chunk gen + send)", "group": "survival", "phase": "crowd"},
    "srv-farm": {"title": "mob farm (420 mobs, sealed hall) + 20 hopper chains", "group": "farm", "phase": "hall"},
}
SERVER_GROUPS = {
    "survival": {"phases": ["fly", "crowd", "busy"], "probe_args": ""},
    "farm": {"phases": ["hall"], "probe_args": "--mobs 420 --hoppers 20 --busy 600"},
}

CLIENT_METRICS = [("fps", "fps avg", True), ("low1", "1% low", True), ("main_ms", "main ms", False), ("main_p99", "main p99 ms", False), ("rt_work", "rt work ms", False), ("work_p99", "rt work p99 ms", False), ("rt_fence", "rt fence ms", False),
                  ("rt_swap", "rt acq+pres ms", False), ("gpu_ms", "gpu ms", False), ("lod_gpu", "lod gpu ms", False), ("lod_cpu", "lod cpu ms", False)]
SERVER_METRICS = [("wall_ms", "tick ms", False), ("cpu_ms", "cpu ms", False), ("p99_ms", "cpu p99", False), ("minsn", "Minsn/tick", False)]


def rd_max(registry_text):
    """The render-distance slider's maximum in a registry.rs (the client's reach), 0 when not found.

    >>> rd_max('slider("render_distance", Video, "Render Dist.", 2, 32, 1, "", "", Live)')
    32
    """
    m = re.search(r'slider\("render_distance",\s*\w+,\s*"[^"]*",\s*\d+,\s*(\d+)', registry_text)
    return int(m.group(1)) if m else 0


def runnable(name, reach):
    """A scenario that needs a render distance (`min_rd`) the client cannot reach is skipped (printed, not an error)."""
    return reach >= CLIENT[name].get("min_rd", 0)


def window(path):
    """The measured window of a scenario's path in bench ticks (first, last).

    >>> window({"warm": 900, "spin": 0, "fly": 600, "tail": 0})
    (900, 1500)
    """
    return path["warm"], path["warm"] + path["spin"] + path["fly"] + path["tail"]


def total_ticks(path):
    return SETTLE + window(path)[1] + 2


# ---- frame-log statistics (pure) --------------------------------------------------------------------------------------------------------------

def quantile(v, f):
    v = sorted(v)
    return v[int((len(v) - 1) * f)] if v else 0.0


def low1_fps(walls):
    """Average fps of the slowest 1 % of the frames (at least one).

    >>> low1_fps([10.0] * 99 + [50.0])
    20.0
    >>> low1_fps([])
    0.0
    """
    if not walls:
        return 0.0
    n = max(1, len(walls) // 100)
    worst = sorted(walls, reverse=True)[:n]
    return 1000.0 / statistics.mean(worst)


# the main-thread spans the RD 80 work reads (frame-log columns, ms of CPU per frame): their mean and worst frame go into the metrics as `sp_<name>` / `spmax_<name>`
SPANS = ("release_held", "cull", "cull_sig", "entities", "ticks", "be_tick", "be_sig", "prune", "lod_cover", "graph", "terrain", "t_vis", "tsort", "t_wsort", "net_tick",
         "updatechunks", "world", "gui", "t_blockents", "mesh_upload", "integrate", "graph_job", "sort_snap", "sort_take", "sort_chunks", "anim_catchup", "t_list", "t_bits", "t_render", "l_water", "l_blockent", "be_all", "be_occ", "be_shapes", "be_spawn", "bs_refresh", "bs_out", "cull_filter", "cull_apply", "cull_extra")


def frame_stats(rows, w0, w1):
    """rows: [(wall_ms, {column: value})] of a frame log; the frames of the bench ticks w0..w1 -> the scenario's metrics, or None for fewer than 30 frames.

    `cpu_total` is the main thread's CPU ms per frame; the render thread's busy time is the sum of its eight tags (`#rt_other_us` ... `#rt_frame_us`) minus
    the blocking calls inside the `frame` tag (`#rt_fence_us` the wait for the GPU, `#rt_acquire_us`, `#rt_present_us`): `rt_work` is what it really does,
    `rt_fence` / `rt_swap` is what it waits for (`rt_frame` the old single column: the `frame` tag alone). `#gpu_us` is the frame's GPU time, `#gp_lod` the
    distant terrain's share of it, `#rt_lod_us` the CPU time of the distant terrain's draw (prepare + record, inside the terrain tag).
    """
    win = [(w, c) for w, c in rows if w0 <= c.get("#bt", 0) <= w1]
    if len(win) < 30:
        return None
    pre = [c.get("cpu_total", 0.0) for _, c in rows if 0 < c.get("#bt", 0) < w0]  # (the fill before the window: the hitches of a table that grows, the first prune)
    walls = [w for w, _ in win]
    col = lambda k, k_div=1.0: [c.get(k, 0.0) / k_div for _, c in win]  # noqa: E731
    gpu = col("#gpu_us", 1000.0)
    tags = ("other", "ent", "be", "terrain", "part", "gui", "sky", "frame")
    busy = [sum(c.get(f"#rt_{t}_us", 0.0) for t in tags) for _, c in win]
    wait = [c.get("#rt_fence_us", 0.0) + c.get("#rt_acquire_us", 0.0) + c.get("#rt_present_us", 0.0) for _, c in win]
    work = [max(0.0, (b - w)) / 1000.0 for b, w in zip(busy, wait)]
    return {"frames": len(win), "fps": 1000.0 / statistics.mean(walls), "low1": low1_fps(walls), "wall_p99": quantile(walls, 0.99),
            "main_ms": statistics.mean(col("cpu_total")), "main_p99": quantile(col("cpu_total"), 0.99),
            "rt_work": statistics.mean(work), "work_p99": quantile(work, 0.99), "rt_fence": statistics.mean(col("#rt_fence_us", 1000.0)),
            "rt_swap": statistics.mean([(c.get("#rt_acquire_us", 0.0) + c.get("#rt_present_us", 0.0)) / 1000.0 for _, c in win]),
            "rt_frame": statistics.mean(col("#rt_frame_us", 1000.0)), "gpu_ms": statistics.mean(gpu), "gpu_p99": quantile(gpu, 0.99),
            "lod_gpu": statistics.mean(col("#gp_lod", 1000.0)), "lod_cpu": statistics.mean(col("#rt_lod_us", 1000.0)),
            "main_max": max(col("cpu_total")), "over8": sum(1 for v in col("cpu_total") if v > 8.0), "wall_max": max(walls),
            "fill_max": max(pre, default=0.0), "fill_over20": sum(1 for v in pre if v > 20.0), "fill_p999": quantile(pre, 0.999),
            **{f"sp_{n}": statistics.mean(col(n)) for n in SPANS}, **{f"spmax_{n}": max(col(n)) for n in SPANS}}


def median_runs(runs):
    """[metrics dict per round] -> the median of every number (the rounds' count in `rounds`).

    >>> median_runs([{"fps": 100.0}, {"fps": 120.0}, {"fps": 110.0}])
    {'fps': 110.0, 'rounds': 3}
    """
    runs = [r for r in runs if r]
    if not runs:
        return None
    out = {k: statistics.median(r[k] for r in runs) for k in runs[0] if isinstance(runs[0][k], (int, float))}
    out["rounds"] = len(runs)
    return out


def spec_text(cam, path):
    """The `MC_BENCH_SPEC` file of a scenario (bench.rs's keys)."""
    kv = {"x": cam["x"], "y": cam["y"], "z": cam["z"], "yaw": cam["yaw"], "pitch": cam["pitch"], **path}
    return "".join(f"{k}={v}\n" for k, v in kv.items())


# ---- the server's numbers (pure) ---------------------------------------------------------------------------------------------------------------

def server_row(stats):
    """One phase of a perfbench report's `summary` -> the stress metrics (tick wall ms, cpu ms mean / p99, Minsn per tick)."""
    ticks = max(1, int(stats.get("ticks", 0)))
    row = {"wall_ms": 1000.0 * stats["wall"] / ticks, "cpu_ms": stats["mean"], "p99_ms": stats["p99"], "ticks": ticks, "entities": stats.get("entities", 0)}
    if "imean" in stats:
        row["minsn"] = stats["imean"]
    return row


def parse_report(report, labels):
    """report: the JSON of `remote.py perf` -> {label: {phase: metrics}}."""
    return {lab: {ph: server_row(s) for ph, s in phases.items()} for lab, phases in report["summary"].items() if lab in labels}


def parse_probe_meta(text):
    """The scenario world's facts from the probe's log: `spawn X Y Z` and the tnt phase's `cube at X Y Z`.

    >>> parse_probe_meta("spawn 161 70 264\\nnote cube at 169 71 264, 729 primed")
    {'spawn': [161, 70, 264], 'cube': [169, 71, 264]}
    """
    m = {}
    s = re.search(r"^spawn (-?\d+) (-?\d+) (-?\d+)", text, re.M)
    if s:
        m["spawn"] = [int(x) for x in s.groups()]
    c = re.search(r"cube at (-?\d+) (-?\d+) (-?\d+)", text)
    if c:
        m["cube"] = [int(x) for x in c.groups()]
    return m


# ---- tables, history, baseline (pure) ---------------------------------------------------------------------------------------------------------

def delta_pct(base, new, higher_better):
    """Signed percent change; `+` is always better (a faster frame, a cheaper tick)."""
    if not base:
        return None
    d = 100.0 * (new - base) / base
    return d if higher_better else -d


def cell(new, base, higher_better, digits=1):
    s = f"{new:.{digits}f}"
    if base is None:
        return s
    d = delta_pct(base, new, higher_better)
    return s if d is None else f"{s} ({d:+.0f}%)"


def compare_table(kind, results, base, base_label="base"):
    """results / base: {scenario: metrics}; one line per scenario, each metric as `value (+better% vs base)`."""
    metrics = CLIENT_METRICS if kind == "client" else SERVER_METRICS
    head = ["scenario"] + [m[1] for m in metrics]
    rows = [head]
    for name, r in results.items():
        b = (base or {}).get(name) or {}
        rows.append([name] + [cell(r[k], b.get(k), hb, 1 if k in ("fps", "low1") else 2) if k in r else "-" for k, _, hb in metrics])
    w = [max(len(r[i]) for r in rows) for i in range(len(head))]
    lines = ["  ".join(c.ljust(w[i]) for i, c in enumerate(r)) for r in rows]
    lines.insert(1, "  ".join("-" * x for x in w))
    if base is not None:
        lines.append(f"(percent: positive = better than {base_label})")
    return "\n".join(lines)


def history_cells(kind, results):
    """The compact cells of a history row: client `fps/low/main/render/gpu`, server `tick/cpu/Minsn`."""
    out = {}
    for name, r in results.items():
        if kind == "client":
            out[name] = f"{r['fps']:.0f}/{r['low1']:.0f}/{r['main_ms']:.1f}/{r['rt_work']:.1f}/{r['rt_fence']:.1f}/{r['rt_swap']:.1f}/{r['gpu_ms']:.1f}/{r['lod_gpu']:.1f}/{r['lod_cpu']:.2f}"
        else:
            out[name] = f"{r['wall_ms']:.1f}/{r['cpu_ms']:.1f}/{r.get('minsn', 0.0):.2f}"
    return out


HISTORY_HEAD = """# Stress-suite history

One row per `python -I tools/scripts/stress.py` run (newest last), appended by the script. Client cells (since the 2026-11-13 re-record): `fps avg / 1% low fps / main-thread
CPU ms / render-thread work ms / render-thread fence wait ms / acquire+present ms / GPU ms / LOD GPU ms / LOD CPU ms` per frame (older rows: `fps / 1% low /
main / render-thread `frame` tag / GPU`, a column that mostly held the fence wait). Server cells: `tick wall ms / tick-thread CPU ms / Minsn per tick` (judge by the instructions: wall time follows
the VM's load). Scenarios and recipes: the header of `tools/scripts/stress.py`. The stored baseline is `stress-baseline.json`.

"""


def table_header(kind):
    names = list(CLIENT if kind == "client" else SERVER)
    return [f"## {kind.capitalize()}", "", "| date | commit | machine | note | " + " | ".join(names) + " |", "|" + "---|" * (len(names) + 4)]


def history_row(kind, date, commit, machine, note, results):
    names = list(CLIENT if kind == "client" else SERVER)
    cells = history_cells(kind, results)
    return f"| {date} | {commit} | {machine} | {note} | " + " | ".join(cells.get(n, "-") for n in names) + " |"


def append_history(text, kind, row):
    """The history file's text with `row` added at the end of the kind's table (the file is made when `text` is empty)."""
    lines = (text or HISTORY_HEAD).rstrip("\n").split("\n")
    sec = f"## {kind.capitalize()}"
    if sec not in lines:
        lines += [""] + table_header(kind)
    i = lines.index(sec) + 1
    while i < len(lines) and not lines[i].startswith("|"):
        i += 1
    while i < len(lines) and lines[i].startswith("|"):
        i += 1
    lines.insert(i, row)
    return "\n".join(lines) + "\n"


def machine_tag():
    gpu = ""
    try:
        gpu = subprocess.run(["nvidia-smi", "--query-gpu=name", "--format=csv,noheader"], capture_output=True, text=True, timeout=20).stdout.strip().splitlines()[0]
    except Exception:  # noqa: BLE001
        pass
    return f"{platform.node()}" + (f" / {gpu}" if gpu else "")


def load_baseline(path=None):
    p = Path(path or BASELINE)
    return json.loads(p.read_text(encoding="utf-8")) if p.exists() else {}


def store_baseline(kind, commit, machine, results, path=None, merge=False):
    """Stores a run as the kind's baseline; with `merge` (a --scenarios subset) only those scenarios are replaced in the stored one."""
    p = Path(path or BASELINE)
    b = load_baseline(p)
    old = b.get(kind, {}).get("scenarios", {}) if merge else {}
    b[kind] = {"commit": commit, "date": datetime.date.today().isoformat(), "machine": machine, "scenarios": {**old, **results}}
    p.parent.mkdir(parents=True, exist_ok=True)
    p.write_text(json.dumps(b, indent=1) + "\n", encoding="utf-8")


def pick(names, chosen):
    """--scenarios a,b: the known scenarios in the table's order (an unknown name is an error)."""
    if not chosen:
        return list(names)
    want = [c.strip() for c in chosen.split(",") if c.strip()]
    bad = [w for w in want if w not in names]
    if bad:
        raise SystemExit(f"stress: unknown scenario {', '.join(bad)} (one of {', '.join(names)})")
    return [n for n in names if n in want]


# ---- git / builds -----------------------------------------------------------------------------------------------------------------------------

def git(*args):
    return subprocess.run(["git", "-C", str(ROOT), *args], capture_output=True, text=True, check=True).stdout.strip()


def rev_sha(rev):
    return git("rev-parse", "--verify", "-q", f"{rev}^{{commit}}")


def ensure_exe(sha):
    """The cross-built mc-client.exe of a commit (cached per commit in SCRATCH/exe)."""
    out = SCRATCH / "exe" / sha[:10]
    exe = out / "mc-client.exe"
    if exe.exists():
        return exe
    print(f"[stress] building the client {sha[:10]} on the VM (cross_build.py --only client)", flush=True)
    r = subprocess.run([sys.executable, "-I", str(HERE / "cross_build.py"), "--rev", sha, "--only", "client", "--tag", "stress", "--out", str(out)])
    if r.returncode != 0 or not exe.exists():
        raise SystemExit(f"stress: the client build of {sha[:10]} failed (cross_build.py exit {r.returncode})")
    return exe


# ---- the client half --------------------------------------------------------------------------------------------------------------------------

def ensure_world(name):
    """A scenario world's directory and facts, built once by the probe on the VM (`remote.py perf --world-out`); the 4242 bench world for `bench`."""
    import chunk_insert_bench as cb
    if name == "bench":
        if not cb.WORLD.exists():
            raise SystemExit(f"stress: no bench world at {cb.WORLD}: pass --bench-world-from DIR (a finished chunk_insert_bench world dir) or run `chunk_insert_bench.py gen --exe EXE` with MC_CI_DIR={cb.WORK}")
        x, z = cb.spawn()
        return cb.WORLD, {"spawn": [x, 100, z]}
    if name == "world80":  # `rd_extreme_bench.py gen --view 80` (MC_RDX_DIR=<this dir>): the 161 x 161 window round the bench world's spawn, saved
        w80 = Path(os.environ.get("MC_RDX_DIR", SCRATCH / "rdx")) / "world80"
        if not (w80 / "level.dat").exists():
            raise SystemExit(f"stress: no world80 at {w80}: run `MC_RDX_DIR=<dir> python -I tools/scripts/rd_extreme_bench.py gen --exe EXE --view 80` first")
        x, z = cb.spawn()
        return w80, {"spawn": [x, 100, z]}
    wdir = SCRATCH / "worlds" / name
    meta_p = SCRATCH / "worlds" / f"{name}.json"
    phases, pargs = WORLDS[name]
    recipe = {"rev": WORLD_REV, "phases": phases, "args": pargs}
    if wdir.exists() and meta_p.exists():
        meta = json.loads(meta_p.read_text(encoding="utf-8"))
        if meta.get("recipe") == recipe:
            return wdir, meta
    print(f"[stress] building the {name} world on the VM (probe phases {' '.join(phases)} {pargs})", flush=True)
    wdir.parent.mkdir(parents=True, exist_ok=True)
    cmd = [sys.executable, "-I", str(HERE / "remote.py"), "perf", "--vm", SERVER_VM, "--phases", *phases, "--rounds", "1", "--no-profile", "--world-out", str(wdir)]
    if pargs:
        cmd += ["--probe-args", pargs]
    r = subprocess.run(cmd)
    log = wdir.parent / (wdir.name + ".log")
    if r.returncode != 0 or not wdir.exists() or not log.exists():
        raise SystemExit(f"stress: the {name} world did not build (remote.py perf exit {r.returncode})")
    meta = parse_probe_meta(log.read_text(encoding="utf-8", errors="replace"))
    if "spawn" not in meta or (name == "tnt" and "cube" not in meta):
        raise SystemExit(f"stress: {log} has no spawn / cube line: {meta}")
    # the probe's world is region files only: the bench world's level.dat (seed 4242, the same spawn) makes it a save the client opens
    lvl = cb.WORLD / "level.dat"
    if not lvl.exists():
        raise SystemExit(f"stress: no level.dat in the bench world {cb.WORLD} (the scenario worlds borrow it)")
    shutil.copy2(lvl, wdir / "level.dat")
    bx, bz = cb.spawn()
    if abs(meta["spawn"][0] - bx) > 2 or abs(meta["spawn"][2] - bz) > 2:
        print(f"[stress] note: the {name} world's spawn {meta['spawn']} differs from the bench world's ({bx}, {bz}); the cameras use the probe's", flush=True)
    meta["recipe"] = recipe
    meta_p.write_text(json.dumps(meta), encoding="utf-8")
    return wdir, meta


def run_client_mem(cmd, env, log, cwd, timeout):
    """chunk_insert_bench.run_client, plus the client's working set (MB) sampled every 10 s; returns the samples."""
    import chunk_insert_bench as cb
    ram, proc = [], None
    try:
        with open(log, "w", encoding="utf-8") as lf:
            proc = cb.bgproc.popen_background(cmd, cwd=cwd, env=env, stdout=lf, stderr=subprocess.STDOUT)
            t0 = time.time()
            while proc.poll() is None and time.time() - t0 < timeout:
                out = subprocess.run(["powershell", "-NoProfile", "-Command", f"(Get-Process -Id {proc.pid} -ErrorAction SilentlyContinue).WorkingSet64"], capture_output=True, text=True).stdout.strip()
                if out.isdigit():
                    ram.append(int(out) // (1 << 20))
                try:
                    proc.wait(timeout=10)
                except subprocess.TimeoutExpired:
                    pass
    finally:
        if proc is not None and proc.poll() is None:
            proc.kill()
            proc.wait()
    return ram


def run_scenario(exe, label, name, rnd, world, meta, size, other_clients, shots=None):
    """One game run of a scenario; the metrics of its window (or None)."""
    import chunk_insert_bench as cb
    import perf_bench as pb
    import setup_reference as s
    sc = CLIENT[name]
    g = SCRATCH / f"game-{label}-{name}"  # (a game folder a side and scenario: the LOD cache is kept between rounds)
    pb.write_options(g, {"viewDistance": "0", **sc.get("options", {})})  # (options.txt of the bench is Peaceful: the mob scenario needs its hostile mobs)
    for f in ("rust-extensions.txt", "rust-extensions.txt.old", "rust-graphics.txt.old"):
        (g / f).unlink(missing_ok=True)
    if sc.get("ext"):
        (g / "rust-extensions.txt").write_text("# written by the launcher\n" + "".join(f"{k}={v}\n" for k, v in sc["ext"].items()), encoding="utf-8")
    save = g / "saves" / "bench"
    shutil.rmtree(save, ignore_errors=True)
    files = g.parent / f"files-{label}-{name}"
    shutil.rmtree(files, ignore_errors=True)
    if sc.get("dedicated"):
        files.mkdir(parents=True)
        shutil.copytree(world, files / "world")
        (files / "server.properties").write_text(cb.SERVER_PROPS.format(port=cb.PORT, view=20) + "extended-view-distance=true\nmax-lod-render-distance=80\n", encoding="utf-8")
    else:
        shutil.copytree(world, save)
    gfx = {"renderer": "vulkan", "render_distance": str(sc["view"]), "lod_distance": str(min(256, sc["view"] + 24)), "client_relight": "off", "terrain_path": "native"}
    gfx.update(sc["gfx"])
    (g / "rust-graphics.txt").write_text("".join(f"{k}={v}\n" for k, v in gfx.items()), encoding="utf-8")
    spec = SCRATCH / f"spec-{label}-{name}.txt"
    spec.write_text(spec_text(sc["cam"](meta), sc["path"]), encoding="utf-8")
    frames = SCRATCH / "results" / f"{label}-{name}-{rnd}.frames"
    frames.parent.mkdir(parents=True, exist_ok=True)
    frames.unlink(missing_ok=True)
    env = cb.env_for(spec, frames, sc["view"], [f"MC_INTEGRATED_VIEW={sc.get('server_view', sc['view'])}", "MC_GPU_TIMER=1"])
    if shots:  # a picture in the middle of the window (MC_SHOT_AGES counts from the world's first tick: SETTLE + path tick)
        w0, w1 = window(sc["path"])
        Path(shots).mkdir(parents=True, exist_ok=True)
        env["MC_SHOT_AGES"] = f"{SETTLE + (w0 + w1) // 2}:{Path(shots) / f'{label}-{name}.png'}"
    world_arg = ["--connect", f"127.0.0.1:{cb.PORT}"] if sc.get("dedicated") else ["--integrated", str(save)]
    cmd = [str(exe), "--jar", cb.client_jar(), "--gameDir", str(g), *world_arg, "--graphics", str(g / "rust-graphics.txt"),
           "--username", "Bench", "--no-tips", "--width", str(size[0]), "--height", str(size[1])]
    timeout = 300 + total_ticks(sc["path"]) // 8
    server = None
    if sc.get("dedicated"):
        serve = os.environ.get("MC_SERVE_EXE") or str(SCRATCH / "exe" / "mc_serve.exe")
        slog = open(SCRATCH / "results" / f"{label}-{name}-{rnd}.server.log", "w", encoding="utf-8")
        server = cb.bgproc.popen_background([serve, "--host", "127.0.0.1", "--port", str(cb.PORT), "--world", str(files / "world"), "--files", str(files), "--jar", cb.client_jar()],
                                            cwd=files, stdout=slog, stderr=subprocess.STDOUT, stdin=subprocess.DEVNULL)
        time.sleep(8)
    try:
        ram = run_client_mem(cmd, env, frames.with_suffix(".log"), g, timeout)
    finally:
        if server is not None and server.poll() is None:
            server.kill()
            server.wait()
        shutil.rmtree(files, ignore_errors=True)
    if not frames.exists():
        print(f"  {label} {name}: no frame log (see {frames.with_suffix('.log')})", flush=True)
        return None
    w0, w1 = window(sc["path"])
    st = frame_stats(cb.read_frames(frames), w0, w1)
    if st is None:
        print(f"  {label} {name}: fewer than 30 frames in the window (see {frames.with_suffix('.log')})", flush=True)
        return None
    st["other_clients"] = other_clients
    st["ram_peak_mb"], st["ram_end_mb"] = float(max(ram, default=0)), float(ram[-1] if ram else 0)  # (the client's working set, sampled every 10 s)
    with open(SCRATCH / "results" / "raw.jsonl", "a", encoding="utf-8") as f:  # (every round's full metrics, for the A/B reports: stress only prints the medians)
        f.write(json.dumps({"label": label, "scenario": name, "round": rnd, "time": time.time(), **st}) + "\n")
    frames.unlink(missing_ok=True)  # (the log of a good run is only needed for its numbers)
    return st


def client_half(a, head_sha, exes):
    """exes: [(label, exe path, commit)]; returns {label: {scenario: metrics}}."""
    import chunk_insert_bench as cb
    names = pick(CLIENT, a.scenarios)
    size = tuple(int(v) for v in a.size.split("x"))
    wanted = sorted({CLIENT[n]["world"] for n in names}, key=lambda w: w != "bench")  # (the bench world first: the others borrow its level.dat)
    worlds = {w: ensure_world(w) for w in wanted}
    reach = {lab: rd_max(subprocess.run(["git", "-C", str(ROOT), "show", f"{sha}:crates/mc-settings/src/registry.rs"], capture_output=True, text=True).stdout) for lab, _, sha in exes}
    for n in names:
        for lab, _, _ in exes:
            if not runnable(n, reach[lab]):
                print(f"  skipped {n} on {lab}: the client's render distance stops at {reach[lab]} (needs {CLIENT[n]['min_rd']})", flush=True)
    runs = {lab: {n: [] for n in names} for lab, _, _ in exes}
    for rnd in range(a.rounds):
        for n in names:
            wdir, meta = worlds[CLIENT[n]["world"]]
            for lab, exe, _ in exes:
                if not runnable(n, reach[lab]):
                    continue
                busy = cb.wait_idle(120)
                if busy:
                    print(f"  note: {busy} other client(s) still on the PC: the numbers share the GPU", flush=True)
                r = run_scenario(exe, lab, n, rnd, wdir, meta, size, busy, a.shots if rnd == 0 else None)
                if r:
                    runs[lab][n].append(r)
                    print(f"  round {rnd} {lab:10} {n:10} {r['fps']:6.0f} fps (1% low {r['low1']:5.0f})  main {r['main_ms']:5.2f}  rt work {r['rt_work']:5.2f} (fence {r['rt_fence']:5.2f}, acq+pres {r['rt_swap']:5.2f})  gpu {r['gpu_ms']:5.2f} (lod {r['lod_gpu']:5.2f}, cpu {r['lod_cpu']:5.3f}) ms", flush=True)
    return {lab: {n: m for n, rs in sc.items() if (m := median_runs(rs))} for lab, sc in runs.items()}  # (a skipped scenario has no row: `-` in the table)


# ---- the server half --------------------------------------------------------------------------------------------------------------------------

def server_half(a, head_sha, compare_sha):
    """{label: {scenario: metrics}}; labels A (the compare revision) and B (HEAD), or R (the current work)."""
    names = pick(SERVER, a.scenarios)
    groups = list(dict.fromkeys(SERVER[n]["group"] for n in names))
    out = {}
    for g in groups:
        spec = SERVER_GROUPS[g]
        cmd = [sys.executable, "-I", str(HERE / "remote.py"), "perf", "--vm", a.vm, "--phases", *spec["phases"], "--rounds", str(a.rounds), "--no-profile"]
        if spec["probe_args"]:
            cmd += ["--probe-args", spec["probe_args"]]
        if compare_sha:
            cmd += ["--rev", compare_sha, "--rev", head_sha]
        print(f"[stress] server group {g}: {' '.join(spec['phases'])}", flush=True)
        r = subprocess.run(cmd, capture_output=True, text=True)
        sys.stdout.write(r.stdout[-3000:])
        m = re.search(r"report (\S+\.json)", r.stdout)
        if r.returncode != 0 or not m:
            raise SystemExit(f"stress: remote.py perf failed for {g} (exit {r.returncode}): {r.stderr[-800:]}")
        rep = parse_report(json.loads(Path(m.group(1)).read_text(encoding="utf-8")), ("A", "B", "R"))
        for lab, phases in rep.items():
            for n in names:
                if SERVER[n]["group"] == g and SERVER[n]["phase"] in phases:
                    out.setdefault(lab, {})[n] = phases[SERVER[n]["phase"]]
    return out


# ---- the net I/O half (NIO-5) ----------------------------------------------------------------------------------------------------------------

NETIO_ROW = re.compile(r"BENCHROW clients=(\d+) round=(\d+) mode=(\w+) user=(\d+) kernel=(\d+) worst_us=(\d+) p99_us=(\d+)")


def parse_netio(text):
    """The `BENCHROW` lines of the bench test's log -> [{clients, round, mode, user, kernel, worst_ms, p99_ms}].

    >>> parse_netio("x\\nBENCHROW clients=8 round=0 mode=inline user=3000000000 kernel=100 worst_us=58700 p99_us=41000 logged_in=8 chats=1\\n")[0]["worst_ms"]
    58.7
    """
    return [{"clients": int(m[1]), "round": int(m[2]), "mode": m[3], "user": int(m[4]), "kernel": int(m[5]), "worst_ms": int(m[6]) / 1000, "p99_ms": int(m[7]) / 1000}
            for m in NETIO_ROW.finditer(text)]


def netio_means(rows):
    """{clients: {mode: {user_g, kernel_g, worst_ms, p99_ms, runs}}}: the means over the rounds (instructions in G)."""
    out = {}
    for r in rows:
        out.setdefault(r["clients"], {}).setdefault(r["mode"], []).append(r)
    return {n: {mode: {"user_g": statistics.mean(x["user"] for x in rs) / 1e9, "kernel_g": statistics.mean(x["kernel"] for x in rs) / 1e9,
                       "worst_ms": statistics.mean(x["worst_ms"] for x in rs), "p99_ms": statistics.mean(x["p99_ms"] for x in rs), "runs": len(rs)}
                for mode, rs in modes.items()} for n, modes in sorted(out.items())}


def netio_table(means):
    """The markdown table of [`netio_means`]: per bot count the inline and threaded numbers and the threaded change.

    >>> m = netio_means([{"clients": 1, "round": 0, "mode": "inline", "user": 2_000_000_000, "kernel": 200_000_000, "worst_ms": 30.0, "p99_ms": 20.0},
    ...                  {"clients": 1, "round": 0, "mode": "threaded", "user": 1_900_000_000, "kernel": 100_000_000, "worst_ms": 25.0, "p99_ms": 18.0}])
    >>> print(netio_table(m).splitlines()[2])
    | 1 | inline | 2.000 | 0.200 | 30.0 | 20.0 |
    >>> print(netio_table(m).splitlines()[3])
    | 1 | threaded | 1.900 (-5.0 %) | 0.100 (-50.0 %) | 25.0 (-16.7 %) | 18.0 (-10.0 %) |
    """
    lines = ["| bots | transport | tick-thread user Ginsn | kernel Ginsn | worst tick ms | p99 tick ms |", "|---|---|---|---|---|---|"]
    for n, modes in means.items():
        a, b = modes.get("inline"), modes.get("threaded")
        if a:
            lines.append(f"| {n} | inline | {a['user_g']:.3f} | {a['kernel_g']:.3f} | {a['worst_ms']:.1f} | {a['p99_ms']:.1f} |")
        if b:
            def pct(key, digits):
                v = f"{b[key]:.{digits}f}"
                return f"{v} ({(b[key] - a[key]) / a[key] * 100:+.1f} %)" if a and a[key] else v
            lines.append(f"| {n} | threaded | {pct('user_g', 3)} | {pct('kernel_g', 3)} | {pct('worst_ms', 1)} | {pct('p99_ms', 1)} |")
    return "\n".join(lines)


def append_netio_history(text, date, commit, machine, note, table):
    """STRESS-HISTORY text with a "Net I/O" block (a heading line per run, then its table) added at the end of the file."""
    body = (text or HISTORY_HEAD).rstrip("\n")
    if "## Net I/O" not in body:
        body += "\n\n## Net I/O\n\nThe fake-client bench (`stress.py --netio`): tick-thread instructions of the server's tick thread, the worst and the 99th percentile tick, inline against threaded."
    return body + f"\n\n### {date} {commit} ({machine}{', ' + note if note else ''})\n\n{table}\n"


def netio_half(a):
    """Runs the bench test on the VM (`remote.py test --summary`), reads its log, returns the rows."""
    cmd = [sys.executable, "-I", str(HERE / "remote.py"), "--summary", "test", "--vm", a.vm, "--", "--profile", "release", "-p", "mc-server",
           "-k", "bench_tick_thread_instructions_inline_vs_threaded", "--env", "MC_NETIO_BENCH=1", "--env", f"MC_NETIO_BENCH_CLIENTS={a.netio_bots}",
           "--env", f"MC_NETIO_BENCH_ROUNDS={a.rounds}"]
    r = subprocess.run(cmd, capture_output=True, text=True)
    sys.stdout.write(r.stdout[-2000:])
    if r.returncode != 0:
        raise SystemExit(f"stress: remote.py test failed (exit {r.returncode}): {r.stderr[-800:]}")
    # (a passing test's output is not in the job log: testpar keeps it per test on the VM, the newest copy is this run's)
    import remote
    rc, out, err = remote.ssh(a.vm, "f=$(ls -t ~/mcwt/target-s-*/testpar/release/mc-server_netio_threaded__bench_tick_thread_instructions_inline_vs_threaded.log | head -1); grep BENCHROW \"$f\"")
    rows = parse_netio(out.decode("utf-8", "replace"))
    if not rows:
        raise SystemExit(f"stress: no BENCHROW lines on the VM (rc {rc}; the VM needs `sudo -n perf` with a PMU: oracle): {err[-300:]!r}")
    return rows


# ---- main -------------------------------------------------------------------------------------------------------------------------------------

def report(kind, a, head, results, compare_label, machine):
    """Print the table, store the history row and the baseline."""
    labels = list(results)
    new_lab = labels[-1]
    if compare_label:
        base, base_label = results[labels[0]], f"{labels[0]} ({compare_label})"
    else:
        b = load_baseline().get(kind)
        base, base_label = (b["scenarios"], f"baseline {b['commit']}") if b else (None, "")
    print(f"\n== {kind} stress ({head}, {machine}) ==")
    print(compare_table(kind, results[new_lab], base, base_label))
    if not a.no_history:
        HISTORY.parent.mkdir(parents=True, exist_ok=True)
        note = f"vs {compare_label}" if compare_label else ("baseline" if base is None else "")
        row = history_row(kind, datetime.date.today().isoformat(), head, machine, f"{note} x{a.rounds}".strip(), results[new_lab])
        HISTORY.write_text(append_history(HISTORY.read_text(encoding="utf-8") if HISTORY.exists() else "", kind, row), encoding="utf-8")
        print(f"history row appended: {HISTORY}")
    if a.set_baseline or (not compare_label and base is None):
        store_baseline(kind, head, machine, results[new_lab], merge=bool(a.scenarios))
        print(f"baseline stored: {BASELINE}")


def main(argv):
    ap = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    ap.add_argument("--client", action="store_true")
    ap.add_argument("--server", action="store_true")
    ap.add_argument("--compare", metavar="REV", help="build REV too and compare (A = REV, B = HEAD)")
    ap.add_argument("--rounds", type=int, default=2, help="interleaved rounds (medians; the server's rounds are the probe's, 3 is the survey's)")
    ap.add_argument("--scenarios", help="a,b,... (default: all of the kind)")
    ap.add_argument("--list", action="store_true", help="print the scenarios and stop")
    ap.add_argument("--netio", action="store_true", help="the net I/O bench only (NIO-5): inline against threaded transport at --netio-bots")
    ap.add_argument("--netio-bots", default="1,8,100", help="the fake-client counts of --netio")
    ap.add_argument("--exe", type=Path, help="the client to measure instead of building HEAD (with --label)")
    ap.add_argument("--label", help="the commit name of --exe in the history (default: HEAD's)")
    ap.add_argument("--bench-world-from", type=Path, help="copy a finished bench world (chunk_insert_bench.py gen) into the stress dir")
    ap.add_argument("--size", default="1920x1080")
    ap.add_argument("--shots", type=Path, help="save a picture of every client scenario (middle of its window, first round) in this directory")
    ap.add_argument("--vm", default=SERVER_VM, help="the server half's VM (instruction counts need the PMU: oracle)")
    ap.add_argument("--set-baseline", action="store_true")
    ap.add_argument("--no-history", action="store_true")
    a = ap.parse_args(argv)
    if a.list:
        for n, s in CLIENT.items():
            print(f"client  {n:10} {s['title']}  [window ticks {window(s['path'])}]")
        for n, s in SERVER.items():
            print(f"server  {n:14} {s['title']}")
        return 0
    if a.netio:
        table = netio_table(netio_means(netio_half(a)))
        print(f"\n== net I/O ({rev_sha('HEAD')[:8]}, oracle VM) ==\n{table}")
        if not a.no_history:
            HISTORY.write_text(append_netio_history(HISTORY.read_text(encoding="utf-8") if HISTORY.exists() else "", datetime.date.today().isoformat(), rev_sha("HEAD")[:8], "oracle VM",
                                                    f"bots {a.netio_bots} x{a.rounds}", table), encoding="utf-8")
            print(f"history block appended: {HISTORY}")
        return 0
    do_client, do_server = a.client or not a.server, a.server or not a.client
    os.environ["MC_CI_DIR"] = str(SCRATCH / "bench")  # chunk_insert_bench's work dir (its bench world and spawn)
    head_sha = rev_sha("HEAD")
    cmp_sha = rev_sha(a.compare) if a.compare else None
    head = a.label or head_sha[:8]
    machine = machine_tag()
    if do_client:
        if a.bench_world_from:
            import chunk_insert_bench as cb
            if not cb.WORLD.exists():
                cb.WORK.mkdir(parents=True, exist_ok=True)
                shutil.copytree(a.bench_world_from / "world", cb.WORLD)
                shutil.copy2(a.bench_world_from / "spawn.txt", cb.WORK / "spawn.txt")
        exes = [("B" if cmp_sha else "R", a.exe or ensure_exe(head_sha), head_sha)]
        if cmp_sha:
            exes.insert(0, ("A", ensure_exe(cmp_sha), cmp_sha))
        res = client_half(a, head_sha, exes)
        report("client", a, head, res, a.compare, machine)
    if do_server:
        res = server_half(a, head_sha, cmp_sha)
        report("server", a, head, res, a.compare, "oracle VM")
    return 0


if __name__ == "__main__":
    import bgproc  # noqa: E402
    bgproc.mark_bench()  # a benchmark: exclusive PC game session (pc_gate.py)
    sys.exit(main(sys.argv[1:]))
