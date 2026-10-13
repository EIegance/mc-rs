"""Vanilla-export check for the Nether: chunks the port generated, populated and saved under DIM-1/region are loaded by the
ORIGINAL 1.6.4 server (its Nether's chunk cache reads them with AnvilChunkStorage), marked dirty and saved again by it;
every chunk it saved must equal what the port wrote, except LastUpdate (the original's clock). The chunks compared are the
inner ones (the original loads radius R, the port saved radius R + 4), which the port had populated: the original does not
populate them again, so no unseeded World.random is involved.

Run: python -I tools/scripts/check_nether_export.py [--seed N] [--radius R]
Needs vendor-private/1.6.4/server.jar and the named server jar (tools/scripts/setup_reference.py), and the project-local Rust
toolchain. Works in a gitignored run/ folder.
"""
import argparse
import os
import shutil
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "tools" / "scripts"))
import oracle as o  # noqa: E402
import setup_reference as s  # noqa: E402
from check_world_export import chunks  # noqa: E402


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--seed", type=int, default=3)
    ap.add_argument("--radius", type=int, default=5, help="chunks -R..R are loaded and re-saved by the original")
    a = ap.parse_args()
    work = ROOT / "run" / "nether-export"
    shutil.rmtree(work, ignore_errors=True)
    (work / "ours" / "world").mkdir(parents=True)
    cargo = ROOT / "tools" / "rust" / "cargo" / "bin" / "cargo.exe"
    env = dict(os.environ, RUSTUP_HOME=str(ROOT / "tools" / "rust" / "rustup"), CARGO_HOME=str(ROOT / "tools" / "rust" / "cargo"),
               NETHER_EXPORT_DIR=str(work / "ours" / "world"), NETHER_EXPORT_SEED=str(a.seed), NETHER_EXPORT_RADIUS=str(a.radius + 4))
    subprocess.run([str(cargo), "test", "--release", "-p", "mc-core", "--test", "nether_export", "--", "--ignored", "--nocapture"],
                   cwd=ROOT, env=env, check=True)
    # the original gets a copy, in a directory with a server.properties of its own
    (work / "orig").mkdir()
    shutil.copytree(work / "ours" / "world" / "DIM-1", work / "orig" / "world" / "DIM-1")
    props = {**o.SERVER_PROPERTIES, "level-seed": str(a.seed), "level-name": "world"}
    (work / "orig" / "server.properties").write_text("".join(f"{k}={v}\n" for k, v in props.items()), encoding="latin-1")
    cp = o.compile_server_probe()
    subprocess.run([str(s.JDK8 / "bin" / "java"), "-Xmx2G", f"-Doracle.mappings={o.NESTED_TINY}", "-cp", cp, "oracle.NetherLoadProbe", str(a.radius)],
                   cwd=work / "orig", check=True, stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL)
    ok = True
    compared = 0
    for f in sorted((work / "ours" / "world" / "DIM-1" / "region").glob("*.mca")):
        mine = chunks(f)
        theirs = chunks(work / "orig" / "world" / "DIM-1" / "region" / f.name)
        diff = {}
        for k in sorted(mine):
            la = mine[k]
            if abs(la["xPos"]) > a.radius or abs(la["zPos"]) > a.radius:
                continue
            lb = theirs.get(k)
            if lb is None:
                diff["(missing)"] = diff.get("(missing)", 0) + 1
                continue
            compared += 1
            for x in set(la) | set(lb):
                va, vb = la.get(x), lb.get(x)
                if x == "TileTicks":
                    # the same pending ticks: their order within one time and priority is the order they were scheduled in, which
                    # the original's loading (chunk by chunk, border ticks in several chunks) is not the port's generation
                    va = sorted(tuple(sorted(t.items())) for t in va or [])
                    vb = sorted(tuple(sorted(t.items())) for t in vb or [])
                if x != "LastUpdate" and va != vb:
                    diff[x] = diff.get(x, 0) + 1
        print(f"{f.name}: other differences: {diff or 'none'}")
        ok = ok and not diff
    print(f"{compared} chunks compared")
    ok = ok and compared > 0
    print("OK: the original loads and re-saves the port's Nether unchanged" if ok else "FAILED")
    sys.exit(0 if ok else 1)


if __name__ == "__main__":
    main()
