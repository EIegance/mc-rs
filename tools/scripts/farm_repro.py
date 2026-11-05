"""PERF-ENT-FARM: build the player's client + server (perf layer, Vulkan) on a VM and run farm_repro.sh there (a mob farm hidden behind a hill,
then in sight); the summary table comes back to U:/mcwt/reports/farm-<label>.txt.

    python -I tools/scripts/farm_repro.py LABEL [--vm azure] [--rd 16] [--env K=V ...] [--keep-target]

The work is the current checkout (uncommitted edits too, via remote.py's snapshot commit). The target dir (~/mcwt/target-<snap>-farm) is
deleted at the end unless --keep-target.
"""
import argparse
import shlex
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import remote  # noqa: E402

FEATURES = "mc-server/perf-layer,client/perf-layer,client/vulkan,mc-server/mimalloc,client/mimalloc"


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("labels", nargs="+")
    ap.add_argument("--vm", default="azure")
    ap.add_argument("--rd", type=int, default=16)
    ap.add_argument("--env", action="append", default=[])
    ap.add_argument("--keep-target", action="store_true")
    ap.add_argument("--only", default="", help="spots to run (space separated; the set-up always runs)")
    ap.add_argument("--perf", default="", help="spots to profile with perf record")
    a = ap.parse_args()
    name = remote.snapname_for_cwd()
    sha = remote.snapshot_commit()
    remote.sync(a.vm, [sha])
    tgt = f"$HOME/mcwt/target-{name}-farm"
    env = " ".join(shlex.quote(e) for e in a.env)
    pre = f"export FARM_ONLY={shlex.quote(a.only)} FARM_PERF={shlex.quote(a.perf)}\n"
    runs = pre + "\n".join(f"bash tools/scripts/farm_repro.sh \"$PWD\" \"{tgt}\" {shlex.quote(l)} {a.rd} {env}" for l in a.labels)
    body = (f"cargo build -q --release -p client --bin mc-client -p mc-server --bin mc_serve --features {FEATURES} --target-dir \"{tgt}\"\n"
            f"set +e\n{runs}\n" + ("" if a.keep_target else f"rm -rf \"{tgt}\"\n"))
    job, rc = remote.run(a.vm, "farm", name, sha, body)
    out = remote.REPORTS
    out.mkdir(parents=True, exist_ok=True)
    for l in a.labels:
        try:
            remote.scp_from(a.vm, f"mcwt/perf-ent-farm/{l}/summary.txt", out / f"farm-{l}.txt")
            print(f"[farm] {out / f'farm-{l}.txt'}")
        except SystemExit as e:
            print(f"[farm] no summary for {l}: {e}")
    return rc


if __name__ == "__main__":
    sys.exit(main())
