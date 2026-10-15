"""stress.py EXE OUT REF CONFIG...: the performance layer's determinism stress (docs/PERF.md, section 8).

Runs the perf probe EXE (built with `--features perf-probe,perf-layer`) once per CONFIG with `--digest`, into
OUT/<config>/, and compares each run with the reference run directory REF (a probe run of the faithful core, e.g. of
main): the region files chunk by chunk (decompressed NBT and the raw stored sectors: location and compressed bytes;
the timestamp table is wall-clock and ignored) and the per-tick digest (packet stream hash, World.random's seed,
counts). A CONFIG is `off` (MC_PERF_LAYER=0), `w<N>` (MC_PERF_WORKERS=N) or `w<N>j<SEED>` (plus MC_PERF_JITTER=SEED).
Prints one line per run; exit status 1 on any difference.

    python -I crates/mc-server/examples/perf_probe/stress.py target/release/examples/perf_probe.exe run/stress run/ref off w1 w8 w2j7
"""
import os
import struct
import subprocess
import sys
import zlib


def chunks(world):
    """(file, index) -> (location, stored bytes, decompressed NBT)."""
    out = {}
    rd = os.path.join(world, 'region')
    for f in sorted(os.listdir(rd)):
        data = open(os.path.join(rd, f), 'rb').read()
        for i in range(1024):
            off = struct.unpack('>I', data[i * 4:i * 4 + 4])[0]
            if off == 0:
                continue
            base = (off >> 8) * 4096
            length = struct.unpack('>I', data[base:base + 4])[0]
            raw = data[base:base + 4 + length]
            body = data[base + 5:base + 4 + length]
            out[(f, i)] = (off, raw, zlib.decompress(body) if data[base + 4] == 2 else body)
    return out


def compare(ref, d):
    a, b = chunks(os.path.join(ref, 'world')), chunks(os.path.join(d, 'world'))
    nbt = sum(1 for k in set(a) | set(b) if (a.get(k) or (0, 0, None))[2] != (b.get(k) or (0, 0, None))[2])
    raw = sum(1 for k in set(a) | set(b) if (a.get(k) or (0, None))[:2] != (b.get(k) or (0, None))[:2])
    da = open(os.path.join(ref, 'digest.txt')).read().splitlines()
    db = open(os.path.join(d, 'digest.txt')).read().splitlines()
    first = next((i for i, (x, y) in enumerate(zip(da, db)) if x != y), None)
    if first is None and len(da) != len(db):
        first = min(len(da), len(db))
    return len(a), nbt, raw, first


def main():
    exe, out, ref, configs = sys.argv[1], sys.argv[2], sys.argv[3], sys.argv[4:]
    bad = 0
    for c in configs:
        env = {k: v for k, v in os.environ.items() if not k.startswith('MC_PERF_')}
        if c == 'off':
            env['MC_PERF_LAYER'] = '0'
        elif c.startswith('w'):
            w, _, j = c[1:].partition('j')
            env['MC_PERF_WORKERS'] = w
            if j:
                env['MC_PERF_JITTER'] = j
        d = os.path.join(out, c)
        os.makedirs(d, exist_ok=True)
        # (MC_STRESS_ARGS: probe arguments, e.g. the phases "crowd save --crowd 8")
        r = subprocess.run([exe, '--out', d, '--digest'] + os.environ.get('MC_STRESS_ARGS', '').split(), env=env, capture_output=True, text=True)
        open(os.path.join(d, 'run.txt'), 'w').write(r.stdout + r.stderr)
        phases = ' '.join(f'{l.split()[1]}={l.split()[3]}/{l.split()[6]}' for l in r.stdout.splitlines() if l.startswith('phase'))
        n, nbt, raw, first = compare(ref, d)
        ok = r.returncode == 0 and nbt == 0 and raw == 0 and first is None
        bad += not ok
        print(f'{c}: {"identical" if ok else "DIFFERS"} ({n} chunks, nbt diffs {nbt}, raw diffs {raw}, digest first diff {first}) {phases}', flush=True)
    sys.exit(1 if bad else 0)


if __name__ == '__main__':
    main()
