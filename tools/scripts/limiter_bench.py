"""Slice VK-F: frame-time measurements of the Rust client's frame limiters (vanilla `Display.sync` vs the smooth limiter).

    python -I tools/scripts/limiter_bench.py run [--exe PATH] [--only TAG,TAG] [--warm 600]      play the bench path once per case
    python -I tools/scripts/limiter_bench.py report [--out docs/reports/vk-choices/frame-limiter]  stats table + SVG charts + markdown

`run` uses `perf_bench.py` (the same world, camera path and frame log as the performance track): a fixed camera while the terrain is
settled (`warm` ticks), then a 360 degree look-around and a flight (the moving scene). Each case sets the limiter through the
`MC_GFX_*` variables; vsync is off and the game's Performance option is Max FPS, so the only cap is the one under test. The frame log
(`MC_FRAME_LOG`) has `#swap_t_us`, the time the buffer swap returned, microseconds since the start: its differences are the frame
times a viewer sees (the present interval); `#start_t_us` is when the frame began (its differences are the input-sampling interval).

Statistics per case and scene: mean, standard deviation, p99 and max of the present interval, and the 1 % low (the frame rate of the
slowest 1 % of the frames, as their mean time). Charts are written by hand as SVG (no imaging library).
"""
import argparse
import math
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import perf_bench as pb  # noqa: E402

TAG = "vkf-"
CAPS = (60, 120, 144)

# (case name, limiter, point, cap)
CASES = (
    [(f"vanilla-{c}", "vanilla", "before_input", c) for c in CAPS]
    + [(f"smooth-{c}", "smooth", "before_input", c) for c in CAPS]
    + [(f"smooth-bp-{c}", "smooth", "before_present", c) for c in CAPS]
    + [(f"smooth-after-{c}", "smooth", "after_present", c) for c in (144,)]
    + [("unlimited", "smooth", "before_input", "unlimited")]
)


def case_env(limiter, point, cap):
    return [f"MC_GFX_FRAME_LIMITER={limiter}", f"MC_GFX_LIMITER_POINT={point}", f"MC_GFX_FPS_LIMIT={cap}"]


def run(a):
    only = set(a.only.split(",")) if a.only else None
    for name, limiter, point, cap in CASES:
        if only and name not in only:
            continue
        ns = argparse.Namespace(
            seed=4242, x=0.5, y=100.0, z=0.5, width=1280, height=720, warm=a.warm, spin=a.spin, fly=a.fly,
            client="rust", exe=a.exe, view=10, render=a.render, tag=TAG + name, timeout=900, compile=False,
            env=case_env(limiter, point, cap),
        )
        print(f"== {name}", flush=True)
        pb.run(ns)


def load_frames(tag):
    """The frame log -> {name: [values per frame]} (skipping the summary)."""
    text = (pb.RESULTS / f"{tag}.frames").read_text(encoding="utf-8")
    lines = text.splitlines()
    i = next(k for k, l in enumerate(lines) if l.startswith("names "))
    names = lines[i].split()[1:]
    cols = {n: [] for n in names}
    walls = []
    for l in lines[i + 1:]:
        f = l.split()
        if len(f) < 2 + len(names):
            continue
        walls.append(float(f[1]))
        for n, v in zip(names, f[2:]):
            cols[n].append(float(v))
    cols["wall_ms"] = walls
    return cols


def intervals_ms(stamps_us):
    return [(b - a) / 1000.0 for a, b in zip(stamps_us, stamps_us[1:])]


def pct(sorted_vals, q):
    if not sorted_vals:
        return float("nan")
    return sorted_vals[min(len(sorted_vals) - 1, int(math.ceil(q * len(sorted_vals))) - 1)]


def stats(iv):
    n = len(iv)
    mean = sum(iv) / n
    sd = math.sqrt(sum((x - mean) ** 2 for x in iv) / n)
    s = sorted(iv)
    worst = s[max(0, n - max(1, n // 100)):]
    low1 = 1000.0 / (sum(worst) / len(worst))
    return {"n": n, "mean": mean, "fps": 1000.0 / mean, "sd": sd, "p99": pct(s, 0.99), "max": s[-1], "low1": low1}


def scenes(cols, warm):
    """The frame indexes of the fixed-camera scene (after the first 100 ticks of the path, so the terrain has settled) and the moving one."""
    bt = cols["#bt"]
    fixed = [k for k, t in enumerate(bt) if 100 <= t < warm]
    moving = [k for k, t in enumerate(bt) if warm + 10 <= t]
    return {"fixed": fixed, "moving": moving}


def series(cols, idx, key):
    stamps = [cols[key][k] for k in idx]
    return intervals_ms(stamps)


def svg_chart(path, title, panels, ymax, target_ms):
    """panels: [(label, intervals_ms, stats)] stacked, one common y axis 0..ymax (ms)."""
    w, ph, left, top, gap = 980, 150, 56, 38, 34
    h = top + len(panels) * (ph + gap) + 4
    out = [f'<svg xmlns="http://www.w3.org/2000/svg" width="{w}" height="{h}" viewBox="0 0 {w} {h}" font-family="Segoe UI, Arial, sans-serif" font-size="12">',
           f'<rect width="{w}" height="{h}" fill="#ffffff"/>',
           f'<text x="{left}" y="22" font-size="15" font-weight="600" fill="#111">{title}</text>']
    for p, (label, iv, st) in enumerate(panels):
        y0 = top + p * (ph + gap)
        out.append(f'<text x="{left}" y="{y0 - 6}" fill="#111">{label}: mean {st["mean"]:.3f} ms ({st["fps"]:.1f} fps), sd {st["sd"]:.3f}, p99 {st["p99"]:.2f}, max {st["max"]:.2f} ms, 1% low {st["low1"]:.1f} fps</text>')
        out.append(f'<rect x="{left}" y="{y0}" width="{w - left - 12}" height="{ph}" fill="#fafafa" stroke="#bbb"/>')
        for tick in range(0, int(ymax) + 1, max(1, int(ymax) // 4)):
            y = y0 + ph - ph * tick / ymax
            out.append(f'<line x1="{left}" y1="{y:.1f}" x2="{w - 12}" y2="{y:.1f}" stroke="#e4e4e4"/>')
            out.append(f'<text x="{left - 6}" y="{y + 4:.1f}" text-anchor="end" fill="#555">{tick} ms</text>')
        ty = y0 + ph - ph * target_ms / ymax
        out.append(f'<line x1="{left}" y1="{ty:.1f}" x2="{w - 12}" y2="{ty:.1f}" stroke="#2a9d3a" stroke-dasharray="5 4"/>')
        n = len(iv)
        pts = []
        for k, v in enumerate(iv):
            x = left + (w - left - 12) * k / max(1, n - 1)
            y = y0 + ph - ph * min(v, ymax) / ymax
            pts.append(f"{x:.1f},{y:.1f}")
        colour = "#c0392b" if label.startswith("vanilla") else "#1f5fbf"
        out.append(f'<polyline fill="none" stroke="{colour}" stroke-width="1" points="{" ".join(pts)}"/>')
    out.append(f'<text x="{left}" y="{h - 6}" fill="#555">frame-to-frame time of the buffer swap (ms), {panels[0][2]["n"]} consecutive frames; dashed = the target period</text>')
    out.append("</svg>")
    Path(path).write_text("\n".join(out), encoding="utf-8")


def report(a):
    out = Path(a.out)
    out.mkdir(parents=True, exist_ok=True)
    rows = []
    charts = []
    data = {}
    for name, limiter, point, cap in CASES:
        try:
            data[name] = load_frames(TAG + name)
        except FileNotFoundError:
            print(f"(no frame log for {name})")
    for scene in ("fixed", "moving"):
        for name, limiter, point, cap in CASES:
            cols = data.get(name)
            if cols is None:
                continue
            idx = scenes(cols, a.warm)[scene]
            if len(idx) < 50:
                print(f"{name} {scene}: only {len(idx)} frames")
                continue
            iv = series(cols, idx, "#swap_t_us")
            st = stats(iv)
            st0 = stats(series(cols, idx, "#start_t_us"))
            rows.append((scene, name, limiter, point, cap, st, st0))
    for scene in ("fixed", "moving"):
        for cap in CAPS:
            panels = []
            for name in (f"vanilla-{cap}", f"smooth-{cap}", f"smooth-bp-{cap}") + ((f"smooth-after-{cap}",) if cap == 144 else ()):
                cols = data.get(name)
                if cols is None:
                    continue
                idx = scenes(cols, a.warm)[scene][: a.window + 1]
                if len(idx) < 50:
                    continue
                iv = series(cols, idx, "#swap_t_us")
                panels.append((name, iv, stats(iv)))
            if len(panels) >= 2:
                period = 1000.0 / cap
                f = out / f"{scene}-{cap}.svg"
                svg_chart(f, f"Frame times at a {cap} fps cap, {scene} camera", panels, round(period * 2.5 + 0.5), period)
                charts.append((scene, cap, f.name))
    lines = ["| scene | case | limiter / point | cap | mean ms | fps | stddev ms | p99 ms | max ms | 1% low fps | start-interval sd ms |",
             "|---|---|---|---|---|---|---|---|---|---|---|"]
    for scene, name, limiter, point, cap, st, st0 in rows:
        lines.append(f"| {scene} | {name} | {limiter} / {point if limiter == 'smooth' else '-'} | {cap} | {st['mean']:.3f} | {st['fps']:.1f} | {st['sd']:.3f} | "
                     f"{st['p99']:.2f} | {st['max']:.2f} | {st['low1']:.1f} | {st0['sd']:.3f} |")
    (out / "table.md").write_text("\n".join(lines) + "\n", encoding="utf-8")
    print("\n".join(lines))
    print("charts:", ", ".join(c[2] for c in charts))


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = ap.add_subparsers(dest="cmd", required=True)
    r = sub.add_parser("run")
    r.add_argument("--exe", default=str(pb.s.ROOT / "target" / "release" / "mc-client.exe"))
    r.add_argument("--only")
    r.add_argument("--render", type=int, default=0)
    for k, d in (("warm", 600), ("spin", 200), ("fly", 400)):
        r.add_argument(f"--{k}", type=int, default=d)
    p = sub.add_parser("report")
    p.add_argument("--out", default="docs/reports/vk-choices/frame-limiter")
    p.add_argument("--warm", type=int, default=600)
    p.add_argument("--window", type=int, default=600, help="frames drawn in a chart")
    a = ap.parse_args()
    run(a) if a.cmd == "run" else report(a)


if __name__ == "__main__":
    import bgproc  # noqa: E402
    bgproc.mark_bench()  # a benchmark: exclusive PC game session (pc_gate.py)
    main()
