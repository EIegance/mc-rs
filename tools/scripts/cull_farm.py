"""CULL-FARM: build the player's client + server (perf layer, Vulkan) on a VM and run cull_farm.sh there (a buried farm room with mobs, chests, items,
frames, seen from the ground, with and without the farm's block churn); the summary table comes back to U:/mcwt/reports/cullfarm-<label>.txt.

    python -I tools/scripts/cull_farm.py LABEL[@K=V,K=V] ... [--vm civo] [--rd 16] [--env K=V ...] [--keep-target]

A/B in one binary: `after before@MC_CULL_KEPT=off`.

The work is the current checkout (uncommitted edits too, via remote.py's snapshot commit). The target dir (~/mcwt/target-<snap>-cull) is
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
    ap.add_argument("labels", nargs="*", help="LABEL or LABEL@K=V,K=V (that run's own environment)")
    ap.add_argument("--vm", default="civo")
    ap.add_argument("--rd", type=int, default=16)
    ap.add_argument("--env", action="append", default=[])
    ap.add_argument("--keep-target", action="store_true")
    ap.add_argument("--only", default="", help="spots to run (space separated; the set-up always runs)")
    ap.add_argument("--diff", default="", help="screens scenes for entity_skip_diff.py (space separated), run before the spots")
    ap.add_argument("--diff-n", type=int, default=200)
    ap.add_argument("--diff-env", action="append", default=[], help="K=V for the diff run only")
    ap.add_argument("--no-spots", action="store_true", help="only the diff")
    a = ap.parse_args()
    name = remote.snapname_for_cwd()
    sha = remote.snapshot_commit()
    remote.sync(a.vm, [sha])
    tgt = f"$HOME/mcwt/target-{name}-cull"
    env = " ".join(shlex.quote(e) for e in a.env)
    denv = " ".join(shlex.quote(e) for e in a.diff_env)
    pre = f"export FARM_ONLY={shlex.quote(a.only)}\n"
    runs = [pre]
    if a.diff:
        runs.append(f"MC_BE_MEMO_CHECK=1 {denv} xvfb-run -a -s '-screen 0 1280x720x24' python3 -I tools/scripts/entity_skip_diff.py --exe \"{tgt}/release/mc-client\" --n {a.diff_n} "
                    f"{a.diff} 2>&1 | tee $HOME/mcwt/reports/cullfarm-diff-{name}.txt")
    labels = []
    for l in ([] if a.no_spots else a.labels):
        label, _, kv = l.partition("@")
        own = " ".join(shlex.quote(x) for x in kv.split(",") if x)
        labels.append(label)
        runs.append(f"bash tools/scripts/cull_farm.sh \"$PWD\" \"{tgt}\" {shlex.quote(label)} {a.rd} {env} {own}")
    runs = "\n".join(runs)
    body = (f"cargo build -q --release -p client --bin mc-client -p mc-server --bin mc_serve --features {FEATURES} --target-dir \"{tgt}\"\n"
            f"set +e\n{runs}\n" + ("" if a.keep_target else f"rm -rf \"{tgt}\"\n"))
    job, rc = remote.run(a.vm, "cull", name, sha, body)
    out = remote.REPORTS
    out.mkdir(parents=True, exist_ok=True)
    if a.diff:
        remote.scp_from(a.vm, f"mcwt/reports/cullfarm-diff-{name}.txt", out / f"cullfarm-diff-{name}.txt")
        print(f"[cull] {out / f'cullfarm-diff-{name}.txt'}")
    for l in labels:
        try:
            remote.scp_from(a.vm, f"mcwt/cull-farm/{l}/summary.txt", out / f"cullfarm-{l}.txt")
            print(f"[cull] {out / f'cullfarm-{l}.txt'}")
        except SystemExit as e:
            print(f"[cull] no summary for {l}: {e}")
    return rc


if __name__ == "__main__":
    sys.exit(main())
