"""rd80_mem_ab.py - the memory A/B of the RD 80 far-ring client (RD80-MEM-1): one client exe, two sides.

    python -I tools/scripts/rd80_mem_ab.py --exe EXE [--memstat-exe EXE2] [--rounds 3] [--scenario far80d] [--shots DIR]

A = MC_FAR_KEEP_CULL=1 (far sections keep their occlusion faces and graph components, as before the slice), B = the default (dropped); the same exe, so the
code is the same. Interleaved A B rounds of stress.py's `far80d` (dedicated server, view 20, far ring to 80) with the working set sampled every 10 s (all samples kept),
then one MC_MEMSTAT run per side with the memstat exe (live heap, bytes per structure). Writes JSON to --out; prints a table.
Needs stress.py's world80 (MC_RDX_DIR) and MC_SERVE_EXE.
"""
import argparse
import json
import os
import re
import statistics
import sys
import zlib
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import stress  # noqa: E402
import chunk_insert_bench as cb  # noqa: E402

SERIES = {}


def patched_run_client_mem(orig):
    def run(cmd, env, log, cwd, timeout):
        ram = orig(cmd, env, log, cwd, timeout)
        SERIES["last"] = list(ram)
        return ram
    return run


def read_png(path):
    """(w, h, bytes per pixel, rows as bytearrays) of an 8-bit non-interlaced PNG."""
    d = Path(path).read_bytes()
    assert d[:8] == b"\x89PNG\r\n\x1a\n"
    pos, idat, w = 8, b"", None
    while pos < len(d):
        n = int.from_bytes(d[pos:pos + 4], "big")
        t = d[pos + 4:pos + 8]
        body = d[pos + 8:pos + 8 + n]
        if t == b"IHDR":
            w, h, depth, ctype = int.from_bytes(body[:4], "big"), int.from_bytes(body[4:8], "big"), body[8], body[9]
            assert depth == 8 and ctype in (2, 6) and body[12] == 0, (depth, ctype)
            bpp = 3 if ctype == 2 else 4
        elif t == b"IDAT":
            idat += body
        pos += 12 + n
    raw = zlib.decompress(idat)
    stride = w * bpp
    rows, prev = [], bytearray(stride)
    i = 0
    for _ in range(h):
        f = raw[i]
        line = bytearray(raw[i + 1:i + 1 + stride])
        i += 1 + stride
        if f == 1:
            for k in range(bpp, stride):
                line[k] = (line[k] + line[k - bpp]) & 255
        elif f == 2:
            for k in range(stride):
                line[k] = (line[k] + prev[k]) & 255
        elif f == 3:
            for k in range(stride):
                a = line[k - bpp] if k >= bpp else 0
                line[k] = (line[k] + ((a + prev[k]) >> 1)) & 255
        elif f == 4:
            for k in range(stride):
                a = line[k - bpp] if k >= bpp else 0
                b = prev[k]
                c = prev[k - bpp] if k >= bpp else 0
                p = a + b - c
                pa, pb, pc = abs(p - a), abs(p - b), abs(p - c)
                pr = a if pa <= pb and pa <= pc else (b if pb <= pc else c)
                line[k] = (line[k] + pr) & 255
        rows.append(line)
        prev = line
    return w, h, bpp, rows


def png_diff(a, b):
    """(pixels that differ, pixels, max channel difference)."""
    wa, ha, ba, ra = read_png(a)
    wb, hb, bb, rb = read_png(b)
    assert (wa, ha, ba) == (wb, hb, bb), "sizes differ"
    diff, mx = 0, 0
    for x, y in zip(ra, rb):
        if x != y:
            for k in range(0, len(x), ba):
                if x[k:k + 3] != y[k:k + 3]:
                    diff += 1
                    mx = max(mx, max(abs(x[k + c] - y[k + c]) for c in range(3)))
    return diff, wa * ha, mx


MEMSTAT = re.compile(r"\[memstat\] client age=(\d+) heap=(\d+)MB (.*)")


def last_memstat(log):
    best = None
    for ln in Path(log).read_text(encoding="utf-8", errors="replace").splitlines():
        m = MEMSTAT.match(ln)
        if m:
            best = (int(m[1]), int(m[2]), dict(kv.split("=", 1) for kv in m[3].split() if "=" in kv))
    return best


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--exe", required=True, type=Path)
    ap.add_argument("--memstat-exe", type=Path)
    ap.add_argument("--rounds", type=int, default=3)
    ap.add_argument("--scenario", default="far80d")
    ap.add_argument("--shots", type=Path)
    ap.add_argument("--out", type=Path, required=True)
    ap.add_argument("--no-timing", action="store_true")
    a = ap.parse_args()
    stress.run_client_mem = patched_run_client_mem(stress.run_client_mem)
    name = a.scenario
    wdir, meta = stress.ensure_world(stress.CLIENT[name]["world"])
    size = (1920, 1080)
    result = {"timing": {"A": [], "B": []}, "memstat": {}, "shots": {}}
    sides = {"A": {"MC_FAR_KEEP_CULL": "1"}, "B": {}}

    def one(exe, side, rnd, memstat, shots):
        os.environ.pop("MC_FAR_KEEP_CULL", None)
        os.environ.pop("MC_MEMSTAT", None)
        os.environ.update(sides[side])
        if memstat:
            os.environ["MC_MEMSTAT"] = "1"
        busy = cb.wait_idle(120)
        st = stress.run_scenario(exe, side + ("m" if memstat else ""), name, rnd, wdir, meta, size, busy, shots)
        os.environ.pop("MC_FAR_KEEP_CULL", None)
        os.environ.pop("MC_MEMSTAT", None)
        return st, list(SERIES.get("last", [])), busy

    if not a.no_timing:
        for rnd in range(a.rounds):
            for side in ("A", "B"):
                st, ram, busy = one(a.exe, side, rnd, False, a.shots if rnd == 0 else None)
                if st:
                    st["ram_series"] = ram
                    st["other_clients"] = busy
                    result["timing"][side].append(st)
                    print(f"round {rnd} {side}: main {st['main_ms']:.2f} ms  p99 {st['main_p99']:.1f}  fps {st['fps']:.0f}  ram peak {st['ram_peak_mb']:.0f} end {st['ram_end_mb']:.0f} MB  (other clients {busy})", flush=True)
                a.out.write_text(json.dumps(result, indent=1), encoding="utf-8")
    if a.memstat_exe:
        for side in ("A", "B"):
            st, ram, busy = one(a.memstat_exe, side, 0, True, None)
            log = stress.SCRATCH / "results" / f"{side}m-{name}-0.log"
            ms = last_memstat(log)
            result["memstat"][side] = {"ram_series": ram, "memstat": ms, "other_clients": busy}
            print(f"memstat {side}: {ms}", flush=True)
            a.out.write_text(json.dumps(result, indent=1), encoding="utf-8")
    if a.shots:
        pa, pb = a.shots / f"A-{name}.png", a.shots / f"B-{name}.png"
        if pa.exists() and pb.exists():
            result["shots"]["A_vs_B"] = png_diff(pa, pb)
            print("A vs B pixels:", result["shots"]["A_vs_B"], flush=True)
    a.out.write_text(json.dumps(result, indent=1), encoding="utf-8")
    for side in ("A", "B"):
        rs = result["timing"][side]
        if rs:
            print(side, "median main", statistics.median(r["main_ms"] for r in rs), "peak MB", statistics.median(r["ram_peak_mb"] for r in rs), "end MB", statistics.median(r["ram_end_mb"] for r in rs))


if __name__ == "__main__":
    import bgproc  # noqa: E402
    bgproc.mark_bench()  # a benchmark: exclusive PC game session (pc_gate.py)
    main()
