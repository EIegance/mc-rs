"""rd80_report.py - the A/B table of the RD 80 timing runs (rd80_vm.py frame logs, or stress.py's raw.jsonl of the PC runs).

    python -I tools/scripts/rd80_report.py vm DIR [--base A]       DIR = a rd80_vm.py result dir (<label>-<scenario>-<rep>/frames.txt)
    python -I tools/scripts/rd80_report.py pc RAW.jsonl [--base A]  RAW = stress.py's results/raw.jsonl (the rounds of every label and scenario)

Per scenario and label the median over the repetitions of: the main thread's ms per frame (`cpu_total`), its p99 and worst frame, the frames over 8 ms, and the spans the RD 80 work
reads, as ms per frame and (the VM runs have few frames a second under lavapipe) ms per second of wall time. Percentages are against --base (positive = faster).
"""
import argparse
import json
import statistics
import sys
from pathlib import Path

SPANS = ("release_held", "cull", "cull_sig", "entities", "ticks", "be_tick", "be_sig", "prune", "lod_cover", "graph", "terrain", "t_vis", "tsort", "t_wsort", "net_tick",
         "updatechunks", "world", "gui", "t_blockents", "mesh_upload", "integrate")
# the bench windows of rd80_vm.py's specs (bench ticks): warm .. warm + fly + tail
WINDOWS = {"far80": (3600, 4200), "farfly80": (3600, 4200), "farfast80": (3600, 4200)}


def parse_frames(path):
    lines = Path(path).read_text(encoding="utf-8", errors="replace").splitlines()
    ni = next(i for i, ln in enumerate(lines) if ln.startswith("names "))
    names = lines[ni].split()[1:]
    rows = []
    for ln in lines[ni + 1:]:
        p = ln.split()
        if len(p) < 2:
            continue
        v = p[2:] + ["0"] * (len(names) - len(p[2:]))
        rows.append((float(p[1]), dict(zip(names, map(float, v)))))
    return rows


def q(v, f):
    v = sorted(v)
    return v[int((len(v) - 1) * f)] if v else 0.0


def stats(rows, w0, w1):
    win = [(w, c) for w, c in rows if w0 <= c.get("#bt", 0) <= w1]
    if len(win) < 30:
        return None
    walls = [w for w, _ in win]
    cpu = [c.get("cpu_total", 0.0) for _, c in win]
    wall_s = sum(walls) / 1000.0
    out = {"frames": len(win), "fps": len(win) / wall_s, "wall_p99": q(walls, 0.99), "cpu": statistics.mean(cpu), "cpu_p99": q(cpu, 0.99), "cpu_max": max(cpu),
           "over8": float(sum(1 for v in cpu if v > 8.0)), "cpu_per_s": sum(cpu) / wall_s}
    for n in SPANS:
        col = [c.get(n, 0.0) for _, c in win]
        out[f"sp_{n}"] = statistics.mean(col)
        out[f"ps_{n}"] = sum(col) / wall_s
        out[f"mx_{n}"] = max(col)
    return out


def median(runs):
    return {k: statistics.median(r[k] for r in runs) for k in runs[0]} | {"reps": len(runs)}


def load_vm(d):
    res = {}
    for f in sorted(Path(d).rglob("frames.txt")):
        label, scen, rep = f.parent.name.rsplit("-", 2)
        w0, w1 = WINDOWS[scen]
        st = stats(parse_frames(f), w0, w1)
        if st:
            res.setdefault((scen, label), []).append(st)
    return {k: median(v) for k, v in res.items()}


def load_pc(path):
    res = {}
    for ln in Path(path).read_text(encoding="utf-8").splitlines():
        r = json.loads(ln)
        st = {"frames": r["frames"], "fps": r["fps"], "wall_p99": r["wall_p99"], "cpu": r["main_ms"], "cpu_p99": r["main_p99"], "cpu_max": r.get("main_max", 0.0), "over8": float(r.get("over8", 0)),
              "rt_work": r["rt_work"], "gpu": r["gpu_ms"], "low1": r["low1"], "ram_peak_mb": r.get("ram_peak_mb", 0.0), "ram_end_mb": r.get("ram_end_mb", 0.0)}
        for n in SPANS:
            st[f"sp_{n}"] = r.get(f"sp_{n}", 0.0)
            st[f"mx_{n}"] = r.get(f"spmax_{n}", 0.0)
        res.setdefault((r["scenario"], r["label"]), []).append(st)
    return {k: median(v) for k, v in res.items()}


def pct(base, new):
    return "" if not base else f" ({100.0 * (base - new) / base:+.0f}%)"


def table(res, base, kind):
    cols = [("fps", "fps"), ("cpu", "main ms"), ("cpu_p99", "main p99"), ("cpu_max", "main max"), ("over8", ">8ms")]
    cols += [("rt_work", "rt work"), ("gpu", "gpu"), ("wall_p99", "wall p99"), ("ram_peak_mb", "RAM peak MB"), ("ram_end_mb", "RAM end MB")] if kind == "pc" else [("wall_p99", "wall p99")]
    if kind == "vm":
        cols += [("cpu_per_s", "main ms/s")]
    spans = [n for n in SPANS if any(v.get(f"sp_{n}", 0) > 0.02 for v in res.values())]
    out = []
    for scen in sorted({k[0] for k in res}):
        labels = sorted({k[1] for k in res if k[0] == scen}, key=lambda x: (x != base, x))
        out.append(f"\n### {scen}  (reps: {', '.join(f'{lab} {res[(scen, lab)]['reps']}' for lab in labels)})\n")
        out.append("| label | " + " | ".join(c[1] for c in cols) + " |")
        out.append("|---|" + "---|" * len(cols))
        b = res.get((scen, base))
        for lab in labels:
            r = res[(scen, lab)]
            cells = []
            for k, _ in cols:
                v = r.get(k, 0.0)
                cells.append(f"{v:.2f}" + (pct(b.get(k), v) if b and lab != base and k not in ("fps",) else ""))
            out.append(f"| {lab} | " + " | ".join(cells) + " |")
        out.append("\nSpans, ms per frame (worst frame in brackets)" + ("; ms per second of wall time" if kind == "vm" else "") + ":\n")
        out.append("| span | " + " | ".join(labels) + " |")
        out.append("|---|" + "---|" * len(labels))
        for n in spans:
            cells = []
            for lab in labels:
                r = res[(scen, lab)]
                c = f"{r.get(f'sp_{n}', 0):.3f} ({r.get(f'mx_{n}', 0):.1f})"
                if kind == "vm":
                    c += f" / {r.get(f'ps_{n}', 0):.1f}"
                if b and lab != base:
                    c += pct(b.get(f"ps_{n}" if kind == "vm" else f"sp_{n}"), r.get(f"ps_{n}" if kind == "vm" else f"sp_{n}", 0))
                cells.append(c)
            out.append(f"| {n} | " + " | ".join(cells) + " |")
    return "\n".join(out)


def main(argv):
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("kind", choices=("vm", "pc"))
    ap.add_argument("path", type=Path)
    ap.add_argument("--base", default="A")
    ap.add_argument("--warm", type=int, help="the run's warm ticks (rd80_vm.py --warm): the window is warm .. warm + 600")
    a = ap.parse_args(argv)
    if a.warm:
        for k in WINDOWS:
            WINDOWS[k] = (a.warm, a.warm + 600)
    res = load_vm(a.path) if a.kind == "vm" else load_pc(a.path)
    print(table(res, a.base, a.kind))
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
