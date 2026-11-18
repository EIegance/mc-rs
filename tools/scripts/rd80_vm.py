"""rd80_vm.py - the RD 80 main-thread timing path on a VM (no GPU: lavapipe draws, so only the main thread's spans mean something).

    python -I tools/scripts/rd80_vm.py --world-from D:/.../world80 --rev A=<sha> --rev B=<sha> [--scenarios far80,farfast80] [--reps 3] [--vm auto]

Per revision (LABEL=SHA) one detached job builds the Linux release `mc-client` + `mc_serve` with the shipped features into its own target dir; then one job runs, interleaved
(rep 1: A B, rep 2: A B ...), `tools/scripts/flight_repro.sh` per label and scenario: a dedicated server on 127.0.0.1 on a copy of the world pre-generated to view 80
(`rd_extreme_bench.py gen --view 80`, uploaded once to ~/mcwt/rd80/world80), view-distance 20, `max-lod-render-distance=80`, `extended-view-distance=true`, one client at
render distance 80 with the distant terrain on, flying the scenario's camera path (`MC_BENCH_SPEC`, the same specs as stress.py's far80 / farfly80 / farfast80). The
main thread's spans are thread CPU time (frame_log.rs: CLOCK_THREAD_CPUTIME_ID on Linux), so a loaded VM does not inflate them. The frame logs come back to
U:/mcwt/reports/rd80-vm/<job label>/; `rd80_report.py` makes the table.
"""
import argparse
import shlex
import subprocess
import sys
import time
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import remote  # noqa: E402
import worktree  # noqa: E402

FEATURES = "mc-server/perf-layer,client/perf-layer,client/vulkan,mc-server/mimalloc,client/mimalloc"
RD, SERVER_VIEW = 80, 20
# the camera paths of stress.py's scenarios (the bench spec keys; x / z are the bench world's spawn, written by the run job from SPAWN)
SPEC = {
    "far80": {"warm": 3600, "spin": 0, "fly": 0, "tail": 600, "speed": 0, "flyyaw": -90, "back": 0},
    "farfly80": {"warm": 3600, "spin": 0, "fly": 600, "tail": 0, "speed": 0.3, "flyyaw": -90, "back": 1},
    "farfast80": {"warm": 3600, "spin": 0, "fly": 600, "tail": 0, "speed": 1.0, "flyyaw": -90, "back": 1},
}
PROPS = f"max-lod-render-distance=80\\nextended-view-distance=true"
BASE = "$HOME/mcwt/rd80data"  # on the VM: world80, the run dirs


def spec_text(name, spawn):
    kv = {"x": spawn[0], "y": 100.0, "z": spawn[1], "yaw": 0.0, "pitch": 0.0, **SPEC[name], "daytime": 6000, "clear": 1}
    return "".join(f"{k}={v}\n" for k, v in kv.items())


def build_body(label):
    """One shared target dir and snapshot (each label is an incremental build of the one before), the two binaries copied to bin-<label>/release/ (flight_repro.sh's TARGET_DIR layout)."""
    return (f"export CARGO_BUILD_JOBS={{jobs}}\nset -e\ncargo build --release -p client -p mc-server --features {FEATURES} --target-dir \"$HOME/mcwt/target-rd80\" 2>&1 | tail -5\n"
            f"d={BASE}/bin-{label}/release; rm -rf {BASE}/bin-{label}; mkdir -p $d; cp \"$HOME/mcwt/target-rd80/release/mc-client\" \"$HOME/mcwt/target-rd80/release/mc_serve\" $d/; ls -l $d")


def run_body(labels, scenarios, reps, spawn, out):
    lines = ["set -u", f"mkdir -p {BASE} {out}", f"SNAPDIR=\"$HOME/mcwt/$SNAPNAME\""]
    for sc in scenarios:
        text = spec_text(sc, spawn).replace("\n", "\\n")
        lines.append(f"printf '{text}' > {BASE}/spec-{sc}.txt")
    for rep in range(1, reps + 1):
        for sc in scenarios:
            for label in labels:
                run = f"{label}-{sc}-{rep}"
                secs = (SPEC[sc]["warm"] + SPEC[sc]["fly"] + SPEC[sc]["tail"]) // 20 + 60
                lines.append(f"echo \"== {run} $(date +%T) load $(cut -d' ' -f1 /proc/loadavg)\"")
                lines.append(f"PF_HOME={BASE} PF_WORLD=world80 PF_PROPS='{PROPS}' PF_SPEC={BASE}/spec-{sc}.txt "
                             f"bash tools/scripts/flight_repro.sh \"$SNAPDIR\" \"{BASE}/bin-{label}\" {run} {RD} {SERVER_VIEW} {secs} "
                             f"MC_OPT_EXTENDED_VIEW_DISTANCE=on MC_GFX_LOD=on MC_GFX_LOD_DISTANCE=104 2>&1 | tail -3")
                lines.append(f"mkdir -p {out}/{run} && cp {BASE}/{run}/frames.txt {out}/{run}/ 2>/dev/null; cp {BASE}/{run}/client.log {out}/{run}/ 2>/dev/null; rm -rf {BASE}/{run}/game {BASE}/{run}/files")
    return "\n".join(lines)


def main(argv):
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--rev", action="append", required=True, help="LABEL=REV (a commit); labels run interleaved in the order given")
    ap.add_argument("--scenarios", default="far80,farfast80")
    ap.add_argument("--reps", type=int, default=3)
    ap.add_argument("--world-from", type=Path, help="the world80 directory on this PC (uploaded once, when the VM has none)")
    ap.add_argument("--spawn", default="161.5,264.5", help="the bench world's spawn x,z")
    ap.add_argument("--vm", default="auto")
    ap.add_argument("--tag", default="rd80")
    ap.add_argument("--no-build", action="store_true")
    ap.add_argument("--warm", type=int, help="ticks standing before the measured window (default 3600; a fill at RD 80 on a loaded VM takes longer: 9000)")
    a = ap.parse_args(argv)
    labels, shas = [], []
    for r in a.rev:
        lab, _, rev = r.partition("=")
        labels.append(lab)
        shas.append(remote.git("rev-parse", "--verify", "-q", f"{rev}^{{commit}}"))
    scenarios = a.scenarios.split(",")
    if a.warm:
        for sc in scenarios:
            SPEC[sc]["warm"] = a.warm
    spawn = tuple(float(v) for v in a.spawn.split(","))
    name = remote.snapname_for_cwd()
    vm = remote.resolve_vm(a.vm, name, "test", 40, False)
    remote.sync(vm, shas)
    rc, out, _ = remote.ssh(vm, f"test -f {BASE}/world80/level.dat && echo yes || echo no")
    if out.decode().strip() != "yes":
        if not a.world_from:
            raise SystemExit(f"rd80_vm: no world80 on {vm}: pass --world-from DIR")
        remote.ssh(vm, f"mkdir -p {BASE}")
        key, dest = remote._ssh_base(vm)
        print(f"[rd80] uploading {a.world_from} to {vm} ...", flush=True)
        p = subprocess.run(["scp", "-r", *remote._opts(key), str(a.world_from), f"{dest}:mcwt/rd80data/world80.tmp"])
        if p.returncode != 0:
            raise SystemExit("rd80_vm: the upload failed")
        remote.ssh(vm, f"cd {BASE} && rm -rf world80 && mv world80.tmp world80")
    if not a.no_build:
        for lab, sha in zip(labels, shas):
            body = build_body(lab).replace("{jobs}", str(remote.vm_jobs(vm)))
            job, rc = remote.run(vm, "test", "rd80", sha, body)
            if rc != 0:
                raise SystemExit(f"rd80_vm: the build of {lab} failed (job {job})")
    stamp = time.strftime("%m%d-%H%M")
    out_dir = f"$HOME/mcwt/rd80-out/{a.tag}-{stamp}"
    # (the run job's snapshot is the last label's: its tools/scripts/flight_repro.sh and vendor-private jar)
    job, rc = remote.run(vm, "test", "rd80", shas[-1], run_body(labels, scenarios, a.reps, spawn, out_dir))
    local = remote.REPORTS / "rd80-vm" / f"{a.tag}-{stamp}"
    local.parent.mkdir(parents=True, exist_ok=True)
    key, dest = remote._ssh_base(vm)
    subprocess.run(["scp", "-r", *remote._opts(key), f"{dest}:mcwt/rd80-out/{a.tag}-{stamp}", str(local)])
    print(f"RD80-VM {'OK' if rc == 0 else 'FAILED'} {vm} frames in {local}")
    return rc


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
