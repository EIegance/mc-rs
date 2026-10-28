"""wgbench.py - run `worldgen_bench` (world gen project, WG-A1) on the PC or on a VM and print its summary.

  python -I tools/scripts/wgbench.py                  PC, release, the default run (radius 10, 4 seeds, 5 runs)
  python -I tools/scripts/wgbench.py -- --radius 6 --runs 3 --seeds 12345,1 [--no-structures] [--large] [--quick]
  python -I tools/scripts/wgbench.py --vm azure|oracle [--force-disk]  the same on a VM through `remote.py test` (which only runs tests:
                                                      tests/worldgen_bench.rs wraps the example), then the summary is
                                                      fetched from the test's log; arguments after `--` must be one
                                                      word on a VM (`--vm azure -- --quick`), or none for the default run

Both print the same summary format; compare the hash column (identical on every machine) before the times.
"""
import json
import re
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]


def main(argv):
    vm = None
    force = []
    while argv[:1] in (["--vm"], ["--force-disk"]):
        if argv[0] == "--vm":
            vm, argv = argv[1], argv[2:]
        else:
            force, argv = ["--force-disk"], argv[1:]
    args = argv[1:] if argv[:1] == ["--"] else []
    if vm is None:
        cmd = ["cargo", "run", "--release", "-p", "mc-core", "--example", "worldgen_bench", "--", *args]
        return subprocess.run(cmd, cwd=ROOT).returncode
    if len(args) > 1:
        print("on a VM pass at most one argument word after `--` (e.g. --quick)", file=sys.stderr)
        return 2
    env = f"WORLDGEN_BENCH={args[0] if args else 'full'}"
    cmd = [sys.executable, "-I", str(ROOT / "tools/scripts/remote.py"), "test", "--vm", vm, "--no-goldens", *force, "--",
           "--profile", "release", "-p", "mc-core", "-k", "worldgen_bench_full_on_request", "--env", env]
    p = subprocess.run(cmd, cwd=ROOT, capture_output=True, text=True, encoding="utf-8", errors="replace")
    sys.stdout.write(p.stdout)
    sys.stderr.write(p.stderr)
    m = re.search(r"report (\S+\.json)", p.stdout)
    if p.returncode != 0 or not m:
        return p.returncode or 1
    sys.path.insert(0, str(ROOT / "tools/scripts"))
    import remote

    _, out, _ = remote.ssh(vm, f"cat {m.group(1)}")
    for r in json.loads(out.decode())["results"]:
        _, log, _ = remote.ssh(vm, f"cat {r['log']}")
        print("\n=== " + r["name"] + "\n" + log.decode(errors="replace"))
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
