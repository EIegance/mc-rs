"""Builds the ATM-3 screenshot worlds on a VM (`crates/mc-server/tests/atmos_fog_scene.rs`) and fetches them: no cargo runs on the PC.

    python -I tools/scripts/atm3_scene.py --out D:/mc-offload/scratch/<agent id>/atm3-scene [--env WG_AF_DENSITY=0.04 ...]

The checkout's committed state (or a snapshot of the working tree, as `remote.py test` does) is built and run on a VM picked by `auto`; the scene
folder (`world`, `world_pack`, `scene.txt`) comes back to --out. Then `atm3_shots.py --scene <out>`.
"""
import argparse
import shlex
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import remote  # noqa: E402
import vm_disk  # noqa: E402


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--out", required=True, type=Path)
    ap.add_argument("--env", action="append", default=[], metavar="K=V", help="more environment for the scene test (WG_AF_COLOR, WG_AF_DENSITY, WG_AF_START)")
    a = ap.parse_args()
    name = remote.snapname_for_cwd()
    vm = remote.resolve_vm("auto", name, "test", remote.disk_estimate_gb("test"), False, False, False, vm_disk.wait_s())
    vm_disk.hold(name, "test", vm)
    sha = remote.snapshot_commit()
    remote.sync(vm, [sha])
    scene = f"$HOME/mcwt/atm3-scene-{name}"
    exports = "".join(f"export {shlex.quote(kv)}; " for kv in a.env)
    inner = (f"export CARGO_BUILD_JOBS={remote.vm_jobs(vm)}; "
             "C=$(python3 -I -c 'import sys; sys.path.insert(0, \"tools/scripts\"); import testpar; print(testpar.cargo_exe(testpar.cargo_env()))'); "
             f"rm -rf \"{scene}\"; mkdir -p \"{scene}\"; export WG_AF_SCENE_DIR=\"{scene}\"; {exports}"
             f"$C test -p mc-server --release --test atmos_fog_scene --target-dir \"$HOME/mcwt/target-{name}\" -- --nocapture 2>&1 | tail -40; "
             f"test -s \"{scene}/scene.txt\" && cat \"{scene}/scene.txt\"")
    body = remote.target_prep(remote.target_dirs(name, "test"), "test", {}) + inner
    job, rc = remote.run(vm, "test", name, sha, body, {})
    if a.out.exists():
        raise SystemExit(f"[atm3] {a.out} exists: remove it yourself (the scene is in ~/mcwt/atm3-scene-{name} on {vm})")
    a.out.parent.mkdir(parents=True, exist_ok=True)
    remote.scp_from(vm, f"mcwt/atm3-scene-{name}", a.out.parent, recursive=True)
    src = a.out.parent / f"atm3-scene-{name}"
    if src.exists():
        src.rename(a.out)
    print(f"[atm3] scene in {a.out} (job {job} rc {rc} on {vm})")
    return rc


if __name__ == "__main__":
    sys.exit(main())
