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
    ap.add_argument("labels", nargs="*", help="LABEL or LABEL@K=V,K=V (that run's own environment)")
    ap.add_argument("--vm", default="civo")
    ap.add_argument("--rd", type=int, default=16)
    ap.add_argument("--env", action="append", default=[])
    ap.add_argument("--keep-target", action="store_true")
    ap.add_argument("--only", default="", help="spots to run (space separated; the set-up always runs)")
    ap.add_argument("--perf", default="", help="spots to profile with perf record")
    ap.add_argument("--diff", default="", help="screens scenes for entity_skip_diff.py (space separated), run before the spots")
    ap.add_argument("--diff-n", type=int, default=200)
    ap.add_argument("--shot", action="store_true", help="a screenshot at the end of every spot (fetched next to the summary: farm-LABEL-SPOT.png)")
    ap.add_argument("--diff-script", default="entity_skip_diff.py", help="the picture gate to run for --diff (entity_par_diff.py: GP-3 C8)")
    a = ap.parse_args()
    name = remote.snapname_for_cwd()
    sha = remote.snapshot_commit()
    remote.sync(a.vm, [sha])
    tgt = f"$HOME/mcwt/target-{name}-farm"
    env = " ".join(shlex.quote(e) for e in a.env)
    pre = f"export FARM_ONLY={shlex.quote(a.only)} FARM_PERF={shlex.quote(a.perf)}" + (" FARM_SHOT=1" if a.shot else "") + "\n"
    runs = [pre]
    if a.diff:
        runs.append(f"xvfb-run -a -s '-screen 0 1280x720x24' python3 -I tools/scripts/{a.diff_script} --exe \"{tgt}/release/mc-client\" --n {a.diff_n} "
                    f"{a.diff} 2>&1 | tee $HOME/mcwt/reports/farm-diff-{name}.txt")
    labels = []
    for l in a.labels:
        label, _, kv = l.partition("@")
        own = " ".join(shlex.quote(x) for x in kv.split(",") if x)
        labels.append(label)
        runs.append(f"bash tools/scripts/farm_repro.sh \"$PWD\" \"{tgt}\" {shlex.quote(label)} {a.rd} {env} {own}")
    runs = "\n".join(runs)
    body = (f"cargo build -q --release -p client --bin mc-client -p mc-server --bin mc_serve --features {FEATURES} --target-dir \"{tgt}\"\n"
            f"set +e\n{runs}\n" + ("" if a.keep_target else f"rm -rf \"{tgt}\"\n"))
    job, rc = remote.run(a.vm, "farm", name, sha, body)
    out = remote.REPORTS
    out.mkdir(parents=True, exist_ok=True)
    if a.diff:
        remote.scp_from(a.vm, f"mcwt/reports/farm-diff-{name}.txt", out / f"farm-diff-{name}.txt")
        print(f"[farm] {out / f'farm-diff-{name}.txt'}")
    for l in labels:
        try:
            remote.scp_from(a.vm, f"mcwt/perf-ent-farm/{l}/summary.txt", out / f"farm-{l}.txt")
            print(f"[farm] {out / f'farm-{l}.txt'}")
        except SystemExit as e:
            print(f"[farm] no summary for {l}: {e}")
        if a.shot:
            for spot in (a.only.split() or ["open_visible"]):
                try:
                    remote.scp_from(a.vm, f"mcwt/perf-ent-farm/{l}/{spot}/shot.png", out / f"farm-{l}-{spot}.png")
                    print(f"[farm] {out / f'farm-{l}-{spot}.png'}")
                except SystemExit as e:
                    print(f"[farm] no screenshot for {l} {spot}: {e}")
    return rc


if __name__ == "__main__":
    sys.exit(main())
